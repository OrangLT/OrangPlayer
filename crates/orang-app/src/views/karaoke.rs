//! esc is in the window shortcuts, not here

use crate::app::Ctx;
use crate::pages::now_playing::{self, Sim, elided, place};
use crate::theme::{self, TEXT_LG, TEXT_XL};
use crate::views::lyrics::{self, LyricsOpts};
use crate::widgets;
use eframe::egui::{self, Color32, Id, Order, Rect, Sense, Ui, pos2, vec2};

pub fn show(ui: &mut Ui, cx: &mut Ctx) {
    let full = ui.max_rect();
    let th = cx.theme;
    let snap = cx.snap;
    let track = snap.track.clone().unwrap_or_default();
    let ctx = ui.ctx().clone();
    egui::Area::new(Id::unique("karaoke_overlay")).order(Order::Foreground).fixed_pos(full.min).show(&ctx, |ui| {
        ui.set_clip_rect(full);
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        if !track.art.is_empty() {
            let src = format!("{}{}", crate::assets::DARK_PREFIX, track.art);
            widgets::draw_blurred_backdrop(ui, cx.assets, full, &src, 1.0, 0.0, Color32::BLACK);
        }
        widgets::draw_vertical_gradient_stops(
            ui.painter(),
            full,
            &[(0.0, Color32::from_black_alpha(51)), (1.0, Color32::from_black_alpha(191))],
            0.0,
        );
        // keeps clicks from reaching the page behind
        ui.interact(full, Id::unique("karaoke_block"), Sense::click_and_drag());

        let viz_on = cx.core.settings.lock().unwrap().visualizer;
        let vh = full.height() * 0.25;
        let vr = Rect::from_min_max(pos2(full.left(), full.bottom() - vh), full.right_bottom());
        if viz_on {
            now_playing::visualizer(ui, cx, vr, "karaoke", Sim::Karaoke, 64, 0.35, false);
        } else {
            cx.core.visualizer.hold("karaoke", false);
        }

        let inner = full.shrink(48.0);
        let cover = Rect::from_min_size(inner.min, vec2(64.0, 64.0));
        widgets::draw_cover(ui, cx.assets, th, cover, &track.art, "music", th.radius_large);
        let close = Rect::from_min_size(pos2(inner.right() - 36.0, inner.top() + 14.0), vec2(36.0, 36.0));
        let play = Rect::from_min_size(pos2(close.left() - 16.0 - 38.0, inner.top() + 13.0), vec2(38.0, 38.0));
        let tx = cover.right() + 16.0;
        let tw = play.left() - 16.0 - tx;
        let title = if track.source.is_empty() { "Nothing playing".to_string() } else { track.display_title() };
        let g1 = elided(ui.painter(), &title, theme::font_bold(TEXT_XL), Color32::WHITE, tw, 0.0);
        let g2 = elided(ui.painter(), track.display_artist(), theme::font_regular(TEXT_LG), Color32::from_white_alpha(179), tw, 0.0);
        let h1 = g1.size().y;
        let col_h = h1 + 2.0 + g2.size().y;
        let ty = inner.top() + (64.0 - col_h) / 2.0;
        ui.painter().galley(pos2(tx, ty), g1, Color32::WHITE);
        ui.painter().galley(pos2(tx, ty + h1 + 2.0), g2, Color32::from_white_alpha(179));
        let glyph = if snap.paused { "play-fill" } else { "pause-fill" };
        if place(ui, play, |ui| widgets::icon_button(ui, cx.assets, th, glyph, 22.0, Some(Color32::WHITE), false, "", true)).clicked() {
            cx.core.player.toggle_pause();
        }
        if place(ui, close, |ui| widgets::icon_button(ui, cx.assets, th, "minimize", 20.0, Some(Color32::WHITE), false, "Close (Esc)", true)).clicked() {
            cx.ui.karaoke = false;
        }

        let lr = Rect::from_min_max(pos2(inner.left(), inner.top() + 64.0 + 24.0), inner.right_bottom());
        let o = LyricsOpts {
            font_size: 26f32.max(44f32.min(full.height() / 18.0)),
            centered: true,
            dim: Color32::from_white_alpha(89),
            bright: Color32::WHITE,
        };
        place(ui, lr, |ui| lyrics::show_with(ui, cx, &o));
    });
}
