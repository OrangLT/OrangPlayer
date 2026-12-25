use crate::assets::Assets;
use crate::state::{ActiveMenu, ActiveModal, ListKind, NameDialogMode, Page, UiAction, UiState};
use crate::theme::{self, Theme};
use crate::video::VideoRenderer;
use crate::{desktop, dialogs, menus, pages, skin, views, widgets};
use eframe::egui::{self, pos2, vec2, CursorIcon, Id, Key, LayerId, Modifiers, Order, PointerButton, Rect, Stroke, StrokeKind};
use orang_core::control::WindowCommand;
use orang_core::hub::{AppCore, ToastKind, UiNotification};
use orang_core::player::PlayerSnapshot;
use orang_core::tracks::{self, Track};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const BAR_H: f32 = 96.0;
const SIDEBAR_W: f32 = 232.0;

pub struct Ctx<'a> {
    pub core: &'a AppCore,
    pub ui: &'a mut UiState,
    pub theme: &'a Theme,
    pub assets: &'a mut Assets,
    pub snap: &'a PlayerSnapshot,
    pub video: &'a mut VideoRenderer,
    pub frame: &'a mut eframe::Frame,
    /// seconds since the app started
    pub time: f64,
}

enum Picked {
    Files { tracks: Vec<Track>, play: bool, empty: &'static str },
    Folder(PathBuf),
    DownloadFolder(PathBuf),
    Import(i64),
    Export { id: i64, path: PathBuf },
    Image { list: String, path: PathBuf },
}

pub struct OrangApp {
    core: AppCore,
    ui: UiState,
    theme: Theme,
    assets: Assets,
    video: VideoRenderer,
    start: Instant,
    picked_tx: mpsc::Sender<Picked>,
    picked_rx: mpsc::Receiver<Picked>,
    prev_karaoke: bool,
    prev_video_full: bool,
    last_title: String,
    last_ui: Instant,
    drawn: Instant,
    drawn_by_cpu: bool,
    #[cfg(target_os = "linux")]
    idle: Option<crate::linux::idle::Idle>,
    last_min_size: (f32, f32),
    last_nav_serial: u32,
    fling: crate::fling::Fling,
    nav_started: f64,
    test_seek: Option<f64>,
    quit_after: Option<f64>,
    shot_done: Arc<AtomicBool>,
    shot_requested: bool,
    #[cfg(windows)]
    win: crate::win::Window,
}

fn title_of(t: &Track) -> String {
    if !t.title.is_empty() {
        t.title.clone()
    } else if !t.path.is_empty() {
        t.path.rsplit(['/', '\\']).next().unwrap_or("Unknown").to_string()
    } else {
        "Unknown".into()
    }
}

impl OrangApp {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Vec<String>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        crate::assets::install_fonts(&cc.egui_ctx);
        let core = AppCore::new()?;
        let ctx = cc.egui_ctx.clone();
        core.set_repaint_callback(Arc::new(move || ctx.request_repaint()));
        let _ = orang_core::control::COVER_FILE.set(crate::assets::cover_disk_cache_path);
        core.start_instance_server();
        if !orang_core::ipc::queue_own_args(&args) {
            core.open_cli_args(&args);
        }
        #[cfg(windows)]
        let win = crate::win::Window::new(cc, &core);
        let video = VideoRenderer::from_player(cc, &core.player).unwrap_or_else(|e| {
            eprintln!("video output unavailable: {e}");
            VideoRenderer::new()
        });
        {
            // an untrusted skin never loads at startup
            let mut s = core.settings.lock().unwrap();
            if s.skin != "default" && !core.skins.trusted(&s.skin) {
                s.skin = "default".into();
                s.save();
            }
        }
        let theme = Theme::from_settings(&core.settings.lock().unwrap());
        crate::theme::apply_egui_visuals(&cc.egui_ctx, &theme);
        let mut ui = UiState::default();
        ui.art_tint_now = theme::ArtTint::new(theme.primary);
        ui.art_tint_list = theme::ArtTint::new(theme.primary);
        let test_seek = args.iter().find_map(|a| a.strip_prefix("--test-seek=")).and_then(|v| v.parse::<f64>().ok());
        let quit_after = args.iter().find_map(|a| a.strip_prefix("--quit-after=")).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0);
        let (picked_tx, picked_rx) = mpsc::channel();
        Ok(Self {
            core,
            ui,
            theme,
            assets: Assets::new(),
            video,
            start: Instant::now(),
            picked_tx,
            picked_rx,
            prev_karaoke: false,
            prev_video_full: false,
            last_title: String::new(),
            last_ui: Instant::now(),
            drawn: Instant::now(),
            drawn_by_cpu: cc.gl.as_deref().is_some_and(drawn_by_cpu),
            #[cfg(target_os = "linux")]
            idle: crate::linux::idle::Idle::new(cc),
            last_min_size: (0.0, 0.0),
            last_nav_serial: 0,
            fling: Default::default(),
            nav_started: -10.0,
            test_seek,
            quit_after,
            shot_done: Arc::new(AtomicBool::new(false)),
            shot_requested: false,
            #[cfg(windows)]
            win,
        })
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn handle_notification(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, n: UiNotification) {
        match n {
            UiNotification::Toast { text, kind } => {
                let k = if matches!(kind, ToastKind::Error) { "error" } else { "info" };
                self.ui.toast(text, k);
            }
            UiNotification::NavigateToPlaylist(id) => self.ui.navigate(Page::List(ListKind::Playlist { id })),
            UiNotification::LinkInspected { url, track } => {
                if url == self.ui.search_text.trim() {
                    self.ui.search_preview = track;
                    self.ui.search_inspecting = false;
                }
            }
            UiNotification::RemotePlaylistLoaded { service, id, name, tracks } => {
                if self.ui.home_pending_yt_list.as_deref() == Some(id.as_str()) && service == "youtube" {
                    self.ui.home_pending_yt_list = None;
                    self.core.play_list(tracks.clone(), None, &format!("youtube:{id}"));
                }
                if let Page::List(kind) = self.ui.current_page() {
                    let (svc, uri) = match kind {
                        ListKind::Spotify { uri, .. } => ("spotify", uri.as_str()),
                        ListKind::YouTube { uri, .. } => ("youtube", uri.as_str()),
                        _ => ("", ""),
                    };
                    if svc == service && uri == id {
                        self.ui.list_remote_tracks = tracks;
                        if !name.is_empty() {
                            self.ui.list_remote_name = name;
                        }
                        self.ui.list_remote_loading = false;
                    }
                }
            }
            UiNotification::RemotePlaylistFailed { service, id, error } => {
                if self.ui.home_pending_yt_list.as_deref() == Some(id.as_str()) && service == "youtube" {
                    self.ui.home_pending_yt_list = None;
                    self.ui.toast(format!("Couldn't play that: {error}"), "error");
                }
                if let Page::List(kind) = self.ui.current_page() {
                    let uri = match kind {
                        ListKind::Spotify { uri, .. } | ListKind::YouTube { uri, .. } => uri.as_str(),
                        _ => "",
                    };
                    if kind.remote_service() == Some(service.as_str()) && uri == id {
                        self.ui.list_remote_loading = false;
                        self.ui.toast(format!("Couldn't open that playlist: {error}"), "error");
                    }
                }
            }
            UiNotification::Suggested { tag, tracks } => {
                if tag == "queue" {
                    self.ui.queue_suggested = tracks.into_iter().take(10).collect();
                } else if tag.starts_with("list:") {
                    self.ui.list_suggested = tracks;
                }
            }
            UiNotification::TrackChanged(_) | UiNotification::VideoFrameReady => {}
            UiNotification::RaiseWindow => desktop::show(ctx),
            UiNotification::Window(w) => self.window_command(ctx, frame, w),
            UiNotification::AskToJoin(code) => {
                if self.core.together.snapshot().room != code {
                    self.ui.asked_to_join = Some(code);
                }
            }
            UiNotification::QuitApp => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn window_command(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, w: WindowCommand) {
        let skin = self.core.settings.lock().unwrap().skin.clone();
        let snap = self.core.player.snapshot();
        match w {
            WindowCommand::Show => desktop::show(ctx),
            WindowCommand::Hide => desktop::hide(ctx),
            WindowCommand::Toggle => desktop::toggle(ctx),
            WindowCommand::Mini => {
                desktop::bring();
                let next = if skin == "mini" && !self.ui.pip { "default" } else { "mini" };
                self.handle_action(ctx, frame, &snap, UiAction::RequestSkin(next.into()));
            }
            WindowCommand::Pip => {
                desktop::bring();
                self.handle_action(ctx, frame, &snap, UiAction::SetPip(!self.ui.pip));
            }
            WindowCommand::Fullscreen => {
                desktop::bring();
                self.handle_action(ctx, frame, &snap, UiAction::ToggleFullScreen);
            }
            WindowCommand::Search(query) => {
                if skin != "default" || self.ui.pip {
                    self.handle_action(ctx, frame, &snap, UiAction::RequestSkin("default".into()));
                }
                self.ui.karaoke = false;
                self.ui.navigate(Page::Search { query });
                self.ui.search_focus_requested = true;
                desktop::show(ctx);
            }
        }
    }

    /// runs while the window is hidden too
    fn follow_track(&mut self, ctx: &egui::Context, snap: &PlayerSnapshot, skin: &str) {
        let title = match snap.track.as_ref().filter(|t| !t.source.is_empty()) {
            _ if self.ui.pip => "OrangPlayer video".into(),
            _ if skin == "mini" => "OrangPlayer mini".into(),
            Some(t) if t.artist.is_empty() => format!("{} - OrangPlayer", title_of(t)),
            Some(t) => format!("{} - {} - OrangPlayer", title_of(t), t.artist),
            None => "OrangPlayer".to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        let src = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
        let _ = self.assets.images.art_tint(ctx, &src);
    }

    fn pick(&self, ctx: &egui::Context, job: impl FnOnce() -> Option<Picked> + Send + 'static) {
        let tx = self.picked_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Some(p) = job() {
                let _ = tx.send(p);
            }
            ctx.request_repaint();
        });
    }

    fn handle_picked(&mut self, p: Picked) {
        match p {
            Picked::Files { tracks, play, empty } => {
                if tracks.is_empty() && !empty.is_empty() {
                    self.ui.toast(empty, "error");
                }
                self.core.add_tracks(tracks, play);
            }
            Picked::Folder(p) => self.core.library.add_folder(&p.to_string_lossy()),
            Picked::DownloadFolder(p) => self.core.set_download_folder(&p.to_string_lossy()),
            Picked::Import(id) => {
                if id < 0 {
                    self.ui.toast("Nothing playable in that file", "error");
                } else {
                    self.ui.navigate(Page::List(ListKind::Playlist { id }));
                }
            }
            Picked::Export { id, path } => {
                if self.core.library.export_playlist(id, &path.to_string_lossy()) {
                    self.ui.toast("Exported", "info");
                } else {
                    self.ui.toast("Couldn't write that file", "error");
                }
            }
            Picked::Image { list, path } => {
                if !self.core.library.set_list_image(&list, &path.to_string_lossy()) {
                    self.ui.toast("Couldn't read that image", "error");
                }
            }
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.ui.fullscreen = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    fn handle_action(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, snap: &PlayerSnapshot, a: UiAction) {
        let now = self.now();
        match a {
            UiAction::Navigate(p) => self.ui.navigate(p),
            UiAction::Back => self.ui.back(),
            UiAction::ShowLyrics => {
                self.ui.now_tab = "lyrics".into();
                if !self.ui.is_now_playing() {
                    self.ui.navigate(Page::NowPlaying);
                }
            }
            UiAction::ToggleFullScreen => {
                let on = !self.ui.fullscreen;
                self.set_fullscreen(ctx, on);
            }
            UiAction::SetQueueOpen(b) => self.ui.queue_open = b,
            UiAction::SetNowTab(t) => self.ui.now_tab = t,
            UiAction::Toast { text, kind } => self.ui.toast(text, &kind),
            UiAction::OpenTrackMenu { track, context, pos } => {
                self.ui.menu = Some(ActiveMenu::Track { track, context, pos });
                self.ui.menu_opened_at = now;
            }
            UiAction::OpenPlaylistMenu { target, pos } => {
                self.ui.menu = Some(ActiveMenu::Playlist { target, pos });
                self.ui.menu_opened_at = now;
            }
            UiAction::OpenTransportExtras { pos } => {
                self.ui.menu = Some(ActiveMenu::TransportExtras { pos });
                self.ui.menu_opened_at = now;
            }
            UiAction::OpenLibrarySort { pos } => {
                self.ui.menu = Some(ActiveMenu::LibrarySort { pos });
                self.ui.menu_opened_at = now;
            }
            UiAction::OpenLibraryTypes { pos } => {
                self.ui.menu = Some(ActiveMenu::LibraryTypes { pos });
                self.ui.menu_opened_at = now;
            }
            UiAction::OpenPlaylistPicker(tracks) => self.ui.modal = Some(ActiveModal::PlaylistPicker { tracks }),
            UiAction::OpenNewPlaylist(tracks) => {
                self.ui.modal = Some(ActiveModal::NameDialog {
                    title: "New playlist".into(),
                    action: "Create".into(),
                    text: String::new(),
                    mode: NameDialogMode::Create(tracks),
                    just_opened: true,
                })
            }
            UiAction::OpenRenamePlaylist { id, current_name } => {
                self.ui.modal = Some(ActiveModal::NameDialog {
                    title: "Rename playlist".into(),
                    action: "Save".into(),
                    text: current_name,
                    mode: NameDialogMode::Rename(id),
                    just_opened: true,
                })
            }
            UiAction::OpenTagEditor(t) => {
                let s = |v: i32| if v == 0 { String::new() } else { v.to_string() };
                self.ui.modal = Some(ActiveModal::TagEditor {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    album_artist: t.album_artist.clone(),
                    genre: t.genre.clone(),
                    year: s(t.year),
                    track_no: s(t.track_no),
                    track: t,
                    just_opened: true,
                })
            }
            UiAction::OpenConfirm { title, text, action, on_confirm } => {
                self.ui.modal = Some(ActiveModal::Confirm { title, text, action, on_confirm })
            }
            UiAction::PickFiles => self.pick(ctx, || {
                rfd::FileDialog::new()
                    .set_title("Open files")
                    .add_filter(
                        "Media and playlists",
                        &["mp3", "flac", "ogg", "opus", "m4a", "aac", "wav", "wv", "ape", "aiff", "mka", "mp4", "mkv", "webm", "avi", "mov", "m3u", "m3u8", "pls"],
                    )
                    .add_filter("All files", &["*"])
                    .pick_files()
                    .map(|paths| Picked::Files { tracks: paths.iter().flat_map(|p| tracks::open(&p.to_string_lossy())).collect(), play: true, empty: "" })
            }),
            UiAction::PickFolder => self.pick(ctx, || rfd::FileDialog::new().set_title("Add a music folder").pick_folder().map(Picked::Folder)),
            UiAction::PickDownloadFolder => {
                self.pick(ctx, || rfd::FileDialog::new().set_title("Folder for downloads").pick_folder().map(Picked::DownloadFolder))
            }
            UiAction::ImportPlaylistFile => {
                let library = self.core.library.clone();
                self.pick(ctx, move || {
                rfd::FileDialog::new()
                    .set_title("Import a playlist")
                    .add_filter("Playlists", &["m3u", "m3u8", "pls", "json"])
                    .pick_file()
                    .map(|p| Picked::Import(library.import_playlist_file(&p.to_string_lossy())))
                })
            }
            UiAction::ExportPlaylist { id, name, format } => self.pick(ctx, move || {
                let label = if format == "json" { "OrangPlayer playlist" } else { "M3U8 playlist" };
                rfd::FileDialog::new()
                    .add_filter(label, &[format.as_str()])
                    .set_directory(orang_core::paths::music_dir())
                    .set_file_name(format!("{name}.{format}"))
                    .save_file()
                    .map(|mut path| {
                        if path.extension().is_none() {
                            path.set_extension(&format);
                        }
                        Picked::Export { id, path }
                    })
            }),
            UiAction::PickListImage(list) => self.pick(ctx, move || {
                rfd::FileDialog::new()
                    .set_title("Choose a playlist image")
                    .add_filter("Images", &["jpg", "jpeg", "png", "webp", "gif", "bmp"])
                    .pick_file()
                    .map(|path| Picked::Image { list, path })
            }),
            UiAction::ImportLink(u) => self.core.import_link(&u),
            UiAction::RequestSkin(id) => {
                let mut cx = Ctx {
                    core: &self.core,
                    ui: &mut self.ui,
                    theme: &self.theme,
                    assets: &mut self.assets,
                    snap,
                    video: &mut self.video,
                    frame,
                    time: now,
                };
                skin::apply(ctx, &mut cx, &id);
            }
            UiAction::SetPip(on) => {
                let mut cx = Ctx {
                    core: &self.core,
                    ui: &mut self.ui,
                    theme: &self.theme,
                    assets: &mut self.assets,
                    snap,
                    video: &mut self.video,
                    frame,
                    time: now,
                };
                skin::set_pip(ctx, &mut cx, on);
            }
            UiAction::MinimizeWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            UiAction::QuitApp => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            UiAction::FindDuplicates(id) => {
                let flagged = self.core.library.duplicates(id);
                let n = flagged.len();
                self.ui.list_flagged_dupes = flagged;
                if n > 0 {
                    self.ui.toast(format!("{n} {} marked", if n == 1 { "duplicate" } else { "duplicates" }), "info");
                } else {
                    self.ui.toast("No duplicates", "info");
                }
            }
            UiAction::OpenUrl(u) => {
                crate::widgets::open_link(&u);
            }
            UiAction::OpenPath(p) => {
                crate::widgets::open_link(&p);
            }
            UiAction::CopyText(t) => ctx.copy_text(t),
            UiAction::PlayList { tracks, index, list_id } => self.core.play_list(tracks, index, &list_id),
            UiAction::PlayTracks { tracks, start } => self.core.player.play_tracks(tracks, start, "", None),
            UiAction::PlayNext(t) => self.core.player.play_next(t),
            UiAction::Enqueue(t) => self.core.player.enqueue(t),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, snap: &PlayerSnapshot) {
        let modal = self.ui.modal.is_some();
        let typing = ctx.text_edit_focused();
        // an open menu takes the arrows for itself
        let playback = !modal && self.ui.menu.is_none() && !ctx.egui_wants_keyboard_input();
        let np = self.ui.is_now_playing();
        let mut acts: Vec<UiAction> = Vec::new();
        let mut esc = false;
        let mut key = None;
        let mut skip = 0;
        ctx.input_mut(|i| {
            if !modal && (i.consume_key(Modifiers::CTRL, Key::K) || i.consume_key(Modifiers::CTRL, Key::F)) {
                acts.push(UiAction::Navigate(Page::Search { query: String::new() }));
                key = Some("search");
            }
            if i.consume_key(Modifiers::CTRL, Key::O) {
                acts.push(UiAction::PickFiles);
            }
            if i.consume_key(Modifiers::CTRL, Key::L) {
                acts.push(if np && self.ui.now_tab == "lyrics" { UiAction::Back } else { UiAction::ShowLyrics });
            }
            if i.consume_key(Modifiers::CTRL, Key::U) {
                if np {
                    acts.push(UiAction::SetNowTab("queue".into()));
                } else {
                    acts.push(UiAction::SetQueueOpen(!self.ui.queue_open));
                }
            }
            if i.consume_key(Modifiers::CTRL, Key::Q) {
                acts.push(UiAction::QuitApp);
            }
            if i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
                acts.push(UiAction::Back);
            }
            // a text field keeps these for moving by word
            if !typing && i.consume_key(Modifiers::CTRL, Key::ArrowRight) {
                skip = 1;
            }
            if !typing && i.consume_key(Modifiers::CTRL, Key::ArrowLeft) {
                skip = -1;
            }
            if playback {
                for (k, name) in [
                    (Key::Space, "space"),
                    (Key::ArrowRight, "right"),
                    (Key::ArrowLeft, "left"),
                    (Key::ArrowUp, "up"),
                    (Key::ArrowDown, "down"),
                    (Key::M, "m"),
                    (Key::L, "l"),
                    (Key::F, "f"),
                ] {
                    if i.consume_key(Modifiers::NONE, k) {
                        key = Some(name);
                    }
                }
            }
            if self.ui.menu.is_some() {
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    self.ui.menu = None;
                }
            } else if !modal && i.consume_key(Modifiers::NONE, Key::Escape) {
                esc = true;
            }
        });
        if key == Some("search") {
            self.ui.search_focus_requested = true;
        }
        let p = &self.core.player;
        // egui is locked inside input_mut and the player wakes egui
        match skip {
            1 => p.next(),
            -1 => p.previous(),
            _ => {}
        }
        match key {
            Some("space") => p.toggle_pause(),
            Some("right") => p.seek(snap.position + 5.0),
            Some("left") => p.seek(snap.position - 5.0),
            Some("up") => p.set_volume(snap.volume + 5.0),
            Some("down") => p.set_volume(snap.volume - 5.0),
            Some("m") => p.set_muted(!snap.muted),
            Some("l") => {
                if let Some(t) = snap.track.as_ref().filter(|t| !t.source.is_empty()) {
                    self.core.library.set_liked(t, !self.core.library.is_liked(&t.key()));
                }
            }
            Some("f") => acts.push(UiAction::ToggleFullScreen),
            _ => {}
        }
        if esc {
            if self.ui.karaoke {
                self.ui.karaoke = false;
            } else if self.ui.fullscreen {
                self.set_fullscreen(ctx, false);
            } else if self.ui.queue_open && !np {
                self.ui.queue_open = false;
            } else if np {
                acts.push(UiAction::Back);
            }
        }
        self.ui.actions.extend(acts);
    }
}

/// files come one per line, links can share a line
fn pasted_items(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .flat_map(|l| if l.contains("://") { l.split_whitespace().map(str::to_owned).collect() } else { vec![l.to_owned()] })
        .collect()
}

fn draw_toasts(ctx: &egui::Context, cx: &mut Ctx, full: Rect, bottom_margin: f32) {
    if cx.ui.toasts.is_empty() {
        return;
    }
    let th = cx.theme;
    let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("toasts")));
    let mut y = full.bottom() - bottom_margin;
    let normal = th.normal_secs();
    let mut anim = false;
    let mut items = Vec::new();
    for t in &cx.ui.toasts {
        let galley = painter.layout(t.text.clone(), theme::font_regular(theme::TEXT), th.ink, 506.0);
        let mark = match t.kind.as_str() {
            "error" => Some(("circle-alert", th.danger)),
            "success" => Some(("check", th.success)),
            _ => None,
        };
        let w = galley.size().x.ceil() + if mark.is_some() { 54.0 } else { 32.0 };
        let h = (galley.size().y + 20.0).max(40.0);
        items.push((galley, w, h, mark, t.created.elapsed().as_secs_f32(), t.ttl()));
    }
    for (galley, w, h, mark, age, ttl) in items.into_iter().rev() {
        let op = if normal <= 0.0 { 1.0 } else { (age.min(ttl - age) / normal).clamp(0.0, 1.0) };
        if op < 1.0 {
            anim = true;
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32((ttl - normal - age).max(0.0)));
        }
        let rect = Rect::from_min_size(pos2(full.center().x - w / 2.0, y - h), vec2(w, h));
        let cr = th.corner_radius_large();
        painter.rect_filled(rect, cr, theme::alpha(th.surface4, op));
        painter.rect_stroke(rect, cr, Stroke::new(1.0, theme::alpha(th.border_strong, op)), StrokeKind::Inside);
        if let Some((icon, color)) = mark {
            let r = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(16.0, 16.0));
            widgets::draw_icon_painter(&painter, ctx, cx.assets, r, icon, theme::alpha(color, op));
        }
        let pos = pos2(rect.right() - 16.0 - galley.size().x, rect.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, theme::alpha(th.ink, op));
        y -= h + 8.0;
    }
    if anim {
        ctx.request_repaint();
    }
}

