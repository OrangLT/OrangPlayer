use crate::discord::{DiscordEvent, DiscordService};
use crate::downloads::{DownloadEvent, DownloadsService};
use crate::ipc;
use crate::library::{Library, LibraryEvent};
use crate::lyrics::{LyricsEvent, LyricsService};
use crate::mpris::{self, MprisCommand, MprisService, MprisState};
use crate::paths;
use crate::player::{Player, PlayerEvent, PlayerHooks, PlayerSnapshot};
use crate::search::{SearchEvent, SearchService};
use crate::settings::AppSettings;
use crate::skins::{self, Skins};
use crate::spotify::{SpotifyEvent, SpotifyService};
use crate::together::{self, TogetherCommand, TogetherPlayerState, TogetherService};
use crate::tracks::{self, Track};
use crate::visualizer::Visualizer;
use crate::youtube::{YouTubeEvent, YouTubeService};
use rand::RngExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToastKind {
    Info,
    Error,
}

#[derive(Debug, Clone)]
pub enum UiNotification {
    Toast {
        text: String,
        kind: ToastKind,
    },
    NavigateToPlaylist(i64),
    LinkInspected {
        url: String,
        track: Option<Track>,
    },
    RemotePlaylistLoaded {
        service: String,
        id: String,
        name: String,
        tracks: Vec<Track>,
    },
    RemotePlaylistFailed {
        service: String,
        id: String,
        error: String,
    },
    Suggested {
        tag: String,
        tracks: Vec<Track>,
    },
    TrackChanged(Option<Track>),
    VideoFrameReady,
    RaiseWindow,
    /// the window asks before joining
    AskToJoin(String),
    Window(crate::control::WindowCommand),
    QuitApp,
}

pub type RepaintCallback = Arc<dyn Fn() + Send + Sync>;

const SLEEP_INTERVAL: Duration = Duration::from_secs(60);
const FADE_INTERVAL: Duration = Duration::from_millis(250);
const FADE_STEPS: u32 = 40;

#[derive(Debug)]
struct SleepState {
    /// minutes left, 0 is off, -1 is the end of the track
    minutes: i32,
    next_sleep_tick: Option<Instant>,
    fading: bool,
    fade_from: f64,
    fade_step: u32,
    next_fade_tick: Option<Instant>,
    /// late volume events from the fade must not be saved
    suppress_volume_save_until: Option<(Instant, f64)>,
}

impl Default for SleepState {
    fn default() -> Self {
        Self {
            minutes: 0,
            next_sleep_tick: None,
            fading: false,
            fade_from: 0.0,
            fade_step: 0,
            next_fade_tick: None,
            suppress_volume_save_until: None,
        }
    }
}

enum TimerAction {
    None,
    SetVolume(f64),
    FinishFade { restore_volume: f64 },
}

struct HubPlayerHooks {
    library: Library,
    spotify: SpotifyService,
    search: SearchService,
    settings: Arc<Mutex<AppSettings>>,
}

impl PlayerHooks for HubPlayerHooks {
    fn file_track(&self, path: &str) -> Option<Track> {
        if path.is_empty() || !Path::new(path).exists() {
            return None;
        }
        Some(self.library.file_track(path))
    }

    fn local_copy(&self, key: &str) -> Option<String> {
        let p = self.library.local_copy(key);
        (!p.is_empty()).then_some(p)
    }

    fn recent_tracks(&self, limit: usize) -> Vec<Track> {
        self.library.recent_tracks(limit)
    }

    fn radio_setting(&self) -> String {
        self.settings.lock().unwrap().radio.clone()
    }

    fn spotify_can_play(&self) -> bool {
        self.spotify.can_play()
    }

    fn spotify_logged_in(&self) -> bool {
        self.spotify.logged_in()
    }

    fn spotify_play(&self, track: &Track, start: f64, paused: bool) {
        self.spotify.play(track, start, paused);
    }

    fn spotify_set_paused(&self, paused: bool) {
        self.spotify.set_paused(paused);
    }

    fn spotify_seek(&self, seconds: f64) {
        self.spotify.seek(seconds);
    }

    fn spotify_stop(&self) {
        self.spotify.stop();
    }

    fn spotify_set_volume(&self, volume: f64) {
        self.spotify.set_volume(volume);
    }

    fn spotify_set_effects(&self, eq: &[f64], balance: f64, width: f64) {
        self.spotify.set_effects(eq, balance, width);
    }

    fn spotify_cache(&self, track: &Track) {
        self.spotify.cache(track);
    }

    fn spotify_preload(&self, track: &Track) {
        self.spotify.preload(track);
    }

    fn spotify_suggest(
        &self,
        seeds: Vec<Track>,
        exclude: Vec<Track>,
        done: Box<dyn FnOnce(Vec<Track>) + Send>,
    ) {
        let counts: HashMap<String, i32> = self
            .library
            .play_counts()
            .into_iter()
            .map(|(k, v)| (k, v.min(i32::MAX as i64) as i32))
            .collect();
        self.spotify.suggest_cb(&seeds, &exclude, &counts, done);
    }

    fn search_match(&self, track: Track, done: Box<dyn FnOnce(String) + Send>) {
        self.search.match_track(track, done);
    }

    fn search_radio(
        &self,
        seed: Track,
        exclude: Vec<Track>,
        done: Box<dyn FnOnce(Vec<Track>) + Send>,
    ) {
        self.search.radio(seed, exclude, done);
    }
}

struct HubShared {
    player: Arc<Player>,
    library: Library,
    visualizer: Arc<Visualizer>,
    lyrics: LyricsService,
    search: SearchService,
    downloads: DownloadsService,
    spotify: SpotifyService,
    youtube: YouTubeService,
    discord: DiscordService,
    together: TogetherService,
    mpris: MprisService,
    settings: Arc<Mutex<AppSettings>>,
    notifications: Mutex<VecDeque<UiNotification>>,
    frame_ready_queued: AtomicBool,
    repaint_cb: RwLock<Option<RepaintCallback>>,
    remote_imports: Mutex<Vec<String>>,
    sleep: Mutex<SleepState>,
    eq_task: Mutex<Option<JoinHandle<()>>>,
    pump_tasks: Mutex<Vec<JoinHandle<()>>>,
    shut_down: AtomicBool,
}

impl HubShared {
    fn request_repaint(&self) {
        let cb = self.repaint_cb.read().unwrap().clone();
        if let Some(f) = cb {
            f();
        }
    }

    fn push_notification(&self, notif: UiNotification) {
        self.notifications.lock().unwrap().push_back(notif);
        self.request_repaint();
    }

    fn push_toast(&self, text: impl Into<String>, kind: ToastKind) {
        self.push_notification(UiNotification::Toast {
            text: text.into(),
            kind,
        });
    }

    fn push_frame_ready(&self) {
        if !self.frame_ready_queued.swap(true, Ordering::AcqRel) {
            self.notifications
                .lock()
                .unwrap()
                .push_back(UiNotification::VideoFrameReady);
        }
        self.request_repaint();
    }

    fn is_suppressing_volume_save(&self, incoming_vol: f64) -> bool {
        let mut st = self.sleep.lock().unwrap();
        if st.fading {
            return true;
        }
        if let Some((until, restored)) = st.suppress_volume_save_until {
            if Instant::now() >= until || (incoming_vol - restored).abs() < 0.5 {
                st.suppress_volume_save_until = None;
                return false;
            }
            return true;
        }
        false
    }

    fn start_fade(&self) {
        let vol = self.player.volume();
        {
            let mut st = self.sleep.lock().unwrap();
            st.minutes = 0;
            st.next_sleep_tick = None;
            st.fading = true;
            st.fade_from = vol;
            st.fade_step = 0;
            st.next_fade_tick = Some(Instant::now() + FADE_INTERVAL);
            st.suppress_volume_save_until = None;
        }
        self.request_repaint();
    }

    fn on_track_finished(&self) {
        let should_fade = {
            let mut st = self.sleep.lock().unwrap();
            if st.minutes == -1 {
                st.minutes = 0;
                true
            } else {
                false
            }
        };
        if should_fade {
            self.start_fade();
        }
    }

