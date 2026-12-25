use crate::tracks::{self, Track};
use futures_util::{SinkExt, StreamExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

const MAX_FILE: u64 = 64 * 1024 * 1024;
const ALLOWED_FORMATS: &[&str] = &["ogg", "matroska", "mp4", "flac", "wav", "mp3", "aac"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TogetherSnapshot {
    pub active: bool,
    pub connecting: bool,
    pub room: String,
    pub members: i32,
    pub link: String,
}

#[derive(Debug, Clone, Default)]
pub struct TogetherPlayerState {
    pub queue: Arc<Vec<Track>>,
    pub index: i32,
    pub track: Option<Track>,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub idle: bool,
    pub buffering: bool,
    pub speed: f64,
}

#[derive(Debug, Clone)]
pub enum TogetherCommand {
    SetShared(bool),
    AdoptQueue(Vec<Track>),
    SetSpeed(f64),
    SetPaused(bool),
    Seek(f64),
    SetRate(f64),
    PlayAtCurrent,
    PlayFromRelay { url: String, format: String },
    RequestOfferFile { name: String },
    Error(String),
    Changed,
}

/// trusts the sample with the shortest round trip, like NTP
#[derive(Debug, Clone, Default)]
pub struct ClockSync {
    samples: VecDeque<(f64, f64)>,
    offset: f64,
}

impl ClockSync {
    pub fn clear(&mut self) {
        self.samples.clear();
        self.offset = 0.0;
    }

    pub fn offset(&self) -> f64 {
        self.offset
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn seed_from_hello(&mut self, server_ms: f64, now_ms: f64) {
        if self.samples.is_empty() {
            self.offset = server_ms - now_ms;
        }
    }

    pub fn record_pong(&mut self, sent_client_ms: f64, server_ms: f64, now_ms: f64) -> bool {
        let rtt = now_ms - sent_client_ms;
        if !(0.0..=10000.0).contains(&rtt) {
            return false;
        }
        self.samples
            .push_back((rtt, server_ms + rtt / 2.0 - now_ms));
        if self.samples.len() > 10 {
            self.samples.pop_front();
        }
        if let Some((_, best_offset)) = self
            .samples
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            self.offset = *best_offset;
        }
        true
    }
}

struct State {
    room: String,
    joining: String,
    members: i32,
    retries: u32,
    connecting: bool,
    applying: bool,
    force: bool,
    resend_when_playing: bool,
    conn_gen: u64,
    clock: ClockSync,
    has_state: bool,
    paused: bool,
    ready: bool,
    queue: Vec<Track>,
    speed: f64,
    pos: f64,
    at: f64,
    rate: f64,
    last_emitted_rate: f64,
    asked: HashSet<String>,
    offered: HashSet<String>,
    tried: Option<Instant>,
    player: TogetherPlayerState,
    ws_tx: Option<mpsc::UnboundedSender<String>>,
    ws_task: Option<JoinHandle<()>>,
    ping_task: Option<JoinHandle<()>>,
    tick_task: Option<JoinHandle<()>>,
    publish_task: Option<JoinHandle<()>>,
    reconnect_task: Option<JoinHandle<()>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            room: String::new(),
            joining: String::new(),
            members: 0,
            retries: 0,
            connecting: false,
            applying: false,
            force: false,
            resend_when_playing: false,
            conn_gen: 0,
            clock: ClockSync::default(),
            has_state: false,
            paused: true,
            ready: false,
            queue: Vec::new(),
            speed: 1.0,
            pos: 0.0,
            at: 0.0,
            rate: 1.0,
            last_emitted_rate: 1.0,
            asked: HashSet::new(),
            offered: HashSet::new(),
            tried: None,
            player: TogetherPlayerState {
                speed: 1.0,
                paused: true,
                idle: true,
                index: -1,
                ..Default::default()
            },
            ws_tx: None,
            ws_task: None,
            ping_task: None,
            tick_task: None,
            publish_task: None,
            reconnect_task: None,
        }
    }
}

