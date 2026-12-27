use crate::app::Ctx;
use crate::state::{ActiveMenu, ConfirmAction, PlaylistMenuTarget, UiAction};
use crate::widgets::{omenu_frame, omenu_item, omenu_separator};
use eframe::egui::{self, vec2, Id, Key, Order};
use orang_core::tracks::Track;

fn fmt_speed(s: f64) -> String {
    format!("{s:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn web_url(t: &Track) -> String {
    match t.source.as_str() {
        "youtube" => format!("https://www.youtube.com/watch?v={}", t.id),
        "ytmusic" => format!("https://music.youtube.com/watch?v={}", t.id),
        "spotify" => format!("https://open.spotify.com/track/{}", t.id),
        "local" => String::new(),
        _ => t.url.clone(),
    }
}

/// fields from the library win
fn merged(track: &Track, lib: Option<Track>) -> Track {
    let Ok(mut a) = serde_json::to_value(track) else { return track.clone() };
    if let (Some(l), Some(ao)) = (lib.and_then(|l| serde_json::to_value(l).ok()), a.as_object_mut()) {
        if let Some(lo) = l.as_object() {
            for (k, v) in lo {
                ao.insert(k.clone(), v.clone());
            }
        }
    }
    serde_json::from_value(a).unwrap_or_else(|_| track.clone())
}

const SORTS: [(&str, &str); 7] = [
    ("", "Artist and album"),
    ("title", "Title"),
    ("length", "Length"),
    ("plays", "Most played"),
    ("last", "Last played"),
    ("first", "First played"),
    ("added", "Recently added"),
];
const TYPES: [(&str, &str); 7] = [
    ("local", "Your files"),
    ("ytmusic", "YT Music"),
    ("youtube", "YouTube"),
    ("soundcloud", "SoundCloud"),
    ("spotify", "Spotify"),
    ("downloaded", "Downloaded"),
    ("liked", "Liked"),
];

/// wraps around at both ends
fn next_item(at: Option<usize>, count: usize, key: Key) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        Key::ArrowDown => at.map_or(0, |a| if a >= last { 0 } else { a + 1 }),
        Key::ArrowUp => at.map_or(last, |a| if a == 0 { last } else { a - 1 }),
        Key::Home => 0,
        Key::End => last,
        _ => return None,
    })
}

/// app.rs takes these before egui moves the focus itself
pub fn is_menu_key(key: Key) -> bool {
    matches!(key, Key::ArrowDown | Key::ArrowUp | Key::Home | Key::End)
}

