use crate::paths;
use crate::tracks::{self, Track};
use crate::ytdlp::Try;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const AUDIO_FORMATS: &[&str] = &["mp3", "flac", "m4a", "wav"];
const VIDEO_FORMATS: &[&str] = &["mp4", "mkv"];
// converting a long video says nothing for a while
const SILENCE: Duration = if cfg!(test) { Duration::from_secs(2) } else { Duration::from_secs(900) };

pub type TagWriter = Arc<dyn Fn(&str, &Track, &[u8], &str) + Send + Sync>;
pub type LocalCopyLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadItem {
    pub key: String,
    pub track: Track,
    pub state: String,
    pub error: String,
    pub path: String,
    pub video: bool,
    pub progress: f64,
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    ItemsChanged,
    NeedsMatch {
        key: String,
        track: Track,
    },
    Completed {
        key: String,
        track: Track,
        path: String,
        cover: Vec<u8>,
        cover_mime: String,
    },
    RemovedCopy {
        key: String,
    },
}

struct Entry {
    item: DownloadItem,
    task: Option<JoinHandle<()>>,
}

struct State {
    items: Vec<Entry>,
    folder: String,
    audio_format: String,
    video_format: String,
    auto_liked: bool,
    tag_writer: Option<TagWriter>,
    local_copy_lookup: Option<LocalCopyLookup>,
}

struct Inner {
    rt: Handle,
    http: reqwest::Client,
    events: mpsc::UnboundedSender<DownloadEvent>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct DownloadsService {
    inner: Arc<Inner>,
}

impl DownloadsService {
    pub fn new(
        rt: Handle,
        events: mpsc::UnboundedSender<DownloadEvent>,
        folder: String,
        audio_format: String,
        video_format: String,
    ) -> Self {
        let audio = if AUDIO_FORMATS.contains(&audio_format.as_str()) {
            audio_format
        } else {
            "mp3".to_string()
        };
        let video = if VIDEO_FORMATS.contains(&video_format.as_str()) {
            video_format
        } else {
            "mp4".to_string()
        };
        Self {
            inner: Arc::new(Inner {
                rt,
                http: reqwest::Client::new(),
                events,
                state: Mutex::new(State {
                    items: Vec::new(),
                    folder,
                    audio_format: audio,
                    video_format: video,
                    auto_liked: false,
                    tag_writer: None,
                    local_copy_lookup: None,
                }),
            }),
        }
    }

