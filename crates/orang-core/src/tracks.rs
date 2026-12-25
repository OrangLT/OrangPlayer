use crate::paths;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
use url::Url;

/// the library saves this as json, so the field names have to stay
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub album_artist: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub genre: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub isrc: String,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub track_no: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub disc_no: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub year: i32,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub duration: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub art: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_path: String,
    #[serde(default, rename = "match", skip_serializing_if = "String::is_empty")]
    pub yt_match: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub mtime: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub album_from_folder: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub offline_match: bool,
    // only while running, not saved in the library
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub title_from_player: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote_failed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote_retried: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tagged: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub relay_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub relay_format: String,
    /// keeps fields this version doesnt know
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}

impl Track {
    pub fn is_empty(&self) -> bool {
        self.source.is_empty() && self.id.is_empty()
    }

    pub fn key(&self) -> String {
        if self.source.is_empty() && self.id.is_empty() {
            return String::new();
        }
        format!("{}:{}", self.source, self.id)
    }

    pub fn display_title(&self) -> String {
        if !self.title.is_empty() {
            self.title.clone()
        } else if !self.path.is_empty() {
            Path::new(&self.path)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Unknown".into())
        } else {
            "Unknown".into()
        }
    }

    pub fn display_artist(&self) -> &str {
        &self.artist
    }

    pub fn web_url(&self) -> String {
        match self.source.as_str() {
            "youtube" => format!("https://www.youtube.com/watch?v={}", self.id),
            "ytmusic" => format!("https://music.youtube.com/watch?v={}", self.id),
            "spotify" => format!("https://open.spotify.com/track/{}", self.id),
            "local" => String::new(),
            _ => self.url.clone(),
        }
    }

    pub fn strip_transient(&mut self) {
        self.position = None;
        self.title_from_player = false;
        self.remote_failed = false;
        self.remote_retried = false;
        self.tagged = false;
        self.relay_url.clear();
        self.relay_format.clear();
        for k in ["position", "titleFromPlayer", "liked", "remoteFailed", "remoteRetried", "tagged", "relayUrl", "relayFormat"] {
            self.extra.remove(k);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time: f64,
    pub text: String,
}

const AUDIO_SUFFIXES: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "wv", "ape", "aiff", "aif", "mka",
    "mpc", "tta", "dsf", "wma", "alac",
];

const VIDEO_SUFFIXES: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "wmv", "flv", "m4v", "ts", "m2ts", "mpg", "mpeg", "3gp",
    "ogv",
];

pub fn local_track(path: &Path) -> Track {
    let abs = fs_abs(path);
    let abs_str = abs.to_string_lossy().replace('\\', "/");
    let title = complete_base_name(&abs);
    Track {
        source: "local".into(),
        id: abs_str.clone(),
        path: abs_str,
        title,
        ..Default::default()
    }
}

fn fs_abs(path: &Path) -> PathBuf {
    if path.is_absolute() {
        clean_path(path)
    } else if let Ok(cwd) = std::env::current_dir() {
        clean_path(&cwd.join(path))
    } else {
        path.to_path_buf()
    }
}

fn clean_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn complete_base_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(idx) if idx > 0 => name[..idx].to_string(),
        _ => name,
    }
}

fn suffix_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_media_file(path: &str) -> bool {
    let ext = suffix_lower(path);
    AUDIO_SUFFIXES.contains(&ext.as_str()) || VIDEO_SUFFIXES.contains(&ext.as_str())
}

pub fn is_audio_file(path: &str) -> bool {
    let ext = suffix_lower(path);
    AUDIO_SUFFIXES.contains(&ext.as_str())
}

pub fn audio_source(t: &Track) -> bool {
    t.source == "ytmusic" || t.source == "soundcloud"
}

pub fn key(t: &Track) -> String {
    t.key()
}

pub fn playable(t: &Track) -> String {
    if !t.local_path.is_empty() && Path::new(&t.local_path).exists() {
        return t.local_path.clone();
    }
    match t.source.as_str() {
        "local" => t.path.clone(),
        "youtube" => format!("https://www.youtube.com/watch?v={}", t.id),
        "ytmusic" => format!("https://music.youtube.com/watch?v={}", t.id),
        "spotify" if !t.yt_match.is_empty() => {
            format!("https://www.youtube.com/watch?v={}", t.yt_match)
        }
        _ => t.url.clone(),
    }
}

