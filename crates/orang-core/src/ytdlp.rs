// youtube breaks an old yt-dlp often, so the app updates its own copy
use crate::paths;
use futures_util::StreamExt;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;

const RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases";
const DAY: Duration = Duration::from_secs(24 * 3600);
const HOUR: Duration = Duration::from_secs(3600);
const MAX_SIZE: usize = 150 * 1024 * 1024;

pub fn own() -> PathBuf {
    let name = if cfg!(windows) { "yt-dlp/yt-dlp.exe" } else { "yt-dlp" };
    paths::data_dir().join("bin").join(name)
}

/// youtubes puzzle takes 20 s on a weak pc, most songs play without it
const UNLOCK: [&str; 2] = ["--js-runtimes", "quickjs"];

pub fn unlock(args: &mut Vec<String>) {
    args.splice(0..0, UNLOCK.map(String::from));
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Try {
    Fast,
    Again,
    Unlock,
}

/// how to try a failed link again, if that can help
pub fn next_try(last: Try, link: &str, error: &str) -> Option<Try> {
    let e = error.to_lowercase();
    let hopeless = ["private video", "members-only", "channel's members", "your age", "copyright", "premieres in", "live event", "429", "resolve", "unreachable", "timed out"];
    if !cfg!(windows) || last == Try::Unlock || !link.contains("youtu") || hopeless.iter().any(|k| e.contains(k)) {
        return None;
    }
    // this answer is random, the next one is often fine
    Some(if last == Try::Fast && e.contains("not a bot") { Try::Again } else { Try::Unlock })
}

pub async fn output<S: AsRef<str>>(args: &[S], secs: u64) -> std::io::Result<std::process::Output> {
    // two puzzles at once take twice as long
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let mut args: Vec<String> = args.iter().map(|a| a.as_ref().to_string()).collect();
    let (mut now, mut _one) = (Try::Fast, None);
    loop {
        let out = crate::proc::run_output(crate::proc::command(crate::tracks::ytdlp()).args(&args), secs).await?;
        let link = args.last().map(String::as_str).unwrap_or_default();
        match next_try(now, link, &String::from_utf8_lossy(&out.stderr)) {
            Some(next) if !out.status.success() => now = next,
            _ => return Ok(out),
        }
        if now == Try::Unlock {
            unlock(&mut args);
            _one = Some(ONE.lock().await);
        }
    }
}

fn asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("windows", "x86_64") => Some("yt-dlp_win.zip"),
        ("windows", "aarch64") => Some("yt-dlp_win_arm64.zip"),
        ("windows", "x86") => Some("yt-dlp_win_x86.zip"),
        ("macos", _) => Some("yt-dlp_macos"),
        _ => None,
    }
}

/// a link to the system one at first, so mpv can keep the same path
#[cfg(unix)]
pub fn prepare() {
    let own = own();
    if own.exists() {
        return;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(system) = std::env::split_paths(&path).map(|d| d.join("yt-dlp")).find(|p| p.is_file()) {
        let _ = std::fs::create_dir_all(own.parent().unwrap());
        let _ = std::fs::remove_file(&own);
        let _ = std::os::unix::fs::symlink(system, &own);
    }
}

#[cfg(not(unix))]
pub fn prepare() {}

pub fn keep_updated(rt: &Handle) {
    rt.spawn(async {
        loop {
            if let Err(e) = update(DAY).await {
                eprintln!("yt-dlp update: {e}");
            }
            tokio::time::sleep(HOUR).await;
        }
    });
}

pub fn repair(rt: &Handle) {
    rt.spawn(async {
        if let Err(e) = update(HOUR).await {
            eprintln!("yt-dlp update: {e}");
        }
    });
}

async fn update(every: Duration) -> Result<bool, String> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let bin = paths::data_dir().join("bin");
    let stamp = bin.join("checked");
    let age = stamp.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
    if age.is_some_and(|a| a < every) {
        return Ok(false);
    }
    let done = install(RELEASES, &own()).await;
    // offline doesnt count as a check
    if done.is_ok() {
        let _ = std::fs::create_dir_all(&bin);
        let _ = std::fs::write(&stamp, "");
    }
    done
}

