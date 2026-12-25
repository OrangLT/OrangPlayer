use crate::paths;
use crate::tracks::Track;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const SECOND: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(1) };

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpotifyPlaylist {
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub subtitle: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpotifySnapshot {
    pub available: bool,
    pub logged_in: bool,
    pub premium: bool,
    pub name: String,
    pub user: String,
    pub image: String,
    pub search_enabled: bool,
    pub busy: bool,
    pub playlists: Vec<SpotifyPlaylist>,
}

#[derive(Debug, Clone)]
pub enum SpotifyEvent {
    StatusChanged,
    BusyChanged,
    PlaylistsChanged,
    LikedLoaded(Vec<Track>),
    PlaylistLoaded {
        uri: String,
        name: String,
        tracks: Vec<Track>,
    },
    PlaylistFailed {
        uri: String,
        error: String,
    },
    Suggested {
        tag: String,
        tracks: Vec<Track>,
    },
    LyricsLoaded {
        key: String,
        body: String,
        synced: bool,
    },
    SearchResults {
        query: String,
        tracks: Vec<Track>,
        error: String,
    },
    RemoteEvent {
        event: String,
        uri: String,
        position: f64,
    },
    Error(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedPlaylist {
    #[serde(default)]
    uri: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SavedLists {
    #[serde(default)]
    playlists: Vec<SpotifyPlaylist>,
    #[serde(default)]
    lists: HashMap<String, CachedPlaylist>,
}

type ReplyCb = Box<dyn FnOnce(Value, String) + Send + 'static>;

struct State {
    program: Option<PathBuf>,
    stdin_tx: Option<mpsc::UnboundedSender<String>>,
    replies: HashMap<i64, ReplyCb>,
    next_id: i64,
    restarts: u32,
    shutting_down: bool,
    logged_in: bool,
    premium: bool,
    search_enabled: bool,
    busy: bool,
    name: String,
    user: String,
    image: String,
    playlists: Vec<SpotifyPlaylist>,
    liked: Vec<Track>,
    playlist_cache: HashMap<String, CachedPlaylist>,
    save_task: Option<JoinHandle<()>>,
    restart_task: Option<JoinHandle<()>>,
}

struct Inner {
    rt: Handle,
    events: mpsc::UnboundedSender<SpotifyEvent>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct SpotifyService {
    inner: Arc<Inner>,
}

impl SpotifyService {
    pub fn new(rt: Handle, events: mpsc::UnboundedSender<SpotifyEvent>) -> Self {
        Self::with_program(rt, events, find_sidecar())
    }

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<SpotifyEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx), rx)
    }

    pub fn with_program(
        rt: Handle,
        events: mpsc::UnboundedSender<SpotifyEvent>,
        program: Option<PathBuf>,
    ) -> Self {
        let saved = load_saved_lists();
        let svc = Self {
            inner: Arc::new(Inner {
                rt,
                events,
                state: Mutex::new(State {
                    program,
                    stdin_tx: None,
                    replies: HashMap::new(),
                    next_id: 1,
                    restarts: 0,
                    shutting_down: false,
                    logged_in: false,
                    premium: false,
                    search_enabled: false,
                    busy: false,
                    name: String::new(),
                    user: String::new(),
                    image: String::new(),
                    playlists: saved.playlists,
                    liked: Vec::new(),
                    playlist_cache: saved.lists,
                    save_task: None,
                    restart_task: None,
                }),
            }),
        };
        svc.start();
        svc
    }

    pub fn snapshot(&self) -> SpotifySnapshot {
        let st = self.inner.state.lock().unwrap();
        SpotifySnapshot {
            available: st.program.is_some(),
            logged_in: st.logged_in,
            premium: st.premium,
            name: st.name.clone(),
            user: st.user.clone(),
            image: st.image.clone(),
            search_enabled: st.search_enabled,
            busy: st.busy,
            playlists: st.playlists.clone(),
        }
    }

    pub fn available(&self) -> bool {
        self.inner.state.lock().unwrap().program.is_some()
    }

    pub fn logged_in(&self) -> bool {
        self.inner.state.lock().unwrap().logged_in
    }

    pub fn can_play(&self) -> bool {
        let st = self.inner.state.lock().unwrap();
        st.logged_in && st.premium
    }

    pub fn shutdown(&self) {
        let stdin_tx = {
            let mut st = self.inner.state.lock().unwrap();
            st.shutting_down = true;
            if let Some(h) = st.restart_task.take() {
                h.abort();
            }
            st.stdin_tx.take()
        };
        if let Some(tx) = stdin_tx {
            let _ = tx.send("{\"cmd\":\"quit\"}\n".to_string());
        }
    }

    pub fn login(&self) {
        self.set_busy(true);
        let svc = self.clone();
        self.send(
            json!({ "cmd": "login" }),
            Some(Box::new(move |_, err| {
                svc.set_busy(false);
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::Error(format!("Spotify login failed: {err}")));
                }
            })),
        );
    }

    pub fn logout(&self) {
        self.send(json!({ "cmd": "logout" }), None);
        {
            let mut st = self.inner.state.lock().unwrap();
            st.playlists.clear();
            st.liked.clear();
            st.playlist_cache.clear();
            if let Some(h) = st.save_task.take() {
                h.abort();
            }
        }
        let _ = std::fs::remove_file(paths::spotify_lists_file());
        self.emit(SpotifyEvent::PlaylistsChanged);
    }

    pub fn search_login(&self) {
        self.set_busy(true);
        let svc = self.clone();
        self.send(
            json!({ "cmd": "search_login" }),
            Some(Box::new(move |_, err| {
                svc.set_busy(false);
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::Error(format!(
                        "Spotify search login failed: {err}"
                    )));
                }
            })),
        );
    }

    pub fn search_logout(&self) {
        self.send(json!({ "cmd": "search_logout" }), None);
    }

    pub fn refresh(&self) {
        if self.logged_in() {
            self.sync_library();
        }
    }

    pub fn load_playlist(&self, uri: &str, fresh: bool) {
        if !fresh {
            let cached = self
                .inner
                .state
                .lock()
                .unwrap()
                .playlist_cache
                .get(uri)
                .cloned();
            if let Some(p) = cached {
                self.emit(SpotifyEvent::PlaylistLoaded {
                    uri: uri.to_string(),
                    name: p.name,
                    tracks: p.tracks,
                });
                return;
            }
        }
        let svc = self.clone();
        let uri_owned = uri.to_string();
        self.send(
            json!({ "cmd": "playlist", "uri": uri }),
            Some(Box::new(move |res, err| {
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::PlaylistFailed {
                        uri: uri_owned,
                        error: err,
                    });
                    return;
                }
                let name = res
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let tracks: Vec<Track> = res
                    .get("tracks")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                {
                    let mut st = svc.inner.state.lock().unwrap();
                    st.playlist_cache.insert(
                        uri_owned.clone(),
                        CachedPlaylist {
                            uri: uri_owned.clone(),
                            name: name.clone(),
                            tracks: tracks.clone(),
                        },
                    );
                }
                svc.schedule_save_lists();
                svc.emit(SpotifyEvent::PlaylistLoaded {
                    uri: uri_owned,
                    name,
                    tracks,
                });
            })),
        );
    }

    pub fn remove_playlist(&self, uri: &str) {
        let svc = self.clone();
        let uri_owned = uri.to_string();
        self.send(
            json!({ "cmd": "follow", "uri": uri, "on": false }),
            Some(Box::new(move |_, err| {
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::Error(format!(
                        "Spotify didn't remove that playlist: {err}"
                    )));
                    return;
                }
                {
                    let mut st = svc.inner.state.lock().unwrap();
                    st.playlists.retain(|p| p.uri != uri_owned);
                    st.playlist_cache.remove(&uri_owned);
                }
                svc.schedule_save_lists();
                svc.emit(SpotifyEvent::PlaylistsChanged);
            })),
        );
    }

    pub fn like(&self, track_id: &str, on: bool) {
        if !self.logged_in() {
            return;
        }
        let svc = self.clone();
        self.send(
            json!({ "cmd": "like", "uri": format!("spotify:track:{track_id}"), "on": on }),
            Some(Box::new(move |_, err| {
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::Error(format!(
                        "Spotify didn't save that like: {err}"
                    )));
                }
            })),
        );
    }

    pub fn request_lyrics(&self, track_id: &str) {
        if !self.logged_in() {
            return;
        }
        let key = format!("spotify:{track_id}");
        let svc = self.clone();
        self.send(
            json!({ "cmd": "lyrics", "track": track_id }),
            Some(Box::new(move |res, _| {
                if let Some(obj) = res.as_object()
                    && !obj.is_empty()
                {
                    let body = obj
                        .get("body")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let synced = obj.get("synced").and_then(|v| v.as_bool()).unwrap_or(false);
                    if !body.is_empty() {
                        svc.emit(SpotifyEvent::LyricsLoaded { key, body, synced });
                    }
                }
            })),
        );
    }

    pub fn search(&self, query: &str) {
        let (logged_in, search_enabled) = {
            let st = self.inner.state.lock().unwrap();
            (st.logged_in, st.search_enabled)
        };
        if !logged_in {
            self.emit(SpotifyEvent::SearchResults {
                query: query.to_string(),
                tracks: Vec::new(),
                error: "Spotify isn't logged in".to_string(),
            });
            return;
        }
        if search_enabled {
            let svc = self.clone();
            let q = query.to_string();
            self.send(
                json!({ "cmd": "search", "query": query }),
                Some(Box::new(move |res, err| {
                    let tracks: Vec<Track> = serde_json::from_value(res).unwrap_or_default();
                    svc.emit(SpotifyEvent::SearchResults {
                        query: q,
                        tracks,
                        error: err,
                    });
                })),
            );
            return;
        }

        let hits = {
            let st = self.inner.state.lock().unwrap();
            search_cached_tracks(&st.liked, &st.playlist_cache, query)
        };
        self.emit(SpotifyEvent::SearchResults {
            query: query.to_string(),
            tracks: hits,
            error: String::new(),
        });
    }

    pub fn suggest(
        &self,
        seeds: &[Track],
        exclude: &[Track],
        play_counts: &HashMap<String, i32>,
        tag: String,
    ) {
        let svc = self.clone();
        self.suggest_cb(seeds, exclude, play_counts, move |tracks| {
            svc.emit(SpotifyEvent::Suggested { tag, tracks });
        });
    }

    pub fn suggest_cb<F>(
        &self,
        seeds: &[Track],
        exclude: &[Track],
        play_counts: &HashMap<String, i32>,
        done: F,
    ) where
        F: FnOnce(Vec<Track>) + Send + 'static,
    {
        let mut picked: Vec<(f64, String)> = seeds
            .iter()
            .filter(|t| t.source == "spotify" && !t.id.is_empty())
            .map(|t| {
                let plays = *play_counts.get(&t.key()).unwrap_or(&0) as f64;
                (1.0 + plays.max(0.0).ln_1p(), t.id.clone())
            })
            .collect();
        // shuffled first so songs with equal plays differ each time
        picked.shuffle(&mut rand::rng());
        picked.sort_by(|a, b| b.0.total_cmp(&a.0));
        picked.truncate(5);

        if picked.is_empty() || !self.logged_in() {
            done(Vec::new());
            return;
        }

        struct Pool {
            skip: HashSet<String>,
            score: HashMap<String, f64>,
            tracks: HashMap<String, Track>,
            waiting: usize,
            done: Option<Box<dyn FnOnce(Vec<Track>) + Send + 'static>>,
        }

        let mut skip = HashSet::new();
        for t in seeds.iter().chain(exclude.iter()) {
            skip.insert(t.key());
        }

        let pool = Arc::new(Mutex::new(Pool {
            skip,
            score: HashMap::new(),
            tracks: HashMap::new(),
            waiting: picked.len(),
            done: Some(Box::new(done)),
        }));

        for (weight, id) in picked {
            let pool = pool.clone();
            self.send(
                json!({ "cmd": "radio", "uri": format!("spotify:track:{id}"), "count": 50 }),
                Some(Box::new(move |res, _| {
                    let list: Vec<Track> = serde_json::from_value(res).unwrap_or_default();
                    let finished = {
                        let mut p = pool.lock().unwrap();
                        for (rank, t) in list.into_iter().enumerate() {
                            let key = t.key();
                            if p.skip.contains(&key) {
                                continue;
                            }
                            *p.score.entry(key.clone()).or_insert(0.0) +=
                                weight / (1.0 + rank as f64 / 10.0);
                            p.tracks.insert(key, t);
                        }
                        p.waiting = p.waiting.saturating_sub(1);
                        if p.waiting == 0 {
                            let ranked = rank_suggestions(&p.score, &p.tracks);
                            p.done.take().map(|cb| (cb, ranked))
                        } else {
                            None
                        }
                    };
                    if let Some((cb, ranked)) = finished {
                        cb(ranked);
                    }
                })),
            );
        }
    }

    pub fn play(&self, track: &Track, start: f64, paused: bool) {
        self.send(
            json!({
                "cmd": "play",
                "uri": format!("spotify:track:{}", track.id),
                "position": start,
                "paused": paused,
            }),
            None,
        );
    }

    pub fn cache(&self, track: &Track) {
        self.send(
            json!({ "cmd": "cache", "uri": format!("spotify:track:{}", track.id) }),
            None,
        );
    }

    pub fn preload(&self, track: &Track) {
        self.send(
            json!({ "cmd": "preload", "uri": format!("spotify:track:{}", track.id) }),
            None,
        );
    }

    pub fn set_paused(&self, paused: bool) {
        self.send(json!({ "cmd": if paused { "pause" } else { "resume" } }), None);
    }

    pub fn seek(&self, seconds: f64) {
        self.send(json!({ "cmd": "seek", "position": seconds }), None);
    }

    pub fn stop(&self) {
        self.send(json!({ "cmd": "stop" }), None);
    }

    pub fn set_effects(&self, eq: &[f64], balance: f64, width: f64) {
        self.send(
            json!({ "cmd": "effects", "eq": eq, "balance": balance, "width": width }),
            None,
        );
    }

    pub fn set_volume(&self, volume: f64) {
        // same curve as in mpv, the mixer of the helper is linear
        let curved = (volume / 100.0).powi(3) * 100.0;
        self.send(json!({ "cmd": "volume", "value": curved }), None);
    }

    fn start(&self) {
        let program = {
            let st = self.inner.state.lock().unwrap();
            if st.shutting_down {
                return;
            }
            st.program.clone()
        };
        let Some(program) = program else {
            return;
        };

        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let started = Instant::now();
            let data_dir = paths::data_dir();
            let mut command = crate::proc::command(&program);
            #[cfg(windows)]
            command.creation_flags(crate::win::NO_WINDOW | crate::win::BREAKAWAY);
            let child = command
                .arg(&data_dir)
                .env("PULSE_PROP_application.name", "orangplayer")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn();

            let mut child = match child {
                Ok(c) => c,
                Err(_) => {
                    svc.on_exit(started);
                    return;
                }
            };

            #[cfg(windows)]
            crate::win::own_helper(child.raw_handle());
            let mut stdin = child.stdin.take().unwrap();
            let stdout = child.stdout.take().unwrap();
            let (tx, mut rx) = mpsc::unbounded_channel::<String>();
            {
                let mut st = svc.inner.state.lock().unwrap();
                st.stdin_tx = Some(tx);
            }

            let writer = tokio::spawn(async move {
                while let Some(line) = rx.recv().await {
                    if stdin.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = stdin.flush().await;
                }
                let _ = stdin.shutdown().await;
            });

            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&line)
                    && !obj.is_empty()
                {
                    svc.handle_message(obj);
                }
            }

            let _ = child.wait().await;
            writer.abort();
            svc.on_exit(started);
        });
    }

    fn on_exit(&self, started: Instant) {
        let (pending, restart, gave_up) = {
            let mut st = self.inner.state.lock().unwrap();
            st.stdin_tx = None;
            let pending: Vec<ReplyCb> = st.replies.drain().map(|(_, cb)| cb).collect();
            st.logged_in = false;
            // a login alone proves nothing, it may crash right after each one
            if started.elapsed() >= SECOND * 300 {
                st.restarts = 0;
            }
            let restart = (!st.shutting_down && st.restarts < 3).then(|| SECOND * 2 * 4u32.pow(st.restarts));
            st.restarts += 1;
            (pending, restart, !st.shutting_down && restart.is_none())
        };
        for cb in pending {
            cb(Value::Null, "Spotify stopped".to_string());
        }
        self.emit(SpotifyEvent::StatusChanged);
        self.set_busy(false);

        if gave_up {
            self.emit(SpotifyEvent::Error("Spotify keeps stopping. Restart OrangPlayer to try again".to_string()));
        }
        if let Some(wait) = restart {
            let svc = self.clone();
            let handle = self.inner.rt.spawn(async move {
                tokio::time::sleep(wait).await;
                svc.start();
            });
            self.inner.state.lock().unwrap().restart_task = Some(handle);
        }
    }

    fn send(&self, mut msg: Value, reply: Option<ReplyCb>) {
        let (tx, line) = {
            let mut st = self.inner.state.lock().unwrap();
            let Some(tx) = st.stdin_tx.clone() else {
                drop(st);
                if let Some(cb) = reply {
                    cb(Value::Null, "Spotify isn't running".to_string());
                }
                return;
            };
            let id = st.next_id;
            st.next_id += 1;
            if let Some(obj) = msg.as_object_mut() {
                obj.insert("id".to_string(), json!(id));
            }
            if let Some(cb) = reply {
                st.replies.insert(id, cb);
            }
            let mut s = serde_json::to_string(&msg).unwrap_or_default();
            s.push('\n');
            (tx, s)
        };
        let _ = tx.send(line);
    }

    fn handle_message(&self, o: Map<String, Value>) {
        if let Some(id) = o.get("id").and_then(|v| v.as_i64()) {
            let cb = self.inner.state.lock().unwrap().replies.remove(&id);
            if let Some(cb) = cb {
                let result = o.get("result").cloned().unwrap_or(Value::Null);
                let error = o
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                cb(result, error);
            }
            return;
        }

        let ev = o
            .get("event")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if ev == "status" {
            let newly_logged_in = {
                let mut st = self.inner.state.lock().unwrap();
                let was = st.logged_in;
                st.logged_in = o.get("loggedIn").and_then(|v| v.as_bool()).unwrap_or(false);
                st.premium = o.get("premium").and_then(|v| v.as_bool()).unwrap_or(false);
                st.search_enabled = o.get("search").and_then(|v| v.as_bool()).unwrap_or(false);
                st.name = o
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                st.user = o
                    .get("user")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                st.image = o
                    .get("image")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if st.logged_in && !was {
                    true
                } else {
                    false
                }
            };
            self.emit(SpotifyEvent::StatusChanged);
            if newly_logged_in {
                self.sync_library();
            }
        } else if ev == "error" {
            let msg = o
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            self.emit(SpotifyEvent::Error(msg));
        } else if !ev.is_empty() {
            let uri = o
                .get("uri")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let position = o.get("position").and_then(|v| v.as_f64()).unwrap_or(0.0);
            self.emit(SpotifyEvent::RemoteEvent {
                event: ev,
                uri,
                position,
            });
        }
    }

    fn set_busy(&self, b: bool) {
        let changed = {
            let mut st = self.inner.state.lock().unwrap();
            if st.busy == b {
                false
            } else {
                st.busy = b;
                true
            }
        };
        if changed {
            self.emit(SpotifyEvent::BusyChanged);
        }
    }

    fn sync_library(&self) {
        let svc = self.clone();
        self.send(
            json!({ "cmd": "playlists" }),
            Some(Box::new(move |res, err| {
                if !err.is_empty() {
                    return;
                }
                let Ok(playlists) = serde_json::from_value::<Vec<SpotifyPlaylist>>(res) else {
                    return;
                };
                let preload_uris: Vec<String> = playlists
                    .iter()
                    .take(50)
                    .map(|p| p.uri.clone())
                    .collect();
                {
                    let mut st = svc.inner.state.lock().unwrap();
                    st.playlists = playlists;
                }
                svc.emit(SpotifyEvent::PlaylistsChanged);
                svc.schedule_save_lists();
                for uri in preload_uris {
                    svc.load_playlist(&uri, true);
                }
            })),
        );

        let svc = self.clone();
        self.send(
            json!({ "cmd": "liked" }),
            Some(Box::new(move |res, err| {
                if !err.is_empty() {
                    svc.emit(SpotifyEvent::Error(format!(
                        "Couldn't read your Spotify likes: {err}"
                    )));
                    return;
                }
                // an unreadable answer is not "no likes", that would unlike everything
                let tracks = serde_json::from_value::<Vec<Track>>(res).ok();
                let Some(tracks) = tracks.filter(|l| l.iter().all(|t| t.source == "spotify" && !t.id.is_empty())) else {
                    svc.emit(SpotifyEvent::Error(
                        "Couldn't read your Spotify likes".to_string(),
                    ));
                    return;
                };
                {
                    let mut st = svc.inner.state.lock().unwrap();
                    st.liked = tracks.iter().filter(|t| !t.title.is_empty()).cloned().collect();
                }
                svc.emit(SpotifyEvent::LikedLoaded(tracks));
            })),
        );
    }

    fn schedule_save_lists(&self) {
        let svc = self.clone();
        let handle = self.inner.rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let payload = {
                let st = svc.inner.state.lock().unwrap();
                SavedLists {
                    playlists: st.playlists.clone(),
                    lists: st.playlist_cache.clone(),
                }
            };
            let _ = tokio::task::spawn_blocking(move || save_lists_to_disk(&payload)).await;
        });
        let mut st = self.inner.state.lock().unwrap();
        if let Some(prev) = st.save_task.replace(handle) {
            prev.abort();
        }
    }

    fn emit(&self, ev: SpotifyEvent) {
        let _ = self.inner.events.send(ev);
    }
}

