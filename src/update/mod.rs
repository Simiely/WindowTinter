use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::diag::log;
use crate::domain::settings::Settings;

const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/Simiely/WindowTinter/releases/latest/download/latest.json";

#[derive(Clone, Debug, Deserialize)]
pub struct ReleaseAsset {
    pub url: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReleaseInfo {
    #[serde(default)]
    pub app: String,
    pub version: String,
    #[serde(default)]
    pub min_version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(skip)]
    pub windows: Option<ReleaseAsset>,
}

pub fn manifest_url() -> String {
    if let Ok(override_url) = std::env::var("WINDOWTINTER_UPDATE_FEED") {
        let t = override_url.trim();
        if t.starts_with("https://") || t.starts_with("http://") || t.starts_with("file://") || t.ends_with(".json") {
            return t.to_string();
        }
    }
    DEFAULT_MANIFEST_URL.to_string()
}

pub fn parse_manifest(json: &str) -> Result<ReleaseInfo, String> {
    if json.trim().is_empty() {
        return Err("清单内容为空".into());
    }
    let mut info: ReleaseInfo =
        serde_json::from_str(json).map_err(|e| format!("清单解析失败: {}", e))?;
    if info.version.trim().is_empty() {
        return Err("清单缺少 version 字段".into());
    }
    let root: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("清单解析失败: {}", e))?;
    if let Some(platforms) = root.get("platforms") {
        if let Some(entry) = platforms.get("windows-x86_64") {
            if let Ok(asset) = serde_json::from_value::<ReleaseAsset>(entry.clone()) {
                if !asset.url.is_empty() {
                    info.windows = Some(asset);
                }
            }
        }
    }
    if info.windows.is_none() {
        if let Some(assets) = root.get("assets").and_then(|v| v.as_array()) {
            for item in assets {
                if let Ok(asset) = serde_json::from_value::<ReleaseAsset>(item.clone()) {
                    if !asset.url.is_empty() {
                        info.windows = Some(asset);
                        break;
                    }
                }
            }
        }
    }
    if info.windows.as_ref().map(|a| a.url.is_empty()).unwrap_or(true) {
        return Err("清单缺少可用的 Windows 下载项".into());
    }
    Ok(info)
}

/// 构建带代理支持的 HTTP 客户端：优先环境变量代理（HTTPS_PROXY/HTTP_PROXY），
/// 其次 Windows 用户系统代理注册表（Clash 等开启系统代理时双击启动也能走代理，避免 GitHub 直连超时）。
fn http_agent(timeout: std::time::Duration) -> ureq::Agent {
    fn normalize_proxy(raw: &str) -> Option<String> {
        let mut s = raw.trim().trim_end_matches(';').to_string();
        if s.is_empty() || s.starts_with("socks") {
            return None;
        }
        if s.contains('=') {
            // Windows 注册表格式：http=127.0.0.1:7890;https=127.0.0.1:7890;
            let lower = s.to_lowercase();
            let https_pos = lower.find("https=");
            let http_pos = lower.find("http=");
            let pos = https_pos.or(http_pos)?;
            let rest = &s[pos..];
            let val = rest.split_once('=').map(|(_, v)| v.split(';').next().unwrap_or("")).unwrap_or("");
            s = val.trim().to_string();
        }
        if s.is_empty() {
            return None;
        }
        if !s.contains("://") {
            s = format!("http://{s}");
        }
        Some(s)
    }

    fn env_proxy() -> Option<String> {
        for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
            if let Ok(v) = std::env::var(k) {
                if let Some(p) = normalize_proxy(&v) {
                    return Some(p);
                }
            }
        }
        None
    }

    fn registry_proxy() -> Option<String> {
        use windows::Win32::System::Registry::*;
        use windows::core::PCWSTR;
        use crate::win32::to_wide;
        let sub = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_QUERY_VALUE, &mut key) }.is_err() {
            return None;
        }
        let mut enable: u32 = 0;
        let mut sz = core::mem::size_of::<u32>() as u32;
        let en_ok = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(to_wide("ProxyEnable").as_ptr()),
                None,
                None,
                Some(&mut enable as *mut u32 as *mut u8),
                Some(&mut sz),
            )
        }
        .is_ok();
        let mut result = None;
        if en_ok && enable != 0 {
            let mut buf = [0u16; 512];
            let mut bsz = (buf.len() * 2) as u32;
            if unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(to_wide("ProxyServer").as_ptr()),
                    None,
                    None,
                    Some(buf.as_mut_ptr() as *mut u8),
                    Some(&mut bsz),
                )
            }
            .is_ok()
            {
                let len = (bsz as usize / 2).min(buf.len());
                let s = String::from_utf16_lossy(&buf[..len]).trim_end_matches('\0').to_string();
                result = normalize_proxy(&s);
            }
        }
        let _ = unsafe { RegCloseKey(key) };
        result
    }

    let mut b = ureq::AgentBuilder::new().timeout(timeout).try_proxy_from_env(false);
    if let Some(p) = env_proxy().or_else(registry_proxy) {
        if let Ok(proxy) = ureq::Proxy::new(&p) {
            b = b.proxy(proxy);
        }
    }
    b.build()
}

