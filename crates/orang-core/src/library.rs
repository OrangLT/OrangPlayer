use crate::paths;
use crate::settings::IniStore;
use crate::tracks::{self, Track};
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, ImageReader};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

const KEPT: &str = "(in_library = 1 OR liked_at IS NOT NULL OR json_extract(data, '$.localPath') IS NOT NULL OR key IN (SELECT track_key FROM history))";
const LOCAL_ORDER: &str = " ORDER BY COALESCE(NULLIF(album_artist, ''), artist) COLLATE NOCASE, album COLLATE NOCASE, disc_no, track_no, title COLLATE NOCASE";

const FOLDER_COVERS: &[&str] = &[
    "cover.jpg",
    "folder.jpg",
    "front.jpg",
    "cover.png",
    "folder.png",
    "AlbumArt.jpg",
    "Cover.jpg",
    "Folder.jpg",
];

const TRANSIENT_KEYS: &[&str] = &[
    "position",
    "titleFromPlayer",
    "liked",
    "remoteFailed",
    "remoteRetried",
    "tagged",
    "relayUrl",
    "relayFormat",
];

#[derive(Debug, Clone)]
pub enum LibraryEvent {
    FoldersChanged,
    ScanningChanged,
    PlaylistsChanged,
    Changed,
    LikesChanged,
    HistoryChanged,
    ListsChanged,
    LikeToggled { track: Track, liked: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    pub id: i64,
    pub name: String,
    pub pinned: bool,
    pub count: i64,
    pub duration: f64,
    pub covers: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub album: String,
    pub artist: String,
    pub count: i64,
    pub art: String,
    pub year: i32,
    pub duration: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummary {
    pub artist: String,
    pub count: i64,
    pub art: String,
    pub albums: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedLyrics {
    pub body: String,
    pub synced: bool,
    pub source: String,
}

struct WatcherState {
    watcher: RecommendedWatcher,
    watched_dirs: Vec<PathBuf>,
    _debounce_tx: mpsc::Sender<()>,
}

struct LibraryInner {
    db: Mutex<Connection>,
    art_cache_dir: PathBuf,
    list_covers_dir: PathBuf,
    settings_path: Option<PathBuf>,
    download_folder: Mutex<PathBuf>,
    folders: Mutex<Vec<String>>,
    scanning: AtomicBool,
    rescan_queued: AtomicBool,
    playlists: Mutex<Vec<PlaylistInfo>>,
    liked: Mutex<HashSet<String>>,
    list_images: Mutex<HashMap<String, String>>,
    list_orders: Mutex<HashMap<String, Vec<String>>>,
    revision: AtomicI32,
    likes_revision: AtomicI32,
    history_revision: AtomicI32,
    lists_revision: AtomicI32,
    watcher: Mutex<Option<WatcherState>>,
    events: broadcast::Sender<LibraryEvent>,
}

#[derive(Clone)]
pub struct Library {
    inner: Arc<LibraryInner>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("folders", &self.folders())
            .field("scanning", &self.scanning())
            .field("revision", &self.revision())
            .finish()
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn file_mtime_secs(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn clean_path_str(raw: &str) -> String {
    let local = paths::from_file_url(raw);
    if local.is_empty() {
        return String::new();
    }
    let p = Path::new(&local);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().replace('\\', "/")
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into()),
        uuid::Uuid::new_v4()
    );
    let tmp = path.with_file_name(tmp_name);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// the qt version saved it as a blob, reading a String would fail
fn json_text(row: &rusqlite::Row, column: usize) -> rusqlite::Result<String> {
    Ok(String::from_utf8_lossy(row.get_ref(column)?.as_bytes()?).into_owned())
}

fn parse_track_json(json: &str) -> Option<Track> {
    serde_json::from_str::<Track>(json).ok()
}

fn value_as_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn opt_str(s: &str) -> Option<&str> {
    if s.is_empty() { None } else { Some(s) }
}

fn opt_i32(v: i32) -> Option<i32> {
    if v == 0 { None } else { Some(v) }
}

fn opt_f64(v: f64) -> Option<f64> {
    if v == 0.0 { None } else { Some(v) }
}

fn parse_leading_int(s: &str) -> i32 {
    s.split('/')
        .next()
        .unwrap_or("")
        .trim()
        .parse::<i32>()
        .unwrap_or(0)
}

fn parse_year_prefix(s: &str) -> i32 {
    let prefix: String = s.trim().chars().take(4).collect();
    prefix.parse::<i32>().unwrap_or(0)
}

/// keeps the damaged one next to a new one, else the app never starts
fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    let open = || -> rusqlite::Result<Connection> {
        let conn = Connection::open(path)?;
        init_schema(&conn)?;
        Ok(conn)
    };
    open().or_else(|e| {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        if !matches!(e.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)) {
            return Err(e);
        }
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        for end in ["", "-wal", "-shm"] {
            let name = |mid: String| PathBuf::from(format!("{}{mid}{end}", path.display()));
            let _ = fs::rename(name(String::new()), name(format!(".broken-{stamp}")));
        }
        eprintln!("library.db is damaged, kept as library.db.broken-{stamp}");
        open()
    })
}

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        r#"
        PRAGMA journal_mode=WAL;
        PRAGMA synchronous=NORMAL;
        CREATE TABLE IF NOT EXISTS tracks(
            key TEXT PRIMARY KEY, source TEXT, title TEXT, artist TEXT, album TEXT, album_artist TEXT,
            track_no INT, disc_no INT, year INT, duration REAL, path TEXT, art TEXT, mtime INT,
            in_library INT DEFAULT 0, added_at INT, liked_at INT, data TEXT);
        CREATE INDEX IF NOT EXISTS tracks_lib ON tracks(in_library, album_artist, album);
        CREATE TABLE IF NOT EXISTS playlists(
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT, created_at INT, updated_at INT, pinned INT DEFAULT 0);
        CREATE TABLE IF NOT EXISTS playlist_items(playlist_id INT, pos INT, track_key TEXT, added_at INT);
        CREATE INDEX IF NOT EXISTS items_pl ON playlist_items(playlist_id, pos);
        CREATE TABLE IF NOT EXISTS history(track_key TEXT, played_at INT);
        CREATE INDEX IF NOT EXISTS history_key ON history(track_key, played_at);
        CREATE TABLE IF NOT EXISTS lyrics(track_key TEXT PRIMARY KEY, body TEXT, synced INT, source TEXT, fetched_at INT);
        CREATE TABLE IF NOT EXISTS lists(list TEXT PRIMARY KEY, image TEXT, track_order TEXT);
        "#,
    )?;
    Ok(())
}

/// lofty can panic on a broken file
pub(crate) fn read_tags(path: &Path) -> Option<TaggedFile> {
    std::panic::catch_unwind(|| {
        lofty::read_from_path(path).ok().or_else(|| {
            Probe::open(path)
                .ok()
                .and_then(|p| p.guess_file_type().ok())
                .and_then(|p| p.read().ok())
        })
    })
    .ok()
    .flatten()
}

pub fn read_file(path: &Path, art_cache: &Path) -> Track {
    let path_str = path.to_string_lossy().replace('\\', "/");
    let mut t = Track {
        source: "local".into(),
        id: path_str.clone(),
        path: path_str.clone(),
        title: tracks::complete_base_name(path),
        mtime: file_mtime_secs(path),
        ..Default::default()
    };

    let mut picture: Vec<u8> = Vec::new();
    let mut picture_mime = String::new();

    let tagged_file = read_tags(path);

    if let Some(tf) = tagged_file {
        let dur = tf.properties().duration().as_secs_f64();
        if dur > 0.0 {
            t.duration = dur;
        }

        let mut tags: Vec<&Tag> = Vec::new();
        if let Some(primary) = tf.primary_tag() {
            tags.push(primary);
        }
        for tag in tf.tags() {
            if tags.first().is_none_or(|p| !std::ptr::eq(*p, tag)) {
                tags.push(tag);
            }
        }

        let get_key = |key: ItemKey| -> String {
            for tag in &tags {
                if let Some(v) = tag.get_string(key) {
                    let trimmed = v.trim();
                    if !trimmed.is_empty() {
                        return trimmed.to_string();
                    }
                }
            }
            String::new()
        };

        let title = get_key(ItemKey::TrackTitle);
        if !title.is_empty() {
            t.title = title;
        } else if let Some(v) = tags.iter().find_map(|tag| tag.title()) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                t.title = trimmed.to_string();
            }
        }

        let artist = get_key(ItemKey::TrackArtist);
        if !artist.is_empty() {
            t.artist = artist;
        } else if let Some(v) = tags.iter().find_map(|tag| tag.artist()) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                t.artist = trimmed.to_string();
            }
        }

        let album = get_key(ItemKey::AlbumTitle);
        if !album.is_empty() {
            t.album = album;
        } else if let Some(v) = tags.iter().find_map(|tag| tag.album()) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                t.album = trimmed.to_string();
            }
        }

        let album_artist = get_key(ItemKey::AlbumArtist);
        if !album_artist.is_empty() {
            t.album_artist = album_artist;
        }

        let genre = get_key(ItemKey::Genre);
        if !genre.is_empty() {
            t.genre = genre;
        } else if let Some(v) = tags.iter().find_map(|tag| tag.genre()) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                t.genre = trimmed.to_string();
            }
        }

        let isrc = get_key(ItemKey::Isrc);
        if !isrc.is_empty() {
            t.isrc = isrc;
        }

        let track_no = tags
            .iter()
            .find_map(|tag| tag.track())
            .map(|n| n as i32)
            .filter(|&n| n > 0)
            .unwrap_or_else(|| parse_leading_int(&get_key(ItemKey::TrackNumber)));
        if track_no > 0 {
            t.track_no = track_no;
        }

        let disc_no = tags
            .iter()
            .find_map(|tag| tag.disk())
            .map(|n| n as i32)
            .filter(|&n| n > 0)
            .unwrap_or_else(|| parse_leading_int(&get_key(ItemKey::DiscNumber)));
        if disc_no > 0 {
            t.disc_no = disc_no;
        }

        let year = tags
            .iter()
            .find_map(|tag| tag.date())
            .map(|d| d.year as i32)
            .filter(|&y| y > 0)
            .or_else(|| {
                let d = get_key(ItemKey::RecordingDate);
                let y = parse_year_prefix(&d);
                (y > 0).then_some(y)
            })
            .or_else(|| {
                let d = get_key(ItemKey::Year);
                let y = parse_year_prefix(&d);
                (y > 0).then_some(y)
            })
            .unwrap_or(0);
        if year > 0 {
            t.year = year;
        }

        let found_pic = tags
            .iter()
            .flat_map(|tag| tag.pictures().iter())
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| tags.iter().flat_map(|tag| tag.pictures().iter()).next());
        if let Some(pic) = found_pic {
            if !pic.data().is_empty() {
                picture = pic.data().to_vec();
                picture_mime = pic
                    .mime_type()
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
            }
        }
    }

    if t.album.is_empty() {
        if let Some(dir_name) = path.parent().and_then(|p| p.file_name()) {
            let name = dir_name.to_string_lossy().to_string();
            if !name.is_empty() {
                t.album = name;
                t.album_from_folder = true;
            }
        }
    }

    if !picture.is_empty() {
        let owner = if !t.album_artist.is_empty() {
            t.album_artist.as_str()
        } else {
            t.artist.as_str()
        };
        let id = if t.album.is_empty() {
            path_str.clone()
        } else {
            format!("{owner}|{}", t.album)
        };
        let mut hasher = Sha1::new();
        hasher.update(id.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let ext = if picture_mime.to_ascii_lowercase().contains("png") {
            ".png"
        } else {
            ".jpg"
        };
        let file = art_cache.join(format!("{hash_hex}{ext}"));
        if !file.exists() {
            let _ = atomic_write(&file, &picture);
        }
        t.art = paths::file_url(&file.to_string_lossy());
    } else if let Some(parent) = path.parent() {
        for name in FOLDER_COVERS {
            let candidate = parent.join(name);
            if candidate.is_file() {
                t.art = paths::file_url(&candidate.to_string_lossy());
                break;
            }
        }
    }

    t
}

