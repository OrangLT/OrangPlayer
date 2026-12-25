use crate::app::Ctx;
use crate::state::{ActiveModal, UiAction};
use crate::theme::{self, font_bold, font_regular, font_semibold};
use crate::widgets;
use eframe::egui::{
    self, epaint::text::LayoutJob, epaint::RectShape, Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Galley,
    Id, Painter, Pos2, Rect, Response, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureId, Ui, UiBuilder, Vec2,
    ViewportCommand as VC, WindowLevel, pos2, vec2,
};
use orang_core::settings::IniStore;
use orang_core::player::PlayerSnapshot;
use orang_core::skins::{wmp_process_image, SkinInfo};
use orang_core::wmp_runtime::{WmpAction, WmpElemState, WmpKind, WmpPlayerSnapshot, WmpRuntime};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

enum Kind {
    Classic,
    Disc,
    Retro,
    Mini,
    Wmp(Box<WmpRuntime>),
}

const MAX_GIF_BYTES: usize = 256 << 20;

struct Gif {
    frames: Vec<(String, u32)>,
    total_ms: u32,
    size: Vec2,
    /// frames that are still being read
    rest: Option<Receiver<(image::RgbaImage, u32)>>,
}

struct SkinRt {
    id: String,
    kind: Kind,
    failed: HashSet<String>,
    gifs: HashMap<String, Gif>,
    held: HashSet<String>,
    last_rt: (f32, f32),
    last_win: (f32, f32),
    pending: Option<(f32, f32)>,
    pending_frames: u32,
    marquee_running: bool,
}

thread_local! {
    static ST: RefCell<Option<SkinRt>> = const { RefCell::new(None) };
    /// the skin whose window flags were sent last
    static APPLIED: RefCell<String> = RefCell::new("default".to_string());
}

fn window_cmds(ctx: &egui::Context, info: &SkinInfo, normal: Vec2) {
    let skinned = info.id != "default";
    let size = (info.width > 0 && info.height > 0).then(|| vec2(info.width as f32, info.height as f32));
    crate::desktop::shape(size.filter(|_| skinned), matches!(info.id.as_str(), "mini" | "pip"));
    crate::desktop::bare(skinned && info.transparent);
    ctx.send_viewport_cmd(VC::Decorations(!(skinned && info.frameless)));
    ctx.send_viewport_cmd(VC::Transparent(skinned && info.transparent));
    // the shadow goes in the frame after this one
    ctx.request_repaint();
    ctx.send_viewport_cmd(VC::WindowLevel(if skinned && info.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }));
    if skinned {
        let mw = if info.min_width > 0 { info.min_width as f32 } else { 200.0 };
        let mh = if info.min_height > 0 { info.min_height as f32 } else { 80.0 };
        ctx.send_viewport_cmd(VC::MinInnerSize(crate::desktop::min_size(vec2(mw, mh))));
        if let Some(size) = size {
            ctx.send_viewport_cmd(VC::InnerSize(size));
        }
    } else {
        ctx.send_viewport_cmd(VC::MinInnerSize(crate::desktop::min_size(vec2(980.0, 600.0))));
        ctx.send_viewport_cmd(VC::InnerSize(normal));
    }
}

fn set_setting_skin(cx: &Ctx, id: &str) {
    let mut st = cx.core.settings.lock().unwrap();
    st.skin = id.to_string();
    st.save();
}

fn keep_normal_size(ctx: &egui::Context, cx: &mut Ctx) {
    let current = cx.core.settings.lock().unwrap().skin.clone();
    if !cx.ui.pip && cx.core.skins.skin(&current).id == "default" {
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
            cx.ui.normal_window_size = r.size();
        }
    }
}

/// the chosen skin comes back after it
pub fn set_pip(ctx: &egui::Context, cx: &mut Ctx, on: bool) {
    if on == cx.ui.pip {
        return;
    }
    keep_normal_size(ctx, cx);
    cx.ui.pip = on;
    let info = if on {
        SkinInfo { id: "pip".into(), frameless: true, on_top: true, width: 480, height: 270, min_width: 240, min_height: 135, ..Default::default() }
    } else {
        let id = cx.core.settings.lock().unwrap().skin.clone();
        cx.core.skins.skin(&id)
    };
    window_cmds(ctx, &info, cx.ui.normal_window_size);
}

pub fn apply(ctx: &egui::Context, cx: &mut Ctx, id: &str) {
    let s = cx.core.skins.skin(id);
    if !cx.core.skins.trusted(&s.id) {
        cx.ui.modal = Some(ActiveModal::TrustSkin { skin: s });
        return;
    }
    keep_normal_size(ctx, cx);
    cx.ui.pip = false;
    set_setting_skin(cx, &s.id);
    window_cmds(ctx, &s, cx.ui.normal_window_size);
    APPLIED.with(|a| *a.borrow_mut() = s.id.clone());
}

fn release(cx: &mut Ctx, st: Option<SkinRt>) {
    let Some(st) = st else { return };
    for h in &st.held {
        cx.core.visualizer.hold(h, false);
    }
    cx.assets.images.clear_wmp_textures();
    if matches!(st.kind, Kind::Wmp(_)) {
        let eq = cx.core.settings.lock().unwrap().eq;
        cx.core.player.set_audio_effects(&eq, 0.0, 1.0);
        for n in ["brightness", "contrast", "saturation", "hue"] {
            cx.core.player.set_video_adjust(n, 0);
        }
    }
}

pub fn show(ui: &mut Ui, cx: &mut Ctx) -> bool {
    let ctx = ui.ctx().clone();
    let id = cx.core.settings.lock().unwrap().skin.clone();
    let mut st = ST.with(|s| s.borrow_mut().take());

    if id.is_empty() || id == "default" {
        release(cx, st.take());
        let was = APPLIED.with(|a| a.borrow().clone());
        if was != "default" {
            let info = cx.core.skins.skin("default");
            window_cmds(&ctx, &info, cx.ui.normal_window_size);
            APPLIED.with(|a| *a.borrow_mut() = "default".into());
        }
        return false;
    }

    if st.as_ref().is_none_or(|s| s.id != id) {
        release(cx, st.take());
        let info = cx.core.skins.skin(&id);
        if info.id == "default" || !cx.core.skins.trusted(&info.id) {
            set_setting_skin(cx, "default");
            return false;
        }
        if APPLIED.with(|a| *a.borrow() != info.id) {
            window_cmds(&ctx, &info, cx.ui.normal_window_size);
            APPLIED.with(|a| *a.borrow_mut() = info.id.clone());
        }
        let kind = match info.id.as_str() {
            "classic" => Kind::Classic,
            "disc" => Kind::Disc,
            "retro" => Kind::Retro,
            "mini" => Kind::Mini,
            _ => {
                let theme = cx.core.skins.wmp_theme(&info.dir);
                Kind::Wmp(Box::new(WmpRuntime::load(theme, read_prefs(&info.id))))
            }
        };
        st = Some(SkinRt {
            id: id.clone(),
            kind,
            failed: HashSet::new(),
            gifs: HashMap::new(),
            held: HashSet::new(),
            last_rt: (0.0, 0.0),
            last_win: (-1.0, -1.0),
            pending: None,
            pending_frames: 0,
            marquee_running: false,
        });
        if let Some(Kind::Wmp(rt)) = st.as_mut().map(|s| &mut s.kind) {
            let acts = rt.take_actions();
            handle_actions(cx, &id, acts);
        }
    }

    let mut skin = st.take().unwrap();
    let full = ui.max_rect();
    match &mut skin.kind {
        Kind::Classic => classic(ui, cx, full, &mut skin.held),
        Kind::Disc => disc(ui, cx, full),
        Kind::Retro => retro(ui, cx, full, &mut skin),
        Kind::Mini => crate::views::mini::show(ui, cx),
        Kind::Wmp(_) => wmp(ui, cx, full, &mut skin),
    }
    if !cx.snap.paused && !cx.snap.idle {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
    ST.with(|s| *s.borrow_mut() = Some(skin));
    true
}

fn hx(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn cr(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8, (a * 255.0).round() as u8)
}

fn text_galley(p: &Painter, text: &str, font: FontId, color: Color32, spacing: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.break_on_newline = false;
    for s in &mut job.sections {
        s.format.extra_letter_spacing = spacing;
    }
    p.layout_job(job)
}

fn elided(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = max_w.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    p.layout_job(job)
}

fn text_at(p: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32) -> Vec2 {
    let g = text_galley(p, text, font, color, 0.0);
    let size = g.size();
    p.galley(pos, g, color);
    size
}

/// the bundled monospace has no bold, so draw it twice
fn mono_at(p: &Painter, pos: Pos2, text: &str, size: f32, color: Color32, bold: bool, spacing: f32) -> Vec2 {
    let g = text_galley(p, text, FontId::monospace(size), color, spacing);
    let s = g.size();
    p.galley(pos, g.clone(), color);
    if bold {
        p.galley(pos + vec2(0.6, 0.0), g, color);
    }
    s
}

fn start_move(ui: &Ui, resp: &Response) {
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(VC::StartDrag);
    }
}

