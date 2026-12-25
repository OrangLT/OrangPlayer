use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const HIDDEN: &str = "special:orangplayer";
const GAP: f64 = 24.0;

fn socket() -> Option<&'static PathBuf> {
    static SOCKET: OnceLock<Option<PathBuf>> = OnceLock::new();
    SOCKET
        .get_or_init(|| {
            let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
            let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
            Some(dir.join("hypr").join(sig).join(".socket.sock")).filter(|p| p.exists())
        })
        .as_ref()
}

pub fn active() -> bool {
    socket().is_some()
}

pub fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(socket()?).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn json(cmd: &str) -> Option<Value> {
    serde_json::from_str(&request(&format!("j/{cmd}"))?).ok()
}

fn dispatch(call: String) -> bool {
    let reply = request(&format!("/dispatch hl.dsp.{call}")).unwrap_or_default();
    let ok = reply.trim() == "ok";
    if !ok {
        eprintln!("hyprland: {call}: {}", reply.trim());
    }
    ok
}

#[derive(Debug, Clone)]
struct Client {
    sel: String,
    workspace: String,
    floating: bool,
    pinned: bool,
    fullscreen: bool,
    grouped: bool,
    at: (f64, f64),
    size: (f64, f64),
}

fn pair(v: &Value) -> (f64, f64) {
    (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0))
}

fn client() -> Option<Client> {
    let all = json("clients")?;
    let c = all.as_array()?.iter().find(|c| c["pid"].as_u64() == Some(std::process::id() as u64) && c["class"] == "orangplayer")?;
    Some(Client {
        sel: format!("address:{}", c["address"].as_str()?),
        workspace: c["workspace"]["name"].as_str().unwrap_or("").into(),
        floating: c["floating"] == true,
        pinned: c["pinned"] == true,
        fullscreen: c["fullscreen"].as_i64().unwrap_or(0) > 0,
        grouped: c["grouped"].as_array().is_some_and(|g| !g.is_empty()),
        at: pair(&c["at"]),
        size: pair(&c["size"]),
    })
}

