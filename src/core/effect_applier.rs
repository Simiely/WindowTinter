use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::diag::log;
use crate::core::target_entry::{now_ms, TargetEntry};
use crate::diag_inc;
use crate::domain::target_state::TargetState;
use crate::win32::window::{self, Rect, WS_EX_LAYERED_VALUE, WS_EX_TOPMOST_VALUE};
use crate::win32::NULL_HWND;

/// 效果落地的唯一入口：任何 Win32 失败只记录，不冒到 UI 线程
pub fn apply(
    entry: &mut TargetEntry,
    visible: bool,
    globally_enabled: bool,
    backdrop_enabled: bool,
    dim_percent: i32,
) {
    diag_inc!(apply);
    if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        apply_core(entry, visible, globally_enabled, backdrop_enabled, dim_percent)
    })) {
        log(&format!("EffectApplier.apply panicked: {:?}", e));
    }
}

fn apply_core(
    entry: &mut TargetEntry,
    visible: bool,
    globally_enabled: bool,
    backdrop_enabled: bool,
    dim_percent: i32,
) {
    let h = entry.tracker.target_handle;
    if h == NULL_HWND {
        return;
    }
    let minimize_suppressed = entry.resolve_minimize_suppression(visible, now_ms());
    let effect_on = globally_enabled && entry.info.enabled && visible && !minimize_suppressed;

    let mut rect = Rect::default();
    let plate_wanted = effect_on && backdrop_enabled && !entry.tracker.is_target_cloaked;
    if plate_wanted {
        diag_inc!(vrect);
        rect = crate::win32::dwm::get_visible_window_rect(h);
    }
    let rect_valid = plate_wanted && rect.valid();

    let restore_alpha = if entry.state_captured && entry.original_layered && entry.original_uses_lwa && entry.original_alpha_known {
        entry.original_alpha
    } else {
        255
    };

    let desired = TargetState::compute(
        globally_enabled,
        entry.info.enabled,
        visible,
        minimize_suppressed,
        backdrop_enabled,
        entry.tracker.is_target_cloaked,
        rect_valid,
        dim_percent,
        restore_alpha,
        entry.state_captured && entry.original_topmost,
    );
    sync(entry, h, desired, rect, restore_alpha);
}

fn sync(entry: &mut TargetEntry, h: HWND, desired: TargetState, rect: Rect, restore_alpha: u8) {
    let mut applied = entry.applied;

    if desired.alpha != applied.alpha {
        if desired.effect_on && desired.alpha < restore_alpha && entry.originally_layered.is_none() {
            diag_inc!(exstyle);
            let ex = window::get_window_ex_style(h);
            entry.originally_layered = Some((ex & WS_EX_LAYERED_VALUE) != 0);
        }
        if desired.alpha >= restore_alpha {
            // 恢复原透明度统一走精确还原入口：对纯 ULW 窗口解锁 WS_EX_LAYERED，绝不调 SetLayeredWindowAttributes(255)
            restore_layered_state_only(entry, h);
        } else {
            set_target_alpha(h, desired.alpha, entry.originally_layered.unwrap_or(false));
        }
        applied.alpha = desired.alpha;
    }

    if !desired.effect_on && desired.topmost != applied.topmost {
        set_target_topmost(h, desired.topmost);
        applied.topmost = desired.topmost;
    }

    if desired.plate_visible {
        entry.plate.ensure_behind(h, rect);
    } else {
        entry.plate.hide_plate();
    }

    applied.plate_visible = desired.plate_visible;
    applied.effect_on = desired.effect_on;
    entry.applied = applied;
}

pub fn set_target_topmost(hwnd: HWND, topmost: bool) {
    if hwnd == NULL_HWND || !crate::win32::is_window(hwnd) {
        return;
    }
    diag_inc!(exstyle);
    let ex = window::get_window_ex_style(hwnd);
    let is_top = (ex & WS_EX_TOPMOST_VALUE) != 0;
    if is_top == topmost {
        return;
    }
    diag_inc!(swp_target);
    if !window::set_window_pos(
        hwnd,
        if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST },
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    ) {
        log(&format!("SetTargetTopmost({}) failed for 0x{:X}", topmost, hwnd.0 as isize));
    }
}

