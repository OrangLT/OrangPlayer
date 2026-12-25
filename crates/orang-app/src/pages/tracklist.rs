use crate::app::Ctx;
use crate::state::{ConfirmAction, ListKind, PlaylistMenuTarget, TrackContext, UiAction};
use crate::theme::{self, TEXT, TEXT_LG, TEXT_SM, TEXT_XS};
use crate::views::tracklist::{elided, song_row, track_rows, TrackListEvent, TrackListOpts};
use crate::widgets;
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, Layout, Rect, Sense, Ui, UiBuilder};
use orang_core::tracks::{self, Track};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOURCES: [&str; 4] = ["local", "ytmusic", "spotify", "soundcloud"];

#[derive(Clone)]
struct Cache {
    key: String,
    tracks: Arc<Vec<Track>>,
    covers: Arc<Vec<String>>,
    info_name: String,
    offline: usize,
    can_download: bool,
    /// only filled for playlists
    have: Arc<HashSet<String>>,
}

struct View<'a> {
    kind: &'a ListKind,
    list_id: String,
    tracks: &'a [Track],
    covers: &'a [String],
    heading: String,
    editable: bool,
    offline: usize,
    can_download: bool,
    have: &'a HashSet<String>,
    flagged: &'a [i32],
    tint: Color32,
}

impl View<'_> {
    fn is_playlist(&self) -> bool {
        matches!(self.kind, ListKind::Playlist { .. })
    }
}

fn kind_name(kind: &ListKind) -> &str {
    match kind {
        ListKind::Spotify { name, .. } | ListKind::YouTube { name, .. } => name,
        _ => "",
    }
}

