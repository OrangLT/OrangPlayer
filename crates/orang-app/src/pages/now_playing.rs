use crate::app::Ctx;
use crate::state::UiAction;
use crate::theme::{self, TEXT_LG};
use crate::views::{lyrics, queue};
use crate::widgets::{self, TabItem};
use eframe::egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Color32, CursorIcon, FontId, Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use std::sync::Arc;

pub fn elided(painter: &egui::Painter, text: &str, font: FontId, color: Color32, width: f32, letter_spacing: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat { font_id: font, color, extra_letter_spacing: letter_spacing, ..Default::default() },
    );
    job.break_on_newline = false;
    job.wrap = TextWrapping { max_width: width.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    painter.layout_job(job)
}

pub fn place<R>(ui: &mut Ui, rect: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    widgets::pinned(ui, UiBuilder::new().max_rect(rect), f)
}

#[derive(Clone, Copy)]
pub enum Sim {
    Now,
    Karaoke,
}

#[allow(clippy::too_many_arguments)]
pub fn visualizer(ui: &mut Ui, cx: &mut Ctx, rect: Rect, holder: &str, sim: Sim, count: usize, bar_opacity: f32, mirrored: bool) {
    let on = cx.core.settings.lock().unwrap().visualizer;
    let visible = ui.is_rect_visible(rect);
    let live = visible && on && !cx.snap.paused && !cx.snap.idle;
    cx.core.visualizer.hold(holder, live);
    let levels = if live { cx.core.visualizer.levels(count, false) } else { Vec::new() };
    let th = cx.theme;
    widgets::visualizer_bars(ui.painter(), th, rect, &levels, count, th.primary_hover, theme::alpha(th.primary, 0.35), mirrored, bar_opacity);
    if th.snowing() && !mirrored && visible && on {
        let dt = ui.input(|i| i.stable_dt);
        let s = match sim {
            Sim::Now => &mut cx.ui.snow_vis_now,
            Sim::Karaoke => &mut cx.ui.snow_vis_karaoke,
        };
        s.set_size(rect.width(), rect.height());
        s.amount = 0.0;
        s.loose_count = (rect.width() / 12.0).round() as usize;
        s.calm = th.reduce_motion;
        s.set_levels(&levels);
        s.update_frame(dt);
        s.build_mesh(&mut cx.ui.snow_mesh);
        widgets::draw_snow_mesh(ui.painter(), rect.min, &cx.ui.snow_mesh);
        ui.ctx().request_repaint();
    }
    if live {
        ui.ctx().request_repaint();
    }
}

