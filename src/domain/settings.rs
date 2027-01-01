use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::target_info::TargetInfo;
use crate::win32::process::current_exe_path;
use crate::win32::to_wide;

fn default_true() -> bool {
    true
}
fn default_alpha() -> i32 {
    50
}
fn default_corner() -> i32 {
    14
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    pub targets: Vec<TargetInfo>,
    #[serde(default = "default_alpha")]
    pub background_alpha: i32,
    #[serde(default = "default_corner")]
    pub corner_radius: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub start_with_windows: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub backdrop_black_plate: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    pub last_update_check_utc: Option<String>,
    pub skipped_version: String,
    pub window_left: f64,
    pub window_top: f64,
    pub window_width: f64,
    pub window_height: f64,
    pub window_maximized: bool,
    /// 仅用于旧格式迁移读取，不再写出
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target_process_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target_window_title: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            targets: Vec::new(),
            background_alpha: 50,
            corner_radius: 14,
            enabled: true,
            start_with_windows: false,
            minimize_to_tray: true,
            backdrop_black_plate: true,
            check_updates_on_startup: true,
            last_update_check_utc: None,
            skipped_version: String::new(),
            window_left: -1.0,
            window_top: -1.0,
            window_width: 0.0,
            window_height: 0.0,
            window_maximized: false,
            target_process_name: String::new(),
            target_window_title: String::new(),
        }
    }
}

const KNOWN_FIELDS: &[&str] = &[
    "Targets",
    "BackgroundAlpha",
    "CornerRadius",
    "Enabled",
    "StartWithWindows",
    "MinimizeToTray",
    "BackdropBlackPlate",
    "CheckUpdatesOnStartup",
    "LastUpdateCheckUtc",
    "SkippedVersion",
    "WindowLeft",
    "WindowTop",
    "WindowWidth",
    "WindowHeight",
    "WindowMaximized",
    "TargetProcessName",
    "TargetWindowTitle",
    "ProcessName",
    "WindowTitle",
    "WindowClass",
    "Alias",
    "IsCustomized",
    "BackdropCustomized",
    "GlobalTransparency",
    "GlobalCornerRadius",
];

fn canonicalize_keys(v: Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                let canonical = KNOWN_FIELDS
                    .iter()
                    .find(|f| f.eq_ignore_ascii_case(&k))
                    .copied()
                    .unwrap_or(&k);
                out.insert(canonical.to_string(), canonicalize_keys(val));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(canonicalize_keys).collect()),
        other => other,
    }
}

impl Settings {
    /// SoftwareManager 安装目录配置规范：主配置文件为程序目录下的 settings.json（纳入 include/preserve 同步）。
    pub fn file_path() -> std::path::PathBuf {
        Self::default_file_path_for(std::path::Path::new(&current_exe_path()))
    }

    fn default_file_path_for(exe: &std::path::Path) -> std::path::PathBuf {
        let dir = exe
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        dir.join("settings.json")
    }

    fn legacy_localappdata_candidates() -> Vec<std::path::PathBuf> {
        match std::env::var_os("LOCALAPPDATA") {
            Some(local) => {
                let d = std::path::PathBuf::from(local).join("WindowTinter");
                vec![d.join("WindowTinter.settings.json"), d.join("settings.json")]
            }
            None => Vec::new(),
        }
    }

