use crate::assets;
use crate::theme::Theme;
use eframe::egui::Color32;
use orang_core::hub::AppCore;
use orang_core::player::Player;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, w};

const OPEN: &str = "--open-link=";
const PREVIOUS: u32 = 1;
const PLAY: u32 = 2;
const NEXT: u32 = 3;
const TIMER: usize = 0x4f50;

static RUNNING: AtomicBool = AtomicBool::new(false);
/// a see through skin is on
pub static BARE: AtomicBool = AtomicBool::new(false);

/// the short lived process that open() starts
pub fn opened_link() -> bool {
    let Some(target) = std::env::args_os().nth(1).and_then(|a| a.to_str()?.strip_prefix(OPEN).map(String::from)) else { return false };
    let target = if target.contains("://") { target } else { target.replace('/', "\\") };
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    true
}

/// a browser started by us would close together with the app
pub fn open(target: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let start = |flags| Command::new(&exe).arg(format!("{OPEN}{target}")).creation_flags(flags).spawn();
    if start(orang_core::win::BREAKAWAY).is_err() {
        let _ = start(0);
    }
}

/// no window shows when graphics fail, so try opengl once and say why
pub fn run(start: impl FnOnce() -> eframe::Result) -> eframe::Result {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(start));
    let error = match result {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(eframe::Error::AppCreation(e))) => {
            message(&format!("OrangPlayer couldn't start.\n\n{e}"));
            return Ok(());
        }
        Err(panic) if RUNNING.load(Ordering::SeqCst) => std::panic::resume_unwind(panic),
        Ok(Err(e)) => e.to_string(),
        Err(panic) => panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default(),
    };
    eprintln!("graphics failed: {error}");
    if std::env::var_os("ORANG_GL").is_none() {
        if let Ok(exe) = std::env::current_exe() {
            let again = Command::new(exe).args(std::env::args_os().skip(1)).env("ORANG_GL", "opengl").creation_flags(orang_core::win::BREAKAWAY).spawn();
            if again.is_ok() {
                return Ok(());
            }
        }
    }
    // the part before it is a dump of settings
    let error = error.rsplit("Error: ").next().unwrap_or_default();
    message(&format!("OrangPlayer needs a graphics driver with DirectX 11 or OpenGL 3, and neither worked on this PC. Installing the newest driver for your graphics card usually fixes this.\n\n{error}"));
    Ok(())
}

/// what fits between the taskbar and the title bar when the normal size doesnt
pub fn smaller_size(width: f32, height: f32) -> Option<[f32; 2]> {
    let mut area = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut area).cast()), Default::default()) }.ok()?;
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let (w, h) = ((area.right - area.left) as f32 / scale - 16.0, (area.bottom - area.top) as f32 / scale - 40.0);
    (w < width || h < height).then(|| [w.min(width), h.min(height)])
}

fn message(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("OrangPlayer"), MB_OK | MB_ICONERROR) };
}

fn color(c: Color32) -> COLORREF {
    COLORREF(u32::from_le_bytes([c.r(), c.g(), c.b(), 0]))
}

pub struct Window {
    hwnd: HWND,
    bar: Option<(Color32, Color32, bool)>,
}

struct Taskbar {
    list: ITaskbarList3,
    play: HICON,
    pause: HICON,
}

struct Hook {
    player: Arc<Player>,
    progress: Box<dyn Fn() -> Option<f64>>,
    save: Box<dyn Fn()>,
    created: u32,
    taskbar: RefCell<Option<Taskbar>>,
    shown: Cell<(Option<bool>, Option<u64>)>,
}

impl Window {
    pub fn new(cc: &eframe::CreationContext<'_>, core: &AppCore) -> Self {
        RUNNING.store(true, Ordering::SeqCst);
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as _),
            _ => HWND::default(),
        };
        let downloads = core.downloads.clone();
        let (player, settings) = (core.player.clone(), core.settings.clone());
        let hook = Box::new(Hook {
            player: core.player.clone(),
            progress: Box::new(move || {
                let items = downloads.items();
                let busy: Vec<f64> = items.iter().filter(|i| i.state == "queued" || i.state == "downloading").map(|i| i.progress * 100.0).collect();
                (!busy.is_empty()).then(|| busy.iter().sum::<f64>() / busy.len() as f64)
            }),
            save: Box::new(move || {
                player.save_session();
                if let Ok(mut s) = settings.lock() {
                    s.save();
                }
            }),
            created: unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) },
            taskbar: RefCell::new(None),
            shown: Cell::new((None, None)),
        });
        unsafe {
            // never freed, the window lives as long as the app
            let _ = SetWindowSubclass(hwnd, Some(procedure), 1, Box::into_raw(hook) as usize);
            SetTimer(Some(hwnd), TIMER, 500, None);
        }
        Self { hwnd, bar: None }
    }

    /// egui gives every window without a title bar a square shadow
    pub fn no_shadow(&self, frame: &eframe::Frame) {
        use winit::platform::windows::WindowExtWindows;
        if BARE.load(Ordering::Relaxed)
            && let Some(window) = frame.winit_window()
        {
            window.set_undecorated_shadow(false);
        }
    }

    pub fn title_bar(&mut self, theme: &Theme) {
        let want = (theme.surface1, theme.ink, theme.dark);
        if self.bar == Some(want) {
            return;
        }
        self.bar = Some(want);
        let dark = BOOL::from(theme.dark);
        let (back, ink) = (color(want.0), color(want.1));
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
            // windows 11 only
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_CAPTION_COLOR, (&raw const back).cast(), 4);
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_TEXT_COLOR, (&raw const ink).cast(), 4);
        }
    }
}

