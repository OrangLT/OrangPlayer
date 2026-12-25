use crate::tracks::{self, LyricLine, Track};
use lofty::prelude::{ItemKey, TaggedFileExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsSnapshot {
    pub lines: Vec<LyricLine>,
    pub synced: bool,
    pub source: String,
    pub status: String,
    pub current: i32,
}

impl Default for LyricsSnapshot {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            synced: false,
            source: String::new(),
            status: "idle".to_string(),
            current: -1,
        }
    }
}

#[derive(Debug, Clone)]
pub enum LyricsEvent {
    Changed,
    CacheLyrics {
        key: String,
        body: String,
        synced: bool,
        source: String,
    },
    SpotifyLyricsWanted(Track),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuessedTitle {
    pub artist: Option<String>,
    pub title: String,
}

struct State {
    key: String,
    track: Option<Track>,
    lines: Vec<LyricLine>,
    synced: bool,
    source: String,
    status: String,
    current: i32,
    position: f64,
    captions_tried: HashSet<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            key: String::new(),
            track: None,
            lines: Vec::new(),
            synced: false,
            source: String::new(),
            status: "idle".to_string(),
            current: -1,
            position: 0.0,
            captions_tried: HashSet::new(),
        }
    }
}

struct Inner {
    rt: Handle,
    http: reqwest::Client,
    events: mpsc::UnboundedSender<LyricsEvent>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct LyricsService {
    inner: Arc<Inner>,
}

impl LyricsService {
    pub fn new(rt: Handle, events: mpsc::UnboundedSender<LyricsEvent>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            inner: Arc::new(Inner {
                rt,
                http,
                events,
                state: Mutex::new(State::default()),
            }),
        }
    }

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<LyricsEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx), rx)
    }

    pub fn snapshot(&self) -> LyricsSnapshot {
        let st = self.inner.state.lock().unwrap();
        LyricsSnapshot {
            lines: st.lines.clone(),
            synced: st.synced,
            source: st.source.clone(),
            status: st.status.clone(),
            current: st.current,
        }
    }

    pub fn current_key(&self) -> String {
        self.inner.state.lock().unwrap().key.clone()
    }

    pub fn guess_from_title(raw: &str) -> GuessedTitle {
        guess_from_title(raw)
    }

    pub fn load_for_track(
        &self,
        track: Option<Track>,
        cached: Option<(String, bool, String)>,
    ) {
        let track = track.filter(|t| !t.is_empty());
        let key = track.as_ref().map(|t| t.key()).unwrap_or_default();

        {
            let mut st = self.inner.state.lock().unwrap();
            if key == st.key {
                if track.is_some() {
                    st.track = track;
                }
                return;
            }
            if let Some(ref t) = track
                && (t.title.is_empty() || t.title_from_player)
                && t.duration <= 0.0
            {
                let mut changed = clear_state(&mut st);
                if st.status != "loading" {
                    st.status = "loading".to_string();
                    changed = true;
                }
                st.track = Some(t.clone());
                drop(st);
                if changed {
                    self.emit(LyricsEvent::Changed);
                }
                return;
            }

            st.key = key.clone();
            st.track = track.clone();
            clear_state(&mut st);
            if track.is_none() {
                st.status = "idle".to_string();
                drop(st);
                self.emit(LyricsEvent::Changed);
                return;
            }
            st.status = "loading".to_string();
        }
        self.emit(LyricsEvent::Changed);

        let t = track.unwrap();

        let path = if !t.local_path.is_empty() {
            &t.local_path
        } else {
            &t.path
        };
        if !path.is_empty() && Path::new(path).exists() {
            if let Some((body, synced, src)) = read_local_lyrics(Path::new(path)) {
                self.provide_inner(&key, &body, synced, src, false);
                return;
            }
        }

        let video = t.source == "youtube" || t.source == "ytmusic";
        if let Some((body, synced, source)) = cached
            && source != "cleared"
        {
            if body.is_empty() {
                self.set_status(&key, "none");
            } else {
                self.provide_inner(&key, &body, synced, &source, false);
            }
            // found only by name, so look for the songs own ones too
            if video && source != "youtube" && source != "ytmusic" {
                self.fetch_captions(t.id.clone(), key.clone());
            }
            if source == "lrclib" {
                self.emit(LyricsEvent::SpotifyLyricsWanted(t));
            }
            return;
        }

        self.emit(LyricsEvent::SpotifyLyricsWanted(t.clone()));
        if video {
            self.fetch_captions(t.id.clone(), key.clone());
        }
        self.fetch_lrclib(t, key);
    }

    pub fn reload(&self) {
        let (old_key, track) = {
            let mut st = self.inner.state.lock().unwrap();
            let old_key = std::mem::take(&mut st.key);
            if !old_key.is_empty() {
                st.captions_tried.remove(&old_key);
            }
            (old_key, st.track.clone())
        };
        if !old_key.is_empty() {
            self.emit(LyricsEvent::CacheLyrics {
                key: old_key,
                body: String::new(),
                synced: false,
                source: "cleared".to_string(),
            });
        }
        self.load_for_track(track, None);
    }

    pub fn provide(&self, key: &str, body: &str, synced: bool, source: &str) {
        self.provide_inner(key, body, synced, source, true);
    }

    fn provide_inner(
        &self,
        key: &str,
        body: &str,
        synced: bool,
        source: &str,
        should_cache: bool,
    ) {
        let lines = tracks::parse_lrc(body);
        if lines.is_empty() {
            return;
        }
        let is_synced = synced && lines[0].time >= 0.0;

        let accepted = {
            let mut st = self.inner.state.lock().unwrap();
            if key != st.key {
                return;
            }
            if st.synced && !synced {
                return;
            }
            if st.synced == synced && source_rank(&st.source) > source_rank(source) {
                return;
            }
            st.lines = lines;
            st.synced = is_synced;
            st.source = source.to_string();
            st.status = "found".to_string();
            st.current = compute_current(&st.lines, st.synced, st.position);
            true
        };

        if accepted {
            if should_cache && source != "file" && source != "tags" {
                self.emit(LyricsEvent::CacheLyrics {
                    key: key.to_string(),
                    body: body.to_string(),
                    synced: is_synced,
                    source: source.to_string(),
                });
            }
            self.emit(LyricsEvent::Changed);
        }
    }

    pub fn update_position(&self, pos: f64) {
        let changed = {
            let mut st = self.inner.state.lock().unwrap();
            st.position = pos;
            if !st.synced || st.lines.is_empty() {
                return;
            }
            let idx = compute_current(&st.lines, st.synced, pos);
            if idx != st.current {
                st.current = idx;
                true
            } else {
                false
            }
        };
        if changed {
            self.emit(LyricsEvent::Changed);
        }
    }

    fn set_status(&self, expected_key: &str, status: &str) {
        let changed = {
            let mut st = self.inner.state.lock().unwrap();
            if st.key != expected_key || st.status == status {
                false
            } else {
                st.status = status.to_string();
                true
            }
        };
        if changed {
            self.emit(LyricsEvent::Changed);
        }
    }

    fn emit(&self, ev: LyricsEvent) {
        let _ = self.inner.events.send(ev);
    }

    fn fetch_lrclib(&self, t: Track, key: String) {
        static TOPIC_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\s+-\s+Topic$").unwrap());

        let mut artist = t.artist.clone();
        let mut title = t.title.clone();
        let guess = guess_from_title(&title);
        // their " - " is "Song - Remastered 2011", not "Artist - Song"
        let known = !artist.is_empty() && (t.source == "spotify" || t.source == "local");
        if let Some(a) = guess.artist
            && !known
        {
            artist = a;
            title = guess.title;
        } else if t.source != "local" && t.source != "spotify" {
            title = guess.title;
        }
        artist = TOPIC_RE.replace(&artist, "").to_string();
        if title.is_empty() {
            self.set_status(&key, "none");
            return;
        }
        let duration = t.duration;
        let album = t.album.clone();
        let svc = self.clone();

        self.inner.rt.spawn(async move {
            let ua = concat!("OrangPlayer/", env!("CARGO_PKG_VERSION"), " (https://github.com/OrangLT/OrangPlayer)");
            let mut hit: Option<Value> = None;

            if !artist.is_empty() && duration > 0.0 {
                let mut params: Vec<(&str, String)> = vec![
                    ("artist_name", artist.clone()),
                    ("track_name", title.clone()),
                    ("duration", (duration.round() as i64).to_string()),
                ];
                if !album.is_empty() {
                    params.push(("album_name", album.clone()));
                }
                if let Ok(url) = url::Url::parse_with_params("https://lrclib.net/api/get", &params)
                    && let Ok(resp) = svc
                        .inner
                        .http
                        .get(url)
                        .header(reqwest::header::USER_AGENT, ua)
                        .send()
                        .await
                    && resp.status().is_success()
                    && let Ok(v) = resp.json::<Value>().await
                    && v.is_object()
                {
                    hit = Some(v);
                }
            }

            if hit.is_none() {
                let mut params: Vec<(&str, String)> = vec![("track_name", title.clone())];
                if !artist.is_empty() {
                    params.push(("artist_name", artist.clone()));
                }
                if let Ok(url) =
                    url::Url::parse_with_params("https://lrclib.net/api/search", &params)
                    && let Ok(resp) = svc
                        .inner
                        .http
                        .get(url)
                        .header(reqwest::header::USER_AGENT, ua)
                        .send()
                        .await
                    && let Ok(arr) = resp.json::<Vec<Value>>().await
                {
                    let mut by_id: HashMap<String, Value> = HashMap::new();
                    let mut synced_list = Vec::new();
                    let mut all_list = Vec::new();
                    for o in arr {
                        let id = o
                            .get("id")
                            .and_then(|v| v.as_i64())
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        let c = Track {
                            id: id.clone(),
                            title: o
                                .get("trackName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            artist: o
                                .get("artistName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            duration: o.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
                            ..Default::default()
                        };
                        let has_synced = o
                            .get("syncedLyrics")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| !s.is_empty());
                        all_list.push(c.clone());
                        if has_synced {
                            synced_list.push(c);
                        }
                        by_id.insert(id, o);
                    }
                    let song = Track {
                        title: title.clone(),
                        artist: artist.clone(),
                        duration,
                        ..Default::default()
                    };
                    let mut id = tracks::best_match(&song, &synced_list, 8.0);
                    if id.is_empty() {
                        id = tracks::best_match(&song, &all_list, 8.0);
                    }
                    if !id.is_empty() {
                        hit = by_id.remove(&id);
                    }
                }
            }

            if svc.current_key() != key {
                return;
            }
            if let Some(o) = hit {
                let synced = o
                    .get("syncedLyrics")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let plain = o.get("plainLyrics").and_then(|v| v.as_str()).unwrap_or("");
                let instrumental = o
                    .get("instrumental")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !synced.is_empty() {
                    svc.provide(&key, synced, true, "lrclib");
                } else if !plain.is_empty() {
                    svc.provide(&key, plain, false, "lrclib");
                } else if instrumental {
                    svc.provide(&key, "♪ Instrumental ♪", false, "lrclib");
                }
            }
            let empty = {
                let st = svc.inner.state.lock().unwrap();
                st.key == key && st.lines.is_empty()
            };
            if empty {
                svc.emit(LyricsEvent::CacheLyrics {
                    key: key.clone(),
                    body: String::new(),
                    synced: false,
                    source: "lrclib".to_string(),
                });
                svc.set_status(&key, "none");
            }
        });
    }

    fn fetch_captions(&self, video_id: String, key: String) {
        {
            let mut st = self.inner.state.lock().unwrap();
            if !st.captions_tried.insert(key.clone()) {
                return;
            }
        }
        self.fetch_ytmusic(video_id.clone(), key.clone());

        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let output = crate::proc::run_output(
                crate::proc::command(tracks::ytdlp())
                    .args([
                        "--no-warnings",
                        "--skip-download",
                        "--print",
                        "%(.{language,subtitles})j",
                        &format!("https://www.youtube.com/watch?v={video_id}"),
                    ]),
                120,
            )
            .await;
            let Ok(output) = output else {
                return;
            };
            if svc.current_key() != key {
                return;
            }
            let Ok(info) = serde_json::from_slice::<Value>(&output.stdout) else {
                return;
            };
            let Some(subs) = info.get("subtitles").and_then(|v| v.as_object()) else {
                return;
            };
            let lang = info.get("language").and_then(|v| v.as_str()).unwrap_or("");
            let langs: Vec<&str> = subs
                .keys()
                .map(|k| k.as_str())
                .filter(|&k| k != "live_chat")
                .collect();

            let mut pick: Option<&str> = if !lang.is_empty() {
                let prefix = format!("{lang}-");
                langs
                    .iter()
                    .copied()
                    .find(|&l| l == lang || l.starts_with(&prefix))
            } else {
                None
            };
            if pick.is_none() {
                pick = langs
                    .iter()
                    .copied()
                    .find(|&l| l == "en" || l.starts_with("en-"));
            }
            if pick.is_none() {
                pick = langs.first().copied();
            }
            let Some(pick) = pick else {
                return;
            };
            let mut url = String::new();
            if let Some(arr) = subs.get(pick).and_then(|v| v.as_array()) {
                for f in arr {
                    if f.get("ext").and_then(|v| v.as_str()) == Some("json3")
                        && let Some(u) = f.get("url").and_then(|v| v.as_str())
                    {
                        url = u.to_string();
                    }
                }
            }
            if url.is_empty() {
                return;
            }
            if let Ok(resp) = svc.inner.http.get(&url).send().await
                && let Ok(bytes) = resp.bytes().await
            {
                let lrc = tracks::captions_to_lrc(&bytes);
                if !lrc.is_empty() {
                    svc.provide(&key, &lrc, true, "youtube");
                }
            }
        });
    }

    fn fetch_ytmusic(&self, video_id: String, key: String) {
        static NOTE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[♪♫]+").unwrap());

        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let next_body = json!({
                "videoId": video_id,
                "context": {
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": "1.20250101.01.00",
                        "hl": "en",
                    }
                }
            });
            let Ok(resp) = svc
                .inner
                .http
                .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .header("Origin", "https://music.youtube.com")
                .json(&next_body)
                .send()
                .await
            else {
                return;
            };
            let Ok(next_json) = resp.json::<Value>().await else {
                return;
            };
            if svc.current_key() != key {
                return;
            }
            let tab = find_key(&next_json, "browseEndpoint", &|b| {
                b.get("browseId")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.starts_with("MPLY"))
            });
            let Some(browse_id) = tab.and_then(|t| t.get("browseId")).and_then(|v| v.as_str())
            else {
                return;
            };

            let browse_body = json!({
                "browseId": browse_id,
                "context": {
                    "client": {
                        "clientName": "ANDROID_MUSIC",
                        "clientVersion": "7.21.50",
                        "androidSdkVersion": 30,
                        "hl": "en",
                    }
                }
            });
            let Ok(resp) = svc
                .inner
                .http
                .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .header("Origin", "https://music.youtube.com")
                .json(&browse_body)
                .send()
                .await
            else {
                return;
            };
            let Ok(browse_json) = resp.json::<Value>().await else {
                return;
            };
            let Some(lines) = find_key(&browse_json, "timedLyricsData", &|_| true)
                .and_then(|v| v.as_array())
            else {
                return;
            };
            if lines.is_empty() {
                return;
            }
            let timed = lines
                .iter()
                .all(|l| l.get("cueRange").is_some_and(|v| v.is_object()));
            let mut body = String::new();
            for l in lines {
                let raw = l.get("lyricLine").and_then(|v| v.as_str()).unwrap_or("");
                let stripped = NOTE_RE.replace_all(raw, "");
                let text = tracks::simplify_whitespace(&stripped);
                if text.is_empty() {
                    continue;
                }
                if timed {
                    let ms = l
                        .pointer("/cueRange/startTimeMilliseconds")
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                        })
                        .unwrap_or(0);
                    body.push_str(&format!(
                        "[{:02}:{:02}.{:02}]{text}\n",
                        ms / 60000,
                        (ms / 1000) % 60,
                        (ms / 10) % 100
                    ));
                } else {
                    body.push_str(&text);
                    body.push('\n');
                }
            }
            if !body.is_empty() {
                svc.provide(&key, &body, timed, "ytmusic");
            }
        });
    }
}

