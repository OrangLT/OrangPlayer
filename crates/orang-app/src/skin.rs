use crate::app::Ctx;
use crate::state::{ActiveModal, UiAction, UiState};
use crate::theme::{self, font_bold, font_regular, font_semibold};
use crate::widgets;
use eframe::egui::{
    self, epaint::text::LayoutJob, Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Galley,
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
    follow: Follow,
    marquee_running: bool,
}

thread_local! {
    static ST: RefCell<Option<SkinRt>> = const { RefCell::new(None) };
    /// the skin whose window flags were sent last
    static APPLIED: RefCell<String> = RefCell::new("default".to_string());
}

/// maximized or full screen, a tile on hyprland counts as neither
fn full_window(ctx: &egui::Context) -> bool {
    !crate::desktop::on_hyprland() && ctx.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true))
}

fn resize(ctx: &egui::Context, ui: &mut UiState, size: Vec2) {
    ui.size_again = (!crate::desktop::on_hyprland()).then(|| (size, ctx.viewport_rect().size()));
    ctx.send_viewport_cmd(VC::InnerSize(size));
}

/// wayland answers a change of the title bar or of maximized with the old size, so ask again after such an answer
pub fn size_again(ctx: &egui::Context, ui: &mut UiState) {
    let Some((want, seen)) = ui.size_again else { return };
    let now = ctx.viewport_rect().size();
    let late = ctx.input(|i| i.time) - ui.sized_at > 1.0;
    if ui.maximize_next {
        ctx.request_repaint();
    }
    if ui.maximize_next && (late || (now - want).abs().max_elem() <= 1.0) {
        ui.maximize_next = false;
        ui.size_again = None;
        ctx.send_viewport_cmd(VC::Maximized(true));
    } else if late {
        ui.size_again = None;
    } else if !full_window(ctx) && now != seen && (now - want).abs().max_elem() > 1.0 {
        ui.size_again = Some((want, now));
        ctx.send_viewport_cmd(VC::InnerSize(want));
    }
}

fn window_cmds(ctx: &egui::Context, ui: &mut UiState, info: &SkinInfo) {
    ui.sized_at = ctx.input(|i| i.time);
    ui.size_again = None;
    ui.maximize_next = false;
    // must come first, a window that leaves maximized gets its old size back
    if full_window(ctx) {
        if ctx.input(|i| i.viewport().fullscreen == Some(true)) {
            ctx.send_viewport_cmd(VC::Fullscreen(false));
        }
        if ctx.input(|i| i.viewport().maximized == Some(true)) {
            ctx.send_viewport_cmd(VC::Maximized(false));
        }
    }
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
            resize(ctx, ui, size);
        }
    } else {
        ctx.send_viewport_cmd(VC::MinInnerSize(crate::desktop::min_size(vec2(980.0, 600.0))));
        resize(ctx, ui, ui.normal_window_size);
        // kwin keeps the skin size behind maximized unless it saw the normal size first
        ui.maximize_next = ui.normal_maximized && cfg!(target_os = "linux");
        if ui.normal_maximized && !ui.maximize_next {
            ui.size_again = None;
            ctx.send_viewport_cmd(VC::Maximized(true));
        }
    }
}

fn set_setting_skin(cx: &Ctx, id: &str) {
    let mut st = cx.core.settings.lock().unwrap();
    st.skin = id.to_string();
    st.save();
}

/// every frame of the full player, a maximized window no longer knows the size behind it
fn keep_normal_size(ctx: &egui::Context, ui: &mut UiState) {
    // the window needs a moment to get its size back
    if ctx.input(|i| i.time - ui.sized_at < 1.0 || i.viewport().minimized == Some(true) || i.viewport().fullscreen == Some(true)) {
        return;
    }
    ui.normal_maximized = full_window(ctx);
    if !ui.normal_maximized {
        ui.normal_window_size = ctx.viewport_rect().size();
    }
}

/// the chosen skin comes back after it
pub fn set_pip(ctx: &egui::Context, cx: &mut Ctx, on: bool) {
    if on == cx.ui.pip {
        return;
    }
    cx.ui.pip = on;
    let info = if on {
        SkinInfo { id: "pip".into(), frameless: true, on_top: true, width: 480, height: 270, min_width: 240, min_height: 135, ..Default::default() }
    } else {
        let id = cx.core.settings.lock().unwrap().skin.clone();
        cx.core.skins.skin(&id)
    };
    window_cmds(ctx, cx.ui, &info);
}

pub fn apply(ctx: &egui::Context, cx: &mut Ctx, id: &str) {
    let s = cx.core.skins.skin(id);
    if !cx.core.skins.trusted(&s.id) {
        cx.ui.modal = Some(ActiveModal::TrustSkin { skin: s });
        return;
    }
    if s.id == "default" && !cx.ui.pip && APPLIED.with(|a| *a.borrow() == s.id) {
        return;
    }
    cx.ui.pip = false;
    set_setting_skin(cx, &s.id);
    window_cmds(ctx, cx.ui, &s);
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
            window_cmds(&ctx, cx.ui, &info);
            APPLIED.with(|a| *a.borrow_mut() = "default".into());
        }
        keep_normal_size(&ctx, cx.ui);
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
            window_cmds(&ctx, cx.ui, &info);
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
            follow: Follow::default(),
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

fn start_move(ui: &Ui, resp: &Response) {
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(VC::StartDrag);
    }
}

#[allow(clippy::too_many_arguments)]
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

fn glass_light(a: f32) -> Color32 {
    Color32::from_white_alpha((a * 255.0).round() as u8)
}

fn glass_shade(a: f32) -> Color32 {
    Color32::from_black_alpha((a * 255.0).round() as u8)
}

/// joins rows of points into a surface
fn glass_mesh(p: &Painter, mut mesh: egui::Mesh, per_row: u32) {
    let rows = mesh.vertices.len() as u32 / per_row;
    for a in (0..rows.saturating_sub(1)).flat_map(|i| (0..per_row - 1).map(move |j| i * per_row + j)) {
        mesh.add_triangle(a, a + 1, a + per_row);
        mesh.add_triangle(a + 1, a + per_row + 1, a + per_row);
    }
    p.add(Shape::mesh(mesh));
}

/// a rounded shape shaded from top to bottom, two stops at the same height make a hard line
fn glass_fill(p: &Painter, r: Rect, round: [f32; 2], stops: &[(f32, Color32)], tex: Option<(TextureId, Rect)>) {
    if !r.is_positive() {
        return;
    }
    let half = 0.5 / p.pixels_per_point();
    let [tr, br] = round.map(|v| v.min(r.width() / 2.0).min(r.height() / 2.0));
    let color = |y: f32| {
        let f = (y - r.top()) / r.height();
        let i = stops.iter().position(|s| s.0 >= f).unwrap_or(stops.len() - 1).max(1);
        let (a, b) = (stops[i - 1], stops[i]);
        a.1.lerp_to_gamma(b.1, ((f - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0))
    };
    let mut rows: Vec<(f32, Color32)> = Vec::new();
    if tr.max(br) > 0.0 {
        for i in 0..=14 {
            let c = 1.0 - (i as f32 / 14.0 * std::f32::consts::FRAC_PI_2).cos();
            rows.extend([r.top() + tr * c, r.bottom() - br * c].map(|y| (y, color(y))));
        }
    }
    rows.extend(stops.iter().map(|s| (r.top() + r.height() * s.0, s.1)));
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mesh = egui::Mesh::with_texture(tex.map_or_else(TextureId::default, |t| t.0));
    let ends = [(rows[0].0, Color32::TRANSPARENT), (rows[rows.len() - 1].0, Color32::TRANSPARENT)];
    for (n, &(y, c)) in ends[..1].iter().chain(&rows).chain(&ends[1..]).enumerate() {
        let (rad, ny) = if y < r.top() + tr {
            (tr, (y - r.top() - tr) / tr)
        } else if y > r.bottom() - br {
            (br, (y - r.bottom() + br) / br)
        } else {
            (0.0, 0.0)
        };
        let nx = (1.0 - ny * ny).max(0.0).sqrt();
        let outer = n == 0 || n == rows.len() + 1;
        for (side, d) in [(-1.0, half), (-1.0, -half), (1.0, -half), (1.0, half)] {
            let d = if outer { half } else { d };
            let x = if side < 0.0 { r.left() + rad * (1.0 - nx) } else { r.right() - rad * (1.0 - nx) };
            let pos = pos2(x + side * nx * d, y + ny * d);
            let uv = tex.map_or(egui::epaint::WHITE_UV, |(_, uv)| uv.min + (pos - r.min) / r.size() * uv.size());
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: if d > 0.0 { Color32::TRANSPARENT } else { c } });
        }
    }
    glass_mesh(p, mesh, 4);
}

/// light between two curves
fn glass_shine(p: &Painter, xs: [f32; 2], top: impl Fn(f32) -> f32, bottom: impl Fn(f32) -> f32, a: Color32, b: Color32) {
    let half = 0.5 / p.pixels_per_point();
    let mut mesh = egui::Mesh::default();
    for i in 0..=56 {
        let x = egui::lerp(xs[0]..=xs[1], (1.0 - (i as f32 / 56.0 * std::f32::consts::PI).cos()) / 2.0);
        let y0 = top(x);
        let y1 = bottom(x).max(y0);
        for (y, c) in [(y0 - half, Color32::TRANSPARENT), (y0 + half, a), (y1 - half, b), (y1 + half, Color32::TRANSPARENT)] {
            mesh.colored_vertex(pos2(x, y), c);
        }
    }
    glass_mesh(p, mesh, 4);
}

/// light that fades from the middle, it can be kept inside a circle
fn glass_glow(p: &Painter, c: Pos2, r: Vec2, color: Color32, inside: Option<(Pos2, f32)>) {
    let mut mesh = egui::Mesh::default();
    for i in 0..=10 {
        for s in 0..=48 {
            let d = Vec2::angled(s as f32 / 48.0 * std::f32::consts::TAU) * r;
            let far = inside.map_or(1.0, |(o, max)| {
                let m = c - o;
                let (a, b) = (d.dot(d), m.dot(d));
                ((-b + (b * b - a * (m.dot(m) - max * max)).max(0.0).sqrt()) / a).min(1.0)
            });
            let f = far * i as f32 / 10.0;
            mesh.colored_vertex(c + d * f, color.gamma_multiply((1.0 - f * f).max(0.0).powi(2)));
        }
    }
    glass_mesh(p, mesh, 49);
}

fn glass_ball(p: &Painter, c: Pos2, r: f32, stops: &[(f32, Color32)]) {
    glass_fill(p, Rect::from_center_size(c, Vec2::splat(r * 2.0)), [r; 2], stops, None);
}

