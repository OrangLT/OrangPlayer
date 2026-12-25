use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, RwLock};

static BASE_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);
static TEST_ROOT_LOCK: Mutex<()> = Mutex::new(());

/// tests share one root, so they take turns
pub struct TestRootGuard {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for TestRootGuard {
    fn drop(&mut self) {
        set_test_root(None);
    }
}

pub fn lock_test_root(root: PathBuf) -> TestRootGuard {
    let lock = TEST_ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_test_root(Some(root));
    TestRootGuard { _lock: lock }
}

pub fn set_test_root(root: Option<PathBuf>) {
    *BASE_OVERRIDE.write().unwrap() = root;
}

fn override_sub(sub: &str) -> Option<PathBuf> {
    let root = BASE_OVERRIDE.read().unwrap().clone();
    // a test without its own folder must never reach the real ones
    #[cfg(test)]
    let root = root.or_else(|| Some(std::env::temp_dir().join(format!("orang_test_stray_{}", std::process::id()))));
    root.map(|r| r.join(sub))
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_base_dir() -> PathBuf {
    if let Some(p) = override_sub("config") {
        return p;
    }
    // next to the library, like in the qt version
    #[cfg(windows)]
    return data_base_dir();
    #[cfg(not(windows))]
    dirs::config_dir().unwrap_or_else(|| home_dir().join(".config"))
}

pub fn data_base_dir() -> PathBuf {
    if let Some(p) = override_sub("data") {
        return p;
    }
    dirs::data_local_dir().unwrap_or_else(|| home_dir().join(".local/share"))
}

pub fn cache_base_dir() -> PathBuf {
    if let Some(p) = override_sub("cache") {
        return p;
    }
    // windows has no cache folder of its own, this is the one qt used
    #[cfg(windows)]
    return data_base_dir().join("cache");
    #[cfg(not(windows))]
    dirs::cache_dir().unwrap_or_else(|| home_dir().join(".cache"))
}

pub fn config_dir() -> PathBuf {
    config_base_dir().join("orangplayer")
}

pub fn data_dir() -> PathBuf {
    data_base_dir().join("orangplayer")
}

pub fn cache_dir() -> PathBuf {
    cache_base_dir().join("orangplayer")
}

pub fn music_dir() -> PathBuf {
    if let Some(p) = override_sub("music") {
        return p;
    }
    dirs::audio_dir().unwrap_or_else(|| home_dir().join("Music"))
}

pub fn runtime_dir() -> PathBuf {
    if let Some(p) = override_sub("runtime") {
        return p;
    }
    // not the shared temp folder, another user could answer there first
    dirs::runtime_dir().unwrap_or_else(data_dir)
}

pub fn settings_file() -> PathBuf {
    config_dir().join("orangplayer.conf")
}

pub fn library_db() -> PathBuf {
    data_dir().join("library.db")
}

pub fn session_file() -> PathBuf {
    data_dir().join("session.json")
}

pub fn youtube_state_file() -> PathBuf {
    data_dir().join("youtube.json")
}

pub fn youtube_login_file() -> PathBuf {
    data_dir().join("ytmusic-login.json")
}

pub fn spotify_lists_file() -> PathBuf {
    cache_dir().join("spotify-lists.json")
}

pub fn audio_cache_dir() -> PathBuf {
    cache_dir().join("audio")
}

pub fn download_temp_dir() -> PathBuf {
    cache_dir().join("downloads")
}

pub fn art_cache_dir() -> PathBuf {
    cache_dir().join("art")
}

pub fn cover_cache_dir() -> PathBuf {
    cache_dir().join("covers")
}

pub fn wmp_cache_dir() -> PathBuf {
    cache_dir().join("wmp")
}

pub fn user_skins_dir() -> PathBuf {
    data_dir().join("skins")
}

pub fn list_covers_dir() -> PathBuf {
    data_dir().join("covers")
}

pub fn instance_socket() -> PathBuf {
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        // a test must not reach the real window
        let test = override_sub("").map(|p| format!("-{}", p.to_string_lossy().replace(['\\', '/', ':'], "_"))).unwrap_or_default();
        PathBuf::from(format!(r"\\.\pipe\orangplayer-{user}{test}"))
    }
    #[cfg(not(windows))]
    {
        runtime_dir().join("orangplayer.sock")
    }
}

pub fn file_url(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    if path.starts_with("file://") {
        return path.to_string();
    }
    if let Ok(u) = url::Url::from_file_path(path) {
        return u.to_string();
    }
    let normalized = path.replace('\\', "/");
    // a network folder, its server is the host of the url
    if cfg!(windows) && normalized.starts_with("//") {
        format!("file:{normalized}")
    } else if normalized.starts_with('/') {
        format!("file://{normalized}")
    } else {
        format!("file:///{normalized}")
    }
}

pub fn from_file_url(path_or_url: &str) -> String {
    // old libraries have plain paths behind file://, # and % are literal there
    if let Some(raw) = path_or_url.strip_prefix("file://")
        && raw.contains(['#', '?', '%'])
        && Path::new(raw).exists()
    {
        return raw.to_string();
    }
    if let Ok(u) = url::Url::parse(path_or_url) {
        if u.scheme() == "file" {
            if let Ok(p) = u.to_file_path() {
                return p.to_string_lossy().to_string();
            }
        }
    }
    path_or_url.to_string()
}

/// windows refuses while a virus scanner reads the old file
pub fn replace(tmp: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // on the disk before the old file goes, or a power cut leaves it empty
        std::fs::OpenOptions::new().write(true).open(tmp)?.sync_all()?;
        for _ in 0..10 {
            if std::fs::rename(tmp, to).is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    std::fs::rename(tmp, to)
}

pub fn ensure_dir(p: &Path) {
    let _ = std::fs::create_dir_all(p);
}

pub fn migrate_old_name() {
    for base in [config_base_dir(), data_base_dir(), cache_base_dir()] {
        let old = base.join("orang-player");
        let new = base.join("orangplayer");
        if old.exists() && !new.exists() {
            let _ = std::fs::rename(&old, &new);
        }
    }
    let cfg = config_dir();
    let new_conf = cfg.join("orangplayer.conf");
    // the new folder can exist without settings in it
    for old_conf in [cfg.join("orang-player.conf"), config_base_dir().join("orang-player/orang-player.conf")] {
        if old_conf.exists() && !new_conf.exists() {
            let _ = std::fs::rename(&old_conf, &new_conf);
        }
    }
    let _ = std::fs::remove_dir_all(cache_dir().join("orang-player"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn file_urls_keep_special_letters() {
        let dir = std::env::temp_dir().join(format!("orang url #1 100%25 ? {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.to_string_lossy().to_string();
        let u = file_url(&p);
        assert!(!u.contains(['#', '?', ' ']));
        assert_eq!(from_file_url(&u), p);
        // the way older libraries stored it
        assert_eq!(from_file_url(&format!("file://{p}")), p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_settings_move_even_when_the_new_folder_exists() {
        let root = std::env::temp_dir().join(format!("orang_paths_test_{}", uuid::Uuid::new_v4()));
        let _guard = lock_test_root(root.clone());
        let old = config_base_dir().join("orang-player");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(config_dir()).unwrap();
        std::fs::write(old.join("orang-player.conf"), "[ui]").unwrap();
        migrate_old_name();
        assert_eq!(std::fs::read_to_string(settings_file()).unwrap(), "[ui]");
        let _ = std::fs::remove_dir_all(&root);
    }
}
