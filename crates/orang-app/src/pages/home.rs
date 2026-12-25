use crate::app::Ctx;
use crate::state::{ListKind, Page, UiAction};
use crate::theme::{self, TEXT, TEXT_LG, TEXT_SM};
use crate::views::cards::{black, card_row, text_galley, text_galley_centered, CardEvent, CardItem};
use crate::widgets;
use eframe::egui::{self, Color32, CursorIcon, Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use orang_core::library::{AlbumSummary, PlaylistInfo};
use orang_core::tracks::{self, Track};
use serde_json::Value;

#[derive(Clone, Default)]
struct HomeData {
    rev: Option<(i32, i32, i32)>,
    recent: Vec<Track>,
    albums: Vec<AlbumSummary>,
    playlists: Vec<PlaylistInfo>,
}

/// no song means a list or an album
struct ShelfItem {
    card: CardItem,
    song: Option<Track>,
    id: String,
    name: String,
}

fn vstr(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_owned()
}

fn first_of(v: &Value, keys: &[&str]) -> String {
    keys.iter().map(|k| vstr(v, k)).find(|s| !s.is_empty()).unwrap_or_default()
}

fn shelf_item(v: &Value) -> ShelfItem {
    let song = (!vstr(v, "source").is_empty()).then(|| serde_json::from_value::<Track>(v.clone()).ok()).flatten();
    let is_song = !vstr(v, "source").is_empty();
    let mut art = if is_song || v.get("art").is_some() { vstr(v, "art") } else { vstr(v, "picture") };
    if art.is_empty() {
        art = v.get("covers").and_then(|c| c.get(0)).and_then(|c| c.as_str()).unwrap_or("").to_owned();
    }
    let mut subtitle = vstr(v, "cardSubtitle");
    if subtitle.is_empty() && !is_song {
        subtitle = vstr(v, "subtitle");
    }
    if subtitle.is_empty() {
        subtitle = vstr(v, "artist");
    }
    ShelfItem {
        card: CardItem { art, title: first_of(v, &["cardTitle", "title", "album", "name", "artist"]), subtitle },
        song,
        id: vstr(v, "id"),
        name: vstr(v, "name"),
    }
}

fn track_card(t: &Track) -> CardItem {
    let title = [&t.title, &t.album, &t.artist].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();
    CardItem { art: t.art.clone(), title, subtitle: t.artist.clone() }
}

fn greeting() -> &'static str {
    // SAFETY: localtime only writes into the tm we hand it
    let h = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        libc::localtime_r(&t, &mut tm);
        #[cfg(windows)]
        libc::localtime_s(&mut tm, &t);
        tm.tm_hour
    };
    if h < 5 {
        "Up late"
    } else if h < 12 {
        "Good morning"
    } else if h < 18 {
        "Good afternoon"
    } else {
        "Good evening"
    }
}

fn go(cx: &mut Ctx, page: Page) {
    cx.ui.push(UiAction::Navigate(page));
}

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let id = ui.scope_id().with("home_data");
    let mut data: HomeData = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let rev = (cx.core.library.revision(), cx.core.library.history_revision(), cx.core.library.lists_revision());
    if data.rev != Some(rev) {
        data.rev = Some(rev);
        data.recent = cx.core.library.recent_tracks(16);
        data.albums = cx.core.library.albums().into_iter().take(16).collect();
        data.playlists = cx.core.library.playlists().into_iter().take(7).collect();
        ui.ctx().data_mut(|d| d.insert_temp(id, data.clone()));
    }
    let page_w = ui.max_rect().width();
    ScrollArea::vertical().id_salt("home_scroll").auto_shrink([false, false]).show(ui, |ui| {
        let w = (page_w - 64.0).max(0.0);
        let origin = ui.cursor().min + vec2(32.0, 52.0);
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(origin, vec2(w, 100000.0))), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 28.0);
            column(ui, cx, &data, w, page_w);
        });
        ui.add_space(36.0);
    });
}

