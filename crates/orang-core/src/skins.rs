use crate::paths;
use crate::settings::IniStore;
use crate::tracks;
use image::{ImageReader, Rgba, RgbaImage};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, UNIX_EPOCH};
use tokio::sync::broadcast;
use zip::ZipArchive;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub frameless: bool,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default)]
    pub on_top: bool,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub min_width: i32,
    #[serde(default)]
    pub min_height: i32,
    #[serde(default)]
    pub is_wmp: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WmsNode {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<WmsNode>,
}

impl WmsNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn find(&self, tag: &str) -> Option<&WmsNode> {
        if self.tag == tag {
            return Some(self);
        }
        for c in &self.children {
            if let Some(found) = c.find(tag) {
                return Some(found);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WmpView {
    pub id: String,
    pub node: WmsNode,
    pub script: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WmpTheme {
    pub dir: String,
    pub views: Vec<WmpView>,
    pub files: Vec<String>,
}

struct WatcherState {
    watcher: RecommendedWatcher,
    watched: Vec<PathBuf>,
    _tx: mpsc::Sender<()>,
}

struct SkinsInner {
    user_dir: PathBuf,
    wmp_cache_dir: PathBuf,
    settings_path: Option<PathBuf>,
    skins: Mutex<Vec<SkinInfo>>,
    maps: Mutex<HashMap<String, Option<RgbaImage>>>,
    watcher: Mutex<Option<WatcherState>>,
    watch_enabled: bool,
    events: broadcast::Sender<()>,
}

#[derive(Clone)]
pub struct Skins {
    inner: Arc<SkinsInner>,
}

impl std::fmt::Debug for Skins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Skins")
            .field("user_dir", &self.inner.user_dir)
            .field("count", &self.skins().len())
            .finish()
    }
}

fn builtin_default() -> SkinInfo {
    SkinInfo {
        id: "default".into(),
        name: "Orang".into(),
        author: "OrangPlayer".into(),
        description: "The full player".into(),
        builtin: true,
        ..Default::default()
    }
}

fn builtin_mini() -> SkinInfo {
    SkinInfo {
        id: "mini".into(),
        name: "Mini".into(),
        author: "OrangPlayer".into(),
        description: "A small bar that stays on top".into(),
        builtin: true,
        source: "builtin:mini".into(),
        frameless: true,
        on_top: true,
        width: 380,
        height: 96,
        ..Default::default()
    }
}

fn builtin_players() -> Vec<SkinInfo> {
    vec![
        SkinInfo {
            id: "classic".into(),
            name: "Classic".into(),
            author: "OrangPlayer".into(),
            description: "Glass panel with a big round play button"
                .into(),
            builtin: true,
            source: "builtin:classic".into(),
            frameless: true,
            transparent: true,
            width: 580,
            height: 330,
            min_width: 520,
            min_height: 300,
            ..Default::default()
        },
        SkinInfo {
            id: "disc".into(),
            name: "Disc".into(),
            author: "OrangPlayer".into(),
            description: "The cover spins like a record in a round window"
                .into(),
            builtin: true,
            source: "builtin:disc".into(),
            frameless: true,
            transparent: true,
            on_top: true,
            width: 340,
            height: 340,
            min_width: 340,
            min_height: 340,
            ..Default::default()
        },
        SkinInfo {
            id: "retro".into(),
            name: "Retro".into(),
            author: "OrangPlayer".into(),
            description: "Green display and square buttons from the late 90s"
                .into(),
            builtin: true,
            source: "builtin:retro".into(),
            frameless: true,
            width: 550,
            height: 232,
            min_width: 550,
            min_height: 232,
            ..Default::default()
        },
    ]
}

impl Skins {
    pub fn new() -> Self {
        let user_dir = paths::user_skins_dir();
        paths::ensure_dir(&user_dir);
        let skins = Self::create_internal(
            user_dir,
            paths::wmp_cache_dir(),
            Some(paths::settings_file()),
            true,
        );
        skins.rescan();
        skins
    }

    pub fn new_in(
        user_dir: impl AsRef<Path>,
        wmp_cache_dir: impl AsRef<Path>,
        settings_path: Option<PathBuf>,
    ) -> Self {
        let user_dir = user_dir.as_ref().to_path_buf();
        paths::ensure_dir(&user_dir);
        let skins = Self::create_internal(
            user_dir,
            wmp_cache_dir.as_ref().to_path_buf(),
            settings_path,
            false,
        );
        skins.rescan();
        skins
    }

    fn create_internal(
        user_dir: PathBuf,
        wmp_cache_dir: PathBuf,
        settings_path: Option<PathBuf>,
        watch_enabled: bool,
    ) -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(SkinsInner {
                user_dir,
                wmp_cache_dir,
                settings_path,
                skins: Mutex::new(Vec::new()),
                maps: Mutex::new(HashMap::new()),
                watcher: Mutex::new(None),
                watch_enabled,
                events,
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<()> {
        self.inner.events.subscribe()
    }

    pub fn user_dir(&self) -> PathBuf {
        self.inner.user_dir.clone()
    }

    pub fn skins(&self) -> Vec<SkinInfo> {
        self.inner.skins.lock().unwrap().clone()
    }

    pub fn skin(&self, id: &str) -> SkinInfo {
        let list = self.inner.skins.lock().unwrap();
        if let Some(found) = list.iter().find(|s| s.id == id) {
            return found.clone();
        }
        list.first().cloned().unwrap_or_else(builtin_default)
    }

    pub fn rescan(&self) {
        let mut found = builtin_players();
        let mut seen: HashSet<String> = found.iter().map(|s| s.id.clone()).collect();

        if let Ok(rd) = fs::read_dir(&self.inner.user_dir) {
            let mut archives: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("wmz") || ext.eq_ignore_ascii_case("zip")
                            })
                })
                .collect();
            archives.sort_by_key(|p| {
                p.file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
            for archive in archives {
                for s in import_wmp(&archive, &self.inner.wmp_cache_dir) {
                    if seen.insert(s.id.clone()) {
                        found.push(s);
                    }
                }
            }
        }

        let mut ordered = Vec::with_capacity(found.len() + 2);
        ordered.push(builtin_default());
        ordered.push(builtin_mini());
        ordered.extend(found);

        *self.inner.skins.lock().unwrap() = ordered.clone();
        self.inner.maps.lock().unwrap().clear();

        if self.inner.watch_enabled {
            self.update_watcher(&ordered);
        }
        let _ = self.inner.events.send(());
    }

    fn update_watcher(&self, skins: &[SkinInfo]) {
        let mut guard = self.inner.watcher.lock().unwrap();
        if guard.is_none() {
            let (tx, rx) = mpsc::channel::<()>();
            let tx_cb = tx.clone();
            let Ok(watcher) =
                notify::recommended_watcher(move |res: notify::Result<Event>| {
                    // our own rescan opens the files too and would start another one
                    if res.is_ok_and(|e| !e.kind.is_access()) {
                        let _ = tx_cb.send(());
                    }
                })
            else {
                return;
            };
            let weak: Weak<SkinsInner> = Arc::downgrade(&self.inner);
            let _ = std::thread::Builder::new()
                .name("orang-skins-watch".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        loop {
                            match rx.recv_timeout(Duration::from_millis(500)) {
                                Ok(()) => continue,
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        if let Some(inner) = weak.upgrade() {
                            Skins { inner }.rescan();
                        } else {
                            return;
                        }
                    }
                });
            *guard = Some(WatcherState {
                watcher,
                watched: Vec::new(),
                _tx: tx,
            });
        }

        if let Some(state) = guard.as_mut() {
            for old in state.watched.drain(..) {
                let _ = state.watcher.unwatch(&old);
            }
            if state
                .watcher
                .watch(&self.inner.user_dir, RecursiveMode::NonRecursive)
                .is_ok()
            {
                state.watched.push(self.inner.user_dir.clone());
            }
            for s in skins {
                if !s.builtin && !s.dir.is_empty() {
                    let p = PathBuf::from(&s.dir);
                    if p.exists() && state.watcher.watch(&p, RecursiveMode::NonRecursive).is_ok() {
                        state.watched.push(p);
                    }
                }
            }
        }
    }

    pub fn trusted(&self, id: &str) -> bool {
        let s = self.skin(id);
        if s.builtin {
            return true;
        }
        let store = match &self.inner.settings_path {
            Some(p) => IniStore::load_from(p.clone()),
            None => IniStore::load(),
        };
        let key = format!("skins/trusted/{id}");
        store
            .get_str(&key)
            .is_some_and(|saved| saved == fingerprint(&s.dir))
    }

    pub fn trust(&self, id: &str) {
        let s = self.skin(id);
        let mut store = match &self.inner.settings_path {
            Some(p) => IniStore::load_from(p.clone()),
            None => IniStore::load(),
        };
        let key = format!("skins/trusted/{id}");
        store.set_str(&key, fingerprint(&s.dir));
        store.save();
    }

    pub fn wmp_theme(&self, dir: &str) -> WmpTheme {
        wmp_theme(dir)
    }

    pub fn import_wmp(&self, file: impl AsRef<Path>) -> Vec<SkinInfo> {
        import_wmp(file.as_ref(), &self.inner.wmp_cache_dir)
    }

    pub fn wmp_pixel(&self, path: &str, x: i32, y: i32) -> i32 {
        if x < 0 || y < 0 {
            return -1;
        }
        let mut maps = self.inner.maps.lock().unwrap();
        let entry = maps.entry(path.to_string()).or_insert_with(|| {
            ImageReader::open(path)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.decode().ok())
                .map(|img| img.to_rgba8())
        });
        let Some(img) = entry.as_ref() else {
            return -1;
        };
        let (ux, uy) = (x as u32, y as u32);
        if ux >= img.width() || uy >= img.height() {
            return -1;
        }
        let [r, g, b, _] = img.get_pixel(ux, uy).0;
        ((r as i32) << 16) | ((g as i32) << 8) | (b as i32)
    }
}

impl Default for Skins {
    fn default() -> Self {
        Self::new()
    }
}

/// changes when any file does, so an edited skin asks for trust again
pub fn fingerprint(dir: impl AsRef<Path>) -> String {
    let mut files = Vec::new();
    collect_files_recursive(dir.as_ref(), &mut HashSet::new(), &mut files);
    files.sort_by_key(|p| p.to_string_lossy().to_string());

    let mut hasher = Sha1::new();
    for f in files {
        if let Ok(bytes) = fs::read(&f) {
            hasher.update(f.to_string_lossy().as_bytes());
            hasher.update(&bytes);
        }
    }
    hex::encode(hasher.finalize())
}

fn collect_files_recursive(dir: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    if !seen.insert(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())) {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(&p, seen, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

/// utf 16 without a BOM has a zero in every second byte
pub fn read_text(path: impl AsRef<Path>) -> String {
    let Ok(data) = fs::read(path.as_ref()) else {
        return String::new();
    };
    if data.starts_with(&[0xFF, 0xFE])
        || data.starts_with(&[0xFE, 0xFF])
        || (data.len() > 1 && data[1] == 0)
    {
        let be = data.starts_with(&[0xFE, 0xFF]);
        let mut units = Vec::with_capacity(data.len() / 2);
        for chunk in data.chunks_exact(2) {
            let u = if be {
                u16::from_be_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_le_bytes([chunk[0], chunk[1]])
            };
            if u != 0xFEFF {
                units.push(u);
            }
        }
        return String::from_utf16_lossy(&units);
    }
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&data[3..]).into_owned();
    }
    data.iter().map(|&b| b as char).collect()
}

fn unescape(v: &str) -> String {
    static NUM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&#([xX]?)([0-9a-fA-F]+);").unwrap());
    let replaced = NUM.replace_all(v, |caps: &regex::Captures<'_>| {
        let radix = if caps[1].is_empty() { 10 } else { 16 };
        u32::from_str_radix(&caps[2], radix)
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_else(|| caps[0].to_string())
    });
    replaced
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// real skins are broken xml, so this accepts almost anything
pub fn parse_wms(text: &str) -> WmsNode {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<!--.*?-->|<(/?)([A-Za-z][\w:.-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>"#)
            .unwrap()
    });
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]*[^\s>/]))"#).unwrap()
    });

    let mut stack: Vec<WmsNode> = vec![WmsNode {
        tag: "#root".into(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];

    let close = |stack: &mut Vec<WmsNode>| {
        if let Some(node) = stack.pop() {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
        }
    };

    for cap in TAG.captures_iter(text) {
        let Some(tag_match) = cap.get(2) else {
            continue;
        };
        let name = tag_match.as_str().to_lowercase();
        let is_close = cap.get(1).is_some_and(|m| !m.as_str().is_empty());
        if is_close {
            for i in (1..stack.len()).rev() {
                if stack[i].tag == name {
                    while stack.len() > i {
                        close(&mut stack);
                    }
                    break;
                }
            }
            continue;
        }

        let raw_attrs = cap.get(3).map(|m| m.as_str()).unwrap_or("");
        let mut attrs = Vec::new();
        for acap in ATTR.captures_iter(raw_attrs) {
            let k = acap[1].to_lowercase();
            let raw_v = acap
                .get(2)
                .or_else(|| acap.get(3))
                .or_else(|| acap.get(4))
                .map(|m| m.as_str())
                .unwrap_or("");
            attrs.push((k, unescape(raw_v)));
        }
        stack.push(WmsNode {
            tag: name,
            attrs,
            children: Vec::new(),
        });
        // the tree is walked and dropped by recursion, so keep it shallow
        if raw_attrs.trim().ends_with('/') || stack.len() > 256 {
            close(&mut stack);
        }
    }

    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.into_iter().next().unwrap_or_default()
}

/// old JScript reads 010 as octal, strict parsers refuse it
pub fn fix_numbers(js: &str) -> String {
    let chars: Vec<char> = js.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(js.len());
    let mut last: Option<char> = None; // tells a regex from a division
    let mut i = 0;

    while i < len {
        let c = chars[i];
        let next = if i + 1 < len { Some(chars[i + 1]) } else { None };
        let mut end = i + 1;

        if c == '/' && next == Some('/') {
            end = chars[i..]
                .iter()
                .position(|&ch| ch == '\n')
                .map(|p| i + p)
                .unwrap_or(len);
        } else if c == '/' && next == Some('*') {
            let mut found = len;
            let mut j = i + 2;
            while j + 1 < len {
                if chars[j] == '*' && chars[j + 1] == '/' {
                    found = j + 2;
                    break;
                }
                j += 1;
            }
            end = found;
        } else if c == '"'
            || c == '\''
            || (c == '/'
                && last.is_none_or(|l| "(,=:[!&|?{};+-*%<>~^".contains(l)))
        {
            while end < len && chars[end] != c && chars[end] != '\n' {
                if chars[end] == '\\' {
                    end += 1;
                }
                end += 1;
            }
            end = (end + 1).min(len);
        } else if c.is_ascii_digit()
            && last.is_none_or(|l| !(l.is_alphanumeric() || l == '_' || l == '$' || l == '.'))
        {
            while end < len && (chars[end].is_alphanumeric() || chars[end] == '.') {
                end += 1;
            }
            let num: String = chars[i..end].iter().collect();
            if num.len() >= 2 && num.starts_with('0') && num.bytes().all(|b| b.is_ascii_digit()) {
                let v = i64::from_str_radix(&num, 8)
                    .or_else(|_| num.parse::<i64>())
                    .unwrap_or(0);
                out.push_str(&v.to_string());
                last = Some('0');
                i = end;
                continue;
            }
        }

        let slice_end = end.min(len);
        for &ch in &chars[i..slice_end] {
            out.push(ch);
        }
        if !c.is_whitespace() && !(c == '/' && (next == Some('/') || next == Some('*'))) {
            last = Some(chars[slice_end - 1]);
        }
        i = slice_end;
    }

    out
}

fn wms_in(dir: &Path) -> Option<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    let mut found: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wms"))
        })
        .collect();
    found.sort_by_key(|p| {
        p.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    });
    found.into_iter().next()
}