async fn install(releases: &str, own: &Path) -> Result<bool, String> {
    let asset = asset().ok_or("no build for this system")?;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let get = async |url: String| http.get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string());
    let latest = get(format!("{releases}/latest")).await?;
    let tag = latest.url().path_segments().and_then(|mut s| s.next_back()).unwrap_or_default().to_string();
    let newest = number(&tag).ok_or("no release found")?;
    let current = if cfg!(windows) && !own.exists() { crate::tracks::ytdlp().into() } else { own.to_path_buf() };
    if version(&current).await.is_some_and(|v| v >= newest) {
        return Ok(false);
    }
    let sums = get(format!("{releases}/download/{tag}/SHA2-256SUMS")).await?.text().await.map_err(|e| e.to_string())?;
    let want = checksum(&sums, asset).ok_or("no checksum for this system")?;

    let dir = own.parent().ok_or("no folder")?;
    // on windows its a zip with a whole folder
    let dir = if cfg!(windows) { dir.parent().ok_or("no folder")? } else { dir };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let new = dir.join(if cfg!(windows) { "yt-dlp.zip" } else { "yt-dlp.new" });
    let result = async {
        let mut body = get(format!("{releases}/download/{tag}/{asset}")).await?.bytes_stream();
        let mut file = tokio::fs::File::create(&new).await.map_err(|e| e.to_string())?;
        let (mut hash, mut size) = (Sha256::new(), 0);
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            size += chunk.len();
            if size > MAX_SIZE {
                return Err("the download is too big".to_string());
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        }
        file.sync_all().await.map_err(|e| e.to_string())?;
        drop(file);
        if hex::encode(hash.finalize()) != want {
            return Err("the checksum is wrong".to_string());
        }
        #[cfg(unix)]
        std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let (zip, new) = (&new, unpack(&new).await?);
        // keep the old copy when the new one doesnt even start here
        if version(&new).await != Some(newest) {
            return Err("the new version doesn't start on this computer".to_string());
        }
        #[cfg(windows)]
        let _ = std::fs::remove_file(zip);
        replace(&new, own).map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
        return result.map(|()| false);
    }
    // only deno is on by default, the others are used when installed
    #[cfg(not(windows))]
    let _ = std::fs::write(dir.join("yt-dlp.conf"), "--js-runtimes node\n--js-runtimes quickjs\n--js-runtimes bun\n");
    Ok(true)
}

#[cfg(not(windows))]
fn replace(new: &Path, own: &Path) -> std::io::Result<()> {
    std::fs::rename(new, own)
}

#[cfg(windows)]
async fn unpack(zip: &Path) -> Result<PathBuf, String> {
    let to = zip.with_extension("new");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:/Windows".into())).join("System32/tar.exe");
    // tar breaks some letters in full paths
    let out = crate::proc::run_output(crate::proc::command(tar).current_dir(&to).args(["-xf", "../yt-dlp.zip"]), 120).await;
    if !out.is_ok_and(|o| o.status.success()) {
        return Err("the zip doesn't open".into());
    }
    std::fs::write(to.join("yt-dlp.conf"), "--no-js-runtimes\n").map_err(|e| e.to_string())?;
    Ok(to.join("yt-dlp.exe"))
}

// fails while its running, the next check tries again
#[cfg(windows)]
fn replace(new: &Path, own: &Path) -> std::io::Result<()> {
    let (Some(new), Some(own)) = (new.parent(), own.parent()) else { return Ok(()) };
    let old = own.with_extension("old");
    let _ = std::fs::remove_dir_all(&old);
    let moved = std::fs::rename(own, &old).is_ok();
    let done = std::fs::rename(new, own);
    if done.is_err() && moved {
        let _ = std::fs::rename(&old, own);
    }
    let _ = std::fs::remove_dir_all(&old);
    done
}

async fn version(bin: &Path) -> Option<Vec<u32>> {
    let run = crate::proc::command(bin).args(["--ignore-config", "--version"]).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(60), run).await.ok()?.ok()?;
    number(String::from_utf8_lossy(&out.stdout).trim())
}

fn number(tag: &str) -> Option<Vec<u32>> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4}\.\d{1,2}\.\d{1,2}(\.\d+)?$").unwrap());
    TAG.is_match(tag).then(|| tag.split('.').filter_map(|n| n.parse().ok()).collect())
}

fn checksum(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (sum, name) = l.split_once(char::is_whitespace)?;
        (name.trim_start_matches([' ', '*']) == asset && sum.len() == 64).then(|| sum.to_lowercase())
    })
}

/// an error a newer yt-dlp could fix
pub fn looks_outdated(error: &str) -> bool {
    let e = error.to_lowercase();
    ["403", "extract", "requested format", "signature", "challenge", "unexpected error", "only images", "player response", "update yt-dlp", "yt-dlp -u"].iter().any(|k| e.contains(k))
}