fn column(ui: &mut egui::Ui, cx: &mut Ctx, data: &HomeData, w: f32, page_w: f32) {
    let theme = cx.theme;
    let recent = &data.recent;

    let g = text_galley(ui.painter(), greeting(), theme::font_bold(30.0), theme.ink, w, 1, -0.4);
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 1.0), Sense::hover());
    ui.painter().galley(r.min, g, theme.ink);

    hero(ui, cx, recent, w);
    shortcuts(ui, cx, data, w, page_w);

    if !recent.is_empty() {
        widgets::section_title(ui, theme, "Recently played", None);
        let items: Vec<CardItem> = recent.iter().map(track_card).collect();
        if let Some(CardEvent::Opened(i) | CardEvent::Played(i)) = card_row(ui, cx, "home_recent", &items, false) {
            cx.core.play_list(recent.clone(), Some(i), "");
        }
    }

    if cx.core.youtube.logged_in() {
        for (n, shelf) in cx.core.youtube.snapshot().home.iter().enumerate() {
            let items: Vec<ShelfItem> = shelf.items.iter().map(shelf_item).collect();
            let songs: Vec<Track> = items.iter().filter_map(|i| i.song.clone()).collect();
            widgets::section_title(ui, theme, &shelf.title, None);
            let cards: Vec<CardItem> = items.iter().map(|i| CardItem { art: i.card.art.clone(), title: i.card.title.clone(), subtitle: i.card.subtitle.clone() }).collect();
            let song_index = |i: usize| items[..i].iter().filter(|x| x.song.is_some()).count();
            match card_row(ui, cx, &format!("home_shelf{n}"), &cards, false) {
                Some(CardEvent::Opened(i)) => {
                    let it = &items[i];
                    if it.song.is_some() {
                        cx.core.play_list(songs.clone(), Some(song_index(i)), "");
                    } else if it.id == "LM" {
                        go(cx, Page::List(ListKind::Liked));
                    } else {
                        go(cx, Page::List(ListKind::YouTube { uri: it.id.clone(), name: it.name.clone() }));
                    }
                }
                Some(CardEvent::Played(i)) => {
                    let it = &items[i];
                    if it.song.is_some() {
                        cx.core.play_list(songs.clone(), Some(song_index(i)), "");
                    } else {
                        cx.ui.home_pending_yt_list = Some(it.id.clone());
                        cx.core.youtube.load_playlist(&it.id);
                    }
                }
                None => {}
            }
        }
    }

    if !data.albums.is_empty() {
        if widgets::section_title(ui, theme, "Your albums", Some("Show all")) {
            go(cx, Page::Library { tab: "albums".into() });
        }
        let items: Vec<CardItem> = data.albums.iter().map(|a| CardItem { art: a.art.clone(), title: a.album.clone(), subtitle: a.artist.clone() }).collect();
        match card_row(ui, cx, "home_albums", &items, false) {
            Some(CardEvent::Opened(i)) => {
                let a = &data.albums[i];
                go(cx, Page::List(ListKind::Album { album: a.album.clone(), artist: a.artist.clone() }));
            }
            Some(CardEvent::Played(i)) => {
                let a = &data.albums[i];
                let tracks = cx.core.library.album_tracks(&a.album, &a.artist);
                cx.core.play_list(tracks, None, &tracks::list_id("album", &a.album, &a.artist));
            }
            None => {}
        }
    }

    if recent.is_empty() && data.albums.is_empty() {
        empty_state(ui, cx, w);
    }
}