fn safe_flat_filename(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || raw.ends_with('/')
        || raw.ends_with('\\')
    {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut last = "";
    for part in raw.split(['/', '\\']) {
        if part == ".." {
            return None;
        }
        if !part.is_empty() && part != "." {
            last = part;
        }
    }
    if last.is_empty() {
        None
    } else {
        Some(last.to_lowercase())
    }
}

/// a tiny archive can unpack to fill the disk, so all skins in one file share this
const MAX_UNPACKED: u64 = if cfg!(test) { 1 << 20 } else { 512 << 20 };

fn extract_archive_flat<R: Read + Seek>(reader: R, dest: &Path, left: &mut u64) -> bool {
    let Ok(mut archive) = ZipArchive::new(reader) else {
        return false;
    };
    let tmp = dest.with_file_name(format!(
        "{}.part",
        dest.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "wmp".into())
    ));
    let _ = fs::remove_dir_all(&tmp);
    if fs::create_dir_all(&tmp).is_err() {
        return false;
    }

    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(entry_name) = entry.name() else {
            continue;
        };
        let Some(flat_name) = safe_flat_filename(&entry_name) else {
            continue;
        };
        let out_path = tmp.join(flat_name);
        if let Ok(mut out_file) = fs::File::create(&out_path) {
            // a broken entry leaves what it wrote before the error
            let _ = std::io::copy(&mut (&mut entry).take(*left), &mut out_file);
            *left -= out_file.metadata().map_or(0, |m| m.len()).min(*left);
        }
        if *left == 0 {
            let _ = fs::remove_dir_all(&tmp);
            return false;
        }
    }

    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::rename(&tmp, dest).is_err() {
        let _ = fs::create_dir_all(dest);
        if let Ok(rd) = fs::read_dir(&tmp) {
            for e in rd.flatten() {
                let target = dest.join(e.file_name());
                let _ = fs::rename(e.path(), target);
            }
        }
        let _ = fs::remove_dir_all(&tmp);
    }
    true
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

