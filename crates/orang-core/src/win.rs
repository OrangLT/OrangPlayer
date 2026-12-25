use crate::paths;
use crate::settings::IniStore;
use std::io::Write;
use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{HSTRING, w};

pub const NO_WINDOW: u32 = 0x0800_0000;
pub const BREAKAWAY: u32 = 0x0100_0000;

/// has to run before any other thread starts
pub fn init() {
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(w!("OrangLT.OrangPlayer")) };
    // SAFETY: no other thread runs yet
    unsafe {
        // yt-dlp prints titles in the code page of the console otherwise
        std::env::set_var("PYTHONUTF8", "1");
        std::env::set_var("PYTHONIOENCODING", "utf-8");
        // ffmpeg and qjs ship next to the exe
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
            let old = std::env::var_os("PATH").unwrap_or_default();
            let all = std::iter::once(dir).chain(std::env::split_paths(&old));
            if let Ok(path) = std::env::join_paths(all) {
                std::env::set_var("PATH", path);
            }
        }
    }
    // never closed, windows ends whats in the job when this process is gone
    if let Some(job) = kill_job(JOB_OBJECT_LIMIT_BREAKAWAY_OK) {
        let _ = unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) };
    }
    import_qt_settings();
    // older versions kept a single file here
    let _ = std::fs::remove_file(paths::data_dir().join("bin/yt-dlp.exe"));
}

fn kill_job(extra: JOB_OBJECT_LIMIT) -> Option<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | extra;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32).ok()?;
        Some(job)
    }
}

/// everything the process starts ends when this is dropped
pub fn tree(process: Option<RawHandle>) -> Option<OwnedHandle> {
    let job = kill_job(JOB_OBJECT_LIMIT::default())?;
    // SAFETY: the job was just made and nobody else has it
    let owned = unsafe { OwnedHandle::from_raw_handle(job.0) };
    unsafe { AssignProcessToJobObject(job, HANDLE(process?)) }.ok()?;
    Some(owned)
}

/// ends the helper with the app but not the browser it opens for login
pub fn own_helper(process: Option<RawHandle>) {
    if let (Some(process), Some(job)) = (process, kill_job(JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK)) {
        let _ = unsafe { AssignProcessToJobObject(job, HANDLE(process)) };
    }
}

// the qt version kept its settings in the registry
fn import_qt_settings() {
    let conf = paths::settings_file();
    if conf.exists() || std::env::var_os("ORANG_HOME").is_some() {
        return;
    }
    if let Ok(root) = windows_registry::CURRENT_USER.open(r"Software\orangplayer\orangplayer") {
        let mut store = IniStore::load_from(conf);
        import_key(&root, "", &mut store);
        store.save();
    }
}

fn import_key(key: &windows_registry::Key, prefix: &str, store: &mut IniStore) {
    use windows_registry::Type;
    for (name, value) in key.values().into_iter().flatten() {
        let full = format!("{prefix}{}", name.replace('\\', "/"));
        match value.ty() {
            Type::MultiString => {
                if let Ok(list) = Vec::<String>::try_from(value) {
                    store.set_string_list(&full, &list);
                }
            }
            Type::U32 => {
                if let Ok(n) = u32::try_from(value) {
                    store.set_str(&full, (n as i32).to_string());
                }
            }
            Type::String => {
                let Ok(text) = String::try_from(value) else { continue };
                // qt writes @@ for a text that starts with @, other @ are its own types
                if let Some(rest) = text.strip_prefix("@@") {
                    store.set_str(&full, format!("@{rest}"));
                } else if !text.starts_with('@') || text == "@Invalid()" {
                    store.set_str(&full, text);
                }
            }
            _ => {}
        }
    }
    for name in key.keys().into_iter().flatten() {
        if let Ok(sub) = key.open(&name) {
            import_key(&sub, &format!("{prefix}{name}/"), store);
        }
    }
}