    fn tick_timers(&self) {
        let now = Instant::now();
        let mut start_fade_now = false;
        let mut changed = false;

        let action = {
            let mut st = self.sleep.lock().unwrap();

            if st.minutes > 0
                && let Some(due) = st.next_sleep_tick
                && now >= due
            {
                st.minutes -= 1;
                changed = true;
                if st.minutes <= 0 {
                    st.minutes = 0;
                    st.next_sleep_tick = None;
                    start_fade_now = true;
                } else {
                    st.next_sleep_tick = Some(now + SLEEP_INTERVAL);
                }
            }

            if !start_fade_now
                && st.fading
                && let Some(due) = st.next_fade_tick
                && now >= due
            {
                st.fade_step += 1;
                changed = true;
                if st.fade_step >= FADE_STEPS {
                    let restore = st.fade_from;
                    st.fading = false;
                    st.fade_step = 0;
                    st.next_fade_tick = None;
                    st.suppress_volume_save_until =
                        Some((now + Duration::from_millis(500), restore));
                    TimerAction::FinishFade {
                        restore_volume: restore,
                    }
                } else {
                    st.next_fade_tick = Some(now + FADE_INTERVAL);
                    let target = st.fade_from * (1.0 - f64::from(st.fade_step) / f64::from(FADE_STEPS));
                    TimerAction::SetVolume(target)
                }
            } else {
                TimerAction::None
            }
        };

        if start_fade_now {
            self.start_fade();
            return;
        }

        match action {
            TimerAction::None => {}
            TimerAction::SetVolume(v) => {
                self.player.set_volume(v);
            }
            TimerAction::FinishFade { restore_volume } => {
                self.player.set_paused(true);
                self.player.set_volume(restore_volume);
            }
        }

        if changed {
            self.request_repaint();
        }
    }

    fn apply_song_speed(&self) {
        let key = self.player.track().map(|t| t.key()).unwrap_or_default();
        let want = {
            let st = self.settings.lock().unwrap();
            if key.is_empty() {
                st.speed
            } else {
                st.song_speeds.get(&key).copied().unwrap_or(st.speed)
            }
        };
        if (self.player.speed() - want).abs() > 0.001 {
            self.player.set_speed(want);
        }
    }

    fn finish_import(&self, list_url: &str, title: &str, tracks: &[Track]) {
        let name = if title.trim().is_empty() {
            "Imported"
        } else {
            title
        };
        let id = self.library.create_playlist(name, tracks);
        if id <= 0 {
            self.push_toast("Couldn't create imported playlist", ToastKind::Error);
            return;
        }
        let image = self.library.list_image(list_url);
        if !image.is_empty() {
            self.library.set_list_image(&format!("playlist:{id}"), &image);
        }
        let n = tracks.len();
        let word = if n == 1 { "song" } else { "songs" };
        self.push_toast(format!("Imported {n} {word}"), ToastKind::Info);
        self.push_notification(UiNotification::NavigateToPlaylist(id));
    }

    fn fail_import(&self, error: &str) {
        let msg = if error.is_empty() {
            "Couldn't import that link".to_string()
        } else {
            format!("Couldn't import that link: {error}")
        };
        self.push_toast(msg, ToastKind::Error);
    }

    fn take_remote_import(&self, id: &str) -> bool {
        let mut imports = self.remote_imports.lock().unwrap();
        if let Some(pos) = imports.iter().position(|x| x == id) {
            imports.remove(pos);
            true
        } else {
            false
        }
    }

    fn import_link(&self, raw_url: &str) {
        let url = raw_url.trim();
        if url.is_empty() {
            return;
        }
        static SPOTIFY_PL_RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?:open\.spotify\.com/(?:intl-\w+/)?playlist/|spotify:playlist:)(\w+)")
                .unwrap()
        });
        static YT_PL_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"youtube\.com/playlist\?list=([\w-]+)").unwrap());

        if let Some(cap) = SPOTIFY_PL_RE.captures(url) {
            if !self.spotify.logged_in() {
                self.push_toast(
                    "Log in to Spotify in Settings to import Spotify playlists",
                    ToastKind::Error,
                );
                return;
            }
            let uri = format!("spotify:playlist:{}", &cap[1]);
            self.remote_imports.lock().unwrap().push(uri.clone());
            self.spotify.load_playlist(&uri, false);
        } else if let Some(cap) = YT_PL_RE.captures(url)
            && self.youtube.logged_in()
        {
            let id = cap[1].to_string();
            self.remote_imports.lock().unwrap().push(id.clone());
            self.youtube.load_playlist(&id);
        } else {
            self.search.resolve_link(url);
        }
        self.push_toast("Importing, this can take a moment", ToastKind::Info);
    }

    fn open_cli_args(&self, args: &[String]) {
        let mut opened: Vec<Track> = Vec::new();
        for raw in args {
            let arg = raw.trim();
            if arg.is_empty() {
                continue;
            }
            if arg == "--audio" {
                self.player.set_audio_only(true);
            } else if let Some(room) = arg.strip_prefix("--join=") {
                self.together.join(room);
            } else if arg.starts_with("orangplayer:")
                || arg.starts_with("https://player.oranges.lt/join/")
            {
                // any web page can offer such a link, so ask first
                match crate::together::extract_room_code(arg) {
                    Some(code) => self.push_notification(UiNotification::AskToJoin(code)),
                    None => self.push_toast("That link has no room code", ToastKind::Error),
                }
            } else if arg.starts_with("--") {
                // the app reads these itself
            } else {
                let items = tracks::open(arg);
                if !items.is_empty() {
                    opened.extend(items);
                } else if is_remote_playlist_link(arg) {
                    self.import_link(arg);
                }
            }
        }
        if !opened.is_empty() {
            self.player.play_tracks(opened, 0, "", None);
        }
    }
}

fn is_remote_playlist_link(url: &str) -> bool {
    static PL_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?:open\.spotify\.com/(?:intl-\w+/)?playlist/|spotify:playlist:)\w+|youtube\.com/playlist\?list=[\w-]+",
        )
        .unwrap()
    });
    PL_RE.is_match(url)
}

fn sponsorblock_name(category: &str) -> &str {
    match category {
        "sponsor" => "sponsor",
        "selfpromo" => "self-promo",
        "interaction" => "subscribe reminder",
        "intro" => "intro",
        "outro" => "outro",
        "music_offtopic" => "non-music part",
        other => other,
    }
}

fn to_mpris_state(snap: &PlayerSnapshot) -> MprisState {
    MprisState {
        track: snap.track.clone(),
        paused: snap.paused,
        idle: snap.idle,
        position: snap.position,
        duration: snap.duration,
        volume: snap.volume,
        speed: snap.speed,
        shuffle: snap.shuffle,
        repeat: snap.repeat.clone(),
    }
}

fn to_together_state(snap: &PlayerSnapshot) -> TogetherPlayerState {
    TogetherPlayerState {
        queue: snap.queue.clone(),
        index: snap.index,
        track: snap.track.clone(),
        position: snap.position,
        duration: snap.duration,
        paused: snap.paused,
        idle: snap.idle,
        buffering: snap.buffering,
        speed: snap.speed,
    }
}

struct EventReceivers {
    player_rx: Option<broadcast::Receiver<PlayerEvent>>,
    library_rx: Option<broadcast::Receiver<LibraryEvent>>,
    skins_rx: Option<broadcast::Receiver<()>>,
    lyrics_rx: Option<mpsc::UnboundedReceiver<LyricsEvent>>,
    search_rx: Option<mpsc::UnboundedReceiver<SearchEvent>>,
    downloads_rx: Option<mpsc::UnboundedReceiver<DownloadEvent>>,
    spotify_rx: Option<mpsc::UnboundedReceiver<SpotifyEvent>>,
    youtube_rx: Option<mpsc::UnboundedReceiver<YouTubeEvent>>,
    discord_rx: Option<mpsc::UnboundedReceiver<DiscordEvent>>,
    together_rx: Option<mpsc::UnboundedReceiver<TogetherCommand>>,
    mpris_rx: Option<mpsc::UnboundedReceiver<MprisCommand>>,
}

struct PumpState {
    position_drawn: Instant,
    last_history_key: String,
    /// our own seeks must not go back to the room
    together_suppress_seek: usize,
    /// same for our own pauses
    together_target_pause: Option<(bool, Instant)>,
    /// mpv says 100 at first, dont save that
    init_volume_guard: Option<f64>,
    /// mpv says not muted at first, dont save that
    init_muted_guard: bool,
}

async fn recv_opt<T>(rx: &mut Option<mpsc::UnboundedReceiver<T>>) -> Option<T> {
    match rx.as_mut() {
        Some(r) => r.recv().await,
        None => std::future::pending().await,
    }
}

