use crate::app::Ctx;
use crate::state::UiAction;
use crate::theme::{self, TEXT, TEXT_SM};
use crate::views::sidebar::{at, at_id, lay};
use crate::widgets;
use eframe::egui::{self, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let snap = cx.snap;
    let rect = ui.max_rect();
    let cy = rect.center().y;
    let track = snap.track.clone().filter(|t| !t.source.is_empty());

    ui.painter().rect_filled(rect, 0.0, th.surface1);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, th.border_strong), StrokeKind::Inside);

    let bg = ui.interact(rect, ui.scope_id().with("mini-bg"), Sense::click_and_drag());
    if bg.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if bg.double_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }

    let x0 = rect.left() + 12.0;
    let cover = Rect::from_min_size(pos2(x0, cy - 36.0), vec2(72.0, 72.0));
    let src = track.as_ref().map(|t| t.art.as_str()).unwrap_or("");
    widgets::draw_cover(ui, cx.assets, th, cover, src, "music", th.radius_large);

    let rx = rect.right() - 12.0 - 30.0;
    let top = rect.top() + 12.0;
    if at_id(ui, "mini-quit", Rect::from_min_size(pos2(rx, top), vec2(30.0, 30.0)), |ui| {
        widgets::icon_button(ui, cx.assets, th, "x", 14.0, None, false, "Quit", true)
    })
    .clicked()
    {
        cx.ui.push(UiAction::QuitApp);
    }
    if at_id(ui, "mini-full", Rect::from_min_size(pos2(rx, top + 30.0), vec2(30.0, 30.0)), |ui| {
        widgets::icon_button(ui, cx.assets, th, "maximize", 14.0, None, false, "Full player", true)
    })
    .clicked()
    {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }

    let tx = cover.right() + 12.0;
    let tw = (rx - 12.0 - tx).max(0.0);
    let (title, artist) = match &track {
        Some(t) => (t.display_title(), t.artist.clone()),
        None => ("Nothing playing".to_string(), String::new()),
    };
    let gt = lay(ui, &title, theme::font_semibold(TEXT), th.ink, tw, 0.0);
    let ga = lay(ui, if artist.is_empty() { " " } else { &artist }, theme::font_regular(TEXT_SM), th.ink_muted, tw, 0.0);
    let total = gt.size().y + 2.0 + ga.size().y + 2.0 + 32.0;
    let mut y = cy - total * 0.5;
    let hy = gt.size().y + 2.0;
    ui.painter().galley(pos2(tx, y), gt, th.ink);
    y += hy;
    let hy = ga.size().y + 2.0;
    ui.painter().galley(pos2(tx, y), ga, th.ink_muted);
    y += hy;

    let row = |i: f32| Rect::from_min_size(pos2(tx + i * 34.0, y), vec2(32.0, 32.0));
    if at_id(ui, "mini-prev", row(0.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-back-fill", 16.0, Some(th.ink), false, "", true)).clicked() {
        cx.core.player.previous();
    }
    let pr = row(1.0);
    let presp = ui.interact(pr, ui.scope_id().with("mini-play"), Sense::click());
    if presp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let bgc = if presp.is_pointer_button_down_on() {
        th.primary_active
    } else if presp.hovered() {
        th.primary_hover
    } else {
        th.primary
    };
    ui.painter().rect_filled(pr, CornerRadius::same(if th.radius > 0.0 { 16 } else { 0 }), bgc);
    widgets::focus_ring(ui, th, &presp.clone().with_new_rect(pr.expand(4.0)), CornerRadius::same(20));
    let stopped = snap.paused || snap.idle;
    let ic = Rect::from_center_size(pos2(pr.center().x + if stopped { 1.0 } else { 0.0 }, pr.center().y), vec2(15.0, 15.0));
    widgets::draw_icon(ui, cx.assets, ic, if stopped { "play-fill" } else { "pause-fill" }, th.ink_on_primary);
    if presp.clicked() {
        cx.core.player.toggle_pause();
    }
    if at_id(ui, "mini-next", row(2.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-forward-fill", 16.0, Some(th.ink), false, "", true)).clicked() {
        cx.core.player.next();
    }
    if let Some(t) = &track {
        let liked = cx.core.library.is_liked(&t.key());
        if at(ui, row(3.0), |ui| widgets::like_button(ui, cx.assets, th, liked, 16.0)).clicked() {
            cx.core.library.set_liked(t, !liked);
        }
    }

    let frac = if snap.duration > 0.0 { (snap.position / snap.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let line = Rect::from_min_size(pos2(rect.left() + 1.0, rect.bottom() - 1.0 - 2.0), vec2((rect.width() - 2.0) * frac, 2.0));
    ui.painter().rect_filled(line, 0.0, th.primary);
}