#[allow(clippy::too_many_arguments)]
fn icon_btn(ui: &mut Ui, cx: &mut Ctx, pos: Pos2, glyph: &str, size: f32, color: Option<Color32>, active: bool, tip: &str) -> Response {
    let side = size + 16.0;
    let r = Rect::from_min_size(pos, vec2(side, side));
    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
        widgets::icon_button(ui, &mut *cx.assets, cx.theme, glyph, size, color, active, tip, true)
    })
    .inner
}

fn track_title(snap: &PlayerSnapshot) -> String {
    snap.track.as_ref().map(|t| t.display_title()).unwrap_or_default()
}

fn nothing_playing(snap: &PlayerSnapshot) -> bool {
    snap.track.as_ref().is_none_or(|t| t.source.is_empty())
}

fn bars_live(cx: &Ctx) -> bool {
    cx.core.settings.lock().unwrap().visualizer && !cx.snap.paused && !cx.snap.idle
}

fn hold(cx: &Ctx, held: &mut HashSet<String>, name: &str, on: bool) {
    if on != held.contains(name) {
        cx.core.visualizer.hold(name, on);
        if on {
            held.insert(name.to_string());
        } else {
            held.remove(name);
        }
    }
}

fn cycle_repeat(cx: &Ctx, three: bool) {
    let next = match (cx.snap.repeat.as_str(), three) {
        ("off", _) => "all",
        ("all", true) => "one",
        _ => "off",
    };
    cx.core.player.set_repeat(next);
}

fn classic(ui: &mut Ui, cx: &mut Ctx, full: Rect, held: &mut HashSet<String>) {
    let t = cx.theme;
    let snap = cx.snap;
    let p = ui.painter().clone();
    let glass = full.shrink(6.0);
    let border = hx(0x3a3d48);

    widgets::draw_vertical_gradient_stops(&p, glass, &[(0.0, hx(0x2a2d36)), (0.12, hx(0x15161b)), (1.0, hx(0x050507))], 14.0);
    p.rect_stroke(glass, cr(14.0), Stroke::new(1.0, border), StrokeKind::Inside);
    let hl = Rect::from_min_max(glass.min + vec2(1.0, 1.0), pos2(glass.right() - 1.0, glass.top() + 1.0 + glass.height() * 0.45));
    widgets::draw_vertical_gradient_stops(&p, hl, &[(0.0, rgba(1.0, 1.0, 1.0, 0.09)), (1.0, Color32::TRANSPARENT)], 13.0);

    // title bar
    let drag = ui.interact(Rect::from_min_size(glass.min, vec2(glass.width(), 30.0)), Id::unique("skin-classic-drag"), Sense::click_and_drag());
    start_move(ui, &drag);
    text_at(&p, glass.min + vec2(16.0, 8.0), "OrangPlayer", font_semibold(11.0), hx(0x9aa0ad));
    let bx = glass.right() - 4.0 - 28.0 * 3.0;
    let by = glass.top() + 4.0;
    if icon_btn(ui, cx, pos2(bx, by), "minimize-2", 12.0, None, false, "Minimize").clicked() {
        cx.ui.push(UiAction::MinimizeWindow);
    }
    if icon_btn(ui, cx, pos2(bx + 28.0, by), "maximize", 12.0, None, false, "Full player").clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if icon_btn(ui, cx, pos2(bx + 56.0, by), "x", 12.0, None, false, "Quit").clicked() {
        cx.ui.push(UiAction::QuitApp);
    }

    let left = glass.left() + 18.0;
    let top = glass.top() + 36.0;
    let row_w = glass.width() - 36.0;
    let art = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
    let cover = Rect::from_min_size(pos2(left, top), vec2(150.0, 150.0));
    widgets::draw_cover(ui, &mut *cx.assets, t, cover, &art, "disc-3", 4.0);
    {
        let refl_clip = Rect::from_min_size(pos2(left, top + 152.0), vec2(150.0, 40.0));
        let flipped = Rect::from_min_size(pos2(left, top + 152.0), vec2(150.0, 150.0));
        let mut rp = p.with_clip_rect(refl_clip.intersect(p.clip_rect()));
        rp.multiply_opacity(0.25);
        if let Some(c) = cx.assets.images.get(ui.ctx(), &art, 150.0) {
            let uv = widgets::aspect_crop_uv(c.size, flipped);
            let uv = Rect::from_min_max(pos2(uv.min.x, uv.max.y), pos2(uv.max.x, uv.min.y));
            rp.add(RectShape::filled(flipped, cr(4.0), Color32::WHITE).with_texture(c.id, uv));
        } else {
            rp.rect_filled(flipped, cr(4.0), t.surface3);
        }
        widgets::draw_vertical_gradient_stops(&p, refl_clip, &[(0.0, rgba(0.02, 0.02, 0.03, 0.2)), (1.0, hx(0x08090b))], 0.0);
    }

    let tx = left + 150.0 + 18.0;
    let tw = row_w - 150.0 - 18.0;
    let mut y = top;
    let title = if nothing_playing(snap) { "Nothing playing".to_string() } else { track_title(snap) };
    let g = elided(&p, &title, font_semibold(20.0), hx(0xf2f3f6), tw);
    let h = g.size().y;
    p.galley(pos2(tx, y), g, hx(0xf2f3f6));
    y += h + 4.0;
    let (artist, album) = snap.track.as_ref().map(|t| (t.artist.clone(), t.album.clone())).unwrap_or_default();
    let sub = [artist, album].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    let g = elided(&p, &sub, font_regular(13.0), hx(0x8d93a1), tw);
    let h = g.size().y;
    p.galley(pos2(tx, y), g, hx(0x8d93a1));
    y += h + 4.0 + 10.0;
    let vis = Rect::from_min_size(pos2(tx, y), vec2(tw, 70.0));
    let live = bars_live(cx);
    hold(cx, held, "skin-classic-bars", live);
    let levels = if live { cx.core.visualizer.levels(32, false) } else { Vec::new() };
    widgets::visualizer_bars(&p, t, vis, &levels, 32, t.primary_hover, theme::alpha(t.primary, 0.35), false, 1.0);
    if live {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    // controls
    let controls = Rect::from_min_size(pos2(glass.center().x - 150.0, glass.bottom() - 12.0 - 56.0), vec2(300.0, 56.0));
    widgets::draw_vertical_gradient_stops(&p, controls, &[(0.0, hx(0x30333d)), (0.5, hx(0x15161b)), (1.0, hx(0x0c0d10))], 28.0);
    p.rect_stroke(controls, cr(28.0), Stroke::new(1.0, border), StrokeKind::Inside);
    let mut x = controls.center().x - 196.0 / 2.0;
    let cy = controls.center().y;
    if icon_btn(ui, cx, pos2(x, cy - 15.0), "shuffle", 14.0, None, snap.shuffle, "").clicked() {
        cx.core.player.set_shuffle(!snap.shuffle);
    }
    x += 30.0 + 6.0;
    if icon_btn(ui, cx, pos2(x, cy - 16.0), "skip-back-fill", 16.0, Some(hx(0xe6e8ee)), false, "").clicked() {
        cx.core.player.previous();
    }
    x += 32.0 + 6.0;
    {
        let r = Rect::from_min_size(pos2(x, cy - 24.0), vec2(48.0, 48.0));
        widgets::draw_vertical_gradient_stops(
            &p,
            r,
            &[(0.0, theme::lighter(t.primary, 1.35)), (0.5, t.primary), (1.0, theme::darker(t.primary, 1.5))],
            24.0,
        );
        p.rect_stroke(r, cr(24.0), Stroke::new(2.0, hx(0x1d1e24)), StrokeKind::Inside);
        let shine = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(40.0, 48.0 / 2.0 - 4.0));
        p.rect_filled(shine, cr(shine.height() / 2.0), rgba(1.0, 1.0, 1.0, 0.22));
        let paused = snap.paused || snap.idle;
        let off = if paused { 2.0 } else { 0.0 };
        let ir = Rect::from_center_size(r.center() + vec2(off, 0.0), vec2(20.0, 20.0));
        widgets::draw_icon(ui, &mut *cx.assets, ir, if paused { "play-fill" } else { "pause-fill" }, Color32::WHITE);
        let resp = ui.interact(r, Id::unique("skin-classic-play"), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            cx.core.player.toggle_pause();
        }
    }
    x += 48.0 + 6.0;
    if icon_btn(ui, cx, pos2(x, cy - 16.0), "skip-forward-fill", 16.0, Some(hx(0xe6e8ee)), false, "").clicked() {
        cx.core.player.next();
    }
    x += 32.0 + 6.0;
    let rep = if snap.repeat == "one" { "repeat-1" } else { "repeat" };
    if icon_btn(ui, cx, pos2(x, cy - 15.0), rep, 14.0, None, snap.repeat != "off", "").clicked() {
        cycle_repeat(cx, true);
    }

    // seek row
    let row_bottom = controls.top() - 4.0;
    let row = Rect::from_min_max(pos2(glass.left() + 18.0, row_bottom - 20.0), pos2(glass.right() - 18.0, row_bottom));
    let g1 = text_galley(&p, &cx.core.player.format_time(snap.position), font_regular(11.0), hx(0x8d93a1), 0.0);
    let g2 = text_galley(&p, &cx.core.player.format_time(snap.duration), font_regular(11.0), hx(0x8d93a1), 0.0);
    let (w1, w2) = (g1.size().x, g2.size().x);
    p.galley(pos2(row.left(), row.center().y - g1.size().y / 2.0), g1, hx(0x8d93a1));
    p.galley(pos2(row.right() - w2, row.center().y - g2.size().y / 2.0), g2, hx(0x8d93a1));
    let sl = Rect::from_min_max(pos2(row.left() + w1 + 5.0, row.top()), pos2(row.right() - w2 - 5.0, row.bottom()));
    let mut v = snap.position;
    let r = ui.scope_builder(UiBuilder::new().max_rect(sl), |ui| {
        widgets::seek_slider_with_length(ui, t, &mut v, 0.0..=snap.duration.max(1.0), None, true, false, None, sl.width(), "Playback position")
    });
    if r.inner.changed {
        cx.core.player.seek(v);
    }

    // volume
    let vrow = Rect::from_min_max(pos2(glass.right() - 18.0 - 99.0, glass.bottom() - 28.0 - 20.0), pos2(glass.right() - 18.0, glass.bottom() - 28.0));
    let vi = Rect::from_center_size(pos2(vrow.left() + 7.0, vrow.center().y), vec2(14.0, 14.0));
    widgets::draw_icon(ui, &mut *cx.assets, vi, if snap.muted || snap.volume == 0.0 { "volume-x" } else { "volume-2" }, hx(0x8d93a1));
    let vs = Rect::from_min_max(pos2(vrow.right() - 80.0, vrow.top()), vrow.max);
    let mut vol = snap.volume;
    let r = ui.scope_builder(UiBuilder::new().max_rect(vs), |ui| {
        widgets::seek_slider_with_length(ui, t, &mut vol, 0.0..=100.0, None, true, false, None, 80.0, "Volume")
    });
    if r.inner.changed {
        cx.core.player.set_volume(vol);
    }
}

