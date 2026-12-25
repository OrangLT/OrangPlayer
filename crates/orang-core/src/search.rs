use crate::tracks::{self, Track};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchSnapshot {
    pub query: String,
    pub results: BTreeMap<String, Vec<Track>>,
    pub pending: Vec<String>,
    pub errors: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub enum SearchEvent {
    ResultsChanged,
    SpotifyWanted(String),
    Inspected {
        url: String,
        track: Option<Track>,
    },
    LinkResolved {
        url: String,
        title: String,
        tracks: Vec<Track>,
    },
    LinkFailed {
        url: String,
        error: String,
    },
}

#[derive(Default)]
struct State {
    query: String,
    results: BTreeMap<String, Vec<Track>>,
    pending: Vec<String>,
    errors: BTreeMap<String, String>,
    tasks: Vec<JoinHandle<()>>,
    inspect_task: Option<JoinHandle<()>>,
    inspect_gen: u64,
}

struct Inner {
    rt: Handle,
    http: reqwest::Client,
    events: mpsc::UnboundedSender<SearchEvent>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct SearchService {
    inner: Arc<Inner>,
}

fn short_error(source: &str, err: &str) -> String {
    const OFFLINE: [&str; 6] = ["error sending request", "Failed to resolve", "Name or service not known", "Temporary failure in name", "Network is unreachable", "timed out"];
    if !OFFLINE.iter().any(|o| err.contains(o)) {
        return err.to_string();
    }
    let name = match source {
        "ytmusic" => "YT Music",
        "soundcloud" => "SoundCloud",
        "spotify" => "Spotify",
        _ => "YouTube",
    };
    format!("Couldn't reach {name}, check your connection")
}

impl SearchService {
    pub fn new(rt: Handle, events: mpsc::UnboundedSender<SearchEvent>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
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

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<SearchEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx), rx)
    }

    pub fn snapshot(&self) -> SearchSnapshot {
        let st = self.inner.state.lock().unwrap();
        SearchSnapshot {
            query: st.query.clone(),
            results: st.results.clone(),
            pending: st.pending.clone(),
            errors: st.errors.clone(),
        }
    }

    pub fn run(
        &self,
        raw_query: &str,
        wanted_sources: &[String],
        local_results: Vec<Track>,
        spotify_connected: bool,
    ) {
        let query = tracks::simplify_whitespace(raw_query);

        let sources: Vec<String> = if wanted_sources.is_empty() {
            ["local", "spotify", "ytmusic", "youtube", "soundcloud"]
                .into_iter()
                .map(String::from)
                .collect()
        } else {
            wanted_sources.to_vec()
        };

        let spotify = spotify_connected && sources.iter().any(|s| s == "spotify");

        {
            let mut st = self.inner.state.lock().unwrap();
            for handle in st.tasks.drain(..) {
                handle.abort();
            }
            st.query = query.clone();
            st.results.clear();
            st.errors.clear();
            st.pending.clear();

            if query.is_empty() {
                drop(st);
                self.emit(SearchEvent::ResultsChanged);
                return;
            }

            if sources.iter().any(|s| s == "local") {
                st.results.insert("local".to_string(), local_results);
            }
            for s in ["spotify", "ytmusic", "youtube", "soundcloud"] {
                if sources.iter().any(|x| x == s) && (s != "spotify" || spotify) {
                    st.pending.push(s.to_string());
                }
            }
        }
        self.emit(SearchEvent::ResultsChanged);

        let mut new_tasks = Vec::new();
        if sources.iter().any(|s| s == "ytmusic") {
            let svc = self.clone();
            let q = query.clone();
            new_tasks.push(self.inner.rt.spawn(async move {
                let (tracks, err) = svc.ytmusic_songs(&q).await;
                svc.provide(&q, "ytmusic", tracks, err);
            }));
        }
        if sources.iter().any(|s| s == "youtube") {
            let args = vec![
                "--flat-playlist".to_string(),
                "-J".to_string(),
                format!("ytsearch25:{query}"),
            ];
            new_tasks.push(self.spawn_ytdlp("youtube", query.clone(), args));
        }
        if sources.iter().any(|s| s == "soundcloud") {
            let args = vec![
                "--flat-playlist".to_string(),
                "-J".to_string(),
                format!("scsearch25:{query}"),
            ];
            new_tasks.push(self.spawn_ytdlp("soundcloud", query.clone(), args));
        }

        {
            let mut st = self.inner.state.lock().unwrap();
            if st.query == query {
                st.tasks.extend(new_tasks);
            } else {
                for h in new_tasks {
                    h.abort();
                }
            }
        }

        if spotify {
            self.emit(SearchEvent::SpotifyWanted(query));
        }
    }

    pub fn provide(
        &self,
        query: &str,
        source: &str,
        tracks: Vec<Track>,
        error: Option<String>,
    ) {
        let changed = {
            let mut st = self.inner.state.lock().unwrap();
            if st.query != query || !st.pending.iter().any(|p| p == source) {
                false
            } else {
                st.pending.retain(|p| p != source);
                st.results.insert(source.to_string(), tracks);
                if let Some(err) = error
                    && !err.is_empty()
                {
                    st.errors.insert(source.to_string(), short_error(source, &err));
                }
                true
            }
        };
        if changed {
            self.emit(SearchEvent::ResultsChanged);
        }
    }

    /// tries the ISRC first, then the name, then plain youtube
    pub fn match_track<F>(&self, track: Track, done: F)
    where
        F: FnOnce(String) + Send + 'static,
    {
        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let id = svc.match_track_async(track).await;
            done(id);
        });
    }

    pub async fn match_track_async(&self, track: Track) -> String {
        if !track.isrc.is_empty() {
            // yt music may spell the artist another way (Kino, Кино)
            let mut any_artist = track.clone();
            any_artist.artist.clear();
            let (songs, _) = self.ytmusic_songs(&track.isrc).await;
            let id = tracks::best_match(&any_artist, &songs, 10.0);
            if !id.is_empty() {
                return id;
            }
        }

        let first_artist = track.artist.split(", ").next().unwrap_or(&track.artist);
        let name = format!("{first_artist} - {}", track.title);
        let (songs, _) = self.ytmusic_songs(&name).await;
        let id = tracks::best_match(&track, &songs, 10.0);
        if !id.is_empty() {
            return id;
        }

        let out = crate::ytdlp::output(
            &[
                "--no-warnings",
                "--flat-playlist",
                "-J",
                &format!("ytsearch10:{name}"),
            ],
            120,
        )
        .await;
        let Ok(out) = out else {
            return String::new();
        };
        let mut videos = Vec::new();
        if let Ok(doc) = serde_json::from_slice::<Value>(&out.stdout)
            && let Some(entries) = doc.get("entries").and_then(|v| v.as_array())
        {
            for e in entries {
                if let Some(map) = e.as_object() {
                    videos.push(tracks::from_ytdlp(map));
                }
            }
        }
        // music videos have intros and run longer than the song
        tracks::best_match(&track, &videos, 45.0)
    }

    pub fn radio<F>(&self, seed: Track, exclude: Vec<Track>, done: F)
    where
        F: FnOnce(Vec<Track>) + Send + 'static,
    {
        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let tracks = svc.radio_async(seed, exclude).await;
            done(tracks);
        });
    }

    pub async fn radio_async(&self, seed: Track, exclude: Vec<Track>) -> Vec<Track> {
        let mut skip: HashSet<String> = exclude.iter().map(|t| t.id.clone()).collect();
        skip.insert(seed.id.clone());

        let video_id = if seed.source == "youtube" || seed.source == "ytmusic" {
            seed.id.clone()
        } else {
            self.match_track_async(seed).await
        };
        if video_id.is_empty() {
            return Vec::new();
        }

        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260923.01.00",
                    "hl": "en",
                }
            },
            "videoId": video_id,
            // RDAMVM is the radio of the song
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true,
        });

        let Ok(resp) = self
            .inner
            .http
            .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("Origin", "https://music.youtube.com")
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/140.0",
            )
            .json(&body)
            .send()
            .await
        else {
            return Vec::new();
        };
        let Ok(root) = resp.json::<Value>().await else {
            return Vec::new();
        };
        parse_ytmusic_radio(&root, &skip)
    }

    pub fn inspect(&self, url: &str) {
        let url_owned = url.to_string();
        let gen_id = {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(prev) = st.inspect_task.take() {
                prev.abort();
            }
            st.inspect_gen += 1;
            st.inspect_gen
        };
        let svc = self.clone();
        let u = url_owned.clone();
        let handle = self.inner.rt.spawn(async move {
            let out = crate::ytdlp::output(&["--no-warnings", "--no-playlist", "-J", "--", &u], 120).await;
            let is_current = svc.inner.state.lock().unwrap().inspect_gen == gen_id;
            if !is_current {
                return;
            }
            let track = out
                .ok()
                .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
                .and_then(|v| v.as_object().cloned())
                .filter(|m| !m.is_empty())
                .map(|m| tracks::from_ytdlp(&m));
            svc.emit(SearchEvent::Inspected { url: u, track });
        });
        let mut st = self.inner.state.lock().unwrap();
        if st.inspect_gen == gen_id {
            st.inspect_task = Some(handle);
        } else {
            handle.abort();
        }
    }

    pub fn resolve_link(&self, url: &str) {
        let svc = self.clone();
        let url_owned = url.to_string();
        self.inner.rt.spawn(async move {
            let mut args = vec!["--no-warnings".to_string(), "-J".to_string()];
            if !url_owned.contains("soundcloud.com") {
                args.push("--flat-playlist".to_string());
            }
            args.push("--".to_string());
            args.push(url_owned.clone());

            let out = crate::ytdlp::output(&args, 300).await;
            let Ok(out) = out else {
                svc.emit(SearchEvent::LinkFailed {
                    url: url_owned,
                    error: "Failed to run yt-dlp".to_string(),
                });
                return;
            };
            let code_ok = out.status.success();
            let doc = serde_json::from_slice::<Value>(&out.stdout)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();

            let mut list = Vec::new();
            let entries: Vec<Value> = if let Some(arr) = doc.get("entries").and_then(|v| v.as_array())
            {
                arr.clone()
            } else if !doc.is_empty() {
                vec![Value::Object(doc.clone())]
            } else {
                Vec::new()
            };

            let fallback_ie = doc.get("extractor_key").cloned();
            for e in entries {
                let Some(mut entry) = e.as_object().cloned() else {
                    continue;
                };
                if entry.is_empty() {
                    continue;
                }
                if !entry.contains_key("ie_key")
                    && !entry.contains_key("extractor_key")
                    && let Some(ref ie) = fallback_ie
                {
                    entry.insert("ie_key".to_string(), ie.clone());
                }
                list.push(tracks::from_ytdlp(&entry));
            }

            if !code_ok || list.is_empty() {
                let err = extract_ytdlp_error(&out.stderr);
                svc.emit(SearchEvent::LinkFailed {
                    url: url_owned,
                    error: err,
                });
            } else {
                let title = doc
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                svc.emit(SearchEvent::LinkResolved {
                    url: url_owned,
                    title,
                    tracks: list,
                });
            }
        });
    }

    fn spawn_ytdlp(&self, source: &'static str, query: String, args: Vec<String>) -> JoinHandle<()> {
        let svc = self.clone();
        self.inner.rt.spawn(async move {
            let mut full_args = vec!["--no-warnings".to_string()];
            full_args.extend(args);
            let out = crate::ytdlp::output(&full_args, 120).await;
            let (tracks, error) = match out {
                Ok(out) => {
                    let mut tracks = Vec::new();
                    if let Ok(doc) = serde_json::from_slice::<Value>(&out.stdout)
                        && let Some(entries) = doc.get("entries").and_then(|v| v.as_array())
                    {
                        for e in entries {
                            if let Some(map) = e.as_object() {
                                tracks.push(tracks::from_ytdlp(map));
                            }
                        }
                    }
                    let err = if !out.status.success() && tracks.is_empty() {
                        Some(extract_ytdlp_error(&out.stderr))
                    } else {
                        None
                    };
                    (tracks, err)
                }
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            svc.provide(&query, source, tracks, error);
        })
    }

    async fn ytmusic_songs(&self, query: &str) -> (Vec<Track>, Option<String>) {
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260923.01.00",
                    "hl": "en",
                }
            },
            "query": query,
            // only songs
            "params": "EgWKAQIIAUICCAFqDBAOEAoQAxAEEAkQBQ==",
        });
        let resp = self
            .inner
            .http
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("Origin", "https://music.youtube.com")
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/140.0",
            )
            .json(&body)
            .send()
            .await;
        match resp {
            Ok(resp) => {
                let status_err = resp
                    .error_for_status_ref()
                    .err()
                    .map(|e| e.to_string());
                let root = resp.json::<Value>().await.unwrap_or(Value::Null);
                let tracks = parse_ytmusic_songs(&root);
                (tracks, status_err)
            }
            Err(e) => (Vec::new(), Some(e.to_string())),
        }
    }

    fn emit(&self, ev: SearchEvent) {
        let _ = self.inner.events.send(ev);
    }
}