pub fn show(ui: &mut Ui, cx: &mut Ctx, kind: &ListKind) {
    let theme = cx.theme;
    let ctx = ui.ctx().clone();
    let list_id = kind.list_id();

    // start over for another list or when it wasnt shown last frame
    let pass = ctx.cumulative_pass_nr();
    let seen_id = ui.scope_id().with("tracklist_seen");
    let last_seen: u64 = ui.data(|d| d.get_temp(seen_id)).unwrap_or(0);
    ui.data_mut(|d| d.insert_temp(seen_id, pass));
    if cx.ui.list_active_key != list_id || last_seen + 1 < pass {
        cx.ui.list_active_key = list_id.clone();
        cx.ui.list_remote_tracks.clear();
        cx.ui.list_remote_loading = kind.is_remote();
        cx.ui.list_remote_name = kind_name(kind).to_owned();
        cx.ui.list_flagged_dupes.clear();
        cx.ui.list_add_more_query.clear();
        cx.ui.list_add_more_debounce = None;
        cx.ui.list_suggested.clear();
        match kind {
            ListKind::Spotify { uri, .. } => cx.core.spotify.load_playlist(uri, false),
            ListKind::YouTube { uri, .. } => cx.core.youtube.load_playlist(uri),
            ListKind::Playlist { id } => {
                let seeds = cx.core.library.playlist_tracks(*id);
                cx.core.suggest(&seeds, &[], format!("list:{list_id}"));
            }
            _ => {}
        }
    }

    let lib = &cx.core.library;
    let remote = &cx.ui.list_remote_tracks;
    let key = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        list_id,
        lib.revision(),
        lib.likes_revision(),
        lib.lists_revision(),
        remote.len(),
        remote.first().map(|t| t.key()).unwrap_or_default(),
        remote.last().map(|t| t.key()).unwrap_or_default(),
        cx.ui.list_remote_name
    );
    let cache_id = ui.scope_id().with("tracklist_cache");
    let cache = match ui.data(|d| d.get_temp::<Cache>(cache_id)) {
        Some(c) if c.key == key => c,
        _ => {
            let tracks = match kind {
                ListKind::Liked => lib.liked_tracks(),
                ListKind::Album { album, artist } => lib.album_tracks(album, artist),
                ListKind::Artist { artist } => lib.artist_tracks(artist),
                ListKind::Spotify { .. } | ListKind::YouTube { .. } => lib.ordered(&list_id, remote),
                ListKind::Downloads => lib.downloaded_tracks(),
                ListKind::Playlist { id } => lib.playlist_tracks(*id),
            };
            let image = lib.list_image(&list_id);
            let mut covers = Vec::new();
            if !image.is_empty() {
                covers.push(image);
            } else {
                for t in &tracks {
                    if !t.art.is_empty() && !covers.contains(&t.art) {
                        covers.push(t.art.clone());
                    }
                    if covers.len() == 4 {
                        break;
                    }
                }
                if matches!(kind, ListKind::Album { .. }) {
                    covers.truncate(1);
                }
            }
            let info_name = match kind {
                ListKind::Playlist { id } => lib.playlist(*id).map(|p| p.name).unwrap_or_default(),
                _ => String::new(),
            };
            let offline = tracks.iter().filter(|t| t.source == "local" || !t.local_path.is_empty()).count();
            cx.ui.list_flagged_dupes.clear();
            let can_download = !matches!(kind, ListKind::Downloads) && tracks.iter().any(|t| cx.core.downloads.can_download(t));
            let have = if matches!(kind, ListKind::Playlist { .. }) { tracks.iter().map(|t| t.key()).collect() } else { HashSet::new() };
            let c = Cache { key, tracks: Arc::new(tracks), covers: Arc::new(covers), info_name, offline, can_download, have: Arc::new(have) };
            ui.data_mut(|d| d.insert_temp(cache_id, c.clone()));
            c
        }
    };

    let heading = match kind {
        ListKind::Liked => "Liked Songs".to_owned(),
        ListKind::Album { album, .. } => album.clone(),
        ListKind::Artist { artist } => artist.clone(),
        ListKind::Spotify { .. } | ListKind::YouTube { .. } => cx.ui.list_remote_name.clone(),
        ListKind::Downloads => "Downloads".to_owned(),
        ListKind::Playlist { .. } => cache.info_name.clone(),
    };

    let tint_src = if matches!(kind, ListKind::Liked) { "" } else { cache.covers.first().map(|s| s.as_str()).unwrap_or("") };
    if let Some(sampled) = cx.assets.images.art_tint(&ctx, tint_src) {
        cx.ui.art_tint_list.set_sampled(tint_src, sampled, theme.primary, cx.time, theme.reduce_motion);
    }
    let (tint, animating) = cx.ui.art_tint_list.update(theme.primary, cx.time, theme.reduce_motion);
    if animating {
        ctx.request_repaint();
    }

    let flagged = cx.ui.list_flagged_dupes.clone();
    let v = View { kind, list_id: list_id.clone(), tracks: &cache.tracks, covers: &cache.covers, heading, editable: kind.is_editable(), offline: cache.offline, can_download: cache.can_download, have: &cache.have, flagged: &flagged, tint };

    let downloads = if matches!(kind, ListKind::Downloads) { cx.core.downloads.items() } else { Vec::new() };
    let queue_h = if downloads.is_empty() { 0.0 } else { (32.0 + downloads.len() as f32 * 44.0 + (downloads.len() as f32 - 1.0) * 4.0).min(220.0) };
    let head_h = cover_side(ui.max_rect().height()) + 80.0 + 72.0 + queue_h;
    let scroll_id = ui.scope_id().with("tracklist_scroll");
    let scrolled: f32 = ui.data(|d| d.get_temp(scroll_id)).unwrap_or(0.0);
    let compact_opacity = ((scrolled - (head_h - 64.0 - 40.0)) / 40.0).clamp(0.0, 1.0);

    let page_rect = ui.max_rect();
    let empty = if cx.ui.list_remote_loading {
        "Loading"
    } else {
        match kind {
            ListKind::Downloads => "Pick Download in a song's menu to play it offline",
            ListKind::Liked => "Press the heart on any song to save it here",
            // a space turns off the default text
            ListKind::Playlist { .. } => " ",
            _ => "No songs here yet",
        }
    };
    let context = TrackContext { playlist_id: if let ListKind::Playlist { id } = kind { Some(*id) } else { None }, ..Default::default() };
    let opts = TrackListOpts {
        id_salt: "list",
        context,
        origin: &list_id,
        flagged: &flagged,
        empty_text: empty,
        reorderable: v.editable,
        left_inset: 24.0,
        right_inset: 16.0,
        top_margin: head_h,
        top_cover: if compact_opacity > 0.0 { 64.0f32 } else { 0.0 }.max(head_h - scrolled),
    };

    let mut moved = None;
    let mut activated = None;
    let mut content_top = page_rect.top();
    egui::ScrollArea::vertical().id_salt(("tracklist_page", &list_id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        content_top = ui.cursor().top();
        header(ui, cx, &v, &downloads, queue_h, page_rect.height());
        match track_rows(ui, cx, v.tracks, &opts) {
            Some(TrackListEvent::Activated(i)) => activated = Some(i),
            Some(TrackListEvent::Moved { from, to }) => moved = Some((from, to)),
            None => {}
        }
        if v.is_playlist() {
            add_more(ui, cx, &v, 24.0, 16.0);
        }
    });
    ui.data_mut(|d| d.insert_temp(scroll_id, page_rect.top() - content_top));

    if let Some(i) = activated {
        cx.core.play_list(v.tracks.to_vec(), Some(i), &list_id);
    }
    if let Some((from, to)) = moved {
        if let ListKind::Playlist { id } = kind {
            if let (Some(a), Some(b)) = (v.tracks[from].position, v.tracks[to].position) {
                cx.core.library.move_playlist_item(*id, a, b);
            }
        } else {
            // only the order here changes, not the one on the service
            let mut keys: Vec<String> = v.tracks.iter().map(|t| t.key()).collect();
            let k = keys.remove(from);
            keys.insert(to, k);
            cx.core.library.set_order(&list_id, &keys);
        }
    }

    if compact_opacity > 0.0 {
        let rect = Rect::from_min_size(page_rect.min, vec2(page_rect.width(), 64.0));
        let mut c = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("tracklist_compact"));
        c.interact(rect, c.scope_id().with("swallow"), Sense::click_and_drag());
        c.set_opacity(compact_opacity);
        let bg = theme::tint(theme.surface2, theme::alpha(v.tint, if theme.dark { 0.35 } else { 0.22 }));
        c.painter().rect_filled(rect, CornerRadius::ZERO, bg);
        let here = cx.snap.origin == list_id && cx.snap.index >= 0;
        let play_rect = Rect::from_center_size(pos2(rect.left() + 48.0 + 20.0, rect.center().y), vec2(40.0, 40.0));
        c.scope_builder(UiBuilder::new().max_rect(play_rect).id_salt("cplay"), |ui| {
            if widgets::play_button(ui, cx.assets, theme, 40.0, here && !cx.snap.paused, false, !v.tracks.is_empty()).clicked() {
                play_or_pause(cx, &v, here);
            }
        });
        let tx = play_rect.right() + 14.0;
        let g = elided(&c, &v.heading, theme::font_bold(TEXT_LG + 4.0), theme.ink, rect.right() - 32.0 - tx, 0.0);
        c.painter().galley(pos2(tx, rect.center().y - g.size().y * 0.5), g, theme.ink);
    }
}