struct Inner {
    rt: Handle,
    http: reqwest::Client,
    commands: mpsc::UnboundedSender<TogetherCommand>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct TogetherService {
    inner: Arc<Inner>,
}

impl TogetherService {
    pub fn new(rt: Handle, commands: mpsc::UnboundedSender<TogetherCommand>) -> Self {
        Self {
            inner: Arc::new(Inner {
                rt,
                http: reqwest::Client::new(),
                commands,
                state: Mutex::new(State::default()),
            }),
        }
    }

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<TogetherCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx), rx)
    }

    pub fn snapshot(&self) -> TogetherSnapshot {
        let st = self.inner.state.lock().unwrap();
        let link = if st.room.is_empty() {
            String::new()
        } else {
            format!("https://player.oranges.lt/join/{}", st.room)
        };
        TogetherSnapshot {
            active: !st.room.is_empty() || st.connecting,
            connecting: st.connecting,
            room: st.room.clone(),
            members: st.members,
            link,
        }
    }

    pub fn start(&self) {
        self.leave();
        self.open(String::new());
    }

    pub fn join(&self, code_or_link: &str) -> bool {
        let Some(code) = extract_room_code(code_or_link) else {
            return false;
        };
        self.leave();
        self.open(code);
        true
    }

    pub fn leave(&self) {
        {
            let mut st = self.inner.state.lock().unwrap();
            st.conn_gen += 1;
            st.room.clear();
            st.joining.clear();
            st.connecting = false;
            st.members = 0;
            st.retries = 0;
            st.has_state = false;
            st.queue.clear();
            st.asked.clear();
            st.offered.clear();
            st.tried = None;
            st.resend_when_playing = false;
            st.force = false;
            st.rate = 1.0;
            st.last_emitted_rate = 1.0;
            st.ws_tx = None;
            if let Some(h) = st.ws_task.take() {
                h.abort();
            }
            if let Some(h) = st.ping_task.take() {
                h.abort();
            }
            if let Some(h) = st.tick_task.take() {
                h.abort();
            }
            if let Some(h) = st.publish_task.take() {
                h.abort();
            }
            if let Some(h) = st.reconnect_task.take() {
                h.abort();
            }
        }
        self.emit(TogetherCommand::SetShared(false));
        self.emit(TogetherCommand::Changed);
    }

    /// doesnt send anything to the room
    pub fn update_player_state(&self, player: TogetherPlayerState) {
        let mut st = self.inner.state.lock().unwrap();
        st.player = player;
    }

    pub fn on_local_change(&self, player: TogetherPlayerState, force: bool) {
        {
            let mut st = self.inner.state.lock().unwrap();
            st.player = player;
            if st.applying || st.room.is_empty() {
                return;
            }
            st.force |= force;
        }
        self.schedule_publish();
    }

    pub fn on_buffering_changed(&self, player: TogetherPlayerState) {
        let trigger = {
            let mut st = self.inner.state.lock().unwrap();
            let not_buffering = !player.buffering;
            st.player = player;
            if not_buffering && st.resend_when_playing {
                st.resend_when_playing = false;
                if !st.applying && !st.room.is_empty() {
                    st.force = true;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if trigger {
            self.schedule_publish();
        }
    }

    pub fn offer_file(&self, name: &str, path: &Path) {
        let (room, already_offered) = {
            let st = self.inner.state.lock().unwrap();
            (st.room.clone(), st.offered.contains(name))
        };
        if room.is_empty() || already_offered || path.as_os_str().is_empty() {
            return;
        }

        let svc = self.clone();
        let name_owned = name.to_string();
        let path_owned = path.to_path_buf();

        self.inner.rt.spawn(async move {
            let Ok(meta) = tokio::fs::metadata(&path_owned).await else {
                return;
            };
            let size = meta.len();
            if size == 0 || size > MAX_FILE {
                return;
            }

            let Ok(mut probe_file) = tokio::fs::File::open(&path_owned).await else {
                return;
            };
            let mut header = [0u8; 16];
            let Ok(n) = probe_file.read(&mut header).await else {
                return;
            };
            drop(probe_file);
            let format = tracks::container_format(&header[..n]);
            if format.is_empty() {
                return;
            }

            {
                let mut st = svc.inner.state.lock().unwrap();
                if st.room != room || !st.offered.insert(name_owned.clone()) {
                    return;
                }
            }

            let Ok(stream_file) = tokio::fs::File::open(&path_owned).await else {
                return;
            };
            let url = format!("{}?format={format}", file_url(&room, &name_owned));
            let _ = svc
                .inner
                .http
                .put(&url)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .header(reqwest::header::CONTENT_LENGTH, size)
                .timeout(Duration::from_secs(120))
                .body(reqwest::Body::from(stream_file))
                .send()
                .await;
        });
    }

    fn open(&self, room: String) {
        let mut url = format!("{}/ws", relay_url());
        if !room.is_empty() {
            url.push_str("?room=");
            url.push_str(&room);
        }

        let conn_gen = {
            let mut st = self.inner.state.lock().unwrap();
            st.conn_gen += 1;
            st.ws_tx = None;
            if let Some(h) = st.ws_task.take() {
                h.abort();
            }
            if let Some(h) = st.ping_task.take() {
                h.abort();
            }
            if let Some(h) = st.reconnect_task.take() {
                h.abort();
            }
            st.joining = room;
            st.connecting = true;
            st.conn_gen
        };
        self.emit(TogetherCommand::Changed);

        let svc = self.clone();
        let handle = self.inner.rt.spawn(async move {
            let config = WebSocketConfig::default()
                .max_message_size(Some(256 * 1024))
                .max_frame_size(Some(256 * 1024));

            let connected =
                tokio_tungstenite::connect_async_with_config(&url, Some(config), false).await;
            let (ws_stream, _) = match connected {
                Ok(pair) => pair,
                Err(_) => {
                    svc.on_disconnected(conn_gen, None);
                    return;
                }
            };

            let (mut ws_sink, mut ws_read) = ws_stream.split();
            let (tx, mut rx) = mpsc::unbounded_channel::<String>();

            {
                let mut st = svc.inner.state.lock().unwrap();
                if st.conn_gen != conn_gen {
                    return;
                }
                st.retries = 0;
                st.clock.clear();
                st.ws_tx = Some(tx);
            }

            // a few quick ones first to get the clock right
            let ping_svc = svc.clone();
            let ping_handle = svc.inner.rt.spawn(async move {
                for i in 0..6 {
                    ping_svc.send_ping(conn_gen);
                    if i < 5 {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
                let mut interval = tokio::time::interval(Duration::from_secs(15));
                interval.tick().await;
                loop {
                    interval.tick().await;
                    ping_svc.send_ping(conn_gen);
                }
            });
            {
                let mut st = svc.inner.state.lock().unwrap();
                if st.conn_gen == conn_gen {
                    st.ping_task = Some(ping_handle);
                } else {
                    ping_handle.abort();
                    return;
                }
            }

            let mut close_code: Option<u16> = None;
            loop {
                tokio::select! {
                    out = rx.recv() => {
                        match out {
                            Some(text) => {
                                if ws_sink.send(Message::text(text)).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                    incoming = ws_read.next() => {
                        match incoming {
                            Some(Ok(Message::Text(txt))) => {
                                svc.received(conn_gen, txt.as_str());
                            }
                            Some(Ok(Message::Close(frame))) => {
                                close_code = frame.map(|f| u16::from(f.code));
                                break;
                            }
                            Some(Ok(Message::Ping(data))) => {
                                let _ = ws_sink.send(Message::Pong(data)).await;
                            }
                            Some(Ok(_)) => {}
                            Some(Err(_)) | None => break,
                        }
                    }
                }
            }

            svc.on_disconnected(conn_gen, close_code);
        });

        let mut st = self.inner.state.lock().unwrap();
        if st.conn_gen == conn_gen {
            st.ws_task = Some(handle);
        } else {
            handle.abort();
        }
    }

    fn send_ping(&self, conn_gen: u64) {
        let tx = {
            let st = self.inner.state.lock().unwrap();
            if st.conn_gen != conn_gen {
                return;
            }
            st.ws_tx.clone()
        };
        if let Some(tx) = tx {
            let msg = json!({ "t": "ping", "c": local_now_ms() }).to_string();
            let _ = tx.send(msg);
        }
    }

    fn on_disconnected(&self, conn_gen: u64, close_code: Option<u16>) {
        enum Action {
            Ignore,
            Reconnect { room: String, delay_secs: u64 },
            GiveUp { gone: bool, reached: bool },
        }

        let action = {
            let mut st = self.inner.state.lock().unwrap();
            if st.conn_gen != conn_gen {
                Action::Ignore
            } else {
                st.ws_tx = None;
                if let Some(h) = st.ping_task.take() {
                    h.abort();
                }
                let gone = close_code == Some(4004);
                let room = if st.room.is_empty() {
                    st.joining.clone()
                } else {
                    st.room.clone()
                };
                if room.is_empty() && !st.connecting {
                    Action::Ignore
                } else if !gone && !room.is_empty() && st.retries < 5 {
                    st.retries += 1;
                    Action::Reconnect {
                        room,
                        delay_secs: st.retries as u64,
                    }
                } else {
                    Action::GiveUp { gone, reached: !st.room.is_empty() }
                }
            }
        };

        match action {
            Action::Ignore => {}
            Action::Reconnect { room, delay_secs } => {
                let svc = self.clone();
                let target = room.clone();
                let handle = self.inner.rt.spawn(async move {
                    tokio::time::sleep(Duration::from_secs(delay_secs)).await;
                    let should_reopen = {
                        let st = svc.inner.state.lock().unwrap();
                        st.room == target || st.joining == target
                    };
                    if should_reopen {
                        svc.open(target);
                    }
                });
                self.inner.state.lock().unwrap().reconnect_task = Some(handle);
            }
            Action::GiveUp { gone, reached } => {
                self.emit(TogetherCommand::Error(
                    if gone {
                        "That listening room doesn't exist anymore"
                    } else if !reached {
                        "Couldn't reach the listening room, check your connection"
                    } else {
                        "Lost the connection to the listening room"
                    }
                    .to_string(),
                ));
                self.leave();
            }
        }
    }

    fn received(&self, conn_gen: u64, text: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let msg_type = msg.get("t").and_then(|v| v.as_str()).unwrap_or("");
        match msg_type {
            "pong" => {
                let mut st = self.inner.state.lock().unwrap();
                if st.conn_gen != conn_gen {
                    return;
                }
                let c = msg.get("c").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let s = msg.get("s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                st.clock.record_pong(c, s, local_now_ms());
            }
            "hello" => {
                let has_state = {
                    let mut st = self.inner.state.lock().unwrap();
                    if st.conn_gen != conn_gen {
                        return;
                    }
                    let s = msg.get("s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    st.clock.seed_from_hello(s, local_now_ms());
                    st.room = msg
                        .get("room")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    st.joining.clear();
                    st.connecting = false;
                    let took = msg
                        .get("state")
                        .and_then(|v| v.as_object())
                        .is_some_and(|obj| take_state(&mut st, obj));
                    took
                };

                self.emit(TogetherCommand::SetShared(true));
                self.ensure_tick_loop();
                self.emit(TogetherCommand::Changed);

                if has_state {
                    self.apply();
                } else {
                    {
                        let mut st = self.inner.state.lock().unwrap();
                        if !st.applying && !st.room.is_empty() {
                            st.force = true;
                        }
                    }
                    self.schedule_publish();
                }
            }
            "state" => {
                let took = {
                    let mut st = self.inner.state.lock().unwrap();
                    if st.conn_gen != conn_gen {
                        return;
                    }
                    msg.get("state")
                        .and_then(|v| v.as_object())
                        .is_some_and(|obj| take_state(&mut st, obj))
                };
                if took {
                    self.apply();
                }
            }
            "need" => {
                let name = msg
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let should_request = {
                    let st = self.inner.state.lock().unwrap();
                    if st.conn_gen != conn_gen || st.room.is_empty() || st.offered.contains(&name) {
                        false
                    } else {
                        let start = st.player.index.max(0) as usize;
                        st.player
                            .queue
                            .iter()
                            .skip(start)
                            .any(|t| file_name(t) == name && tracks::shared(t).is_some())
                    }
                };
                if should_request {
                    self.emit(TogetherCommand::RequestOfferFile { name });
                }
            }
            "file" => {
                let name = msg.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let format = msg.get("format").and_then(|v| v.as_str()).unwrap_or("");
                let relay_play = {
                    let mut st = self.inner.state.lock().unwrap();
                    if st.conn_gen != conn_gen
                        || st.room.is_empty()
                        || st.queue.is_empty()
                        || !st.asked.contains(name)
                        || !ALLOWED_FORMATS.contains(&format)
                        || file_name(&st.queue[0]) != name
                        || st.player.track.as_ref().map(|t| t.key()).unwrap_or_default()
                            != st.queue[0].key()
                        || !st.player.idle
                    {
                        None
                    } else {
                        st.tried = Some(Instant::now());
                        Some((file_url(&st.room, name), format.to_string()))
                    }
                };
                if let Some((url, format)) = relay_play {
                    self.emit(TogetherCommand::PlayFromRelay { url, format });
                }
            }
            "members" => {
                let changed = {
                    let mut st = self.inner.state.lock().unwrap();
                    if st.conn_gen != conn_gen {
                        false
                    } else {
                        let n = msg
                            .get("n")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0)
                            .clamp(0, 100) as i32;
                        st.members = n;
                        true
                    }
                };
                if changed {
                    self.emit(TogetherCommand::Changed);
                }
            }
            _ => {}
        }
    }

    fn apply(&self) {
        let cmds = {
            let mut st = self.inner.state.lock().unwrap();
            if st.queue.is_empty() {
                return;
            }
            let mut out = Vec::new();
            let cur_key = st
                .player
                .track
                .as_ref()
                .map(|t| t.key())
                .unwrap_or_default();
            if st.tried.is_none() || cur_key != st.queue[0].key() {
                st.tried = Some(Instant::now());
            }
            let up = upcoming_from(&st.player);
            if track_keys(&up) != track_keys(&st.queue) {
                out.push(TogetherCommand::AdoptQueue(st.queue.clone()));
                // the player is slower than the ticks, dont send this twice
                st.player.queue = Arc::new(st.queue.clone());
                st.player.index = 0;
                st.player.track = st.queue.first().cloned();
            }
            if (st.player.speed - st.speed).abs() > 1e-9 {
                out.push(TogetherCommand::SetSpeed(st.speed));
                st.player.speed = st.speed;
            }
            if st.player.paused != st.paused {
                out.push(TogetherCommand::SetPaused(st.paused));
                st.player.paused = st.paused;
            }
            out
        };
        for c in cmds {
            self.emit(c);
        }
        self.tick();
    }

    fn schedule_publish(&self) {
        let svc = self.clone();
        let handle = self.inner.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            svc.publish();
        });
        let mut st = self.inner.state.lock().unwrap();
        if let Some(prev) = st.publish_task.replace(handle) {
            prev.abort();
        }
    }

    fn publish(&self) {
        let (cmds, ws_payload) = {
            let mut st = self.inner.state.lock().unwrap();
            if st.room.is_empty() {
                return;
            }
            let queue = upcoming_from(&st.player);
            let moved = st.force
                || st.player.paused != st.paused
                || (st.player.speed - st.speed).abs() > 1e-9;
            if !moved && track_keys(&queue) == track_keys(&st.queue) {
                return;
            }
            st.force = false;
            if queue.is_empty() {
                let mut cmds = Vec::new();
                if st.player.index >= 0 {
                    cmds.push(TogetherCommand::Error(
                        "Your own files can't be played together, only songs from Spotify, YouTube and SoundCloud".to_string(),
                    ));
                }
                return drop_and_emit(&self.inner.commands, cmds);
            }

            let mut cmds = Vec::new();
            let new_song =
                st.queue.is_empty() || queue[0].key() != st.queue[0].key();
            if new_song || moved {
                st.pos = if new_song { 0.0 } else { st.player.position };
                st.ready = !st.player.buffering && !st.player.idle;
                st.resend_when_playing = !st.ready;
                st.rate = 1.0;
                st.last_emitted_rate = 1.0;
                cmds.push(TogetherCommand::SetRate(1.0));
            } else {
                st.pos = expected_pos(&st);
            }
            st.queue = queue.clone();
            st.paused = st.player.paused;
            st.speed = st.player.speed.clamp(0.25, 4.0);
            st.at = server_now_ms(&st.clock);
            st.has_state = true;

            let msg = json!({
                "t": "state",
                "state": {
                    "queue": queue,
                    "paused": st.paused,
                    "speed": st.speed,
                    "position": st.pos,
                    "at": st.at,
                    "ready": st.ready,
                }
            })
            .to_string();
            (cmds, st.ws_tx.clone().map(|tx| (tx, msg)))
        };

        for c in cmds {
            self.emit(c);
        }
        if let Some((tx, msg)) = ws_payload {
            let _ = tx.send(msg);
        }
    }

    fn ensure_tick_loop(&self) {
        let mut st = self.inner.state.lock().unwrap();
        if st.tick_task.is_some() {
            return;
        }
        let svc = self.clone();
        st.tick_task = Some(self.inner.rt.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(250));
            interval.tick().await;
            loop {
                interval.tick().await;
                svc.tick();
            }
        }));
    }

    fn tick(&self) {
        let (cmds, ws_msg) = {
            let mut st = self.inner.state.lock().unwrap();
            if st.room.is_empty() {
                return;
            }
            let mut cmds = Vec::new();
            let mut ws_msg: Option<(mpsc::UnboundedSender<String>, String)> = None;

            let settle = |st: &mut State, cmds: &mut Vec<TogetherCommand>, target: f64| {
                st.rate += (target - st.rate).clamp(-0.01, 0.01);
                if (st.rate - target).abs() < 0.001 {
                    st.rate = target;
                }
                if (st.rate - st.last_emitted_rate).abs() > 1e-6 {
                    st.last_emitted_rate = st.rate;
                    cmds.push(TogetherCommand::SetRate(st.rate));
                }
            };

            let player_key = st
                .player
                .track
                .as_ref()
                .map(|t| t.key())
                .unwrap_or_default();
            let room_song = st.has_state
                && !st.queue.is_empty()
                && player_key == st.queue[0].key();

            if room_song
                && st.player.idle
                && !st.player.buffering
                && st.tried.is_some_and(|t| t.elapsed() > Duration::from_secs(4))
            {
                let name = file_name(&st.queue[0]);
                if st.asked.insert(name.clone())
                    && let Some(ref tx) = st.ws_tx
                {
                    ws_msg = Some((tx.clone(), json!({ "t": "need", "name": name }).to_string()));
                }
            }

            if room_song
                && st.player.idle
                && !st.player.buffering
                && !st.paused
                && st.tried.is_some_and(|t| t.elapsed() > Duration::from_secs(30))
            {
                st.tried = Some(Instant::now());
                cmds.push(TogetherCommand::PlayAtCurrent);
                settle(&mut st, &mut cmds, 1.0);
                return finish_tick(&self.inner.commands, cmds, ws_msg);
            }

            if !room_song || !st.ready || st.player.idle || st.player.buffering {
                settle(&mut st, &mut cmds, 1.0);
                return finish_tick(&self.inner.commands, cmds, ws_msg);
            }

            let want = expected_pos(&st);
            let drift = want - st.player.position;
            if st.player.duration > 0.0 && want >= st.player.duration - 1.0 {
                settle(&mut st, &mut cmds, 1.0);
                return finish_tick(&self.inner.commands, cmds, ws_msg);
            }

            // a seek is silent while paused, so line up exactly
            let seek_threshold = if st.paused { 0.05 } else { 3.0 };
            if drift.abs() > seek_threshold {
                cmds.push(TogetherCommand::Seek(want));
                st.player.position = want;
                st.rate = 1.0;
                st.last_emitted_rate = 1.0;
                cmds.push(TogetherCommand::SetRate(1.0));
                return finish_tick(&self.inner.commands, cmds, ws_msg);
            }

            let target = if st.paused || drift.abs() < 0.04 {
                1.0
            } else {
                1.0 + (drift * 0.25).clamp(-0.08, 0.08)
            };
            settle(&mut st, &mut cmds, target);
            (cmds, ws_msg)
        };

        finish_tick(&self.inner.commands, cmds, ws_msg);
    }

    fn emit(&self, cmd: TogetherCommand) {
        let _ = self.inner.commands.send(cmd);
    }
}

fn drop_and_emit(tx: &mpsc::UnboundedSender<TogetherCommand>, cmds: Vec<TogetherCommand>) {
    for c in cmds {
        let _ = tx.send(c);
    }
}

fn finish_tick(
    tx: &mpsc::UnboundedSender<TogetherCommand>,
    cmds: Vec<TogetherCommand>,
    ws_msg: Option<(mpsc::UnboundedSender<String>, String)>,
) {
    if let Some((wtx, msg)) = ws_msg {
        let _ = wtx.send(msg);
    }
    for c in cmds {
        let _ = tx.send(c);
    }
}

pub fn relay_url() -> String {
    if let Ok(env) = std::env::var("ORANG_RELAY")
        && (env.starts_with("ws://") || env.starts_with("wss://"))
    {
        return env;
    }
    "wss://player.oranges.lt".to_string()
}

pub fn extract_room_code(code_or_link: &str) -> Option<String> {
    static CODE_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9_-])([A-Za-z0-9_-]{22})(?:$|[^A-Za-z0-9_-])").unwrap()
    });
    CODE_RE
        .captures(code_or_link.trim())
        .map(|cap| cap[1].to_string())
}