fn parse_duration_hms(s: &str) -> Option<f64> {
    static TIME_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:(\d+):)?(\d+):(\d\d)$").unwrap());
    let cap = TIME_RE.captures(s)?;
    let h: i64 = cap
        .get(1)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    let m: i64 = cap[2].parse().ok()?;
    let sec: i64 = cap[3].parse().ok()?;
    Some((h * 3600 + m * 60 + sec) as f64)
}

fn upgrade_thumb_url(url: &str) -> String {
    static THUMB_SIZE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"=w\d+-h\d+.*$").unwrap());
    THUMB_SIZE_RE.replace(url, "=w544-h544-l90-rj").to_string()
}

fn parse_ytmusic_songs(root: &Value) -> Vec<Track> {
    let mut tracks = Vec::new();
    let Some(sections) = root
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
    else {
        return tracks;
    };

    for section in sections {
        let Some(contents) = section
            .pointer("/musicShelfRenderer/contents")
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        for item in contents {
            let Some(r) = item.get("musicResponsiveListItemRenderer") else {
                continue;
            };
            let id = r
                .pointer("/playlistItemData/videoId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let Some(columns) = r.get("flexColumns").and_then(|v| v.as_array()) else {
                continue;
            };
            if id.is_empty() || columns.len() < 2 {
                continue;
            }
            let col_text = |i: usize| -> String {
                columns[i]
                    .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(|v| v.as_array())
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|run| run.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default()
            };
            let mut t = Track {
                source: "ytmusic".to_string(),
                id: id.to_string(),
                title: col_text(0),
                ..Default::default()
            };
            let mut meta: Vec<String> = col_text(1).split(" • ").map(String::from).collect();
            if let Some(last) = meta.last()
                && let Some(dur) = parse_duration_hms(last)
            {
                t.duration = dur;
                meta.pop();
            }
            if !meta.is_empty() {
                t.artist = meta.remove(0);
            }
            if !meta.is_empty() {
                t.album = meta.remove(0);
            }
            if let Some(thumbs) = r
                .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                .and_then(|v| v.as_array())
                && let Some(url) = thumbs
                    .last()
                    .and_then(|th| th.get("url"))
                    .and_then(|u| u.as_str())
            {
                t.art = upgrade_thumb_url(url);
            }
            tracks.push(t);
        }
    }
    tracks
}

