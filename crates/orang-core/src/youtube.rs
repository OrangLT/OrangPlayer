use crate::paths;
use crate::tracks::Track;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

const NO_HELPER: &str = "OrangPlayer is missing its YouTube Music part. Reinstall OrangPlayer";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct YouTubeList {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub picture: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct YouTubeShelf {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub items: Vec<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct YouTubeSnapshot {
    pub available: bool,
    pub logged_in: bool,
    pub name: String,
    pub image: String,
    pub busy: bool,
    /// empty when the account works
    pub problem: String,
    pub playlists: Vec<YouTubeList>,
    pub albums: Vec<YouTubeList>,
    pub home: Vec<YouTubeShelf>,
}

#[derive(Debug, Clone)]
pub enum YouTubeEvent {
    StatusChanged,
    BusyChanged,
    PlaylistsChanged,
    HomeChanged,
    LikesLoaded {
        tracks: Vec<Track>,
        should_merge: bool,
    },
    PlaylistLoaded {
        id: String,
        name: String,
        tracks: Vec<Track>,
    },
    PlaylistFailed {
        id: String,
        error: String,
    },
    Error(String),
}

struct State {
    helper: Option<PathBuf>,
    logged_in: bool,
    busy: bool,
    merged: bool,
    problem: String,
    name: String,
    image: String,
    playlists: Vec<YouTubeList>,
    albums: Vec<YouTubeList>,
    home: Vec<YouTubeShelf>,
}

struct Inner {
    rt: Handle,
    events: mpsc::UnboundedSender<YouTubeEvent>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct YouTubeService {
    inner: Arc<Inner>,
}

impl YouTubeService {
    pub fn new(rt: Handle, events: mpsc::UnboundedSender<YouTubeEvent>) -> Self {
        Self::with_helper(rt, events, find_helper())
    }

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<YouTubeEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(rt, tx), rx)
    }

    pub fn with_helper(
        rt: Handle,
        events: mpsc::UnboundedSender<YouTubeEvent>,
        helper: Option<PathBuf>,
    ) -> Self {
        let mut logged_in = false;
        let mut name = String::new();
        let mut image = String::new();
        let mut merged = false;

        if helper.is_some()
            && let Ok(bytes) = std::fs::read(paths::youtube_state_file())
            && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
        {
            logged_in = true;
            name = v
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            image = v
                .get("image")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            merged = v.get("merged").and_then(|x| x.as_bool()).unwrap_or(true);
        }

        let svc = Self {
            inner: Arc::new(Inner {
                rt,
                events,
                state: Mutex::new(State {
                    helper,
                    logged_in,
                    busy: false,
                    merged,
                    problem: String::new(),
                    name,
                    image,
                    playlists: Vec::new(),
                    albums: Vec::new(),
                    home: Vec::new(),
                }),
            }),
        };

        if logged_in {
            let s = svc.clone();
            svc.inner.rt.spawn(async move {
                s.refresh();
            });
        }
        svc
    }

    pub fn snapshot(&self) -> YouTubeSnapshot {
        let st = self.inner.state.lock().unwrap();
        YouTubeSnapshot {
            available: st.helper.is_some(),
            logged_in: st.logged_in,
            name: st.name.clone(),
            image: st.image.clone(),
            busy: st.busy,
            problem: st.problem.clone(),
            playlists: st.playlists.clone(),
            albums: st.albums.clone(),
            home: st.home.clone(),
        }
    }

    pub fn available(&self) -> bool {
        self.inner.state.lock().unwrap().helper.is_some()
    }

    pub fn logged_in(&self) -> bool {
        self.inner.state.lock().unwrap().logged_in
    }

    pub fn login(&self) {
        self.connect("login", None);
    }

    pub fn login_pasted(&self, copied: &str) {
        self.connect("paste", Some(copied.to_string()));
    }

    fn connect(&self, command: &str, input: Option<String>) {
        {
            let mut st = self.inner.state.lock().unwrap();
            if st.busy {
                return;
            }
            st.problem.clear();
        }
        self.set_busy(true);
        let svc = self.clone();
        self.run_helper_with(vec![command.to_string()], input, move |doc, err| {
            svc.set_busy(false);
            if !err.is_empty() {
                svc.set_problem(err);
                return;
            }
            {
                let mut st = svc.inner.state.lock().unwrap();
                st.logged_in = true;
                st.merged = false;
                st.set_account(&doc);
            }
            svc.save();
            svc.emit(YouTubeEvent::StatusChanged);
            svc.load_library();
        });
    }

    fn set_problem(&self, problem: String) {
        self.inner.state.lock().unwrap().problem = problem;
        self.emit(YouTubeEvent::StatusChanged);
    }

    pub fn logout(&self) {
        {
            let mut st = self.inner.state.lock().unwrap();
            st.logged_in = false;
            st.problem.clear();
            st.name.clear();
            st.image.clear();
            st.playlists.clear();
            st.albums.clear();
            st.home.clear();
        }
        let _ = std::fs::remove_file(paths::youtube_state_file());
        let _ = std::fs::remove_file(paths::youtube_login_file());
        self.emit(YouTubeEvent::StatusChanged);
        self.emit(YouTubeEvent::PlaylistsChanged);
        self.emit(YouTubeEvent::HomeChanged);
    }

    pub fn refresh(&self) {
        if !self.logged_in() {
            return;
        }

        let svc = self.clone();
        self.run_helper(vec!["account".to_string()], move |doc, err| {
            if !svc.logged_in() {
                return;
            }
            if !err.is_empty() {
                svc.emit(YouTubeEvent::Error(err.clone()));
                svc.set_problem(err);
                return;
            }
            svc.inner.state.lock().unwrap().set_account(&doc);
            svc.save();
            svc.emit(YouTubeEvent::StatusChanged);
            svc.load_library();
        });
    }

    fn load_library(&self) {
        let svc = self.clone();
        self.run_helper(vec!["playlists".to_string()], move |doc, err| {
            if !err.is_empty() {
                return;
            }
            let Ok(playlists) = serde_json::from_value(doc) else {
                return;
            };
            {
                let mut st = svc.inner.state.lock().unwrap();
                if !st.logged_in {
                    return;
                }
                st.playlists = playlists;
            }
            svc.emit(YouTubeEvent::PlaylistsChanged);
        });

        let svc = self.clone();
        self.run_helper(vec!["albums".to_string()], move |doc, err| {
            if !err.is_empty() {
                return;
            }
            let Ok(albums) = serde_json::from_value(doc) else {
                return;
            };
            {
                let mut st = svc.inner.state.lock().unwrap();
                if !st.logged_in {
                    return;
                }
                st.albums = albums;
            }
            svc.emit(YouTubeEvent::PlaylistsChanged);
        });

        let svc = self.clone();
        self.run_helper(vec!["home".to_string()], move |doc, err| {
            if !err.is_empty() {
                return;
            }
            let Ok(home) = serde_json::from_value::<Vec<YouTubeShelf>>(doc) else {
                return;
            };
            {
                let mut st = svc.inner.state.lock().unwrap();
                if !st.logged_in {
                    return;
                }
                st.home = home;
            }
            svc.emit(YouTubeEvent::HomeChanged);
        });

        self.sync_likes();
    }

    pub fn load_playlist(&self, id: &str) {
        let svc = self.clone();
        let id_owned = id.to_string();
        self.run_helper(
            vec!["playlist".to_string(), id_owned.clone()],
            move |doc, err| {
                if !err.is_empty() {
                    svc.emit(YouTubeEvent::PlaylistFailed {
                        id: id_owned,
                        error: err,
                    });
                    return;
                }
                let name = doc
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let tracks: Vec<Track> = doc
                    .get("tracks")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                svc.emit(YouTubeEvent::PlaylistLoaded {
                    id: id_owned,
                    name,
                    tracks,
                });
            },
        );
    }

    pub fn rate(&self, video_id: &str, liked: bool) {
        if !self.logged_in() {
            return;
        }
        let svc = self.clone();
        let rating = if liked { "like" } else { "none" }.to_string();
        self.run_helper(
            vec!["rate".to_string(), video_id.to_string(), rating],
            move |_, err| {
                if !err.is_empty() {
                    svc.emit(YouTubeEvent::Error(format!(
                        "YouTube Music didn't save that like: {err}"
                    )));
                }
            },
        );
    }

    fn sync_likes(&self) {
        let should_merge = !self.inner.state.lock().unwrap().merged;
        let svc = self.clone();
        self.run_helper(vec!["likes".to_string()], move |doc, err| {
            if !err.is_empty() {
                svc.emit(YouTubeEvent::Error(format!(
                    "Couldn't read your YouTube Music likes: {err}"
                )));
                return;
            }
            // an unreadable answer is not an empty list, that would drop every like
            let Ok(tracks) = serde_json::from_value::<Vec<Track>>(doc) else {
                svc.emit(YouTubeEvent::Error(
                    "Couldn't read your YouTube Music likes".to_string(),
                ));
                return;
            };
            if should_merge {
                {
                    let mut st = svc.inner.state.lock().unwrap();
                    st.merged = true;
                }
                svc.save();
            }
            svc.emit(YouTubeEvent::LikesLoaded {
                tracks,
                should_merge,
            });
        });
    }

    fn run_helper<F>(&self, args: Vec<String>, done: F)
    where
        F: FnOnce(Value, String) + Send + 'static,
    {
        self.run_helper_with(args, None, done);
    }

    fn run_helper_with<F>(&self, args: Vec<String>, input: Option<String>, done: F)
    where
        F: FnOnce(Value, String) + Send + 'static,
    {
        let helper = self.inner.state.lock().unwrap().helper.clone();
        let Some(helper) = helper else {
            done(Value::Null, NO_HELPER.to_string());
            return;
        };

        self.inner.rt.spawn(async move {
            // a wallet prompt can wait for the user, but not forever
            let out = tokio::time::timeout(
                Duration::from_secs(150),
                output(&helper, &args, input),
            )
            .await
            .unwrap_or_else(|_| {
                Err(std::io::Error::other(
                    "YouTube Music took too long to answer. Try again",
                ))
            });
            match out {
                Ok(out) => {
                    if !out.status.success() {
                        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        done(
                            Value::Null,
                            if err.is_empty() {
                                "The YouTube Music part of OrangPlayer stopped. Try again".to_string()
                            } else {
                                err
                            },
                        );
                    } else {
                        match serde_json::from_slice(&out.stdout) {
                            Ok(doc) => done(doc, String::new()),
                            Err(_) => done(
                                Value::Null,
                                "YouTube Music sent an answer that can't be read. Try again"
                                    .to_string(),
                            ),
                        }
                    }
                }
                Err(e) => done(Value::Null, e.to_string()),
            }
        });
    }

    fn set_busy(&self, b: bool) {
        let changed = {
            let mut st = self.inner.state.lock().unwrap();
            if st.busy == b {
                false
            } else {
                st.busy = b;
                true
            }
        };
        if changed {
            self.emit(YouTubeEvent::BusyChanged);
        }
    }

    fn save(&self) {
        let payload = {
            let st = self.inner.state.lock().unwrap();
            json!({
                "name": st.name,
                "image": st.image,
                "merged": st.merged,
            })
        };
        let path = paths::youtube_state_file();
        if let Some(parent) = path.parent() {
            paths::ensure_dir(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec(&payload)
            && std::fs::write(&tmp, bytes).is_ok()
        {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn emit(&self, ev: YouTubeEvent) {
        let _ = self.inner.events.send(ev);
    }
}

impl State {
    fn set_account(&mut self, doc: &Value) {
        let field = |k: &str| doc.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        self.name = field("name");
        self.image = field("image");
        self.problem.clear();
    }
}

async fn output(
    helper: &Path,
    args: &[String],
    input: Option<String>,
) -> std::io::Result<std::process::Output> {
    let mut child = crate::proc::command(helper)
        .args(args)
        .env("ORANG_YTMUSIC_LOGIN", paths::youtube_login_file())
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes()).await;
    }
    child.wait_with_output().await
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(std::fs::canonicalize(&candidate).unwrap_or(candidate));
        }
    }
    None
}

pub fn find_helper() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("ORANG_YTMUSIC")
        && !env.is_empty()
    {
        return Some(PathBuf::from(env));
    }

    #[cfg(windows)]
    const BIN: &str = "orang-ytmusic.exe";
    #[cfg(not(windows))]
    const BIN: &str = "orang-ytmusic";

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(BIN));
        candidates.push(dir.join("../../target/release").join(BIN));
        candidates.push(dir.join("../../target/debug").join(BIN));
        candidates.push(dir.join("../lib/orangplayer").join(BIN));
        candidates.push(dir.join("../tools/orang-ytmusic"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("target/release").join(BIN));
        candidates.push(cwd.join("target/debug").join(BIN));
        candidates.push(cwd.join("tools/orang-ytmusic"));
    }

    for p in candidates {
        if is_executable(&p) {
            return Some(std::fs::canonicalize(&p).unwrap_or(p));
        }
    }

    find_in_path(BIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_unreadable_answer_keeps_likes_and_playlists() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("orang_yt_{}", uuid::Uuid::new_v4()));
        let _guard = paths::lock_test_root(root.clone());
        std::fs::create_dir_all(&root).unwrap();
        let bin = root.join("helper");
        std::fs::write(&bin, "#!/bin/sh\necho '{\"odd\":1}'\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let svc = YouTubeService::with_helper(rt.handle().clone(), tx, Some(bin));
        {
            let mut st = svc.inner.state.lock().unwrap();
            st.logged_in = true;
            st.playlists = vec![YouTubeList::default()];
        }
        svc.load_library();
        svc.sync_likes();
        let first = rt.block_on(async { tokio::time::timeout(Duration::from_secs(10), rx.recv()).await });
        assert!(matches!(first, Ok(Some(YouTubeEvent::Error(_)))));
        std::thread::sleep(Duration::from_millis(300));
        while let Ok(ev) = rx.try_recv() {
            assert!(!matches!(ev, YouTubeEvent::LikesLoaded { .. }));
        }
        assert_eq!(svc.snapshot().playlists.len(), 1);
        drop(rt);
        drop(_guard);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_youtube_list_and_shelf_serde() {
        let list: YouTubeList = serde_json::from_value(json!({
            "id": "PL123",
            "name": "Favorites",
            "count": 42,
            "picture": "https://lh3.googleusercontent.com/pic"
        }))
        .unwrap();
        assert_eq!(list.id, "PL123");
        assert_eq!(list.count, 42);
        assert!(list.subtitle.is_empty());

        let shelf: YouTubeShelf = serde_json::from_value(json!({
            "title": "Quick picks",
            "items": [{"source": "ytmusic", "id": "abc12345678", "title": "Song"}]
        }))
        .unwrap();
        assert_eq!(shelf.title, "Quick picks");
        assert_eq!(shelf.items.len(), 1);
    }
}