pub fn bring_target_to_top(hwnd: HWND) {
    if hwnd == NULL_HWND || !crate::win32::is_window(hwnd) {
        return;
    }
    diag_inc!(swp_target);
    let _ = window::set_window_pos(
        hwnd,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

pub fn set_target_alpha(hwnd: HWND, alpha: u8, originally_layered: bool) {
    if hwnd == NULL_HWND || !crate::win32::is_window(hwnd) {
        return;
    }
    diag_inc!(exstyle);
    let ex = window::get_window_ex_style(hwnd);
    let has_layered = (ex & WS_EX_LAYERED_VALUE) != 0;

    if alpha >= 255 {
        if has_layered && !originally_layered {
            if !window::set_window_ex_style(hwnd, ex & !WS_EX_LAYERED_VALUE) {
                log(&format!("SetWindowLongPtr(clear LAYERED) failed for 0x{:X}", hwnd.0 as isize));
            }
            window::redraw_window(hwnd);
        } else if has_layered {
            diag_inc!(lwa);
            if unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) }.is_err() {
                log(&format!("SetLayeredWindowAttributes(255) failed for 0x{:X}", hwnd.0 as isize));
            }
            window::invalidate_rect(hwnd);
        }
    } else {
        if !has_layered && !window::set_window_ex_style(hwnd, ex | WS_EX_LAYERED_VALUE) {
            log(&format!("SetWindowLongPtr(set LAYERED) failed for 0x{:X}", hwnd.0 as isize));
        }
        diag_inc!(lwa);
        if unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) }.is_err() {
            log(&format!(
                "SetLayeredWindowAttributes({}) failed for 0x{:X}",
                alpha,
                hwnd.0 as isize
            ));
        }
        window::invalidate_rect(hwnd);
    }
}

pub fn capture_original_state(entry: &mut TargetEntry, h: HWND) {
    let ex = window::get_window_ex_style(h);
    entry.original_ex_style = ex;
    entry.original_layered = (ex & WS_EX_LAYERED_VALUE) != 0;
    entry.original_topmost = (ex & WS_EX_TOPMOST_VALUE) != 0;
    entry.originally_layered = Some(entry.original_layered);
    entry.original_alpha_known = false;
    entry.original_alpha = 255;

    entry.original_color_key = 0;
    entry.original_alpha_flags = 0;
    entry.original_uses_lwa = false;

    if entry.original_layered {
        let mut a = 0u8;
        let mut key = COLORREF(0);
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        // 官方文档：GetLayeredWindowAttributes 仅对曾调用 SetLayeredWindowAttributes 的窗口成功，纯 ULW 窗口会失败
        if unsafe { GetLayeredWindowAttributes(h, Some(&mut key), Some(&mut a), Some(&mut flags)) }.is_ok() {
            entry.original_uses_lwa = true;
            entry.original_alpha_flags = flags.0;
            if (flags & LWA_ALPHA) == LWA_ALPHA {
                entry.original_alpha = a;
                entry.original_alpha_known = true;
            }
            if (flags & LWA_COLORKEY) == LWA_COLORKEY {
                entry.original_color_key = key.0;
            }
        }
    }
    entry.state_captured = true;
}