    pub fn channel(
        rt: Handle,
        folder: String,
        audio_format: String,
        video_format: String,
    ) -> (Self, mpsc::UnboundedReceiver<DownloadEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx, folder, audio_format, video_format), rx)
    }

    pub fn set_tag_writer(&self, writer: TagWriter) {
        self.inner.state.lock().unwrap().tag_writer = Some(writer);
    }

    pub fn set_local_copy_lookup(&self, lookup: LocalCopyLookup) {
        self.inner.state.lock().unwrap().local_copy_lookup = Some(lookup);
    }

    pub fn folder(&self) -> String {
        self.inner.state.lock().unwrap().folder.clone()
    }

    pub fn set_folder(&self, path_or_url: &str) -> bool {
        let path = if path_or_url.starts_with("file:") {
            paths::from_file_url(path_or_url)
        } else {
            path_or_url.to_string()
        };
        let mut st = self.inner.state.lock().unwrap();
        if path.is_empty() || path == st.folder {
            return false;
        }
        st.folder = path;
        true
    }

    pub fn auto_liked(&self) -> bool {
        self.inner.state.lock().unwrap().auto_liked
    }

    pub fn set_auto_liked(&self, on: bool) -> bool {
        let mut st = self.inner.state.lock().unwrap();
        if st.auto_liked == on {
            return false;
        }
        st.auto_liked = on;
        true
    }

    pub fn audio_format(&self) -> String {
        self.inner.state.lock().unwrap().audio_format.clone()
    }

    pub fn set_audio_format(&self, format: &str) -> bool {
        let mut st = self.inner.state.lock().unwrap();
        if format == st.audio_format || !AUDIO_FORMATS.contains(&format) {
            return false;
        }
        st.audio_format = format.to_string();
        true
    }

    pub fn video_format(&self) -> String {
        self.inner.state.lock().unwrap().video_format.clone()
    }

    pub fn set_video_format(&self, format: &str) -> bool {
        let mut st = self.inner.state.lock().unwrap();
        if format == st.video_format || !VIDEO_FORMATS.contains(&format) {
            return false;
        }
        st.video_format = format.to_string();
        true
    }

    pub fn items(&self) -> Vec<DownloadItem> {
        self.inner
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .map(|e| e.item.clone())
            .collect()
    }

    pub fn active(&self) -> usize {
        self.inner
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .filter(|e| e.item.state == "queued" || e.item.state == "downloading")
            .count()
    }

    pub fn can_download(&self, track: &Track) -> bool {
        !download_source(track).is_empty()
    }

    pub fn state(&self, key: &str) -> String {
        let lookup = {
            let st = self.inner.state.lock().unwrap();
            if let Some(e) = st.items.iter().find(|e| e.item.key == key) {
                return e.item.state.clone();
            }
            st.local_copy_lookup.clone()
        };
        if let Some(f) = lookup
            && f(key).is_some_and(|p| !p.is_empty())
        {
            return "done".to_string();
        }
        String::new()
    }

    pub fn add(&self, track: Track, video: bool) {
        let key = track.key();
        if !self.can_download(&track) {
            return;
        }
        let lookup = self.inner.state.lock().unwrap().local_copy_lookup.clone();
        if let Some(f) = lookup
            && f(&key).is_some_and(|p| !p.is_empty())
        {
            return;
        }

        {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(pos) = st.items.iter().position(|e| e.item.key == key) {
                if st.items[pos].item.state != "failed" {
                    return;
                }
                st.items.remove(pos);
            }
            let item = DownloadItem {
                key,
                video: video && track.source == "youtube",
                track,
                state: "queued".to_string(),
                error: String::new(),
                path: String::new(),
                progress: 0.0,
            };
            st.items.push(Entry { item, task: None });
        }
        self.emit(DownloadEvent::ItemsChanged);
        self.pump();
    }

    pub fn add_all(&self, tracks: Vec<Track>) {
        for t in tracks {
            self.add(t, false);
        }
    }

    pub fn provide_match(&self, key: &str, video_id: Option<String>) {
        let id = video_id.unwrap_or_default();
        if id.is_empty() {
            {
                let mut st = self.inner.state.lock().unwrap();
                let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) else {
                    return;
                };
                e.item.error = "No matching song on YouTube".to_string();
                e.item.state = "failed".to_string();
            }
            self.emit(DownloadEvent::ItemsChanged);
            self.pump();
            return;
        }

        let start_info = {
            let mut st = self.inner.state.lock().unwrap();
            let folder = st.folder.clone();
            let audio_format = st.audio_format.clone();
            let video_format = st.video_format.clone();
            let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) else {
                return;
            };
            e.item.track.yt_match = id;
            (
                e.item.key.clone(),
                e.item.track.clone(),
                e.item.video,
                folder,
                audio_format,
                video_format,
            )
        };
        self.spawn_download(
            start_info.0,
            start_info.1,
            start_info.2,
            start_info.3,
            start_info.4,
            start_info.5,
        );
    }

    pub fn cancel(&self, key: &str) {
        {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(pos) = st.items.iter().position(|e| e.item.key == key) {
                let mut entry = st.items.remove(pos);
                if let Some(h) = entry.task.take() {
                    h.abort();
                }
            }
        }
        self.emit(DownloadEvent::ItemsChanged);
        self.pump();
    }

    pub fn clear_finished(&self) {
        {
            let mut st = self.inner.state.lock().unwrap();
            st.items
                .retain(|e| e.item.state != "done" && e.item.state != "failed");
        }
        self.emit(DownloadEvent::ItemsChanged);
    }

    pub fn remove_copy(&self, track: &Track) {
        let key = track.key();
        let existing_path = {
            let lookup = self.inner.state.lock().unwrap().local_copy_lookup.clone();
            lookup
                .and_then(|f| f(&key))
                .filter(|p| !p.is_empty())
                .or_else(|| (!track.local_path.is_empty()).then(|| track.local_path.clone()))
        };
        if let Some(path) = existing_path {
            let _ = std::fs::remove_file(&path);
        }
        {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(pos) = st.items.iter().position(|e| e.item.key == key) {
                let mut entry = st.items.remove(pos);
                if let Some(h) = entry.task.take() {
                    h.abort();
                }
            }
        }
        self.emit(DownloadEvent::RemovedCopy { key });
        self.emit(DownloadEvent::ItemsChanged);
    }

    fn pump(&self) {
        let mut to_match: Vec<(String, Track)> = Vec::new();
        let mut to_spawn: Vec<(String, Track, bool, String, String, String)> = Vec::new();

        {
            let mut st = self.inner.state.lock().unwrap();
            let mut running = st
                .items
                .iter()
                .filter(|e| e.item.state == "downloading")
                .count();
            let folder = st.folder.clone();
            let audio_format = st.audio_format.clone();
            let video_format = st.video_format.clone();

            for e in &mut st.items {
                if running >= 2 {
                    break;
                }
                if e.item.state == "queued" {
                    e.item.state = "downloading".to_string();
                    e.item.progress = 0.0;
                    running += 1;
                    if e.item.track.source == "spotify" && e.item.track.yt_match.is_empty() {
                        to_match.push((e.item.key.clone(), e.item.track.clone()));
                    } else {
                        to_spawn.push((
                            e.item.key.clone(),
                            e.item.track.clone(),
                            e.item.video,
                            folder.clone(),
                            audio_format.clone(),
                            video_format.clone(),
                        ));
                    }
                }
            }
        }

        if !to_match.is_empty() || !to_spawn.is_empty() {
            self.emit(DownloadEvent::ItemsChanged);
        }
        for (key, track) in to_match {
            self.emit(DownloadEvent::NeedsMatch { key, track });
        }
        for (key, track, video, folder, audio_format, video_format) in to_spawn {
            self.spawn_download(key, track, video, folder, audio_format, video_format);
        }
    }

    fn spawn_download(
        &self,
        key: String,
        track: Track,
        video: bool,
        folder: String,
        audio_format: String,
        video_format: String,
    ) {
        let artist = sanitize_filename(&track.artist, "Unknown artist");
        let title = sanitize_filename(&track.title, &track.id);
        let _ = std::fs::create_dir_all(&folder);

        let output_tpl = format!("{artist}/{artist} - {title}.%(ext)s");

        let mut args: Vec<String> = vec![
            "--no-playlist".into(),
            "--newline".into(),
            "--no-warnings".into(),
            "--progress".into(),
            "--no-mtime".into(),
            "--progress-template".into(),
            // yt-dlp takes the first "download:" for itself
            "download:download:%(progress._percent_str)s".into(),
            "--print".into(),
            "after_move:filepath".into(),
            // a cancelled one leaves nothing half done between the songs
            "-P".into(),
            format!("temp:{}", paths::download_temp_dir().display()),
            "-P".into(),
            format!("home:{folder}"),
            "-o".into(),
            output_tpl,
        ];
        if video {
            args.extend([
                "-f".into(),
                "bv*[height<=1080]+ba/b".into(),
                "--merge-output-format".into(),
                video_format.clone(),
            ]);
            // other codecs in an mp4 trip up older players
            if video_format == "mp4" {
                args.extend(["-S".into(), "vcodec:h264,acodec:aac".into()]);
            }
        } else {
            let fmt = if audio_format == "m4a" {
                "bestaudio[ext=m4a]/bestaudio/best"
            } else {
                "bestaudio/best"
            };
            args.extend([
                "-f".into(),
                fmt.into(),
                "-x".into(),
                "--audio-format".into(),
                audio_format,
                "--audio-quality".into(),
                "0".into(),
            ]);
            if track.source != "soundcloud" && track.source != "url" {
                args.extend(["--sponsorblock-remove".into(), "music_offtopic".into()]);
            }
        }
        args.push("--".into());
        args.push(download_source(&track));

        let svc = self.clone();
        let k = key.clone();
        let handle = self.inner.rt.spawn(async move {
            let mut now = Try::Fast;
            loop {
                let child = crate::proc::command(tracks::ytdlp())
                    .args(&args)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn();

                let mut child = match child {
                    Ok(c) => c,
                    Err(e) => {
                        svc.mark_failed(&k, format!("Failed to start yt-dlp: {e}"));
                        return;
                    }
                };

                #[cfg(windows)]
                let _tree = crate::win::tree(child.raw_handle());

                let stdout = child.stdout.take();
                let mut stderr = child.stderr.take();
                let stderr_task = tokio::spawn(async move {
                    let mut buf = Vec::new();
                    if let Some(ref mut err) = stderr {
                        let _ = err.read_to_end(&mut buf).await;
                    }
                    buf
                });

                if let Some(out) = stdout {
                    let mut lines = BufReader::new(out).lines();
                    loop {
                        let raw_line = match tokio::time::timeout(SILENCE, lines.next_line()).await {
                            Ok(Ok(Some(l))) => l,
                            Ok(_) => break,
                            Err(_) => {
                                let _ = child.kill().await;
                                svc.finish_download(&k, -1, "The download got stuck. Try again".into()).await;
                                return;
                            }
                        };
                        let line = raw_line.trim();
                        if let Some(pct) = parse_progress(line) {
                            let changed = {
                                let mut st = svc.inner.state.lock().unwrap();
                                if let Some(e) = st.items.iter_mut().find(|e| e.item.key == k) {
                                    e.item.progress = pct;
                                    true
                                } else {
                                    false
                                }
                            };
                            if changed {
                                svc.emit(DownloadEvent::ItemsChanged);
                            }
                        } else {
                            let normalized = line.replace('\\', "/");
                            if Path::new(&normalized).is_absolute() {
                                let changed = {
                                    let mut st = svc.inner.state.lock().unwrap();
                                    if let Some(e) = st.items.iter_mut().find(|e| e.item.key == k) {
                                        e.item.path = normalized;
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if changed {
                                    svc.emit(DownloadEvent::ItemsChanged);
                                }
                            }
                        }
                    }
                }

                let status = child.wait().await;
                let stderr_bytes = stderr_task.await.unwrap_or_default();
                let last_err = String::from_utf8_lossy(&stderr_bytes)
                    .trim()
                    .rsplit('\n')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();

                let exit_code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                let link = args.last().map(String::as_str).unwrap_or_default();
                if exit_code != 0 && let Some(next) = crate::ytdlp::next_try(now, link, &last_err) {
                    now = next;
                    if now == Try::Unlock {
                        crate::ytdlp::unlock(&mut args);
                    }
                    continue;
                }
                svc.finish_download(&k, exit_code, last_err).await;
                return;
            }
        });

        let mut st = self.inner.state.lock().unwrap();
        if let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) {
            e.task = Some(handle);
        } else {
            handle.abort();
        }
    }

    async fn finish_download(&self, key: &str, exit_code: i32, stderr_line: String) {
        let info = {
            let mut st = self.inner.state.lock().unwrap();
            let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) else {
                return;
            };
            if !stderr_line.is_empty() {
                if exit_code != 0 && crate::ytdlp::looks_outdated(&stderr_line) {
                    crate::ytdlp::repair(&self.inner.rt);
                }
                e.item.error = crate::ytdlp::explain(&stderr_line);
            }
            if exit_code != 0 || e.item.path.is_empty() || !Path::new(&e.item.path).exists() {
                e.item.state = "failed".to_string();
                if e.item.error.is_empty() {
                    e.item.error = format!("yt-dlp stopped with code {exit_code}");
                }
                None
            } else {
                Some((
                    e.item.track.clone(),
                    e.item.path.clone(),
                    e.item.video,
                    st.tag_writer.clone(),
                ))
            }
        };

        let Some((mut track, path, video, tag_writer)) = info else {
            self.emit(DownloadEvent::ItemsChanged);
            self.pump();
            return;
        };

        let mut cover = Vec::new();
        let mut cover_mime = String::new();
        if !video {
            let art = track.art.clone();
            if art.starts_with("http") {
                if let Ok(resp) = self.inner.http.get(&art).timeout(Duration::from_secs(30)).send().await
                    && resp.status().is_success()
                {
                    let mime = resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    if mime.starts_with("image/") {
                        cover_mime = mime;
                    }
                    if let Ok(bytes) = resp.bytes().await {
                        cover = bytes.to_vec();
                    }
                }
            } else if art.starts_with("file:") {
                let local = paths::from_file_url(&art);
                if let Ok(bytes) = tokio::fs::read(&local).await {
                    cover = bytes;
                    cover_mime = if art.ends_with(".png") {
                        "image/png".to_string()
                    } else {
                        "image/jpeg".to_string()
                    };
                }
            }

            if let Some(writer) = tag_writer {
                let p = path.clone();
                let t = track.clone();
                let c = cover.clone();
                let m = cover_mime.clone();
                let _ = tokio::task::spawn_blocking(move || writer(&p, &t, &c, &m)).await;
            }
        }

        if track.source == "spotify" {
            track.offline_match = true;
        }

        let still_present = {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) {
                e.item.track = track.clone();
                e.item.state = "done".to_string();
                e.item.progress = 1.0;
                e.task = None;
                true
            } else {
                false
            }
        };

        if still_present {
            self.emit(DownloadEvent::Completed {
                key: key.to_string(),
                track,
                path,
                cover,
                cover_mime,
            });
            self.emit(DownloadEvent::ItemsChanged);
            self.pump();
        }
    }

    fn mark_failed(&self, key: &str, err: String) {
        {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(e) = st.items.iter_mut().find(|e| e.item.key == key) {
                e.item.state = "failed".to_string();
                e.item.error = err;
                e.task = None;
            }
        }
        self.emit(DownloadEvent::ItemsChanged);
        self.pump();
    }

    fn emit(&self, ev: DownloadEvent) {
        let _ = self.inner.events.send(ev);
    }
}