fn disc(ui: &mut Ui, cx: &mut Ctx, full: Rect) {
    let t = cx.theme;
    let snap = cx.snap;
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();

    // 8 seconds a turn
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    if !(snap.paused || snap.idle) {
        cx.ui.disc_rotation = (cx.ui.disc_rotation + 360.0 * dt / 8.0) % 360.0;
        ctx.request_repaint();
    }
    let angle = cx.ui.disc_rotation.to_radians();

    let size = full.width().min(full.height()) - 8.0;
    let body = Rect::from_center_size(full.center(), vec2(size, size));
    let c = body.center();
    let r = size / 2.0;
    p.circle_filled(c, r, hx(0x0b0b0e));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, hx(0x2b2c33)));

    let progress = if snap.duration > 0.0 { (snap.position / snap.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let ring_r = r - 10.0;
    p.circle_stroke(c, ring_r, Stroke::new(6.0, hx(0x24252c)));
    if progress > 0.0 {
        let sweep = 360.0 * progress;
        let n = ((sweep / 3.0) as usize).max(2);
        let pts: Vec<Pos2> = (0..=n)
            .map(|k| {
                let a = (-90.0 + sweep * k as f32 / n as f32).to_radians();
                c + vec2(a.cos(), a.sin()) * ring_r
            })
            .collect();
        p.add(Shape::line(pts.clone(), Stroke::new(6.0, t.primary)));
        p.circle_filled(pts[0], 3.0, t.primary);
        p.circle_filled(pts[n], 3.0, t.primary);
    }

    // record
    let rec = body.width() - 44.0;
    p.circle_filled(c, rec / 2.0, hx(0x121216));
    for i in 0..7 {
        let w = rec - 18.0 - i as f32 * 14.0;
        if w > 1.0 {
            p.circle_stroke(c, w / 2.0 - 0.5, Stroke::new(1.0, Color32::from_white_alpha(13)));
        }
    }
    let cover_size = rec * 0.52;
    let cover = Rect::from_center_size(c, vec2(cover_size, cover_size));
    let art = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
    p.circle_filled(c, cover_size / 2.0, t.surface3);
    if let Some(img) = cx.assets.images.get(&ctx, &art, cover_size) {
        let uv = widgets::aspect_crop_uv(img.size, cover);
        p.add(RectShape::filled(cover, cr(cover_size / 2.0), Color32::WHITE).with_texture(img.id, uv).with_angle(angle));
    } else {
        let isz = (cover_size * 0.4).max(12.0);
        if let Some(tex) = cx.assets.icons.get(&ctx, "disc-3", isz) {
            let ir = Rect::from_center_size(c, vec2(isz, isz));
            p.add(RectShape::filled(ir, CornerRadius::ZERO, t.ink_muted).with_texture(tex, FULL_UV).with_angle(angle));
        }
    }
    p.circle_filled(c, 5.0, hx(0x0b0b0e));

    let resp = ui.interact(body, Id::unique("skin-disc-body"), Sense::click_and_drag());
    start_move(ui, &resp);
    if resp.secondary_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if resp.double_clicked() {
        cx.core.player.toggle_pause();
    }
    let hovered = ctx.pointer_hover_pos().is_some_and(|pp| body.contains(pp));
    if hovered {
        // trackpads send points, 120 of them count as one notch
        let notches: f32 = ui.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / 120.0,
                    egui::Event::MouseWheel { delta, .. } => delta.y,
                    _ => 0.0,
                })
                .sum()
        });
        if notches != 0.0 {
            cx.core.player.set_volume((snap.volume + notches as f64 * 5.0).max(0.0));
        }
    }

    let op = ctx.animate_bool_with_time(Id::unique("skin-disc-hover"), hovered, t.normal_secs());
    if op > 0.0 {
        let mut op_ui = ui.new_child(UiBuilder::new().max_rect(full));
        op_ui.set_opacity(op);
        let ui = &mut op_ui;
        let mut p = p.clone();
        p.multiply_opacity(op);
        let pill = Rect::from_center_size(c, vec2(150.0, 46.0));
        p.rect_filled(pill, cr(23.0), rgba(0.0, 0.0, 0.0, 0.72));
        let bx = pill.center().x - 106.0 / 2.0;
        let by = pill.center().y;
        if icon_btn(ui, cx, pos2(bx, by - 16.0), "skip-back-fill", 16.0, Some(Color32::WHITE), false, "").clicked() {
            cx.core.player.previous();
        }
        let paused = snap.paused || snap.idle;
        if icon_btn(ui, cx, pos2(bx + 36.0, by - 17.0), if paused { "play-fill" } else { "pause-fill" }, 18.0, Some(t.primary), false, "").clicked() {
            cx.core.player.toggle_pause();
        }
        if icon_btn(ui, cx, pos2(bx + 74.0, by - 16.0), "skip-forward-fill", 16.0, Some(Color32::WHITE), false, "").clicked() {
            cx.core.player.next();
        }
        let label = if nothing_playing(snap) {
            "Nothing playing".to_string()
        } else {
            match snap.track.as_ref().filter(|t| !t.artist.is_empty()) {
                Some(t) => format!("{} by {}", track_title(snap), t.artist),
                None => track_title(snap),
            }
        };
        let full_w = text_galley(&p, &label, font_regular(11.0), Color32::WHITE, 0.0).size().x;
        let pw = (body.width() * 0.62).min(full_w + 24.0);
        let tp = Rect::from_min_size(pos2(c.x - pw / 2.0, body.bottom() - 34.0 - 26.0), vec2(pw, 26.0));
        p.rect_filled(tp, cr(13.0), rgba(0.0, 0.0, 0.0, 0.72));
        let g = elided(&p, &label, font_regular(11.0), Color32::WHITE, pw - 20.0);
        let gs = g.size();
        p.galley(tp.center() - gs / 2.0, g, Color32::WHITE);
        let tx = c.x - 28.0;
        let ty = body.top() + 26.0;
        if icon_btn(ui, cx, pos2(tx, ty), "maximize", 12.0, Some(Color32::WHITE), false, "Full player").clicked() {
            cx.ui.push(UiAction::RequestSkin("default".into()));
        }
        if icon_btn(ui, cx, pos2(tx + 28.0, ty), "x", 12.0, Some(Color32::WHITE), false, "Quit").clicked() {
            cx.ui.push(UiAction::QuitApp);
        }
    }
}