fn icon(name: &str) -> Option<HICON> {
    let mut light = 0u32;
    let mut size = 4u32;
    unsafe {
        let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut light).cast()), Some(&mut size));
        let px = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let shade = if light == 1 { 0x20 } else { 0xff };
        let pixels = assets::rasterize_svg_pixmap(assets::icon_svg(name)?, px, true)?;
        let rgba: Vec<u8> = pixels.data().chunks_exact(4).flat_map(|p| [shade, shade, shade, p[3]]).collect();
        let mut png = Vec::new();
        image::RgbaImage::from_raw(px, px, rgba)?.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        CreateIconFromResourceEx(&png, true, 0x0003_0000, px as i32, px as i32, LR_DEFAULTCOLOR).ok()
    }
}

fn button(id: u32, icon: HICON, tip: &str) -> THUMBBUTTON {
    let mut b = THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: id, hIcon: icon, dwFlags: THBF_ENABLED, ..Default::default() };
    for (to, from) in b.szTip.iter_mut().zip(tip.encode_utf16()) {
        *to = from;
    }
    b
}

impl Hook {
    fn add_buttons(&self, hwnd: HWND) -> Option<()> {
        unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            list.HrInit().ok()?;
            let bar = Taskbar { list, play: icon("play-fill")?, pause: icon("pause-fill")? };
            let buttons = [
                button(PREVIOUS, icon("skip-back-fill")?, "Previous"),
                button(PLAY, bar.play, "Play"),
                button(NEXT, icon("skip-forward-fill")?, "Next"),
            ];
            bar.list.ThumbBarAddButtons(hwnd, &buttons).ok()?;
            self.taskbar.replace(Some(bar));
            self.shown.set((None, None));
        }
        Some(())
    }

    fn refresh(&self, hwnd: HWND) {
        let bar = self.taskbar.borrow();
        let Some(bar) = bar.as_ref() else { return };
        let paused = self.player.paused();
        let done = (self.progress)().map(|p| p.clamp(0.0, 100.0) as u64);
        let (old_paused, old_done) = self.shown.replace((Some(paused), done));
        unsafe {
            if old_paused != Some(paused) {
                let b = if paused { button(PLAY, bar.play, "Play") } else { button(PLAY, bar.pause, "Pause") };
                let _ = bar.list.ThumbBarUpdateButtons(hwnd, &[b]);
            }
            if old_done != done {
                let _ = match done {
                    // no percent yet
                    Some(0) => bar.list.SetProgressState(hwnd, TBPF_INDETERMINATE),
                    Some(p) => bar.list.SetProgressState(hwnd, TBPF_NORMAL).and_then(|_| bar.list.SetProgressValue(hwnd, p, 100)),
                    None => bar.list.SetProgressState(hwnd, TBPF_NOPROGRESS),
                };
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, data: usize) -> LRESULT {
    // SAFETY: made by Window::new and never freed
    let hook = unsafe { &*(data as *const Hook) };
    match msg {
        WM_TIMER if wp.0 == TIMER => {
            hook.refresh(hwnd);
            return LRESULT(0);
        }
        WM_COMMAND if (wp.0 >> 16) as u32 == THBN_CLICKED => {
            match (wp.0 & 0xffff) as u32 {
                PREVIOUS => hook.player.previous(),
                PLAY => hook.player.toggle_pause(),
                NEXT => hook.player.next(),
                _ => {}
            }
            return LRESULT(0);
        }
        // sign out, shutdown or the installer replacing files
        WM_ENDSESSION if wp.0 != 0 => {
            (hook.save)();
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        m if m == hook.created => {
            hook.add_buttons(hwnd);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