fn play_or_pause(cx: &mut Ctx, v: &View, here: bool) {
    if here {
        cx.core.player.toggle_pause();
    } else {
        cx.core.play_list(v.tracks.to_vec(), None, &v.list_id);
    }
}

/// a short window keeps room for the songs
fn cover_side(page_h: f32) -> f32 {
    (page_h - 380.0).clamp(110.0, 220.0)
}

fn header(ui: &mut Ui, cx: &mut Ctx, v: &View, downloads: &[orang_core::downloads::DownloadItem], queue_h: f32, page_h: f32) {
    let theme = cx.theme;
    let w = ui.available_width();
    let side = cover_side(page_h);
    let (hr, _) = ui.allocate_exact_size(vec2(w, side + 80.0), Sense::hover());
    let top = theme::tint(theme.surface2, theme::alpha(v.tint, if theme.dark { 0.45 } else { 0.3 }));
    widgets::draw_vertical_gradient(ui.painter(), hr, top, theme.surface2, 0.0);

    let inner = Rect::from_min_max(pos2(hr.left() + 32.0, hr.top() + 52.0), pos2(hr.right() - 32.0, hr.bottom() - 24.0));
    let cover = Rect::from_min_size(pos2(inner.left(), inner.bottom() - side), vec2(side, side));
    let rl = theme.radius_large;
    widgets::draw_soft_shadow(ui.painter(), cover, rl, 14.0, 36.0, Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 140 } else { 56 }));
    if matches!(v.kind, ListKind::Liked) {
        widgets::draw_horizontal_gradient(ui.painter(), cover, Color32::from_rgb(0xff, 0x7f, 0x00), Color32::from_rgb(0xff, 0x55, 0x00), rl);
        widgets::draw_icon(ui, cx.assets, Rect::from_center_size(cover.center(), vec2(72.0, 72.0)), "heart-fill", Color32::WHITE);
    } else {
        let fallback = match v.kind {
            ListKind::Artist { .. } => "user",
            ListKind::Album { .. } => "disc-3",
            ListKind::Downloads => "download",
            _ => "list-music",
        };
        widgets::draw_mosaic(ui, cx.assets, theme, cover, v.covers, fallback, rl);
    }
    if v.editable {
        let r = ui.interact(cover, ui.scope_id().with("cover_area"), Sense::click());
        widgets::focus_ring(ui, theme, &r.clone().with_new_rect(cover.expand(4.0)), CornerRadius::same(rl.round() as u8 + 4));
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(cover, CornerRadius::same(rl.round() as u8), Color32::from_black_alpha(128));
            let g = ui.painter().layout_no_wrap("Choose image".into(), theme::font_semibold(TEXT), Color32::WHITE);
            let total = 36.0 + 6.0 + g.size().y;
            let y = cover.center().y - total * 0.5;
            widgets::draw_icon(ui, cx.assets, Rect::from_center_size(pos2(cover.center().x, y + 18.0), vec2(36.0, 36.0)), "image", Color32::WHITE);
            ui.painter().galley(pos2(cover.center().x - g.size().x * 0.5, y + 42.0), g, Color32::WHITE);
        }
        if r.clicked() {
            cx.ui.push(UiAction::PickListImage(v.list_id.clone()));
        }
    }

    let tx = cover.right() + 24.0;
    let tw = (inner.right() - tx).max(0.0);
    let label = match v.kind {
        ListKind::Playlist { .. } | ListKind::Liked => "Playlist",
        ListKind::Album { .. } => "Album",
        ListKind::Artist { .. } => "Artist",
        ListKind::Spotify { .. } => "Spotify playlist",
        ListKind::YouTube { uri, .. } => if uri.starts_with("MPREb") { "Album" } else { "YT Music playlist" },
        ListKind::Downloads => "On this computer",
    };
    let g_label = elided(ui, label, theme::font_semibold(TEXT), theme.ink_secondary, tw, 0.0);
    let mut size = (side * 0.26).round();
    loop {
        let g = elided(ui, &v.heading, theme::font_black(size), theme.ink, f32::INFINITY, -1.0);
        if g.size().x <= tw || size <= 28.0 {
            break;
        }
        size -= 1.0;
    }
    let g_head = elided(ui, &v.heading, theme::font_black(size), theme.ink, tw, -1.0);
    let mut parts = Vec::new();
    if let ListKind::Album { artist, .. } = v.kind {
        parts.push(artist.clone());
    }
    parts.push(tracks::plural(v.tracks.len(), "song", "songs"));
    if !v.tracks.is_empty() {
        parts.push(tracks::pretty_duration(tracks::total_duration(v.tracks)));
    }
    if v.offline > 0 {
        parts.push(format!("{} offline", v.offline));
    }
    let details = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    let g_sub = elided(ui, &details, theme::font_regular(TEXT_SM), theme.ink_secondary, f32::INFINITY, 0.0);
    let total = g_label.size().y + 8.0 + g_head.size().y + 8.0 + g_sub.size().y;
    let mut y = inner.bottom() - total;
    let (h1, h2) = (g_label.size().y, g_head.size().y);
    ui.painter().galley(pos2(tx, y), g_label, theme.ink);
    y += h1 + 8.0;
    ui.painter().galley(pos2(tx, y), g_head, theme.ink);
    y += h2 + 8.0;
    ui.painter().galley(pos2(tx, y), g_sub, theme.ink_secondary);

    let (br, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
    let row = Rect::from_min_size(pos2(br.left() + 32.0, br.top() + 4.0), vec2((w - 64.0).max(0.0), 56.0));
    let has = !v.tracks.is_empty();
    ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)).id_salt("head_buttons"), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let here = cx.snap.origin == v.list_id && cx.snap.index >= 0;
        if widgets::play_button(ui, cx.assets, theme, 56.0, here && !cx.snap.paused, false, has).clicked() {
            play_or_pause(cx, v, here);
        }
        let shuffled = cx.core.settings.lock().unwrap().is_shuffled(&v.list_id);
        if widgets::icon_button(ui, cx.assets, theme, "shuffle", 18.0, None, shuffled, "Shuffle", has).clicked() {
            let on = !shuffled;
            cx.core.settings.lock().unwrap().set_shuffled(&v.list_id, on);
            if cx.snap.origin == v.list_id {
                cx.core.player.set_shuffle(on);
            }
        }
        if widgets::icon_button(ui, cx.assets, theme, "list-plus", 18.0, None, false, "Add all to queue", has).clicked() {
            cx.core.player.enqueue_all(v.tracks.to_vec());
            cx.ui.push(UiAction::Toast { text: format!("Added {} to the queue", v.tracks.len()), kind: "info".into() });
        }
        if widgets::icon_button(ui, cx.assets, theme, "plus", 18.0, None, false, "Add all to a playlist", has).clicked() {
            cx.ui.push(UiAction::OpenPlaylistPicker(v.tracks.to_vec()));
        }
        if v.can_download {
            let tip = if matches!(v.kind, ListKind::Spotify { .. }) { "Download all (YouTube matches)" } else { "Download all" };
            if widgets::icon_button(ui, cx.assets, theme, "download", 18.0, None, false, tip, true).clicked() {
                let todo: Vec<Track> = v.tracks.iter().filter(|t| cx.core.downloads.can_download(t) && t.local_path.is_empty()).cloned().collect();
                let text = if todo.is_empty() { "Everything here is already downloaded".to_owned() } else { format!("Downloading {}", tracks::plural(todo.len(), "song", "songs")) };
                cx.core.downloads.add_all(todo);
                cx.ui.push(UiAction::Toast { text, kind: "info".into() });
            }
        }
        if let (Some(service), ListKind::Spotify { uri, .. } | ListKind::YouTube { uri, .. }) = (v.kind.remote_service(), v.kind) {
            let from = if service == "youtube" { "YT Music" } else { "Spotify" };
            if widgets::icon_button(ui, cx.assets, theme, "refresh-cw", 18.0, None, false, &format!("Reload from {from}"), true).clicked() {
                if cx.core.library.has_order(&v.list_id) {
                    cx.ui.push(UiAction::OpenConfirm {
                        title: format!("Reload from {from}?"),
                        text: format!("You changed the song order here. Reloading brings back the order from {from}, and your own order is lost."),
                        action: "Reload".into(),
                        on_confirm: ConfirmAction::ReloadRemotePlaylist { service: service.into(), uri: uri.clone(), list_id: v.list_id.clone() },
                    });
                } else {
                    // youtube has no cache to skip
                    cx.core.library.set_order(&v.list_id, &[]);
                    cx.ui.list_remote_loading = true;
                    if service == "spotify" {
                        cx.core.spotify.load_playlist(uri, true);
                    } else {
                        cx.core.youtube.load_playlist(uri);
                    }
                }
            }
        }
        if v.editable {
            let b = widgets::icon_button(ui, cx.assets, theme, "ellipsis", 18.0, None, false, "More", true);
            if b.clicked() {
                let target = match v.kind {
                    ListKind::Spotify { uri, .. } => PlaylistMenuTarget::Remote { service: "spotify".into(), uri: uri.clone(), name: v.heading.clone() },
                    ListKind::YouTube { uri, .. } => PlaylistMenuTarget::Remote { service: "youtube".into(), uri: uri.clone(), name: v.heading.clone() },
                    ListKind::Playlist { id } => {
                        let pinned = cx.core.library.playlist(*id).map(|p| p.pinned).unwrap_or(false);
                        PlaylistMenuTarget::Local { id: *id, name: v.heading.clone(), pinned, can_find_dupes: true }
                    }
                    _ => unreachable!(),
                };
                cx.ui.push(UiAction::OpenPlaylistMenu { target, pos: b.rect.left_bottom() });
            }
        }
        if !v.flagged.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = format!("Remove {}", tracks::plural(v.flagged.len(), "duplicate", "duplicates"));
                if widgets::brand_button(ui, cx.assets, theme, &text, None, true, true).clicked() {
                    if let ListKind::Playlist { id } = v.kind {
                        let mut positions = v.flagged.to_vec();
                        positions.sort_by(|a, b| b.cmp(a));
                        for p in positions {
                            cx.core.library.remove_from_playlist(*id, p);
                        }
                    }
                    cx.ui.list_flagged_dupes.clear();
                }
            });
        }
    });
    // the buttons moved the cursor back up into this row
    ui.advance_cursor_after_rect(br);

    if queue_h > 0.0 {
        let (qr, _) = ui.allocate_exact_size(vec2(w, queue_h), Sense::hover());
        let qr = Rect::from_min_max(pos2(qr.left() + 32.0, qr.top()), pos2(qr.right() - 32.0, qr.bottom()));
        downloads_queue(ui, cx, qr, downloads);
    }
}

