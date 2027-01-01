use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::domain::settings::Settings;

const MAX_BYTES: u64 = 256 * 1024;
const THROTTLE_MS: u64 = 60_000;

static GATE: Mutex<Option<LogState>> = Mutex::new(None);

struct LogState {
    last_by_key: HashMap<String, u64>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn utc_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86400;
    let rem = secs % 86400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    // civil_from_days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", y, m, d, hour, min, sec)
}

pub fn log(message: &str) {
    if message.is_empty() {
        return;
    }
    let mut guard = match GATE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let state = guard.get_or_insert_with(|| LogState {
        last_by_key: HashMap::new(),
    });
    let now = now_ms();
    let key: String = message.chars().take(120).collect();
    if let Some(&last) = state.last_by_key.get(&key) {
        if now.saturating_sub(last) < THROTTLE_MS {
            return;
        }
    }
    if state.last_by_key.len() > 512 {
        state.last_by_key.clear();
    }
    state.last_by_key.insert(key, now);

    // 日志统一放进 logs/ 子目录：SoftwareManager 配置同步规范内置排除 logs/**，避免日志混入配置
    let dir = Settings::file_path()
        .parent()
        .map(|p| p.join("logs"))
        .unwrap_or_else(|| std::path::PathBuf::from("logs"));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("WindowTinter.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() >= MAX_BYTES {
            let bak = path.with_extension("log.1");
            let _ = std::fs::remove_file(&bak);
            let _ = std::fs::rename(&path, &bak);
        }
    }
    let line = format!("{}  {}\r\n", utc_stamp(), message);
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
}

/// Win32 热路径调用计数（只观测，不改任何执行路径）
pub struct Win32Diag;

impl Win32Diag {
    pub fn static_counters() -> &'static Counters {
        static COUNTERS: std::sync::OnceLock<Counters> = std::sync::OnceLock::new();
        COUNTERS.get_or_init(Counters::default)
    }

    pub fn snapshot() -> String {
        let c = Self::static_counters();
        format!(
            "win32: apply={} ticks={} full={} fast={} hidden={} upd={} flush={} autobind={} \
             iswin={} cloak={} vis={} iconic={} rect={} vrect={} exstyle={} getwin={} \
             swp_plate={} swp_target={} lwa={} ulw={} rgn={} gdi={}",
            c.apply.load(Ordering::Relaxed),
            c.ticks.load(Ordering::Relaxed),
            c.full.load(Ordering::Relaxed),
            c.fast.load(Ordering::Relaxed),
            c.hidden.load(Ordering::Relaxed),
            c.updates.load(Ordering::Relaxed),
            c.flush.load(Ordering::Relaxed),
            c.autobind_scan.load(Ordering::Relaxed),
            c.is_window.load(Ordering::Relaxed),
            c.cloak.load(Ordering::Relaxed),
            c.vis.load(Ordering::Relaxed),
            c.iconic.load(Ordering::Relaxed),
            c.rect.load(Ordering::Relaxed),
            c.vrect.load(Ordering::Relaxed),
            c.exstyle.load(Ordering::Relaxed),
            c.get_window.load(Ordering::Relaxed),
            c.swp_plate.load(Ordering::Relaxed),
            c.swp_target.load(Ordering::Relaxed),
            c.lwa.load(Ordering::Relaxed),
            c.ulw.load(Ordering::Relaxed),
            c.rgn.load(Ordering::Relaxed),
            c.gdi.load(Ordering::Relaxed),
        )
    }
}

#[derive(Default)]
pub struct Counters {
    pub apply: AtomicI64,
    pub ticks: AtomicI64,
    pub full: AtomicI64,
    pub fast: AtomicI64,
    pub hidden: AtomicI64,
    pub updates: AtomicI64,
    pub flush: AtomicI64,
    pub autobind_scan: AtomicI64,
    pub is_window: AtomicI64,
    pub cloak: AtomicI64,
    pub vis: AtomicI64,
    pub iconic: AtomicI64,
    pub rect: AtomicI64,
    pub vrect: AtomicI64,
    pub exstyle: AtomicI64,
    pub get_window: AtomicI64,
    pub swp_plate: AtomicI64,
    pub swp_target: AtomicI64,
    pub lwa: AtomicI64,
    pub ulw: AtomicI64,
    pub rgn: AtomicI64,
    pub gdi: AtomicI64,
}

#[macro_export]
macro_rules! diag_inc {
    ($field:ident) => {
        $crate::app::diag::Win32Diag::static_counters()
            .$field
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    };
}
