use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromWindow, RedrawWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::*;
pub use windows::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;

use super::{from_wide_ptr, to_wide, NULL_HWND};

pub const WS_EX_LAYERED_VALUE: isize = 0x0008_0000;
pub const WS_EX_TOPMOST_VALUE: isize = 0x0000_0008;
pub const WS_EX_TRANSPARENT_VALUE: isize = 0x0000_0020;
pub const WS_EX_TOOLWINDOW_VALUE: isize = 0x0000_0080;
pub const WS_POPUP_VALUE: WINDOW_STYLE = WINDOW_STYLE(0x8000_0000);
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const SM_CXSIZEFRAME: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(32);
pub const SM_CYSIZEFRAME: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(33);
pub const SM_CXPADDEDBORDER: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(92);
pub const SM_CXVIRTUALSCREEN: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(78);
pub const SM_CYVIRTUALSCREEN: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(79);
pub const SM_XVIRTUALSCREEN: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(76);
pub const SM_YVIRTUALSCREEN: SYSTEM_METRICS_INDEX = SYSTEM_METRICS_INDEX(77);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn valid(&self) -> bool {
        self.width() > 0 && self.height() > 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
    pub fn from_win(r: windows::Win32::Foundation::RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
    pub fn to_win(&self) -> windows::Win32::Foundation::RECT {
        windows::Win32::Foundation::RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

pub fn get_window_rect(h: HWND) -> Option<Rect> {
    let mut r = windows::Win32::Foundation::RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_ok() {
        Some(Rect::from_win(r))
    } else {
        None
    }
}

pub fn get_window_ex_style(h: HWND) -> isize {
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) }
}

pub fn set_window_ex_style(h: HWND, ex: isize) -> bool {
    unsafe { SetWindowLongPtrW(h, GWL_EXSTYLE, ex) != 0 }
}

pub fn get_window_text(h: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(h) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 2];
    let n = unsafe { GetWindowTextW(h, &mut buf[..len as usize + 1]) };
    if n <= 0 {
        return String::new();
    }
    unsafe { from_wide_ptr(buf.as_ptr(), n as usize) }
}

pub fn get_window_class(h: HWND) -> String {
    let mut buf = vec![0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    unsafe { from_wide_ptr(buf.as_ptr(), n as usize) }
}

pub fn get_window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

pub fn is_window_visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h).as_bool() }
}

pub fn is_iconic(h: HWND) -> bool {
    unsafe { IsIconic(h).as_bool() }
}

pub fn get_foreground_window() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn get_window_prev(h: HWND) -> HWND {
    unsafe { GetWindow(h, GW_HWNDPREV).unwrap_or(NULL_HWND) }
}

pub fn get_ancestor_root(h: HWND) -> HWND {
    unsafe { GetAncestor(h, GA_ROOT) }
}

pub fn window_from_point(x: i32, y: i32) -> HWND {
    unsafe { WindowFromPoint(windows::Win32::Foundation::POINT { x, y }) }
}

pub fn get_cursor_pos() -> Option<(i32, i32)> {
    let mut pt = windows::Win32::Foundation::POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

pub fn set_window_pos(
    h: HWND,
    insert_after: HWND,
    x: i32,
    y: i32,
    w: i32,
    hgt: i32,
    flags: SET_WINDOW_POS_FLAGS,
) -> bool {
    unsafe { SetWindowPos(h, insert_after, x, y, w, hgt, flags) }.is_ok()
}

pub fn invalidate_rect(h: HWND) -> bool {
    unsafe { InvalidateRect(h, None, true) }.as_bool()
}

pub fn redraw_window(h: HWND) -> bool {
    unsafe {
        RedrawWindow(
            h,
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        )
    }
    .as_bool()
}

pub fn enum_windows<F: FnMut(HWND) -> bool>(mut f: F) {
    unsafe extern "system" fn callback(
        h: HWND,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::BOOL {
        crate::win32::ffi_guard(|| {
            let f = &mut *(lparam.0 as *mut &mut dyn FnMut(HWND) -> bool);
            windows::Win32::Foundation::BOOL(f(h) as i32)
        })
    }
    let mut cb: &mut dyn FnMut(HWND) -> bool = &mut f;
    let _ = unsafe {
        EnumWindows(
            Some(callback),
            LPARAM(&mut cb as *mut &mut dyn FnMut(HWND) -> bool as isize),
        )
    };
}

/// 枚举指定进程的可接受顶层窗口（可见、非最小化、尺寸 >= 100）
pub fn enum_acceptable_windows<F: FnMut(HWND, &Rect, &str)>(proc: &str, exclude: &[HWND], mut f: F) {
    enum_windows(|h| {
        if exclude.contains(&h) || !is_window_visible(h) || is_iconic(h) {
            return true;
        }
        let Some(r) = get_window_rect(h) else {
            return true;
        };
        if r.width() < 100 || r.height() < 100 {
            return true;
        }
        let pid = get_window_pid(h);
        if pid == 0 {
            return true;
        }
        let image = crate::win32::process::get_process_image_name(pid);
        if image.as_deref() != Some(proc) {
            return true;
        }
        f(h, &r, &get_window_class(h));
        true
    });
}

pub fn get_dpi_for_window(h: HWND) -> u32 {
    unsafe { GetDpiForWindow(h) }
}

pub fn work_area_dip(h: HWND) -> Rect {
    let dpi = get_dpi_for_window(h).max(96);
    let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
        let r = Rect::from_win(mi.rcWork);
        Rect {
            left: ((r.left as f64) * 96.0 / dpi as f64).round() as i32,
            top: ((r.top as f64) * 96.0 / dpi as f64).round() as i32,
            right: ((r.right as f64) * 96.0 / dpi as f64).round() as i32,
            bottom: ((r.bottom as f64) * 96.0 / dpi as f64).round() as i32,
        }
    } else {
        Rect::default()
    }
}

pub fn virtual_screen_dip(h: HWND) -> Rect {
    let dpi = get_dpi_for_window(h).max(96);
    let w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let hgt = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    Rect {
        left: ((x as f64) * 96.0 / dpi as f64).round() as i32,
        top: ((y as f64) * 96.0 / dpi as f64).round() as i32,
        right: (((x + w) as f64) * 96.0 / dpi as f64).round() as i32,
        bottom: (((y + hgt) as f64) * 96.0 / dpi as f64).round() as i32,
    }
}

pub fn maximized_border(h: HWND) -> (i32, i32, i32) {
    let dpi = get_dpi_for_window(h).max(96);
    let frame_x = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) };
    let frame_y = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) };
    let pad = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    (frame_x + pad, frame_y + pad, pad)
}

