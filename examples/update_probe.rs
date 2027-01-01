//! 对真实 GitHub Release 实测在线更新：拉取 latest.json → 比较版本 → 下载 zip 校验 sha256 → 解压暂存
use window_tinter::update;

fn main() {
    let info = update::check_manifest().expect("check_manifest failed");
    println!(
        "check_manifest OK: version={} size={} sha256={}",
        info.version,
        info.windows.as_ref().map(|a| a.size).unwrap_or(0),
        info.windows.as_ref().map(|a| a.sha256.clone()).unwrap_or_default()
    );
    assert!(!info.version.is_empty());

    let scope = window_tinter::app::scope::InstanceScope::named("WindowTinter.UpdateProbe");
    let exe = update::download_and_stage(
        &info,
        None,
        |s| println!("stage progress: {s}"),
        scope.update_staging_dir(),
    )
    .expect("download_and_stage failed");
    let meta = std::fs::metadata(&exe).unwrap();
    println!("download_and_stage OK: path={} bytes={}", exe.display(), meta.len());
    assert!(meta.len() > 1_000_000);
}
