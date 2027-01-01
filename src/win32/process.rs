use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ACCESS_MASK, TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::from_wide_ptr;

const TOKEN_QUERY: TOKEN_ACCESS_MASK = TOKEN_ACCESS_MASK(0x0008);
const TOKEN_ELEVATION_CLASS: TOKEN_INFORMATION_CLASS = TOKEN_INFORMATION_CLASS(20);
const PROCESS_NAME_WIN32: PROCESS_NAME_FORMAT = PROCESS_NAME_FORMAT(0);

pub fn get_process_image_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let h: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let result = (|| {
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
        }
        .ok()?;
        if size == 0 {
            return None;
        }
        let full = unsafe { from_wide_ptr(buf.as_ptr(), size as usize) };
        let name = full.rsplit('\\').next()?;
        let name = name
            .strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".EXE"))
            .unwrap_or(name);
        Some(name.to_lowercase())
    })();
    let _ = unsafe { CloseHandle(h) };
    result
}

fn token_is_elevated(h: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(h, TOKEN_QUERY, &mut token) }.ok()?;
    let mut te = TOKEN_ELEVATION::default();
    let mut ret = 0u32;
    let r = unsafe {
        GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            Some(&mut te as *mut _ as *mut core::ffi::c_void),
            core::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    if r.is_ok() {
        Some(te.TokenIsElevated != 0)
    } else {
        None
    }
}

pub fn is_current_process_elevated() -> bool {
    let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, GetCurrentProcessId()) };
    match h {
        Ok(h) => {
            let v = token_is_elevated(h).unwrap_or(false);
            let _ = unsafe { CloseHandle(h) };
            v
        }
        Err(_) => false,
    }
}

pub fn is_target_elevated(hwnd: HWND) -> Option<bool> {
    let pid = super::window::get_window_pid(hwnd);
    if pid == 0 {
        return None;
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) }.ok()?;
    let v = token_is_elevated(h);
    let _ = unsafe { CloseHandle(h) };
    v
}

pub fn current_exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