async fn recv_broadcast<T: Clone>(
    rx: &mut Option<broadcast::Receiver<T>>,
) -> Result<T, broadcast::error::RecvError> {
    match rx.as_mut() {
        Some(r) => r.recv().await,
        None => std::future::pending().await,
    }
}

async fn run_event_pump(
    shared: Arc<HubShared>,
    mut rx: EventReceivers,
    initial_volume: f64,
    initial_muted: bool,
) {
    let mut state = PumpState {
        position_drawn: Instant::now(),
        last_history_key: String::new(),
        together_suppress_seek: 0,
        together_target_pause: None,
        init_volume_guard: ((initial_volume - 100.0).abs() > 0.5).then_some(initial_volume),
        init_muted_guard: initial_muted,
    };

    let mut timer_tick = tokio::time::interval(FADE_INTERVAL);
    timer_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    timer_tick.tick().await;

    loop {
        if shared.shut_down.load(Ordering::Acquire) {
            break;
        }
        tokio::select! {
            ev = recv_broadcast(&mut rx.player_rx) => {
                match ev {
                    Ok(pe) => handle_player_event(&shared, &mut state, pe),
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // the missed events may hold a track change
                        let snap = shared.player.snapshot();
                        if snap.track.as_ref().is_some_and(|t| t.key() != state.last_history_key) {
                            handle_player_event(&shared, &mut state, PlayerEvent::TrackChanged);
                        }
                        shared.visualizer.set_playback_gain(snap.muted, snap.volume);
                        shared.discord.update_state(snap.track.clone(), snap.position, snap.duration, snap.paused, snap.idle);
                        shared.mpris.update(to_mpris_state(&snap));
                        shared.together.update_player_state(to_together_state(&snap));
                        shared.request_repaint();
                    }
                    Err(broadcast::error::RecvError::Closed) => rx.player_rx = None,
                }
            }
            ev = recv_broadcast(&mut rx.library_rx) => {
                match ev {
                    Ok(le) => handle_library_event(&shared, le),
                    Err(broadcast::error::RecvError::Lagged(_)) => shared.request_repaint(),
                    Err(broadcast::error::RecvError::Closed) => rx.library_rx = None,
                }
            }
            ev = recv_broadcast(&mut rx.skins_rx) => {
                match ev {
                    Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => shared.request_repaint(),
                    Err(broadcast::error::RecvError::Closed) => rx.skins_rx = None,
                }
            }
            ev = recv_opt(&mut rx.lyrics_rx) => {
                match ev {
                    Some(le) => handle_lyrics_event(&shared, le),
                    None => rx.lyrics_rx = None,
                }
            }
            ev = recv_opt(&mut rx.search_rx) => {
                match ev {
                    Some(se) => handle_search_event(&shared, se),
                    None => rx.search_rx = None,
                }
            }
            ev = recv_opt(&mut rx.downloads_rx) => {
                match ev {
                    Some(de) => handle_download_event(&shared, de),
                    None => rx.downloads_rx = None,
                }
            }
            ev = recv_opt(&mut rx.spotify_rx) => {
                match ev {
                    Some(se) => handle_spotify_event(&shared, se),
                    None => rx.spotify_rx = None,
                }
            }
            ev = recv_opt(&mut rx.youtube_rx) => {
                match ev {
                    Some(ye) => handle_youtube_event(&shared, ye),
                    None => rx.youtube_rx = None,
                }
            }
            ev = recv_opt(&mut rx.discord_rx) => {
                match ev {
                    Some(de) => handle_discord_event(&shared, de),
                    None => rx.discord_rx = None,
                }
            }
            cmd = recv_opt(&mut rx.together_rx) => {
                match cmd {
                    Some(first) => {
                        handle_together_command(&shared, &mut state, first);
                        if let Some(ref mut trx) = rx.together_rx {
                            while let Ok(next) = trx.try_recv() {
                                handle_together_command(&shared, &mut state, next);
                            }
                        }
                    }
                    None => rx.together_rx = None,
                }
            }
            cmd = recv_opt(&mut rx.mpris_rx) => {
                match cmd {
                    Some(mc) => handle_mpris_command(&shared, mc),
                    None => rx.mpris_rx = None,
                }
            }
            _ = timer_tick.tick() => {
                shared.tick_timers();
            }
        }
    }
}

fn together_pause_pending(state: &mut PumpState) -> bool {
    if let Some((_, since)) = state.together_target_pause {
        if since.elapsed() < Duration::from_millis(300) {
            return true;
        }
        state.together_target_pause = None;
    }
    false
}

