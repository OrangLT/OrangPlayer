use crate::tracks::Track;
use serde_json::{Value, json};
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

pub const APP_ID: &str = "1555935457726955561";

#[derive(Debug, Clone)]
pub enum DiscordEvent {
    ConnectedChanged(bool),
    EnabledChanged(bool),
}

#[derive(Debug, Clone, Default, PartialEq)]
struct PlaybackState {
    track: Option<Track>,
    position: f64,
    duration: f64,
    paused: bool,
    idle: bool,
}

enum Ctrl {
    SetEnabled(bool),
    ScheduleUpdate,
}

struct Inner {
    enabled: AtomicBool,
    connected: AtomicBool,
    playback: Mutex<PlaybackState>,
    events: mpsc::UnboundedSender<DiscordEvent>,
    ctrl: mpsc::UnboundedSender<Ctrl>,
}

#[derive(Clone)]
pub struct DiscordService {
    inner: Arc<Inner>,
}

impl DiscordService {
    pub fn new(
        rt: Handle,
        enabled: bool,
        events: mpsc::UnboundedSender<DiscordEvent>,
    ) -> Self {
        let (ctrl_tx, ctrl_rx) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            enabled: AtomicBool::new(enabled),
            connected: AtomicBool::new(false),
            playback: Mutex::new(PlaybackState::default()),
            events,
            ctrl: ctrl_tx,
        });
        let driver_inner = inner.clone();
        rt.spawn(async move {
            run_driver(driver_inner, ctrl_rx).await;
        });
        Self { inner }
    }

    pub fn channel(
        rt: Handle,
        enabled: bool,
    ) -> (Self, mpsc::UnboundedReceiver<DiscordEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, enabled, tx), rx)
    }

    pub fn enabled(&self) -> bool {
        self.inner.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        let prev = self.inner.enabled.swap(on, Ordering::SeqCst);
        if prev == on {
            return;
        }
        let _ = self.inner.events.send(DiscordEvent::EnabledChanged(on));
        let _ = self.inner.ctrl.send(Ctrl::SetEnabled(on));
    }

    pub fn connected(&self) -> bool {
        self.inner.connected.load(Ordering::Relaxed)
    }

    pub fn update_state(
        &self,
        track: Option<Track>,
        position: f64,
        duration: f64,
        paused: bool,
        idle: bool,
    ) {
        let track = track.filter(|t| !t.is_empty());
        let trigger = {
            let mut st = self.inner.playback.lock().unwrap();
            let track_changed = match (&st.track, &track) {
                (None, None) => false,
                (Some(a), Some(b)) => {
                    a.key() != b.key()
                        || a.title != b.title
                        || a.artist != b.artist
                        || a.album != b.album
                        || a.art != b.art
                }
                _ => true,
            };
            let state_changed = track_changed
                || st.paused != paused
                || st.idle != idle
                || (st.duration - duration).abs() > 0.01
                || (position - st.position).abs() > 3.0;
            st.track = track;
            st.position = position;
            st.duration = duration;
            st.paused = paused;
            st.idle = idle;
            state_changed
        };
        if trigger {
            let _ = self.inner.ctrl.send(Ctrl::ScheduleUpdate);
        }
    }
}

/// u32 op, u32 length, json, all little endian
pub fn encode_frame(op: u32, body: &Value) -> Vec<u8> {
    let json = serde_json::to_vec(body).unwrap_or_default();
    let mut frame = Vec::with_capacity(8 + json.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(json.len() as u32).to_le_bytes());
    frame.extend_from_slice(&json);
    frame
}

pub fn decode_frame(buf: &[u8]) -> Option<(u32, Value, usize)> {
    if buf.len() < 8 {
        return None;
    }
    let op = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let len = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    if buf.len() < 8 + len {
        return None;
    }
    let val = serde_json::from_slice(&buf[8..8 + len]).unwrap_or(Value::Null);
    Some((op, val, 8 + len))
}

