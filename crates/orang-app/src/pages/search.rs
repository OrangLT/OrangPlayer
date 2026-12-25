use crate::app::Ctx;
use crate::state::UiAction;
use crate::theme::{self, TEXT, TEXT_LG, TEXT_SM, TEXT_XS};
use crate::views::cards::{text_galley, text_galley_elide_middle, video_row};
use crate::views::tracklist::{track_list, track_row, TrackListEvent, TrackListOpts};
use crate::widgets::{self, TabItem};
use eframe::egui::{self, Align, Key, Layout, Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use orang_core::search::SearchSnapshot;
use orang_core::tracks::{self, Track};
use std::time::{Duration, Instant};

const ORDER: [&str; 5] = ["local", "spotify", "ytmusic", "youtube", "soundcloud"];

/// runs if nothing follows in 250 ms, then the letter is taken back
#[derive(Clone)]
struct Held {
    key: Key,
    text: String,
    cursor: usize,
    at: f64,
}

#[derive(Clone, Default)]
struct Mem {
    last_frame: u64,
    instance: (usize, String),
    field_id: Option<egui::Id>,
    last_key: f64,
    held: Option<Held>,
    queue_sig: (usize, String, String),
}

fn is_link_text(text: &str) -> bool {
    let t = text.trim();
    t.starts_with("http://") || t.starts_with("https://") || t.starts_with("spotify:")
}

fn names(spotify_search: bool, src: &str) -> &'static str {
    match src {
        "local" => "On this computer",
        "spotify" => if spotify_search { "Spotify" } else { "Your Spotify library" },
        "ytmusic" => "YT Music",
        "youtube" => "YouTube",
        _ => "SoundCloud",
    }
}

fn results<'a>(snap: &'a SearchSnapshot, src: &str) -> &'a [Track] {
    snap.results.get(src).map(|v| v.as_slice()).unwrap_or(&[])
}

fn inspect(cx: &mut Ctx, single: bool, link_source: &str) {
    cx.ui.search_preview = None;
    cx.ui.search_inspecting = single && link_source != "local" && link_source != "spotify";
    if cx.ui.search_inspecting {
        cx.core.search.inspect(cx.ui.search_text.trim());
    }
}

fn remember(cx: &Ctx, q: &str) {
    cx.core.settings.lock().unwrap().remember_search(q);
}

