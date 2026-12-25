use crate::app::Ctx;
use crate::pages::now_playing::place;
use crate::theme::{self, Theme, TEXT, TEXT_SM, TEXT_XS};
use crate::widgets;
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Align, Color32, CursorIcon, Id, Rect, Sense, Shape, Ui, pos2, vec2};
use orang_core::lyrics::LyricsSnapshot;
use std::sync::Arc;

pub struct LyricsOpts {
    pub font_size: f32,
    pub centered: bool,
    pub dim: Color32,
    pub bright: Color32,
}

impl LyricsOpts {
    pub fn new(theme: &Theme, font_size: f32) -> Self {
        Self { font_size, centered: false, dim: theme.ink_muted, bright: theme.ink }
    }
}

#[derive(Clone)]
struct ColAnim {
    from: Color32,
    to: Color32,
    start: f64,
}

fn anim_color(ctx: &egui::Context, id: Id, target: Color32, dur: f32) -> Color32 {
    let now = ctx.input(|i| i.time);
    let mut st = ctx.data_mut(|d| d.get_temp::<ColAnim>(id)).unwrap_or(ColAnim { from: target, to: target, start: now - 1e3 });
    let t = |st: &ColAnim| if dur <= 0.0 { 1.0 } else { ((now - st.start) / dur as f64).clamp(0.0, 1.0) as f32 };
    if st.to != target {
        st.from = theme::lerp_color(st.from, st.to, t(&st));
        st.to = target;
        st.start = now;
    }
    let k = t(&st);
    if k < 1.0 {
        ctx.request_repaint();
    }
    let out = theme::lerp_color(st.from, st.to, k);
    ctx.data_mut(|d| d.insert_temp(id, st));
    out
}

#[derive(Clone)]
struct ViewState {
    follow: bool,
    last_current: i32,
    sig: u64,
    moving: bool,
    last_user: f64,
    last_off: f32,
    /// from, to, start
    anim: Option<(f32, f32, f64)>,
    started: bool,
}

fn lines_sig(ly: &LyricsSnapshot) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ly.lines.len().hash(&mut h);
    if let Some(l) = ly.lines.first() {
        l.text.hash(&mut h);
    }
    if let Some(l) = ly.lines.last() {
        l.text.hash(&mut h);
    }
    h.finish()
}

pub fn show_with(ui: &mut Ui, cx: &mut Ctx, o: &LyricsOpts) {
    let rect = ui.max_rect();
    let ly = cx.core.lyrics.snapshot();
    if ly.status == "found" {
        place(ui, rect, |ui| list(ui, cx, o, &ly, rect));
    } else {
        place(ui, rect, |ui| placeholder(ui, cx, &ly, rect));
    }
}

