use crate::player::PlayerSnapshot;
use crate::skins::{WmpTheme, WmsNode, fix_numbers};
use crate::tracks::{self, Track};
use boa_engine::vm::RuntimeLimits;
use boa_engine::{Context, JsArgs, JsResult, JsString, JsValue, NativeFunction, Source, js_string};
use image::{ImageReader, RgbaImage};
use regex::Regex;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

const EFFECTS_DEBOUNCE_SECS: f32 = 0.12;
const POLL_INTERVAL_SECS: f32 = 0.10;
const MAX_FIRE_DEPTH: usize = 16;
const MAX_VIEW_OP_FLUSH: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct WmpPlayerSnapshot {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_url: String,
    pub duration: f64,
    pub position: f64,
    pub idle: bool,
    pub paused: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub can_video: bool,
    pub audio_only: bool,
    pub queue: Arc<Vec<Track>>,
    pub queue_index: i32,
}

impl Default for WmpPlayerSnapshot {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            source_url: String::new(),
            duration: 0.0,
            position: 0.0,
            idle: true,
            paused: false,
            buffering: false,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            can_video: false,
            audio_only: false,
            queue: Arc::default(),
            queue_index: -1,
        }
    }
}

fn source_url(t: &Track) -> &str {
    if t.url.is_empty() { &t.path } else { &t.url }
}

