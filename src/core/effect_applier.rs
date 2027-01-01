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

    let restore_alpha = if entry.state_captured && entry.original_layered {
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
    sync(entry, h, desired, rect);
}

fn sync(entry: &mut TargetEntry, h: HWND, desired: TargetState, rect: Rect) {
    let mut applied = entry.applied;

    if desired.alpha != applied.alpha {
        if desired.effect_on && desired.alpha < 255 && entry.originally_layered.is_none() {
            diag_inc!(exstyle);
            let ex = window::get_window_ex_style(h);
            entry.originally_layered = Some((ex & WS_EX_LAYERED_VALUE) != 0);
        }
        set_target_alpha(h, desired.alpha, entry.originally_layered.unwrap_or(false));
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

    if entry.original_layered {
        let mut a = 0u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        if unsafe { GetLayeredWindowAttributes(h, None, Some(&mut a), Some(&mut flags)) }.is_ok()
            && (flags & LWA_ALPHA) == LWA_ALPHA
        {
            entry.original_alpha = a;
            entry.original_alpha_known = true;
        }
    }
    entry.state_captured = true;
}

/// 只回滚本程序可能改动的 LAYERED / TOPMOST 位与 alpha，不整体覆盖 ExStyle
pub fn restore_target_state(entry: &TargetEntry) {
    let h = entry.tracker.target_handle;
    if h == NULL_HWND || !crate::win32::is_window(h) {
        return;
    }
    if !entry.state_captured {
        if entry.applied.alpha != 255 {
            set_target_alpha(h, 255, entry.originally_layered.unwrap_or(false));
        }
        set_target_topmost(h, false);
        return;
    }

    let ex = window::get_window_ex_style(h);
    if entry.original_layered {
        if (ex & WS_EX_LAYERED_VALUE) == 0 {
            window::set_window_ex_style(h, ex | WS_EX_LAYERED_VALUE);
        }
        if entry.original_alpha_known {
            let _ = unsafe {
                SetLayeredWindowAttributes(h, COLORREF(0), entry.original_alpha, LWA_ALPHA)
            };
        }
        window::invalidate_rect(h);
    } else if (ex & WS_EX_LAYERED_VALUE) != 0 {
        window::set_window_ex_style(h, ex & !WS_EX_LAYERED_VALUE);
        window::redraw_window(h);
    }

    let ex2 = window::get_window_ex_style(h);
    let is_top_now = (ex2 & WS_EX_TOPMOST_VALUE) != 0;
    if is_top_now != entry.original_topmost {
        let _ = window::set_window_pos(
            h,
            if entry.original_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