fn list(ui: &mut Ui, cx: &mut Ctx, o: &LyricsOpts, ly: &LyricsSnapshot, rect: Rect) {
    let th = cx.theme;
    let ctx = ui.ctx().clone();
    let now_t = ctx.input(|i| i.time);
    let sid = ui.scope_id().with(("lyrics_state", o.centered));
    let mut st = ctx.data_mut(|d| d.get_temp::<ViewState>(sid)).unwrap_or(ViewState {
        follow: true,
        last_current: -2,
        sig: 0,
        moving: false,
        last_user: -1e3,
        last_off: 0.0,
        anim: None,
        started: false,
    });

    let w = rect.width();
    let pad = if o.centered { 24.0 } else { 16.0 };
    let cur = ly.current;
    let mut galleys: Vec<(f32, f32, Arc<egui::Galley>)> = Vec::with_capacity(ly.lines.len());
    let mut y = 16.0;
    for (i, l) in ly.lines.iter().enumerate() {
        let now = ly.synced && i as i32 == cur;
        let font = if now { theme::font_bold(o.font_size) } else { theme::font_semibold(o.font_size) };
        let text = if l.text.is_empty() { "♪".to_string() } else { l.text.clone() };
        // ascent and descent of Inter, each rounded up
        let line_height = (o.font_size * 0.96875).ceil() + (o.font_size * 0.2412).ceil();
        let mut job = LayoutJob::single_section(text, TextFormat { font_id: font, color: Color32::PLACEHOLDER, line_height: Some(line_height), ..Default::default() });
        job.wrap = TextWrapping { max_width: (w - 2.0 * pad).max(1.0), ..Default::default() };
        if o.centered {
            job.halign = Align::Center;
        }
        let g = ui.painter().layout_job(job);
        let h = g.size().y + 12.0;
        galleys.push((y, h, g));
        y += h + 2.0;
    }
    if !galleys.is_empty() {
        y -= 2.0;
    }
    let content_h = y + 64.0;
    let view_h = rect.height();
    let max_off = (content_h - view_h).max(0.0);

    let shows_current = |off: f32| -> bool {
        match galleys.get(cur.max(0) as usize) {
            Some((ly0, lh, _)) if cur >= 0 => ly0 + lh > off && *ly0 < off + view_h,
            _ => false,
        }
    };

    let pointer_in = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| rect.contains(p)));
    let wheel = pointer_in && ctx.input(|i| i.smooth_scroll_delta.y != 0.0);
    if wheel {
        st.follow = false;
        st.anim = None;
        st.last_user = now_t;
        st.moving = true;
    }
    if st.moving && now_t - st.last_user > 0.25 {
        st.moving = false;
        st.follow = shows_current(st.last_off);
    }
    let sig = lines_sig(ly);
    if sig != st.sig {
        st.sig = sig;
        st.follow = true;
        st.started = false;
    }
    let cur_changed = cur != st.last_current;
    if cur_changed && !st.follow && !st.moving && shows_current(st.last_off) {
        st.follow = true;
    }
    // keeps the sung line a bit above the middle
    if ly.synced && st.follow && cur >= 0 && (cur_changed || !st.started) {
        if let Some((ly0, lh, _)) = galleys.get(cur as usize) {
            let mut target = st.last_off;
            if ly0 + lh - target > view_h * 0.45 {
                target = ly0 + lh - view_h * 0.45;
            }
            if ly0 - target < view_h * 0.3 {
                target = ly0 - view_h * 0.3;
            }
            let target = target.clamp(0.0, max_off);
            if (target - st.last_off).abs() > 0.5 {
                st.anim = Some((st.last_off, target, if st.started { now_t } else { now_t - 10.0 }));
            }
            st.started = true;
        }
    }
    st.last_current = cur;
    let mut forced: Option<f32> = None;
    if let Some((from, to, start)) = st.anim {
        let t = ((now_t - start) / 0.45).clamp(0.0, 1.0) as f32;
        let e = if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 };
        forced = Some(from + (to - from) * e);
        if t >= 1.0 {
            st.anim = None;
        }
        ctx.request_repaint();
    }

    let mut area = egui::ScrollArea::vertical().id_salt(sid.with("scroll")).auto_shrink([false, false]);
    if let Some(f) = forced {
        area = area.vertical_scroll_offset(f);
    }
    let synced = ly.synced;
    let normal = th.normal_secs();
    let mut seek_to: Option<f64> = None;
    let mut base_top = 0.0;
    let out = area.show_viewport(ui, |ui, vp| {
        let (base, _) = ui.allocate_exact_size(vec2(w, content_h), Sense::hover());
        base_top = base.top();
        for (i, (ly0, lh, g)) in galleys.iter().enumerate() {
            if ly0 + lh < vp.top() || *ly0 > vp.bottom() {
                continue;
            }
            let line_rect = Rect::from_min_size(pos2(base.left(), base.top() + ly0), vec2(w, *lh));
            let now = synced && i as i32 == cur;
            let target = if !synced {
                th.ink_secondary
            } else if now {
                o.bright
            } else if (i as i32) < cur {
                o.dim
            } else {
                theme::alpha(o.bright, 0.55)
            };
            let lid = sid.with(("line", i));
            // lines fade as they leave the page
            let seen = ((ly0 + lh - vp.top()).min(vp.bottom() - ly0) / lh).clamp(0.0, 1.0);
            let color = anim_color(ui.ctx(), lid, target, normal).gamma_multiply(seen.powi(3));
            let scale = if o.centered { 1.0 + 0.04 * ui.ctx().animate_bool_with_time(lid.with("scale"), now, normal) } else { 1.0 };
            let x = if o.centered { line_rect.center().x } else { line_rect.left() + pad };
            let mut shape = Shape::galley(pos2(x, line_rect.top() + 6.0), g.clone(), color);
            if scale != 1.0 {
                let c = line_rect.center().to_vec2();
                shape.transform(TSTransform::new(c * (1.0 - scale), scale));
            }
            ui.painter().add(shape);
            if synced {
                let r = ui.interact(line_rect, lid.with("click"), Sense::CLICK);
                if r.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if r.clicked() {
                    seek_to = Some(ly.lines[i].time);
                }
            }
        }
        let src = match ly.source.as_str() {
            "lrclib" => "Lyrics from LRCLIB",
            "spotify" => "Lyrics from Spotify (Musixmatch)",
            "youtube" => "Lyrics from the YouTube captions",
            "ytmusic" => "Lyrics from YouTube Music (Musixmatch)",
            _ => "Lyrics from the file",
        };
        let fr = Rect::from_min_size(pos2(base.left(), base.bottom() - 64.0), vec2(w, 64.0));
        ui.painter().text(fr.center(), egui::Align2::CENTER_CENTER, src, theme::font_regular(TEXT_XS), th.ink_muted);
    });
    if let Some(t) = seek_to {
        cx.core.player.seek(t);
    }
    let off = out.inner_rect.top() - base_top;
    // something else moved it, so the user took over
    if forced.is_none() && (off - st.last_off).abs() > 0.5 {
        st.follow = false;
        st.moving = true;
        st.last_user = now_t;
    }
    st.last_off = off;
    ctx.data_mut(|d| d.insert_temp(sid, st));
}

