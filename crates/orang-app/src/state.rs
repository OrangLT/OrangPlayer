use crate::theme::ArtTint;
use eframe::egui::{Pos2, Vec2};
use orang_core::skins::SkinInfo;
use orang_core::snow::{SnowMesh, SnowSim};
use orang_core::tracks::{self, Track};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListKind {
    Playlist { id: i64 },
    Liked,
    Downloads,
    Album { album: String, artist: String },
    Artist { artist: String },
    Spotify { uri: String, name: String },
    YouTube { uri: String, name: String },
}

impl ListKind {
    pub fn list_id(&self) -> String {
        match self {
            ListKind::Playlist { id } => tracks::list_id("playlist", &id.to_string(), ""),
            ListKind::Liked => tracks::list_id("liked", "", ""),
            ListKind::Downloads => tracks::list_id("downloads", "", ""),
            ListKind::Album { album, artist } => tracks::list_id("album", album, artist),
            ListKind::Artist { artist } => tracks::list_id("artist", artist, ""),
            ListKind::Spotify { uri, .. } => tracks::list_id("spotify", uri, ""),
            ListKind::YouTube { uri, .. } => tracks::list_id("youtube", uri, ""),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, ListKind::Spotify { .. } | ListKind::YouTube { .. })
    }

    pub fn is_editable(&self) -> bool {
        matches!(
            self,
            ListKind::Playlist { .. } | ListKind::Spotify { .. } | ListKind::YouTube { .. }
        )
    }