impl WmpPlayerSnapshot {
    pub fn from_player(snap: &PlayerSnapshot) -> Self {
        let (title, artist, album, source_url) = match &snap.track {
            Some(t) => (
                t.title.clone(),
                t.artist.clone(),
                t.album.clone(),
                source_url(t).to_string(),
            ),
            None => (String::new(), String::new(), String::new(), String::new()),
        };
        Self {
            title,
            artist,
            album,
            source_url,
            duration: snap.duration,
            position: snap.position,
            idle: snap.idle,
            paused: snap.paused,
            buffering: snap.buffering,
            volume: snap.volume,
            muted: snap.muted,
            speed: snap.speed,
            can_video: snap.can_video,
            audio_only: snap.audio_only,
            queue: snap.queue.clone(),
            queue_index: snap.index,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WmpAction {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(f64),
    SetVolume(f64),
    SetMuted(bool),
    SetSpeed(f64),
    SetAudioEffects {
        eq: [f64; 10],
        balance: f64,
        width: f64,
    },
    SetVideoAdjust {
        name: String,
        value: i32,
    },
    ReturnToDefaultSkin,
    Minimize,
    CloseApp,
    OpenUrl(String),
    ShowError(String),
    PlayAt(usize),
    SavePref {
        key: String,
        value: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmpKind {
    Container,
    Button,
    Group,
    GroupItem,
    Slider,
    Text,
    Effects,
    Video,
    Playlist,
    Listbox,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveAnim {
    pub start_left: f32,
    pub start_top: f32,
    pub target_left: f32,
    pub target_top: f32,
    pub elapsed_ms: f32,
    pub duration_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlphaAnim {
    pub start_alpha: f32,
    pub target_alpha: f32,
    pub elapsed_ms: f32,
    pub duration_ms: f32,
}

#[derive(Debug, Clone)]
pub struct WmpElemState {
    pub id: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub tag: String,
    pub kind: WmpKind,
    pub wmp_id: String,

    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub z_index: f32,
    pub visible: bool,
    pub enabled: bool,
    pub alpha_blend: f32,
    pub passthrough: bool,
    pub cursor: String,
    pub tooltip: String,
    pub up_tooltip: String,
    pub down_tooltip: String,

    pub image: String,
    pub hover_image: String,
    pub down_image: String,
    pub hover_down_image: String,
    pub disabled_image: String,
    pub background_image: String,
    pub foreground_image: String,
    pub thumb_image: String,
    pub thumb_hover_image: String,
    pub thumb_down_image: String,
    pub thumb_disabled_image: String,
    pub mapping_image: String,
    pub mapping_color: String,
    pub transparency_color: String,
    pub clipping_color: String,
    pub background_color: String,
    pub foreground_color: String,
    pub hover_foreground_color: String,
    pub background_tiled: bool,

    pub value: String,
    pub num_value: f64,
    pub min: f64,
    pub max: f64,
    pub direction: String,
    pub border_size: f32,
    pub down: bool,
    pub sticky: bool,

    pub font_face: String,
    pub font_size: f32,
    pub font_style: String,
    pub justification: String,
    pub scrolling: bool,
    pub word_wrap: bool,
    pub scrolling_delay: f32,
    pub scrolling_amount: f32,
    pub text_width: f32,

    pub items: Vec<String>,
    pub selected_item: i32,
    pub current_preset: i32,
    pub current_effect_type: String,
    pub fullscreen: bool,
    pub timer_interval: f32,
    pub horizontal_alignment: String,
    pub vertical_alignment: String,

    pub hover: bool,
    pub pressed: bool,
    pub dragging: bool,
    pub interactive: bool,

    pub moving: bool,
    pub alpha_blending: bool,
    pub move_anim: Option<MoveAnim>,
    pub alpha_anim: Option<AlphaAnim>,
}

impl WmpElemState {
    fn new(id: usize, parent: Option<usize>, tag: String) -> Self {
        let kind = kind_of(&tag);
        let interactive = predefined_action(&tag).is_some();
        Self {
            id,
            parent,
            children: Vec::new(),
            tag,
            kind,
            wmp_id: String::new(),
            left: 0.0,
            top: 0.0,
            width: 0.0,
            height: 0.0,
            z_index: 0.0,
            visible: true,
            enabled: true,
            alpha_blend: 255.0,
            passthrough: false,
            cursor: String::new(),
            tooltip: String::new(),
            up_tooltip: String::new(),
            down_tooltip: String::new(),
            image: String::new(),
            hover_image: String::new(),
            down_image: String::new(),
            hover_down_image: String::new(),
            disabled_image: String::new(),
            background_image: String::new(),
            foreground_image: String::new(),
            thumb_image: String::new(),
            thumb_hover_image: String::new(),
            thumb_down_image: String::new(),
            thumb_disabled_image: String::new(),
            mapping_image: String::new(),
            mapping_color: String::new(),
            transparency_color: String::new(),
            clipping_color: String::new(),
            background_color: "none".to_string(),
            foreground_color: String::new(),
            hover_foreground_color: String::new(),
            background_tiled: false,
            value: if kind == WmpKind::Slider {
                "0".to_string()
            } else {
                String::new()
            },
            num_value: 0.0,
            min: 0.0,
            max: 100.0,
            direction: "horizontal".to_string(),
            border_size: 0.0,
            down: false,
            sticky: false,
            font_face: String::new(),
            font_size: 8.0,
            font_style: String::new(),
            justification: "left".to_string(),
            scrolling: false,
            word_wrap: false,
            scrolling_delay: 50.0,
            scrolling_amount: 1.0,
            text_width: 0.0,
            items: Vec::new(),
            selected_item: -1,
            current_preset: 0,
            current_effect_type: String::new(),
            fullscreen: false,
            timer_interval: 0.0,
            horizontal_alignment: String::new(),
            vertical_alignment: String::new(),
            hover: false,
            pressed: false,
            dragging: false,
            interactive,
            moving: false,
            alpha_blending: false,
            move_anim: None,
            alpha_anim: None,
        }
    }

    pub fn tip(&self) -> &str {
        if self.down && !self.down_tooltip.is_empty() {
            &self.down_tooltip
        } else if !self.up_tooltip.is_empty() {
            &self.up_tooltip
        } else {
            &self.tooltip
        }
    }

    /// drawn above everything else
    pub fn is_windowed(&self) -> bool {
        matches!(self.kind, WmpKind::Playlist | WmpKind::Listbox)
    }

    pub fn is_shaped(&self) -> bool {
        self.kind == WmpKind::Container
            && !self.background_image.is_empty()
            && !self.clipping_color.is_empty()
            && !self.clipping_color.eq_ignore_ascii_case("none")
    }

    pub fn clips(&self) -> bool {
        self.kind == WmpKind::Container && self.width > 0.0 && self.height > 0.0
    }

    pub fn opacity(&self) -> f32 {
        (self.alpha_blend / 255.0).clamp(0.0, 1.0)
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchMode {
    WmpProp,
    WmpEnabled,
    WmpDisabled,
}

#[derive(Debug, Clone)]
struct PropWatch {
    elem_id: usize,
    prop: String,
    expr: String,
    mode: WatchMode,
    dead: bool,
}

#[derive(Debug, Clone)]
enum WatchVal {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
}

impl PartialEq for WatchVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => (a.is_nan() && b.is_nan()) || a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
struct PlayerWatch {
    expr: String,
    code: String,
    last: WatchVal,
}

#[derive(Debug, Clone, Default)]
struct ElemMeta {
    handlers: HashMap<String, String>,
    binding: Option<String>,
    explicit_width: bool,
    explicit_height: bool,
    prev_parent_w: Option<f32>,
    prev_parent_h: Option<f32>,
    resizable: bool,
    min_width: f32,
    min_height: f32,
    group_hit: Option<usize>,
    group_pressed: Option<usize>,
}

#[derive(Debug, Clone)]
struct ViewInstance {
    js_id: usize,
    key: String,
    view_id: String,
    sized: bool,
    loading: bool,
    elements: Vec<WmpElemState>,
    metas: Vec<ElemMeta>,
    root_id: Option<usize>,
    video_ids: Vec<usize>,
    watches: Vec<PropWatch>,
    player_watches: Vec<PlayerWatch>,
    had_video: bool,
    timer_accum: f32,
}

impl ViewInstance {
    fn new(js_id: usize, key: String, view_id: String, sized: bool) -> Self {
        Self {
            js_id,
            key,
            view_id,
            sized,
            loading: true,
            elements: Vec::new(),
            metas: Vec::new(),
            root_id: None,
            video_ids: Vec::new(),
            watches: Vec::new(),
            player_watches: Vec::new(),
            had_video: false,
            timer_accum: 0.0,
        }
    }

    fn abs_position(&self, elem_id: usize) -> (f32, f32) {
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let mut cur = Some(elem_id);
        let mut guard = 0;
        while let Some(id) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            let Some(el) = self.elements.get(id) else {
                break;
            };
            x += el.left;
            y += el.top;
            cur = el.parent;
        }
        (x, y)
    }

    fn is_effectively_visible(&self, elem_id: usize) -> bool {
        let mut cur = Some(elem_id);
        let mut guard = 0;
        while let Some(id) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            let Some(el) = self.elements.get(id) else {
                return false;
            };
            if !el.visible {
                return false;
            }
            cur = el.parent;
        }
        true
    }

    fn refresh_interactive(&mut self, elem_id: usize) {
        let Some(el) = self.elements.get_mut(elem_id) else {
            return;
        };
        let meta = &self.metas[elem_id];
        let has_handler = ["onclick", "ondblclick", "onmousedown", "onmouseup"]
            .iter()
            .any(|h| meta.handlers.get(*h).is_some_and(|c| !c.is_empty()));
        el.interactive = predefined_action(&el.tag).is_some() || el.sticky || has_handler;
    }

    fn propagate_follow(&mut self, parent_id: usize) {
        let Some(parent) = self.elements.get(parent_id) else {
            return;
        };
        let pw = parent.width;
        let ph = parent.height;
        let children = parent.children.clone();
        for cid in children {
            let old_pw = self.metas[cid].prev_parent_w;
            let old_ph = self.metas[cid].prev_parent_h;
            self.metas[cid].prev_parent_w = Some(pw);
            self.metas[cid].prev_parent_h = Some(ph);
            let dw = old_pw.map_or(0.0, |p| pw - p);
            let dh = old_ph.map_or(0.0, |p| ph - p);

            if self.elements[cid].kind == WmpKind::GroupItem {
                self.elements[cid].width = pw;
                self.elements[cid].height = ph;
                continue;
            }
            if self.loading {
                continue;
            }
            let h = self.elements[cid].horizontal_alignment.to_ascii_lowercase();
            let v = self.elements[cid].vertical_alignment.to_ascii_lowercase();
            let mut size_changed = false;
            if dw != 0.0 {
                match h.as_str() {
                    "right" => self.elements[cid].left += dw,
                    "center" => self.elements[cid].left += dw / 2.0,
                    "stretch" => {
                        self.elements[cid].width = (self.elements[cid].width + dw).max(0.0);
                        self.metas[cid].explicit_width = true;
                        size_changed = true;
                    }
                    _ => {}
                }
            }
            if dh != 0.0 {
                match v.as_str() {
                    "bottom" => self.elements[cid].top += dh,
                    "center" => self.elements[cid].top += dh / 2.0,
                    "stretch" => {
                        self.elements[cid].height = (self.elements[cid].height + dh).max(0.0);
                        self.metas[cid].explicit_height = true;
                        size_changed = true;
                    }
                    _ => {}
                }
            }
            if size_changed {
                self.propagate_follow(cid);
            }
        }
    }
}

#[derive(Debug, Clone)]
enum PendingViewOp {
    Open { id: String, promote_main: bool },
    Close { id: String, quit: bool },
    Switch { from_key: String, to_id: String },
}

#[derive(Default)]
struct RuntimeState {
    theme: WmpTheme,
    file_lookup: HashMap<String, String>,
    prefs: HashMap<String, String>,
    player: WmpPlayerSnapshot,
    reserved: String,
    primary_key: String,
    main_view_key: Option<String>,
    open_views: HashMap<String, ViewInstance>,
    open_order: Vec<String>,
    next_js_view_id: usize,
    pending_view_ops: Vec<PendingViewOp>,
    actions: Vec<WmpAction>,

    eq_gains: [f64; 10],
    balance: f64,
    enhanced: bool,
    tru_bass: f64,
    wow: f64,
    effects_dirty: bool,
    effects_debounce: f32,

    video_adjust: [i32; 4], // brightness, contrast, saturation, hue

    poll_accum: f32,
    maps: HashMap<String, Option<RgbaImage>>,
    img_dims: HashMap<String, Option<(f32, f32)>>,
    fire_depth: usize,
}

impl RuntimeState {
    fn new(theme: WmpTheme, prefs: HashMap<String, String>) -> Self {
        let mut file_lookup = HashMap::with_capacity(theme.files.len());
        for f in &theme.files {
            file_lookup.insert(f.to_ascii_lowercase(), f.clone());
        }
        let reserved = if theme
            .views
            .iter()
            .any(|v| v.id.eq_ignore_ascii_case("mainview"))
        {
            "mainview".to_string()
        } else {
            String::new()
        };
        Self {
            theme,
            file_lookup,
            prefs,
            player: WmpPlayerSnapshot::default(),
            reserved,
            primary_key: String::new(),
            main_view_key: None,
            open_views: HashMap::new(),
            open_order: Vec::new(),
            next_js_view_id: 1,
            pending_view_ops: Vec::new(),
            actions: Vec::new(),
            eq_gains: [0.0; 10],
            balance: 0.0,
            enhanced: true,
            tru_bass: 0.0,
            wow: 0.0,
            effects_dirty: false,
            effects_debounce: 0.0,
            video_adjust: [0; 4],
            poll_accum: 0.0,
            maps: HashMap::new(),
            img_dims: HashMap::new(),
            fire_depth: 0,
        }
    }

    fn resolve_file(&self, name: &str) -> Option<String> {
        let f = name
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if f.is_empty() {
            return None;
        }
        let actual = self.file_lookup.get(&f)?;
        if self.theme.dir.is_empty() {
            Some(actual.clone())
        } else {
            Some(format!(
                "{}/{}",
                self.theme.dir.trim_end_matches(['/', '\\']),
                actual
            ))
        }
    }

    fn image_dims(&mut self, name: &str) -> Option<(f32, f32)> {
        let path = self.resolve_file(name)?;
        if let Some(cached) = self.img_dims.get(&path) {
            return *cached;
        }
        let dims = ImageReader::open(&path)
            .ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.into_dimensions().ok())
            .map(|(w, h)| (w as f32, h as f32));
        self.img_dims.insert(path, dims);
        dims
    }

    fn wmp_pixel(&mut self, path: &str, x: i32, y: i32) -> i32 {
        if x < 0 || y < 0 || path.is_empty() {
            return -1;
        }
        let entry = self.maps.entry(path.to_string()).or_insert_with(|| {
            ImageReader::open(path)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.decode().ok())
                .map(|img| img.to_rgba8())
        });
        let Some(img) = entry.as_ref() else {
            return -1;
        };
        let (ux, uy) = (x as u32, y as u32);
        if ux >= img.width() || uy >= img.height() {
            return -1;
        }
        let [r, g, b, _] = img.get_pixel(ux, uy).0;
        ((r as i32) << 16) | ((g as i32) << 8) | (b as i32)
    }

    fn main_view(&self) -> Option<&ViewInstance> {
        if let Some(key) = &self.main_view_key {
            if let Some(v) = self.open_views.get(key) {
                return Some(v);
            }
        }
        for key in &self.open_order {
            if let Some(v) = self.open_views.get(key) {
                if v.sized {
                    return Some(v);
                }
            }
        }
        self.open_order
            .first()
            .and_then(|k| self.open_views.get(k))
    }

    fn main_view_key_effective(&self) -> Option<String> {
        self.main_view().map(|v| v.key.clone())
    }

    fn view_by_js_id(&self, js_id: usize) -> Option<&ViewInstance> {
        self.open_views.values().find(|v| v.js_id == js_id)
    }

    fn mark_effects_dirty(&mut self) {
        self.effects_dirty = true;
        self.effects_debounce = EFFECTS_DEBOUNCE_SECS;
    }

    fn available(&self, name: &str) -> bool {
        match name.to_ascii_lowercase().as_str() {
            "play" => {
                if self.player.idle {
                    !self.player.queue.is_empty()
                } else {
                    self.player.paused
                }
            }
            "pause" => !self.player.idle && !self.player.paused,
            "stop" | "next" | "previous" | "prev" | "fastforward" | "fastreverse"
            | "currentposition" => !self.player.idle,
            _ => true,
        }
    }

    fn control_play(&mut self) {
        if !self.player.idle {
            self.player.paused = false;
            self.actions.push(WmpAction::Play);
        } else if !self.player.queue.is_empty() {
            let idx = self.player.queue_index.max(0) as usize;
            self.actions.push(WmpAction::PlayAt(idx));
        } else {
            self.actions.push(WmpAction::Play);
        }
    }

    fn run_predefined_action(&mut self, tag: &str, view_id: &str) {
        let Some(act) = predefined_action(tag) else {
            return;
        };
        match act {
            PredefinedAction::Play => self.control_play(),
            PredefinedAction::Pause => {
                self.player.paused = true;
                self.actions.push(WmpAction::Pause);
            }
            PredefinedAction::Stop => {
                self.actions.push(WmpAction::Stop);
            }
            PredefinedAction::Prev => {
                self.actions.push(WmpAction::Previous);
            }
            PredefinedAction::Next => {
                self.actions.push(WmpAction::Next);
            }
            PredefinedAction::Rew => {
                let target = (self.player.position - 10.0).max(0.0);
                self.player.position = target;
                self.actions.push(WmpAction::Seek(target));
            }
            PredefinedAction::Ffwd => {
                let target = self.player.position + 10.0;
                self.player.position = target;
                self.actions.push(WmpAction::Seek(target));
            }
            PredefinedAction::Mute => {
                self.player.muted = !self.player.muted;
                self.actions.push(WmpAction::SetMuted(self.player.muted));
            }
            PredefinedAction::Return => {
                self.actions.push(WmpAction::ReturnToDefaultSkin);
            }
            PredefinedAction::Close => {
                self.pending_view_ops.push(PendingViewOp::Close {
                    id: view_id.to_string(),
                    quit: true,
                });
            }
            PredefinedAction::Minimize => {
                self.actions.push(WmpAction::Minimize);
            }
        }
    }

    fn update_implicit_size(&mut self, view_key: &str, elem_id: usize) {
        let (kind, explicit_w, explicit_h, parent_id, imgs, vertical) = {
            let Some(view) = self.open_views.get(view_key) else {
                return;
            };
            let Some(el) = view.elements.get(elem_id) else {
                return;
            };
            let meta = &view.metas[elem_id];
            let imgs = match el.kind {
                WmpKind::Container => vec![el.background_image.clone()],
                WmpKind::Button => vec![
                    el.image.clone(),
                    el.hover_image.clone(),
                    el.down_image.clone(),
                    el.disabled_image.clone(),
                ],
                WmpKind::Group => vec![
                    el.image.clone(),
                    el.mapping_image.clone(),
                    el.hover_image.clone(),
                    el.down_image.clone(),
                ],
                WmpKind::Slider => vec![
                    el.background_image.clone(),
                    el.foreground_image.clone(),
                    el.thumb_image.clone(),
                ],
                _ => Vec::new(),
            };
            (
                el.kind,
                meta.explicit_width,
                meta.explicit_height,
                el.parent,
                imgs,
                el.direction.eq_ignore_ascii_case("vertical"),
            )
        };

        if kind == WmpKind::GroupItem {
            if let Some(pid) = parent_id {
                if let Some(view) = self.open_views.get_mut(view_key) {
                    let (pw, ph) = (view.elements[pid].width, view.elements[pid].height);
                    view.elements[elem_id].width = pw;
                    view.elements[elem_id].height = ph;
                }
            }
            return;
        }

        if explicit_w && explicit_h {
            return;
        }

        let (iw, ih) = match kind {
            WmpKind::Container => imgs
                .first()
                .and_then(|s| self.image_dims(s))
                .unwrap_or((0.0, 0.0)),
            WmpKind::Button | WmpKind::Group => imgs
                .iter()
                .find_map(|s| self.image_dims(s))
                .unwrap_or((0.0, 0.0)),
            WmpKind::Slider => {
                let bg = imgs
                    .first()
                    .and_then(|s| self.image_dims(s))
                    .unwrap_or((0.0, 0.0));
                let fg = imgs
                    .get(1)
                    .and_then(|s| self.image_dims(s))
                    .unwrap_or((0.0, 0.0));
                let th = imgs
                    .get(2)
                    .and_then(|s| self.image_dims(s))
                    .unwrap_or((0.0, 0.0));
                let w = bg.0.max(fg.0).max(if vertical { th.0 } else { 0.0 });
                let h = bg.1.max(fg.1).max(if vertical { 0.0 } else { th.1 });
                (w, h)
            }
            _ => (0.0, 0.0),
        };

        if let Some(view) = self.open_views.get_mut(view_key) {
            let mut changed = false;
            if !explicit_w && iw > 0.0 && view.elements[elem_id].width != iw {
                view.elements[elem_id].width = iw;
                changed = true;
            }
            if !explicit_h && ih > 0.0 && view.elements[elem_id].height != ih {
                view.elements[elem_id].height = ih;
                changed = true;
            }
            if changed {
                view.propagate_follow(elem_id);
            }
        }
    }
}

struct StateSlot(Rc<RefCell<Option<RuntimeState>>>);

#[derive(Debug, Clone, Copy)]
enum PredefinedAction {
    Play,
    Pause,
    Stop,
    Prev,
    Next,
    Rew,
    Ffwd,
    Mute,
    Return,
    Close,
    Minimize,
}

fn kind_of(tag: &str) -> WmpKind {
    match tag {
        "view" | "subview" => WmpKind::Container,
        "buttongroup" => WmpKind::Group,
        "effects" => WmpKind::Effects,
        "video" => WmpKind::Video,
        "listbox" => WmpKind::Listbox,
        t if t.ends_with("element") => WmpKind::GroupItem,
        t if t.ends_with("button") => WmpKind::Button,
        t if t.ends_with("slider") || t == "progressbar" => WmpKind::Slider,
        t if t.ends_with("text") => WmpKind::Text,
        t if t.ends_with("playlist") => WmpKind::Playlist,
        _ => WmpKind::Container,
    }
}

fn predefined_action(tag: &str) -> Option<PredefinedAction> {
    let base = tag
        .strip_suffix("button")
        .or_else(|| tag.strip_suffix("element"))
        .unwrap_or(tag);
    match base {
        "play" => Some(PredefinedAction::Play),
        "pause" => Some(PredefinedAction::Pause),
        "stop" => Some(PredefinedAction::Stop),
        "prev" | "previous" => Some(PredefinedAction::Prev),
        "next" => Some(PredefinedAction::Next),
        "rew" => Some(PredefinedAction::Rew),
        "ffwd" => Some(PredefinedAction::Ffwd),
        "mute" => Some(PredefinedAction::Mute),
        "return" => Some(PredefinedAction::Return),
        "close" => Some(PredefinedAction::Close),
        "minimize" => Some(PredefinedAction::Minimize),
        _ => None,
    }
}

fn defaults_for(tag: &str) -> Vec<(&'static str, &'static str)> {
    match tag {
        "seekslider" => vec![
            ("min", "0"),
            ("max", "wmpprop:player.currentMedia.duration"),
            ("value", "wmpprop:player.controls.currentPosition"),
            ("enabled", "wmpenabled:player.controls.currentPosition"),
        ],
        "volumeslider" => vec![
            ("min", "0"),
            ("max", "100"),
            ("value", "wmpprop:player.settings.volume"),
        ],
        "balanceslider" => vec![
            ("min", "-100"),
            ("max", "100"),
            ("value", "wmpprop:player.settings.balance"),
        ],
        "statustext" => vec![("value", "wmpprop:player.status")],
        "currentpositiontext" => vec![("value", "wmpprop:player.controls.currentPositionString")],
        "mutebutton" | "muteelement" => vec![("down", "wmpprop:player.settings.mute")],
        _ if tag != "button" => {
            let base = tag
                .strip_suffix("button")
                .or_else(|| tag.strip_suffix("element"))
                .unwrap_or("");
            match base {
                "play" => vec![("enabled", "wmpenabled:player.controls.play")],
                "pause" => vec![("enabled", "wmpenabled:player.controls.pause")],
                "stop" => vec![("enabled", "wmpenabled:player.controls.stop")],
                "prev" | "previous" => vec![("enabled", "wmpenabled:player.controls.previous")],
                "next" => vec![("enabled", "wmpenabled:player.controls.next")],
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn strip_jscript_prefix(code: &str) -> &str {
    let trimmed = code.trim_start();
    if trimmed
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("jscript:"))
    {
        &trimmed[8..]
    } else {
        code
    }
}

fn hex_clean(c: &str) -> String {
    c.trim().trim_start_matches('#').to_ascii_lowercase()
}

fn same_color(hex_str: &str, pixel: i32) -> bool {
    if pixel < 0 {
        return false;
    }
    let clean = hex_clean(hex_str);
    if clean.is_empty() {
        return false;
    }
    i32::from_str_radix(&clean, 16).is_ok_and(|v| v == pixel)
}

fn format_num(n: f64) -> String {
    if !n.is_finite() {
        return "0".to_string();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    }
}

fn parse_wmp_number_str(s: &str) -> f64 {
    let n = s.trim().parse::<f64>().unwrap_or(0.0);
    if n.is_finite() { n } else { 0.0 }
}

fn is_known_elem_prop(prop: &str) -> bool {
    matches!(
        prop,
        "left"
            | "top"
            | "width"
            | "height"
            | "zindex"
            | "visible"
            | "enabled"
            | "alphablend"
            | "passthrough"
            | "cursor"
            | "tooltip"
            | "uptooltip"
            | "downtooltip"
            | "image"
            | "hoverimage"
            | "downimage"
            | "hoverdownimage"
            | "disabledimage"
            | "backgroundimage"
            | "backgroundtiled"
            | "foregroundimage"
            | "thumbimage"
            | "thumbhoverimage"
            | "thumbdownimage"
            | "thumbdisabledimage"
            | "mappingimage"
            | "mappingcolor"
            | "transparencycolor"
            | "clippingcolor"
            | "backgroundcolor"
            | "foregroundcolor"
            | "hoverforegroundcolor"
            | "value"
            | "min"
            | "max"
            | "direction"
            | "bordersize"
            | "down"
            | "sticky"
            | "fontface"
            | "fontsize"
            | "fontstyle"
            | "justification"
            | "scrolling"
            | "wordwrap"
            | "scrollingdelay"
            | "scrollingamount"
            | "textwidth"
            | "moving"
            | "alphablending"
            | "currenteffecttype"
            | "currentpreset"
            | "fullscreen"
            | "timerinterval"
            | "horizontalalignment"
            | "verticalalignment"
            | "selecteditem"
            | "itemcount"
    )
}

#[derive(Debug, Clone)]
enum JsScalar {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
}

impl JsScalar {
    fn from_js(val: &JsValue, ctx: &mut Context) -> Self {
        if val.is_undefined() {
            Self::Undefined
        } else if val.is_null() {
            Self::Null
        } else if let Some(b) = val.as_boolean() {
            Self::Bool(b)
        } else if let Some(n) = val.as_number() {
            Self::Number(n)
        } else if let Some(s) = val.as_string() {
            Self::Str(s.to_std_string_lossy())
        } else {
            let s = val
                .to_string(ctx)
                .map(|js| js.to_std_string_lossy())
                .unwrap_or_default();
            Self::Str(s)
        }
    }

    fn as_f64(&self) -> f64 {
        let n = match self {
            Self::Number(n) => *n,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
            Self::Undefined | Self::Null => 0.0,
        };
        if n.is_finite() { n } else { 0.0 }
    }

    fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(n) => *n == 1.0 || *n == -1.0,
            Self::Str(s) => s.trim().eq_ignore_ascii_case("true"),
            Self::Undefined | Self::Null => false,
        }
    }

    fn as_string(&self) -> String {
        match self {
            Self::Str(s) => s.clone(),
            Self::Number(n) => format_num(*n),
            Self::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Self::Undefined | Self::Null => String::new(),
        }
    }

    fn to_watch_val(&self) -> WatchVal {
        match self {
            Self::Undefined => WatchVal::Undefined,
            Self::Null => WatchVal::Null,
            Self::Bool(b) => WatchVal::Bool(*b),
            Self::Number(n) => WatchVal::Number(*n),
            Self::Str(s) => WatchVal::Str(s.clone()),
        }
    }
}

#[derive(Default)]
struct SetPropEffect {
    onchange: Option<(usize, usize, String)>,
    onresize: Option<(usize, usize, String)>,
    set_expando: Option<String>,
    refresh_image_dims: Option<(String, usize)>,
}

fn apply_elem_prop_in_state(
    state: &mut RuntimeState,
    view_js_id: usize,
    elem_id: usize,
    prop: &str,
    val: &JsScalar,
) -> SetPropEffect {
    let mut eff = SetPropEffect::default();

    let Some(view_key) = state.view_by_js_id(view_js_id).map(|v| v.key.clone()) else {
        return eff;
    };
    let Some(view) = state.open_views.get_mut(&view_key) else {
        return eff;
    };
    if elem_id >= view.elements.len() {
        return eff;
    }

    if prop.starts_with("on") || prop.ends_with("_onchange") {
        let code = strip_jscript_prefix(&val.as_string()).to_string();
        view.metas[elem_id].handlers.insert(prop.to_string(), code);
        view.refresh_interactive(elem_id);
        return eff;
    }

    match prop {
        "resizable" => {
            view.metas[elem_id].resizable = val.as_bool();
            eff.set_expando = Some(val.as_string());
            return eff;
        }
        "minwidth" => {
            view.metas[elem_id].min_width = (val.as_f64() as f32).max(0.0);
            eff.set_expando = Some(val.as_string());
            return eff;
        }
        "minheight" => {
            view.metas[elem_id].min_height = (val.as_f64() as f32).max(0.0);
            eff.set_expando = Some(val.as_string());
            return eff;
        }
        _ => {}
    }

    if !is_known_elem_prop(prop) {
        eff.set_expando = Some(val.as_string());
        return eff;
    }

    let el = &mut view.elements[elem_id];
    let mut changed = false;
    let mut size_changed = false;
    let mut img_changed = false;
    let mut sticky_changed = false;

    macro_rules! set_f32 {
        ($field:expr) => {{
            let nv = val.as_f64() as f32;
            if $field != nv {
                $field = nv;
                changed = true;
            }
        }};
    }
    macro_rules! set_f64 {
        ($field:expr) => {{
            let nv = val.as_f64();
            if $field != nv {
                $field = nv;
                changed = true;
            }
        }};
    }
    macro_rules! set_bool {
        ($field:expr) => {{
            let nv = val.as_bool();
            if $field != nv {
                $field = nv;
                changed = true;
            }
        }};
    }
    macro_rules! set_str {
        ($field:expr) => {{
            let nv = val.as_string();
            if $field != nv {
                $field = nv;
                changed = true;
            }
        }};
    }

    match prop {
        "left" => set_f32!(el.left),
        "top" => set_f32!(el.top),
        "width" => {
            let nv = (val.as_f64() as f32).max(0.0);
            view.metas[elem_id].explicit_width = true;
            if el.width != nv {
                el.width = nv;
                changed = true;
                size_changed = true;
            }
        }
        "height" => {
            let nv = (val.as_f64() as f32).max(0.0);
            view.metas[elem_id].explicit_height = true;
            if el.height != nv {
                el.height = nv;
                changed = true;
                size_changed = true;
            }
        }
        "zindex" => set_f32!(el.z_index),
        "visible" => set_bool!(el.visible),
        "enabled" => set_bool!(el.enabled),
        "alphablend" => {
            let nv = (val.as_f64() as f32).clamp(0.0, 255.0);
            if el.alpha_blend != nv {
                el.alpha_blend = nv;
                changed = true;
            }
        }
        "passthrough" => set_bool!(el.passthrough),
        "cursor" => set_str!(el.cursor),
        "tooltip" => set_str!(el.tooltip),
        "uptooltip" => set_str!(el.up_tooltip),
        "downtooltip" => set_str!(el.down_tooltip),
        "image" => {
            set_str!(el.image);
            img_changed = changed;
        }
        "hoverimage" => {
            set_str!(el.hover_image);
            img_changed = changed;
        }
        "downimage" => {
            set_str!(el.down_image);
            img_changed = changed;
        }
        "hoverdownimage" => set_str!(el.hover_down_image),
        "disabledimage" => {
            set_str!(el.disabled_image);
            img_changed = changed;
        }
        "backgroundimage" => {
            set_str!(el.background_image);
            img_changed = changed;
        }
        "backgroundtiled" => set_bool!(el.background_tiled),
        "foregroundimage" => {
            set_str!(el.foreground_image);
            img_changed = changed;
        }
        "thumbimage" => {
            set_str!(el.thumb_image);
            img_changed = changed;
        }
        "thumbhoverimage" => set_str!(el.thumb_hover_image),
        "thumbdownimage" => set_str!(el.thumb_down_image),
        "thumbdisabledimage" => set_str!(el.thumb_disabled_image),
        "mappingimage" => {
            set_str!(el.mapping_image);
            img_changed = changed;
        }
        "mappingcolor" => set_str!(el.mapping_color),
        "transparencycolor" => set_str!(el.transparency_color),
        "clippingcolor" => set_str!(el.clipping_color),
        "backgroundcolor" => set_str!(el.background_color),
        "foregroundcolor" => set_str!(el.foreground_color),
        "hoverforegroundcolor" => set_str!(el.hover_foreground_color),
        "value" => {
            if el.kind == WmpKind::Slider {
                let nv = val.as_f64();
                if el.num_value != nv {
                    el.num_value = nv;
                    el.value = format_num(nv);
                    changed = true;
                }
            } else {
                let nv = val.as_string();
                if el.value != nv {
                    el.num_value = parse_wmp_number_str(&nv);
                    el.value = nv;
                    changed = true;
                }
            }
        }
        "min" => set_f64!(el.min),
        "max" => set_f64!(el.max),
        "direction" => set_str!(el.direction),
        "bordersize" => set_f32!(el.border_size),
        "down" => set_bool!(el.down),
        "sticky" => {
            set_bool!(el.sticky);
            sticky_changed = changed;
        }
        "fontface" => set_str!(el.font_face),
        "fontsize" => set_f32!(el.font_size),
        "fontstyle" => set_str!(el.font_style),
        "justification" => set_str!(el.justification),
        "scrolling" => set_bool!(el.scrolling),
        "wordwrap" => set_bool!(el.word_wrap),
        "scrollingdelay" => set_f32!(el.scrolling_delay),
        "scrollingamount" => set_f32!(el.scrolling_amount),
        "textwidth" => set_f32!(el.text_width),
        "moving" => set_bool!(el.moving),
        "alphablending" => set_bool!(el.alpha_blending),
        "currenteffecttype" => set_str!(el.current_effect_type),
        "currentpreset" => {
            let nv = val.as_f64().round() as i32;
            if el.current_preset != nv {
                el.current_preset = nv;
                changed = true;
            }
        }
        "fullscreen" => set_bool!(el.fullscreen),
        "timerinterval" => set_f32!(el.timer_interval),
        "horizontalalignment" => set_str!(el.horizontal_alignment),
        "verticalalignment" => set_str!(el.vertical_alignment),
        "selecteditem" => {
            let nv = val.as_f64().round() as i32;
            if el.selected_item != nv {
                el.selected_item = nv;
                changed = true;
            }
        }
        "itemcount" => {} // read only
        _ => {}
    }

    if sticky_changed {
        view.refresh_interactive(elem_id);
    }

    if size_changed {
        view.propagate_follow(elem_id);
        if !view.loading && view.root_id == Some(elem_id) {
            if let Some(code) = view.metas[elem_id].handlers.get("onresize") {
                if !code.is_empty() {
                    eff.onresize = Some((view_js_id, elem_id, code.clone()));
                }
            }
        }
    }

    if changed && !view.loading {
        let hname = format!("{prop}_onchange");
        if let Some(code) = view.metas[elem_id].handlers.get(&hname) {
            if !code.is_empty() {
                eff.onchange = Some((view_js_id, elem_id, code.clone()));
            }
        }
    }

    if img_changed {
        eff.refresh_image_dims = Some((view_key, elem_id));
    }

    eff
}

const JS_PRELUDE: &str = r#"
(function () {
    const G = globalThis;

    // stands in for any unknown COM object, reads as "" and can be called
    let stub = null;
    stub = new Proxy(function () {}, {
        get(t, k) {
            if (k === "toString" || k === "valueOf" || k === Symbol.toPrimitive) {
                return () => "";
            }
            return stub;
        },
        apply() {
            return stub;
        }
    });

    // skins write names in any letter case
    function ci(o) {
        return new Proxy(o, {
            get(t, k) {
                if (typeof k !== "string") return t[k];
                const l = k.toLowerCase();
                if (l in t) return t[l];
                if (k === "toString" || k === "valueOf") return t[k];
                return stub;
            },
            set(t, k, v) {
                t[String(k).toLowerCase()] = v;
                return true;
            }
        });
    }

    const constants = {
        osundefined: 0, osplaylistchanging: 1, osplaylistlocating: 2, osplaylistconnecting: 3,
        osplaylistloading: 4, osplaylistopening: 5, osplaylistopennomedia: 6, osplaylistchanged: 7,
        osmediachanging: 8, osmedialocating: 9, osmediaconnecting: 10, osmedialoading: 11,
        osmediaopening: 12, osmediaopen: 13, osbegincodecacquisition: 14, osendcodecacquisition: 15,
        osbeginlicenseacquisition: 16, osendlicenseacquisition: 17, osbeginindividualization: 18,
        osendindividualization: 19, osmediawaiting: 20, osopeningunknownurl: 21,
        psundefined: 0, psstopped: 1, pspaused: 2, psplaying: 3, psscanforward: 4, psscanreverse: 5,
        psbuffering: 6, pswaiting: 7, psmediaended: 8, pstransitioning: 9, psready: 10, psreconnecting: 11
    };

    function emptyPlaylist(name) {
        return ci({
            name: String(name || ""),
            count: 0,
            item() { return stub; },
            appenditem() {},
            clear() {}
        });
    }

    const media = ci({
        get name() { return __wmp_host_get("media.name"); },
        get duration() { return __wmp_host_get("media.duration"); },
        get durationstring() { return __wmp_host_get("media.durationstring"); },
        get sourceurl() { return __wmp_host_get("media.sourceurl"); },
        get imagesourcewidth() { return __wmp_host_get("media.imagesourcewidth"); },
        get imagesourceheight() { return __wmp_host_get("media.imagesourceheight"); },
        getiteminfo(attr) { return __wmp_host_call("media.getiteminfo", String(attr || "")); }
    });

    const currentPlaylist = ci({
        name: "Now Playing",
        get count() { return __wmp_host_get("playlist.count"); },
        item(i) {
            const idx = Number(i);
            const cnt = __wmp_host_get("playlist.count");
            if (!Number.isFinite(idx) || idx < 0 || idx >= cnt) {
                return stub;
            }
            const ii = Math.trunc(idx);
            return ci({
                get name() { return __wmp_host_call("playlist.item_prop", ii, "name"); },
                get duration() { return __wmp_host_call("playlist.item_prop", ii, "duration"); },
                get durationstring() { return __wmp_host_call("playlist.item_prop", ii, "durationstring"); },
                get sourceurl() { return __wmp_host_call("playlist.item_prop", ii, "sourceurl"); },
                getiteminfo(attr) { return __wmp_host_call("playlist.item_info", ii, String(attr || "")); }
            });
        }
    });

    const controls = ci({
        play() { __wmp_host_call("controls.play"); },
        pause() { __wmp_host_call("controls.pause"); },
        stop() { __wmp_host_call("controls.stop"); },
        next() { __wmp_host_call("controls.next"); },
        previous() { __wmp_host_call("controls.previous"); },
        fastforward() { __wmp_host_call("controls.fastforward"); },
        fastreverse() { __wmp_host_call("controls.fastreverse"); },
        get currentposition() { return __wmp_host_get("controls.currentposition"); },
        set currentposition(v) { __wmp_host_set("controls.currentposition", v); },
        get currentpositionstring() { return __wmp_host_get("controls.currentpositionstring"); },
        isavailable(name) { return __wmp_host_call("controls.isavailable", String(name || "")); }
    });

    const settings = ci({
        get volume() { return __wmp_host_get("settings.volume"); },
        set volume(v) { __wmp_host_set("settings.volume", v); },
        get mute() { return __wmp_host_get("settings.mute"); },
        set mute(v) { __wmp_host_set("settings.mute", v); },
        get balance() { return __wmp_host_get("settings.balance"); },
        set balance(v) { __wmp_host_set("settings.balance", v); },
        get rate() { return __wmp_host_get("settings.rate"); },
        set rate(v) { __wmp_host_set("settings.rate", v); },
        isavailable() { return true; }
    });

    const playlistCollection = ci({
        getbyname(name) {
            return String(name || "").toLowerCase() === "now playing"
                ? currentPlaylist
                : emptyPlaylist(name);
        },
        newplaylist(name) { return emptyPlaylist(name); },
        getall() { return ci({ count: 0, item() { return stub; } }); }
    });

    const network = ci({ bufferingprogress: 100, bandwidth: 0, bitrate: 0 });

    const player = ci({
        get openstate() { return __wmp_host_get("player.openstate"); },
        get playstate() { return __wmp_host_get("player.playstate"); },
        get status() { return __wmp_host_get("player.status"); },
        get currentmedia() { return media; },
        get currentplaylist() { return currentPlaylist; },
        playlistcollection: playlistCollection,
        newplaylist(name) { return emptyPlaylist(name); },
        get url() { return media.sourceurl; },
        versioninfo: "11.0.6002.18111",
        controls: controls,
        settings: settings,
        network: network,
        launchurl(url) { __wmp_host_call("player.launchurl", String(url || "")); }
    });

    const eqObj = {
        enabled: true,
        bypass: false,
        reset() { __wmp_host_call("eq.reset"); },
        get enhancedaudio() { return __wmp_host_get("eq.enhancedaudio"); },
        set enhancedaudio(v) { __wmp_host_set("eq.enhancedaudio", v); },
        get trubasslevel() { return __wmp_host_get("eq.trubasslevel"); },
        set trubasslevel(v) { __wmp_host_set("eq.trubasslevel", v); },
        get wowlevel() { return __wmp_host_get("eq.wowlevel"); },
        set wowlevel(v) { __wmp_host_set("eq.wowlevel", v); }
    };
    for (let i = 1; i <= 10; ++i) {
        Object.defineProperty(eqObj, "gainlevel" + i, {
            get() { return __wmp_host_get("eq.gainlevel" + i); },
            set(v) { __wmp_host_set("eq.gainlevel" + i, v); }
        });
    }
    const eq = ci(eqObj);

    const vsNames = ["brightness", "contrast", "saturation", "hue"];
    const vsObj = {
        reset() {
            for (const n of vsNames) {
                __wmp_host_set("video." + n, 0);
            }
        }
    };
    for (const n of vsNames) {
        Object.defineProperty(vsObj, n, {
            get() { return __wmp_host_get("video." + n); },
            set(v) { __wmp_host_set("video." + n, v); }
        });
    }
    const videoSettings = ci(vsObj);

    const mediacenter = ci({
        effecttype: "",
        effectpreset: 0,
        videozoom: 100,
        videostretchtofit: true
    });

    const knownProps = new Set([
        "left", "top", "width", "height", "zindex", "visible", "enabled",
        "alphablend", "passthrough", "cursor", "tooltip", "uptooltip", "downtooltip",
        "image", "hoverimage", "downimage", "hoverdownimage", "disabledimage",
        "backgroundimage", "backgroundtiled", "foregroundimage",
        "thumbimage", "thumbhoverimage", "thumbdownimage", "thumbdisabledimage",
        "mappingimage", "mappingcolor", "transparencycolor", "clippingcolor",
        "backgroundcolor", "foregroundcolor", "hoverforegroundcolor",
        "value", "min", "max", "direction", "bordersize", "down", "sticky",
        "fontface", "fontsize", "fontstyle", "justification", "scrolling", "wordwrap",
        "scrollingdelay", "scrollingamount", "textwidth",
        "moving", "alphablending", "currenteffecttype", "currentpreset", "fullscreen",
        "timerinterval", "horizontalalignment", "verticalalignment",
        "selecteditem", "itemcount"
    ]);

    const knownMethods = [
        "moveto", "alphablendto",
        "appenditem", "insertitem", "deleteitem", "deleteall", "getitem", "finditem", "setitem",
        "next", "previous",
        "close", "minimize", "returntomediacenter", "returntomedia"
    ];

    function makeElem(viewIdx, elemId) {
        const expando = Object.create(null);
        const methods = Object.create(null);
        for (const m of knownMethods) {
            methods[m] = function (a0, a1, a2) {
                return __wmp_el_call(viewIdx, elemId, m, a0, a1, a2);
            };
        }
        const get = (t, k) => {
            if (typeof k !== "string") return undefined;
            const l = k.toLowerCase();
            if (l.startsWith("on") || l.endsWith("_onchange")) {
                return __wmp_el_get(viewIdx, elemId, l);
            }
            if (l in expando) return expando[l];
            if (l in methods) return methods[l];
            if (knownProps.has(l)) return __wmp_el_get(viewIdx, elemId, l);
            if (l === "id") {
                const wid = __wmp_el_get(viewIdx, elemId, "wmpid");
                return wid !== "" ? wid : stub;
            }
            return stub;
        };
        const set = (t, k, v) => {
            const l = String(k).toLowerCase();
            if (l.startsWith("on") || l.endsWith("_onchange") || knownProps.has(l)) {
                __wmp_el_set(viewIdx, elemId, l, v);
            } else {
                expando[l] = v;
                if (l === "resizable" || l === "minwidth" || l === "minheight") {
                    __wmp_el_set(viewIdx, elemId, l, v);
                }
            }
            return true;
        };
        const proxy = new Proxy({}, { get, set });
        const local = new Proxy({}, {
            get,
            set,
            has(t, k) {
                if (typeof k !== "string") return false;
                const l = k.toLowerCase();
                return (l in expando) || (l in methods) || knownProps.has(l);
            }
        });
        return { proxy, local, expando };
    }

    const views = Object.create(null);

    G.__wmpCreateView = function (viewIdx, viewKey, viewId) {
        const ids = Object.create(null);
        const lowerIds = Object.create(null);
        const vars = Object.create(null);
        const elems = Object.create(null);
        const themeObj = ci({
            loadpreference(key) { return __wmp_host_call("theme.loadpreference", String(key || "")); },
            savepreference(key, value) { __wmp_host_call("theme.savepreference", String(key || ""), String(value === undefined ? "" : value)); },
            get currentviewid() { return viewId; },
            set currentviewid(id) { __wmp_host_call("theme.switchview", viewKey, String(id || "")); },
            openview(id) { __wmp_host_call("theme.openview", String(id || "")); },
            closeview(id) { __wmp_host_call("theme.closeview", String(id || "")); },
            opendialog() { return ""; },
            playsound() {},
            logstring(s) { __wmp_host_call("theme.logstring", String(s === undefined ? "" : s)); },
            showerrordialog(s) { __wmp_host_call("theme.showerrordialog", String(s === undefined ? "" : s)); }
        });
        const named = Object.create(null);
        named.player = player;
        named.theme = themeObj;
        named.mediacenter = mediacenter;
        named.equalizersettings = eq;
        named.videosettings = videoSettings;
        for (const k in constants) {
            named[k] = constants[k];
        }
        const scope = new Proxy({}, {
            has(t, k) {
                if (typeof k !== "string") return false;
                const l = k.toLowerCase();
                if (k in ids || l in lowerIds || l in named) return true;
                return !(k in G);
            },
            get(t, k) {
                if (typeof k !== "string") return undefined;
                const l = k.toLowerCase();
                if (k in ids) return ids[k];
                if (l in lowerIds) return lowerIds[l];
                if (l in named) return named[l];
                return vars[k];
            },
            set(t, k, v) {
                vars[k] = v;
                return true;
            }
        });
        views[viewIdx] = { ids, lowerIds, vars, elems, scope, run: null };
    };

    G.__wmpDestroyView = function (viewIdx) {
        delete views[viewIdx];
    };

    G.__wmpCompileView = function (viewIdx, src) {
        const v = views[viewIdx];
        if (!v) return;
        const evaluator = "return function (__c, __el) { with (__el || {}) { return eval(__c); } }";
        try {
            v.run = new Function(
                "__s",
                "with (__s) { return (function () {\n" + String(src || "") + "\n;" + evaluator + "; })(); }"
            )(v.scope);
        } catch (e) {
            v.run = new Function("__s", "with (__s) { " + evaluator + "; }")(v.scope);
        }
    };

    G.__wmpAddElem = function (viewIdx, elemId) {
        const v = views[viewIdx];
        if (!v) return;
        v.elems[elemId] = makeElem(viewIdx, elemId);
    };

    G.__wmpRegisterElemId = function (viewIdx, idStr, elemId, lowerOnly) {
        const v = views[viewIdx];
        if (!v || !(elemId in v.elems)) return;
        const p = v.elems[elemId].proxy;
        if (!lowerOnly) {
            v.ids[idStr] = p;
        }
        v.lowerIds[idStr.toLowerCase()] = p;
    };

    G.__wmpRegisterSpecialId = function (viewIdx, idStr, kind) {
        const v = views[viewIdx];
        if (!v) return;
        const obj = kind === "player" ? player
                  : kind === "equalizersettings" ? eq
                  : kind === "videosettings" ? videoSettings
                  : stub;
        v.ids[idStr] = obj;
        v.lowerIds[idStr.toLowerCase()] = obj;
    };

    G.__wmpSetExpando = function (viewIdx, elemId, key, val) {
        const v = views[viewIdx];
        if (!v || !(elemId in v.elems)) return;
        v.elems[elemId].expando[String(key).toLowerCase()] = val;
    };

    G.__wmpEval = function (viewIdx, elemId, code) {
        const v = views[viewIdx];
        if (!v || !v.run) return undefined;
        const entry = (elemId >= 0 && elemId in v.elems) ? v.elems[elemId] : null;
        return v.run.call(entry ? entry.proxy : undefined, String(code), entry ? entry.local : null);
    };

    G.__wmpLastWatchValid = false;
    G.__wmpEvalWatch = function (viewIdx, code) {
        G.__wmpLastWatchValid = false;
        const v = views[viewIdx];
        if (!v || !v.run) return undefined;
        const res = v.run(String(code), null);
        if (res === undefined || res === stub) return undefined;
        G.__wmpLastWatchValid = true;
        return res;
    };
})();
"#;

fn get_slot(ctx: &Context) -> Option<Rc<RefCell<Option<RuntimeState>>>> {
    ctx.get_data::<StateSlot>().map(|s| s.0.clone())
}

fn call_global_fn(ctx: &mut Context, name: JsString, args: &[JsValue]) -> JsResult<JsValue> {
    let val = ctx.global_object().get(name, ctx)?;
    let Some(func) = val.as_callable() else {
        return Ok(JsValue::undefined());
    };
    func.call(&JsValue::undefined(), args, ctx)
}

fn fire_js_code(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_js_id: usize,
    elem_id: Option<usize>,
    code: &str,
) {
    let clean = strip_jscript_prefix(code).trim();
    if clean.is_empty() {
        return;
    }
    let allowed = {
        let mut guard = slot.borrow_mut();
        if let Some(st) = guard.as_mut() {
            if st.fire_depth >= MAX_FIRE_DEPTH {
                false
            } else {
                st.fire_depth += 1;
                true
            }
        } else {
            false
        }
    };
    if !allowed {
        return;
    }

    let fixed = fix_numbers(clean);
    let eid = elem_id.map_or(-1i32, |id| id as i32);
    let _ = call_global_fn(
        ctx,
        js_string!("__wmpEval"),
        &[
            JsValue::from(view_js_id as i32),
            JsValue::from(eid),
            JsValue::from(JsString::from(fixed.as_str())),
        ],
    );

    let mut guard = slot.borrow_mut();
    if let Some(st) = guard.as_mut() {
        st.fire_depth = st.fire_depth.saturating_sub(1);
    }
}

fn fire_handler(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_js_id: usize,
    elem_id: usize,
    handler_name: &str,
) {
    let code = {
        let guard = slot.borrow();
        guard
            .as_ref()
            .and_then(|st| st.view_by_js_id(view_js_id))
            .and_then(|v| {
                if v.loading && handler_name.ends_with("_onchange") {
                    return None;
                }
                v.metas.get(elem_id)?.handlers.get(handler_name).cloned()
            })
    };
    if let Some(code) = code {
        fire_js_code(ctx, slot, view_js_id, Some(elem_id), &code);
    }
}

fn finish_set_prop_effect(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_js_id: usize,
    elem_id: usize,
    prop: &str,
    eff: SetPropEffect,
) {
    if let Some(exp_val) = eff.set_expando {
        let _ = call_global_fn(
            ctx,
            js_string!("__wmpSetExpando"),
            &[
                JsValue::from(view_js_id as i32),
                JsValue::from(elem_id as i32),
                JsValue::from(JsString::from(prop)),
                JsValue::from(JsString::from(exp_val.as_str())),
            ],
        );
    }
    if let Some((view_key, eid)) = eff.refresh_image_dims {
        let mut guard = slot.borrow_mut();
        if let Some(st) = guard.as_mut() {
            st.update_implicit_size(&view_key, eid);
        }
    }
    if let Some((vjid, eid, code)) = eff.onchange {
        fire_js_code(ctx, slot, vjid, Some(eid), &code);
    }
    if let Some((vjid, eid, code)) = eff.onresize {
        fire_js_code(ctx, slot, vjid, Some(eid), &code);
    }
}

fn native_host_get(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let key = args
        .get_or_undefined(0)
        .to_string(ctx)?
        .to_std_string_lossy();
    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };
    let guard = slot.borrow();
    let Some(st) = guard.as_ref() else {
        return Ok(JsValue::undefined());
    };
    let res = match key.as_str() {
        "media.name" => JsValue::from(JsString::from(st.player.title.as_str())),
        "media.duration" => JsValue::from(st.player.duration),
        "media.durationstring" => {
            let s = if st.player.duration > 0.0 {
                tracks::format_time(st.player.duration)
            } else {
                String::new()
            };
            JsValue::from(JsString::from(s.as_str()))
        }
        "media.sourceurl" => JsValue::from(JsString::from(st.player.source_url.as_str())),
        "media.imagesourcewidth" => JsValue::from(if st.player.can_video && !st.player.audio_only {
            640
        } else {
            0
        }),
        "media.imagesourceheight" => {
            JsValue::from(if st.player.can_video && !st.player.audio_only {
                360
            } else {
                0
            })
        }
        "playlist.count" => JsValue::from(st.player.queue.len() as i32),
        "controls.currentposition" => JsValue::from(st.player.position),
        "controls.currentpositionstring" => {
            let s = if st.player.idle {
                String::new()
            } else {
                tracks::format_time(st.player.position)
            };
            JsValue::from(JsString::from(s.as_str()))
        }
        "settings.volume" => JsValue::from(st.player.volume.clamp(0.0, 100.0).round()),
        "settings.mute" => JsValue::from(st.player.muted),
        "settings.balance" => JsValue::from((st.balance * 100.0).round()),
        "settings.rate" => JsValue::from(st.player.speed),
        "player.openstate" => JsValue::from(if st.player.idle {
            0
        } else if st.player.duration > 0.0 {
            13
        } else {
            12
        }),
        "player.playstate" => JsValue::from(if st.player.idle {
            1
        } else if st.player.buffering {
            6
        } else if st.player.paused {
            2
        } else {
            3
        }),
        "player.status" => {
            let s = if st.player.idle {
                "Stopped"
            } else if st.player.buffering {
                "Buffering..."
            } else if st.player.paused {
                "Paused"
            } else {
                "Playing"
            };
            JsValue::from(JsString::from(s))
        }
        "eq.enhancedaudio" => JsValue::from(st.enhanced),
        "eq.trubasslevel" => JsValue::from(st.tru_bass),
        "eq.wowlevel" => JsValue::from(st.wow),
        "video.brightness" => JsValue::from(st.video_adjust[0]),
        "video.contrast" => JsValue::from(st.video_adjust[1]),
        "video.saturation" => JsValue::from(st.video_adjust[2]),
        "video.hue" => JsValue::from(st.video_adjust[3]),
        other => {
            if let Some(idx_str) = other.strip_prefix("eq.gainlevel") {
                if let Ok(band) = idx_str.parse::<usize>() {
                    if (1..=10).contains(&band) {
                        return Ok(JsValue::from(st.eq_gains[band - 1]));
                    }
                }
            }
            JsValue::undefined()
        }
    };
    Ok(res)
}

fn native_host_set(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let key = args
        .get_or_undefined(0)
        .to_string(ctx)?
        .to_std_string_lossy();
    let scalar = JsScalar::from_js(args.get_or_undefined(1), ctx);
    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };
    let mut guard = slot.borrow_mut();
    let Some(st) = guard.as_mut() else {
        return Ok(JsValue::undefined());
    };
    match key.as_str() {
        "controls.currentposition" => {
            let pos = scalar.as_f64().max(0.0);
            st.player.position = pos;
            st.actions.push(WmpAction::Seek(pos));
        }
        "settings.volume" => {
            let vol = scalar.as_f64().clamp(0.0, 100.0);
            st.player.volume = vol;
            st.actions.push(WmpAction::SetVolume(vol));
        }
        "settings.mute" => {
            let m = scalar.as_bool();
            st.player.muted = m;
            st.actions.push(WmpAction::SetMuted(m));
        }
        "settings.balance" => {
            let b = scalar.as_f64().clamp(-100.0, 100.0) / 100.0;
            if (st.balance - b).abs() > f64::EPSILON {
                st.balance = b;
                st.mark_effects_dirty();
            }
        }
        "settings.rate" => {
            let raw = scalar.as_f64();
            let rate = if raw != 0.0 { raw } else { 1.0 };
            st.player.speed = rate;
            st.actions.push(WmpAction::SetSpeed(rate));
        }
        "eq.enhancedaudio" => {
            let enh = scalar.as_bool();
            if st.enhanced != enh {
                st.enhanced = enh;
                st.mark_effects_dirty();
            }
        }
        "eq.trubasslevel" => {
            let tb = scalar.as_f64().clamp(0.0, 100.0);
            if (st.tru_bass - tb).abs() > f64::EPSILON {
                st.tru_bass = tb;
                st.mark_effects_dirty();
            }
        }
        "eq.wowlevel" => {
            let w = scalar.as_f64().clamp(0.0, 100.0);
            if (st.wow - w).abs() > f64::EPSILON {
                st.wow = w;
                st.mark_effects_dirty();
            }
        }
        "video.brightness" | "video.contrast" | "video.saturation" | "video.hue" => {
            let name = key.strip_prefix("video.").unwrap();
            let v = scalar.as_f64().round() as i32;
            let idx = match name {
                "brightness" => 0,
                "contrast" => 1,
                "saturation" => 2,
                _ => 3,
            };
            st.video_adjust[idx] = v;
            st.actions.push(WmpAction::SetVideoAdjust {
                name: name.to_string(),
                value: v,
            });
        }
        other => {
            if let Some(idx_str) = other.strip_prefix("eq.gainlevel") {
                if let Ok(band) = idx_str.parse::<usize>() {
                    if (1..=10).contains(&band) {
                        let g = scalar.as_f64();
                        st.eq_gains[band - 1] = g;
                        st.mark_effects_dirty();
                    }
                }
            }
        }
    }
    Ok(JsValue::undefined())
}

fn item_info_lookup<'a>(
    attr: &str,
    title: &'a str,
    artist: &'a str,
    album: &'a str,
) -> &'a str {
    match attr.to_ascii_lowercase().as_str() {
        "author" | "artist" | "wm/albumartist" => artist,
        "title" | "name" => title,
        "album" | "wm/albumtitle" => album,
        _ => "",
    }
}

fn native_host_call(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let op = args
        .get_or_undefined(0)
        .to_string(ctx)?
        .to_std_string_lossy();
    let a1 = JsScalar::from_js(args.get_or_undefined(1), ctx);
    let a2 = JsScalar::from_js(args.get_or_undefined(2), ctx);
    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };
    let mut guard = slot.borrow_mut();
    let Some(st) = guard.as_mut() else {
        return Ok(JsValue::undefined());
    };
    let res = match op.as_str() {
        "controls.play" => {
            st.control_play();
            JsValue::undefined()
        }
        "controls.pause" => {
            st.player.paused = true;
            st.actions.push(WmpAction::Pause);
            JsValue::undefined()
        }
        "controls.stop" => {
            st.actions.push(WmpAction::Stop);
            JsValue::undefined()
        }
        "controls.next" => {
            st.actions.push(WmpAction::Next);
            JsValue::undefined()
        }
        "controls.previous" => {
            st.actions.push(WmpAction::Previous);
            JsValue::undefined()
        }
        "controls.fastforward" => {
            let target = st.player.position + 10.0;
            st.player.position = target;
            st.actions.push(WmpAction::Seek(target));
            JsValue::undefined()
        }
        "controls.fastreverse" => {
            let target = (st.player.position - 10.0).max(0.0);
            st.player.position = target;
            st.actions.push(WmpAction::Seek(target));
            JsValue::undefined()
        }
        "controls.isavailable" => JsValue::from(st.available(&a1.as_string())),
        "media.getiteminfo" => {
            let v = item_info_lookup(
                &a1.as_string(),
                &st.player.title,
                &st.player.artist,
                &st.player.album,
            );
            JsValue::from(JsString::from(v))
        }
        "playlist.item_prop" => {
            let idx = a1.as_f64() as usize;
            let prop = a2.as_string();
            if let Some(t) = st.player.queue.get(idx) {
                match prop.as_str() {
                    "name" => JsValue::from(JsString::from(t.title.as_str())),
                    "duration" => JsValue::from(t.duration),
                    "durationstring" => {
                        let s = if t.duration > 0.0 {
                            tracks::format_time(t.duration)
                        } else {
                            String::new()
                        };
                        JsValue::from(JsString::from(s.as_str()))
                    }
                    "sourceurl" => JsValue::from(JsString::from(source_url(t))),
                    _ => JsValue::from(JsString::from("")),
                }
            } else {
                JsValue::from(JsString::from(""))
            }
        }
        "playlist.item_info" => {
            let idx = a1.as_f64() as usize;
            let attr = a2.as_string();
            if let Some(t) = st.player.queue.get(idx) {
                let v = item_info_lookup(&attr, &t.title, &t.artist, &t.album);
                JsValue::from(JsString::from(v))
            } else {
                JsValue::from(JsString::from(""))
            }
        }
        "player.launchurl" => {
            let url = a1.as_string();
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                st.actions.push(WmpAction::OpenUrl(url));
            }
            JsValue::undefined()
        }
        "eq.reset" => {
            st.eq_gains = [0.0; 10];
            st.mark_effects_dirty();
            JsValue::undefined()
        }
        "theme.loadpreference" => {
            let key = a1.as_string();
            let val = st.prefs.get(&key).map_or("--", String::as_str);
            JsValue::from(JsString::from(val))
        }
        "theme.savepreference" => {
            let key = a1.as_string();
            let value = a2.as_string();
            st.prefs.insert(key.clone(), value.clone());
            st.actions.push(WmpAction::SavePref { key, value });
            JsValue::undefined()
        }
        "theme.openview" => {
            let id = a1.as_string();
            st.pending_view_ops.push(PendingViewOp::Open {
                id,
                promote_main: false,
            });
            JsValue::undefined()
        }
        "theme.closeview" => {
            let id = a1.as_string();
            st.pending_view_ops.push(PendingViewOp::Close {
                id,
                quit: false,
            });
            JsValue::undefined()
        }
        "theme.switchview" => {
            let from_key = a1.as_string();
            let to_id = a2.as_string();
            st.pending_view_ops
                .push(PendingViewOp::Switch { from_key, to_id });
            JsValue::undefined()
        }
        "theme.showerrordialog" => {
            st.actions.push(WmpAction::ShowError(a1.as_string()));
            JsValue::undefined()
        }
        "theme.logstring" => JsValue::undefined(),
        _ => JsValue::undefined(),
    };
    Ok(res)
}

