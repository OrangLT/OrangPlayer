use crate::paths;
use std::path::Path;

fn absolutize_arg(arg: &str) -> String {
    let p = Path::new(arg);
    if p.exists() {
        if let Ok(full) = std::path::absolute(p) {
            let full = full.to_string_lossy().to_string();
            // one line is one file, a link has no line break in it
            return if full.contains('\n') { paths::file_url(&full) } else { full };
        }
    }
    arg.to_string()
}

fn payload_of(args: &[String]) -> String {
    args.iter()
        .map(|a| absolutize_arg(a))
        .collect::<Vec<_>>()
        .join("\n")
}

/// true when our files went to the pipe with those of other processes
pub fn queue_own_args(args: &[String]) -> bool {
    #[cfg(windows)]
    if !args.is_empty() && !args.iter().any(|a| a.contains("--quit-after=")) {
        crate::win::send_to_self(payload_of(args));
        return true;
    }
    let _ = args;
    false
}

/// true means another instance took them and this one can exit
pub fn try_send_to_running(args: &[String]) -> bool {
    if args.iter().any(|a| a.contains("--quit-after=")) {
        return false;
    }

    let payload = payload_of(args);

    #[cfg(unix)]
    {
        use std::io::Write;
        use std::net::Shutdown;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        let sock_path = paths::instance_socket();
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        let _ = stream.write_all(payload.as_bytes());
        let _ = stream.flush();
        let _ = stream.shutdown(Shutdown::Write);
        true
    }

    #[cfg(windows)]
    {
        crate::win::send_to_running(&payload)
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = payload;
        false
    }
}

pub fn start_instance_server(on_args: Box<dyn Fn(Vec<String>, Box<dyn std::io::Write + Send>) + Send + Sync>) {
    #[cfg(unix)]
    {
        use std::io::Read;
        use std::os::unix::net::UnixListener;
        use std::time::Duration;

        let sock_path = paths::instance_socket();
        if let Some(parent) = sock_path.parent() {
            paths::ensure_dir(parent);
        }
        // nobody answered before, so this socket is left from a crash
        let _ = std::fs::remove_file(&sock_path);
        let Ok(listener) = UnixListener::bind(&sock_path) else {
            return;
        };

        let _ = std::thread::Builder::new()
            .name("orang-ipc".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        // out of open files, dont spin until some are free
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = String::new();
                    let _ = (&mut stream).take(1 << 20).read_to_string(&mut buf);
                    let args: Vec<String> = buf
                        .split('\n')
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect();
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    on_args(args, Box::new(stream));
                }
            });
    }

    #[cfg(windows)]
    crate::win::serve_pipe(Box::new(move |args| on_args(args, Box::new(std::io::sink()))));

    #[cfg(not(any(unix, windows)))]
    {
        let _ = on_args;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// runs in its own process, the limit counts for all threads
    #[test]
    fn no_busy_loop_without_free_files() {
        const NAME: &str = "ipc::tests::no_busy_loop_without_free_files";
        if std::env::var_os("ORANG_FEW_FILES").is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([NAME, "--exact", "--nocapture"])
                .env("ORANG_FEW_FILES", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let cpu = || unsafe {
            let mut u: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_SELF, &mut u);
            (u.ru_utime.tv_sec + u.ru_stime.tv_sec) as f64 + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) as f64 / 1e6
        };
        let dir = std::env::temp_dir().join(format!("orang_files_{}", uuid::Uuid::new_v4()));
        let _guard = paths::lock_test_root(dir.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        start_instance_server(Box::new(move |args, out| tx.send((args, out)).unwrap()));
        std::thread::sleep(Duration::from_millis(200));

        let few = libc::rlimit { rlim_cur: 64, rlim_max: 64 };
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &few) }, 0);
        let mut taken: Vec<_> = std::iter::from_fn(|| std::fs::File::open("/dev/null").ok()).collect();
        taken.pop();
        let mut client = UnixStream::connect(paths::instance_socket()).unwrap();
        client.write_all(b"song.mp3").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        // this connection stays open, so there is no room for the next one
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first.0, ["song.mp3"]);
        assert!(std::fs::File::open("/dev/null").is_err(), "files are still free");
        let before = cpu();
        std::thread::sleep(Duration::from_secs(1));
        let used = cpu() - before;
        assert!(used < 0.2, "{used} s of cpu in one second");
        drop((taken, first));

        // nobody can fill the memory either
        let mut client = UnixStream::connect(paths::instance_socket()).unwrap();
        client.set_write_timeout(Some(Duration::from_secs(1))).unwrap();
        let _ = client.write_all(&[b'a'; 3 << 20]);
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got.0[0].len(), 1 << 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_single_instance_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("orang_ipc_test_{}", uuid::Uuid::new_v4()));
        let _guard = paths::lock_test_root(dir.clone());

        let received: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = received.clone();
        start_instance_server(Box::new(move |args, _| {
            rec_clone.lock().unwrap().push(args);
        }));

        std::fs::create_dir_all(&dir).unwrap();
        let odd = dir.join("two\nlines.mp3");
        std::fs::write(&odd, "").unwrap();
        let ok = try_send_to_running(&[
            odd.to_string_lossy().to_string(),
            "--join=AbCdEf0123456789_-abcd".into(),
            "https://youtu.be/A2VpR8HahKc".into(),
        ]);
        assert!(ok);

        assert!(!try_send_to_running(&["--quit-after=5".into()]));

        for _ in 0..50 {
            if !received.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let got = received.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(paths::from_file_url(&got[0][0]), odd.to_string_lossy());
        assert_eq!(crate::tracks::open(&got[0][0]).len(), 1);
        assert_eq!(
            got[0][1..],
            vec![
                "--join=AbCdEf0123456789_-abcd".to_string(),
                "https://youtu.be/A2VpR8HahKc".to_string()
            ]
        );

        drop(_guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