fn load_saved_lists() -> SavedLists {
    let path = paths::spotify_lists_file();
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_lists_to_disk(saved: &SavedLists) {
    let path = paths::spotify_lists_file();
    if let Some(parent) = path.parent() {
        paths::ensure_dir(parent);
    }
    if let Ok(json) = serde_json::to_vec(saved) {
        let _ = std::fs::write(&path, json);
    }
}

fn search_cached_tracks(
    liked: &[Track],
    playlist_cache: &HashMap<String, CachedPlaylist>,
    query: &str,
) -> Vec<Track> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut hits = Vec::new();
    let mut seen = HashSet::new();

    let mut scan = |list: &[Track]| {
        for t in list {
            let hay = format!("{} {} {}", t.title, t.artist, t.album).to_lowercase();
            if words.iter().all(|w| hay.contains(w)) && seen.insert(t.id.clone()) {
                hits.push(t.clone());
            }
        }
    };

    scan(liked);
    for p in playlist_cache.values() {
        scan(&p.tracks);
    }
    hits.truncate(50);
    hits
}

fn rank_suggestions(score: &HashMap<String, f64>, tracks: &HashMap<String, Track>) -> Vec<Track> {
    let mut keys: Vec<&String> = score.keys().collect();
    keys.sort_by(|a, b| score[*b].total_cmp(&score[*a]));
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for k in keys {
        let Some(t) = tracks.get(k) else {
            continue;
        };
        let primary_artist = t.artist.split(',').next().unwrap_or("").to_string();
        let count = per_artist.entry(primary_artist).or_insert(0);
        if *count < 2 {
            *count += 1;
            out.push(t.clone());
        }
        if out.len() == 20 {
            break;
        }
    }
    out
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(std::fs::canonicalize(&candidate).unwrap_or(candidate));
        }
    }
    None
}