fn run_key(cx: &mut Ctx, key: Key) {
    let p = &cx.core.player;
    match key {
        Key::Space => p.toggle_pause(),
        Key::ArrowRight => p.seek(cx.snap.position + 5.0),
        Key::ArrowLeft => p.seek((cx.snap.position - 5.0).max(0.0)),
        Key::ArrowUp => p.set_volume(cx.snap.volume + 5.0),
        Key::ArrowDown => p.set_volume(cx.snap.volume - 5.0),
        Key::M => p.set_muted(!cx.snap.muted),
        Key::L => {
            if let Some(t) = cx.snap.track.as_ref().filter(|t| !t.source.is_empty()) {
                cx.core.library.set_liked(t, !cx.core.library.is_liked(&t.key()));
            }
        }
        Key::F => cx.ui.push(UiAction::ToggleFullScreen),
        _ => {}
    }
}

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx, query: &str) {
    let theme = cx.theme;
    let ctx = ui.ctx().clone();
    let mem_id = ui.scope_id().with("search_mem");
    let mut mem: Mem = ctx.data(|d| d.get_temp(mem_id)).unwrap_or_default();
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let mut snap = cx.core.search.snapshot();

    let sig = (cx.snap.queue.len(), cx.snap.queue.first().map(|t| t.key()).unwrap_or_default(), cx.snap.queue.last().map(|t| t.key()).unwrap_or_default());

    let instance = (cx.ui.history.len(), query.to_owned());
    if mem.last_frame == 0 || frame > mem.last_frame + 1 || mem.instance != instance {
        mem.instance = instance;
        cx.ui.search_tab = "all".into();
        cx.ui.search_preview = None;
        cx.ui.search_inspecting = false;
        cx.ui.search_debounce_at = None;
        mem.held = None;
        mem.queue_sig = sig.clone();
        if !query.is_empty() {
            cx.ui.search_text = query.to_owned();
            cx.core.run_search(query, &[]);
            snap = cx.core.search.snapshot();
        } else {
            cx.ui.search_text = snap.query.clone();
        }
        cx.ui.search_focus_requested = true;
    }
    mem.last_frame = frame;

    // a search counts as done once something from it plays
    if sig != mem.queue_sig {
        remember(cx, &snap.query);
        mem.queue_sig = sig;
    }

    let spotify_search = cx.core.spotify.snapshot().search_enabled;
    let text_now = cx.ui.search_text.clone();
    let is_link = is_link_text(&text_now);
    let link = if text_now.is_empty() { None } else { cx.core.player.track_from_url(&text_now) }.unwrap_or_default();
    let single = is_link && !link.source.is_empty() && !["?list=", "&list=", "/sets/", "/playlist/"].iter().any(|p| text_now.contains(p));
    let preview = cx.ui.search_preview.clone().unwrap_or_default();
    let shown = if !preview.source.is_empty() { preview.clone() } else { link.clone() };
    let wide = link.source == "youtube" || link.source == "ytmusic";

    let page = ui.max_rect();
    let inner = Rect::from_min_max(pos2(page.left() + 32.0, page.top() + 52.0), pos2(page.right() - 32.0, page.bottom()));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    let ui = &mut ui;
    ui.spacing_mut().item_spacing = vec2(8.0, 16.0);
    let cw = inner.width();

    let held_before = mem.field_id.map(|id| ctx.memory(|m| m.has_focus(id))).unwrap_or(false);
    let cursor_before = mem.field_id.and_then(|id| TextEditState::load(&ctx, id)).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap_or(0);
    let request_focus = std::mem::take(&mut cx.ui.search_focus_requested);
    let mut text = text_now.clone();
    let field = ui
        .allocate_ui_with_layout(vec2(cw.min(720.0), 48.0), Layout::top_down(Align::Min), |ui| {
            widgets::search_field(ui, cx.assets, theme, &mut text, "Songs, artists, videos, or paste a YouTube, SoundCloud or Spotify link", Some("search"), 48.0, TEXT_LG, request_focus)
        })
        .inner;
    mem.field_id = Some(field.id);
    if request_focus {
        let mut st = TextEditState::load(&ctx, field.id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
        st.store(&ctx, field.id);
    }
    if held_before {
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e {
                let typing = now - mem.last_key < 1.0;
                mem.last_key = now;
                mem.held = None;
                if typing || modifiers.any() {
                    continue;
                }
                if matches!(key, Key::Space | Key::ArrowRight | Key::ArrowLeft | Key::ArrowUp | Key::ArrowDown | Key::M | Key::L | Key::F) {
                    mem.held = Some(Held { key, text: text_now.clone(), cursor: cursor_before, at: now });
                }
            }
        }
    }
    if let Some(h) = mem.held.clone() {
        if now - h.at >= 0.25 {
            mem.held = None;
            if text.chars().count() <= h.text.chars().count() + 1 {
                if text != h.text {
                    text = h.text.clone();
                    cx.ui.search_debounce_at = Some(Instant::now() + Duration::from_millis(450));
                }
                let mut st = TextEditState::load(&ctx, field.id).unwrap_or_default();
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(h.cursor))));
                st.store(&ctx, field.id);
                run_key(cx, h.key);
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(((0.25 - (now - h.at)) * 1000.0) as u64 + 5));
        }
    }
    if field.changed() {
        cx.ui.search_debounce_at = Some(Instant::now() + Duration::from_millis(450));
    }
    cx.ui.search_text = text.clone();
    let accepted = field.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
    if accepted {
        field.request_focus();
        cx.ui.search_debounce_at = None;
        if is_link_text(&text) {
            inspect(cx, single, &link.source);
        } else {
            cx.core.run_search(&text, &[]);
            remember(cx, &text);
            snap = cx.core.search.snapshot();
        }
    }
    if let Some(at) = cx.ui.search_debounce_at {
        if Instant::now() >= at {
            cx.ui.search_debounce_at = None;
            if is_link_text(&text) {
                inspect(cx, single, &link.source);
            } else {
                cx.core.run_search(&text, &[]);
                snap = cx.core.search.snapshot();
            }
        } else {
            ctx.request_repaint_after(at - Instant::now() + Duration::from_millis(5));
        }
    }

    if is_link {
        link_card(ui, cx, cw, &link, &shown, &preview, single, wide);
    }

    let tab = cx.ui.search_tab.clone();
    if !is_link && !snap.query.is_empty() {
        let mut items = vec![TabItem::new("all", "All")];
        for s in ORDER {
            let pending = snap.pending.iter().any(|p| p == s);
            if !snap.results.contains_key(s) && !pending {
                continue;
            }
            items.push(TabItem::new(s, names(spotify_search, s)).with_count(results(&snap, s).len()).with_busy(pending));
        }
        let picked = ui.allocate_ui_with_layout(vec2(cw, 36.0), Layout::top_down(Align::Min), |ui| widgets::tab_strip(ui, cx.assets, theme, &items, &tab)).inner;
        if let Some(id) = picked {
            cx.ui.search_tab = id;
        }
    }
    let tab = cx.ui.search_tab.clone();

    let show_all = !is_link && tab == "all" && !snap.query.is_empty();
    let show_yt = !is_link && tab == "youtube";
    let show_other = !is_link && tab != "all" && tab != "youtube";
    let recents: Vec<String> = cx.core.settings.lock().unwrap().recent_searches.clone();
    let show_recents = snap.query.is_empty() && !is_link;
    let n = [show_all, show_yt, show_other, show_recents].iter().filter(|b| **b).count();
    if n > 0 {
        let h = ((ui.available_height() - 16.0 * (n as f32 - 1.0)) / n as f32).max(0.0);
        let mut first = true;
        let mut section = |ui: &mut egui::Ui, w: f32, f: &mut dyn FnMut(&mut egui::Ui)| {
            if !first {
                ui.add_space(16.0);
            }
            first = false;
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let mut child = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
            child.set_clip_rect(r.intersect(ui.clip_rect()));
            f(&mut child);
        };
        if show_all {
            section(ui, cw, &mut |ui| all_tab(ui, cx, &snap, spotify_search, page.width()));
        }
        if show_yt {
            section(ui, cw, &mut |ui| yt_tab(ui, cx, &snap));
        }
        if show_other {
            section(ui, cw, &mut |ui| {
                let empty = if snap.pending.iter().any(|p| *p == tab) { "Searching".to_owned() } else { snap.errors.get(&tab).cloned().filter(|e| !e.is_empty()).unwrap_or_else(|| "No results".into()) };
                let list = results(&snap, &tab).to_vec();
                let opts = TrackListOpts { id_salt: "search_tab", empty_text: &empty, ..Default::default() };
                if let Some(TrackListEvent::Activated(i)) = track_list(ui, cx, &list, &opts) {
                    cx.core.play_list(list.clone(), Some(i), "");
                }
            });
        }
        if show_recents {
            section(ui, cw.min(720.0), &mut |ui| recents_list(ui, cx, &recents));
        }
    }

    ctx.data_mut(|d| d.insert_temp(mem_id, mem));
}