/// on whole pixels, icons blur in between
fn glass_icon_rect(p: &Painter, c: Pos2, size: f32) -> Rect {
    use egui::emath::GuiRounding as _;
    Rect::from_center_size(c, Vec2::splat(size.round())).round_to_pixels(p.pixels_per_point())
}

/// without a glyph the tip is the text on it
#[allow(clippy::too_many_arguments)]
fn glass_btn(ui: &mut Ui, cx: &mut Ctx, id: &str, r: Rect, glyph: &str, size: f32, on: bool, enabled: bool, tip: &str) -> Response {
    let t = cx.theme;
    let mut resp = ui.interact(r, Id::unique(("skin-classic", id)), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    if !glyph.is_empty() {
        resp = resp.on_hover_text(tip);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Button, enabled, on, tip));
    let hov = ui.ctx().animate_bool_with_time(resp.id.with("hov"), enabled && resp.hovered(), t.fast_secs());
    let down = enabled && resp.is_pointer_button_down_on();
    let round = if r.width() > r.height() * 1.4 { r.height() / 2.0 } else { 7.0 };
    let p = ui.painter().clone();
    if down {
        glass_fill(&p, r, [round; 2], &[(0.0, glass_shade(0.6)), (1.0, glass_shade(0.2))], None);
    } else if hov > 0.0 {
        let c = |a: f32| if glyph == "x" { theme::alpha(t.danger, (a * 3.5).min(1.0) * hov) } else { glass_light(a * hov) };
        glass_fill(&p, r, [round; 2], &[(0.0, c(0.26)), (0.5, c(0.12)), (0.5, c(0.05)), (1.0, c(0.16))], None);
    }
    if hov > 0.0 {
        p.rect_stroke(r, cr(round), Stroke::new(1.0, glass_light(0.2 * hov)), StrokeKind::Inside);
    }
    let ink = if on { theme::lighter(t.primary, 1.0 + 0.2 * hov) } else { theme::lerp_color(hx(0xc6cbd6), Color32::WHITE, hov) };
    let ink = if enabled { ink } else { ink.gamma_multiply(0.3) };
    if glyph.is_empty() {
        let g = text_galley(&p, tip, font_semibold(14.0), ink, 0.0);
        p.galley(r.center() - g.size() / 2.0, g, ink);
    } else {
        let ir = glass_icon_rect(&p, r.center(), size);
        widgets::draw_icon(ui, &mut *cx.assets, ir, glyph, ink);
    }
    if on {
        let c = pos2(r.center().x, r.bottom() - 3.0);
        glass_glow(&p, c, vec2(size * 0.9, size * 0.45), theme::alpha(t.primary, 0.55), None);
        glass_fill(&p, Rect::from_center_size(c, vec2(size * 0.5, 2.0)), [1.0; 2], &[(0.0, theme::lighter(t.primary, 1.5)), (1.0, t.primary)], None);
    }
    widgets::focus_ring(ui, t, &resp, cr(round));
    resp
}

/// the shared slider does the work unseen, the glass is drawn over it
fn glass_slider(ui: &mut Ui, t: &theme::Theme, id: &str, r: Rect, value: &mut f64, max: f64, enabled: bool, label: &str) -> (widgets::SliderResponse, Pos2) {
    let (out, resp) = widgets::pinned(ui, UiBuilder::new().id_salt(id).max_rect(r), |ui| {
        ui.set_opacity(0.0);
        let wid = ui.next_auto_id();
        let out = widgets::seek_slider_with_length(ui, t, value, 0.0..=max, None, enabled, false, None, r.width(), label);
        (out, ui.ctx().read_response(wid))
    });
    let focused = resp.as_ref().is_some_and(|r| r.has_focus());
    let near = enabled && (focused || out.dragging || resp.is_some_and(|r| r.hovered()));
    let grow = ui.ctx().animate_bool_with_time(Id::unique((id, "grow")), near, t.fast_secs());
    let p = ui.painter();
    let c = pos2(r.left() + 8.0 + (*value / max).clamp(0.0, 1.0) as f32 * (r.width() - 16.0), r.center().y);
    let groove = Rect::from_min_max(pos2(r.left(), c.y - 3.0), pos2(r.right(), c.y + 3.0));
    glass_fill(p, groove.translate(vec2(0.0, 1.0)), [3.0; 2], &[(0.0, Color32::TRANSPARENT), (1.0, glass_light(0.2))], None);
    glass_fill(p, groove, [3.0; 2], &[(0.0, hx(0x020203)), (1.0, hx(0x23252c))], None);
    if !enabled {
        return (out, c);
    }
    if *value > 0.0 {
        let lit = groove.with_max_x(c.x).shrink2(vec2(0.0, 0.5));
        widgets::draw_soft_shadow(p, lit, 3.0, 0.0, 9.0, theme::alpha(t.primary, 0.4));
        glass_fill(p, lit, [2.5; 2], &[(0.0, theme::lighter(t.primary, 1.5)), (0.45, t.primary), (1.0, theme::darker(t.primary, 1.4))], None);
    }
    let rad = 6.0 + 1.5 * grow;
    widgets::draw_soft_shadow(p, Rect::from_center_size(c, Vec2::splat(rad * 2.0)), rad, 1.5, 5.0, glass_shade(0.7));
    glass_ball(p, c, rad, &[(0.0, Color32::WHITE), (0.5, hx(0xd3d7df)), (0.5, hx(0xa4a9b5)), (1.0, hx(0xeceef3))]);
    p.circle_stroke(c, rad, Stroke::new(1.0, glass_shade(0.65)));
    if focused {
        p.circle_stroke(c, rad + 2.5, Stroke::new(2.0, t.primary));
    }
    (out, c)
}