fn hero(ui: &mut egui::Ui, cx: &mut Ctx, recent: &[Track], w: f32) {
    let theme = cx.theme;
    let live = cx.snap.track.as_ref().is_some_and(|t| !t.source.is_empty());
    let track = if live { cx.snap.track.clone() } else { recent.first().cloned() };
    let Some(track) = track else { return };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 224.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        if live {
            go(cx, Page::NowPlaying);
        } else {
            cx.core.play_list(recent.to_vec(), Some(0), "");
        }
    }
    let radius = theme.radius_large + 6.0;
    ui.painter().rect_filled(rect, radius, theme.surface3);
    widgets::draw_blurred_backdrop(ui, cx.assets, rect, &track.art, if theme.dark { 0.75 } else { 0.5 }, radius, theme.surface3);
    widgets::draw_horizontal_gradient(ui.painter(), rect, theme::alpha(theme.surface1, 0.15), theme::alpha(theme.surface1, 0.8), radius);

    let cover = Rect::from_min_size(rect.min + vec2(28.0, 28.0), vec2(168.0, 168.0));
    widgets::draw_soft_shadow(ui.painter(), cover, theme.radius_large, 10.0, 28.0, black(if theme.dark { 0.55 } else { 0.22 }));
    widgets::draw_cover(ui, cx.assets, theme, cover, &track.art, "disc-3", theme.radius_large);

    widgets::focus_ring(ui, theme, &resp, egui::CornerRadius::same(radius as u8));

    let tx = cover.right() + 28.0;
    let tw = (rect.right() - 28.0 - tx).max(0.0);
    let label = if live {
        if cx.snap.paused { "Paused" } else { "Now playing" }
    } else {
        "Jump back in"
    };
    let sub = [track.artist.as_str(), track.album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    let g1 = text_galley(ui.painter(), label, theme::font_bold(TEXT_SM), theme.primary, tw, 1, 0.0);
    let g2 = text_galley(ui.painter(), &track.display_title(), theme::font_black(32.0), theme.ink, tw, 1, -0.5);
    let g3 = text_galley(ui.painter(), if sub.is_empty() { " " } else { &sub }, theme::font_regular(TEXT_LG), theme.ink_secondary, tw, 1, 0.0);
    let total = g1.size().y + 6.0 + g2.size().y + 6.0 + g3.size().y + 18.0 + 52.0;
    let mut y = rect.top() + 28.0 + (168.0 - total) / 2.0;
    for (g, color, gap) in [(g1, theme.primary, 6.0), (g2, theme.ink, 6.0), (g3, theme.ink_secondary, 18.0)] {
        let h = g.size().y;
        ui.painter().galley(pos2(tx, y), g, color);
        y += h + gap;
    }
    let pr = Rect::from_min_size(pos2(tx, y), vec2(52.0, 52.0));
    let playing = live && !cx.snap.paused;
    let busy = live && cx.snap.buffering;
    let r = widgets::pinned(ui, UiBuilder::new().max_rect(pr), |ui| widgets::play_button(ui, cx.assets, theme, 52.0, playing, busy, true));
    if r.clicked() {
        if live {
            cx.core.player.toggle_pause();
        } else {
            cx.core.play_list(recent.to_vec(), Some(0), "");
        }
    }
    if !track.source.is_empty() {
        let key = track.key();
        let liked = cx.core.library.is_liked(&key);
        let lr = Rect::from_center_size(pos2(pr.right() + 12.0 + 18.0, pr.center().y), vec2(36.0, 36.0));
        let r = widgets::pinned(ui, UiBuilder::new().max_rect(lr), |ui| widgets::like_button(ui, cx.assets, theme, liked, 20.0));
        if r.clicked() {
            cx.core.library.set_liked(&track, !liked);
        }
    }
    // the buttons moved the cursor back up into the banner
    ui.advance_cursor_after_rect(rect);
}

