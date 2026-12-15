//! Opening files and showing them in the system file manager, on macOS, Windows and Linux.

use std::path::Path;
use std::process::Command;

/// What the system file manager is called, for "Show in …" buttons.
pub const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "Explorer"
} else {
    "Files"
};

/// "Show in Finder" / "Show in Explorer".
pub fn show_in_label() -> String {
    format!("Show in {FILE_MANAGER}")
}

/// Opens `path` with its default app (a PDF in the PDF viewer, and so on).
pub fn open(path: &Path) {
    let _ = if cfg!(target_os = "macos") {
        Command::new("open").arg(path).spawn()
    } else if cfg!(windows) {
        // Explorer opens a file with its default app.
        Command::new("explorer").arg(path).spawn()
    } else {
        Command::new("xdg-open").arg(path).spawn()
    };
}

/// Shows `path` in the file manager, selected where the system allows it.
pub fn reveal(path: &Path) {
    let _ = if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(path).spawn()
    } else if cfg!(windows) {
        // `/select,` must be joined to the path in one argument.
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        Command::new("explorer").arg(arg).spawn()
    } else {
        // Linux file managers have no common "select this file": open its folder.
        Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()
    };
}
