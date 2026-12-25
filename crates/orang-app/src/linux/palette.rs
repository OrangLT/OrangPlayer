use super::hyprland;
use crate::theme::Theme;
use eframe::egui::Color32;
use notify::{RecursiveMode, Watcher};
use orang_core::paths;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    accent: Color32,
    /// only when the file has both
    base: Option<(Color32, Color32)>,
}

static NOW: Mutex<Option<Palette>> = Mutex::new(None);

fn files() -> [PathBuf; 3] {
    let hypr = paths::config_base_dir().join("hypr");
    [paths::cache_base_dir().join("wal/colors.json"), hypr.join("colors.lua"), hypr.join("colors.conf")]
}

/// #rrggbb, rgba(rrggbbaa), rgb(rrggbb) or 0xaarrggbb
fn color(s: &str) -> Option<Color32> {
    let s = s.trim().trim_matches(|c| matches!(c, '"' | '\'' | ',' | ' '));
    let hex = match s.strip_prefix("0x") {
        Some(argb) if argb.len() == 8 => argb.get(2..)?,
        Some(_) => return None,
        None => {
            let body = s.strip_prefix("rgba(").or(s.strip_prefix("rgb(")).and_then(|b| b.strip_suffix(')')).or(s.strip_prefix('#'))?;
            if body.len() != 6 && body.len() != 8 {
                return None;
            }
            body.get(..6)?
        }
    };
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn from_pywal(text: &str) -> Option<Palette> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let get = |a: &str, b: &str| v[a][b].as_str().and_then(color);
    Some(Palette { accent: get("colors", "color4")?, base: get("special", "background").zip(get("special", "foreground")) })
}

/// matugen writes `$primary = rgba(..)` or `primary = "0xff.."`
fn from_matugen(text: &str) -> Option<Palette> {
    let get = |name: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim().trim_start_matches('$') == name).then(|| color(v)).flatten()
        })
    };
    Some(Palette { accent: get("primary")?, base: get("surface").or_else(|| get("background")).zip(get("on_surface")) })
}

fn border(reply: &str) -> Option<Palette> {
    let accent = reply.split(|c: char| !c.is_ascii_hexdigit()).find(|w| w.len() == 8).and_then(|w| color(&format!("0x{w}")))?;
    Some(Palette { accent, base: None })
}

/// the last changed file wins, then the border color of hyprland
fn read() -> Option<Palette> {
    let mut found: Vec<_> = files().into_iter().filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
        .into_iter()
        .find_map(|(_, p)| {
            let text = std::fs::read_to_string(&p).ok()?;
            if p.extension().is_some_and(|e| e == "json") { from_pywal(&text) } else { from_matugen(&text) }
        })
        .or_else(|| border(&hyprland::request("j/getoption general.col.active_border")?))
}

fn watch(repaint: impl Fn() + Send + 'static) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("orang-palette".into()).spawn(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if e.is_ok_and(|e| !e.kind.is_access()) {
                let _ = tx.send(());
            }
        })
        .ok();
        for dir in files().iter().filter_map(|f| f.parent()) {
            if let Some(w) = &mut watcher {
                let _ = w.watch(dir, RecursiveMode::NonRecursive);
            }
        }
        loop {
            let next = read();
            if std::mem::replace(&mut *NOW.lock().unwrap(), next) != next {
                repaint();
            }
            if rx.recv().is_err() {
                return;
            }
            // hyprland needs a moment to load its config again
            while rx.recv_timeout(Duration::from_millis(400)).is_ok() {}
        }
    });
}

fn light(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn apply(t: &mut Theme, p: Palette) {
    if let Some((bg, fg)) = p.base.filter(|(b, f)| contrast(*b, *f) >= 7.0) {
        t.dark = light(bg) < light(fg);
        t.surface0 = bg;
        t.surface1 = mix(bg, fg, 0.03);
        t.surface2 = mix(bg, fg, 0.05);
        t.surface3 = mix(bg, fg, 0.10);
        t.surface4 = mix(bg, fg, 0.16);
        t.border = mix(bg, fg, 0.12);
        t.border_strong = mix(bg, fg, 0.24);
        t.ink = fg;
        t.ink_secondary = mix(fg, bg, 0.20);
        t.ink_muted = mix(fg, bg, 0.35);
    }
    // a dark accent moves toward the text until it shows
    let mut accent = p.accent;
    for _ in 0..12 {
        if contrast(accent, t.surface1) >= 3.0 {
            break;
        }
        accent = mix(accent, t.ink, 0.12);
    }
    t.primary = accent;
    t.primary_hover = mix(accent, t.ink, 0.12);
    t.primary_active = mix(accent, t.surface0, 0.18);
    t.primary_soft = crate::theme::alpha(accent, 0.28);
    t.ink_on_primary = if contrast(Color32::WHITE, accent) >= contrast(Color32::BLACK, accent) { Color32::WHITE } else { Color32::BLACK };
    t.art = accent;
}

pub const KEY: &str = "theme/desktopColors";

pub fn tint(theme: &mut Theme, on: bool, ctx: &eframe::egui::Context) {
    if !on {
        return;
    }
    let ctx = ctx.clone();
    watch(move || ctx.request_repaint());
    if let Some(p) = *NOW.lock().unwrap() {
        apply(theme, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_source() {
        let c = Color32::from_rgb(0x12, 0x34, 0x56);
        for s in ["#123456", " rgba(123456ff)", "rgb(123456)", "\"0xff123456\","] {
            assert_eq!(color(s), Some(c), "{s}");
        }
        for s in ["", "#12", "rgba(1,2,3,1)", "0x12", "#\u{e9}\u{e9}\u{e9}"] {
            assert_eq!(color(s), None, "{s}");
        }
        let wal = r##"{"special":{"background":"#000000","foreground":"#ffffff"},"colors":{"color4":"#123456"}}"##;
        assert_eq!(from_pywal(wal).unwrap(), Palette { accent: c, base: Some((Color32::BLACK, Color32::WHITE)) });
        assert_eq!(from_matugen("$image = /a.png\n$on_primary = rgba(ffffffff)\n$primary = rgba(123456ff)\n").unwrap().accent, c);
        assert_eq!(from_matugen("return {\n    primary = \"0xff123456\",\n}").unwrap().accent, c);
    }

    #[test]
    fn stays_readable() {
        for accent in ["#000000", "#ffffff", "#7f7f7f", "#0000ff"] {
            let mut t = Theme::hyprland();
            apply(&mut t, Palette { accent: color(accent).unwrap(), base: None });
            assert!(contrast(t.primary, t.surface1) >= 3.0, "{accent}");
            assert!(contrast(t.ink_on_primary, t.primary) >= 4.5, "{accent}");
        }
    }
}