fn badge_width(theme: &crate::theme::Theme, painter: &egui::Painter, source: &str) -> f32 {
    let (label, color) = theme::source_badge_info(source, theme);
    text_galley(painter, label, theme::font_bold(10.0), color, 1000.0, 1, 0.4).size().x + 10.0
}

fn btn_width(painter: &egui::Painter, theme: &crate::theme::Theme, text: &str) -> f32 {
    text_galley(painter, text, theme::font_bold(TEXT), theme.ink, 10000.0, 1, 0.0).size().x + 36.0 + 24.0
}

#[allow(clippy::too_many_arguments)]
fn link_card(ui: &mut egui::Ui, cx: &mut Ctx, cw: f32, link: &Track, shown: &Track, preview: &Track, single: bool, wide: bool) {
    let theme = cx.theme;
    let inspecting = cx.ui.search_inspecting;
    let box_w = cw.min(760.0);
    let lead_w = if single { if wide { 240.0 } else { 135.0 } } else { 22.0 };
    let col_w = (box_w - 32.0 - lead_w - 18.0).max(0.0);
    let text = cx.ui.search_text.trim().to_owned();
    let painter = ui.painter().clone();

    let status = if !single {
        "Playlist or profile link"
    } else if inspecting {
        "Fetching details"
    } else if !preview.source.is_empty() {
        if wide { "Video" } else { "Song" }
    } else {
        "Couldn't fetch details, it may still play"
    };
    let status_g = text_galley(&painter, status, theme::font_regular(TEXT_XS), theme.ink_muted, col_w, 1, 0.0);
    let has_badge = !link.source.is_empty();
    let status_h = status_g.size().y.max(if has_badge { 18.0 } else { 0.0 }).max(if inspecting { 12.0 } else { 0.0 });
    let has_title = !preview.title.is_empty();
    let title_g = if has_title {
        text_galley(&painter, &preview.title, theme::font_bold(TEXT_LG + 2.0), theme.ink, col_w, 2, 0.0)
    } else {
        text_galley_elide_middle(&painter, &text, theme::font_bold(TEXT), theme.ink, col_w)
    };
    let artist_g = (!preview.artist.is_empty()).then(|| text_galley(&painter, &preview.artist, theme::font_regular(TEXT_SM), theme.ink_secondary, col_w, 1, 0.0));
    let desc_g = (!preview.description.is_empty()).then(|| text_galley(&painter, &preview.description, theme::font_regular(TEXT_SM), theme.ink_muted, col_w, 3, 0.0));
    let mut col_h = status_h + 6.0 + title_g.size().y;
    for g in [&artist_g, &desc_g].into_iter().flatten() {
        col_h += 6.0 + g.size().y;
    }
    col_h += 12.0 + 40.0;
    let content_h = col_h.max(if single { 135.0 } else { 22.0 });

    let (rect, _) = ui.allocate_exact_size(vec2(box_w, content_h + 32.0), Sense::hover());
    ui.painter().rect_filled(rect, theme.radius_large + 4.0, theme::alpha(theme.ink, 0.05));
    let lead = Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(lead_w, if single { 135.0 } else { 22.0 }));
    if single {
        let art = if !shown.art.is_empty() {
            shown.art.clone()
        } else if wide && !link.id.is_empty() {
            format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", link.id)
        } else {
            String::new()
        };
        widgets::draw_cover(ui, cx.assets, theme, lead, &art, if wide { "video" } else { "music" }, theme.radius_large);
        if shown.duration > 0.0 {
            let g = painter.layout_no_wrap(tracks::format_time(shown.duration), theme::font_semibold(TEXT_XS), egui::Color32::WHITE);
            let w = g.size().x + 10.0;
            let b = Rect::from_min_size(pos2(lead.right() - 6.0 - w, lead.bottom() - 6.0 - 18.0), vec2(w, 18.0));
            ui.painter().rect_filled(b, 4.0, crate::views::cards::black(0.78));
            ui.painter().galley(b.center() - g.size() / 2.0, g, egui::Color32::WHITE);
        }
    } else {
        widgets::draw_icon(ui, cx.assets, Rect::from_min_size(lead.min, vec2(22.0, 22.0)), "link", theme.primary);
    }

    let x = lead.right() + 18.0;
    let mut y = rect.top() + 16.0;
    let mut tx = x;
    if has_badge {
        let bw = badge_width(theme, &painter, &link.source);
        let br = Rect::from_min_size(pos2(x, y + (status_h - 18.0) / 2.0), vec2(bw, 18.0));
        widgets::pinned(ui, UiBuilder::new().max_rect(br), |ui| widgets::source_badge(ui, theme, &link.source));
        tx += bw + 8.0;
    }
    let sh = status_g.size();
    ui.painter().galley(pos2(tx, y + (status_h - sh.y) / 2.0), status_g, theme.ink_muted);
    if inspecting {
        let sr = Rect::from_center_size(pos2(tx + sh.x + 8.0 + 6.0, y + status_h / 2.0), vec2(12.0, 12.0));
        widgets::draw_rotating_icon_period(ui, cx.assets, sr, "loader-circle", theme.ink_muted, 0.9);
    }
    y += status_h + 6.0;
    let th = title_g.size().y;
    ui.painter().galley(pos2(x, y), title_g, theme.ink);
    y += th + 6.0;
    if let Some(g) = artist_g {
        let h = g.size().y;
        ui.painter().galley(pos2(x, y), g, theme.ink_secondary);
        y += h + 6.0;
    }
    if let Some(g) = desc_g {
        let h = g.size().y;
        ui.painter().galley(pos2(x, y), g, theme.ink_muted);
        y += h + 6.0;
    }
    y += 6.0;
    let mut bx = x;
    if single {
        let w = btn_width(&painter, theme, "Play");
        let br = Rect::from_min_size(pos2(bx, y), vec2(w, 40.0));
        if widgets::pinned(ui, UiBuilder::new().max_rect(br), |ui| widgets::brand_button(ui, cx.assets, theme, "Play", Some("play-fill"), false, true)).clicked() {
            cx.ui.push(UiAction::PlayTracks { tracks: vec![shown.clone()], start: 0 });
        }
        bx += w + 8.0;
    }
    let w = btn_width(&painter, theme, "Import as playlist");
    let br = Rect::from_min_size(pos2(bx, y), vec2(w, 40.0));
    if widgets::pinned(ui, UiBuilder::new().max_rect(br), |ui| widgets::brand_button(ui, cx.assets, theme, "Import as playlist", Some("list-plus"), true, true)).clicked() {
        cx.ui.push(UiAction::ImportLink(text));
    }
}

