//! 原生 UI 逻辑与窗口生命周期（驱动 `EffectEngine`，不含绘制代码）。
use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, RegisterHotKey, UnregisterHotKey, GetAsyncKeyState,
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    MOD_ALT, MOD_NOREPEAT, VK_BACK, VK_DELETE, VK_D, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::diag::log;
use crate::app::scope::InstanceScope;
use crate::core::engine::{EffectEngine, EngineEvent, EngineOptions, TargetCard};
use crate::core::snapshot::SnapshotImage;
use crate::domain::placement::clamp_window_bounds;
use crate::ui::picker::{self, Picker};
use crate::ui::tray::{
    Tray, TRAY_ID_ENABLE, TRAY_ID_EXIT, TRAY_ID_PICK, TRAY_ID_TOGGLE, TRAY_ID_UPDATE,
};
use crate::native_ui::render::{RenderContext, ThumbTexture};
use crate::update::{self, ReleaseInfo};
use crate::win32::menu::TRAY_CALLBACK_MSG;
use crate::win32::window::{self, Rect, WM_DPICHANGED, WM_GETMINMAXINFO};
use crate::win32::{hwnd_from_val, hwnd_val, to_wide, NULL_HWND};

pub const CLASS_NAME: &str = "WindowTinter.NativePanel";
pub const WM_APP_NUI_EVENT: u32 = 0x8000 + 51;
pub const WM_APP_NUI_SHOW: u32 = 0x8000 + 52;
pub const WM_APP_NUI_UPDATE: u32 = 0x8000 + 53;

const TIMER_PICKER: usize = 301;
const TIMER_IDLE_POLL: usize = 302;
const TIMER_REFRESH_ANIM: usize = 303;
const HOTKEY_GLOBAL: i32 = 1;

/// 默认面板尺寸（DIP）：用户指定宽 360、高 600
pub const PANEL_W_DIP: i32 = 360;
/// 手动刷新按钮旋转反馈时长（ms）
pub const REFRESH_SPIN_MS: u64 = 650;
pub const DEF_H_DIP: i32 = 600;
pub const MIN_W_DIP: i32 = 360;
pub const MIN_H_DIP: i32 = 500;
pub const HEADER_H_DIP: i32 = 54;

const WM_IME_CHAR: u32 = 0x0286;
const VK_LEFT_CODE: u32 = 0x25;
const VK_UP_CODE: u32 = 0x26;
const VK_RIGHT_CODE: u32 = 0x27;
const VK_DOWN_CODE: u32 = 0x28;
const VK_DELETE_CODE: u32 = 0x2E;
const VK_HOME_CODE: u32 = 0x24;
const VK_END_CODE: u32 = 0x23;

pub enum UpdateMsg {
    Checked(Result<ReleaseInfo, String>),
    Progress(String),
    Staged(Result<PathBuf, String>),
}

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static UI_DIRTY: AtomicBool = AtomicBool::new(true);

fn thumb_queue() -> &'static Mutex<Vec<(isize, SnapshotImage)>> {
    static Q: OnceLock<Mutex<Vec<(isize, SnapshotImage)>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}
fn notice_queue() -> &'static Mutex<Vec<String>> {
    static Q: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}
fn update_queue() -> &'static Mutex<Vec<UpdateMsg>> {
    static Q: OnceLock<Mutex<Vec<UpdateMsg>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}

