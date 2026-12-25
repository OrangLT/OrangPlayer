use std::ffi::OsStr;

/// start every helper here, windows opens a console for it otherwise
pub fn command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(program);
    #[cfg(windows)]
    c.creation_flags(crate::win::NO_WINDOW);
    c
}

pub async fn run_output(
    cmd: &mut tokio::process::Command,
    secs: u64,
) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
    #[cfg(windows)]
    let _tree = crate::win::tree(child.raw_handle());
    tokio::time::timeout(std::time::Duration::from_secs(secs), child.wait_with_output())
        .await
        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn helpers_start_without_a_console() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in std::fs::read_dir(src).unwrap().flatten() {
            if file.file_name() == "proc.rs" {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
            assert!(!text.contains("tokio::process::Command"), "use proc::command in {:?}", file.path());
        }
    }
}
