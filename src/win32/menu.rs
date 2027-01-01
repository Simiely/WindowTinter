use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::to_wide;

pub const MF_STRING_VAL: MENU_ITEM_FLAGS = MENU_ITEM_FLAGS(0x0000);
pub const MF_SEPARATOR_VAL: MENU_ITEM_FLAGS = MF_SEPARATOR;
pub const TPM_RETURNCMD_VAL: TRACK_POPUP_MENU_FLAGS = TPM_RETURNCMD;
pub const TPM_NONOTIFY_VAL: TRACK_POPUP_MENU_FLAGS = TRACK_POPUP_MENU_FLAGS(0x0080);
pub const TPM_LEFTBUTTON_VAL: TRACK_POPUP_MENU_FLAGS = TRACK_POPUP_MENU_FLAGS(0x0000);
pub const TPM_RIGHTBUTTON_VAL: TRACK_POPUP_MENU_FLAGS = TRACK_POPUP_MENU_FLAGS(0x0002);

pub const TRAY_CALLBACK_MSG: u32 = 0x0400 + 16;

pub struct TrayIcon {
    data: NOTIFYICONDATAW,
    icon: HICON,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, tip: &str) -> Option<Self> {
        let h_instance = super::window::get_module_handle();
        let icon = load_app_icon(h_instance);
        let mut data = NOTIFYICONDATAW {
            cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK_MSG,
            hIcon: icon,
            ..Default::default()
        };
        set_fixed_tip(&mut data.szTip, tip);
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return None;
        }
        Some(Self { data, icon })
    }

    pub fn set_tip(&mut self, tip: &str) {
        set_fixed_tip(&mut self.data.szTip, tip);
        self.data.uFlags = NIF_TIP;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) };
    }

    pub fn show_balloon(&mut self, title: &str, body: &str) {
        set_fixed_tip(&mut self.data.szInfoTitle, title);
        set_fixed_tip(&mut self.data.szInfo, body);
        self.data.dwInfoFlags = NIIF_INFO;
        self.data.uFlags = NIF_INFO;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) };
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.data.uFlags = NOTIFY_ICON_DATA_FLAGS(0);
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) };
        if !self.icon.0.is_null() {
            let _ = unsafe { DestroyIcon(self.icon) };
        }
    }
}

fn set_fixed_tip(dst: &mut [u16], s: &str) {
    let w = to_wide(s);
    let n = (w.len() - 1).min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&w[..n]);
    dst[n] = 0;
}

fn load_app_icon(h_instance: windows::Win32::Foundation::HINSTANCE) -> HICON {
    let res = unsafe { LoadIconW(h_instance, windows::core::PCWSTR(1 as *const u16)) };
    if let Ok(icon) = res {
        return icon;
    }
    unsafe {
        LoadIconW(
            windows::Win32::Foundation::HINSTANCE::default(),
            windows::core::PCWSTR(IDI_APPLICATION.0 as *const u16),
        )
        .unwrap_or_default()
    }
}

pub struct PopupMenu {
    menu: HMENU,
}

impl PopupMenu {
    pub fn new() -> Self {
        Self {
            menu: unsafe { CreatePopupMenu().unwrap_or_default() },
        }
    }
    pub fn item(&self, id: u32, text: &str) {
        let w = to_wide(text);
        let _ = unsafe {
            AppendMenuW(
                self.menu,
                MF_STRING_VAL,
                id as usize,
                windows::core::PCWSTR(w.as_ptr()),
            )
        };
    }
    pub fn separator(&self) {
        let _ = unsafe { AppendMenuW(self.menu, MF_SEPARATOR_VAL, 0, windows::core::PCWSTR::null()) };
    }
    pub fn track(&self, hwnd: HWND, x: i32, y: i32) -> u32 {
        unsafe {
            TrackPopupMenu(
                self.menu,
                TPM_RETURNCMD_VAL | TPM_NONOTIFY_VAL | TPM_LEFTBUTTON_VAL | TPM_RIGHTBUTTON_VAL,
                x,
                y,
                0,
                hwnd,
                None,
            )
            .0 as u32
        }
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        if !self.menu.0.is_null() {
            let _ = unsafe { DestroyMenu(self.menu) };
        }
    }
}

pub fn set_foreground_window(h: HWND) {
    let _ = unsafe { SetForegroundWindow(h) };
}