/// 恢复原分层/非分层外观的唯一入口（所有「回原亮度」路径共用）：
/// - 非原分层：移除我们加的 WS_EX_LAYERED，不调用 SetLayeredWindowAttributes
/// - 原 LWA 分层：精确还原原 flags/colorkey/alpha
/// - 纯 ULW 逐像素分层：清除并重新设置 WS_EX_LAYERED 解除 SetLayeredWindowAttributes 锁定，且不再调 SetLayeredWindowAttributes
fn restore_layered_state_only(entry: &TargetEntry, h: HWND) {
    let ex = window::get_window_ex_style(h);
    let has_layered = (ex & WS_EX_LAYERED_VALUE) != 0;
    if !entry.original_layered {
        if has_layered {
            if !window::set_window_ex_style(h, ex & !WS_EX_LAYERED_VALUE) {
                log(&format!("restore clear LAYERED failed for 0x{:X}", h.0 as isize));
            }
            window::redraw_window(h);
        }
        return;
    }

    if entry.original_uses_lwa {
        if !has_layered && !window::set_window_ex_style(h, ex | WS_EX_LAYERED_VALUE) {
            log(&format!("restore set LAYERED failed for 0x{:X}", h.0 as isize));
        }
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(entry.original_alpha_flags);
        if flags.0 == 0 {
            flags = LWA_ALPHA;
        }
        if unsafe { SetLayeredWindowAttributes(h, COLORREF(entry.original_color_key), entry.original_alpha, flags) }.is_err() {
            log(&format!("restore SetLayeredWindowAttributes failed for 0x{:X}", h.0 as isize));
        }
        window::invalidate_rect(h);
    } else {
        // 纯 ULW 窗口：微软官方明确要求清除并再次设置 WS_EX_LAYERED 位以恢复 UpdateLayeredWindow
        if has_layered && !window::set_window_ex_style(h, ex & !WS_EX_LAYERED_VALUE) {
            log(&format!("ULW unlock clear LAYERED failed for 0x{:X}", h.0 as isize));
        }
        let ex_mid = window::get_window_ex_style(h);
        if !window::set_window_ex_style(h, ex_mid | WS_EX_LAYERED_VALUE) {
            log(&format!("ULW unlock re-set LAYERED failed for 0x{:X}", h.0 as isize));
        }
    }
}

