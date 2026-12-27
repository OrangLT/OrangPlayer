#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod assets;
mod desktop;
mod dialogs;
mod fling;
#[cfg(target_os = "linux")]
mod linux;
mod menus;
mod pages;
mod skin;
mod state;
mod theme;
mod video;
mod views;
mod widgets;
#[cfg(windows)]
mod win;

fn main() -> eframe::Result {
    #[cfg(windows)]
    if win::opened_link() {
        return Ok(());
    }
    // a browser opened from here would inherit changed XDG variables
    if let Some(root) = std::env::var_os("ORANG_HOME") {
        orang_core::paths::set_test_root(Some(root.into()));
    }
    let mut args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match orang_core::control::client(&args) {
        orang_core::control::Client::Done(code) => std::process::exit(code),
        orang_core::control::Client::Start => args.clear(),
        orang_core::control::Client::NotACommand => {}
    }
    if orang_core::ipc::try_send_to_running(&args) {
        return Ok(());
    }
    #[cfg(windows)]
    orang_core::win::init();
    let (size, maximized) = desktop::start_size();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("OrangPlayer")
        .with_app_id("orangplayer")
        .with_inner_size(size)
        .with_min_inner_size(desktop::min_size(eframe::egui::vec2(980.0, 600.0)))
        .with_transparent(true);
    // a saved skin would have to leave maximized while the window is still hidden
    if maximized && matches!(orang_core::settings::IniStore::load().get_str("ui/skin").as_deref(), None | Some("" | "default")) {
        viewport = viewport.with_maximized(true);
    }
    if let Some(rgba) = assets::render_app_icon_rgba(256) {
        viewport = viewport.with_icon(eframe::egui::IconData { rgba, width: 256, height: 256 });
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let start = move || eframe::run_native("OrangPlayer", options, Box::new(move |cc| Ok(Box::new(app::OrangApp::new(cc, args)?))));
    #[cfg(windows)]
    return win::run(start);
    #[cfg(not(windows))]
    start()
}
