//! 走查用独立会话探针：以独立互斥名与配置路径运行完整 `run_native`，不干扰正式运行实例。
use std::path::PathBuf;

fn main() {
    let dir = std::env::temp_dir().join(format!("wt_close_probe_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg: PathBuf = dir.join("settings.json");
    std::fs::write(
        &cfg,
        r#"{"Enabled":false,"MinimizeToTray":true,"StartWithWindows":false,"Targets":[],"WindowWidth":385,"WindowHeight":720}"#,
    )
    .unwrap();
    let code = window_tinter::native_ui::state::run_native(Some(cfg), "WindowTinter.CloseProbe", false);
    std::process::exit(code);
}