    fn write_bytes_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "settings.json".to_string());
        let tmp = path.with_file_name(format!("{fname}.tmp"));
        std::fs::write(&tmp, bytes)?;
        // Windows 下 fs::rename 使用 MOVEFILE_REPLACE_EXISTING 原子覆盖，不先删目标文件，避免断电窗口期丢配置
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }

    fn migrate_legacy_into(path: &std::path::Path) {
        if path.exists() {
            return;
        }
        // 1) 同目录旧命名 WindowTinter.settings.json：导入成功后改名为 .bak（SoftwareManager 内置排除 *.bak）
        if let Some(dir) = path.parent() {
            let old_sibling = dir.join("WindowTinter.settings.json");
            if old_sibling.is_file() {
                if let Ok(bytes) = std::fs::read(&old_sibling) {
                    if Self::write_bytes_atomic(path, &bytes).is_ok() {
                        let bak = old_sibling.with_extension("json.bak");
                        let _ = std::fs::rename(&old_sibling, &bak);
                    }
                }
            }
        }
        if path.exists() {
            return;
        }
        // 2) 仅默认配置路径才读取 %LOCALAPPDATA% 历史文件（只读复制，不删除用户目录）
        if path == &Self::file_path() {
            for legacy in Self::legacy_localappdata_candidates() {
                if legacy.is_file() {
                    if let Ok(bytes) = std::fs::read(&legacy) {
                        if Self::write_bytes_atomic(path, &bytes).is_ok() {
                            break;
                        }
                    }
                }
            }
        }
    }

    pub fn load() -> Self {
        Self::load_from(&Self::file_path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        Self::migrate_legacy_into(path);
        let json = std::fs::read_to_string(path).unwrap_or_default();
        let (s, needs_save) = Self::parse(&json);
        if needs_save {
            s.save_to(path);
        }
        s
    }

    /// 纯解析 + 迁移（不读写磁盘，单测可直接喂 JSON）
    pub fn parse(json: &str) -> (Self, bool) {
        let mut s: Settings = if json.trim().is_empty() {
            Settings::default()
        } else {
            match serde_json::from_str::<Value>(json)
                .ok()
                .map(canonicalize_keys)
                .and_then(|v| serde_json::from_value::<Settings>(v).ok())
            {
                Some(v) => v,
                None => Settings::default(),
            }
        };

        let mut needs_save = false;

        // 旧透明度格式（0-255 → 0-100）
        if s.background_alpha > 100 {
            s.background_alpha = s.background_alpha * 100 / 255;
            needs_save = true;
        }

        // 旧格式：单窗口 → 列表
        if s.targets.is_empty() && !s.target_process_name.is_empty() {
            let mut t = TargetInfo::new(&s.target_process_name, &s.target_window_title, "");
            t.background_alpha = s.background_alpha;
            t.corner_radius = s.corner_radius;
            s.targets.push(t);
            s.target_process_name.clear();
            s.target_window_title.clear();
            needs_save = true;
        }

        // 旧「全局统一」开关：仅明确的 false 表示按单卡值生效
        let legacy_alpha_unified = legacy_unified_flag(json, "GlobalTransparency");
        let legacy_corner_unified = legacy_unified_flag(json, "GlobalCornerRadius");
        if !legacy_alpha_unified || !legacy_corner_unified {
            for t in &mut s.targets {
                t.is_customized = true;
                if legacy_alpha_unified {
                    t.background_alpha = s.background_alpha;
                }
                if legacy_corner_unified {
                    t.corner_radius = s.corner_radius;
                }
            }
        }

        // 剥离 .exe 后缀
        let mut migrated_exe = false;
        for t in &mut s.targets {
            if t.process_name.len() >= 4
                && (t.process_name.ends_with(".exe") || t.process_name.ends_with(".EXE"))
            {
                t.process_name.truncate(t.process_name.len() - 4);
                migrated_exe = true;
            }
        }

        // 按身份去重，保留第一条
        let mut dedup: Vec<TargetInfo> = Vec::with_capacity(s.targets.len());
        for t in s.targets.drain(..) {
            if !dedup.iter().any(|e| e.same_identity(&t)) {
                dedup.push(t);
            } else {
                needs_save = true;
            }
        }
        s.targets = dedup;
        needs_save |= migrated_exe;
        (s, needs_save)
    }

    pub fn save(&self) -> bool {
        self.save_to(&Self::file_path())
    }

    /// 返回是否真正落盘成功；失败时记录日志（供引擎向 UI 发出可见告警）
    pub fn save_to(&self, path: &std::path::Path) -> bool {
        let Ok(json) = serde_json::to_string_pretty(self) else {
            return false;
        };
        match Self::write_bytes_atomic(path, json.as_bytes()) {
            Ok(()) => true,
            Err(e) => {
                crate::app::diag::log(&format!("settings save failed {}: {}", path.display(), e));
                false
            }
        }
    }

    /// 返回注册表 Run 项是否设置成功
    pub fn apply_start_with_windows(&self) -> bool {
        use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows::Win32::System::Registry::*;
        let sub = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let mut key = HKEY::default();
        let open = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(sub.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut key,
            )
        };
        if open.is_err() {
            crate::app::diag::log("apply_start_with_windows: RegOpenKeyExW failed");
            return false;
        }
        let name = to_wide("WindowTinter");
        let ok = if self.start_with_windows {
            let exe = current_exe_path();
            let cmd = to_wide(&format!("\"{}\" /startup", exe));
            unsafe {
                RegSetValueExW(
                    key,
                    windows::core::PCWSTR(name.as_ptr()),
                    0,
                    REG_SZ,
                    Some(core::slice::from_raw_parts(cmd.as_ptr() as *const u8, cmd.len() * 2)),
                )
            }
            .is_ok()
        } else {
            let res = unsafe { RegDeleteValueW(key, windows::core::PCWSTR(name.as_ptr())) };
            res == windows::Win32::Foundation::ERROR_SUCCESS || res == ERROR_FILE_NOT_FOUND
        };
        if !ok {
            crate::app::diag::log("apply_start_with_windows: registry write/delete failed");
        }
        let _ = unsafe { RegCloseKey(key) };
        ok
    }
}