pub fn from_url(raw: &str) -> Option<Track> {
    let mut text = raw.trim().to_string();
    if text.len() > 1
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        text = text[1..text.len() - 1].to_string();
    }
    if text.is_empty() {
        return None;
    }

    static SPOTIFY_URI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^spotify:track:([A-Za-z0-9]{22})$").unwrap());
    if let Some(cap) = SPOTIFY_URI.captures(&text) {
        return Some(Track {
            source: "spotify".into(),
            id: cap[1].to_string(),
            ..Default::default()
        });
    }

    if let Some(rest) = text.strip_prefix("~/") {
        text = paths::home_dir().join(rest).to_string_lossy().to_string();
    }
    let norm_sep = text.replace('\\', "/");
    if Path::new(&norm_sep).is_absolute() {
        return if Path::new(&text).exists() {
            Some(local_track(Path::new(&norm_sep)))
        } else {
            None
        };
    }

    let url = Url::parse(&text).ok()?;
    if url.scheme() == "file" {
        let lp = url.to_file_path().ok()?;
        return if lp.exists() {
            Some(local_track(&lp))
        } else {
            None
        };
    }
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }

    let raw_host = url.host_str().unwrap_or("");
    let host = raw_host
        .strip_prefix("www.")
        .or_else(|| raw_host.strip_prefix("m."))
        .unwrap_or(raw_host);

    let parts: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();

    if host == "youtube.com" || host == "music.youtube.com" || host == "youtu.be" {
        let mut id = url
            .query_pairs()
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        if host == "youtu.be" && !parts.is_empty() {
            id = parts[0].to_string();
        } else if parts.len() >= 2 && matches!(parts[0], "shorts" | "live" | "embed") {
            id = parts[1].to_string();
        }
        if id.is_empty() {
            return None;
        }
        return Some(Track {
            source: if host == "music.youtube.com" {
                "ytmusic".into()
            } else {
                "youtube".into()
            },
            id,
            ..Default::default()
        });
    }

    if host == "soundcloud.com" && parts.len() >= 2 {
        let mut clean = url.clone();
        clean.set_query(None);
        return Some(Track {
            source: "soundcloud".into(),
            id: url.path().to_string(),
            url: clean.to_string(),
            ..Default::default()
        });
    }

    if host == "open.spotify.com" {
        if let Some(pos) = parts.iter().position(|&p| p == "track") {
            if pos + 1 < parts.len() {
                return Some(Track {
                    source: "spotify".into(),
                    id: parts[pos + 1].to_string(),
                    ..Default::default()
                });
            }
        }
        return None;
    }

    let file_name = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or(&text)
        .to_string();
    Some(Track {
        source: "url".into(),
        id: text.clone(),
        url: text,
        title: file_name,
        ..Default::default()
    })
}

pub fn open(path_or_url: &str) -> Vec<Track> {
    let mut path = path_or_url.to_string();
    if path.starts_with("file://") {
        path = paths::from_file_url(&path);
    }
    if let Some(rest) = path.strip_prefix("~/") {
        path = paths::home_dir().join(rest).to_string_lossy().to_string();
    }
    let p = Path::new(&path);
    if p.is_dir() {
        let mut files = Vec::new();
        collect_media_files(p, &mut HashSet::new(), &mut files);
        files.sort_by_key(|a| a.to_string_lossy().to_lowercase());
        return files.iter().map(|f| local_track(f)).collect();
    }
    if p.is_file() && matches!(suffix_lower(&path).as_str(), "m3u" | "m3u8" | "pls") {
        if let Ok(content) = std::fs::read(p) {
            let base = p.parent().unwrap_or_else(|| Path::new("."));
            // only the right encoding names files that exist
            return decode_text(&content)
                .iter()
                .map(|text| parse_playlist(text, base))
                .reduce(|best, other| if other.len() > best.len() { other } else { best })
                .unwrap_or_default();
        }
        return Vec::new();
    }
    from_url(path_or_url).into_iter().collect()
}

fn collect_media_files(dir: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    // a link to a parent folder would go round forever
    if !seen.insert(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = entry.path();
        if p.is_dir() {
            collect_media_files(&p, seen, out);
        } else if p.is_file() && is_media_file(&p.to_string_lossy()) {
            out.push(p);
        }
    }
}