pub fn import_wmp(file: &Path, wmp_cache_dir: &Path) -> Vec<SkinInfo> {
    import_within(file, wmp_cache_dir, 0, &mut MAX_UNPACKED.clone())
}

/// a zip can hold more skins, depth stops endless nesting
fn import_within(file: &Path, wmp_cache_dir: &Path, depth: usize, left: &mut u64) -> Vec<SkinInfo> {
    if !file.is_file() || depth > 2 {
        return Vec::new();
    }
    let Ok(meta) = fs::metadata(file) else {
        return Vec::new();
    };
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let abs = if file.is_absolute() {
        file.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(file)
    } else {
        file.to_path_buf()
    };
    let key = format!("{}{}{}", abs.to_string_lossy(), size, mtime);
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    let hash_hex = hex::encode(hasher.finalize());
    let short_hash = &hash_hex[..10];
    let base_name = tracks::complete_base_name(file);
    let dir = wmp_cache_dir.join(format!("{base_name}-{short_hash}"));

    if dir.is_dir() {
        let used: u64 = fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        *left = left.saturating_sub(used);
    } else {
        let mut unpacked = false;
        // some Skins Factory files have a broken first signature
        if size < (64 << 20) {
            if let Ok(mut f) = fs::File::open(file) {
                let mut hdr = [0u8; 4];
                if f.read_exact(&mut hdr).is_ok() && &hdr[..2] != b"PK" {
                    if let Ok(mut data) = fs::read(file) {
                        if data.len() >= 4 && find_subslice(&data, b"PK\x05\x06") {
                            data[0..4].copy_from_slice(b"PK\x03\x04");
                            unpacked = extract_archive_flat(Cursor::new(data), &dir, left);
                        }
                    }
                }
            }
        }
        if !unpacked {
            if let Ok(f) = fs::File::open(file) {
                let _ = extract_archive_flat(f, &dir, left);
            }
        }
    }

    let Some(wms) = wms_in(&dir) else {
        let mut skins = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            let mut inner: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|ext| {
                                ext.eq_ignore_ascii_case("wmz") || ext.eq_ignore_ascii_case("zip")
                            })
                })
                .collect();
            inner.sort_by_key(|p| {
                p.file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
            for p in inner {
                skins.extend(import_within(&p, wmp_cache_dir, depth + 1, left));
            }
        }
        return skins;
    };

    let root = parse_wms(&read_text(&wms));
    let theme = root.find("theme");
    let Some(view) = root.find("view") else {
        return Vec::new();
    };

    let mut width = view
        .attr("width")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let mut height = view
        .attr("height")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    if width <= 0 || height <= 0 {
        if let Some(bg) = view.attr("backgroundimage").filter(|s| !s.is_empty()) {
            let bg_name = bg.split(['\\', '/']).next_back().unwrap_or(bg).to_lowercase();
            let bg_path = dir.join(bg_name);
            if let Ok((w, h)) = ImageReader::open(&bg_path)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .ok_or(())
                .and_then(|r| r.into_dimensions().map_err(|_| ()))
            {
                width = w as i32;
                height = h as i32;
            }
        }
    }

    let raw_name = theme
        .and_then(|t| t.attr("id"))
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_name);
    let cleaned = raw_name.replace('_', " ");
    let trimmed = cleaned.trim();
    let mut name = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars();
    if let Some(first) = chars.next() {
        for uc in first.to_uppercase() {
            name.push(uc);
        }
        name.push_str(chars.as_str());
    }

    let preview_path = dir.join("preview.png");
    let preview = if preview_path.is_file() {
        paths::file_url(&preview_path.to_string_lossy())
    } else {
        String::new()
    };

    vec![SkinInfo {
        id: format!("wmp:{base_name}"),
        name,
        author: theme
            .and_then(|t| t.attr("author"))
            .unwrap_or("")
            .to_string(),
        description: "Windows Media Player skin".into(),
        builtin: false,
        dir: dir.to_string_lossy().to_string(),
        source: "builtin:wmp".into(),
        preview,
        frameless: view
            .attr("titlebar")
            .is_some_and(|s| s.eq_ignore_ascii_case("false")),
        transparent: true,
        on_top: false,
        width: width.max(0),
        height: height.max(0),
        min_width: 40,
        min_height: 40,
        is_wmp: true,
    }]
}