fn legacy_unified_flag(json: &str, property: &str) -> bool {
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(map)) => match map.get(property) {
            Some(Value::Bool(false)) => false,
            _ => true,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let (s, need) = Settings::parse("");
        assert!(!need);
        assert_eq!(s.background_alpha, 50);
        assert_eq!(s.corner_radius, 14);
        assert!(s.enabled);
        assert!(s.minimize_to_tray);
        assert!(s.backdrop_black_plate);
        assert!(s.targets.is_empty());
    }

    #[test]
    fn migrate_alpha_255_to_100_and_single_target_and_exe_suffix() {
        let json = r#"{
            "BackgroundAlpha": 128,
            "TargetProcessName": "notepad.exe",
            "TargetWindowTitle": "Untitled - Notepad"
        }"#;
        let (s, need) = Settings::parse(json);
        assert!(need);
        assert_eq!(s.background_alpha, 50);
        assert_eq!(s.targets.len(), 1);
        assert_eq!(s.targets[0].process_name, "notepad");
        assert_eq!(s.targets[0].window_title, "Untitled - Notepad");
        assert!(s.targets[0].enabled);
        assert!(!s.targets[0].is_customized);
    }

    #[test]
    fn legacy_unified_flags_mark_customized() {
        let json = r#"{
            "GlobalTransparency": false,
            "GlobalCornerRadius": true,
            "BackgroundAlpha": 60,
            "CornerRadius": 10,
            "Targets": [
                {"ProcessName": "chrome", "WindowTitle": "A", "BackgroundAlpha": 30, "CornerRadius": 4},
                {"ProcessName": "code", "WindowTitle": "B", "BackgroundAlpha": 80, "CornerRadius": 8}
            ]
        }"#;
        let (s, _) = Settings::parse(json);
        assert_eq!(s.targets.len(), 2);
        assert!(s.targets[0].is_customized);
        assert_eq!(s.targets[0].background_alpha, 30);
        assert_eq!(s.targets[0].corner_radius, 10); // 统一维度写回全局值
        assert!(s.targets[1].is_customized);
        assert_eq!(s.targets[1].background_alpha, 80);
        assert_eq!(s.targets[1].corner_radius, 10);
    }

    #[test]
    fn dedupe_and_ignore_legacy_layout_fields() {
        let json = r#"{
            "CardsPerRow": 2, "CornerOuter": 23, "DebugCorner": true,
            "Targets": [
                {"ProcessName": "chrome", "WindowTitle": "A", "WindowClass": ""},
                {"ProcessName": "CHROME", "WindowTitle": "a", "WindowClass": "Chrome_WidgetWin_1"}
            ]
        }"#;
        let (s, need) = Settings::parse(json);
        assert!(need);
        assert_eq!(s.targets.len(), 1);
    }

    #[test]
    fn per_target_backdrop_defaults_and_case_insensitive() {
        let legacy = r#"{"Targets":[{"ProcessName":"notepad","WindowTitle":"A"}]}"#;
        let (s, _) = Settings::parse(legacy);
        assert!(!s.targets[0].backdrop_customized);
        assert!(s.targets[0].backdrop_black_plate);

        let modern = r#"{"Targets":[{"processName":"code","windowTitle":"B","backdropCustomized":true,"backdropBlackPlate":false}]}"#;
        let (s2, _) = Settings::parse(modern);
        assert!(s2.targets[0].backdrop_customized);
        assert!(!s2.targets[0].backdrop_black_plate);
    }

    #[test]
    fn case_insensitive_property_names() {
        let json = r#"{"backgroundAlpha":75,"targets":[{"processName":"notepad","windowTitle":"T"}]}"#;
        let (s, _) = Settings::parse(json);
        assert_eq!(s.background_alpha, 75);
        assert_eq!(s.targets.len(), 1);
        assert_eq!(s.targets[0].process_name, "notepad");
    }

    #[test]
    fn migrates_legacy_sibling_and_atomic_overwrite() {
        let dir = std::env::temp_dir().join(format!("wt_cfg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("WindowTinter.settings.json");
        std::fs::write(&legacy, r#"{"BackgroundAlpha":63,"Targets":[{"ProcessName":"notepad.exe","WindowTitle":"A"}]}"#).unwrap();

        let target = dir.join("settings.json");
        assert_eq!(target.file_name().unwrap(), "settings.json");
        let s1 = Settings::load_from(&target);
        assert_eq!(s1.background_alpha, 63);
        assert_eq!(s1.targets.len(), 1);
        assert!(target.exists(), "settings.json should be created");
        assert!(!legacy.exists(), "legacy file should be renamed away");
        assert!(dir.join("WindowTinter.settings.json.bak").exists(), "legacy backup kept");

        // Overwrite existing settings.json atomically twice
        let mut s2 = s1.clone();
        s2.background_alpha = 71;
        s2.save_to(&target);
        let s3 = Settings::load_from(&target);
        assert_eq!(s3.background_alpha, 71);
        assert!(!dir.join("settings.json.tmp").exists(), "no leftover tmp file");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_to_reports_failure_without_silent_drop() {
        let dir = std::env::temp_dir().join(format!("wt_cfg_fail_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // 用一个已存在的普通文件冒充父目录，跨权限环境（含管理员）都必然写失败
        let fake_parent = dir.join("not_a_dir");
        std::fs::write(&fake_parent, b"x").unwrap();
        let bad_target = fake_parent.join("settings.json");
        let s = Settings::default();
        assert!(!s.save_to(&bad_target), "unwritable parent must return false");

        let good_target = dir.join("settings.json");
        assert!(s.save_to(&good_target));
        let _ = std::fs::remove_file(&fake_parent);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