pub fn check_manifest() -> Result<ReleaseInfo, String> {
    let url = manifest_url();
    if let Some(path) = url.strip_prefix("file://") {
        let body = std::fs::read_to_string(path).map_err(|e| format!("读取本地清单失败: {}", e))?;
        return parse_manifest(&body);
    }
    if url.ends_with(".json") && !url.starts_with("http") {
        let body = std::fs::read_to_string(&url).map_err(|e| format!("读取本地清单失败: {}", e))?;
        return parse_manifest(&body);
    }
    let agent = http_agent(std::time::Duration::from_secs(15));
    let body = agent
        .get(&url)
        .set("User-Agent", &format!("WindowTinter-Updater/{}", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("请求清单失败: {}", e))?
        .into_string()
        .map_err(|e| format!("读取清单失败: {}", e))?;
    parse_manifest(&body)
}

pub fn version_segments(text: &str) -> Vec<i64> {
    let mut head = text.trim();
    if let Some(stripped) = head.strip_prefix('v').or_else(|| head.strip_prefix('V')) {
        head = stripped;
    }
    if let Some(pos) = head.find(['+', '-']) {
        head = &head[..pos];
    }
    let mut out = Vec::new();
    for part in head.split('.') {
        let Ok(v) = part.trim().parse::<i64>() else {
            return Vec::new();
        };
        out.push(v);
    }
    out
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let a = version_segments(candidate);
    let b = version_segments(current);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = *a.get(i).unwrap_or(&0);
        let y = *b.get(i).unwrap_or(&0);
        if x != y {
            return x > y;
        }
    }
    false
}

