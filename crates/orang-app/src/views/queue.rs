use crate::app::Ctx;
use crate::pages::now_playing::{elided, place};
use crate::state::{ActiveMenu, TrackContext, UiAction};
use crate::theme::{self, TEXT_SM, TEXT_XS};
use crate::views::tracklist::song_row;
use crate::widgets;
use eframe::egui::{self, Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use orang_core::tracks::{self, Track};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn show(ui: &mut Ui, cx: &mut Ctx) {
    content(ui, cx, "embedded");
}

pub fn show_panel(ui: &mut Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let full = ui.max_rect();
    let area = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - 96.0));
    let open = ui.ctx().animate_bool_with_time_and_easing(Id::unique("queue_panel_open"), cx.ui.queue_open, th.normal_secs(), theme::ease_out_cubic);
    if open <= 0.0 {
        return;
    }
    let panel = Rect::from_min_size(pos2(area.right() - 380.0 * open, area.top()), vec2(380.0, area.height()));
    let painter = ui.painter_at(area);
    widgets::draw_soft_shadow(&painter, panel, 0.0, 0.0, 32.0, egui::Color32::from_black_alpha(if th.dark { 128 } else { 46 }));
    painter.rect_filled(panel, 0.0, th.surface1);
    // keeps clicks from reaching the page behind
    ui.interact(panel, Id::unique("queue_panel_block"), Sense::click_and_drag());
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        let head = Rect::from_min_size(panel.min, vec2(380.0, 56.0));
        let g = ui.painter().layout_no_wrap("Up next".into(), theme::font_bold(theme::TEXT_LG + 1.0), th.ink);
        ui.painter().galley(pos2(head.left() + 20.0, head.center().y - g.size().y / 2.0), g, th.ink);
        let xr = Rect::from_min_size(pos2(head.right() - 8.0 - 32.0, head.center().y - 16.0), vec2(32.0, 32.0));
        if place(ui, xr, |ui| widgets::icon_button(ui, cx.assets, th, "x", 16.0, None, false, "Close", true)).clicked() {
            cx.ui.queue_open = false;
        }
        let body = Rect::from_min_max(pos2(panel.left(), panel.top() + 56.0), panel.right_bottom());
        place(ui, body, |ui| content(ui, cx, "panel"));
    });
}

#[derive(Clone, Default)]
struct ScrollState {
    last_index: Option<i32>,
    target: Option<f32>,
    off: f32,
}

fn queue_sig(q: &[Track]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    q.len().hash(&mut h);
    for t in q {
        t.key().hash(&mut h);
    }
    h.finish()
}