fn bevel(ui: &mut Ui, cx: &mut Ctx, rect: Rect, glyph: &str, label: &str, lit: bool) -> Response {
    let lcd = hx(0x00e25b);
    let resp = ui.interact(rect, Id::unique(("retro-bevel", rect.min.x as i32, rect.min.y as i32)), Sense::click());
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, if pressed { hx(0x1d1d22) } else { hx(0x3c3c46) });
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, if pressed { hx(0x101014) } else { hx(0x5c5c68) }), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.max), 0.0, hx(0x101014));
    if !glyph.is_empty() {
        widgets::draw_icon(ui, &mut *cx.assets, Rect::from_center_size(rect.center(), vec2(15.0, 15.0)), glyph, hx(0xd8d8e0));
    }
    if !label.is_empty() {
        let g = text_galley(&p, label, FontId::monospace(10.0), hx(0xd8d8e0), 0.0);
        let total = 6.0 + 4.0 + g.size().x;
        let x0 = rect.center().x - total / 2.0;
        p.circle_filled(pos2(x0 + 3.0, rect.center().y), 3.0, if lit { lcd } else { hx(0x15151a) });
        mono_at(&p, pos2(x0 + 10.0, rect.center().y - g.size().y / 2.0), label, 10.0, hx(0xd8d8e0), true, 0.0);
    }
    resp
}