thread_local! {
    static APP_PTR: Cell<*mut NativeApp> = const { Cell::new(std::ptr::null_mut()) };
    /// 模态操作请求：在消息循环中（不在 &mut NativeApp 借用内）执行，避免模态循环重入 WndProc
    static PENDING_MODAL: Cell<Option<ModalAction>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
enum ModalAction {
    ConfirmRemove(usize),
    TrayMenu,
}

fn with_app<R>(f: impl FnOnce(&mut NativeApp) -> R) -> Option<R> {
    APP_PTR.with(|cell| {
        let p = cell.get();
        if p.is_null() {
            None
        } else {
            Some(f(unsafe { &mut *p }))
        }
    })
}

fn run_pending_modal(hwnd: HWND) {
    let Some(action) = PENDING_MODAL.with(|c| c.take()) else {
        return;
    };
    match action {
        ModalAction::ConfirmRemove(i) => {
            let name = with_app(|app| {
                app.engine
                    .targets()
                    .into_iter()
                    .find(|c| c.index == i)
                    .map(|c| c.display_name)
                    .unwrap_or_default()
            });
            let Some(name) = name else { return };
            let text = to_wide(&format!("从列表移除「{}」并立即还原该窗口？", name));
            let cap = to_wide("移除目标 · 暗幕");
            let ans = unsafe {
                MessageBoxW(hwnd, PCWSTR(text.as_ptr()), PCWSTR(cap.as_ptr()), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
            };
            if ans == IDYES {
                let _ = with_app(|app| app.confirm_remove(i));
            }
        }
        ModalAction::TrayMenu => {
            let Some((pos, open, enabled)) = with_app(|app| {
                window::get_cursor_pos().map(|p| (p, app.is_open(), app.engine.settings.enabled))
            })
            .flatten()
            else {
                return;
            };
            let cmd = crate::ui::tray::Tray::show_menu(hwnd, pos.0, pos.1, open, enabled);
            let _ = with_app(|app| app.apply_tray_command(cmd));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Main,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditField {
    Search,
    Alias(usize),
}

#[derive(Clone, Debug)]
pub enum Action {
    HidePanel,
    ToggleSettings,
    BackToMain,
    ToggleGlobal,
    Pick,
    RefreshShots,
    Filter(usize),
    ToggleSearch,
    SearchBox,
    SelectCard(usize),
    ToggleEnabled(usize),
    ToggleCardBackdrop(usize),
    RestoreCardBackdrop(usize),
    RestoreGlobalCard(usize),
    RemoveCard(usize),
    RebindNow(usize),
    AliasBox(usize),
    ToggleGlobalBackdrop,
    ToggleAutoStart,
    ToggleMinTray,
    OpenConfigDir,
    CheckUpdate,
    DownloadUpdate,
    OpenGithub,
    ResetDefaults,
}

#[derive(Clone, Copy, Debug)]
pub enum SliderKind {
    TargetDim(usize),
    TargetCorner(usize),
    GlobalDim,
    GlobalCorner,
}

#[derive(Clone, Debug)]
pub enum HitKind {
    Button(Action),
    Slider(SliderKind),
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub rect: Rect,
    pub kind: HitKind,
}

pub struct NativeApp {
    pub hwnd: HWND,
    pub scope: InstanceScope,
    pub engine: Box<EffectEngine>,
    pub render: RenderContext,
    pub thumbs: HashMap<isize, ThumbTexture>,
    pub tray: Option<Tray>,
    pub view: View,
    pub filter: usize,
    pub search_text: String,
    pub search_open: bool,
    pub expanded: Option<usize>,
    pub expand_dirty: bool,
    pub selected: Option<usize>,
    pub list_scroll: i32,
    pub list_max_scroll: i32,
    pub settings_scroll: i32,
    pub settings_max_scroll: i32,
    pub hover_pos: (i32, i32),
    pub hits: Vec<Hit>,
    pub active_slider: Option<(SliderKind, Rect)>,
    pub edit_focus: Option<EditField>,
    pub alias_buf: String,
    pub cursor_char: usize,
    pub caret_active: bool,
    pub search_rect: Rect,
    pub alias_rect: (usize, Rect),
    pub show_event: HANDLE,
    pub really_quit: bool,
    pub balloon_shown: bool,
    pub picker: Option<Picker>,
    pub picker_owner_visible: bool,
    pub notice: Option<(String, Instant)>,
    pub release: Option<ReleaseInfo>,
    pub downloading: bool,
    pub update_progress: String,
    /// 非 WS_THICKFRAME 窗口的手动边缘缩放：WM_NCLBUTTONDOWN 的 HT* 代码（0 表示未缩放）
    pub resize_ht: u32,
    /// (起点光标屏幕x, 起点光标屏幕y, 起点窗口left, top, width, height)
    pub resize_origin: (i32, i32, i32, i32, i32, i32),
    pub hotkey_registered: bool,
    pub checking_update: bool,
    /// Win10 无 DWM 圆角时的 SetWindowRgn 回退：尺寸变化后需按新尺寸重算圆角区域
    pub region_round_fallback: bool,
    /// 最近一次手动点击刷新的时间：驱动刷新图标旋转动效与按钮高亮
    pub last_refresh_at: Option<Instant>,
}

/// 与 `nc_hit_test` 共用的边缘命中判据（6 DIP 边框），避免光标与命中测试两套阈值分叉
pub fn border_hit_ht(lx: i32, ly: i32, w: i32, h: i32, dpi: u32) -> Option<u32> {
    let b = ((6.0 * dpi.max(96) as f32 / 96.0).round() as i32).max(4);
    if lx < b && ly < b { return Some(HTTOPLEFT); }
    if lx >= w - b && ly < b { return Some(HTTOPRIGHT); }
    if lx < b && ly >= h - b { return Some(HTBOTTOMLEFT); }
    if lx >= w - b && ly >= h - b { return Some(HTBOTTOMRIGHT); }
    if lx < b { return Some(HTLEFT); }
    if lx >= w - b { return Some(HTRIGHT); }
    if ly < b { return Some(HTTOP); }
    if ly >= h - b { return Some(HTBOTTOM); }
    None
}

/// 按命中测试代码映射系统光标：边框用对应缩放光标，客户区/标题栏统一回到标准箭头
pub fn cursor_id_for_ht(ht: u32) -> PCWSTR {
    if ht == HTLEFT || ht == HTRIGHT {
        IDC_SIZEWE
    } else if ht == HTTOP || ht == HTBOTTOM {
        IDC_SIZENS
    } else if ht == HTTOPLEFT || ht == HTBOTTOMRIGHT {
        IDC_SIZENWSE
    } else if ht == HTTOPRIGHT || ht == HTBOTTOMLEFT {
        IDC_SIZENESW
    } else {
        IDC_ARROW
    }
}

/// 删除索引 removed 后，将原先记录的卡片索引映射到新位置：自身被删 → None，其后卡前移一位
pub fn remap_index_after_remove(idx: Option<usize>, removed: usize) -> Option<usize> {
    match idx {
        Some(x) if x == removed => None,
        Some(x) if x > removed => Some(x - 1),
        other => other,
    }
}

/// 向 buf 的字符光标位置插入过滤后的文本，保证缓冲区总字符数不超过 max_chars；返回是否插入成功
pub fn insert_capped_text(buf: &mut String, cursor_char: &mut usize, text: &str, max_chars: usize) -> bool {
    let cur_len = buf.chars().count();
    *cursor_char = (*cursor_char).min(cur_len);
    let budget = max_chars.saturating_sub(cur_len);
    if budget == 0 {
        return false;
    }
    let filtered: String = text.chars().filter(|c| !c.is_control()).take(budget).collect();
    if filtered.is_empty() {
        return false;
    }
    let bi = buf.char_indices().nth(*cursor_char).map(|(i, _)| i).unwrap_or(buf.len());
    let added = filtered.chars().count();
    buf.insert_str(bi, &filtered);
    *cursor_char += added;
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn remap_index_after_remove_cases() {
        use super::remap_index_after_remove as f;
        assert_eq!(f(None, 0), None);
        assert_eq!(f(Some(2), 2), None);
        assert_eq!(f(Some(3), 1), Some(2));
        assert_eq!(f(Some(1), 2), Some(1));
        assert_eq!(f(Some(0), 0), None);
    }

    #[test]
    fn insert_capped_text_limits_total_length_and_utf8_boundaries() {
        use super::insert_capped_text as ins;
        let mut s: String = "中".repeat(50);
        let mut cur = 50usize;
        assert!(ins(&mut s, &mut cur, &"abc".repeat(20), 60));
        assert_eq!(s.chars().count(), 60);
        assert_eq!(cur, 60);

        // 已满 60 字后任何输入不再追加（emoji 不撕裂）
        assert!(!ins(&mut s, &mut cur, "🎬测试", 60));
        assert_eq!(s.chars().count(), 60);

        // 中间插入混合 emoji/中文并带控制字符过滤，光标越界自动夹取
        let mut s2 = String::from("hello");
        let mut cur2 = 999usize;
        assert!(ins(&mut s2, &mut cur2, "🎬\n😀世界", 8));
        assert_eq!(s2.chars().count(), 8);
        assert_eq!(s2, "hello🎬😀世");
        assert_eq!(cur2, 8);
    }
}

pub fn run_native(config_path: Option<PathBuf>, mutex_name: &str, start_hidden: bool) -> i32 {
    window::set_per_monitor_v2();
    crate::win32::theme::enable_dark_menus();

    let scope = InstanceScope::named(mutex_name);
    let m_name = to_wide(&scope.mutex_name());
    let mutex_res = unsafe { CreateMutexW(None, true, PCWSTR(m_name.as_ptr())) };
    let already = unsafe { windows::Win32::Foundation::GetLastError() } == windows::Win32::Foundation::WIN32_ERROR(183);
    let mutex_handle = match mutex_res {
        Ok(h) if already => {
            if !start_hidden {
                let ev_name = to_wide(&scope.show_event_name());
                if let Ok(ev) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(ev_name.as_ptr())) } {
                    let _ = unsafe { SetEvent(ev) };
                    let _ = unsafe { CloseHandle(ev) };
                }
            }
            let _ = unsafe { CloseHandle(h) };
            return 0;
        }
        Ok(h) => h,
        Err(_) => HANDLE::default(),
    };

    let ev_name = to_wide(&scope.show_event_name());
    let show_event = unsafe { CreateEventW(None, false, false, PCWSTR(ev_name.as_ptr())) }.ok();
    if let Some(ev) = show_event {
        let ev_val = ev.0 as isize;
        std::thread::spawn(move || {
            let ev_h = HANDLE(ev_val as *mut core::ffi::c_void);
            while unsafe { WaitForSingleObject(ev_h, INFINITE) } == windows::Win32::Foundation::WAIT_OBJECT_0 {
                let mh = MAIN_HWND.load(Ordering::Relaxed);
                if mh == 0 {
                    break;
                }
                let _ = unsafe { PostMessageW(hwnd_from_val(mh), WM_APP_NUI_SHOW, WPARAM(0), LPARAM(0)) };
            }
        });
    }

    let h_instance = window::get_module_handle();
    window::register_class(CLASS_NAME, wnd_proc, h_instance);
    let hwnd = window::create_window(
        WINDOW_EX_STYLE(WS_EX_APPWINDOW.0),
        CLASS_NAME,
        "暗幕",
        // 纯 WS_POPUP：不带 WS_THICKFRAME/WS_SYSMENU，避免系统自动附加 WS_EX_WINDOWEDGE 产生白边/立体边框
        WINDOW_STYLE(WS_POPUP.0),
        0,
        0,
        PANEL_W_DIP,
        DEF_H_DIP,
        h_instance,
    );
    if hwnd == NULL_HWND {
        if !mutex_handle.0.is_null() {
            let _ = unsafe { CloseHandle(mutex_handle) };
        }
        return 1;
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize);
        let _ = SetWindowPos(
            hwnd, NULL_HWND, 0, 0, 0, 0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    // 任务栏与 Alt+Tab 图标（内嵌资源 ID 1，ui_demo 等无资源目标静默回退）
    unsafe {
        if let Ok(ico) = LoadIconW(h_instance, windows::core::PCWSTR(1usize as *const u16)) {
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(1), LPARAM(ico.0 as isize));
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(0), LPARAM(ico.0 as isize));
        }
    }
    crate::win32::dwm::set_dark_titlebar(hwnd, true);
    let corners_ok = crate::win32::dwm::apply_panel_corners(hwnd);
    if !corners_ok {
        // Win10 回退：区域圆角（不影响内部 ClearType 文字）
        unsafe {
            if let Some(r) = window::get_window_rect(hwnd) {
                let rgn = crate::win32::layered::create_round_rect_rgn(r.width(), r.height(), 16);
                if !rgn.0.is_null() {
                    let _ = SetWindowRgn(hwnd, rgn, false);
                }
            }
        }
    }
    MAIN_HWND.store(hwnd_val(hwnd), Ordering::Relaxed);

    let silent = start_hidden;
    let mut engine = EffectEngine::create(make_engine_opts(config_path, silent));
    engine.save_settings();
    position_from_settings(hwnd, &engine.settings);

    let dpi = window::get_dpi_for_window(hwnd).max(96);
    let render = RenderContext::new(dpi);
    let mut app = Box::new(NativeApp {
        hwnd,
        scope: scope.clone(),
        engine,
        render,
        thumbs: HashMap::new(),
        tray: Tray::new(hwnd, "暗幕 WindowTinter"),
        view: View::Main,
        filter: 0,
        search_text: String::new(),
        search_open: false,
        expanded: None,
        expand_dirty: false,
        selected: None,
        list_scroll: 0,
        list_max_scroll: 0,
        settings_scroll: 0,
        settings_max_scroll: 0,
        hover_pos: (-1, -1),
        hits: Vec::new(),
        active_slider: None,
        edit_focus: None,
        alias_buf: String::new(),
        cursor_char: 0,
        caret_active: false,
        search_rect: Rect::default(),
        alias_rect: (usize::MAX, Rect::default()),
        show_event: show_event.unwrap_or_default(),
        really_quit: false,
        balloon_shown: false,
        picker: None,
        picker_owner_visible: false,
        notice: None,
        release: None,
        downloading: false,
        update_progress: String::new(),
        resize_ht: 0,
        resize_origin: (0, 0, 0, 0, 0, 0),
        hotkey_registered: false,
        checking_update: false,
        region_round_fallback: !corners_ok,
        last_refresh_at: None,
    });
    APP_PTR.with(|c| c.set(&mut *app as *mut NativeApp));
    let hotkey_ok = unsafe { RegisterHotKey(hwnd, HOTKEY_GLOBAL, MOD_ALT | MOD_NOREPEAT, VK_D.0 as u32) }.is_ok();
    app.hotkey_registered = hotkey_ok;
    if !hotkey_ok {
        log("native_ui: RegisterHotKey Alt+D failed (already registered by another app?)");
        app.set_notice("全局热键 Alt+D 已被占用，可用开关或托盘切换".into());
    }
    window::set_timer(hwnd, TIMER_IDLE_POLL, 500);

    if !start_hidden {
        window::show_window(hwnd, SW_SHOW);
        crate::win32::menu::set_foreground_window(hwnd);
        app.engine.request_snapshots();
    }
    window::invalidate_rect(hwnd);

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, NULL_HWND, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        run_pending_modal(hwnd);
    }

    app.cleanup();
    APP_PTR.with(|c| c.set(std::ptr::null_mut()));
    MAIN_HWND.store(0, Ordering::Relaxed);
    if !mutex_handle.0.is_null() {
        let _ = unsafe { CloseHandle(mutex_handle) };
    }
    0
}

fn make_engine_opts(config_path: Option<PathBuf>, silent: bool) -> EngineOptions {
    EngineOptions {
        config_path,
        silent_startup: silent,
        install_win_event: true,
        start_timers: true,
        listener: Some(Box::new(|ev| {
            UI_DIRTY.store(true, Ordering::Relaxed);
            match ev {
                EngineEvent::Thumbnail { hwnd, image } => {
                    if let Ok(mut q) = thumb_queue().lock() {
                        q.push((hwnd, image));
                    }
                }
                EngineEvent::ElevationWarning { title, .. } => {
                    if let Ok(mut q) = notice_queue().lock() {
                        q.push(format!("「{}」以管理员运行，请以管理员身份运行暗幕", title));
                    }
                }
                EngineEvent::Status(s) => {
                    if let Ok(mut q) = notice_queue().lock() {
                        q.push(s);
                    }
                }
                EngineEvent::TargetsChanged => {}
            }
            let mh = MAIN_HWND.load(Ordering::Relaxed);
            if mh != 0 {
                let _ = unsafe { PostMessageW(hwnd_from_val(mh), WM_APP_NUI_EVENT, WPARAM(0), LPARAM(0)) };
            }
        })),
    }
}

fn position_from_settings(hwnd: HWND, s: &crate::domain::settings::Settings) {
    let dpi = window::get_dpi_for_window(hwnd).max(96);
    let scale = dpi as f64 / 96.0;
    let wa = window::work_area_dip(hwnd);
    let vs = window::virtual_screen_dip(hwnd);
    // 多显示器下副屏（尤其是主屏左侧的副屏）X 坐标为负数（如 -2560），不能用 left >= 0 判断有无保存位置
    let has_pos = s.window_width > 0.0 && s.window_height > 0.0;
    let init_w = if has_pos && s.window_width > 0.0 { s.window_width } else { PANEL_W_DIP as f64 };
    let init_h = if has_pos && s.window_height > 0.0 { s.window_height } else { DEF_H_DIP as f64 };
    let b = clamp_window_bounds(
        init_w, init_h, MIN_W_DIP as f64, MIN_H_DIP as f64, has_pos,
        s.window_left, s.window_top,
        wa.left as f64, wa.top as f64, wa.width() as f64, wa.height() as f64,
        vs.left as f64, vs.top as f64, vs.width() as f64, vs.height() as f64,
    );
    let _ = window::set_window_pos(
        hwnd, NULL_HWND,
        (b.left * scale).round() as i32,
        (b.top * scale).round() as i32,
        (b.width * scale).round() as i32,
        (b.height * scale).round() as i32,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

impl NativeApp {
    pub fn cleanup(&mut self) {
        if self.really_quit {
            return;
        }
        self.really_quit = true;
        self.save_window_state();
        self.engine.shutdown();
        window::kill_timer(self.hwnd, TIMER_IDLE_POLL);
        window::kill_timer(self.hwnd, TIMER_PICKER);
        window::kill_timer(self.hwnd, TIMER_REFRESH_ANIM);
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_GLOBAL);
        }
        self.destroy_caret();
        self.picker.take();
        self.thumbs.clear();
        self.tray.take();
        if !self.show_event.0.is_null() {
            let _ = unsafe { CloseHandle(self.show_event) };
            self.show_event = HANDLE::default();
        }
        log("native_ui: exit and all targets restored");
    }

    pub fn is_open(&self) -> bool {
        window::is_window_visible(self.hwnd) && !window::is_iconic(self.hwnd)
    }

    pub fn show_main(&mut self) {
        window::show_window(self.hwnd, SW_SHOW);
        if window::is_iconic(self.hwnd) {
            window::show_window(self.hwnd, SW_RESTORE);
        }
        crate::win32::menu::set_foreground_window(self.hwnd);
        self.engine.request_snapshots();
        window::invalidate_rect(self.hwnd);
    }

    pub fn toggle_window(&mut self) {
        if self.is_open() {
            self.hide_panel();
        } else {
            self.show_main();
        }
    }

    pub fn hide_panel(&mut self) {
        self.commit_edit();
        self.save_window_state();
        self.engine.save_settings();
        window::show_window(self.hwnd, SW_HIDE);
        if self.engine.settings.minimize_to_tray && !self.balloon_shown {
            self.balloon_shown = true;
            if let Some(tray) = self.tray.as_mut() {
                tray.show_balloon("暗幕仍在运行", "压暗效果继续生效；点击右下角托盘图标重新打开面板。");
            }
        }
    }

    fn apply_cursor_for_ht(&self, ht: u32) {
        let id = cursor_id_for_ht(ht);
        unsafe {
            if let Ok(cur) = LoadCursorW(HINSTANCE::default(), id) {
                let _ = SetCursor(cur);
            }
        }
    }

    fn apply_fallback_region(&self, hwnd: HWND) {
        if let Some(r) = window::get_window_rect(hwnd) {
            let w = r.width().max(1);
            let h = r.height().max(1);
            let dpi = window::get_dpi_for_window(hwnd).max(96);
            // CreateRoundRectRgn 最后两参为椭圆宽高（直径）：16 DIP 直径对应约 8 DIP 圆角半径
            let ellipse = ((16.0 * dpi as f32 / 96.0).round() as i32).max(4);
            let rgn = crate::win32::layered::create_round_rect_rgn(w, h, ellipse);
            if !rgn.0.is_null() {
                unsafe { let _ = SetWindowRgn(hwnd, rgn, true); };
            }
        }
    }

    pub fn request_close(&mut self) {
        if self.engine.settings.minimize_to_tray {
            self.hide_panel();
        } else {
            self.quit_now();
        }
    }

    pub fn quit_now(&mut self) {
        self.cleanup();
        window::destroy_window(self.hwnd);
        unsafe { PostQuitMessage(0) };
    }

    pub fn save_window_state(&mut self) {
        if self.hwnd == NULL_HWND || !crate::win32::is_window(self.hwnd) {
            return;
        }
        if let Some(r) = window::get_window_rect(self.hwnd) {
            let scale = window::get_dpi_for_window(self.hwnd).max(96) as f64 / 96.0;
            self.engine.settings.window_left = (r.left as f64 / scale).round();
            self.engine.settings.window_top = (r.top as f64 / scale).round();
            self.engine.settings.window_width = (r.width() as f64 / scale).round();
            self.engine.settings.window_height = (r.height() as f64 / scale).round();
            self.engine.settings.window_maximized = false;
        }
    }

    pub fn set_notice(&mut self, msg: String) {
        self.notice = Some((msg, Instant::now()));
    }

    pub fn drain_queues(&mut self) {
        // 仅保留当前仍绑定有效窗口的缩略图，避免窗口反复销毁重开导致旧 HWND 纹理无限驻留
        let live: std::collections::HashSet<isize> = self
            .engine
            .targets()
            .into_iter()
            .filter(|c| c.bound && c.hwnd != 0)
            .map(|c| c.hwnd)
            .collect();
        let thumbs: Vec<_> = thumb_queue().lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for (key, img) in thumbs {
            if !live.contains(&key) {
                continue;
            }
            if let Some(tex) = self.render.create_thumb_texture(img.width, img.height, &img.bgra) {
                self.thumbs.insert(key, tex);
            }
        }
        self.thumbs.retain(|k, _| live.contains(k));
        let notices: Vec<String> = notice_queue().lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for n in notices {
            self.set_notice(n);
        }
        UI_DIRTY.store(false, Ordering::Relaxed);
    }

    pub fn sync_tray_tip(&mut self) {
        let s = self.engine.summary();
        if let Some(tray) = self.tray.as_mut() {
            tray.set_tip(&format!("暗幕 · {}/{} 生效", s.active_cards, s.configured));
        }
    }

    pub fn apply_tray_command(&mut self, cmd: u32) {
        match cmd {
            TRAY_ID_TOGGLE => self.toggle_window(),
            TRAY_ID_PICK => {
                self.show_main();
                self.start_picker();
            }
            TRAY_ID_UPDATE => {
                self.show_main();
                self.view = View::Settings;
                self.start_update_check();
            }
            TRAY_ID_ENABLE => {
                let next = !self.engine.settings.enabled;
                self.engine.set_global_enabled(next);
                self.sync_tray_tip();
            }
            TRAY_ID_EXIT => self.quit_now(),
            _ => {}
        }
    }

    pub fn confirm_remove(&mut self, i: usize) {
        self.engine.remove_target(i);
        self.expanded = remap_index_after_remove(self.expanded, i);
        self.selected = remap_index_after_remove(self.selected, i);
        self.expand_dirty = self.expanded.is_some();
        self.set_notice("目标已移除并还原".into());
    }

    // ── 文本编辑与光标 ──

    fn create_caret(&mut self) {
        self.destroy_caret();
        let h = self.render.px(16).max(12);
        unsafe {
            if CreateCaret(self.hwnd, windows::Win32::Graphics::Gdi::HBITMAP::default(), 1, h).is_ok() {
                let _ = ShowCaret(self.hwnd);
                self.caret_active = true;
            }
        }
        self.update_caret_pos();
    }

    pub fn destroy_caret(&mut self) {
        if self.caret_active {
            unsafe {
                let _ = HideCaret(self.hwnd);
                let _ = DestroyCaret();
            }
            self.caret_active = false;
        }
    }

    fn focus_field(&mut self, field: EditField) {
        if self.edit_focus != Some(field) {
            self.commit_edit();
        }
        match field {
            EditField::Search => {
                self.search_open = true;
            }
            EditField::Alias(i) => {
                if self.expanded != Some(i) {
                    self.expanded = Some(i);
                    self.expand_dirty = true;
                }
                self.alias_buf = self.engine.targets().into_iter().find(|c| c.index == i).map(|c| c.alias).unwrap_or_default();
                self.cursor_char = self.alias_buf.chars().count();
            }
        }
        self.edit_focus = Some(field);
        unsafe { let _ = SetFocus(self.hwnd); };
        self.create_caret();
    }

    pub fn commit_edit(&mut self) {
        match self.edit_focus.take() {
            Some(EditField::Alias(i)) => {
                let trimmed = self.alias_buf.trim().to_string();
                self.engine.set_alias(i, &trimmed);
            }
            _ => {}
        }
        self.destroy_caret();
        window::invalidate_rect(self.hwnd);
    }

    pub fn cancel_edit(&mut self) {
        self.edit_focus = None;
        self.destroy_caret();
        window::invalidate_rect(self.hwnd);
    }

    fn byte_index_at_char(s: &str, char_idx: usize) -> usize {
        s.char_indices().nth(char_idx).map(|(i, _)| i).unwrap_or(s.len())
    }

    fn active_buffer(&self) -> Option<&str> {
        match self.edit_focus {
            Some(EditField::Search) => Some(&self.search_text),
            Some(EditField::Alias(_)) => Some(&self.alias_buf),
            None => None,
        }
    }

    fn active_buf_mut(&mut self) -> Option<&mut String> {
        match self.edit_focus {
            Some(EditField::Search) => Some(&mut self.search_text),
            Some(EditField::Alias(_)) => Some(&mut self.alias_buf),
            None => None,
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        if self.edit_focus.is_none() {
            return;
        }
        let mut cursor = self.cursor_char;
        let changed = match self.edit_focus {
            Some(EditField::Search) => insert_capped_text(&mut self.search_text, &mut cursor, text, 60),
            Some(EditField::Alias(_)) => insert_capped_text(&mut self.alias_buf, &mut cursor, text, 60),
            None => false,
        };
        self.cursor_char = cursor;
        if changed {
            self.edit_changed();
        }
    }

    fn backspace(&mut self) {
        if self.cursor_char == 0 {
            return;
        }
        let cur = self.cursor_char;
        if let Some(buf) = self.active_buf_mut() {
            let b1 = Self::byte_index_at_char(buf, cur - 1);
            let b2 = Self::byte_index_at_char(buf, cur);
            buf.replace_range(b1..b2, "");
        }
        self.cursor_char -= 1;
        self.edit_changed();
    }

    fn delete_forward(&mut self) {
        let len_c = self.active_buffer().map(|b| b.chars().count()).unwrap_or(0);
        if self.cursor_char >= len_c {
            return;
        }
        let cur = self.cursor_char;
        if let Some(buf) = self.active_buf_mut() {
            let b1 = Self::byte_index_at_char(buf, cur);
            let b2 = Self::byte_index_at_char(buf, cur + 1);
            buf.replace_range(b1..b2, "");
        }
        self.edit_changed();
    }

    fn edit_changed(&mut self) {
        if self.edit_focus == Some(EditField::Search) {
            self.list_scroll = 0;
        }
        self.update_caret_pos();
        window::invalidate_rect(self.hwnd);
    }

    pub fn update_caret_pos(&mut self) {
        let Some(field) = self.edit_focus else { return };
        let buf = self.active_buffer().unwrap_or("").to_string();
        let sub: String = buf.chars().take(self.cursor_char).collect();
        let pad = self.render.px(10);
        let tw = self.render.measure(&sub, crate::native_ui::render::TextStyle::BODY);
        let (r, left_text_start) = match field {
            EditField::Search => (self.search_rect, self.search_rect.left + pad),
            EditField::Alias(_) => (self.alias_rect.1, self.alias_rect.1.left + pad),
        };
        if r.width() <= 0 {
            return;
        }
        let mut cx = left_text_start + tw;
        let max_x = r.right - self.render.px(10);
        let mut scroll_off = 0;
        if cx > max_x {
            scroll_off = cx - max_x;
            cx = max_x;
        }
        let _ = scroll_off;
        let cy = r.top + (r.height() - self.render.px(16)) / 2;
        unsafe { let _ = SetCaretPos(cx, cy); }
    }

    fn paste_clipboard(&mut self) {
        unsafe {
            if OpenClipboard(self.hwnd).is_err() {
                return;
            }
            const CF_UNICODE: u32 = 13;
            if let Ok(h) = GetClipboardData(CF_UNICODE) {
                let hg = HGLOBAL(h.0);
                let ptr = GlobalLock(hg);
                if !ptr.is_null() {
                    let max_u16 = GlobalSize(hg) / 2;
                    let slice = core::slice::from_raw_parts(ptr as *const u16, max_u16);
                    let n = slice.iter().position(|&c| c == 0).unwrap_or(max_u16);
                    let s = String::from_utf16_lossy(&slice[..n]);
                    let _ = GlobalUnlock(hg);
                    self.insert_text(&s);
                }
            }
            let _ = CloseClipboard();
        }
    }

    fn on_key_down(&mut self, wparam: WPARAM) {
        let vk = wparam.0 as u32;
        let ctrl = unsafe { (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0 };
        if self.edit_focus.is_some() {
            match vk {
                0x08 => self.backspace(),
                VK_DELETE_CODE => self.delete_forward(),
                x if x == VK_LEFT_CODE => {
                    self.cursor_char = self.cursor_char.saturating_sub(1);
                    self.edit_changed();
                }
                x if x == VK_RIGHT_CODE => {
                    let len_c = self.active_buffer().map(|b| b.chars().count()).unwrap_or(0);
                    self.cursor_char = (self.cursor_char + 1).min(len_c);
                    self.edit_changed();
                }
                x if x == VK_HOME_CODE => { self.cursor_char = 0; self.edit_changed(); }
                x if x == VK_END_CODE => {
                    self.cursor_char = self.active_buffer().map(|b| b.chars().count()).unwrap_or(0);
                    self.edit_changed();
                }
                x if x == VK_RETURN.0 as u32 => self.commit_edit(),
                x if x == VK_ESCAPE.0 as u32 => self.cancel_edit(),
                x if x == 0x56 && ctrl => self.paste_clipboard(), // Ctrl+V
                _ => {}
            }
            return;
        }
        if vk == VK_ESCAPE.0 as u32 {
            if self.view == View::Settings {
                self.view = View::Main;
            } else if self.search_open {
                self.search_open = false;
                self.search_text.clear();
            } else if self.expanded.is_some() {
                self.expanded = None;
            }
            window::invalidate_rect(self.hwnd);
        }
        let _ = VK_BACK.0;
        let _ = VK_DELETE.0;
        let _ = VK_END.0;
        let _ = VK_HOME.0;
        let _ = VK_LEFT.0;
        let _ = VK_RIGHT.0;
        let _ = VK_UP_CODE;
        let _ = VK_DOWN_CODE;
    }

    // ── 动作 ──

    pub fn execute(&mut self, act: Action) {
        if !matches!(act, Action::AliasBox(_) | Action::SearchBox) {
            self.commit_edit();
        }
        match act {
            Action::HidePanel => self.hide_panel(),
            Action::ToggleSettings => {
                self.view = if self.view == View::Settings { View::Main } else { View::Settings };
                self.settings_scroll = 0;
            }
            Action::BackToMain => { self.view = View::Main; }
            Action::ToggleGlobal => {
                let next = !self.engine.settings.enabled;
                self.engine.set_global_enabled(next);
                self.sync_tray_tip();
            }
            Action::Pick => self.start_picker(),
            Action::RefreshShots => {
                let sum = self.engine.manual_refresh();
                self.last_refresh_at = Some(Instant::now());
                if self.hwnd != NULL_HWND {
                    window::set_timer(self.hwnd, TIMER_REFRESH_ANIM, 33);
                }
                let msg = if sum.bound == 0 && sum.unbound == 0 {
                    "暂无目标可刷新，请先拾取窗口".to_string()
                } else if sum.unbound == 0 {
                    if sum.newly_bound > 0 {
                        format!("新连上 {} 个窗口，已全部刷新", sum.newly_bound)
                    } else {
                        format!("已刷新 {} 个目标的画面与位置", sum.bound)
                    }
                } else {
                    format!("已刷新 {} 个 · {} 个未连接", sum.bound, sum.unbound)
                };
                self.set_notice(msg);
                window::invalidate_rect(self.hwnd);
            }
            Action::Filter(f) => { self.filter = f; self.list_scroll = 0; }
            Action::ToggleSearch => {
                self.search_open = !self.search_open;
                if !self.search_open {
                    self.search_text.clear();
                } else {
                    self.focus_field(EditField::Search);
                }
            }
            Action::SearchBox => self.focus_field(EditField::Search),
            Action::SelectCard(i) => {
                let next = if self.expanded == Some(i) { None } else { Some(i) };
                self.expanded = next;
                self.expand_dirty = next.is_some();
                self.selected = next;
                self.engine.bring_target_to_top(i);
            }
            Action::ToggleEnabled(i) => {
                if let Some(c) = self.engine.targets().into_iter().find(|c| c.index == i) {
                    self.engine.set_target_enabled(i, !c.enabled);
                }
            }
            Action::ToggleCardBackdrop(i) => {
                let cur = self.engine.effective_backdrop(i);
                self.engine.set_target_backdrop(i, !cur);
                self.set_notice("已切换黑底板（已设为自定义，可恢复与全局同步）".into());
            }
            Action::RestoreCardBackdrop(i) => {
                self.engine.restore_target_backdrop(i);
                self.set_notice("黑底板已恢复与全局同步".into());
            }
            Action::RestoreGlobalCard(i) => self.engine.restore_global(Some(i)),
            Action::RemoveCard(i) => {
                // 模态确认框在消息循环中（借用外）执行，避免 Modal 消息循环重入 WndProc
                PENDING_MODAL.with(|c| c.set(Some(ModalAction::ConfirmRemove(i))));
            }
            Action::RebindNow(i) => {
                let name = self.engine.targets().into_iter().find(|c| c.index == i).map(|c| c.display_name).unwrap_or_default();
                match self.engine.rebind_index_now(i) {
                    Some(true) => self.set_notice(format!("「{}」已连接并生效", name)),
                    Some(false) => self.set_notice(format!("「{}」暂未找到对应窗口，将继续自动重试", name)),
                    None => self.set_notice("目标已不存在".into()),
                }
            }
            Action::AliasBox(i) => self.focus_field(EditField::Alias(i)),
            Action::ToggleGlobalBackdrop => {
                let next = !self.engine.settings.backdrop_black_plate;
                self.engine.set_backdrop_black_plate(next);
            }
            Action::ToggleAutoStart => {
                let next = !self.engine.settings.start_with_windows;
                if self.engine.set_start_with_windows(next) {
                    self.set_notice(if next { "已开启开机自启（/startup 静默驻留托盘）".into() } else { "已关闭开机自启".into() });
                }
            }
            Action::ToggleMinTray => {
                let next = !self.engine.settings.minimize_to_tray;
                self.engine.set_minimize_to_tray(next);
            }
            Action::OpenConfigDir => {
                if let Some(dir) = self.engine.config_path().parent() {
                    let dw = to_wide(&dir.to_string_lossy());
                    let r = unsafe { ShellExecuteW(NULL_HWND, windows::core::w!("open"), PCWSTR(dw.as_ptr()), None, None, SW_SHOWNORMAL) };
                    if (r.0 as isize) <= 32 {
                        self.set_notice(format!("无法打开配置目录（错误码 {}）", r.0 as isize));
                    }
                }
            }
            Action::CheckUpdate => self.start_update_check(),
            Action::DownloadUpdate => self.start_update_download(),
            Action::OpenGithub => {
                let r = unsafe { ShellExecuteW(NULL_HWND, windows::core::w!("open"), windows::core::w!("https://github.com/Simiely/WindowTinter"), None, None, SW_SHOWNORMAL) };
                if (r.0 as isize) <= 32 {
                    self.set_notice(format!("无法打开浏览器（错误码 {}）", r.0 as isize));
                }
            },
            Action::ResetDefaults => {
                self.engine.reset_defaults();
                self.set_notice("已恢复默认参数（压暗 50% · 圆角 14px · 底板开）".into());
            }
        }
        window::invalidate_rect(self.hwnd);
    }

    pub fn apply_slider(&mut self, kind: SliderKind, track: &Rect, x: i32) {
        let frac = ((x - track.left) as f32 / track.width().max(1) as f32).clamp(0.0, 1.0);
        match kind {
            SliderKind::TargetDim(i) => {
                let v = (frac * 100.0).round() as i32;
                self.engine.set_target_dim(i, v);
            }
            SliderKind::TargetCorner(i) => {
                let v = (frac * 32.0).round() as i32;
                self.engine.set_target_corner(i, v);
            }
            SliderKind::GlobalDim => {
                let v = (frac * 100.0).round() as i32;
                self.engine.set_global_dim(v);
            }
            SliderKind::GlobalCorner => {
                let v = (frac * 32.0).round() as i32;
                self.engine.set_global_corner(v);
            }
        }
        window::invalidate_rect(self.hwnd);
    }

    // ── 拾取 ──

    fn start_picker(&mut self) {
        if self.picker.is_some() {
            return;
        }
        self.picker_owner_visible = self.is_open();
        if self.picker_owner_visible {
            window::show_window(self.hwnd, SW_HIDE);
        }
        match Picker::open(self.hwnd) {
            Some(p) => {
                let ph = p.hwnd;
                self.picker = Some(p);
                window::set_timer(self.hwnd, TIMER_PICKER, 30);
                crate::win32::menu::set_foreground_window(ph);
            }
            None => {
                if self.picker_owner_visible {
                    self.show_main();
                }
                self.set_notice("无法打开拾取器".into());
            }
        }
    }

    fn picker_tick(&mut self) {
        if let Some(p) = self.picker.as_mut() {
            p.on_tick_poll();
        }
        for ev in picker::drain_events() {
            if let Some(p) = self.picker.as_mut() {
                match ev.kind {
                    x if x == picker::PICK_EVT_MOUSE_MOVE => p.on_mouse_move_at(ev.x, ev.y),
                    x if x == picker::PICK_EVT_LEFT_CLICK => { p.on_left_click_at(ev.x, ev.y); }
                    x if x == picker::PICK_EVT_CANCEL => p.on_cancel(),
                    _ => {}
                }
            }
        }
        let done = self.picker.as_ref().map(|p| p.selected.is_some() || p.cancelled).unwrap_or(false);
        if done {
            window::kill_timer(self.hwnd, TIMER_PICKER);
            picker::drain_events();
            if let Some(p) = self.picker.take() {
                let sel = p.selected;
                drop(p);
                if self.picker_owner_visible {
                    self.picker_owner_visible = false;
                    self.show_main();
                }
                if let Some(h) = sel {
                    let before_len = self.engine.targets().len();
                    match self.engine.add_target_from_hwnd(h) {
                        Ok(idx) => {
                            let added_new = self.engine.targets().len() > before_len;
                            let bound_now = self.engine.targets().iter().find(|c| c.index == idx).map(|c| c.bound).unwrap_or(false);
                            self.view = View::Main;
                            self.filter = 0;
                            if !added_new {
                                // 已在列表中的卡可能被搜索词/筛选隐藏，重置以便用户看到定位结果
                                self.search_text.clear();
                                self.search_open = false;
                            }
                            self.selected = Some(idx);
                            self.expanded = Some(idx);
                            self.expand_dirty = true;
                            self.set_notice(match (added_new, bound_now) {
                                (true, true) => "已添加并绑定目标窗口".to_string(),
                                (true, false) => "已添加到列表（暂未找到匹配窗口，将自动重试）".to_string(),
                                (false, true) => "该目标已在列表中，已确认连接并定位".to_string(),
                                (false, false) => "该目标已在列表中（暂未连接，将继续自动重试）".to_string(),
                            });
                        }
                        Err(e) => self.set_notice(e),
                    }
                }
            }
            window::invalidate_rect(self.hwnd);
        }
    }

    // ── 在线更新 ──

    fn start_update_check(&mut self) {
        if self.downloading || self.checking_update {
            return;
        }
        self.checking_update = true;
        self.update_progress = "正在检查最新版本…".to_string();
        self.set_notice("正在后台检查更新…".into());
        let mh = hwnd_val(self.hwnd);
        std::thread::spawn(move || {
            let res = update::check_manifest();
            if let Ok(mut q) = update_queue().lock() {
                q.push(UpdateMsg::Checked(res));
            }
            let _ = unsafe { PostMessageW(hwnd_from_val(mh), WM_APP_NUI_UPDATE, WPARAM(0), LPARAM(0)) };
        });
    }

    fn start_update_download(&mut self) {
        let Some(info) = self.release.clone() else { return };
        self.downloading = true;
        self.update_progress = "准备下载安装包…".to_string();
        window::invalidate_rect(self.hwnd);
        let mh = hwnd_val(self.hwnd);
        let staging_dir = self.scope.update_staging_dir();
        std::thread::spawn(move || {
            let res = update::download_and_stage(&info, None, |s| {
                if let Ok(mut q) = update_queue().lock() {
                    q.push(UpdateMsg::Progress(s.to_string()));
                }
                let _ = unsafe { PostMessageW(hwnd_from_val(mh), WM_APP_NUI_UPDATE, WPARAM(0), LPARAM(0)) };
            }, staging_dir);
            if let Ok(mut q) = update_queue().lock() {
                q.push(UpdateMsg::Staged(res));
            }
            let _ = unsafe { PostMessageW(hwnd_from_val(mh), WM_APP_NUI_UPDATE, WPARAM(0), LPARAM(0)) };
        });
    }

    fn handle_update_msgs(&mut self) {
        let msgs: Vec<UpdateMsg> = update_queue().lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for m in msgs {
            match m {
                UpdateMsg::Checked(res) => {
                    self.checking_update = false;
                    match res {
                    Ok(info) => {
                        if update::is_newer(&info.version, env!("CARGO_PKG_VERSION")) {
                            let v = info.version.clone();
                            self.release = Some(info);
                            self.update_progress = format!("发现新版本 v{}，点击下方「下载并安装」", v);
                        } else {
                            self.release = None;
                            self.update_progress = format!("当前已是最新版本 v{}", env!("CARGO_PKG_VERSION"));
                        }
                    }
                    Err(e) => {
                        self.release = None;
                        self.update_progress = format!("检查更新失败：{}", e);
                    }
                }
                },
                UpdateMsg::Progress(text) => {
                    self.update_progress = text;
                }
                UpdateMsg::Staged(res) => {
                    self.downloading = false;
                    match res {
                        Ok(staged) => {
                            let ver = self.release.as_ref().map(|r| r.version.clone()).unwrap_or_default();
                            let scope = self.scope.clone();
                            match update::write_apply_script(
                                &staged,
                                &ver,
                                scope.update_root(),
                                scope.update_mutex_name(),
                            )
                            .and_then(|s| update::launch_apply_script(&s))
                            {
                                Ok(()) => {
                                    log("native_ui: update staged, quitting normally for restore");
                                    self.quit_now(); // 内部 engine.shutdown() 先还原全部目标
                                    return;
                                }
                                Err(e) => self.update_progress = format!("准备安装失败：{}", e),
                            }
                        }
                        Err(e) => self.update_progress = format!("下载失败：{}", e),
                    }
                }
            }
        }
        window::invalidate_rect(self.hwnd);
    }

    // ── 消息分发 ──

    pub fn handle_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                if wparam.0 != 0 {
                    return LRESULT(0);
                }
                return window::def_window_proc(hwnd, msg, wparam, lparam);
            }
            WM_NCHITTEST => {
                let r = self.nc_hit_test(lparam);
                if r != 0 {
                    return LRESULT(r);
                }
                return window::def_window_proc(hwnd, msg, wparam, lparam);
            }
            WM_GETMINMAXINFO => {
                let mut mi = MONITORINFO { cbSize: core::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                unsafe {
                    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let _ = GetMonitorInfoW(mon, &mut mi);
                }
                let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let dpi = window::get_dpi_for_window(hwnd).max(96);
                mmi.ptMinTrackSize.x = (MIN_W_DIP as f32 * dpi as f32 / 96.0).round() as i32;
                mmi.ptMinTrackSize.y = (MIN_H_DIP as f32 * dpi as f32 / 96.0).round() as i32;
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                if lparam.0 != 0 {
                    let r = unsafe { &*(lparam.0 as *const windows::Win32::Foundation::RECT) };
                    let _ = window::set_window_pos(hwnd, NULL_HWND, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                window::invalidate_rect(hwnd);
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut cr = windows::Win32::Foundation::RECT::default();
                unsafe { let _ = GetClientRect(hwnd, &mut cr); };
                let w = (cr.right - cr.left).max(1);
                let h = (cr.bottom - cr.top).max(1);
                let dpi = window::get_dpi_for_window(hwnd).max(96);
                if self.render.resize_surface(w, h, dpi) {
                    // 渲染目标重建后旧缩略图位图已失效，需清空并重新抓图
                    self.thumbs.clear();
                    self.engine.request_snapshots();
                }
                self.draw();
                if self.caret_active {
                    unsafe { let _ = HideCaret(hwnd); }
                }
                self.render.present(hwnd);
                if self.caret_active {
                    unsafe { let _ = ShowCaret(hwnd); }
                }
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCLBUTTONDOWN => {
                let code = wparam.0 as u32;
                if (HTLEFT..=HTBOTTOMRIGHT).contains(&code) {
                    // WS_POPUP 无原生 WS_THICKFRAME 模态缩放，自行接管边缘拖拽缩放
                    let mut wr = windows::Win32::Foundation::RECT::default();
                    let mut cp = windows::Win32::Foundation::POINT::default();
                    unsafe {
                        let _ = GetWindowRect(hwnd, &mut wr);
                        let _ = GetCursorPos(&mut cp);
                    }
                    self.resize_ht = code;
                    self.resize_origin = (cp.x, cp.y, wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top);
                    unsafe { let _ = SetCapture(hwnd); };
                    return LRESULT(0);
                }
                return window::def_window_proc(hwnd, msg, wparam, lparam);
            }
            WM_SETCURSOR => {
                if self.resize_ht != 0 {
                    return LRESULT(1); // 拖拽缩放期间保持当前光标，不被系统改写
                }
                let ht = (lparam.0 & 0xFFFF) as u32;
                self.apply_cursor_for_ht(ht);
                return LRESULT(1);
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                if self.resize_ht != 0 {
                    let mut cp = windows::Win32::Foundation::POINT::default();
                    unsafe { let _ = GetCursorPos(&mut cp); };
                    let (sx, sy, ox, oy, ow, oh) = self.resize_origin;
                    let dx = cp.x - sx;
                    let dy = cp.y - sy;
                    let dpi = window::get_dpi_for_window(hwnd).max(96);
                    let min_w = (MIN_W_DIP as f32 * dpi as f32 / 96.0).round() as i32;
                    let min_h = (MIN_H_DIP as f32 * dpi as f32 / 96.0).round() as i32;
                    let mut nx = ox;
                    let mut ny = oy;
                    let mut nw = ow;
                    let mut nh = oh;
                    match self.resize_ht {
                        HTLEFT | HTTOPLEFT | HTBOTTOMLEFT => {
                            let nl = (ox + dx).min(ox + ow - min_w);
                            nx = nl;
                            nw = ox + ow - nl;
                        }
                        HTRIGHT | HTTOPRIGHT | HTBOTTOMRIGHT => {
                            nw = (ow + dx).max(min_w);
                        }
                        _ => {}
                    }
                    match self.resize_ht {
                        HTTOP | HTTOPLEFT | HTTOPRIGHT => {
                            let nt = (oy + dy).min(oy + oh - min_h);
                            ny = nt;
                            nh = oy + oh - nt;
                        }
                        HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT => {
                            nh = (oh + dy).max(min_h);
                        }
                        _ => {}
                    }
                    let _ = window::set_window_pos(hwnd, NULL_HWND, nx, ny, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE);
                    window::invalidate_rect(hwnd);
                    return LRESULT(0);
                }
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe { let _ = TrackMouseEvent(&mut tme); }
                // WM_MOUSEMOVE 不走 DefWindowProc，非拖拽移动时必须自行把光标切回箭头/对应边框光标
                let mut cr = windows::Win32::Foundation::RECT::default();
                unsafe { let _ = GetClientRect(hwnd, &mut cr); };
                let dpi = window::get_dpi_for_window(hwnd).max(96);
                let cw = (cr.right - cr.left).max(1);
                let ch = (cr.bottom - cr.top).max(1);
                let ht = border_hit_ht(x, y, cw, ch, dpi).unwrap_or(HTCLIENT);
                self.apply_cursor_for_ht(ht);
                let changed = self.hover_pos != (x, y);
                self.hover_pos = (x, y);
                if let Some((kind, tr)) = self.active_slider {
                    self.apply_slider(kind, &tr, x);
                } else if changed {
                    window::invalidate_rect(hwnd);
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                if self.hover_pos != (-1, -1) {
                    self.hover_pos = (-1, -1);
                    window::invalidate_rect(hwnd);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                unsafe { let _ = SetFocus(hwnd); };
                // 点击文本输入框内部（非别名框按钮区域）移动光标位置
                let found = self.hits.iter().rev().find(|h| h.rect.contains(x, y)).cloned();
                match found {
                    Some(h) => match h.kind {
                        HitKind::Slider(kind) => {
                            self.commit_edit();
                            self.active_slider = Some((kind, h.rect));
                            let _ = unsafe { SetCapture(hwnd) };
                            self.apply_slider(kind, &h.rect, x);
                        }
                        HitKind::Button(act) => {
                            self.execute(act);
                        }
                    },
                    None => self.commit_edit(),
                }
                window::invalidate_rect(hwnd);
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP => {
                if self.resize_ht != 0 {
                    self.resize_ht = 0;
                    unsafe { let _ = ReleaseCapture(); };
                    // 释放鼠标捕获后系统立即查询光标前，先把残留尺寸光标恢复为箭头
                    self.apply_cursor_for_ht(HTCLIENT);
                    self.save_window_state();
                    self.engine.save_settings();
                } else if msg == WM_LBUTTONUP && self.active_slider.take().is_some() {
                    unsafe { let _ = ReleaseCapture(); };
                    self.engine.save_settings();
                }
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                if self.resize_ht != 0 {
                    self.resize_ht = 0;
                    self.apply_cursor_for_ht(HTCLIENT);
                    self.save_window_state();
                    self.engine.save_settings();
                }
                if self.active_slider.take().is_some() {
                    self.engine.save_settings();
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let step = -delta / 120 * self.render.px(42);
                match self.view {
                    View::Main => {
                        self.list_scroll = (self.list_scroll + step).clamp(0, self.list_max_scroll.max(0));
                    }
                    View::Settings => {
                        self.settings_scroll = (self.settings_scroll + step).clamp(0, self.settings_max_scroll.max(0));
                    }
                }
                window::invalidate_rect(self.hwnd);
                return LRESULT(0);
            }
            WM_CHAR | WM_IME_CHAR => {
                let ch = wparam.0 as u32;
                if ch == 8 || ch == 13 || ch == 27 {
                    return LRESULT(0);
                }
                if let Some(c) = char::from_u32(ch) {
                    if !c.is_control() {
                        self.insert_text(&c.to_string());
                    }
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                self.on_key_down(wparam);
                return LRESULT(0);
            }
            WM_KILLFOCUS => {
                if self.caret_active {
                    unsafe { let _ = HideCaret(self.hwnd); }
                }
                return LRESULT(0);
            }
            WM_SETFOCUS => {
                if self.edit_focus.is_some() && self.caret_active {
                    unsafe { let _ = ShowCaret(self.hwnd); }
                    self.update_caret_pos();
                }
                return LRESULT(0);
            }
            WM_SIZE | WM_EXITSIZEMOVE => {
                if msg == WM_EXITSIZEMOVE {
                    self.save_window_state();
                    self.engine.save_settings();
                } else if self.region_round_fallback && wparam.0 != 1 {
                    // wparam != SIZE_MINIMIZED(1)：Win10 圆角回退区域随新窗口尺寸重算
                    self.apply_fallback_region(hwnd);
                }
                window::invalidate_rect(self.hwnd);
                return LRESULT(0);
            }
            WM_SYSCOMMAND if (wparam.0 as u32 & 0xFFF0) == SC_CLOSE => {
                // 用户主动 Alt+F4 / 系统菜单关闭：尊重 minimize_to_tray 偏好（自绘最小化按钮走 Action::HidePanel）
                self.request_close();
                return LRESULT(0);
            }
            WM_CLOSE => {
                // 外部终止请求（普通 taskkill、任务管理器对可见窗口、重启管理器补发）：完整还原目标状态后退出，
                // 绝不能只隐藏到托盘而让对方超时后 TerminateProcess 强杀导致 LWA 残留。
                self.quit_now();
                return LRESULT(0);
            }
            WM_QUERYENDSESSION => {
                // 官方契约：立即返回 TRUE，不阻塞关机；实际清理延后到 WM_ENDSESSION
                return LRESULT(1);
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    self.quit_now();
                }
                return LRESULT(0);
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_PICKER => self.picker_tick(),
                    TIMER_IDLE_POLL => {
                        self.drain_queues();
                        if self.notice.as_ref().map(|(_, t)| t.elapsed() > Duration::from_millis(4200)).unwrap_or(false) {
                            self.notice = None;
                            window::invalidate_rect(hwnd);
                        }
                        if UI_DIRTY.load(Ordering::Relaxed) {
                            self.drain_queues();
                            window::invalidate_rect(hwnd);
                        }
                    }
                    TIMER_REFRESH_ANIM => {
                        let done = self
                            .last_refresh_at
                            .map(|t| t.elapsed() >= Duration::from_millis(REFRESH_SPIN_MS))
                            .unwrap_or(true);
                        if done {
                            window::kill_timer(hwnd, TIMER_REFRESH_ANIM);
                        }
                        window::invalidate_rect(hwnd);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_HOTKEY => {
                if wparam.0 as i32 == HOTKEY_GLOBAL {
                    self.execute(Action::ToggleGlobal);
                }
                return LRESULT(0);
            }
            WM_APP_NUI_EVENT => {
                self.drain_queues();
                window::invalidate_rect(self.hwnd);
                return LRESULT(0);
            }
            WM_APP_NUI_UPDATE => {
                self.handle_update_msgs();
                return LRESULT(0);
            }
            WM_APP_NUI_SHOW => {
                self.show_main();
                return LRESULT(0);
            }
            m if m == picker::WM_APP_PICKER_EVENT => {
                self.picker_tick();
                return LRESULT(0);
            }
            m if m == TRAY_CALLBACK_MSG => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    self.toggle_window();
                } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                    PENDING_MODAL.with(|c| c.set(Some(ModalAction::TrayMenu)));
                }
                return LRESULT(0);
            }
            _ => {}
        }
        window::def_window_proc(hwnd, msg, wparam, lparam)
    }

    fn nc_hit_test(&self, lparam: LPARAM) -> isize {
        let mut wr = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_err() {
            return 0;
        }
        let sx = (lparam.0 & 0xFFFF) as i16 as i32;
        let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        let lx = sx - wr.left;
        let ly = sy - wr.top;
        let w = wr.right - wr.left;
        let h = wr.bottom - wr.top;
        let dpi = window::get_dpi_for_window(self.hwnd).max(96);
        let b = ((6.0 * dpi as f32 / 96.0).round() as i32).max(4);
        if let Some(ht) = border_hit_ht(lx, ly, w, h, dpi) {
            return ht as isize;
        }
        let hh = (HEADER_H_DIP as f32 * dpi as f32 / 96.0).round() as i32;
        if ly >= b && ly < hh {
            for hit in &self.hits {
                if hit.rect.contains(lx, ly) {
                    return HTCLIENT as isize;
                }
            }
            return HTCAPTION as isize;
        }
        HTCLIENT as isize
    }

    pub fn target_cards(&self) -> Vec<TargetCard> {
        self.engine.targets()
    }
}

pub unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win32::ffi_guard(|| {
        let Some(_guard) = crate::win32::enter_callback() else {
            // 同步 SendMessage / 模态循环重入：不构造第二个 &mut NativeApp，
            // 仅标记脏并交给默认过程；外层返回后由 TIMER_IDLE_POLL 收敛
            UI_DIRTY.store(true, Ordering::Relaxed);
            return window::def_window_proc(hwnd, msg, wparam, lparam);
        };
        APP_PTR.with(|cell| {
            let p = cell.get();
            if p.is_null() {
                window::def_window_proc(hwnd, msg, wparam, lparam)
            } else {
                (&mut *p).handle_message(hwnd, msg, wparam, lparam)
            }
        })
    })
}

#[cfg(test)]
mod cursor_mapping_tests {
    use super::*;

    #[test]
    fn interior_and_caption_map_to_arrow_and_border_to_size_cursors() {
        assert!(cursor_id_for_ht(HTCLIENT).0 == IDC_ARROW.0);
        assert!(cursor_id_for_ht(HTCAPTION).0 == IDC_ARROW.0);
        assert!(cursor_id_for_ht(HTLEFT).0 == IDC_SIZEWE.0);
        assert!(cursor_id_for_ht(HTRIGHT).0 == IDC_SIZEWE.0);
        assert!(cursor_id_for_ht(HTTOP).0 == IDC_SIZENS.0);
        assert!(cursor_id_for_ht(HTBOTTOMRIGHT).0 != IDC_ARROW.0);
    }

    #[test]
    fn border_hit_shared_threshold_keeps_inside_arrow() {
        // 360x600 默认窗口，96 DPI 下 6px 边框：中心与靠近边缘内侧均不得误判为边框
        assert_eq!(border_hit_ht(180, 300, 360, 600, 96), None);
        assert_eq!(border_hit_ht(6, 300, 360, 600, 96), None);
        assert_eq!(border_hit_ht(5, 300, 360, 600, 96), Some(HTLEFT));
        assert_eq!(border_hit_ht(354, 300, 360, 600, 96), Some(HTRIGHT));
        assert_eq!(border_hit_ht(0, 0, 360, 600, 96), Some(HTTOPLEFT));
    }

    #[test]
    fn default_panel_size_is_360x600_dip_and_fits_toolbar() {
        assert_eq!(PANEL_W_DIP, 360);
        assert_eq!(DEF_H_DIP, 600);
        assert_eq!(MIN_W_DIP, 360);
        assert!(DEF_H_DIP >= MIN_H_DIP);
        // 默认 360 宽度下右侧 92 DIP 刷新按钮 + 左右 14 DIP 边距后，主拾取按钮宽 232 DIP
        let r_ref_w = 92;
        let r_pick_w = PANEL_W_DIP - 14 - (r_ref_w + 8 + 14);
        assert!(r_pick_w >= 220, "pick button width too small: {r_pick_w}");
    }
}
