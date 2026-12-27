use crate::theme;
use eframe::egui::{
    self, Color32, ColorImage, FontData, FontDefinitions, FontFamily, TextureHandle, TextureId,
    TextureOptions, Vec2,
    epaint::text::{FontTweak, VariationCoords},
};
use image::{RgbaImage, imageops::FilterType};
use resvg::{tiny_skia, usvg};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const INTER_TTF: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");
const TINY5_TTF: &[u8] = include_bytes!("../../../assets/fonts/Tiny5.ttf");
/// in front of a source it asks for the darker karaoke backdrop
pub const DARK_PREFIX: &str = "dark|";
pub const LOGO_SVG: &str = include_str!("../../../assets/logo.svg");

pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions(&[]));
    // they are big, so not on the ui thread
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let system = system_fonts();
        if !system.is_empty() {
            ctx.set_fonts(font_definitions(&system));
            ctx.request_repaint();
        }
    });
}

/// fonts for scripts that Inter doesnt have
fn system_fonts() -> Vec<Arc<FontData>> {
    let mut found: Vec<(String, u32)> = Vec::new();
    #[cfg(unix)]
    for lang in ["ja", "ko", "zh-cn", "ar", "he", "th", "hi", "ka", "hy", "bn", "ta"] {
        let Ok(out) = std::process::Command::new("fc-match").args(["-f", "%{file}|%{index}", &format!(":lang={lang}")]).output() else {
            break;
        };
        let out = String::from_utf8_lossy(&out.stdout);
        if let Some((path, index)) = out.split_once('|') {
            // the high bits name a variable fonts instance
            let font = (path.to_owned(), index.trim().parse::<u32>().unwrap_or(0) & 0xffff);
            if !found.contains(&font) {
                found.push(font);
            }
        }
    }
    #[cfg(windows)]
    for name in ["YuGothR.ttc", "msyh.ttc", "malgun.ttf", "segoeui.ttf", "LeelawUI.ttf", "Nirmala.ttc"] {
        found.push((format!("C:\\Windows\\Fonts\\{name}"), 0));
    }
    found
        .into_iter()
        .filter_map(|(path, index)| {
            let mut data = FontData::from_owned(std::fs::read(path).ok()?);
            data.index = index;
            Some(Arc::new(data))
        })
        .collect()
}

fn font_definitions(system: &[Arc<FontData>]) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    let make_inter = |weight: f32| -> Arc<FontData> {
        Arc::new(FontData::from_static(INTER_TTF).tweak(FontTweak {
            coords: VariationCoords::new([(b"wght", weight)]),
            ..Default::default()
        }))
    };

    fonts
        .font_data
        .insert("inter-regular".to_owned(), make_inter(400.0));
    fonts
        .font_data
        .insert("inter-medium".to_owned(), make_inter(500.0));
    fonts
        .font_data
        .insert("inter-semibold".to_owned(), make_inter(600.0));
    fonts
        .font_data
        .insert("inter-bold".to_owned(), make_inter(700.0));
    fonts
        .font_data
        .insert("inter-black".to_owned(), make_inter(900.0));

    let mut base_fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (i, data) in system.iter().enumerate() {
        let name = format!("system-{i}");
        fonts.font_data.insert(name.clone(), data.clone());
        base_fallbacks.push(name);
    }

    let mut proportional = vec!["inter-regular".to_owned()];
    proportional.extend(base_fallbacks.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    for (family_name, font_key) in [
        ("Inter-Medium", "inter-medium"),
        ("Inter-SemiBold", "inter-semibold"),
        ("Inter-Bold", "inter-bold"),
        ("Inter-Black", "inter-black"),
    ] {
        let mut chain = vec![font_key.to_owned(), "inter-regular".to_owned()];
        chain.extend(base_fallbacks.iter().cloned());
        fonts
            .families
            .insert(FontFamily::Name(family_name.into()), chain);
    }

    // its dots have to stay on whole pixels
    let tweak = FontTweak { hinting: Some(false), subpixel_binning: Some(false), ..Default::default() };
    fonts.font_data.insert("tiny5".to_owned(), Arc::new(FontData::from_static(TINY5_TTF).tweak(tweak)));
    let mut chain = vec!["tiny5".to_owned(), "inter-bold".to_owned()];
    chain.extend(base_fallbacks);
    fonts.families.insert(FontFamily::Name("Tiny5".into()), chain);

    fonts
}

