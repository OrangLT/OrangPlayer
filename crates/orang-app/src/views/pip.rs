use crate::app::Ctx;
use crate::state::UiAction;
use crate::theme::{self, TEXT_SM};
use crate::views::sidebar::{at_id, lay};
use crate::widgets;
use eframe::egui::{self, Color32, Rect, Sense, ViewportCommand as VC, pos2, vec2};

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    picture(ui, cx, true);
}

pub fn picture(ui: &mut egui::Ui, cx: &mut Ctx, window: bool) {
    let th = cx.theme;
    let snap = cx.snap;
    let rect = ui.max_rect();
    let track = snap.track.clone().filter(|t| !t.source.is_empty());
    if snap.has_video {
        cx.video.paint(ui, cx.frame, rect, 0.0);
    } else {
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        let side = rect.height().min(rect.width());
        let src = track.as_ref().map(|t| t.art.as_str()).unwrap_or("");
        widgets::draw_cover(ui, cx.assets, th, Rect::from_center_size(rect.center(), vec2(side, side)), src, "music", 0.0);
    }

    let bg = ui.interact(rect, ui.scope_id().with("pip-bg"), Sense::click_and_drag());
    if window && bg.drag_started() {
        ui.ctx().send_viewport_cmd(VC::StartDrag);
    }
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| rect.contains(p));
    let t = ui.ctx().animate_bool_with_time(ui.scope_id().with("pip-over"), over, th.normal_secs());
    if window && bg.double_clicked() {
        cx.ui.push(UiAction::SetPip(false));
    }
    if t <= 0.0 {
        return;
    }
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let shade = Color32::from_black_alpha(190);
        let (top, foot) = (44.0, 60.0);
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), top));
        let feet = Rect::from_min_max(pos2(rect.left(), rect.bottom() - foot), rect.max);
        widgets::draw_vertical_gradient(ui.painter(), head, shade, Color32::TRANSPARENT, 0.0);
        widgets::draw_vertical_gradient(ui.painter(), feet, Color32::TRANSPARENT, shade, 0.0);

        let mut button = |ui: &mut egui::Ui, id: &str, center: egui::Pos2, icon: &str, size: f32, tip: &str| {
            let r = Rect::from_center_size(center, vec2(size + 16.0, size + 16.0));
            at_id(ui, id, r, |ui| widgets::icon_button(ui, cx.assets, th, icon, size, Some(Color32::WHITE), false, tip, true)).clicked()
        };
        let y = head.top() + 22.0;
        if window && button(ui, "pip-close", pos2(rect.right() - 22.0, y), "x", 14.0, "Quit") {
            cx.ui.push(UiAction::QuitApp);
        }
        if window && button(ui, "pip-full", pos2(rect.right() - 52.0, y), "maximize", 14.0, "Full player") {
            cx.ui.push(UiAction::SetPip(false));
        }
        let title = track.as_ref().map(|t| t.display_title()).unwrap_or_default();
        let g = lay(ui, &title, theme::font_semibold(TEXT_SM), Color32::WHITE, (rect.width() - 92.0).max(0.0), 0.0);
        ui.painter().galley(pos2(rect.left() + 12.0, y - g.size().y / 2.0), g, Color32::WHITE);

        let y = feet.bottom() - 32.0;
        let cx0 = rect.center().x;
        if button(ui, "pip-prev", pos2(cx0 - 44.0, y), "skip-back-fill", 16.0, "Previous") {
            cx.core.player.previous();
        }
        let stopped = snap.paused || snap.idle;
        if button(ui, "pip-play", pos2(cx0, y), if stopped { "play-fill" } else { "pause-fill" }, 20.0, if stopped { "Play" } else { "Pause" }) {
            cx.core.player.toggle_pause();
        }
        if button(ui, "pip-next", pos2(cx0 + 44.0, y), "skip-forward-fill", 16.0, "Next") {
            cx.core.player.next();
        }
        if snap.duration > 0.0 {
            let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 4.0), rect.max);
            let frac = (snap.position / snap.duration).clamp(0.0, 1.0) as f32;
            ui.painter().rect_filled(line, 0.0, Color32::from_white_alpha(70));
            ui.painter().rect_filled(Rect::from_min_size(line.min, vec2(line.width() * frac, line.height())), 0.0, th.primary);
        }
    });
}
