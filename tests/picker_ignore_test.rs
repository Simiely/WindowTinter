//! P-04 根因回归：准星拾取器不得选中本进程任何窗口（黑底板/面板/辅助窗），跨进程正常窗口可正常拾取
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetCursorPos, PostMessageW, SetCursorPos, SetWindowPos, ShowWindow,
    HWND_TOP, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, WM_CLOSE, WINDOW_STYLE, WS_EX_TOOLWINDOW, WS_POPUP,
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
    // 把黑底板放在最上面覆盖 own_helper 区域外？分开位置避免互相遮挡：
    unsafe {
        SetWindowPos(own_helper, HWND_TOP, 1750, 680, 300, 230, SWP_NOACTIVATE).unwrap();
        SetWindowPos(bp, HWND_TOP, 1400, 680, 300, 230, SWP_NOACTIVATE).unwrap();
        ShowWindow(own_helper, SW_SHOWNOACTIVATE);
        ShowWindow(bp, SW_SHOWNOACTIVATE);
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

    let mut orig = POINT::default();
    unsafe { let _ = GetCursorPos(&mut orig); }

    let result = std::panic::catch_unwind(|| {
        unsafe {
            SetWindowPos(np_hwnd, HWND_TOP, 1400, 980, 300, 240, SWP_NOACTIVATE).unwrap();
        }
        // 1) 黑底板窗口上方：不得选中它
        unsafe { SetCursorPos(1400 + 150, 680 + 115).unwrap(); }
        std::thread::sleep(Duration::from_millis(150));
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over blackplate");
            p.on_left_click();
            assert!(p.selected != Some(bp), "picker must NOT select WindowTinter.BlackPlate");
            drop(p);
        }

        // 2) 本进程普通辅助窗口上方：同样按 PID 忽略
        unsafe { SetCursorPos(1750 + 150, 680 + 115).unwrap(); }
        std::thread::sleep(Duration::from_millis(150));
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over own helper");
            p.on_left_click();
            assert!(p.selected != Some(own_helper), "picker must NOT select own-process helper window");
            drop(p);
        }

        // 3) 跨进程记事本上方：应正常选中记事本
        unsafe { SetCursorPos(1400 + 150, 980 + 120).unwrap(); }
        std::thread::sleep(Duration::from_millis(150));
        {
            let mut p = Picker::open(NULL_HWND).expect("open picker over notepad");
            let clicked = p.on_left_click();
            assert!(clicked, "cross-process notepad click should select");
            assert_eq!(p.selected, Some(np_hwnd), "should pick the notepad window");
            drop(p);
        }
    });

    unsafe {
        let _ = SetCursorPos(orig.x, orig.y);
        let _ = PostMessageW(np_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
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