/// every way to read it, the likely one first
pub fn decode_text(data: &[u8]) -> Vec<String> {
    use encoding_rs::*;
    if let Some((encoding, bom)) = Encoding::for_bom(data) {
        return vec![encoding.decode_without_bom_handling(&data[bom..]).0.into_owned()];
    }
    if let Ok(text) = std::str::from_utf8(data) {
        return vec![text.to_string()];
    }
    let lang = ["LC_ALL", "LC_CTYPE", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_default();
    let own = match lang.get(..2).unwrap_or_default() {
        "lt" | "lv" | "et" => WINDOWS_1257,
        "pl" | "cs" | "sk" | "hu" | "sl" | "hr" | "ro" => WINDOWS_1250,
        "ru" | "uk" | "be" | "bg" | "sr" => WINDOWS_1251,
        "el" => WINDOWS_1253,
        "tr" => WINDOWS_1254,
        _ => WINDOWS_1252,
    };
    let rest = [WINDOWS_1252, WINDOWS_1257, WINDOWS_1250, WINDOWS_1251].into_iter().filter(|e| *e != own);
    std::iter::once(own).chain(rest).map(|e| e.decode_without_bom_handling(data).0.into_owned()).collect()
}

pub fn parse_playlist(text: &str, base_dir: &Path) -> Vec<Track> {
    static PLS_HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?im)^\s*\[playlist\]").unwrap());
    static PLS_FILE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^File\d+=(.*)$").unwrap());

    let mut out = Vec::new();
    let mut pending_title = String::new();
    let pls = PLS_HEADER.is_match(text);

    for raw_line in text.split('\n') {
        let mut line = raw_line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            pending_title = rest
                .split_once(',')
                .map(|(_, t)| t.trim().to_string())
                .unwrap_or_default();
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if pls {
            let Some(cap) = PLS_FILE.captures(&line) else {
                continue;
            };
            line = cap[1].trim().to_string();
        }
        let mut entry = line;
        let norm = entry.replace('\\', "/");
        if !entry.contains("://") && !Path::new(&norm).is_absolute() && !entry.starts_with('~') {
            entry = fs_abs(&base_dir.join(&entry)).to_string_lossy().to_string();
        }
        let Some(mut t) = from_url(&entry) else {
            continue;
        };
        if !pending_title.is_empty() {
            if let Some((artist, title)) = pending_title.split_once(" - ") {
                if !artist.is_empty() {
                    t.artist = artist.to_string();
                    t.title = title.to_string();
                } else {
                    t.title = pending_title.clone();
                }
            } else {
                t.title = pending_title.clone();
            }
            pending_title.clear();
        }
        out.push(t);
    }
    out
}

pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    static STAMP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[(\d+):(\d+(?:[.:]\d+)?)\]").unwrap());
    let mut lines: Vec<(f64, String)> = Vec::new();
    let mut timed = false;

    for raw in text.split('\n') {
        let line = raw.trim();
        let mut times = Vec::new();
        let mut end = 0usize;
        for cap in STAMP.captures_iter(line) {
            let m = cap.get(0).unwrap();
            if m.start() != end {
                break;
            }
            let min: f64 = cap[1].parse().unwrap_or(0.0);
            let sec_str = cap[2].replace(':', ".");
            let sec: f64 = sec_str.parse().unwrap_or(0.0);
            times.push(min * 60.0 + sec);
            end = m.end();
        }
        let rest = line[end..].trim().to_string();
        if times.is_empty() {
            if !rest.starts_with('[') {
                lines.push((-1.0, rest));
            }
            continue;
        }
        timed = true;
        for t in times {
            lines.push((t, rest.clone()));
        }
    }

    if timed {
        lines.retain(|(t, _)| *t >= 0.0);
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    } else {
        while lines.first().map(|l| l.1.is_empty()).unwrap_or(false) {
            lines.remove(0);
        }
    }
    lines
        .into_iter()
        .map(|(time, text)| LyricLine { time, text })
        .collect()
}

pub fn ytdlp() -> String {
    #[cfg(windows)]
    {
        let own = crate::ytdlp::own();
        let shipped = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("yt-dlp").join("yt-dlp.exe")))
            .unwrap_or_else(|| PathBuf::from("yt-dlp.exe"));
        if own.exists() {
            own.to_string_lossy().to_string()
        } else {
            shipped.to_string_lossy().to_string()
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let own = paths::data_dir().join("bin").join("yt-dlp");
        if let Ok(meta) = std::fs::metadata(&own) {
            if meta.is_file() && (meta.permissions().mode() & 0o111) != 0 {
                return own.to_string_lossy().to_string();
            }
        }
        "yt-dlp".to_string()
    }
}

