use crate::app::Ctx;
use crate::state::{ActiveMenu, TrackContext, UiAction};
use crate::theme::{self, Theme, TEXT, TEXT_SM};
use crate::widgets;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, Layout, Rect, Sense, Ui, UiBuilder};
use orang_core::tracks::{self, Track};
use std::sync::Arc;

#[derive(Default)]
pub struct TrackListOpts<'a> {
    /// two lists on one page need their own ids
    pub id_salt: &'a str,
    pub context: TrackContext,
    pub origin: &'a str,
    pub flagged: &'a [i32],
    /// empty gives the default text, a space gives none
    pub empty_text: &'a str,
    pub reorderable: bool,
    pub left_inset: f32,
    pub right_inset: f32,
    /// room for what sits above the rows in the same scroll area
    pub top_margin: f32,
    /// how much of the top is covered, for scrolling while dragging
    pub top_cover: f32,
}

pub enum TrackListEvent {
    Activated(usize),
    Moved { from: usize, to: usize },
}

const ROW_H: f32 = 56.0;
const ROW_STEP: f32 = ROW_H + 2.0;

#[derive(Clone, Copy, Default)]
struct DragState {
    from: usize,
    drop_at: usize,
    /// songs in the list when it began
    len: usize,
}

pub fn elided(ui: &Ui, text: &str, font: egui::FontId, color: Color32, w: f32, spacing: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.break_on_newline = false;
    job.wrap = egui::text::TextWrapping { max_width: w.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('\u{2026}') };
    job.append(text, 0.0, egui::text::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    ui.painter().layout_job(job)
}

fn at<R>(ui: &mut Ui, rect: Rect, salt: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    widgets::pinned(ui, UiBuilder::new().max_rect(rect).id_salt(salt), f)
}

struct RowOut {
    activated: bool,
    drag_started: bool,
    drag_stopped: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_row(ui: &mut Ui, cx: &mut Ctx, track: &Track, number: usize, show_album: bool, opts: &TrackListOpts, rect: Rect, flagged: bool, dragging: bool) -> RowOut {
    let theme: &Theme = cx.theme;
    let mut out = RowOut { activated: false, drag_started: false, drag_stopped: false };
    let sense = if opts.reorderable { Sense::click_and_drag() } else { Sense::click() };
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("trow", opts.id_salt, number)));
    let resp = c.interact(rect, c.scope_id().with("area"), sense);
    let key = track.key();
    let spot = opts.context.position.or(track.position);
    let menu_open = matches!(&cx.ui.menu, Some(ActiveMenu::Track { track: t, context, .. }) if context.position == spot && context.queue_index.is_none() && t.key() == key);
    let hover = c.rect_contains_pointer(rect) || resp.dragged() || menu_open;
    if dragging {
        c.set_opacity(0.45);
    }

    let current = !key.is_empty() && cx.snap.track.as_ref().map(|t| t.key()) == Some(key.clone()) && (opts.origin.is_empty() || opts.origin == cx.snap.origin);
    let paused = cx.snap.paused;

    let bg = if resp.is_pointer_button_down_on() { theme.surface4 } else if hover { theme.surface3 } else { Color32::TRANSPARENT };
    if bg != Color32::TRANSPARENT {
        c.painter().rect_filled(rect, CornerRadius::same(theme.radius.round() as u8), bg);
    }
    widgets::focus_ring(&c, theme, &resp, theme.corner_radius());

    let liked = cx.core.library.is_liked(&key);
    let has_status = flagged || (track.source != "local" && !track.local_path.is_empty());
    let has_like = !track.source.is_empty();
    let dur = if track.duration > 0.0 { tracks::format_time(track.duration) } else { String::new() };

    let mut fixed = 28.0 + 40.0 + 44.0 + 16.0 + 44.0 + 32.0;
    let mut n = 7; // number, cover, main, badge, status, duration, menu
    if has_like {
        fixed += 32.0;
        n += 1;
    }
    if show_album {
        n += 1;
    }
    let flex = (rect.width() - 16.0 - fixed - 12.0 * (n as f32 - 1.0)).max(0.0);
    let (main_w, album_w) = if show_album { (flex * 0.6, flex * 0.4) } else { (flex, 0.0) };
    let cy = rect.center().y;
    let mut x = rect.left() + 8.0;
    let mut play_clicked = false;

    let num = Rect::from_min_size(pos2(x, rect.top()), vec2(28.0, ROW_H));
    if hover {
        let glyph = if current && !paused { "pause-fill" } else { "play-fill" };
        let r = Rect::from_center_size(num.center(), vec2(30.0, 30.0));
        let b = at(&mut c, r, "play", |ui| widgets::icon_button(ui, cx.assets, theme, glyph, 14.0, Some(theme.ink), false, "", true));
        play_clicked = b.clicked();
    } else if current {
        let r = Rect::from_center_size(num.center(), vec2(13.0, 12.0));
        let live = !paused && cx.core.settings.lock().unwrap().visualizer;
        let levels = live.then(|| cx.core.visualizer.levels(3, true));
        if live {
            // app.rs keeps the visualizer running while a frame sets this
            let pass = c.ctx().cumulative_pass_nr();
            c.data_mut(|d| d.insert_temp(egui::Id::unique("row_bars_pass"), pass));
            c.ctx().request_repaint();
        }
        at(&mut c, r, "bars", |ui| widgets::playing_bars(ui, theme, !paused, levels.as_deref()));
    } else {
        let g = c.painter().layout_no_wrap(number.to_string(), theme::font_regular(TEXT), theme.ink_muted);
        c.painter().galley(pos2(num.center().x - g.size().x * 0.5, cy - g.size().y * 0.5), g, theme.ink_muted);
    }
    x += 28.0 + 12.0;

    widgets::draw_cover(&c, cx.assets, theme, Rect::from_min_size(pos2(x, cy - 20.0), vec2(40.0, 40.0)), &track.art, "music", theme.radius);
    x += 40.0 + 12.0;

    let title = elided(&c, &track.display_title(), theme::font_medium(TEXT), if current { theme.primary } else { theme.ink }, main_w, 0.0);
    let artist = if track.artist.is_empty() { None } else { Some(elided(&c, &track.artist, theme::font_regular(TEXT_SM), theme.ink_secondary, main_w, 0.0)) };
    let total = title.size().y + artist.as_ref().map_or(0.0, |a| 2.0 + a.size().y);
    let mut y = cy - total * 0.5;
    let th = title.size().y;
    c.painter().galley(pos2(x, y), title, theme.ink);
    y += th + 2.0;
    if let Some(a) = artist {
        c.painter().galley(pos2(x, y), a, theme.ink_secondary);
    }
    x += main_w + 12.0;

    if show_album {
        if !track.album.is_empty() {
            let g = elided(&c, &track.album, theme::font_regular(TEXT_SM), theme.ink_secondary, album_w, 0.0);
            c.painter().galley(pos2(x, cy - g.size().y * 0.5), g, theme.ink_secondary);
        }
        x += album_w + 12.0;
    }

    at(&mut c, Rect::from_min_size(pos2(x, cy - 9.0), vec2(44.0, 18.0)), "badge", |ui| widgets::source_badge(ui, theme, &track.source));
    x += 44.0 + 12.0;

    if has_status {
        let (name, color, a) = if flagged { ("circle-alert", theme.warning, 1.0) } else { ("check", theme.success, 0.8) };
        widgets::draw_icon(&c, cx.assets, Rect::from_center_size(pos2(x + 8.0, cy), vec2(14.0, 14.0)), name, theme::alpha(color, a));
    }
    x += 16.0 + 12.0;
    if has_like {
        if hover || liked {
            let r = Rect::from_min_size(pos2(x, cy - 16.0), vec2(32.0, 32.0));
            let b = at(&mut c, r, "like", |ui| widgets::like_button(ui, cx.assets, theme, liked, 16.0));
            if b.clicked() {
                cx.core.library.set_liked(track, !liked);
            }
        }
        x += 32.0 + 12.0;
    }
    if !dur.is_empty() {
        let g = c.painter().layout_no_wrap(dur, theme::font_regular(TEXT_SM), theme.ink_muted);
        c.painter().galley(pos2(x + 44.0 - g.size().x, cy - g.size().y * 0.5), g, theme.ink_muted);
    }
    x += 44.0 + 12.0;
    let mut menu_pos = None;
    if hover {
        let r = Rect::from_min_size(pos2(x, cy - 16.0), vec2(32.0, 32.0));
        let b = at(&mut c, r, "more", |ui| widgets::icon_button(ui, cx.assets, theme, "ellipsis", 16.0, None, false, "", true));
        if b.clicked() {
            menu_pos = Some(b.rect.left_bottom());
        }
    }

    let mut context = opts.context.clone();
    if context.position.is_none() {
        context.position = track.position;
    }
    if resp.secondary_clicked() {
        menu_pos = Some(resp.interact_pointer_pos().unwrap_or(rect.center()));
    }
    if let Some(pos) = menu_pos {
        cx.ui.push(UiAction::OpenTrackMenu { track: track.clone(), context, pos });
    }
    // the second click of a double click would pause it again
    if (resp.clicked() && !resp.double_clicked()) || play_clicked {
        if current {
            cx.core.player.toggle_pause();
        } else {
            out.activated = true;
        }
    }
    out.drag_started = resp.drag_started_by(egui::PointerButton::Primary);
    out.drag_stopped = resp.drag_stopped();
    out
}

