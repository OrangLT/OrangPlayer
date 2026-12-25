use crate::mpv_ffi::{self, *};
use crate::paths;
use crate::tracks::{self, Track};
use crate::ytdlp::Try;
use rand::RngExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::broadcast;
use tokio::task::JoinHandle as TokioJoinHandle;

const TEMPO_FILTER: &str = "@orangtempo:rubberband=engine=finer:pitch=quality";
const SILENCE_FILTER: &str = "@orangsilence:lavfi=[silencedetect=n=-50dB:d=0.5]";

// the others open the sound card directly and lock every other app out
#[cfg(target_os = "linux")]
fn sound_outputs() -> &'static str {
    // mpv brings the library along, so nothing has to be loaded for this
    let ask = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"pw_get_library_version".as_ptr()) };
    if ask.is_null() {
        return outputs_for("");
    }
    let ask: unsafe extern "C" fn() -> *const c_char = unsafe { std::mem::transmute(ask) };
    outputs_for(&unsafe { CStr::from_ptr(ask()) }.to_string_lossy())
}

/// PipeWire 1.5 up to 1.6.11 can hang mpv forever when its server is gone (their issue 5581), pulse reaches the same server
#[cfg(target_os = "linux")]
fn outputs_for(pipewire: &str) -> &'static str {
    let version: Vec<u32> = pipewire.split('.').map_while(|n| n.parse().ok()).collect();
    if version >= vec![1, 5] && version < vec![1, 6, 12] { "pulse,alsa" } else { "pipewire,pulse,alsa" }
}

const OBSERVED_PROPERTIES: &[(&str, mpv_format)] = &[
    ("time-pos", MPV_FORMAT_DOUBLE),
    ("duration", MPV_FORMAT_DOUBLE),
    ("pause", MPV_FORMAT_FLAG),
    ("idle-active", MPV_FORMAT_FLAG),
    ("paused-for-cache", MPV_FORMAT_FLAG),
    ("seeking", MPV_FORMAT_FLAG),
    ("volume", MPV_FORMAT_DOUBLE),
    ("mute", MPV_FORMAT_FLAG),
    ("speed", MPV_FORMAT_DOUBLE),
    ("vo-configured", MPV_FORMAT_FLAG),
    ("track-list", MPV_FORMAT_NODE),
    ("metadata", MPV_FORMAT_NODE),
    ("media-title", MPV_FORMAT_STRING),
    ("current-ao", MPV_FORMAT_STRING),
    ("af-metadata/orangsilence", MPV_FORMAT_NODE),
];