pub fn find_sidecar() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("ORANG_SPOTIFY")
        && !env.is_empty()
    {
        return Some(PathBuf::from(env));
    }

    #[cfg(windows)]
    const BIN: &str = "orang-spotify.exe";
    #[cfg(not(windows))]
    const BIN: &str = "orang-spotify";

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    if let Some(ref dir) = exe_dir {
        for p in [
            dir.join(BIN),
            dir.join("..").join("lib").join("orangplayer").join(BIN),
        ] {
            if is_executable(&p) {
                return Some(std::fs::canonicalize(&p).unwrap_or(p));
            }
        }
    }

    let mut dev_candidates = Vec::new();
    if let Some(ref dir) = exe_dir {
        dev_candidates.extend([
            dir.join("../spotify/target/release").join(BIN),
            dir.join("../spotify/target/debug").join(BIN),
            dir.join("../../target/release").join(BIN),
            dir.join("../../target/debug").join(BIN),
        ]);
    }
    if let Ok(cwd) = std::env::current_dir() {
        dev_candidates.extend([
            cwd.join("target/release").join(BIN),
            cwd.join("target/debug").join(BIN),
            cwd.join("spotify/target/release").join(BIN),
            cwd.join("spotify/target/debug").join(BIN),
        ]);
    }

    let mut best: Option<(PathBuf, SystemTime)> = None;
    for p in dev_candidates {
        if is_executable(&p)
            && let Ok(meta) = std::fs::metadata(&p)
        {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(_, bm)| mtime > *bm) {
                best = Some((std::fs::canonicalize(&p).unwrap_or(p), mtime));
            }
        }
    }
    if let Some((path, _)) = best {
        return Some(path);
    }

    find_in_path(BIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, title: &str, artist: &str, album: &str) -> Track {
        Track {
            source: "spotify".into(),
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            ..Default::default()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_crashing_helper_is_not_restarted_forever() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("orang_sp_{}", uuid::Uuid::new_v4()));
        let _guard = paths::lock_test_root(root.clone());
        std::fs::create_dir_all(&root).unwrap();
        let bin = root.join("helper");
        let script = format!("#!/bin/sh\necho x >> '{}'\necho '{{\"event\":\"status\",\"loggedIn\":true}}'\n", root.join("starts").display());
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let svc = SpotifyService::with_program(rt.handle().clone(), tx, Some(bin));
        let said = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), async {
                while let Some(ev) = rx.recv().await {
                    if let SpotifyEvent::Error(e) = ev && e.contains("keeps stopping") {
                        return true;
                    }
                }
                false
            })
            .await
        });
        assert_eq!(said, Ok(true));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(std::fs::read_to_string(root.join("starts")).unwrap().lines().count(), 4);
        svc.shutdown();
        drop(rt);
        drop(_guard);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_local_search_and_ranking() {
        let liked = vec![
            mk_track("1", "One More Time", "Daft Punk", "Discovery"),
            mk_track("2", "Harder Better Faster", "Daft Punk", "Discovery"),
        ];
        let mut cache = HashMap::new();
        cache.insert(
            "spotify:playlist:abc".into(),
            CachedPlaylist {
                uri: "spotify:playlist:abc".into(),
                name: "Mix".into(),
                tracks: vec![
                    mk_track("1", "One More Time", "Daft Punk", "Discovery"),
                    mk_track("3", "Instant Crush", "Daft Punk, Julian Casablancas", "RAM"),
                ],
            },
        );
        let hits = search_cached_tracks(&liked, &cache, "daft discovery");
        assert_eq!(hits.len(), 2);

        let mut score = HashMap::new();
        let mut tracks = HashMap::new();
        for i in 0..5 {
            let t = mk_track(&format!("a{i}"), &format!("Song {i}"), "Same Artist, Guest", "");
            let k = t.key();
            score.insert(k.clone(), 10.0 - i as f64);
            tracks.insert(k, t);
        }
        let other = mk_track("b0", "Other", "Other Artist", "");
        score.insert(other.key(), 1.0);
        tracks.insert(other.key(), other);

        let ranked = rank_suggestions(&score, &tracks);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].id, "a0");
        assert_eq!(ranked[1].id, "a1");
        assert_eq!(ranked[2].id, "b0");
    }
}
