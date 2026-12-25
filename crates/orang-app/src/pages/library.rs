use crate::app::Ctx;
use crate::state::{ListKind, Page, UiAction};
use crate::theme::{self, TEXT, TEXT_SM, TEXT_TITLE};
use crate::views::cards::card;
use crate::views::tracklist::{elided, track_list, TrackListEvent, TrackListOpts};
use crate::widgets::{self, TabItem};
use eframe::egui::{self, pos2, vec2, Align, Layout, Rect, Sense, UiBuilder};
use orang_core::tracks::{self, Track};
use std::sync::Arc;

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

struct Item {
    title: String,
    subtitle: String,
    art: String,
    fallback: &'static str,
    round: bool,
    kind: ListKind,
}

struct Data {
    key: String,
    playlists: Vec<Item>,
    albums: Vec<Item>,
    artists: Vec<Item>,
    tracks: Vec<Track>,
}

#[derive(Clone, Default)]
struct PageState {
    tab: String,
    seen_param: String,
    data: Option<Arc<Data>>,
}

fn build(cx: &Ctx, key: String, filter: &str, sort: &str, reverse: bool, sources: &[String]) -> Data {
    let lib = &cx.core.library;
    let songs = |n: usize| tracks::plural(n, "song", "songs");
    let mut playlists = vec![
        Item { title: "Liked Songs".into(), subtitle: songs(lib.liked_tracks().len()), art: String::new(), fallback: "heart-fill", round: false, kind: ListKind::Liked },
        Item { title: "Downloads".into(), subtitle: songs(lib.downloaded_tracks().len()), art: String::new(), fallback: "download", round: false, kind: ListKind::Downloads },
    ];
    for p in lib.playlists() {
        playlists.push(Item { title: p.name, subtitle: songs(p.count as usize), art: p.covers.first().cloned().unwrap_or_default(), fallback: "list-music", round: false, kind: ListKind::Playlist { id: p.id } });
    }
    for p in cx.core.spotify.snapshot().playlists {
        let image = lib.list_image(&tracks::list_id("spotify", &p.uri, ""));
        let art = if image.is_empty() { p.picture.clone() } else { image };
        playlists.push(Item { title: p.name.clone(), subtitle: "Spotify".into(), art, fallback: "list-music", round: false, kind: ListKind::Spotify { uri: p.uri, name: p.name } });
    }
    let albums = lib
        .albums()
        .into_iter()
        .map(|a| Item {
            subtitle: format!("{}{}", a.artist, if a.year != 0 { format!(", {}", a.year) } else { String::new() }),
            title: a.album.clone(),
            art: a.art,
            fallback: "disc-3",
            round: false,
            kind: ListKind::Album { album: a.album, artist: a.artist },
        })
        .collect();
    let artists = lib
        .artists()
        .into_iter()
        .map(|a| Item { title: a.artist.clone(), subtitle: songs(a.count as usize), art: a.art, fallback: "user", round: true, kind: ListKind::Artist { artist: a.artist } })
        .collect();
    Data { key, playlists, albums, artists, tracks: lib.local_tracks(filter, true, sort, reverse, sources) }
}