fn classic(ui: &mut Ui, cx: &mut Ctx, full: Rect, held: &mut HashSet<String>) {
    let t = cx.theme;
    let snap = cx.snap;
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let glass = full.shrink(6.0);
    let k = (glass.width() / 588.0).min(glass.height() / 338.0).clamp(1.0, 1.45);
    let (left, right) = (glass.left() + 18.0 * k, glass.right() - 18.0 * k);
    let has_track = !nothing_playing(snap);
    let can_play = has_track || !snap.queue.is_empty();
    let art = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();

    let dock = Rect::from_min_max(pos2(glass.left() + 1.0, (glass.bottom() - 70.0 * k).round()), glass.max - vec2(1.0, 1.0));
    let seek_y = dock.top() - 10.0 * k;
    let top = glass.top() + 40.0;
    let room = seek_y - 10.0 - top;
    let side = (room / 1.12).min(glass.width() * 0.42).max(40.0).floor();
    let cover = Rect::from_min_size(pos2(left, (top + ((room - side * 1.12) / 2.0).max(0.0)).round()), Vec2::splat(side));
    let floor = cover.bottom();
    let below = (seek_y - 5.0 - floor).clamp(0.0, side * 0.3);

    // glass
    widgets::draw_soft_shadow(&p, glass, 15.0, 1.0, 8.0, glass_shade(0.6));
    p.rect_filled(glass.expand(1.0), cr(15.0), hx(0x020203));
    glass_fill(&p, glass, [14.0; 2], &[(0.0, hx(0x363a44)), (0.24, hx(0x1b1d23)), (0.6, hx(0x0c0d10)), (1.0, hx(0x060608))], None);
    let found = ctx.animate_bool_with_time(Id::unique("skin-classic-tint"), cx.ui.art_tint_now.found(), if t.reduce_motion { 0.0 } else { 0.6 });
    let mood = theme::alpha(t.art, 0.46 * (0.4 + 0.6 * found));
    glass_glow(&p.with_clip_rect(glass), pos2(glass.center().x, dock.top() + dock.height() * 0.3), glass.size() * vec2(0.56, 0.72), mood, None);

    // cover on the same floor as the bars
    let line = Rect::from_min_max(pos2(glass.left(), floor + 1.0), pos2(glass.right(), floor + 2.0));
    widgets::draw_horizontal_gradient_stops(&p, line, &[(0.0, Color32::TRANSPARENT), (0.5, glass_light(0.2)), (1.0, Color32::TRANSPARENT)], 0.0);
    let img = cx.assets.images.get(&ctx, &art, side);
    let tint = if img.is_some() { Color32::WHITE } else { t.surface3 };
    let fade = [(0.0, 0.36), (0.3, 0.18), (0.65, 0.05), (1.0, 0.0)].map(|(at, a)| (at, tint.gamma_multiply(a)));
    let tex = img.map(|c| {
        let uv = widgets::aspect_crop_uv(c.size, cover);
        (c.id, Rect::from_min_max(uv.left_bottom(), pos2(uv.right(), uv.bottom() - uv.height() * below / side)))
    });
    glass_fill(&p, Rect::from_min_size(pos2(left, floor + 2.0), vec2(side, below)), [5.0, 0.0], &fade, tex);
    widgets::draw_cover(ui, &mut *cx.assets, t, cover, &art, "disc-3", 5.0);
    if img.is_none() {
        glass_fill(&p, cover, [5.0; 2], &[(0.0, glass_light(0.1)), (0.5, glass_light(0.02)), (0.5, glass_shade(0.2)), (1.0, glass_shade(0.4))], None);
    }
    p.rect_stroke(cover, cr(5.0), Stroke::new(1.0, glass_light(0.3)), StrokeKind::Inside);

    // one window mirrored in the front of the glass
    let edge = |x: f32| {
        let dx = 14.0 - (x - glass.left()).min(glass.right() - x).clamp(0.0, 14.0);
        glass.top() + 14.0 - (196.0 - dx * dx).sqrt()
    };
    let arc = |x: f32| glass.top() + glass.height() * 0.54 * (1.0 - (0.93 * (x - glass.left()) / glass.width()).powi(2)).sqrt();
    glass_shine(&p, [glass.left(), glass.right()], edge, arc, glass_light(0.15), glass_light(0.035));
    p.rect_stroke(glass, cr(14.0), Stroke::new(1.0, glass_light(0.1)), StrokeKind::Inside);
    let line = Rect::from_min_size(glass.min + vec2(14.0, 0.0), vec2(glass.width() - 28.0, 1.0));
    widgets::draw_horizontal_gradient_stops(&p, line, &[(0.0, glass_light(0.1)), (0.35, glass_light(0.5)), (1.0, glass_light(0.1))], 0.0);

    // title bar
    let drag = ui.interact(glass.with_max_y(seek_y - 12.0), Id::unique("skin-classic-drag"), Sense::click_and_drag());
    start_move(ui, &drag);
    let ty = glass.top() + 20.0;
    widgets::draw_logo(ui, &mut *cx.assets, Rect::from_center_size(pos2(left + 8.0, ty), vec2(16.0, 16.0)));
    let g = text_galley(&p, "OrangPlayer", font_semibold(12.0), hx(0xcdd2dc), 0.0);
    p.galley(pos2(left + 22.0, ty - g.size().y / 2.0), g, hx(0xcdd2dc));
    let tray = Rect::from_min_size(pos2(right - 90.0, ty - 12.0), vec2(90.0, 24.0));
    glass_fill(&p, tray, [7.0; 2], &[(0.0, glass_light(0.14)), (0.5, glass_light(0.05)), (0.5, glass_shade(0.2)), (1.0, glass_shade(0.05))], None);
    p.rect_stroke(tray, cr(7.0), Stroke::new(1.0, glass_light(0.12)), StrokeKind::Inside);
    let actions = [
        ("minus", "Minimize", UiAction::MinimizeWindow),
        ("maximize", "Full player", UiAction::RequestSkin("default".into())),
        ("x", "Quit", UiAction::QuitApp),
    ];
    for (i, (glyph, tip, action)) in actions.into_iter().enumerate() {
        let r = Rect::from_min_size(tray.min + vec2(30.0 * i as f32, 0.0), vec2(30.0, 24.0));
        if glass_btn(ui, cx, glyph, r, glyph, 14.0, false, true, tip).clicked() {
            cx.ui.push(action);
        }
    }

    // title and bars
    let tx = cover.right() + 22.0 * k;
    let tw = (right - tx).max(1.0);
    let size = (20.0 + (side - 145.0) * 0.045).clamp(20.0, 32.0);
    let (title, artist, album) = match snap.track.as_ref().filter(|_| has_track) {
        Some(t) => (track_title(snap), t.artist.clone(), t.album.clone()),
        None => ("Nothing playing".into(), "Drop songs here to play them".into(), String::new()),
    };
    let mut job = LayoutJob::simple(title, font_semibold(size), hx(0xf4f5f8), tw);
    job.break_on_newline = false;
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    let mut lines = vec![p.layout_job(job)];
    for (text, size, color) in [(artist, (size * 0.66).max(14.0), hx(0xc3c8d3)), (album, (size * 0.6).max(13.0), hx(0x9fa5b3))] {
        if !text.is_empty() {
            lines.push(elided(&p, &text, font_regular(size), color, tw));
        }
    }
    let gap = 3.0 * k;
    let open = if can_play { 0.0 } else { 46.0 };
    let text_h = lines.iter().map(|g| g.size().y + gap).sum::<f32>() + open;
    let bars = has_track && cx.core.settings.lock().unwrap().visualizer;
    let mut y = if bars { cover.top() - 3.0 } else { cover.center().y - text_h / 2.0 };
    for g in lines {
        let h = g.size().y;
        p.galley(pos2(tx, y), g, Color32::WHITE);
        y += h + gap;
    }
    if !can_play {
        let r = Rect::from_min_size(pos2(tx, y + 12.0), vec2(108.0, 32.0));
        glass_fill(&p, r, [16.0; 2], &[(0.0, glass_light(0.2)), (0.5, glass_light(0.08)), (0.5, glass_light(0.02)), (1.0, glass_light(0.1))], None);
        p.rect_stroke(r, cr(16.0), Stroke::new(1.0, glass_light(0.2)), StrokeKind::Inside);
        if glass_btn(ui, cx, "open", r, "", 0.0, false, true, "Open files").clicked() {
            cx.ui.push(UiAction::PickFiles);
        }
    }
    let live = bars_live(cx);
    hold(cx, held, "skin-classic-bars", live);
    let vis = Rect::from_min_max(pos2(tx, y + 10.0 * k), pos2(right, floor));
    if bars && vis.height() > 12.0 {
        // a pause keeps the last bars on the glass, only dimmer
        let last = Id::unique("skin-classic-levels");
        let count = ((tw / (11.0 * k)) as usize).clamp(12, 64);
        if live {
            ctx.data_mut(|d| d.insert_temp(last, cx.core.visualizer.levels(count, false)));
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        let levels: Vec<f32> = ctx.data(|d| d.get_temp(last)).unwrap_or_default();
        let lit = 0.35 + 0.65 * ctx.animate_bool_with_time(last, live, t.normal_secs());
        widgets::visualizer_bars(&p, t, vis, &levels, count, theme::lighter(t.primary, 1.3), theme::alpha(t.primary, 0.5), false, lit);
        let step = (tw + 3.0) / count as f32;
        for i in 0..count {
            let h = (levels.get(i).copied().unwrap_or(0.0) * vis.height() * 0.5).clamp(2.0, below.max(2.0));
            let r = Rect::from_min_size(pos2(tx + step * i as f32, floor + 2.0), vec2(step - 3.0, h));
            glass_fill(&p, r, [0.0; 2], &[(0.0, theme::alpha(t.primary, 0.3 * lit)), (1.0, Color32::TRANSPARENT)], None);
        }
    }

    // dock
    glass_fill(&p, dock, [0.0, 13.0], &[(0.0, glass_light(0.17)), (0.46, glass_light(0.05)), (0.46, glass_shade(0.35)), (1.0, glass_shade(0.1))], None);
    p.hline(dock.x_range(), dock.top() - 0.5, Stroke::new(1.0, glass_shade(0.8)));
    p.hline(dock.x_range(), dock.top() + 0.5, Stroke::new(1.0, glass_light(0.18)));

    let target = Id::unique("skin-classic-target");
    let mut pos = ctx.data(|d| d.get_temp(target)).unwrap_or(snap.position);
    let row = Rect::from_min_max(pos2(left, seek_y - 10.0), pos2(right, seek_y + 10.0));
    let (seek, thumb) = glass_slider(ui, t, "skin-classic-seek", row, &mut pos, snap.duration.max(1.0), has_track && snap.duration > 0.0, "Playback position");
    if seek.released {
        cx.core.player.seek(pos);
    }
    if seek.dragging && !seek.released {
        ctx.data_mut(|d| d.insert_temp(target, pos));
    } else {
        ctx.data_mut(|d| d.remove::<f64>(target));
    }

    let c = dock.center();
    if has_track {
        let font = font_regular((12.0 * k).min(15.0));
        let ink = hx(0xc3c8d3);
        let now = cx.core.player.format_time(pos);
        // every digit gets the width of a zero, so nothing shakes
        let cell = text_galley(&p, "0", font.clone(), ink, 0.0).size().x;
        let y = c.y - font.size * 0.6;
        let mut w = 0.0;
        for ch in now.chars() {
            let g = text_galley(&p, &ch.to_string(), font.clone(), ink, 0.0);
            let wide = if ch.is_ascii_digit() { cell } else { g.size().x };
            p.galley(pos2(left + w + (wide - g.size().x) / 2.0, y), g, ink);
            w += wide;
        }
        if snap.duration > 0.0 {
            let dim = hx(0x9fa5b3);
            text_at(&p, pos2(left + w, y), &format!(" / {}", cx.core.player.format_time(snap.duration)), font, dim);
        }
    }

    let wings = Rect::from_center_size(c, vec2(184.0, 38.0) * k);
    let round = wings.height() / 2.0;
    glass_fill(&p, wings.expand(1.0), [round + 1.0; 2], &[(0.0, glass_shade(0.85)), (0.6, glass_shade(0.6)), (1.0, glass_light(0.24))], None);
    glass_fill(&p, wings, [round; 2], &[(0.0, hx(0x646a77)), (0.5, hx(0x2e313a)), (0.5, hx(0x131418)), (1.0, hx(0x292c34))], None);
    p.rect_stroke(wings, cr(round), Stroke::new(1.0, glass_light(0.12)), StrokeKind::Inside);
    let rad = 27.0 * k;
    let wing = vec2(wings.width() / 2.0 - rad - 9.0, wings.height() - 6.0);
    if glass_btn(ui, cx, "previous", Rect::from_min_size(wings.min + vec2(3.0, 3.0), wing), "skip-back-fill", 18.0 * k, false, can_play, "Previous").clicked() {
        cx.core.player.previous();
    }
    if glass_btn(ui, cx, "next", Rect::from_min_size(wings.max - vec2(3.0, 3.0) - wing, wing), "skip-forward-fill", 18.0 * k, false, can_play, "Next").clicked() {
        cx.core.player.next();
    }
    let beside = |dx: f32| Rect::from_center_size(c + vec2(dx * k, 0.0), Vec2::splat(32.0 * k));
    if glass_btn(ui, cx, "shuffle", beside(-114.0), "shuffle", 16.0 * k, snap.shuffle, true, "Shuffle").clicked() {
        cx.core.player.set_shuffle(!snap.shuffle);
    }
    let (glyph, tip) = match snap.repeat.as_str() {
        "off" => ("repeat", "Repeat all"),
        "all" => ("repeat", "Repeat one"),
        _ => ("repeat-1", "Repeat off"),
    };
    if glass_btn(ui, cx, "repeat", beside(114.0), glyph, 16.0 * k, snap.repeat != "off", true, tip).clicked() {
        cycle_repeat(cx, true);
    }

    // play
    let playing = !(snap.paused || snap.idle);
    let tip = if playing { "Pause" } else { "Play" };
    let hit = Rect::from_center_size(c, Vec2::splat(rad * 2.0 + 8.0));
    let mut resp = ui.interact(hit, Id::unique("skin-classic-play"), if can_play { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
    if can_play {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, can_play, tip));
    widgets::follow_focus(&resp);
    if resp.clicked() {
        cx.core.player.toggle_pause();
    }
    let down = can_play && resp.is_pointer_button_down_on();
    let hov = ctx.animate_bool_with_time(resp.id.with("hov"), can_play && resp.hovered(), t.fast_secs());
    let press = ctx.animate_bool_with_time(resp.id.with("down"), down, t.fast_secs());
    let lit = ctx.animate_bool_with_time(resp.id.with("lit"), can_play && playing, t.normal_secs());
    if can_play {
        glass_glow(&p, c, Vec2::splat(rad * 1.9), theme::alpha(t.primary, 0.22 + 0.26 * lit + 0.18 * hov), None);
    }
    glass_ball(&p, c, rad + 5.0, &[(0.0, hx(0x050506)), (0.6, hx(0x15161a)), (1.0, hx(0x5b606d))]);
    glass_ball(&p, c, rad + 4.0, &[(0.0, hx(0x5b606d)), (0.4, hx(0x1b1d22)), (1.0, hx(0x08080a))]);
    p.circle_filled(c, rad + 1.5, hx(0x030304));
    let r = rad * (1.0 - 0.035 * press);
    if can_play {
        let c0 = |f: f32| theme::darker(t.primary, f + 0.25 * press - 0.12 * hov);
        glass_ball(&p, c, r, &[(0.0, c0(1.2)), (0.5, c0(1.55)), (1.0, c0(1.15))]);
        glass_glow(&p, c + vec2(0.0, r * 0.7), vec2(r * 1.05, r * 0.95), theme::alpha(theme::lighter(t.primary, 1.55), 0.6 + 0.3 * hov - 0.35 * press), Some((c, r - 0.5)));
    } else {
        glass_ball(&p, c, r, &[(0.0, hx(0x3c3f49)), (0.5, hx(0x1c1e23)), (1.0, hx(0x30333b))]);
    }
    // a bent cap of light on the upper half of the lens
    let cap = 0.93 * r;
    let end = 0.82 * r;
    let sky = |x: f32| c.y - (cap * cap - (x - c.x).powi(2)).max(0.0).sqrt();
    let dip = |x: f32| c.y - 0.04 * r + (sky(c.x + end) - c.y + 0.04 * r) * ((x - c.x) / end).powi(2);
    let shine = if can_play { 1.0 - 0.45 * press } else { 0.35 };
    glass_shine(&p, [c.x - end, c.x + end], sky, dip, glass_light(0.78 * shine), glass_light(0.14 * shine));
    p.circle_stroke(c, r - 1.0, Stroke::new(1.0, glass_light(0.2 * shine)));
    p.circle_stroke(c, r, Stroke::new(1.2, glass_shade(0.6)));
    if resp.has_focus() {
        p.circle_stroke(c, rad + 5.0, Stroke::new(2.0, t.ink));
    }
    let gs = (24.0 * k).round();
    let ink = if can_play { Color32::WHITE } else { glass_light(0.3) };
    if snap.buffering && playing {
        widgets::draw_rotating_icon(ui, &mut *cx.assets, Rect::from_center_size(c, Vec2::splat(gs)), "loader-circle", ink);
    } else {
        // the weight of the triangle sits left of its box
        let (glyph, dx) = if playing { ("pause-fill", 0.0) } else { ("play-fill", gs * 0.06) };
        let ir = glass_icon_rect(&p, c + vec2(dx, 0.0), gs);
        if can_play {
            widgets::draw_icon(ui, &mut *cx.assets, ir.translate(vec2(0.0, 1.0)), glyph, glass_shade(0.4));
        }
        widgets::draw_icon(ui, &mut *cx.assets, ir, glyph, ink);
    }

    // volume
    let start = beside(114.0).right() + 6.0;
    let vw = (right - start - 32.0).clamp(24.0, 110.0 * k);
    let row = Rect::from_min_max(pos2(right - vw, c.y - 10.0), pos2(right, c.y + 10.0));
    let mute = Rect::from_center_size(pos2(row.left() - 18.0, c.y), Vec2::splat(30.0));
    let glyph = if snap.muted || snap.volume == 0.0 { "volume-x" } else if snap.volume < 50.0 { "volume-1" } else { "volume-2" };
    if glass_btn(ui, cx, "mute", mute, glyph, 16.0 * k, false, true, if snap.muted { "Unmute" } else { "Mute" }).clicked() {
        cx.core.player.set_muted(!snap.muted);
    }
    let mut vol = if snap.muted { 0.0 } else { snap.volume };
    let (out, _) = glass_slider(ui, t, "skin-classic-volume", row, &mut vol, 100.0, true, "Volume");
    let mut set = out.changed.then_some(vol);
    if ui.rect_contains_pointer(row.union(mute).expand2(vec2(4.0, 10.0))) {
        let notches = wheel_notches(ui);
        if notches != 0.0 {
            set = Some((snap.volume + notches as f64 * 5.0).clamp(0.0, 100.0));
        }
    }
    if let Some(v) = set {
        cx.core.player.set_muted(false);
        cx.core.player.set_volume(v);
    }

    if seek.dragging {
        let g = text_galley(&p, &cx.core.player.format_time(pos), font_semibold(13.0), Color32::WHITE, 0.0);
        let size = g.size() + vec2(18.0, 8.0);
        let x = (thumb.x - size.x / 2.0).clamp(left, (right - size.x).max(left));
        let r = Rect::from_min_size(pos2(x, seek_y - 14.0 - size.y), size);
        widgets::draw_soft_shadow(&p, r, 6.0, 2.0, 8.0, glass_shade(0.7));
        glass_fill(&p, r, [6.0; 2], &[(0.0, hx(0x565b67)), (0.5, hx(0x2b2e36)), (0.5, hx(0x17181c)), (1.0, hx(0x22242b))], None);
        p.rect_stroke(r, cr(6.0), Stroke::new(1.0, glass_light(0.25)), StrokeKind::Inside);
        p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    }
}

/// how long the volume stays on screen after the last turn of the wheel
const VOLUME_SECS: f64 = 1.2;

/// the wheel sets the volume, given back while it should show
pub(crate) fn wheel_volume(ui: &Ui, cx: &Ctx, over: bool) -> Option<f64> {
    let id = Id::unique("skin-wheel-volume");
    let now = ui.input(|i| i.time);
    let mut vol = cx.snap.volume;
    if over {
        let notches = wheel_notches(ui);
        if notches != 0.0 {
            vol = (vol + notches as f64 * 5.0).clamp(0.0, 100.0);
            cx.core.player.set_muted(false);
            cx.core.player.set_volume(vol);
            ui.data_mut(|d| d.insert_temp(id, now));
        }
    }
    let left = VOLUME_SECS - (now - ui.data(|d| d.get_temp::<f64>(id))?);
    (left > 0.0).then(|| {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
        vol
    })
}

/// text with digits of one width, so a running time doesnt shake
pub(crate) fn digits(p: &Painter, pos: Pos2, align: egui::Align2, text: &str, font: FontId, color: Color32) -> Rect {
    let cell = text_galley(p, "0", font.clone(), color, 0.0).size().x;
    let parts: Vec<_> = text
        .chars()
        .map(|ch| {
            let g = text_galley(p, &ch.to_string(), font.clone(), color, 0.0);
            let w = if ch.is_ascii_digit() { cell } else { g.size().x };
            (g, w)
        })
        .collect();
    let size = vec2(parts.iter().map(|x| x.1).sum(), parts.first().map_or(0.0, |x| x.0.size().y));
    let r = align.anchor_size(pos, size);
    let mut x = r.left();
    for (g, w) in parts {
        p.galley(pos2(x + (w - g.size().x) / 2.0, r.top()), g, color);
        x += w;
    }
    r
}

#[derive(Default)]
struct DiscRt {
    /// 0 stands, 1 is full speed
    speed: f32,
    /// where the ring is dragged to
    seek: Option<f32>,
    vinyl: Option<([f32; 4], Arc<egui::Mesh>)>,
}

thread_local! {
    static DISC: RefCell<DiscRt> = RefCell::default();
}

/// where the light comes from
const LIGHT: f32 = -2.2;
const DISC_STEPS: u32 = 128;

/// one color for every angle on every radius, blended between them
fn rings(c: Pos2, radii: &[f32], color: impl Fn(usize, f32) -> Color32) -> egui::Mesh {
    let mut m = egui::Mesh::default();
    for (i, r) in radii.iter().enumerate() {
        for k in 0..DISC_STEPS {
            let a = k as f32 / DISC_STEPS as f32 * std::f32::consts::TAU;
            m.colored_vertex(c + Vec2::angled(a) * *r, color(i, a));
        }
    }
    for i in 1..radii.len() as u32 {
        for k in 0..DISC_STEPS {
            let (a, b) = ((i - 1) * DISC_STEPS + k, (i - 1) * DISC_STEPS + (k + 1) % DISC_STEPS);
            m.add_triangle(a, b, a + DISC_STEPS);
            m.add_triangle(b, b + DISC_STEPS, a + DISC_STEPS);
        }
    }
    m
}

/// two pairs of soft wedges, they stay while the record turns
fn sheen(a: f32) -> f32 {
    let pair = |at: f32, w: f32| (-((a - at).sin() / w).powi(2)).exp();
    pair(LIGHT, 0.34) + 0.5 * pair(LIGHT + 1.35, 0.2)
}

fn noise(i: usize) -> f32 {
    ((i as f32 * 12.9898).sin() * 43758.547).rem_euclid(1.0)
}

fn vinyl(c: Pos2, r: f32, label: f32, px: f32) -> egui::Mesh {
    // radius, light, shine, slope to the light, alpha
    let mut at = vec![[label - 3.0, 0.015, 0.0, 0.0, 1.0], [label + 4.0, 0.05, 0.12, 0.0, 1.0], [label + 8.0, 0.05, 0.14, 0.0, 1.0]];
    let (from, to) = (label + 8.0, r - 16.0);
    let mut gaps = [0.19, 0.42, 0.60, 0.83].iter().peekable();
    let (mut q, mut i) = (from, 0);
    while q < to - 2.0 {
        if gaps.next_if(|g| q > from + (to - from) * **g).is_some() {
            at.extend([[q, 0.02, 0.05, 0.0, 1.0], [q + 2.8, 0.02, 0.05, 0.0, 1.0]]);
            q += 3.4;
            continue;
        }
        let (n, loud) = (noise(i), noise(i + 500));
        let pitch = (1.8 + n * 0.9).max(2.2 * px);
        at.extend([[q, 0.028, 0.14, 0.0, 1.0], [q + pitch * 0.5, 0.062 + 0.035 * loud, 0.36 + 0.22 * loud, 0.0, 1.0]]);
        q += pitch;
        i += 1;
    }
    at.extend([
        [to, 0.03, 0.05, 0.0, 1.0],
        [to + 1.0, 0.085, 0.24, 0.0, 1.0],
        [to + 2.2, 0.05, 0.13, 0.0, 1.0],
        [r - 4.0, 0.05, 0.13, 0.0, 1.0],
        [r - 3.2, 0.05, 0.10, -0.05, 1.0],
        [r - 1.6, 0.17, 0.16, 0.14, 1.0],
        [r - 0.5 * px, 0.10, 0.08, 0.08, 1.0],
        [r + 0.5 * px, 0.0, 0.0, 0.0, 0.34],
        [r + 3.8, 0.0, 0.0, 0.0, 0.0],
    ]);
    let radii: Vec<f32> = at.iter().map(|v| v[0]).collect();
    rings(c, &radii, |i, a| {
        let [_, light, shine, slope, alpha] = at[i];
        let l = (light + shine * (0.08 + sheen(a)) + slope * (a - LIGHT).cos()).max(0.0);
        rgba(l * 0.98, l * 0.98, l * 1.06, alpha)
    })
}

fn disc(ui: &mut Ui, cx: &mut Ctx, full: Rect) {
    DISC.with(|d| draw_disc(ui, cx, full, &mut d.borrow_mut()));
}

fn draw_disc(ui: &mut Ui, cx: &mut Ctx, full: Rect, rt: &mut DiscRt) {
    use crate::views::sidebar::at_id;
    use egui::{Align2, Mesh};
    use orang_core::tracks::format_time;
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let t = cx.theme;
    let snap = cx.snap;
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let px = 1.0 / ctx.pixels_per_point();

    let c = full.center();
    let r = full.width().min(full.height()) / 2.0 - 4.0;
    let label = r * 0.54;
    let ring_r = r - 9.5;

    // 8 seconds a turn, half a second to start and to stop
    let playing = !(snap.paused || snap.idle);
    if t.reduce_motion {
        rt.speed = 0.0;
        cx.ui.disc_rotation = 0.0;
    } else {
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        rt.speed = (rt.speed + if playing { dt } else { -dt } * 2.0).clamp(0.0, 1.0);
        if rt.speed > 0.0 {
            cx.ui.disc_rotation = (cx.ui.disc_rotation + 360.0 * dt / 8.0 * rt.speed) % 360.0;
        }
        if playing || rt.speed > 0.0 {
            ctx.request_repaint();
        }
    }
    let angle = cx.ui.disc_rotation.to_radians();

    let body = Rect::from_center_size(c, Vec2::splat((r + 2.0) * 2.0));
    let resp = ui.interact(body, Id::unique("skin-disc-body"), Sense::click_and_drag());
    let pointer = ctx.pointer_latest_pos().unwrap_or(c) - c;
    let hovered = ctx.pointer_hover_pos().is_some_and(|pp| (pp - c).length() <= r);
    let on_ring = snap.duration > 0.0 && (r - 22.0..=r + 2.0).contains(&pointer.length());
    let around = ((pointer.y.atan2(pointer.x) + FRAC_PI_2) / TAU).rem_euclid(1.0);
    let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    if on_ring && (pressed || (resp.clicked() && rt.seek.is_none())) {
        rt.seek = Some(around);
    } else if pointer.length() <= r {
        start_move(ui, &resp);
    }
    if let Some(at) = rt.seek {
        // a drag stops at the top instead of jumping to the other end
        let to = if (around - at).abs() < 0.5 { around } else { at.round() };
        rt.seek = Some(to);
        if !ui.input(|i| i.pointer.primary_down()) {
            cx.core.player.seek(to as f64 * snap.duration);
            rt.seek = None;
        }
    }
    if resp.secondary_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if resp.double_clicked() && !on_ring {
        cx.core.player.toggle_pause();
    }
    let ring_hot = rt.seek.is_some() || (resp.hovered() && on_ring);
    if ring_hot {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    let volume = wheel_volume(ui, cx, hovered);

    // record
    let key = [c.x, c.y, r, px];
    if rt.vinyl.as_ref().is_none_or(|v| v.0 != key) {
        rt.vinyl = Some((key, Arc::new(vinyl(c, r, label, px))));
    }
    if let Some((_, mesh)) = &rt.vinyl {
        p.add(Shape::Mesh(mesh.clone()));
    }

    // louder bits of the groove, they turn and flash up in the light
    let mut glints = Mesh::default();
    for i in 0..44 {
        let gr = label + 11.0 + (r - label - 31.0) * noise(i + 40);
        let from = angle + noise(i + 90) * TAU;
        let len = 0.25 + noise(i + 140) * 0.9;
        for k in 0..=8u32 {
            let f = k as f32 / 8.0;
            let a = from + len * f;
            let glow = (f * PI).sin() * (0.025 + 0.10 * sheen(a));
            let v = glints.vertices.len() as u32;
            for (d, w) in [(-1.2, 0.0), (0.0, glow), (1.2, 0.0)] {
                glints.colored_vertex(c + Vec2::angled(a) * (gr + d), Color32::from_white_alpha((w * 255.0) as u8));
            }
            if k > 0 {
                for e in [v - 3, v - 2] {
                    glints.add_triangle(e, e + 1, e + 3);
                    glints.add_triangle(e + 1, e + 4, e + 3);
                }
            }
        }
    }
    p.add(Shape::mesh(glints));

    // label
    let lr = label - 1.6;
    let art = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
    let img = cx.assets.images.get(&ctx, &art, lr * 2.0);
    let shown = img.map_or(0.0, |i| if t.reduce_motion { 1.0 } else { (i.age / 0.15).min(1.0) });
    p.circle_filled(c, label, hx(0xe9e3d8));
    p.circle_filled(c, lr, hx(0x1c1c21));
    let picture = |id: TextureId, uv: Rect, alpha: f32| {
        let mut m = rings(c, &[0.0, lr - px, lr], |i, _| if i == 2 { Color32::TRANSPARENT } else { Color32::WHITE.gamma_multiply(alpha) });
        m.texture_id = id;
        let back = egui::emath::Rot2::from_angle(-angle);
        for v in &mut m.vertices {
            v.uv = uv.center() + back * (v.pos - c) / lr * uv.size() * 0.5;
        }
        p.add(Shape::mesh(m));
    };
    // while a cover loads the label stays dark, without one it is an orange slice
    if img.is_none() && cx.assets.images.art_tint(&ctx, &art).is_some() {
        p.circle_filled(c, lr, hx(0xff7a18));
        p.circle_filled(c, lr * 0.91, hx(0xfff0d6));
        let (half, gap) = (PI / 9.0, lr * 0.022);
        for k in 0..9 {
            let mid = angle + half * 2.0 * k as f32;
            let side = half - gap / (lr * 0.84);
            let mut wedge = vec![c + Vec2::angled(mid) * (gap / half.sin())];
            wedge.extend((0..=8).map(|n| c + Vec2::angled(mid + side * (n as f32 / 4.0 - 1.0)) * lr * 0.84));
            p.add(Shape::convex_polygon(wedge, hx(0xffa02e), Stroke::NONE));
        }
    }
    if let Some(i) = img {
        picture(i.id, widgets::aspect_crop_uv(i.size, body), shown);
        if shown < 1.0 {
            ctx.request_repaint();
        }
    }
    p.add(Shape::mesh(rings(c, &[0.0, lr], |i, a| Color32::from_white_alpha((i as f32 * sheen(a) * 26.0) as u8))));
    p.circle_filled(c, 8.4, Color32::from_black_alpha(70));
    p.add(Shape::mesh(rings(c, &[4.5, 7.0, 7.0 + px], |i, a| {
        let l = 0.62 + 0.3 * (2.0 * (a - LIGHT)).cos();
        rgba(l, l, l, if i == 2 { 0.0 } else { 1.0 })
    })));
    p.circle_filled(c, 5.0, hx(0x0a0a0c));

    // song ring
    let progress = rt.seek.unwrap_or(if snap.duration > 0.0 { (snap.position / snap.duration).clamp(0.0, 1.0) as f32 } else { 0.0 });
    let hot = ctx.animate_bool_with_time(Id::unique("skin-disc-ring"), ring_hot, t.fast_secs());
    p.circle_stroke(c, ring_r, Stroke::new(3.0, Color32::from_white_alpha(26)));
    if snap.duration > 0.0 {
        let on = |f: f32| c + Vec2::angled(f * TAU - FRAC_PI_2) * ring_r;
        let n = (progress * 180.0).ceil().max(1.0) as usize;
        p.circle_filled(on(0.0), 1.5 + hot * 0.5, t.primary);
        p.add(Shape::line((0..=n).map(|k| on(progress * k as f32 / n as f32)).collect(), Stroke::new(3.0 + hot, t.primary)));
        let knob = on(progress);
        p.circle_filled(knob, 6.2 + hot * 1.6, Color32::from_black_alpha(110));
        p.circle_filled(knob, 4.8 + hot * 1.6, Color32::WHITE);
    }

    let op = ctx.animate_bool_with_time(Id::unique("skin-disc-hover"), hovered, t.normal_secs());
    let seek_t = ctx.animate_bool_with_time(Id::unique("skin-disc-seek"), rt.seek.is_some(), t.fast_secs());
    let veil = op.max(seek_t);
    if veil > 0.0 {
        p.add(Shape::mesh(rings(c, &[0.0, label, r - 18.0, r - 15.0], |i, _| {
            rgba(0.02, 0.02, 0.03, [0.74 + 0.10 * seek_t, 0.72 + 0.08 * seek_t, 0.42, 0.0][i] * veil)
        })));
    }
    let soft = Color32::from_white_alpha(200);
    if let Some(at) = rt.seek {
        let mut p = p.clone();
        p.multiply_opacity(seek_t);
        digits(&p, c - vec2(0.0, 8.0), Align2::CENTER_CENTER, &format_time(at as f64 * snap.duration), font_semibold(38.0), Color32::WHITE);
        digits(&p, c + vec2(0.0, 24.0), Align2::CENTER_CENTER, &format!("of {}", format_time(snap.duration)), font_regular(13.0), soft);
        return;
    }
    if op <= 0.0 {
        return;
    }
    let mut op_ui = ui.new_child(UiBuilder::new().max_rect(full));
    op_ui.set_opacity(op);
    let ui = &mut op_ui;
    let p = ui.painter().clone();
    let round = theme::Theme { radius: 40.0, ink: Color32::WHITE, surface3: Color32::from_white_alpha(38), surface4: Color32::from_white_alpha(64), ..t.clone() };
    let btn = |ui: &mut Ui, cx: &mut Ctx, x: f32, y: f32, glyph: &str, size: f32, tip: &str| {
        let at = Rect::from_center_size(c + vec2(x, y), Vec2::splat(size + 16.0));
        at_id(ui, tip, at, |ui| widgets::icon_button(ui, &mut *cx.assets, &round, glyph, size, Some(Color32::WHITE), false, tip, true)).clicked()
    };
    if btn(ui, cx, -20.0, -64.0, "maximize", 16.0, "Full player") {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if btn(ui, cx, 20.0, -64.0, "x", 16.0, "Quit") {
        cx.ui.push(UiAction::QuitApp);
    }
    if btn(ui, cx, -56.0, -10.0, "skip-back-fill", 22.0, "Previous") {
        cx.core.player.previous();
    }
    if btn(ui, cx, 56.0, -10.0, "skip-forward-fill", 22.0, "Next") {
        cx.core.player.next();
    }
    let play = Rect::from_center_size(c - vec2(0.0, 10.0), Vec2::splat(56.0));
    let r = at_id(ui, "disc-play", play, |ui| widgets::play_button(ui, &mut *cx.assets, t, 56.0, playing, snap.buffering, true));
    if r.clicked() {
        cx.core.player.toggle_pause();
    }

    if let Some(v) = volume {
        let glyph = if v == 0.0 { "volume-x" } else if v < 50.0 { "volume-1" } else { "volume-2" };
        let n = digits(&p, c + vec2(12.0, 46.0), Align2::CENTER_CENTER, &format!("{v:.0}%"), font_semibold(18.0), Color32::WHITE);
        widgets::draw_icon(ui, &mut *cx.assets, Rect::from_center_size(pos2(n.left() - 15.0, n.center().y), Vec2::splat(18.0)), glyph, Color32::WHITE);
        let bar = Rect::from_center_size(c + vec2(0.0, 68.0), vec2(110.0, 4.0));
        p.rect_filled(bar, cr(2.0), Color32::from_white_alpha(60));
        p.rect_filled(bar.with_max_x(bar.left() + bar.width() * v as f32 / 100.0), cr(2.0), Color32::WHITE);
        return;
    }
    let none = nothing_playing(snap);
    let title = if none { "Nothing playing".to_string() } else { track_title(snap) };
    let artist = snap.track.as_ref().map(|t| t.artist.clone()).unwrap_or_default();
    for (y, text, font, color, id) in [(38.0, title, font_semibold(15.0), Color32::WHITE, "disc-title"), (57.0, artist, font_regular(12.5), soft, "disc-artist")] {
        let g = elided(&p, &text, font, color, label * 2.4);
        let at = Rect::from_center_size(c + vec2(0.0, y), g.size());
        if g.elided {
            ui.interact(at, Id::unique(id), Sense::hover()).on_hover_text(text);
        }
        p.galley(at.min, g, color);
    }
    if !none {
        let mut time = format_time(snap.position);
        if snap.duration > 0.0 {
            time = format!("{time} / {}", format_time(snap.duration));
        }
        digits(&p, c + vec2(0.0, 76.0), Align2::CENTER_CENTER, &time, font_regular(12.0), soft);
    }
}

const RETRO_SIZE: Vec2 = vec2(550.0, 232.0);
const RETRO_LIT: u32 = 0x2bf07a;
const RETRO_GLASS: u32 = 0x050a07;

#[derive(Clone, Default)]
struct RetroMem {
    /// height and how long it still hangs there
    peaks: Vec<(f32, f32)>,
    line: String,
    volume: Option<f64>,
    volume_until: f64,
    /// the player needs a moment to arrive at a new place
    seek: Option<(f64, f64)>,
}

/// the retro skin is laid out in units, `s` points each, and every edge lands on a screen pixel
struct Deck {
    p: Painter,
    o: Pos2,
    s: f32,
    ppp: f32,
}

impl Deck {
    /// whole pixels in points, at least one
    fn px(&self, units: f32) -> f32 {
        (units * self.s * self.ppp).round().max(1.0) / self.ppp
    }

    fn snap(&self, at: Pos2) -> Pos2 {
        pos2((at.x * self.ppp).round() / self.ppp, (at.y * self.ppp).round() / self.ppp)
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_max(self.snap(self.o + vec2(x, y) * self.s), self.snap(self.o + vec2(x + w, y + h) * self.s))
    }

    fn fill(&self, r: Rect, top: u32, bottom: u32) {
        widgets::draw_vertical_gradient(&self.p, r, hx(top), hx(bottom), 0.0);
    }

    /// two steps, the light comes from the top left
    fn edge(&self, r: Rect, up: bool) {
        let b = self.px(1.0);
        let steps = if up { [(0xa0a4b0, 0x08090b), (0x6e727e, 0x212329)] } else { [(0x15161a, 0x767a87), (0x030403, 0x33363e)] };
        for (i, (light, dark)) in steps.into_iter().enumerate() {
            let r = r.shrink(i as f32 * b);
            let line = |min: Pos2, max: Pos2, c: u32| self.p.rect_filled(Rect::from_min_max(min, max), 0.0, hx(c));
            line(r.min, pos2(r.right(), r.top() + b), light);
            line(r.min, pos2(r.left() + b, r.bottom()), light);
            line(pos2(r.left(), r.bottom() - b), r.max, dark);
            line(pos2(r.right() - b, r.top()), r.max, dark);
        }
    }

    /// `at` belongs to the box around the capitals, five dots high
    fn text(&self, at: Pos2, align: egui::Align2, text: &str, dot: f32, color: Color32) -> Rect {
        let d = self.px(dot);
        let g = text_galley(&self.p, text, FontId::new(8.0 * d, FontFamily::Name("Tiny5".into())), color, 0.0);
        let size = vec2(g.size().x - d, 5.0 * d);
        let min = self.snap(align.anchor_size(at, size).min);
        self.p.galley(min - vec2(0.0, 2.0 * d), g, color);
        Rect::from_min_size(min, size)
    }

    fn glyph(&self, name: &str, center: Pos2, color: Color32) {
        let d = self.px(1.0);
        let min = self.snap(center - Vec2::splat(6.5 * d));
        let mut m = egui::Mesh::default();
        for (y, x) in (-6..=6).flat_map(|y| (-6..=6).map(move |x| (y, x))) {
            if retro_dot(name, x, y) {
                m.add_colored_rect(Rect::from_min_size(min + vec2((x + 6) as f32, (y + 6) as f32) * d, Vec2::splat(d)), color);
            }
        }
        self.p.add(Shape::mesh(m));
    }

    /// seven segments, the unlit ones shine through a little
    fn digit(&self, r: Rect, ch: char, lit: Color32, off: Color32) {
        let on = match ch {
            '0' => 0b0111111,
            '1' => 0b0000110,
            '2' => 0b1011011,
            '3' => 0b1001111,
            '4' => 0b1100110,
            '5' => 0b1101101,
            '6' => 0b1111101,
            '7' => 0b0000111,
            '8' => 0b1111111,
            '9' => 0b1101111,
            _ => 0b1000000,
        };
        let h = self.px(r.width() / self.s * 0.21) / 2.0;
        let gap = self.px(0.5);
        let mid = self.snap(r.center() - Vec2::splat(h)).y + h;
        let (left, right, top, bottom) = (r.left() + h, r.right() - h, r.top() + h, r.bottom() - h);
        let ends = [
            (pos2(left, top), pos2(right, top)),
            (pos2(right, top), pos2(right, mid)),
            (pos2(right, mid), pos2(right, bottom)),
            (pos2(left, bottom), pos2(right, bottom)),
            (pos2(left, mid), pos2(left, bottom)),
            (pos2(left, top), pos2(left, mid)),
            (pos2(left, mid), pos2(right, mid)),
        ];
        for (i, (a, b)) in ends.into_iter().enumerate() {
            let along = (b - a).normalized();
            let side = vec2(along.y, -along.x) * h;
            let (a, b) = (a + along * gap, b - along * gap);
            let (ai, bi) = (a + along * h, b - along * h);
            self.p.add(Shape::convex_polygon(vec![a, ai + side, bi + side, b, bi - side, ai - side], if on >> i & 1 == 1 { lit } else { off }, Stroke::NONE));
        }
    }

    /// a metal cap with ridges across the way it slides
    fn thumb(&self, r: Rect, sideways: bool) {
        self.fill(r, 0x8d919d, 0x4b4e59);
        self.edge(r, true);
        let b = self.px(1.0);
        let c = self.snap(r.center());
        for i in -2_i32..=2 {
            let at = i as f32 * 3.0 * b;
            let ridge = |off: f32| {
                if sideways {
                    Rect::from_min_max(pos2(c.x + at + off, r.top() + 3.0 * b), pos2(c.x + at + off + b, r.bottom() - 3.0 * b))
                } else {
                    Rect::from_min_max(pos2(r.left() + 5.0 * b, c.y + at + off), pos2(r.right() - 5.0 * b, c.y + at + off + b))
                }
            };
            if sideways || i.abs() < 2 {
                self.p.rect_filled(ridge(-b), 0.0, hx(0x24262c));
                self.p.rect_filled(ridge(0.0), 0.0, hx(0xb4b8c4));
            }
        }
    }
}

fn retro_dot(name: &str, x: i32, y: i32) -> bool {
    let (ax, ay) = (x.abs(), y.abs());
    match name {
        "play" => x >= -4 && ay * 4 <= (4 - x) * 3 + 1,
        "pause" => ay <= 5 && (2..=4).contains(&ax),
        "stop" => ax <= 5 && ay <= 5,
        "previous" => ay <= 5 && ((-6..=-5).contains(&x) || (x >= -3 && x <= 4 && ay * 7 <= (x + 3) * 5 + 2)),
        "next" => retro_dot("previous", -x, y),
        "eject" => (y <= 1 && ax <= y + 5) || ((3..=5).contains(&y) && ax <= 6),
        "minimize" => ax <= 3 && (2..=3).contains(&y),
        "full" => ax <= 4 && ay <= 4 && (ax == 4 || ay == 4 || y == -3),
        "quit" => ay <= 3 && ((0..=1).contains(&(x - y)) || (0..=1).contains(&(x + y))),
        "speaker" | "muted" if x <= 0 => if x <= -4 { ay <= 2 } else { ay <= x + 5 },
        "speaker" => (x == 2 && ay <= 1) || (x == 4 && ay <= 3) || (x == 6 && ay <= 5),
        "muted" => x >= 2 && ay <= 2 && (x - 4).abs() == ay,
        _ => false,
    }
}

/// trackpads send points, 120 of them count as one notch
fn wheel_notches(ui: &Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / 120.0,
                egui::Event::MouseWheel { delta, .. } => delta.y,
                _ => 0.0,
            })
            .sum()
    })
}