pub fn download_source(t: &Track) -> String {
    match t.source.as_str() {
        "youtube" | "ytmusic" => format!("https://www.youtube.com/watch?v={}", t.id),
        "soundcloud" | "url" => t.url.clone(),
        "spotify" => format!("https://www.youtube.com/watch?v={}", t.yt_match),
        _ => String::new(),
    }
}

pub fn sanitize_filename(raw: &str, fallback: &str) -> String {
    static BAD_CHARS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[/\\:*?"<>|\x00-\x1f]"#).unwrap());
    let replaced = BAD_CHARS.replace_all(raw, "_");
    let mut s: String = tracks::simplify_whitespace(&replaced)
        .chars()
        .take(120)
        .collect();
    if s.is_empty() || s.starts_with('.') {
        s = fallback.to_string();
    }
    s.replace('%', "%%")
}

pub fn parse_progress(line: &str) -> Option<f64> {
    let rest = line.strip_prefix("download:")?;
    let cleaned = rest.replace('%', "");
    let pct: f64 = cleaned.trim().parse().ok()?;
    if pct.is_finite() {
        Some((pct / 100.0).clamp(0.0, 1.0))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_and_progress() {
        assert_eq!(sanitize_filename("AC/DC: 100% *Live*", "fb"), "AC_DC_ 100%% _Live_");
        assert_eq!(sanitize_filename("..hidden", "Unknown artist"), "Unknown artist");
        assert_eq!(sanitize_filename("   ", "id123"), "id123");
        assert_eq!(parse_progress("download: 42.5%"), Some(0.425));
        assert_eq!(parse_progress("download:100%"), Some(1.0));
        assert_eq!(parse_progress("/tmp/song.mp3"), None);
    }

    #[cfg(unix)]
    #[test]
    fn progress_moves_links_stay_links_and_stuck_ones_end() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("orang_dl_{}", uuid::Uuid::new_v4()));
        let _guard = paths::lock_test_root(root.clone());
        let bin = paths::data_dir().join("bin/yt-dlp");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        // takes the first prefix off the template like yt-dlp does
        let script = r#"#!/bin/sh
while [ "$1" != "--" ]; do
    [ "$1" = "--progress-template" ] && t="${2#download:}"
    case "$1 $2" in "-P home:"*) h="${2#home:}";; esac
    [ "$1" = "-o" ] && o="$h/$2"
    shift
done
case "$2" in *stuck*) exec sleep 60;; esac
echo "$t" | sed 's/%(progress._percent_str)s/ 42.0%/'
sleep 0.3
f=$(echo "$o" | sed 's/%(ext)s/mp3/')
mkdir -p "$(dirname "$f")"; : > "$f"; echo "$f"
"#;
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let folder = root.join("music").to_string_lossy().to_string();
        let (svc, _rx) = DownloadsService::channel(rt.handle().clone(), folder, "mp3".into(), "mp4".into());
        let song = |id: &str| Track { source: "url".into(), id: id.into(), url: id.into(), title: "T".into(), artist: "A".into(), ..Default::default() };
        let (good, stuck) = (song("-odd"), song("https://a.b/stuck"));
        svc.add(good.clone(), false);
        svc.add(stuck.clone(), false);
        let mut seen = 0.0f64;
        for _ in 0..500 {
            seen = svc.items().iter().filter(|i| i.key == good.key()).map(|i| i.progress).fold(seen, f64::max);
            if svc.active() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(svc.state(&good.key()), "done");
        assert!(seen >= 0.42);
        assert_eq!(svc.state(&stuck.key()), "failed");
        drop(rt);
        drop(_guard);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_download_source_and_spotify_needs_match() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (svc, mut rx) = DownloadsService::channel(
            rt.handle().clone(),
            "/tmp/orang-dl-test".into(),
            "flac".into(),
            "mkv".into(),
        );
        assert_eq!(svc.audio_format(), "flac");
        assert_eq!(svc.video_format(), "mkv");
        assert!(!svc.set_audio_format("ogg"));
        assert!(svc.set_audio_format("mp3"));

        let sp = Track {
            source: "spotify".into(),
            id: "4uLU6hMCjMI75M1A2tKUQC".into(),
            title: "Never Gonna Give You Up".into(),
            artist: "Rick Astley".into(),
            ..Default::default()
        };
        assert!(svc.can_download(&sp));
        assert!(!svc.can_download(&Track {
            source: "local".into(),
            id: "/a.mp3".into(),
            ..Default::default()
        }));

        svc.add(sp.clone(), false);
        assert_eq!(svc.active(), 1);
        assert_eq!(svc.state(&sp.key()), "downloading");

        let mut got_needs_match = false;
        while let Ok(ev) = rx.try_recv() {
            if let DownloadEvent::NeedsMatch { key, .. } = ev {
                assert_eq!(key, sp.key());
                got_needs_match = true;
            }
        }
        assert!(got_needs_match);

        svc.provide_match(&sp.key(), None);
        assert_eq!(svc.state(&sp.key()), "failed");
        assert_eq!(svc.active(), 0);
        svc.clear_finished();
        assert!(svc.items().is_empty());
    }
}