pub fn file_name(track: &Track) -> String {
    let digest = Sha1::digest(track.key().as_bytes());
    hex::encode(digest)
}

fn file_url(room: &str, name: &str) -> String {
    let base = relay_url();
    let http_base = if let Some(rest) = base.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = base.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        base
    };
    format!("{http_base}/rooms/{room}/files/{name}")
}

fn local_now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn server_now_ms(clock: &ClockSync) -> f64 {
    local_now_ms() + clock.offset()
}

fn expected_pos(st: &State) -> f64 {
    if st.paused {
        st.pos
    } else {
        st.pos + (server_now_ms(&st.clock) - st.at) / 1000.0 * st.speed
    }
}

fn take_state(st: &mut State, obj: &serde_json::Map<String, Value>) -> bool {
    let mut queue = Vec::new();
    if let Some(arr) = obj.get("queue").and_then(|v| v.as_array()) {
        for v in arr.iter().take(200) {
            if let Ok(raw) = serde_json::from_value::<Track>(v.clone())
                && let Some(clean) = tracks::shared(&raw)
            {
                queue.push(clean);
            }
        }
    }
    if queue.is_empty() {
        return false;
    }
    let now = server_now_ms(&st.clock);
    let mut at = obj.get("at").and_then(|v| v.as_f64()).unwrap_or(now);
    if !((at - now).abs() < 86_400_000.0) {
        at = now;
    }
    st.queue = queue;
    st.paused = obj.get("paused").and_then(|v| v.as_bool()).unwrap_or(false);
    st.ready = obj.get("ready").and_then(|v| v.as_bool()).unwrap_or(false);
    let raw_speed = obj.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0);
    st.speed = if raw_speed.is_finite() {
        raw_speed.clamp(0.25, 4.0)
    } else {
        1.0
    };
    let raw_pos = obj.get("position").and_then(|v| v.as_f64()).unwrap_or(0.0);
    st.pos = if raw_pos.is_finite() {
        raw_pos.clamp(0.0, 86_400.0)
    } else {
        0.0
    };
    st.at = at;
    st.has_state = true;
    true
}