struct ScanResult {
    changed: Vec<Track>,
    removed: Vec<String>,
    dirs: Vec<PathBuf>,
}

fn walk_folder(
    dir: &Path,
    downloads_prefix: &str,
    known: &HashMap<String, i64>,
    art_cache: &Path,
    seen: &mut HashSet<String>,
    visited_dirs: &mut HashSet<PathBuf>,
    out: &mut ScanResult,
) {
    let canonical = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited_dirs.insert(canonical) {
        return;
    }
    out.dirs.push(dir.to_path_buf());

    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = entry.path();
        let path_str = p.to_string_lossy().replace('\\', "/");
        if !downloads_prefix.is_empty() && path_str.starts_with(downloads_prefix) {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            walk_folder(&p, downloads_prefix, known, art_cache, seen, visited_dirs, out);
            continue;
        }
        if !meta.is_file() || !tracks::is_media_file(&path_str) || seen.contains(&path_str) {
            continue;
        }
        seen.insert(path_str.clone());
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if known.get(&path_str).copied().unwrap_or(-1) != mtime {
            out.changed.push(read_file(&p, art_cache));
        }
    }
}

fn scan_folders(
    folders: &[String],
    known: &HashMap<String, i64>,
    art_cache: &Path,
    download_folder: &Path,
) -> ScanResult {
    let mut r = ScanResult {
        changed: Vec::new(),
        removed: Vec::new(),
        dirs: Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut visited_dirs = HashSet::new();
    let downloads_prefix = {
        let s = download_folder.to_string_lossy().replace('\\', "/");
        if s.is_empty() {
            String::new()
        } else if s.ends_with('/') {
            s
        } else {
            format!("{s}/")
        }
    };

    for folder in folders {
        let p = Path::new(folder);
        if p.is_dir() {
            walk_folder(
                p,
                &downloads_prefix,
                known,
                art_cache,
                &mut seen,
                &mut visited_dirs,
                &mut r,
            );
        }
    }

    for path in known.keys() {
        if !seen.contains(path) {
            r.removed.push(path.clone());
        }
    }
    r
}

fn save_track_locked(conn: &Connection, track: &Track) {
    if track.source.is_empty() || track.id.is_empty() {
        return;
    }
    let key = track.key();
    let mut merged: Map<String, Value> = conn
        .query_row("SELECT data FROM tracks WHERE key = ?1", params![&key], |row| {
            json_text(row, 0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    if let Ok(Value::Object(incoming)) = serde_json::to_value(track) {
        for (k, v) in incoming {
            if v.is_null() {
                continue;
            }
            if let Value::String(ref s) = v {
                if s.is_empty() {
                    continue;
                }
            }
            merged.insert(k, v);
        }
    }
    for k in TRANSIENT_KEYS {
        merged.remove(*k);
    }

    upsert_track_map_locked(conn, &key, &merged);
}

fn upsert_track_map_locked(conn: &Connection, key: &str, map: &Map<String, Value>) {
    let get_s = |k: &str| -> String {
        map.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let get_i = |k: &str| -> i32 {
        map.get(k)
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n as i32)
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i32>().ok()))
            })
            .unwrap_or(0)
    };
    let get_f = |k: &str| -> f64 {
        map.get(k)
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            })
            .unwrap_or(0.0)
    };

    let source = get_s("source");
    let title = get_s("title");
    let artist = get_s("artist");
    let album = get_s("album");
    let album_artist = get_s("albumArtist");
    let track_no = get_i("trackNo");
    let disc_no = get_i("discNo");
    let year = get_i("year");
    let duration = get_f("duration");
    let path = get_s("path");
    let art = get_s("art");
    let json = serde_json::to_string(&Value::Object(map.clone())).unwrap_or_else(|_| "{}".into());

    let _ = conn.execute(
        r#"INSERT INTO tracks(key, source, title, artist, album, album_artist, track_no, disc_no, year, duration, path, art, added_at, data)
           VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
           ON CONFLICT(key) DO UPDATE SET source = excluded.source, title = excluded.title, artist = excluded.artist,
             album = excluded.album, album_artist = excluded.album_artist, track_no = excluded.track_no,
             disc_no = excluded.disc_no, year = excluded.year, duration = excluded.duration, path = excluded.path,
             art = excluded.art, data = excluded.data"#,
        params![
            key,
            opt_str(&source),
            opt_str(&title),
            opt_str(&artist),
            opt_str(&album),
            opt_str(&album_artist),
            opt_i32(track_no),
            opt_i32(disc_no),
            opt_i32(year),
            opt_f64(duration),
            opt_str(&path),
            opt_str(&art),
            now_secs(),
            json
        ],
    );
}

fn tracks_from_query(conn: &Connection, sql: &str, binds: &[rusqlite::types::Value]) -> Vec<Track> {
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let col_count = stmt.column_count();
    let Ok(rows) = stmt.query_map(params_from_iter(binds.iter()), |row| {
        let json = json_text(row, 0)?;
        let pos: Option<i32> = if col_count > 1 {
            row.get::<_, Option<i32>>(1)?
        } else {
            None
        };
        Ok((json, pos))
    }) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in rows.flatten() {
        if let Some(mut t) = parse_track_json(&item.0) {
            if let Some(pos) = item.1 {
                t.position = Some(pos);
            }
            out.push(t);
        }
    }
    out
}

impl Library {
    pub fn open() -> rusqlite::Result<Self> {
        let db_path = paths::library_db();
        let art_cache = paths::art_cache_dir();
        let list_covers = paths::list_covers_dir();
        let settings_path = paths::settings_file();

        let store = IniStore::load_from(settings_path.clone());
        let music = paths::music_dir();
        let folders = if let Some(list) = store.get_string_list("library/folders") {
            list
        } else if music.is_dir() {
            vec![music.to_string_lossy().replace('\\', "/")]
        } else {
            Vec::new()
        };
        let default_dl = music.join("OrangPlayer");
        let download_folder = store
            .get_str("downloads/folder")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or(default_dl);

        let lib = Self::open_internal(
            &db_path,
            art_cache,
            list_covers,
            Some(settings_path),
            folders,
            download_folder,
        )?;
        lib.rescan();
        Ok(lib)
    }

    pub fn open_in(
        db_path: impl AsRef<Path>,
        art_cache_dir: impl AsRef<Path>,
        list_covers_dir: impl AsRef<Path>,
    ) -> rusqlite::Result<Self> {
        Self::open_internal(
            db_path.as_ref(),
            art_cache_dir.as_ref().to_path_buf(),
            list_covers_dir.as_ref().to_path_buf(),
            None,
            Vec::new(),
            PathBuf::new(),
        )
    }

    fn open_internal(
        db_path: &Path,
        art_cache_dir: PathBuf,
        list_covers_dir: PathBuf,
        settings_path: Option<PathBuf>,
        folders: Vec<String>,
        download_folder: PathBuf,
    ) -> rusqlite::Result<Self> {
        if let Some(parent) = db_path.parent() {
            paths::ensure_dir(parent);
        }
        paths::ensure_dir(&art_cache_dir);
        paths::ensure_dir(&list_covers_dir);

        let conn = open_db(db_path)?;

        let mut liked = HashSet::new();
        {
            let mut stmt = conn.prepare("SELECT key FROM tracks WHERE liked_at IS NOT NULL")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for k in rows.flatten() {
                liked.insert(k);
            }
        }

        let mut list_images = HashMap::new();
        let mut list_orders = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT list, image, track_order FROM lists")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;
            for (list, img, order) in rows.flatten() {
                if let Some(im) = img.filter(|s| !s.is_empty()) {
                    list_images.insert(list.clone(), im);
                }
                if let Some(ord) = order.filter(|s| !s.is_empty()) {
                    let keys: Vec<String> = ord.split('\n').map(|s| s.to_string()).collect();
                    list_orders.insert(list, keys);
                }
            }
        }

        let (events, _) = broadcast::channel(256);
        let lib = Self {
            inner: Arc::new(LibraryInner {
                db: Mutex::new(conn),
                art_cache_dir,
                list_covers_dir,
                settings_path,
                download_folder: Mutex::new(download_folder),
                folders: Mutex::new(folders),
                scanning: AtomicBool::new(false),
                rescan_queued: AtomicBool::new(false),
                playlists: Mutex::new(Vec::new()),
                liked: Mutex::new(liked),
                list_images: Mutex::new(list_images),
                list_orders: Mutex::new(list_orders),
                revision: AtomicI32::new(0),
                likes_revision: AtomicI32::new(0),
                history_revision: AtomicI32::new(0),
                lists_revision: AtomicI32::new(0),
                watcher: Mutex::new(None),
                events,
            }),
        };
        lib.load_playlists();
        Ok(lib)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LibraryEvent> {
        self.inner.events.subscribe()
    }