pub fn icon_svg(name: &str) -> Option<&'static str> {
    Some(match name {
        "arrow-down-up" => include_str!("../../../assets/icons/arrow-down-up.svg"),
        "audio-waveform" => include_str!("../../../assets/icons/audio-waveform.svg"),
        "square-fill" => include_str!("../../../assets/icons/square-fill.svg"),
        "check" => include_str!("../../../assets/icons/check.svg"),
        "chevron-down" => include_str!("../../../assets/icons/chevron-down.svg"),
        "chevron-left" => include_str!("../../../assets/icons/chevron-left.svg"),
        "chevron-right" => include_str!("../../../assets/icons/chevron-right.svg"),
        "circle-alert" => include_str!("../../../assets/icons/circle-alert.svg"),
        "clock" => include_str!("../../../assets/icons/clock.svg"),
        "cloud-download" => include_str!("../../../assets/icons/cloud-download.svg"),
        "cloud-off" => include_str!("../../../assets/icons/cloud-off.svg"),
        "copy" => include_str!("../../../assets/icons/copy.svg"),
        "disc-3" => include_str!("../../../assets/icons/disc-3.svg"),
        "download" => include_str!("../../../assets/icons/download.svg"),
        "ellipsis" => include_str!("../../../assets/icons/ellipsis.svg"),
        "external-link" => include_str!("../../../assets/icons/external-link.svg"),
        "file-audio" => include_str!("../../../assets/icons/file-audio.svg"),
        "folder" => include_str!("../../../assets/icons/folder.svg"),
        "funnel" => include_str!("../../../assets/icons/funnel.svg"),
        "gauge" => include_str!("../../../assets/icons/gauge.svg"),
        "hard-drive" => include_str!("../../../assets/icons/hard-drive.svg"),
        "headphones" => include_str!("../../../assets/icons/headphones.svg"),
        "heart-fill" => include_str!("../../../assets/icons/heart-fill.svg"),
        "heart" => include_str!("../../../assets/icons/heart.svg"),
        "house" => include_str!("../../../assets/icons/house.svg"),
        "image" => include_str!("../../../assets/icons/image.svg"),
        "library" => include_str!("../../../assets/icons/library.svg"),
        "link" => include_str!("../../../assets/icons/link.svg"),
        "list-music" => include_str!("../../../assets/icons/list-music.svg"),
        "list-plus" => include_str!("../../../assets/icons/list-plus.svg"),
        "loader-circle" => include_str!("../../../assets/icons/loader-circle.svg"),
        "log-in" => include_str!("../../../assets/icons/log-in.svg"),
        "log-out" => include_str!("../../../assets/icons/log-out.svg"),
        "maximize" => include_str!("../../../assets/icons/maximize.svg"),
        "mic-vocal" => include_str!("../../../assets/icons/mic-vocal.svg"),
        "minus" => include_str!("../../../assets/icons/minus.svg"),
        "minimize-2" => include_str!("../../../assets/icons/minimize-2.svg"),
        "minimize" => include_str!("../../../assets/icons/minimize.svg"),
        "moon" => include_str!("../../../assets/icons/moon.svg"),
        "music" => include_str!("../../../assets/icons/music.svg"),
        "palette" => include_str!("../../../assets/icons/palette.svg"),
        "pause-fill" => include_str!("../../../assets/icons/pause-fill.svg"),
        "pause" => include_str!("../../../assets/icons/pause.svg"),
        "picture-in-picture-2" => include_str!("../../../assets/icons/picture-in-picture-2.svg"),
        "pin" => include_str!("../../../assets/icons/pin.svg"),
        "play-fill" => include_str!("../../../assets/icons/play-fill.svg"),
        "play" => include_str!("../../../assets/icons/play.svg"),
        "plus" => include_str!("../../../assets/icons/plus.svg"),
        "refresh-cw" => include_str!("../../../assets/icons/refresh-cw.svg"),
        "repeat-1" => include_str!("../../../assets/icons/repeat-1.svg"),
        "repeat" => include_str!("../../../assets/icons/repeat.svg"),
        "search" => include_str!("../../../assets/icons/search.svg"),
        "settings" => include_str!("../../../assets/icons/settings.svg"),
        "shuffle" => include_str!("../../../assets/icons/shuffle.svg"),
        "skip-back-fill" => include_str!("../../../assets/icons/skip-back-fill.svg"),
        "skip-back" => include_str!("../../../assets/icons/skip-back.svg"),
        "skip-forward-fill" => include_str!("../../../assets/icons/skip-forward-fill.svg"),
        "skip-forward" => include_str!("../../../assets/icons/skip-forward.svg"),
        "sliders-horizontal" => include_str!("../../../assets/icons/sliders-horizontal.svg"),
        "trash-2" => include_str!("../../../assets/icons/trash-2.svg"),
        "users" => include_str!("../../../assets/icons/users.svg"),
        "user" => include_str!("../../../assets/icons/user.svg"),
        "video" => include_str!("../../../assets/icons/video.svg"),
        "volume-1" => include_str!("../../../assets/icons/volume-1.svg"),
        "volume-2" => include_str!("../../../assets/icons/volume-2.svg"),
        "volume-x" => include_str!("../../../assets/icons/volume-x.svg"),
        "wifi-off" => include_str!("../../../assets/icons/wifi-off.svg"),
        "x" => include_str!("../../../assets/icons/x.svg"),
        _ => return None,
    })
}