pub fn track_rows(ui: &mut Ui, cx: &mut Ctx, tracks: &[Track], opts: &TrackListOpts) -> Option<TrackListEvent> {
    let list_w = ui.available_width();
    let li = opts.left_inset;
    let ri = opts.right_inset;
    let row_w = (list_w - li - ri - 12.0).max(0.0);
    let show_album = list_w - li - ri > 720.0;
    let n = tracks.len();
    let total = if n == 0 { 0.0 } else { n as f32 * ROW_H + (n as f32 - 1.0) * 2.0 };
    let (area, _) = ui.allocate_exact_size(vec2(list_w, total), Sense::hover());
    let clip = ui.clip_rect();
    let drag_id = ui.scope_id().with(("tl_drag", opts.id_salt));
    let mut drag: Option<DragState> = ui.data(|d| d.get_temp(drag_id));
    // another song may be in this row now, or none that could end the drag
    if drag.is_some_and(|d| d.len != n) {
        drag = None;
    }
    let mut event = None;

    let first = (((clip.top() - area.top()) / ROW_STEP).floor().max(0.0)) as usize;
    let last = (((clip.bottom() - area.top()) / ROW_STEP).ceil().max(0.0) as usize).min(n);
    let mut indices: Vec<usize> = (first..last).collect();
    if let Some(d) = drag {
        if d.from < n && !indices.contains(&d.from) {
            indices.push(d.from);
        }
    }
    for i in indices {
        let t = &tracks[i];
        let rect = Rect::from_min_size(pos2(area.left() + li, area.top() + i as f32 * ROW_STEP), vec2(row_w, ROW_H));
        let flagged = opts.flagged.contains(&t.position.unwrap_or(-2));
        let dragging = drag.is_some_and(|d| d.from == i);
        let r = draw_row(ui, cx, t, i + 1, show_album, opts, rect, flagged, dragging);
        if r.activated {
            event = Some(TrackListEvent::Activated(i));
        }
        if r.drag_started {
            drag = Some(DragState { from: i, drop_at: i, len: n });
        }
        if r.drag_stopped {
            if let Some(d) = drag.take() {
                let to = if d.drop_at > d.from { d.drop_at - 1 } else { d.drop_at };
                if to != d.from {
                    event = Some(TrackListEvent::Moved { from: d.from, to });
                }
            }
        }
    }

    // let go while another page was open
    if !ui.input(|i| i.pointer.any_down()) {
        drag = None;
    }

    if let Some(d) = drag.as_mut() {
        if let Some(p) = ui.ctx().pointer_latest_pos() {
            let row_top = area.top() + d.from as f32 * ROW_STEP;
            d.drop_at = (d.from as f32 + ((p.y - row_top) / ROW_STEP).round()).clamp(0.0, n as f32) as usize;
            let y = p.y - clip.top();
            let top = opts.top_cover + 48.0;
            let step = if y < top { (y - top) / 3.0 } else if y > clip.height() - 48.0 { (y - clip.height() + 48.0) / 3.0 } else { 0.0 };
            if step != 0.0 {
                let dt = ui.input(|i| i.stable_dt).min(0.05) / 0.016;
                ui.scroll_with_delta(vec2(0.0, -step * dt));
            }
        }
        let ind = Rect::from_min_size(pos2(area.left() + li + 8.0, area.top() + d.drop_at as f32 * ROW_STEP - 2.0), vec2((list_w - li - ri - 28.0).max(0.0), 2.0));
        ui.painter().rect_filled(ind, CornerRadius::same(1), cx.theme.primary);
        ui.ctx().request_repaint();
    }
    match drag {
        Some(d) => ui.data_mut(|m| {
            m.insert_temp(drag_id, d);
        }),
        None => ui.data_mut(|m| {
            m.remove_temp::<DragState>(drag_id);
        }),
    }

    if n == 0 {
        let text = if opts.empty_text.is_empty() { "Nothing here yet" } else { opts.empty_text };
        let w = (list_w - li - ri - 32.0).max(0.0);
        let g = ui.painter().layout(text.to_owned(), theme::font_regular(TEXT), cx.theme.ink_muted, w);
        let c = pos2(clip.center().x, clip.center().y + opts.top_margin / 2.0);
        ui.painter().galley(pos2(c.x - g.size().x * 0.5, c.y - g.size().y * 0.5), g, cx.theme.ink_muted);
    }
    event
}