fn retro(ui: &mut Ui, cx: &mut Ctx, full: Rect, skin: &mut SkinRt) {
    let t = cx.theme;
    let snap = cx.snap;
    let p = ui.painter().clone();
    let lcd = hx(0x00e25b);
    let live = !snap.paused && !snap.idle;
    hold(cx, &mut skin.held, "skin-retro", live);

    p.rect_filled(full, 0.0, hx(0x2b2b33));
    p.rect_stroke(full, 0.0, Stroke::new(1.0, hx(0x0e0e12)), StrokeKind::Inside);

    // title bar
    let tb = Rect::from_min_max(full.min + vec2(4.0, 4.0), pos2(full.right() - 4.0, full.top() + 4.0 + 22.0));
    let drag = ui.interact(tb, Id::unique("skin-retro-drag"), Sense::click_and_drag());
    start_move(ui, &drag);
    if drag.double_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    let name_g = text_galley(&p, "ORANGPLAYER", FontId::monospace(11.0), hx(0xe0e0e8), 2.0);
    let nw = name_g.size().x;
    let nx = tb.center().x - nw / 2.0;
    mono_at(&p, pos2(nx, tb.center().y - name_g.size().y / 2.0), "ORANGPLAYER", 11.0, hx(0xe0e0e8), true, 2.0);
    let buttons_left = tb.right() - (18.0 * 3.0 + 3.0 * 2.0);
    let stripes = |x0: f32, x1: f32| {
        if x1 > x0 {
            for i in 0..4 {
                let y = tb.center().y - 7.0 + i as f32 * 4.0;
                p.rect_filled(Rect::from_min_size(pos2(x0, y), vec2(x1 - x0, 2.0)), 0.0, if i % 2 == 1 { hx(0x6b4a12) } else { t.primary });
            }
        }
    };
    stripes(tb.left(), nx - 8.0);
    stripes(nx + nw + 8.0, buttons_left - 8.0);
    let by = tb.center().y - 8.0;
    if bevel(ui, cx, Rect::from_min_size(pos2(buttons_left, by), vec2(18.0, 16.0)), "minimize-2", "", false).clicked() {
        cx.ui.push(UiAction::MinimizeWindow);
    }
    if bevel(ui, cx, Rect::from_min_size(pos2(buttons_left + 21.0, by), vec2(18.0, 16.0)), "maximize", "", false).clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if bevel(ui, cx, Rect::from_min_size(pos2(buttons_left + 42.0, by), vec2(18.0, 16.0)), "x", "", false).clicked() {
        cx.ui.push(UiAction::QuitApp);
    }

    // screen
    let screen = Rect::from_min_size(pos2(full.left() + 10.0, tb.bottom() + 8.0), vec2(200.0, 88.0));
    p.rect_filled(screen, 0.0, Color32::BLACK);
    p.rect_stroke(screen, 0.0, Stroke::new(2.0, hx(0x15151a)), StrokeKind::Inside);
    if !snap.idle {
        let o = screen.min + vec2(12.0, 8.0);
        if snap.paused {
            p.rect_filled(Rect::from_min_size(o + vec2(0.5, 1.5), vec2(3.5, 11.0)), 0.0, lcd);
            p.rect_filled(Rect::from_min_size(o + vec2(7.0, 1.5), vec2(3.5, 11.0)), 0.0, lcd);
        } else {
            p.add(Shape::convex_polygon(vec![o + vec2(0.5, 1.0), o + vec2(0.5, 13.0), o + vec2(12.0, 7.0)], lcd, Stroke::NONE));
        }
    }
    let time = cx.core.player.format_time(snap.position);
    let time = format!("{:0>5}", time);
    mono_at(&p, screen.min + vec2(44.0, 2.0), &time, 34.0, lcd, true, 0.0);
    let levels = if live { cx.core.visualizer.levels(19, false) } else { Vec::new() };
    if live {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    for i in 0..19 {
        let level = levels.get(i).copied().unwrap_or(0.0);
        let h = (level * 30.0).max(1.0);
        let x = screen.left() + 10.0 + i as f32 * 9.0;
        let bottom = screen.bottom() - 6.0;
        let bar = Rect::from_min_max(pos2(x, bottom - h), pos2(x + 7.0, bottom));
        widgets::draw_vertical_gradient_stops(&p, bar, &[(0.0, hx(0xe8412c)), (0.5, hx(0xe8d42c)), (1.0, lcd)], 0.0);
    }

    let cx0 = screen.right() + 10.0;
    let col_w = full.right() - 10.0 - cx0;
    let mq = Rect::from_min_size(pos2(cx0, screen.top()), vec2(col_w, 26.0));
    p.rect_filled(mq, 0.0, Color32::BLACK);
    let line = if nothing_playing(snap) {
        "OrangPlayer  ***  ".to_string()
    } else {
        let tr = snap.track.as_ref().unwrap();
        format!(
            "{}. {}  ({})  ***  ",
            snap.index + 1,
            [tr.artist.clone(), tr.display_title()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - "),
            cx.core.player.format_time(snap.duration)
        )
    };
    let doubled = format!("{line}{line}");
    let mg = text_galley(&p, &doubled, FontId::monospace(14.0), lcd, 0.0);
    let half = mg.size().x / 2.0;
    let running = half > mq.width();
    if running {
        if !skin.marquee_running {
            cx.ui.retro_marquee_offset = 0.0;
        }
        let dur = (line.chars().count() as f32 * 0.18).max(4.0);
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        cx.ui.retro_marquee_offset -= half / dur * dt;
        if cx.ui.retro_marquee_offset <= -half {
            cx.ui.retro_marquee_offset += half;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
    skin.marquee_running = running;
    p.with_clip_rect(mq.intersect(p.clip_rect())).galley(pos2(mq.left() + cx.ui.retro_marquee_offset, mq.top() + 4.0), mg, lcd);

    let label = if nothing_playing(snap) { "----".to_string() } else { theme::source_badge_info(&snap.track.as_ref().unwrap().source, t).0.to_string() };
    let src = format!("{:<4} STEREO", label);
    let row2 = mq.bottom() + 8.0;
    let sg = text_galley(&p, &src, FontId::monospace(12.0), lcd, 0.0);
    let vg = text_galley(&p, "VOL", FontId::monospace(11.0), hx(0xa8a8b4), 0.0);
    let rh = sg.size().y.max(vg.size().y);
    mono_at(&p, pos2(cx0, row2 + (rh - sg.size().y) / 2.0), &src, 12.0, lcd, true, 0.0);
    p.galley(pos2(cx0 + col_w - vg.size().x, row2 + (rh - vg.size().y) / 2.0), vg, hx(0xa8a8b4));

    let vb = Rect::from_min_size(pos2(cx0, row2 + rh + 8.0), vec2(col_w, 12.0));
    p.rect_filled(vb, 0.0, hx(0x101014));
    p.rect_stroke(vb, 0.0, Stroke::new(1.0, hx(0x45454f)), StrokeKind::Inside);
    let fw = ((vb.width() - 2.0) * (snap.volume as f32 / 100.0)).max(0.0);
    widgets::draw_horizontal_gradient(&p, Rect::from_min_size(vb.min + vec2(1.0, 1.0), vec2(fw, vb.height() - 2.0)), hx(0x0c5a2a), lcd, 0.0);
    let vr = ui.interact(vb, Id::unique("skin-retro-vol"), Sense::click_and_drag());
    if vr.is_pointer_button_down_on() {
        if let Some(pp) = ui.ctx().pointer_latest_pos() {
            let v = ((pp.x - vb.left()) / vb.width() * 100.0).clamp(0.0, 100.0);
            cx.core.player.set_volume(v as f64);
        }
    }

    // seek bar
    let seek = Rect::from_min_max(pos2(full.left() + 10.0, screen.bottom() + 10.0), pos2(full.right() - 10.0, screen.bottom() + 10.0 + 14.0));
    p.rect_filled(seek, 0.0, hx(0x101014));
    p.rect_stroke(seek, 0.0, Stroke::new(1.0, hx(0x45454f)), StrokeKind::Inside);
    let frac = if snap.duration > 0.0 { (snap.position / snap.duration) as f32 } else { 0.0 };
    let gx = (seek.left() + ((seek.width() - 40.0) * frac)).max(seek.left() + 1.0);
    let grip = Rect::from_min_size(pos2(gx, seek.top() + 1.0), vec2(40.0, seek.height() - 2.0));
    p.rect_filled(grip, 0.0, hx(0x8a8a96));
    p.rect_stroke(grip, 0.0, Stroke::new(1.0, hx(0xc8c8d2)), StrokeKind::Inside);
    let sr = ui.interact(seek, Id::unique("skin-retro-seek"), Sense::click());
    if sr.clicked() && snap.duration > 0.0 {
        if let Some(pp) = sr.interact_pointer_pos() {
            cx.core.player.seek(((pp.x - seek.left()) / seek.width()) as f64 * snap.duration);
        }
    }

    // buttons
    let ty = seek.bottom() + 10.0;
    let mut x = full.left() + 10.0;
    let step = 44.0 + 2.0;
    let btn = |ui: &mut Ui, cx: &mut Ctx, x: f32, g: &str| bevel(ui, cx, Rect::from_min_size(pos2(x, ty), vec2(44.0, 32.0)), g, "", false);
    if btn(ui, cx, x, "skip-back-fill").clicked() {
        cx.core.player.previous();
    }
    x += step;
    if btn(ui, cx, x, "play-fill").clicked() {
        cx.core.player.set_paused(false);
    }
    x += step;
    if btn(ui, cx, x, "pause-fill").clicked() {
        cx.core.player.toggle_pause();
    }
    x += step;
    if btn(ui, cx, x, "square-fill").clicked() {
        cx.core.player.stop();
    }
    x += step;
    if btn(ui, cx, x, "skip-forward-fill").clicked() {
        cx.core.player.next();
    }
    x += step + 8.0 + 2.0;
    if btn(ui, cx, x, "folder").clicked() {
        cx.ui.push(UiAction::PickFiles);
    }
    let rx = full.right() - 10.0;
    let rep = Rect::from_min_size(pos2(rx - 52.0, ty), vec2(52.0, 32.0));
    let shuf = Rect::from_min_size(pos2(rep.left() - 2.0 - 76.0, ty), vec2(76.0, 32.0));
    if bevel(ui, cx, shuf, "", "SHUFFLE", snap.shuffle).clicked() {
        cx.core.player.set_shuffle(!snap.shuffle);
    }
    if bevel(ui, cx, rep, "", "REP", snap.repeat != "off").clicked() {
        cycle_repeat(cx, false);
    }
}

enum Ev {
    Hover(usize, bool),
    Press(usize, bool),
    Click(usize),
    Double(usize),
    Slider(usize, f64, bool),
    Group { id: usize, x: f32, y: f32, pressed: Option<bool>, released: bool },
    ListSelect(usize, i32),
    PlayAt(usize),
    TextWidth(usize, f32),
}

struct Env<'a> {
    ctx: egui::Context,
    rt: &'a WmpRuntime,
    els: &'a [WmpElemState],
    evs: Vec<Ev>,
    over: Vec<(usize, Pos2)>,
    any_hover: bool,
    video_done: bool,
    show_video: bool,
    time: f64,
    live: bool,
    failed: &'a mut HashSet<String>,
    gifs: &'a mut HashMap<String, Gif>,
    held: &'a mut HashSet<String>,
}

/// WmpRuntime::load wants them all up front
fn read_prefs(skin_id: &str) -> HashMap<String, String> {
    IniStore::load().wmp_prefs(skin_id)
}

fn handle_actions(cx: &mut Ctx, skin_id: &str, actions: Vec<WmpAction>) {
    let pl = &cx.core.player;
    for a in actions {
        match a {
            WmpAction::Play => {
                if !pl.idle() {
                    pl.set_paused(false);
                } else if !pl.queue().is_empty() {
                    pl.play_at(pl.index().max(0) as usize);
                }
            }
            WmpAction::Pause => pl.set_paused(true),
            WmpAction::Stop => pl.stop(),
            WmpAction::Next => pl.next(),
            WmpAction::Previous => pl.previous(),
            WmpAction::Seek(s) => pl.seek(s),
            WmpAction::SetVolume(v) => pl.set_volume(v),
            WmpAction::SetMuted(m) => pl.set_muted(m),
            WmpAction::SetSpeed(s) => pl.set_speed(s),
            WmpAction::SetAudioEffects { eq, balance, width } => pl.set_audio_effects(&eq, balance, width),
            WmpAction::SetVideoAdjust { name, value } => pl.set_video_adjust(&name, value),
            WmpAction::ReturnToDefaultSkin => cx.ui.push(UiAction::RequestSkin("default".into())),
            WmpAction::Minimize => cx.ui.push(UiAction::MinimizeWindow),
            WmpAction::CloseApp => cx.ui.push(UiAction::QuitApp),
            WmpAction::OpenUrl(u) => cx.ui.push(UiAction::OpenUrl(u)),
            WmpAction::ShowError(s) => cx.ui.push(UiAction::Toast { text: s, kind: "error".into() }),
            WmpAction::PlayAt(i) => pl.play_at(i),
            WmpAction::SavePref { key, value } => cx.core.settings.lock().unwrap().set_wmp_pref(skin_id, &key, &value),
        }
    }
}

fn parse_color(s: &str) -> Option<Color32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            3 => Some(Color32::from_rgb(((v >> 8) & 15) as u8 * 17, ((v >> 4) & 15) as u8 * 17, (v & 15) as u8 * 17)),
            6 => Some(hx(v)),
            8 => Some(Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8)),
            _ => None,
        };
    }
    let c = match s.to_ascii_lowercase().as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "orange" => 0xffa500,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkblue" => 0x00008b,
        "darkgreen" => 0x006400,
        "darkred" => 0x8b0000,
        "brown" => 0xa52a2a,
        "pink" => 0xffc0cb,
        "gold" => 0xffd700,
        "transparent" => return Some(Color32::TRANSPARENT),
        _ => return None,
    };
    Some(hx(c))
}

fn color(c: &str, fallback: Color32) -> Color32 {
    if c.is_empty() || c.eq_ignore_ascii_case("none") {
        return fallback;
    }
    parse_color(c).unwrap_or(fallback)
}