fn parse_ytmusic_radio(root: &Value, skip: &HashSet<String>) -> Vec<Track> {
    let mut tracks = Vec::new();
    let Some(items) = root
        .pointer(
            "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer/contents",
        )
        .and_then(|v| v.as_array())
    else {
        return tracks;
    };

    for item in items {
        let Some(r) = item.get("playlistPanelVideoRenderer") else {
            continue;
        };
        let id = r.get("videoId").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() || skip.contains(id) {
            continue;
        }
        let title = r
            .pointer("/title/runs/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut t = Track {
            source: "ytmusic".to_string(),
            id: id.to_string(),
            title,
            ..Default::default()
        };
        let mut artists = Vec::new();
        if let Some(runs) = r.pointer("/longBylineText/runs").and_then(|v| v.as_array()) {
            for run in runs {
                let page = run
                    .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if page == "MUSIC_PAGE_TYPE_ARTIST" {
                    if let Some(name) = run.get("text").and_then(|v| v.as_str()) {
                        artists.push(name.to_string());
                    }
                } else if page == "MUSIC_PAGE_TYPE_ALBUM"
                    && let Some(album) = run.get("text").and_then(|v| v.as_str())
                {
                    t.album = album.to_string();
                }
            }
            if artists.is_empty()
                && let Some(first) = runs
                    .first()
                    .and_then(|run| run.get("text"))
                    .and_then(|v| v.as_str())
            {
                artists.push(first.to_string());
            }
        }
        t.artist = artists.join(", ");
        if let Some(len_str) = r.pointer("/lengthText/runs/0/text").and_then(|v| v.as_str())
            && let Some(dur) = parse_duration_hms(len_str)
        {
            t.duration = dur;
        }
        if let Some(thumbs) = r.pointer("/thumbnail/thumbnails").and_then(|v| v.as_array())
            && let Some(url) = thumbs
                .last()
                .and_then(|th| th.get("url"))
                .and_then(|u| u.as_str())
        {
            t.art = upgrade_thumb_url(url);
        }
        tracks.push(t);
    }
    tracks
}

