//! P-04 根因回归：准星拾取器不得选中本进程任何窗口（黑底板/面板/辅助窗），跨进程正常窗口可正常拾取
//! 坐标由事件显式注入，不依赖全局光标；测试窗口临时置顶以固定 Z 序，避免用户桌面干扰。
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WM_CLOSE, WINDOW_STYLE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use window_tinter::ui::picker::Picker;
use window_tinter::win32::window;
use window_tinter::win32::NULL_HWND;

unsafe extern "system" fn test_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    window::def_window_proc(h, m, w, l)
}

#[test]
fn picker_ignores_own_process_but_picks_cross_process_window() {
    let hinst = window::get_module_handle();
    window::register_class("WindowTinter.BlackPlate", test_proc, hinst);
    window::register_class("WtHelperOwnWindow", test_proc, hinst);

    // 本进程内的黑底板窗口 + 本进程内普通辅助窗口（两者都不应被拾取）
    let bp = window::create_window(WS_EX_TOOLWINDOW, "WindowTinter.BlackPlate", "", WS_POPUP, 1400, 680, 300, 230, hinst);
    let own_helper = window::create_window(windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0), "WtHelperOwnWindow", "own-helper", WINDOW_STYLE(WS_POPUP.0), 1400, 680, 300, 230, hinst);
    // 分开位置避免互相遮挡；临时置顶固定 Z 序
    unsafe {
        SetWindowPos(own_helper, HWND_TOPMOST, 1750, 680, 300, 230, SWP_NOACTIVATE).unwrap();
        SetWindowPos(bp, HWND_TOPMOST, 1400, 680, 300, 230, SWP_NOACTIVATE).unwrap();
        let _ = ShowWindow(own_helper, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(bp, SW_SHOWNOACTIVATE);
    }
    assert_ne!(bp, NULL_HWND);
    assert_ne!(own_helper, NULL_HWND);

    // 跨进程真实目标：系统记事本
    let mut notepad = std::process::Command::new("notepad.exe")
        .spawn()
        .expect("launch notepad");
    let mut np_hwnd = NULL_HWND;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let target_pid = notepad.id();
        unsafe {
            let mut found = 0isize;
            let _ = window::enum_windows(|cand| {
                let mut pid = 0u32;
                windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(cand, Some(&mut pid));
                if pid == target_pid && window::is_window_visible(cand) && window::get_window_class(cand) != "WindowTinter.BlackPlate" {
                    found = cand.0 as isize;
                    return false;
                }
                true
            });
            if found != 0 {
                np_hwnd = HWND(found as *mut core::ffi::c_void);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_ne!(np_hwnd, NULL_HWND, "notepad window not found");

    let result = std::panic::catch_unwind(|| {
        unsafe {
            SetWindowPos(np_hwnd, HWND_TOPMOST, 1400, 980, 300, 240, SWP_NOACTIVATE).unwrap();
        }
        // 1) 黑底板窗口上方：不得选中它
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over blackplate");
            p.on_left_click_at(1400 + 150, 680 + 115);
            assert!(p.selected != Some(bp), "picker must NOT select WindowTinter.BlackPlate");
            drop(p);
        }

        // 2) 本进程普通辅助窗口上方：同样按 PID 忽略
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over own helper");
            p.on_left_click_at(1750 + 150, 680 + 115);
            assert!(p.selected != Some(own_helper), "picker must NOT select own-process helper window");
            drop(p);
        }

        // 3) 跨进程记事本上方：应正常选中记事本
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over notepad");
            let clicked = p.on_left_click_at(1400 + 150, 980 + 120);
            assert!(clicked, "cross-process notepad click should select");
            assert_eq!(p.selected, Some(np_hwnd), "should pick the notepad window");
            drop(p);
        }
    });

    unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        let _ = SetWindowPos(np_hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        let _ = PostMessageW(np_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        let _ = SetWindowPos(bp, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        let _ = SetWindowPos(own_helper, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        let _ = DestroyWindow(bp);
        let _ = DestroyWindow(own_helper);
    }
    std::thread::sleep(Duration::from_millis(600));
    let _ = notepad.kill();
    let _ = notepad.wait();

    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