fn texture(cx: &mut Ctx, env: &mut Env, key: String, make: impl FnOnce() -> Option<image::RgbaImage>) -> Option<(TextureId, Vec2)> {
    if let Some(t) = cx.assets.images.get_wmp_texture(&key) {
        return Some(t);
    }
    if env.failed.contains(&key) {
        return None;
    }
    match make() {
        Some(img) => {
            let size = vec2(img.width() as f32, img.height() as f32);
            let id = cx.assets.images.put_wmp_texture(&env.ctx, &key, &img);
            Some((id, size))
        }
        None => {
            env.failed.insert(key);
            None
        }
    }
}

fn decode_gif(path: String) -> Receiver<(image::RgbaImage, u32)> {
    // only a few wait here, a big gif would fill the memory
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    std::thread::spawn(move || {
        use image::{AnimationDecoder, ImageDecoder};
        let Some(mut dec) = std::fs::File::open(path).ok().and_then(|f| image::codecs::gif::GifDecoder::new(std::io::BufReader::new(f)).ok()) else { return };
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        if dec.set_limits(limits).is_err() {
            return;
        }
        let mut left = MAX_GIF_BYTES;
        for fr in dec.into_frames().flatten().take(300) {
            let (n, d) = fr.delay().numer_denom_ms();
            let ms = (n as f32 / d.max(1) as f32).round() as u32;
            let img = fr.into_buffer();
            left = left.saturating_sub(img.as_raw().len());
            if left == 0 || tx.send((img, if ms < 20 { 100 } else { ms })).is_err() {
                return;
            }
        }
    });
    rx
}

/// without the transparency color keyed out
fn gif_frame(cx: &mut Ctx, env: &mut Env, path: &str) -> Option<(TextureId, Vec2)> {
    let g = env.gifs.entry(path.to_string()).or_insert_with(|| Gif { frames: Vec::new(), total_ms: 0, size: Vec2::ZERO, rest: Some(decode_gif(path.to_string())) });
    if let Some(rest) = &g.rest {
        // two a frame, so the window keeps moving
        for _ in 0..2 {
            match rest.try_recv() {
                Ok((img, ms)) => {
                    let key = format!("gif:{path}#{}", g.frames.len());
                    g.size = vec2(img.width() as f32, img.height() as f32);
                    cx.assets.images.put_wmp_texture(&env.ctx, &key, &img);
                    g.total_ms += ms;
                    g.frames.push((key, ms));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    g.rest = None;
                    break;
                }
            }
        }
        env.ctx.request_repaint_after(Duration::from_millis(16));
    }
    // stands still until every frame is there
    let mut t = if g.total_ms > 0 && g.rest.is_none() { (env.time * 1000.0) as u32 % g.total_ms } else { 0 };
    let mut key = &g.frames.first()?.0;
    for (k, ms) in &g.frames {
        key = k;
        if t < *ms {
            break;
        }
        t -= ms;
    }
    if g.frames.len() > 1 {
        env.ctx.request_repaint_after(Duration::from_millis(30));
    }
    cx.assets.images.get_wmp_texture(key).map(|(id, _)| (id, g.size))
}

/// `map` keeps only one color of a mapping image
fn tex_for(cx: &mut Ctx, env: &mut Env, name: &str, keys: &[String], map: Option<(&str, &str)>) -> Option<(TextureId, Vec2)> {
    if name.is_empty() {
        return None;
    }
    let path = env.rt.resolve_file(name)?;
    let map_path = map.and_then(|(m, _)| env.rt.resolve_file(m));
    if map_path.is_none() && path.to_ascii_lowercase().ends_with(".gif") {
        return gif_frame(cx, env, &path);
    }
    let keys = keys.join(",");
    let map_color = map.map(|(_, c)| c.trim().trim_start_matches('#').to_ascii_lowercase()).unwrap_or_default();
    let key = format!("{path}|{keys}|{}|{map_color}", map_path.clone().unwrap_or_default());
    texture(cx, env, key, || wmp_process_image(&path, &[keys.as_str()], map_path.as_deref(), map_path.as_ref().map(|_| map_color.as_str()), None))
}

fn draw_tex(p: &Painter, pos: Pos2, tex: (TextureId, Vec2)) {
    p.image(tex.0, Rect::from_min_size(pos, tex.1), FULL_UV, Color32::WHITE);
}

fn pic(cx: &mut Ctx, env: &mut Env, p: &Painter, pos: Pos2, name: &str, keys: &[String]) {
    if let Some(t) = tex_for(cx, env, name, keys, None) {
        draw_tex(p, pos, t);
    }
}

fn font_for(face: &str, bold: bool, size: f32) -> FontId {
    let f = face.to_ascii_lowercase();
    if f.contains("courier") || f.contains("consolas") || f.contains("mono") || f.contains("lucida console") {
        FontId::new(size, FontFamily::Monospace)
    } else if bold {
        font_bold(size)
    } else {
        font_regular(size)
    }
}

fn px_size(el: &WmpElemState) -> f32 {
    (el.font_size * 4.0 / 3.0).round().max(6.0)
}

fn wmp(ui: &mut Ui, cx: &mut Ctx, full: Rect, skin: &mut SkinRt) {
    let ctx = ui.ctx().clone();
    let skin_id = skin.id.clone();
    let SkinRt { kind, failed, gifs, held, last_rt, last_win, pending, pending_frames, .. } = skin;
    let Kind::Wmp(rt) = kind else { return };

    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut acts = rt.tick(dt, &WmpPlayerSnapshot::from_player(cx.snap));

    // the main view and the app window size each other
    let (rw, rh) = rt.main_view_size();
    let win = (full.width().round(), full.height().round());
    if rw > 0.0 && rh > 0.0 && (rw, rh) != *last_rt {
        *last_rt = (rw, rh);
        *pending = Some((rw, rh));
        *pending_frames = 0;
        ctx.send_viewport_cmd(VC::InnerSize(vec2(rw, rh)));
    } else if win != *last_win {
        if *pending == Some(win) {
            *pending = None;
        } else if pending.is_none() {
            acts.extend(rt.on_resize(win.0, win.1));
        }
    }
    if pending.is_some() {
        *pending_frames += 1;
        if *pending_frames > 60 {
            *pending = None;
        }
    }
    *last_win = win;

    let live = cx.core.settings.lock().unwrap().visualizer && !cx.snap.paused && !cx.snap.idle;
    let mut env = Env {
        ctx: ctx.clone(),
        rt,
        els: rt.elements(),
        evs: Vec::new(),
        over: Vec::new(),
        any_hover: false,
        video_done: false,
        show_video: cx.snap.can_video && !cx.snap.audio_only,
        time: cx.time,
        live,
        failed,
        gifs,
        held,
    };
    let p = ui.painter().clone();
    if let Some(root) = rt.root_id() {
        draw_el(ui, cx, &mut env, &p, root, full.min, true);
    }
    // child windows in wmp, so they go over every skin image
    for (id, pos) in std::mem::take(&mut env.over) {
        draw_windowed(ui, cx, &mut env, id, pos);
    }
    if rt.is_resizable() {
        let corner = Rect::from_min_max(full.max - vec2(14.0, 14.0), full.max);
        let r = ui.interact(corner, Id::unique("wmp-resize"), Sense::click_and_drag());
        if r.hovered() {
            ctx.set_cursor_icon(CursorIcon::ResizeNwSe);
            env.any_hover = true;
        }
        if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(VC::BeginResize(egui::ResizeDirection::SouthEast));
        }
    }
    // a frameless skin drags from anywhere that isnt a control
    if !env.any_hover && ui.input(|i| i.pointer.primary_pressed()) && ctx.pointer_latest_pos().is_some_and(|pp| full.contains(pp)) {
        ctx.send_viewport_cmd(VC::StartDrag);
    }
    let evs = std::mem::take(&mut env.evs);
    drop(env);

    if !evs.is_empty() {
        ctx.request_repaint();
    }
    for ev in evs {
        let a = match ev {
            Ev::Hover(i, h) => rt.on_hover(i, h),
            Ev::Press(i, d) => rt.on_press(i, d),
            Ev::Click(i) => rt.on_click(i),
            Ev::Double(i) => rt.on_double_click(i),
            Ev::Slider(i, v, f) => rt.on_slider_change(i, v, f),
            Ev::Group { id, x, y, pressed, released } => rt.on_group_pointer(id, x, y, pressed, released),
            Ev::ListSelect(i, idx) => rt.on_listbox_select(i, idx),
            Ev::PlayAt(i) => rt.on_playlist_activate(i),
            Ev::TextWidth(i, w) => {
                rt.set_text_width(i, w);
                Vec::new()
            }
        };
        acts.extend(a);
    }
    handle_actions(cx, &skin_id, acts);
    ctx.request_repaint_after(Duration::from_millis(33));
}

