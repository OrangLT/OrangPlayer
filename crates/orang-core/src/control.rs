use crate::hub::UiNotification;
use crate::library::Library;
use crate::paths;
use crate::player::{Player, PlayerSnapshot};
use crate::tracks;
use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// a message that starts with this is a command, not files to open
pub const MARK: &str = "@cmd";

pub const HELP: &str = "\
Usage: orangplayer [file or link ...]
       orangplayer <command>

Playback
  play-pause, play, pause, stop, next, previous
  seek +10 | -10 | 90 | 1:30
  volume +5 | -5 | 40
  mute, shuffle, repeat   add on, off, one or all to set it
  like                    add on or off to set it

Windows
  show, hide, toggle      the main window
  mini                    open or close the mini player
  pip                     open or close picture in picture
  fullscreen
  search TEXT

Bars and scripts
  status                          one readable line
  status --format json            everything as JSON
  status --format waybar          text, tooltip and class for Waybar
  status --format '{artist} {title}'
  status --follow                 a new line on every change

  quit, help, version
";

pub static COVER_FILE: OnceLock<fn(&str) -> PathBuf> = OnceLock::new();
static STARTUP: Mutex<Option<WindowCommand>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    By(f64),
    To(f64),
}

impl Amount {
    fn apply(self, now: f64) -> f64 {
        match self {
            Amount::By(v) => now + v,
            Amount::To(v) => v,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowCommand {
    Show,
    Hide,
    Toggle,
    Mini,
    Pip,
    Fullscreen,
    Search(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(Amount),
    Volume(Amount),
    Mute(Option<bool>),
    Shuffle(Option<bool>),
    Repeat(Option<String>),
    Like(Option<bool>),
    Window(WindowCommand),
    Status { format: String, follow: bool },
    Quit,
    Help,
    Version,
}

fn on_off(arg: Option<&str>) -> Result<Option<bool>, String> {
    match arg {
        None | Some("toggle") => Ok(None),
        Some("on") => Ok(Some(true)),
        Some("off") => Ok(Some(false)),
        Some(other) => Err(format!("Use on or off, not {other}")),
    }
}

/// reads 90, 1:30, +10 and -5%
fn amount(arg: Option<&str>, what: &str) -> Result<Amount, String> {
    let bad = || format!("{what} needs a number like +5, -5 or 40");
    let raw = arg.ok_or_else(bad)?;
    let (sign, body) = match raw.as_bytes().first() {
        Some(b'+') => (Some(1.0), &raw[1..]),
        Some(b'-') => (Some(-1.0), &raw[1..]),
        _ => (None, raw),
    };
    let mut total = 0.0;
    for part in body.trim_end_matches(['%', 's']).split(':') {
        let digits = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit() || c == '.');
        let v: f64 = if digits { part.parse().map_err(|_| bad())? } else { return Err(bad()) };
        total = total * 60.0 + v;
    }
    Ok(match sign {
        Some(s) => Amount::By(s * total),
        None => Amount::To(total),
    })
}

/// none means the arguments are files or links
pub fn parse(args: &[String]) -> Option<Result<Command, String>> {
    use Command::*;
    let word = args.first()?.as_str();
    let arg = args.get(1).map(String::as_str);
    let mut most = 2;
    let cmd = match word {
        "play-pause" | "next" | "previous" | "prev" | "play" | "pause" | "stop" | "quit" | "show" | "hide" | "toggle" | "mini"
        | "pip" | "fullscreen" | "help" | "--help" | "-h" | "version" | "--version" => {
            most = 1;
            Ok(match word {
                "play-pause" => PlayPause,
                "next" => Next,
                "previous" | "prev" => Previous,
                "play" => Play,
                "pause" => Pause,
                "stop" => Stop,
                "quit" => Quit,
                "show" => Window(WindowCommand::Show),
                "hide" => Window(WindowCommand::Hide),
                "toggle" => Window(WindowCommand::Toggle),
                "mini" => Window(WindowCommand::Mini),
                "pip" => Window(WindowCommand::Pip),
                "fullscreen" => Window(WindowCommand::Fullscreen),
                "version" | "--version" => Version,
                _ => Help,
            })
        }
        "seek" => amount(arg, "seek").map(Seek),
        "volume" => amount(arg, "volume").map(Volume),
        "mute" => on_off(arg).map(Mute),
        "shuffle" => on_off(arg).map(Shuffle),
        "like" => on_off(arg).map(Like),
        "repeat" => match arg {
            None => Ok(Repeat(None)),
            Some(m @ ("off" | "one" | "all")) => Ok(Repeat(Some(m.into()))),
            Some(other) => Err(format!("Use off, one or all, not {other}")),
        },
        "search" => {
            most = usize::MAX;
            Ok(Window(WindowCommand::Search(args[1..].join(" ").trim().to_string())))
        }
        "status" => {
            most = usize::MAX;
            status_args(&args[1..])
        }
        _ => return None,
    };
    if cmd.is_ok() && args.len() > most {
        return Some(Err(format!("{word} got too many words")));
    }
    Some(cmd)
}

fn status_args(args: &[String]) -> Result<Command, String> {
    let (mut format, mut follow) = ("{line}".to_string(), false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--follow" | "-F" => follow = true,
            "--format" | "-f" => format = it.next().ok_or("--format needs json, waybar or a text like '{title}'")?.clone(),
            other => match other.strip_prefix("--format=") {
                Some(f) => format = f.to_string(),
                None => return Err(format!("status does not know {other}")),
            },
        }
    }
    Ok(Command::Status { format, follow })
}

pub fn take_startup() -> Option<WindowCommand> {
    STARTUP.lock().unwrap().take()
}

#[derive(Clone)]
pub struct Control {
    pub player: Arc<Player>,
    pub library: Library,
    pub runtime: tokio::runtime::Handle,
    pub notify: Arc<dyn Fn(UiNotification) + Send + Sync>,
}

impl Control {
    pub fn run(&self, cmd: Command) -> Result<(), String> {
        let p = &self.player;
        match cmd {
            Command::PlayPause => p.toggle_pause(),
            Command::Play => p.set_paused(false),
            Command::Pause => p.set_paused(true),
            Command::Stop => p.stop(),
            Command::Next => p.next(),
            Command::Previous => p.previous(),
            Command::Seek(a) => {
                let s = p.snapshot();
                if s.track.is_none() {
                    return Err("Nothing is playing".into());
                }
                p.seek(a.apply(s.position).clamp(0.0, s.duration.max(0.0)));
            }
            Command::Volume(a) => p.set_volume(a.apply(p.volume()).clamp(0.0, 100.0)),
            Command::Mute(on) => p.set_muted(on.unwrap_or(!p.muted())),
            Command::Shuffle(on) => p.set_shuffle(on.unwrap_or(!p.shuffle())),
            Command::Repeat(mode) => {
                let next = mode.unwrap_or_else(|| match p.repeat().as_str() {
                    "off" => "all".into(),
                    "all" => "one".into(),
                    _ => "off".into(),
                });
                p.set_repeat(&next);
            }
            Command::Like(on) => {
                let t = p.track().filter(|t| !t.is_empty()).ok_or("Nothing is playing")?;
                self.library.set_liked(&t, on.unwrap_or(!self.library.is_liked(&t.key())));
            }
            Command::Window(WindowCommand::Pip) if !p.snapshot().has_video => return Err("No video is playing".into()),
            Command::Window(w) => (self.notify)(UiNotification::Window(w)),
            Command::Quit => (self.notify)(UiNotification::QuitApp),
            Command::Status { .. } | Command::Help | Command::Version => {}
        }
        Ok(())
    }

    fn line(&self, format: &str) -> String {
        let snap = self.player.snapshot();
        let liked = snap.track.as_ref().is_some_and(|t| self.library.is_liked(&t.key()));
        render(&status(&snap, liked), format)
    }

    /// status --follow keeps the writer until it breaks
    pub fn serve(&self, args: Vec<String>, mut out: Box<dyn Write + Send>) {
        let words: Vec<String> = args.into_iter().filter(|a| a != MARK).collect();
        let cmd = match parse(&words) {
            Some(Ok(c)) => c,
            Some(Err(e)) => return drop(writeln!(out, "!{e}")),
            None => return drop(writeln!(out, "!Unknown command")),
        };
        if let Command::Status { format, follow } = cmd {
            let mut last = self.line(&format);
            if writeln!(out, "{last}").and_then(|_| out.flush()).is_err() || !follow {
                return;
            }
            let ctl = self.clone();
            self.runtime.spawn(async move {
                use tokio::sync::broadcast::error::RecvError::Closed;
                let mut events = ctl.player.subscribe();
                let mut likes = ctl.library.subscribe();
                loop {
                    let closed = tokio::select! {
                        e = events.recv() => matches!(e, Err(Closed)),
                        e = likes.recv() => matches!(e, Err(Closed)),
                    };
                    if closed {
                        return;
                    }
                    // take everything that piled up, one line is enough
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    events = events.resubscribe();
                    likes = likes.resubscribe();
                    let line = ctl.line(&format);
                    if line != last {
                        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
                            return;
                        }
                        last = line;
                    }
                }
            });
        } else if let Err(e) = self.run(cmd) {
            let _ = writeln!(out, "!{e}");
        }
    }
}

fn cover_file(art: &str) -> String {
    if art.is_empty() {
        return String::new();
    }
    let path = match COVER_FILE.get() {
        Some(f) if art.starts_with("http") => f(art),
        _ => PathBuf::from(paths::from_file_url(art)),
    };
    if path.is_file() { path.to_string_lossy().into_owned() } else { String::new() }
}

fn status(snap: &PlayerSnapshot, liked: bool) -> Map<String, Value> {
    let track = snap.track.clone().filter(|t| !t.is_empty()).unwrap_or_default();
    let state = if track.is_empty() {
        "stopped"
    } else if snap.paused || snap.idle {
        "paused"
    } else {
        "playing"
    };
    let percent = if snap.duration > 0.0 { (snap.position / snap.duration * 100.0).clamp(0.0, 100.0).round() } else { 0.0 };
    let title = if track.is_empty() { String::new() } else { track.display_title() };
    let Value::Object(m) = json!({
        "running": true,
        "status": state,
        "title": title,
        "artist": track.artist,
        "album": track.album,
        "source": track.source,
        "cover": cover_file(&track.art),
        "position": snap.position.max(0.0) as i64,
        "duration": snap.duration.max(0.0) as i64,
        "percent": percent as i64,
        "volume": snap.volume.round() as i64,
        "muted": snap.muted,
        "liked": liked,
        "shuffle": snap.shuffle,
        "repeat": snap.repeat,
        "video": snap.has_video && !snap.audio_only,
        "queue": snap.queue.len(),
        "index": snap.index,
    }) else {
        unreachable!()
    };
    m
}

pub fn not_running() -> Map<String, Value> {
    let mut m = status(&PlayerSnapshot::default(), false);
    m.insert("running".into(), false.into());
    m
}

fn text(m: &Map<String, Value>, key: &str) -> String {
    match m.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(v) if matches!(key, "position" | "duration") => tracks::format_time(v.as_f64().unwrap_or(0.0)),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

fn pango(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn render(m: &Map<String, Value>, format: &str) -> String {
    let song = [text(m, "artist"), text(m, "title")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
    match format {
        "json" => Value::Object(m.clone()).to_string(),
        "waybar" => {
            let state = text(m, "status");
            let mut class = vec![state.clone()];
            if m["liked"] == true {
                class.push("liked".into());
            }
            let tip = if song.is_empty() {
                "Nothing playing".to_string()
            } else {
                [text(m, "title"), text(m, "artist"), text(m, "album")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
            };
            json!({ "text": pango(&song), "tooltip": pango(&tip), "alt": state, "class": class, "percentage": m["percent"] }).to_string()
        }
        "{line}" if song.is_empty() => "Nothing playing".into(),
        "{line}" => format!("{} ({}, {} / {})", song, text(m, "status"), text(m, "position"), text(m, "duration")),
        _ => {
            // one pass, so a title with braces in it stays as it is
            let mut out = String::new();
            let mut rest = format;
            while let Some(i) = rest.find('{') {
                out.push_str(&rest[..i]);
                rest = &rest[i..];
                match rest.find('}').filter(|e| m.contains_key(&rest[1..*e])) {
                    Some(e) => {
                        out.push_str(&text(m, &rest[1..e]));
                        rest = &rest[e + 1..];
                    }
                    None => {
                        out.push('{');
                        rest = &rest[1..];
                    }
                }
            }
            out.push_str(rest);
            out.replace("\\n", "\n")
        }
    }
}

pub enum Client {
    NotACommand,
    /// the app has to be opened first, the command waits for it
    Start,
    Done(i32),
}

#[cfg(unix)]
pub fn client(args: &[String]) -> Client {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    let cmd = match parse(args) {
        None => return Client::NotACommand,
        Some(Err(e)) => {
            eprintln!("{e}");
            return Client::Done(2);
        }
        Some(Ok(c)) => c,
    };
    // println panics when the reader went away
    let say = |s: &str| writeln!(std::io::stdout(), "{s}").and_then(|_| std::io::stdout().flush()).is_ok();
    match &cmd {
        Command::Help => {
            say(HELP.trim_end());
            return Client::Done(0);
        }
        Command::Version => {
            say(&format!("OrangPlayer {}", env!("CARGO_PKG_VERSION")));
            return Client::Done(0);
        }
        _ => {}
    }
    let mut lines = vec![MARK.to_string()];
    lines.extend(args.iter().map(|a| a.replace('\n', " ")));
    let payload = lines.join("\n");
    let mut quiet = false;
    loop {
        let Ok(mut stream) = UnixStream::connect(paths::instance_socket()) else {
            match &cmd {
                Command::Status { format, follow } => {
                    if !quiet && !say(&render(&not_running(), format)) || !follow {
                        return Client::Done(0);
                    }
                    quiet = true;
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                Command::Window(w @ (WindowCommand::Show | WindowCommand::Toggle | WindowCommand::Mini | WindowCommand::Search(_))) => {
                    *STARTUP.lock().unwrap() = Some(if *w == WindowCommand::Toggle { WindowCommand::Show } else { w.clone() });
                    return Client::Start;
                }
                _ => {
                    eprintln!("OrangPlayer is not running");
                    return Client::Done(1);
                }
            }
        };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        if stream.write_all(payload.as_bytes()).and_then(|_| stream.shutdown(std::net::Shutdown::Write)).is_err() {
            eprintln!("OrangPlayer did not answer");
            return Client::Done(1);
        }
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if let Some(e) = line.strip_prefix('!') {
                eprintln!("{e}");
                return Client::Done(1);
            }
            if !say(&line) {
                return Client::Done(0);
            }
        }
        if !matches!(cmd, Command::Status { follow: true, .. }) {
            return Client::Done(0);
        }
        // the app closed, wait for the next one
        quiet = false;
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(not(unix))]
pub fn client(_args: &[String]) -> Client {
    Client::NotACommand
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<Result<Command, String>> {
        parse(&s.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn parses_commands_and_leaves_files_alone() {
        assert_eq!(p("play-pause"), Some(Ok(Command::PlayPause)));
        assert_eq!(p("seek +10"), Some(Ok(Command::Seek(Amount::By(10.0)))));
        assert_eq!(p("seek -1:30"), Some(Ok(Command::Seek(Amount::By(-90.0)))));
        assert_eq!(p("seek 1:02:03"), Some(Ok(Command::Seek(Amount::To(3723.0)))));
        assert_eq!(p("volume 40%"), Some(Ok(Command::Volume(Amount::To(40.0)))));
        assert_eq!(p("search daft punk"), Some(Ok(Command::Window(WindowCommand::Search("daft punk".into())))));
        assert_eq!(p("like off"), Some(Ok(Command::Like(Some(false)))));
        assert_eq!(
            p("status --follow --format=json"),
            Some(Ok(Command::Status { format: "json".into(), follow: true }))
        );
        for bad in ["seek", "seek ten", "seek +", "seek NaN", "volume +-5", "repeat maybe", "status --formt x", "next song.mp3"] {
            assert!(matches!(p(bad), Some(Err(_))), "{bad}");
        }
        for file in ["song.mp3", "https://youtu.be/A2VpR8HahKc", "--audio", "./next"] {
            assert_eq!(p(file), None, "{file}");
        }
    }

    #[test]
    fn renders_templates_and_waybar() {
        let track = crate::tracks::Track {
            source: "local".into(),
            path: "/a.mp3".into(),
            title: "{artist} & <b>".into(),
            artist: "Tom".into(),
            ..Default::default()
        };
        let snap = PlayerSnapshot { track: Some(track), position: 65.4, duration: 130.0, volume: 40.0, ..Default::default() };
        let m = status(&snap, true);
        assert_eq!(render(&m, "{title} {position} {volume}% {nope}"), "{artist} & <b> 1:05 40% {nope}");
        let w: Value = serde_json::from_str(&render(&m, "waybar")).unwrap();
        assert_eq!(w["text"], "Tom - {artist} &amp; &lt;b&gt;");
        assert_eq!(w["percentage"], 50);
        assert_eq!(w["class"][1], "liked");
        let j: Value = serde_json::from_str(&render(&m, "json")).unwrap();
        assert_eq!((j["position"].as_i64(), j["liked"].as_bool()), (Some(65), Some(true)));
        let off: Value = serde_json::from_str(&render(&not_running(), "waybar")).unwrap();
        assert_eq!((off["text"].as_str(), off["alt"].as_str()), (Some(""), Some("stopped")));
    }
}
