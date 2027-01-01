#![windows_subsystem = "windows"]

use std::ffi::OsString;

fn main() {
    let start_hidden = std::env::args_os().skip(1).any(|a: OsString| {
        let s = a.to_string_lossy();
        matches!(
            s.to_ascii_lowercase().as_str(),
            "/startup" | "/silent" | "/minimized" | "/background" | "/tray"
        )
    });
    let code = window_tinter::native_ui::state::run_native(None, "WindowTinter.Wpf", start_hidden);
    std::process::exit(code);
}
