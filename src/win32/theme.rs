use windows::Win32::Foundation::HWND;

/// uxtheme 未公开序号导出：进程级深色模式（决定 Win32 原生托盘菜单是否跟随系统深色）
/// 必须在任何窗口创建前调用
pub fn enable_dark_menus() {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn() -> i32;
    unsafe {
        if let Ok(h) = windows::Win32::System::LibraryLoader::GetModuleHandleW(
            windows::core::w!("uxtheme.dll"),
        ) {
            if let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(
                h,
                windows::core::PCSTR(135usize as *const u8),
            ) {
                let f: SetPreferredAppMode = core::mem::transmute(f);
                f(2); // AllowDark
            }
            if let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(
                h,
                windows::core::PCSTR(136usize as *const u8),
            ) {
                let f: FlushMenuThemes = core::mem::transmute(f);
                f();
            }
        }
    }
}

pub fn set_window_theme_dark(h: HWND) {
    unsafe {
        if let Ok(hmod) = windows::Win32::System::LibraryLoader::GetModuleHandleW(
            windows::core::w!("uxtheme.dll"),
        ) {
            if let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(
                hmod,
                windows::core::PCSTR(133usize as *const u8),
            ) {
                let f: unsafe extern "system" fn(HWND, windows::core::PCWSTR, windows::core::PCWSTR) -> i32 =
                    core::mem::transmute(f);
                f(h, windows::core::w!("DarkMode_Explorer"), windows::core::PCWSTR::null());
            }
        }
    }
}