fn native_el_get(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let view_js_id = args.get_or_undefined(0).to_u32(ctx)? as usize;
    let elem_id = args.get_or_undefined(1).to_u32(ctx)? as usize;
    let prop = args
        .get_or_undefined(2)
        .to_string(ctx)?
        .to_std_string_lossy();
    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };
    let guard = slot.borrow();
    let Some(st) = guard.as_ref() else {
        return Ok(JsValue::undefined());
    };
    let Some(view) = st.view_by_js_id(view_js_id) else {
        return Ok(JsValue::undefined());
    };
    let Some(el) = view.elements.get(elem_id) else {
        return Ok(JsValue::undefined());
    };
    if prop.starts_with("on") || prop.ends_with("_onchange") {
        let h = view.metas[elem_id]
            .handlers
            .get(&prop)
            .map_or("", String::as_str);
        return Ok(JsValue::from(JsString::from(h)));
    }
    let res = match prop.as_str() {
        "wmpid" => JsValue::from(JsString::from(el.wmp_id.as_str())),
        "left" => JsValue::from(el.left as f64),
        "top" => JsValue::from(el.top as f64),
        "width" => JsValue::from(el.width as f64),
        "height" => JsValue::from(el.height as f64),
        "zindex" => JsValue::from(el.z_index as f64),
        "visible" => JsValue::from(el.visible),
        "enabled" => JsValue::from(el.enabled),
        "alphablend" => JsValue::from(el.alpha_blend as f64),
        "passthrough" => JsValue::from(el.passthrough),
        "cursor" => JsValue::from(JsString::from(el.cursor.as_str())),
        "tooltip" => JsValue::from(JsString::from(el.tooltip.as_str())),
        "uptooltip" => JsValue::from(JsString::from(el.up_tooltip.as_str())),
        "downtooltip" => JsValue::from(JsString::from(el.down_tooltip.as_str())),
        "image" => JsValue::from(JsString::from(el.image.as_str())),
        "hoverimage" => JsValue::from(JsString::from(el.hover_image.as_str())),
        "downimage" => JsValue::from(JsString::from(el.down_image.as_str())),
        "hoverdownimage" => JsValue::from(JsString::from(el.hover_down_image.as_str())),
        "disabledimage" => JsValue::from(JsString::from(el.disabled_image.as_str())),
        "backgroundimage" => JsValue::from(JsString::from(el.background_image.as_str())),
        "backgroundtiled" => JsValue::from(el.background_tiled),
        "foregroundimage" => JsValue::from(JsString::from(el.foreground_image.as_str())),
        "thumbimage" => JsValue::from(JsString::from(el.thumb_image.as_str())),
        "thumbhoverimage" => JsValue::from(JsString::from(el.thumb_hover_image.as_str())),
        "thumbdownimage" => JsValue::from(JsString::from(el.thumb_down_image.as_str())),
        "thumbdisabledimage" => JsValue::from(JsString::from(el.thumb_disabled_image.as_str())),
        "mappingimage" => JsValue::from(JsString::from(el.mapping_image.as_str())),
        "mappingcolor" => JsValue::from(JsString::from(el.mapping_color.as_str())),
        "transparencycolor" => JsValue::from(JsString::from(el.transparency_color.as_str())),
        "clippingcolor" => JsValue::from(JsString::from(el.clipping_color.as_str())),
        "backgroundcolor" => JsValue::from(JsString::from(el.background_color.as_str())),
        "foregroundcolor" => JsValue::from(JsString::from(el.foreground_color.as_str())),
        "hoverforegroundcolor" => JsValue::from(JsString::from(el.hover_foreground_color.as_str())),
        "value" => {
            if el.kind == WmpKind::Slider {
                JsValue::from(el.num_value)
            } else {
                JsValue::from(JsString::from(el.value.as_str()))
            }
        }
        "min" => JsValue::from(el.min),
        "max" => JsValue::from(el.max),
        "direction" => JsValue::from(JsString::from(el.direction.as_str())),
        "bordersize" => JsValue::from(el.border_size as f64),
        "down" => JsValue::from(el.down),
        "sticky" => JsValue::from(el.sticky),
        "fontface" => JsValue::from(JsString::from(el.font_face.as_str())),
        "fontsize" => JsValue::from(el.font_size as f64),
        "fontstyle" => JsValue::from(JsString::from(el.font_style.as_str())),
        "justification" => JsValue::from(JsString::from(el.justification.as_str())),
        "scrolling" => JsValue::from(el.scrolling),
        "wordwrap" => JsValue::from(el.word_wrap),
        "scrollingdelay" => JsValue::from(el.scrolling_delay as f64),
        "scrollingamount" => JsValue::from(el.scrolling_amount as f64),
        "textwidth" => JsValue::from(el.text_width as f64),
        "moving" => JsValue::from(el.moving),
        "alphablending" => JsValue::from(el.alpha_blending),
        "currenteffecttype" => JsValue::from(JsString::from(el.current_effect_type.as_str())),
        "currentpreset" => JsValue::from(el.current_preset),
        "fullscreen" => JsValue::from(el.fullscreen),
        "timerinterval" => JsValue::from(el.timer_interval as f64),
        "horizontalalignment" => JsValue::from(JsString::from(el.horizontal_alignment.as_str())),
        "verticalalignment" => JsValue::from(JsString::from(el.vertical_alignment.as_str())),
        "selecteditem" => JsValue::from(el.selected_item),
        "itemcount" => JsValue::from(el.items.len() as i32),
        _ => JsValue::undefined(),
    };
    Ok(res)
}