#[cfg(test)]
const ALL_ICON_NAMES: &[&str] = &[
    "arrow-down-up",
    "audio-waveform",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "circle-alert",
    "clock",
    "cloud-download",
    "cloud-off",
    "copy",
    "disc-3",
    "download",
    "ellipsis",
    "external-link",
    "file-audio",
    "folder",
    "funnel",
    "gauge",
    "hard-drive",
    "headphones",
    "heart-fill",
    "heart",
    "house",
    "image",
    "library",
    "link",
    "list-music",
    "list-plus",
    "loader-circle",
    "log-in",
    "log-out",
    "maximize",
    "mic-vocal",
    "minimize-2",
    "minimize",
    "moon",
    "music",
    "palette",
    "pause-fill",
    "pause",
    "picture-in-picture-2",
    "pin",
    "play-fill",
    "play",
    "plus",
    "refresh-cw",
    "repeat-1",
    "repeat",
    "search",
    "settings",
    "shuffle",
    "skip-back-fill",
    "skip-back",
    "skip-forward-fill",
    "skip-forward",
    "sliders-horizontal",
    "trash-2",
    "users",
    "user",
    "video",
    "volume-1",
    "volume-2",
    "volume-x",
    "wifi-off",
    "x",
];

pub(crate) fn rasterize_svg_pixmap(svg_text: &str, px: u32, tint_white: bool) -> Option<tiny_skia::Pixmap> {
    if px == 0 {
        return None;
    }
    let replaced;
    let src = if tint_white {
        replaced = svg_text.replace("currentColor", "#ffffff");
        replaced.as_str()
    } else {
        svg_text
    };
    let opt = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_str(src, &opt, &resolvers).ok()?;
    let sz = tree.size();
    if sz.width() <= 0.0 || sz.height() <= 0.0 {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let scale = (px as f32 / sz.width()).min(px as f32 / sz.height());
    let tx = (px as f32 - sz.width() * scale) * 0.5;
    let ty = (px as f32 - sz.height() * scale) * 0.5;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

pub fn render_app_icon_rgba(size: u32) -> Option<Vec<u8>> {
    let pixmap = rasterize_svg_pixmap(LOGO_SVG, size, false)?;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for px in pixmap.data().chunks_exact(4) {
        let a = px[3];
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(px);
        } else {
            let inv = 255.0 / a as f32;
            rgba.push((px[0] as f32 * inv).round().min(255.0) as u8);
            rgba.push((px[1] as f32 * inv).round().min(255.0) as u8);
            rgba.push((px[2] as f32 * inv).round().min(255.0) as u8);
            rgba.push(a);
        }
    }
    Some(rgba)
}

#[derive(Default)]
pub struct IconCache {
    textures: HashMap<(String, u32), TextureHandle>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&mut self, ctx: &egui::Context, name: &str, logical_size: f32) -> Option<TextureId> {
        if name.is_empty() {
            return None;
        }
        if name == "logo" {
            return self.logo(ctx, logical_size);
        }
        let px = (logical_size * ctx.pixels_per_point())
            .round()
            .clamp(8.0, 512.0) as u32;
        let key = (name.to_owned(), px);
        if let Some(handle) = self.textures.get(&key) {
            return Some(handle.id());
        }
        let svg = icon_svg(name)?;
        let pixmap = rasterize_svg_pixmap(svg, px, true)?;
        let image = ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data());
        let handle = ctx.load_texture(format!("orang-icon:{name}@{px}"), image, TextureOptions::LINEAR);
        let id = handle.id();
        self.textures.insert(key, handle);
        Some(id)
    }

    pub fn logo(&mut self, ctx: &egui::Context, logical_size: f32) -> Option<TextureId> {
        let px = (logical_size * ctx.pixels_per_point())
            .round()
            .clamp(16.0, 512.0) as u32;
        let key = ("__orang_logo__".to_owned(), px);
        if let Some(handle) = self.textures.get(&key) {
            return Some(handle.id());
        }
        let pixmap = rasterize_svg_pixmap(LOGO_SVG, px, false)?;
        let image = ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data());
        let handle = ctx.load_texture(format!("orang-logo@{px}"), image, TextureOptions::LINEAR);
        let id = handle.id();
        self.textures.insert(key, handle);
        Some(id)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CoverTexture {
    pub id: TextureId,
    pub size: Vec2,
    /// seconds since it first showed
    pub age: f32,
}