pub fn wmp_theme(dir: &str) -> WmpTheme {
    let dir_path = Path::new(dir);
    let Some(wms) = wms_in(dir_path) else {
        return WmpTheme {
            dir: dir.to_string(),
            views: Vec::new(),
            files: list_files(dir_path),
        };
    };
    let root = parse_wms(&read_text(&wms));
    let mut views = Vec::new();
    if let Some(theme) = root.find("theme") {
        for child in &theme.children {
            if child.tag != "view" {
                continue;
            }
            let mut scripts = Vec::new();
            if let Some(sf) = child.attr("scriptfile") {
                for part in sf.split(';') {
                    let trimmed = part.trim();
                    if trimmed.is_empty()
                        || trimmed
                            .get(..6)
                            .is_some_and(|p| p.eq_ignore_ascii_case("res://"))
                    {
                        continue;
                    }
                    let fname = trimmed
                        .split(['\\', '/'])
                        .next_back()
                        .unwrap_or(trimmed)
                        .to_lowercase();
                    scripts.push(fix_numbers(&read_text(dir_path.join(fname))));
                }
            }
            views.push(WmpView {
                id: child.attr("id").unwrap_or("").to_string(),
                node: child.clone(),
                script: scripts.join("\n;\n"),
            });
        }
    }
    WmpTheme {
        dir: dir.to_string(),
        views,
        files: list_files(dir_path),
    }
}

