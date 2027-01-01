//! UI 无关的效果内核门面（EffectEngine）。
//!
//! 设计边界：
//! - 不依赖任何 `crate::ui` 模块，不画任何界面像素，不弹 MessageBox；
//! - 自带 message-only 宿主窗口：WinEvent 钩子、16ms 合并冲刷、500ms 兜底轮询、
//!   3s→15s 退避自动重绑、200ms 设置写盘防抖全部在内核消息泵上闭环；
//! - 所有效果落地统一走 `effect_applier::apply`（差异应用，值不变零 Win32 调用）；
//! - 未来任何 UI（自绘、egui、Tauri/Slint、新 WinUI 壳）只需：
//!     1. 在 UI 线程 `EffectEngine::create(EngineOptions::default())`；
//!     2. 用 `engine.targets()` 读取列表快照，调用 `engine.set_*` / `add_target_from_hwnd` 等方法；
//!     3. 在自己的 UI 事件循环里自然派发消息（或调用 `engine.pump_once()`）；
//!     4. 退出前调用 `engine.shutdown()`（Drop 也会兜底还原全部目标）。

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::diag::log;
use crate::core::effect_applier::{
    apply, bring_target_to_top, capture_original_state, restore_target_state,
};
use crate::core::snapshot::{SnapshotImage, SnapshotWorker, WM_APP_SNAPSHOT_RESULT};
use crate::core::target_entry::TargetEntry;
use crate::core::target_tracker::{find_match, target_identity};
use crate::core::ticker::{Ticker, WM_APP_TICK};
use crate::domain::effect_math::{normalize_corner_radius, MAX_CORNER_RADIUS};
use crate::domain::settings::Settings;
use crate::domain::target_info::TargetInfo;
use crate::domain::target_state::TargetState;
use crate::win32::events::{
    install_hook, uninstall_hook, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
};
use crate::win32::window::{self, Rect};
use crate::win32::{hwnd_from_val, hwnd_val, lp, to_wide, wp, NULL_HWND};

const HOST_CLASS: &str = "WindowTinter.CoreHost";

const WM_CORE_WINEVENT: u32 = 0x8000 + 31;
const WM_CORE_ENTRY_UPDATE: u32 = 0x8000 + 32;

const TIMER_AUTO_BIND: usize = 101;
const TIMER_SAVE_DEBOUNCE: usize = 102;
const TIMER_WIN_EVENT_FLUSH: usize = 103;

const EVT_FOREGROUND: usize = 1;
const EVT_MINIMIZE_START: usize = 2;
const EVT_MINIMIZE_END: usize = 3;
const EVT_DESTROY: usize = 4;
const EVT_REFRESH: usize = 5;
const EVT_REFRESH_SHOT: usize = 6;

thread_local! {
    static ENGINE_PTR: Cell<*mut EffectEngine> = const { Cell::new(std::ptr::null_mut()) };
    static HOST_FOR_HOOKS: Cell<isize> = const { Cell::new(0) };
}

static BOUND_HANDLES: OnceLock<RwLock<Vec<isize>>> = OnceLock::new();
fn bound_handles() -> &'static RwLock<Vec<isize>> {
    BOUND_HANDLES.get_or_init(|| RwLock::new(Vec::new()))
}

// ─────────────────────────── 对外事件与 DTO ───────────────────────────

#[derive(Debug)]
pub enum EngineEvent {
    /// 列表/绑定/启停/参数状态变化（UI 收到后重读 `engine.targets()`）
    TargetsChanged,
    /// 一张新的窗口缩略图（BGRA 像素，纯数据，由 UI 自行转成纹理/位图）
    Thumbnail { hwnd: isize, image: SnapshotImage },
    /// 目标进程以管理员运行而当前进程未提权（只提示一次/句柄，由 UI 决定弹窗或气泡）
    ElevationWarning { hwnd: isize, title: String },
    /// 运行状态文本（日志/调试面板）
    Status(String),
}

#[derive(Clone, Debug)]
pub struct TargetCard {
    pub index: usize,
    pub process_name: String,
    pub window_title: String,
    pub window_class: String,
    pub alias: String,
    pub display_name: String,
    pub enabled: bool,
    pub is_customized: bool,
    pub dim_percent: i32,
    pub corner_radius: i32,
    pub bound: bool,
    pub hwnd: isize,
    pub effect_on: bool,
    pub applied_alpha: u8,
    pub plate_visible: bool,
    pub plate_hwnd: isize,
    pub minimize_suppressed: bool,
    pub backdrop_customized: bool,
    pub backdrop_on: bool,
}

#[derive(Clone, Debug)]
pub struct EngineSummary {
    pub configured: usize,
    pub bound: usize,
    pub pending: usize,
    pub active_cards: usize,
    pub globally_enabled: bool,
    pub backdrop_enabled: bool,
}

/// 手动点击「刷新」后的真实结果统计（供 UI 给出准确提示，不虚报成功）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManualRefreshSummary {
    pub bound: usize,
    pub newly_bound: usize,
    pub unbound: usize,
    pub queued_snapshots: usize,
}

pub struct EngineOptions {
    pub config_path: Option<PathBuf>,
    pub silent_startup: bool,
    pub install_win_event: bool,
    pub start_timers: bool,
    pub listener: Option<Box<dyn FnMut(EngineEvent) + 'static>>,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            config_path: None,
            silent_startup: false,
            install_win_event: true,
            start_timers: true,
            listener: None,
        }
    }
}

