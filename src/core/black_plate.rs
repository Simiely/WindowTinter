use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::diag::log;
use crate::diag_inc;
use crate::domain::effect_math::corner_radius_to_device_pixels;
use crate::win32::layered as gdi;
use crate::win32::window::{self, Rect, WM_DPICHANGED};
use crate::win32::NULL_HWND;

const CLASS_NAME: &str = "WindowTinter.BlackPlate";
const WS_EX_TOOLWINDOW_VAL: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x0000_0080);

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DPICHANGED {
        return LRESULT(0);
    }
    window::def_window_proc(h, msg, wparam, lparam)
}

fn register_class_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let h_instance = window::get_module_handle();
        window::register_class(CLASS_NAME, wnd_proc, h_instance);
    });
}

/// 紧贴目标窗口正后方的不透明纯黑分层窗口（物理像素直控）
pub struct BlackPlate {
    hwnd: HWND,
    cached_bmp: Option<windows::Win32::Graphics::Gdi::HBITMAP>,
    cached_w: i32,
    cached_h: i32,
    rendered_w: i32,
    rendered_h: i32,
    rgn_w: i32,
    rgn_h: i32,
    rgn_radius: i32,
    shown_target: HWND,
    shown_x: i32,
    shown_y: i32,
    shown_w: i32,
    shown_h: i32,
    is_shown: bool,
    pub corner_radius: i32,
}

impl Default for BlackPlate {
    fn default() -> Self {
        Self::new()
    }
}

impl BlackPlate {
    pub fn new() -> Self {
        Self {
            hwnd: NULL_HWND,
            cached_bmp: None,
            cached_w: 0,
            cached_h: 0,
            rendered_w: 0,
            rendered_h: 0,
            rgn_w: 0,
            rgn_h: 0,
            rgn_radius: 0,
            shown_target: NULL_HWND,
            shown_x: 0,
            shown_y: 0,
            shown_w: 0,
            shown_h: 0,
            is_shown: false,
            corner_radius: 14,
        }
    }

    fn ensure_handle(&mut self) {
        if self.hwnd != NULL_HWND {
            return;
        }
        register_class_once();
        let h_instance = window::get_module_handle();
        self.hwnd = window::create_window(
            WINDOW_EX_STYLE(window::WS_EX_LAYERED_VALUE as u32) | WS_EX_TOOLWINDOW_VAL,
            CLASS_NAME,
            CLASS_NAME,
            WINDOW_STYLE(window::WS_POPUP_VALUE.0),
            0,
            0,
            1,
            1,
            h_instance,
        );
        if self.hwnd == NULL_HWND {
            log("BlackPlate.CreateWindowEx failed: plate window not created");
        }
    }