fn native_el_set(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let view_js_id = args.get_or_undefined(0).to_u32(ctx)? as usize;
    let elem_id = args.get_or_undefined(1).to_u32(ctx)? as usize;
    let prop = args
        .get_or_undefined(2)
        .to_string(ctx)?
        .to_std_string_lossy();
    let scalar = JsScalar::from_js(args.get_or_undefined(3), ctx);
    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };
    let eff = {
        let mut guard = slot.borrow_mut();
        match guard.as_mut() {
            Some(st) => apply_elem_prop_in_state(st, view_js_id, elem_id, &prop, &scalar),
            None => SetPropEffect::default(),
        }
    };
    // the script side already stored it
    let eff = SetPropEffect {
        set_expando: None,
        ..eff
    };
    finish_set_prop_effect(ctx, &slot, view_js_id, elem_id, &prop, eff);
    Ok(JsValue::undefined())
}

fn native_el_call(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let view_js_id = args.get_or_undefined(0).to_u32(ctx)? as usize;
    let elem_id = args.get_or_undefined(1).to_u32(ctx)? as usize;
    let method = args
        .get_or_undefined(2)
        .to_string(ctx)?
        .to_std_string_lossy();
    let a0 = JsScalar::from_js(args.get_or_undefined(3), ctx);
    let a1 = JsScalar::from_js(args.get_or_undefined(4), ctx);
    let a2 = JsScalar::from_js(args.get_or_undefined(5), ctx);

    let Some(slot) = get_slot(ctx) else {
        return Ok(JsValue::undefined());
    };

    let mut post_events: Vec<&'static str> = Vec::new();
    let ret: JsValue = {
        let mut guard = slot.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return Ok(JsValue::undefined());
        };
        let Some(view_key) = st.view_by_js_id(view_js_id).map(|v| v.key.clone()) else {
            return Ok(JsValue::undefined());
        };
        let view_id_str = st.open_views[&view_key].view_id.clone();

        match method.as_str() {
            "moveto" => {
                let tx = a0.as_f64() as f32;
                let ty = a1.as_f64() as f32;
                let ms = (a2.as_f64() as f32).max(0.0);
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    if ms <= 0.0 {
                        let dx = el.left != tx;
                        let dy = el.top != ty;
                        el.left = tx;
                        el.top = ty;
                        el.move_anim = None;
                        el.moving = false;
                        if dx {
                            post_events.push("left_onchange");
                        }
                        if dy {
                            post_events.push("top_onchange");
                        }
                        post_events.push("onendmove");
                    } else {
                        el.moving = true;
                        el.move_anim = Some(MoveAnim {
                            start_left: el.left,
                            start_top: el.top,
                            target_left: tx,
                            target_top: ty,
                            elapsed_ms: 0.0,
                            duration_ms: ms,
                        });
                    }
                }
                JsValue::undefined()
            }
            "alphablendto" => {
                let target = (a0.as_f64() as f32).clamp(0.0, 255.0);
                let ms = (a1.as_f64() as f32).max(0.0);
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    if ms <= 0.0 {
                        let changed = el.alpha_blend != target;
                        el.alpha_blend = target;
                        el.alpha_anim = None;
                        el.alpha_blending = false;
                        if changed {
                            post_events.push("alphablend_onchange");
                        }
                        post_events.push("onendalphablend");
                    } else {
                        el.alpha_blending = true;
                        el.alpha_anim = Some(AlphaAnim {
                            start_alpha: el.alpha_blend,
                            target_alpha: target,
                            elapsed_ms: 0.0,
                            duration_ms: ms,
                        });
                    }
                }
                JsValue::undefined()
            }
            "appenditem" => {
                let s = a0.as_string();
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    el.items.push(s);
                }
                JsValue::undefined()
            }
            "insertitem" => {
                let idx = (a0.as_f64().round() as isize).max(0) as usize;
                let s = a1.as_string();
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    let pos = idx.min(el.items.len());
                    el.items.insert(pos, s);
                }
                JsValue::undefined()
            }
            "deleteitem" => {
                let idx = a0.as_f64().round() as isize;
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    if idx >= 0 && (idx as usize) < el.items.len() {
                        el.items.remove(idx as usize);
                        if el.selected_item as usize >= el.items.len() {
                            el.selected_item = -1;
                        }
                    }
                }
                JsValue::undefined()
            }
            "deleteall" => {
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    el.items.clear();
                    el.selected_item = -1;
                }
                JsValue::undefined()
            }
            "getitem" => {
                let idx = a0.as_f64().round() as isize;
                let s = st
                    .open_views
                    .get(&view_key)
                    .and_then(|v| v.elements.get(elem_id))
                    .and_then(|el| {
                        if idx >= 0 {
                            el.items.get(idx as usize)
                        } else {
                            None
                        }
                    })
                    .map_or("", String::as_str);
                JsValue::from(JsString::from(s))
            }
            "setitem" => {
                let idx = a0.as_f64().round() as isize;
                let s = a1.as_string();
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    if idx >= 0 && (idx as usize) < el.items.len() {
                        el.items[idx as usize] = s;
                    }
                }
                JsValue::undefined()
            }
            "finditem" => {
                let start = (a0.as_f64().round() as isize).max(0) as usize;
                let needle = a1.as_string();
                let found = st
                    .open_views
                    .get(&view_key)
                    .and_then(|v| v.elements.get(elem_id))
                    .and_then(|el| {
                        if start >= el.items.len() {
                            return None;
                        }
                        el.items[start..]
                            .iter()
                            .position(|item| item == &needle)
                            .map(|off| (start + off) as i32)
                    })
                    .unwrap_or(-1);
                JsValue::from(found)
            }
            "next" => {
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    el.current_preset += 1;
                    post_events.push("currentpreset_onchange");
                }
                JsValue::undefined()
            }
            "previous" => {
                if let Some(el) = st
                    .open_views
                    .get_mut(&view_key)
                    .and_then(|v| v.elements.get_mut(elem_id))
                {
                    let next_val = (el.current_preset - 1).max(0);
                    if el.current_preset != next_val {
                        el.current_preset = next_val;
                        post_events.push("currentpreset_onchange");
                    }
                }
                JsValue::undefined()
            }
            "close" => {
                st.pending_view_ops.push(PendingViewOp::Close {
                    id: view_id_str,
                    quit: true,
                });
                JsValue::undefined()
            }
            "minimize" => {
                st.actions.push(WmpAction::Minimize);
                JsValue::undefined()
            }
            "returntomediacenter" | "returntomedia" => {
                st.actions.push(WmpAction::ReturnToDefaultSkin);
                JsValue::undefined()
            }
            _ => JsValue::undefined(),
        }
    };

    for ev in post_events {
        fire_handler(ctx, &slot, view_js_id, elem_id, ev);
    }
    Ok(ret)
}