fn build_activity_payload(st: &PlaybackState) -> Value {
    let mut args = json!({ "pid": std::process::id() });
    if let Some(ref t) = st.track
        && !t.is_empty()
        && !st.idle
        && !st.paused
    {
        let details: String = t.title.chars().take(128).collect();
        let state: String = t.artist.chars().take(128).collect();
        let mut activity = json!({
            "type": 2,
            "details": details,
            "state": state,
        });
        if st.duration > 0.0 {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let start = now_ms - (st.position * 1000.0) as i64;
            let end = start + (st.duration * 1000.0) as i64;
            activity["timestamps"] = json!({ "start": start, "end": end });
        }
        let mut assets = serde_json::Map::new();
        if t.art.starts_with("https://") {
            assets.insert("large_image".to_string(), json!(t.art));
        }
        if !t.album.is_empty() {
            let album: String = t.album.chars().take(128).collect();
            assets.insert("large_text".to_string(), json!(album));
        }
        if !assets.is_empty() {
            activity["assets"] = Value::Object(assets);
        }
        args["activity"] = activity;
    }
    json!({
        "cmd": "SET_ACTIVITY",
        "args": args,
        "nonce": uuid::Uuid::new_v4().to_string(),
    })
}

trait IpcStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> IpcStream for T {}

struct Connection {
    stream: Box<dyn IpcStream>,
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(unix)]
    ino: u64,
    ready: bool,
    read_buf: Vec<u8>,
}

impl Connection {
    async fn send(&mut self, op: u32, body: &Value) -> std::io::Result<()> {
        let frame = encode_frame(op, body);
        self.stream.write_all(&frame).await?;
        self.stream.flush().await
    }

    #[cfg(unix)]
    fn inode_changed(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        match std::fs::metadata(&self.path) {
            Ok(meta) => meta.ino() != self.ino,
            Err(_) => true,
        }
    }

    #[cfg(not(unix))]
    fn inode_changed(&self) -> bool {
        false
    }
}

async fn try_connect() -> Option<Connection> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dirs = [
            runtime.clone(),
            runtime.join("app/com.discordapp.Discord"),
            runtime.join("snap.discord"),
        ];
        for dir in dirs {
            for i in 0..10 {
                let path = dir.join(format!("discord-ipc-{i}"));
                if !path.exists() {
                    continue;
                }
                if let Ok(Ok(stream)) = tokio::time::timeout(
                    Duration::from_millis(500),
                    tokio::net::UnixStream::connect(&path),
                )
                .await
                {
                    let ino = std::fs::metadata(&path).map(|m| m.ino()).unwrap_or(0);
                    let mut conn = Connection {
                        stream: Box::new(stream),
                        path,
                        ino,
                        ready: false,
                        read_buf: Vec::new(),
                    };
                    if conn
                        .send(0, &json!({ "v": 1, "client_id": APP_ID }))
                        .await
                        .is_ok()
                    {
                        return Some(conn);
                    }
                }
            }
        }
        None
    }

    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        for i in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{i}");
            if let Ok(client) = ClientOptions::new().open(&path) {
                let mut conn = Connection {
                    stream: Box::new(client),
                    ready: false,
                    read_buf: Vec::new(),
                };
                if conn
                    .send(0, &json!({ "v": 1, "client_id": APP_ID }))
                    .await
                    .is_ok()
                {
                    return Some(conn);
                }
            }
        }
        None
    }
}

fn set_connected(inner: &Inner, connected: bool) {
    let prev = inner.connected.swap(connected, Ordering::SeqCst);
    if prev != connected {
        let _ = inner
            .events
            .send(DiscordEvent::ConnectedChanged(connected));
    }
}