pub trait PlayerHooks: Send + Sync {
    fn file_track(&self, _path: &str) -> Option<Track> {
        None
    }
    fn local_copy(&self, _key: &str) -> Option<String> {
        None
    }
    fn recent_tracks(&self, _limit: usize) -> Vec<Track> {
        Vec::new()
    }
    fn radio_setting(&self) -> String {
        "off".to_string()
    }
    fn spotify_can_play(&self) -> bool {
        false
    }
    fn spotify_logged_in(&self) -> bool {
        false
    }
    fn spotify_play(&self, _track: &Track, _start: f64, _paused: bool) {}
    fn spotify_set_paused(&self, _paused: bool) {}
    fn spotify_seek(&self, _seconds: f64) {}
    fn spotify_stop(&self) {}
    fn spotify_set_volume(&self, _volume: f64) {}
    fn spotify_set_effects(&self, _eq: &[f64], _balance: f64, _width: f64) {}
    fn spotify_cache(&self, _track: &Track) {}
    fn spotify_preload(&self, _track: &Track) {}
    fn spotify_suggest(
        &self,
        _seeds: Vec<Track>,
        _exclude: Vec<Track>,
        _done: Box<dyn FnOnce(Vec<Track>) + Send>,
    ) {
    }
    fn search_match(&self, _track: Track, _done: Box<dyn FnOnce(String) + Send>) {}
    fn search_radio(
        &self,
        _seed: Track,
        _exclude: Vec<Track>,
        _done: Box<dyn FnOnce(Vec<Track>) + Send>,
    ) {
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultPlayerHooks;

impl PlayerHooks for DefaultPlayerHooks {}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    TrackChanged,
    QueueChanged,
    PositionChanged(f64),
    DurationChanged(f64),
    PausedChanged(bool),
    IdleChanged(bool),
    BufferingChanged(bool),
    VolumeChanged(f64),
    MutedChanged(bool),
    SpeedChanged(f64),
    AudioOnlyChanged(bool),
    HasVideoChanged,
    ShuffleChanged(bool),
    RepeatChanged(String),
    CrossfadeChanged(f64),
    SponsorBlockChanged(bool),
    TrimSilenceChanged(bool),
    Error(String),
    SegmentSkipped(String),
    Finished(Track),
    FrameReady,
    Seeked,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerSnapshot {
    pub track: Option<Track>,
    /// shared, the queue can be huge and this is taken every frame
    pub queue: Arc<Vec<Track>>,
    pub index: i32,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub idle: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub audio_only: bool,
    pub has_video: bool,
    pub can_video: bool,
    pub stream: String,
    pub shuffle: bool,
    pub repeat: String,
    pub origin: String,
    pub crossfade: f64,
    pub sponsor_block: bool,
    pub trim_silence: bool,
    pub remote: bool,
}

#[derive(Copy, Clone, PartialEq, Eq)]
struct SendMpvHandle(*mut mpv_handle);

// SAFETY: mpv is thread safe and freed only after the event thread ends
unsafe impl Send for SendMpvHandle {}
unsafe impl Sync for SendMpvHandle {}

impl SendMpvHandle {
    fn as_ptr(self) -> *mut mpv_handle {
        self.0
    }
}

struct WakeupSignal {
    pending: Mutex<bool>,
    cv: Condvar,
}

impl WakeupSignal {
    fn new() -> Self {
        Self {
            pending: Mutex::new(true),
            cv: Condvar::new(),
        }
    }

    fn notify(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = true;
            self.cv.notify_one();
        }
    }

    fn wait(&self, shutdown: &AtomicBool) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        while !*pending && !shutdown.load(Ordering::Acquire) {
            pending = match self.cv.wait(pending) {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
        }
        *pending = false;
    }
}

unsafe extern "C" fn mpv_wakeup_trampoline(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let sig = unsafe { &*(ctx as *const WakeupSignal) };
    sig.notify();
}

enum RuntimeBacking {
    Borrowed(tokio::runtime::Handle),
    Owned(tokio::runtime::Runtime),
}

impl RuntimeBacking {
    fn handle(&self) -> tokio::runtime::Handle {
        match self {
            RuntimeBacking::Borrowed(h) => h.clone(),
            RuntimeBacking::Owned(rt) => rt.handle().clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct Segment {
    start: f64,
    end: f64,
    video_duration: f64,
    category: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SessionState {
    #[serde(default)]
    queue: Arc<Vec<Track>>,
    #[serde(default)]
    unshuffled: Vec<Track>,
    #[serde(default = "default_neg_one")]
    index: i32,
    #[serde(default)]
    origin: String,
    #[serde(default)]
    position: f64,
    #[serde(default)]
    shuffle: bool,
    #[serde(default = "default_repeat")]
    repeat: String,
}

fn default_neg_one() -> i32 {
    -1
}

fn default_repeat() -> String {
    "off".to_string()
}

/// runs after the lock is released, hooks may call the player again
enum PostAction {
    Emit(PlayerEvent),
    ScheduleSave,
    ReadTitles,
    StartFadeTimer,
    StopFadeTimer,
    ScheduleSpotifyPrefetch(String),
    ScheduleRemoteRetry(String),
    RepairYtdlp,
    FetchSegments(String),
    FindSilentEnd {
        file: String,
        key: String,
        generation: u64,
    },
    CacheAudio {
        stream: String,
        file: PathBuf,
    },
    AddVideo {
        stream: String,
        key: String,
        generation: u64,
    },
    SpotifyPlay {
        track: Track,
        start: f64,
        paused: bool,
    },
    SpotifySetPaused(bool),
    SpotifySeek(f64),
    SpotifyStop,
    SpotifySetVolume(f64),
    SpotifySetEffects {
        eq: Vec<f64>,
        balance: f64,
        width: f64,
    },
    SpotifyCache(Track),
    SpotifyPreload(Track),
    SpotifySuggest {
        seeds: Vec<Track>,
        exclude: Vec<Track>,
        last: String,
    },
    SearchMatch {
        track: Track,
        key: String,
        title: String,
    },
    SearchRadio {
        seed: Track,
        exclude: Vec<Track>,
        last: String,
    },
}

fn ensure_c_numeric_locale() {
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
}

fn mpv_set_opt(h: SendMpvHandle, key: &str, val: &str) {
    let Ok(k) = CString::new(key) else { return };
    let Ok(v) = CString::new(val) else { return };
    unsafe {
        mpv_set_option_string(h.as_ptr(), k.as_ptr(), v.as_ptr());
    }
}

fn mpv_cmd_async(h: SendMpvHandle, args: &[&str]) {
    #[cfg(windows)]
    let long = args.get(1).map(|a| crate::win::long_path(a)).unwrap_or_default();
    #[cfg(windows)]
    let args = &args.iter().enumerate().map(|(i, a)| if i == 1 && args[0] == "loadfile" { long.as_str() } else { a }).collect::<Vec<_>>()[..];
    let mut cstrings = Vec::with_capacity(args.len());
    for a in args {
        let Ok(c) = CString::new(*a) else { return };
        cstrings.push(c);
    }
    let mut argv: Vec<*const c_char> = cstrings.iter().map(|c| c.as_ptr()).collect();
    argv.push(std::ptr::null());
    unsafe {
        mpv_command_async(h.as_ptr(), 0, argv.as_ptr());
    }
}

fn mpv_set_flag(h: SendMpvHandle, name: &str, val: bool) {
    let Ok(k) = CString::new(name) else { return };
    let mut flag: c_int = if val { 1 } else { 0 };
    unsafe {
        mpv_set_property(
            h.as_ptr(),
            k.as_ptr(),
            MPV_FORMAT_FLAG,
            (&mut flag as *mut c_int).cast(),
        );
    }
}

fn mpv_set_flag_async(h: SendMpvHandle, name: &str, val: bool) {
    let Ok(k) = CString::new(name) else { return };
    let mut flag: c_int = if val { 1 } else { 0 };
    unsafe {
        mpv_set_property_async(
            h.as_ptr(),
            0,
            k.as_ptr(),
            MPV_FORMAT_FLAG,
            (&mut flag as *mut c_int).cast(),
        );
    }
}

fn mpv_set_double(h: SendMpvHandle, name: &str, mut val: f64) {
    let Ok(k) = CString::new(name) else { return };
    unsafe {
        mpv_set_property(
            h.as_ptr(),
            k.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut val as *mut c_double).cast(),
        );
    }
}

fn mpv_set_double_async(h: SendMpvHandle, name: &str, mut val: f64) {
    let Ok(k) = CString::new(name) else { return };
    unsafe {
        mpv_set_property_async(
            h.as_ptr(),
            0,
            k.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut val as *mut c_double).cast(),
        );
    }
}

fn mpv_set_str(h: SendMpvHandle, name: &str, val: &str) {
    let Ok(k) = CString::new(name) else { return };
    let Ok(v) = CString::new(val) else { return };
    unsafe {
        mpv_set_property_string(h.as_ptr(), k.as_ptr(), v.as_ptr());
    }
}

fn observe_handle(h: SendMpvHandle, wakeup: &Arc<WakeupSignal>) {
    for &(name, fmt) in OBSERVED_PROPERTIES {
        if let Ok(c) = CString::new(name) {
            unsafe {
                mpv_observe_property(h.as_ptr(), 0, c.as_ptr(), fmt);
            }
        }
    }
    let ctx = Arc::as_ptr(wakeup) as *mut c_void;
    unsafe {
        mpv_set_wakeup_callback(h.as_ptr(), Some(mpv_wakeup_trampoline), ctx);
    }
}

fn cache_file_path(t: &Track) -> PathBuf {
    let hash = hex::encode(Sha1::digest(t.key().as_bytes()));
    paths::audio_cache_dir().join(hash)
}

fn cached_format(path: &Path) -> &'static str {
    let Ok(mut f) = fs::File::open(path) else {
        return "";
    };
    let mut buf = [0u8; 16];
    let Ok(n) = f.read(&mut buf) else {
        return "";
    };
    tracks::container_format(&buf[..n])
}

fn video_id(t: &Track) -> Option<&str> {
    match t.source.as_str() {
        "youtube" | "ytmusic" => (!t.id.is_empty()).then_some(t.id.as_str()),
        "spotify" => (!t.yt_match.is_empty()).then_some(t.yt_match.as_str()),
        _ => None,
    }
}

fn json_to_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn evict_stale_cache(dir: &Path) {
    let cutoff: SystemTime = chrono::Local::now()
        .checked_sub_months(chrono::Months::new(5))
        .map(SystemTime::from)
        .unwrap_or_else(|| {
            SystemTime::now()
                .checked_sub(Duration::from_secs(150 * 86_400))
                .unwrap_or(SystemTime::UNIX_EPOCH)
        });
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                if modified < cutoff {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
}

fn string_property(p: &mpv_event_property, name: &CStr) -> Option<String> {
    if p.name.is_null() || p.format != MPV_FORMAT_STRING || p.data.is_null() {
        return None;
    }
    unsafe {
        let text = *(p.data as *const *const c_char);
        (CStr::from_ptr(p.name) == name && !text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
    }
}

// opened from outside the library, tags not read yet
fn only_file_name(t: &Track) -> bool {
    t.source == "local" && !t.tagged && t.artist.is_empty() && t.duration <= 0.0
}

fn merge_track_tags(q: &mut Track, tags: Track) {
    if !tags.title.is_empty() {
        q.title = tags.title;
    }
    if q.artist.is_empty() && !tags.artist.is_empty() {
        q.artist = tags.artist;
    }
    if q.album.is_empty() && !tags.album.is_empty() {
        q.album = tags.album;
    }
    if q.album_artist.is_empty() && !tags.album_artist.is_empty() {
        q.album_artist = tags.album_artist;
    }
    if q.genre.is_empty() && !tags.genre.is_empty() {
        q.genre = tags.genre;
    }
    if q.isrc.is_empty() && !tags.isrc.is_empty() {
        q.isrc = tags.isrc;
    }
    if q.art.is_empty() && !tags.art.is_empty() {
        q.art = tags.art;
    }
    if q.description.is_empty() && !tags.description.is_empty() {
        q.description = tags.description;
    }
    if q.path.is_empty() && !tags.path.is_empty() {
        q.path = tags.path;
    }
    if q.url.is_empty() && !tags.url.is_empty() {
        q.url = tags.url;
    }
    if q.track_no == 0 && tags.track_no != 0 {
        q.track_no = tags.track_no;
    }
    if q.disc_no == 0 && tags.disc_no != 0 {
        q.disc_no = tags.disc_no;
    }
    if q.year == 0 && tags.year != 0 {
        q.year = tags.year;
    }
    if q.duration <= 0.0 && tags.duration > 0.0 {
        q.duration = tags.duration;
    }
    if q.mtime == 0 && tags.mtime != 0 {
        q.mtime = tags.mtime;
    }
    if !q.album_from_folder && tags.album_from_folder {
        q.album_from_folder = true;
    }
    for (k, v) in tags.extra {
        let missing_or_empty = match q.extra.get(&k) {
            None => true,
            Some(Value::Null) => true,
            Some(Value::String(s)) => s.is_empty(),
            _ => false,
        };
        if missing_or_empty {
            q.extra.insert(k, v);
        }
    }
}

fn apply_json_fields(track: &Track, fields: &Map<String, Value>) -> Option<Track> {
    let mut obj = match serde_json::to_value(track).ok()? {
        Value::Object(m) => m,
        _ => return None,
    };
    for (k, v) in fields {
        obj.insert(k.clone(), v.clone());
    }
    serde_json::from_value(Value::Object(obj)).ok()
}

struct PlayerInner {
    mpv: Option<SendMpvHandle>,
    aux: Option<SendMpvHandle>,
    active: Option<SendMpvHandle>,
    fade_out: Option<SendMpvHandle>,
    destroyed: bool,
    wakeup: Arc<WakeupSignal>,

    af: String,
    // shared with every snapshot, copied only when it changes
    queue: Arc<Vec<Track>>,
    unshuffled: Vec<Track>,
    index: i32,
    position: f64,
    duration: f64,
    volume: f64,
    speed: f64,
    paused: bool,
    idle: bool,
    buffering: bool,
    muted: bool,
    audio_only: bool,
    has_video: bool,
    file_has_video: bool,
    shuffle: bool,
    remote: bool,
    shared: bool,
    offline: bool,
    rate: f64,
    skip: f64,
    trim_silence: bool,

    preloaded: i32,
    preloaded_url: String,
    crossfade: f64,
    fading: bool,
    no_fade: bool,
    fade_clock: Option<Instant>,

    repeat: String,
    autoplay_for: String,
    origin: String,
    errors_in_a_row: i32,
    last_error: String,
    tried: (String, Try),
    ytdlp: String,
    sponsor_block: bool,
    segments: Vec<Segment>,

    matching: HashSet<String>,
    failed_matches: HashSet<String>,
    waiting_for: String,
    wait_start: f64,
    stream: String,

    caching: bool,
    uncacheable: HashSet<String>,
    audible_end: f64,
    resume_at: f64,

    video_fetch_gen: u64,
    silence_scan_gen: u64,
    in_preload_next: bool,
    session_dirty: bool,
    reading_titles: bool,

    // per mpv instance, true when it plays into nothing
    silent: [bool; 2],
    had_sound_server: bool,
    sound_tries: u32,
    sound_try_at: Instant,
}

impl PlayerInner {
    fn new(mpv: SendMpvHandle, wakeup: Arc<WakeupSignal>) -> Self {
        Self {
            mpv: Some(mpv),
            aux: None,
            active: Some(mpv),
            fade_out: None,
            destroyed: false,
            wakeup,

            af: String::new(),
            queue: Arc::default(),
            unshuffled: Vec::new(),
            index: -1,
            position: 0.0,
            duration: 0.0,
            volume: 100.0,
            speed: 1.0,
            paused: false,
            idle: true,
            buffering: false,
            muted: false,
            audio_only: false,
            has_video: false,
            file_has_video: false,
            shuffle: false,
            remote: false,
            shared: false,
            offline: false,
            rate: 1.0,
            skip: 1.0,
            trim_silence: false,

            preloaded: -1,
            preloaded_url: String::new(),
            crossfade: 0.0,
            fading: false,
            no_fade: false,
            fade_clock: None,

            repeat: "off".to_string(),
            autoplay_for: String::new(),
            origin: String::new(),
            errors_in_a_row: 0,
            last_error: String::new(),
            tried: (String::new(), Try::Fast),
            ytdlp: tracks::ytdlp(),
            sponsor_block: true,
            segments: Vec::new(),

            matching: HashSet::new(),
            failed_matches: HashSet::new(),
            waiting_for: String::new(),
            wait_start: 0.0,
            stream: String::new(),

            caching: false,
            uncacheable: HashSet::new(),
            audible_end: 0.0,
            resume_at: 0.0,

            video_fetch_gen: 0,
            silence_scan_gen: 0,
            in_preload_next: false,
            session_dirty: false,
            reading_titles: false,

            silent: [false; 2],
            had_sound_server: false,
            sound_tries: 0,
            sound_try_at: Instant::now(),
        }
    }

    fn handles(&self) -> [Option<SendMpvHandle>; 2] {
        [self.mpv, self.aux]
    }

    fn played(&self) -> f64 {
        self.speed * self.rate * self.skip
    }

    fn track(&self) -> Option<Track> {
        if self.index >= 0 && (self.index as usize) < self.queue.len() {
            Some(self.queue[self.index as usize].clone())
        } else {
            None
        }
    }

    fn can_video(&self) -> bool {
        let src = self
            .track()
            .map(|t| t.source)
            .unwrap_or_default();
        self.stream == "youtube" || ((src == "local" || src == "url") && self.file_has_video)
    }

    fn queue_mut(&mut self) -> &mut Vec<Track> {
        Arc::make_mut(&mut self.queue)
    }

    fn snapshot(&self) -> PlayerSnapshot {
        PlayerSnapshot {
            track: self.track(),
            queue: self.queue.clone(),
            index: self.index,
            position: self.position,
            duration: self.duration,
            paused: self.paused,
            idle: self.idle,
            buffering: self.buffering,
            volume: self.volume,
            muted: self.muted,
            speed: self.speed,
            audio_only: self.audio_only,
            has_video: self.has_video && !self.remote,
            can_video: self.can_video(),
            stream: self.stream.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat.clone(),
            origin: self.origin.clone(),
            crossfade: self.crossfade,
            sponsor_block: self.sponsor_block,
            trim_silence: self.trim_silence,
            remote: self.remote,
        }
    }

    fn emit(&mut self, event: PlayerEvent, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        let is_track = matches!(event, PlayerEvent::TrackChanged);
        let is_queue = matches!(event, PlayerEvent::QueueChanged);
        let is_repeat = matches!(event, PlayerEvent::RepeatChanged(_));
        let is_save_trigger = matches!(
            event,
            PlayerEvent::QueueChanged
                | PlayerEvent::TrackChanged
                | PlayerEvent::ShuffleChanged(_)
                | PlayerEvent::RepeatChanged(_)
                | PlayerEvent::PausedChanged(_)
        );

        actions.push(PostAction::Emit(event));

        if is_save_trigger {
            self.session_dirty = true;
            actions.push(PostAction::ScheduleSave);
        }
        if is_track {
            self.autoplay(hooks, actions);
        }
        if is_queue || is_repeat {
            self.preload_next(hooks, actions);
        }
        if is_queue && !self.reading_titles && self.queue.iter().any(only_file_name) {
            self.reading_titles = true;
            actions.push(PostAction::ReadTitles);
        }
    }

    fn sound_output(&mut self, slot: usize, name: &str) {
        let served = matches!(name, "pipewire" | "pulse");
        self.had_sound_server |= served;
        // without the server mpv takes the bare sound card, thats wrong too
        let silent = name == "null" || (self.had_sound_server && !served);
        if silent && !self.silent[slot] {
            self.sound_try_at = Instant::now();
        }
        self.silent[slot] = silent;
        if !silent {
            self.sound_tries = 0;
        }
    }

    // mpv never opens a lost output again on its own
    fn find_sound(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        let slot = usize::from(self.active != self.mpv);
        let wait = Duration::from_secs(2 << self.sound_tries.min(4));
        if !self.silent[slot] || self.sound_try_at.elapsed() < wait {
            return;
        }
        self.sound_try_at = Instant::now();
        self.sound_tries += 1;
        self.cmd(&["ao-reload"]);
        if self.sound_tries == 2 {
            let why = if self.had_sound_server { "The sound server is not answering" } else { "No sound output found" };
            self.emit(PlayerEvent::Error(why.into()), hooks, actions);
        }
    }

    fn cmd(&self, args: &[&str]) {
        if let Some(h) = self.active {
            mpv_cmd_async(h, args);
        }
    }

    fn spare(&mut self) -> Option<SendMpvHandle> {
        if self.active != self.mpv {
            return self.mpv;
        }
        if self.aux.is_none() && !self.destroyed {
            ensure_c_numeric_locale();
            let raw = unsafe { mpv_create() };
            if raw.is_null() {
                return None;
            }
            let h = SendMpvHandle(raw);
            let cfg_dir = paths::config_dir().to_string_lossy().into_owned();
            let script_opts = format!("ytdl_hook-ytdl_path={}", tracks::ytdlp());
            mpv_set_opt(h, "vo", "null");
            mpv_set_opt(h, "vid", "no");
            mpv_set_opt(h, "terminal", "no");
            mpv_set_opt(h, "idle", "yes");
            mpv_set_opt(h, "audio-display", "no");
            mpv_set_opt(h, "audio-client-name", "orangplayer");
            mpv_set_opt(h, "audio-fallback-to-null", "yes");
            #[cfg(target_os = "linux")]
            mpv_set_opt(h, "ao", sound_outputs());
            mpv_set_opt(h, "ytdl-format", "bestaudio/best");
            mpv_set_opt(h, "config", "yes");
            mpv_set_opt(h, "config-dir", &cfg_dir);
            mpv_set_opt(h, "script-opts", &script_opts);
            mpv_set_opt(
                h,
                "stream-lavf-o",
                "reconnect_on_http_error=403,reconnect_delay_max=10",
            );
            mpv_set_opt(h, "demuxer-max-bytes", "32MiB");
            mpv_set_opt(h, "demuxer-max-back-bytes", "16MiB");
            unsafe {
                mpv_request_log_messages(h.as_ptr(), c"error".as_ptr());
            }
            if unsafe { mpv_initialize(h.as_ptr()) } < 0 {
                unsafe {
                    mpv_terminate_destroy(h.as_ptr());
                }
                return None;
            }
            observe_handle(h, &self.wakeup);
            self.aux = Some(h);
        }
        self.aux
    }

    fn sync_settings(&self, h: SendMpvHandle) {
        mpv_set_double(h, "volume", self.volume);
        mpv_set_double(h, "speed", self.played());
        mpv_set_flag(h, "mute", self.muted);
        mpv_set_flag(h, "pause", self.paused);
        if self.speed < 1.0 {
            mpv_cmd_async(h, &["af", "add", TEMPO_FILTER]);
        }
        if !self.af.is_empty() {
            mpv_cmd_async(h, &["af", "add", &self.af]);
        }
        if self.trim_silence {
            mpv_cmd_async(h, &["af", "add", SILENCE_FILTER]);
        }
    }

    fn next_index(&self) -> i32 {
        if self.index < 0 || (self.index as usize) >= self.queue.len() {
            return -1;
        }
        if self.repeat == "one" {
            self.index
        } else if (self.index as usize) + 1 < self.queue.len() {
            self.index + 1
        } else if self.repeat == "all" {
            0
        } else {
            -1
        }
    }

    fn url(&self, t: &Track) -> String {
        let stream = tracks::playable(t);
        if !stream.is_empty() && !stream.starts_with("http") {
            return stream;
        }
        let cached = cache_file_path(t);
        if cached.exists() && !cached_format(&cached).is_empty() {
            return cached.to_string_lossy().into_owned();
        }
        if !t.relay_url.is_empty() {
            return t.relay_url.clone();
        }
        stream
    }

    fn on_disk(&self, t: &Track) -> bool {
        let u = self.url(t);
        !u.is_empty() && !u.contains("://")
    }

    fn plays_remote(&self, t: &Track, hooks: &dyn PlayerHooks) -> bool {
        t.source == "spotify"
            && (t.local_path.is_empty() || !Path::new(&t.local_path).exists())
            && hooks.spotify_can_play()
            && !t.remote_failed
            && (self.speed - 1.0).abs() < 1e-6
            && !self.shared
            && !self.offline
    }

    fn needs_match(&self, t: &Track) -> bool {
        t.source == "spotify" && t.yt_match.is_empty() && !self.failed_matches.contains(&t.key())
    }

    fn file_options(&self, t: &Track) -> Vec<String> {
        let mut opts: Vec<String> = if tracks::audio_source(t) {
            vec!["vid=no".into(), "ytdl-format=bestaudio/best".into()]
        } else {
            vec![if self.audio_only {
                "vid=no".into()
            } else {
                "vid=auto".into()
            }]
        };
        let u = self.url(t);
        let cache_dir = paths::audio_cache_dir();
        let u_path = Path::new(&u);
        if u_path.starts_with(&cache_dir) && u_path != cache_dir {
            opts.push("demuxer=lavf".into());
            opts.push(format!("demuxer-lavf-format={}", cached_format(u_path)));
            opts.push("ordered-chapters=no".into());
        } else if !u.is_empty() && u == t.relay_url {
            opts.push("ytdl=no".into());
            opts.push("demuxer=lavf".into());
            opts.push(format!("demuxer-lavf-format={}", t.relay_format));
            opts.push("ordered-chapters=no".into());
        }
        if self.tried == (t.key(), Try::Unlock) {
            opts.push("ytdl-raw-options=js-runtimes=quickjs".into());
        }
        opts
    }

    fn fadeable(&self, t: &Track, hooks: &dyn PlayerHooks) -> bool {
        let u = self.url(t);
        if u.is_empty() || self.plays_remote(t, hooks) {
            return false;
        }
        self.audio_only
            || tracks::audio_source(t)
            || (!u.contains("://") && tracks::is_audio_file(&u))
    }

    fn resolve(
        &mut self,
        i: i32,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) -> Option<Track> {
        if i < 0 || (i as usize) >= self.queue.len() {
            return None;
        }
        let idx = i as usize;
        let mut q = self.queue[idx].clone();
        if q.source == "local" && !q.tagged {
            if let Some(tags) = hooks.file_track(&q.path) {
                merge_track_tags(&mut q, tags);
            }
            q.tagged = true;
            self.queue_mut()[idx] = q.clone();
            if i == self.index {
                self.emit(PlayerEvent::TrackChanged, hooks, actions);
            }
            self.emit(PlayerEvent::QueueChanged, hooks, actions);
        }
        if let Some(copy) = hooks.local_copy(&q.key()) {
            if !copy.is_empty() && q.local_path != copy {
                q.local_path = copy;
                self.queue_mut()[idx] = q.clone();
            }
        }
        Some(q)
    }

    fn update_track_with_fn(
        &mut self,
        f: impl FnOnce(&mut Track),
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        if self.index < 0 || (self.index as usize) >= self.queue.len() {
            return;
        }
        let idx = self.index as usize;
        f(&mut self.queue_mut()[idx]);
        self.emit(PlayerEvent::TrackChanged, hooks, actions);
        self.emit(PlayerEvent::QueueChanged, hooks, actions);
    }

    fn set_queue_inner(
        &mut self,
        q: Vec<Track>,
        index: i32,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        self.queue = Arc::new(q);
        // set first, the event preloads whatever comes after it
        self.index = index;
        self.unshuffled.clear();
        self.emit(PlayerEvent::QueueChanged, hooks, actions);
    }

    fn shuffle_after_current(&mut self) {
        let start = (self.index + 1).max(0) as usize;
        if self.queue.len() <= start + 1 {
            return;
        }
        let mut rng = rand::rng();
        let queue = self.queue_mut();
        for i in ((start + 1)..queue.len()).rev() {
            let j = rng.random_range(start..=i);
            queue.swap(i, j);
        }
    }

    fn maybe_crossfade(
        &mut self,
        now: bool,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        let end = if self.trim_silence && self.audible_end > 0.0 {
            self.audible_end
        } else {
            self.duration
        };
        if self.crossfade <= 0.0
            || self.fading
            || self.no_fade
            || self.duration < self.crossfade * 3.0
            || (!now && self.position < end - self.crossfade)
        {
            return;
        }
        self.no_fade = true;
        let next = self.next_index();
        let Some(t) = self.resolve(next, hooks, actions) else {
            return;
        };
        let Some(cur) = self.track() else { return };
        if next < 0
            || self.has_video
            || !self.fadeable(&cur, hooks)
            || !self.fadeable(&t, hooks)
        {
            return;
        }
        let Some(in_h) = self.spare() else { return };
        self.cmd(&["playlist-clear"]);
        self.fade_out = self.active;
        self.active = Some(in_h);
        self.sync_settings(in_h);
        mpv_set_double(in_h, "volume", 0.0);
        let mut opts = self.file_options(&t);
        opts.push("vid=no".into());
        opts.push("ytdl-format=bestaudio/best".into());
        opts.push("pause=no".into());
        let opts_str = opts.join(",");
        let next_url = self.url(&t);
        mpv_cmd_async(in_h, &["loadfile", &next_url, "replace", "-1", &opts_str]);
        self.fading = true;
        self.fade_clock = None;
        self.preloaded = -1;
        self.preloaded_url.clear();
        self.emit(PlayerEvent::Finished(cur), hooks, actions);
        self.index = next;
        self.started_file(&t, 0.0, hooks, actions);
        self.emit(PlayerEvent::TrackChanged, hooks, actions);
        actions.push(PostAction::StartFadeTimer);
    }

    fn fade_step(&mut self, actions: &mut Vec<PostAction>) {
        if !self.fading {
            return;
        }
        let p = match self.fade_clock {
            Some(t0) if self.crossfade > 0.0 => (t0.elapsed().as_secs_f64() / self.crossfade).min(1.0),
            Some(_) => 1.0,
            None => 0.0,
        };
        let in_v = self.volume * p;
        let out_v = self.volume * (1.0 - p);
        if let Some(a) = self.active {
            mpv_set_double_async(a, "volume", in_v);
        }
        if let Some(fo) = self.fade_out {
            mpv_set_double_async(fo, "volume", out_v);
        }
        if p >= 1.0 {
            self.end_fade(actions);
        }
    }

    fn end_fade(&mut self, actions: &mut Vec<PostAction>) {
        if !self.fading {
            return;
        }
        self.fading = false;
        actions.push(PostAction::StopFadeTimer);
        if let Some(fo) = self.fade_out.take() {
            mpv_cmd_async(fo, &["stop"]);
            self.sync_settings(fo);
        }
        if let Some(a) = self.active {
            mpv_set_double_async(a, "volume", self.volume);
        }
    }

    fn silence(
        &mut self,
        meta: &Map<String, Value>,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        let start = meta
            .get("lavfi.silence_start")
            .map(json_to_f64)
            .unwrap_or(0.0);
        let silent = meta.contains_key("lavfi.silence_start")
            && (!meta.contains_key("lavfi.silence_end")
                || start
                    > meta
                        .get("lavfi.silence_end")
                        .map(json_to_f64)
                        .unwrap_or(0.0));
        let ending = self.duration > 60.0 && start > self.duration - 30.0;
        if silent && ending && self.trim_silence && !self.shared && self.crossfade > 0.0 {
            self.maybe_crossfade(true, hooks, actions);
            if self.fading {
                return;
            }
        }
        let skip = if silent && (start < 1.0 || ending) && self.trim_silence && !self.shared {
            10.0
        } else {
            1.0
        };
        if skip == self.skip {
            return;
        }
        self.skip = skip;
        if let Some(a) = self.active {
            mpv_set_double_async(a, "speed", self.played());
        }
    }

    fn find_silent_end(&mut self, t: &Track, actions: &mut Vec<PostAction>) {
        self.audible_end = 0.0;
        self.silence_scan_gen = self.silence_scan_gen.wrapping_add(1);
        let file = self.url(t);
        if !self.trim_silence
            || self.crossfade <= 0.0
            || file.is_empty()
            || file.contains("://")
            || !Path::new(&file).exists()
        {
            return;
        }
        actions.push(PostAction::FindSilentEnd {
            file,
            key: t.key(),
            generation: self.silence_scan_gen,
        });
    }

    fn started_file(
        &mut self,
        t: &Track,
        start: f64,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        self.no_fade = false;
        self.find_silent_end(t, actions);
        if self.skip != 1.0 {
            self.skip = 1.0;
            if let Some(a) = self.active {
                mpv_set_double_async(a, "speed", self.played());
            }
        }
        self.segments.clear();
        self.file_has_video = false;
        self.stream = if t.source == "spotify" {
            "youtube".to_string()
        } else {
            t.source.clone()
        };
        self.position = start;
        self.duration = t.duration;
        self.emit(PlayerEvent::PositionChanged(self.position), hooks, actions);
        self.emit(PlayerEvent::DurationChanged(self.duration), hooks, actions);
        self.emit(PlayerEvent::HasVideoChanged, hooks, actions);

        let cached = cache_file_path(t);
        if cached.exists() {
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&cached) {
                let _ = f.set_modified(SystemTime::now());
            }
        }
        if self.sponsor_block {
            if let Some(id) = video_id(t) {
                if tracks::playable(t).starts_with("http") {
                    actions.push(PostAction::FetchSegments(id.to_string()));
                }
            }
        }
        self.add_video(t, actions);
    }

    fn add_video(&mut self, t: &Track, actions: &mut Vec<PostAction>) {
        self.video_fetch_gen = self.video_fetch_gen.wrapping_add(1);
        let stream = tracks::playable(t);
        if self.audio_only
            || tracks::audio_source(t)
            || !stream.starts_with("http")
            || self.url(t) == stream
        {
            return;
        }
        actions.push(PostAction::AddVideo {
            stream,
            key: t.key(),
            generation: self.video_fetch_gen,
        });
    }

    fn find_match(&mut self, t: &Track, actions: &mut Vec<PostAction>) {
        let key = t.key();
        if self.matching.contains(&key) {
            return;
        }
        self.matching.insert(key.clone());
        actions.push(PostAction::SearchMatch {
            track: t.clone(),
            key,
            title: t.title.clone(),
        });
    }

    fn cache_audio(&mut self, t: &Track, actions: &mut Vec<PostAction>) {
        let stream = tracks::playable(t);
        let file = cache_file_path(t);
        let file_str = file.to_string_lossy().into_owned();
        if self.caching
            || self.offline
            || !stream.starts_with("http")
            || t.source == "url"
            || file.exists()
            || self.uncacheable.contains(&file_str)
        {
            return;
        }
        paths::ensure_dir(&paths::audio_cache_dir());
        self.caching = true;
        actions.push(PostAction::CacheAudio { stream, file });
    }

    fn cache_ahead(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.idle || self.index < 0 || (self.index as usize) >= self.queue.len() || self.offline {
            return;
        }
        for i in [self.next_index(), self.index] {
            if i < 0 {
                continue;
            }
            let Some(t) = self.resolve(i, hooks, actions) else {
                continue;
            };
            if self.on_disk(&t) {
                continue;
            }
            if self.needs_match(&t) {
                self.find_match(&t, actions);
            } else {
                self.cache_audio(&t, actions);
            }
        }
    }

    fn preload_next(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.in_preload_next {
            return;
        }
        self.in_preload_next = true;
        self.cache_ahead(hooks, actions);
        if !self.remote && !self.idle && self.index >= 0 && (self.index as usize) < self.queue.len() {
            let next = self.next_index();
            let resolved = self.resolve(next, hooks, actions);
            let is_remote = next < 0
                || resolved
                    .as_ref()
                    .map(|t| self.plays_remote(t, hooks) || (self.offline && !self.on_disk(t)))
                    .unwrap_or(true);
            let next_url = if is_remote {
                String::new()
            } else {
                resolved.as_ref().map(|t| self.url(t)).unwrap_or_default()
            };
            if !is_remote && next_url.is_empty() {
                if let Some(ref t) = resolved {
                    if self.needs_match(t) {
                        self.find_match(t, actions);
                    }
                }
            }
            if !(next == self.preloaded && next_url == self.preloaded_url) {
                self.cmd(&["playlist-clear"]);
                self.preloaded = if next_url.is_empty() { -1 } else { next };
                self.preloaded_url = next_url.clone();
                if !next_url.is_empty() {
                    if let Some(ref t) = resolved {
                        let opts = self.file_options(t).join(",");
                        self.cmd(&["loadfile", &next_url, "append", "-1", &opts]);
                    }
                }
            }
        }
        self.in_preload_next = false;
    }

    fn autoplay(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.shared
            || self.index < 0
            || (self.index as usize) + 1 != self.queue.len()
            || self.repeat != "off"
        {
            return;
        }
        let radio = hooks.radio_setting();
        let spotify = radio == "spotify";
        if radio == "off" || radio.is_empty() || (spotify && !hooks.spotify_logged_in()) {
            return;
        }
        let Some(last_track) = self.queue.last().cloned() else {
            return;
        };
        let last = last_track.key();
        if last == self.autoplay_for {
            return;
        }
        self.autoplay_for = last.clone();
        let mut recent = self.queue.to_vec();
        recent.extend(hooks.recent_tracks(100));
        if spotify {
            let start = self.queue.len().saturating_sub(5);
            let seeds = self.queue[start..].to_vec();
            actions.push(PostAction::SpotifySuggest {
                seeds,
                exclude: recent,
                last,
            });
        } else {
            actions.push(PostAction::SearchRadio {
                seed: last_track,
                exclude: recent,
                last,
            });
        }
    }

    fn skip_offline(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        let len = self.queue.len();
        for n in 1..len {
            let mut i = (self.index.max(0) as usize) + n;
            if i >= len {
                if self.repeat != "all" {
                    break;
                }
                i -= len;
            }
            if let Some(t) = self.resolve(i as i32, hooks, actions) {
                if self.on_disk(&t) {
                    let msg = if n == 1 {
                        "You're offline, skipped 1 song that isn't saved on this computer"
                            .to_string()
                    } else {
                        format!(
                            "You're offline, skipped {n} songs that aren't saved on this computer"
                        )
                    };
                    self.emit(PlayerEvent::Error(msg), hooks, actions);
                    self.play_at_inner(i, hooks, actions);
                    return;
                }
            }
        }
        self.stop_inner(hooks, actions);
        self.emit(
            PlayerEvent::Error(
                "You're offline, and nothing left in the queue is saved on this computer"
                    .to_string(),
            ),
            hooks,
            actions,
        );
    }

    fn load_inner(
        &mut self,
        start: f64,
        keep_paused: bool,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        let Some(t) = self.resolve(self.index, hooks, actions) else {
            return;
        };
        if self.offline && !self.on_disk(&t) {
            self.skip_offline(hooks, actions);
            return;
        }
        let remote = self.plays_remote(&t, hooks);
        let u = if remote { String::new() } else { self.url(&t) };
        let matching = !remote && u.is_empty() && self.needs_match(&t);
        if !remote && !matching && u.is_empty() {
            if self.remote {
                actions.push(PostAction::SpotifyStop);
                self.remote = false;
                self.idle = true;
                self.emit(PlayerEvent::IdleChanged(true), hooks, actions);
            }
            let title = if t.title.is_empty() {
                "this song"
            } else {
                &t.title
            };
            self.emit(
                PlayerEvent::Error(format!("Can't play {title} yet")),
                hooks,
                actions,
            );
            return;
        }
        self.resume_at = 0.0;
        self.waiting_for.clear();
        self.preloaded = -1;
        self.preloaded_url.clear();
        self.end_fade(actions);
        if self.active != self.mpv {
            if let Some(a) = self.active {
                mpv_cmd_async(a, &["stop"]);
            }
            self.active = self.mpv;
            if let Some(m) = self.mpv {
                self.sync_settings(m);
            }
        }
        actions.push(PostAction::ScheduleSpotifyPrefetch(t.key()));

        if remote {
            if !self.remote {
                self.cmd(&["stop"]);
            }
            self.remote = true;
            self.stream = "spotify".to_string();
            self.segments.clear();
            self.file_has_video = false;
            self.position = start;
            self.duration = t.duration;
            self.idle = false;
            self.buffering = true;
            if !keep_paused {
                self.paused = false;
            }
            self.emit(PlayerEvent::PositionChanged(self.position), hooks, actions);
            self.emit(PlayerEvent::DurationChanged(self.duration), hooks, actions);
            self.emit(PlayerEvent::IdleChanged(false), hooks, actions);
            self.emit(PlayerEvent::BufferingChanged(true), hooks, actions);
            self.emit(PlayerEvent::PausedChanged(self.paused), hooks, actions);
            self.emit(PlayerEvent::HasVideoChanged, hooks, actions);
            actions.push(PostAction::SpotifySetVolume(if self.muted {
                0.0
            } else {
                self.volume
            }));
            actions.push(PostAction::SpotifyPlay {
                track: t,
                start,
                paused: self.paused,
            });
            self.cache_ahead(hooks, actions);
            return;
        }

        if self.remote || matching {
            if self.remote {
                actions.push(PostAction::SpotifyStop);
            }
            self.remote = false;
            let flag = keep_paused && self.paused;
            if let Some(a) = self.active {
                mpv_set_flag(a, "pause", flag);
            }
            self.paused = flag;
            self.emit(PlayerEvent::PausedChanged(flag), hooks, actions);
        }

        if matching {
            self.cmd(&["stop"]);
            self.stream = "youtube".to_string();
            self.emit(PlayerEvent::HasVideoChanged, hooks, actions);
            self.waiting_for = t.key();
            self.wait_start = start;
            self.buffering = true;
            self.emit(PlayerEvent::BufferingChanged(true), hooks, actions);
            self.find_match(&t, actions);
            return;
        }

        // an update can put it in another place
        let ytdlp = tracks::ytdlp();
        if self.ytdlp != ytdlp {
            for h in [self.mpv, self.aux].into_iter().flatten() {
                mpv_set_str(h, "script-opts", &format!("ytdl_hook-ytdl_path={ytdlp}"));
            }
            self.ytdlp = ytdlp;
        }
        let mut opts = self.file_options(&t);
        if start > 0.0 {
            opts.push(format!("start={start}"));
        }
        if !keep_paused {
            opts.push("pause=no".into());
        }
        let opts_str = opts.join(",");
        self.started_file(&t, start, hooks, actions);
        self.buffering = true;
        self.emit(PlayerEvent::BufferingChanged(true), hooks, actions);
        self.cmd(&["loadfile", &u, "replace", "-1", &opts_str]);
    }

    fn play_tracks_inner(
        &mut self,
        tracks: Vec<Track>,
        start: usize,
        origin: &str,
        shuffle: Option<bool>,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        if tracks.is_empty() {
            return;
        }
        self.origin = origin.to_string();
        if let Some(s) = shuffle {
            if s != self.shuffle {
                self.shuffle = s;
                self.emit(PlayerEvent::ShuffleChanged(s), hooks, actions);
            }
        }
        self.set_queue_inner(tracks.clone(), -1, hooks, actions);
        self.index = start.min(self.queue.len() - 1) as i32;
        if self.shuffle {
            self.unshuffled = tracks;
            let idx = self.index as usize;
            self.queue_mut()[..=idx].rotate_right(1);
            self.index = 0;
            self.shuffle_after_current();
            self.emit(PlayerEvent::QueueChanged, hooks, actions);
        }
        let target = self.index as usize;
        self.play_at_inner(target, hooks, actions);
    }

    fn play_at_inner(
        &mut self,
        i: usize,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        if i >= self.queue.len() {
            return;
        }
        self.index = i as i32;
        self.emit(PlayerEvent::TrackChanged, hooks, actions);
        self.load_inner(0.0, false, hooks, actions);
    }

    fn enqueue_inner(
        &mut self,
        tracks: Vec<Track>,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        if tracks.is_empty() {
            return;
        }
        let was_empty = self.queue.is_empty();
        if !self.unshuffled.is_empty() {
            self.unshuffled.extend_from_slice(&tracks);
        }
        self.queue_mut().extend(tracks);
        self.emit(PlayerEvent::QueueChanged, hooks, actions);
        if self.idle && was_empty {
            self.play_at_inner(0, hooks, actions);
        }
    }

    fn next_inner(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.index >= 0 && (self.index as usize) + 1 < self.queue.len() {
            let next = (self.index + 1) as usize;
            self.play_at_inner(next, hooks, actions);
        } else if self.repeat == "all" && !self.queue.is_empty() {
            self.play_at_inner(0, hooks, actions);
        }
    }

    fn advance(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.repeat == "one" {
            self.load_inner(0.0, false, hooks, actions);
        } else if (self.index >= 0 && (self.index as usize) + 1 < self.queue.len())
            || self.repeat == "all"
        {
            self.next_inner(hooks, actions);
        }
    }

    fn skip_after_error(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.shared {
            return;
        }
        self.errors_in_a_row += 1;
        let limit = 3.min(self.queue.len() as i32);
        if self.errors_in_a_row < limit {
            self.advance(hooks, actions);
            return;
        }
        self.errors_in_a_row = 0;
        if let Some(a) = self.active {
            mpv_set_flag(a, "pause", true);
        }
    }

    fn seek_to(&mut self, seconds: f64, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        self.end_fade(actions);
        let pos = seconds.max(0.0);
        if self.remote {
            self.position = pos;
            actions.push(PostAction::SpotifySeek(pos));
            self.emit(PlayerEvent::PositionChanged(pos), hooks, actions);
            return;
        }
        if self.idle {
            self.resume_at = pos;
            self.position = pos;
            self.emit(PlayerEvent::PositionChanged(pos), hooks, actions);
            return;
        }
        let pos_str = pos.to_string();
        self.cmd(&["seek", &pos_str, "absolute"]);
    }

    fn stop_inner(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.remote {
            actions.push(PostAction::SpotifyStop);
            self.remote = false;
            self.idle = true;
            self.emit(PlayerEvent::IdleChanged(true), hooks, actions);
        }
        self.end_fade(actions);
        self.preloaded = -1;
        self.preloaded_url.clear();
        self.waiting_for.clear();
        self.buffering = false;
        self.emit(PlayerEvent::BufferingChanged(false), hooks, actions);
        self.cmd(&["stop"]);
    }

    fn set_paused_inner(&mut self, p: bool, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if !p && self.idle && !self.remote && !self.buffering && self.index >= 0 {
            if let Some(m) = self.mpv {
                mpv_set_flag(m, "pause", false);
            }
            let resume = self.resume_at;
            self.load_inner(resume, false, hooks, actions);
            return;
        }
        if self.remote {
            actions.push(PostAction::SpotifySetPaused(p));
            self.paused = p;
            self.emit(PlayerEvent::PausedChanged(p), hooks, actions);
            return;
        }
        if let Some(a) = self.active {
            mpv_set_flag_async(a, "pause", p);
        }
        if self.fading {
            if let Some(fo) = self.fade_out {
                mpv_set_flag_async(fo, "pause", p);
            }
        }
    }

    fn set_rate_inner(&mut self, rate: f64) {
        let rate = rate.clamp(0.5, 2.0);
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        if let Some(a) = self.active {
            mpv_set_double_async(a, "speed", self.played());
        }
    }

    fn handle_property(
        &mut self,
        p: &mpv_event_property,
        hooks: &dyn PlayerHooks,
        actions: &mut Vec<PostAction>,
    ) {
        if p.name.is_null() {
            return;
        }
        let name = unsafe { CStr::from_ptr(p.name) }.to_string_lossy();
        let has = p.format != MPV_FORMAT_NONE && !p.data.is_null();

        if self.remote
            && !matches!(
                name.as_ref(),
                "volume" | "mute" | "speed" | "vo-configured"
            )
        {
            return;
        }
        if self.fading && name == "volume" {
            return;
        }
        if !has
            && matches!(
                name.as_ref(),
                "time-pos" | "duration" | "paused-for-cache" | "seeking"
            )
        {
            return;
        }

        let read_double = || -> f64 {
            if has && p.format == MPV_FORMAT_DOUBLE {
                unsafe { *(p.data as *const c_double) }
            } else {
                0.0
            }
        };
        let read_flag = || -> bool {
            has && p.format == MPV_FORMAT_FLAG && unsafe { *(p.data as *const c_int) != 0 }
        };

        match name.as_ref() {
            "time-pos" => {
                self.position = read_double();
                // a stream can open fine and still be refused right after
                if self.errors_in_a_row > 0 && self.position > 3.0 {
                    self.errors_in_a_row = 0;
                }
                self.emit(PlayerEvent::PositionChanged(self.position), hooks, actions);
                self.find_sound(hooks, actions);
                let mut skip_to: Option<(f64, String)> = None;
                for s in &self.segments {
                    let fits = self.duration > 0.0
                        && (s.video_duration <= 0.0
                            || (s.video_duration - self.duration).abs() < 3.0)
                        && (s.end - s.start) < self.duration / 2.0;
                    if self.sponsor_block
                        && fits
                        && self.position >= s.start
                        && self.position < s.end - 0.5
                    {
                        skip_to = Some((s.end, s.category.clone()));
                        break;
                    }
                }
                if let Some((end, cat)) = skip_to {
                    self.seek_to(end, hooks, actions);
                    self.emit(PlayerEvent::SegmentSkipped(cat), hooks, actions);
                }
                self.maybe_crossfade(false, hooks, actions);
            }
            "duration" => {
                self.duration = read_double();
                self.emit(PlayerEvent::DurationChanged(self.duration), hooks, actions);
                if self.duration > 0.0
                    && self
                        .track()
                        .map(|t| t.duration <= 0.0)
                        .unwrap_or(false)
                {
                    let dur = self.duration;
                    self.update_track_with_fn(|t| t.duration = dur, hooks, actions);
                }
            }
            "pause" => {
                self.paused = read_flag();
                self.emit(PlayerEvent::PausedChanged(self.paused), hooks, actions);
            }
            "idle-active" => {
                self.idle = read_flag();
                self.emit(PlayerEvent::IdleChanged(self.idle), hooks, actions);
            }
            "paused-for-cache" | "seeking" => {
                let b = read_flag();
                if b != self.buffering {
                    self.buffering = b;
                    self.emit(PlayerEvent::BufferingChanged(b), hooks, actions);
                }
            }
            "volume" => {
                self.volume = read_double();
                self.emit(PlayerEvent::VolumeChanged(self.volume), hooks, actions);
                if self.remote {
                    actions.push(PostAction::SpotifySetVolume(if self.muted {
                        0.0
                    } else {
                        self.volume
                    }));
                }
            }
            "mute" => {
                self.muted = read_flag();
                self.emit(PlayerEvent::MutedChanged(self.muted), hooks, actions);
                if self.remote {
                    actions.push(PostAction::SpotifySetVolume(if self.muted {
                        0.0
                    } else {
                        self.volume
                    }));
                }
            }
            "vo-configured" => {
                self.has_video = read_flag();
                self.emit(PlayerEvent::HasVideoChanged, hooks, actions);
            }
            "track-list" if has && p.format == MPV_FORMAT_NODE => {
                let val = unsafe { node_to_json(p.data as *const mpv_node) };
                let mut video = false;
                if let Some(arr) = val.as_array() {
                    for item in arr {
                        if item.get("type").and_then(Value::as_str) == Some("video")
                            && !item
                                .get("albumart")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                        {
                            video = true;
                        }
                    }
                }
                self.file_has_video = video;
                self.emit(PlayerEvent::HasVideoChanged, hooks, actions);
            }
            "metadata" if has && p.format == MPV_FORMAT_NODE => {
                let val = unsafe { node_to_json(p.data as *const mpv_node) };
                if let Value::Object(raw) = val {
                    let mut md = HashMap::<String, String>::new();
                    for (k, v) in raw {
                        let s = match v {
                            Value::String(s) => s,
                            Value::Number(n) => n.to_string(),
                            _ => continue,
                        };
                        md.insert(k.to_lowercase(), s);
                    }
                    if let Some(cur) = self.track() {
                        let artist = md
                            .get("artist")
                            .filter(|v| !v.is_empty() && cur.artist.is_empty())
                            .cloned();
                        let album = md
                            .get("album")
                            .filter(|v| !v.is_empty() && cur.album.is_empty())
                            .cloned();
                        let title = md
                            .get("title")
                            .filter(|v| {
                                !v.is_empty() && (cur.title.is_empty() || cur.source == "local")
                            })
                            .cloned();
                        if artist.is_some() || album.is_some() || title.is_some() {
                            self.update_track_with_fn(
                                |t| {
                                    if let Some(a) = artist {
                                        t.artist = a;
                                    }
                                    if let Some(a) = album {
                                        t.album = a;
                                    }
                                    if let Some(ti) = title {
                                        t.title = ti;
                                    }
                                },
                                hooks,
                                actions,
                            );
                        }
                    }
                }
            }
            "af-metadata/orangsilence" if has && p.format == MPV_FORMAT_NODE => {
                let val = unsafe { node_to_json(p.data as *const mpv_node) };
                if let Value::Object(map) = val {
                    self.silence(&map, hooks, actions);
                }
            }
            "media-title" if has && p.format == MPV_FORMAT_STRING => {
                let sptr = unsafe { *(p.data as *const *const c_char) };
                if !sptr.is_null() {
                    let title = unsafe { CStr::from_ptr(sptr) }.to_string_lossy().into_owned();
                    if !title.is_empty() {
                        let should = self
                            .track()
                            .map(|t| t.title.is_empty() || t.title_from_player)
                            .unwrap_or(false);
                        if should {
                            self.update_track_with_fn(
                                |t| {
                                    t.title = title;
                                    t.title_from_player = true;
                                },
                                hooks,
                                actions,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn drain_mpv_events(&mut self, hooks: &dyn PlayerHooks, actions: &mut Vec<PostAction>) {
        if self.destroyed {
            return;
        }
        for slot in 0..2 {
            loop {
                let h = if slot == 0 { self.mpv } else { self.aux };
                let Some(h) = h else { break };
                let ev_ptr = unsafe { mpv_wait_event(h.as_ptr(), 0.0) };
                if ev_ptr.is_null() {
                    break;
                }
                let ev = unsafe { &*ev_ptr };
                if ev.event_id == MPV_EVENT_NONE {
                    break;
                }
                if ev.event_id == MPV_EVENT_PROPERTY_CHANGE && !ev.data.is_null() {
                    let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                    if let Some(name) = string_property(prop, c"current-ao") {
                        self.sound_output(slot, &name);
                    }
                }
                // the instance that is fading out doesnt count
                if Some(h) != self.active && ev.event_id != MPV_EVENT_LOG_MESSAGE {
                    continue;
                }
                match ev.event_id {
                    MPV_EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                        let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                        self.handle_property(prop, hooks, actions);
                    }
                    MPV_EVENT_LOG_MESSAGE if !ev.data.is_null() => {
                        let msg = unsafe { &*(ev.data as *const mpv_event_log_message) };
                        let prefix = if msg.prefix.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(msg.prefix) }
                                .to_string_lossy()
                                .into_owned()
                        };
                        let text = if msg.text.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(msg.text) }
                                .to_string_lossy()
                                .trim()
                                .to_string()
                        };
                        eprintln!("[mpv] {prefix} {text}");
                        if msg.log_level <= MPV_LOG_LEVEL_ERROR && self.last_error.is_empty() {
                            self.last_error = text;
                        }
                    }
                    MPV_EVENT_PLAYBACK_RESTART => {
                        if self.buffering {
                            self.buffering = false;
                            self.emit(PlayerEvent::BufferingChanged(false), hooks, actions);
                        }
                        if self.fading && self.fade_clock.is_none() {
                            self.fade_clock = Some(Instant::now());
                        }
                    }
                    MPV_EVENT_FILE_LOADED => {
                        self.last_error.clear();
                        self.preload_next(hooks, actions);
                    }
                    MPV_EVENT_END_FILE if !ev.data.is_null() => {
                        if self.remote {
                            continue;
                        }
                        let ef = unsafe { &*(ev.data as *const mpv_event_end_file) };
                        if ef.reason == MPV_END_FILE_REASON_EOF
                            && (0..self.queue.len() as i32).contains(&self.preloaded)
                        {
                            if let Some(cur) = self.track() {
                                self.emit(PlayerEvent::Finished(cur), hooks, actions);
                            }
                            self.index = self.preloaded;
                            self.preloaded = -1;
                            self.preloaded_url.clear();
                            if let Some(next_t) = self.track() {
                                self.started_file(&next_t, 0.0, hooks, actions);
                            }
                            self.emit(PlayerEvent::TrackChanged, hooks, actions);
                        } else if ef.reason == MPV_END_FILE_REASON_EOF {
                            if let Some(cur) = self.track() {
                                self.emit(PlayerEvent::Finished(cur), hooks, actions);
                            }
                            self.advance(hooks, actions);
                        } else if ef.reason == MPV_END_FILE_REASON_ERROR {
                            let link = self.track().map(|t| (t.key(), self.url(&t))).unwrap_or_default();
                            let last = if self.tried.0 == link.0 { self.tried.1 } else { Try::Fast };
                            if let Some(next) = crate::ytdlp::next_try(last, &link.1, &self.last_error) {
                                self.tried = (link.0, next);
                                self.last_error.clear();
                                self.load_inner(self.position, self.paused, hooks, actions);
                                continue;
                            }
                            self.preloaded = -1;
                            self.preloaded_url.clear();
                            self.buffering = false;
                            self.emit(PlayerEvent::BufferingChanged(false), hooks, actions);
                            let title = self
                                .track()
                                .map(|t| t.title)
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "this song".to_string());
                            let detail = if !self.last_error.is_empty() {
                                std::mem::take(&mut self.last_error)
                            } else {
                                mpv_ffi::error_string(ef.error)
                            };
                            let streamed = self.track().is_some_and(|t| self.url(&t).starts_with("http"));
                            if streamed && crate::ytdlp::looks_outdated(&detail) {
                                actions.push(PostAction::RepairYtdlp);
                            }
                            let detail = if streamed { crate::ytdlp::explain(&detail) } else { detail };
                            self.emit(
                                PlayerEvent::Error(format!("Couldn't play {title}: {detail}")),
                                hooks,
                                actions,
                            );
                            self.last_error.clear();
                            self.skip_after_error(hooks, actions);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn session_snapshot(&self) -> SessionState {
        SessionState {
            queue: self.queue.clone(),
            unshuffled: self.unshuffled.clone(),
            index: self.index,
            origin: self.origin.clone(),
            position: if self.idle {
                self.resume_at
            } else {
                self.position
            },
            shuffle: self.shuffle,
            repeat: self.repeat.clone(),
        }
    }

    fn restore_session(&mut self) {
        let Ok(bytes) = fs::read(paths::session_file()) else {
            return;
        };
        let Ok(s) = serde_json::from_slice::<SessionState>(&bytes) else {
            return;
        };
        self.queue = s.queue;
        self.unshuffled = s.unshuffled;
        self.origin = s.origin;
        self.shuffle = s.shuffle;
        if !s.repeat.is_empty() {
            self.repeat = s.repeat;
        }
        if self.queue.is_empty() {
            return;
        }
        self.index = s.index.clamp(0, (self.queue.len() as i32) - 1);
        self.resume_at = s.position;
        self.position = s.position;
        self.duration = self.track().map(|t| t.duration).unwrap_or(0.0);
        self.paused = true;
        if let Some(m) = self.mpv {
            mpv_set_flag(m, "pause", true);
        }
    }
}

struct BgTasks {
    save: Option<TokioJoinHandle<()>>,
    fade: Option<TokioJoinHandle<()>>,
    video_fetch: Option<TokioJoinHandle<()>>,
    silence_scan: Option<TokioJoinHandle<()>>,
    caching: Option<TokioJoinHandle<()>>,
    spotify_prefetch: Option<TokioJoinHandle<()>>,
    remote_retry: Option<TokioJoinHandle<()>>,
}

impl BgTasks {
    fn new() -> Self {
        Self {
            save: None,
            fade: None,
            video_fetch: None,
            silence_scan: None,
            caching: None,
            spotify_prefetch: None,
            remote_retry: None,
        }
    }

    fn abort_all(&mut self) {
        for slot in [
            &mut self.save,
            &mut self.fade,
            &mut self.video_fetch,
            &mut self.silence_scan,
            &mut self.caching,
            &mut self.spotify_prefetch,
            &mut self.remote_retry,
        ] {
            if let Some(h) = slot.take() {
                h.abort();
            }
        }
    }
}

struct PlayerCore {
    inner: Mutex<PlayerInner>,
    hooks: RwLock<Arc<dyn PlayerHooks>>,
    events: broadcast::Sender<PlayerEvent>,
    wakeup: Arc<WakeupSignal>,
    shutdown: AtomicBool,
    mpv_ptr: AtomicPtr<mpv_handle>,
    runtime: RuntimeBacking,
    http: reqwest::Client,
    tasks: Mutex<BgTasks>,
    save_lock: Mutex<()>,
}

impl PlayerCore {
    fn hooks(&self) -> Arc<dyn PlayerHooks> {
        self.hooks.read().unwrap().clone()
    }

    fn with_inner<R>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut PlayerInner, &dyn PlayerHooks, &mut Vec<PostAction>) -> R,
    ) -> R {
        let hooks = self.hooks();
        let mut actions = Vec::new();
        let out = {
            let mut inner = self.inner.lock().unwrap();
            f(&mut inner, hooks.as_ref(), &mut actions)
        };
        self.run_actions(actions);
        out
    }

    fn save_session_now(&self) {
        if let Ok(mut tasks) = self.tasks.lock() {
            if let Some(h) = tasks.save.take() {
                h.abort();
            }
        }
        // the timer and the exit can save at once, the newest state has to win
        let _saving = self.save_lock.lock().unwrap();
        let state = {
            let mut inner = self.inner.lock().unwrap();
            inner.session_dirty = false;
            inner.session_snapshot()
        };
        let path = paths::session_file();
        if let Some(parent) = path.parent() {
            paths::ensure_dir(parent);
        }
        let Ok(json) = serde_json::to_vec(&state) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = paths::replace(&tmp, &path);
        }
    }

    fn read_titles(self: &Arc<Self>, batch: usize) -> bool {
        let paths: Vec<String> = {
            let mut inner = self.inner.lock().unwrap();
            let mut found = Vec::new();
            if !inner.destroyed {
                found.extend(inner.queue.iter().filter(|t| only_file_name(t)).map(|t| t.path.clone()).take(batch));
            }
            inner.reading_titles = !found.is_empty();
            found
        };
        if paths.is_empty() {
            return false;
        }
        let hooks = self.hooks();
        let mut read: HashMap<String, Option<Track>> = HashMap::new();
        for path in paths {
            if self.shutdown.load(Ordering::Acquire) {
                return false;
            }
            let tags = hooks.file_track(&path);
            read.insert(path, tags);
        }
        self.with_inner(|inner, hooks, actions| {
            for t in Arc::make_mut(&mut inner.queue).iter_mut().chain(&mut inner.unshuffled) {
                if !only_file_name(t) {
                    continue;
                }
                if let Some(tags) = read.get(&t.path) {
                    if let Some(tags) = tags {
                        merge_track_tags(t, tags.clone());
                    }
                    t.tagged = true;
                }
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
        });
        true
    }

    fn run_actions(self: &Arc<Self>, actions: Vec<PostAction>) {
        if actions.is_empty() {
            return;
        }
        let hooks = self.hooks();
        let rt = self.runtime.handle();

        for action in actions {
            match action {
                PostAction::Emit(ev) => {
                    let _ = self.events.send(ev);
                }
                PostAction::ScheduleSave => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.save.take() {
                        prev.abort();
                    }
                    tasks.save = Some(rt.spawn(async move {
                        tokio::time::sleep(Duration::from_millis(2000)).await;
                        if let Some(core) = weak.upgrade() {
                            if !core.shutdown.load(Ordering::Acquire) {
                                core.save_session_now();
                            }
                        }
                    }));
                }
                PostAction::ReadTitles => {
                    let weak = Arc::downgrade(self);
                    std::thread::spawn(move || {
                        // few first, so the songs on screen get their titles at once
                        let mut batch = 20;
                        while let Some(core) = weak.upgrade() {
                            if !core.read_titles(batch) {
                                break;
                            }
                            batch = 500;
                        }
                    });
                }
                PostAction::StartFadeTimer => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.fade.take() {
                        prev.abort();
                    }
                    tasks.fade = Some(rt.spawn(async move {
                        let mut interval = tokio::time::interval(Duration::from_millis(40));
                        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                        loop {
                            interval.tick().await;
                            let Some(core) = weak.upgrade() else { break };
                            if core.shutdown.load(Ordering::Acquire) {
                                break;
                            }
                            let still_fading = core.with_inner(|inner, _hooks, actions| {
                                inner.fade_step(actions);
                                inner.fading
                            });
                            if !still_fading {
                                break;
                            }
                        }
                    }));
                }
                PostAction::StopFadeTimer => {
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.fade.take() {
                        prev.abort();
                    }
                }
                PostAction::ScheduleSpotifyPrefetch(key) => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.spotify_prefetch.take() {
                        prev.abort();
                    }
                    tasks.spotify_prefetch = Some(rt.spawn(async move {
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        let Some(core) = weak.upgrade() else { return };
                        if core.shutdown.load(Ordering::Acquire) {
                            return;
                        }
                        core.with_inner(|inner, hooks, actions| {
                            if inner.destroyed
                                || inner.idle
                                || inner.track().map(|c| c.key()).as_deref() != Some(key.as_str())
                            {
                                return;
                            }
                            if inner.remote {
                                if let Some(cur) = inner.track() {
                                    actions.push(PostAction::SpotifyCache(cur));
                                }
                            }
                            let next_idx = inner.next_index();
                            if let Some(next) = inner.resolve(next_idx, hooks, actions) {
                                if inner.plays_remote(&next, hooks) {
                                    actions.push(PostAction::SpotifyCache(next.clone()));
                                    actions.push(PostAction::SpotifyPreload(next));
                                }
                            }
                        });
                    }));
                }
                PostAction::ScheduleRemoteRetry(key) => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.remote_retry.take() {
                        prev.abort();
                    }
                    tasks.remote_retry = Some(rt.spawn(async move {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        let Some(core) = weak.upgrade() else { return };
                        if core.shutdown.load(Ordering::Acquire) {
                            return;
                        }
                        core.with_inner(|inner, hooks, actions| {
                            if !inner.destroyed
                                && inner.remote
                                && inner.track().map(|c| c.key()).as_deref() == Some(key.as_str())
                            {
                                let pos = inner.position;
                                let paused = inner.paused;
                                inner.load_inner(pos, paused, hooks, actions);
                            }
                        });
                    }));
                }
                PostAction::RepairYtdlp => crate::ytdlp::repair(&rt),
                PostAction::FetchSegments(id) => {
                    let weak = Arc::downgrade(self);
                    let http = self.http.clone();
                    rt.spawn(async move {
                        let hash = hex::encode(Sha256::digest(id.as_bytes()));
                        let prefix = &hash[..4];
                        let Ok(url) = url::Url::parse_with_params(
                            &format!("https://sponsor.ajay.app/api/skipSegments/{prefix}"),
                            &[(
                                "categories",
                                r#"["sponsor","selfpromo","interaction","intro","outro","music_offtopic"]"#,
                            )],
                        ) else {
                            return;
                        };
                        let resp = http
                            .get(url)
                            .timeout(Duration::from_secs(8))
                            .send()
                            .await;
                        let Ok(resp) = resp else { return };
                        let Ok(val) = resp.json::<Value>().await else {
                            return;
                        };
                        let mut parsed = Vec::new();
                        if let Some(arr) = val.as_array() {
                            for v in arr {
                                if v.get("videoID").and_then(Value::as_str) != Some(id.as_str()) {
                                    continue;
                                }
                                if let Some(segs) = v.get("segments").and_then(Value::as_array) {
                                    for s in segs {
                                        let action_type = s
                                            .get("actionType")
                                            .and_then(Value::as_str)
                                            .unwrap_or("skip");
                                        let range = s.get("segment").and_then(Value::as_array);
                                        if action_type == "skip" {
                                            if let Some(r) = range {
                                                if r.len() == 2 {
                                                    let start = r[0].as_f64().unwrap_or(0.0);
                                                    let end = r[1].as_f64().unwrap_or(0.0);
                                                    let video_duration = s
                                                        .get("videoDuration")
                                                        .and_then(Value::as_f64)
                                                        .unwrap_or(0.0);
                                                    let category = s
                                                        .get("category")
                                                        .and_then(Value::as_str)
                                                        .unwrap_or("")
                                                        .to_string();
                                                    parsed.push(Segment {
                                                        start,
                                                        end,
                                                        video_duration,
                                                        category,
                                                    });
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let Some(core) = weak.upgrade() else { return };
                        let mut inner = core.inner.lock().unwrap();
                        if !inner.destroyed
                            && inner
                                .track()
                                .and_then(|t| video_id(&t).map(str::to_string))
                                .as_deref()
                                == Some(id.as_str())
                        {
                            inner.segments = parsed;
                        }
                    });
                }
                PostAction::FindSilentEnd {
                    file,
                    key,
                    generation,
                } => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.silence_scan.take() {
                        prev.abort();
                    }
                    tasks.silence_scan = Some(rt.spawn(async move {
                        let output = crate::proc::run_output(
                            crate::proc::command("ffmpeg")
                                .args([
                                    "-hide_banner",
                                    "-nostats",
                                    "-sseof",
                                    "-40",
                                    "-copyts",
                                    "-i",
                                    &file,
                                    "-vn",
                                    "-af",
                                    "silencedetect=n=-50dB:d=0.5",
                                    "-f",
                                    "null",
                                    "-",
                                ]),
                            60,
                        )
                        .await;
                        let Ok(out) = output else { return };
                        let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                        combined.push_str(&String::from_utf8_lossy(&out.stderr));

                        static DUR_RE: LazyLock<Regex> =
                            LazyLock::new(|| Regex::new(r"Duration: (\d+):(\d+):([\d.]+)").unwrap());
                        static SILENCE_RE: LazyLock<Regex> =
                            LazyLock::new(|| Regex::new(r"silence_(start|end): ([\d.]+)").unwrap());

                        let total = DUR_RE
                            .captures(&combined)
                            .map(|c| {
                                let h: f64 = c[1].parse().unwrap_or(0.0);
                                let m: f64 = c[2].parse().unwrap_or(0.0);
                                let s: f64 = c[3].parse().unwrap_or(0.0);
                                h * 3600.0 + m * 60.0 + s
                            })
                            .unwrap_or(0.0);
                        let mut start = -1.0f64;
                        let mut end = -1.0f64;
                        for cap in SILENCE_RE.captures_iter(&combined) {
                            let val: f64 = cap[2].parse().unwrap_or(-1.0);
                            if &cap[1] == "start" {
                                start = val;
                                end = -1.0;
                            } else {
                                end = val;
                            }
                        }
                        if start > 0.0 && total > 0.0 && (end < 0.0 || end > total - 0.2) {
                            if let Some(core) = weak.upgrade() {
                                let mut inner = core.inner.lock().unwrap();
                                if !inner.destroyed
                                    && inner.silence_scan_gen == generation
                                    && inner.track().map(|t| t.key()).as_deref()
                                        == Some(key.as_str())
                                {
                                    inner.audible_end = start;
                                }
                            }
                        }
                    }));
                }
                PostAction::CacheAudio { stream, file } => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.caching.take() {
                        prev.abort();
                    }
                    tasks.caching = Some(rt.spawn(async move {
                        let file_str = file.to_string_lossy().into_owned();
                        let out_tpl = format!("{}.%(ext)s", file_str.replace('%', "%%"));
                        let output = crate::ytdlp::output(
                            &[
                                "--no-playlist",
                                "--no-warnings",
                                "--no-mtime",
                                "--embed-metadata",
                                "--match-filter",
                                "!is_live",
                                "--max-filesize",
                                "100M",
                                "-f",
                                "bestaudio/best",
                                "--print",
                                "after_move:filepath",
                                "-o",
                                &out_tpl,
                                "--",
                                &stream,
                            ],
                            900,
                        )
                        .await;

                        let ok = match output {
                            Ok(o) if o.status.success() => {
                                let done = String::from_utf8_lossy(&o.stdout).trim().to_string();
                                if !done.is_empty() && Path::new(&done).exists() {
                                    fs::rename(&done, &file).is_ok()
                                } else {
                                    false
                                }
                            }
                            _ => false,
                        };
                        if let Some(core) = weak.upgrade() {
                            if core.shutdown.load(Ordering::Acquire) {
                                return;
                            }
                            core.with_inner(|inner, hooks, actions| {
                                inner.caching = false;
                                if !ok {
                                    inner.uncacheable.insert(file_str);
                                }
                                inner.preload_next(hooks, actions);
                            });
                        }
                    }));
                }
                PostAction::AddVideo {
                    stream,
                    key,
                    generation,
                } => {
                    let weak = Arc::downgrade(self);
                    let mut tasks = self.tasks.lock().unwrap();
                    if let Some(prev) = tasks.video_fetch.take() {
                        prev.abort();
                    }
                    tasks.video_fetch = Some(rt.spawn(async move {
                        let output = crate::ytdlp::output(
                            &[
                                "--no-playlist",
                                "--no-warnings",
                                "-g",
                                "-f",
                                "bestvideo[height<=?1080]",
                                "--",
                                &stream,
                            ],
                            120,
                        )
                        .await;
                        let Ok(o) = output else { return };
                        if !o.status.success() {
                            return;
                        }
                        let video = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        if !video.starts_with("http") {
                            return;
                        }
                        if let Some(core) = weak.upgrade() {
                            let inner = core.inner.lock().unwrap();
                            if !inner.destroyed
                                && inner.video_fetch_gen == generation
                                && !inner.audio_only
                                && !inner.remote
                                && inner.track().map(|t| t.key()).as_deref() == Some(key.as_str())
                            {
                                inner.cmd(&["set", "file-local-options/demuxer", "auto"]);
                                inner.cmd(&["set", "file-local-options/demuxer-lavf-format", ""]);
                                inner.cmd(&["video-add", &video, "select"]);
                            }
                        }
                    }));
                }
                PostAction::SpotifyPlay {
                    track,
                    start,
                    paused,
                } => {
                    hooks.spotify_play(&track, start, paused);
                }
                PostAction::SpotifySetPaused(p) => hooks.spotify_set_paused(p),
                PostAction::SpotifySeek(s) => hooks.spotify_seek(s),
                PostAction::SpotifyStop => hooks.spotify_stop(),
                PostAction::SpotifySetVolume(v) => hooks.spotify_set_volume(v),
                PostAction::SpotifySetEffects { eq, balance, width } => {
                    hooks.spotify_set_effects(&eq, balance, width);
                }
                PostAction::SpotifyCache(t) => hooks.spotify_cache(&t),
                PostAction::SpotifyPreload(t) => hooks.spotify_preload(&t),
                PostAction::SpotifySuggest {
                    seeds,
                    exclude,
                    last,
                } => {
                    let weak = Arc::downgrade(self);
                    let done = Box::new(move |tracks: Vec<Track>| {
                        if let Some(core) = weak.upgrade() {
                            core.apply_radio_tracks(last, tracks);
                        }
                    });
                    hooks.spotify_suggest(seeds, exclude, done);
                }
                PostAction::SearchRadio {
                    seed,
                    exclude,
                    last,
                } => {
                    let weak = Arc::downgrade(self);
                    let done = Box::new(move |tracks: Vec<Track>| {
                        if let Some(core) = weak.upgrade() {
                            core.apply_radio_tracks(last, tracks);
                        }
                    });
                    hooks.search_radio(seed, exclude, done);
                }
                PostAction::SearchMatch { track, key, title } => {
                    let weak = Arc::downgrade(self);
                    let done = Box::new(move |id: String| {
                        if let Some(core) = weak.upgrade() {
                            core.apply_match_result(key, title, id);
                        }
                    });
                    hooks.search_match(track, done);
                }
            }
        }
    }

    fn apply_radio_tracks(self: &Arc<Self>, last: String, tracks: Vec<Track>) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }
        self.with_inner(|inner, hooks, actions| {
            if inner.destroyed
                || inner.queue.is_empty()
                || inner.queue.last().map(Track::key).as_deref() != Some(last.as_str())
            {
                return;
            }
            let ended = inner.idle && (inner.index + 1) as usize == inner.queue.len();
            let added = !tracks.is_empty();
            inner.enqueue_inner(tracks.into_iter().take(10).collect(), hooks, actions);
            if ended && added {
                let next_idx = (inner.index + 1) as usize;
                inner.play_at_inner(next_idx, hooks, actions);
            } else {
                inner.preload_next(hooks, actions);
            }
        });
    }

    fn apply_match_result(self: &Arc<Self>, key: String, title: String, id: String) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }
        self.with_inner(|inner, hooks, actions| {
            if inner.destroyed {
                return;
            }
            inner.matching.remove(&key);
            if id.is_empty() {
                inner.failed_matches.insert(key.clone());
            } else {
                inner.failed_matches.remove(&key);
                for q in inner.queue_mut() {
                    if q.key() == key {
                        q.yt_match = id.clone();
                    }
                }
                for q in &mut inner.unshuffled {
                    if q.key() == key {
                        q.yt_match = id.clone();
                    }
                }
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            if key != inner.waiting_for
                || inner.track().map(|t| t.key()).as_deref() != Some(key.as_str())
            {
                return;
            }
            inner.waiting_for.clear();
            if !id.is_empty() {
                let start = inner.wait_start;
                inner.load_inner(start, true, hooks, actions);
                return;
            }
            inner.buffering = false;
            inner.emit(PlayerEvent::BufferingChanged(false), hooks, actions);
            inner.emit(
                PlayerEvent::Error(format!("Couldn't find {title} on YouTube")),
                hooks,
                actions,
            );
            inner.skip_after_error(hooks, actions);
        });
    }

    fn handle_events(self: &Arc<Self>) {
        self.with_inner(|inner, hooks, actions| {
            inner.drain_mpv_events(hooks, actions);
        });
    }
}

pub struct Player {
    core: Arc<PlayerCore>,
    event_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Player {
    pub fn new(hooks: Arc<dyn PlayerHooks>) -> Result<Self, String> {
        let runtime = match tokio::runtime::Handle::try_current() {
            Ok(h) => RuntimeBacking::Borrowed(h),
            Err(_) => {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .thread_name("orang-player-rt")
                    .build()
                    .map_err(|e| format!("failed to start player tokio runtime: {e}"))?;
                RuntimeBacking::Owned(rt)
            }
        };
        Self::create_with_backing(hooks, runtime)
    }

    pub fn with_runtime(
        hooks: Arc<dyn PlayerHooks>,
        rt: tokio::runtime::Handle,
    ) -> Result<Self, String> {
        Self::create_with_backing(hooks, RuntimeBacking::Borrowed(rt))
    }

    pub fn new_default() -> Result<Self, String> {
        Self::new(Arc::new(DefaultPlayerHooks))
    }

    fn create_with_backing(
        hooks: Arc<dyn PlayerHooks>,
        runtime: RuntimeBacking,
    ) -> Result<Self, String> {
        ensure_c_numeric_locale();
        let raw = unsafe { mpv_create() };
        if raw.is_null() {
            return Err("mpv_create() returned null".to_string());
        }
        let mpv = SendMpvHandle(raw);

        let cfg_dir = paths::config_dir().to_string_lossy().into_owned();
        let script_opts = format!("ytdl_hook-ytdl_path={}", tracks::ytdlp());
        mpv_set_opt(mpv, "vo", "libmpv");
        mpv_set_opt(mpv, "hwdec", "auto-safe");
        mpv_set_opt(mpv, "terminal", "no");
        mpv_set_opt(mpv, "idle", "yes");
        mpv_set_opt(mpv, "input-default-bindings", "no");
        mpv_set_opt(mpv, "input-vo-keyboard", "no");
        mpv_set_opt(mpv, "audio-display", "no");
        mpv_set_opt(mpv, "audio-client-name", "orangplayer");
        mpv_set_opt(mpv, "audio-fallback-to-null", "yes");
        #[cfg(target_os = "linux")]
        mpv_set_opt(mpv, "ao", sound_outputs());
        mpv_set_opt(mpv, "ytdl-format", "bestvideo[height<=?1080]+bestaudio/best");
        mpv_set_opt(mpv, "sub-auto", "fuzzy");
        mpv_set_opt(mpv, "gapless-audio", "weak");
        mpv_set_opt(mpv, "prefetch-playlist", "yes");
        mpv_set_opt(mpv, "config", "yes");
        mpv_set_opt(mpv, "config-dir", &cfg_dir);
        mpv_set_opt(mpv, "script-opts", &script_opts);
        mpv_set_opt(
            mpv,
            "stream-lavf-o",
            "reconnect_on_http_error=403,reconnect_delay_max=10",
        );
        mpv_set_opt(mpv, "demuxer-max-bytes", "32MiB");
        mpv_set_opt(mpv, "demuxer-max-back-bytes", "16MiB");

        let log_level = std::env::var("ORANG_MPV_LOG").unwrap_or_else(|_| "warn".to_string());
        if let Ok(lvl) = CString::new(log_level) {
            unsafe {
                mpv_request_log_messages(mpv.as_ptr(), lvl.as_ptr());
            }
        }

        let init_err = unsafe { mpv_initialize(mpv.as_ptr()) };
        if init_err < 0 {
            unsafe {
                mpv_terminate_destroy(mpv.as_ptr());
            }
            return Err(format!("mpv failed to start: {}", mpv_ffi::error_string(init_err)));
        }

        let wakeup = Arc::new(WakeupSignal::new());
        observe_handle(mpv, &wakeup);

        evict_stale_cache(&paths::audio_cache_dir());
        let covers = paths::cover_cache_dir();
        std::thread::spawn(move || evict_stale_cache(&covers));

        let mut inner = PlayerInner::new(mpv, Arc::clone(&wakeup));
        inner.restore_session();

        let (events, _) = broadcast::channel(256);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let core = Arc::new(PlayerCore {
            inner: Mutex::new(inner),
            hooks: RwLock::new(hooks),
            events,
            wakeup,
            shutdown: AtomicBool::new(false),
            mpv_ptr: AtomicPtr::new(mpv.as_ptr()),
            runtime,
            http,
            tasks: Mutex::new(BgTasks::new()),
            save_lock: Mutex::new(()),
        });

        let thread_core = Arc::clone(&core);
        let handle = std::thread::Builder::new()
            .name("orang-mpv-events".into())
            .spawn(move || {
                loop {
                    thread_core.wakeup.wait(&thread_core.shutdown);
                    if thread_core.shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    thread_core.handle_events();
                }
            })
            .map_err(|e| format!("failed to spawn mpv event thread: {e}"))?;

        // the first values are already waiting
        core.wakeup.notify();

        Ok(Self {
            core,
            event_thread: Mutex::new(Some(handle)),
        })
    }

    pub fn set_hooks(&self, hooks: Arc<dyn PlayerHooks>) {
        *self.core.hooks.write().unwrap() = hooks;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PlayerEvent> {
        self.core.events.subscribe()
    }

    /// null after close
    pub fn snapshot(&self) -> PlayerSnapshot {
        self.core.inner.lock().unwrap().snapshot()
    }

    pub fn mpv_handle(&self) -> *mut mpv_handle {
        self.core.mpv_ptr.load(Ordering::Acquire)
    }

    /// mpv calls this while it draws, so never take the player lock here
    pub fn notify_frame_ready(&self) {
        let _ = self.core.events.send(PlayerEvent::FrameReady);
    }

    /// the video track was dropped if there was nothing to draw on yet
    pub fn video_output_ready(&self) {
        let inner = self.core.inner.lock().unwrap();
        if !inner.destroyed
            && inner.active == inner.mpv
            && !inner.idle
            && inner.file_has_video
            && !inner.has_video
            && !inner.audio_only
        {
            if let Some(m) = inner.mpv {
                mpv_set_str(m, "vid", "no");
                mpv_set_str(m, "vid", "auto");
            }
        }
    }

    pub fn emit_error(&self, message: impl Into<String>) {
        let _ = self.core.events.send(PlayerEvent::Error(message.into()));
    }

    pub fn check_autoplay(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.autoplay(hooks, actions);
        });
    }

    pub fn set_offline(&self, offline: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if inner.offline == offline {
                return;
            }
            inner.offline = offline;
            inner.preload_next(hooks, actions);
        });
    }

    pub fn save_session(&self) {
        self.core.save_session_now();
    }

    pub fn track(&self) -> Option<Track> {
        self.core.inner.lock().unwrap().track()
    }
    pub fn queue(&self) -> Arc<Vec<Track>> {
        self.core.inner.lock().unwrap().queue.clone()
    }
    pub fn index(&self) -> i32 {
        self.core.inner.lock().unwrap().index
    }
    pub fn position(&self) -> f64 {
        self.core.inner.lock().unwrap().position
    }
    pub fn duration(&self) -> f64 {
        self.core.inner.lock().unwrap().duration
    }
    pub fn paused(&self) -> bool {
        self.core.inner.lock().unwrap().paused
    }
    pub fn idle(&self) -> bool {
        self.core.inner.lock().unwrap().idle
    }
    pub fn buffering(&self) -> bool {
        self.core.inner.lock().unwrap().buffering
    }
    pub fn volume(&self) -> f64 {
        self.core.inner.lock().unwrap().volume
    }
    pub fn muted(&self) -> bool {
        self.core.inner.lock().unwrap().muted
    }
    pub fn speed(&self) -> f64 {
        self.core.inner.lock().unwrap().speed
    }
    pub fn audio_only(&self) -> bool {
        self.core.inner.lock().unwrap().audio_only
    }
    pub fn has_video(&self) -> bool {
        let inner = self.core.inner.lock().unwrap();
        inner.has_video && !inner.remote
    }
    pub fn can_video(&self) -> bool {
        self.core.inner.lock().unwrap().can_video()
    }
    pub fn stream(&self) -> String {
        self.core.inner.lock().unwrap().stream.clone()
    }
    pub fn shuffle(&self) -> bool {
        self.core.inner.lock().unwrap().shuffle
    }
    pub fn repeat(&self) -> String {
        self.core.inner.lock().unwrap().repeat.clone()
    }
    pub fn origin(&self) -> String {
        self.core.inner.lock().unwrap().origin.clone()
    }
    pub fn crossfade(&self) -> f64 {
        self.core.inner.lock().unwrap().crossfade
    }
    pub fn sponsor_block(&self) -> bool {
        self.core.inner.lock().unwrap().sponsor_block
    }
    pub fn trim_silence(&self) -> bool {
        self.core.inner.lock().unwrap().trim_silence
    }
    pub fn remote(&self) -> bool {
        self.core.inner.lock().unwrap().remote
    }

    pub fn play_tracks(
        &self,
        tracks: Vec<Track>,
        start: usize,
        origin: &str,
        shuffle: Option<bool>,
    ) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.play_tracks_inner(tracks, start, origin, shuffle, hooks, actions);
        });
    }

