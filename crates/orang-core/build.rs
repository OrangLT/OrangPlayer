fn main() {
    // cfg() here is the building machine, not the one the app is for
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-env-changed=MPV_DIR");
        if let Ok(dir) = std::env::var("MPV_DIR") {
            println!("cargo:rustc-link-search=native={dir}");
        }
        println!("cargo:rustc-link-lib=mpv");
        return;
    }
    if pkg_config::probe_library("mpv").is_err() {
        println!("cargo:rustc-link-lib=mpv");
    }
    if pkg_config::probe_library("libpulse").is_err() {
        println!("cargo:rustc-link-lib=pulse");
    }
}