fn init_context(slot: Rc<RefCell<Option<RuntimeState>>>) -> Context {
    let mut ctx = Context::default();
    let mut limits = RuntimeLimits::default();
    limits.set_loop_iteration_limit(1_000_000);
    limits.set_recursion_limit(256);
    ctx.set_runtime_limits(limits);
    ctx.insert_data(StateSlot(slot));

    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_host_get"),
        1,
        NativeFunction::from_fn_ptr(native_host_get),
    );
    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_host_set"),
        2,
        NativeFunction::from_fn_ptr(native_host_set),
    );
    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_host_call"),
        3,
        NativeFunction::from_fn_ptr(native_host_call),
    );
    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_el_get"),
        3,
        NativeFunction::from_fn_ptr(native_el_get),
    );
    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_el_set"),
        4,
        NativeFunction::from_fn_ptr(native_el_set),
    );
    let _ = ctx.register_global_builtin_callable(
        js_string!("__wmp_el_call"),
        6,
        NativeFunction::from_fn_ptr(native_el_call),
    );

    if let Err(err) = ctx.eval(Source::from_bytes(JS_PRELUDE)) {
        eprintln!("wmp_runtime: failed to evaluate JS prelude: {err}");
    }
    ctx
}

fn eval_player_watch(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_js_id: usize,
    expr: &str,
) -> WatchVal {
    if expr == "currentmedia" {
        let guard = slot.borrow();
        let s = guard.as_ref().map_or_else(String::new, |st| {
            format!("{}{}", st.player.source_url, st.player.title)
        });
        return WatchVal::Str(s);
    }
    let code = format!("player.{expr}");
    match call_global_fn(
        ctx,
        js_string!("__wmpEval"),
        &[
            JsValue::from(view_js_id as i32),
            JsValue::from(-1i32),
            JsValue::from(JsString::from(code.as_str())),
        ],
    ) {
        Ok(val) => JsScalar::from_js(&val, ctx).to_watch_val(),
        Err(_) => WatchVal::Undefined,
    }
}

fn poll_single_watch(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_key: &str,
    view_js_id: usize,
    watch_idx: usize,
) {
    let info = {
        let guard = slot.borrow();
        let Some(st) = guard.as_ref() else { return };
        let Some(view) = st.open_views.get(view_key) else {
            return;
        };
        let Some(w) = view.watches.get(watch_idx) else {
            return;
        };
        if w.dead {
            return;
        }
        if view.elements.get(w.elem_id).is_some_and(|e| e.dragging) {
            return;
        }
        (w.elem_id, w.prop.clone(), w.expr.clone(), w.mode, view.loading)
    };
    let (elem_id, prop, expr, mode, loading) = info;

    let scalar_opt: Option<JsScalar> = match mode {
        WatchMode::WmpProp => {
            let fixed = fix_numbers(&expr);
            match call_global_fn(
                ctx,
                js_string!("__wmpEvalWatch"),
                &[
                    JsValue::from(view_js_id as i32),
                    JsValue::from(JsString::from(fixed.as_str())),
                ],
            ) {
                Ok(val) => {
                    let valid = ctx
                        .global_object()
                        .get(js_string!("__wmpLastWatchValid"), ctx)
                        .ok()
                        .and_then(|v| v.as_boolean())
                        .unwrap_or(false);
                    if valid {
                        Some(JsScalar::from_js(&val, ctx))
                    } else {
                        None
                    }
                }
                Err(_) => {
                    if !loading {
                        let mut guard = slot.borrow_mut();
                        if let Some(w) = guard
                            .as_mut()
                            .and_then(|st| st.open_views.get_mut(view_key))
                            .and_then(|v| v.watches.get_mut(watch_idx))
                        {
                            w.dead = true;
                        }
                    }
                    None
                }
            }
        }
        WatchMode::WmpEnabled | WatchMode::WmpDisabled => {
            let name = expr.rsplit('.').next().unwrap_or("");
            let avail = {
                let guard = slot.borrow();
                guard.as_ref().is_some_and(|st| st.available(name))
            };
            let b = (mode == WatchMode::WmpEnabled) == avail;
            Some(JsScalar::Bool(b))
        }
    };

    if let Some(scalar) = scalar_opt {
        let eff = {
            let mut guard = slot.borrow_mut();
            match guard.as_mut() {
                Some(st) => apply_elem_prop_in_state(st, view_js_id, elem_id, &prop, &scalar),
                None => SetPropEffect::default(),
            }
        };
        finish_set_prop_effect(ctx, slot, view_js_id, elem_id, &prop, eff);
    }
}

fn apply_xml_attr(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_key: &str,
    view_js_id: usize,
    elem_id: usize,
    raw_k: &str,
    raw_v: &str,
) {
    static BINDING_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)^\s*(wmpprop|wmpenabled|wmpdisabled|jscript):([\s\S]*)$").unwrap());

    let k = raw_k.to_ascii_lowercase();
    let is_handler = k.starts_with("on") || k.ends_with("_onchange");

    if !is_handler {
        if let Some(cap) = BINDING_RE.captures(raw_v) {
            let mode_str = cap[1].to_ascii_lowercase();
            let expr = cap[2].trim().trim_end_matches(';').trim().to_string();
            if mode_str == "jscript" {
                let fixed = fix_numbers(&expr);
                if let Ok(val) = call_global_fn(
                    ctx,
                    js_string!("__wmpEval"),
                    &[
                        JsValue::from(view_js_id as i32),
                        JsValue::from(elem_id as i32),
                        JsValue::from(JsString::from(fixed.as_str())),
                    ],
                ) {
                    let scalar = JsScalar::from_js(&val, ctx);
                    let eff = {
                        let mut guard = slot.borrow_mut();
                        match guard.as_mut() {
                            Some(st) => {
                                apply_elem_prop_in_state(st, view_js_id, elem_id, &k, &scalar)
                            }
                            None => SetPropEffect::default(),
                        }
                    };
                    finish_set_prop_effect(ctx, slot, view_js_id, elem_id, &k, eff);
                }
                return;
            }
            let mode = match mode_str.as_str() {
                "wmpprop" => WatchMode::WmpProp,
                "wmpenabled" => WatchMode::WmpEnabled,
                _ => WatchMode::WmpDisabled,
            };
            let watch_idx = {
                let mut guard = slot.borrow_mut();
                let Some(view) = guard
                    .as_mut()
                    .and_then(|st| st.open_views.get_mut(view_key))
                else {
                    return;
                };
                if k == "value" && mode == WatchMode::WmpProp {
                    view.metas[elem_id].binding = Some(expr.clone());
                }
                let idx = view.watches.len();
                view.watches.push(PropWatch {
                    elem_id,
                    prop: k.clone(),
                    expr,
                    mode,
                    dead: false,
                });
                idx
            };
            poll_single_watch(ctx, slot, view_key, view_js_id, watch_idx);
            return;
        }
    }

    let scalar = JsScalar::Str(raw_v.to_string());
    let eff = {
        let mut guard = slot.borrow_mut();
        match guard.as_mut() {
            Some(st) => apply_elem_prop_in_state(st, view_js_id, elem_id, &k, &scalar),
            None => SetPropEffect::default(),
        }
    };
    finish_set_prop_effect(ctx, slot, view_js_id, elem_id, &k, eff);
}

fn build_node(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_key: &str,
    view_js_id: usize,
    node: &WmsNode,
    parent: Option<usize>,
) -> Option<usize> {
    let tag = node.tag.as_str();

    // the last duplicate wins
    let mut attr_map: HashMap<String, String> = HashMap::new();
    let mut attr_order: Vec<String> = Vec::new();
    for (k, v) in &node.attrs {
        let lk = k.to_ascii_lowercase();
        if !attr_map.contains_key(&lk) {
            attr_order.push(lk.clone());
        }
        attr_map.insert(lk, v.clone());
    }

    if matches!(tag, "player" | "equalizersettings" | "videosettings") {
        if let Some(id_val) = attr_map.get("id").filter(|s| !s.is_empty()) {
            let _ = call_global_fn(
                ctx,
                js_string!("__wmpRegisterSpecialId"),
                &[
                    JsValue::from(view_js_id as i32),
                    JsValue::from(JsString::from(id_val.as_str())),
                    JsValue::from(JsString::from(tag)),
                ],
            );
        }
        if tag == "player" {
            for k in &attr_order {
                if let Some(expr) = k.strip_suffix("_onchange") {
                    let code = attr_map[k].clone();
                    let last = eval_player_watch(ctx, slot, view_js_id, expr);
                    let mut guard = slot.borrow_mut();
                    if let Some(view) = guard
                        .as_mut()
                        .and_then(|st| st.open_views.get_mut(view_key))
                    {
                        view.player_watches.push(PlayerWatch {
                            expr: expr.to_string(),
                            code,
                            last,
                        });
                    }
                }
            }
        }
        return None;
    }

    let id_attr = attr_map.get("id").cloned().unwrap_or_default();
    let elem_id = {
        let mut guard = slot.borrow_mut();
        let st = guard.as_mut()?;
        let view = st.open_views.get_mut(view_key)?;
        let eid = view.elements.len();
        let mut el = WmpElemState::new(eid, parent, tag.to_string());
        if !id_attr.is_empty() {
            el.wmp_id = id_attr.clone();
        }
        let mut meta = ElemMeta::default();
        if let Some(pid) = parent {
            meta.prev_parent_w = Some(view.elements[pid].width);
            meta.prev_parent_h = Some(view.elements[pid].height);
            view.elements[pid].children.push(eid);
        }
        if el.kind == WmpKind::Video {
            view.video_ids.push(eid);
        }
        view.elements.push(el);
        view.metas.push(meta);
        if parent.is_none() {
            view.root_id = Some(eid);
        }
        eid
    };

    let _ = call_global_fn(
        ctx,
        js_string!("__wmpAddElem"),
        &[JsValue::from(view_js_id as i32), JsValue::from(elem_id as i32)],
    );

    if parent.is_none() {
        let _ = call_global_fn(
            ctx,
            js_string!("__wmpRegisterElemId"),
            &[
                JsValue::from(view_js_id as i32),
                JsValue::from(js_string!("view")),
                JsValue::from(elem_id as i32),
                JsValue::from(true),
            ],
        );
    }
    if !id_attr.is_empty() {
        let _ = call_global_fn(
            ctx,
            js_string!("__wmpRegisterElemId"),
            &[
                JsValue::from(view_js_id as i32),
                JsValue::from(JsString::from(id_attr.as_str())),
                JsValue::from(elem_id as i32),
                JsValue::from(false),
            ],
        );
    }

    let mut merged_order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, String> = HashMap::new();
    for (dk, dv) in defaults_for(tag) {
        let lk = dk.to_string();
        if !merged.contains_key(&lk) {
            merged_order.push(lk.clone());
        }
        merged.insert(lk, dv.to_string());
    }
    for k in attr_order {
        if k == "id" {
            continue;
        }
        if !merged.contains_key(&k) {
            merged_order.push(k.clone());
        }
        merged.insert(k.clone(), attr_map[&k].clone());
    }

    for k in merged_order {
        if let Some(v) = merged.get(&k) {
            apply_xml_attr(ctx, slot, view_key, view_js_id, elem_id, &k, v);
        }
    }

    // before the children, their scripts can read view.width
    {
        let mut guard = slot.borrow_mut();
        if let Some(st) = guard.as_mut() {
            st.update_implicit_size(view_key, elem_id);
        }
    }

    for child in &node.children {
        build_node(ctx, slot, view_key, view_js_id, child, Some(elem_id));
    }

    Some(elem_id)
}