pub fn source_rank(source: &str) -> u8 {
    match source {
        "youtube" => 2,
        "ytmusic" | "spotify" => 1,
        _ => 0,
    }
}

pub fn guess_from_title(raw: &str) -> GuessedTitle {
    static BRACKETS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\s*[\(\[][^\)\]]*(official|video|audio|lyric|visuali[sz]er|hd|4k|mv|live|remaster)[^\)\]]*[\)\]]",
        )
        .unwrap()
    });
    static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());
    static FEAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s+(feat|ft)\.?\s.*$").unwrap());

    let mut title = BRACKETS.replace_all(raw, "").to_string();
    title = title.split(" | ").next().unwrap_or("").trim().to_string();
    let mut artist = None;
    if let Some(m) = DASH.find(&title) {
        artist = Some(title[..m.start()].trim().to_string());
        title = title[m.end()..].trim().to_string();
    }
    title = FEAT.replace(&title, "").to_string();
    title = title.replace('"', "").trim().to_string();
    GuessedTitle { artist, title }
}

fn clear_state(st: &mut State) -> bool {
    if st.lines.is_empty() && st.current == -1 {
        return false;
    }
    st.lines.clear();
    st.synced = false;
    st.source.clear();
    st.current = -1;
    true
}

fn compute_current(lines: &[LyricLine], synced: bool, position: f64) -> i32 {
    if !synced || lines.is_empty() {
        return -1;
    }
    // light the line up a bit early
    let pos = position + 0.25;
    lines.partition_point(|l| l.time <= pos) as i32 - 1
}