fn extract_ytdlp_error(stderr: &[u8]) -> String {
    crate::ytdlp::explain(&String::from_utf8_lossy(stderr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_connection_reads_plainly() {
        let e = short_error("ytmusic", "Search failed: error sending request for url (https://x)");
        assert_eq!(e, "Couldn't reach YT Music, check your connection");
        assert_eq!(short_error("youtube", "Video unavailable"), "Video unavailable");
    }

    #[test]
    fn test_parse_duration_and_thumb() {
        assert_eq!(parse_duration_hms("3:20"), Some(200.0));
        assert_eq!(parse_duration_hms("1:02:05"), Some(3725.0));
        assert_eq!(parse_duration_hms("bad"), None);
        assert_eq!(
            upgrade_thumb_url("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj"),
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
    }

    #[test]
    fn test_parse_ytmusic_songs_and_radio() {
        let search_json = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": {"videoId": "abcdefghijk"},
                                                    "flexColumns": [
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Blinding Lights"}]}}},
                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "The Weeknd • After Hours • 3:20"}]}}}
                                                    ],
                                                    "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                                                        {"url": "https://lh3.googleusercontent.com/x=w60-h60-l90-rj"}
                                                    ]}}}
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let songs = parse_ytmusic_songs(&search_json);
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].id, "abcdefghijk");
        assert_eq!(songs[0].title, "Blinding Lights");
        assert_eq!(songs[0].artist, "The Weeknd");
        assert_eq!(songs[0].album, "After Hours");
        assert_eq!(songs[0].duration, 200.0);
        assert!(songs[0].art.ends_with("=w544-h544-l90-rj"));

        let radio_json = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "musicQueueRenderer": {
                                            "content": {
                                                "playlistPanelRenderer": {
                                                    "contents": [
                                                        {"playlistPanelVideoRenderer": {"videoId": "skipme"}},
                                                        {"playlistPanelVideoRenderer": {
                                                            "videoId": "nextsong123",
                                                            "title": {"runs": [{"text": "Starboy"}]},
                                                            "longBylineText": {"runs": [
                                                                {"text": "The Weeknd", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                                {"text": " • "},
                                                                {"text": "Starboy", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ALBUM"}}}}}
                                                            ]},
                                                            "lengthText": {"runs": [{"text": "3:50"}]},
                                                            "thumbnail": {"thumbnails": [{"url": "https://lh3.googleusercontent.com/s=w120-h120"}]}
                                                        }}
                                                    ]
                                                }
                                            }
                                        }
                                    }
                                }
                            }]
                        }
                    }
                }
            }
        });
        let mut skip = HashSet::new();
        skip.insert("skipme".to_string());
        let radio = parse_ytmusic_radio(&radio_json, &skip);
        assert_eq!(radio.len(), 1);
        assert_eq!(radio[0].id, "nextsong123");
        assert_eq!(radio[0].artist, "The Weeknd");
        assert_eq!(radio[0].album, "Starboy");
        assert_eq!(radio[0].duration, 230.0);
    }

    #[test]
    fn test_run_local_and_provide() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (svc, _rx) = SearchService::channel(rt.handle().clone());
        let local = vec![Track {
            source: "local".into(),
            id: "/a.mp3".into(),
            title: "Hello".into(),
            ..Default::default()
        }];
        svc.run(
            "  hello   world ",
            &["local".into(), "spotify".into()],
            local,
            true,
        );
        let snap = svc.snapshot();
        assert_eq!(snap.query, "hello world");
        assert_eq!(snap.results["local"].len(), 1);
        assert_eq!(snap.pending, vec!["spotify".to_string()]);

        svc.provide("hello world", "spotify", vec![], Some("rate limit".into()));
        let snap = svc.snapshot();
        assert!(snap.pending.is_empty());
        assert_eq!(snap.errors.get("spotify").map(String::as_str), Some("rate limit"));
    }
}