fn play_item(cx: &mut Ctx, kind: &ListKind) {
    let lib = &cx.core.library;
    let tracks = match kind {
        ListKind::Album { album, artist } => lib.album_tracks(album, artist),
        ListKind::Artist { artist } => lib.artist_tracks(artist),
        ListKind::Liked => lib.liked_tracks(),
        ListKind::Downloads => lib.downloaded_tracks(),
        ListKind::Playlist { id } => lib.playlist_tracks(*id),
        // online lists load their songs on their own page
        _ => return cx.ui.push(UiAction::Navigate(Page::List(kind.clone()))),
    };
    cx.core.play_list(tracks, None, &kind.list_id());
}

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx, tab: &str) {
    let theme = cx.theme;
    let state_id = ui.scope_id().with("library_state");
    let mut st: PageState = ui.data(|d| d.get_temp(state_id)).unwrap_or_default();
    if st.tab.is_empty() || st.seen_param != tab {
        st.seen_param = tab.to_owned();
        st.tab = if matches!(tab, "playlists" | "albums" | "artists" | "tracks") { tab.to_owned() } else { "playlists".to_owned() };
    }

    let (sort, reverse, sources) = {
        let s = cx.core.settings.lock().unwrap();
        (s.library_sort.clone(), s.library_reverse, s.library_sources.clone())
    };
    // played, liked and downloaded songs belong to the library too
    let lib = &cx.core.library;
    let spotify_key: String = cx.core.spotify.snapshot().playlists.iter().map(|p| format!("{}{}{}", p.uri, p.name, p.picture)).collect();
    let key = format!("{}|{}|{}|{}|{}|{}|{}|{:?}|{}", lib.revision(), lib.likes_revision(), lib.history_revision(), lib.lists_revision(), cx.ui.library_filter, sort, reverse, sources, spotify_key);
    let data = match &st.data {
        Some(d) if d.key == key => d.clone(),
        _ => {
            let d = Arc::new(build(cx, key, &cx.ui.library_filter.clone(), &sort, reverse, &sources));
            st.data = Some(d.clone());
            d
        }
    };
    let scanning = cx.core.library.scanning();

    let full = ui.max_rect();
    let inner = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + 52.0), pos2(full.right() - 32.0, full.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 16.0);

        let title = ui.painter().layout_no_wrap("Library".into(), theme::font_bold(TEXT_TITLE), theme.ink);
        let row_h = title.size().y.max(40.0);
        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
        ui.painter().galley(pos2(hr.left(), hr.center().y - title.size().y * 0.5), title.clone(), theme.ink);
        let tw = title.size().x;
        let mut rem = 0.0;
        ui.scope_builder(UiBuilder::new().max_rect(hr).layout(Layout::right_to_left(Align::Center)), |ui| {
            if widgets::brand_button(ui, cx.assets, theme, "Add folder", Some("folder"), true, true).clicked() {
                cx.ui.push(UiAction::PickFolder);
            }
            ui.add_space(16.0);
            if widgets::icon_button(ui, cx.assets, theme, "refresh-cw", 18.0, None, false, "Rescan folders", true).clicked() {
                cx.core.library.rescan();
            }
            ui.add_space(16.0);
            rem = ui.available_width();
        });
        let sub_w = (rem - tw - 16.0).max(0.0);
        let sub = if scanning { "Scanning your folders" } else { "Everything you've played, liked or downloaded, and the music in your folders" };
        let g = elided(ui, sub, theme::font_regular(TEXT_SM), theme.ink_muted, sub_w, 0.0);
        ui.painter().galley(pos2(hr.left() + tw + 16.0, hr.bottom() - 6.0 - g.size().y), g, theme.ink_muted);

        let tabs = [
            TabItem::new("playlists", "Playlists").with_count(data.playlists.len()),
            TabItem::new("albums", "Albums").with_count(data.albums.len()),
            TabItem::new("artists", "Artists").with_count(data.artists.len()),
            TabItem::new("tracks", "Songs").with_count(data.tracks.len()),
        ];
        if let Some(id) = widgets::tab_strip(ui, cx.assets, theme, &tabs, &st.tab) {
            st.tab = id;
        }

        if st.tab == "tracks" {
            // the first control is placed before the row knows its height
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let w = ui.available_width().min(360.0);
                let mut text = cx.ui.library_filter.clone();
                ui.allocate_ui(vec2(w, 40.0), |ui| widgets::search_field(ui, cx.assets, theme, &mut text, "Search songs", Some("search"), 40.0, TEXT, false));
                cx.ui.library_filter = text;

                let label = SORTS.iter().find(|s| s.0 == sort).unwrap_or(&SORTS[0]).1;
                let b = widgets::brand_button(ui, cx.assets, theme, label, Some("arrow-down-up"), true, true);
                if b.clicked() {
                    cx.ui.push(UiAction::OpenLibrarySort { pos: b.rect.left_bottom() + vec2(0.0, 4.0) });
                }
                let label = if sources.is_empty() {
                    "All types".to_owned()
                } else {
                    TYPES.iter().filter(|t| sources.iter().any(|s| s == t.0)).map(|t| t.1).collect::<Vec<_>>().join(", ")
                };
                let b = widgets::brand_button(ui, cx.assets, theme, &label, Some("funnel"), true, true);
                if b.clicked() {
                    cx.ui.push(UiAction::OpenLibraryTypes { pos: b.rect.left_bottom() + vec2(0.0, 4.0) });
                }
                if !data.tracks.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::brand_button(ui, cx.assets, theme, "Play all", Some("play-fill"), false, true).clicked() {
                            cx.core.play_list(data.tracks.clone(), Some(0), "");
                        }
                    });
                }
            });

            let empty = if !cx.ui.library_filter.is_empty() || !sources.is_empty() { "No matches" } else { "Songs you play, like or download show up here" };
            let opts = TrackListOpts { id_salt: "library", empty_text: empty, ..Default::default() };
            if let Some(TrackListEvent::Activated(i)) = track_list(ui, cx, &data.tracks, &opts) {
                cx.core.play_list(data.tracks.clone(), Some(i), "");
            }
        } else {
            let items = match st.tab.as_str() {
                "playlists" => &data.playlists,
                "albums" => &data.albums,
                _ => &data.artists,
            };
            let area = ui.available_rect_before_wrap();
            let cols = ((area.width() / 196.0).floor() as usize).max(2);
            let cell_w = (area.width() / cols as f32).floor();
            let cell_h = cell_w - 16.0 + 58.0 + 20.0;
            let rows = items.len().div_ceil(cols);
            egui::ScrollArea::vertical().id_salt(("library_grid", st.tab.clone())).auto_shrink([false, false]).show(ui, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(area.width(), 6.0 + rows as f32 * cell_h), Sense::hover());
                let clip = ui.clip_rect();
                for (i, it) in items.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(r.left() + (i % cols) as f32 * cell_w, r.top() + 6.0 + (i / cols) as f32 * cell_h), vec2(cell_w, cell_h));
                    if !cell.intersects(clip) {
                        continue;
                    }
                    let resp = widgets::pinned(ui, UiBuilder::new().max_rect(cell).id_salt(("cell", i)), |ui| {
                        card(ui, cx, &it.art, &it.title, &it.subtitle, it.fallback, it.round, cell_w - 16.0)
                    });
                    if resp.clicked {
                        cx.ui.push(UiAction::Navigate(Page::List(it.kind.clone())));
                    }
                    if resp.play {
                        play_item(cx, &it.kind);
                    }
                }
            });
            if items.is_empty() {
                let text = if scanning { "Scanning" } else { "Songs you play, like or download show up here, sorted into albums and artists" };
                let g = ui.painter().layout(text.to_owned(), theme::font_regular(TEXT), theme.ink_muted, (area.width() - 64.0).max(0.0));
                let c = area.center();
                ui.painter().galley(pos2(c.x - g.size().x * 0.5, c.y - g.size().y * 0.5), g, theme.ink_muted);
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(state_id, st));
}
