pub mod control;
pub mod discord;
pub mod downloads;
pub mod hub;
pub mod ipc;
pub mod library;
pub mod lyrics;
pub mod mpris;
pub mod mpv_ffi;
pub mod paths;
pub mod player;
pub mod proc;
pub mod search;
pub mod settings;
#[cfg(target_os = "linux")]
pub mod shortcuts;
pub mod skins;
pub mod snow;
pub mod spectrum;
pub mod spotify;
pub mod together;
pub mod tracks;
pub mod visualizer;
#[cfg(windows)]
pub mod win;
pub mod wmp_runtime;
pub mod youtube;
pub mod ytdlp;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
