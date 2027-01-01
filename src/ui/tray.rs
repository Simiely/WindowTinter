use windows::Win32::Foundation::HWND;

use crate::win32::menu::{PopupMenu, TrayIcon, TRAY_CALLBACK_MSG};

pub const TRAY_ID_TOGGLE: u32 = 1001;
pub const TRAY_ID_PICK: u32 = 1002;
pub const TRAY_ID_UPDATE: u32 = 1003;
pub const TRAY_ID_ENABLE: u32 = 1004;
pub const TRAY_ID_EXIT: u32 = 1005;

pub struct Tray {
    icon: TrayIcon,
}

impl Tray {
    pub fn new(hwnd: HWND, tip: &str) -> Option<Self> {
        TrayIcon::new(hwnd, tip).map(|icon| Self { icon })
    }

    pub fn set_tip(&mut self, tip: &str) {
        self.icon.set_tip(tip);
    }

    pub fn show_balloon(&mut self, title: &str, body: &str) {
        self.icon.show_balloon(title, body);
    }

    /// 纯函数式弹出托盘菜单（不借用 NativeApp，避免 TrackPopupMenu 模态循环重入 WndProc）
    pub fn show_menu(hwnd: HWND, x: i32, y: i32, window_open: bool, enabled: bool) -> u32 {
        crate::win32::menu::set_foreground_window(hwnd);
        let menu = PopupMenu::new();
        menu.item(
            TRAY_ID_TOGGLE,
            if window_open { "最小化到托盘" } else { "显示主窗口" },
        );
        menu.item(TRAY_ID_PICK, "拾取目标窗口");
        menu.item(TRAY_ID_UPDATE, "检查更新…");
        menu.separator();
        menu.item(TRAY_ID_ENABLE, if enabled { "停用" } else { "启用" });
        menu.separator();
        menu.item(TRAY_ID_EXIT, "退出暗幕");
        // 先发一条空消息让菜单获得前台，避免首次点击被吞
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::WM_NULL,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            )
        };
        menu.track(hwnd, x, y)
    }
}

pub fn callback_message() -> u32 {
    TRAY_CALLBACK_MSG
}
