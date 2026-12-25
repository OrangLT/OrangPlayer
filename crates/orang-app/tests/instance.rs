#![cfg(unix)]

use std::os::unix::net::UnixListener;
use std::process::Command;

/// without a runtime folder the socket was in the shared temp folder, where anybody can listen
#[test]
fn nobody_can_answer_from_the_shared_temp_folder() {
    let dir = std::env::temp_dir().join(format!("orang-instance-{}", std::process::id()));
    let (tmp, data) = (dir.join("tmp"), dir.join("data/orangplayer"));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let listen = |at: std::path::PathBuf| {
        let l = UnixListener::bind(at.join("orangplayer.sock")).unwrap();
        l.set_nonblocking(true).unwrap();
        l
    };
    let stranger = listen(tmp.clone());
    let own = listen(data);
    let mut child = Command::new(env!("CARGO_BIN_EXE_orangplayer"))
        .arg("play-pause")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("ORANG_HOME")
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("TMPDIR", &tmp)
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let (asked_stranger, asked_own) = (stranger.accept().is_ok(), own.accept().is_ok());
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!asked_stranger);
    assert!(asked_own);
}
