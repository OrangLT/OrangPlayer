#[cfg(target_os = "linux")]
use crate::linux::{hyprland, palette};
use crate::theme::Theme;
use eframe::egui::{self, Vec2, ViewportCommand as VC};

pub fn on_hyprland() -> bool {
    #[cfg(target_os = "linux")]
    return hyprland::active();
    #[cfg(not(target_os = "linux"))]
    false
}

pub fn show(ctx: &egui::Context) {
    #[cfg(target_os = "linux")]
    if on_hyprland() {
        return hyprland::show();
    }
    ctx.send_viewport_cmd(VC::Visible(true));
    ctx.send_viewport_cmd(VC::Minimized(false));
    ctx.send_viewport_cmd(VC::Focus);
}

pub fn hide(ctx: &egui::Context) {
    #[cfg(target_os = "linux")]
    if on_hyprland() {
        return hyprland::hide();
    }
    ctx.send_viewport_cmd(VC::Minimized(true));
}

pub fn toggle(ctx: &egui::Context) {
    #[cfg(target_os = "linux")]
    if on_hyprland() {
        return hyprland::toggle();
    }
    if ctx.input(|i| i.viewport().focused == Some(true)) { hide(ctx) } else { show(ctx) }
}

/// without taking the focus
pub fn bring() {
    #[cfg(target_os = "linux")]
    hyprland::bring();
}

/// drops the border and shadow around a see through window
pub fn bare(on: bool) {
    #[cfg(target_os = "linux")]
    hyprland::bare(on);
    #[cfg(windows)]
    crate::win::BARE.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = on;
}

/// none puts it back in its tile
pub fn shape(size: Option<Vec2>, corner: bool) {
    #[cfg(target_os = "linux")]
    hyprland::shape(size.map(|s| hyprland::Shape { size: (s.x, s.y), corner }));
    #[cfg(not(target_os = "linux"))]
    let _ = (size, corner);
}

/// and whether it starts maximized with that size behind it
pub fn start_size() -> (Vec2, bool) {
    let full = egui::vec2(1360.0, 860.0);
    #[cfg(windows)]
    if let Some(size) = crate::win::smaller_size(full.x, full.y) {
        return (size.into(), true);
    }
    (full, false)
}

/// a tile can be any size, a minimum would only get in the way
pub fn min_size(normal: Vec2) -> Vec2 {
    if on_hyprland() { normal.min(egui::vec2(200.0, 80.0)) } else { normal }
}

pub fn tint(theme: &mut Theme, s: &orang_core::settings::AppSettings, ctx: &egui::Context) {
    #[cfg(target_os = "linux")]
    palette::tint(theme, s.store.get_bool(palette::KEY, false), ctx);
    #[cfg(not(target_os = "linux"))]
    let _ = (theme, s, ctx);
}
