use crate::app::Ctx;
use crate::state::{Page, UiAction};
use crate::theme::{self, TEXT, TEXT_SM, TEXT_XS};
use crate::views::sidebar::{at, at_id, lay};
use crate::widgets;
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, pos2, vec2};
use orang_core::tracks;

/// below this the bar keeps the main buttons, the sidebar its icons
pub const NARROW: f32 = 860.0;

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let snap = cx.snap;
    let bar = ui.max_rect();
    let w = bar.width();
    let cy = bar.center().y;
    let track = snap.track.clone().filter(|t| !t.source.is_empty());
    let has_track = track.is_some();
    let can_play = has_track || !snap.queue.is_empty();
    let now_playing = cx.ui.is_now_playing();
    let video = snap.has_video && !snap.audio_only && !now_playing;
    let compact = w < 1120.0;
    let narrow = w < NARROW;

    ui.painter().rect_filled(bar, 0.0, theme::tint(th.surface1, theme::alpha(th.art, if has_track { 0.10 } else { 0.03 })));

    let bar_vis = cx.core.settings.lock().unwrap().bar_visualizer;
    let live = bar_vis && !snap.paused && !snap.idle;
    cx.core.visualizer.hold("transport-bar", live);
    if bar_vis {
        let vr = Rect::from_min_max(pos2(bar.left(), bar.top() + 8.0), bar.max);
        let count = ((w / 14.0).round() as usize).max(24);
        let levels: Vec<f32> = if live { cx.core.visualizer.levels(count, false) } else { vec![] };
        widgets::visualizer_bars(ui.painter(), th, vr, &levels, count, th.primary_hover, theme::alpha(th.primary, 0.35), false, 0.16);
        if live {
            ui.ctx().request_repaint();
        }
        if th.snowing() {
            let dt = ui.input(|i| i.stable_dt);
            let sim = &mut cx.ui.snow_vis_bar;
            sim.set_size(vr.width(), vr.height());
            sim.amount = 0.0;
            sim.set_depth(0.0);
            sim.loose_count = (vr.width() / 12.0).round() as usize;
            sim.calm = th.reduce_motion;
            sim.set_levels(&levels);
            sim.update_frame(dt);
            sim.build_mesh(&mut cx.ui.snow_mesh);
            widgets::draw_snow_mesh(&ui.painter().with_clip_rect(vr), vr.min, &cx.ui.snow_mesh);
            ui.ctx().request_repaint();
        }
    }

    // left
    let left_x = bar.left() + 16.0;
    let lw = if narrow { (w * 0.34).clamp(150.0, 240.0) } else if compact { 240.0 } else { w * 0.28 };
    let lsp = if compact { 8.0 } else { 14.0 };
    let aw = if video { if compact { 80.0 } else { 114.0 } } else { 64.0 };
    let art = Rect::from_min_size(pos2(left_x, cy - 32.0), vec2(aw, 64.0));
    widgets::draw_soft_shadow(ui.painter(), art, th.radius_large, 4.0, 16.0, Color32::from_black_alpha(if th.dark { 128 } else { 46 }));
    if video {
        ui.painter().rect_filled(art, th.corner_radius_large(), Color32::BLACK);
        cx.video.paint(ui, cx.frame, art, th.radius_large);
    } else {
        let src = track.as_ref().map(|t| t.art.as_str()).unwrap_or("");
        widgets::draw_cover(ui, cx.assets, th, art, src, "music", th.radius_large);
    }
    let r = ui.interact(art, ui.scope_id().with("transport-art"), Sense::click());
    widgets::focus_ring(ui, th, &r, th.corner_radius_large());
    if r.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if r.clicked() {
        cx.ui.push(UiAction::Navigate(Page::NowPlaying));
    }

    let left_end = left_x + lw;
    let like_w = if has_track { lsp + 32.0 } else { 0.0 };
    let tx = art.right() + lsp;
    let tw = (left_end - like_w - tx).max(0.0);
    let (title, artist) = match &track {
        Some(t) => (t.display_title(), t.artist.clone()),
        None => ("Nothing playing".to_string(), "Pick something to play".to_string()),
    };
    let gt = lay(ui, &title, theme::font_semibold(TEXT + 1.0), th.ink, tw, 0.0);
    let ga_probe_h = lay(ui, "Ag", theme::font_regular(TEXT_SM), th.ink_secondary, f32::INFINITY, 0.0).size().y;
    let row_h = if has_track { ga_probe_h.max(18.0) } else { ga_probe_h };
    let block_h = gt.size().y + 3.0 + row_h;
    let ty = cy - block_h * 0.5;
    let title_rect = Rect::from_min_size(pos2(tx, ty), vec2(tw, gt.size().y));
    ui.painter().galley(pos2(tx, ty), gt, th.ink);
    let r = ui.interact(title_rect, ui.scope_id().with("transport-title"), Sense::CLICK);
    if r.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if r.clicked() {
        cx.ui.push(UiAction::Navigate(Page::NowPlaying));
    }
    let ry = ty + title_rect.height() + 3.0;
    let mut ax = tx;
    if has_track {
        let src = if snap.stream.is_empty() { track.as_ref().map(|t| t.source.clone()).unwrap_or_default() } else { snap.stream.clone() };
        let br = at(ui, Rect::from_min_size(pos2(tx, ry + (row_h - 18.0) * 0.5), vec2(200.0, 18.0)), |ui| widgets::source_badge(ui, th, &src));
        ax += br.rect.width() + 6.0;
    }
    let ga = lay(ui, &artist, theme::font_regular(TEXT_SM), th.ink_secondary, (tx + tw - ax).max(0.0), 0.0);
    ui.painter().galley(pos2(ax, ry + (row_h - ga.size().y) * 0.5), ga, th.ink_secondary);
    if let Some(t) = &track {
        let liked = cx.core.library.is_liked(&t.key());
        let lr = Rect::from_min_size(pos2(left_end - 32.0, cy - 16.0), vec2(32.0, 32.0));
        if at_id(ui, "transport-like", lr, |ui| widgets::like_button(ui, cx.assets, th, liked, 16.0)).clicked() {
            cx.core.library.set_liked(t, !liked);
        }
    }

    // right
    let vol_w = if compact { 68.0 } else { 96.0 };
    let show_video = has_track && snap.can_video;
    let n_btn = 4 + show_video as usize + has_track as usize + 1;
    let rw = if narrow { 74.0 } else { 34.0 * n_btn as f32 + vol_w + 2.0 * (n_btn as f32 + 1.0) };
    let right_x = bar.right() - 16.0 - rw;
    let sp = if compact { 8.0 } else { 16.0 };
    let mut x = right_x + 2.0;
    let slot = |x: &mut f32, wd: f32, h: f32| {
        let rc = Rect::from_min_size(pos2(*x, cy - h * 0.5), vec2(wd, h));
        *x += wd + 2.0;
        rc
    };
    if show_video && !narrow {
        let rc = slot(&mut x, 34.0, 34.0);
        let tip = if snap.audio_only { "Show video" } else { "Audio only" };
        if at_id(ui, "tb-video", rc, |ui| widgets::icon_button(ui, cx.assets, th, "video", 18.0, None, !snap.audio_only, tip, true)).clicked() {
            cx.core.player.set_audio_only(!snap.audio_only);
        }
    }
    let lyrics_on = now_playing && cx.ui.now_tab == "lyrics";
    if !narrow {
        let rc = slot(&mut x, 34.0, 34.0);
        if at_id(ui, "tb-lyrics", rc, |ui| widgets::icon_button(ui, cx.assets, th, "mic-vocal", 18.0, None, lyrics_on, "Lyrics (Ctrl+L)", true)).clicked() {
            cx.ui.push(if lyrics_on { UiAction::Back } else { UiAction::ShowLyrics });
        }
    }
    let queue_on = if now_playing { cx.ui.now_tab == "queue" } else { cx.ui.queue_open };
    let rc = slot(&mut x, 34.0, 34.0);
    if at_id(ui, "tb-queue", rc, |ui| widgets::icon_button(ui, cx.assets, th, "list-music", 18.0, None, queue_on, "Queue (Ctrl+U)", true)).clicked() {
        cx.ui.push(if now_playing { UiAction::SetNowTab("queue".into()) } else { UiAction::SetQueueOpen(!cx.ui.queue_open) });
    }
    if let Some(t) = track.as_ref().filter(|_| !narrow) {
        let rc = slot(&mut x, 34.0, 34.0);
        let r = at_id(ui, "tb-more", rc, |ui| widgets::icon_button(ui, cx.assets, th, "ellipsis", 18.0, None, false, "More for this song", true));
        if r.clicked() {
            let pos = r.interact_pointer_pos().unwrap_or(rc.center());
            cx.ui.push(UiAction::OpenTrackMenu { track: t.clone(), context: Default::default(), pos });
        }
    }
    if !narrow {
        let extras_on = snap.speed != 1.0 || cx.core.sleep_minutes() != 0 || cx.core.song_has_speed();
        let rc = slot(&mut x, 34.0, 34.0);
        if at_id(ui, "tb-extras", rc, |ui| widgets::icon_button(ui, cx.assets, th, "gauge", 18.0, None, extras_on, "Speed and sleep timer", true)).clicked() {
            // the menu opens upwards
            cx.ui.push(UiAction::OpenTransportExtras { pos: rc.left_top() });
        }
        let vglyph = if snap.muted || snap.volume == 0.0 { "volume-x" } else if snap.volume < 50.0 { "volume-1" } else { "volume-2" };
        let rc = slot(&mut x, 34.0, 34.0);
        if at_id(ui, "tb-mute", rc, |ui| widgets::icon_button(ui, cx.assets, th, vglyph, 18.0, None, false, if snap.muted { "Unmute" } else { "Mute" }, true)).clicked() {
            cx.core.player.set_muted(!snap.muted);
        }
        let rc = slot(&mut x, vol_w, 20.0);
        let mut vol = if snap.muted { 0.0 } else { snap.volume };
        let out = at_id(ui, "tb-volume", rc, |ui| {
            widgets::seek_slider_with_length(ui, th, &mut vol, 0.0..=100.0, Some(th.ink_secondary), true, false, None, vol_w, "Volume")
        });
        if out.changed {
            cx.core.player.set_muted(false);
            cx.core.player.set_volume(vol);
        }
    }
    let rc = slot(&mut x, 34.0, 34.0);
    if at_id(ui, "tb-mini", rc, |ui| widgets::icon_button(ui, cx.assets, th, "picture-in-picture-2", 18.0, None, false, "Mini player", true)).clicked() {
        cx.ui.push(UiAction::RequestSkin("mini".into()));
    }

    // middle
    let mx = left_end + sp;
    let top = cy - 35.0;
    let csp = if compact { 8.0 } else { 14.0 };
    let few = w < 600.0;
    let cw = if few { 36.0 + 44.0 + 36.0 + 2.0 * csp } else { 33.0 + 36.0 + 44.0 + 36.0 + 33.0 + 4.0 * csp };
    // the middle and the right group share the room by their own widths
    let mw = if narrow { right_x - sp - mx } else { ((bar.right() - 16.0 - mx - sp) * cw / (cw + rw)).max(0.0) };
    let mut x = mx + (mw - cw) * 0.5;
    let ctl = |x: &mut f32, wd: f32| {
        let rc = Rect::from_min_size(pos2(*x, top + (44.0 - wd) * 0.5), vec2(wd, wd));
        *x += wd + csp;
        rc
    };
    if !few {
        let rc = ctl(&mut x, 33.0);
        if at_id(ui, "tb-shuffle", rc, |ui| widgets::icon_button(ui, cx.assets, th, "shuffle", 17.0, None, snap.shuffle, "Shuffle", true)).clicked() {
            cx.core.player.set_shuffle(!snap.shuffle);
        }
    }
    let rc = ctl(&mut x, 36.0);
    if at_id(ui, "tb-prev", rc, |ui| widgets::icon_button(ui, cx.assets, th, "skip-back-fill", 20.0, Some(th.ink), false, "Previous", can_play)).clicked() {
        cx.core.player.previous();
    }
    let rc = ctl(&mut x, 44.0);
    if at_id(ui, "tb-play", rc, |ui| widgets::play_button(ui, cx.assets, th, 44.0, !snap.paused && !snap.idle, snap.buffering, can_play)).clicked() {
        cx.core.player.toggle_pause();
    }
    let rc = ctl(&mut x, 36.0);
    if at_id(ui, "tb-next", rc, |ui| widgets::icon_button(ui, cx.assets, th, "skip-forward-fill", 20.0, Some(th.ink), false, "Next", can_play)).clicked() {
        cx.core.player.next();
    }
    if !few {
        let rc = ctl(&mut x, 33.0);
        let (rglyph, rtip, rnext) = match snap.repeat.as_str() {
            "off" => ("repeat", "Repeat all", "all"),
            "all" => ("repeat", "Repeat one", "one"),
            _ => ("repeat-1", "Repeat off", "off"),
        };
        if at_id(ui, "tb-repeat", rc, |ui| widgets::icon_button(ui, cx.assets, th, rglyph, 17.0, None, snap.repeat != "off", rtip, true)).clicked() {
            cx.core.player.set_repeat(rnext);
        }
    }

    // seek row
    let rw2 = mw.min(640.0);
    let sx = mx + (mw - rw2) * 0.5;
    let sy = top + 44.0 + 6.0;
    let sid = ui.scope_id().with("transport-seek");
    let drag: Option<f64> = ui.data(|d| d.get_temp::<Option<f64>>(sid)).flatten();
    let mut value = drag.unwrap_or(snap.position);
    let srect = Rect::from_min_size(pos2(sx + 44.0 + 10.0, sy), vec2((rw2 - 88.0 - 20.0).max(16.0), 20.0));
    let enabled = snap.duration > 0.0;
    let out = at_id(ui, "tb-seek", srect, |ui| {
        widgets::seek_slider_with_length(ui, th, &mut value, 0.0..=snap.duration.max(1.0), None, enabled, false, None, srect.width(), "Playback position")
    });
    if out.released {
        cx.core.player.seek(value);
        ui.data_mut(|d| d.insert_temp::<Option<f64>>(sid, None));
    } else if out.dragging {
        ui.data_mut(|d| d.insert_temp::<Option<f64>>(sid, Some(value)));
    }
    let tcy = sy + 10.0;
    let gl = lay(ui, &tracks::format_time(value), theme::font_regular(TEXT_XS), th.ink_muted, 44.0, 0.0);
    ui.painter().galley(pos2(sx + 44.0 - gl.size().x, tcy - gl.size().y * 0.5), gl, th.ink_muted);
    let gr = lay(ui, &tracks::format_time(snap.duration), theme::font_regular(TEXT_XS), th.ink_muted, 44.0, 0.0);
    ui.painter().galley(pos2(sx + rw2 - 44.0, tcy - gr.size().y * 0.5), gr, th.ink_muted);
}
