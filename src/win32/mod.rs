//! Win32 FFI 边界：所有 unsafe 调用收敛在此目录，对外暴露 safe 函数。
pub mod dwm;
pub mod events;
pub mod gdip;
pub mod layered;
pub mod menu;
pub mod process;
pub mod theme;
pub mod window;

use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};

pub const NULL_HWND: HWND = HWND(core::ptr::null_mut());

#[inline]
pub fn hwnd_val(h: HWND) -> isize {
    h.0 as isize
}

#[inline]
pub fn hwnd_from_val(v: isize) -> HWND {
    HWND(v as *mut core::ffi::c_void)
}

#[inline]
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

#[inline]
pub unsafe fn from_wide_ptr(p: *const u16, len: usize) -> String {
    if p.is_null() || len == 0 {
        return String::new();
    }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, len))
}

#[inline]
pub unsafe fn wide_str_len(p: *const u16) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    n
}

pub fn last_error() -> String {
    let code = unsafe { GetLastError() };
    format!("0x{:08X}", code.0)
}

pub fn is_window(h: HWND) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(h).as_bool() }
}

/// Win32 消息打包辅助
#[inline]
pub fn wp(v: usize) -> WPARAM {
    WPARAM(v)
}

#[inline]
pub fn lp(v: isize) -> LPARAM {
    LPARAM(v)
}

#[inline]
pub fn lres(v: isize) -> LRESULT {
    LRESULT(v)
}
