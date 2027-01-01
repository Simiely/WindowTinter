use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK, WINEVENTPROC};

pub const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
pub const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

pub const EVENT_OBJECT_DESTROY: u32 = 0x8001;
pub const EVENT_OBJECT_SHOW: u32 = 0x8002;
pub const EVENT_OBJECT_HIDE: u32 = 0x8003;
pub const EVENT_OBJECT_REORDER: u32 = 0x8004;
pub const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
pub const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
pub const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;

pub fn install_hook(callback: WINEVENTPROC) -> Option<HWINEVENTHOOK> {
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            callback,
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.0.is_null() {
        None
    } else {
        Some(hook)
    }
}

pub fn uninstall_hook(hook: HWINEVENTHOOK) {
    if !hook.0.is_null() {
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

pub fn is_bound_event(event: u32) -> bool {
    matches!(
        event,
        EVENT_OBJECT_LOCATIONCHANGE
            | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_REORDER
            | EVENT_OBJECT_DESTROY
            | EVENT_SYSTEM_MINIMIZESTART
            | EVENT_SYSTEM_MINIMIZEEND
    )
}

pub fn is_foreground_event(event: u32) -> bool {
    event == EVENT_SYSTEM_FOREGROUND
}

pub fn event_needs_handle_filter(event: u32) -> bool {
    is_bound_event(event)
}

pub fn window_of(_event: u32, hwnd: HWND) -> HWND {
    hwnd
}
