#![windows_subsystem = "windows"]

fn main() {
    let start_hidden = std::env::args().any(|a| {
        let l = a.to_ascii_lowercase();
        l == "/startup" || l == "/silent" || l == "/tray"
    });
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let cfg = exe_dir.map(|d| d.join("native_ui_demo.settings.json"));
    let code = window_tinter::native_ui::state::run_native(cfg, "WindowTinter.UiDemo", start_hidden);
    std::process::exit(code);
}