pub fn simplify_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn from_ytdlp(e: &Map<String, Value>) -> Track {
    static TOPIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+-\s+Topic$").unwrap());
    let str_val = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let ie = e
        .get("ie_key")
        .or_else(|| e.get("extractor_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let url = e
        .get("webpage_url")
        .or_else(|| e.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let raw_artist = e
        .get("artist")
        .or_else(|| e.get("channel"))
        .or_else(|| e.get("uploader"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let artist = TOPIC.replace(raw_artist, "").to_string();
    let title = e
        .get("track")
        .or_else(|| e.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let duration = e.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let album = str_val("album");
    let desc_raw = simplify_whitespace(&str_val("description"));
    let description: String = desc_raw.chars().take(300).collect();

    let mut art = String::new();
    let mut best: i64 = -1;
    if let Some(thumbs) = e.get("thumbnails").and_then(|v| v.as_array()) {
        for v in thumbs {
            let w = v.get("width").and_then(|x| x.as_i64()).unwrap_or(0);
            let h = v.get("height").and_then(|x| x.as_i64()).unwrap_or(0);
            let pref = v.get("preference").and_then(|x| x.as_i64()).unwrap_or(0);
            let size = w * h + pref * 1_000_000;
            if size >= best {
                best = size;
                art = v
                    .get("url")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
            }
        }
    }

    let mut t = Track {
        title,
        artist,
        album,
        description,
        duration: if duration > 0.0 { duration } else { 0.0 },
        ..Default::default()
    };

    if ie.eq_ignore_ascii_case("Youtube") || ie.to_ascii_lowercase().starts_with("youtubetab") {
        let id = str_val("id");
        t.source = if url.contains("music.youtube.com") {
            "ytmusic".into()
        } else {
            "youtube".into()
        };
        t.art = if art.is_empty() {
            format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
        } else {
            art
        };
        t.id = id;
    } else if ie.eq_ignore_ascii_case("Soundcloud") {
        t.source = "soundcloud".into();
        t.id = str_val("id");
        t.url = if url.contains("soundcloud.com") && !url.contains("api.soundcloud.com") {
            url.to_string()
        } else {
            str_val("url")
        };
        t.art = art;
    } else {
        t.source = "url".into();
        t.id = url.to_string();
        t.url = url.to_string();
        t.art = art;
    }
    t
}

/// comes from other people in the room, so let only safe values through
pub fn shared(t: &Track) -> Option<Track> {
    static SPOTIFY_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9]{22}$").unwrap());
    static YOUTUBE_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap());
    static SC_PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^/[A-Za-z0-9_-]{1,100}/[A-Za-z0-9_-]{1,200}$").unwrap());
    static ISRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9]{12}$").unwrap());
    const ART_HOSTS: &[&str] = &[
        "scdn.co",
        "ytimg.com",
        "googleusercontent.com",
        "ggpht.com",
        "sndcdn.com",
    ];

    let mut out = Track::default();
    match t.source.as_str() {
        "spotify" if SPOTIFY_ID.is_match(&t.id) => {
            out.source = "spotify".into();
            out.id = t.id.clone();
            if YOUTUBE_ID.is_match(&t.yt_match) {
                out.yt_match = t.yt_match.clone();
            }
            if ISRC.is_match(&t.isrc) {
                out.isrc = t.isrc.clone();
            }
        }
        "youtube" | "ytmusic" if YOUTUBE_ID.is_match(&t.id) => {
            out.source = t.source.clone();
            out.id = t.id.clone();
        }
        "soundcloud" => {
            // Url::parse would resolve the dots and hide them
            if t.url.contains("..") {
                return None;
            }
            let u = Url::parse(&t.url).ok()?;
            if u.scheme() != "https"
                || u.host_str() != Some("soundcloud.com")
                || u.query().is_some()
                || u.fragment().is_some()
                || !SC_PATH.is_match(u.path())
            {
                return None;
            }
            out.source = "soundcloud".into();
            out.id = u.path().to_string();
            out.url = format!("https://soundcloud.com{}", u.path());
        }
        _ => return None,
    }

    let clip200 = |s: &str| simplify_whitespace(s).chars().take(200).collect::<String>();
    out.title = clip200(&t.title);
    out.artist = clip200(&t.artist);
    out.album = clip200(&t.album);
    if t.duration > 0.0 && t.duration < 86400.0 {
        out.duration = t.duration;
    }
    if t.art.len() < 500 {
        if let Ok(art) = Url::parse(&t.art) {
            if art.scheme() == "https" {
                if let Some(host) = art.host_str() {
                    if ART_HOSTS
                        .iter()
                        .any(|&h| host == h || host.ends_with(&format!(".{h}")))
                    {
                        out.art = art.to_string();
                    }
                }
            }
        }
    }
    Some(out)
}

pub fn container_format(h: &[u8]) -> &'static str {
    if h.starts_with(b"OggS") {
        return "ogg";
    }
    if h.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return "matroska";
    }
    if h.len() >= 8 && &h[4..8] == b"ftyp" {
        return "mp4";
    }
    if h.starts_with(b"fLaC") {
        return "flac";
    }
    if h.starts_with(b"RIFF") && h.len() >= 12 && &h[8..12] == b"WAVE" {
        return "wav";
    }
    if h.starts_with(b"ID3") {
        return "mp3";
    }
    if h.len() >= 2 && h[0] == 0xFF && (h[1] & 0xE0) == 0xE0 {
        return if (h[1] & 0x06) == 0 { "aac" } else { "mp3" };
    }
    ""
}

fn normalized(s: &str) -> String {
    static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)|\[[^\]]*\]").unwrap());
    static FEAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s(feat|ft)\..*$").unwrap());
    static NON_ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());

    let lower = s.to_lowercase();
    let step1 = PARENS.replace_all(&lower, "");
    let step2 = FEAT.replace(&step1, "");
    NON_ALNUM.replace_all(&step2, "").to_string()
}