/// left and down are negative
fn retro_arrows(ui: &Ui, resp: &Response) -> f64 {
    if !resp.has_focus() {
        return 0.0;
    }
    let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
    ui.input(|i| {
        let n = |k: egui::Key| i.num_presses(k) as f64;
        n(egui::Key::ArrowRight) + n(egui::Key::ArrowUp) - n(egui::Key::ArrowLeft) - n(egui::Key::ArrowDown)
    })
}

/// with a lamp the text is on the button, without one its the tooltip
#[allow(clippy::too_many_arguments)]
fn bevel(ui: &mut Ui, d: &Deck, t: &theme::Theme, r: Rect, name: &str, text: &str, lamp: Option<bool>, enabled: bool) -> Response {
    let mut resp = ui.interact(r, Id::unique(("retro-bevel", name)), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    if lamp.is_none() {
        resp = resp.on_hover_text(text);
    }
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (top, bottom) = if pressed {
        (0x2c2e35, 0x3a3d45)
    } else if enabled && resp.hovered() {
        (0x7b7f8b, 0x565964)
    } else {
        (0x666a75, 0x42454e)
    };
    d.fill(r, top, bottom);
    d.edge(r, !pressed);
    let b = d.px(1.0);
    let c = r.center() + Vec2::splat(if pressed { b } else { 0.0 });
    let ink = hx(0xf0f1f5);
    if let Some(on) = lamp {
        let side = d.px(8.0);
        let x = r.left() + (r.width() * 0.05).max(6.0 * b) + c.x - r.center().x;
        let led = Rect::from_min_size(d.snap(pos2(x, c.y - side / 2.0)), Vec2::splat(side));
        d.p.rect_filled(led, 0.0, hx(0x101114));
        d.p.rect_filled(led.shrink(b), 0.0, if on { hx(RETRO_LIT) } else { hx(0x173322) });
        d.text(pos2((led.right() + r.right()) / 2.0 + c.x - r.center().x, c.y), egui::Align2::CENTER_CENTER, text, 2.0, ink);
    } else if enabled {
        d.glyph(name, c, if name == "muted" { hx(0xff6a4d) } else { ink });
    } else {
        // the old way to say it does nothing, only pressed into the metal
        d.glyph(name, c + Vec2::splat(b), hx(0x767a86));
        d.glyph(name, c, hx(0x2c2e35));
    }
    widgets::focus_ring(ui, t, &resp, CornerRadius::ZERO);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Button, enabled, lamp == Some(true), text));
    resp
}