pub fn track_list(ui: &mut Ui, cx: &mut Ctx, tracks: &[Track], opts: &TrackListOpts) -> Option<TrackListEvent> {
    egui::ScrollArea::vertical()
        .id_salt(("track_list", opts.id_salt))
        .auto_shrink([false, false])
        .show(ui, |ui| track_rows(ui, cx, tracks, opts))
        .inner
}

/// true when activated
pub fn track_row(ui: &mut Ui, cx: &mut Ctx, track: &Track, number: usize, show_album: bool, opts: &TrackListOpts) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let flagged = opts.flagged.contains(&track.position.unwrap_or(-2));
    draw_row(ui, cx, track, number, show_album, opts, rect, flagged, false).activated
}

#[derive(Default)]
pub struct SongRowResponse {
    pub activated: bool,
    pub add: bool,
}

pub fn song_row(ui: &mut Ui, cx: &mut Ctx, track: &Track, added: bool, add_tip: &str, added_tip: &str) -> SongRowResponse {
    let theme: &Theme = cx.theme;
    let mut out = SongRowResponse::default();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("song_row", track.key())));
    let resp = c.interact(rect, c.scope_id().with("area"), Sense::click());
    if c.rect_contains_pointer(rect) {
        c.painter().rect_filled(rect, CornerRadius::same(theme.radius.round() as u8), theme.surface3);
    }
    if resp.secondary_clicked() {
        cx.ui.push(UiAction::OpenTrackMenu { track: track.clone(), context: TrackContext::default(), pos: resp.interact_pointer_pos().unwrap_or(rect.center()) });
    }
    if resp.double_clicked() {
        cx.core.play_list(vec![track.clone()], Some(0), "");
        out.activated = true;
    }
    let cy = rect.center().y;
    widgets::draw_cover(&c, cx.assets, theme, Rect::from_min_size(pos2(rect.left() + 8.0, cy - 20.0), vec2(40.0, 40.0)), &track.art, "music", theme.radius);
    let col_x = rect.left() + 8.0 + 40.0 + 12.0;
    let right = Rect::from_min_max(pos2(col_x, rect.top()), pos2(rect.right() - 8.0, rect.bottom()));
    let mut col_w = 0.0;
    at(&mut c, right, "right", |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let tip = if added { added_tip } else { add_tip };
            let b = widgets::icon_button(ui, cx.assets, theme, if added { "check" } else { "plus" }, 18.0, None, added, tip, true);
            if b.clicked() && !added {
                out.add = true;
            }
            ui.add_space(12.0);
            widgets::source_badge(ui, theme, &track.source);
            ui.add_space(12.0);
            col_w = ui.available_width();
        });
    });
    let title = elided(&c, &track.display_title(), theme::font_regular(TEXT), theme.ink, col_w, 0.0);
    let artist = elided(&c, &track.artist, theme::font_regular(TEXT_SM), theme.ink_secondary, col_w, 0.0);
    let total = title.size().y + 2.0 + artist.size().y;
    let th = title.size().y;
    c.painter().galley(pos2(col_x, cy - total * 0.5), title, theme.ink);
    c.painter().galley(pos2(col_x, cy - total * 0.5 + th + 2.0), artist, theme.ink_secondary);
    out
}