pub fn duplicates(tracks: &[Track]) -> Vec<usize> {
    struct Seen {
        isrc: String,
        name: String,
        duration: f64,
    }
    let mut seen: Vec<Seen> = Vec::new();
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let name = format!("{}|{}", normalized(&t.artist), normalized(&t.title));
        let mut dup = false;
        for s in &seen {
            if !t.isrc.is_empty() && t.isrc == s.isrc {
                dup = true;
            } else if name == s.name && name.len() > 1 {
                dup = t.duration <= 0.0
                    || s.duration <= 0.0
                    || (t.duration - s.duration).abs() <= 3.0;
            }
            if dup {
                break;
            }
        }
        if dup {
            out.push(i);
        } else {
            seen.push(Seen {
                isrc: t.isrc.clone(),
                name,
                duration: t.duration,
            });
        }
    }
    out
}

fn words(s: &str) -> Vec<String> {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}").unwrap());
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());

    let kd: String = s.nfkd().collect::<String>().to_lowercase();
    let no_marks = MARK.replace_all(&kd, "");
    SPLIT
        .split(&no_marks)
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

pub fn best_match(song: &Track, candidates: &[Track], max_diff: f64) -> String {
    const VARIANTS: &[&str] = &[
        "live",
        "remix",
        "cover",
        "karaoke",
        "instrumental",
        "acoustic",
        "sped",
        "slowed",
        "nightcore",
        "reverb",
        "8d",
        "reverse",
        "mashup",
        "loop",
        "hour",
        "hours",
        "boosted",
        "demo",
        "unplugged",
    ];
    const NOISE: &[&str] = &[
        "official",
        "video",
        "audio",
        "music",
        "lyrics",
        "lyric",
        "hd",
        "4k",
        "mv",
        "visualizer",
        "visualiser",
        "topic",
        "remastered",
        "remaster",
        "version",
        "feat",
        "ft",
        "with",
        "explicit",
        "clean",
    ];
    static FEAT_PAREN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\((feat|ft|with)\.?\s[^)]*\)").unwrap());

    let core_raw = song.title.split(" - ").next().unwrap_or(&song.title);
    let core = FEAT_PAREN.replace_all(core_raw, "");
    let want = words(&core);
    if want.is_empty() {
        return String::new();
    }
    let full = words(&format!("{} {}", song.title, song.album));
    let first_artist = song.artist.split(", ").next().unwrap_or(&song.artist);
    let artist = words(first_artist).join("");
    let artist_words = words(&song.artist);
    let duration = song.duration;

    let mut best = String::new();
    let mut best_score = -1e9f64;

    for c in candidates {
        let have = words(&c.title);
        let by = words(&c.artist);
        let variant = VARIANTS
            .iter()
            .any(|&w| have.iter().any(|x| x == w) != full.iter().any(|x| x == w));
        let found = want
            .iter()
            .filter(|w| have.iter().any(|x| x == *w))
            .count() as f64;
        let diff = if duration > 0.0 && c.duration > 0.0 {
            (duration - c.duration).abs()
        } else {
            max_diff / 2.0
        };
        let mut combined = by.join("");
        combined.push_str(&have.join(""));
        let same_artist = artist.is_empty() || combined.contains(&artist);
        if variant || found / (want.len() as f64) < 0.7 || diff > max_diff || !same_artist {
            continue;
        }
        let extra = have
            .iter()
            .filter(|w| {
                !full.contains(w)
                    && !artist_words.contains(w)
                    && !by.contains(w)
                    && !NOISE.contains(&w.as_str())
            })
            .count() as f64;
        let score = 40.0 * found / (want.len() as f64) - diff - 3.0 * extra;
        if score > best_score {
            best_score = score;
            best = c.id.clone();
        }
    }
    best
}

pub fn captions_to_lrc(json3: &[u8]) -> String {
    static BRACKET_OR_NOTE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[[^\]]*\]|[♪♫]+").unwrap());

    let Ok(root) = serde_json::from_slice::<Value>(json3) else {
        return String::new();
    };
    let Some(events) = root.get("events").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    let mut lines = 0usize;
    for e in events {
        let mut text = String::new();
        if let Some(segs) = e.get("segs").and_then(|v| v.as_array()) {
            for s in segs {
                if let Some(u) = s.get("utf8").and_then(|v| v.as_str()) {
                    text.push_str(u);
                }
            }
        }
        let stripped = BRACKET_OR_NOTE.replace_all(&text, "");
        let cleaned = simplify_whitespace(&stripped);
        if cleaned.is_empty() {
            continue;
        }
        let ms = e.get("tStartMs").and_then(|v| v.as_i64()).unwrap_or(0);
        out.push_str(&format!(
            "[{:02}:{:02}.{:02}]{}\n",
            ms / 60000,
            (ms / 1000) % 60,
            (ms / 10) % 100,
            cleaned
        ));
        lines += 1;
    }
    if lines >= 5 {
        out
    } else {
        String::new()
    }
}