pub fn app_dir() -> std::path::PathBuf {
    Settings::file_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// 下载 zip → sha256 校验 → 解出 WindowTinter.exe 到 staging。
/// staging 目录由调用方按实例作用域传入（生产为 `%TEMP%\WindowTinter.Update\staging`）。
pub fn download_and_stage(
    info: &ReleaseInfo,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: impl Fn(&str),
    staging_dir: std::path::PathBuf,
) -> Result<std::path::PathBuf, String> {
    let is_cancelled = || cancel.as_ref().map(|c| c.load(Ordering::Relaxed)).unwrap_or(false);
    if is_cancelled() {
        return Err("已取消下载".into());
    }
    let asset = info.windows.as_ref().ok_or("缺少下载项")?;
    let staging = staging_dir;
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let zip_path = staging.join("package.zip");
    let mut urls: Vec<String> = Vec::new();
    urls.push(asset.url.clone());
    urls.extend(asset.mirrors.iter().cloned());
    let mut last_err = String::new();
    let mut zip_bytes: Option<Vec<u8>> = None;
    for url in &urls {
        if is_cancelled() {
            return Err("已取消下载".into());
        }
        on_progress(&format!("下载安装包: {}", url));
        if let Some(local) = url.strip_prefix("file://") {
            let bytes = std::fs::read(local).map_err(|e| format!("读取本地安装包失败: {}", e))?;
            if !asset.sha256.is_empty() && !hex_sha256(&bytes).eq_ignore_ascii_case(&asset.sha256) {
                return Err("SHA256 不符".into());
            }
            zip_bytes = Some(bytes);
            break;
        }
        let agent = http_agent(std::time::Duration::from_secs(120));
        match agent.get(url).set("User-Agent", &format!("WindowTinter-Updater/{}", env!("CARGO_PKG_VERSION"))).call() {
            Ok(resp) => {
                let mut buf = Vec::new();
                let mut reader = resp.into_reader();
                let mut chunk = [0u8; 65536];
                let mut read_err = None;
                loop {
                    if is_cancelled() {
                        return Err("已取消下载".into());
                    }
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() > 64 * 1024 * 1024 {
                                read_err = Some("安装包超过大小上限".to_string());
                                break;
                            }
                        }
                        Err(e) => {
                            read_err = Some(format!("{}", e));
                            break;
                        }
                    }
                }
                if let Some(e) = read_err {
                    last_err = format!("读取下载内容失败: {}", e);
                    continue;
                }
                if asset.size > 0 && buf.len() as i64 != asset.size {
                    last_err = format!("大小不符: 期望 {} 实际 {}", asset.size, buf.len());
                    continue;
                }
                if !asset.sha256.is_empty() {
                    let digest = hex_sha256(&buf);
                    if !digest.eq_ignore_ascii_case(&asset.sha256) {
                        last_err = format!("SHA256 不符: {} != {}", digest, asset.sha256);
                        continue;
                    }
                }
                zip_bytes = Some(buf);
                break;
            }
            Err(e) => last_err = format!("下载失败: {}", e),
        }
    }
    let bytes = zip_bytes.ok_or(last_err)?;
    std::fs::write(&zip_path, &bytes).map_err(|e| e.to_string())?;
    let res = extract_exe_from_zip(&bytes, &staging, &on_progress);
    let _ = std::fs::remove_file(&zip_path);
    res
}

fn extract_exe_from_zip(
    bytes: &[u8],
    staging: &std::path::Path,
    on_progress: &impl Fn(&str),
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(staging).map_err(|e| e.to_string())?;
    on_progress("解压安装包");
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("zip 打开失败: {}", e))?;
    let exe_staged = staging.join("WindowTinter.exe");
    let mut found = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().replace('\\', "/");
        if name.ends_with("WindowTinter.exe") && !name.starts_with('/') && !name.contains("../") {
            let mut out = std::fs::File::create(&exe_staged).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            found = true;
            break;
        }
    }
    if !found {
        return Err("安装包缺少 WindowTinter.exe".into());
    }
    Ok(exe_staged)
}