fn draw_el(ui: &mut Ui, cx: &mut Ctx, env: &mut Env, painter: &Painter, id: usize, origin: Pos2, parent_enabled: bool) {
    let els = env.els;
    let el = &els[id];
    if !el.visible {
        return;
    }
    let enabled = parent_enabled && el.enabled;
    let pos = if el.kind == WmpKind::GroupItem { origin } else { origin + vec2(el.left, el.top) };
    let rect = Rect::from_min_size(pos, vec2(el.width, el.height));
    let mut p = painter.clone();
    p.multiply_opacity(el.opacity());
    if el.clips() {
        p.set_clip_rect(p.clip_rect().intersect(rect));
    }
    let hit_rect = rect.intersect(p.clip_rect());

    // the elements own area sits under its children
    if enabled && el.interactive && !el.passthrough && !matches!(el.kind, WmpKind::Group | WmpKind::GroupItem | WmpKind::Slider) && hit_rect.is_positive() {
        let resp = ui.interact(hit_rect, Id::unique(("wmp-el", id)), Sense::click());
        let hov = resp.hovered();
        env.any_hover |= hov;
        if hov != el.hover {
            env.evs.push(Ev::Hover(id, hov));
        }
        let down = resp.is_pointer_button_down_on();
        if down != el.pressed {
            env.evs.push(Ev::Press(id, down));
        }
        if resp.double_clicked() {
            env.evs.push(Ev::Double(id));
        } else if resp.clicked() {
            env.evs.push(Ev::Click(id));
        }
        if hov && el.cursor.eq_ignore_ascii_case("hand") {
            env.ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        let tip = el.tip();
        if hov && !tip.is_empty() {
            show_tip(ui, &resp, tip);
        }
    }

    let mut kids: Vec<usize> = el.children.clone();
    kids.sort_by(|a, b| els[*a].z_index.partial_cmp(&els[*b].z_index).unwrap_or(std::cmp::Ordering::Equal));
    for &k in kids.iter().filter(|k| els[**k].z_index < 0.0) {
        draw_el(ui, cx, env, &p, k, pos, enabled);
    }
    draw_body(ui, cx, env, &p, id, rect, enabled);
    for &k in kids.iter().filter(|k| els[**k].z_index >= 0.0) {
        draw_el(ui, cx, env, &p, k, pos, enabled);
    }
}

fn show_tip(_ui: &Ui, resp: &Response, tip: &str) {
    resp.clone().on_hover_text(tip.to_string());
}

fn draw_body(ui: &mut Ui, cx: &mut Ctx, env: &mut Env, p: &Painter, id: usize, rect: Rect, enabled: bool) {
    let els = env.els;
    let el = &els[id];
    match el.kind {
        WmpKind::Container => {
            if el.background_image.is_empty() {
                let c = color(&el.background_color, Color32::TRANSPARENT);
                if c.a() > 0 {
                    p.rect_filled(rect, 0.0, c);
                }
            } else {
                let keys = env.rt.effective_keys(id);
                if el.background_tiled {
                    if let Some(t) = tex_for(cx, env, &el.background_image, &keys, None) {
                        let tp = p.with_clip_rect(rect.intersect(p.clip_rect()));
                        let (tw, th) = (t.1.x.max(1.0), t.1.y.max(1.0));
                        let mut y = rect.top();
                        while y < rect.bottom() {
                            let mut x = rect.left();
                            while x < rect.right() {
                                draw_tex(&tp, pos2(x, y), t);
                                x += tw;
                            }
                            y += th;
                        }
                    }
                } else {
                    pic(cx, env, p, rect.min, &el.background_image, &keys);
                }
            }
        }
        WmpKind::Button => {
            let keys = env.rt.effective_keys(id);
            let img = env.rt.current_button_image(id);
            pic(cx, env, p, rect.min, &img, &keys);
        }
        WmpKind::Group => {
            let keys = env.rt.effective_keys(id);
            pic(cx, env, p, rect.min, &el.image, &keys);
            if enabled {
                group_mouse(ui, env, id, rect);
            }
        }
        WmpKind::GroupItem => {
            let (img, map, mcolor) = env.rt.current_group_item_image(id);
            if !img.is_empty() {
                if let Some(pid) = el.parent {
                    let keys = env.rt.effective_keys(pid);
                    if let Some(t) = tex_for(cx, env, &img, &keys, Some((&map, &mcolor))) {
                        draw_tex(p, rect.min, t);
                    }
                }
            }
        }
        WmpKind::Slider => draw_slider(ui, cx, env, p, id, rect, enabled),
        WmpKind::Text => draw_text(env, p, id, rect),
        WmpKind::Effects => {
            p.rect_filled(rect, 0.0, Color32::BLACK);
            let inner = rect.shrink(2.0);
            let count = ((inner.width() / 6.0).round() as usize).max(8);
            let name = format!("wmp-fx-{id}");
            hold(cx, env.held, &name, env.live);
            let levels = if env.live { cx.core.visualizer.levels(count, false) } else { Vec::new() };
            if env.live {
                env.ctx.request_repaint_after(Duration::from_millis(16));
            }
            let t = cx.theme;
            widgets::visualizer_bars(p, t, inner, &levels, count, t.primary_hover, theme::alpha(t.primary, 0.35), el.current_preset % 2 == 1, 1.0);
        }
        WmpKind::Video => {
            p.rect_filled(rect, 0.0, color(&el.background_color, Color32::BLACK));
            if !env.video_done && el.width > 0.0 && el.height > 0.0 {
                env.video_done = true;
                if env.show_video {
                    cx.video.paint(ui, &mut *cx.frame, rect, 0.0);
                }
            }
        }
        WmpKind::Playlist | WmpKind::Listbox => env.over.push((id, rect.min)),
    }
}

/// the mapping image has one color per element
fn group_mouse(ui: &mut Ui, env: &mut Env, id: usize, rect: Rect) {
    let eid = Id::unique(("wmp-group", id));
    let resp = ui.interact(rect.intersect(ui.painter().clip_rect()), eid, Sense::click_and_drag());
    let down = resp.is_pointer_button_down_on();
    let was: bool = env.ctx.data(|d| d.get_temp(eid.with("down"))).unwrap_or(false);
    env.ctx.data_mut(|d| d.insert_temp(eid.with("down"), down));
    let ptr = env.ctx.pointer_latest_pos();
    let hit = env.rt.group_hit(id);
    if resp.hovered() || down || was || hit.is_some() {
        let local = if resp.hovered() || down || was { ptr.map(|pp| pp - rect.min) } else { None };
        let (x, y) = local.map_or((-1.0, -1.0), |l| (l.x, l.y));
        env.evs.push(Ev::Group { id, x, y, pressed: (down && !was).then_some(true), released: was && !down });
    }
    if let Some(h) = hit {
        env.any_hover = true;
        let k = &env.els[h];
        if k.cursor.eq_ignore_ascii_case("hand") {
            env.ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        if !k.tip().is_empty() && resp.hovered() {
            show_tip(ui, &resp, k.tip());
        }
    }
}

fn draw_slider(ui: &mut Ui, cx: &mut Ctx, env: &mut Env, p: &Painter, id: usize, rect: Rect, enabled: bool) {
    let els = env.els;
    let el = &els[id];
    let keys = env.rt.effective_keys(id);
    let vertical = el.direction.eq_ignore_ascii_case("vertical");
    let thumb_name = env.rt.current_slider_thumb_image(id);
    let thumb = tex_for(cx, env, &thumb_name, &keys, None);
    let tsize = thumb.map_or(Vec2::ZERO, |t| t.1);
    let span = if vertical { rect.height() } else { rect.width() };
    let thumb_len = if vertical { tsize.y } else { tsize.x };
    let lo = el.border_size;
    let hi = lo.max(span - el.border_size - thumb_len);
    let fraction = if el.max > el.min { (((el.num_value - el.min) / (el.max - el.min)).clamp(0.0, 1.0)) as f32 } else { 0.0 };
    let tpos = if vertical { hi - fraction * (hi - lo) } else { lo + fraction * (hi - lo) };

    pic(cx, env, p, rect.min, &el.background_image, &keys);
    let fg_clip = if vertical {
        let y = tpos + thumb_len / 2.0;
        Rect::from_min_max(pos2(rect.left(), rect.top() + y), rect.max)
    } else {
        Rect::from_min_max(rect.min, pos2(rect.left() + tpos + thumb_len / 2.0, rect.bottom()))
    };
    let fp = p.with_clip_rect(fg_clip.intersect(p.clip_rect()));
    pic(cx, env, &fp, rect.min, &el.foreground_image, &keys);
    if let Some(t) = thumb {
        let tp = if vertical { pos2(rect.left() + (rect.width() - tsize.x) / 2.0, rect.top() + tpos) } else { pos2(rect.left() + tpos, rect.top() + (rect.height() - tsize.y) / 2.0) };
        draw_tex(p, tp, t);
    }

    let hit = rect.intersect(p.clip_rect());
    if !enabled || !hit.is_positive() {
        return;
    }
    let eid = Id::unique(("wmp-slider", id));
    let resp = ui.interact(hit, eid, Sense::click_and_drag());
    let hov = resp.hovered();
    env.any_hover |= hov;
    if hov != el.hover {
        env.evs.push(Ev::Hover(id, hov));
    }
    let down = resp.is_pointer_button_down_on();
    let was: bool = env.ctx.data(|d| d.get_temp(eid.with("down"))).unwrap_or(false);
    let last: f64 = env.ctx.data(|d| d.get_temp(eid.with("v"))).unwrap_or(0.0);
    let value_at = |pp: Pos2| -> f64 {
        let l = pp - rect.min;
        let q = (if vertical { l.y } else { l.x }) - thumb_len / 2.0;
        let f = if hi > lo { ((q - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 } as f64;
        el.min + (if vertical { 1.0 - f } else { f }) * (el.max - el.min)
    };
    let ptr = env.ctx.pointer_latest_pos();
    if down {
        if let Some(v) = ptr.map(value_at) {
            if !was || v != last {
                env.evs.push(Ev::Slider(id, v, false));
                env.ctx.data_mut(|d| d.insert_temp(eid.with("v"), v));
            }
        }
    } else if was {
        let v = ptr.map_or(last, value_at);
        env.evs.push(Ev::Slider(id, v, true));
    }
    env.ctx.data_mut(|d| d.insert_temp(eid.with("down"), down));
    let tip = el.tip();
    if hov && !tip.is_empty() {
        show_tip(ui, &resp, tip);
    }
}

fn draw_text(env: &mut Env, p: &Painter, id: usize, rect: Rect) {
    let el = &env.els[id];
    let tp = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let bg = color(&el.background_color, Color32::TRANSPARENT);
    if bg.a() > 0 {
        tp.rect_filled(rect, 0.0, bg);
    }
    let text = el.value.clone();
    let c = color(if el.hover && !el.hover_foreground_color.is_empty() { &el.hover_foreground_color } else { &el.foreground_color }, Color32::BLACK);
    let bold = el.font_style.to_ascii_lowercase().contains("bold");
    let font = font_for(&el.font_face, bold, px_size(el));
    let fmt = |job: &mut LayoutJob| {
        for s in &mut job.sections {
            s.format.italics = el.font_style.to_ascii_lowercase().contains("italic");
            if el.font_style.to_ascii_lowercase().contains("underline") {
                s.format.underline = Stroke::new(1.0, c);
            }
        }
    };
    let mut one = LayoutJob::simple_singleline(text.clone(), font.clone(), c);
    fmt(&mut one);
    let natural = tp.layout_job(one);
    let tw = natural.size().x;
    if (tw - el.text_width).abs() > 0.5 {
        env.evs.push(Ev::TextWidth(id, tw));
    }
    let just = el.justification.to_ascii_lowercase();
    if el.word_wrap {
        let mut job = LayoutJob::simple(text, font, c, rect.width().max(1.0));
        job.halign = match just.as_str() {
            "center" => Align::Center,
            "right" => Align::RIGHT,
            _ => Align::LEFT,
        };
        fmt(&mut job);
        let g = tp.layout_job(job);
        let x = match just.as_str() {
            "center" => rect.center().x,
            "right" => rect.right(),
            _ => rect.left(),
        };
        tp.galley(pos2(x, rect.top()), g, c);
        return;
    }
    let marquee = el.scrolling && tw > rect.width();
    let x = if marquee {
        let w = rect.width();
        let dur = ((w + tw) / el.scrolling_amount.max(1.0) * el.scrolling_delay.max(10.0)).max(1.0) as f64;
        let phase = ((env.time * 1000.0) % dur / dur) as f32;
        env.ctx.request_repaint();
        w + (-tw - w) * phase
    } else {
        match just.as_str() {
            "center" => (rect.width() - tw) / 2.0,
            "right" => rect.width() - tw,
            _ => 0.0,
        }
    };
    tp.galley(pos2(rect.left() + x, rect.top()), natural, c);
}

fn draw_windowed(ui: &mut Ui, cx: &mut Ctx, env: &mut Env, id: usize, pos: Pos2) {
    let els = env.els;
    let el = &els[id];
    let rect = Rect::from_min_size(pos, vec2(el.width, el.height));
    if !rect.is_positive() {
        return;
    }
    let mut p = ui.painter().clone();
    p.multiply_opacity(el.opacity());
    p.rect_filled(rect, 0.0, color(&el.background_color, Color32::WHITE));
    let fg = color(&el.foreground_color, Color32::BLACK);
    let playlist = el.kind == WmpKind::Playlist;
    let inner = if playlist { rect.shrink(2.0) } else { rect };
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(("wmp-list", id)));
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    child.set_opacity(el.opacity());
    let ui = &mut child;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let font = if playlist { FontId::new(11.0, FontFamily::Proportional) } else { font_for(&el.font_face, false, px_size(el)) };
    let queue: Vec<String> = if playlist { cx.snap.queue.iter().enumerate().map(|(i, t)| format!("{}. {}", i + 1, t.display_title())).collect() } else { Vec::new() };
    let count = if playlist { queue.len() } else { el.items.len() };
    ScrollArea::vertical().id_salt(("wmp-scroll", id)).auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
        for i in 0..count {
            let selected = !playlist && i as i32 == el.selected_item;
            let g_font = if playlist && i as i32 == cx.snap.index { font_bold(11.0) } else { font.clone() };
            let col = if selected { Color32::WHITE } else { fg };
            let text = if playlist { queue[i].as_str() } else { el.items[i].as_str() };
            let g = elided(&p, text, g_font, col, inner.width() - if playlist { 0.0 } else { 2.0 });
            let h = if playlist { g.size().y } else { 14.0 };
            let (r, resp) = ui.allocate_exact_size(vec2(inner.width(), h), Sense::click());
            env.any_hover |= resp.hovered();
            if selected {
                p.rect_filled(r, 0.0, hx(0x3399ff));
            }
            let ty = if playlist { r.top() } else { r.center().y - g.size().y / 2.0 };
            p.with_clip_rect(r.intersect(inner)).galley(pos2(r.left() + if playlist { 0.0 } else { 2.0 }, ty), g, col);
            if playlist {
                if resp.double_clicked() {
                    env.evs.push(Ev::PlayAt(i));
                }
            } else {
                if resp.clicked() {
                    env.evs.push(Ev::ListSelect(id, i as i32));
                }
                if resp.double_clicked() {
                    env.evs.push(Ev::Double(id));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gifs_are_read_on_another_thread() {
        let path = std::env::temp_dir().join(format!("orang_gif_{}.gif", std::process::id()));
        let mut enc = image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
        let delay = image::Delay::from_numer_denom_ms(50, 1);
        let frame = |c| image::Frame::from_parts(image::RgbaImage::from_pixel(8, 6, image::Rgba([c, 0, 0, 255])), 0, 0, delay);
        enc.encode_frames((0..10).map(|i| frame(i * 20))).unwrap();
        drop(enc);
        let frames: Vec<_> = decode_gif(path.to_string_lossy().to_string()).iter().collect();
        assert_eq!(frames.len(), 10);
        assert!(frames.iter().all(|(img, ms)| img.dimensions() == (8, 6) && *ms == 50));
        std::fs::write(&path, "GIF89a").unwrap();
        assert_eq!(decode_gif(path.to_string_lossy().to_string()).iter().count(), 0);
        let _ = std::fs::remove_file(&path);
    }
}
