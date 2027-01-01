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
            mark_dim_guard(entry, h);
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

// ── 强杀/断电残留自愈标记（挂在目标窗口自身的 Win32 属性列表，不随暗幕进程死亡而消失）──
// 官方 SetPropW 允许 hData/hHandle 传任意应用自定义值；本属性值编码 56 位纯整数（最高位在 bit55，恒为正）。
// 位布局：bit0 = original_uses_lwa；bit1 = original_layered；bits2..7 = LWA flags(6位)；
// bits8..15 = alpha(8位)；bits16..47 = color_key(32位)；bits48..55 = magic 0xA5。
const GUARD_PROP_NAME: &str = "WindowTinter.DimGuard.v1";
const GUARD_MAGIC: u64 = 0xA5;

fn guard_prop_wide() -> &'static [u16] {
    static W: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    W.get_or_init(|| crate::win32::to_wide(GUARD_PROP_NAME))
}

fn encode_guard_value(layered: bool, uses_lwa: bool, flags: u32, alpha: u8, color_key: u32) -> u64 {
    (GUARD_MAGIC << 48)
        | ((color_key as u64) << 16)
        | ((alpha as u64) << 8)
        | ((flags as u64 & 0x3F) << 2)
        | ((layered as u64) << 1)
        | (uses_lwa as u64)
}

#[allow(clippy::type_complexity)]
fn decode_guard_value(v: u64) -> Option<(bool, bool, u32, u8, u32)> {
    if (v >> 48) & 0xFF != GUARD_MAGIC {
        return None;
    }
    Some((
        (v & 2) != 0,
        (v & 1) != 0,
        ((v >> 2) & 0x3F) as u32,
        ((v >> 8) & 0xFF) as u8,
        ((v >> 16) & 0xFFFF_FFFF) as u32,
    ))
}

fn has_guard_prop(h: HWND) -> bool {
    unsafe { GetPropW(h, windows::core::PCWSTR(guard_prop_wide().as_ptr())) }.0 as usize != 0
}

fn mark_dim_guard(entry: &TargetEntry, h: HWND) {
    if !entry.state_captured || has_guard_prop(h) {
        return;
    }
    let flags = if entry.original_uses_lwa { entry.original_alpha_flags } else { 0 };
    let alpha = if entry.original_alpha_known { entry.original_alpha } else { 255 };
    let v = encode_guard_value(entry.original_layered, entry.original_uses_lwa, flags, alpha, entry.original_color_key);
    let handle = windows::Win32::Foundation::HANDLE(v as usize as *mut core::ffi::c_void);
    if unsafe { SetPropW(h, windows::core::PCWSTR(guard_prop_wide().as_ptr()), handle) }.is_err() {
        log(&format!("SetPropW(DimGuard) failed for 0x{:X} (may be blocked by UIPI)", h.0 as isize));
    }
}

fn clear_guard_prop(h: HWND) {
    let _ = unsafe { RemovePropW(h, windows::core::PCWSTR(guard_prop_wide().as_ptr())) };
}