pub struct EffectEngine {
    pub settings: Settings,
    settings_path: PathBuf,
    entries: Vec<TargetEntry>, // 与 settings.targets 一一对应；target_handle == NULL 表示未连接
    entry_ids: Vec<u64>,
    next_entry_id: u64,

    host_hwnd: HWND,
    win_event_hook: Option<HWINEVENTHOOK>,
    ticker: Option<Ticker>,
    snapshot_worker: SnapshotWorker,
    pending_refresh: HashSet<isize>,
    pending_shot: HashSet<isize>,
    refresh_timer_active: bool,
    auto_bind_ticks: u32,
    elevation_warned: HashSet<isize>,
    silent_startup: bool,
    listener: Option<Box<dyn FnMut(EngineEvent) + 'static>>,
    shutdown_done: bool,
    last_save_fail_notice_ms: u64,
}

// ─────────────────────────── 宿主消息窗口 ───────────────────────────

unsafe extern "system" fn host_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win32::ffi_guard(|| {
        let Some(_guard) = crate::win32::enter_callback() else {
            // 重入：仅回投无指针载荷的核心消息，绝不构造第二个 &mut EffectEngine
            if matches!(
                msg,
                WM_APP_TICK | WM_CORE_WINEVENT | WM_CORE_ENTRY_UPDATE | WM_APP_SNAPSHOT_RESULT | WM_TIMER
            ) {
                let _ = unsafe { PostMessageW(hwnd, msg, wp(wparam.0), lp(lparam.0)) };
            }
            return LRESULT(0);
        };
        ENGINE_PTR.with(|cell| {
        let p = cell.get();
        if p.is_null() {
            return window::def_window_proc(hwnd, msg, wparam, lparam);
        }
        let eng = &mut *p;
        match msg {
            WM_APP_TICK => {
                eng.tick_now();
                LRESULT(0)
            }
            WM_CORE_WINEVENT => {
                eng.handle_win_event(wparam.0, lparam.0);
                LRESULT(0)
            }
            WM_CORE_ENTRY_UPDATE => {
                let id = wparam.0 as u64;
                if let Some(i) = eng.entry_ids.iter().position(|&x| x == id) {
                    eng.apply_index(i);
                }
                LRESULT(0)
            }
            WM_APP_SNAPSHOT_RESULT => {
                let results = eng.snapshot_worker.drain_results();
                for r in results {
                    if let Some(img) = r.image {
                        // 截图期间窗口可能已销毁/解绑，投递前校验句柄仍绑定在当前目标上，避免把旧图投给回收后的句柄
                        let h = hwnd_from_val(r.hwnd);
                        if eng.find_index_by_hwnd(h).is_some() && crate::win32::is_window(h) {
                            eng.emit(EngineEvent::Thumbnail { hwnd: r.hwnd, image: img });
                        }
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_AUTO_BIND => eng.auto_bind_tick(),
                    TIMER_SAVE_DEBOUNCE => {
                        window::kill_timer(hwnd, TIMER_SAVE_DEBOUNCE);
                        eng.save_settings();
                    }
                    TIMER_WIN_EVENT_FLUSH => eng.flush_refreshes(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => LRESULT(0),
            _ => window::def_window_proc(hwnd, msg, wparam, lparam),
        }
        })
    })
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    crate::win32::ffi_guard(|| {
        if id_object != 0 || id_child != 0 || hwnd.0.is_null() {
            return;
        }
    let host_val = HOST_FOR_HOOKS.with(|c| c.get());
    if host_val == 0 {
        return;
    }
    let target = hwnd_from_val(host_val);
    if event == EVENT_SYSTEM_FOREGROUND {
        let _ = unsafe { PostMessageW(target, WM_CORE_WINEVENT, wp(EVT_FOREGROUND), lp(0)) };
        return;
    }
    if matches!(event, EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND) {
        if bound_handles().read().map(|v| v.contains(&hwnd_val(hwnd))).unwrap_or(false) {
            let kind = if event == EVENT_SYSTEM_MINIMIZESTART { EVT_MINIMIZE_START } else { EVT_MINIMIZE_END };
            let _ = unsafe { PostMessageW(target, WM_CORE_WINEVENT, wp(kind), lp(hwnd_val(hwnd))) };
        }
        return;
    }
    if matches!(
        event,
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_HIDE | EVENT_OBJECT_SHOW | EVENT_OBJECT_REORDER | EVENT_OBJECT_DESTROY
    ) {
        if !bound_handles().read().map(|v| v.contains(&hwnd_val(hwnd))).unwrap_or(false) {
            return;
        }
        let kind = match event {
            EVENT_OBJECT_DESTROY => EVT_DESTROY,
            EVENT_OBJECT_SHOW => EVT_REFRESH_SHOT,
            _ => EVT_REFRESH,
        };
        let _ = unsafe { PostMessageW(target, WM_CORE_WINEVENT, wp(kind), lp(hwnd_val(hwnd))) };
    }
    })
}

fn effective_corner_of(settings: &Settings, info: &TargetInfo) -> i32 {
    normalize_corner_radius(if info.is_customized { info.corner_radius } else { settings.corner_radius })
}

fn make_entry_with_callback(host: HWND, id: u64, info: TargetInfo, corner: i32) -> TargetEntry {
    let mut e = TargetEntry::new(info, move |_r, visible| {
        let _ = unsafe {
            PostMessageW(host, WM_CORE_ENTRY_UPDATE, WPARAM(id as usize), LPARAM(visible as isize))
        };
    });
    e.plate.corner_radius = corner;
    e
}

impl EffectEngine {
    /// 必须在拥有消息循环的 UI 线程调用；返回的 Box 地址稳定，内部裸指针不变。
    pub fn create(opts: EngineOptions) -> Box<Self> {
        window::set_per_monitor_v2();

        let settings_path = opts.config_path.clone().unwrap_or_else(Settings::file_path);
        let settings = Settings::load_from(&settings_path);

        let h_instance = window::get_module_handle();
        window::register_class(HOST_CLASS, host_wnd_proc, h_instance);
        let cls_w = to_wide(HOST_CLASS);
        let host = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(cls_w.as_ptr()),
                WINDOW_STYLE(WS_POPUP.0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                h_instance,
                None,
            )
        }
        .unwrap_or(NULL_HWND);
        if host == NULL_HWND {
            log("EffectEngine: failed to create message-only host window");
        }

        let snapshot_worker = SnapshotWorker::new(host);
        let mut engine = Box::new(Self {
            settings,
            settings_path,
            entries: Vec::new(),
            entry_ids: Vec::new(),
            next_entry_id: 1,
            host_hwnd: host,
            win_event_hook: None,
            ticker: None,
            snapshot_worker,
            pending_refresh: HashSet::new(),
            pending_shot: HashSet::new(),
            refresh_timer_active: false,
            auto_bind_ticks: 0,
            elevation_warned: HashSet::new(),
            silent_startup: opts.silent_startup,
            listener: opts.listener,
            shutdown_done: false,
            last_save_fail_notice_ms: 0,
        });

        // 先为每张配置卡建占位 entry，回调用稳定 id（移动 host 无关，只捕获 host 数值）
        let host_copy = engine.host_hwnd;
        for i in 0..engine.settings.targets.len() {
            let id = engine.next_entry_id;
            engine.next_entry_id += 1;
            let info = engine.settings.targets[i].clone();
            let corner = effective_corner_of(&engine.settings, &info);
            engine.entries.push(make_entry_with_callback(host_copy, id, info, corner));
            engine.entry_ids.push(id);
        }

        ENGINE_PTR.with(|c| c.set(&mut *engine as *mut EffectEngine));
        HOST_FOR_HOOKS.with(|c| c.set(hwnd_val(host_copy)));

        engine.rebuild_bound_handle_cache();

        if opts.install_win_event {
            engine.win_event_hook = install_hook(Some(win_event_cb));
        }
        if opts.start_timers && host_copy != NULL_HWND {
            engine.ticker = Some(Ticker::start(host_copy, 500));
            window::set_timer(host_copy, TIMER_AUTO_BIND, 3000);
        }

        if engine.settings.enabled {
            for i in 0..engine.settings.targets.len() {
                engine.try_bind_index(i);
            }
        }
        engine.emit(EngineEvent::TargetsChanged);
        log("core engine started");
        engine
    }

    // ── 查询接口（UI 渲染数据源）──

    pub fn host_hwnd(&self) -> HWND {
        self.host_hwnd
    }

    pub fn summary(&self) -> EngineSummary {
        let mut bound = 0;
        let mut active_cards = 0;
        for i in 0..self.entries.len() {
            let is_bound = self.entries[i].tracker.target_handle != NULL_HWND
                && crate::win32::is_window(self.entries[i].tracker.target_handle);
            if is_bound {
                bound += 1;
            }
            if is_bound && self.settings.targets.get(i).map(|t| t.enabled).unwrap_or(false) {
                active_cards += 1;
            }
        }
        EngineSummary {
            configured: self.settings.targets.len(),
            bound,
            pending: self.settings.targets.len().saturating_sub(bound),
            active_cards,
            globally_enabled: self.settings.enabled,
            backdrop_enabled: self.settings.backdrop_black_plate,
        }
    }

    pub fn targets(&self) -> Vec<TargetCard> {
        self.settings
            .targets
            .iter()
            .enumerate()
            .map(|(i, info)| {
                let (bound, hwnd, effect_on, alpha, plate_vis, plate_hwnd, suppressed, visible) =
                    if let Some(e) = self.entries.get(i) {
                        let h = e.tracker.target_handle;
                        let b = h != NULL_HWND && crate::win32::is_window(h);
                        (
                            b,
                            if b { hwnd_val(h) } else { 0 },
                            b && e.applied.effect_on,
                            e.applied.alpha,
                            b && e.applied.plate_visible,
                            hwnd_val(e.plate.hwnd()),
                            e.is_minimize_suppressed(),
                            b && e.tracker.last_visible(),
                        )
                    } else {
                        (false, 0, false, 255, false, 0, false, false)
                    };
                TargetCard {
                    index: i,
                    process_name: info.process_name.clone(),
                    window_title: info.window_title.clone(),
                    window_class: info.window_class.clone(),
                    alias: info.alias.clone(),
                    display_name: info.display_name().to_string(),
                    enabled: info.enabled,
                    is_customized: info.is_customized,
                    dim_percent: self.effective_alpha(i),
                    corner_radius: self.effective_corner(i),
                    bound,
                    hwnd,
                    effect_on: effect_on && visible,
                    applied_alpha: alpha,
                    plate_visible: plate_vis,
                    plate_hwnd: if plate_vis { plate_hwnd } else { 0 },
                    minimize_suppressed: suppressed,
                    backdrop_customized: info.backdrop_customized,
                    backdrop_on: self.effective_backdrop(i),
                }
            })
            .collect()
    }

    pub fn effective_alpha(&self, idx: usize) -> i32 {
        match self.settings.targets.get(idx) {
            Some(info) if info.is_customized => info.background_alpha.clamp(0, 100),
            _ => self.settings.background_alpha.clamp(0, 100),
        }
    }

    pub fn effective_backdrop(&self, idx: usize) -> bool {
        match self.settings.targets.get(idx) {
            Some(info) if info.backdrop_customized => info.backdrop_black_plate,
            _ => self.settings.backdrop_black_plate,
        }
    }

    pub fn effective_corner(&self, idx: usize) -> i32 {
        let r = match self.settings.targets.get(idx) {
            Some(info) if info.is_customized => info.corner_radius,
            _ => self.settings.corner_radius,
        };
        normalize_corner_radius(r)
    }

    // ── 消息泵辅助（供测试或无自有 Win32 消息循环的 Demo 使用）──

    pub fn pump_once(&self) {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, NULL_HWND, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    // 宿主只消费自己的消息；WM_QUIT 留给外层退出逻辑处理（回投一次）
                    let _ = PostMessageW(self.host_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    pub fn pump_for(&self, duration: Duration) {
        let start = std::time::Instant::now();
        while start.elapsed() < duration {
            self.pump_once();
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    // ── 配置与目标操作（供 UI 调用）──

    pub fn save_settings(&mut self) -> bool {
        if self.settings.save_to(&self.settings_path) {
            return true;
        }
        let now = crate::core::target_entry::now_ms();
        if self.last_save_fail_notice_ms == 0 || now.saturating_sub(self.last_save_fail_notice_ms) >= 8000 {
            self.last_save_fail_notice_ms = now;
            self.emit(EngineEvent::Status(
                "配置写盘失败：目录无写权限或被占用，重启后还原".to_string(),
            ));
        }
        false
    }

    pub fn config_path(&self) -> &std::path::Path {
        &self.settings_path
    }

    /// 立即执行一次未连接目标扫描（不等待 3s 定时器），UI 的「重新扫描」按钮可直接调用
    pub fn rebind_scan_now(&mut self) -> usize {
        let mut n = 0;
        for i in 0..self.settings.targets.len() {
            if self.try_bind_index(i) {
                n += 1;
            }
        }
        if n > 0 {
            self.emit(EngineEvent::TargetsChanged);
        }
        n
    }

    /// 单卡「立即重连」：只针对索引 idx；已绑定则刷新对齐并抓图，未绑定则立即尝试匹配绑定
    pub fn rebind_index_now(&mut self, idx: usize) -> Option<bool> {
        if idx >= self.settings.targets.len() {
            return None;
        }
        let cur_h = self.entries[idx].tracker.target_handle;
        let bound = cur_h != NULL_HWND && crate::win32::is_window(cur_h);
        if bound {
            self.entries[idx].tracker.refresh_now();
            self.apply_index(idx);
            self.queue_snapshot(idx);
            self.emit(EngineEvent::TargetsChanged);
            return Some(true);
        }
        let ok = self.try_bind_index(idx);
        if ok {
            self.apply_index(idx);
            self.emit(EngineEvent::TargetsChanged);
        }
        Some(ok)
    }

    pub fn set_global_enabled(&mut self, enabled: bool) {
        if self.settings.enabled == enabled {
            return;
        }
        self.settings.enabled = enabled;
        self.save_settings();
        if enabled {
            self.bind_unbound();
        }
        self.apply_all();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_backdrop_black_plate(&mut self, enabled: bool) {
        if self.settings.backdrop_black_plate == enabled {
            return;
        }
        self.settings.backdrop_black_plate = enabled;
        self.save_settings();
        self.apply_all();
        self.emit(EngineEvent::TargetsChanged);
    }

    /// 拨动单卡黑底板开关：写入自定义值并标记 backdrop_customized = true
    pub fn set_target_backdrop(&mut self, idx: usize, on: bool) {
        if idx >= self.settings.targets.len() {
            return;
        }
        if self.effective_backdrop(idx) == on && self.settings.targets[idx].backdrop_customized {
            return;
        }
        if let Some(t) = self.settings.targets.get_mut(idx) {
            t.backdrop_customized = true;
            t.backdrop_black_plate = on;
        }
        self.save_settings();
        self.apply_index(idx);
        self.emit(EngineEvent::TargetsChanged);
    }

    /// 单卡黑底板恢复与全局同步：清掉 backdrop_customized，之后跟随全局
    pub fn restore_target_backdrop(&mut self, idx: usize) {
        if idx >= self.settings.targets.len() {
            return;
        }
        if !self.settings.targets[idx].backdrop_customized {
            return;
        }
        let g = self.settings.backdrop_black_plate;
        if let Some(t) = self.settings.targets.get_mut(idx) {
            t.backdrop_customized = false;
            t.backdrop_black_plate = g;
        }
        self.save_settings();
        self.apply_index(idx);
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_start_with_windows(&mut self, enabled: bool) -> bool {
        if self.settings.start_with_windows == enabled {
            return true;
        }
        self.settings.start_with_windows = enabled;
        if !self.settings.apply_start_with_windows() {
            self.settings.start_with_windows = !enabled;
            self.emit(EngineEvent::Status("开机自启设置失败：无法写入系统注册表 Run 项".into()));
            self.emit(EngineEvent::TargetsChanged);
            return false;
        }
        let saved = self.save_settings();
        self.emit(EngineEvent::TargetsChanged);
        saved
    }

    pub fn set_minimize_to_tray(&mut self, enabled: bool) {
        self.settings.minimize_to_tray = enabled;
        self.save_settings();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_target_enabled(&mut self, idx: usize, enabled: bool) {
        if idx >= self.settings.targets.len() || self.settings.targets[idx].enabled == enabled {
            return;
        }
        self.settings.targets[idx].enabled = enabled;
        self.save_settings();
        if enabled {
            self.try_bind_index(idx);
        }
        self.apply_index(idx);
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_target_dim(&mut self, idx: usize, dim: i32) {
        let v = dim.clamp(0, 100);
        if idx >= self.settings.targets.len() || self.effective_alpha(idx) == v {
            return;
        }
        self.mark_customized(idx);
        self.settings.targets[idx].background_alpha = v;
        self.apply_index(idx);
        self.debounce_save();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_target_corner(&mut self, idx: usize, corner: i32) {
        let v = normalize_corner_radius(corner);
        if idx >= self.settings.targets.len() || self.effective_corner(idx) == v {
            return;
        }
        self.mark_customized(idx);
        self.settings.targets[idx].corner_radius = v;
        if idx < self.entries.len() {
            self.entries[idx].plate.corner_radius = v;
        }
        self.apply_index(idx);
        self.debounce_save();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_global_dim(&mut self, dim: i32) {
        let v = dim.clamp(0, 100);
        if self.settings.background_alpha == v {
            return;
        }
        self.settings.background_alpha = v;
        for i in 0..self.settings.targets.len() {
            if !self.settings.targets[i].is_customized {
                self.apply_index(i);
            }
        }
        self.debounce_save();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_global_corner(&mut self, corner: i32) {
        let v = normalize_corner_radius(corner);
        if self.settings.corner_radius == v {
            return;
        }
        self.settings.corner_radius = v;
        for i in 0..self.settings.targets.len() {
            if !self.settings.targets[i].is_customized {
                self.entries[i].plate.corner_radius = v;
                self.apply_index(i);
            }
        }
        self.debounce_save();
        self.emit(EngineEvent::TargetsChanged);
    }

    /// `idx = None` 表示全部恢复跟随全局
    pub fn restore_global(&mut self, idx: Option<usize>) {
        match idx {
            Some(i) => {
                if let Some(t) = self.settings.targets.get_mut(i) {
                    t.is_customized = false;
                }
            }
            None => {
                for t in &mut self.settings.targets {
                    t.is_customized = false;
                }
            }
        }
        for i in 0..self.entries.len() {
            self.entries[i].plate.corner_radius = self.effective_corner(i);
            self.apply_index(i);
        }
        self.save_settings();
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn reset_defaults(&mut self) {
        self.settings.background_alpha = 50;
        self.settings.corner_radius = 14;
        self.settings.backdrop_black_plate = true;
        self.save_settings();
        for i in 0..self.entries.len() {
            self.entries[i].plate.corner_radius = self.effective_corner(i);
            self.apply_index(i);
        }
        self.emit(EngineEvent::TargetsChanged);
    }

    pub fn set_alias(&mut self, idx: usize, alias: &str) {
        if let Some(t) = self.settings.targets.get_mut(idx) {
            t.alias = alias.trim().chars().take(60).collect();
            self.save_settings();
            self.emit(EngineEvent::TargetsChanged);
        }
    }

    pub fn remove_target(&mut self, idx: usize) -> bool {
        if idx >= self.settings.targets.len() {
            return false;
        }
        self.unbind_index(idx, "removed");
        self.settings.targets.remove(idx);
        self.entries.remove(idx);
        self.entry_ids.remove(idx);
        self.save_settings();
        self.emit(EngineEvent::TargetsChanged);
        true
    }

    pub fn add_target_from_hwnd(&mut self, h: HWND) -> Result<usize, String> {
        if h == NULL_HWND || !crate::win32::is_window(h) {
            return Err("目标窗口句柄无效".into());
        }
        let (proc_name, title, class) = target_identity(h);
        // 拾取器 UI 层已按 PID 广排除本进程窗口；引擎 API 层只精确拒绝暗幕自身的界面/底板类窗口，
        // 以便测试宿主或辅助工具创建的同进程自定义窗口仍能按句柄正常绑定
        if matches!(
            class.as_str(),
            "WindowTinter.BlackPlate" | "WindowTinter.NativePanel" | "WindowTinter.CoreHost" | "WindowTinter.Picker"
        ) {
            return Err("不能绑定暗幕自身的窗口（面板/黑底板/拾取遮罩）".into());
        }
        if proc_name.trim().is_empty() {
            return Err("无法识别窗口所属进程（可能受保护或权限不足）".into());
        }
        let mut info = TargetInfo::new(&proc_name, &title, &class);
        info.background_alpha = self.settings.background_alpha;
        info.corner_radius = self.settings.corner_radius;

        if let Some(existing) = self.settings.targets.iter().position(|t| t.same_identity(&info)) {
            if !self.settings.targets[existing].enabled {
                self.settings.targets[existing].enabled = true;
            }
            self.save_settings();
            self.try_bind_index(existing);
            self.apply_index(existing);
            self.queue_snapshot(existing);
            self.emit(EngineEvent::TargetsChanged);
            return Ok(existing);
        }

        let id = self.next_entry_id;
        self.next_entry_id += 1;
        let corner = self.settings.corner_radius;
        self.settings.targets.push(info.clone());
        self.entries.push(make_entry_with_callback(self.host_hwnd, id, info, corner));
        self.entry_ids.push(id);
        let idx = self.settings.targets.len() - 1;
        self.save_settings();

        self.try_bind_index(idx);
        self.queue_snapshot(idx);
        self.emit(EngineEvent::TargetsChanged);
        Ok(idx)
    }

    pub fn add_target_by_identity(&mut self, process_name: &str, title: &str, class_name: &str) -> usize {
        let mut info = TargetInfo::new(process_name, title, class_name);
        info.background_alpha = self.settings.background_alpha;
        info.corner_radius = self.settings.corner_radius;
        if let Some(existing) = self.settings.targets.iter().position(|t| t.same_identity(&info)) {
            return existing;
        }
        let id = self.next_entry_id;
        self.next_entry_id += 1;
        self.settings.targets.push(info.clone());
        self.entries.push(make_entry_with_callback(self.host_hwnd, id, info, self.settings.corner_radius));
        self.entry_ids.push(id);
        self.save_settings();
        if self.settings.enabled {
            self.try_bind_index(self.settings.targets.len() - 1);
        }
        self.emit(EngineEvent::TargetsChanged);
        self.settings.targets.len() - 1
    }

    pub fn bring_target_to_top(&self, idx: usize) {
        if let Some(e) = self.entries.get(idx) {
            if e.tracker.target_handle != NULL_HWND {
                bring_target_to_top(e.tracker.target_handle);
            }
        }
    }

    pub fn request_snapshots(&mut self) {
        let handles: Vec<HWND> = self.entries.iter().map(|e| e.tracker.target_handle).collect();
        for h in handles {
            if h != NULL_HWND && crate::win32::is_window(h) {
                let _ = self.snapshot_worker.try_queue(h);
            }
        }
    }

    pub fn bind_unbound(&mut self) {
        if !self.settings.enabled {
            return;
        }
        for i in 0..self.settings.targets.len() {
            self.try_bind_index(i);
        }
    }

    pub fn refresh_bound_targets(&mut self) {
        for i in 0..self.entries.len() {
            if self.entries[i].tracker.target_handle != NULL_HWND {
                self.entries[i].tracker.refresh_now();
                self.apply_index(i);
            }
        }
        self.emit(EngineEvent::TargetsChanged);
    }

    /// 手动刷新：清理失效句柄 → 立即重扫所有未连接目标（不受全局暂停开关阻断连接与预览）→
    /// 同步已连接窗口几何与效果 → 强制入队高清缩略图。返回真实统计供界面提示。
    pub fn manual_refresh(&mut self) -> ManualRefreshSummary {
        let n = self.settings.targets.len().min(self.entries.len());
        let mut stale: Vec<usize> = Vec::new();
        for i in 0..n {
            let h = self.entries[i].tracker.target_handle;
            if h != NULL_HWND && !crate::win32::is_window(h) {
                stale.push(i);
            }
        }
        for i in stale {
            self.unbind_index(i, "manual-refresh-stale");
        }

        let mut newly_bound = 0usize;
        for i in 0..n {
            let h = self.entries[i].tracker.target_handle;
            let is_bound = h != NULL_HWND && crate::win32::is_window(h);
            if !is_bound && self.try_bind_index(i) {
                newly_bound += 1;
            }
        }

        let mut queued_snapshots = 0usize;
        for i in 0..n {
            let h = self.entries[i].tracker.target_handle;
            if h == NULL_HWND || !crate::win32::is_window(h) {
                continue;
            }
            self.entries[i].tracker.refresh_now();
            self.apply_index(i);
            if crate::win32::is_window(h) && !window::is_iconic(h) && self.snapshot_worker.request_fresh(h) {
                queued_snapshots += 1;
            }
        }

        self.emit(EngineEvent::TargetsChanged);
        let bound = self
            .entries
            .iter()
            .take(n)
            .filter(|e| {
                let h = e.tracker.target_handle;
                h != NULL_HWND && crate::win32::is_window(h)
            })
            .count();
        ManualRefreshSummary {
            bound,
            newly_bound,
            unbound: self.settings.targets.len().saturating_sub(bound),
            queued_snapshots,
        }
    }

    // ── 退出清理 ──

    pub fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        let _ = self.save_settings();

        if let Some(hook) = self.win_event_hook.take() {
            uninstall_hook(hook);
        }
        self.ticker.take();
        window::kill_timer(self.host_hwnd, TIMER_AUTO_BIND);
        window::kill_timer(self.host_hwnd, TIMER_SAVE_DEBOUNCE);
        window::kill_timer(self.host_hwnd, TIMER_WIN_EVENT_FLUSH);

        // 先还原所有目标窗口原始状态，再销毁底板窗口
        for e in self.entries.iter_mut() {
            restore_target_state(e);
            e.plate.hide_plate();
        }
        self.entries.clear();
        self.rebuild_bound_handle_cache();

        ENGINE_PTR.with(|c| {
            if !c.get().is_null() {
                c.set(std::ptr::null_mut());
            }
        });
        if self.host_hwnd != NULL_HWND {
            window::destroy_window(self.host_hwnd);
            self.host_hwnd = NULL_HWND;
        }
        log("core engine shutdown: all targets restored");
    }

    // ── 内核内部实现 ──

    fn emit(&mut self, ev: EngineEvent) {
        if let Some(cb) = self.listener.as_mut() {
            cb(ev);
        }
    }

    fn debounce_save(&self) {
        window::set_timer(self.host_hwnd, TIMER_SAVE_DEBOUNCE, 200);
    }

    fn mark_customized(&mut self, idx: usize) {
        let ga = self.settings.background_alpha;
        let gc = self.settings.corner_radius;
        if let Some(t) = self.settings.targets.get_mut(idx) {
            if !t.is_customized {
                t.background_alpha = ga;
                t.corner_radius = gc;
                t.is_customized = true;
            }
        }
    }

    fn apply_index(&mut self, idx: usize) {
        if idx >= self.entries.len() || idx >= self.settings.targets.len() {
            return;
        }
        let h = self.entries[idx].tracker.target_handle;
        if h == NULL_HWND {
            return;
        }
        if !crate::win32::is_window(h) {
            self.unbind_index(idx, "invalid-hwnd");
            return;
        }
        let visible = window::is_window_visible(h) && !window::is_iconic(h);
        let dim = self.effective_alpha(idx);
        let corner = self.effective_corner(idx);
        self.entries[idx].info = self.settings.targets[idx].clone();
        self.entries[idx].plate.corner_radius = corner;
        let g_en = self.settings.enabled;
        let b_en = self.effective_backdrop(idx);
        apply(&mut self.entries[idx], visible, g_en, b_en, dim);
    }

    fn apply_all(&mut self) {
        for i in 0..self.entries.len() {
            self.apply_index(i);
        }
    }

    fn try_bind_index(&mut self, idx: usize) -> bool {
        if idx >= self.settings.targets.len() || idx >= self.entries.len() || self.entries[idx].tracker.target_handle != NULL_HWND {
            if idx < self.entries.len() {
                let h = self.entries[idx].tracker.target_handle;
                if h != NULL_HWND && crate::win32::is_window(h) {
                    return true;
                }
                if h != NULL_HWND {
                    self.unbind_index(idx, "stale");
                }
            }
            if idx >= self.settings.targets.len() {
                return false;
            }
        }
        let info = self.settings.targets[idx].clone();
        let exclude: Vec<HWND> = self
            .entries
            .iter()
            .map(|e| e.tracker.target_handle)
            .filter(|h| *h != NULL_HWND && crate::win32::is_window(*h))
            .collect();
        let (h, _kind) = find_match(&info.window_title, &info.process_name, &exclude, &info.window_class);
        if h == NULL_HWND || !crate::win32::is_window(h) {
            return false;
        }
        if self.entries.iter().any(|e| e.tracker.target_handle == h) {
            return false;
        }

        self.entries[idx].tracker.target_handle = h;
        self.entries[idx].info = info;
        capture_original_state(&mut self.entries[idx], h);
        self.entries[idx].applied = TargetState::initial(self.entries[idx].original_topmost);
        self.apply_index(idx);
        self.rebuild_bound_handle_cache();
        log(&format!("core: bound target [{}] hwnd=0x{:X}", self.settings.targets[idx].display_name(), hwnd_val(h)));

        if !self.silent_startup && !self.elevation_warned.contains(&hwnd_val(h)) && !crate::win32::process::is_current_process_elevated() {
            if crate::win32::process::is_target_elevated(h) == Some(true) {
                if self.elevation_warned.len() > 64 {
                    self.elevation_warned.clear();
                }
                self.elevation_warned.insert(hwnd_val(h));
                self.emit(EngineEvent::ElevationWarning {
                    hwnd: hwnd_val(h),
                    title: self.settings.targets[idx].display_name().to_string(),
                });
            }
        }

        self.queue_snapshot(idx);
        true
    }

    fn unbind_index(&mut self, idx: usize, reason: &str) {
        if idx >= self.entries.len() {
            return;
        }
        restore_target_state(&self.entries[idx]);
        self.entries[idx].plate.hide_plate();
        let h = self.entries[idx].tracker.target_handle;
        self.entries[idx].tracker.target_handle = NULL_HWND;
        self.entries[idx].applied = TargetState::default();
        self.entries[idx].applied.alpha = 255;
        self.entries[idx].state_captured = false;
        let info = self.settings.targets.get(idx).cloned().unwrap_or_default();
        self.entries[idx].info = info;
        log(&format!("core: unbound entry idx={} reason={} hwnd=0x{:X}", idx, reason, hwnd_val(h)));
        self.rebuild_bound_handle_cache();
    }

    fn rebuild_bound_handle_cache(&self) {
        let handles: Vec<isize> = self
            .entries
            .iter()
            .map(|e| e.tracker.target_handle)
            .filter(|h| *h != NULL_HWND && crate::win32::is_window(*h))
            .map(hwnd_val)
            .collect();
        if let Ok(mut g) = bound_handles().write() {
            *g = handles;
        }
    }

    fn find_index_by_hwnd(&self, h: HWND) -> Option<usize> {
        self.entries.iter().position(|e| e.tracker.target_handle == h)
    }

    fn queue_snapshot(&self, idx: usize) {
        if let Some(e) = self.entries.get(idx) {
            let h = e.tracker.target_handle;
            if h != NULL_HWND && crate::win32::is_window(h) {
                self.snapshot_worker.try_queue(h);
            }
        }
    }

    /// 由 500ms Ticker（或手动）驱动
    pub fn tick_now(&mut self) {
        for i in 0..self.entries.len() {
            let h = self.entries[i].tracker.target_handle;
            if h == NULL_HWND {
                continue;
            }
            if !crate::win32::is_window(h) {
                self.unbind_index(i, "window-gone");
                continue;
            }
            self.entries[i].tracker.on_tick();
            if self.entries[i].is_minimize_suppressed() {
                self.apply_index(i);
            }
            // 轻量对账：防止最小化/遮挡等动画期间变更守卫导致 applied 与实际期望状态漂移
            let visible = window::is_window_visible(h) && !window::is_iconic(h);
            let expected_on = self.settings.enabled
                && self.entries[i].info.enabled
                && visible
                && !self.entries[i].is_minimize_suppressed();
            if self.entries[i].applied.effect_on != expected_on {
                self.apply_index(i);
            }
        }
    }

    pub fn handle_win_event(&mut self, kind: usize, hwnd_param: isize) {
        let h = hwnd_from_val(hwnd_param);
        match kind {
            EVT_FOREGROUND => {
                for i in 0..self.entries.len() {
                    if self.entries[i].tracker.target_handle != NULL_HWND {
                        self.entries[i].tracker.refresh_foreground();
                    }
                }
            }
            EVT_MINIMIZE_START => {
                if let Some(i) = self.find_index_by_hwnd(h) {
                    self.entries[i].begin_minimize_suppression();
                    self.entries[i].plate.hide_plate();
                    self.apply_index(i);
                }
            }
            EVT_MINIMIZE_END => {
                if let Some(i) = self.find_index_by_hwnd(h) {
                    self.entries[i].end_minimize_suppression();
                    self.entries[i].tracker.refresh_now();
                    self.apply_index(i);
                }
            }
            EVT_DESTROY => {
                if let Some(i) = self.find_index_by_hwnd(h) {
                    self.unbind_index(i, "destroyed");
                    self.emit(EngineEvent::TargetsChanged);
                }
            }
            EVT_REFRESH | EVT_REFRESH_SHOT => {
                self.pending_refresh.insert(hwnd_param);
                if kind == EVT_REFRESH_SHOT {
                    self.pending_shot.insert(hwnd_param);
                }
                if !self.refresh_timer_active {
                    self.refresh_timer_active = true;
                    window::set_timer(self.host_hwnd, TIMER_WIN_EVENT_FLUSH, 16);
                }
            }
            _ => {}
        }
    }

    fn flush_refreshes(&mut self) {
        window::kill_timer(self.host_hwnd, TIMER_WIN_EVENT_FLUSH);
        self.refresh_timer_active = false;
        if self.pending_refresh.is_empty() {
            self.pending_shot.clear();
            return;
        }
        crate::diag_inc!(flush);
        let handles: Vec<isize> = self.pending_refresh.drain().collect();
        let shots: Vec<isize> = self.pending_shot.drain().collect();
        let mut changed = false;
        for hv in handles {
            let h = hwnd_from_val(hv);
            if let Some(i) = self.find_index_by_hwnd(h) {
                if !crate::win32::is_window(h) {
                    self.unbind_index(i, "not-window-flush");
                    changed = true;
                } else {
                    self.entries[i].tracker.refresh_now();
                    self.apply_index(i);
                }
            }
        }
        for hv in shots {
            let h = hwnd_from_val(hv);
            if crate::win32::is_window(h) {
                self.snapshot_worker.try_queue(h);
            }
        }
        if changed {
            self.emit(EngineEvent::TargetsChanged);
        }
    }

    fn auto_bind_tick(&mut self) {
        if !self.settings.enabled {
            return;
        }
        if self.summary().pending == 0 {
            self.auto_bind_ticks = 0;
            return;
        }
        self.auto_bind_ticks = self.auto_bind_ticks.saturating_add(1);
        if self.auto_bind_ticks > 10 && self.auto_bind_ticks % 5 != 0 {
            return;
        }
        crate::diag_inc!(autobind_scan);
        for i in 0..self.settings.targets.len() {
            let bound = self.entries.get(i).map(|e| e.tracker.target_handle != NULL_HWND && crate::win32::is_window(e.tracker.target_handle)).unwrap_or(false);
            if !bound && self.try_bind_index(i) {
                self.emit(EngineEvent::TargetsChanged);
            }
        }
    }
}

impl Drop for EffectEngine {
    fn drop(&mut self) {
        self.shutdown();
        ENGINE_PTR.with(|c| c.set(std::ptr::null_mut()));
    }
}

// 兼容不导入 UI 常量的外部调用
pub const MAX_TARGET_CORNER: i32 = MAX_CORNER_RADIUS;
#[allow(dead_code)]
fn _rect_check(_: Rect) {}