const BACKDROP_PX: u32 = 256;
/// asks for the blurred backdrop instead of a cover size
const BACKDROP: u32 = 0;
const MAX_TEXTURE_BYTES: usize = 96 << 20;
const MAX_DISK_BYTES: u64 = 200 << 20;
const MAX_LOADS: usize = 4;
const RETRY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// power of two steps, so a resize doesnt load the cover every time
fn cover_px(points: f32, pixels_per_point: f32) -> u32 {
    ((points * pixels_per_point).ceil().max(1.0) as u32).next_power_of_two().clamp(64, 1024)
}

struct Loaded {
    source: String,
    px: u32,
    // picture, whether it is as big as it gets, tint
    result: Option<(ColorImage, bool, Option<Color32>)>,
}

struct Tex {
    px: u32,
    full: bool,
    handle: TextureHandle,
    born: Option<Instant>,
    last_used: u64,
}

impl Tex {
    fn bytes(&self) -> usize {
        let [w, h] = self.handle.resolution();
        w * h * 4
    }
}

struct Wanted {
    source: String,
    px: u32,
    last_wanted: u64,
}

pub struct ImageCache {
    runtime: Option<tokio::runtime::Runtime>,
    http: reqwest::Client,
    tx: mpsc::Sender<Loaded>,
    rx: mpsc::Receiver<Loaded>,
    covers: HashMap<String, Vec<Tex>>,
    tints: HashMap<String, Option<Color32>>,
    queue: Vec<Wanted>,
    running: HashSet<String>,
    failed: HashMap<String, Instant>,
    wmp_textures: HashMap<String, (TextureHandle, Vec2)>,
    tick: u64,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageCache {
    pub fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("orang-img")
            .enable_all()
            .build()
            .ok();

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("OrangPlayer/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();

        let (tx, rx) = mpsc::channel();
        let dir = orang_core::paths::cover_cache_dir();
        orang_core::paths::ensure_dir(&dir);
        if let Some(rt) = &runtime {
            rt.spawn_blocking(move || trim_folder(&dir, MAX_DISK_BYTES));
        }

        Self {
            runtime,
            http,
            tx,
            rx,
            covers: HashMap::new(),
            tints: HashMap::new(),
            queue: Vec::new(),
            running: HashSet::new(),
            failed: HashMap::new(),
            wmp_textures: HashMap::new(),
            tick: 0,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.tick += 1;
        while let Ok(done) = self.rx.try_recv() {
            self.running.remove(done.source.trim_start_matches(DARK_PREFIX));
            let Some((image, full, tint)) = done.result else {
                self.failed.insert(done.source, Instant::now());
                continue;
            };
            let handle = ctx.load_texture(format!("orang-cover:{}@{}", hash_key(&done.source), done.px), image, TextureOptions::LINEAR);
            self.tints.insert(done.source.clone(), tint);
            let sizes = self.covers.entry(done.source).or_default();
            let first = done.px == BACKDROP || sizes.iter().all(|t| t.px == BACKDROP);
            sizes.retain(|t| t.px != done.px);
            sizes.push(Tex { px: done.px, full, handle, born: first.then(Instant::now), last_used: self.tick });
            self.evict();
        }
        // covers that scrolled away before their turn arent loaded
        let tick = self.tick;
        self.queue.retain(|w| w.last_wanted + 2 >= tick);
        let mut i = self.queue.len();
        while i > 0 && self.running.len() < MAX_LOADS {
            i -= 1;
            if !self.running.contains(self.queue[i].source.trim_start_matches(DARK_PREFIX)) {
                let w = self.queue.remove(i);
                self.load(ctx, w.source, w.px);
            }
        }
    }

    fn just_failed(&self, ctx: &egui::Context, source: &str) -> bool {
        let Some(left) = self.failed.get(source).and_then(|at| RETRY.checked_sub(at.elapsed())) else {
            return false;
        };
        // nothing else draws a paused window again, and egui wakes up a frame early
        ctx.request_repaint_after(left + Duration::from_millis(100));
        true
    }

    fn want(&mut self, ctx: &egui::Context, source: &str, px: u32) {
        if self.just_failed(ctx, source) {
            return;
        }
        if let Some(w) = self.queue.iter_mut().find(|w| w.px == px && w.source == source) {
            w.last_wanted = self.tick;
            return;
        }
        // the finished load repaints, what is missing asks again then
        if self.running.contains(source.trim_start_matches(DARK_PREFIX)) {
            return;
        }
        self.failed.remove(source);
        self.queue.push(Wanted { source: source.to_owned(), px, last_wanted: self.tick });
        ctx.request_repaint();
    }

    fn texture(&mut self, ctx: &egui::Context, source: &str, px: u32) -> Option<CoverTexture> {
        if source.is_empty() {
            return None;
        }
        let tick = self.tick;
        let mut fits = false;
        let mut found = None;
        if let Some(sizes) = self.covers.get_mut(source) {
            fits = sizes.iter().any(|t| t.px == px || (px != BACKDROP && t.px != BACKDROP && t.full && t.px < px));
            // the nearest size until the right one is there
            found = sizes
                .iter_mut()
                .filter(|t| (t.px == BACKDROP) == (px == BACKDROP))
                .min_by_key(|t| t.px.abs_diff(px))
                .map(|t| {
                    t.last_used = tick;
                    let age = t.born.map_or(f32::MAX, |b| b.elapsed().as_secs_f32());
                    CoverTexture { id: t.handle.id(), size: t.handle.resolution_vec2(), age }
                });
        }
        if !fits {
            self.want(ctx, source, px);
        }
        found
    }

    pub fn get(&mut self, ctx: &egui::Context, source: &str, points: f32) -> Option<CoverTexture> {
        self.texture(ctx, source, cover_px(points, ctx.pixels_per_point()))
    }

    pub fn get_backdrop(&mut self, ctx: &egui::Context, source: &str) -> Option<CoverTexture> {
        self.texture(ctx, source, BACKDROP)
    }

    /// none while loading, Some(None) when the cover has no tint
    pub fn art_tint(&mut self, ctx: &egui::Context, source: &str) -> Option<Option<Color32>> {
        if source.is_empty() || self.just_failed(ctx, source) {
            return Some(None);
        }
        let tint = self.tints.get(source).copied();
        if tint.is_none() {
            self.want(ctx, source, 64);
        }
        tint
    }

    pub fn put_wmp_texture(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        img: &RgbaImage,
    ) -> TextureId {
        let w = img.width() as usize;
        let h = img.height() as usize;
        let color_img = ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
        let handle = ctx.load_texture(
            format!("orang-wmp:{key}"),
            color_img,
            TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.wmp_textures
            .insert(key.to_owned(), (handle, Vec2::new(w as f32, h as f32)));
        id
    }

    pub fn get_wmp_texture(&self, key: &str) -> Option<(TextureId, Vec2)> {
        self.wmp_textures.get(key).map(|(h, sz)| (h.id(), *sz))
    }

    pub fn clear_wmp_textures(&mut self) {
        self.wmp_textures.clear();
    }

    fn load(&mut self, ctx: &egui::Context, source: String, px: u32) {
        let Some(rt) = &self.runtime else {
            self.failed.insert(source, Instant::now());
            return;
        };
        self.running.insert(source.trim_start_matches(DARK_PREFIX).to_owned());
        let http = self.http.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        rt.spawn(async move {
            let dark = source.starts_with(DARK_PREFIX);
            let bytes = fetch_source_bytes(&http, source.trim_start_matches(DARK_PREFIX)).await;
            let result = tokio::task::spawn_blocking(move || {
                let img = image::load_from_memory(&bytes?).ok()?.to_rgba8();
                let tint = theme::sample_art_tint_rgba(&img);
                let full = img.width().min(img.height()) <= px;
                let img = if px == BACKDROP { make_blurred_backdrop(&img, dark) } else { downscale_if_needed(img, px) };
                let size = [img.width() as usize, img.height() as usize];
                Some((ColorImage::from_rgba_unmultiplied(size, img.as_raw()), full, tint))
            })
            .await
            .ok()
            .flatten();
            let _ = tx.send(Loaded { source, px, result });
            ctx.request_repaint();
        });
    }

    fn evict(&mut self) {
        let mut total: usize = self.covers.values().flatten().map(Tex::bytes).sum();
        if total <= MAX_TEXTURE_BYTES {
            return;
        }
        let mut by_age: Vec<(u64, String, u32)> =
            self.covers.iter().flat_map(|(k, v)| v.iter().map(move |t| (t.last_used, k.clone(), t.px))).collect();
        by_age.sort();
        for (used, source, px) in by_age {
            // what the last frame drew stays, however big it is
            if total <= MAX_TEXTURE_BYTES * 3 / 4 || used + 2 >= self.tick {
                break;
            }
            if let Some(sizes) = self.covers.get_mut(&source) {
                total -= sizes.iter().filter(|t| t.px == px).map(Tex::bytes).sum::<usize>();
                sizes.retain(|t| t.px != px);
                if sizes.is_empty() {
                    self.covers.remove(&source);
                }
            }
        }
    }
}

/// the oldest files go first
fn trim_folder(dir: &Path, max: u64) {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                dirs.push(e.path());
            } else if let Ok(at) = meta.modified() {
                files.push((at, meta.len(), e.path()));
            }
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= max {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

#[derive(Default)]
pub struct Assets {
    pub icons: IconCache,
    pub images: ImageCache,
}

impl Assets {
    pub fn new() -> Self {
        Self {
            icons: IconCache::new(),
            images: ImageCache::new(),
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.images.poll(ctx);
    }
}

async fn fetch_source_bytes(http: &reqwest::Client, source: &str) -> Option<Vec<u8>> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let cache_path = cover_disk_cache_path(source);
        if let Ok(bytes) = tokio::fs::read(&cache_path).await {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
        let resp = http.get(source).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?.to_vec();
        if bytes.is_empty() {
            return None;
        }
        // the same cover can load twice at once, so no shared name
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = cache_path.with_extension(format!("{n}.tmp"));
        if let Some(parent) = cache_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        if tokio::fs::write(&tmp, &bytes).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, &cache_path).await;
        }
        Some(bytes)
    } else {
        let local = orang_core::paths::from_file_url(source);
        tokio::fs::read(&local).await.ok()
    }
}

pub fn cover_disk_cache_path(url: &str) -> PathBuf {
    orang_core::paths::cover_cache_dir().join(format!("{}.img", hash_key(url)))
}

fn hash_key(s: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in s.as_bytes() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 = h2.wrapping_mul(0x100000001b3);
        h2 ^= (b as u64).wrapping_add(0x9e3779b9);
    }
    format!("{h1:016x}{h2:016x}")
}

/// the shorter side becomes `side`, it gets cropped to a square later
fn downscale_if_needed(img: RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let short = w.min(h);
    if short <= side {
        return img;
    }
    let scale = side as f32 / short as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&img, nw, nh, FilterType::Triangle)
}