pub fn capture_original_state(entry: &mut TargetEntry, h: HWND) {
    // 若上次暗幕被强杀（TerminateProcess 不可捕获）导致 LWA 残留在目标窗口上，属性列表会留有我们的原状态快照。
    // 先按快照驱动唯一恢复函数把窗口还原到打标前的真实状态（该函数内部同时清标记），再走正常捕获。
    let raw_prop = unsafe { GetPropW(h, windows::core::PCWSTR(guard_prop_wide().as_ptr())) }.0;
    if !raw_prop.is_null() {
        if let Some((layered, uses_lwa, flags, alpha, color_key)) = decode_guard_value(raw_prop as usize as u64) {
            entry.original_layered = layered;
            entry.original_uses_lwa = uses_lwa;
            entry.original_alpha_flags = flags;
            entry.original_alpha = alpha;
            entry.original_color_key = color_key;
            restore_layered_state_only(entry, h);
            log(&format!("dim-guard: cleaned stale dim state from previous unclean exit on 0x{:X}", h.0 as isize));
        }
    }

    let ex = window::get_window_ex_style(h);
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
    clear_guard_prop(h);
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

#[cfg(test)]
mod dim_guard_tests {
    use super::*;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HMENU, LWA_ALPHA, LWA_COLORKEY, WS_POPUP};

    #[test]
    fn guard_bit_encoding_roundtrip() {
        let v = encode_guard_value(true, false, 0x3, 200, 0x0011_2233);
        assert_ne!(v, 0);
        assert!(v < (1u64 << 56));
        let (l, u, f, a, ck) = decode_guard_value(v).unwrap();
        assert!(l);
        assert!(!u);
        assert_eq!(f, 3);
        assert_eq!(a, 200);
        assert_eq!(ck, 0x0011_2233);
        assert!(decode_guard_value(0x1234).is_none(), "bad magic must be rejected");
    }

    #[test]
    fn non_layered_target_recovers_after_unclean_kill_on_rebind() {
        // 普通非分层窗口（模拟记事本）
        let h = unsafe {
            CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                windows::core::w!("STATIC"), windows::core::w!("guard_plain"),
                WS_POPUP, -2000, -2000, 160, 90, HWND::default(), HMENU::default(),
                crate::win32::window::get_module_handle(), None,
            )
        }.unwrap();

        let mut e1 = TargetEntry::new(crate::domain::target_info::TargetInfo::new("t", "t", "STATIC"), |_, _| {});
        e1.tracker.target_handle = h;
        capture_original_state(&mut e1, h);
        assert!(!e1.original_layered);
        apply(&mut e1, true, true, false, 50);
        assert!(has_guard_prop(h), "dimming must mark guard prop on target");
        let mut al = 0u8;
        unsafe { GetLayeredWindowAttributes(h, None, Some(&mut al), None) }.unwrap();
        assert_eq!(al, 127, "precondition: window currently dimmed");

        // 模拟暗幕被强杀：直接丢弃内存对象，绝不调用 restore_target_state（TargetEntry 本身无 Drop 清理）
        drop(e1);
        let ex_before = window::get_window_ex_style(h);
        assert_ne!(ex_before & 0x0008_0000, 0, "after kill WS_EX_LAYERED remains on victim window");

        // 重启后重新绑定同一窗口：capture 应识别残留并先恢复真实原状态
        let mut e2 = TargetEntry::new(crate::domain::target_info::TargetInfo::new("t", "t", "STATIC"), |_, _| {});
        e2.tracker.target_handle = h;
        capture_original_state(&mut e2, h);
        assert!(!e2.original_layered, "must not misread leftover WS_EX_LAYERED as original layered");
        assert!(!has_guard_prop(h), "guard prop must be removed during recovery");
        let ex_after = window::get_window_ex_style(h);
        assert_eq!(ex_after & 0x0008_0000, 0, "window must be non-layered again");

        // 再次正常调整后仍能完整回到原状
        apply(&mut e2, true, true, false, 50);
        restore_target_state(&e2);
        let ex2 = window::get_window_ex_style(h);
        assert_eq!(ex2 & 0x0008_0000, 0, "non-layered original must end with no WS_EX_LAYERED");
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h) };
    }

    #[test]
    fn lwa_original_alpha_and_colorkey_survive_unclean_kill() {
        let h = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED, windows::core::w!("STATIC"), windows::core::w!("guard_lwa"),
                WS_POPUP, -2000, -2000, 160, 90, HWND::default(), HMENU::default(),
                crate::win32::window::get_module_handle(), None,
            )
        }.unwrap();
        unsafe { SetLayeredWindowAttributes(h, COLORREF(0x0011_2233), 200, LWA_COLORKEY | LWA_ALPHA) }.unwrap();

        let mut e1 = TargetEntry::new(crate::domain::target_info::TargetInfo::new("t", "t", "STATIC"), |_, _| {});
        e1.tracker.target_handle = h;
        capture_original_state(&mut e1, h);
        assert!(e1.original_layered && e1.original_uses_lwa);
        apply(&mut e1, true, true, false, 50);
        // 压暗只降不升：min(alpha_from_dim(50)=127, restore_alpha=200) = 127
        let mut al = 0u8;
        unsafe { GetLayeredWindowAttributes(h, None, Some(&mut al), None) }.unwrap();
        assert_eq!(al, 127);
        drop(e1); // 强杀，不还原

        let mut e2 = TargetEntry::new(crate::domain::target_info::TargetInfo::new("t", "t", "STATIC"), |_, _| {});
        e2.tracker.target_handle = h;
        capture_original_state(&mut e2, h);
        assert_eq!(e2.original_alpha, 200, "restored original alpha must be 200, not leftover 127");
        assert_eq!(e2.original_color_key, 0x0011_2233);
        let mut al2 = 0u8;
        let mut key2 = COLORREF(0);
        unsafe { GetLayeredWindowAttributes(h, Some(&mut key2), Some(&mut al2), None) }.unwrap();
        assert_eq!(al2, 200);
        assert_eq!(key2.0, 0x0011_2233);
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h) };
    }
}