/// without a graphics driver every frame costs a lot
fn drawn_by_cpu(gl: &eframe::glow::Context) -> bool {
    use eframe::glow::HasContext;
    let name = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) }.to_lowercase();
    ["basic render", "llvmpipe", "softpipe", "swiftshader", "gdi generic"].iter().any(|k| name.contains(k))
}

impl eframe::App for OrangApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let (id, trans) = {
            let s = self.core.settings.lock().unwrap();
            (s.skin.clone(), s.skin != "default")
        };
        if trans && self.core.skins.skin(&id).transparent {
            return [0.0; 4];
        }
        let c = self.theme.surface0;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let now = self.now();
        if self.fling.step(now, raw_input) {
            ctx.request_repaint();
        }
        if self.ui.menu.is_some() {
            raw_input.events.retain(|e| match e {
                egui::Event::Key { key, pressed: true, .. } if menus::is_menu_key(*key) => {
                    self.ui.menu_keys.push(*key);
                    false
                }
                _ => true,
            });
        }
    }

    /// runs while the window is hidden too, ui doesnt
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let events = self.core.poll_events();
        let hidden = self.last_ui.elapsed() > Duration::from_secs(1);
        if hidden && !events.is_empty() {
            let skin = self.core.settings.lock().unwrap().skin.clone();
            self.follow_track(ctx, &self.core.player.snapshot(), &skin);
        }
        for n in events {
            self.handle_notification(ctx, frame, n);
        }
        #[cfg(target_os = "linux")]
        if let Some(idle) = &mut self.idle {
            let p = &self.core.player;
            let on = !hidden && p.has_video() && !p.audio_only() && !p.paused() && !p.idle();
            idle.hold(on);
            if on {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let now = self.now();
        self.last_ui = Instant::now();
        while let Ok(p) = self.picked_rx.try_recv() {
            self.handle_picked(p);
        }
        self.assets.poll(&ctx);
        self.ui.prune_toasts();
        let snap = self.core.player.snapshot();

        let (mut new_theme, skin_id) = {
            let s = self.core.settings.lock().unwrap();
            let mut t = Theme::from_settings(&s);
            desktop::tint(&mut t, &s, &ctx);
            (t, s.skin.clone())
        };
        self.follow_track(&ctx, &snap, &skin_id);
        new_theme.art = self.theme.art;
        if new_theme != self.theme {
            theme::apply_egui_visuals(&ctx, &new_theme);
            self.theme = new_theme;
        }
        #[cfg(windows)]
        {
            self.win.title_bar(&self.theme);
            self.win.no_shadow(frame);
        }
        let art_src = snap.track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
        if let Some(sampled) = self.assets.images.art_tint(&ctx, &art_src) {
            self.ui.art_tint_now.set_sampled(&art_src, sampled, self.theme.primary, now, self.theme.reduce_motion);
        }
        let (art, animating) = self.ui.art_tint_now.update(self.theme.primary, now, self.theme.reduce_motion);
        self.theme.art = art;
        if animating {
            ctx.request_repaint();
        }

        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            self.ui.fullscreen = fs;
        }
        if self.ui.karaoke != self.prev_karaoke {
            self.prev_karaoke = self.ui.karaoke;
            if self.ui.karaoke {
                self.ui.was_fullscreen = self.ui.fullscreen;
                self.set_fullscreen(&ctx, true);
            } else if !self.ui.was_fullscreen {
                self.set_fullscreen(&ctx, false);
            }
        }
        let skin_info = (skin_id != "default").then(|| self.core.skins.skin(&skin_id));
        let min = match &skin_info {
            Some(s) => (if s.min_width > 0 { s.min_width as f32 } else { 200.0 }, if s.min_height > 0 { s.min_height as f32 } else { 80.0 }),
            None => (980.0, 600.0),
        };
        let min: (f32, f32) = desktop::min_size(min.into()).into();
        if min != self.last_min_size {
            if skin_info.is_none() && self.last_min_size == (0.0, 0.0) {
                // a window that isnt see through costs less and gets no blur
                ctx.send_viewport_cmd(egui::ViewportCommand::Transparent(false));
            }
            self.last_min_size = min;
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(vec2(min.0, min.1)));
        }
        if let Some(pos) = self.test_seek {
            if now > 0.6 {
                self.core.player.seek(pos);
                self.test_seek = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        // show the bar only while something scrolls, not on every hover
        let scrolling = ctx.input(|i| i.smooth_scroll_delta.y != 0.0);
        let bar = ctx.animate_bool_with_time(Id::unique("scroll_bars"), scrolling, self.theme.normal_secs());
        if ctx.global_style().spacing.scroll.active_handle_opacity != bar {
            ctx.all_styles_mut(|s| s.spacing.scroll.active_handle_opacity = bar);
        }

        self.shortcuts(&ctx, &snap);

        let dropped: Vec<String> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| Some(f.path().to_string_lossy().to_string())).collect());
        if !dropped.is_empty() {
            self.pick(&ctx, move || Some(Picked::Files { tracks: dropped.iter().flat_map(|p| tracks::open(p)).collect(), play: false, empty: "Nothing playable in that drop" }));
        }

        if self.ui.modal.is_none() && !ctx.text_edit_focused() {
            let pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None }));
            if let Some(text) = pasted {
                self.pick(&ctx, move || {
                    let tracks = pasted_items(&text).iter().flat_map(|p| tracks::open(p)).collect();
                    Some(Picked::Files { tracks, play: false, empty: "Copy a link or a file first, then paste it here" })
                });
            }
        }

        let full = root.max_rect();
        let is_mini = skin_id == "mini";
        let np = self.ui.is_now_playing();
        let video_full = self.ui.fullscreen && np && snap.has_video && !snap.audio_only && skin_info.is_none() && !self.ui.karaoke;
        if video_full != self.prev_video_full {
            self.prev_video_full = video_full;
            self.ui.controls_hidden = false;
            self.ui.last_pointer_move = Instant::now();
        }
        if video_full {
            let p = ctx.input(|i| i.pointer.hover_pos());
            if let Some(p) = p {
                if p != self.ui.last_pointer {
                    self.ui.last_pointer = p;
                    self.ui.controls_hidden = false;
                    self.ui.last_pointer_move = Instant::now();
                }
            }
            let bar_rect = Rect::from_min_max(pos2(full.left(), full.bottom() - BAR_H), full.max);
            let held = matches!(self.ui.menu, Some(ActiveMenu::TransportExtras { .. }))
                || (!self.ui.controls_hidden && p.is_some_and(|p| bar_rect.contains(p)));
            if held {
                self.ui.last_pointer_move = Instant::now();
            }
            if !self.ui.controls_hidden {
                let left = Duration::from_secs(3).saturating_sub(self.ui.last_pointer_move.elapsed());
                if left.is_zero() {
                    self.ui.controls_hidden = true;
                } else {
                    ctx.request_repaint_after(left);
                }
            }
        } else {
            self.ui.controls_hidden = false;
        }
        if video_full && self.ui.controls_hidden {
            ctx.set_cursor_icon(CursorIcon::None);
        }

        // these skins are always dark, light buttons would glare on them
        let on_dark = Theme { art: self.theme.art, reduce_motion: self.theme.reduce_motion, ..Theme::from_preset("orang-dark") };
        let dark_skin = !self.theme.dark && matches!(skin_id.as_str(), "classic" | "disc");
        let mut cx = Ctx {
            core: &self.core,
            ui: &mut self.ui,
            theme: if dark_skin { &on_dark } else { &self.theme },
            assets: &mut self.assets,
            snap: &snap,
            video: &mut self.video,
            frame: &mut *frame,
            time: now,
        };
        let th = cx.theme;
        let normal = th.normal_secs();

        let pip = cx.ui.pip;
        if pip {
            views::pip::show(root, &mut cx);
        }
        let shown_skin = pip || skin::show(root, &mut cx);
        let tile = !shown_skin && !cx.ui.karaoke && views::tile::fits(full.size());
        let skinned = shown_skin || is_mini || tile;
        if shown_skin {
        } else if is_mini {
            views::mini::show(root, &mut cx);
        } else if tile {
            views::tile::show(root, &mut cx);
        } else {
            let sidebar_t = ctx.animate_bool_with_time_and_easing(Id::unique("sidebar_hidden"), np, normal, theme::ease_out_cubic);
            let rail = full.width() < views::transport::NARROW;
            let full_w = if rail { views::tile::RAIL_W } else { SIDEBAR_W };
            let side_w = full_w * (1.0 - sidebar_t);
            let body_bottom = if video_full { full.bottom() } else { full.bottom() - BAR_H };
            let body = Rect::from_min_max(full.min, pos2(full.max.x, body_bottom));
            let content = Rect::from_min_max(pos2(body.left() + side_w, body.top()), body.max);

            if side_w > 0.0 {
                let side = Rect::from_min_size(body.min, vec2(full_w, body.height()));
                root.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
                    ui.set_clip_rect(Rect::from_min_size(body.min, vec2(side_w, body.height())));
                    if rail { views::tile::rail(ui, &mut cx) } else { views::sidebar::show(ui, &mut cx) }
                });
            }

            let painter = root.painter_at(content);
            painter.rect_filled(content, 0.0, th.surface2);
            let wash = (if th.dark { 0.20 } else { 0.14 }) * if cx.ui.art_tint_now.found() { 1.0 } else { 0.4 };
            let wash_rect = Rect::from_min_size(content.min, vec2(content.width(), 380.0f32.min(content.height())));
            widgets::draw_vertical_gradient(&painter, wash_rect, theme::alpha(th.art, wash), theme::alpha(th.art, 0.0), 0.0);

            if cx.ui.nav_serial != self.last_nav_serial {
                self.last_nav_serial = cx.ui.nav_serial;
                self.nav_started = now;
            }
            let t = if normal <= 0.0 { 1.0 } else { (((now - self.nav_started) as f32) / normal).clamp(0.0, 1.0) };
            let dy = if cx.ui.nav_push { 8.0 * (1.0 - theme::ease_out_cubic(t)) } else { 0.0 };
            if t < 1.0 {
                ctx.request_repaint();
            }
            let page_rect = content.translate(vec2(0.0, dy));
            let page = cx.ui.current_page().clone();
            root.scope_builder(egui::UiBuilder::new().max_rect(page_rect), |ui| {
                ui.set_clip_rect(content);
                // never fully empty, a slow frame would show a blank page
                ui.multiply_opacity(0.5 + 0.5 * t);
                match page {
                    Page::Home => pages::home::show(ui, &mut cx),
                    Page::Search { query } => pages::search::show(ui, &mut cx, &query),
                    Page::Library { tab } => pages::library::show(ui, &mut cx, &tab),
                    Page::List(kind) => pages::tracklist::show(ui, &mut cx, &kind),
                    Page::NowPlaying => pages::now_playing::show(ui, &mut cx),
                    Page::Settings => pages::settings::show(ui, &mut cx),
                }
            });

            if cx.ui.can_go_back() && !np {
                let r = Rect::from_min_size(content.min + vec2(6.0, 6.0), vec2(34.0, 34.0));
                root.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                    ui.painter().circle_filled(r.center(), 17.0, theme::alpha(th.surface2, 0.85));
                    if widgets::icon_button(ui, cx.assets, th, "chevron-left", 18.0, None, false, "Back (Alt+Left)", true).clicked() {
                        cx.ui.push(UiAction::Back);
                    }
                });
            }
            if ctx.input(|i| i.pointer.button_clicked(PointerButton::Extra1)) {
                cx.ui.push(UiAction::Back);
            }

            if !np {
                views::queue::show_panel(root, &mut cx);
            }

            let hide_t = ctx.animate_bool_with_time_and_easing(Id::unique("controls_hidden"), cx.ui.controls_hidden, normal, theme::ease_out_cubic);
            let bar = Rect::from_min_max(pos2(full.left(), full.bottom() - BAR_H), full.max).translate(vec2(0.0, BAR_H * hide_t));
            if hide_t < 1.0 {
                root.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| views::transport::show(ui, &mut cx));
            }

            if th.snowing() && !video_full && !cx.ui.controls_hidden {
                let area = Rect::from_min_max(full.min, pos2(full.max.x, full.bottom() - BAR_H));
                let dt = ctx.input(|i| i.stable_dt);
                let cursor = ctx.input(|i| i.pointer.hover_pos()).map(|p| (p.x - area.left(), p.y - area.top())).unwrap_or((-1e6, -1e6));
                let ui_state = &mut *cx.ui;
                let sim = &mut ui_state.snow_window;
                sim.amount = if th.heavy_snow { 2.5 } else { 1.0 };
                sim.calm = th.reduce_motion;
                sim.cursor = cursor;
                sim.set_size(area.width(), area.height());
                sim.update_frame(dt);
                sim.build_mesh(&mut ui_state.snow_mesh);
                widgets::draw_snow_mesh(&root.painter_at(area), area.min, &ui_state.snow_mesh);
                ctx.request_repaint();
            }

            if cx.ui.karaoke {
                if !th.dark {
                    cx.theme = &on_dark;
                }
                views::karaoke::show(root, &mut cx);
                cx.theme = th;
            }
        }

        let row_bars = ctx.data(|d| d.get_temp::<u64>(Id::unique("row_bars_pass"))) == Some(ctx.cumulative_pass_nr());
        cx.core.visualizer.hold("row-bars", row_bars);

        let margin = if skinned { 12.0 } else { BAR_H + 16.0 };
        draw_toasts(&ctx, &mut cx, full, margin);
        menus::show(&ctx, &mut cx);
        // a dialog has no room there, it waits for the full window
        if !(pip || is_mini || tile) {
            dialogs::show(&ctx, &mut cx);
        }

        // --quit-after=N prints the player state, for tests
        if let Some(secs) = self.quit_after {
            if now >= secs {
                let shot = std::env::var("ORANG_SCREENSHOT").unwrap_or_default();
                if !shot.is_empty() && !self.shot_requested {
                    self.shot_requested = true;
                    let done = self.shot_done.clone();
                    let shot = shot.clone();
                    ctx.request_screenshot(move |img| {
                        let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                        if let Some(buf) = image::RgbaImage::from_raw(img.resolution()[0] as u32, img.resolution()[1] as u32, rgba) {
                            let _ = buf.save(&shot);
                        }
                        done.store(true, Ordering::SeqCst);
                    });
                }
                if shot.is_empty() || self.shot_done.load(Ordering::SeqCst) {
                    let t = snap.track.clone().unwrap_or_default();
                    println!(
                        "title={} artist={} source={} position={:.1} duration={:.1} paused={} idle={} video={} canVideo={} volume={:.0}",
                        t.title, t.artist, t.source, snap.position, snap.duration, snap.paused as i32, snap.idle as i32, snap.has_video as i32, snap.can_video as i32, snap.volume
                    );
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    self.quit_after = None;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        let actions = std::mem::take(&mut self.ui.actions);
        for a in actions {
            self.handle_action(&ctx, frame, &snap, a);
        }

        // the rest of the pc and yt-dlp need the processor too
        let took = self.drawn.elapsed();
        if self.drawn_by_cpu && took < Duration::from_millis(150) && (!snap.has_video || snap.audio_only || snap.paused) {
            std::thread::sleep(took * 3);
        }
        self.drawn = Instant::now();
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "linux")]
        drop(self.idle.take());
        // mpv needs its render context gone while gl still works
        self.video.destroy(gl);
        self.core.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};
    use orang_core::{paths, player::PlayerHooks};
    use std::sync::Mutex;

    /// the whole app without a window
    struct Rig {
        app: OrangApp,
        ctx: egui::Context,
        frame: eframe::Frame,
        dir: PathBuf,
        _guard: paths::TestRootGuard,
    }

    impl Rig {
        fn new() -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("orang-app-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            let _guard = paths::lock_test_root(dir.clone());
            let ctx = egui::Context::default();
            let app = OrangApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()), Vec::new()).unwrap();
            {
                let mut s = app.core.settings.lock().unwrap();
                (s.onboarded, s.snow) = (true, false);
            }
            let mut rig = Self { app, ctx, frame: eframe::Frame::_new_kittest(), dir, _guard };
            assert!(rig.settles());
            rig
        }

        /// one frame, and how long until the next one is wanted
        fn step_with(&mut self, mut raw: RawInput) -> Duration {
            raw.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1360.0, 860.0)));
            raw.time = Some(self.app.now());
            let Self { app, ctx, frame, .. } = self;
            eframe::App::raw_input_hook(app, ctx, &mut raw);
            let mut out = ctx.run_ui(raw, |ui| {
                eframe::App::logic(app, &ui.ctx().clone(), frame);
                eframe::App::ui(app, ui, frame);
            });
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        }

        fn step(&mut self, events: Vec<Event>) -> Duration {
            self.step_with(RawInput { events, ..Default::default() })
        }

        /// false when it draws without end
        fn settles(&mut self) -> bool {
            let end = Instant::now() + Duration::from_secs(5);
            let mut calm = 0;
            while calm < 5 && Instant::now() < end {
                calm = if self.step(Vec::new()).is_zero() { 0 } else { calm + 1 };
                std::thread::sleep(Duration::from_millis(10));
            }
            calm == 5
        }

        fn button(&mut self, y: f32, pressed: bool) {
            let pos = pos2(600.0, y);
            self.step(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        fn drag(&mut self) {
            self.button(600.0, true);
            for y in [610.0, 640.0, 700.0, 730.0] {
                self.step(vec![Event::PointerMoved(pos2(600.0, y))]);
            }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.app.core.shutdown();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn song(source: &str, i: usize) -> Track {
        Track { source: source.into(), id: format!("s{i}"), title: format!("Song {i}"), ..Default::default() }
    }

    #[test]
    fn pasted_paths_keep_their_spaces() {
        assert_eq!(pasted_items("/music/My Song.mp3\n\n https://a.b/1 https://a.b/2 "), ["/music/My Song.mp3", "https://a.b/1", "https://a.b/2"]);
    }

    #[test]
    fn a_drag_ends_when_the_list_changes() {
        let mut rig = Rig::new();
        let songs: Vec<Track> = (0..40).map(|i| song("youtube", i)).collect();
        let library = rig.app.core.library.clone();
        let id = library.create_playlist("p", &songs);
        let order = || library.playlist_tracks(id).iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        let list = Page::List(ListKind::Playlist { id });
        rig.app.ui.navigate(list.clone());
        assert!(rig.settles());

        // a normal drag moves a song
        let mut want = order();
        rig.drag();
        assert!(rig.step(Vec::new()).is_zero(), "nothing is dragged");
        rig.button(730.0, false);
        assert!(rig.settles());
        assert_ne!(order(), want);

        for left in [39, 2] {
            rig.drag();
            assert!(rig.step(Vec::new()).is_zero(), "nothing is dragged");
            while order().len() > left {
                library.remove_from_playlist(id, 0);
            }
            want = order();
            assert!(rig.settles(), "still dragging with {left} left");
            rig.button(730.0, false);
            assert!(rig.settles());
            assert_eq!(order(), want);
            library.add_to_playlist(id, &songs);
            assert!(rig.settles());
        }

        rig.drag();
        rig.app.ui.navigate(Page::Home);
        rig.step(Vec::new());
        rig.button(730.0, false);
        rig.app.ui.navigate(list);
        assert!(rig.settles(), "still dragging after another page");
    }

    #[test]
    fn a_dropped_folder_is_not_read_by_the_window() {
        #[derive(Debug)]
        struct Dropped(PathBuf);
        impl egui::DroppedFile for Dropped {
            fn path(&self) -> &std::path::Path {
                &self.0
            }
            fn bytes(&self) -> Result<Vec<u8>, String> {
                Err(String::new())
            }
        }
        let mut rig = Rig::new();
        let music = rig.dir.join("big");
        std::fs::create_dir_all(&music).unwrap();
        for i in 0..3000 {
            std::fs::write(music.join(format!("{i}.mp3")), "x").unwrap();
        }
        rig.app.core.player.set_paused(true);
        rig.step_with(RawInput { dropped_files: vec![Arc::new(Dropped(music.clone()))], ..Default::default() });
        assert_eq!(rig.app.core.player.queue().len(), 0, "read before the frame ended");
        let end = Instant::now() + Duration::from_secs(20);
        while rig.app.core.player.queue().len() != 3000 {
            assert!(Instant::now() < end);
            rig.step(Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }

        rig.app.core.player.play_tracks(vec![song("youtube", 1)], 0, "", None);
        rig.app.core.open_cli_args(&[music.to_string_lossy().into_owned()]);
        assert_eq!(rig.app.core.player.queue().len(), 1, "read before the window opened");
        while rig.app.core.player.queue().len() != 3000 {
            assert!(Instant::now() < end + Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// wakes egui from another thread while the player switches songs, like mpv does
    struct Waking {
        ctx: egui::Context,
        woke: Arc<Mutex<Vec<bool>>>,
    }

    impl PlayerHooks for Waking {
        fn spotify_can_play(&self) -> bool {
            true
        }
        fn spotify_play(&self, _track: &Track, _start: f64, _paused: bool) {
            let (tx, rx) = mpsc::channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                ctx.request_repaint();
                let _ = tx.send(());
            });
            self.woke.lock().unwrap().push(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        }
    }

    #[test]
    fn ctrl_and_arrows_skip_without_a_freeze() {
        let mut rig = Rig::new();
        let woke = Arc::new(Mutex::new(Vec::new()));
        rig.app.core.player.set_hooks(Arc::new(Waking { ctx: rig.ctx.clone(), woke: woke.clone() }));
        rig.app.core.player.play_tracks((0..3).map(|i| song("spotify", i)).collect(), 0, "", Some(false));
        let press = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL | Modifiers::COMMAND };
        for (key, index) in [(Key::ArrowRight, 1), (Key::ArrowRight, 2), (Key::ArrowLeft, 1), (Key::ArrowLeft, 0)] {
            rig.step(vec![press(key)]);
            assert_eq!(rig.app.core.player.index(), index);
        }
        assert_eq!(*woke.lock().unwrap(), [true; 5]);
    }
}