pub fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn build_apply_script_body(
    app: &std::path::Path,
    staged_dir: &std::path::Path,
    log_path: &std::path::Path,
    old_pid: u32,
    expect_size: usize,
    expect_sha: &str,
    version: &str,
    mutex_name: &str,
) -> String {
    let version_clean: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    format!(
        r#"$ErrorActionPreference = 'Stop'
$appDir = '{app}'
$staged = '{staged}'
$exe = 'WindowTinter.exe'
$oldPid = {old_pid}
$logPath = '{log_path}'
$expectSize = {expect_size}
$expectSha = '{expect_sha}'
$version = '{version}'
$tmpTarget = $null
$swapped = $false
function Log($m) {{ Add-Content -Path $logPath -Value ("{{0:yyyy-MM-dd HH:mm:ss}}  {{1}}" -f (Get-Date), $m) -Encoding UTF8 }}
$mutex = New-Object System.Threading.Mutex($false, '{mutex_name}')
if (-not $mutex.WaitOne(0)) {{ exit 0 }}
try {{
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.Elapsed.TotalSeconds -lt 30) {{
    if (-not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 200
  }}
  if (Get-Process -Id $oldPid -ErrorAction SilentlyContinue) {{ throw '旧进程未在 30 秒内退出' }}
  $target = Join-Path $appDir $exe
  $backup = Join-Path $appDir 'WindowTinter.exe.bak'
  # 与 $target 同目录（同卷保证 ReplaceFile 可用），.tmp 后缀命中 SoftwareManager BUILTIN_EXCLUDES 排除规则
  $tmpTarget = Join-Path $appDir 'WindowTinter.new.tmp'
  $src = Join-Path $staged $exe
  if (-not (Test-Path $src)) {{ throw 'staged exe missing' }}
  if (Test-Path $tmpTarget) {{ Remove-Item $tmpTarget -Force }}
  Copy-Item $src $tmpTarget -Force
  $item = Get-Item $tmpTarget
  $sha = (Get-FileHash $tmpTarget -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($item.Length -ne $expectSize -or $sha -ne $expectSha) {{ throw '替换前临时文件校验失败' }}
  if (Test-Path $backup) {{ Remove-Item $backup -Force }}
  # 杀软/索引器/句柄短时占用会返回共享冲突(32)或拒绝访问(5)：有限重试（最多 10 次，每次间隔 200ms），其余错误立即进入外层 catch
  for ($swapTry = 1; $swapTry -le 10; $swapTry++) {{
    try {{
      if (Test-Path $target) {{
        [System.IO.File]::Replace($tmpTarget, $target, $backup)
      }} else {{
        Move-Item $tmpTarget $target -Force
      }}
      break
    }} catch {{
      $ex = $_.Exception
      $hr = $ex.HResult
      while ($ex.InnerException) {{ $ex = $ex.InnerException; $hr = $ex.HResult }}
      $code = $hr -band 0xFFFF
      if (($code -ne 32 -and $code -ne 5) -or $swapTry -ge 10) {{ throw }}
      Start-Sleep -Milliseconds 200
    }}
  }}
  # 只有本次替换已真正发生才置位，后续 catch 只允许从本次新建的 .bak 回滚
  $swapped = $true
  $tmpTarget = $null
  Log "applied v$version size=$($item.Length) sha=$sha"
  Start-Process -FilePath $target
}} catch {{
  Log ("apply failed: " + $_.Exception.Message)
  $target = Join-Path $appDir $exe
  $backup = Join-Path $appDir 'WindowTinter.exe.bak'
  try {{
    if ($swapped -and (Test-Path $backup)) {{ Copy-Item $backup $target -Force }}
  }} catch {{
    Log ("rollback failed: " + $_.Exception.Message)
  }}
  if ((Test-Path $target) -and -not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) {{
    try {{ Start-Process -FilePath $target }} catch {{ Log ("restart failed: " + $_.Exception.Message) }}
  }}
}} finally {{
  if ($tmpTarget -and (Test-Path $tmpTarget)) {{ Remove-Item $tmpTarget -Force -ErrorAction SilentlyContinue }}
  $mutex.ReleaseMutex()
}}
"#,
        app = ps_quote(&app.display().to_string()),
        staged = ps_quote(&staged_dir.display().to_string()),
        log_path = ps_quote(&log_path.display().to_string()),
        version = version_clean,
        mutex_name = ps_quote(mutex_name),
    )
}

/// 生成替换脚本：等旧进程退出 → 同目录临时文件先校验 → ReplaceFile 单次原子替换（自动备份）→ 启动；失败强制从备份回滚。
/// `root` 与 `mutex_name` 由调用方按实例作用域传入，避免与机器上其他安装/实例争用同一份更新资源。
pub fn write_apply_script(
    staged_exe: &std::path::Path,
    version: &str,
    root: std::path::PathBuf,
    mutex_name: String,
) -> Result<std::path::PathBuf, String> {
    let app = app_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let script = root.join("apply.ps1");
    let log_path = root.join("update.log");
    let bytes = std::fs::read(staged_exe).map_err(|e| e.to_string())?;
    let expect_size = bytes.len();
    let expect_sha = hex_sha256(&bytes);
    let old_pid = std::process::id();
    let body = build_apply_script_body(
        &app,
        staged_exe.parent().unwrap_or(staged_exe),
        &log_path,
        old_pid,
        expect_size,
        &expect_sha,
        version,
        &mutex_name,
    );
    let mut out_bytes = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM，确保含中文路径时 PS5.1 正确解析
    out_bytes.extend_from_slice(body.as_bytes());
    std::fs::write(&script, out_bytes).map_err(|e| e.to_string())?;
    Ok(script)
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

pub fn launch_apply_script(script: &std::path::Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(script)
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .map_err(|e| format!("启动替换脚本失败: {}", e))?;
    log(&format!("update: apply script launched {:?}", script));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(is_newer("1.10", "1.9"));
        assert!(is_newer("v8.0.1+build", "8.0.0"));
        assert!(!is_newer("8.0.0", "8.0.0"));
        assert!(!is_newer("abc", "1.0"));
    }

    #[test]
    fn parse_manifest_schema2_and_legacy() {
        let json = r#"{
            "version": "8.1.0",
            "platforms": {"windows-x86_64": {"url": "https://example.com/a.zip", "size": 123, "sha256": "abc"}}
        }"#;
        let info = parse_manifest(json).unwrap();
        assert_eq!(info.version, "8.1.0");
        assert_eq!(info.windows.unwrap().url, "https://example.com/a.zip");

        let legacy = r#"{"version":"8.0.1","assets":[{"url":"https://example.com/b.zip"}]}"#;
        let info = parse_manifest(legacy).unwrap();
        assert_eq!(info.windows.unwrap().url, "https://example.com/b.zip");
    }

    #[test]
    fn apply_script_verifies_before_swap_and_rolls_back_after_swap() {
        let body = build_apply_script_body(
            std::path::Path::new(r"C:\App"),
            std::path::Path::new(r"C:\App\update\staging"),
            std::path::Path::new(r"C:\App\update\update.log"),
            1234,
            999,
            "deadbeef",
            "8.1.4",
            "Local\\WindowTinter.UpdateApply",
        );
        // 先复制到 $tmpTarget 校验通过后才 ReplaceFile 原子替换 $target
        assert!(body.contains("Copy-Item $src $tmpTarget -Force"));
        assert!(body.contains("WindowTinter.new.tmp"));
        let pos_verify = body.find("替换前临时文件校验失败").unwrap();
        let pos_swap = body.find("[System.IO.File]::Replace($tmpTarget, $target, $backup)").unwrap();
        assert!(pos_verify < pos_swap);
        // catch 分支绝不再要求 $target 不存在才回滚；但只允许在本次替换已发生（$swapped）时回滚
        assert!(!body.contains("-and -not (Test-Path $target)"));
        assert!(body.contains("$swapped = $false"));
        assert!(body.contains("$swapped = $true"));
        assert!(body.contains("if ($swapped -and (Test-Path $backup)) { Copy-Item $backup $target -Force }"));
        assert!(body.contains("$version = '8.1.4'"));
        assert!(body.contains("$swapTry -ge 10"));
        assert!(body.contains("$code -ne 32 -and $code -ne 5"));
    }

    #[test]
    fn apply_script_version_sanitized() {
        let body = build_apply_script_body(
            std::path::Path::new(r"C:\App"),
            std::path::Path::new(r"C:\s"),
            std::path::Path::new(r"C:\l.log"),
            1,
            1,
            "ab",
            "8.1.4'; evil() #",
            "Local\\WT.'test",
        );
        assert!(body.contains("$version = '8.1.4evil'"));
        assert!(body.contains("New-Object System.Threading.Mutex($false, 'Local\\WT.''test')"));
    }

    /// 真实调用 Windows 脚本宿主做 5 种故障注入：A 预校验哈希不符不动原文件/不建 .bak；B 替换后目标损坏强制回滚（生成 .bak）；
    /// C 正常替换成功；D 预置陈旧 .bak 时预校验失败不得覆盖目标或改写旧 .bak；E 旧进程未退出中止且不动目标/不建 .bak。
    #[test]
    fn apply_script_fault_injection_real_host() {
        let base = std::env::temp_dir().join(format!("wt_upd_fi_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let sys32 = std::env::var("SystemRoot").unwrap() + r"\System32";
        // 用运行后立即退出的命令行小工具副本充当原/新程序，避免 Start-Process 留下驻留窗口
        let orig_bytes = std::fs::read(format!(r"{}\whoami.exe", sys32)).unwrap();
        let new_bytes = std::fs::read(format!(r"{}\hostname.exe", sys32)).unwrap();

        for mode in ["A_bad_sha", "B_partial_target", "C_happy", "D_stale_bak_pre_swap_fail", "E_old_pid_alive"] {
            let app = base.join(mode).join("app");
            let staged = base.join(mode).join("staged");
            std::fs::create_dir_all(&app).unwrap();
            std::fs::create_dir_all(&staged).unwrap();
            std::fs::write(app.join("WindowTinter.exe"), &orig_bytes).unwrap();
            std::fs::write(staged.join("WindowTinter.exe"), &new_bytes).unwrap();
            let log_path = app.join("update.log");
            if mode == "D_stale_bak_pre_swap_fail" {
                // 预置上一次成功更新遗留的陈旧 .bak：预校验失败时绝不能拿它覆盖当前健康的 $target
                std::fs::write(app.join("WindowTinter.exe.bak"), b"STALE_OLD_VERSION_BYTES").unwrap();
            }

            let zero_sha = "0".repeat(64);
            let good_sha = hex_sha256(&new_bytes);
            let mut body = build_apply_script_body(
                &app,
                &staged,
                &log_path,
                if mode == "E_old_pid_alive" { std::process::id() } else { 999999 },
                new_bytes.len(),
                if mode == "A_bad_sha" || mode == "D_stale_bak_pre_swap_fail" { &zero_sha } else { &good_sha },
                "8.1.8",
                "Local\\WindowTinter.UpdateApply",
            );
            if mode == "B_partial_target" {
                // 注入「原子替换已完成但后续步骤抛错、$target 存在但已损坏」的故障，验证 catch 强制从 .bak 覆盖回滚
                body = body.replace("Log \"applied v$version size=$($item.Length) sha=$sha\"",
                    "Set-Content -Path $target -Value 'PARTIAL_CORRUPT' -Force\n  throw 'injected partial failure'\n  Log \"applied v$version size=$($item.Length) sha=$sha\"");
                assert!(body.contains("injected partial failure"));
            }
            if mode == "E_old_pid_alive" {
                // 缩短超时避免测试等 30 秒；旧进程（当前测试进程）一直存活，触发替换前中止
                body = body.replace("TotalSeconds -lt 30", "TotalSeconds -lt 0.3");
            }
            let script_path = app.join("apply.ps1");
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(body.as_bytes());
            std::fs::write(&script_path, out).unwrap();

            let status = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script_path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .expect("run script host");
            std::thread::sleep(std::time::Duration::from_millis(800));
            let log_text = std::fs::read_to_string(&log_path).unwrap_or_default();
            assert!(status.success(), "script host exit non-zero for {} (status={} log=\n{})", mode, status, log_text);

            let final_bytes = std::fs::read(app.join("WindowTinter.exe")).unwrap();
            let expect_new = mode == "C_happy";
            assert_eq!(
                final_bytes == new_bytes,
                expect_new,
                "mode={} target content mismatch (should_be_new={}) log=\n{}",
                mode, expect_new, log_text
            );
            assert_eq!(final_bytes == orig_bytes, !expect_new, "mode={} rollback must restore exact original log=\n{}", mode, log_text);

            // 不残留临时替换文件（.new.tmp 必须已清理）
            let tmp_path = app.join("WindowTinter.new.tmp");
            assert!(!tmp_path.exists(), "mode={} leftover WindowTinter.new.tmp log=\n{}", tmp_path.display(), log_text);

            if mode == "D_stale_bak_pre_swap_fail" {
                // 预校验阶段失败时连 .bak 都不应被改写或用于覆盖 $target
                assert_eq!(
                    std::fs::read(app.join("WindowTinter.exe.bak")).unwrap(),
                    b"STALE_OLD_VERSION_BYTES",
                    "mode={} stale .bak changed log=\n{}",
                    mode, log_text
                );
            } else if mode == "E_old_pid_alive" {
                assert!(!app.join("WindowTinter.exe.bak").exists(), "pre-swap failure must not create .bak log=\n{}", log_text);
            } else if mode == "C_happy" {
                // 证明 ReplaceFile 备份的就是替换前的旧 exe
                let bak_bytes = std::fs::read(app.join("WindowTinter.exe.bak")).unwrap();
                assert_eq!(bak_bytes, orig_bytes, "mode={} .bak is not original bytes log=\n{}", mode, log_text);
            } else {
                // 仅 A（预校验失败）无 .bak，B（替换后注入失败已回滚）有 .bak
                let bak_exists = app.join("WindowTinter.exe.bak").exists();
                assert_eq!(bak_exists, mode == "B_partial_target", "mode={} unexpected .bak existence={} log=\n{}", mode, bak_exists, log_text);
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_script_retries_transient_target_lock() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = std::env::temp_dir().join(format!("wt_upd_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let app = base.join("app");
        let staged = base.join("staged");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&staged).unwrap();
        let sys32 = std::env::var("SystemRoot").unwrap() + r"\System32";
        let orig_bytes = std::fs::read(format!(r"{}\whoami.exe", sys32)).unwrap();
        let new_bytes = std::fs::read(format!(r"{}\hostname.exe", sys32)).unwrap();
        std::fs::write(app.join("WindowTinter.exe"), &orig_bytes).unwrap();
        std::fs::write(staged.join("WindowTinter.exe"), &new_bytes).unwrap();

        // 以 FILE_SHARE_NONE 独占目标 exe，模拟杀软/索引器短时占用；1 秒后由线程释放（脚本最多重试约 1.8s）
        let lock_file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(app.join("WindowTinter.exe"))
            .expect("lock target exe");
        let lock_thread = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            drop(lock_file);
        });

        let log_path = app.join("update.log");
        let good_sha = hex_sha256(&new_bytes);
        // 独立互斥体名，避免与并行运行的故障注入测试争用同一把更新互斥体
        let body = build_apply_script_body(
            &app,
            &staged,
            &log_path,
            999999,
            new_bytes.len(),
            &good_sha,
            "8.1.8",
            "Local\\WindowTinter.UpdateApply.LockRetryTest",
        );
        let script_path = app.join("apply.ps1");
        let mut out = vec![0xEF, 0xBB, 0xBF];
        out.extend_from_slice(body.as_bytes());
        std::fs::write(&script_path, out).unwrap();

        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script_path)
            .output()
            .expect("run script host");
        lock_thread.join().unwrap();
        let log_text = std::fs::read_to_string(&log_path).unwrap_or_default();
        assert!(
            output.status.success(),
            "script host failed: stderr={} log={}",
            String::from_utf8_lossy(&output.stderr),
            log_text
        );
        assert_eq!(
            std::fs::read(app.join("WindowTinter.exe")).unwrap(),
            new_bytes,
            "transient lock must be retried until swap succeeds log=\n{}",
            log_text
        );
        assert_eq!(
            std::fs::read(app.join("WindowTinter.exe.bak")).unwrap(),
            orig_bytes
        );
        assert!(!app.join("WindowTinter.new.tmp").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