fn content(ui: &mut Ui, cx: &mut Ctx, salt: &str) {
    let th = cx.theme;
    let rect = ui.max_rect();
    let ctx = ui.ctx().clone();
    let snap = cx.snap;
    let q = &snap.queue;
    let n = q.len();

    // the queue changes in bursts while a list loads, so wait a bit
    let seen_id = Id::unique("queue_seen");
    let seen: Option<(Arc<Vec<Track>>, u64)> = ctx.data(|d| d.get_temp(seen_id));
    let sig = match seen {
        Some((old, sig)) if Arc::ptr_eq(&old, q) => sig,
        _ => {
            let sig = queue_sig(q);
            ctx.data_mut(|d| d.insert_temp(seen_id, (q.clone(), sig)));
            sig
        }
    };
    let sig_id = Id::unique("queue_suggest_sig");
    if ctx.data(|d| d.get_temp::<u64>(sig_id)) != Some(sig) {
        ctx.data_mut(|d| d.insert_temp(sig_id, sig));
        cx.ui.queue_suggest_at = Some(Instant::now() + Duration::from_millis(1500));
    }
    if let Some(at) = cx.ui.queue_suggest_at {
        let now = Instant::now();
        if now >= at {
            cx.ui.queue_suggest_at = None;
            let idx = snap.index as i64;
            let a = (idx - 2).max(0) as usize;
            let b = ((idx + 3).max(0) as usize).min(n);
            cx.core.suggest(&q[a.min(b)..b], q, "queue");
        } else {
            ctx.request_repaint_after(at - now);
        }
    }

    let summary = if n > 0 {
        [tracks::plural(n, "song", "songs"), tracks::pretty_duration(tracks::total_duration(q))].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ")
    } else {
        "Queue is empty".to_string()
    };
    let hg = elided(ui.painter(), &summary, theme::font_regular(TEXT_SM), th.ink_muted, rect.width() - 16.0 - 8.0 - 31.0 - 5.0, 0.0);
    let head_h = hg.size().y.max(31.0);
    let hy = rect.top() + 8.0;
    ui.painter().galley(pos2(rect.left() + 16.0, hy + (head_h - hg.size().y) / 2.0), hg, th.ink_muted);
    let tr = Rect::from_min_size(pos2(rect.right() - 8.0 - 31.0, hy + (head_h - 31.0) / 2.0), vec2(31.0, 31.0));
    if place(ui, tr, |ui| widgets::icon_button(ui, cx.assets, th, "trash-2", 15.0, None, false, "Clear upcoming", n > 1)).clicked() {
        cx.core.player.clear_queue();
    }

    let list = Rect::from_min_max(pos2(rect.left(), hy + head_h), rect.right_bottom());
    let w = list.width();
    let suggested: Vec<Track> = cx.ui.queue_suggested.clone();
    let sug_title = ui.painter().layout_no_wrap("Suggested".into(), theme::font_medium(TEXT_SM), th.ink_muted);
    let rows_h = if n > 0 { n as f32 * 54.0 - 2.0 } else { 0.0 };
    let foot_h = if suggested.is_empty() { 0.0 } else { sug_title.size().y + 20.0 + suggested.len() as f32 * 54.0 };
    let total_h = rows_h + foot_h;

    // keeps the playing row near the top
    let sid = Id::unique(("queue_scroll", salt));
    let mut st = ctx.data_mut(|d| d.get_temp::<ScrollState>(sid)).unwrap_or_default();
    let max_off = (total_h - list.height()).max(0.0);
    if st.last_index != Some(snap.index) {
        st.last_index = Some(snap.index);
        if snap.index >= 0 {
            let top = snap.index as f32 * 54.0;
            let mut target = st.off;
            if top + 52.0 - target > 120.0 {
                target = top + 52.0 - 120.0;
            }
            if top - target < 40.0 {
                target = top - 40.0;
            }
            st.target = Some(target.clamp(0.0, max_off));
        }
    }
    let wheel = ctx.input(|i| i.smooth_scroll_delta.y != 0.0);
    let mut forced = None;
    match st.target {
        Some(t) if !wheel => {
            let v = ctx.animate_value_with_time(sid.with("anim"), t, 0.15);
            forced = Some(v);
            if (v - t).abs() < 0.5 {
                st.target = None;
            }
        }
        _ => {
            st.target = None;
            ctx.animate_value_with_time(sid.with("anim"), st.off, 0.0);
        }
    }
    let mut area = egui::ScrollArea::vertical().id_salt(sid.with("area")).auto_shrink([false, false]);
    if let Some(f) = forced {
        area = area.vertical_scroll_offset(f);
    }

    let mut clicked_play: Option<usize> = None;
    let mut removed: Option<usize> = None;
    let mut to_add: Option<Track> = None;
    let mut base_top = 0.0;
    let out = place(ui, list, |ui| {
        area.show(ui, |ui| {
            let (base, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());
            base_top = base.top();
            let clip = ui.clip_rect();
            for (i, t) in q.iter().enumerate() {
                let rr = Rect::from_min_size(pos2(base.left() + 8.0, base.top() + i as f32 * 54.0), vec2(w - 16.0, 52.0));
                if !rr.intersects(clip) {
                    continue;
                }
                let current = i as i32 == snap.index;
                let played = (i as i32) < snap.index;
                let rid = sid.with(("row", i));
                let resp = ui.interact(rr, rid, Sense::click());
                let menu_open = matches!(&cx.ui.menu, Some(ActiveMenu::Track { context, .. }) if context.queue_index == Some(i));
                let hovered = ui.rect_contains_pointer(rr) || menu_open;
                let mut x_clicked = false;
                ui.scope_builder(UiBuilder::new().max_rect(rr), |ui| {
                    if played {
                        ui.set_opacity(0.75);
                    }
                    let bg = if current {
                        th.primary_soft
                    } else if hovered {
                        th.surface3
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(rr, th.corner_radius(), bg);
                    widgets::focus_ring(ui, th, &resp, th.corner_radius());
                    let cover = Rect::from_min_size(pos2(rr.left() + 8.0, rr.center().y - 18.0), vec2(36.0, 36.0));
                    widgets::draw_cover(ui, cx.assets, th, cover, &t.art, "music", th.radius);
                    let tx = cover.right() + 10.0;
                    let tw = rr.right() - 4.0 - 30.0 - 10.0 - tx;
                    let tcol = if current { th.primary } else { th.ink };
                    let g1 = elided(ui.painter(), &t.display_title(), theme::font_medium(TEXT_SM), tcol, tw, 0.0);
                    let g2 = elided(ui.painter(), t.display_artist(), theme::font_regular(TEXT_XS), th.ink_muted, tw, 0.0);
                    let col_h = g1.size().y + 1.0 + g2.size().y;
                    let ty = rr.center().y - col_h / 2.0;
                    let h1 = g1.size().y;
                    ui.painter().galley(pos2(tx, ty), g1, tcol);
                    ui.painter().galley(pos2(tx, ty + h1 + 1.0), g2, th.ink_muted);
                    // invisible until the row is hovered, but still there
                    let xr = Rect::from_min_size(pos2(rr.right() - 4.0 - 30.0, rr.center().y - 15.0), vec2(30.0, 30.0));
                    ui.multiply_opacity(if hovered { 1.0 } else { 0.0 });
                    if place(ui, xr, |ui| widgets::icon_button(ui, cx.assets, th, "x", 14.0, None, false, "", true)).clicked() {
                        x_clicked = true;
                    }
                });
                if x_clicked {
                    removed = Some(i);
                } else if resp.secondary_clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or(rr.center());
                    cx.ui.push(UiAction::OpenTrackMenu { track: t.clone(), context: TrackContext { queue_index: Some(i), ..Default::default() }, pos });
                } else if resp.clicked() {
                    clicked_play = Some(i);
                }
            }
            if !suggested.is_empty() {
                let fy = base.top() + rows_h;
                ui.painter().galley(pos2(base.left() + 16.0, fy + 16.0), sug_title.clone(), th.ink_muted);
                let mut y = fy + sug_title.size().y + 20.0;
                for t in &suggested {
                    let rr = Rect::from_min_size(pos2(base.left() + 8.0, y + 2.0), vec2(w - 16.0, 52.0));
                    y += 54.0;
                    if !rr.intersects(clip) {
                        continue;
                    }
                    let added = q.iter().any(|x| x.id == t.id && x.key() == t.key());
                    let r = place(ui, rr, |ui| song_row(ui, cx, t, added, "Add to queue", "In the queue"));
                    if r.add {
                        to_add = Some(t.clone());
                    }
                }
            }
        })
    });
    if let Some(i) = clicked_play {
        cx.core.player.play_at(i);
    }
    if let Some(i) = removed {
        cx.core.player.remove_at(i);
    }
    if let Some(t) = to_add {
        cx.core.player.enqueue(t);
    }
    st.off = out.inner_rect.top() - base_top;
    ctx.data_mut(|d| d.insert_temp(sid, st));
}