pub fn show(ctx: &egui::Context, cx: &mut Ctx) {
    let Some(menu) = cx.ui.menu.clone() else { return };
    let theme = cx.theme;
    let id = Id::unique("omenu_area");
    let age = (cx.time - cx.ui.menu_opened_at) as f32;
    let fast = theme.fast_secs();
    let t = if fast <= 0.0 { 1.0 } else { (age / fast).clamp(0.0, 1.0) };
    if t < 1.0 {
        ctx.request_repaint();
    }
    let (pos, above) = match &menu {
        ActiveMenu::Track { pos, .. }
        | ActiveMenu::Playlist { pos, .. }
        | ActiveMenu::LibrarySort { pos }
        | ActiveMenu::LibraryTypes { pos } => (*pos, false),
        ActiveMenu::TransportExtras { pos } => (*pos, true),
    };
    let size = ctx.data(|d| d.get_temp::<egui::Vec2>(id)).unwrap_or(vec2(260.0, 100.0));
    let screen = ctx.content_rect();
    let mut p = pos;
    if above {
        p.y -= size.y;
    }
    p.x = p.x.min(screen.right() - 8.0 - size.x).max(8.0);
    p.y = p.y.min(screen.bottom() - 8.0 - size.y).max(8.0);

    let layer = egui::LayerId::new(Order::Foreground, id);
    if t < 1.0 {
        let s = 0.97 + 0.03 * crate::theme::ease_out_cubic(t);
        let c = (p + size * 0.5).to_vec2();
        ctx.set_transform_layer(layer, egui::emath::TSTransform::new(c * (1.0 - s), s));
    } else {
        ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
    }

    let mut out: Vec<UiAction> = Vec::new();
    let mut close = false;
    let mut items: Vec<Id> = Vec::new();
    let assets = &mut *cx.assets;
    let core = cx.core;
    let snap = cx.snap;
    let resp = egui::Area::new(id).order(Order::Foreground).fixed_pos(p).constrain(false).show(ctx, |ui| {
        ui.multiply_opacity(t);
        omenu_frame(theme).show(ui, |ui| {
            ui.set_width(236.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let mut item = |ui: &mut egui::Ui, text: &str, glyph: &str, checked: bool, danger: bool, enabled: bool| -> bool {
                let g = if glyph.is_empty() { None } else { Some(glyph) };
                let r = omenu_item(ui, assets, theme, text, g, checked, danger, enabled);
                if enabled {
                    items.push(r.id);
                }
                enabled && r.clicked()
            };
            match &menu {
                ActiveMenu::Track { track, context, .. } => {
                    let key = track.key();
                    let local = track.source == "local";
                    let liked = core.library.is_liked(&key);
                    let dl = core.downloads.state(&key);
                    let url = web_url(track);
                    if item(ui, "Play now", "play", false, false, true) {
                        if context.searched {
                            core.remember_song(track);
                        }
                        out.push(UiAction::PlayTracks { tracks: vec![track.clone()], start: 0 });
                        close = true;
                    }
                    if item(ui, "Play next", "list-plus", false, false, true) {
                        out.push(UiAction::PlayNext(track.clone()));
                        close = true;
                    }
                    if item(ui, "Add to queue", "list-music", false, false, true) {
                        out.push(UiAction::Enqueue(track.clone()));
                        close = true;
                    }
                    omenu_separator(ui, theme);
                    if item(ui, "Add to playlist", "plus", false, false, true) {
                        out.push(UiAction::OpenPlaylistPicker(vec![track.clone()]));
                        close = true;
                    }
                    let like_text = if liked { "Remove from Liked Songs" } else { "Save to Liked Songs" };
                    if item(ui, like_text, if liked { "heart-fill" } else { "heart" }, false, false, true) {
                        core.library.set_liked(track, !liked);
                        close = true;
                    }
                    if dl.is_empty() && core.downloads.can_download(track) {
                        let text = if track.source == "spotify" { "Download the YouTube match" } else { "Download" };
                        if item(ui, text, "download", false, false, true) {
                            core.downloads.add(track.clone(), false);
                            close = true;
                        }
                    }
                    if dl.is_empty() && track.source == "youtube" && item(ui, "Download with video", "video", false, false, true) {
                        core.downloads.add(track.clone(), true);
                        close = true;
                    }
                    if dl == "done" && item(ui, "Remove download", "cloud-off", false, false, true) {
                        core.downloads.remove_copy(track);
                        close = true;
                    }
                    if (local || dl == "done") && item(ui, "Edit tags", "sliders-horizontal", false, false, true) {
                        let t = if local { track.clone() } else { merged(track, core.library.track(&key)) };
                        out.push(UiAction::OpenTagEditor(t));
                        close = true;
                    }
                    if let Some(pid) = context.playlist_id {
                        if item(ui, "Remove from this playlist", "trash-2", false, true, true) {
                            core.library.remove_from_playlist(pid, context.position.unwrap_or(0));
                            close = true;
                        }
                    }
                    if let Some(qi) = context.queue_index {
                        if item(ui, "Remove from queue", "x", false, false, true) {
                            core.player.remove_at(qi);
                            close = true;
                        }
                    }
                    if context.recent && item(ui, "Remove from this list", "x", false, false, true) {
                        core.settings.lock().unwrap().forget_song(Some(&key));
                        close = true;
                    }
                    omenu_separator(ui, theme);
                    if !track.artist.is_empty() && item(ui, &format!("Search for {}", track.artist), "search", false, false, true) {
                        out.push(UiAction::Navigate(crate::state::Page::Search { query: track.artist.clone() }));
                        close = true;
                    }
                    if (local || dl == "done") && item(ui, "Show in folder", "folder", false, false, true) {
                        let path = if local { track.path.clone() } else { core.library.local_copy(&key) };
                        let dir = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        out.push(UiAction::OpenPath(dir));
                        close = true;
                    }
                    if !local && !url.is_empty() {
                        if item(ui, "Open in browser", "external-link", false, false, true) {
                            out.push(UiAction::OpenUrl(url.clone()));
                            close = true;
                        }
                        if item(ui, "Copy link", "link", false, false, true) {
                            out.push(UiAction::CopyText(url.clone()));
                            out.push(UiAction::Toast { text: "Link copied".into(), kind: "info".into() });
                            close = true;
                        }
                    }
                }
                ActiveMenu::Playlist { target, .. } => {
                    let list = target.list_id();
                    let remote = matches!(target, PlaylistMenuTarget::Remote { .. });
                    match target {
                        PlaylistMenuTarget::Local { id, .. } => {
                            if item(ui, "Play", "play", false, false, true) {
                                out.push(UiAction::PlayList { tracks: core.library.playlist_tracks(*id), index: None, list_id: list.clone() });
                                close = true;
                            }
                        }
                        PlaylistMenuTarget::Remote { service, uri, .. } => {
                            if item(ui, "Import to OrangPlayer", "list-plus", false, false, true) {
                                let url = if service == "youtube" { format!("https://www.youtube.com/playlist?list={uri}") } else { uri.clone() };
                                out.push(UiAction::ImportLink(url));
                                close = true;
                            }
                        }
                    }
                    if item(ui, "Choose image", "image", false, false, true) {
                        out.push(UiAction::PickListImage(list.clone()));
                        close = true;
                    }
                    if !core.library.list_image(&list).is_empty() && item(ui, "Remove image", "x", false, false, true) {
                        core.library.set_list_image(&list, "");
                        close = true;
                    }
                    if let PlaylistMenuTarget::Local { id, name, pinned, can_find_dupes } = target {
                        if item(ui, "Rename", "sliders-horizontal", false, false, true) {
                            out.push(UiAction::OpenRenamePlaylist { id: *id, current_name: name.clone() });
                            close = true;
                        }
                        if item(ui, if *pinned { "Unpin" } else { "Pin to top" }, "pin", false, false, true) {
                            core.library.set_pinned(*id, !*pinned);
                            close = true;
                        }
                        if *can_find_dupes && item(ui, "Find duplicates", "circle-alert", false, false, true) {
                            out.push(UiAction::FindDuplicates(*id));
                            close = true;
                        }
                        omenu_separator(ui, theme);
                        if item(ui, "Export as M3U8", "download", false, false, true) {
                            out.push(UiAction::ExportPlaylist { id: *id, name: name.clone(), format: "m3u8".into() });
                            close = true;
                        }
                        if item(ui, "Export as JSON", "download", false, false, true) {
                            out.push(UiAction::ExportPlaylist { id: *id, name: name.clone(), format: "json".into() });
                            close = true;
                        }
                    }
                    let is_yt = matches!(target, PlaylistMenuTarget::Remote { service, .. } if service == "youtube");
                    if !is_yt {
                        omenu_separator(ui, theme);
                        let text = if remote { "Remove from your library" } else { "Delete playlist" };
                        if item(ui, text, "trash-2", false, true, true) {
                            let name = target.name().to_string();
                            out.push(match target {
                                PlaylistMenuTarget::Remote { uri, .. } => UiAction::OpenConfirm {
                                    title: format!("Remove {name}?"),
                                    text: "It leaves your Spotify library on every device. You can follow it again on Spotify.".into(),
                                    action: "Remove".into(),
                                    on_confirm: ConfirmAction::RemoveSpotifyPlaylist { uri: uri.clone(), list_id: list.clone() },
                                },
                                PlaylistMenuTarget::Local { id, .. } => UiAction::OpenConfirm {
                                    title: format!("Delete {name}?"),
                                    text: "The playlist and its song order are gone for good. The songs stay in your library.".into(),
                                    action: "Delete".into(),
                                    on_confirm: ConfirmAction::DeleteLocalPlaylist { id: *id, name: name.clone() },
                                },
                            });
                            close = true;
                        }
                    }
                }
                ActiveMenu::TransportExtras { .. } => {
                    item(ui, &format!("Speed {}x", fmt_speed(snap.speed)), "", false, false, false);
                    for m in [0.75f64, 1.0, 1.25, 1.5, 2.0] {
                        if item(ui, &format!("{m}x"), "", (snap.speed - m).abs() < 0.01, false, true) {
                            core.player.set_speed(m);
                            close = true;
                        }
                    }
                    let has = core.song_has_speed();
                    if item(ui, "Keep for this song", "pin", has, false, snap.track.is_some()) {
                        core.set_song_speed(!has);
                        close = true;
                    }
                    omenu_separator(ui, theme);
                    let sm = core.sleep_minutes();
                    let head = if sm > 0 { format!("Sleep in {sm} min") } else if sm < 0 { "Sleep at end of song".to_string() } else { "Sleep timer".to_string() };
                    item(ui, &head, "", false, false, false);
                    for (label, m) in [("Off", 0), ("15 minutes", 15), ("30 minutes", 30), ("1 hour", 60), ("End of song", -1)] {
                        if item(ui, label, "", sm == m, false, true) {
                            core.set_sleep_minutes(m);
                            close = true;
                        }
                    }
                }
                ActiveMenu::LibrarySort { .. } => {
                    let (cur, rev) = {
                        let s = core.settings.lock().unwrap();
                        (s.library_sort.clone(), s.library_reverse)
                    };
                    for (sid, label) in SORTS {
                        if item(ui, label, "", cur == sid, false, true) {
                            let mut s = core.settings.lock().unwrap();
                            s.library_sort = sid.to_string();
                            s.save();
                            close = true;
                        }
                    }
                    omenu_separator(ui, theme);
                    if item(ui, "Reverse order", "", rev, false, true) {
                        let mut s = core.settings.lock().unwrap();
                        s.library_reverse = !s.library_reverse;
                        s.save();
                        close = true;
                    }
                }
                ActiveMenu::LibraryTypes { .. } => {
                    let cur = core.settings.lock().unwrap().library_sources.clone();
                    if item(ui, "All types", "", cur.is_empty(), false, true) {
                        let mut s = core.settings.lock().unwrap();
                        s.library_sources.clear();
                        s.save();
                        close = true;
                    }
                    omenu_separator(ui, theme);
                    for (tid, label) in TYPES {
                        if item(ui, label, "", cur.iter().any(|c| c == tid), false, true) {
                            let mut s = core.settings.lock().unwrap();
                            if let Some(i) = s.library_sources.iter().position(|c| c == tid) {
                                s.library_sources.remove(i);
                            } else {
                                s.library_sources.push(tid.to_string());
                            }
                            s.save();
                            close = true;
                        }
                    }
                }
            }
        });
    });
    let keys = std::mem::take(&mut cx.ui.menu_keys);
    if !keys.is_empty() {
        let at = ctx.memory(|m| m.focused()).and_then(|f| items.iter().position(|i| *i == f));
        if let Some(to) = keys.into_iter().fold(at, |at, key| next_item(at, items.len(), key).or(at)) {
            ctx.memory_mut(|m| m.request_focus(items[to]));
            ctx.request_repaint();
        }
    }
    let rect = resp.response.rect;
    ctx.data_mut(|d| d.insert_temp(id, rect.size()));
    let pressed_outside = age > 0.1
        && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)));
    if close || pressed_outside {
        cx.ui.menu = None;
    }
    for a in out {
        cx.ui.push(a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_walk_and_wrap() {
        assert_eq!(next_item(None, 3, Key::ArrowDown), Some(0));
        assert_eq!(next_item(Some(2), 3, Key::ArrowDown), Some(0));
        assert_eq!(next_item(Some(0), 3, Key::ArrowUp), Some(2));
        assert_eq!(next_item(Some(1), 3, Key::End), Some(2));
        assert_eq!(next_item(None, 0, Key::ArrowDown), None);
    }
}
