use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;

use super::window::Rect;

pub const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
pub const DWMWA_CLOAKED: u32 = 14;
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

pub fn try_is_cloaked(h: HWND) -> Option<bool> {
    let mut v = 0u32;
    let r = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(DWMWA_CLOAKED as i32),
            &mut v as *mut u32 as *mut core::ffi::c_void,
            4u32,
        )
    };
    if r.is_ok() {
        Some(v != 0)
    } else {
        None
    }
}

pub fn is_cloaked(h: HWND) -> bool {
    try_is_cloaked(h).unwrap_or(false)
}

pub fn get_visible_window_rect(h: HWND) -> Rect {
    let mut r = windows::Win32::Foundation::RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(DWMWA_EXTENDED_FRAME_BOUNDS as i32),
            &mut r as *mut _ as *mut core::ffi::c_void,
            core::mem::size_of::<windows::Win32::Foundation::RECT>() as u32,
        )
    }
    .is_ok();
    if ok {
        Rect::from_win(r)
    } else {
        super::window::get_window_rect(h).unwrap_or_default()
    }
}

pub fn set_dark_titlebar(h: HWND, dark: bool) {
    let v = if dark { 1u32 } else { 0u32 };
    let _ = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(DWMWA_USE_IMMERSIVE_DARK_MODE as i32),
            &v as *const u32 as *const core::ffi::c_void,
            4u32,
        )
    };
}

pub fn set_square_corners(h: HWND) {
    let pref = 1u32; // DWMWCP_DONOTROUND
    let _ = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(33i32),
            &pref as *const u32 as *const core::ffi::c_void,
            4u32,
        )
    };
}

pub fn apply_panel_corners(h: HWND) -> bool {
    let v = 2u32; // DWMWCP_ROUND
    let r = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(33i32),
            &v as *const u32 as *const core::ffi::c_void,
            4u32,
        )
    };
    let border_none = 0xFFFF_FFFEu32; // DWMWA_COLOR_NONE
    let _ = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(34i32),
            &border_none as *const u32 as *const core::ffi::c_void,
            4u32,
        )
    };
    r.is_ok()
}
