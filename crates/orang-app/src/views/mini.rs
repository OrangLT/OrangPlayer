use crate::app::Ctx;
use crate::skin::{digits, wheel_volume};
use crate::state::UiAction;
use crate::theme::{self, TEXT, TEXT_SM};
use crate::views::sidebar::{at_id, lay};
use crate::widgets;
use eframe::egui::{self, Align2, CursorIcon, Rect, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2};
use orang_core::tracks::format_time;

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let snap = cx.snap;
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    let track = snap.track.clone().filter(|t| !t.source.is_empty());

    let bg = ui.interact(rect, ui.scope_id().with("mini-bg"), Sense::click_and_drag());
    if bg.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if bg.double_clicked() {
        cx.ui.push(UiAction::RequestSkin("default".into()));
    }
    let over = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.contains(p));
    let volume = wheel_volume(ui, cx, over);

    let side = rect.height().min(rect.width() * 0.48);
    let cover = Rect::from_min_size(pos2(rect.left(), rect.center().y - side * 0.5), vec2(side, side));
    p.rect_filled(rect, 0.0, th.surface1);
    let wash = (if th.dark { 0.30 } else { 0.24 }) * if track.is_some() && cx.ui.art_tint_now.found() { 1.0 } else { 0.3 };
    widgets::draw_horizontal_gradient(&p, rect.with_min_x(cover.right()), theme::alpha(th.art, wash), theme::alpha(th.art, wash * 0.3), 0.0);
    let src = track.as_ref().map(|t| t.art.as_str()).unwrap_or("");
    widgets::draw_cover(ui, cx.assets, th, cover, src, "music", 0.0);

    // progress, dragged first so the time can follow it
    let seekable = track.is_some() && snap.duration > 0.0;
    let sid = ui.scope_id().with("mini-seek");
    let mut drag: Option<f64> = ui.data(|d| d.get_temp::<Option<f64>>(sid)).flatten();
    let foot = Rect::from_min_max(pos2(cover.right(), rect.bottom() - 12.0), rect.max);
    if seekable {
        let r = ui.interact(foot, sid, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        let down = ui.input(|i| i.pointer.primary_down());
        if let Some(at) = r.interact_pointer_pos().filter(|_| down || r.clicked()) {
            drag = Some(((at.x - foot.left()) / foot.width()).clamp(0.0, 1.0) as f64 * snap.duration);
        }
        let position = drag.unwrap_or(snap.position);
        if !down && drag.is_some() {
            cx.core.player.seek(position);
            drag = None;
        }
        ui.data_mut(|d| d.insert_temp(sid, drag));
        r.widget_info(|| WidgetInfo::slider(true, position, "Playback position"));
        let hot = ui.ctx().animate_bool_with_time(sid.with("hot"), r.hovered() || drag.is_some(), th.fast_secs());
        let line = foot.with_min_y(foot.bottom() - 3.0 - 3.0 * hot);
        p.rect_filled(line, 0.0, theme::alpha(th.ink, 0.13));
        let done = (position / snap.duration).clamp(0.0, 1.0) as f32;
        p.rect_filled(line.with_max_x(line.left() + line.width() * done), 0.0, th.primary);
    }

    let (x0, x1) = (cover.right() + 12.0, rect.right() - 12.0);
    let (title, artist) = match &track {
        Some(t) => (t.display_title(), t.artist.clone()),
        None => ("Nothing playing".to_string(), String::new()),
    };
    // a narrow bar shows them only under the pointer
    let windowed = rect.width() >= 300.0 || over;
    let title_w = if windowed { x1 - 50.0 - x0 } else { x1 - x0 };
    let gt = lay(ui, &title, theme::font_semibold(TEXT), th.ink, title_w, 0.0);
    let row_h = 34.0;
    let sub_h = 17.0;
    let mut y = rect.top() + (rect.height() - 10.0 - gt.size().y - sub_h - 4.0 - row_h).max(2.0) * 0.5;

    let ty = y + gt.size().y * 0.5;
    if windowed {
        for (i, (glyph, tip, act)) in [("x", "Quit", UiAction::QuitApp), ("maximize", "Full player", UiAction::RequestSkin("default".into()))].into_iter().enumerate() {
            let r = Rect::from_center_size(pos2(x1 - 6.0 - i as f32 * 28.0, ty), vec2(28.0, 28.0));
            if at_id(ui, tip, r, |ui| widgets::icon_button(ui, cx.assets, th, glyph, 12.0, Some(th.ink_muted), false, tip, true)).clicked() {
                cx.ui.push(act);
            }
        }
    }

    // like, then the total, then the time leave a narrow bar
    let bx = x0 - 8.0;
    let gap = ((rect.right() - 2.0 - bx - 32.0 * 2.0 - row_h) * 0.5).clamp(0.0, 3.0);
    let mut end = bx + 32.0 * 2.0 + row_h + gap * 2.0;
    let like = track.as_ref().filter(|_| end + gap + 32.0 <= x1 + 8.0);
    if like.is_some() {
        end += gap + 32.0;
    }
    let now = format_time(drag.unwrap_or(snap.position));
    let whole = if seekable { format!("{now} / {}", format_time(snap.duration)) } else { now.clone() };
    let fits = |s: &String| {
        let widest = s.replace(|c: char| c.is_ascii_digit(), "0");
        end + 6.0 + lay(ui, &widest, theme::font_regular(TEXT_SM), th.ink_muted, f32::INFINITY, 0.0).size().x <= x1
    };
    let time = [whole.clone(), now].into_iter().filter(|_| track.is_some()).find(fits);

    let sub = match (volume, drag) {
        (Some(v), _) => format!("Volume {v:.0}%"),
        (_, Some(_)) if time.is_none() => whole,
        _ => artist,
    };
    for (id, g, full, h) in [
        ("mini-title", gt.clone(), &title, gt.size().y),
        ("mini-artist", lay(ui, &sub, theme::font_regular(TEXT_SM), th.ink_secondary, x1 - x0, 0.0), &sub, sub_h),
    ] {
        let at = Rect::from_min_size(pos2(x0, y), g.size());
        if g.elided {
            ui.interact(at, ui.scope_id().with(id), Sense::hover()).on_hover_text(full);
        }
        p.galley(at.min, g, th.ink);
        y += h;
    }
    y += 4.0;

    let cy = y + row_h * 0.5;
    let mut x = bx;
    let mut slot = |size: f32| {
        let r = Rect::from_center_size(pos2(x + size * 0.5, cy), vec2(size, size));
        x += size + gap;
        r
    };
    if at_id(ui, "mini-prev", slot(32.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-back-fill", 16.0, Some(th.ink), false, "Previous", true)).clicked() {
        cx.core.player.previous();
    }
    let playing = !snap.paused && !snap.idle;
    let r = at_id(ui, "mini-play", slot(row_h), |ui| widgets::play_button(ui, cx.assets, th, row_h, playing, snap.buffering, true));
    if r.on_hover_text(if playing { "Pause" } else { "Play" }).clicked() {
        cx.core.player.toggle_pause();
    }
    if at_id(ui, "mini-next", slot(32.0), |ui| widgets::icon_button(ui, cx.assets, th, "skip-forward-fill", 16.0, Some(th.ink), false, "Next", true)).clicked() {
        cx.core.player.next();
    }
    if let Some(t) = like {
        let liked = cx.core.library.is_liked(&t.key());
        if at_id(ui, "mini-like", slot(32.0), |ui| widgets::like_button(ui, cx.assets, th, liked, 16.0)).clicked() {
            cx.core.library.set_liked(t, !liked);
        }
    }
    if let Some(text) = time {
        digits(&p, pos2(x1, cy), Align2::RIGHT_CENTER, &text, theme::font_regular(TEXT_SM), th.ink_muted);
    }
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, th.border_strong), StrokeKind::Inside);
}