fn retro(ui: &mut Ui, cx: &mut Ctx, full: Rect, skin: &mut SkinRt) {
    let t = cx.theme;
    let snap = cx.snap;
    let ctx = ui.ctx().clone();
    let (now, dt) = ui.input(|i| (i.time, i.unstable_dt.min(0.2)));
    let mem_id = Id::unique("skin-retro-mem");
    let mut mem = ui.data_mut(|m| std::mem::take(m.get_temp_mut_or_default::<RetroMem>(mem_id)));
    let mut wake = f32::INFINITY;
    let empty = nothing_playing(snap);
    let live = bars_live(cx);
    hold(cx, &mut skin.held, "skin-retro", live);

    let s = (full.width() / RETRO_SIZE.x).min(full.height() / RETRO_SIZE.y);
    let d = Deck { p: ui.painter().clone(), o: full.min, s, ppp: ctx.pixels_per_point() };
    // the display takes what a bigger window has left
    let (w, h) = (full.width() / s, full.height() / s);
    let b = d.px(1.0);
    let lit = hx(RETRO_LIT);
    let glass_color = hx(RETRO_GLASS);
    let unlit = |c: Color32| theme::lerp_color(glass_color, c, 0.13);

    let chassis = d.rect(0.0, 0.0, w, h);
    widgets::draw_vertical_gradient_stops(&d.p, chassis, &[(0.0, hx(0x5b5f6a)), (0.14, hx(0x474a54)), (1.0, hx(0x2b2d34))], 0.0);
    d.edge(chassis, true);

    // title bar
    let bar = d.rect(6.0, 5.0, w - 12.0, 21.0);
    let drag = ui.interact(bar, Id::unique("skin-retro-drag"), Sense::click_and_drag());
    start_move(ui, &drag);
    if drag.double_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    let name = d.text(d.rect(0.0, 5.0, w, 21.0).center(), egui::Align2::CENTER_CENTER, "ORANGPLAYER", 2.0, hx(0xf0f1f5));
    let buttons = d.rect(w - 80.0, 5.0, 74.0, 21.0).left();
    for (x0, x1) in [(bar.left(), name.left() - 5.0 * b), (name.right() + 5.0 * b, buttons - 5.0 * b)] {
        for i in 0..4 {
            let y = d.snap(pos2(0.0, bar.center().y)).y + (i as f32 * 5.0 - 10.0) * b;
            let rib = |from: f32, to: f32, c: Color32| d.p.rect_filled(Rect::from_min_max(pos2(x0, y + from * b), pos2(x1, y + to * b)), 0.0, c);
            rib(0.0, 1.0, theme::lighter(t.primary, 1.3));
            rib(1.0, 3.0, t.primary);
            rib(3.0, 4.0, theme::darker(t.primary, 2.4));
        }
    }
    if bevel(ui, &d, t, d.rect(w - 80.0, 5.0, 24.0, 21.0), "minimize", "Minimize", None, true).clicked() {
        cx.ui.push(UiAction::MinimizeWindow);
    }
    if bevel(ui, &d, t, d.rect(w - 55.0, 5.0, 24.0, 21.0), "full", "Full player", None, true).clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    if bevel(ui, &d, t, d.rect(w - 30.0, 5.0, 24.0, 21.0), "quit", "Quit", None, true).clicked() {
        cx.ui.push(UiAction::QuitApp);
    }

    // volume
    let shaft = d.rect(w - 60.0, 32.0, 50.0, h - 142.0);
    let slot = Rect::from_center_size(d.snap(shaft.center()), vec2(d.px(6.0), shaft.height()));
    let cap = vec2(d.px(34.0), d.px(15.0));
    let vr = ui.interact(shaft, Id::unique("skin-retro-vol"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let travel = (shaft.height() - cap.y).max(1.0);
    let mut volume = snap.volume;
    if vr.is_pointer_button_down_on() || vr.clicked() {
        if let Some(at) = vr.interact_pointer_pos() {
            volume = ((shaft.bottom() - cap.y / 2.0 - at.y) / travel * 100.0).clamp(0.0, 100.0) as f64;
        }
    }
    let notches = if ctx.pointer_hover_pos().is_some_and(|at| full.contains(at)) { wheel_notches(ui) as f64 } else { 0.0 };
    volume = (volume + (notches + retro_arrows(ui, &vr)) * 5.0).clamp(0.0, 100.0);
    if volume != snap.volume {
        if snap.muted {
            cx.core.player.set_muted(false);
        }
        cx.core.player.set_volume(volume);
    }
    if mem.volume.is_some_and(|v| (v - volume).abs() > 0.4) || vr.is_pointer_button_down_on() {
        mem.volume_until = now + 1.5;
    }
    mem.volume = Some(volume);
    d.p.rect_filled(slot, 0.0, hx(0x0a0b0d));
    d.edge(slot, false);
    for i in 0..=10 {
        let y = d.snap(shaft.min + vec2(0.0, cap.y / 2.0 + travel * i as f32 / 10.0)).y;
        let long = d.px(if i % 5 == 0 { 8.0 } else { 5.0 });
        for x in [slot.left() - d.px(5.0) - long, slot.right() + d.px(5.0)] {
            d.p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(long, b)), 0.0, hx(0x15161a));
            d.p.rect_filled(Rect::from_min_size(pos2(x, y + b), vec2(long, b)), 0.0, hx(0x767a86));
        }
    }
    let top = shaft.bottom() - cap.y - travel * volume as f32 / 100.0;
    d.thumb(Rect::from_min_size(d.snap(pos2(slot.center().x - cap.x / 2.0, top)), cap), false);
    widgets::focus_ring(ui, t, &vr, CornerRadius::ZERO);
    vr.widget_info(|| egui::WidgetInfo::slider(true, volume, "Volume"));
    let (sound, tip) = if snap.muted { ("muted", "Unmute") } else { ("speaker", "Mute") };
    if bevel(ui, &d, t, d.rect(w - 60.0, h - 106.0, 50.0, 22.0), sound, tip, None, true).clicked() {
        cx.core.player.set_muted(!snap.muted);
    }

    // place in the song
    let rail = d.rect(10.0, h - 77.0, w - 20.0, 20.0);
    let groove = d.rect(10.0, h - 71.0, w - 20.0, 8.0);
    let cap = vec2(d.px(38.0), rail.height());
    let can_seek = !empty && snap.duration > 0.0;
    let mut sr = ui.interact(rail, Id::unique("skin-retro-seek"), if can_seek { Sense::click_and_drag() } else { Sense::hover() });
    let travel = (rail.width() - cap.x).max(1.0);
    if can_seek {
        sr = sr.on_hover_cursor(CursorIcon::PointingHand);
        let held = sr.is_pointer_button_down_on();
        let released = sr.clicked() || sr.drag_stopped();
        if held || released {
            if let Some(at) = sr.interact_pointer_pos() {
                let part = ((at.x - rail.left() - cap.x / 2.0) / travel).clamp(0.0, 1.0);
                mem.seek = Some((part as f64 * snap.duration, now + 0.4));
            }
        }
        let step = retro_arrows(ui, &sr);
        if step != 0.0 {
            mem.seek = Some(((snap.position + step * 5.0).clamp(0.0, snap.duration), now + 0.4));
        }
        if let Some((to, _)) = mem.seek.filter(|_| released || step != 0.0) {
            cx.core.player.seek(to);
        }
    }
    mem.seek = mem.seek.filter(|(_, until)| can_seek && now < *until);
    if let Some((_, until)) = mem.seek {
        wake = wake.min((until - now) as f32);
    }
    let position = mem.seek.map_or(snap.position, |(to, _)| to);
    d.p.rect_filled(groove, 0.0, hx(0x0a0b0d));
    d.edge(groove, false);
    if can_seek {
        let part = (position / snap.duration).clamp(0.0, 1.0) as f32;
        let thumb = Rect::from_min_size(d.snap(pos2(rail.left() + travel * part, rail.top())), cap);
        let done = groove.shrink2(vec2(2.0 * b, 3.0 * b));
        d.p.rect_filled(Rect::from_min_max(done.min, pos2(thumb.center().x, done.bottom())), 0.0, theme::lerp_color(glass_color, lit, 0.7));
        d.thumb(thumb, true);
        widgets::focus_ring(ui, t, &sr, CornerRadius::ZERO);
    }
    sr.widget_info(|| egui::WidgetInfo::slider(can_seek, position, "Position"));

    // display
    let glass = d.rect(10.0, 32.0, w - 80.0, h - 116.0);
    d.fill(glass, 0x0b1710, RETRO_GLASS);
    d.edge(glass, false);

    let line = match snap.track.as_ref().filter(|_| !empty) {
        Some(tr) => {
            let title = [tr.artist.clone(), tr.display_title()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
            if snap.duration > 0.0 { format!("{title} ({})", cx.core.player.format_time(snap.duration)) } else { title }
        }
        None => "OrangPlayer".to_string(),
    };
    if mem.line != line {
        skin.marquee_running = false;
        mem.line = line.clone();
    }
    let dot = d.px(3.0);
    let strip = d.rect(18.0, 38.0, w - 96.0, 1.0);
    let strip = Rect::from_min_size(strip.min, vec2((strip.width() / dot).floor(), 10.0) * dot);
    let grid = d.px(0.8);
    let dotted = dot > 2.5 * grid;
    if dotted {
        d.p.rect_filled(strip, 0.0, unlit(lit));
    }
    let base = strip.min + vec2(0.0, 3.0 * dot);
    let clipped = Deck { p: d.p.with_clip_rect(strip.intersect(d.p.clip_rect())), ..d };
    if now < mem.volume_until {
        wake = wake.min((mem.volume_until - now) as f32);
        clipped.text(base, egui::Align2::LEFT_TOP, &format!("Volume {}%", volume.round()), 3.0, lit);
    } else {
        let font = FontId::new(8.0 * dot, FontFamily::Name("Tiny5".into()));
        let long = text_galley(&d.p, &line, font.clone(), lit, 0.0).size().x > strip.width() + dot;
        if long && !t.reduce_motion {
            let round = format!("{line}   ***   ");
            let dots = (text_galley(&d.p, &round, font, lit, 0.0).size().x / dot).round();
            // it waits a moment at the start, then moves by whole dots
            let at = &mut cx.ui.retro_marquee_offset;
            *at = if skin.marquee_running { *at + dt * 18.0 } else { -27.0 };
            if *at >= dots {
                *at -= dots;
            }
            wake = wake.min(if *at < 0.0 { -*at / 18.0 } else { (1.0 - at.fract()) / 18.0 }).max(0.02);
            clipped.text(base - vec2(at.max(0.0).floor() * dot, 0.0), egui::Align2::LEFT_TOP, &format!("{round}{line}"), 3.0, lit);
        } else if long {
            let g = elided(&d.p, &line, font, lit, strip.width());
            clipped.p.galley(base - vec2(0.0, 2.0 * dot), g, lit);
        } else {
            clipped.text(base, egui::Align2::LEFT_TOP, &line, 3.0, lit);
        }
        skin.marquee_running = long;
        if long {
            ui.interact(strip, Id::unique("skin-retro-title"), Sense::hover()).on_hover_text(&line);
        }
    }
    if dotted {
        let mut m = egui::Mesh::default();
        for i in 1..=(strip.width() / dot).round() as i32 {
            m.add_colored_rect(Rect::from_min_size(pos2(strip.left() + i as f32 * dot - grid, strip.top()), vec2(grid, strip.height())), theme::alpha(glass_color, 0.5));
        }
        for i in 1..=10 {
            m.add_colored_rect(Rect::from_min_size(pos2(strip.left(), strip.top() + i as f32 * dot - grid), vec2(strip.width(), grid)), theme::alpha(glass_color, 0.5));
        }
        d.p.add(Shape::mesh(m));
    }

    // time, bigger when the window is
    let room = h - 184.0;
    let q = (room / 48.0).clamp(1.0, 1.6);
    let secs = position.max(0.0) as i64;
    let time = if empty {
        "--:--".to_string()
    } else if secs.max(snap.duration as i64) >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    };
    let mut on = !empty;
    if snap.paused && !snap.idle && !t.reduce_motion && mem.seek.is_none() {
        let phase = now % 1.2;
        on = phase < 0.8;
        wake = wake.min((if on { 0.8 - phase } else { 1.2 - phase }) as f32 + 0.01);
    }
    let wide = if time.len() > 5 { 22.0 } else { 28.0 };
    let color = if on { lit } else { theme::lerp_color(glass_color, lit, if empty { 0.4 } else { 0.13 }) };
    let mut x = 20.0;
    let y = 76.0 + (room - 48.0 * q) / 2.0;
    for ch in time.chars() {
        if ch == ':' {
            for at in [0.3, 0.64] {
                let side = d.px(wide * q * 0.21);
                d.p.rect_filled(Rect::from_min_size(d.snap(d.o + vec2(x + q, y + 48.0 * q * at) * s), Vec2::splat(side)), 0.0, color);
            }
            x += (wide * 0.21 + 7.0) * q;
        } else {
            d.digit(d.rect(x, y, wide * q, 48.0 * q), ch, color, unlit(lit));
            x += (wide + 5.0) * q;
        }
    }

    // what plays
    let foot = d.rect(20.0, h - 101.0, 13.0, 10.0);
    let label = if empty {
        "OPEN A FILE".to_string()
    } else {
        let source = if snap.buffering { "LOADING" } else { theme::source_badge_info(&snap.track.as_ref().unwrap().source, t).0 };
        format!("{}/{}  {source}", snap.index + 1, snap.queue.len())
    };
    let sign = if empty {
        "eject"
    } else if snap.idle {
        "stop"
    } else if snap.paused {
        "pause"
    } else {
        "play"
    };
    d.glyph(sign, foot.center(), lit);
    d.text(pos2(foot.right() + d.px(6.0), foot.center().y), egui::Align2::LEFT_CENTER, &label, 2.0, lit);

    // spectrum of small lamps
    let area = d.rect(x + 14.0, 76.0, w - 78.0 - x - 14.0, h - 167.0);
    let (cell_w, gap_w, gap_h) = (d.px(10.0), d.px(2.0), d.px(1.0));
    let columns = ((area.width() + gap_w) / cell_w).floor().max(0.0) as usize;
    let rows = (area.height() / d.px(4.0)).floor().clamp(1.0, 32.0);
    let cell_h = (area.height() * d.ppp / rows).floor().max(2.0) / d.ppp;
    let levels = if live { cx.core.visualizer.levels(columns.max(1), false) } else { Vec::new() };
    mem.peaks.resize(columns, (0.0, 0.0));
    let mut m = egui::Mesh::default();
    for (i, (peak, hang)) in mem.peaks.iter_mut().enumerate() {
        let level = levels.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if level >= *peak {
            (*peak, *hang) = (level, 0.5);
        } else if *hang > 0.0 {
            *hang -= dt;
        } else {
            *peak = (*peak - 0.5 * dt).max(0.0);
        }
        let tip = (*peak * rows).ceil();
        for row in 0..rows as i32 {
            let row = row as f32;
            let color = if row >= rows * 0.84 { hx(0xff4b33) } else if row >= rows * 0.6 { hx(0xf5d033) } else { lit };
            // the time stays the brightest thing here
            let shine = if row + 1.0 == tip { color } else if row < (level * rows).round() { theme::lerp_color(glass_color, color, 0.72) } else { unlit(color) };
            let min = pos2(area.right() - (columns - i) as f32 * cell_w + gap_w, area.bottom() - (row + 1.0) * cell_h + gap_h);
            m.add_colored_rect(Rect::from_min_size(min, vec2(cell_w - gap_w, cell_h - gap_h)), shine);
        }
    }
    d.p.add(Shape::mesh(m));
    if live {
        wake = wake.min(0.016);
    } else if mem.peaks.iter().any(|p| p.0 > 0.0) {
        wake = wake.min(0.033);
    }

    // buttons, wider in a wide window
    let f = (w - 20.0) / 530.0;
    for (x, wide) in [(0.0, 246.0), (253.0, 46.0), (306.0, 224.0)] {
        let tray = d.rect(10.0 + x * f, h - 50.0, wide * f, 40.0);
        d.p.rect_filled(tray, 0.0, hx(0x0a0b0d));
        d.edge(tray, false);
    }
    let key = |x: f32, wide: f32| d.rect(10.0 + x * f, h - 48.0, wide * f, 36.0);
    if bevel(ui, &d, t, key(2.0, 44.0), "previous", "Previous", None, !empty).clicked() {
        cx.core.player.previous();
    }
    if bevel(ui, &d, t, key(47.0, 62.0), "play", "Play", None, !empty).clicked() {
        cx.core.player.set_paused(false);
    }
    if bevel(ui, &d, t, key(110.0, 44.0), "pause", "Pause", None, !empty && !snap.idle).clicked() {
        cx.core.player.toggle_pause();
    }
    if bevel(ui, &d, t, key(155.0, 44.0), "stop", "Stop", None, !empty && !snap.idle).clicked() {
        cx.core.player.stop();
    }
    if bevel(ui, &d, t, key(200.0, 44.0), "next", "Next", None, !empty).clicked() {
        cx.core.player.next();
    }
    if bevel(ui, &d, t, key(255.0, 42.0), "eject", "Open files", None, true).clicked() {
        cx.ui.push(UiAction::PickFiles);
    }
    if bevel(ui, &d, t, key(308.0, 99.0), "shuffle", "SHUFFLE", Some(snap.shuffle), true).clicked() {
        cx.core.player.set_shuffle(!snap.shuffle);
    }
    let repeat = match snap.repeat.as_str() {
        "all" => "REPEAT ALL",
        "one" => "REPEAT ONE",
        _ => "REPEAT",
    };
    if bevel(ui, &d, t, key(408.0, 120.0), "repeat", repeat, Some(snap.repeat != "off"), true).clicked() {
        cycle_repeat(cx, true);
    }

    if wake.is_finite() {
        ctx.request_repaint_after(Duration::from_secs_f32(wake.max(0.0)));
    }
    ui.data_mut(|m| m.insert_temp(mem_id, mem));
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

/// the main view and the app window size each other
#[derive(Default)]
struct Follow {
    view: (f32, f32),
    win: (f32, f32),
    asked: Option<(f32, f32)>,
    frames: u32,
}

#[derive(Debug, PartialEq)]
enum Fit {
    Keep,
    SizeWindow,
    SizeView,
}

impl Follow {
    fn step(&mut self, view: (f32, f32), win: (f32, f32)) -> Fit {
        // a scale of 125 percent can be off by one
        let near = |a: (f32, f32)| (a.0 - win.0).abs() <= 1.0 && (a.1 - win.1).abs() <= 1.0;
        let moved = std::mem::replace(&mut self.win, win) != win;
        if view.0 > 0.0 && view.1 > 0.0 && view != self.view {
            self.view = view;
            self.frames = 0;
            self.asked = (!near(view)).then_some(view);
            return if self.asked.is_some() { Fit::SizeWindow } else { Fit::Keep };
        }
        let Some(asked) = self.asked else { return if moved { Fit::SizeView } else { Fit::Keep } };
        self.frames += 1;
        if near(asked) {
            self.asked = None;
        } else if self.frames > 60 {
            // the screen is too small or the system chose another size
            self.asked = None;
            return Fit::SizeView;
        }
        Fit::Keep
    }
}

fn wmp(ui: &mut Ui, cx: &mut Ctx, full: Rect, skin: &mut SkinRt) {
    let ctx = ui.ctx().clone();
    let skin_id = skin.id.clone();
    let SkinRt { kind, failed, gifs, held, follow, .. } = skin;
    let Kind::Wmp(rt) = kind else { return };

    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut acts = rt.tick(dt, &WmpPlayerSnapshot::from_player(cx.snap));

    let view = rt.main_view_size();
    let win = (full.width().round(), full.height().round());
    match follow.step(view, win) {
        Fit::SizeWindow => resize(&ctx, cx.ui, view.into()),
        Fit::SizeView => {
            acts.extend(rt.on_resize(win.0, win.1));
            if rt.main_view_size() == win {
                follow.view = win;
            }
        }
        Fit::Keep => {}
    }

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
    fn a_wmp_view_and_its_window_agree() {
        let mut f = Follow::default();
        assert_eq!(f.step((400.0, 300.0), (980.0, 600.0)), Fit::SizeWindow);
        assert_eq!(f.step((400.0, 300.0), (980.0, 600.0)), Fit::Keep);
        // one off by rounding is there, so the next change is the user
        assert_eq!(f.step((400.0, 300.0), (401.0, 300.0)), Fit::Keep);
        assert_eq!(f.step((400.0, 300.0), (500.0, 350.0)), Fit::SizeView);
        f.view = (500.0, 350.0);
        assert_eq!(f.step((500.0, 350.0), (520.0, 350.0)), Fit::SizeView);
        // a window that can never get that big
        assert_eq!(f.step((3000.0, 2000.0), (520.0, 350.0)), Fit::SizeWindow);
        let mut fits: Vec<Fit> = (0..100).map(|_| f.step((3000.0, 2000.0), (1900.0, 1000.0))).collect();
        fits.retain(|f| *f != Fit::Keep);
        assert_eq!(fits, [Fit::SizeView]);
    }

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