    pub fn remote_service(&self) -> Option<&'static str> {
        match self {
            ListKind::Spotify { .. } => Some("spotify"),
            ListKind::YouTube { .. } => Some("youtube"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Home,
    Search { query: String },
    Library { tab: String },
    List(ListKind),
    NowPlaying,
    Settings,
}

#[derive(Debug, Clone, Default)]
pub struct TrackContext {
    pub playlist_id: Option<i64>,
    pub position: Option<i32>,
    pub queue_index: Option<usize>,
    /// a search result, playing it is remembered
    pub searched: bool,
    /// a row of the list on the empty search page
    pub recent: bool,
}

#[derive(Debug, Clone)]
pub enum PlaylistMenuTarget {
    Local {
        id: i64,
        name: String,
        pinned: bool,
        can_find_dupes: bool,
    },
    Remote {
        service: String,
        uri: String,
        name: String,
    },
}

impl PlaylistMenuTarget {
    pub fn list_id(&self) -> String {
        match self {
            PlaylistMenuTarget::Local { id, .. } => tracks::list_id("playlist", &id.to_string(), ""),
            PlaylistMenuTarget::Remote { service, uri, .. } => tracks::list_id(service, uri, ""),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            PlaylistMenuTarget::Local { name, .. } => name,
            PlaylistMenuTarget::Remote { name, .. } => name,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ActiveMenu {
    Track {
        track: Track,
        context: TrackContext,
        pos: Pos2,
    },
    Playlist {
        target: PlaylistMenuTarget,
        pos: Pos2,
    },
    TransportExtras {
        pos: Pos2,
    },
    LibrarySort {
        pos: Pos2,
    },
    LibraryTypes {
        pos: Pos2,
    },
}

#[derive(Debug, Clone)]
pub enum NameDialogMode {
    Create(Vec<Track>),
    Rename(i64),
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    DeleteLocalPlaylist { id: i64, name: String },
    RemoveSpotifyPlaylist { uri: String, list_id: String },
    ReloadRemotePlaylist { service: String, uri: String, list_id: String },
    JoinRoom { code: String },
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    Onboarding {
        step: usize,
    },
    NameDialog {
        title: String,
        action: String,
        text: String,
        mode: NameDialogMode,
        just_opened: bool,
    },
    PlaylistPicker {
        tracks: Vec<Track>,
    },
    TagEditor {
        track: Track,
        title: String,
        artist: String,
        album: String,
        album_artist: String,
        genre: String,
        year: String,
        track_no: String,
        just_opened: bool,
    },
    Confirm {
        title: String,
        text: String,
        action: String,
        on_confirm: ConfirmAction,
    },
    TrustSkin {
        skin: SkinInfo,
    },
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub text: String,
    pub kind: String, // "info", "error" or "success"
    pub created: Instant,
}

impl ToastItem {
    /// errors get longer to read
    pub fn ttl(&self) -> f32 {
        if self.kind == "error" { 6.0 } else { 3.5 }
    }
}

#[derive(Debug, Clone)]
pub enum UiAction {
    Navigate(Page),
    Back,
    ShowLyrics,
    ToggleFullScreen,
    SetQueueOpen(bool),
    SetNowTab(String),
    Toast { text: String, kind: String },
    OpenTrackMenu { track: Track, context: TrackContext, pos: Pos2 },
    OpenPlaylistMenu { target: PlaylistMenuTarget, pos: Pos2 },
    OpenTransportExtras { pos: Pos2 },
    OpenLibrarySort { pos: Pos2 },
    OpenLibraryTypes { pos: Pos2 },
    OpenPlaylistPicker(Vec<Track>),
    OpenNewPlaylist(Vec<Track>),
    OpenRenamePlaylist { id: i64, current_name: String },
    OpenTagEditor(Track),
    OpenConfirm { title: String, text: String, action: String, on_confirm: ConfirmAction },
    PickFiles,
    PickFolder,
    PickDownloadFolder,
    ImportPlaylistFile,
    ExportPlaylist { id: i64, name: String, format: String },
    PickListImage(String),
    ImportLink(String),
    RequestSkin(String),
    SetPip(bool),
    MinimizeWindow,
    QuitApp,
    FindDuplicates(i64),
    OpenUrl(String),
    OpenPath(String),
    CopyText(String),
    PlayList { tracks: Vec<Track>, index: Option<usize>, list_id: String },
    PlayTracks { tracks: Vec<Track>, start: usize },
    PlayNext(Track),
    Enqueue(Track),
}

pub struct UiState {
    pub history: Vec<Page>,
    pub karaoke: bool,
    pub was_fullscreen: bool,
    pub fullscreen: bool,
    pub controls_hidden: bool,
    pub last_pointer: Pos2,
    pub last_pointer_move: Instant,
    pub queue_open: bool,
    pub now_tab: String,
    /// goes up on every page change
    pub nav_serial: u32,
    pub nav_push: bool,
    pub menu_opened_at: f64,
    pub menu_keys: Vec<eframe::egui::Key>,

    pub toasts: Vec<ToastItem>,
    pub menu: Option<ActiveMenu>,
    pub modal: Option<ActiveModal>,
    /// waits until no other dialog is open
    pub asked_to_join: Option<String>,

    pub search_text: String,
    pub search_tab: String,
    pub search_debounce_at: Option<Instant>,
    pub search_preview: Option<Track>,
    pub search_inspecting: bool,
    pub search_focus_requested: bool,

    pub library_filter: String,

    pub list_active_key: String,
    pub list_remote_tracks: Vec<Track>,
    pub list_remote_loading: bool,
    pub list_remote_name: String,
    pub list_flagged_dupes: Vec<i32>,
    pub list_add_more_query: String,
    pub list_add_more_debounce: Option<Instant>,
    pub list_suggested: Vec<Track>,

    pub home_pending_yt_list: Option<String>,

    pub queue_suggested: Vec<Track>,
    pub queue_suggest_at: Option<Instant>,

    pub settings_skins_expanded: bool,
    pub ytmusic_paste_open: bool,
    pub ytmusic_paste: String,
    pub settings_room_code: String,

    pub normal_window_size: Vec2,
    pub normal_maximized: bool,
    /// the size asked for and the wrong one seen last
    pub size_again: Option<(Vec2, Vec2)>,
    pub maximize_next: bool,
    pub sized_at: f64,
    pub pip: bool,
    pub disc_rotation: f32,
    pub retro_marquee_offset: f32,

    pub snow_window: SnowSim,
    pub snow_vis_now: SnowSim,
    pub snow_vis_bar: SnowSim,
    pub snow_vis_karaoke: SnowSim,
    pub snow_mesh: SnowMesh,

    pub art_tint_now: ArtTint,
    pub art_tint_list: ArtTint,

    pub actions: Vec<UiAction>,
}

impl Default for UiState {
    fn default() -> Self {
        let (normal_window_size, normal_maximized) = crate::desktop::start_size();
        let mut snow_vis_now = SnowSim::default();
        snow_vis_now.amount = 0.0;
        snow_vis_now.set_depth(0.0);

        let mut snow_vis_bar = SnowSim::default();
        snow_vis_bar.amount = 0.0;
        snow_vis_bar.set_depth(0.0);

        let mut snow_vis_karaoke = SnowSim::default();
        snow_vis_karaoke.amount = 0.0;
        snow_vis_karaoke.set_depth(0.0);

        Self {
            history: vec![Page::Home],
            karaoke: false,
            was_fullscreen: false,
            fullscreen: false,
            controls_hidden: false,
            last_pointer: Pos2::new(-1.0, -1.0),
            last_pointer_move: Instant::now(),
            queue_open: false,
            now_tab: "lyrics".to_string(),
            nav_serial: 0,
            nav_push: true,
            menu_opened_at: 0.0,
            menu_keys: Vec::new(),
            toasts: Vec::new(),
            menu: None,
            modal: None,
            asked_to_join: None,
            search_text: String::new(),
            search_tab: "all".to_string(),
            search_debounce_at: None,
            search_preview: None,
            search_inspecting: false,
            search_focus_requested: false,
            library_filter: String::new(),
            list_active_key: String::new(),
            list_remote_tracks: Vec::new(),
            list_remote_loading: false,
            list_remote_name: String::new(),
            list_flagged_dupes: Vec::new(),
            list_add_more_query: String::new(),
            list_add_more_debounce: None,
            list_suggested: Vec::new(),
            home_pending_yt_list: None,
            queue_suggested: Vec::new(),
            queue_suggest_at: None,
            settings_skins_expanded: false,
            ytmusic_paste_open: false,
            ytmusic_paste: String::new(),
            settings_room_code: String::new(),
            normal_window_size,
            normal_maximized,
            size_again: None,
            maximize_next: false,
            sized_at: -1.0,
            pip: false,
            disc_rotation: 0.0,
            retro_marquee_offset: 0.0,
            snow_window: SnowSim::default(),
            snow_vis_now,
            snow_vis_bar,
            snow_vis_karaoke,
            snow_mesh: SnowMesh::default(),
            art_tint_now: ArtTint::new(crate::theme::Theme::default().primary),
            art_tint_list: ArtTint::new(crate::theme::Theme::default().primary),
            actions: Vec::new(),
        }
    }
}

impl UiState {
    pub fn current_page(&self) -> &Page {
        self.history.last().unwrap_or(&Page::Home)
    }

    pub fn is_now_playing(&self) -> bool {
        matches!(self.current_page(), Page::NowPlaying)
    }

    pub fn can_go_back(&self) -> bool {
        self.history.len() > 1
    }

    pub fn navigate(&mut self, page: Page) {
        if let Some(top) = self.history.last() {
            let is_search_with_query = matches!(&page, Page::Search { query } if !query.is_empty());
            if top == &page && !is_search_with_query {
                return;
            }
        }
        if self.history.len() >= 12 {
            self.history.clear();
        }
        self.history.push(page);
        self.nav_serial += 1;
        self.nav_push = true;
    }

    pub fn back(&mut self) {
        if self.history.len() > 1 {
            self.history.pop();
            self.nav_serial += 1;
            self.nav_push = false;
        }
    }

    pub fn push(&mut self, action: UiAction) {
        self.actions.push(action);
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: &str) {
        self.toasts.push(ToastItem {
            text: text.into(),
            kind: kind.to_string(),
            created: Instant::now(),
        });
    }

    pub fn prune_toasts(&mut self) {
        let now = Instant::now();
        self.toasts.retain(|t| now.duration_since(t.created).as_secs_f32() < t.ttl());
    }
}