fn all_tab(ui: &mut egui::Ui, cx: &mut Ctx, snap: &SearchSnapshot, spotify_search: bool, page_w: f32) {
    let theme = cx.theme;
    ScrollArea::vertical().id_salt("search_all").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        // one line for all services instead of the same error under each
        let offline = snap.errors.values().filter(|e| e.contains("connection")).count() > 1;
        if offline {
            ui.add_space(16.0);
            ui.label(egui::RichText::new("No connection, only music on this computer can show up").font(theme::font_regular(TEXT)).color(theme.ink_secondary));
        }
        for src in ORDER {
            let items = results(snap, src);
            let err = snap.errors.get(src).filter(|e| !e.is_empty() && !offline && (snap.pending.is_empty() || !e.contains("connection")));
            if items.is_empty() && err.is_none() {
                continue;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(12.0);
                let action = (items.len() > 5).then(|| format!("Show all {}", items.len()));
                if widgets::section_title(ui, theme, names(spotify_search, src), action.as_deref()) {
                    cx.ui.search_tab = src.to_owned();
                }
                if let Some(e) = err {
                    let g = text_galley(ui.painter(), e, theme::font_regular(TEXT_SM), theme.danger, ui.available_width(), 10, 0.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                    ui.painter().galley(r.min, g, theme.danger);
                }
                let opts = TrackListOpts { id_salt: "search_all", ..Default::default() };
                for (i, t) in items.iter().take(5).enumerate() {
                    let activated = ui
                        .push_id((src, i), |ui| {
                            if src == "youtube" {
                                let w = ui.available_width();
                                video_row(ui, cx, t, &Default::default(), w)
                            } else {
                                track_row(ui, cx, t, i + 1, page_w > 900.0, &opts)
                            }
                        })
                        .inner;
                    if activated {
                        cx.core.play_list(items.to_vec(), Some(i), "");
                    }
                }
            });
        }
        if ORDER.iter().all(|s| results(snap, s).is_empty()) {
            ui.add_space(24.0);
            let text = if snap.pending.is_empty() { format!("Nothing found for \"{}\"", snap.query) } else { "Searching".to_owned() };
            let g = text_galley(ui.painter(), &text, theme::font_regular(TEXT), theme.ink_muted, ui.available_width(), 10, 0.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(r.min, g, theme.ink_muted);
        }
        ui.add_space(32.0);
    });
}