pub fn register_class(
    class_name: &str,
    wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    h_instance: HINSTANCE,
) -> bool {
    let name = to_wide(class_name);
    let wc = WNDCLASSW {
        style: WNDCLASS_STYLES::default(),
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: h_instance,
        hIcon: HICON::default(),
        // 类光标必须是有效默认箭头，不能为 NULL（否则 DefWindow 在客户区设置空光标导致旧光标残留）
        hCursor: unsafe {
            windows::Win32::UI::WindowsAndMessaging::LoadCursorW(
                HINSTANCE::default(),
                windows::Win32::UI::WindowsAndMessaging::IDC_ARROW,
            )
            .unwrap_or_default()
        },
        hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH::default(),
        lpszMenuName: windows::core::PCWSTR::null(),
        lpszClassName: windows::core::PCWSTR(name.as_ptr()),
    };
    unsafe { RegisterClassW(&wc) != 0 }
}

pub fn create_window(
    ex_style: WINDOW_EX_STYLE,
    class_name: &str,
    title: &str,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    h_instance: HINSTANCE,
) -> HWND {
    let cls = to_wide(class_name);
    let ttl = to_wide(title);
    unsafe {
        CreateWindowExW(
            ex_style,
            windows::core::PCWSTR(cls.as_ptr()),
            windows::core::PCWSTR(ttl.as_ptr()),
            style,
            x,
            y,
            w,
            h,
            NULL_HWND,
            None,
            h_instance,
            None,
        )
        .unwrap_or(NULL_HWND)
    }
}

pub fn destroy_window(h: HWND) {
    if h.0.is_null() {
        return;
    }
    let _ = unsafe { DestroyWindow(h) };
}

pub fn def_window_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, msg, wparam, lparam) }
}

pub fn get_module_handle() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }.map(|m| HINSTANCE(m.0)).unwrap_or_default()
}

pub fn set_per_monitor_v2() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn set_window_theme_dark(h: HWND) {
    crate::win32::theme::set_window_theme_dark(h);
}

pub fn set_timer(h: HWND, id: usize, ms: u32) {
    let _ = unsafe { SetTimer(h, id, ms, None) };
}

pub fn kill_timer(h: HWND, id: usize) {
    let _ = unsafe { KillTimer(h, id) };
}

pub fn show_window(h: HWND, cmd: SHOW_WINDOW_CMD) {
    let _ = unsafe { ShowWindow(h, cmd) };
}

pub fn is_window_visible_pub(h: HWND) -> bool {
    is_window_visible(h)
}

/// 本进程创建的窗口（面板、黑底板、宿主消息窗、拾取遮罩等，含未来新增窗口）的权威判据
pub fn is_own_process_window(h: HWND) -> bool {
    if h == NULL_HWND || !super::is_window(h) {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid != 0 && pid == unsafe { windows::Win32::System::Threading::GetCurrentProcessId() }
}

/// 暗幕自有窗口类前缀（用于跨同名进程场景的兜底过滤；本进程窗口请优先用 is_own_process_window）
pub fn is_internal_class(cls: &str) -> bool {
    cls.starts_with("WindowTinter.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_process_window_and_class_prefix() {
        unsafe extern "system" fn tproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            def_window_proc(h, m, w, l)
        }
        let hinst = get_module_handle();
        assert!(register_class("WindowTinter.OwnTestClass", tproc, hinst));
        let h = create_window(WINDOW_EX_STYLE(0), "WindowTinter.OwnTestClass", "t", WS_POPUP, 0, 0, 10, 10, hinst);
        assert_ne!(h, NULL_HWND);
        assert!(is_own_process_window(h));
        assert!(is_internal_class("WindowTinter.OwnTestClass"));
        assert!(!is_internal_class("Notepad"));
        unsafe { let _ = DestroyWindow(h); };
        assert!(!is_own_process_window(h));
    }
}