fn read_local_lyrics(path: &Path) -> Option<(String, bool, &'static str)> {
    static STAMP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\d+:\d+").unwrap());

    if let Some(parent) = path.parent() {
        let lrc_path = parent.join(format!("{}.lrc", tracks::complete_base_name(path)));
        if let Ok(body) = std::fs::read(&lrc_path) {
            let body = tracks::decode_text(&body).swap_remove(0);
            let synced = STAMP_RE.is_match(&body);
            return Some((body, synced, "file"));
        }
    }

    if let Some(tagged) = crate::library::read_tags(path) {
        let mut candidates = Vec::new();
        if let Some(primary) = tagged.primary_tag() {
            candidates.push(primary);
        }
        for tag in tagged.tags() {
            candidates.push(tag);
        }
        for tag in candidates {
            if let Some(body) = tag
                .get_string(ItemKey::Lyrics)
                .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
                && !body.is_empty()
            {
                let synced = STAMP_RE.is_match(body);
                return Some((body.to_string(), synced, "tags"));
            }
        }
    }
    None
}

fn find_key<'a, F>(v: &'a Value, key: &str, ok: &F) -> Option<&'a Value>
where
    F: Fn(&Value) -> bool,
{
    match v {
        Value::Object(map) => {
            if let Some(val) = map.get(key)
                && ok(val)
            {
                return Some(val);
            }
            for child in map.values() {
                if let Some(found) = find_key(child, key, ok) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for child in arr {
                if let Some(found) = find_key(child, key, ok) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_in_an_old_text_encoding_open() {
        let dir = std::env::temp_dir().join(format!("orang_lrc_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.lrc"), b"[00:01.00]caf\xe9\n").unwrap();
        let (body, synced, source) = read_local_lyrics(&dir.join("a.mp3")).unwrap();
        assert!(synced && source == "file");
        assert!(body.starts_with("[00:01.00]caf") && !body.contains('\u{fffd}'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_guess_from_title() {
        let g = guess_from_title("Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)");
        assert_eq!(g.artist.as_deref(), Some("Rick Astley"));
        assert_eq!(g.title, "Never Gonna Give You Up");

        let g2 = guess_from_title("Daft Punk – \"One More Time\" feat. Romanthony [Official Audio] | Radio");
        assert_eq!(g2.artist.as_deref(), Some("Daft Punk"));
        assert_eq!(g2.title, "One More Time");

        let g3 = guess_from_title("Blinding Lights (Official Visualizer)");
        assert_eq!(g3.artist, None);
        assert_eq!(g3.title, "Blinding Lights");
    }

    #[test]
    fn test_source_ranking_and_provide() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (svc, mut rx) = LyricsService::channel(rt.handle().clone());
        let track = Track {
            source: "youtube".into(),
            id: "abc12345678".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            duration: 180.0,
            ..Default::default()
        };
        let key = track.key();
        svc.load_for_track(
            Some(track),
            Some(("[00:01.00]from lrclib\n".into(), true, "lrclib".into())),
        );
        assert_eq!(svc.snapshot().source, "lrclib");
        assert_eq!(svc.snapshot().status, "found");

        svc.provide(&key, "plain text", false, "youtube");
        assert_eq!(svc.snapshot().source, "lrclib");

        svc.provide(&key, "[00:01.00]from ytm\n", true, "ytmusic");
        assert_eq!(svc.snapshot().source, "ytmusic");

        svc.provide(&key, "[00:01.00]from yt\n[00:05.00]line two\n", true, "youtube");
        assert_eq!(svc.snapshot().source, "youtube");

        svc.provide(&key, "[00:01.00]from sp\n", true, "spotify");
        assert_eq!(svc.snapshot().source, "youtube");

        svc.update_position(0.8);
        assert_eq!(svc.snapshot().current, 0);
        svc.update_position(4.74);
        assert_eq!(svc.snapshot().current, 0);
        svc.update_position(4.76);
        assert_eq!(svc.snapshot().current, 1);

        let mut got_changed = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, LyricsEvent::Changed) {
                got_changed = true;
            }
        }
        assert!(got_changed);
    }

    #[test]
    fn test_find_key_nested() {
        let v = json!({
            "a": [
                {"browseEndpoint": {"browseId": "UC123"}},
                {"nested": {"browseEndpoint": {"browseId": "MPLYt_abc"}}}
            ]
        });
        let found = find_key(&v, "browseEndpoint", &|b| {
            b["browseId"].as_str().is_some_and(|s| s.starts_with("MPLY"))
        });
        assert_eq!(found.unwrap()["browseId"], "MPLYt_abc");
    }
}
