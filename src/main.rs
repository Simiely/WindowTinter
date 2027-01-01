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
    // 仅当显式设置非空环境变量时切换实例作用域（隔离验收/调试用），生产默认契约不变。
    let instance = std::env::var("WINDOWTINTER_INSTANCE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "WindowTinter.Wpf".to_string());
    let code = window_tinter::native_ui::state::run_native(None, &instance, start_hidden);
    std::process::exit(code);
}