/// mpv opens long paths and network folders only in this form
pub fn long_path(path: &str) -> String {
    let drive = path.as_bytes().get(1) == Some(&b':');
    if path.contains("://") {
        path.to_string()
    } else if let Some(share) = path.replace('/', "\\").strip_prefix(r"\\").filter(|s| !s.starts_with(['?', '.'])) {
        format!(r"\\?\UNC\{share}")
    } else if drive && path.encode_utf16().count() >= 248 {
        format!(r"\\?\{}", path.replace('/', "\\"))
    } else {
        path.to_string()
    }
}

// the handle stays open on purpose, it holds the name until we exit
fn claim() -> bool {
    let name = paths::instance_socket().to_string_lossy().replace('\\', "-");
    unsafe {
        let Ok(mutex) = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{name}"))) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return false;
        }
    }
    true
}

fn write_pipe(payload: &str) -> bool {
    let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(paths::instance_socket()) else { return false };
    // windows lets the running app come to the front only if we allow it
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let _ = pipe.write_all(payload.as_bytes());
    true
}

/// explorer starts a process per selected file, only the first one stays
pub fn send_to_running(payload: &str) -> bool {
    for _ in 0..100 {
        let first = claim();
        if write_pipe(payload) {
            return true;
        }
        if first {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// through the pipe too, to join the files of the waiting processes
pub fn send_to_self(payload: String) {
    std::thread::spawn(move || {
        for _ in 0..100 {
            if write_pipe(&payload) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

pub fn serve_pipe(on_args: Box<dyn Fn(Vec<String>) + Send + Sync>) {
    let _ = std::thread::Builder::new().name("orang-ipc".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::join!(accept(tx), deliver(rx, on_args));
        });
    });
}

async fn accept(tx: tokio::sync::mpsc::UnboundedSender<Vec<String>>) {
    use tokio::io::AsyncReadExt;
    use tokio::net::windows::named_pipe::ServerOptions;
    let path = paths::instance_socket();
    let Ok(mut next) = ServerOptions::new().first_pipe_instance(true).create(&path) else { return };
    loop {
        let connected = next.connect().await.is_ok();
        let mut client = next;
        next = loop {
            match ServerOptions::new().create(&path) {
                Ok(p) => break p,
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        };
        if !connected {
            continue;
        }
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(2), (&mut client).take(1 << 20).read_to_end(&mut buf)).await;
            let args = String::from_utf8_lossy(&buf).split('\n').filter(|s| !s.is_empty()).map(String::from).collect();
            let _ = tx.send(args);
        });
    }
}

async fn deliver(mut rx: tokio::sync::mpsc::UnboundedReceiver<Vec<String>>, on_args: Box<dyn Fn(Vec<String>) + Send + Sync>) {
    while let Some(mut args) = rx.recv().await {
        let mut merged = false;
        while let Ok(Some(more)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
            args.extend(more);
            merged = true;
        }
        if merged {
            args.sort_by_key(|a| a.to_lowercase());
        }
        on_args(args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_get_the_prefix() {
        let long = format!("C:/{}/a.mp3", "x".repeat(300));
        assert!(long_path(&long).starts_with(r"\\?\C:\xxx"));
        assert_eq!(long_path("C:/a.mp3"), "C:/a.mp3");
        assert!(long_path(&format!("//nas/{}", "x".repeat(300))).starts_with(r"\\?\UNC\nas\xxx"));
        assert_eq!(long_path("//nas/music/a.mp3"), r"\\?\UNC\nas\music\a.mp3");
        let url = format!("https://a.b/{}", "x".repeat(300));
        assert_eq!(long_path(&url), url);
    }

    #[tokio::test]
    async fn nothing_stays_after_a_kill() {
        let mut child = crate::proc::command("cmd").args(["/c", "ping -n 30 127.0.0.1 >nul"]).spawn().unwrap();
        let tree = tree(child.raw_handle()).unwrap();
        drop(tree);
        let ended = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        assert!(ended.is_ok());
    }

    #[test]
    fn files_opened_together_arrive_together() {
        let _guard = paths::lock_test_root(std::env::temp_dir().join(format!("orang_pipe_{}", uuid::Uuid::new_v4())));
        let (tx, rx) = std::sync::mpsc::channel();
        serve_pipe(Box::new(move |args| tx.send(args).unwrap()));
        send_to_self("b".into());
        send_to_self("a\nc".into());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), ["a", "b", "c"]);
    }
}
