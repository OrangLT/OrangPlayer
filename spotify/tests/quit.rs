use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// a login waits for the browser on a blocking thread, that must not keep the helper open
#[test]
fn closes_with_the_player_even_when_busy() {
    let dir = std::env::temp_dir().join(format!("orang-spotify-quit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // true asks it to quit, false is a player that died
    for asked in [true, false] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_orang-spotify"))
            .arg(&dir)
            .env("HOME", &dir)
            .env("PATH", &dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"{\"id\":1,\"cmd\":\"login\"}\n").unwrap();
        std::thread::sleep(Duration::from_secs(1));
        assert!(child.try_wait().unwrap().is_none());
        let start = Instant::now();
        if asked {
            stdin.write_all(b"{\"cmd\":\"quit\"}\n").unwrap();
        } else {
            drop(stdin);
        }
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(3) {
                let _ = child.kill();
                panic!("still open, asked: {asked}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