fn placeholder(ui: &mut Ui, cx: &mut Ctx, ly: &LyricsSnapshot, rect: Rect) {
    let th = cx.theme;
    let w = rect.width() - 48.0;
    let loading = ly.status == "loading";
    let none = ly.status == "none";
    let text = if loading {
        "Looking for lyrics"
    } else if none {
        "No lyrics for this one"
    } else {
        "Lyrics show up here while something plays"
    };
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id: theme::font_regular(TEXT), color: th.ink_muted, ..Default::default() });
    job.wrap = TextWrapping { max_width: w.max(1.0), ..Default::default() };
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    let try_g = ui.painter().layout_no_wrap("Try again".into(), theme::font_regular(TEXT_SM), th.primary);
    let total = 28.0 + 10.0 + g.size().y + if none { 10.0 + try_g.size().y } else { 0.0 };
    let top = rect.center().y - total / 2.0;
    let icon = Rect::from_center_size(pos2(rect.center().x, top + 14.0), vec2(28.0, 28.0));
    if loading {
        widgets::draw_rotating_icon(ui, cx.assets, icon, "loader-circle", th.ink_muted);
    } else {
        widgets::draw_icon(ui, cx.assets, icon, "mic-vocal", th.ink_muted);
    }
    let ty = top + 38.0;
    ui.painter().galley(pos2(rect.center().x, ty), g.clone(), th.ink_muted);
    if none {
        let r = Rect::from_center_size(pos2(rect.center().x, ty + g.size().y + 10.0 + try_g.size().y / 2.0), try_g.size());
        ui.painter().galley(r.min, try_g, th.primary);
        let resp = ui.interact(r, ui.scope_id().with("lyrics_retry"), Sense::click());
        widgets::focus_ring(ui, th, &resp.clone().with_new_rect(r.expand(4.0)), th.corner_radius());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            cx.core.lyrics.reload();
        }
    }
}