fn downloads_queue(ui: &mut Ui, cx: &mut Ctx, rect: Rect, items: &[orang_core::downloads::DownloadItem]) {
    let theme = cx.theme;
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("downloads_queue"));
    c.set_clip_rect(rect.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("downloads_queue_scroll").max_height(rect.height()).auto_shrink([false, false]).show(&mut c, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (hr, _) = ui.allocate_exact_size(vec2(rect.width(), 32.0), Sense::hover());
        let g = ui.painter().layout_no_wrap("Download activity".into(), theme::font_semibold(TEXT_SM), theme.ink_secondary);
        ui.painter().galley(pos2(hr.left(), hr.center().y - g.size().y * 0.5), g, theme.ink_secondary);
        if items.iter().any(|i| i.state == "done" || i.state == "failed") {
            let g = ui.painter().layout_no_wrap("Clear finished".into(), theme::font_regular(TEXT_SM), theme.primary);
            let cr = Rect::from_min_size(pos2(hr.right() - g.size().x, hr.center().y - g.size().y * 0.5), g.size());
            let r = ui.interact(cr, ui.scope_id().with("clear_finished"), Sense::click());
            widgets::focus_ring(ui, theme, &r.clone().with_new_rect(cr.expand(4.0)), theme.corner_radius());
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter().galley(cr.min, g, theme.primary);
            if r.clicked() {
                cx.core.downloads.clear_finished();
            }
        }
        for (i, it) in items.iter().enumerate() {
            let (rr, _) = ui.allocate_exact_size(vec2(rect.width(), 44.0), Sense::hover());
            ui.push_id(i, |ui| {
                let cy = rr.center().y;
                widgets::draw_cover(ui, cx.assets, theme, Rect::from_min_size(pos2(rr.left(), cy - 16.0), vec2(32.0, 32.0)), &it.track.art, "music", theme.radius_large);
                let x = rr.left() + 32.0 + 12.0;
                let right = rr.right() - 30.0 - 12.0 - 72.0 - 12.0;
                let col_w = (right - x).max(0.0);
                let failed = it.state == "failed";
                let title = format!("{}{}", it.track.title, if it.track.artist.is_empty() { String::new() } else { format!(" by {}", it.track.artist) });
                let g = elided(ui, &title, theme::font_regular(TEXT_SM), theme.ink, col_w, 0.0);
                let second_h = if failed { 14.0 } else { 4.0 };
                let total = g.size().y + 4.0 + second_h;
                let y = cy - total * 0.5;
                let gh = g.size().y;
                ui.painter().galley(pos2(x, y), g, theme.ink);
                let by = y + gh + 4.0;
                if failed {
                    let msg = if it.error.is_empty() { "Failed" } else { &it.error };
                    let g = elided(ui, msg, theme::font_regular(TEXT_XS), theme.danger, col_w, 0.0);
                    ui.painter().galley(pos2(x, by), g, theme.danger);
                } else {
                    let bar = Rect::from_min_size(pos2(x, by), vec2(col_w, 4.0));
                    ui.painter().rect_filled(bar, CornerRadius::same(2), theme.surface4);
                    let frac = if it.state == "done" { 1.0 } else { it.progress as f32 };
                    let frac = ui.ctx().animate_value_with_time(ui.scope_id().with("prog"), frac, theme.normal_secs());
                    let fill = Rect::from_min_size(bar.min, vec2(col_w * frac, 4.0));
                    ui.painter().rect_filled(fill, CornerRadius::same(2), if it.state == "done" { theme.success } else { theme.primary });
                }
                let status = match it.state.as_str() {
                    "queued" => "Waiting".to_owned(),
                    "downloading" => format!("{}%", (it.progress * 100.0).round() as i64),
                    "done" => "Done".to_owned(),
                    "failed" => "Failed".to_owned(),
                    _ => String::new(),
                };
                let g = ui.painter().layout_no_wrap(status, theme::font_regular(TEXT_XS), theme.ink_muted);
                ui.painter().galley(pos2(right + 12.0 + 72.0 - g.size().x, cy - g.size().y * 0.5), g, theme.ink_muted);
                let br = Rect::from_center_size(pos2(rr.right() - 15.0, cy), vec2(30.0, 30.0));
                let tip = if failed { "Try again" } else if it.state == "done" { "Dismiss" } else { "Cancel" };
                let b = widgets::pinned(ui, UiBuilder::new().max_rect(br).id_salt("dl_btn"), |ui| {
                    widgets::icon_button(ui, cx.assets, theme, if failed { "refresh-cw" } else { "x" }, 14.0, None, false, tip, true)
                });
                if b.clicked() {
                    if failed {
                        cx.core.downloads.add(it.track.clone(), it.video);
                    } else {
                        cx.core.downloads.cancel(&it.key);
                    }
                }
            });
        }
    });
}

