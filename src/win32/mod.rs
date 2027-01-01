//! Win32 FFI 边界：所有 unsafe 调用收敛在此目录，对外暴露 safe 函数。
pub mod dwm;
pub mod events;
pub mod gdip;
pub mod layered;
pub mod menu;
pub mod process;
pub mod theme;
pub mod window;

use std::cell::Cell;

use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};

use crate::app::diag::log;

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

thread_local! {
    /// 单线程回调独占守卫（等价于 RefCell 的 borrow flag）：
    /// 保证同一时刻最多一个回调持有 &mut 状态对象；模态消息循环造成的重入不会构造第二个 &mut（UB）。
    static CALLBACK_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

/// RAII 守卫：离开作用域（含 panic unwind）即释放独占权。
pub struct CallbackGuard;

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        CALLBACK_ACTIVE.with(|c| c.set(false));
    }
}

/// 进入有状态 Win32 回调；重入时返回 None，调用方必须延后处理且不得解引用 TLS 裸指针。
pub fn enter_callback() -> Option<CallbackGuard> {
    CALLBACK_ACTIVE.with(|c| {
        if c.replace(true) {
            None
        } else {
            Some(CallbackGuard)
        }
    })
}

/// 所有 extern "system" 回调的统一 panic 边界：捕获 unwind，避免跨 FFI 边界直接 abort。
/// panic 时返回 `R::default()`（Win32 回调对应 `LRESULT(0)` / `()` / `BOOL(0)`，均为安全值）。
pub fn ffi_guard<R: Default>(f: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(e) => {
            log(&format!("Win32 callback panicked, recovered: {:?}", e));
            R::default()
        }
    }
}

#[cfg(test)]
mod callback_guard_tests {
    use super::*;

    #[test]
    fn reentrant_callback_is_deferred_and_guard_released_on_unwind() {
        let g = enter_callback().expect("first enter succeeds");
        assert!(enter_callback().is_none(), "reentrant call must not receive a guard");
        drop(g);
        let panicked: LRESULT = ffi_guard(|| {
            let _g = enter_callback().expect("guard available after outer drop");
            panic!("simulated callback panic");
        });
        assert_eq!(panicked, LRESULT(0));
        // panic unwind 后守卫已释放，后续回调可正常进入
        let g2 = enter_callback().expect("guard released after panic");
        drop(g2);
    }

    #[test]
    fn send_message_reentrancy_is_deferred_and_replayed_without_panic() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, PostMessageW, SendMessageW, TranslateMessage, MSG,
            PM_REMOVE, WM_APP,
        };
        use crate::win32::window;

        const MSG_REENTER: u32 = WM_APP + 77;
        const MSG_DEFERRED: u32 = WM_APP + 78;
        static DEFERRED: AtomicUsize = AtomicUsize::new(0);
        static HANDLED: AtomicUsize = AtomicUsize::new(0);
        DEFERRED.store(0, Ordering::Relaxed);
        HANDLED.store(0, Ordering::Relaxed);

        unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            ffi_guard(|| {
                let Some(_g) = enter_callback() else {
                    // 重入分支：绝不构造第二个 &mut，回投无指针载荷的消息延后处理
                    DEFERRED.fetch_add(1, Ordering::Relaxed);
                    let _ = unsafe { PostMessageW(h, MSG_DEFERRED, w, l) };
                    return LRESULT(0);
                };
                match msg {
                    MSG_REENTER => {
                        let _ = unsafe { SendMessageW(h, MSG_REENTER, WPARAM(0), LPARAM(0)) };
                        HANDLED.fetch_add(1, Ordering::Relaxed);
                        LRESULT(0)
                    }
                    MSG_DEFERRED => {
                        HANDLED.fetch_add(1, Ordering::Relaxed);
                        LRESULT(0)
                    }
                    _ => window::def_window_proc(h, msg, w, l),
                }
            })
        }

        let hinst = window::get_module_handle();
        assert!(window::register_class("WindowTinter.ReentrancyTestClass", proc, hinst));
        let h = window::create_window(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            "WindowTinter.ReentrancyTestClass",
            "reentrancy",
            windows::Win32::UI::WindowsAndMessaging::WS_POPUP,
            0, 0, 10, 10, hinst,
        );
        assert_ne!(h, NULL_HWND);
        unsafe {
            let _ = SendMessageW(h, MSG_REENTER, WPARAM(0), LPARAM(0));
            for _ in 0..64 {
                if HANDLED.load(Ordering::Relaxed) >= 2 {
                    break;
                }
                let mut msg = MSG::default();
                if !PeekMessageW(&mut msg, h, 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
        }
        assert_eq!(DEFERRED.load(Ordering::Relaxed), 1, "reentrant message must be deferred once");
        assert_eq!(HANDLED.load(Ordering::Relaxed), 2, "outer and deferred messages both handled");
    }
}