    pub fn play_at(&self, i: usize) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.play_at_inner(i, hooks, actions);
        });
    }

    pub fn enqueue(&self, track: Track) {
        self.enqueue_all(vec![track]);
    }

    pub fn enqueue_all(&self, tracks: Vec<Track>) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.enqueue_inner(tracks, hooks, actions);
        });
    }

    pub fn play_next(&self, track: Track) {
        self.core.with_inner(|inner, hooks, actions| {
            let pos = ((inner.index + 1).max(0) as usize).min(inner.queue.len());
            inner.queue_mut().insert(pos, track.clone());
            if !inner.unshuffled.is_empty() {
                inner.unshuffled.push(track);
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            if inner.idle && inner.index < 0 {
                inner.play_at_inner(0, hooks, actions);
            }
        });
    }

    pub fn remove_at(&self, i: usize) {
        self.core.with_inner(|inner, hooks, actions| {
            if i >= inner.queue.len() {
                return;
            }
            let removed = inner.queue_mut().remove(i);
            if let Some(pos) = inner.unshuffled.iter().position(|x| x.key() == removed.key()) {
                inner.unshuffled.remove(pos);
            }
            let idx = i as i32;
            let before = idx < inner.index;
            if before {
                inner.index -= 1;
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            if before {
                inner.emit(PlayerEvent::TrackChanged, hooks, actions);
            } else if idx == inner.index {
                if (inner.index as usize) < inner.queue.len() {
                    let target = inner.index as usize;
                    inner.play_at_inner(target, hooks, actions);
                } else {
                    inner.index = -1;
                    inner.stop_inner(hooks, actions);
                    inner.emit(PlayerEvent::TrackChanged, hooks, actions);
                }
            }
        });
    }

    pub fn move_item(&self, from: usize, to: usize) {
        self.core.with_inner(|inner, hooks, actions| {
            let len = inner.queue.len();
            if from >= len || to >= len || from == to {
                return;
            }
            let queue = inner.queue_mut();
            let item = queue.remove(from);
            queue.insert(to, item);
            let from_i = from as i32;
            let to_i = to as i32;
            if inner.index == from_i {
                inner.index = to_i;
            } else if from_i < inner.index && to_i >= inner.index {
                inner.index -= 1;
            } else if from_i > inner.index && to_i <= inner.index {
                inner.index += 1;
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            inner.emit(PlayerEvent::TrackChanged, hooks, actions);
        });
    }

    pub fn clear_queue(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            let current = inner.track();
            let q = current.iter().cloned().collect();
            let index = if current.is_some() { 0 } else { -1 };
            inner.set_queue_inner(q, index, hooks, actions);
            inner.emit(PlayerEvent::TrackChanged, hooks, actions);
        });
    }

    pub fn next(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.next_inner(hooks, actions);
        });
    }

    pub fn previous(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            if inner.position > 3.0 || inner.index <= 0 {
                inner.emit(PlayerEvent::Seeked, hooks, actions);
                inner.seek_to(0.0, hooks, actions);
            } else {
                let prev = (inner.index - 1) as usize;
                inner.play_at_inner(prev, hooks, actions);
            }
        });
    }

    pub fn toggle_pause(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            let p = !inner.paused;
            inner.set_paused_inner(p, hooks, actions);
        });
    }

    pub fn set_paused(&self, paused: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.set_paused_inner(paused, hooks, actions);
        });
    }

    pub fn seek(&self, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }
        self.core.with_inner(|inner, hooks, actions| {
            inner.emit(PlayerEvent::Seeked, hooks, actions);
            inner.seek_to(seconds, hooks, actions);
        });
    }

    pub fn stop(&self) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.stop_inner(hooks, actions);
        });
    }

    pub fn set_volume(&self, volume: f64) {
        // NaN passes clamp and would end up in the settings file
        if !volume.is_finite() {
            return;
        }
        self.core.with_inner(|inner, hooks, actions| {
            let v = volume.clamp(0.0, 100.0);
            if inner.fading {
                inner.volume = v;
                inner.emit(PlayerEvent::VolumeChanged(v), hooks, actions);
                return;
            }
            if let Some(a) = inner.active {
                mpv_set_double_async(a, "volume", v);
            }
        });
    }

    pub fn set_muted(&self, muted: bool) {
        self.core.with_inner(|inner, _hooks, _actions| {
            for h in inner.handles().into_iter().flatten() {
                mpv_set_flag_async(h, "mute", muted);
            }
        });
    }

    pub fn set_speed(&self, speed: f64) {
        if !speed.is_finite() {
            return;
        }
        self.core.with_inner(|inner, hooks, actions| {
            let s = speed.clamp(0.25, 4.0);
            let slowed = s < 1.0;
            if slowed != (inner.speed < 1.0) {
                for h in inner.handles().into_iter().flatten() {
                    if slowed {
                        mpv_cmd_async(h, &["af", "add", TEMPO_FILTER]);
                    } else {
                        mpv_cmd_async(h, &["af", "remove", "@orangtempo"]);
                    }
                }
            }
            if s != inner.speed {
                inner.speed = s;
                inner.emit(PlayerEvent::SpeedChanged(s), hooks, actions);
            }
            let played = inner.played();
            for h in inner.handles().into_iter().flatten() {
                mpv_set_double_async(h, "speed", played);
            }
            if inner.remote && (s - 1.0).abs() >= 1e-6 {
                let pos = inner.position;
                inner.load_inner(pos, true, hooks, actions);
            }
        });
    }

    pub fn set_audio_only(&self, audio_only: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if audio_only == inner.audio_only {
                return;
            }
            inner.audio_only = audio_only;
            inner.emit(PlayerEvent::AudioOnlyChanged(audio_only), hooks, actions);
            if inner.idle || inner.index < 0 || inner.remote {
                return;
            }
            if inner.active == inner.mpv && (audio_only || inner.file_has_video) {
                if let Some(m) = inner.mpv {
                    mpv_set_str(m, "vid", if audio_only { "no" } else { "auto" });
                }
            } else if !audio_only && inner.can_video() {
                if let Some(t) = inner.track() {
                    if inner.url(&t) != tracks::playable(&t) {
                        inner.add_video(&t, actions);
                    } else {
                        let pos = inner.position;
                        inner.load_inner(pos, true, hooks, actions);
                    }
                }
            }
            inner.preloaded = -1;
            inner.preload_next(hooks, actions);
        });
    }

    pub fn set_shuffle(&self, shuffle: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if shuffle == inner.shuffle {
                return;
            }
            inner.shuffle = shuffle;
            inner.emit(PlayerEvent::ShuffleChanged(shuffle), hooks, actions);
            if inner.queue.is_empty() {
                return;
            }
            let current = inner.track();
            if shuffle {
                inner.unshuffled = inner.queue.to_vec();
                inner.shuffle_after_current();
            } else if !inner.unshuffled.is_empty() {
                inner.queue = Arc::new(std::mem::take(&mut inner.unshuffled));
                inner.index = current
                    .as_ref()
                    .and_then(|c| {
                        inner
                            .queue
                            .iter()
                            .position(|x| x == c)
                            .or_else(|| inner.queue.iter().position(|x| x.key() == c.key()))
                    })
                    .map(|p| p as i32)
                    .unwrap_or(-1);
            }
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            inner.emit(PlayerEvent::TrackChanged, hooks, actions);
        });
    }

    pub fn set_repeat(&self, repeat: &str) {
        self.core.with_inner(|inner, hooks, actions| {
            if repeat == inner.repeat {
                return;
            }
            inner.repeat = repeat.to_string();
            inner.emit(PlayerEvent::RepeatChanged(inner.repeat.clone()), hooks, actions);
        });
    }

    pub fn set_crossfade(&self, seconds: f64) {
        self.core.with_inner(|inner, hooks, actions| {
            let s = seconds.clamp(0.0, 12.0);
            if s == inner.crossfade {
                return;
            }
            inner.crossfade = s;
            inner.emit(PlayerEvent::CrossfadeChanged(s), hooks, actions);
        });
    }

    pub fn set_sponsor_block(&self, on: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if on == inner.sponsor_block {
                return;
            }
            inner.sponsor_block = on;
            inner.emit(PlayerEvent::SponsorBlockChanged(on), hooks, actions);
        });
    }

    pub fn set_trim_silence(&self, on: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if on == inner.trim_silence {
                return;
            }
            inner.trim_silence = on;
            inner.emit(PlayerEvent::TrimSilenceChanged(on), hooks, actions);
            for h in inner.handles().into_iter().flatten() {
                if on {
                    mpv_cmd_async(h, &["af", "add", SILENCE_FILTER]);
                } else {
                    mpv_cmd_async(h, &["af", "remove", "@orangsilence"]);
                }
            }
            if !on && inner.skip != 1.0 {
                inner.skip = 1.0;
                if let Some(a) = inner.active {
                    mpv_set_double_async(a, "speed", inner.played());
                }
            }
        });
    }

    /// eq in dB, balance -1 to 1, width 0 to 3 where 1 is normal
    pub fn set_audio_effects(&self, eq: &[f64], balance: f64, width: f64) {
        const BANDS: [i32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
        let mut entries = Vec::new();
        let mut graph = Vec::new();
        let mut flat = true;
        for (i, &band) in BANDS.iter().enumerate() {
            if i >= eq.len() {
                break;
            }
            let g = eq[i].clamp(-20.0, 20.0);
            flat &= g.abs() < 0.05;
            entries.push(format!("entry({band},{g:.1})"));
        }
        if !flat {
            graph.push(format!("firequalizer=gain_entry='{}'", entries.join(";")));
        }
        if balance.abs() >= 0.01 {
            graph.push(format!(
                "stereotools=balance_out={:.2}",
                balance.clamp(-1.0, 1.0)
            ));
        }
        let width = width.clamp(0.0, 3.0);
        if (width - 1.0).abs() >= 0.01 {
            graph.push(format!("extrastereo=m={width:.2}"));
        }
        let af = if graph.is_empty() {
            String::new()
        } else {
            format!("@orang:lavfi=[{}]", graph.join(","))
        };

        self.core.with_inner(|inner, _hooks, actions| {
            actions.push(PostAction::SpotifySetEffects {
                eq: eq.to_vec(),
                balance,
                width,
            });
            if af == inner.af {
                return;
            }
            inner.af = af;
            for h in inner.handles().into_iter().flatten() {
                if inner.af.is_empty() {
                    mpv_cmd_async(h, &["af", "remove", "@orang"]);
                } else {
                    mpv_cmd_async(h, &["af", "add", &inner.af]);
                }
            }
        });
    }

    pub fn set_video_adjust(&self, name: &str, value: i32) {
        if matches!(name, "brightness" | "contrast" | "saturation" | "hue") {
            let clamped = value.clamp(-100, 100).to_string();
            let inner = self.core.inner.lock().unwrap();
            if let Some(m) = inner.mpv {
                mpv_set_str(m, name, &clamped);
            }
        }
    }

    pub fn update_track(&self, fields: &Map<String, Value>) {
        self.core.with_inner(|inner, hooks, actions| {
            if inner.index < 0 || (inner.index as usize) >= inner.queue.len() {
                return;
            }
            let idx = inner.index as usize;
            if let Some(updated) = apply_json_fields(&inner.queue[idx], fields) {
                inner.queue_mut()[idx] = updated;
                inner.emit(PlayerEvent::TrackChanged, hooks, actions);
                inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            }
        });
    }

    pub fn update_track_with(&self, f: impl FnOnce(&mut Track)) {
        self.core.with_inner(|inner, hooks, actions| {
            inner.update_track_with_fn(f, hooks, actions);
        });
    }

    pub fn remote_event(&self, event: &str, uri: &str, position: f64) {
        self.core.with_inner(|inner, hooks, actions| {
            let Some(t) = inner.track() else { return };
            if !inner.remote || uri != format!("spotify:track:{}", t.id) {
                return;
            }
            if matches!(event, "position" | "playing" | "paused") {
                inner.position = position;
                inner.emit(PlayerEvent::PositionChanged(position), hooks, actions);
            }
            if matches!(event, "playing" | "paused") {
                let p = event == "paused";
                if inner.paused != p {
                    inner.paused = p;
                    inner.emit(PlayerEvent::PausedChanged(p), hooks, actions);
                }
                if inner.buffering {
                    inner.buffering = false;
                    inner.emit(PlayerEvent::BufferingChanged(false), hooks, actions);
                }
            } else if event == "loading" {
                inner.buffering = true;
                inner.emit(PlayerEvent::BufferingChanged(true), hooks, actions);
            } else if event == "end" {
                inner.emit(PlayerEvent::Finished(t), hooks, actions);
                if inner.repeat != "off" || (inner.index as usize) + 1 < inner.queue.len() {
                    inner.advance(hooks, actions);
                } else {
                    inner.remote = false;
                    inner.idle = true;
                    inner.emit(PlayerEvent::IdleChanged(true), hooks, actions);
                }
            } else if event == "unavailable" {
                if !t.remote_retried {
                    let key = t.key();
                    inner.update_track_with_fn(|tr| tr.remote_retried = true, hooks, actions);
                    actions.push(PostAction::ScheduleRemoteRetry(key));
                    return;
                }
                inner.emit(
                    PlayerEvent::Error(format!(
                        "Spotify won't play {} here, trying the YouTube match",
                        t.title
                    )),
                    hooks,
                    actions,
                );
                inner.update_track_with_fn(|tr| tr.remote_failed = true, hooks, actions);
                inner.load_inner(0.0, false, hooks, actions);
            }
        });
    }

    /// small speed changes to stay in sync, on top of the users speed
    pub fn set_rate(&self, rate: f64) {
        self.core.with_inner(|inner, _hooks, _actions| {
            inner.set_rate_inner(rate);
        });
    }

    /// spotify cant play in a room, so its songs move to youtube
    pub fn set_shared(&self, shared: bool) {
        self.core.with_inner(|inner, hooks, actions| {
            if shared == inner.shared {
                return;
            }
            inner.shared = shared;
            if !shared {
                inner.set_rate_inner(1.0);
            }
            if shared && inner.remote {
                let pos = inner.position;
                let paused = inner.paused;
                inner.load_inner(pos, paused, hooks, actions);
            }
        });
    }

    /// keeps the current song playing when the room has the same one
    pub fn adopt_queue(&self, tracks: Vec<Track>) {
        self.core.with_inner(|inner, hooks, actions| {
            if tracks.is_empty() {
                return;
            }
            if inner.index < 0
                || inner.track().map(|t| t.key()).as_deref() != Some(tracks[0].key().as_str())
            {
                inner.play_tracks_inner(tracks, 0, "", Some(false), hooks, actions);
                return;
            }
            let mut current = inner.track().unwrap();
            if !tracks[0].yt_match.is_empty() && current.yt_match.is_empty() {
                current.yt_match = tracks[0].yt_match.clone();
            }
            let mut new_q = Vec::with_capacity(tracks.len());
            new_q.push(current);
            new_q.extend(tracks.into_iter().skip(1));
            inner.queue = Arc::new(new_q);
            inner.unshuffled.clear();
            inner.index = 0;
            if inner.shuffle {
                inner.shuffle = false;
                inner.emit(PlayerEvent::ShuffleChanged(false), hooks, actions);
            }
            inner.preloaded = -1;
            inner.preloaded_url.clear();
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
            inner.emit(PlayerEvent::TrackChanged, hooks, actions);
        });
    }

    pub fn cache_path(&self, track: &Track) -> String {
        cache_file_path(track).to_string_lossy().into_owned()
    }

    /// a copy that can be sent to the room, never the users own files
    pub fn offline_file(&self, i: usize) -> Option<String> {
        self.core.with_inner(|inner, hooks, actions| {
            let t = inner.resolve(i as i32, hooks, actions)?;
            let u = inner.url(&t);
            if u.is_empty() || u.contains("://") || t.key().starts_with("local:") {
                None
            } else {
                Some(u)
            }
        })
    }

    pub fn play_from_relay(&self, url: &str, format: &str) {
        self.core.with_inner(|inner, hooks, actions| {
            let u = url.to_string();
            let fmt = format.to_string();
            inner.update_track_with_fn(
                |t| {
                    t.relay_url = u;
                    t.relay_format = fmt;
                },
                hooks,
                actions,
            );
            inner.load_inner(0.0, false, hooks, actions);
        });
    }

    pub fn track_from_url(&self, text: &str) -> Option<Track> {
        tracks::from_url(text)
    }

    pub fn format_time(&self, seconds: f64) -> String {
        tracks::format_time(seconds)
    }

    pub fn expand(&self, items: &[String]) -> Vec<Track> {
        let mut out = Vec::new();
        for item in items {
            out.extend(tracks::open(item));
        }
        out
    }

    pub fn copy_text(&self, text: &str) {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.to_owned());
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.close();
    }
}