fn add_more(ui: &mut Ui, cx: &mut Ctx, v: &View, left_inset: f32, right_inset: f32) {
    let theme = cx.theme;
    let ListKind::Playlist { id: playlist_id } = v.kind else { return };
    let tag = format!("list:{}", v.list_id);
    let list_w = ui.available_width();
    let origin = pos2(ui.max_rect().left() + left_inset, ui.cursor().top());
    let area = Rect::from_min_size(origin, vec2((list_w - left_inset - right_inset - 12.0).max(0.0), 100000.0));
    let mut add: Option<Track> = None;
    let mut run = false;
    let mut suggest = false;

    let r = ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("add_more"), |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
        ui.add_space(28.0);
        let title = |ui: &mut Ui, t: &str| {
            let g = ui.painter().layout_no_wrap(t.to_owned(), theme::font_bold(TEXT_LG), theme.ink);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(pos2(r.left() + 8.0, r.top()), g, theme.ink);
        };
        title(ui, "Add more songs");

        let fw = (ui.available_width() - 8.0).clamp(0.0, 480.0);
        let (fr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let mut text = cx.ui.list_add_more_query.clone();
        let resp = widgets::pinned(ui, UiBuilder::new().max_rect(Rect::from_min_size(pos2(fr.left() + 8.0, fr.top()), vec2(fw, 40.0))).id_salt("field"), |ui| {
            widgets::search_field(ui, cx.assets, theme, &mut text, "Search for songs", Some("search"), 40.0, TEXT, false)
        });
        cx.ui.list_add_more_query = text;
        if resp.changed() {
            cx.ui.list_add_more_debounce = Some(Instant::now() + Duration::from_millis(450));
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            cx.ui.list_add_more_debounce = None;
            run = true;
        }
        if let Some(at) = cx.ui.list_add_more_debounce {
            let now = Instant::now();
            if now >= at {
                cx.ui.list_add_more_debounce = None;
                run = true;
            } else {
                ui.ctx().request_repaint_after(at - now);
            }
        }

        let query = tracks::simplify_whitespace(&cx.ui.list_add_more_query);
        if !query.is_empty() {
            let snap = cx.core.search.snapshot();
            if snap.query == query {
                let found: Vec<Track> = SOURCES.iter().flat_map(|s| snap.results.get(*s).cloned().unwrap_or_default()).take(15).collect();
                if found.is_empty() {
                    let t = if snap.pending.is_empty() { "Nothing found" } else { "Searching" };
                    let g = ui.painter().layout_no_wrap(t.to_owned(), theme::font_regular(TEXT_SM), theme.ink_muted);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                    ui.painter().galley(pos2(r.left() + 8.0, r.top()), g, theme.ink_muted);
                }
                for (i, t) in found.iter().enumerate() {
                    let r = ui.push_id(("found", i), |ui| song_row(ui, cx, t, v.have.contains(&t.key()), "Add to playlist", "In this playlist")).inner;
                    if r.add {
                        add = Some(t.clone());
                    }
                }
            }
        }

        if !cx.ui.list_suggested.is_empty() {
            ui.add_space(28.0);
            let g = ui.painter().layout_no_wrap("Recommended".into(), theme::font_bold(TEXT_LG), theme.ink);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0f32.max(g.size().y)), Sense::hover());
            ui.painter().galley(pos2(r.left() + 8.0, r.center().y - g.size().y * 0.5), g.clone(), theme.ink);
            let br = Rect::from_center_size(pos2(r.left() + 8.0 + g.size().x + 5.0 + 15.5, r.center().y), vec2(31.0, 31.0));
            let b = widgets::pinned(ui, UiBuilder::new().max_rect(br).id_salt("more_like"), |ui| {
                widgets::icon_button(ui, cx.assets, theme, "refresh-cw", 15.0, None, false, "More like this", true)
            });
            if b.clicked() {
                suggest = true;
            }
            let list = cx.ui.list_suggested.clone();
            for (i, t) in list.iter().enumerate() {
                let r = ui.push_id(("sug", i), |ui| song_row(ui, cx, t, v.have.contains(&t.key()), "Add to playlist", "In this playlist")).inner;
                if r.add {
                    add = Some(t.clone());
                }
            }
        }
        ui.add_space(24.0);
    });
    let _ = r;

    if run {
        let query = tracks::simplify_whitespace(&cx.ui.list_add_more_query);
        if !query.is_empty() {
            let sources: Vec<String> = SOURCES.iter().map(|s| s.to_string()).collect();
            cx.core.run_search(&query, &sources);
        }
    }
    if suggest {
        cx.core.suggest(v.tracks, &[], tag);
    }
    if let Some(t) = add {
        cx.core.library.add_to_playlist(*playlist_id, &[t]);
    }
}