fn make_blurred_backdrop(src: &RgbaImage, dark: bool) -> RgbaImage {
    let (w, h) = src.dimensions();
    let scale = (BACKDROP_PX as f32 / w.max(1) as f32).min(BACKDROP_PX as f32 / h.max(1) as f32);
    let nw = ((w as f32 * scale).round() as u32).clamp(16, BACKDROP_PX);
    let nh = ((h as f32 * scale).round() as u32).clamp(16, BACKDROP_PX);
    let mut img = image::imageops::resize(src, nw, nh, FilterType::Triangle);

    // three box passes look close to a gaussian
    let radius = 3usize;
    for _ in 0..3 {
        box_blur_h(&mut img, radius);
        box_blur_v(&mut img, radius);
    }

    for px in img.pixels_mut() {
        let lift = if dark { -0.35 * 255.0 } else { 0.0 };
        let r = px[0] as f32 + lift;
        let g = px[1] as f32 + lift;
        let b = px[2] as f32 + lift;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let sat = if dark { 1.3 } else { 1.7 };
        px[0] = (luma + (r - luma) * sat).round().clamp(0.0, 255.0) as u8;
        px[1] = (luma + (g - luma) * sat).round().clamp(0.0, 255.0) as u8;
        px[2] = (luma + (b - luma) * sat).round().clamp(0.0, 255.0) as u8;
        px[3] = 255;
    }
    img
}

