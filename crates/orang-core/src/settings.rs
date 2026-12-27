use crate::paths;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Default)]
pub struct IniStore {
    /// kept as written, a list and a quoted text look the same once decoded
    sections: BTreeMap<String, BTreeMap<String, String>>,
    path: PathBuf,
}

impl IniStore {
    pub fn load() -> Self {
        Self::load_from(paths::settings_file())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut store = Self {
            sections: BTreeMap::new(),
            path: path.clone(),
        };
        // one bad byte must not throw all settings away
        if let Ok(content) = fs::read(&path) {
            store.parse(&String::from_utf8_lossy(&content));
        }
        store
    }

    fn parse(&mut self, content: &str) {
        let mut current = "General".to_string();
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                current = line[1..line.len() - 1].trim().to_string();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = unescape_key(k.trim());
                let val = v.trim().to_string();
                self.sections
                    .entry(current.clone())
                    .or_default()
                    .insert(key, val);
            }
        }
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = String::new();
        for (section, entries) in &self.sections {
            if entries.is_empty() {
                continue;
            }
            out.push('[');
            out.push_str(section);
            out.push_str("]\n");
            for (k, v) in entries {
                out.push_str(&escape_key(k));
                out.push('=');
                out.push_str(v);
                out.push('\n');
            }
            out.push('\n');
        }
        static SAVING: Mutex<()> = Mutex::new(());
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = self.path.with_extension("conf.tmp");
        if fs::write(&tmp, out).is_ok() {
            let _ = paths::replace(&tmp, &self.path);
        }
    }

    fn split_key(full: &str) -> (&str, &str) {
        if let Some((sec, k)) = full.split_once('/') {
            (sec, k)
        } else {
            ("General", full)
        }
    }

    pub fn contains(&self, full_key: &str) -> bool {
        let (sec, k) = Self::split_key(full_key);
        self.sections
            .get(sec)
            .map(|m| m.contains_key(k))
            .unwrap_or(false)
    }

    pub fn wmp_prefs(&self, skin_id: &str) -> HashMap<String, String> {
        let saved = self.sections.get(&wmp_category(skin_id));
        saved.into_iter().flatten().map(|(k, v)| (k.clone(), unquote_value(v))).collect()
    }

    fn get_raw(&self, full_key: &str) -> Option<&str> {
        let (sec, k) = Self::split_key(full_key);
        self.sections.get(sec).and_then(|m| m.get(k)).map(|s| s.as_str())
    }

    fn set_raw(&mut self, full_key: &str, raw: String) {
        let (sec, k) = Self::split_key(full_key);
        self.sections
            .entry(sec.to_string())
            .or_default()
            .insert(k.to_string(), raw);
    }

    pub fn get_str(&self, full_key: &str) -> Option<String> {
        self.get_raw(full_key).map(unquote_value)
    }

    pub fn set_str(&mut self, full_key: &str, value: impl Into<String>) {
        self.set_raw(full_key, quote_value(&value.into()));
    }

    pub fn remove(&mut self, full_key: &str) {
        let (sec, k) = Self::split_key(full_key);
        if let Some(m) = self.sections.get_mut(sec) {
            m.remove(k);
        }
    }

    pub fn get_bool(&self, full_key: &str, default: bool) -> bool {
        match self.get_str(full_key) {
            Some(s) => matches!(s.to_ascii_lowercase().as_str(), "true" | "1" | "yes"),
            None => default,
        }
    }

    pub fn set_bool(&mut self, full_key: &str, v: bool) {
        self.set_str(full_key, if v { "true" } else { "false" });
    }

    pub fn get_f64(&self, full_key: &str, default: f64) -> f64 {
        self.get_str(full_key)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }

    pub fn set_f64(&mut self, full_key: &str, v: f64) {
        self.set_str(full_key, format!("{v}"));
    }

    pub fn get_string_list(&self, full_key: &str) -> Option<Vec<String>> {
        let raw = self.get_raw(full_key)?;
        if raw.is_empty() || raw == "@Invalid()" {
            return Some(Vec::new());
        }
        // a json array or the comma list of QSettings
        if raw.starts_with('[') {
            if let Ok(v) = serde_json::from_str::<Vec<String>>(raw) {
                return Some(v);
            }
        }
        Some(parse_qsettings_list(raw))
    }

    pub fn set_string_list(&mut self, full_key: &str, items: &[String]) {
        if items.is_empty() {
            self.set_raw(full_key, "@Invalid()".into());
        } else {
            let joined = items
                .iter()
                .map(|s| {
                    if s.contains([',', '"', '\\', ';', '\n', '\r']) || s.trim() != s {
                        quoted(s)
                    } else {
                        s.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            self.set_raw(full_key, joined);
        }
    }
}

fn parse_qsettings_list(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '\\' {
                match chars.next() {
                    Some('n') => cur.push('\n'),
                    Some('r') => cur.push('\r'),
                    Some(n) => cur.push(n),
                    None => {}
                }
            } else if c == '"' {
                in_quotes = false;
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            let item = cur.trim().to_string();
            if !item.is_empty() {
                out.push(item);
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    let item = cur.trim().to_string();
    if !item.is_empty() {
        out.push(item);
    }
    out
}

/// same rules as QSettings, letters it cant hold become %XX or %UXXXX
fn escape_key(k: &str) -> String {
    let mut out = String::with_capacity(k.len());
    for u in k.encode_utf16() {
        match u8::try_from(u) {
            Ok(b'/') => out.push('\\'),
            Ok(b) if b.is_ascii_alphanumeric() || b"_-.".contains(&b) => out.push(b as char),
            Ok(b) => out.push_str(&format!("%{b:02X}")),
            Err(_) => out.push_str(&format!("%U{u:04X}")),
        }
    }
    out
}

fn unescape_key(k: &str) -> String {
    let mut out: Vec<u16> = Vec::with_capacity(k.len());
    let mut rest = k;
    while let Some(c) = rest.chars().next() {
        let hex = |from: usize, to: usize| {
            rest.get(from..to).and_then(|h| u16::from_str_radix(h, 16).ok())
        };
        let (unit, len) = match c {
            '%' if rest.starts_with("%U") => (hex(2, 6), 6),
            '%' => (hex(1, 3), 3),
            '\\' => (Some(u16::from(b'/')), 1),
            _ => (None, 1),
        };
        if let Some(u) = unit {
            out.push(u);
            rest = &rest[len..];
        } else {
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
            rest = &rest[c.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&out)
}

fn quoted(v: &str) -> String {
    format!(
        "\"{}\"",
        v.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    )
}

fn quote_value(v: &str) -> String {
    if v.starts_with([' ', '"']) || v.ends_with(' ') || v.contains(['\n', '\r', ';']) {
        quoted(v)
    } else {
        v.to_string()
    }
}

fn unquote_value(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        v.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub store: IniStore,
    pub preset: String,
    pub reduce_motion: bool,
    pub snow: bool,
    pub heavy_snow: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub audio_only: bool,
    pub visualizer: bool,
    pub bar_visualizer: bool,
    pub trim_silence: bool,
    pub eq: [f64; 10],
    pub song_speeds: BTreeMap<String, f64>,
    pub crossfade: f64,
    pub sponsor_block: bool,
    pub skin: String,
    pub last_page: String,
    pub onboarded: bool,
    pub shuffled_lists: Vec<String>,
    pub radio: String,
    /// track keys, newest first
    pub searched_songs: Vec<String>,
    pub library_sort: String,
    pub library_reverse: bool,
    pub library_sources: Vec<String>,
    pub folders: Vec<String>,
    pub download_folder: String,
    pub auto_liked: bool,
    pub audio_format: String,
    pub video_format: String,
    pub discord_enabled: bool,
}

impl AppSettings {
    pub fn load() -> Self {
        Self::from_store(IniStore::load())
    }

    pub fn from_store(mut store: IniStore) -> Self {
        let music = paths::music_dir();
        let old_downloads = music.join("Orang Player");
        if !store.contains("downloads/folder") && old_downloads.exists() {
            store.set_str("downloads/folder", old_downloads.to_string_lossy().to_string());
            store.save();
        }

        let default_download = music.join("OrangPlayer").to_string_lossy().to_string();
        let download_folder = store
            .get_str("downloads/folder")
            .filter(|s| !s.is_empty())
            .unwrap_or(default_download);

        let folders = if let Some(list) = store.get_string_list("library/folders") {
            list
        } else if music.is_dir() {
            vec![music.to_string_lossy().to_string()]
        } else {
            Vec::new()
        };

        let eq_vec: Vec<f64> = store
            .get_str("ui/eq")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| vec![0.0; 10]);
        let mut eq = [0.0; 10];
        for (i, v) in eq_vec.into_iter().take(10).enumerate() {
            eq[i] = v;
        }

        let song_speeds = store
            .get_str("ui/songSpeeds")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let shuffled_lists = store
            .get_str("ui/shuffledLists")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        // older versions kept the typed words here
        store.remove("ui/recentSearches");
        let searched_songs = store
            .get_str("ui/searchedSongs")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let library_sources = store
            .get_str("ui/librarySources")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let mut audio_format = store
            .get_str("downloads/audioFormat")
            .as_deref().unwrap_or("mp3")
            .to_string();
        if !["mp3", "flac", "m4a", "wav"].contains(&audio_format.as_str()) {
            audio_format = "mp3".to_string();
        }
        let mut video_format = store
            .get_str("downloads/videoFormat")
            .as_deref().unwrap_or("mp4")
            .to_string();
        if !["mp4", "mkv"].contains(&video_format.as_str()) {
            video_format = "mp4".to_string();
        }

        Self {
            preset: store
                .get_str("theme/preset")
                .as_deref().unwrap_or("orang-dark")
                .to_string(),
            reduce_motion: store.get_bool("theme/reduceMotion", false),
            snow: store.get_bool("theme/snow", true),
            heavy_snow: store.get_bool("theme/heavySnow", false),
            volume: store.get_f64("ui/volume", 80.0).clamp(0.0, 100.0),
            muted: store.get_bool("ui/muted", false),
            speed: store.get_f64("ui/speed", 1.0).clamp(0.25, 4.0),
            audio_only: store.get_bool("ui/audioOnly", false),
            visualizer: store.get_bool("ui/visualizer", true),
            bar_visualizer: store.get_bool("ui/barVisualizer", false),
            trim_silence: store.get_bool("ui/trimSilence", false),
            eq,
            song_speeds,
            crossfade: store.get_f64("ui/crossfade", 0.0).clamp(0.0, 12.0),
            sponsor_block: store.get_bool("ui/sponsorBlock", true),
            skin: store.get_str("ui/skin").as_deref().unwrap_or("default").to_string(),
            last_page: store.get_str("ui/lastPage").as_deref().unwrap_or("home").to_string(),
            onboarded: store.get_bool("ui/onboarded", false),
            shuffled_lists,
            radio: store.get_str("ui/radio").as_deref().unwrap_or("ytmusic").to_string(),
            searched_songs,
            library_sort: store.get_str("ui/librarySort").as_deref().unwrap_or("").to_string(),
            library_reverse: store.get_bool("ui/libraryReverse", false),
            library_sources,
            folders,
            download_folder,
            auto_liked: store.get_bool("downloads/autoLiked", false),
            audio_format,
            video_format,
            discord_enabled: store.get_bool("discord/enabled", false),
            store,
        }
    }

    pub fn save(&mut self) {
        self.store.set_str("theme/preset", self.preset.clone());
        self.store.set_bool("theme/reduceMotion", self.reduce_motion);
        self.store.set_bool("theme/snow", self.snow);
        self.store.set_bool("theme/heavySnow", self.heavy_snow);

        self.store.set_f64("ui/volume", self.volume);
        self.store.set_bool("ui/muted", self.muted);
        self.store.set_f64("ui/speed", self.speed);
        self.store.set_bool("ui/audioOnly", self.audio_only);
        self.store.set_bool("ui/visualizer", self.visualizer);
        self.store.set_bool("ui/barVisualizer", self.bar_visualizer);
        self.store.set_bool("ui/trimSilence", self.trim_silence);
        self.store.set_str(
            "ui/eq",
            serde_json::to_string(&self.eq.to_vec()).unwrap_or_else(|_| "[0,0,0,0,0,0,0,0,0,0]".into()),
        );
        self.store.set_str(
            "ui/songSpeeds",
            serde_json::to_string(&self.song_speeds).unwrap_or_else(|_| "{}".into()),
        );
        self.store.set_f64("ui/crossfade", self.crossfade);
        self.store.set_bool("ui/sponsorBlock", self.sponsor_block);
        self.store.set_str("ui/skin", self.skin.clone());
        self.store.set_str("ui/lastPage", self.last_page.clone());
        self.store.set_bool("ui/onboarded", self.onboarded);
        self.store.set_str(
            "ui/shuffledLists",
            serde_json::to_string(&self.shuffled_lists).unwrap_or_else(|_| "[]".into()),
        );
        self.store.set_str("ui/radio", self.radio.clone());
        self.store.set_str(
            "ui/searchedSongs",
            serde_json::to_string(&self.searched_songs).unwrap_or_else(|_| "[]".into()),
        );
        self.store.set_str("ui/librarySort", self.library_sort.clone());
        self.store.set_bool("ui/libraryReverse", self.library_reverse);
        self.store.set_str(
            "ui/librarySources",
            serde_json::to_string(&self.library_sources).unwrap_or_else(|_| "[]".into()),
        );

        self.store.set_string_list("library/folders", &self.folders);

        self.store
            .set_str("downloads/folder", self.download_folder.clone());
        self.store.set_bool("downloads/autoLiked", self.auto_liked);
        self.store
            .set_str("downloads/audioFormat", self.audio_format.clone());
        self.store
            .set_str("downloads/videoFormat", self.video_format.clone());

        self.store.set_bool("discord/enabled", self.discord_enabled);
        self.store.save();
    }

    pub fn is_shuffled(&self, list_id: &str) -> bool {
        !list_id.is_empty() && self.shuffled_lists.iter().any(|x| x == list_id)
    }

    pub fn set_shuffled(&mut self, list_id: &str, on: bool) {
        if list_id.is_empty() || self.is_shuffled(list_id) == on {
            return;
        }
        self.shuffled_lists.retain(|x| x != list_id);
        if on {
            self.shuffled_lists.push(list_id.to_string());
        }
        self.save();
    }

    pub fn remember_song(&mut self, key: &str) {
        self.searched_songs.retain(|k| k != key);
        self.searched_songs.insert(0, key.to_string());
        self.searched_songs.truncate(20);
        self.save();
    }

    pub fn forget_song(&mut self, key: Option<&str>) {
        match key {
            None => self.searched_songs.clear(),
            Some(key) => self.searched_songs.retain(|k| k != key),
        }
        self.save();
    }

    pub fn skin_trusted_hash(&self, skin_id: &str) -> Option<String> {
        let k = format!("skins/trusted/{skin_id}");
        self.store.get_str(&k)
    }

    pub fn set_skin_trusted_hash(&mut self, skin_id: &str, hash: &str) {
        let k = format!("skins/trusted/{skin_id}");
        self.store.set_str(&k, hash);
        self.store.save();
    }

    pub fn wmp_pref(&self, skin_id: &str, key: &str) -> Option<String> {
        let cat = wmp_category(skin_id);
        self.store.get_str(&format!("{cat}/{key}"))
    }

    pub fn set_wmp_pref(&mut self, skin_id: &str, key: &str, val: &str) {
        let cat = wmp_category(skin_id);
        self.store.set_str(&format!("{cat}/{key}"), val);
        self.store.save();
    }
}

fn wmp_category(skin_id: &str) -> String {
    let cleaned: String = skin_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    format!("wmp-{cleaned}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_keys_survive_a_save() {
        let path = std::env::temp_dir().join(format!("orang_ini_{}.conf", uuid::Uuid::new_v4()));
        let lists: [&[&str]; 4] = [
            &["/a, b", "/c, d"],
            &["/only, one"],
            &["/x;y", "/pla\"in", "/back\\slash"],
            &["/m\u{16b}zika/\u{9f8d}"],
        ];
        for list in lists {
            let list: Vec<String> = list.iter().map(|s| s.to_string()).collect();
            let mut s = IniStore::load_from(path.clone());
            s.set_string_list("library/folders", &list);
            s.set_str("ui/lastPage", "\"quoted\"; text");
            s.set_str("skins/trusted/\u{c5}=\u{17e}% a/b", "yes");
            s.save();
            let s = IniStore::load_from(path.clone());
            assert_eq!(s.get_string_list("library/folders"), Some(list));
            assert_eq!(s.get_str("ui/lastPage").as_deref(), Some("\"quoted\"; text"));
            assert_eq!(s.get_str("skins/trusted/\u{c5}=\u{17e}% a/b").as_deref(), Some("yes"));
        }
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn searched_songs_are_newest_first_without_doubles() {
        let path = std::env::temp_dir().join(format!("orang_ini_{}.conf", uuid::Uuid::new_v4()));
        fs::write(&path, "[ui]\nrecentSearches=[\"old words\"]\nvolume=40\n").unwrap();
        let load = || AppSettings::from_store(IniStore::load_from(path.clone()));
        let key = |i: usize| format!("local:C:\\m\\{i}; \"x\", y.mp3");
        let mut s = load();
        assert_eq!((s.searched_songs.len(), s.volume), (0, 40.0));
        (0..30).for_each(|i| s.remember_song(&key(i)));
        s.remember_song(&key(25));
        let mut s = load();
        assert!(!s.store.contains("ui/recentSearches"));
        assert_eq!(s.searched_songs.len(), 20);
        assert_eq!(s.searched_songs[..3], [key(25), key(29), key(28)]);
        assert_eq!(s.searched_songs[19], key(10));
        s.forget_song(Some(&key(29)));
        assert_eq!(load().searched_songs[..2], [key(25), key(28)]);
        s.forget_song(None);
        assert!(load().searched_songs.is_empty());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn reads_qt_files_and_bad_bytes() {
        let path = std::env::temp_dir().join(format!("orang_ini_{}.conf", uuid::Uuid::new_v4()));
        fs::write(&path, b"[library]\nfolders=\"/a, b\", /c\n[wmp-x]\n%C5%U017E%20k=1\nbad=\xff\n[ui]\nvolume=40\n").unwrap();
        let s = IniStore::load_from(path.clone());
        assert_eq!(s.get_string_list("library/folders"), Some(vec!["/a, b".to_string(), "/c".to_string()]));
        assert_eq!(s.get_str("wmp-x/\u{c5}\u{17e} k").as_deref(), Some("1"));
        assert_eq!(s.get_f64("ui/volume", 0.0), 40.0);
        assert_eq!(s.wmp_prefs("x").len(), 2);
        let _ = fs::remove_file(&path);
    }
}