    pub fn ensure_behind(&mut self, target: HWND, r: Rect) {
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.ensure_behind_core(target, r)
        })) {
            log(&format!("BlackPlate.ensure_behind panicked: {:?}", e));
        }
    }

    fn ensure_behind_core(&mut self, target: HWND, r: Rect) {
        let w = r.width();
        let h = r.height();
        if w <= 0 || h <= 0 {
            self.hide_plate();
            return;
        }
        self.ensure_handle();
        if self.hwnd == NULL_HWND {
            return;
        }
        let same_target = self.is_shown && target == self.shown_target;
        let same_geom = same_target
            && r.left == self.shown_x
            && r.top == self.shown_y
            && w == self.shown_w
            && h == self.shown_h;

        if same_geom {
            diag_inc!(get_window);
            if !self.is_aligned_behind(target) {
                diag_inc!(swp_plate);
                if !window::set_window_pos(
                    self.hwnd,
                    target,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                ) {
                    log(&format!(
                        "BlackPlate.SetWindowPos(reorder) failed: hwnd=0x{:X} target=0x{:X}",
                        self.hwnd.0 as isize, target.0 as isize
                    ));
                    return;
                }
            }
            self.apply_window_region(w, h);
            return;
        }

        let flags = SWP_NOACTIVATE | if self.is_shown { SWP_FLAGS_NONE } else { SWP_SHOWWINDOW };
        diag_inc!(swp_plate);
        if !window::set_window_pos(self.hwnd, target, r.left, r.top, w, h, flags) {
            log(&format!(
                "BlackPlate.SetWindowPos failed: hwnd=0x{:X} target=0x{:X} rect=({},{},{},{})",
                self.hwnd.0 as isize,
                target.0 as isize,
                r.left,
                r.top,
                w,
                h
            ));
            return;
        }
        self.is_shown = true;
        self.shown_target = target;
        self.shown_x = r.left;
        self.shown_y = r.top;
        self.shown_w = w;
        self.shown_h = h;

        self.apply_window_region(w, h);

        if w != self.rendered_w || h != self.rendered_h {
            self.render_solid_black(r.left, r.top, w, h);
        }
    }

    /// Z 序有效不变式：从底板向上找，紧邻的第一个可见窗口必须是 target。
    /// 中间跳过 IME / MSCTFIME / tooltips 等 0x0 不可见辅助窗口（Windows 会把它们钉在活动窗口正下方，
    /// 它们不绘制任何像素，若按句柄严格判等会导致每次巡检都做无意义的 SetWindowPos 重排）。
    pub fn is_aligned_behind(&self, target: HWND) -> bool {
        is_plate_aligned_behind(self.hwnd, target)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub fn hide_plate(&mut self) {
        if self.hwnd == NULL_HWND || !self.is_shown {
            return;
        }
        diag_inc!(swp_plate);
        if !window::set_window_pos(
            self.hwnd,
            NULL_HWND,
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW | SWP_NOZORDER | SWP_NOACTIVATE,
        ) {
            log(&format!(
                "BlackPlate.HidePlate failed: hwnd=0x{:X}",
                self.hwnd.0 as isize
            ));
            return;
        }
        self.is_shown = false;
    }

    fn apply_window_region(&mut self, w: i32, h: i32) {
        let dpi = window::get_dpi_for_window(self.hwnd);
        let device = corner_radius_to_device_pixels(self.corner_radius, dpi);
        let clamped = if device > 0 {
            device.min(w / 2).min(h / 2)
        } else {
            0
        };
        if w == self.rgn_w && h == self.rgn_h && clamped == self.rgn_radius {
            return;
        }
        let rgn = gdi::create_round_rect_rgn(w, h, clamped);
        if !rgn.0.is_null() {
            diag_inc!(rgn);
            if !gdi::set_window_rgn(self.hwnd, rgn) {
                log(&format!(
                    "BlackPlate.SetWindowRgn failed: hwnd=0x{:X} {}x{} r={}",
                    self.hwnd.0 as isize, w, h, clamped
                ));
                gdi::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(rgn.0));
                return;
            }
            self.rgn_w = w;
            self.rgn_h = h;
            self.rgn_radius = clamped;
        }
    }

    fn render_solid_black(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if self.cached_bmp.is_none() || w != self.cached_w || h != self.cached_h {
            if let Some(old) = self.cached_bmp.take() {
                gdi::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(old.0));
            }
            self.cached_bmp = gdi::create_black_bitmap(w, h);
            self.cached_w = w;
            self.cached_h = h;
        }
        let Some(bmp) = self.cached_bmp else {
            return;
        };
        diag_inc!(gdi);
        if gdi::update_layered_black(self.hwnd, x, y, w, h, bmp) {
            self.rendered_w = w;
            self.rendered_h = h;
        } else {
            log("BlackPlate.UpdateLayeredWindow failed");
        }
    }
}

impl Drop for BlackPlate {
    fn drop(&mut self) {
        if let Some(bmp) = self.cached_bmp.take() {
            gdi::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(bmp.0));
        }
        self.hide_plate();
        window::destroy_window(self.hwnd);
        self.hwnd = NULL_HWND;
    }
}

const SWP_FLAGS_NONE: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(0);


/// Z 序有效不变式：从底板向上找，紧邻的第一个可见窗口必须是 target（跳过 IME 等 0x0 不可见辅助窗）。
pub fn is_plate_aligned_behind(plate: HWND, target: HWND) -> bool {
    if plate == NULL_HWND || target == NULL_HWND {
        return false;
    }
    let mut cur = window::get_window_prev(plate);
    for _ in 0..16 {
        if cur == NULL_HWND {
            return false;
        }
        if cur == target {
            return true;
        }
        if window::is_window_visible(cur) {
            if let Some(r) = window::get_window_rect(cur) {
                if r.valid() {
                    return false;
                }
            }
        }
        cur = window::get_window_prev(cur);
    }
    false
}