pub fn format_time(mut s: f64) -> String {
    if !s.is_finite() || s < 0.0 {
        s = 0.0;
    }
    let t = s as i64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

pub fn pretty_duration(s: f64) -> String {
    if s < 0.0 {
        return String::new();
    }
    let h = (s / 3600.0).floor() as i64;
    let m = ((s % 3600.0) / 60.0).round() as i64;
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

pub fn total_duration(tracks: &[Track]) -> f64 {
    let mut sum = 0.0;
    for t in tracks {
        if !(t.duration > 0.0) {
            return -1.0;
        }
        sum += t.duration;
    }
    sum
}

pub fn list_id(kind: &str, a: &str, b: &str) -> String {
    if b.is_empty() {
        format!("{kind}:{a}")
    } else {
        format!("{kind}:{a}|{b}")
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn folder_links_do_not_loop() {
        let dir = std::env::temp_dir().join(format!("orang_loop_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("in/a.mp3"), b"x").unwrap();
        std::os::unix::fs::symlink(&dir, dir.join("in/up")).unwrap();
        assert_eq!(open(&dir.to_string_lossy()).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stuck_program_is_stopped() {
        let start = std::time::Instant::now();
        let out = crate::proc::run_output(crate::proc::command("sleep").arg("30"), 1).await;
        assert!(out.is_err());
        assert!(start.elapsed().as_secs() < 10);
    }

    fn mk(artist: &str, title: &str, dur: f64, isrc: &str) -> Track {
        Track {
            artist: artist.into(),
            title: title.into(),
            duration: dur,
            isrc: isrc.into(),
            ..Default::default()
        }
    }

    fn song(id: &str, artist: &str, title: &str, dur: f64) -> Track {
        Track {
            id: id.into(),
            artist: artist.into(),
            title: title.into(),
            duration: dur,
            ..Default::default()
        }
    }

    #[test]
    fn port_tracks_test_urls_and_playable() {
        let yt = from_url("https://www.youtube.com/watch?v=A2VpR8HahKc&t=10").unwrap();
        assert_eq!(yt.source, "youtube");
        assert_eq!(yt.id, "A2VpR8HahKc");
        assert_eq!(
            from_url("https://youtu.be/A2VpR8HahKc").unwrap().id,
            "A2VpR8HahKc"
        );
        assert_eq!(
            from_url("https://youtube.com/shorts/abcdefghijk")
                .unwrap()
                .id,
            "abcdefghijk"
        );
        assert_eq!(
            from_url("https://music.youtube.com/watch?v=xyz")
                .unwrap()
                .source,
            "ytmusic"
        );
        assert_eq!(
            from_url("https://soundcloud.com/artist/song?in=x")
                .unwrap()
                .url,
            "https://soundcloud.com/artist/song"
        );
        assert_eq!(
            from_url("https://open.spotify.com/intl-lt/track/4uLU6hMCjMI75M1A2tKUQC?si=1")
                .unwrap()
                .id,
            "4uLU6hMCjMI75M1A2tKUQC"
        );
        assert_eq!(
            from_url("spotify:track:4uLU6hMCjMI75M1A2tKUQC")
                .unwrap()
                .source,
            "spotify"
        );
        assert_eq!(
            from_url("https://example.com/a.mp3").unwrap().source,
            "url"
        );
        assert!(from_url("/does/not/exist.mp3").is_none());
        assert!(from_url("hello").is_none());
        assert_eq!(playable(&yt), "https://www.youtube.com/watch?v=A2VpR8HahKc");
        assert!(playable(&Track {
            source: "spotify".into(),
            artist: "A".into(),
            title: "B".into(),
            ..Default::default()
        })
        .is_empty());
        assert_eq!(
            playable(&Track {
                source: "spotify".into(),
                yt_match: "A2VpR8HahKc".into(),
                ..Default::default()
            }),
            "https://www.youtube.com/watch?v=A2VpR8HahKc"
        );
    }

    #[test]
    fn port_tracks_test_playlists_and_lrc() {
        let dir = std::env::temp_dir().join(format!("orang_tracks_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let flac = dir.join("a.flac");
        std::fs::write(&flac, b"").unwrap();

        let pl = parse_playlist(
            "#EXTM3U\n#EXTINF:123,Artist - Song\na.flac\nmissing.mp3\nhttps://youtu.be/A2VpR8HahKc\n",
            &dir,
        );
        assert_eq!(pl.len(), 2);
        assert_eq!(pl[0].artist, "Artist");
        assert_eq!(pl[0].title, "Song");
        assert_eq!(pl[1].source, "youtube");

        let pls = parse_playlist("[playlist]\nFile1=a.flac\nTitle1=x\nNumberOfEntries=1\n", &dir);
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].path, flac.to_string_lossy());
        assert_eq!(open(&dir.to_string_lossy()).len(), 1);

        let _ = std::fs::remove_dir_all(&dir);

        let lrc = parse_lrc("[ar:Someone]\n[00:12.50]second\n[00:01.00][00:20.00]first and third\n\n");
        assert_eq!(lrc.len(), 3);
        assert_eq!(lrc[0].time, 1.0);
        assert_eq!(lrc[0].text, "first and third");
        assert_eq!(lrc[1].time, 12.5);
        let plain = parse_lrc("line one\nline two");
        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0].time, -1.0);
    }

    #[test]
    fn port_tracks_test_dupes_and_matching() {
        let dupes = vec![
            mk("Daft Punk", "One More Time", 320.0, ""),
            mk("daft punk", "One More Time (Official Video)", 322.0, ""),
            mk("Daft Punk", "One More Time", 480.0, ""),
            mk("Other", "Song", 200.0, "X1"),
            mk("Someone", "Else", 100.0, "X1"),
            mk("Daft Punk feat. Romanthony", "One More Time", 0.0, ""),
        ];
        assert_eq!(duplicates(&dupes), vec![1, 4, 5]);

        let lights = song("", "The Weeknd", "Blinding Lights", 200.04);
        assert_eq!(
            best_match(
                &lights,
                &[
                    song("live", "The Weeknd", "Blinding Lights (Live)", 230.0),
                    song("a", "The Weeknd", "Blinding Lights", 201.0),
                    song("cover", "Some Guy", "Blinding Lights", 200.0),
                ],
                10.0
            ),
            "a"
        );
        assert!(best_match(
            &lights,
            &[song("x", "Grandayy", "Lil Globglogabgalab", 43.0)],
            10.0
        )
        .is_empty());

        let rick = song("", "Rick Astley", "Never Gonna Give You Up", 213.5);
        assert_eq!(
            best_match(
                &rick,
                &[
                    song("sped", "x", "Never Gonna Give You Up (sped up)", 160.0),
                    song("mix", "Funky Disco Lounge", "#rickastley #80sdance", 2198.0),
                    song(
                        "v",
                        "Rick Astley",
                        "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)",
                        214.0
                    ),
                ],
                45.0
            ),
            "v"
        );

        let remix = song("", "Alesso, Sia", "Titanium (feat. Sia) - Alesso Remix", 300.0);
        assert_eq!(
            best_match(
                &remix,
                &[
                    song("orig", "David Guetta", "Titanium", 245.0),
                    song("r", "Alesso", "Titanium (Alesso Remix)", 301.0),
                ],
                10.0
            ),
            "r"
        );
        assert_eq!(
            best_match(
                &song("", "Queen", "Bohemian Rhapsody - Remastered 2011", 354.0),
                &[song("q", "Queen", "Bohemian Rhapsody", 355.0)],
                10.0
            ),
            "q"
        );
        assert_eq!(
            best_match(
                &song("", "YOASOBI", "夜に駆ける", 261.0),
                &[song(
                    "y",
                    "YOASOBI",
                    "YOASOBI「夜に駆ける」 Official Music Video",
                    262.0
                )],
                45.0
            ),
            "y"
        );

        let kino = vec![song("k", "Группа КИНО", "Звезда по имени Солнце", 226.0)];
        assert!(best_match(&song("", "Kino", "Звезда по имени Солнце", 225.7), &kino, 10.0).is_empty());
        assert_eq!(
            best_match(&song("", "", "Звезда по имени Солнце", 225.7), &kino, 10.0),
            "k"
        );
    }

    #[test]
    fn port_tracks_test_shared_container_captions_time() {
        let spot = shared(&Track {
            source: "spotify".into(),
            id: "4uLU6hMCjMI75M1A2tKUQC".into(),
            yt_match: "A2VpR8HahKc".into(),
            local_path: "/home/me/x.flac".into(),
            title: "Song".into(),
            art: "https://i.scdn.co/image/ab".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(spot.id, "4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(spot.yt_match, "A2VpR8HahKc");
        assert_eq!(spot.title, "Song");
        assert!(spot.local_path.is_empty());
        assert_eq!(spot.art, "https://i.scdn.co/image/ab");

        assert!(shared(&Track {
            source: "youtube".into(),
            id: "A2VpR8HahKc".into(),
            art: "https://evil.example/i.scdn.co.png".into(),
            ..Default::default()
        })
        .unwrap()
        .art
        .is_empty());
        assert!(shared(&Track {
            source: "youtube".into(),
            id: "A2VpR8HahKc".into(),
            art: "https://i.scdn.co.evil.example/a".into(),
            ..Default::default()
        })
        .unwrap()
        .art
        .is_empty());
        assert!(shared(&Track {
            source: "local".into(),
            id: "/etc/passwd".into(),
            path: "/etc/passwd".into(),
            ..Default::default()
        })
        .is_none());
        assert!(shared(&Track {
            source: "url".into(),
            id: "x".into(),
            url: "lavfi://sine".into(),
            ..Default::default()
        })
        .is_none());
        assert!(shared(&Track {
            source: "youtube".into(),
            id: "A2VpR8HahKc&list=x".into(),
            ..Default::default()
        })
        .is_none());
        assert!(shared(&Track {
            source: "spotify".into(),
            id: "4uLU6hMCjMI75M1A2tKUQC".into(),
            yt_match: "x,vf=evil".into(),
            ..Default::default()
        })
        .unwrap()
        .yt_match
        .is_empty());
        assert_eq!(
            shared(&Track {
                source: "soundcloud".into(),
                url: "https://soundcloud.com/artist/song".into(),
                ..Default::default()
            })
            .unwrap()
            .url,
            "https://soundcloud.com/artist/song"
        );
        assert!(shared(&Track {
            source: "soundcloud".into(),
            url: "https://soundcloud.com.evil/a/b".into(),
            ..Default::default()
        })
        .is_none());
        assert!(shared(&Track {
            source: "soundcloud".into(),
            url: "file:///etc/passwd".into(),
            ..Default::default()
        })
        .is_none());
        assert!(shared(&Track {
            source: "soundcloud".into(),
            url: "https://soundcloud.com/../../x/y".into(),
            ..Default::default()
        })
        .is_none());

        assert_eq!(container_format(b"OggS\0\x02"), "ogg");
        assert_eq!(container_format(b"\x1A\x45\xDF\xA3\x01"), "matroska");
        assert_eq!(container_format(b"\0\0\0\x20ftypM4A "), "mp4");
        assert_eq!(container_format(b"fLaC"), "flac");
        assert_eq!(container_format(b"ID3\x04"), "mp3");
        assert_eq!(container_format(b"\xFF\xFB\x90"), "mp3");
        assert_eq!(container_format(b"\xFF\xF1\x50"), "aac");
        assert!(container_format(b"#EXTM3U\nfile:///etc/passwd").is_empty());
        assert!(container_format(b"# mpv EDL v0\n/etc/passwd").is_empty());
        assert!(container_format(b"ffconcat version 1.0").is_empty());
        assert!(container_format(b"").is_empty());

        let caps = r#"{"events":[{"tStartMs":1360,"segs":[{"utf8":"[♪♪♪]"}]},{"tStartMs":18640,"segs":[{"utf8":"♪ We're no strangers to love ♪"}]},
        {"tStartMs":22640,"segs":[{"utf8":"♪ You know the rules\nand so do I ♪"}]},{"tStartMs":27040,"segs":[{"utf8":"a"}]},
        {"tStartMs":31120,"segs":[{"utf8":"b"}]},{"tStartMs":61120,"segs":[{"utf8":"c"}]}]}"#.as_bytes();
        let lrc_caps = captions_to_lrc(caps);
        assert!(lrc_caps
            .starts_with("[00:18.64]We're no strangers to love\n[00:22.64]You know the rules and so do I\n"));
        assert!(lrc_caps.contains("[01:01.12]c"));
        assert!(
            captions_to_lrc(br#"{"events":[{"tStartMs":0,"segs":[{"utf8":"[Music]"}]}]}"#)
                .is_empty()
        );

        assert_eq!(format_time(187.0), "3:07");
        assert_eq!(format_time(3725.0), "1:02:05");
    }

    #[test]
    fn playlists_in_an_old_text_encoding_open() {
        let file = std::env::temp_dir().join(format!("orang_m3u_{}.m3u", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"#EXTM3U\n#EXTINF:90,Caf\xe9 - Song\nhttps://example.com/a.mp3\n").unwrap();
        let found = open(&file.to_string_lossy());
        let _ = std::fs::remove_file(&file);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "https://example.com/a.mp3");
    }

    #[test]
    fn old_playlists_find_files_with_special_letters() {
        let dir = std::env::temp_dir().join(format!("orang_enc_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["\u{17d}alias.mp3", "Caf\u{e9}.mp3", "\u{41c}\u{438}\u{440}.mp3"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let utf16: Vec<u8> = "\u{feff}\u{17d}alias.mp3\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for (name, bytes) in [
            ("baltic", b"#EXTM3U\r\n\xdealias.mp3\r\n".as_slice()),
            ("western", b"Caf\xe9.mp3\n"),
            ("cyrillic", b"\xcc\xe8\xf0.mp3\n"),
            ("bom", b"\xef\xbb\xbfCaf\xc3\xa9.mp3\n"),
            ("utf16", &utf16),
        ] {
            let file = dir.join(format!("{name}.m3u"));
            std::fs::write(&file, bytes).unwrap();
            let found = open(&file.to_string_lossy());
            assert_eq!(found.len(), 1, "{name}");
            assert!(Path::new(&found[0].path).exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