async fn run_driver(inner: Arc<Inner>, mut ctrl_rx: mpsc::UnboundedReceiver<Ctrl>) {
    let mut enabled = inner.enabled.load(Ordering::Relaxed);
    let mut conn: Option<Connection> = if enabled { try_connect().await } else { None };
    let mut retry_tick = tokio::time::interval(Duration::from_secs(10));
    retry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    retry_tick.tick().await; // the first tick comes at once

    let mut debounce_deadline: Option<tokio::time::Instant> = None;
    let mut tmp = [0u8; 4096];

    loop {
        let debounce_fut = async {
            match debounce_deadline {
                Some(dl) => tokio::time::sleep_until(dl).await,
                None => std::future::pending::<()>().await,
            }
        };

        let read_fut = async {
            match conn.as_mut() {
                Some(c) => c.stream.read(&mut tmp).await,
                None => std::future::pending::<std::io::Result<usize>>().await,
            }
        };

        tokio::select! {
            ctrl = ctrl_rx.recv() => {
                let Some(ctrl) = ctrl else { break };
                match ctrl {
                    Ctrl::SetEnabled(on) => {
                        enabled = on;
                        if enabled {
                            if conn.is_none() {
                                conn = try_connect().await;
                            }
                        } else {
                            conn = None;
                            debounce_deadline = None;
                            set_connected(&inner, false);
                        }
                    }
                    Ctrl::ScheduleUpdate => {
                        // discord allows 5 updates per 20s
                        debounce_deadline = Some(tokio::time::Instant::now() + Duration::from_millis(1500));
                    }
                }
            }
            _ = debounce_fut => {
                debounce_deadline = None;
                if let Some(c) = conn.as_mut() && c.ready {
                    let st = inner.playback.lock().unwrap().clone();
                    let payload = build_activity_payload(&st);
                    if c.send(1, &payload).await.is_err() {
                        conn = None;
                        set_connected(&inner, false);
                    }
                }
            }
            _ = retry_tick.tick() => {
                if !enabled {
                    continue;
                }
                // OrangChat can put its relay on this path, then the inode changes
                if let Some(ref c) = conn && c.inode_changed() {
                    conn = None;
                    set_connected(&inner, false);
                }
                if conn.is_none() {
                    conn = try_connect().await;
                }
            }
            res = read_fut => {
                let mut drop_conn = false;
                match res {
                    Ok(0) | Err(_) => {
                        drop_conn = true;
                    }
                    Ok(n) => {
                        if let Some(c) = conn.as_mut() {
                            c.read_buf.extend_from_slice(&tmp[..n]);
                            while let Some((op, obj, consumed)) = decode_frame(&c.read_buf) {
                                c.read_buf.drain(..consumed);
                                if op == 1 && obj.get("evt").and_then(|v| v.as_str()) == Some("READY") {
                                    c.ready = true;
                                    set_connected(&inner, true);
                                    let st = inner.playback.lock().unwrap().clone();
                                    let payload = build_activity_payload(&st);
                                    if c.send(1, &payload).await.is_err() {
                                        drop_conn = true;
                                        break;
                                    }
                                } else if op == 2 {
                                    let msg = obj.get("message").and_then(|v| v.as_str()).unwrap_or("");
                                    eprintln!("[discord] {msg}");
                                    drop_conn = true;
                                    break;
                                } else if op == 3 && c.send(4, &obj).await.is_err() {
                                    drop_conn = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                if drop_conn {
                    conn = None;
                    set_connected(&inner, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_frame_roundtrip_and_partial() {
        let body = json!({ "v": 1, "client_id": APP_ID });
        let mut frame = encode_frame(0, &body);
        assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), 0);
        let len = u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 8);

        assert!(decode_frame(&frame[..frame.len() - 1]).is_none());

        let pong = json!({ "ping": 123 });
        frame.extend_from_slice(&encode_frame(3, &pong));
        let (op1, val1, n1) = decode_frame(&frame).unwrap();
        assert_eq!(op1, 0);
        assert_eq!(val1, body);
        let (op2, val2, n2) = decode_frame(&frame[n1..]).unwrap();
        assert_eq!(op2, 3);
        assert_eq!(val2, pong);
        assert_eq!(n1 + n2, frame.len());
    }

    #[test]
    fn test_activity_payload_playing_and_paused() {
        let st = PlaybackState {
            track: Some(Track {
                source: "youtube".into(),
                id: "abc12345678".into(),
                title: "Never Gonna Give You Up".into(),
                artist: "Rick Astley".into(),
                album: "Whenever You Need Somebody".into(),
                art: "https://i.ytimg.com/vi/abc12345678/hqdefault.jpg".into(),
                ..Default::default()
            }),
            position: 30.0,
            duration: 213.0,
            paused: false,
            idle: false,
        };
        let payload = build_activity_payload(&st);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["activity"]["type"], 2);
        assert_eq!(payload["args"]["activity"]["details"], "Never Gonna Give You Up");
        assert_eq!(payload["args"]["activity"]["state"], "Rick Astley");
        assert!(payload["args"]["activity"]["timestamps"]["end"].as_i64().is_some());
        assert_eq!(
            payload["args"]["activity"]["assets"]["large_image"],
            "https://i.ytimg.com/vi/abc12345678/hqdefault.jpg"
        );

        let paused = PlaybackState {
            paused: true,
            ..st
        };
        let paused_payload = build_activity_payload(&paused);
        assert!(paused_payload["args"].get("activity").is_none());
    }
}