fn yt_tab(ui: &mut egui::Ui, cx: &mut Ctx, snap: &SearchSnapshot) {
    let theme = cx.theme;
    let list = results(snap, "youtube");
    if list.is_empty() {
        let text = if snap.pending.iter().any(|p| p == "youtube") {
            "Searching".to_owned()
        } else {
            snap.errors.get("youtube").cloned().filter(|e| !e.is_empty()).unwrap_or_else(|| "No results".into())
        };
        let area = ui.max_rect();
        let g = crate::views::cards::text_galley_centered(ui.painter(), &text, theme::font_regular(TEXT), theme.ink_muted, (area.width() - 32.0).max(0.0));
        let pos = pos2(area.center().x - g.rect.center().x, area.center().y - g.size().y / 2.0);
        ui.painter().galley(pos, g, theme.ink_muted);
        return;
    }
    ScrollArea::vertical().id_salt("search_yt").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let w = ui.available_width() - 12.0;
        for (i, t) in list.iter().enumerate() {
            let activated = ui.push_id(i, |ui| video_row(ui, cx, t, &Default::default(), w)).inner;
            if activated {
                cx.core.play_list(list.to_vec(), Some(i), "");
            }
        }
    });
}

fn recents_list(ui: &mut egui::Ui, cx: &mut Ctx, recents: &[String]) {
    let theme = cx.theme;
    ScrollArea::vertical().id_salt("search_recents").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !recents.is_empty() {
            if widgets::section_title(ui, theme, "Recent searches", Some("Clear")) {
                cx.core.settings.lock().unwrap().forget_search(None);
            }
            ui.add_space(8.0);
        }
        for (i, q) in recents.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
            let hover = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
            if hover {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(rect, theme.corner_radius(), theme.surface3);
            }
            widgets::focus_ring(ui, theme, &resp, theme.corner_radius());
            widgets::draw_icon(ui, cx.assets, Rect::from_center_size(pos2(rect.left() + 12.0 + 8.0, rect.center().y), vec2(16.0, 16.0)), "clock", theme.ink_muted);
            let g = text_galley(ui.painter(), q, theme::font_regular(TEXT), theme.ink, (rect.width() - 84.0).max(0.0), 1, 0.0);
            ui.painter().galley(pos2(rect.left() + 40.0, rect.center().y - g.size().y / 2.0), g, theme.ink);
            let mut removed = false;
            if hover {
                let xr = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(30.0, 30.0));
                let r = ui
                    .push_id(i, |ui| widgets::pinned(ui, UiBuilder::new().max_rect(xr), |ui| widgets::icon_button(ui, cx.assets, theme, "x", 14.0, None, false, "Remove from recent searches", true)))
                    .inner;
                removed = r.clicked();
            }
            if removed {
                cx.core.settings.lock().unwrap().forget_search(Some(q));
            } else if resp.clicked() {
                cx.ui.search_text = q.clone();
                cx.ui.search_debounce_at = None;
                cx.core.run_search(q, &[]);
                cx.core.settings.lock().unwrap().remember_search(q);
            }
        }
    });
}