/// 只回滚本程序可能改动的 LAYERED / TOPMOST 位与 alpha/色键，不整体覆盖 ExStyle
pub fn restore_target_state(entry: &TargetEntry) {
    let h = entry.tracker.target_handle;
    if h == NULL_HWND || !crate::win32::is_window(h) {
        return;
    }
    if !entry.state_captured {
        // 防御分支：未捕获原状态时绝不改动 TOPMOST（不能误删原本置顶窗口的 TOPMOST 位）
        if entry.applied.alpha != 255 {
            set_target_alpha(h, 255, entry.originally_layered.unwrap_or(false));
        }
        return;
    }

    restore_layered_state_only(entry, h);

    let ex2 = window::get_window_ex_style(h);
    let is_top_now = (ex2 & WS_EX_TOPMOST_VALUE) != 0;
    if is_top_now != entry.original_topmost {
        if !window::set_window_pos(
            h,
            if entry.original_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        ) {
            log(&format!("restore TOPMOST failed for 0x{:X}", h.0 as isize));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{HMENU, WS_POPUP, WS_EX_TOPMOST};

    fn make_layered_hwnd(topmost: bool, color_key: u32, alpha: u8) -> HWND {
        let ex = WS_EX_LAYERED | if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
        let h = unsafe {
            CreateWindowExW(
                ex,
                w!("STATIC"),
                w!("wt_effect_test"),
                WS_POPUP,
                0,
                0,
                120,
                80,
                HWND::default(),
                HMENU::default(),
                crate::win32::window::get_module_handle(),
                None,
            )
        }
        .expect("create layered test window");
        unsafe { SetLayeredWindowAttributes(h, COLORREF(color_key), alpha, LWA_COLORKEY | LWA_ALPHA) }
            .expect("set layered attrs");
        h
    }

    #[test]
    fn restores_colorkey_alpha_and_preserves_topmost() {
        let h = make_layered_hwnd(true, 0x0011_2233, 200);
        let mut e = TargetEntry::new(
            crate::domain::target_info::TargetInfo::new("test", "test", "STATIC"),
            |_, _| {},
        );
        e.tracker.target_handle = h;
        capture_original_state(&mut e, h);
        assert_eq!(e.original_color_key, 0x0011_2233);
        assert!(e.original_alpha_flags & LWA_COLORKEY.0 != 0);

        set_target_alpha(h, 120, true);
        restore_target_state(&e);
        let mut a = 0u8;
        let mut key = COLORREF(0);
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        unsafe { GetLayeredWindowAttributes(h, Some(&mut key), Some(&mut a), Some(&mut flags)) }
            .expect("get restored attrs");
        assert_eq!(a, 200);
        assert_eq!(key.0, 0x0011_2233);
        assert!((flags & LWA_COLORKEY) == LWA_COLORKEY);

        // 未捕获状态的防御分支也不得取消原本存在的 TOPMOST
        let mut uncaptured = TargetEntry::new(
            crate::domain::target_info::TargetInfo::new("test", "test", "STATIC"),
            |_, _| {},
        );
        uncaptured.tracker.target_handle = h;
        uncaptured.applied.alpha = 120;
        restore_target_state(&uncaptured);
        let ex = window::get_window_ex_style(h);
        assert_ne!(ex & WS_EX_TOPMOST_VALUE, 0, "TOPMOST must be preserved");
        unsafe { let _ = DestroyWindow(h); };
    }
}

#[cfg(test)]
mod ulw_tests {
    use super::*;
    use windows::Win32::Foundation::{POINT, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::WS_POPUP;

    unsafe fn try_ulw(h: HWND) -> bool {
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 4,
                biHeight: -4,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = core::ptr::null_mut();
        let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(hdc_mem, HGDIOBJ(hbmp.0));
        core::slice::from_raw_parts_mut(bits as *mut u32, 16).fill(0x80FF8040u32);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE { cx: 4, cy: 4 };
        let pt_src = POINT { x: 0, y: 0 };
        let ok = UpdateLayeredWindow(
            h,
            hdc_screen,
            None,
            Some(&size),
            hdc_mem,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .is_ok();
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);
        ok
    }

    #[test]
    fn pure_ulw_window_recovers_on_pause_and_on_restore() {
        let hinst = crate::win32::window::get_module_handle();
        let h = crate::win32::window::create_window(
            WS_EX_LAYERED,
            "STATIC",
            "ulw_recovery_test",
            WS_POPUP,
            0,
            0,
            10,
            10,
            hinst,
        );
        assert_ne!(h, NULL_HWND);
        unsafe {
            assert!(try_ulw(h), "initial ULW draw must succeed");
            // 官方文档：纯 ULW 窗口 GetLayeredWindowAttributes 返回失败
            assert!(GetLayeredWindowAttributes(h, None, None, None).is_err());

            let mut e = TargetEntry::new(
                crate::domain::target_info::TargetInfo::new("test", "test", "STATIC"),
                |_, _| {},
            );
            e.tracker.target_handle = h;
            capture_original_state(&mut e, h);
            assert!(e.original_layered);
            assert!(!e.original_uses_lwa, "pure ULW window must be classified as non-LWA");

            // 1) 压暗 50%：施加常量 alpha 后 ULW 暂时被系统锁定（已知系统行为）
            apply(&mut e, true, true, false, 50);
            assert!(!try_ulw(h), "SetLayeredWindowAttributes locks ULW while dimming");

            // 2) 全局暂停：必须走统一原状态还原（清位重设 WS_EX_LAYERED），使 ULW 立即恢复可用
            apply(&mut e, true, false, false, 50);
            assert!(try_ulw(h), "ULW must be unlocked and usable after pause");

            // 3) 再次压暗后直接解绑/退出 restore_target_state：也必须解锁恢复 ULW
            apply(&mut e, true, true, false, 50);
            assert!(!try_ulw(h));
            restore_target_state(&e);
            assert!(try_ulw(h), "ULW must be usable again after restore_target_state");

            let _ = DestroyWindow(h);
        }
    }
}