fn shortcuts(ui: &mut egui::Ui, cx: &mut Ctx, data: &HomeData, w: f32, page_w: f32) {
    let theme = cx.theme;
    // none is Liked Songs
    let tiles: Vec<Option<&PlaylistInfo>> = std::iter::once(None).chain(data.playlists.iter().map(Some)).collect();
    let cols = ((page_w / 280.0).floor() as usize).clamp(2, 4);
    let rows = tiles.len().div_ceil(cols);
    let used = if tiles.len() == 1 { cols } else { cols.min(tiles.len()) };
    let tile_w = (w - 12.0 * (used as f32 - 1.0)) / used as f32;
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * 60.0 + (rows as f32 - 1.0) * 12.0), Sense::hover());
    for (i, tile) in tiles.iter().enumerate() {
        let (col, row) = ((i % cols) as f32, (i / cols) as f32);
        let r = Rect::from_min_size(area.min + vec2(col * (tile_w + 12.0), row * 72.0), vec2(tile_w, 60.0));
        let resp = ui.interact(r, ui.scope_id().with(("home_tile", i)), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), theme.fast_secs());
        let bg = theme::lerp_color(theme::alpha(theme.ink, 0.06), theme::alpha(theme.ink, 0.12), t);
        ui.painter().rect_filled(r, theme.corner_radius_large(), bg);
        widgets::focus_ring(ui, theme, &resp, theme.corner_radius_large());
        let sq = Rect::from_min_size(r.min, vec2(60.0, 60.0));
        let name = match tile {
            None => {
                widgets::draw_horizontal_gradient(ui.painter(), sq, Color32::from_rgb(0xff, 0x7f, 0x00), Color32::from_rgb(0xff, 0x55, 0x00), theme.radius_large);
                widgets::draw_icon(ui, cx.assets, Rect::from_center_size(sq.center(), vec2(22.0, 22.0)), "heart-fill", Color32::WHITE);
                "Liked Songs"
            }
            Some(p) => {
                widgets::draw_mosaic(ui, cx.assets, theme, sq, &p.covers, "", theme.radius_large);
                p.name.as_str()
            }
        };
        let g = text_galley(ui.painter(), name, theme::font_semibold(TEXT), theme.ink, (tile_w - 74.0).max(0.0), 1, 0.0);
        ui.painter().galley(pos2(r.left() + 74.0, r.center().y - g.size().y / 2.0), g, theme.ink);
        if resp.clicked() {
            let kind = match tile {
                None => ListKind::Liked,
                Some(p) => ListKind::Playlist { id: p.id },
            };
            go(cx, Page::List(kind));
        }
    }
}

fn empty_state(ui: &mut egui::Ui, cx: &mut Ctx, w: f32) {
    let theme = cx.theme;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 180.0), Sense::hover());
    ui.painter().rect_filled(rect, theme.radius_large + 6.0, theme::alpha(theme.ink, 0.05));
    let inner_w = (w - 40.0).max(0.0);
    let cx_x = rect.center().x;
    let lines = [
        ("Start with a search or your music folder", theme::font_semibold(TEXT_LG), theme.ink),
        ("YouTube, YT Music and SoundCloud work right away. Spotify connects in Settings.", theme::font_regular(TEXT), theme.ink_secondary),
    ]
    .map(|(text, font, color)| (text_galley_centered(ui.painter(), text, font, color, inner_w), color));
    let mut y = rect.center().y - (lines.iter().map(|(g, _)| g.size().y + 8.0).sum::<f32>() + 12.0 + 40.0) / 2.0;
    for (g, color) in lines {
        let h = g.size().y;
        ui.painter().galley(pos2(cx_x - g.rect.center().x, y), g, color);
        y += h + 8.0;
    }
    y += 12.0;
    // 36 of padding in the button and 24 for its icon
    let btn_w = |ui: &egui::Ui, text: &str| text_galley(ui.painter(), text, theme::font_bold(TEXT), theme.ink, 10000.0, 1, 0.0).size().x + 36.0 + 24.0;
    let (w1, w2) = (btn_w(ui, "Search"), btn_w(ui, "Add folder"));
    let x0 = cx_x - (w1 + 10.0 + w2) / 2.0;
    let b1 = Rect::from_min_size(pos2(x0, y), vec2(w1, 40.0));
    let b2 = Rect::from_min_size(pos2(x0 + w1 + 10.0, y), vec2(w2, 40.0));
    if widgets::pinned(ui, UiBuilder::new().max_rect(b1), |ui| widgets::brand_button(ui, cx.assets, theme, "Search", Some("search"), false, true)).clicked() {
        go(cx, Page::Search { query: String::new() });
    }
    if widgets::pinned(ui, UiBuilder::new().max_rect(b2), |ui| widgets::brand_button(ui, cx.assets, theme, "Add folder", Some("folder"), true, true)).clicked() {
        cx.ui.push(UiAction::PickFolder);
    }
}