/// the window shows up some time after the app starts
fn wait_client() -> Option<Client> {
    for _ in 0..100 {
        if let Some(c) = client() {
            return Some(c);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    None
}

struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// without the bars, in layout coordinates
fn free_area(m: &Value) -> Area {
    let n = |k: &str| m[k].as_f64().unwrap_or(0.0);
    let scale = if n("scale") > 0.0 { n("scale") } else { 1.0 };
    let (mut w, mut h) = (n("width") / scale, n("height") / scale);
    if n("transform") as i64 % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    let r = |i: usize| m["reserved"][i].as_f64().unwrap_or(0.0);
    Area { x: n("x") + r(0), y: n("y") + r(1), w: w - r(0) - r(2), h: h - r(1) - r(3) }
}

fn focused_area() -> Option<Area> {
    let all = json("monitors")?;
    let list = all.as_array()?;
    list.iter().find(|m| m["focused"] == true).or(list.first()).map(free_area)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub size: (f32, f32),
    /// small windows go to the corner and follow every workspace
    pub corner: bool,
}

#[derive(Default)]
struct Saved {
    /// the full window before the first shape
    normal: Option<Client>,
    /// the bottom right corner where the user left it
    small: Option<(f64, f64)>,
    shape: Option<Shape>,
}

static SAVED: Mutex<Saved> = Mutex::new(Saved { normal: None, small: None, shape: None });

/// calls run in order on their own thread, the ui never waits
fn later(job: impl FnOnce() + Send + 'static) {
    static JOBS: OnceLock<Mutex<Sender<Box<dyn FnOnce() + Send>>>> = OnceLock::new();
    if !active() {
        return;
    }
    let tx = JOBS.get_or_init(|| {
        let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
        std::thread::Builder::new()
            .name("orang-hyprland".into())
            .spawn(move || rx.into_iter().for_each(|job| job()))
            .expect("thread");
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(Box::new(job));
}

/// none puts it back how it was
pub fn shape(want: Option<Shape>) {
    later(move || {
        let Some(c) = wait_client() else { return };
        let w = &c.sel;
        let mut saved = SAVED.lock().unwrap();
        if saved.shape.is_some_and(|s| s.corner) {
            saved.small = Some((c.at.0 + c.size.0, c.at.1 + c.size.1));
        }
        if c.pinned {
            dispatch(format!("window.pin({{ window = \"{w}\", action = \"off\" }})"));
        }
        let Some(s) = want else {
            saved.shape = None;
            let Some(n) = saved.normal.take() else { return };
            if n.floating {
                place(w, n.size, n.at);
            } else {
                dispatch(format!("window.float({{ window = \"{w}\", action = \"off\" }})"));
            }
            return;
        };
        if saved.normal.is_none() {
            saved.normal = Some(c.clone());
        }
        if c.fullscreen {
            dispatch(format!("window.fullscreen_state({{ window = \"{w}\", internal = 0, client = 0, action = \"set\" }})"));
        }
        leave_group(&c);
        if !c.floating {
            dispatch(format!("window.float({{ window = \"{w}\", action = \"on\" }})"));
        }
        let size = (s.size.0 as f64, s.size.1 as f64);
        if let Some(a) = focused_area() {
            let corner = (a.x + a.w - size.0 - GAP, a.y + a.h - size.1 - GAP);
            let left = saved.small.map(|br| (br.0 - size.0, br.1 - size.1));
            let inside = |p: &(f64, f64)| p.0 >= a.x && p.1 >= a.y && p.0 + size.0 <= a.x + a.w && p.1 + size.1 <= a.y + a.h;
            let at = if s.corner {
                left.filter(inside).unwrap_or(corner)
            } else {
                (a.x + (a.w - size.0) / 2.0, a.y + (a.h - size.1) / 2.0)
            };
            place(w, size, at);
        }
        if s.corner {
            dispatch(format!("window.pin({{ window = \"{w}\", action = \"on\" }})"));
        }
        saved.shape = Some(s);
    });
}

/// a group moves and hides as one, the other windows should stay
fn leave_group(c: &Client) {
    if c.grouped {
        dispatch(format!("window.move({{ window = \"{}\", out_of_group = true }})", c.sel));
    }
}

/// a square border around a see through skin looks broken
pub fn bare(on: bool) {
    later(move || {
        let Some(c) = wait_client() else { return };
        for (prop, value) in [("border_size", "0"), ("rounding", "0"), ("no_shadow", "1"), ("no_blur", "1")] {
            let value = if on { value } else { "unset" };
            dispatch(format!("window.set_prop({{ window = \"{}\", prop = \"{prop}\", value = \"{value}\" }})", c.sel));
        }
    });
}

fn place(w: &str, size: (f64, f64), at: (f64, f64)) {
    dispatch(format!("window.resize({{ window = \"{w}\", x = {:.0}, y = {:.0} }})", size.0, size.1));
    dispatch(format!("window.move({{ window = \"{w}\", x = {:.0}, y = {:.0} }})", at.0, at.1));
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn show_now(focus: bool) {
    let Some(c) = wait_client() else { return };
    let w = &c.sel;
    if c.workspace == HIDDEN
        && let Some(name) = json("activeworkspace").and_then(|v| v["name"].as_str().map(quoted))
    {
        dispatch(format!("window.move({{ window = \"{w}\", workspace = {name}, follow = false }})"));
        if !c.pinned && SAVED.lock().unwrap().shape.is_some_and(|s| s.corner) {
            dispatch(format!("window.pin({{ window = \"{w}\", action = \"on\" }})"));
        }
    }
    if focus {
        dispatch(format!("focus({{ window = \"{w}\" }})"));
    }
}

fn hide_now() {
    let Some(c) = client() else { return };
    let w = &c.sel;
    if c.pinned {
        dispatch(format!("window.pin({{ window = \"{w}\", action = \"off\" }})"));
    }
    leave_group(&c);
    dispatch(format!("window.move({{ window = \"{w}\", workspace = \"{HIDDEN}\", follow = false }})"));
}

pub fn show() {
    later(|| show_now(true));
}

/// a hidden window draws no frames, so bring it here first
pub fn bring() {
    later(|| {
        let here = json("activeworkspace").and_then(|v| v["name"].as_str().map(String::from));
        let (Some(c), Some(here)) = (wait_client(), here) else { return };
        if c.workspace != here && !c.pinned {
            leave_group(&c);
            dispatch(format!("window.move({{ window = \"{}\", workspace = {}, follow = false }})", c.sel, quoted(&here)));
        }
    });
}

pub fn hide() {
    later(hide_now);
}

pub fn toggle() {
    later(|| {
        let focused = json("activewindow").and_then(|v| v["pid"].as_u64()) == Some(std::process::id() as u64);
        // a pinned mini is on screen even without the focus
        let shown = focused || client().is_some_and(|c| c.pinned);
        if shown { hide_now() } else { show_now(true) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_area_uses_scale_rotation_and_bars() {
        let m = serde_json::json!({ "x": 100, "y": 0, "width": 3840, "height": 2160, "scale": 1.5, "transform": 1, "reserved": [0, 40, 0, 10] });
        let a = free_area(&m);
        assert_eq!((a.x, a.y, a.w, a.h), (100.0, 40.0, 1440.0, 2510.0));
        assert_eq!(quoted("a\"b"), "\"a\\\"b\"");
    }
}