fn list_files(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    files.sort();
    files
}

fn parse_rgb_hex(s: &str) -> Option<(u8, u8, u8)> {
    let clean = s.trim().trim_start_matches('#');
    if clean.is_empty() {
        return None;
    }
    let val = u32::from_str_radix(clean, 16).ok()?;
    Some((
        ((val >> 16) & 0xFF) as u8,
        ((val >> 8) & 0xFF) as u8,
        (val & 0xFF) as u8,
    ))
}

/// colors match within 3, old skins are not exact
pub fn wmp_process_image(
    path: &str,
    keys_hex: &[&str],
    map_path: Option<&str>,
    map_color_hex: Option<&str>,
    shape_color_hex: Option<&str>,
) -> Option<RgbaImage> {
    let mut img = ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .to_rgba8();

    let mut keys: Vec<(u8, u8, u8)> = Vec::new();
    for entry in keys_hex {
        for part in entry.split(',') {
            if let Some(rgb) = parse_rgb_hex(part) {
                keys.push(rgb);
            }
        }
    }

    let is_shape = shape_color_hex.is_some();
    if let Some(shape_hex) = shape_color_hex {
        keys.clear();
        if let Some(rgb) = parse_rgb_hex(shape_hex) {
            keys.push(rgb);
        }
    }

    let map: Option<RgbaImage> = map_path
        .filter(|s| !s.is_empty())
        .and_then(|mp| {
            ImageReader::open(mp)
                .ok()?
                .with_guessed_format()
                .ok()?
                .decode()
                .ok()
        })
        .map(|m| m.to_rgba8());
    let map_color = map_color_hex.and_then(parse_rgb_hex).unwrap_or((0, 0, 0));

    let keyed = |p: [u8; 4]| -> bool {
        keys.iter().any(|&(kr, kg, kb)| {
            (p[0] as i32 - kr as i32).abs() <= 3
                && (p[1] as i32 - kg as i32).abs() <= 3
                && (p[2] as i32 - kb as i32).abs() <= 3
        })
    };

    for (x, y, px) in img.enumerate_pixels_mut() {
        let p = px.0;
        if is_shape {
            *px = if keyed(p) {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([255, 255, 255, 255])
            };
        } else {
            let map_mismatch = map.as_ref().is_some_and(|m| {
                x >= m.width()
                    || y >= m.height()
                    || {
                        let mp = m.get_pixel(x, y).0;
                        (mp[0], mp[1], mp[2]) != map_color
                    }
            });
            if keyed(p) || map_mismatch {
                *px = Rgba([0, 0, 0, 0]);
            }
        }
    }

    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn very_deep_skin_file_is_flattened() {
        let mut node = &parse_wms(&"<view>".repeat(200_000));
        let mut depth = 0;
        while let Some(c) = node.children.first() {
            node = c;
            depth += 1;
        }
        assert!(depth <= 257, "{depth}");
    }

    fn write_zip(dest: &Path, entries: &[(&str, &[u8])]) {
        let file = fs::File::create(dest).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for &(name, bytes) in entries {
            zip.start_file(name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_tiny_skin_file_cannot_fill_the_disk() {
        let root = std::env::temp_dir().join(format!("orang_bomb_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let size_of = |dir: &Path| -> u64 {
            let mut files = Vec::new();
            collect_files_recursive(dir, &mut HashSet::new(), &mut files);
            files.iter().map(|f| f.metadata().unwrap().len()).sum()
        };

        let one = root.join("one.wmz");
        write_zip(&one, &[("a.wms", b"<theme><view/></theme>"), ("a.bmp", &vec![0; 20 << 20])]);
        assert!(one.metadata().unwrap().len() < 100_000);
        assert!(import_wmp(&one, &root.join("c1")).is_empty());
        assert!(size_of(&root.join("c1")) <= MAX_UNPACKED);

        // every skin fits, all of them together dont
        let part = root.join("part.wmz");
        write_zip(&part, &[("a.wms", b"<theme><view/></theme>"), ("a.bmp", &vec![0; 700 << 10])]);
        let part = fs::read(part).unwrap();
        let names: Vec<String> = (0..20).map(|i| format!("{i}.wmz")).collect();
        let many = root.join("many.zip");
        write_zip(&many, &names.iter().map(|n| (n.as_str(), part.as_slice())).collect::<Vec<_>>());
        for _ in 0..3 {
            assert_eq!(import_wmp(&many, &root.join("c2")).len(), 1);
        }
        assert!(size_of(&root.join("c2")) <= MAX_UNPACKED);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_wms_and_fix_numbers() {
        let root = parse_wms(
            r#"<!-- <view id="commented"> -->
        <THEME author="A &amp; B"><View id="v" cursor="hand"onClick="if(a>b)x();" visible="false" visible="true">
        <button id='b' image=up.bmp/></subview><Text value="x"></text></view></theme>"#,
        );
        let theme = &root.children[0];
        assert_eq!(theme.tag, "theme");
        assert_eq!(theme.attr("author"), Some("A & B"));

        let view = &theme.children[0];
        assert_eq!(view.tag, "view");
        assert_eq!(view.attr("id"), Some("v"));
        assert_eq!(view.attr("cursor"), Some("hand"));
        assert_eq!(view.attr("onclick"), Some("if(a>b)x();"));
        let visible_vals: Vec<&str> = view
            .attrs
            .iter()
            .filter(|(k, _)| k == "visible")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(visible_vals, vec!["false", "true"]);

        let kids = &view.children;
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].tag, "button");
        assert_eq!(kids[0].attr("image"), Some("up.bmp"));
        assert_eq!(kids[1].tag, "text");

        assert_eq!(
            fix_numbers(
                "if (h==00) x = 010 + 08 + 0 + 0.5 + 0x1F; s = \"00:00\"; // 00\nr = /00/; y = a/02"
            ),
            "if (h==0) x = 8 + 8 + 0 + 0.5 + 0x1F; s = \"00:00\"; // 00\nr = /00/; y = a/2"
        );
        assert_eq!(fix_numbers("/* 010 */ a = 010;"), "/* 010 */ a = 8;");

        let ent = parse_wms(r#"<text value="&#65;&#x42;&lt;&gt;&quot;&apos;&amp;"/>"#);
        assert_eq!(ent.children[0].attr("value"), Some("AB<>\"'&"));
    }

    #[test]
    fn wmz_and_collection_zip() {
        let root =
            std::env::temp_dir().join(format!("orang_skins_test_{}", uuid::Uuid::new_v4()));
        let user_dir = root.join("skins");
        let wmp_cache = root.join("wmp");
        let settings_path = root.join("orangplayer.conf");
        fs::create_dir_all(&user_dir).unwrap();

        let mut bmp_bytes = Vec::new();
        let img = RgbImage::from_pixel(30, 20, Rgb([10, 20, 30]));
        img.write_to(&mut Cursor::new(&mut bmp_bytes), ImageFormat::Bmp)
            .unwrap();

        let wms_bytes = br#"<theme author="me"><view titleBar="false" backgroundImage="Back.bmp" scriptFile="Test.JS;res://wmploc.dll/RT_TEXT/#132"></view></theme>"#;
        let js_bytes = b"var x = 1;";

        let wmz_path = user_dir.join("Test Skin.wmz");
        write_zip(
            &wmz_path,
            &[
                ("My Skin/Test.WMS", wms_bytes),
                ("My Skin/test.js", js_bytes),
                ("My Skin/back.BMP", &bmp_bytes),
            ],
        );

        let skins = Skins::new_in(&user_dir, &wmp_cache, Some(settings_path.clone()));
        let ids: Vec<String> = skins.skins().into_iter().map(|s| s.id).collect();
        assert!(ids.contains(&"default".into()));
        assert!(ids.contains(&"mini".into()));
        assert!(ids.contains(&"classic".into()));
        assert!(ids.contains(&"disc".into()));
        assert!(ids.contains(&"retro".into()));

        let s = skins.skin("wmp:Test Skin");
        assert_eq!(s.id, "wmp:Test Skin");
        assert_eq!(s.width, 30);
        assert_eq!(s.height, 20);
        assert!(s.frameless);
        assert!(s.is_wmp);
        assert_eq!(s.author, "me");

        let t = skins.wmp_theme(&s.dir);
        assert_eq!(t.views.len(), 1);
        assert_eq!(t.views[0].script, "var x = 1;");
        assert!(t.files.contains(&"back.bmp".to_string()));

        assert!(skins.trusted("default"));
        assert!(!skins.trusted("wmp:Test Skin"));
        skins.trust("wmp:Test Skin");
        assert!(skins.trusted("wmp:Test Skin"));

        let wmz_raw = fs::read(&wmz_path).unwrap();
        fs::remove_file(&wmz_path).unwrap();
        let col_path = user_dir.join("collection.zip");
        write_zip(
            &col_path,
            &[("First_One.wmz", &wmz_raw), ("second.wmz", &wmz_raw)],
        );
        skins.rescan();
        let names: Vec<String> = skins
            .skins()
            .into_iter()
            .filter(|sk| sk.id.starts_with("wmp:"))
            .map(|sk| sk.name)
            .collect();
        assert_eq!(names, vec!["First one".to_string(), "Second".to_string()]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn watcher_ignores_reads_but_sees_new_files() {
        let root = std::env::temp_dir().join(format!("orang_skins_watch_{}", uuid::Uuid::new_v4()));
        let user_dir = root.join("skins");
        fs::create_dir_all(&user_dir).unwrap();
        fs::write(user_dir.join("a.txt"), "x").unwrap();
        let skins = Skins::create_internal(user_dir.clone(), root.join("cache"), None, true);
        skins.rescan();
        let mut rx = skins.subscribe();
        fs::read(user_dir.join("a.txt")).unwrap();
        assert!(fs::read_dir(&user_dir).unwrap().count() > 0);
        std::thread::sleep(Duration::from_millis(1200));
        assert!(rx.try_recv().is_err(), "reading the folder must not trigger a rescan");
        fs::write(user_dir.join("b.txt"), "y").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(rx.try_recv().is_ok(), "a new file must trigger a rescan");
        assert!(rx.try_recv().is_err(), "and only one");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn read_text_encodings_broken_pk_and_image_processing() {
        let root =
            std::env::temp_dir().join(format!("orang_skins_extra_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();

        let le_path = root.join("le.txt");
        let mut le = vec![0xFFu8, 0xFE];
        for u in "Hi!".encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        fs::write(&le_path, &le).unwrap();
        assert_eq!(read_text(&le_path), "Hi!");

        let le_nobom_path = root.join("le_nobom.txt");
        let mut le_nobom = Vec::new();
        for u in "AB".encode_utf16() {
            le_nobom.extend_from_slice(&u.to_le_bytes());
        }
        fs::write(&le_nobom_path, &le_nobom).unwrap();
        assert_eq!(read_text(&le_nobom_path), "AB");

        let be_path = root.join("be.txt");
        let mut be = vec![0xFEu8, 0xFF];
        for u in "Ok".encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        fs::write(&be_path, &be).unwrap();
        assert_eq!(read_text(&be_path), "Ok");

        let u8_path = root.join("u8.txt");
        let mut u8b = vec![0xEF, 0xBB, 0xBF];
        u8b.extend_from_slice("café".as_bytes());
        fs::write(&u8_path, &u8b).unwrap();
        assert_eq!(read_text(&u8_path), "café");

        let l1_path = root.join("l1.txt");
        fs::write(&l1_path, &[0xA9, b' ', b'0', b'1']).unwrap();
        assert_eq!(read_text(&l1_path), "© 01");

        let wmz_path = root.join("broken.wmz");
        write_zip(
            &wmz_path,
            &[
                ("../evil.txt", b"nope"),
                ("skin.wms", b"<theme><view width=\"10\" height=\"10\"/></theme>"),
            ],
        );
        let mut broken_bytes = fs::read(&wmz_path).unwrap();
        broken_bytes[0..4].copy_from_slice(b"XXXX");
        fs::write(&wmz_path, &broken_bytes).unwrap();
        let wmp_cache = root.join("wmp");
        let imported = import_wmp(&wmz_path, &wmp_cache);
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].width, 10);
        assert!(!root.join("evil.txt").exists());
        assert!(!Path::new(&imported[0].dir).join("evil.txt").exists());

        let img_path = root.join("src.png");
        let mut src = RgbaImage::new(3, 1);
        src.put_pixel(0, 0, Rgba([255, 0, 255, 255]));
        src.put_pixel(1, 0, Rgba([253, 2, 254, 255]));
        src.put_pixel(2, 0, Rgba([10, 20, 30, 255]));
        src.save(&img_path).unwrap();

        let map_path = root.join("map.png");
        let mut map = RgbaImage::new(3, 1);
        map.put_pixel(0, 0, Rgba([0, 255, 0, 255]));
        map.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
        map.put_pixel(2, 0, Rgba([0, 255, 0, 255]));
        map.save(&map_path).unwrap();

        let skins = Skins::new_in(root.join("u"), root.join("c"), None);
        assert_eq!(
            skins.wmp_pixel(&img_path.to_string_lossy(), 2, 0),
            0x0A141E
        );
        assert_eq!(skins.wmp_pixel(&img_path.to_string_lossy(), 99, 0), -1);

        let keyed = wmp_process_image(
            &img_path.to_string_lossy(),
            &["ff00ff"],
            Some(&map_path.to_string_lossy()),
            Some("00ff00"),
            None,
        )
        .unwrap();
        assert_eq!(keyed.get_pixel(0, 0).0[3], 0);
        assert_eq!(keyed.get_pixel(1, 0).0[3], 0);
        assert_eq!(keyed.get_pixel(2, 0).0, [10, 20, 30, 255]);

        let shape = wmp_process_image(
            &img_path.to_string_lossy(),
            &[],
            None,
            None,
            Some("ff00ff"),
        )
        .unwrap();
        assert_eq!(shape.get_pixel(0, 0).0, [0, 0, 0, 0]);
        assert_eq!(shape.get_pixel(1, 0).0, [0, 0, 0, 0]);
        assert_eq!(shape.get_pixel(2, 0).0, [255, 255, 255, 255]);

        let _ = fs::remove_dir_all(&root);
    }
}