fn handle_player_event(shared: &HubShared, state: &mut PumpState, event: PlayerEvent) {
    match event {
        PlayerEvent::TrackChanged => {
            let snap = shared.player.snapshot();
            if let Some(ref t) = snap.track
                && !t.is_empty()
            {
                let key = t.key();
                if key != state.last_history_key {
                    state.last_history_key = key;
                    shared.library.add_history(t);
                }
            }
            let cached = snap.track.as_ref().and_then(|t| {
                if t.is_empty() {
                    None
                } else {
                    shared
                        .library
                        .cached_lyrics(&t.key())
                        .map(|c| (c.body, c.synced, c.source))
                }
            });
            shared.lyrics.load_for_track(snap.track.clone(), cached);
            shared.apply_song_speed();
            shared.discord.update_state(
                snap.track.clone(),
                snap.position,
                snap.duration,
                snap.paused,
                snap.idle,
            );
            shared.mpris.update(to_mpris_state(&snap));
            let t_state = to_together_state(&snap);
            if together_pause_pending(state) {
                shared.together.update_player_state(t_state);
            } else {
                shared.together.on_local_change(t_state, false);
            }
            shared.push_notification(UiNotification::TrackChanged(snap.track));
        }
        PlayerEvent::QueueChanged => {
            let snap = shared.player.snapshot();
            let t_state = to_together_state(&snap);
            if together_pause_pending(state) {
                shared.together.update_player_state(t_state);
            } else {
                shared.together.on_local_change(t_state, false);
            }
            shared.request_repaint();
        }
        PlayerEvent::PositionChanged(pos) => {
            shared.lyrics.update_position(pos);
            let snap = shared.player.snapshot();
            shared.discord.update_state(
                snap.track.clone(),
                pos,
                snap.duration,
                snap.paused,
                snap.idle,
            );
            shared.mpris.update(to_mpris_state(&snap));
            shared.together.update_player_state(to_together_state(&snap));
            // mpv reports far more often than the seek bar can show
            if snap.paused || state.position_drawn.elapsed() >= Duration::from_millis(100) {
                state.position_drawn = Instant::now();
                shared.request_repaint();
            }
        }
        PlayerEvent::DurationChanged(_) => {
            let snap = shared.player.snapshot();
            shared.discord.update_state(
                snap.track.clone(),
                snap.position,
                snap.duration,
                snap.paused,
                snap.idle,
            );
            shared.mpris.update(to_mpris_state(&snap));
            shared.together.update_player_state(to_together_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::PausedChanged(paused) => {
            let snap = shared.player.snapshot();
            shared.discord.update_state(
                snap.track.clone(),
                snap.position,
                snap.duration,
                snap.paused,
                snap.idle,
            );
            shared.mpris.update(to_mpris_state(&snap));
            let t_state = to_together_state(&snap);
            if let Some((target, since)) = state.together_target_pause {
                if target == paused && since.elapsed() < Duration::from_millis(500) {
                    state.together_target_pause = None;
                    shared.together.update_player_state(t_state);
                } else {
                    if since.elapsed() >= Duration::from_millis(500) {
                        state.together_target_pause = None;
                    }
                    shared.together.on_local_change(t_state, false);
                }
            } else {
                shared.together.on_local_change(t_state, false);
            }
            shared.request_repaint();
        }
        PlayerEvent::IdleChanged(_) => {
            let snap = shared.player.snapshot();
            shared.discord.update_state(
                snap.track.clone(),
                snap.position,
                snap.duration,
                snap.paused,
                snap.idle,
            );
            shared.mpris.update(to_mpris_state(&snap));
            shared.together.update_player_state(to_together_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::BufferingChanged(_) => {
            let snap = shared.player.snapshot();
            shared
                .together
                .on_buffering_changed(to_together_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::VolumeChanged(vol) => {
            let mut skip_save = false;
            if let Some(target) = state.init_volume_guard {
                if (vol - 100.0).abs() < 0.01 && (target - 100.0).abs() > 0.5 {
                    skip_save = true;
                }
                state.init_volume_guard = None;
            }
            if !skip_save && !shared.is_suppressing_volume_save(vol) {
                let mut st = shared.settings.lock().unwrap();
                if (st.volume - vol).abs() > 1e-6 {
                    st.volume = vol;
                    st.save();
                }
            }
            let snap = shared.player.snapshot();
            shared.visualizer.set_playback_gain(snap.muted, vol);
            shared.mpris.update(to_mpris_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::MutedChanged(muted) => {
            let mut skip_save = false;
            if state.init_muted_guard {
                if !muted {
                    skip_save = true;
                }
                state.init_muted_guard = false;
            }
            if !skip_save {
                let mut st = shared.settings.lock().unwrap();
                if st.muted != muted {
                    st.muted = muted;
                    st.save();
                }
            }
            let snap = shared.player.snapshot();
            shared.visualizer.set_playback_gain(muted, snap.volume);
            shared.request_repaint();
        }
        PlayerEvent::SpeedChanged(speed) => {
            let snap = shared.player.snapshot();
            let k = snap.track.as_ref().map(Track::key).unwrap_or_default();
            {
                let mut st = shared.settings.lock().unwrap();
                if !k.is_empty()
                    && let Some(entry) = st.song_speeds.get_mut(&k)
                {
                    if (*entry - speed).abs() > 1e-9 {
                        *entry = speed;
                        st.save();
                    }
                } else if (st.speed - speed).abs() > 1e-9 {
                    st.speed = speed;
                    st.save();
                }
            }
            shared.mpris.update(to_mpris_state(&snap));
            shared
                .together
                .on_local_change(to_together_state(&snap), false);
            shared.request_repaint();
        }
        PlayerEvent::ShuffleChanged(shuffle) => {
            let snap = shared.player.snapshot();
            shared
                .settings
                .lock()
                .unwrap()
                .set_shuffled(&snap.origin, shuffle);
            shared.mpris.update(to_mpris_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::RepeatChanged(_) => {
            let snap = shared.player.snapshot();
            shared.mpris.update(to_mpris_state(&snap));
            shared.request_repaint();
        }
        PlayerEvent::CrossfadeChanged(seconds) => {
            let mut st = shared.settings.lock().unwrap();
            if (st.crossfade - seconds).abs() > 1e-6 {
                st.crossfade = seconds;
                st.save();
            }
            drop(st);
            shared.request_repaint();
        }
        PlayerEvent::SponsorBlockChanged(on) => {
            let mut st = shared.settings.lock().unwrap();
            if st.sponsor_block != on {
                st.sponsor_block = on;
                st.save();
            }
            drop(st);
            shared.request_repaint();
        }
        PlayerEvent::TrimSilenceChanged(on) => {
            let mut st = shared.settings.lock().unwrap();
            if st.trim_silence != on {
                st.trim_silence = on;
                st.save();
            }
            drop(st);
            shared.request_repaint();
        }
        PlayerEvent::AudioOnlyChanged(on) => {
            let mut st = shared.settings.lock().unwrap();
            if st.audio_only != on {
                st.audio_only = on;
                st.save();
            }
            drop(st);
            shared.request_repaint();
        }
        PlayerEvent::HasVideoChanged => {
            shared.request_repaint();
        }
        PlayerEvent::Seeked => {
            let snap = shared.player.snapshot();
            let t_state = to_together_state(&snap);
            if state.together_suppress_seek > 0 {
                state.together_suppress_seek -= 1;
                shared.together.update_player_state(t_state);
            } else {
                shared.together.on_local_change(t_state, true);
            }
            shared.request_repaint();
        }
        PlayerEvent::SegmentSkipped(category) => {
            let friendly = sponsorblock_name(&category);
            shared.push_toast(
                format!("Skipped {friendly} with SponsorBlock"),
                ToastKind::Info,
            );
        }
        PlayerEvent::Error(msg) => {
            shared.push_toast(msg, ToastKind::Error);
        }
        PlayerEvent::Finished(_) => {
            shared.on_track_finished();
            shared.request_repaint();
        }
        PlayerEvent::FrameReady => {
            shared.push_frame_ready();
        }
    }
}

fn handle_library_event(shared: &HubShared, event: LibraryEvent) {
    match event {
        LibraryEvent::LikeToggled { track, liked } => {
            if shared.downloads.auto_liked() && liked && shared.downloads.can_download(&track) {
                shared.downloads.add(track.clone(), false);
            }
            if shared.spotify.logged_in() && track.source == "spotify" {
                shared.spotify.like(&track.id, liked);
            }
            if shared.youtube.logged_in() && track.source == "ytmusic" {
                shared.youtube.rate(&track.id, liked);
            }
            shared.request_repaint();
        }
        LibraryEvent::FoldersChanged => {
            let folders = shared.library.folders();
            shared.settings.lock().unwrap().folders = folders;
            shared.request_repaint();
        }
        LibraryEvent::ScanningChanged
        | LibraryEvent::PlaylistsChanged
        | LibraryEvent::Changed
        | LibraryEvent::LikesChanged
        | LibraryEvent::HistoryChanged
        | LibraryEvent::ListsChanged => {
            shared.request_repaint();
        }
    }
}

fn handle_lyrics_event(shared: &HubShared, event: LyricsEvent) {
    match event {
        LyricsEvent::Changed => shared.request_repaint(),
        LyricsEvent::CacheLyrics {
            key,
            body,
            synced,
            source,
        } => {
            shared.library.cache_lyrics(&key, &body, synced, &source);
        }
        LyricsEvent::SpotifyLyricsWanted(track) => {
            if shared.spotify.logged_in() && track.source == "spotify" {
                shared.spotify.request_lyrics(&track.id);
            }
        }
    }
}

fn handle_search_event(shared: &HubShared, event: SearchEvent) {
    match event {
        SearchEvent::ResultsChanged => shared.request_repaint(),
        SearchEvent::SpotifyWanted(query) => {
            shared.spotify.search(&query);
        }
        SearchEvent::Inspected { url, track } => {
            // played before the details came, only the link was saved
            if let (Some(t), Some(link)) = (&track, tracks::from_url(&url))
                && shared.settings.lock().unwrap().searched_songs.contains(&link.key())
            {
                shared.library.save_track(&Track { source: link.source, id: link.id, ..t.clone() });
            }
            shared.push_notification(UiNotification::LinkInspected { url, track });
        }
        SearchEvent::LinkResolved { url, title, tracks } => {
            shared.finish_import(&url, &title, &tracks);
        }
        SearchEvent::LinkFailed { url: _, error } => {
            shared.fail_import(&error);
        }
    }
}

fn handle_download_event(shared: &HubShared, event: DownloadEvent) {
    match event {
        DownloadEvent::ItemsChanged => shared.request_repaint(),
        DownloadEvent::NeedsMatch { key, track } => {
            let dl = shared.downloads.clone();
            let k = key.clone();
            shared.search.match_track(track, move |id| {
                dl.provide_match(&k, (!id.is_empty()).then_some(id));
            });
        }
        DownloadEvent::Completed {
            key,
            mut track,
            path,
            ..
        } => {
            if track.source == "spotify" {
                track.offline_match = true;
            }
            shared.library.save_track(&track);
            shared.library.set_local_path(&key, &path);
            shared.request_repaint();
        }
        DownloadEvent::RemovedCopy { key } => {
            shared.library.set_local_path(&key, "");
            shared.request_repaint();
        }
    }
}

fn handle_spotify_event(shared: &HubShared, event: SpotifyEvent) {
    match event {
        SpotifyEvent::StatusChanged => {
            shared.player.check_autoplay();
            shared.request_repaint();
        }
        SpotifyEvent::BusyChanged | SpotifyEvent::PlaylistsChanged => {
            shared.request_repaint();
        }
        SpotifyEvent::LikedLoaded(tracks) => {
            shared.library.mirror_likes("spotify", &tracks);
            shared.request_repaint();
        }
        SpotifyEvent::LyricsLoaded { key, body, synced } => {
            shared.lyrics.provide(&key, &body, synced, "spotify");
        }
        SpotifyEvent::SearchResults {
            query,
            tracks,
            error,
        } => {
            shared.search.provide(
                &query,
                "spotify",
                tracks,
                (!error.is_empty()).then_some(error),
            );
        }
        SpotifyEvent::RemoteEvent {
            event,
            uri,
            position,
        } => {
            shared.player.remote_event(&event, &uri, position);
        }
        SpotifyEvent::PlaylistLoaded { uri, name, tracks } => {
            if shared.take_remote_import(&uri) {
                let list_id = format!("spotify:{uri}");
                let ordered = shared.library.ordered(&list_id, &tracks);
                shared.finish_import(&list_id, &name, &ordered);
            }
            shared.push_notification(UiNotification::RemotePlaylistLoaded {
                service: "spotify".to_string(),
                id: uri,
                name,
                tracks,
            });
        }
        SpotifyEvent::PlaylistFailed { uri, error } => {
            if shared.take_remote_import(&uri) {
                shared.fail_import(&error);
            }
            shared.push_notification(UiNotification::RemotePlaylistFailed {
                service: "spotify".to_string(),
                id: uri,
                error,
            });
        }
        SpotifyEvent::Suggested { tag, tracks } => {
            shared.push_notification(UiNotification::Suggested { tag, tracks });
        }
        SpotifyEvent::Error(msg) => {
            shared.push_toast(msg, ToastKind::Error);
        }
    }
}

fn handle_youtube_event(shared: &HubShared, event: YouTubeEvent) {
    match event {
        YouTubeEvent::StatusChanged
        | YouTubeEvent::BusyChanged
        | YouTubeEvent::PlaylistsChanged
        | YouTubeEvent::HomeChanged => {
            shared.request_repaint();
        }
        YouTubeEvent::LikesLoaded {
            mut tracks,
            should_merge,
        } => {
            if should_merge {
                let theirs: HashSet<String> = tracks.iter().map(|t| t.id.clone()).collect();
                for t in shared.library.liked_tracks() {
                    if t.source == "ytmusic" && !theirs.contains(&t.id) {
                        shared.youtube.rate(&t.id, true);
                        tracks.push(t);
                    }
                }
            }
            shared.library.mirror_likes("ytmusic", &tracks);
            shared.request_repaint();
        }
        YouTubeEvent::PlaylistLoaded { id, name, tracks } => {
            if shared.take_remote_import(&id) {
                let list_id = format!("youtube:{id}");
                let ordered = shared.library.ordered(&list_id, &tracks);
                shared.finish_import(&list_id, &name, &ordered);
            }
            shared.push_notification(UiNotification::RemotePlaylistLoaded {
                service: "youtube".to_string(),
                id,
                name,
                tracks,
            });
        }
        YouTubeEvent::PlaylistFailed { id, error } => {
            if shared.take_remote_import(&id) {
                shared.fail_import(&error);
            }
            shared.push_notification(UiNotification::RemotePlaylistFailed {
                service: "youtube".to_string(),
                id,
                error,
            });
        }
        YouTubeEvent::Error(msg) => {
            shared.push_toast(msg, ToastKind::Error);
        }
    }
}

fn handle_discord_event(shared: &HubShared, event: DiscordEvent) {
    match event {
        DiscordEvent::ConnectedChanged(_) => shared.request_repaint(),
        DiscordEvent::EnabledChanged(on) => {
            let mut st = shared.settings.lock().unwrap();
            if st.discord_enabled != on {
                st.discord_enabled = on;
                st.save();
            }
            drop(st);
            shared.request_repaint();
        }
    }
}

fn handle_together_command(shared: &HubShared, state: &mut PumpState, cmd: TogetherCommand) {
    match cmd {
        TogetherCommand::SetShared(on) => shared.player.set_shared(on),
        TogetherCommand::AdoptQueue(tracks) => shared.player.adopt_queue(tracks),
        TogetherCommand::SetSpeed(speed) => shared.player.set_speed(speed),
        TogetherCommand::SetPaused(paused) => {
            if shared.player.paused() != paused {
                state.together_target_pause = Some((paused, Instant::now()));
            }
            shared.player.set_paused(paused);
        }
        TogetherCommand::Seek(pos) => {
            state.together_suppress_seek += 1;
            shared.player.seek(pos);
        }
        TogetherCommand::SetRate(rate) => shared.player.set_rate(rate),
        TogetherCommand::PlayAtCurrent => {
            let idx = shared.player.index();
            if idx >= 0 {
                shared.player.play_at(idx as usize);
            }
        }
        TogetherCommand::PlayFromRelay { url, format } => {
            shared.player.play_from_relay(&url, &format);
        }
        TogetherCommand::RequestOfferFile { name } => {
            let snap = shared.player.snapshot();
            let start = snap.index.max(0) as usize;
            for (i, t) in snap.queue.iter().enumerate().skip(start) {
                if together::file_name(t) == name && tracks::shared(t).is_some() {
                    if let Some(path) = shared.player.offline_file(i) {
                        shared.together.offer_file(&name, Path::new(&path));
                    }
                    break;
                }
            }
        }
        TogetherCommand::Error(msg) => {
            shared.push_toast(msg, ToastKind::Error);
        }
        TogetherCommand::Changed => {
            shared.request_repaint();
        }
    }
}

fn handle_mpris_command(shared: &HubShared, cmd: MprisCommand) {
    match cmd {
        MprisCommand::Raise => shared.push_notification(UiNotification::RaiseWindow),
        MprisCommand::Quit => shared.push_notification(UiNotification::QuitApp),
        MprisCommand::Next => shared.player.next(),
        MprisCommand::Previous => shared.player.previous(),
        MprisCommand::Play => shared.player.set_paused(false),
        MprisCommand::Pause => shared.player.set_paused(true),
        MprisCommand::PlayPause => shared.player.toggle_pause(),
        MprisCommand::Stop => {
            shared.player.set_paused(true);
            shared.player.seek(0.0);
        }
        MprisCommand::Seek(offset) => {
            shared.player.seek(shared.player.position() + offset);
        }
        MprisCommand::SetPosition(pos) => {
            shared.player.seek(pos);
        }
        MprisCommand::OpenUri(uri) => {
            let opened = tracks::open(&uri);
            if !opened.is_empty() {
                shared.player.play_tracks(opened, 0, "", None);
            }
        }
        MprisCommand::SetLoopStatus(status) => {
            shared.player.set_repeat(mpris::mpris_loop_to_repeat(&status));
        }
        MprisCommand::SetRate(rate) => shared.player.set_speed(rate),
        MprisCommand::SetShuffle(shuffle) => shared.player.set_shuffle(shuffle),
        MprisCommand::SetVolume(vol) => shared.player.set_volume(vol * 100.0),
    }
}

struct OwnedRuntime(Option<Runtime>);

impl OwnedRuntime {
    fn handle(&self) -> Handle {
        self.0
            .as_ref()
            .expect("runtime alive until drop")
            .handle()
            .clone()
    }
}

impl Drop for OwnedRuntime {
    fn drop(&mut self) {
        if let Some(rt) = self.0.take() {
            rt.shutdown_timeout(Duration::from_millis(500));
        }
    }
}

pub struct AppCore {
    pub player: Arc<Player>,
    pub library: Library,
    pub visualizer: Arc<Visualizer>,
    pub skins: Skins,
    pub lyrics: LyricsService,
    pub search: SearchService,
    pub downloads: DownloadsService,
    pub spotify: SpotifyService,
    pub youtube: YouTubeService,
    pub discord: DiscordService,
    pub together: TogetherService,
    pub mpris: MprisService,
    pub settings: Arc<Mutex<AppSettings>>,
    shared: Arc<HubShared>,
    // has to be last, it must outlive the services above
    runtime: OwnedRuntime,
}

impl AppCore {
    pub fn new() -> Result<Self, String> {
        Self::create_internal(true)
    }

    fn create_internal(spawn_helpers: bool) -> Result<Self, String> {
        paths::migrate_old_name();

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("orang-core-rt")
            .build()
            .map_err(|e| format!("failed to start tokio runtime: {e}"))?;
        let handle = rt.handle().clone();

        let initial = AppSettings::load();
        let initial_volume = initial.volume;
        let initial_muted = initial.muted;
        let initial_speed = initial.speed;
        let initial_audio_only = initial.audio_only;
        let initial_crossfade = initial.crossfade;
        let initial_sponsor_block = initial.sponsor_block;
        let initial_trim_silence = initial.trim_silence;
        let initial_eq = initial.eq;
        let initial_download_folder = initial.download_folder.clone();
        let initial_auto_liked = initial.auto_liked;
        let initial_audio_format = initial.audio_format.clone();
        let initial_video_format = initial.video_format.clone();
        let initial_discord_enabled = initial.discord_enabled;

        let settings = Arc::new(Mutex::new(initial));

        let library = Library::open().map_err(|e| format!("failed to open library: {e}"))?;
        library.set_download_folder(&initial_download_folder);
        settings.lock().unwrap().folders = library.folders();

        let visualizer = Arc::new(Visualizer::new());
        let skins = Skins::new();

        let (lyrics, lyrics_rx) = LyricsService::channel(handle.clone());
        let (search, search_rx) = SearchService::channel(handle.clone());
        let (downloads, downloads_rx) = DownloadsService::channel(
            handle.clone(),
            initial_download_folder,
            initial_audio_format,
            initial_video_format,
        );
        downloads.set_auto_liked(initial_auto_liked);

        {
            let lib = library.clone();
            downloads.set_local_copy_lookup(Arc::new(move |key: &str| {
                let p = lib.local_copy(key);
                (!p.is_empty()).then_some(p)
            }));
        }
        downloads.set_tag_writer(Arc::new(|path, track, cover, cover_mime| {
            if let Ok(Value::Object(fields)) = serde_json::to_value(track) {
                let cover_opt = (!cover.is_empty()).then_some(cover);
                let mime_opt = (!cover_mime.is_empty()).then_some(cover_mime);
                Library::write_tags(path, &fields, cover_opt, mime_opt);
            }
        }));

        let (spotify, spotify_rx) = if spawn_helpers {
            SpotifyService::channel(handle.clone())
        } else {
            let (tx, rx) = mpsc::unbounded_channel();
            (SpotifyService::with_program(handle.clone(), tx, None), rx)
        };
        let (youtube, youtube_rx) = if spawn_helpers {
            YouTubeService::channel(handle.clone())
        } else {
            let (tx, rx) = mpsc::unbounded_channel();
            (YouTubeService::with_helper(handle.clone(), tx, None), rx)
        };
        let (discord, discord_rx) = DiscordService::channel(handle.clone(), initial_discord_enabled);
        let (together, together_rx) = TogetherService::channel(handle.clone());
        let (mpris, mpris_rx) = MprisService::channel(handle.clone());

        let hooks: Arc<dyn PlayerHooks> = Arc::new(HubPlayerHooks {
            library: library.clone(),
            spotify: spotify.clone(),
            search: search.clone(),
            settings: Arc::clone(&settings),
        });

        if spawn_helpers {
            let _ = std::fs::remove_dir_all(paths::download_temp_dir());
            crate::ytdlp::prepare();
            crate::ytdlp::keep_updated(&handle);
        }
        let player = Arc::new(Player::with_runtime(hooks, handle.clone())?);

        let player_rx = player.subscribe();
        let library_rx = library.subscribe();
        let skins_rx = skins.subscribe();

        player.set_volume(initial_volume);
        player.set_muted(initial_muted);
        player.set_speed(initial_speed);
        player.set_audio_only(initial_audio_only);
        player.set_crossfade(initial_crossfade);
        player.set_sponsor_block(initial_sponsor_block);
        player.set_trim_silence(initial_trim_silence);
        player.set_audio_effects(&initial_eq, 0.0, 1.0);
        visualizer.set_playback_gain(initial_muted, initial_volume);

        let shared = Arc::new(HubShared {
            player: Arc::clone(&player),
            library: library.clone(),
            visualizer: Arc::clone(&visualizer),
            lyrics: lyrics.clone(),
            search: search.clone(),
            downloads: downloads.clone(),
            spotify: spotify.clone(),
            youtube: youtube.clone(),
            discord: discord.clone(),
            together: together.clone(),
            mpris: mpris.clone(),
            settings: Arc::clone(&settings),
            notifications: Mutex::new(VecDeque::new()),
            frame_ready_queued: AtomicBool::new(false),
            repaint_cb: RwLock::new(None),
            remote_imports: Mutex::new(Vec::new()),
            sleep: Mutex::new(SleepState::default()),
            eq_task: Mutex::new(None),
            pump_tasks: Mutex::new(Vec::new()),
            shut_down: AtomicBool::new(false),
        });

        shared.apply_song_speed();

        let snap = player.snapshot();
        discord.update_state(
            snap.track.clone(),
            snap.position,
            snap.duration,
            snap.paused,
            snap.idle,
        );
        mpris.update(to_mpris_state(&snap));
        together.update_player_state(to_together_state(&snap));
        if let Some(ref t) = snap.track
            && !t.is_empty()
        {
            let cached = library
                .cached_lyrics(&t.key())
                .map(|c| (c.body, c.synced, c.source));
            lyrics.load_for_track(Some(t.clone()), cached);
        }

        let receivers = EventReceivers {
            player_rx: Some(player_rx),
            library_rx: Some(library_rx),
            skins_rx: Some(skins_rx),
            lyrics_rx: Some(lyrics_rx),
            search_rx: Some(search_rx),
            downloads_rx: Some(downloads_rx),
            spotify_rx: Some(spotify_rx),
            youtube_rx: Some(youtube_rx),
            discord_rx: Some(discord_rx),
            together_rx: Some(together_rx),
            mpris_rx: Some(mpris_rx),
        };

        let pump_shared = Arc::clone(&shared);
        let pump_handle = handle.spawn(async move {
            run_event_pump(pump_shared, receivers, initial_volume, initial_muted).await;
        });
        shared.pump_tasks.lock().unwrap().push(pump_handle);

        Ok(Self {
            player,
            library,
            visualizer,
            skins,
            lyrics,
            search,
            downloads,
            spotify,
            youtube,
            discord,
            together,
            mpris,
            settings,
            shared,
            runtime: OwnedRuntime(Some(rt)),
        })
    }

    pub fn runtime_handle(&self) -> Handle {
        self.runtime.handle()
    }

    pub fn set_repaint_callback(&self, cb: RepaintCallback) {
        *self.shared.repaint_cb.write().unwrap() = Some(cb);
    }

    pub fn start_instance_server(&self) {
        let shared = Arc::clone(&self.shared);
        let notify = Arc::clone(&self.shared);
        let control = crate::control::Control {
            player: Arc::clone(&self.player),
            library: self.library.clone(),
            runtime: self.runtime.handle(),
            notify: Arc::new(move |n| notify.push_notification(n)),
        };
        #[cfg(target_os = "linux")]
        crate::shortcuts::init(control.clone(), crate::shortcuts::enabled(&self.settings.lock().unwrap()));
        if let Some(w) = crate::control::take_startup() {
            (control.notify)(UiNotification::Window(w));
        }
        ipc::start_instance_server(Box::new(move |args, out| {
            if args.first().is_some_and(|a| a == crate::control::MARK) {
                return control.serve(args, out);
            }
            shared.open_cli_args(&args);
            shared.push_notification(UiNotification::RaiseWindow);
        }));
    }

    pub fn poll_events(&self) -> Vec<UiNotification> {
        self.tick_timers();
        self.shared.frame_ready_queued.store(false, Ordering::Release);
        let mut q = self.shared.notifications.lock().unwrap();
        q.drain(..).collect()
    }

    /// no index means the first song, or a random one with shuffle
    pub fn play_list(&self, tracks: Vec<Track>, index: Option<usize>, list_id: &str) {
        if tracks.is_empty() {
            return;
        }
        let has_list = !list_id.is_empty();
        let shuffle = if has_list {
            self.settings.lock().unwrap().is_shuffled(list_id)
        } else {
            self.player.shuffle()
        };
        let start = match index {
            Some(i) if i < tracks.len() => i,
            _ => {
                if shuffle {
                    rand::rng().random_range(0..tracks.len())
                } else {
                    0
                }
            }
        };
        let shuffle_arg = has_list.then_some(shuffle);
        self.player.play_tracks(tracks, start, list_id, shuffle_arg);
    }

    pub fn add_tracks(&self, tracks: Vec<Track>, play: bool) {
        if tracks.is_empty() {
            return;
        }
        if play || self.player.idle() {
            self.player.play_tracks(tracks, 0, "", None);
        } else {
            let n = tracks.len();
            self.player.enqueue_all(tracks);
            let word = if n == 1 { "song" } else { "songs" };
            self.shared
                .push_toast(format!("Added {n} {word} to the queue"), ToastKind::Info);
        }
    }

    pub fn import_link(&self, url: &str) {
        self.shared.import_link(url);
    }

    /// waits 120 ms, every change clicks while dragging
    pub fn set_eq(&self, gains: [f64; 10]) {
        let mut rounded = [0.0; 10];
        for (dst, &g) in rounded.iter_mut().zip(gains.iter()) {
            *dst = (g.clamp(-20.0, 20.0) * 10.0).round() / 10.0;
        }
        {
            let mut st = self.settings.lock().unwrap();
            st.eq = rounded;
            st.save();
        }
        let player = Arc::clone(&self.player);
        let handle = self.runtime.handle().spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            player.set_audio_effects(&rounded, 0.0, 1.0);
        });
        let mut guard = self.shared.eq_task.lock().unwrap();
        if let Some(prev) = guard.replace(handle) {
            prev.abort();
        }
    }

    pub fn song_has_speed(&self) -> bool {
        let key = self.player.track().map(|t| t.key()).unwrap_or_default();
        if key.is_empty() {
            return false;
        }
        self.settings.lock().unwrap().song_speeds.contains_key(&key)
    }

    pub fn set_song_speed(&self, on: bool) {
        let key = self.player.track().map(|t| t.key()).unwrap_or_default();
        if key.is_empty() {
            return;
        }
        let current_speed = self.player.speed();
        let global_speed = {
            let mut st = self.settings.lock().unwrap();
            if on {
                st.song_speeds.insert(key, current_speed);
            } else {
                st.song_speeds.remove(&key);
            }
            st.save();
            st.speed
        };
        if !on {
            self.player.set_speed(global_speed);
        }
        self.shared.request_repaint();
    }

    /// 0 is off, -1 is the end of the track
    pub fn set_sleep_minutes(&self, minutes: i32) {
        let m = if minutes < -1 { 0 } else { minutes };
        let restore = {
            let mut st = self.shared.sleep.lock().unwrap();
            let restore = st.fading.then_some(st.fade_from);
            st.fading = false;
            st.fade_step = 0;
            st.next_fade_tick = None;
            st.suppress_volume_save_until = None;
            st.minutes = m;
            st.next_sleep_tick = if m > 0 {
                Some(Instant::now() + SLEEP_INTERVAL)
            } else {
                None
            };
            restore
        };
        if let Some(vol) = restore {
            self.player.set_volume(vol);
        }
        self.shared.request_repaint();
    }

    pub fn sleep_minutes(&self) -> i32 {
        self.shared.sleep.lock().unwrap().minutes
    }

    pub fn is_fading(&self) -> bool {
        self.shared.sleep.lock().unwrap().fading
    }

    pub fn tick_timers(&self) {
        self.shared.tick_timers();
    }

    /// not on this thread, a big folder would hold the window back
    pub fn open_cli_args(&self, args: &[String]) {
        let (shared, args) = (Arc::clone(&self.shared), args.to_vec());
        std::thread::spawn(move || shared.open_cli_args(&args));
    }

    pub fn run_search(&self, query: &str, wanted_sources: &[String]) {
        let simplified = tracks::simplify_whitespace(query);
        let include_local =
            wanted_sources.is_empty() || wanted_sources.iter().any(|s| s == "local");
        let local_results = if include_local && !simplified.is_empty() {
            self.library.local_tracks(&simplified, false, "", false, &[])
        } else {
            Vec::new()
        };
        self.search
            .run(query, wanted_sources, local_results, self.spotify.logged_in());
    }

    /// for the list on the empty search page
    pub fn remember_song(&self, track: &Track) {
        if track.source.is_empty() || track.id.is_empty() {
            return;
        }
        self.library.save_track(track);
        self.settings.lock().unwrap().remember_song(&track.key());
    }

    pub fn suggest(&self, seeds: &[Track], exclude: &[Track], tag: impl Into<String>) {
        let counts: HashMap<String, i32> = self
            .library
            .play_counts()
            .into_iter()
            .map(|(k, v)| (k, v.min(i32::MAX as i64) as i32))
            .collect();
        self.spotify.suggest(seeds, exclude, &counts, tag.into());
    }

    pub fn set_download_folder(&self, path_or_url: &str) {
        if self.downloads.set_folder(path_or_url) {
            let folder = self.downloads.folder();
            self.library.set_download_folder(&folder);
            let mut st = self.settings.lock().unwrap();
            st.download_folder = folder;
            st.save();
        }
    }

    pub fn set_auto_liked(&self, on: bool) {
        if self.downloads.set_auto_liked(on) {
            let mut st = self.settings.lock().unwrap();
            st.auto_liked = on;
            st.save();
        }
    }

    pub fn set_audio_format(&self, format: &str) {
        if self.downloads.set_audio_format(format) {
            let fmt = self.downloads.audio_format();
            let mut st = self.settings.lock().unwrap();
            st.audio_format = fmt;
            st.save();
        }
    }

    pub fn set_video_format(&self, format: &str) {
        if self.downloads.set_video_format(format) {
            let fmt = self.downloads.video_format();
            let mut st = self.settings.lock().unwrap();
            st.video_format = fmt;
            st.save();
        }
    }

    pub fn set_discord_enabled(&self, on: bool) {
        self.discord.set_enabled(on);
        let mut st = self.settings.lock().unwrap();
        if st.discord_enabled != on {
            st.discord_enabled = on;
            st.save();
        }
    }

    pub fn set_radio(&self, mode: &str) {
        {
            let mut st = self.settings.lock().unwrap();
            if st.radio != mode {
                st.radio = mode.to_string();
                st.save();
            }
        }
        self.player.check_autoplay();
    }

    pub fn trust_skin(&self, id: &str) {
        self.skins.trust(id);
        let info = self.skins.skin(id);
        if !info.dir.is_empty() {
            let hash = skins::fingerprint(&info.dir);
            self.settings
                .lock()
                .unwrap()
                .set_skin_trusted_hash(id, &hash);
        }
    }

    pub fn shutdown(&self) {
        if self.shared.shut_down.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut eq) = self.shared.eq_task.lock()
            && let Some(h) = eq.take()
        {
            h.abort();
        }
        if let Ok(mut tasks) = self.shared.pump_tasks.lock() {
            for h in tasks.drain(..) {
                h.abort();
            }
        }
        self.together.leave();
        self.player.close();
        self.spotify.shutdown();
        self.settings.lock().unwrap().save();
    }
}

impl Drop for AppCore {
    fn drop(&mut self) {
        self.shutdown();
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AppCore>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    struct TestRoot {
        dir: PathBuf,
        _guard: paths::TestRootGuard,
    }

    impl TestRoot {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("orang_hub_test_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let guard = paths::lock_test_root(dir.clone());
            Self { dir, _guard: guard }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn mk_track(source: &str, id: &str, title: &str) -> Track {
        Track {
            source: source.into(),
            id: id.into(),
            title: title.into(),
            artist: "Test Artist".into(),
            duration: 180.0,
            ..Default::default()
        }
    }

    #[test]
    fn hub_lifecycle_playlist_queue_eq_speed_and_toasts() {
        let _root = TestRoot::new();
        let core = AppCore::create_internal(false).expect("AppCore initializes");
        core.player.set_offline(true);

        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        core.set_repaint_callback(Arc::new(move || {
            repaints_cb.fetch_add(1, Ordering::SeqCst);
        }));

        assert_eq!(core.sleep_minutes(), 0);
        assert!(!core.is_fading());

        core.set_eq([1.26, -3.44, 0.0, 25.0, -25.0, 0.0, 0.0, 0.0, 0.0, 2.55]);
        let eq = core.settings.lock().unwrap().eq;
        assert_eq!(eq[0], 1.3);
        assert_eq!(eq[1], -3.4);
        assert_eq!(eq[3], 20.0);
        assert_eq!(eq[4], -20.0);
        assert_eq!(eq[9], 2.6);

        let t1 = mk_track("youtube", "dQw4w9WgXcQ", "Song One");
        let t2 = mk_track("youtube", "A2VpR8HahKc", "Song Two");
        core.settings.lock().unwrap().set_shuffled("playlist:7", true);
        core.play_list(vec![t1.clone(), t2.clone()], Some(0), "playlist:7");
        assert_eq!(core.player.origin(), "playlist:7");
        assert!(core.player.shuffle());
        assert_eq!(core.player.queue().len(), 2);

        core.player.set_speed(1.5);
        assert!(!core.song_has_speed());
        core.set_song_speed(true);
        assert!(core.song_has_speed());
        core.set_song_speed(false);
        assert!(!core.song_has_speed());

        core.import_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
        let events = core.poll_events();
        assert!(events.iter().any(|e| matches!(
            e,
            UiNotification::Toast { text, kind: ToastKind::Error }
                if text.contains("Log in to Spotify")
        )));
        assert!(repaints.load(Ordering::SeqCst) > 0);

        // a link from the browser only asks
        core.poll_events();
        core.shared.open_cli_args(&["orangplayer://join/AbCdEf0123456789_-abcd".to_string()]);
        assert!(!core.together.snapshot().active);
        assert!(core.poll_events().iter().any(|n| matches!(n, UiNotification::AskToJoin(c) if c == "AbCdEf0123456789_-abcd")));

        core.shared.open_cli_args(&["--audio".to_string()]);
        assert!(core.player.audio_only());

        assert_eq!(sponsorblock_name("selfpromo"), "self-promo");
        assert_eq!(sponsorblock_name("interaction"), "subscribe reminder");
        assert_eq!(sponsorblock_name("music_offtopic"), "non-music part");
        assert_eq!(sponsorblock_name("custom"), "custom");

        core.set_sleep_minutes(-1);
        assert_eq!(core.sleep_minutes(), -1);
        core.shared.on_track_finished();
        assert_eq!(core.sleep_minutes(), 0);
        assert!(core.is_fading());
        core.set_sleep_minutes(0);
        assert!(!core.is_fading());

        core.shutdown();
        assert!(paths::settings_file().exists());
    }

    #[test]
    fn a_song_change_between_too_many_events_is_seen() {
        use crate::player::tests::{wait_until, write_silent_wav};
        let root = TestRoot::new();
        let core = AppCore::create_internal(false).expect("AppCore initializes");
        let songs: Vec<Track> = (0..3)
            .map(|i| {
                let wav = root.dir.join(format!("{i}.wav"));
                write_silent_wav(&wav, 60_000);
                tracks::local_track(&wav)
            })
            .collect();
        core.settings.lock().unwrap().song_speeds.insert(songs[1].key(), 1.5);
        core.player.play_tracks(songs.clone(), 0, "", Some(false));
        let last = || core.library.recent_tracks(1).first().map(Track::key).unwrap_or_default();
        wait_until("the first song", || last() == songs[0].key());
        core.poll_events();

        // the pump waits here, and only the last 256 events are kept for it
        let busy = core.shared.repaint_cb.write().unwrap();
        core.player.notify_frame_ready();
        std::thread::sleep(Duration::from_millis(200));
        core.player.play_at(1);
        for _ in 0..600 {
            core.player.notify_frame_ready();
        }
        drop(busy);
        wait_until("the second song in the history", || core.library.play_counts().contains_key(&songs[1].key()));
        wait_until("its own speed", || core.player.speed() == 1.5);
        // the window hears of it last
        wait_until("the news for the window", || core.poll_events().iter().any(|n| matches!(n, UiNotification::TrackChanged(Some(t)) if t.key() == songs[1].key())));
        core.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn spotify_trouble_keeps_the_likes() {
        use std::os::unix::fs::PermissionsExt;
        let root = TestRoot::new();
        let core = AppCore::create_internal(false).expect("AppCore initializes");
        for id in ["a", "b"] {
            core.library.set_liked(&mk_track("spotify", id, "Song"), true);
        }
        let answer = root.dir.join("answer");
        let bin = root.dir.join("helper");
        let script = r#"#!/bin/sh
echo '{"event":"status","loggedIn":true}'
while read -r line; do
    id=${line##*\"id\":}
    id=${id%%[!0-9]*}
    case $line in
        *'"liked"'*) read -r said < ANSWER; [ "$said" = crash ] && exit 1; echo "{\"id\":$id,$said}" ;;
        *) echo "{\"id\":$id,\"error\":\"no\"}" ;;
    esac
done
"#;
        std::fs::write(&bin, script.replace("ANSWER", &answer.to_string_lossy())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let set = |s: &str| std::fs::write(&answer, format!("{s}\n")).unwrap();
        let liked = || ["a", "b"].map(|id| core.library.is_liked(&format!("spotify:{id}")));

        set(r#""error":"offline""#);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let spotify = SpotifyService::with_program(core.runtime_handle(), tx, Some(bin));
        // true when a list came, false when it was refused
        let mut answered = || {
            core.runtime_handle().block_on(async {
                tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        let ev = rx.recv().await.expect("helper events");
                        let done = match &ev {
                            SpotifyEvent::LikedLoaded(_) => Some(true),
                            SpotifyEvent::Error(e) if e.contains("likes") => Some(false),
                            _ => None,
                        };
                        handle_spotify_event(&core.shared, ev);
                        if let Some(done) = done {
                            return done;
                        }
                    }
                })
                .await
                .expect("an answer about likes")
            })
        };
        assert!(!answered());
        for bad in [r#""result":null"#, r#""result":{"error":429}"#, r#""result":[{}]"#, r#""result":["a"]"#] {
            set(bad);
            spotify.refresh();
            assert!(!answered(), "{bad}");
            assert_eq!(liked(), [true, true], "{bad}");
        }
        // the helper dies on the way, and then a comes without its title
        set("crash");
        spotify.refresh();
        assert!(!answered());
        assert_eq!(liked(), [true, true]);
        set(r#""result":[{"source":"spotify","id":"a"},{"source":"spotify","id":"b","title":"Song"}]"#);
        while !answered() {}
        assert_eq!(liked(), [true, true]);
        // a good answer still removes
        set(r#""result":[{"source":"spotify","id":"a","title":"Song"}]"#);
        spotify.refresh();
        assert!(answered());
        assert_eq!(liked(), [true, false]);
        spotify.shutdown();
        core.shutdown();
    }

    #[test]
    fn hub_event_wiring_mpris_search_youtube_and_sleep_fade() {
        let _root = TestRoot::new();
        let core = AppCore::create_internal(false).expect("AppCore initializes");
        core.player.set_offline(true);

        handle_mpris_command(&core.shared, MprisCommand::Raise);
        handle_mpris_command(&core.shared, MprisCommand::Quit);
        handle_mpris_command(&core.shared, MprisCommand::SetLoopStatus("Track".into()));
        handle_mpris_command(&core.shared, MprisCommand::SetShuffle(true));
        handle_mpris_command(&core.shared, MprisCommand::SetRate(1.25));
        assert_eq!(core.player.repeat(), "one");
        assert!(core.player.shuffle());
        assert!((core.player.speed() - 1.25).abs() < 1e-6);

        let notifs = core.poll_events();
        assert!(notifs.iter().any(|n| matches!(n, UiNotification::RaiseWindow)));
        assert!(notifs.iter().any(|n| matches!(n, UiNotification::QuitApp)));

        let t1 = mk_track("ytmusic", "abcdefghijk", "Imported Song");
        handle_search_event(
            &core.shared,
            SearchEvent::LinkResolved {
                url: "https://example.com/pl".into(),
                title: "My Import".into(),
                tracks: vec![t1.clone()],
            },
        );
        let notifs = core.poll_events();
        let pl_id = notifs.iter().find_map(|n| match n {
            UiNotification::NavigateToPlaylist(id) => Some(*id),
            _ => None,
        });
        assert!(pl_id.is_some_and(|id| id > 0));
        assert!(notifs.iter().any(|n| matches!(
            n,
            UiNotification::Toast { text, kind: ToastKind::Info } if text == "Imported 1 song"
        )));

        let local_yt = mk_track("ytmusic", "localOnly11", "Local Like");
        let remote_yt = mk_track("ytmusic", "remoteOnly1", "Remote Like");
        core.library.set_liked(&local_yt, true);
        handle_youtube_event(
            &core.shared,
            YouTubeEvent::LikesLoaded {
                tracks: vec![remote_yt.clone()],
                should_merge: true,
            },
        );
        assert!(core.library.is_liked(&local_yt.key()));
        assert!(core.library.is_liked(&remote_yt.key()));

        core.settings.lock().unwrap().volume = 75.0;
        {
            let mut st = core.shared.sleep.lock().unwrap();
            st.fading = true;
            st.fade_from = 75.0;
            st.fade_step = 39;
            st.next_fade_tick = Some(Instant::now() - Duration::from_millis(1));
        }
        core.tick_timers();
        assert!(!core.is_fading());
        assert_eq!(core.settings.lock().unwrap().volume, 75.0);

        core.shutdown();
    }
}