pub fn show(ui: &mut Ui, cx: &mut Ctx) {
    let rect = ui.max_rect();
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let th = cx.theme;
    let snap = cx.snap;
    let track = snap.track.clone().unwrap_or_default();
    let video = snap.has_video && !snap.audio_only;
    let has_source = !track.source.is_empty();

    if video {
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        if !cx.ui.karaoke {
            cx.video.paint(ui, cx.frame, rect, 0.0);
        }
        let r = ui.interact(rect, ui.scope_id().with("video"), Sense::click());
        if cx.ui.controls_hidden && r.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        if r.double_clicked() {
            // undo the pause from the first click
            cx.core.player.toggle_pause();
            cx.ui.push(UiAction::ToggleFullScreen);
        } else if r.clicked() {
            cx.core.player.toggle_pause();
        }
    } else {
        ui.painter().rect_filled(rect, 0.0, th.surface1);
        widgets::draw_blurred_backdrop(ui, cx.assets, rect, &track.art, if th.dark { 0.6 } else { 0.45 }, 0.0, th.surface1);
        widgets::draw_vertical_gradient_stops(
            ui.painter(),
            rect,
            &[
                (0.0, theme::alpha(theme::tint(th.surface1, theme::alpha(th.art, 0.35)), 0.35)),
                (0.7, theme::alpha(th.surface1, 0.75)),
                (1.0, th.surface1),
            ],
            0.0,
        );
        // a bright cover would swallow the lyrics
        widgets::draw_horizontal_gradient(ui.painter(), rect, theme::alpha(th.surface1, 0.0), theme::alpha(th.surface1, 0.6), 0.0);

        let inner = Rect::from_min_max(pos2(rect.left() + 56.0, rect.top() + 64.0), pos2(rect.right() - 56.0, rect.bottom() - 40.0));
        let left_w = inner.width() * 0.48;
        let left_x = inner.left();
        let right_x = left_x + left_w + 56.0;
        let right_w = (inner.right() - right_x).max(0.0);

        let art_size = 140f32.max(520f32.min(left_w).min(rect.height() - 310.0));
        let viz_on = cx.core.settings.lock().unwrap().visualizer;
        let like_w = if has_source { 12.0 + 38.0 } else { 0.0 };
        // a small cover still leaves room for a title
        let info_w = art_size.max(360.0).min(left_w);
        let info_x = left_x + (left_w - info_w) / 2.0;
        let col_w = (info_w - like_w).max(0.0);
        let title = if has_source { track.display_title() } else { "Nothing playing".to_string() };
        let title_g = elided(ui.painter(), &title, theme::font_bold(28.0), th.ink, col_w, -0.3);
        let sub: String = [track.artist.as_str(), track.album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        let sub_g_h = ui.painter().layout_no_wrap(sub.clone(), theme::font_regular(TEXT_LG), th.ink_secondary).size().y;
        let sub_h = if has_source { sub_g_h.max(18.0) } else { sub_g_h };
        let col_h = title_g.size().y + 6.0 + sub_h;
        let info_h = if has_source { col_h.max(38.0) } else { col_h };
        let viz_h = if viz_on { 64.0 } else { 0.0 };
        let items = if viz_on { 5.0 } else { 4.0 };
        let free = (inner.height() - art_size - info_h - viz_h - 22.0 * (items - 1.0)).max(0.0);
        let art_y = inner.top() + free / 2.0 + 22.0;
        let info_y = art_y + art_size + 22.0;
        let viz_y = info_y + info_h + 22.0;

        let art_rect = Rect::from_min_size(pos2(left_x + (left_w - art_size) / 2.0, art_y), vec2(art_size, art_size));
        let frame_r = th.radius_large + 4.0;
        widgets::draw_soft_shadow(ui.painter(), art_rect, frame_r, 18.0, 48.0, Color32::from_black_alpha(if th.dark { 153 } else { 64 }));
        widgets::draw_cover(ui, cx.assets, th, art_rect, &track.art, "disc-3", frame_r);

        let col_y = info_y + (info_h - col_h) / 2.0;
        ui.painter().galley(pos2(info_x, col_y), title_g, th.ink);
        let sub_y = col_y + col_h - sub_h;
        let mut sub_x = info_x;
        if has_source {
            let src = if snap.stream.is_empty() { track.source.as_str() } else { snap.stream.as_str() };
            let br = place(ui, Rect::from_min_size(pos2(info_x, sub_y), vec2(200.0, 18.0)), |ui| widgets::source_badge(ui, th, src)).rect;
            sub_x = br.right() + 8.0;
        }
        let sub_g = elided(ui.painter(), &sub, theme::font_regular(TEXT_LG), th.ink_secondary, info_x + col_w - sub_x, 0.0);
        ui.painter().galley(pos2(sub_x, sub_y + (sub_h - sub_g.size().y) / 2.0), sub_g, th.ink_secondary);
        if has_source {
            let key = track.key();
            let liked = cx.core.library.is_liked(&key);
            let lr = Rect::from_min_size(pos2(info_x + info_w - 38.0, info_y + (info_h - 38.0) / 2.0), vec2(38.0, 38.0));
            if place(ui, lr, |ui| widgets::like_button(ui, cx.assets, th, liked, 22.0)).clicked() {
                cx.core.library.set_liked(&track, !liked);
            }
        }
        if viz_on {
            let vr = Rect::from_min_size(pos2(left_x + (left_w - art_size) / 2.0, viz_y), vec2(art_size, 64.0));
            visualizer(ui, cx, vr, "nowplaying", Sim::Now, 48, 1.0, false);
        }

        let lyrics_tab = cx.ui.now_tab != "queue";
        let qlen = snap.queue.len();
        let mut tabs = vec![TabItem::new("lyrics", "Lyrics"), TabItem::new("queue", "Up next")];
        if qlen > 0 {
            tabs[1] = tabs[1].clone().with_count(qlen);
        }
        let strip_w = if lyrics_tab { right_w - 5.0 - 34.0 } else { right_w };
        let strip_rect = Rect::from_min_size(pos2(right_x, inner.top()), vec2(strip_w.max(0.0), 36.0));
        let current = cx.ui.now_tab.clone();
        if let Some(id) = place(ui, strip_rect, |ui| widgets::tab_strip(ui, cx.assets, th, &tabs, &current)) {
            cx.ui.now_tab = id;
        }
        if lyrics_tab {
            let br = Rect::from_min_size(pos2(right_x + right_w - 34.0, inner.top() + 1.0), vec2(34.0, 34.0));
            if place(ui, br, |ui| widgets::icon_button(ui, cx.assets, th, "maximize", 18.0, None, false, "Fullscreen lyrics", true)).clicked() {
                cx.ui.karaoke = true;
            }
        }
        let content = Rect::from_min_max(pos2(right_x, inner.top() + 36.0 + 8.0), inner.right_bottom());
        place(ui, content, |ui| {
            if lyrics_tab {
                lyrics::show_with(ui, cx, &lyrics::LyricsOpts::new(th, 24.0));
            } else {
                queue::show(ui, cx);
            }
        });
    }

    let hidden = ui.ctx().animate_bool_with_time_and_easing(Id::unique("np_controls"), cx.ui.controls_hidden, th.normal_secs(), theme::ease_out_cubic);
    let tc = Rect::from_min_size(pos2(rect.left(), rect.top() - 64.0 * hidden), vec2(rect.width(), 64.0));
    if video {
        widgets::draw_vertical_gradient_stops(ui.painter(), tc, &[(0.0, Color32::from_black_alpha(115)), (1.0, Color32::TRANSPARENT)], 0.0);
    }
    let ink = if video { Some(Color32::WHITE) } else { Some(th.ink) };
    let back = Rect::from_min_size(tc.min + vec2(14.0, 14.0), vec2(38.0, 38.0));
    if place(ui, back, |ui| widgets::icon_button(ui, cx.assets, th, "chevron-down", 22.0, ink, false, "Back (Esc)", true)).clicked() {
        if video && cx.ui.fullscreen {
            cx.ui.push(UiAction::ToggleFullScreen);
        }
        cx.ui.push(UiAction::Back);
    }
    if video {
        let fs = cx.ui.fullscreen;
        let fr = Rect::from_min_size(pos2(tc.right() - 14.0 - 38.0, tc.top() + 14.0), vec2(38.0, 38.0));
        let tip = if fs { "Exit fullscreen (F)" } else { "Fullscreen (F)" };
        if place(ui, fr, |ui| widgets::icon_button(ui, cx.assets, th, if fs { "minimize" } else { "maximize" }, 22.0, Some(Color32::WHITE), false, tip, true)).clicked() {
            cx.ui.push(UiAction::ToggleFullScreen);
        }
    }
}