fn poll_view(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_key: &str,
) {
    let (view_js_id, watch_count, pwatch_count) = {
        let guard = slot.borrow();
        let Some(view) = guard.as_ref().and_then(|st| st.open_views.get(view_key)) else {
            return;
        };
        (view.js_id, view.watches.len(), view.player_watches.len())
    };

    for idx in 0..watch_count {
        poll_single_watch(ctx, slot, view_key, view_js_id, idx);
    }

    for idx in 0..pwatch_count {
        let entry = {
            let guard = slot.borrow();
            guard
                .as_ref()
                .and_then(|st| st.open_views.get(view_key))
                .and_then(|v| v.player_watches.get(idx))
                .map(|pw| (pw.expr.clone(), pw.code.clone(), pw.last.clone()))
        };
        let Some((expr, code, last)) = entry else {
            continue;
        };
        let now = eval_player_watch(ctx, slot, view_js_id, &expr);
        if now != last {
            {
                let mut guard = slot.borrow_mut();
                if let Some(pw) = guard
                    .as_mut()
                    .and_then(|st| st.open_views.get_mut(view_key))
                    .and_then(|v| v.player_watches.get_mut(idx))
                {
                    pw.last = now;
                }
            }
            fire_js_code(ctx, slot, view_js_id, None, &code);
        }
    }

    let video_events: Option<(&'static str, Vec<usize>)> = {
        let mut guard = slot.borrow_mut();
        if let Some(st) = guard.as_mut() {
            let has_vid = st.player.can_video && !st.player.audio_only;
            if let Some(view) = st.open_views.get_mut(view_key) {
                if has_vid != view.had_video {
                    view.had_video = has_vid;
                    let ev = if has_vid { "onvideostart" } else { "onvideoend" };
                    Some((ev, view.video_ids.clone()))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some((ev, vids)) = video_events {
        for vid in vids {
            fire_handler(ctx, slot, view_js_id, vid, ev);
        }
    }
}

fn open_view_now(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    id: &str,
    promote_main: bool,
) {
    let key = id.to_ascii_lowercase();
    let setup = {
        let mut guard = slot.borrow_mut();
        let Some(st) = guard.as_mut() else { return };
        if st.open_views.contains_key(&key) {
            return;
        }
        let found = st
            .theme
            .views
            .iter()
            .enumerate()
            .find(|(i, v)| {
                let vk = if v.id.is_empty() {
                    format!("#{i}")
                } else {
                    v.id.to_ascii_lowercase()
                };
                vk == key
            })
            .map(|(_, v)| v.clone());
        let Some(view_def) = found else {
            return;
        };
        let w_attr = view_def
            .node
            .attr("width")
            .map_or(0.0, parse_wmp_number_str);
        let h_attr = view_def
            .node
            .attr("height")
            .map_or(0.0, parse_wmp_number_str);
        let has_bg = view_def
            .node
            .attr("backgroundimage")
            .is_some_and(|s| !s.is_empty());
        let sized = (w_attr > 0.0 && h_attr > 0.0) || has_bg;
        let to_main = sized
            && st.main_view_key.is_none()
            && (promote_main
                || st.reserved.is_empty()
                || key == st.reserved
                || st.primary_key.is_empty());

        let js_id = st.next_js_view_id;
        st.next_js_view_id += 1;
        let view_id = if view_def.id.is_empty() {
            key.clone()
        } else {
            view_def.id.clone()
        };
        let inst = ViewInstance::new(js_id, key.clone(), view_id.clone(), sized);
        st.open_views.insert(key.clone(), inst);
        st.open_order.push(key.clone());
        if st.primary_key.is_empty() {
            st.primary_key = key.clone();
        }
        if to_main {
            st.main_view_key = Some(key.clone());
        }
        Some((js_id, view_id, view_def.node, view_def.script))
    };

    let Some((js_id, view_id, node, script)) = setup else {
        return;
    };

    let _ = call_global_fn(
        ctx,
        js_string!("__wmpCreateView"),
        &[
            JsValue::from(js_id as i32),
            JsValue::from(JsString::from(key.as_str())),
            JsValue::from(JsString::from(view_id.as_str())),
        ],
    );
    let fixed_script = fix_numbers(&script);
    let _ = call_global_fn(
        ctx,
        js_string!("__wmpCompileView"),
        &[
            JsValue::from(js_id as i32),
            JsValue::from(JsString::from(fixed_script.as_str())),
        ],
    );

    let root = build_node(ctx, slot, &key, js_id, &node, None);
    let Some(root_id) = root else {
        return;
    };

    {
        let mut guard = slot.borrow_mut();
        if let Some(view) = guard.as_mut().and_then(|st| st.open_views.get_mut(&key)) {
            view.loading = false;
        }
    }

    poll_view(ctx, slot, &key);
    fire_handler(ctx, slot, js_id, root_id, "onload");
}

fn close_view_now(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    id: &str,
    quit: bool,
) {
    let key = id.to_ascii_lowercase();
    let info = {
        let guard = slot.borrow();
        guard
            .as_ref()
            .and_then(|st| st.open_views.get(&key))
            .map(|v| (v.js_id, v.root_id))
    };
    let Some((js_id, root_id)) = info else {
        return;
    };

    if let Some(rid) = root_id {
        fire_handler(ctx, slot, js_id, rid, "onclose");
    }

    {
        let mut guard = slot.borrow_mut();
        if let Some(st) = guard.as_mut() {
            let was_main = st.main_view_key.as_deref() == Some(key.as_str());
            let was_primary = st.primary_key == key;
            st.open_views.remove(&key);
            st.open_order.retain(|k| k != &key);
            if was_main {
                st.main_view_key = None;
            }
            if quit && (was_main || was_primary) {
                st.actions.push(WmpAction::CloseApp);
            }
        }
    }

    let _ = call_global_fn(
        ctx,
        js_string!("__wmpDestroyView"),
        &[JsValue::from(js_id as i32)],
    );
}

fn flush_pending_view_ops(ctx: &mut Context, slot: &Rc<RefCell<Option<RuntimeState>>>) {
    for _ in 0..MAX_VIEW_OP_FLUSH {
        let ops = {
            let mut guard = slot.borrow_mut();
            let Some(st) = guard.as_mut() else { break };
            if st.pending_view_ops.is_empty() {
                break;
            }
            std::mem::take(&mut st.pending_view_ops)
        };
        for op in ops {
            match op {
                PendingViewOp::Open { id, promote_main } => {
                    open_view_now(ctx, slot, &id, promote_main);
                }
                PendingViewOp::Close { id, quit } => {
                    close_view_now(ctx, slot, &id, quit);
                }
                PendingViewOp::Switch { from_key, to_id } => {
                    let to_key = to_id.to_ascii_lowercase();
                    let switch_info = {
                        let mut guard = slot.borrow_mut();
                        if let Some(st) = guard.as_mut() {
                            let target_exists = st.theme.views.iter().enumerate().any(|(i, v)| {
                                let vk = if v.id.is_empty() {
                                    format!("#{i}")
                                } else {
                                    v.id.to_ascii_lowercase()
                                };
                                vk == to_key
                            });
                            if target_exists {
                                let was_main =
                                    st.main_view_key.as_deref() == Some(from_key.as_str());
                                if st.primary_key == from_key {
                                    st.primary_key = to_key.clone();
                                }
                                Some(was_main)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(was_main) = switch_info {
                        close_view_now(ctx, slot, &from_key, false);
                        open_view_now(ctx, slot, &to_id, was_main);
                    }
                }
            }
        }
    }
}

fn click_elem_in_view(
    ctx: &mut Context,
    slot: &Rc<RefCell<Option<RuntimeState>>>,
    view_key: &str,
    elem_id: usize,
) {
    let prep = {
        let mut guard = slot.borrow_mut();
        let Some(st) = guard.as_mut() else { return };
        let Some(view) = st.open_views.get(view_key) else {
            return;
        };
        let Some(el) = view.elements.get(elem_id) else {
            return;
        };
        if !el.enabled {
            return;
        }
        let js_id = view.js_id;
        let tag = el.tag.clone();
        let view_id = view.view_id.clone();
        let sticky = el.sticky;
        st.run_predefined_action(&tag, &view_id);
        let mut toggled_down = false;
        if sticky {
            if let Some(el_mut) = st
                .open_views
                .get_mut(view_key)
                .and_then(|v| v.elements.get_mut(elem_id))
            {
                el_mut.down = !el_mut.down;
                toggled_down = true;
            }
        }
        (js_id, toggled_down)
    };
    let (js_id, toggled_down) = prep;
    if toggled_down {
        fire_handler(ctx, slot, js_id, elem_id, "down_onchange");
    }
    fire_handler(ctx, slot, js_id, elem_id, "onclick");
}

pub struct WmpRuntime {
    ctx: Context,
    state: RuntimeState,
    slot: Rc<RefCell<Option<RuntimeState>>>,
}

impl WmpRuntime {
    pub fn load(theme: WmpTheme, prefs: HashMap<String, String>) -> Self {
        let first_view_id = theme.views.first().map(|v| {
            if v.id.is_empty() {
                "#0".to_string()
            } else {
                v.id.clone()
            }
        });
        let slot = Rc::new(RefCell::new(None));
        let ctx = init_context(slot.clone());
        let state = RuntimeState::new(theme, prefs);
        let mut rt = Self { ctx, state, slot };
        if let Some(vid) = first_view_id {
            rt.with_js(|ctx, slot| {
                open_view_now(ctx, slot, &vid, false);
                flush_pending_view_ops(ctx, slot);
            });
        }
        rt
    }

    /// scripts reach the state through the slot, put back even on a panic
    fn with_js<R>(
        &mut self,
        f: impl FnOnce(&mut Context, &Rc<RefCell<Option<RuntimeState>>>) -> R,
    ) -> R {
        struct Restore<'a> {
            dst: &'a mut RuntimeState,
            slot: Rc<RefCell<Option<RuntimeState>>>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                if let Some(st) = self.slot.borrow_mut().take() {
                    *self.dst = st;
                }
            }
        }
        let moved = std::mem::take(&mut self.state);
        *self.slot.borrow_mut() = Some(moved);
        let guard = Restore {
            dst: &mut self.state,
            slot: self.slot.clone(),
        };
        let out = f(&mut self.ctx, &guard.slot);
        drop(guard);
        out
    }

    fn drain_actions(&mut self) -> Vec<WmpAction> {
        std::mem::take(&mut self.state.actions)
    }

    pub fn take_actions(&mut self) -> Vec<WmpAction> {
        self.drain_actions()
    }

    pub fn tick(&mut self, dt_secs: f32, player: &WmpPlayerSnapshot) -> Vec<WmpAction> {
        let dt = dt_secs.max(0.0);
        let dt_ms = dt * 1000.0;
        self.state.player = player.clone();

        self.with_js(|ctx, slot| {
            let anim_events: Vec<(usize, usize, &'static str)> = {
                let mut evs = Vec::new();
                let mut guard = slot.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    let keys = st.open_order.clone();
                    for key in keys {
                        let Some(view) = st.open_views.get_mut(&key) else {
                            continue;
                        };
                        let js_id = view.js_id;
                        for idx in 0..view.elements.len() {
                            let el = &mut view.elements[idx];
                            if let Some(mut anim) = el.move_anim {
                                anim.elapsed_ms += dt_ms;
                                let t = if anim.duration_ms > 0.0 {
                                    (anim.elapsed_ms / anim.duration_ms).clamp(0.0, 1.0)
                                } else {
                                    1.0
                                };
                                el.left = anim.start_left + (anim.target_left - anim.start_left) * t;
                                el.top = anim.start_top + (anim.target_top - anim.start_top) * t;
                                if anim.elapsed_ms >= anim.duration_ms - 1e-4 {
                                    el.left = anim.target_left;
                                    el.top = anim.target_top;
                                    el.move_anim = None;
                                    el.moving = false;
                                    evs.push((js_id, idx, "onendmove"));
                                } else {
                                    el.move_anim = Some(anim);
                                }
                            }
                            if let Some(mut anim) = el.alpha_anim {
                                anim.elapsed_ms += dt_ms;
                                let t = if anim.duration_ms > 0.0 {
                                    (anim.elapsed_ms / anim.duration_ms).clamp(0.0, 1.0)
                                } else {
                                    1.0
                                };
                                el.alpha_blend =
                                    (anim.start_alpha + (anim.target_alpha - anim.start_alpha) * t)
                                        .clamp(0.0, 255.0);
                                if anim.elapsed_ms >= anim.duration_ms - 1e-4 {
                                    el.alpha_blend = anim.target_alpha;
                                    el.alpha_anim = None;
                                    el.alpha_blending = false;
                                    evs.push((js_id, idx, "onendalphablend"));
                                } else {
                                    el.alpha_anim = Some(anim);
                                }
                            }
                        }
                    }
                }
                evs
            };
            for (js_id, eid, ev) in anim_events {
                fire_handler(ctx, slot, js_id, eid, ev);
            }

            let should_poll = {
                let mut guard = slot.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    st.poll_accum += dt;
                    if st.poll_accum >= POLL_INTERVAL_SECS - 1e-6 {
                        st.poll_accum %= POLL_INTERVAL_SECS;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if should_poll {
                let keys = {
                    let guard = slot.borrow();
                    guard
                        .as_ref()
                        .map(|st| st.open_order.clone())
                        .unwrap_or_default()
                };
                for key in keys {
                    poll_view(ctx, slot, &key);
                }
            }

            let timer_fires: Vec<(usize, usize)> = {
                let mut fires = Vec::new();
                let mut guard = slot.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    let keys = st.open_order.clone();
                    for key in keys {
                        let Some(view) = st.open_views.get_mut(&key) else {
                            continue;
                        };
                        let Some(rid) = view.root_id else { continue };
                        let interval_ms = view.elements[rid].timer_interval;
                        let has_ontimer = view.metas[rid]
                            .handlers
                            .get("ontimer")
                            .is_some_and(|c| !c.is_empty());
                        if interval_ms > 0.0 && has_ontimer {
                            let interval_s = interval_ms.max(50.0) / 1000.0;
                            view.timer_accum += dt;
                            if view.timer_accum >= interval_s - 1e-6 {
                                view.timer_accum %= interval_s;
                                fires.push((view.js_id, rid));
                            }
                        } else {
                            view.timer_accum = 0.0;
                        }
                    }
                }
                fires
            };
            for (js_id, rid) in timer_fires {
                fire_handler(ctx, slot, js_id, rid, "ontimer");
            }

            flush_pending_view_ops(ctx, slot);

            {
                let mut guard = slot.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    if st.effects_dirty {
                        st.effects_debounce -= dt;
                        if st.effects_debounce <= 1e-6 {
                            st.effects_dirty = false;
                            st.effects_debounce = 0.0;
                            let bass = if st.enhanced {
                                st.tru_bass / 100.0 * 9.0
                            } else {
                                0.0
                            };
                            let mut eq = st.eq_gains;
                            eq[0] += bass;
                            eq[1] += bass;
                            eq[2] += bass / 2.0;
                            let width = if st.enhanced {
                                1.0 + st.wow / 100.0 * 1.5
                            } else {
                                1.0
                            };
                            let balance = st.balance;
                            st.actions.push(WmpAction::SetAudioEffects {
                                eq,
                                balance,
                                width,
                            });
                        }
                    }
                }
            }
        });

        self.drain_actions()
    }

    pub fn on_hover(&mut self, elem_id: usize, hovered: bool) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let js_id = {
            let Some(view) = self.state.open_views.get_mut(&view_key) else {
                return Vec::new();
            };
            let Some(el) = view.elements.get_mut(elem_id) else {
                return Vec::new();
            };
            if el.hover == hovered {
                return Vec::new();
            }
            el.hover = hovered;
            view.js_id
        };
        let ev = if hovered { "onmouseover" } else { "onmouseout" };
        self.with_js(|ctx, slot| {
            fire_handler(ctx, slot, js_id, elem_id, ev);
            flush_pending_view_ops(ctx, slot);
        });
        self.drain_actions()
    }

    pub fn on_press(&mut self, elem_id: usize, pressed: bool) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let js_id = {
            let Some(view) = self.state.open_views.get_mut(&view_key) else {
                return Vec::new();
            };
            let Some(el) = view.elements.get_mut(elem_id) else {
                return Vec::new();
            };
            if el.pressed == pressed {
                return Vec::new();
            }
            el.pressed = pressed;
            view.js_id
        };
        let ev = if pressed { "onmousedown" } else { "onmouseup" };
        self.with_js(|ctx, slot| {
            fire_handler(ctx, slot, js_id, elem_id, ev);
            flush_pending_view_ops(ctx, slot);
        });
        self.drain_actions()
    }

    pub fn on_click(&mut self, elem_id: usize) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        self.with_js(|ctx, slot| {
            click_elem_in_view(ctx, slot, &view_key, elem_id);
            flush_pending_view_ops(ctx, slot);
        });
        self.drain_actions()
    }

    pub fn on_double_click(&mut self, elem_id: usize) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let js_id = {
            let Some(view) = self.state.open_views.get(&view_key) else {
                return Vec::new();
            };
            let Some(el) = view.elements.get(elem_id) else {
                return Vec::new();
            };
            if !el.enabled {
                return Vec::new();
            }
            view.js_id
        };
        self.with_js(|ctx, slot| {
            fire_handler(ctx, slot, js_id, elem_id, "ondblclick");
            flush_pending_view_ops(ctx, slot);
        });
        self.drain_actions()
    }

    /// seeks only at the end of the drag, the rest changes live
    pub fn on_slider_change(&mut self, elem_id: usize, value: f64, is_final: bool) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let info = {
            let Some(view) = self.state.open_views.get_mut(&view_key) else {
                return Vec::new();
            };
            let Some(el) = view.elements.get_mut(elem_id) else {
                return Vec::new();
            };
            if !el.enabled {
                return Vec::new();
            }
            let started_drag = !el.dragging;
            if started_drag {
                el.dragging = true;
            }
            let val_changed = el.num_value != value;
            el.num_value = value;
            el.value = format_num(value);
            let binding = view.metas[elem_id].binding.clone();
            (view.js_id, started_drag, val_changed, binding)
        };
        let (js_id, started_drag, val_changed, binding) = info;

        self.with_js(|ctx, slot| {
            if started_drag {
                fire_handler(ctx, slot, js_id, elem_id, "ondragbegin");
            }
            if val_changed {
                fire_handler(ctx, slot, js_id, elem_id, "value_onchange");
            }
            if let Some(expr) = binding {
                let is_seek = expr.to_ascii_lowercase().contains("currentposition");
                if is_final || !is_seek {
                    let assign = format!("{expr} = {}", if value.is_finite() { value } else { 0.0 });
                    fire_js_code(ctx, slot, js_id, None, &assign);
                }
            }
            if is_final {
                {
                    let mut guard = slot.borrow_mut();
                    if let Some(el) = guard
                        .as_mut()
                        .and_then(|st| st.open_views.get_mut(&view_key))
                        .and_then(|v| v.elements.get_mut(elem_id))
                    {
                        el.dragging = false;
                    }
                }
                fire_handler(ctx, slot, js_id, elem_id, "ondragend");
                fire_handler(ctx, slot, js_id, elem_id, "onclick");
            }
            flush_pending_view_ops(ctx, slot);
        });

        self.drain_actions()
    }

    /// the pixel color of the mapping image picks the button
    pub fn on_group_pointer(
        &mut self,
        group_id: usize,
        local_x: f32,
        local_y: f32,
        pressed: Option<bool>,
        released: bool,
    ) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };

        let (js_id, hit_now) = {
            let (js_id, map_file, group_w, group_h, children) = {
                let Some(view) = self.state.open_views.get(&view_key) else {
                    return Vec::new();
                };
                let Some(g) = view.elements.get(group_id) else {
                    return Vec::new();
                };
                if g.kind != WmpKind::Group || !g.visible || !g.enabled {
                    return Vec::new();
                }
                (
                    view.js_id,
                    self.state.resolve_file(&g.mapping_image),
                    g.width,
                    g.height,
                    g.children.clone(),
                )
            };

            let in_bounds = local_x >= 0.0
                && local_y >= 0.0
                && (group_w <= 0.0 || local_x < group_w)
                && (group_h <= 0.0 || local_y < group_h);

            let pixel = if in_bounds {
                if let Some(path) = map_file {
                    self.state
                        .wmp_pixel(&path, local_x.floor() as i32, local_y.floor() as i32)
                } else {
                    -1
                }
            } else {
                -1
            };

            let hit = if pixel >= 0 {
                let view = &self.state.open_views[&view_key];
                children.iter().rev().copied().find(|&cid| {
                    let k = &view.elements[cid];
                    k.kind == WmpKind::GroupItem
                        && k.visible
                        && k.enabled
                        && same_color(&k.mapping_color, pixel)
                })
            } else {
                None
            };
            (js_id, hit)
        };

        let (old_hover, new_hover) = {
            let view = self.state.open_views.get_mut(&view_key).unwrap();
            let old = view.metas[group_id].group_hit;
            if old != hit_now {
                if let Some(o) = old {
                    view.elements[o].hover = false;
                }
                view.metas[group_id].group_hit = hit_now;
                if let Some(n) = hit_now {
                    view.elements[n].hover = true;
                }
                (old, hit_now)
            } else {
                (None, None)
            }
        };

        let mut click_target: Option<usize> = None;
        let mut mouse_down_target: Option<usize> = None;
        let mut mouse_up_target: Option<usize> = None;

        {
            let view = self.state.open_views.get_mut(&view_key).unwrap();
            if pressed == Some(true) {
                if let Some(k) = hit_now {
                    view.elements[k].pressed = true;
                    view.metas[group_id].group_pressed = Some(k);
                    mouse_down_target = Some(k);
                }
            }
            if released || pressed == Some(false) {
                let prev_pressed = view.metas[group_id].group_pressed.take();
                let target = prev_pressed.or_else(|| {
                    if released {
                        hit_now.filter(|&k| view.elements[k].pressed)
                    } else {
                        None
                    }
                });
                if let Some(k) = target {
                    view.elements[k].pressed = false;
                    mouse_up_target = Some(k);
                    if released && hit_now == Some(k) {
                        click_target = Some(k);
                    }
                }
            }
        }

        self.with_js(|ctx, slot| {
            if let Some(o) = old_hover {
                fire_handler(ctx, slot, js_id, o, "onmouseout");
            }
            if let Some(n) = new_hover {
                fire_handler(ctx, slot, js_id, n, "onmouseover");
            }
            if let Some(k) = mouse_down_target {
                fire_handler(ctx, slot, js_id, k, "onmousedown");
            }
            if let Some(k) = mouse_up_target {
                fire_handler(ctx, slot, js_id, k, "onmouseup");
            }
            if let Some(k) = click_target {
                click_elem_in_view(ctx, slot, &view_key, k);
            }
            flush_pending_view_ops(ctx, slot);
        });

        self.drain_actions()
    }

    pub fn on_resize(&mut self, width: f32, height: f32) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let fire_info = {
            let Some(view) = self.state.open_views.get_mut(&view_key) else {
                return Vec::new();
            };
            let Some(rid) = view.root_id else {
                return Vec::new();
            };
            let min_w = view.metas[rid].min_width;
            let min_h = view.metas[rid].min_height;
            let mut changed = false;
            if width > 0.0 {
                let nw = width.max(min_w);
                if (view.elements[rid].width - nw).abs() > 1e-3 {
                    view.elements[rid].width = nw;
                    view.metas[rid].explicit_width = true;
                    changed = true;
                }
            }
            if height > 0.0 {
                let nh = height.max(min_h);
                if (view.elements[rid].height - nh).abs() > 1e-3 {
                    view.elements[rid].height = nh;
                    view.metas[rid].explicit_height = true;
                    changed = true;
                }
            }
            if changed {
                view.propagate_follow(rid);
                Some((view.js_id, rid))
            } else {
                None
            }
        };

        if let Some((js_id, rid)) = fire_info {
            self.with_js(|ctx, slot| {
                fire_handler(ctx, slot, js_id, rid, "onresize");
                flush_pending_view_ops(ctx, slot);
            });
        }
        self.drain_actions()
    }

    pub fn on_listbox_select(&mut self, elem_id: usize, index: i32) -> Vec<WmpAction> {
        let Some(view_key) = self.state.main_view_key_effective() else {
            return Vec::new();
        };
        let js_id = {
            let Some(view) = self.state.open_views.get_mut(&view_key) else {
                return Vec::new();
            };
            let Some(el) = view.elements.get_mut(elem_id) else {
                return Vec::new();
            };
            if el.selected_item == index {
                return Vec::new();
            }
            el.selected_item = index;
            view.js_id
        };
        self.with_js(|ctx, slot| {
            fire_handler(ctx, slot, js_id, elem_id, "selecteditem_onchange");
            flush_pending_view_ops(ctx, slot);
        });
        self.drain_actions()
    }

    pub fn on_playlist_activate(&mut self, index: usize) -> Vec<WmpAction> {
        vec![WmpAction::PlayAt(index)]
    }

    pub fn set_text_width(&mut self, elem_id: usize, width: f32) {
        if let Some(view_key) = self.state.main_view_key_effective() {
            if let Some(el) = self
                .state
                .open_views
                .get_mut(&view_key)
                .and_then(|v| v.elements.get_mut(elem_id))
            {
                el.text_width = width;
            }
        }
    }

    pub fn wmp_pixel(&mut self, path: &str, x: i32, y: i32) -> i32 {
        self.state.wmp_pixel(path, x, y)
    }

    pub fn image_dimensions(&mut self, name: &str) -> Option<(f32, f32)> {
        self.state.image_dims(name)
    }

    pub fn main_view_size(&self) -> (f32, f32) {
        let Some(view) = self.state.main_view() else {
            return (0.0, 0.0);
        };
        let Some(rid) = view.root_id else {
            return (0.0, 0.0);
        };
        let root = &view.elements[rid];
        (root.width, root.height)
    }

    pub fn main_view_min_size(&self) -> (f32, f32) {
        let Some(view) = self.state.main_view() else {
            return (0.0, 0.0);
        };
        let Some(rid) = view.root_id else {
            return (0.0, 0.0);
        };
        let meta = &view.metas[rid];
        (meta.min_width, meta.min_height)
    }

    pub fn is_resizable(&self) -> bool {
        self.state
            .main_view()
            .and_then(|v| v.root_id.map(|rid| v.metas[rid].resizable))
            .unwrap_or(false)
    }

    pub fn current_view_id(&self) -> Option<&str> {
        self.state.main_view().map(|v| v.view_id.as_str())
    }

    pub fn elements(&self) -> &[WmpElemState] {
        self.state
            .main_view()
            .map_or(&[], |v| v.elements.as_slice())
    }

    pub fn root_id(&self) -> Option<usize> {
        self.state.main_view().and_then(|v| v.root_id)
    }

    pub fn element(&self, elem_id: usize) -> Option<&WmpElemState> {
        self.elements().get(elem_id)
    }

    pub fn element_by_wmp_id(&self, wmp_id: &str) -> Option<&WmpElemState> {
        self.elements()
            .iter()
            .find(|e| e.wmp_id.eq_ignore_ascii_case(wmp_id))
    }

    pub fn group_hit(&self, group_id: usize) -> Option<usize> {
        self.state
            .main_view()
            .and_then(|v| v.metas.get(group_id))
            .and_then(|m| m.group_hit)
    }

    pub fn abs_position(&self, elem_id: usize) -> (f32, f32) {
        self.state
            .main_view()
            .map_or((0.0, 0.0), |v| v.abs_position(elem_id))
    }

    /// names come with windows folders and any letter case
    pub fn resolve_file(&self, name: &str) -> Option<String> {
        self.state.resolve_file(name)
    }

    /// hex without #, magenta when the skin names none
    pub fn effective_keys(&self, elem_id: usize) -> Vec<String> {
        let Some(view) = self.state.main_view() else {
            return Vec::new();
        };
        let Some(el) = view.elements.get(elem_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut push_color = |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                return;
            }
            let h = hex_clean(trimmed);
            if !h.is_empty() && seen.insert(h.clone()) {
                out.push(h);
            }
        };

        if el.transparency_color.is_empty() {
            push_color("#ff00ff");
        } else {
            push_color(&el.transparency_color);
        }
        if el.kind == WmpKind::Container {
            push_color(&el.clipping_color);
        }
        if let Some(rid) = view.root_id {
            if rid != elem_id {
                push_color(&view.elements[rid].transparency_color);
            }
        }
        out
    }

    pub fn current_button_image(&self, elem_id: usize) -> String {
        let Some(el) = self.element(elem_id) else {
            return String::new();
        };
        if !el.enabled && !el.disabled_image.is_empty() {
            el.disabled_image.clone()
        } else if (el.pressed && el.hover) || el.down {
            if el.hover && !el.hover_down_image.is_empty() {
                el.hover_down_image.clone()
            } else if !el.down_image.is_empty() {
                el.down_image.clone()
            } else {
                el.image.clone()
            }
        } else if el.hover && !el.hover_image.is_empty() {
            el.hover_image.clone()
        } else {
            el.image.clone()
        }
    }

    /// image, mapping image, mapping color, no overlay when the first is empty
    pub fn current_group_item_image(&self, elem_id: usize) -> (String, String, String) {
        let Some(view) = self.state.main_view() else {
            return (String::new(), String::new(), String::new());
        };
        let Some(el) = view.elements.get(elem_id) else {
            return (String::new(), String::new(), String::new());
        };
        let Some(pid) = el.parent else {
            return (String::new(), String::new(), String::new());
        };
        let Some(g) = view.elements.get(pid) else {
            return (String::new(), String::new(), String::new());
        };
        let img = if !el.enabled {
            &g.disabled_image
        } else if el.pressed || el.down {
            if el.hover && !g.hover_down_image.is_empty() {
                &g.hover_down_image
            } else {
                &g.down_image
            }
        } else if el.hover {
            &g.hover_image
        } else {
            ""
        };
        (
            img.to_string(),
            g.mapping_image.clone(),
            el.mapping_color.clone(),
        )
    }

    pub fn current_slider_thumb_image(&self, elem_id: usize) -> String {
        let Some(el) = self.element(elem_id) else {
            return String::new();
        };
        if !el.enabled && !el.thumb_disabled_image.is_empty() {
            el.thumb_disabled_image.clone()
        } else if el.dragging && !el.thumb_down_image.is_empty() {
            el.thumb_down_image.clone()
        } else if el.hover && !el.thumb_hover_image.is_empty() {
            el.thumb_hover_image.clone()
        } else {
            el.thumb_image.clone()
        }
    }

    pub fn video_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let view = self.state.main_view()?;
        for &vid in &view.video_ids {
            let el = view.elements.get(vid)?;
            if el.width <= 0.0 || el.height <= 0.0 || !view.is_effectively_visible(vid) {
                continue;
            }
            let (x, y) = view.abs_position(vid);
            return Some((x, y, el.width, el.height));
        }
        None
    }

    pub fn dir(&self) -> &str {
        &self.state.theme.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skins::{WmpView, parse_wms};
    use image::Rgba;
    use std::fs;

    fn make_theme_from_wms(wms: &str, scripts: &[(&str, &str)], dir: &str, files: Vec<String>) -> WmpTheme {
        let root = parse_wms(wms);
        let theme_node = root.find("theme").expect("missing <theme>");
        let mut views = Vec::new();
        for child in &theme_node.children {
            if child.tag != "view" {
                continue;
            }
            let id = child.attr("id").unwrap_or("").to_string();
            let script = scripts
                .iter()
                .find(|(vid, _)| vid.eq_ignore_ascii_case(&id))
                .map(|(_, s)| fix_numbers(s))
                .unwrap_or_default();
            views.push(WmpView {
                id,
                node: child.clone(),
                script,
            });
        }
        WmpTheme {
            dir: dir.to_string(),
            views,
            files,
        }
    }

    #[test]
    fn endless_scripts_are_stopped() {
        for body in ["function f(){ return f() + 1; } f();", "while (true) {}"] {
            let wms = format!(
                r#"<theme><view id="v" width="10" height="10" onload="jscript:{body}"><text id="t" value="ok" /></view></theme>"#
            );
            let mut rt = WmpRuntime::load(make_theme_from_wms(&wms, &[], "", Vec::new()), HashMap::new());
            rt.tick(0.1, &WmpPlayerSnapshot::default());
            assert_eq!(rt.element_by_wmp_id("t").unwrap().value, "ok");
        }
    }

    #[test]
    fn onload_onclick_play_wmpprop_polling_and_moveto() {
        let wms = r#"
        <theme id="TestSkin">
            <view id="mainView" width="320" height="200" onload="jscript:onViewLoad();" timerInterval="100" ontimer="jscript:onTick();">
                <player id="myPlayer" playState_onchange="jscript:stateChanges = stateChanges + 1; stateLabel.value = 'state:' + player.playState;" />
                <text id="titleText" left="10" top="10" value="wmpprop:player.currentMedia.name" />
                <text id="stateLabel" left="10" top="30" value="init" />
                <text id="tickLabel" left="10" top="50" value="0" />
                <playbutton id="playBtn" left="10" top="80" width="40" height="40" image="play.bmp" hoverImage="play_h.bmp" disabledImage="play_d.bmp" />
                <button id="moveBtn" left="0" top="0" width="20" height="20" sticky="true"
                        onclick="jscript:playIt(); moveBtn.moveTo(100, 50, 200);"
                        onendmove="jscript:stateLabel.value = 'arrived';" />
                <seekslider id="seek" left="10" top="140" width="200" height="12" />
                <volumeslider id="vol" left="10" top="160" width="100" height="12" />
                <video id="vid" left="200" top="10" width="100" height="80" visible="true" />
            </view>
        </theme>
        "#;
        let script = r#"
            var stateChanges = 0;
            var ticks = 0;
            function onViewLoad() {
                var saved = theme.loadPreference("greeting");
                stateLabel.value = "loaded:" + saved + ":" + psPlaying;
                theme.savePreference("seen", "yes");
            }
            function playIt() {
                player.controls.play();
            }
            function onTick() {
                ticks = ticks + 1;
                tickLabel.value = String(ticks);
            }
        "#;

        let theme = make_theme_from_wms(wms, &[("mainView", script)], "", vec![]);
        let mut prefs = HashMap::new();
        prefs.insert("greeting".to_string(), "hi".to_string());

        let mut rt = WmpRuntime::load(theme, prefs);

        assert_eq!(rt.main_view_size(), (320.0, 200.0));
        assert_eq!(rt.video_rect(), Some((200.0, 10.0, 100.0, 80.0)));

        assert_eq!(
            rt.element_by_wmp_id("stateLabel").unwrap().value,
            "loaded:hi:3"
        );
        let init_actions = rt.take_actions();
        assert!(init_actions.contains(&WmpAction::SavePref {
            key: "seen".into(),
            value: "yes".into(),
        }));

        let play_id = rt.element_by_wmp_id("playBtn").unwrap().id;
        assert!(!rt.element(play_id).unwrap().enabled);
        assert_eq!(rt.current_button_image(play_id), "play_d.bmp");

        let move_id = rt.element_by_wmp_id("moveBtn").unwrap().id;
        let click_actions = rt.on_click(move_id);
        assert!(click_actions.contains(&WmpAction::Play));
        assert!(rt.element(move_id).unwrap().down);
        assert!(rt.element(move_id).unwrap().moving);

        let playing = WmpPlayerSnapshot {
            title: "Sandstorm".into(),
            artist: "Darude".into(),
            album: "Before the Storm".into(),
            source_url: "https://example.com/song.mp3".into(),
            duration: 225.0,
            position: 42.0,
            idle: false,
            paused: false,
            buffering: false,
            volume: 75.0,
            muted: false,
            speed: 1.0,
            can_video: true,
            audio_only: false,
            queue: Arc::new(vec![Track {
                title: "Sandstorm".into(),
                artist: "Darude".into(),
                album: "Before the Storm".into(),
                duration: 225.0,
                url: "https://example.com/song.mp3".into(),
                ..Default::default()
            }]),
            queue_index: 0,
        };

        rt.tick(0.10, &playing);

        let m = rt.element(move_id).unwrap();
        assert!((m.left - 50.0).abs() < 0.01);
        assert!((m.top - 25.0).abs() < 0.01);
        assert!(m.moving);

        assert_eq!(
            rt.element_by_wmp_id("titleText").unwrap().value,
            "Sandstorm"
        );
        let seek = rt.element_by_wmp_id("seek").unwrap();
        assert_eq!(seek.max, 225.0);
        assert_eq!(seek.num_value, 42.0);
        let vol = rt.element_by_wmp_id("vol").unwrap();
        assert_eq!(vol.num_value, 75.0);
        assert_eq!(rt.element_by_wmp_id("stateLabel").unwrap().value, "state:3");
        assert_eq!(rt.element_by_wmp_id("tickLabel").unwrap().value, "1");

        rt.tick(0.10, &playing);
        let m = rt.element(move_id).unwrap();
        assert_eq!(m.left, 100.0);
        assert_eq!(m.top, 50.0);
        assert!(!m.moving);
        assert_eq!(rt.element_by_wmp_id("stateLabel").unwrap().value, "arrived");

        let seek_id = rt.element_by_wmp_id("seek").unwrap().id;
        let mid_seek = rt.on_slider_change(seek_id, 90.0, false);
        assert!(mid_seek.is_empty());
        assert!(rt.element(seek_id).unwrap().dragging);
        let end_seek = rt.on_slider_change(seek_id, 120.0, true);
        assert_eq!(end_seek, vec![WmpAction::Seek(120.0)]);
        assert!(!rt.element(seek_id).unwrap().dragging);

        let vol_id = rt.element_by_wmp_id("vol").unwrap().id;
        let live_vol = rt.on_slider_change(vol_id, 60.0, false);
        assert_eq!(live_vol, vec![WmpAction::SetVolume(60.0)]);
    }

    #[test]
    fn eq_srs_wow_debounce_and_video_settings() {
        let wms = r#"
        <theme id="EqSkin">
            <view id="mainView" width="200" height="100">
                <equalizerSettings id="myEq" />
                <videoSettings id="myVid" />
                <button id="boost" left="0" top="0" width="50" height="50"
                        onclick="jscript:myEq.gainLevel1 = 4; myEq.gainLevel5 = -2; myEq.truBassLevel = 50; myEq.wowLevel = 100; player.settings.balance = -50; myVid.brightness = 15;" />
                <button id="reset" left="50" top="0" width="50" height="50"
                        onclick="jscript:myEq.reset(); myVid.reset();" />
            </view>
        </theme>
        "#;
        let theme = make_theme_from_wms(wms, &[], "", vec![]);
        let mut rt = WmpRuntime::load(theme, HashMap::new());
        let snap = WmpPlayerSnapshot::default();

        let boost_id = rt.element_by_wmp_id("boost").unwrap().id;
        let actions = rt.on_click(boost_id);
        assert!(actions.contains(&WmpAction::SetVideoAdjust {
            name: "brightness".into(),
            value: 15,
        }));
        assert!(!actions
            .iter()
            .any(|a| matches!(a, WmpAction::SetAudioEffects { .. })));

        assert!(rt.tick(0.05, &snap).is_empty());

        let eq_actions = rt.tick(0.08, &snap);
        let eff = eq_actions
            .iter()
            .find_map(|a| match a {
                WmpAction::SetAudioEffects { eq, balance, width } => Some((*eq, *balance, *width)),
                _ => None,
            })
            .expect("expected SetAudioEffects action");
        assert!((eff.0[0] - 8.5).abs() < 1e-6);
        assert!((eff.0[1] - 4.5).abs() < 1e-6);
        assert!((eff.0[2] - 2.25).abs() < 1e-6);
        assert!((eff.0[4] - (-2.0)).abs() < 1e-6);
        assert!((eff.1 - (-0.5)).abs() < 1e-6);
        assert!((eff.2 - 2.5).abs() < 1e-6);
    }

    #[test]
    fn buttongroup_mapping_hit_test_view_switch_and_resize_follow() {
        let dir = std::env::temp_dir().join(format!("orang_wmp_rt_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let mut map = RgbaImage::new(20, 10);
        for y in 0..10 {
            for x in 0..10 {
                map.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
            for x in 10..20 {
                map.put_pixel(x, y, Rgba([0, 255, 0, 255]));
            }
        }
        map.save(dir.join("map.png")).unwrap();

        let wms = r##"
        <theme id="MultiSkin">
            <view id="mainView" width="100" height="50" resizable="true" minWidth="80" minHeight="40" transparencyColor="#ff00ff">
                <buttongroup id="grp" left="0" top="0" width="20" height="10"
                             image="base.png" hoverImage="hov.png" downImage="dn.png" mappingImage="map.png">
                    <buttonelement id="redBtn" mappingColor="#ff0000" onclick="jscript:theme.currentViewID = 'compact';" />
                    <nextelement id="greenBtn" mappingColor="#00ff00" />
                </buttongroup>
                <button id="rightAnchor" left="80" top="10" width="10" height="10" horizontalAlignment="right" />
                <subview id="stretcher" left="0" top="20" width="60" height="20" horizontalAlignment="stretch" verticalAlignment="stretch" />
            </view>
            <view id="compact" width="150" height="60">
                <text id="compactLabel" value="compact-ok" />
            </view>
        </theme>
        "##;

        let theme = make_theme_from_wms(
            wms,
            &[],
            &dir.to_string_lossy(),
            vec!["map.png".to_string()],
        );
        let mut rt = WmpRuntime::load(theme, HashMap::new());

        assert!(rt.is_resizable());
        assert_eq!(rt.main_view_min_size(), (80.0, 40.0));
        assert_eq!(rt.effective_keys(rt.root_id().unwrap()), vec!["ff00ff"]);

        rt.on_resize(140.0, 80.0);
        assert_eq!(rt.main_view_size(), (140.0, 80.0));
        assert_eq!(rt.element_by_wmp_id("rightAnchor").unwrap().left, 120.0);
        let st = rt.element_by_wmp_id("stretcher").unwrap();
        assert_eq!(st.width, 100.0);
        assert_eq!(st.height, 50.0);

        let grp_id = rt.element_by_wmp_id("grp").unwrap().id;
        let green_id = rt.element_by_wmp_id("greenBtn").unwrap().id;
        let red_id = rt.element_by_wmp_id("redBtn").unwrap().id;

        let active = WmpPlayerSnapshot {
            idle: false,
            ..Default::default()
        };
        rt.tick(0.10, &active);

        rt.on_group_pointer(grp_id, 15.0, 5.0, None, false);
        assert_eq!(rt.group_hit(grp_id), Some(green_id));
        assert_eq!(
            rt.current_group_item_image(green_id),
            ("hov.png".into(), "map.png".into(), "#00ff00".into())
        );

        rt.on_group_pointer(grp_id, 15.0, 5.0, Some(true), false);
        assert_eq!(
            rt.current_group_item_image(green_id),
            ("dn.png".into(), "map.png".into(), "#00ff00".into())
        );
        let acts = rt.on_group_pointer(grp_id, 15.0, 5.0, Some(false), true);
        assert!(acts.contains(&WmpAction::Next));

        rt.on_group_pointer(grp_id, 3.0, 3.0, Some(true), false);
        rt.on_group_pointer(grp_id, 3.0, 3.0, Some(false), true);
        assert_eq!(rt.current_view_id(), Some("compact"));
        assert_eq!(rt.main_view_size(), (150.0, 60.0));
        assert_eq!(
            rt.element_by_wmp_id("compactLabel").unwrap().value,
            "compact-ok"
        );
        let _ = red_id;

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_controller_view_opens_main_view_and_alpha_blend_to() {
        let wms = r#"
        <theme id="TwoView">
            <view id="controller" onload="jscript:theme.openView('mainView');" />
            <view id="mainView" width="240" height="120" onload="jscript:fadeBox.alphaBlendTo(55, 100);">
                <subview id="fadeBox" left="0" top="0" width="50" height="50" alphaBlend="255"
                         onendalphablend="jscript:doneText.value = 'faded';" />
                <text id="doneText" value="" />
            </view>
        </theme>
        "#;
        let theme = make_theme_from_wms(wms, &[], "", vec![]);
        let mut rt = WmpRuntime::load(theme, HashMap::new());

        assert_eq!(rt.current_view_id(), Some("mainView"));
        assert_eq!(rt.main_view_size(), (240.0, 120.0));
        let fade_id = rt.element_by_wmp_id("fadeBox").unwrap().id;
        assert!(rt.element(fade_id).unwrap().alpha_blending);

        let snap = WmpPlayerSnapshot::default();
        rt.tick(0.05, &snap);
        assert!((rt.element(fade_id).unwrap().alpha_blend - 155.0).abs() < 0.01);

        rt.tick(0.05, &snap);
        assert_eq!(rt.element(fade_id).unwrap().alpha_blend, 55.0);
        assert!(!rt.element(fade_id).unwrap().alpha_blending);
        assert_eq!(rt.element_by_wmp_id("doneText").unwrap().value, "faded");
    }

    #[test]
    fn listbox_methods_and_com_stub_chaining() {
        let wms = r#"
        <theme id="ListSkin">
            <view id="mainView" width="200" height="120" onload="jscript:initList();">
                <listbox id="lb" left="0" top="0" width="200" height="120"
                         selectedItem_onchange="jscript:chosen.value = lb.getItem(lb.selectedItem);" />
                <text id="chosen" value="" />
                <text id="stubCheck" value="" />
            </view>
        </theme>
        "#;
        let script = r#"
            function initList() {
                lb.appendItem("Alpha");
                lb.appendItem("Gamma");
                lb.insertItem(1, "Beta");
                // unknown COM properties chain and read as ""
                var s = "" + player.nonExistent.deepCall(1, 2).prop;
                stubCheck.value = "cnt=" + lb.itemCount + ",idx=" + lb.findItem(0, "Beta") + ",stub='" + s + "'";
            }
        "#;
        let theme = make_theme_from_wms(wms, &[("mainView", script)], "", vec![]);
        let mut rt = WmpRuntime::load(theme, HashMap::new());

        assert_eq!(
            rt.element_by_wmp_id("stubCheck").unwrap().value,
            "cnt=3,idx=1,stub=''"
        );
        let lb_id = rt.element_by_wmp_id("lb").unwrap().id;
        assert_eq!(
            rt.element(lb_id).unwrap().items,
            vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()]
        );

        rt.on_listbox_select(lb_id, 2);
        assert_eq!(rt.element_by_wmp_id("chosen").unwrap().value, "Gamma");
    }

    #[test]
    fn implicit_bg_size_jscript_attrs_forward_watch_playlist_and_actions() {
        let dir = std::env::temp_dir().join(format!("orang_wmp_rt_imp_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let bg = RgbaImage::from_pixel(250, 120, Rgba([10, 20, 30, 255]));
        bg.save(dir.join("bg.png")).unwrap();

        let wms = r##"
        <theme id="FullCheck">
            <view id="mainView" backgroundImage="BG.PNG">
                <text id="mirror" value="wmpprop:later.value" />
                <text id="later" value="synced-forward" />
                <text id="bad" value="wmpprop:noSuchElement.value" />
                <button id="posBtn" left="jscript:view.width - 30" top="10" width="20" height="20"
                        onclick="jscript:player.launchURL('https://example.org'); player.launchURL('file:///etc/passwd'); theme.showErrorDialog('warn!');" />
                <returnbutton id="retBtn" left="0" top="0" width="10" height="10" />
                <minimizebutton id="minBtn" left="10" top="0" width="10" height="10" />
                <closebutton id="clsBtn" left="20" top="0" width="10" height="10" />
                <video id="vid" left="5" top="5" width="80" height="60"
                       onvideostart="jscript:vidStatus.value = 'on:' + player.currentMedia.imageSourceWidth;"
                       onvideoend="jscript:vidStatus.value = 'off';" />
                <text id="vidStatus" value="" />
                <text id="plInfo" value="wmpprop:player.currentPlaylist.count + ':' + player.currentPlaylist.item(0).getItemInfo('Artist')" />
            </view>
        </theme>
        "##;

        let theme = make_theme_from_wms(
            wms,
            &[],
            &dir.to_string_lossy(),
            vec!["bg.png".to_string()],
        );
        let mut rt = WmpRuntime::load(theme, HashMap::new());

        assert_eq!(rt.main_view_size(), (250.0, 120.0));
        assert_eq!(rt.element_by_wmp_id("posBtn").unwrap().left, 220.0);
        assert_eq!(
            rt.element_by_wmp_id("mirror").unwrap().value,
            "synced-forward"
        );
        assert!(rt.resolve_file("art\\BG.PNG").unwrap().ends_with("/bg.png"));
        assert!(rt.resolve_file("missing.png").is_none());

        let pos_id = rt.element_by_wmp_id("posBtn").unwrap().id;
        let acts = rt.on_click(pos_id);
        assert_eq!(
            acts,
            vec![
                WmpAction::OpenUrl("https://example.org".into()),
                WmpAction::ShowError("warn!".into()),
            ]
        );

        let ret_id = rt.element_by_wmp_id("retBtn").unwrap().id;
        assert_eq!(rt.on_click(ret_id), vec![WmpAction::ReturnToDefaultSkin]);
        let min_id = rt.element_by_wmp_id("minBtn").unwrap().id;
        assert_eq!(rt.on_click(min_id), vec![WmpAction::Minimize]);

        let with_vid = WmpPlayerSnapshot {
            idle: false,
            can_video: true,
            audio_only: false,
            queue: Arc::new(vec![Track {
                title: "Track 1".into(),
                artist: "Artist A".into(),
                album: "Album X".into(),
                duration: 180.0,
                url: "https://example.org/1".into(),
                ..Default::default()
            }]),
            queue_index: 0,
            ..Default::default()
        };
        rt.tick(0.10, &with_vid);
        assert_eq!(rt.element_by_wmp_id("vidStatus").unwrap().value, "on:640");
        assert_eq!(
            rt.element_by_wmp_id("plInfo").unwrap().value,
            "1:Artist A"
        );

        let no_vid = WmpPlayerSnapshot {
            audio_only: true,
            ..with_vid
        };
        rt.tick(0.10, &no_vid);
        assert_eq!(rt.element_by_wmp_id("vidStatus").unwrap().value, "off");

        let cls_id = rt.element_by_wmp_id("clsBtn").unwrap().id;
        assert_eq!(rt.on_click(cls_id), vec![WmpAction::CloseApp]);

        let _ = fs::remove_dir_all(&dir);
    }
}
