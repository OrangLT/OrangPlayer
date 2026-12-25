//! shown when a tile is too small for the full player

use crate::app::Ctx;
use crate::state::{ListKind, Page, UiAction};
use crate::theme::{self, TEXT, TEXT_SM};
use crate::views::sidebar::{at_id, lay};
use crate::widgets;
use eframe::egui::{self, Rect, Vec2, pos2, vec2};

pub const RAIL_W: f32 = 56.0;

pub fn fits(size: Vec2) -> bool {
    size.x < 420.0 || size.y < 300.0
}

pub fn rail(ui: &mut egui::Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let full = ui.max_rect();
    let page = cx.ui.current_page().clone();
    let x = full.center().x;
    widgets::draw_logo(ui, cx.assets, Rect::from_center_size(pos2(x, full.top() + 28.0), vec2(26.0, 26.0)));
    let items = [
        ("house", "Home", page == Page::Home, UiAction::Navigate(Page::Home)),
        ("search", "Search", matches!(page, Page::Search { .. }), UiAction::Navigate(Page::Search { query: String::new() })),
        ("library", "Library", matches!(page, Page::Library { .. }), UiAction::Navigate(Page::Library { tab: "playlists".into() })),
        ("heart", "Liked Songs", page == Page::List(ListKind::Liked), UiAction::Navigate(Page::List(ListKind::Liked))),
        ("download", "Downloads", page == Page::List(ListKind::Downloads), UiAction::Navigate(Page::List(ListKind::Downloads))),
        ("settings", "Settings", page == Page::Settings, UiAction::Navigate(Page::Settings)),
    ];
    for (i, (glyph, tip, on, act)) in items.into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(x, full.top() + 74.0 + i as f32 * 38.0), vec2(34.0, 34.0));
        if r.bottom() > full.bottom() {
            break;
        }
        if at_id(ui, tip, r, |ui| widgets::icon_button(ui, cx.assets, th, glyph, 18.0, None, on, tip, true)).clicked() {
            cx.ui.push(act);
        }
    }
}

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let snap = cx.snap;
    if snap.has_video && !snap.audio_only {
        return crate::views::pip::picture(ui, cx, false);
    }
    let th = cx.theme;
    let rect = ui.max_rect();
    let track = snap.track.clone().filter(|t| !t.source.is_empty());
    let tint = theme::alpha(th.art, if track.is_some() { 0.10 } else { 0.03 });
    ui.painter().rect_filled(rect, 0.0, theme::tint(th.surface1, tint));

    let pad = 16.0;
    let stacked = rect.height() > rect.width() * 0.9;
    let room = rect.shrink(pad);
    let text_h = 100.0;
    let side = if stacked { room.width().min(room.height() - text_h - pad) } else { room.height().min(room.width() * 0.42) }.max(0.0);
    let cover = if stacked {
        let top = room.top() + (room.height() - side - pad - text_h).max(0.0) * 0.5;
        Rect::from_min_size(pos2(room.center().x - side * 0.5, top), vec2(side, side))
    } else {
        Rect::from_min_size(pos2(room.left(), room.center().y - side * 0.5), vec2(side, side))
    };
    let src = track.as_ref().map(|t| t.art.as_str()).unwrap_or("");
    widgets::draw_cover(ui, cx.assets, th, cover, src, "music", th.radius_large);

    let (left, w) = if stacked { (room.left(), room.width()) } else { (cover.right() + pad, room.right() - cover.right() - pad) };
    let mut y = if stacked { cover.bottom() + pad } else { room.center().y - text_h * 0.5 };
    let (title, artist) = match &track {
        Some(t) => (t.display_title(), t.artist.clone()),
        None => ("Nothing playing".to_string(), String::new()),
    };
    for (text, font, color) in [(title, theme::font_semibold(TEXT), th.ink), (artist, theme::font_regular(TEXT_SM), th.ink_muted)] {
        let g = lay(ui, &text, font, color, w, 0.0);
        let x = if stacked { left + (w - g.size().x) * 0.5 } else { left };
        ui.painter().galley(pos2(x, y), g, color);
        y += 23.0;
    }
    y += 30.0;

    let like = track.as_ref().filter(|_| w >= 170.0);
    let row = 136.0 + if like.is_some() { 44.0 } else { 0.0 };
    let mut x = if stacked { left + (w - row) * 0.5 } else { left - 8.0 } + 18.0;
    let mut slot = |size: f32| {
        let r = Rect::from_center_size(pos2(x, y), vec2(size, size));
        x += 46.0;
        r
    };
    if at_id(ui, "tile-prev", slot(36.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-back-fill", 20.0, Some(th.ink), false, "Previous", true)).clicked() {
        cx.core.player.previous();
    }
    let playing = !snap.paused && !snap.idle;
    if at_id(ui, "tile-play", slot(42.0), |ui| widgets::play_button(ui, cx.assets, th, 42.0, playing, false, track.is_some())).clicked() {
        cx.core.player.toggle_pause();
    }
    if at_id(ui, "tile-next", slot(36.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-forward-fill", 20.0, Some(th.ink), false, "Next", true)).clicked() {
        cx.core.player.next();
    }
    if let Some(t) = like {
        let liked = cx.core.library.is_liked(&t.key());
        if at_id(ui, "tile-like", slot(34.0), |ui| widgets::like_button(ui, cx.assets, th, liked, 18.0)).clicked() {
            cx.core.library.set_liked(t, !liked);
        }
    }

    if snap.duration > 0.0 {
        let frac = (snap.position / snap.duration).clamp(0.0, 1.0) as f32;
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), pos2(rect.left() + rect.width() * frac, rect.bottom())), 0.0, th.primary);
    }
}