fn box_blur_h(img: &mut RgbaImage, radius: usize) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let src = img.as_raw().clone();
    let dst = img.as_mut();
    let diam = (radius * 2 + 1) as f32;
    let r = radius as isize;
    for y in 0..h {
        let row = y * w * 4;
        for x in 0..w {
            let mut sum = [0.0f32; 4];
            for dx in -r..=r {
                let sx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let off = row + sx * 4;
                for c in 0..4 {
                    sum[c] += src[off + c] as f32;
                }
            }
            let out = row + x * 4;
            for c in 0..4 {
                dst[out + c] = (sum[c] / diam).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn box_blur_v(img: &mut RgbaImage, radius: usize) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let src = img.as_raw().clone();
    let dst = img.as_mut();
    let diam = (radius * 2 + 1) as f32;
    let r = radius as isize;
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0f32; 4];
            for dy in -r..=r {
                let sy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let off = (sy * w + x) * 4;
                for c in 0..4 {
                    sum[c] += src[off + c] as f32;
                }
            }
            let out = (y * w + x) * 4;
            for c in 0..4 {
                dst[out + c] = (sum[c] / diam).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

    #[test]
    fn inter_font_has_weight_axis() {
        let fd = FontData::from_static(INTER_TTF);
        let axes = fd.variation_axes();
        assert!(
            axes.iter().any(|a| &a.tag.into_bytes() == b"wght"),
            "Inter.ttf should expose a wght variation axis"
        );
    }

    #[test]
    fn all_icons_and_logo_rasterize() {
        assert_eq!(ALL_ICON_NAMES.len(), 66);
        for &name in ALL_ICON_NAMES {
            let svg = icon_svg(name).unwrap_or_else(|| panic!("missing embedded icon {name}"));
            let pm = rasterize_svg_pixmap(svg, 24, true)
                .unwrap_or_else(|| panic!("failed to rasterize icon {name}"));
            assert!(
                pm.data().chunks_exact(4).any(|px| px[3] > 0),
                "icon {name} rasterized completely empty"
            );
        }
        let logo = render_app_icon_rgba(64).expect("logo.svg should rasterize");
        assert_eq!(logo.len(), 64 * 64 * 4);
        assert!(logo.chunks_exact(4).any(|px| px[3] > 0));
    }

    /// counts who asks at once, and hangs up while it is down
    struct CoverServer {
        url: String,
        up: AtomicBool,
        hits: AtomicUsize,
        busy: AtomicUsize,
        most: AtomicUsize,
    }

    impl CoverServer {
        fn start() -> Arc<Self> {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let server = Arc::new(Self {
                url: format!("http://{}", listener.local_addr().unwrap()),
                up: AtomicBool::new(true),
                hits: Default::default(),
                busy: Default::default(),
                most: Default::default(),
            });
            let mut png = std::io::Cursor::new(Vec::new());
            RgbaImage::from_pixel(8, 8, image::Rgba([200, 60, 20, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
            let me = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let (me, png, mut stream) = (me.clone(), png.get_ref().clone(), stream.unwrap());
                    std::thread::spawn(move || {
                        me.hits.fetch_add(1, SeqCst);
                        if !me.up.load(SeqCst) {
                            return;
                        }
                        me.most.fetch_max(me.busy.fetch_add(1, SeqCst) + 1, SeqCst);
                        let _ = stream.read(&mut [0; 4096]);
                        std::thread::sleep(Duration::from_millis(60));
                        me.busy.fetch_sub(1, SeqCst);
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", png.len());
                        let _ = stream.write_all(&png);
                    });
                }
            });
            server
        }
    }

    /// draws only when egui asks for it, like a window with nothing playing
    fn covers_come(images: &mut ImageCache, urls: &[String], limit: Duration) -> bool {
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        ctx.set_request_repaint_callback(move |info| drop(tx.send(info.delay)));
        let end = Instant::now() + limit;
        let mut next = Instant::now();
        loop {
            while let Some(wait) = next.checked_duration_since(Instant::now()).filter(|w| !w.is_zero()) {
                if let Ok(delay) = rx.recv_timeout(wait) {
                    next = next.min(Instant::now() + delay);
                }
            }
            if Instant::now() >= end {
                return false;
            }
            let mut have = 0;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                images.poll(ui.ctx());
                have = urls.iter().filter(|u| images.get(ui.ctx(), u, 40.0).is_some()).count();
            });
            out.textures_delta.clear();
            if have == urls.len() {
                return true;
            }
            let delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            next = end.min(Instant::now() + delay.min(limit));
        }
    }

    #[test]
    fn only_a_few_covers_load_at_once() {
        let dir = std::env::temp_dir().join(format!("orang-covers-few-{}", std::process::id()));
        let _guard = orang_core::paths::lock_test_root(dir.clone());
        let server = CoverServer::start();
        let urls: Vec<String> = (0..30).map(|i| format!("{}/{i}", server.url)).collect();
        assert!(covers_come(&mut ImageCache::new(), &urls, Duration::from_secs(20)));
        assert_eq!(server.hits.load(SeqCst), 30);
        let most = server.most.load(SeqCst);
        assert!((2..=MAX_LOADS).contains(&most), "{most} at once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn covers_come_back_with_the_net() {
        let dir = std::env::temp_dir().join(format!("orang-covers-net-{}", std::process::id()));
        let _guard = orang_core::paths::lock_test_root(dir.clone());
        let server = CoverServer::start();
        let url = [format!("{}/a", server.url)];
        let mut images = ImageCache::new();
        server.up.store(false, SeqCst);
        let me = server.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            me.up.store(true, SeqCst);
        });
        assert!(covers_come(&mut images, &url, Duration::from_secs(6)));
        // one try a second, not one a frame
        assert!(server.hits.load(SeqCst) <= 8);
        // from the disk now
        server.up.store(false, SeqCst);
        assert!(covers_come(&mut ImageCache::new(), &url, Duration::from_secs(3)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn covers_load_at_the_size_they_show() {
        assert_eq!(cover_px(40.0, 1.0), 64);
        assert_eq!(cover_px(40.0, 2.0), 128);
        assert_eq!(cover_px(520.0, 2.0), 1024);
        let wide = downscale_if_needed(RgbaImage::new(1280, 720), 64);
        assert_eq!(wide.dimensions(), (114, 64));
    }

    #[test]
    fn trimming_keeps_the_newest_files() {
        let dir = std::env::temp_dir().join(format!("orang-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..4u64 {
            let f = std::fs::File::create(dir.join(i.to_string())).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(i * 60)).unwrap();
        }
        trim_folder(&dir, 250);
        let left: Vec<bool> = (0..4).map(|i| dir.join(i.to_string()).exists()).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, [false, false, true, true]);
    }
}
