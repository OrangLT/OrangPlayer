use super::{hyprland, palette};
use crate::app::Ctx;
use crate::state::UiAction;
use crate::widgets::{brand_button, settings_card, toggle_row};
use eframe::egui::Ui;
use orang_core::shortcuts;

const SETUP: &str = include_str!("../../../../packaging/hyprland/orangplayer.lua");

pub fn show(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let title = if hyprland::active() { "Hyprland" } else { "Desktop" };
    settings_card(ui, theme, title, "", None, |ui| {
        let (mut colors, mut keys) = {
            let s = cx.core.settings.lock().unwrap();
            (s.store.get_bool(palette::KEY, false), shortcuts::enabled(&s))
        };
        if toggle_row(ui, theme, "Use desktop colors", "Takes colors from pywal, matugen or Hyprland.", &mut colors, true) {
            save(cx, palette::KEY, colors);
        }
        if toggle_row(ui, theme, "Global shortcuts", "Keys work while another window is open.", &mut keys, true) {
            save(cx, shortcuts::KEY, keys);
            shortcuts::set(keys);
        }
        if hyprland::active() && brand_button(ui, cx.assets, theme, "Copy Hyprland setup", None, true, true).clicked() {
            cx.ui.push(UiAction::CopyText(SETUP.into()));
            cx.ui.toast("Copied, paste it into hyprland.lua", "info");
        }
    });
}

fn save(cx: &Ctx, key: &str, on: bool) {
    let mut s = cx.core.settings.lock().unwrap();
    s.store.set_bool(key, on);
    s.save();
}