impl Player {
    /// the video renderer has to be gone already
    pub fn close(&self) {
        let should_save = {
            let inner = self.core.inner.lock().unwrap();
            if inner.destroyed {
                return;
            }
            inner.session_dirty || !inner.queue.is_empty()
        };
        if should_save {
            self.core.save_session_now();
        }

        if let Ok(mut tasks) = self.core.tasks.lock() {
            tasks.abort_all();
        }

        self.core.shutdown.store(true, Ordering::SeqCst);
        self.core.wakeup.notify();

        if let Ok(mut guard) = self.event_thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }

        let handles = {
            let mut inner = self.core.inner.lock().unwrap();
            inner.destroyed = true;
            inner.active = None;
            inner.fade_out = None;
            self.core
                .mpv_ptr
                .store(std::ptr::null_mut(), Ordering::SeqCst);
            [inner.mpv.take(), inner.aux.take()]
        };

        for h in handles.into_iter().flatten() {
            unsafe {
                mpv_set_wakeup_callback(h.as_ptr(), None, std::ptr::null_mut());
                mpv_terminate_destroy(h.as_ptr());
            }
        }
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Player>();
};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AOrd};

    fn dummy_track(id: &str, title: &str) -> Track {
        Track {
            source: "youtube".into(),
            id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            duration: 180.0,
            ..Default::default()
        }
    }

    fn isolated_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orang_player_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn player_lifecycle_queue_session_and_effects() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());

        let player = Player::new_default().expect("mpv initializes");
        assert!(!player.mpv_handle().is_null());

        let snap = player.snapshot();
        assert!(snap.idle);
        assert_eq!(snap.index, -1);
        assert_eq!(snap.repeat, "off");
        assert!(snap.sponsor_block);

        player.set_repeat("all");
        assert_eq!(player.repeat(), "all");
        player.set_crossfade(25.0);
        assert_eq!(player.crossfade(), 12.0);
        player.set_crossfade(-3.0);
        assert_eq!(player.crossfade(), 0.0);
        player.set_trim_silence(true);
        assert!(player.trim_silence());
        player.set_trim_silence(false);
        assert!(!player.trim_silence());
        player.set_sponsor_block(false);
        assert!(!player.sponsor_block());
        player.set_audio_only(true);
        assert!(player.audio_only());

        player.set_audio_effects(&[3.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -2.0], 0.25, 1.5);
        player.set_audio_effects(&[0.0; 10], 0.0, 1.0);
        player.set_video_adjust("brightness", 15);
        player.set_video_adjust("invalid", 50);

        let t1 = dummy_track("dQw4w9WgXcQ", "One");
        let t2 = dummy_track("A2VpR8HahKc", "Two");
        let t3 = dummy_track("abcdefghijk", "Three");
        player.set_offline(true); // no network in tests
        player.play_tracks(vec![t1.clone(), t2.clone(), t3.clone()], 0, "TestList", Some(false));
        assert_eq!(player.queue().len(), 3);
        assert_eq!(player.origin(), "TestList");
        assert_eq!(player.index(), 0);

        player.move_item(2, 1);
        assert_eq!(player.queue()[1].id, "abcdefghijk");
        player.set_shuffle(true);
        assert!(player.shuffle());
        player.set_shuffle(false);
        assert!(!player.shuffle());
        assert_eq!(player.queue()[1].id, "abcdefghijk");

        player.save_session();
        assert!(paths::session_file().exists());
        drop(player);

        let restored = Player::new_default().expect("second mpv initializes");
        assert_eq!(restored.queue().len(), 3);
        assert_eq!(restored.origin(), "TestList");
        assert_eq!(restored.repeat(), "all");
        assert!(restored.paused());
        drop(restored);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_newest_queue_wins_when_two_saves_meet() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());
        let player = Player::new_default().expect("mpv initializes");
        player.set_offline(true);
        let many = (0..3000).map(|i| dummy_track(&format!("t{i}"), "T")).collect();
        player.play_tracks(many, 0, "", Some(false));
        for round in 0..60 {
            std::thread::scope(|s| {
                s.spawn(|| player.core.save_session_now());
                std::thread::sleep(Duration::from_micros(200 * (round % 10)));
                player.enqueue(dummy_track(&format!("last{round}"), "T"));
                player.save_session();
            });
            let saved: SessionState = serde_json::from_slice(&fs::read(paths::session_file()).unwrap()).expect("a whole file");
            assert_eq!(saved.queue.last().unwrap().id, format!("last{round}"));
        }
        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn starting_removes_old_covers() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());
        let dir = paths::cover_cache_dir();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("new.img"), b"x").unwrap();
        fs::File::create(dir.join("old.img")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(200 * 86_400)).unwrap();
        let player = Player::new_default().expect("mpv initializes");
        wait_until("the old cover goes", || !dir.join("old.img").exists());
        assert!(dir.join("new.img").exists());
        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_cache_files_are_removed() {
        let dir = std::env::temp_dir().join(format!("orang_cache_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("new.img"), b"x").unwrap();
        let old = fs::File::create(dir.join("old.img")).unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(200 * 86_400)).unwrap();
        evict_stale_cache(&dir);
        assert!(dir.join("new.img").exists());
        assert!(!dir.join("old.img").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn queue_edits_keep_the_index_and_bad_numbers_are_ignored() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());
        let player = Player::new_default().expect("mpv initializes");
        player.set_offline(true);

        // no current song here, a late radio answer must not overflow
        player.play_tracks(vec![dummy_track("a", "A"), dummy_track("x", "X")], 1, "", Some(false));
        player.remove_at(1);
        assert_eq!(player.index(), -1);
        let last = player.queue()[0].key();
        player.core.apply_radio_tracks(last, vec![dummy_track("b", "B")]);
        assert_eq!(player.queue().len(), 2);

        let many: Vec<Track> = (0..5000).map(|i| dummy_track(&format!("t{i}"), "T")).collect();
        player.play_tracks(many.clone(), 3, "", Some(false));
        let before = player.queue();
        player.enqueue_all(many);
        assert_eq!(player.queue().len(), 10_000);
        assert_eq!(before.len(), 5000);

        player.remove_at(0);
        assert_eq!(player.index(), 2);
        player.clear_queue();
        assert!((player.index() as usize) < player.queue().len());
        assert_eq!(player.queue()[player.index() as usize].id, "t3");

        player.set_volume(40.0);
        player.set_volume(f64::NAN);
        player.set_speed(f64::INFINITY);
        player.seek(f64::NAN);
        // mpv answers a bit later
        for _ in 0..100 {
            if player.volume() == 40.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(player.volume(), 40.0);
        assert_eq!(player.speed(), 1.0);

        player.close();
        player.close();
        assert!(player.mpv_handle().is_null());
        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    struct SyncHookMock {
        match_calls: AtomicUsize,
        spotify_plays: AtomicUsize,
    }

    impl PlayerHooks for SyncHookMock {
        fn spotify_can_play(&self) -> bool {
            true
        }
        fn spotify_play(&self, _track: &Track, _start: f64, _paused: bool) {
            self.spotify_plays.fetch_add(1, AOrd::SeqCst);
        }
        fn search_match(&self, _track: Track, done: Box<dyn FnOnce(String) + Send>) {
            self.match_calls.fetch_add(1, AOrd::SeqCst);
            // answers right away, would hang if the lock was still held
            done(String::new());
        }
    }

    #[test]
    fn reentrant_hooks_and_spotify_remote_events() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());

        let mock = Arc::new(SyncHookMock {
            match_calls: AtomicUsize::new(0),
            spotify_plays: AtomicUsize::new(0),
        });
        let player = Player::new(mock.clone()).expect("mpv initializes");

        let sp = Track {
            source: "spotify".into(),
            id: "4uLU6hMCjMI75M1A2tKUQC".into(),
            title: "Never Gonna Give You Up".into(),
            artist: "Rick Astley".into(),
            duration: 213.0,
            ..Default::default()
        };
        player.play_tracks(vec![sp.clone()], 0, "", Some(false));
        assert!(player.remote());
        assert_eq!(mock.spotify_plays.load(AOrd::SeqCst), 1);

        player.remote_event("playing", "spotify:track:4uLU6hMCjMI75M1A2tKUQC", 12.5);
        assert_eq!(player.position(), 12.5);
        assert!(!player.paused());
        assert!(!player.buffering());

        player.remote_event("paused", "spotify:track:4uLU6hMCjMI75M1A2tKUQC", 15.0);
        assert!(player.paused());

        // no match was found, so it has to stop and not ask again
        player.set_shared(true);
        assert!(!player.remote());
        assert_eq!(mock.match_calls.load(AOrd::SeqCst), 1);

        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    pub(crate) fn write_silent_wav(path: &Path, duration_ms: u32) {
        let sample_rate: u32 = 8000;
        let num_samples = sample_rate * duration_ms / 1000;
        let data_size = num_samples * 2;
        let riff_size = 36 + data_size;
        let mut buf = Vec::with_capacity((44 + data_size) as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&riff_size.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // pcm
        buf.extend_from_slice(&1u16.to_le_bytes()); // mono
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_size.to_le_bytes());
        buf.resize(buf.len() + data_size as usize, 0u8);
        fs::write(path, buf).unwrap();
    }

    #[test]
    fn real_mpv_local_wav_events_and_queue_ops() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());

        let wav = root.join("beep.wav");
        // long enough that it does not end while the queue is checked
        write_silent_wav(&wav, 60_000);
        let t = tracks::local_track(&wav);

        let player = Player::new_default().expect("mpv initializes");
        let mut rx = player.subscribe();

        player.set_muted(true);
        player.set_volume(42.0);
        player.set_speed(0.75);
        assert_eq!(player.speed(), 0.75);
        player.set_speed(1.0);

        player.play_tracks(vec![t.clone()], 0, "Local", Some(false));

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_duration = false;
        let mut saw_vol = false;
        while Instant::now() < deadline && !(saw_duration && saw_vol) {
            match rx.try_recv() {
                Ok(PlayerEvent::DurationChanged(d)) if d > 0.1 => saw_duration = true,
                Ok(PlayerEvent::VolumeChanged(v)) if (v - 42.0).abs() < 0.5 => saw_vol = true,
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert!(saw_vol, "expected VolumeChanged(42.0) from mpv wakeup");
        assert!(saw_duration, "expected DurationChanged(>0.1) from mpv wakeup");
        assert!(player.muted());

        let mut fields = Map::new();
        fields.insert("artist".into(), Value::String("Test Artist".into()));
        player.update_track(&fields);
        assert_eq!(player.track().unwrap().artist, "Test Artist");

        assert!(player.offline_file(0).is_none());
        let yt = dummy_track("dQw4w9WgXcQ", "Rick");
        let cp = player.cache_path(&yt);
        assert!(cp.contains("orangplayer"));
        assert!(cp.contains("audio"));

        let t_next = dummy_track("A2VpR8HahKc", "Next");
        player.adopt_queue(vec![t.clone(), t_next.clone()]);
        assert_eq!(player.queue().len(), 2);
        assert_eq!(player.track().unwrap().artist, "Test Artist");

        player.play_next(yt);
        assert_eq!(player.queue().len(), 3);
        player.remove_at(1);
        assert_eq!(player.queue().len(), 2);
        player.clear_queue();
        assert_eq!(player.queue().len(), 1);
        player.stop();

        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    struct Tags;
    impl PlayerHooks for Tags {
        fn file_track(&self, path: &str) -> Option<Track> {
            Some(Track { title: format!("Song {}", tracks::complete_base_name(Path::new(path))), artist: "Someone".into(), ..Default::default() })
        }
    }

    pub(crate) fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !ok() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn opened_files_get_their_titles_and_stay_removed() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());
        let player = Player::new(Arc::new(Tags)).expect("mpv initializes");
        let files = (0..30).map(|i| tracks::local_track(&root.join(format!("{i}.mp3")))).collect();
        player.core.with_inner(|inner, hooks, actions| {
            inner.shuffle = true;
            inner.unshuffled = files;
            let queue = inner.unshuffled.clone();
            inner.queue = Arc::new(queue);
            inner.emit(PlayerEvent::QueueChanged, hooks, actions);
        });
        wait_until("titles", || player.queue().iter().enumerate().all(|(i, t)| t.title == format!("Song {i}") && t.artist == "Someone"));

        // the two lists may know different things about one song
        player.core.inner.lock().unwrap().unshuffled[5].title = "5".into();
        player.remove_at(5);
        player.set_shuffle(false);
        assert_eq!(player.queue().len(), 29);
        assert!(player.queue().iter().all(|t| !t.path.ends_with("/5.mp3")));

        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pipewire_that_can_hang_is_not_used() {
        for bad in ["1.5.81", "1.6.0", "1.6.8", "1.6.11"] {
            assert_eq!(outputs_for(bad), "pulse,alsa", "{bad}");
        }
        for good in ["", "1.4.10", "1.6.12", "1.7.0", "2.0.0"] {
            assert_eq!(outputs_for(good), "pipewire,pulse,alsa", "{good}");
        }
    }

    #[test]
    fn a_lost_sound_output_is_opened_again() {
        let root = isolated_root();
        let _guard = paths::lock_test_root(root.clone());
        let wav = root.join("long.wav");
        write_silent_wav(&wav, 60_000);
        let player = Player::new_default().expect("mpv initializes");
        let mpv = player.core.inner.lock().unwrap().mpv.unwrap();
        mpv_set_str(mpv, "ao", "null");
        player.play_tracks(vec![tracks::local_track(&wav)], 0, "", Some(false));
        wait_until("silence is noticed", || player.core.inner.lock().unwrap().silent[0]);
        wait_until("output is asked for again", || player.core.inner.lock().unwrap().sound_tries > 0);
        mpv_set_str(mpv, "ao-pcm-file", "/dev/null");
        mpv_set_str(mpv, "ao", "pcm");
        wait_until("sound is back", || !player.core.inner.lock().unwrap().silent[0]);

        drop(player);
        drop(_guard);
        let _ = fs::remove_dir_all(&root);
    }
}
