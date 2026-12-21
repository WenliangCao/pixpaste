//! Starting the app again. macOS applies a new Screen Recording grant only to a new process.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Waits for process `$1` to end, then opens `$2`.
const REOPEN: &str = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.1; done; exec open "$2""#;

/// Opens this app again as soon as it has quit. The caller quits.
pub fn reopen_after_quit() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = bundle_of(&exe).ok_or("Not running from an app bundle")?;
    Command::new("/bin/sh")
        .args(["-c", REOPEN, "sh", &std::process::id().to_string()])
        .arg(app)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The `.app` that `exe` is in.
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bundle_around_the_executable() {
        let exe = Path::new("/Applications/Pixpaste.app/Contents/MacOS/Pixpaste");
        assert_eq!(
            bundle_of(exe),
            Some(PathBuf::from("/Applications/Pixpaste.app"))
        );
        assert_eq!(bundle_of(Path::new("/tmp/target/debug/pixpaste")), None);
    }
}