fn upcoming_from(player: &TogetherPlayerState) -> Vec<Track> {
    let mut out = Vec::new();
    let start = player.index.max(0) as usize;
    for (i, raw) in player.queue.iter().enumerate().skip(start) {
        if out.len() >= 200 {
            break;
        }
        match tracks::shared(raw) {
            Some(clean) => out.push(clean),
            None if i as i32 == player.index => return Vec::new(),
            None => {}
        }
    }
    out
}

fn track_keys(tracks: &[Track]) -> Vec<String> {
    tracks
        .iter()
        .map(|t| format!("{}/{}", t.key(), t.yt_match))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_room_code() {
        assert_eq!(
            extract_room_code("AbCdEf0123456789_-abcd"),
            Some("AbCdEf0123456789_-abcd".to_string())
        );
        assert_eq!(
            extract_room_code("https://player.oranges.lt/join/AbCdEf0123456789_-abcd"),
            Some("AbCdEf0123456789_-abcd".to_string())
        );
        assert_eq!(
            extract_room_code("orangplayer://join/AbCdEf0123456789_-abcd?x=1"),
            Some("AbCdEf0123456789_-abcd".to_string())
        );
        assert_eq!(extract_room_code("short"), None);
        assert_eq!(extract_room_code("AbCdEf0123456789_-abcde"), None);
    }

    #[test]
    fn test_clock_sync_min_rtt() {
        let mut clock = ClockSync::default();
        clock.seed_from_hello(1500.0, 1000.0);
        assert!((clock.offset() - 500.0).abs() < 1e-6);

        assert!(clock.record_pong(1000.0, 1650.0, 1200.0));
        assert!((clock.offset() - 550.0).abs() < 1e-6);

        assert!(clock.record_pong(2000.0, 2510.0, 2020.0));
        assert!((clock.offset() - 500.0).abs() < 1e-6);

        assert!(!clock.record_pong(3000.0, 3500.0, 2900.0));
        assert!(!clock.record_pong(3000.0, 3500.0, 20000.0));
    }

    #[test]
    fn test_take_state_filters_unshared() {
        let mut st = State::default();
        let raw = json!({
            "queue": [
                {"source": "local", "id": "/etc/passwd", "path": "/etc/passwd"},
                {"source": "youtube", "id": "A2VpR8HahKc", "title": "Song", "artist": "Artist"}
            ],
            "paused": false,
            "ready": true,
            "speed": 9.0,
            "position": 12.5,
            "at": local_now_ms()
        });
        assert!(take_state(&mut st, raw.as_object().unwrap()));
        assert_eq!(st.queue.len(), 1);
        assert_eq!(st.queue[0].id, "A2VpR8HahKc");
        assert_eq!(st.speed, 4.0);
        assert_eq!(st.pos, 12.5);
    }
}