pub fn explain(error: &str) -> String {
    let e = error.to_lowercase();
    let known = [
        ("not a bot", "YouTube wants to check you're not a robot, try again later"),
        ("confirm your age", "it has an age limit"),
        ("private video", "it's private"),
        ("members-only", "it's only for channel members"),
        ("available to this channel's members", "it's only for channel members"),
        ("in your country", "it's blocked in your country"),
        ("copyright", "it was removed over copyright"),
        ("video unavailable", "it's not on YouTube anymore"),
        ("video is not available", "it's not on YouTube anymore"),
        ("has been removed", "it's not on YouTube anymore"),
        ("premieres in", "it isn't out yet"),
        ("live event will begin", "it hasn't started yet"),
        ("429", "YouTube got too many requests, try again later"),
        ("resolve", "no connection"),
        ("network is unreachable", "no connection"),
        ("timed out", "the connection is too slow"),
        ("403", "YouTube refused the stream"),
        ("not found or not enough permissions", "yt-dlp isn't installed"),
        ("no such file or directory", "a needed file is missing"),
        // mpv opens the next song early, so the first error can be gone by now
        ("recognize file format", "the stream didn't open"),
        ("loading failed", "the stream didn't open"),
    ];
    if let Some((_, plain)) = known.iter().find(|(k, _)| e.contains(k)) {
        return plain.to_string();
    }
    if looks_outdated(error) {
        return "YouTube changed something, OrangPlayer is looking for an update".into();
    }
    static NOISE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^.*ERROR:\s*(\[[^\]]*\]\s*(\S+:\s)?)?|\s*;? ?please report this issue.*$").unwrap());
    let short = NOISE.replace_all(error.trim(), "");
    short.lines().next().unwrap_or("").chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocks_only_when_it_can_help() {
        let song = "https://music.youtube.com/watch?v=x";
        if cfg!(windows) {
            assert_eq!(next_try(Try::Fast, song, "Requested format is not available"), Some(Try::Unlock));
            assert_eq!(next_try(Try::Fast, song, "confirm you're not a bot"), Some(Try::Again));
            assert_eq!(next_try(Try::Again, song, "confirm you're not a bot"), Some(Try::Unlock));
        }
        assert_eq!(next_try(Try::Unlock, song, "Requested format is not available"), None);
        assert_eq!(next_try(Try::Fast, song, "Private video. Sign in"), None);
        assert_eq!(next_try(Try::Fast, "https://soundcloud.com/x", "HTTP Error 404"), None);
    }

    #[test]
    fn compares_releases() {
        assert!(number("2026.12.12") > number("2026.09.27.232945"));
        assert!(number("2026.07.04") == number("2026.7.4"));
        for bad in ["latest", "", "2026", "v1.2.3", "../../x"] {
            assert_eq!(number(bad), None);
        }
    }

    #[test]
    fn finds_the_right_checksum() {
        let sum = "a".repeat(64);
        let sums = format!("{}  yt-dlp\n{sum}  yt-dlp_linux\n{}  yt-dlp_linux.zip\n", "b".repeat(64), "c".repeat(64));
        assert_eq!(checksum(&sums, "yt-dlp_linux"), Some(sum));
        assert_eq!(checksum(&sums, "yt-dlp.exe"), None);
    }

    #[test]
    fn explains_errors() {
        assert_eq!(explain("ERROR: unable to download video data: HTTP Error 403: Forbidden"), "YouTube refused the stream");
        assert_eq!(explain("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"), "it's private");
        assert_eq!(explain("ERROR: [youtube] abc: Something new happened"), "Something new happened");
        assert_eq!(explain("ERROR: [youtube] abc: Unable to extract yt initial data; please report this issue on x"), "YouTube changed something, OrangPlayer is looking for an update");
        assert_eq!(explain("Failed to recognize file format."), "the stream didn't open");
        assert!(looks_outdated("HTTP error 403 Forbidden"));
        assert!(!looks_outdated("ERROR: [youtube] abc: Private video"));
    }

    /// the program in it is a small script
    #[cfg(target_os = "linux")]
    async fn fake_release(program: &'static str, sum: String) -> String {
        use tokio::io::AsyncReadExt;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("").to_string();
                let answer = match path.as_str() {
                    "/latest" => "HTTP/1.1 302 Found\r\nLocation: /tag/2030.01.02\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                    p => {
                        let body = if p.ends_with("SUMS") { format!("{sum}  {}\n", asset().unwrap()) } else { program.to_string() };
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    }
                };
                let _ = s.write_all(answer.as_bytes()).await;
            }
        });
        base
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn updates_only_to_a_checked_working_copy() {
        const OLD: &str = "#!/bin/sh\necho 2026.09.27\n";
        const NEW: &str = "#!/bin/sh\necho 2030.01.02\n";
        const BROKEN: &str = "#!/bin/sh\nexit 1\n";
        let dir = std::env::temp_dir().join(format!("orang-ytdlp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let own = dir.join("yt-dlp");
        std::fs::write(&own, OLD).unwrap();
        std::fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let sum = |p: &str| hex::encode(Sha256::digest(p.as_bytes()));

        assert!(install(&fake_release(NEW, sum("other")).await, &own).await.unwrap_err().contains("checksum"));
        assert!(install(&fake_release(BROKEN, sum(BROKEN)).await, &own).await.unwrap_err().contains("doesn't start"));
        assert_eq!(std::fs::read_to_string(&own).unwrap(), OLD);
        assert!(!dir.join("yt-dlp.new").exists());

        assert_eq!(install(&fake_release(NEW, sum(NEW)).await, &own).await, Ok(true));
        assert_eq!(std::fs::read_to_string(&own).unwrap(), NEW);
        assert_eq!(install(&fake_release(NEW, sum(NEW)).await, &own).await, Ok(false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