    fn emit(&self, ev: LibraryEvent) {
        let _ = self.inner.events.send(ev);
    }

    pub fn set_download_folder(&self, path: impl AsRef<Path>) {
        *self.inner.download_folder.lock().unwrap() = path.as_ref().to_path_buf();
    }

    pub fn folders(&self) -> Vec<String> {
        self.inner.folders.lock().unwrap().clone()
    }

    pub fn scanning(&self) -> bool {
        self.inner.scanning.load(Ordering::SeqCst)
    }

    pub fn playlists(&self) -> Vec<PlaylistInfo> {
        self.inner.playlists.lock().unwrap().clone()
    }

    pub fn revision(&self) -> i32 {
        self.inner.revision.load(Ordering::SeqCst)
    }

    pub fn likes_revision(&self) -> i32 {
        self.inner.likes_revision.load(Ordering::SeqCst)
    }

    pub fn history_revision(&self) -> i32 {
        self.inner.history_revision.load(Ordering::SeqCst)
    }

    pub fn lists_revision(&self) -> i32 {
        self.inner.lists_revision.load(Ordering::SeqCst)
    }

    pub fn list_image(&self, list: &str) -> String {
        self.inner
            .list_images
            .lock()
            .unwrap()
            .get(list)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_list_image(&self, list: &str, file_url: &str) -> bool {
        let mut image_url = String::new();
        if !file_url.is_empty() {
            let src_path = paths::from_file_url(file_url);
            let Ok(reader) = ImageReader::open(&src_path) else {
                return false;
            };
            let Ok(reader) = reader.with_guessed_format() else {
                return false;
            };
            let Ok(mut img) = reader.decode() else {
                return false;
            };
            let (w, h) = (img.width(), img.height());
            if w.min(h) > 640 {
                let scale = 640.0 / (w.min(h) as f64);
                let nw = ((w as f64 * scale).round() as u32).max(1);
                let nh = ((h as f64 * scale).round() as u32).max(1);
                img = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3);
            }
            let has_alpha = img.has_alpha();
            let ext = if has_alpha { ".png" } else { ".jpg" };
            paths::ensure_dir(&self.inner.list_covers_dir);
            let mut ts = now_millis();
            let mut out_path = self.inner.list_covers_dir.join(format!("{ts}{ext}"));
            while out_path.exists() {
                ts += 1;
                out_path = self.inner.list_covers_dir.join(format!("{ts}{ext}"));
            }
            let saved = if has_alpha {
                img.save_with_format(&out_path, ImageFormat::Png).is_ok()
            } else {
                fs::File::create(&out_path)
                    .ok()
                    .and_then(|mut f| {
                        let rgb = img.to_rgb8();
                        JpegEncoder::new_with_quality(&mut f, 90)
                            .encode_image(&rgb)
                            .ok()
                    })
                    .is_some()
            };
            if !saved {
                return false;
            }
            image_url = paths::file_url(&out_path.to_string_lossy());
        }

        let old = {
            let mut map = self.inner.list_images.lock().unwrap();
            let prev = map.remove(list);
            if !image_url.is_empty() {
                map.insert(list.to_string(), image_url.clone());
            }
            prev
        };
        if let Some(old_url) = old.filter(|s| !s.is_empty()) {
            let _ = fs::remove_file(paths::from_file_url(&old_url));
        }

        {
            let conn = self.inner.db.lock().unwrap();
            let _ = conn.execute(
                "INSERT INTO lists(list, image) VALUES(?1, ?2) ON CONFLICT(list) DO UPDATE SET image = excluded.image",
                params![list, &image_url],
            );
        }

        self.inner.lists_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::ListsChanged);
        if list.starts_with("playlist:") {
            self.load_playlists();
        }
        true
    }

    pub fn ordered(&self, list: &str, tracks: &[Track]) -> Vec<Track> {
        let keys = {
            let orders = self.inner.list_orders.lock().unwrap();
            orders.get(list).cloned()
        };
        let Some(keys) = keys.filter(|k| !k.is_empty()) else {
            return tracks.to_vec();
        };
        let mut rank: HashMap<&str, usize> = HashMap::with_capacity(keys.len());
        for (i, k) in keys.iter().enumerate() {
            rank.entry(k.as_str()).or_insert(i);
        }
        let mut out = tracks.to_vec();
        out.sort_by_key(|t| {
            let k = t.key();
            rank.get(k.as_str()).copied().unwrap_or(usize::MAX)
        });
        out
    }

    pub fn has_order(&self, list: &str) -> bool {
        self.inner.list_orders.lock().unwrap().contains_key(list)
    }

    pub fn set_order(&self, list: &str, keys: &[String]) {
        {
            let mut orders = self.inner.list_orders.lock().unwrap();
            if keys.is_empty() {
                orders.remove(list);
            } else {
                orders.insert(list.to_string(), keys.to_vec());
            }
        }
        {
            let conn = self.inner.db.lock().unwrap();
            let joined = keys.join("\n");
            let _ = conn.execute(
                "INSERT INTO lists(list, track_order) VALUES(?1, ?2) ON CONFLICT(list) DO UPDATE SET track_order = excluded.track_order",
                params![list, joined],
            );
        }
        self.inner.lists_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::ListsChanged);
    }

    fn persist_folders(&self, folders: &[String]) {
        if let Some(ref settings_path) = self.inner.settings_path {
            let mut store = IniStore::load_from(settings_path.clone());
            store.set_string_list("library/folders", folders);
            store.save();
        }
    }

    pub fn add_folder(&self, path_or_url: &str) {
        let path = clean_path_str(path_or_url);
        if path.is_empty() || !Path::new(&path).is_dir() {
            return;
        }
        let snapshot = {
            let mut folders = self.inner.folders.lock().unwrap();
            if folders.iter().any(|f| f == &path) {
                return;
            }
            folders.push(path);
            folders.clone()
        };
        self.persist_folders(&snapshot);
        self.emit(LibraryEvent::FoldersChanged);
        self.rescan();
    }

    pub fn remove_folder(&self, path: &str) {
        let snapshot = {
            let mut folders = self.inner.folders.lock().unwrap();
            let Some(pos) = folders.iter().position(|f| f == path) else {
                return;
            };
            folders.remove(pos);
            folders.clone()
        };
        self.persist_folders(&snapshot);
        self.emit(LibraryEvent::FoldersChanged);
        self.rescan();
    }

    pub fn rescan(&self) {
        if self
            .inner
            .scanning
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.inner.rescan_queued.store(true, Ordering::SeqCst);
            return;
        }
        self.emit(LibraryEvent::ScanningChanged);

        let lib = self.clone();
        let _ = std::thread::Builder::new()
            .name("orang-library-scan".into())
            .spawn(move || {
                lib.run_scan_pass();
            });
    }

    pub fn rescan_sync(&self) {
        if self
            .inner
            .scanning
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.inner.rescan_queued.store(true, Ordering::SeqCst);
            return;
        }
        self.emit(LibraryEvent::ScanningChanged);
        self.run_scan_pass();
    }

    fn run_scan_pass(&self) {
        loop {
            let folders = self.folders();
            let download_folder = self.inner.download_folder.lock().unwrap().clone();
            let known = {
                let conn = self.inner.db.lock().unwrap();
                let mut map = HashMap::new();
                if let Ok(mut stmt) =
                    conn.prepare("SELECT path, mtime FROM tracks WHERE in_library = 1")
                {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, Option<i64>>(1)?,
                        ))
                    }) {
                        for (p, m) in rows.flatten() {
                            if let Some(path) = p {
                                map.insert(path, m.unwrap_or(-1));
                            }
                        }
                    }
                }
                map
            };

            let r = scan_folders(
                &folders,
                &known,
                &self.inner.art_cache_dir,
                &download_folder,
            );

            // small steps with a gap, the window and the player wait for this lock
            for part in r.changed.chunks(50) {
                {
                    let mut conn = self.inner.db.lock().unwrap();
                    if let Ok(tx) = conn.transaction() {
                        for t in part {
                            save_track_locked(&tx, t);
                            let _ = tx.execute(
                                "UPDATE tracks SET in_library = 1, mtime = ?1 WHERE key = ?2",
                                params![t.mtime, t.key()],
                            );
                        }
                        let _ = tx.commit();
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            if !r.removed.is_empty() {
                let mut conn = self.inner.db.lock().unwrap();
                if let Ok(tx) = conn.transaction() {
                    for path in &r.removed {
                        let _ = tx.execute(
                            "UPDATE tracks SET in_library = 0 WHERE key = ?1",
                            params![format!("local:{path}")],
                        );
                    }
                    let _ = tx.commit();
                }
            }

            self.update_watcher(&r.dirs);

            let changed = !r.changed.is_empty() || !r.removed.is_empty();
            if changed {
                self.inner.revision.fetch_add(1, Ordering::SeqCst);
                self.emit(LibraryEvent::Changed);
                self.load_playlists();
            }

            if self.inner.rescan_queued.swap(false, Ordering::SeqCst) {
                continue;
            }
            self.inner.scanning.store(false, Ordering::SeqCst);
            self.emit(LibraryEvent::ScanningChanged);
            // a rescan asked for just before scanning went false
            if self.inner.rescan_queued.swap(false, Ordering::SeqCst) {
                self.rescan();
            }
            break;
        }
    }

    fn update_watcher(&self, dirs: &[PathBuf]) {
        let mut guard = self.inner.watcher.lock().unwrap();
        if guard.is_none() {
            let (tx, rx) = mpsc::channel::<()>();
            let tx_cb = tx.clone();
            let Ok(watcher) =
                notify::recommended_watcher(move |res: notify::Result<Event>| {
                    // our own rescan opens the folders too and would start another one
                    if res.is_ok_and(|e| !e.kind.is_access()) {
                        let _ = tx_cb.send(());
                    }
                })
            else {
                return;
            };
            let weak: Weak<LibraryInner> = Arc::downgrade(&self.inner);
            let _ = std::thread::Builder::new()
                .name("orang-library-watch".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        loop {
                            match rx.recv_timeout(Duration::from_secs(3)) {
                                Ok(()) => continue,
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        if let Some(inner) = weak.upgrade() {
                            Library { inner }.rescan();
                        } else {
                            return;
                        }
                    }
                });
            *guard = Some(WatcherState {
                watcher,
                watched_dirs: Vec::new(),
                _debounce_tx: tx,
            });
        }

        if let Some(state) = guard.as_mut() {
            for old in state.watched_dirs.drain(..) {
                let _ = state.watcher.unwatch(&old);
            }
            for d in dirs.iter().take(4000) {
                if state.watcher.watch(d, RecursiveMode::NonRecursive).is_ok() {
                    state.watched_dirs.push(d.clone());
                }
            }
        }
    }

    pub fn local_tracks(
        &self,
        query: &str,
        everything: bool,
        sort: &str,
        reverse: bool,
        sources: &[String],
    ) -> Vec<Track> {
        let sort_spec: Option<(&str, bool)> = match sort {
            "title" => Some(("title COLLATE NOCASE", false)),
            "length" => Some(("NULLIF(duration, 0)", true)),
            "plays" => Some(("h.plays", true)),
            "first" => Some(("h.first_at", true)),
            "last" => Some(("h.last_at", true)),
            "added" => Some(("added_at", true)),
            _ => None,
        };

        let mut sql = String::from("SELECT data FROM tracks");
        if matches!(sort, "plays" | "first" | "last") {
            sql.push_str(
                " LEFT JOIN (SELECT track_key, COUNT(*) AS plays, MIN(played_at) AS first_at, MAX(played_at) AS last_at FROM history GROUP BY track_key) h ON h.track_key = key",
            );
        }
        sql.push_str(" WHERE ");
        sql.push_str(if everything { KEPT } else { "in_library = 1" });

        let mut binds: Vec<rusqlite::types::Value> = Vec::new();
        let trimmed = query.trim();
        if !trimmed.is_empty() {
            sql.push_str(" AND (title LIKE ? OR artist LIKE ? OR album LIKE ?)");
            let like = format!("%{trimmed}%");
            binds.push(rusqlite::types::Value::Text(like.clone()));
            binds.push(rusqlite::types::Value::Text(like.clone()));
            binds.push(rusqlite::types::Value::Text(like));
        }

        if !sources.is_empty() {
            let mut any = Vec::with_capacity(sources.len());
            for s in sources {
                if s == "downloaded" {
                    any.push("json_extract(data, '$.localPath') IS NOT NULL");
                } else if s == "liked" {
                    any.push("liked_at IS NOT NULL");
                } else {
                    any.push("source = ?");
                    binds.push(rusqlite::types::Value::Text(s.clone()));
                }
            }
            sql.push_str(" AND (");
            sql.push_str(&any.join(" OR "));
            sql.push(')');
        }

        let conn = self.inner.db.lock().unwrap();
        if let Some((col, default_desc)) = sort_spec {
            let dir = if default_desc != reverse { " DESC" } else { "" };
            sql.push_str(&format!(
                " ORDER BY {col} IS NULL, {col}{dir}, title COLLATE NOCASE"
            ));
            tracks_from_query(&conn, &sql, &binds)
        } else {
            sql.push_str(LOCAL_ORDER);
            let mut out = tracks_from_query(&conn, &sql, &binds);
            if reverse {
                out.reverse();
            }
            out
        }
    }

    pub fn albums(&self) -> Vec<AlbumSummary> {
        let conn = self.inner.db.lock().unwrap();
        let sql = format!(
            "SELECT album, COALESCE(NULLIF(album_artist, ''), artist, '') AS owner, COUNT(*), COALESCE(MAX(art), ''), COALESCE(MAX(year), 0), COALESCE(SUM(duration), 0.0) \
             FROM tracks WHERE {KEPT} AND album != '' GROUP BY album COLLATE NOCASE, owner COLLATE NOCASE \
             ORDER BY owner COLLATE NOCASE, year, album COLLATE NOCASE"
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok(AlbumSummary {
                album: row.get::<_, String>(0)?,
                artist: row.get::<_, String>(1)?,
                count: row.get::<_, i64>(2)?,
                art: row.get::<_, String>(3)?,
                year: row.get::<_, i32>(4)?,
                duration: row.get::<_, f64>(5)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    // the count has every song the artist page shows, guest songs too
    pub fn artists(&self) -> Vec<ArtistSummary> {
        let conn = self.inner.db.lock().unwrap();
        let sql = format!(
            "WITH kept AS (SELECT COALESCE(artist, '') AS artist, COALESCE(album_artist, '') AS album_artist, album, art FROM tracks WHERE {KEPT}), \
             credits AS (SELECT artist AS name, (album_artist = '' OR album_artist = artist COLLATE NOCASE) AS own, album, art FROM kept \
             UNION ALL SELECT album_artist, 1, album, art FROM kept WHERE album_artist != artist COLLATE NOCASE) \
             SELECT name, COUNT(*), COALESCE(MAX(CASE WHEN own THEN art END), ''), COUNT(DISTINCT CASE WHEN own THEN album END) \
             FROM credits WHERE name != '' GROUP BY name COLLATE NOCASE HAVING MAX(own) ORDER BY name COLLATE NOCASE"
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok(ArtistSummary {
                artist: row.get::<_, String>(0)?,
                count: row.get::<_, i64>(1)?,
                art: row.get::<_, String>(2)?,
                albums: row.get::<_, i64>(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn album_tracks(&self, album: &str, album_artist: &str) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        let sql = format!(
            "SELECT data FROM tracks WHERE {KEPT} AND album = ? COLLATE NOCASE \
             AND COALESCE(NULLIF(album_artist, ''), artist, '') = ? COLLATE NOCASE{LOCAL_ORDER}"
        );
        tracks_from_query(
            &conn,
            &sql,
            &[
                rusqlite::types::Value::Text(album.to_string()),
                rusqlite::types::Value::Text(album_artist.to_string()),
            ],
        )
    }

    pub fn artist_tracks(&self, artist: &str) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        let sql = format!(
            "SELECT data FROM tracks WHERE {KEPT} AND (artist = ? COLLATE NOCASE OR album_artist = ? COLLATE NOCASE){LOCAL_ORDER}"
        );
        tracks_from_query(
            &conn,
            &sql,
            &[
                rusqlite::types::Value::Text(artist.to_string()),
                rusqlite::types::Value::Text(artist.to_string()),
            ],
        )
    }

    pub fn save_track(&self, track: &Track) {
        if track.source.is_empty() || track.id.is_empty() {
            return;
        }
        {
            let conn = self.inner.db.lock().unwrap();
            save_track_locked(&conn, track);
        }
        self.inner.revision.fetch_add(1, Ordering::SeqCst);
    }

    pub fn track(&self, key: &str) -> Option<Track> {
        let conn = self.inner.db.lock().unwrap();
        conn.query_row("SELECT data FROM tracks WHERE key = ?1", params![key], |row| {
            json_text(row, 0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|s| parse_track_json(&s))
    }

    /// in the order of the keys, without unknown ones and files that are gone
    pub fn tracks_by_keys(&self, keys: &[String]) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        let sql = "SELECT data FROM tracks WHERE key = ?1 AND (source <> 'local' OR in_library = 1)";
        keys.iter()
            .flat_map(|k| tracks_from_query(&conn, sql, &[rusqlite::types::Value::Text(k.clone())]))
            .filter(|t| t.source != "local" || (!t.path.is_empty() && Path::new(&t.path).exists()))
            .collect()
    }

    pub fn file_track(&self, path: &str) -> Track {
        read_file(Path::new(path), &self.inner.art_cache_dir)
    }

    pub fn set_local_path(&self, key: &str, path: &str) {
        let updated = {
            let conn = self.inner.db.lock().unwrap();
            let existing = conn
                .query_row("SELECT data FROM tracks WHERE key = ?1", params![key], |row| {
                    json_text(row, 0)
                })
                .optional()
                .ok()
                .flatten();
            let Some(json) = existing else {
                return;
            };
            let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&json) else {
                return;
            };
            if path.is_empty() {
                map.remove("localPath");
            } else {
                map.insert("localPath".into(), Value::String(path.to_string()));
            }
            let out = serde_json::to_string(&Value::Object(map)).unwrap_or(json);
            conn.execute("UPDATE tracks SET data = ?1 WHERE key = ?2", params![out, key])
                .is_ok()
        };
        if updated {
            self.inner.revision.fetch_add(1, Ordering::SeqCst);
            self.emit(LibraryEvent::Changed);
        }
    }

    pub fn local_copy(&self, key: &str) -> String {
        let conn = self.inner.db.lock().unwrap();
        let path = conn
            .query_row(
                "SELECT json_extract(data, '$.localPath') FROM tracks WHERE key = ?1",
                params![key],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
            .unwrap_or_default();
        if !path.is_empty() && Path::new(&path).exists() {
            path
        } else {
            String::new()
        }
    }

    pub fn downloaded_tracks(&self) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        tracks_from_query(
            &conn,
            "SELECT data FROM tracks WHERE json_extract(data, '$.localPath') IS NOT NULL ORDER BY title COLLATE NOCASE",
            &[],
        )
    }

    pub fn write_tags(
        path: &str,
        fields: &Map<String, Value>,
        cover: Option<&[u8]>,
        cover_mime: Option<&str>,
    ) -> bool {
        let p = Path::new(path);
        let Some(mut tagged_file) = lofty::read_from_path(p).ok().or_else(|| {
            Probe::open(p)
                .ok()
                .and_then(|pr| pr.guess_file_type().ok())
                .and_then(|pr| pr.read().ok())
        }) else {
            return false;
        };

        if tagged_file.primary_tag_mut().is_none() && tagged_file.first_tag_mut().is_none() {
            let tag_type = tagged_file.primary_tag_type();
            tagged_file.insert_tag(Tag::new(tag_type));
        }

        let tag = match tagged_file.primary_tag_mut() {
            Some(t) => t,
            None => match tagged_file.first_tag_mut() {
                Some(t) => t,
                None => return false,
            },
        };

        const TAG_KEYS: &[(&str, ItemKey)] = &[
            ("title", ItemKey::TrackTitle),
            ("artist", ItemKey::TrackArtist),
            ("album", ItemKey::AlbumTitle),
            ("albumArtist", ItemKey::AlbumArtist),
            ("year", ItemKey::RecordingDate),
            ("trackNo", ItemKey::TrackNumber),
            ("discNo", ItemKey::DiscNumber),
            ("genre", ItemKey::Genre),
            ("isrc", ItemKey::Isrc),
        ];

        for &(field, item_key) in TAG_KEYS {
            let Some(raw) = fields.get(field) else {
                continue;
            };
            let v = value_as_string(raw).trim().to_string();
            if v.is_empty() || v == "0" {
                tag.remove_key(item_key);
                if field == "year" {
                    tag.remove_key(ItemKey::Year);
                    tag.remove_date();
                } else if field == "trackNo" {
                    tag.remove_track();
                } else if field == "discNo" {
                    tag.remove_disk();
                }
            } else {
                match field {
                    "year" => {
                        tag.remove_key(ItemKey::Year);
                        tag.insert_text(ItemKey::RecordingDate, v);
                    }
                    "trackNo" => {
                        if let Ok(n) = v.parse::<u32>() {
                            tag.set_track(n);
                        } else {
                            tag.insert_text(ItemKey::TrackNumber, v);
                        }
                    }
                    "discNo" => {
                        if let Ok(n) = v.parse::<u32>() {
                            tag.set_disk(n);
                        } else {
                            tag.insert_text(ItemKey::DiscNumber, v);
                        }
                    }
                    _ => {
                        tag.insert_text(item_key, v);
                    }
                }
            }
        }

        if let Some(bytes) = cover.filter(|b| !b.is_empty()) {
            let mime = MimeType::from_str(cover_mime.filter(|s| !s.is_empty()).unwrap_or("image/jpeg"));
            let pic = Picture::unchecked(bytes.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(mime)
                .description("")
                .build();
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(pic);
        }

        tagged_file.save_to_path(p, WriteOptions::default()).is_ok()
    }

    pub fn edit_tags(&self, track: &Track, fields: &Map<String, Value>) -> bool {
        let key = track.key();
        let path = if track.source == "local" {
            track.path.clone()
        } else {
            self.local_copy(&key)
        };
        if path.is_empty() || !Self::write_tags(&path, fields, None, None) {
            return false;
        }

        {
            let conn = self.inner.db.lock().unwrap();
            let mut merged: Map<String, Value> = conn
                .query_row("SELECT data FROM tracks WHERE key = ?1", params![&key], |row| {
                    json_text(row, 0)
                })
                .optional()
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();

            if let Ok(Value::Object(base)) = serde_json::to_value(track) {
                for (k, v) in base {
                    if !v.is_null() {
                        merged.insert(k, v);
                    }
                }
            }
            for (k, v) in fields {
                let s = value_as_string(v);
                let trimmed = s.trim();
                let is_int_field = matches!(k.as_str(), "year" | "trackNo" | "discNo");
                if v.is_null() || trimmed.is_empty() || (is_int_field && trimmed == "0") {
                    merged.remove(k);
                } else if is_int_field {
                    if let Ok(n) = trimmed.parse::<i64>() {
                        merged.insert(k.clone(), Value::Number(n.into()));
                    } else {
                        merged.remove(k);
                    }
                } else if k == "duration" {
                    if let Ok(d) = trimmed.parse::<f64>() {
                        if let Some(num) = serde_json::Number::from_f64(d) {
                            merged.insert(k.clone(), Value::Number(num));
                        }
                    }
                } else {
                    merged.insert(k.clone(), Value::String(trimmed.to_string()));
                }
            }
            for k in TRANSIENT_KEYS {
                merged.remove(*k);
            }
            upsert_track_map_locked(&conn, &key, &merged);
            if track.source == "local" {
                let _ = conn.execute(
                    "UPDATE tracks SET mtime = ?1 WHERE key = ?2",
                    params![file_mtime_secs(Path::new(&path)), &key],
                );
            }
        }

        self.inner.revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::Changed);
        true
    }

    fn load_playlists(&self) {
        let list_images = self.inner.list_images.lock().unwrap().clone();
        let loaded = {
            let conn = self.inner.db.lock().unwrap();
            let mut out = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                r#"SELECT p.id, p.name, p.pinned, COUNT(i.track_key), COALESCE(SUM(t.duration), 0.0)
                   FROM playlists p LEFT JOIN playlist_items i ON i.playlist_id = p.id LEFT JOIN tracks t ON t.key = i.track_key
                   GROUP BY p.id ORDER BY p.pinned DESC, p.updated_at DESC"#,
            ) {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)? != 0,
                        row.get::<_, i64>(3)?,
                        row.get::<_, f64>(4)?,
                    ))
                }) {
                    for (id, name, pinned, count, duration) in rows.flatten() {
                        let image = list_images
                            .get(&format!("playlist:{id}"))
                            .cloned()
                            .unwrap_or_default();
                        let covers = if !image.is_empty() {
                            vec![image]
                        } else {
                            let mut c_out = Vec::new();
                            if let Ok(mut cstmt) = conn.prepare(
                                r#"SELECT DISTINCT t.art FROM playlist_items i JOIN tracks t ON t.key = i.track_key
                                   WHERE i.playlist_id = ?1 AND t.art IS NOT NULL AND t.art != '' ORDER BY i.pos LIMIT 4"#,
                            ) {
                                if let Ok(crows) =
                                    cstmt.query_map(params![id], |row| row.get::<_, String>(0))
                                {
                                    for art in crows.flatten() {
                                        c_out.push(art);
                                    }
                                }
                            }
                            c_out
                        };
                        out.push(PlaylistInfo {
                            id,
                            name,
                            pinned,
                            count,
                            duration,
                            covers,
                        });
                    }
                }
            }
            out
        };
        *self.inner.playlists.lock().unwrap() = loaded;
        // open pages rebuild their songs when this moves
        self.inner.lists_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::PlaylistsChanged);
    }

    fn bump_playlist(&self, id: i64) {
        {
            let conn = self.inner.db.lock().unwrap();
            let _ = conn.execute(
                "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
                params![now_secs(), id],
            );
        }
        self.load_playlists();
    }

    pub fn create_playlist(&self, name: &str, tracks: &[Track]) -> i64 {
        let trimmed = name.trim();
        let final_name = if trimmed.is_empty() {
            "New playlist"
        } else {
            trimmed
        };
        let ts = now_secs();
        let id = {
            let conn = self.inner.db.lock().unwrap();
            if conn
                .execute(
                    "INSERT INTO playlists(name, created_at, updated_at) VALUES(?1, ?2, ?3)",
                    params![final_name, ts, ts],
                )
                .is_err()
            {
                return -1;
            }
            conn.last_insert_rowid()
        };
        if !tracks.is_empty() {
            self.add_to_playlist(id, tracks);
        } else {
            self.load_playlists();
        }
        id
    }

    pub fn rename_playlist(&self, id: i64, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        {
            let conn = self.inner.db.lock().unwrap();
            let _ = conn.execute(
                "UPDATE playlists SET name = ?1 WHERE id = ?2",
                params![trimmed, id],
            );
        }
        self.bump_playlist(id);
    }

    pub fn delete_playlist(&self, id: i64) {
        {
            let conn = self.inner.db.lock().unwrap();
            let _ = conn.execute(
                "DELETE FROM playlist_items WHERE playlist_id = ?1",
                params![id],
            );
            let _ = conn.execute("DELETE FROM playlists WHERE id = ?1", params![id]);
        }
        self.set_list_image(&format!("playlist:{id}"), "");
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) {
        {
            let conn = self.inner.db.lock().unwrap();
            let _ = conn.execute(
                "UPDATE playlists SET pinned = ?1 WHERE id = ?2",
                params![i32::from(pinned), id],
            );
        }
        self.load_playlists();
    }

    pub fn playlist(&self, id: i64) -> Option<PlaylistInfo> {
        self.inner
            .playlists
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    pub fn playlist_tracks(&self, id: i64) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        tracks_from_query(
            &conn,
            "SELECT t.data, i.pos FROM playlist_items i JOIN tracks t ON t.key = i.track_key WHERE i.playlist_id = ?1 ORDER BY i.pos",
            &[rusqlite::types::Value::Integer(id)],
        )
    }

    pub fn add_to_playlist(&self, id: i64, tracks: &[Track]) -> usize {
        let added = {
            let mut conn = self.inner.db.lock().unwrap();
            let mut pos: i32 = conn
                .query_row(
                    "SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let mut count = 0usize;
            if let Ok(tx) = conn.transaction() {
                let ts = now_secs();
                for t in tracks {
                    if t.is_empty() {
                        continue;
                    }
                    save_track_locked(&tx, t);
                    if tx
                        .execute(
                            "INSERT INTO playlist_items(playlist_id, pos, track_key, added_at) VALUES(?1, ?2, ?3, ?4)",
                            params![id, pos, t.key(), ts],
                        )
                        .is_ok()
                    {
                        pos += 1;
                        count += 1;
                    }
                }
                let _ = tx.commit();
            }
            count
        };
        self.bump_playlist(id);
        added
    }

    pub fn remove_from_playlist(&self, id: i64, position: i32) {
        {
            let mut conn = self.inner.db.lock().unwrap();
            if let Ok(tx) = conn.transaction() {
                // half of it would leave a hole in the order
                let done = tx
                    .execute("DELETE FROM playlist_items WHERE playlist_id = ?1 AND pos = ?2", params![id, position])
                    .and_then(|_| {
                        tx.execute(
                            "UPDATE playlist_items SET pos = pos - 1 WHERE playlist_id = ?1 AND pos > ?2",
                            params![id, position],
                        )
                    });
                if done.is_ok() {
                    let _ = tx.commit();
                }
            }
        }
        self.bump_playlist(id);
    }

    pub fn move_playlist_item(&self, id: i64, from: i32, to: i32) {
        if from == to {
            return;
        }
        {
            let mut conn = self.inner.db.lock().unwrap();
            if let Ok(tx) = conn.transaction() {
                let _ = tx.execute(
                    "UPDATE playlist_items SET pos = -1 WHERE playlist_id = ?1 AND pos = ?2",
                    params![id, from],
                );
                if from < to {
                    let _ = tx.execute(
                        "UPDATE playlist_items SET pos = pos - 1 WHERE playlist_id = ?1 AND pos > ?2 AND pos <= ?3",
                        params![id, from, to],
                    );
                } else {
                    let _ = tx.execute(
                        "UPDATE playlist_items SET pos = pos + 1 WHERE playlist_id = ?1 AND pos >= ?2 AND pos < ?3",
                        params![id, to, from],
                    );
                }
                let _ = tx.execute(
                    "UPDATE playlist_items SET pos = ?1 WHERE playlist_id = ?2 AND pos = -1",
                    params![to, id],
                );
                let _ = tx.commit();
            }
        }
        self.bump_playlist(id);
    }

    pub fn duplicates(&self, id: i64) -> Vec<i32> {
        let items = self.playlist_tracks(id);
        tracks::duplicates(&items)
            .into_iter()
            .filter_map(|i| items.get(i).and_then(|t| t.position))
            .collect()
    }

    pub fn export_playlist(&self, id: i64, file_url: &str) -> bool {
        let path = paths::from_file_url(file_url);
        let items = self.playlist_tracks(id);
        let bytes = if path.to_ascii_lowercase().ends_with(".json") {
            let mut clean_tracks = Vec::with_capacity(items.len());
            for mut t in items {
                t.position = None;
                clean_tracks.push(t);
            }
            let name = self.playlist(id).map(|p| p.name).unwrap_or_default();
            let obj = serde_json::json!({
                "name": name,
                "tracks": clean_tracks,
            });
            match serde_json::to_vec_pretty(&obj) {
                Ok(b) => b,
                Err(_) => return false,
            }
        } else {
            let mut text = String::from("#EXTM3U\n");
            for t in items {
                let where_loc = if t.source == "spotify" {
                    format!("https://open.spotify.com/track/{}", t.id)
                } else {
                    tracks::playable(&t)
                };
                let artist_prefix = if t.artist.is_empty() {
                    String::new()
                } else {
                    format!("{} - ", t.artist)
                };
                text.push_str(&format!(
                    "#EXTINF:{},{}{}\n{}\n",
                    t.duration.round() as i64,
                    artist_prefix,
                    t.title,
                    where_loc
                ));
            }
            text.into_bytes()
        };
        atomic_write(Path::new(&path), &bytes).is_ok()
    }

    pub fn import_playlist_file(&self, file_url: &str) -> i64 {
        let path = paths::from_file_url(file_url);
        let p = Path::new(&path);
        let default_name = tracks::complete_base_name(p);
        if path.to_ascii_lowercase().ends_with(".json") {
            let Ok(bytes) = fs::read(p) else {
                return -1;
            };
            let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                return -1;
            };
            let name = val
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&default_name);
            let tracks: Vec<Track> = val
                .get("tracks")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            return self.create_playlist(name, &tracks);
        }
        let tracks = tracks::open(&path);
        if tracks.is_empty() {
            -1
        } else {
            self.create_playlist(&default_name, &tracks)
        }
    }

    pub fn is_liked(&self, key: &str) -> bool {
        self.inner.liked.lock().unwrap().contains(key)
    }

    pub fn set_liked(&self, track: &Track, liked: bool) {
        let key = track.key();
        if key.is_empty() || track.source.is_empty() || track.id.is_empty() {
            return;
        }
        {
            let set = self.inner.liked.lock().unwrap();
            if liked == set.contains(&key) {
                return;
            }
        }
        {
            let conn = self.inner.db.lock().unwrap();
            save_track_locked(&conn, track);
            let liked_at: Option<i64> = liked.then(now_secs);
            let _ = conn.execute(
                "UPDATE tracks SET liked_at = ?1 WHERE key = ?2",
                params![liked_at, &key],
            );
        }
        {
            let mut set = self.inner.liked.lock().unwrap();
            if liked {
                set.insert(key);
            } else {
                set.remove(&key);
            }
        }
        self.inner.likes_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::LikesChanged);
        self.emit(LibraryEvent::LikeToggled {
            track: track.clone(),
            liked,
        });
    }

    pub fn liked_tracks(&self) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        tracks_from_query(
            &conn,
            "SELECT data FROM tracks WHERE liked_at IS NOT NULL ORDER BY liked_at DESC",
            &[],
        )
    }

    pub fn mirror_likes(&self, source: &str, tracks: &[Track]) {
        let mut keys = HashSet::with_capacity(tracks.len());
        let prefix = format!("{source}:");
        let t0 = now_secs();

        {
            let mut conn = self.inner.db.lock().unwrap();
            let mut liked_set = self.inner.liked.lock().unwrap();
            if let Ok(tx) = conn.transaction() {
                for (i, t) in tracks.iter().enumerate() {
                    if t.source.is_empty() || t.id.is_empty() {
                        continue;
                    }
                    let key = t.key();
                    keys.insert(key.clone());
                    // liked over there, but its details didnt load
                    if t.title.is_empty() {
                        continue;
                    }
                    save_track_locked(&tx, t);
                    if !liked_set.contains(&key) {
                        let _ = tx.execute(
                            "UPDATE tracks SET liked_at = ?1 WHERE key = ?2",
                            params![t0 - i as i64, &key],
                        );
                        liked_set.insert(key);
                    }
                }
                let to_remove: Vec<String> = liked_set
                    .iter()
                    .filter(|k| k.starts_with(&prefix) && !keys.contains(*k))
                    .cloned()
                    .collect();
                for key in to_remove {
                    let _ = tx.execute(
                        "UPDATE tracks SET liked_at = NULL WHERE key = ?1",
                        params![&key],
                    );
                    liked_set.remove(&key);
                }
                let _ = tx.commit();
            }
        }

        self.inner.likes_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::LikesChanged);
    }

    pub fn add_history(&self, track: &Track) {
        if track.source.is_empty() || track.id.is_empty() {
            return;
        }
        {
            let conn = self.inner.db.lock().unwrap();
            save_track_locked(&conn, track);
            let _ = conn.execute(
                "INSERT INTO history(track_key, played_at) VALUES(?1, ?2)",
                params![track.key(), now_secs()],
            );
        }
        self.inner.history_revision.fetch_add(1, Ordering::SeqCst);
        self.emit(LibraryEvent::HistoryChanged);
    }

    pub fn recent_tracks(&self, limit: usize) -> Vec<Track> {
        let conn = self.inner.db.lock().unwrap();
        tracks_from_query(
            &conn,
            "SELECT t.data FROM history h JOIN tracks t ON t.key = h.track_key GROUP BY h.track_key ORDER BY MAX(h.played_at) DESC LIMIT ?1",
            &[rusqlite::types::Value::Integer(limit as i64)],
        )
    }

    pub fn play_counts(&self) -> HashMap<String, i64> {
        let conn = self.inner.db.lock().unwrap();
        let mut counts = HashMap::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT track_key, COUNT(*) FROM history GROUP BY track_key")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            }) {
                for (k, c) in rows.flatten() {
                    counts.insert(k, c);
                }
            }
        }
        counts
    }

    pub fn cached_lyrics(&self, key: &str) -> Option<CachedLyrics> {
        let conn = self.inner.db.lock().unwrap();
        conn.query_row(
            "SELECT body, synced, source FROM lyrics WHERE track_key = ?1",
            params![key],
            |row| {
                Ok(CachedLyrics {
                    body: row.get::<_, String>(0)?,
                    synced: row.get::<_, i64>(1)? != 0,
                    source: row.get::<_, String>(2)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn cache_lyrics(&self, key: &str, body: &str, synced: bool, source: &str) {
        let conn = self.inner.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO lyrics(track_key, body, synced, source, fetched_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![key, body, i32::from(synced), source, now_secs()],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    struct TempEnv {
        root: PathBuf,
        lib: Library,
    }

    impl TempEnv {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("orang_library_test_{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&root).unwrap();
            let lib = Library::open_in(
                root.join("library.db"),
                root.join("art"),
                root.join("covers"),
            )
            .unwrap();
            Self { root, lib }
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn damaged_library_is_kept_and_replaced() {
        let env = TempEnv::new();
        let dir = env.root.join("bad");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("library.db"), vec![0x5a; 9000]).unwrap();
        let lib = Library::open_in(dir.join("library.db"), dir.join("art"), dir.join("covers")).unwrap();
        assert!(lib.create_playlist("new", &[]) > 0);
        let kept = fs::read_dir(&dir).unwrap().flatten().any(|e| {
            e.file_name().to_string_lossy().contains(".broken-") && e.metadata().unwrap().len() == 9000
        });
        assert!(kept);
    }

    #[test]
    fn a_failed_playlist_removal_changes_nothing() {
        let env = TempEnv::new();
        let songs: Vec<Track> = (0..4).map(|i| mk_track("youtube", &format!("s{i}"), "T", "A", "", 1.0)).collect();
        let id = env.lib.create_playlist("p", &songs);
        let order = || env.lib.playlist_tracks(id).iter().map(|t| (t.id.clone(), t.position.unwrap())).collect::<Vec<_>>();
        let before = order();
        let sql = |s: &str| env.lib.inner.db.lock().unwrap().execute_batch(s).unwrap();
        sql("CREATE TRIGGER stop BEFORE UPDATE OF pos ON playlist_items BEGIN SELECT RAISE(ABORT, 'no'); END");
        env.lib.remove_from_playlist(id, 1);
        assert_eq!(order(), before);
        sql("DROP TRIGGER stop");
        env.lib.remove_from_playlist(id, 1);
        assert_eq!(order(), [("s0".into(), 0), ("s2".into(), 1), ("s3".into(), 2)]);
    }

    #[test]
    fn play_counts_are_right_and_use_the_index() {
        let env = TempEnv::new();
        for (id, plays) in [("a", 3), ("b", 1)] {
            for _ in 0..plays {
                env.lib.add_history(&mk_track("youtube", id, "T", "A", "", 1.0));
            }
        }
        let counts = env.lib.play_counts();
        assert_eq!((counts.len(), counts["youtube:a"], counts["youtube:b"]), (2, 3, 1));
        let db = env.lib.inner.db.lock().unwrap();
        let plan: String = db
            .query_row("EXPLAIN QUERY PLAN SELECT track_key, COUNT(*) FROM history GROUP BY track_key", [], |r| r.get(3))
            .unwrap();
        assert!(plan.contains("history_key"), "{plan}");
    }

    #[test]
    fn a_scan_lets_others_read_while_it_saves() {
        let env = TempEnv::new();
        let music = env.root.join("music");
        fs::create_dir_all(&music).unwrap();
        for i in 0..3000 {
            fs::write(music.join(format!("{i}.mp3")), b"x").unwrap();
        }
        env.lib.add_folder(&music.to_string_lossy());
        // how many songs are in shows whether we got in between
        let mut seen = HashSet::new();
        while env.lib.scanning() {
            let n: i64 = env.lib.inner.db.lock().unwrap().query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap();
            seen.insert(n);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(env.lib.local_tracks("", false, "", false, &[]).len(), 3000);
        assert!(seen.iter().filter(|n| **n > 0 && **n < 3000).count() > 5, "{seen:?}");
    }

    fn mk_track(source: &str, id: &str, title: &str, artist: &str, album: &str, dur: f64) -> Track {
        Track {
            source: source.into(),
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration: dur,
            ..Default::default()
        }
    }

    #[test]
    fn scan_skips_hidden_folders() {
        let env = TempEnv::new();
        let music = env.root.join("music");
        for f in ["a.mp3", "sub/b.mp3", ".venv/c.mp3", ".hidden.mp3"] {
            let p = music.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let r = scan_folders(&[music.to_string_lossy().to_string()], &HashMap::new(), &env.root.join("art"), Path::new(""));
        let mut names: Vec<String> = r.changed.iter().map(|t| t.path.rsplit('/').next().unwrap().to_string()).collect();
        names.sort();
        assert_eq!(names, ["a.mp3", "b.mp3"]);
        assert_eq!(r.dirs.len(), 2);
    }

    #[test]
    fn reads_and_keeps_tracks_the_qt_app_saved_as_blobs() {
        let env = TempEnv::new();
        let t = mk_track("spotify", "abc", "Old", "Artist", "Album", 100.0);
        let id = env.lib.create_playlist("Mix", &[t.clone()]);
        let file = env.root.join("a.mp3");
        fs::write(&file, "x").unwrap();
        let file = file.to_string_lossy().to_string();
        let blob = serde_json::to_vec(&serde_json::json!({"source": "spotify", "id": "abc", "title": "Old", "artist": "Artist",
            "localPath": file, "match": "yt1", "isrc": "X1", "explicit": true})).unwrap();
        {
            let conn = env.lib.inner.db.lock().unwrap();
            conn.execute("UPDATE tracks SET data = ?1 WHERE key = ?2", params![blob, t.key()]).unwrap();
        }
        assert_eq!(env.lib.playlist_tracks(id).len(), 1);
        assert_eq!(env.lib.local_copy(&t.key()), file);

        // saving it again with fewer fields must not lose the rest
        env.lib.save_track(&t);
        let saved = env.lib.track(&t.key()).unwrap();
        assert_eq!(saved.local_path, file);
        assert_eq!(saved.yt_match, "yt1");
        assert_eq!(saved.isrc, "X1");
        assert_eq!(saved.extra.get("explicit"), Some(&Value::Bool(true)));
    }

    #[test]
    fn playlists_crud_move_and_duplicates() {
        let env = TempEnv::new();
        let t1 = mk_track("youtube", "aaa11111111", "Alpha", "Artist A", "Album 1", 180.0);
        let t2 = mk_track("youtube", "bbb22222222", "Beta", "Artist B", "Album 2", 200.0);
        let t3 = mk_track(
            "youtube",
            "ccc33333333",
            "Alpha (Official Video)",
            "artist a",
            "Album 1",
            181.0,
        );

        let pl_id = env.lib.create_playlist("  ", &[t1.clone(), t2.clone()]);
        assert!(pl_id > 0);
        assert_eq!(env.lib.playlist(pl_id).unwrap().name, "New playlist");
        assert_eq!(env.lib.playlist(pl_id).unwrap().count, 2);
        // an open playlist page only refreshes when this number moves
        let before = env.lib.lists_revision();
        env.lib.move_playlist_item(pl_id, 0, 1);
        assert_ne!(env.lib.lists_revision(), before);
        env.lib.move_playlist_item(pl_id, 1, 0);
        assert!((env.lib.playlist(pl_id).unwrap().duration - 380.0).abs() < 1e-6);

        env.lib.rename_playlist(pl_id, "Favorites Mix");
        assert_eq!(env.lib.playlist(pl_id).unwrap().name, "Favorites Mix");

        assert_eq!(env.lib.add_to_playlist(pl_id, &[t3.clone()]), 1);
        let items = env.lib.playlist_tracks(pl_id);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].position, Some(0));
        assert_eq!(items[1].position, Some(1));
        assert_eq!(items[2].position, Some(2));
        assert_eq!(env.lib.duplicates(pl_id), vec![2]);

        env.lib.move_playlist_item(pl_id, 2, 0);
        let moved = env.lib.playlist_tracks(pl_id);
        assert_eq!(moved[0].id, "ccc33333333");
        assert_eq!(moved[1].id, "aaa11111111");
        assert_eq!(moved[2].id, "bbb22222222");

        env.lib.move_playlist_item(pl_id, 0, 2);
        let moved2 = env.lib.playlist_tracks(pl_id);
        assert_eq!(moved2[0].id, "aaa11111111");
        assert_eq!(moved2[1].id, "bbb22222222");
        assert_eq!(moved2[2].id, "ccc33333333");

        env.lib.remove_from_playlist(pl_id, 1);
        let after_rm = env.lib.playlist_tracks(pl_id);
        assert_eq!(after_rm.len(), 2);
        assert_eq!(after_rm[0].position, Some(0));
        assert_eq!(after_rm[1].position, Some(1));
        assert_eq!(after_rm[1].id, "ccc33333333");

        let pl2 = env.lib.create_playlist("Second", &[]);
        env.lib.set_pinned(pl_id, true);
        assert_eq!(env.lib.playlists()[0].id, pl_id);
        assert!(env.lib.playlists()[0].pinned);
        assert_eq!(env.lib.playlists()[1].id, pl2);

        env.lib.delete_playlist(pl_id);
        assert!(env.lib.playlist(pl_id).is_none());
        assert_eq!(env.lib.playlists().len(), 1);
    }

    #[test]
    fn likes_and_mirror_likes() {
        let env = TempEnv::new();
        let mut rx = env.lib.subscribe();
        let sp1 = mk_track("spotify", "1111111111111111111111", "One", "A", "Alb", 120.0);
        let sp2 = mk_track("spotify", "2222222222222222222222", "Two", "A", "Alb", 130.0);
        let yt1 = mk_track("youtube", "A2VpR8HahKc", "YT", "B", "Alb2", 140.0);

        env.lib.set_liked(&yt1, true);
        assert!(env.lib.is_liked(&yt1.key()));
        assert_eq!(env.lib.liked_tracks().len(), 1);

        let mut saw_toggle = false;
        while let Ok(ev) = rx.try_recv() {
            if let LibraryEvent::LikeToggled { track, liked } = ev {
                assert_eq!(track.key(), yt1.key());
                assert!(liked);
                saw_toggle = true;
            }
        }
        assert!(saw_toggle);

        env.lib.mirror_likes("spotify", &[sp1.clone(), sp2.clone()]);
        assert!(env.lib.is_liked(&sp1.key()));
        assert!(env.lib.is_liked(&sp2.key()));
        assert!(env.lib.is_liked(&yt1.key()));

        env.lib.mirror_likes("spotify", &[sp2.clone()]);
        assert!(!env.lib.is_liked(&sp1.key()));
        assert!(env.lib.is_liked(&sp2.key()));
        assert!(env.lib.is_liked(&yt1.key()));

        env.lib.set_liked(&yt1, false);
        assert!(!env.lib.is_liked(&yt1.key()));
    }

    #[test]
    fn history_local_tracks_filters_sorts_and_albums_artists() {
        let env = TempEnv::new();
        let mut t1 = mk_track("youtube", "11111111111", "Zebra", "Bob", "Road", 300.0);
        t1.year = 2020;
        let mut t2 = mk_track("spotify", "4uLU6hMCjMI75M1A2tKUQC", "Apple", "Alice", "Garden", 120.0);
        t2.year = 2022;
        let mut t3 = mk_track("ytmusic", "33333333333", "Mango", "Alice", "Garden", 240.0);
        t3.year = 2022;

        env.lib.add_history(&t1);
        env.lib.add_history(&t1);
        env.lib.add_history(&t2);
        env.lib.set_liked(&t3, true);

        let dl_file = env.root.join("downloaded.mp3");
        fs::write(&dl_file, b"fake").unwrap();
        env.lib.set_local_path(&t2.key(), &dl_file.to_string_lossy());
        assert_eq!(env.lib.local_copy(&t2.key()), dl_file.to_string_lossy());
        assert_eq!(env.lib.downloaded_tracks().len(), 1);

        let counts = env.lib.play_counts();
        assert_eq!(counts.get(&t1.key()), Some(&2));
        assert_eq!(counts.get(&t2.key()), Some(&1));
        assert_eq!(env.lib.recent_tracks(10).len(), 2);

        assert!(env.lib.local_tracks("", false, "", false, &[]).is_empty());

        let all = env.lib.local_tracks("", true, "", false, &[]);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].title, "Apple");
        assert_eq!(all[1].title, "Mango");
        assert_eq!(all[2].title, "Zebra");

        let rev = env.lib.local_tracks("", true, "", true, &[]);
        assert_eq!(rev[0].title, "Zebra");

        let by_title = env.lib.local_tracks("", true, "title", false, &[]);
        assert_eq!(
            by_title.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            vec!["Apple", "Mango", "Zebra"]
        );
        let by_title_rev = env.lib.local_tracks("", true, "title", true, &[]);
        assert_eq!(
            by_title_rev.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            vec!["Zebra", "Mango", "Apple"]
        );

        // longest first
        let by_len = env.lib.local_tracks("", true, "length", false, &[]);
        assert_eq!(by_len[0].title, "Zebra");
        assert_eq!(by_len[2].title, "Apple");

        // never played goes last
        let by_plays = env.lib.local_tracks("", true, "plays", false, &[]);
        assert_eq!(by_plays[0].title, "Zebra");
        assert_eq!(by_plays[1].title, "Apple");
        assert_eq!(by_plays[2].title, "Mango");

        let q = env.lib.local_tracks("gard", true, "", false, &[]);
        assert_eq!(q.len(), 2);

        let dl_only = env
            .lib
            .local_tracks("", true, "", false, &["downloaded".into()]);
        assert_eq!(dl_only.len(), 1);
        assert_eq!(dl_only[0].key(), t2.key());

        let liked_or_yt = env
            .lib
            .local_tracks("", true, "", false, &["liked".into(), "youtube".into()]);
        assert_eq!(liked_or_yt.len(), 2);

        let albums = env.lib.albums();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].album, "Garden");
        assert_eq!(albums[0].count, 2);
        assert_eq!(env.lib.album_tracks("Garden", "Alice").len(), 2);

        let artists = env.lib.artists();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].artist, "Alice");
        assert_eq!(artists[0].albums, 1);
        assert_eq!(env.lib.artist_tracks("Alice").len(), 2);

        let mut guest = mk_track("ytmusic", "44444444444", "Duet", "alice", "Road", 200.0);
        guest.album_artist = "Bob".into();
        env.lib.set_liked(&guest, true);
        let mut only_guest = mk_track("ytmusic", "55555555555", "Trio", "Carol", "Road", 200.0);
        only_guest.album_artist = "Bob".into();
        env.lib.set_liked(&only_guest, true);
        let mut other_case = mk_track("ytmusic", "66666666666", "Solo", "Bob", "Road", 200.0);
        other_case.album_artist = "BOB".into();
        env.lib.set_liked(&other_case, true);
        let artists = env.lib.artists();
        assert_eq!(artists.len(), 2, "someone who is only a guest gets no own row");
        for a in &artists {
            assert_eq!(a.count as usize, env.lib.artist_tracks(&a.artist).len(), "{}", a.artist);
        }
        assert_eq!(artists.iter().map(|a| a.count).collect::<Vec<_>>(), vec![3, 4]);
        assert_eq!(artists.iter().map(|a| a.albums).collect::<Vec<_>>(), vec![1, 1]);
    }

    #[test]
    fn export_and_import_m3u8_and_json() {
        let env = TempEnv::new();
        let t1 = mk_track("youtube", "A2VpR8HahKc", "Song One", "Artist One", "", 185.0);
        let t2 = mk_track(
            "spotify",
            "4uLU6hMCjMI75M1A2tKUQC",
            "Song Two",
            "Artist Two",
            "Alb",
            210.0,
        );
        let pl_id = env.lib.create_playlist("Exported", &[t1.clone(), t2.clone()]);

        let json_path = env.root.join("exported.json");
        assert!(env.lib.export_playlist(pl_id, &json_path.to_string_lossy()));
        let imported_json_id = env.lib.import_playlist_file(&json_path.to_string_lossy());
        assert!(imported_json_id > 0);
        assert_eq!(env.lib.playlist(imported_json_id).unwrap().name, "Exported");
        let imported_json_tracks = env.lib.playlist_tracks(imported_json_id);
        assert_eq!(imported_json_tracks.len(), 2);
        assert_eq!(imported_json_tracks[0].key(), t1.key());
        assert_eq!(imported_json_tracks[1].key(), t2.key());

        let m3u_path = env.root.join("My Mix.m3u8");
        assert!(env.lib.export_playlist(pl_id, &m3u_path.to_string_lossy()));
        let m3u_text = fs::read_to_string(&m3u_path).unwrap();
        assert!(m3u_text.starts_with("#EXTM3U\n"));
        assert!(m3u_text.contains("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"));
        assert!(m3u_text.contains("Artist One - Song One"));

        let imported_m3u_id = env.lib.import_playlist_file(&m3u_path.to_string_lossy());
        assert!(imported_m3u_id > 0);
        assert_eq!(env.lib.playlist(imported_m3u_id).unwrap().name, "My Mix");
        let imported_m3u_tracks = env.lib.playlist_tracks(imported_m3u_id);
        assert_eq!(imported_m3u_tracks.len(), 2);
        assert_eq!(imported_m3u_tracks[0].artist, "Artist One");
        assert_eq!(imported_m3u_tracks[1].source, "spotify");
    }

    #[test]
    fn list_image_resize_order_and_cached_lyrics() {
        let env = TempEnv::new();

        let big_jpg = env.root.join("big.png");
        let img = RgbImage::from_pixel(1280, 960, Rgb([200, 100, 50]));
        img.save(&big_jpg).unwrap();

        let pl_id = env.lib.create_playlist("Cover Test", &[]);
        let list_key = format!("playlist:{pl_id}");
        assert!(env.lib.set_list_image(&list_key, &paths::file_url(&big_jpg.to_string_lossy())));
        let saved_url = env.lib.list_image(&list_key);
        assert!(saved_url.ends_with(".jpg"));
        let saved_path = paths::from_file_url(&saved_url);
        let (w, h) = image::image_dimensions(&saved_path).unwrap();
        assert_eq!(w.min(h), 640);
        assert_eq!(env.lib.playlist(pl_id).unwrap().covers, vec![saved_url.clone()]);

        let alpha_png = env.root.join("alpha.png");
        let aimg = RgbaImage::from_pixel(200, 200, Rgba([10, 20, 30, 128]));
        aimg.save(&alpha_png).unwrap();
        assert!(env.lib.set_list_image(&list_key, &alpha_png.to_string_lossy()));
        assert!(!Path::new(&saved_path).exists());
        assert!(env.lib.list_image(&list_key).ends_with(".png"));

        assert!(env.lib.set_list_image(&list_key, ""));
        assert!(env.lib.list_image(&list_key).is_empty());

        let t1 = mk_track("youtube", "1", "One", "", "", 10.0);
        let t2 = mk_track("youtube", "2", "Two", "", "", 10.0);
        let t3 = mk_track("youtube", "3", "Three", "", "", 10.0);
        assert!(!env.lib.has_order("liked:all"));
        env.lib.set_order("liked:all", &[t3.key(), t1.key()]);
        assert!(env.lib.has_order("liked:all"));
        let ordered = env.lib.ordered("liked:all", &[t1.clone(), t2.clone(), t3.clone()]);
        assert_eq!(
            ordered.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["3", "1", "2"]
        );
        env.lib.set_order("liked:all", &[]);
        assert!(!env.lib.has_order("liked:all"));

        assert!(env.lib.cached_lyrics(&t1.key()).is_none());
        env.lib.cache_lyrics(&t1.key(), "[00:01.00]hello", true, "lrclib");
        let lyr = env.lib.cached_lyrics(&t1.key()).unwrap();
        assert_eq!(lyr.body, "[00:01.00]hello");
        assert!(lyr.synced);
        assert_eq!(lyr.source, "lrclib");
    }

    fn write_minimal_wav(path: &Path) {
        // 0.1 s of silence, 16 bit mono
        let data_size: u32 = 8820;
        let riff_size: u32 = 36 + data_size;
        let mut buf = Vec::with_capacity(44 + data_size as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&riff_size.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // pcm
        buf.extend_from_slice(&1u16.to_le_bytes()); // mono
        buf.extend_from_slice(&44100u32.to_le_bytes()); // sample rate
        buf.extend_from_slice(&88200u32.to_le_bytes()); // byte rate
        buf.extend_from_slice(&2u16.to_le_bytes()); // block align
        buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_size.to_le_bytes());
        buf.resize(44 + data_size as usize, 0);
        fs::write(path, &buf).unwrap();
    }

    #[test]
    fn audio_tags_read_write_cover_art_and_folder_scan() {
        fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
        assert_send_sync_clone::<Library>();

        let env = TempEnv::new();
        let music_dir = env.root.join("Music").join("CoolAlbum");
        fs::create_dir_all(&music_dir).unwrap();

        let wav1 = music_dir.join("01_track.wav");
        write_minimal_wav(&wav1);
        let mut png_bytes = Vec::new();
        RgbImage::from_pixel(8, 8, Rgb([255, 128, 0]))
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();

        let mut fields = Map::new();
        fields.insert("title".into(), Value::String("Sunrise".into()));
        fields.insert("artist".into(), Value::String("Orang Band".into()));
        fields.insert("album".into(), Value::String("Citrus".into()));
        fields.insert("albumArtist".into(), Value::String("Orang Band".into()));
        fields.insert("genre".into(), Value::String("Synthpop".into()));
        fields.insert("year".into(), Value::String("2025".into()));
        fields.insert("trackNo".into(), Value::Number(3.into()));

        assert!(Library::write_tags(
            &wav1.to_string_lossy(),
            &fields,
            Some(&png_bytes),
            Some("image/png"),
        ));

        let read1 = env.lib.file_track(&wav1.to_string_lossy());
        assert_eq!(read1.title, "Sunrise");
        assert_eq!(read1.artist, "Orang Band");
        assert_eq!(read1.album, "Citrus");
        assert_eq!(read1.album_artist, "Orang Band");
        assert_eq!(read1.genre, "Synthpop");
        assert_eq!(read1.year, 2025);
        assert_eq!(read1.track_no, 3);
        assert!(read1.duration > 0.05);
        assert!(read1.art.ends_with(".png"));
        assert!(Path::new(&paths::from_file_url(&read1.art)).is_file());

        let wav2 = music_dir.join("02_untagged.wav");
        write_minimal_wav(&wav2);
        let folder_cover = music_dir.join("cover.jpg");
        RgbImage::from_pixel(4, 4, Rgb([0, 0, 255]))
            .save(&folder_cover)
            .unwrap();

        let read2 = env.lib.file_track(&wav2.to_string_lossy());
        assert_eq!(read2.title, "02_untagged");
        assert_eq!(read2.album, "CoolAlbum");
        assert!(read2.album_from_folder);
        assert_eq!(read2.art, paths::file_url(&folder_cover.to_string_lossy()));

        {
            env.lib
                .inner
                .folders
                .lock()
                .unwrap()
                .push(env.root.join("Music").to_string_lossy().replace('\\', "/"));
        }
        env.lib.rescan_sync();
        let indexed = env.lib.local_tracks("", false, "title", false, &[]);
        assert_eq!(indexed.len(), 2);
        assert_eq!(indexed[0].title, "02_untagged");
        assert_eq!(indexed[1].title, "Sunrise");

        let mut edits = Map::new();
        edits.insert("title".into(), Value::String("Sunset".into()));
        edits.insert("year".into(), Value::String("2026".into()));
        edits.insert("genre".into(), Value::String("".into()));
        assert!(env.lib.edit_tags(&indexed[1], &edits));

        let updated_db = env.lib.track(&indexed[1].key()).unwrap();
        assert_eq!(updated_db.title, "Sunset");
        assert_eq!(updated_db.year, 2026);
        assert!(updated_db.genre.is_empty());

        let updated_disk = env.lib.file_track(&wav1.to_string_lossy());
        assert_eq!(updated_disk.title, "Sunset");
        assert_eq!(updated_disk.year, 2026);
        assert!(updated_disk.genre.is_empty());

        fs::remove_file(&wav2).unwrap();
        env.lib.rescan_sync();
        let after_del = env.lib.local_tracks("", false, "", false, &[]);
        assert_eq!(after_del.len(), 1);
        assert_eq!(after_del[0].title, "Sunset");
    }
}
