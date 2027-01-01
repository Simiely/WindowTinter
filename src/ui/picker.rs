use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::diag::log;
use crate::ui::theme as t;
use crate::win32::layered as gdi;
use crate::win32::window::{self, Rect, WS_EX_TOOLWINDOW_VALUE, WS_EX_TRANSPARENT_VALUE};
use crate::win32::{lp, wp, NULL_HWND};

const CLASS_NAME: &str = "WindowTinter.Picker";
pub const WM_APP_PICKER_EVENT: u32 = 0x8000 + 7;

pub const PICK_EVT_MOUSE_MOVE: usize = 1;
pub const PICK_EVT_LEFT_CLICK: usize = 2;
pub const PICK_EVT_CANCEL: usize = 3;

#[derive(Clone, Copy)]
pub struct PickEvent {
    pub kind: usize,
    pub x: i32,
    pub y: i32,
}

thread_local! {
    static PICK_EVENTS: RefCell<Vec<PickEvent>> = const { RefCell::new(Vec::new()) };
    static PICKER_OWNER: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

fn push_event(ev: PickEvent) {
    PICK_EVENTS.with(|q| q.borrow_mut().push(ev));
}

pub fn drain_events() -> Vec<PickEvent> {
    PICK_EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// WM_MOUSEMOVE / WM_LBUTTONDOWN 的 lParam 是 signed 客户区坐标（多屏可为负），
/// 不能用 LOWORD/HIWORD 无符号截断；加上窗口屏幕原点即得屏幕坐标。
fn event_point(lparam: LPARAM, origin: (i32, i32)) -> (i32, i32) {
    let x = (lparam.0 as u64 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 as u64 >> 16) & 0xFFFF) as i16 as i32;
    (origin.0 + x, origin.1 + y)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win32::ffi_guard(|| {
        let kind = match msg {
            WM_MOUSEMOVE => Some(PICK_EVT_MOUSE_MOVE),
            WM_LBUTTONDOWN => Some(PICK_EVT_LEFT_CLICK),
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CANCELMODE => Some(PICK_EVT_CANCEL),
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => Some(PICK_EVT_CANCEL),
            _ => None,
        };
        if let Some(kind) = kind {
            let (x, y) = if kind == PICK_EVT_CANCEL {
                (0, 0)
            } else {
                let origin = window::get_window_rect(h)
                    .map(|r| (r.left, r.top))
                    .unwrap_or((0, 0));
                event_point(lparam, origin)
            };
            push_event(PickEvent { kind, x, y });
            let owner = crate::win32::hwnd_from_val(PICKER_OWNER.with(|c| c.get()));
            let _ = unsafe { PostMessageW(owner, WM_APP_PICKER_EVENT, wp(kind), lp(0)) };
            return LRESULT(0);
        }
        window::def_window_proc(h, msg, wparam, lparam)
    })
}

fn register_class_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        window::register_class(CLASS_NAME, wnd_proc, window::get_module_handle());
    });
}

pub struct Picker {
    pub hwnd: HWND,
    pub owner: HWND,
    pub selected: Option<HWND>,
    pub cancelled: bool,
    screen: Rect,
    dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    pixels: Vec<u8>,
    bits: *mut u8,
    hovered: HWND,
    hover_rect: Rect,
    last_check_ms: u64,
    hud_rect: Rect,
}

impl Picker {
    pub fn open(owner: HWND) -> Option<Self> {
        register_class_once();
        drain_events();
        PICKER_OWNER.with(|c| c.set(owner.0 as isize));
        let vs = window::virtual_screen_dip(owner);
        let dpi = window::get_dpi_for_window(owner).max(96);
        let s = t::scale(dpi);
        let screen = Rect {
            left: (vs.left as f64 * s).round() as i32,
            top: (vs.top as f64 * s).round() as i32,
            right: (vs.right as f64 * s).round() as i32,
            bottom: (vs.bottom as f64 * s).round() as i32,
        };
        let w = screen.width().max(1);
        let h = screen.height().max(1);
        let hwnd = window::create_window(
            WINDOW_EX_STYLE(window::WS_EX_LAYERED_VALUE as u32)
                | WINDOW_EX_STYLE(WS_EX_TOOLWINDOW_VALUE as u32)
                | WINDOW_EX_STYLE(WS_EX_TRANSPARENT_VALUE as u32),
            CLASS_NAME,
            "拾取目标窗口",
            WINDOW_STYLE(window::WS_POPUP_VALUE.0),
            screen.left,
            screen.top,
            w,
            h,
            window::get_module_handle(),
        );
        if hwnd == NULL_HWND {
            log("Picker.CreateWindowEx failed");
            return None;
        }
        // 置顶显示但不激活；WS_EX_TRANSPARENT 让 WindowFromPoint 穿透蒙版
        let _ = window::set_window_pos(
            hwnd,
            HWND_TOPMOST,
            screen.left,
            screen.top,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );

        let screen_dc = gdi::get_dc(NULL_HWND);
        let dc = gdi::create_compatible_dc(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: h, // 自下而上
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (w * h * 4) as u32,
                ..Default::default()
            },
            bmiColors: [RGBQUAD::default(); 1],
        };
        let mut bits = core::ptr::null_mut();
        let bmp_res = unsafe { CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) };
        gdi::release_dc(NULL_HWND, screen_dc);
        let bmp = match bmp_res {
            Ok(b) if !b.0.is_null() && !bits.is_null() => b,
            _ => {
                gdi::delete_dc(dc);
                window::destroy_window(hwnd);
                log("Picker.CreateDIBSection failed");
                return None;
            }
        };
        let old_bmp = gdi::select_object(dc, HGDIOBJ(bmp.0));
        let pixels = vec![0u8; (w * h * 4) as usize];
        let _ = unsafe { SetCapture(hwnd) };
        let mut picker = Self {
            hwnd,
            owner,
            selected: None,
            cancelled: false,
            screen,
            dc,
            bmp,
            old_bmp,
            pixels,
            bits: bits as *mut u8,
            hovered: NULL_HWND,
            hover_rect: Rect::default(),
            last_check_ms: 0,
            hud_rect: Rect::default(),
        };
        picker.render();
        Some(picker)
    }

    pub fn on_tick_poll(&mut self) {
        if self.hwnd == NULL_HWND {
            return;
        }
        // 捕获被其他窗口抢走时补回（左键点击其他窗口前仍需经过本窗口）
        unsafe {
            if GetCapture() != self.hwnd {
                let _ = SetCapture(self.hwnd);
            }
            if (windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 {
                self.cancelled = true;
                return;
            }
        }
        self.on_mouse_move();
    }

    /// 捕获被抢走时的周期性兜底轮询，此时没有鼠标消息坐标，读取当前光标。
    pub fn on_mouse_move(&mut self) {
        let Some((x, y)) = window::get_cursor_pos() else {
            return;
        };
        self.on_mouse_move_at(x, y);
    }

    pub fn on_mouse_move_at(&mut self, x: i32, y: i32) {
        let now = now_ms();
        if now.saturating_sub(self.last_check_ms) < 30 {
            return;
        }
        self.last_check_ms = now;
        let h = self.window_at_point(x, y);
        if h == self.hovered {
            return;
        }
        self.hovered = h;
        self.hover_rect = if h != NULL_HWND {
            window::get_window_rect(h).unwrap_or_default()
        } else {
            Rect::default()
        };
        self.render();
    }

    pub fn on_left_click_at(&mut self, x: i32, y: i32) -> bool {
        let h = self.window_at_point(x, y);
        if h != NULL_HWND {
            self.selected = Some(h);
            true
        } else {
            self.cancelled = true;
            false
        }
    }

    pub fn on_cancel(&mut self) {
        self.cancelled = true;
    }

    fn window_at_point(&self, x: i32, y: i32) -> HWND {
        let mut h = window::window_from_point(x, y);
        if h == NULL_HWND || h == self.hwnd || h == self.owner || is_ignored(h) {
            h = NULL_HWND;
            window::enum_windows(|cand| {
                if cand == self.hwnd || cand == self.owner || is_ignored(cand) {
                    return true;
                }
                if let Some(r) = window::get_window_rect(cand) {
                    if r.contains(x, y) {
                        h = cand;
                        return false;
                    }
                }
                true
            });
        }
        if h != NULL_HWND {
            h = window::get_ancestor_root(h);
            if h == self.hwnd || h == self.owner || is_ignored(h) {
                h = NULL_HWND;
            }
        }
        h
    }

    fn render(&mut self) {
        let w = self.screen.width();
        let h = self.screen.height();
        if w <= 0 || h <= 0 || self.bits.is_null() {
            return;
        }
        // 清屏：scrim = 纯黑 alpha 0x70（黑底预乘后 RGB 全 0）
        for chunk in self.pixels.chunks_exact_mut(4) {
            chunk[0] = 0;
            chunk[1] = 0;
            chunk[2] = 0;
            chunk[3] = 0x70;
        }
        let r = self.hover_rect;
        if r.valid() {
            // 挖空目标区域（底向上行序：h - 1 - y）
            let x0 = (r.left - self.screen.left).max(0);
            let y0 = (r.top - self.screen.top).max(0);
            let x1 = (r.right - self.screen.left).min(w);
            let y1 = (r.bottom - self.screen.top).min(h);
            for y in y0..y1 {
                let row = ((h - 1 - y) * w + x0) as usize * 4;
                let end = row + ((x1 - x0).max(0) as usize) * 4;
                if end <= self.pixels.len() {
                    for b in self.pixels[row..end].iter_mut() {
                        *b = 0;
                    }
                }
            }
            // 蓝色四角标
            let b = t::px(2, 96).max(2);
            let arm = t::px(48, 96);
            fill_pixel_rect(&mut self.pixels, w, h, x0, y0, (x1 - x0).min(arm), b, 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x0, y0, b, (y1 - y0).min(arm), 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x1 - (x1 - x0).min(arm), y0, (x1 - x0).min(arm), b, 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x1 - b, y0, b, (y1 - y0).min(arm), 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x0, y1 - b, (x1 - x0).min(arm), b, 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x0, y1 - (y1 - y0).min(arm), b, (y1 - y0).min(arm), 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x1 - (x1 - x0).min(arm), y1 - b, (x1 - x0).min(arm), b, 0xFF, 0x84, 0x0A, 255);
            fill_pixel_rect(&mut self.pixels, w, h, x1 - b, y1 - (y1 - y0).min(arm), b, (y1 - y0).min(arm), 0xFF, 0x84, 0x0A, 255);
        }

        // HUD
        let dpi = window::get_dpi_for_window(self.owner).max(96);
        let hud_w = t::px(304, dpi);
        let hud_h = t::px(96, dpi);
        let mut hud_x = t::px(16, dpi);
        let hud_y = t::px(32, dpi);
        if r.valid() {
            let hud = Rect {
                left: self.screen.left + hud_x,
                top: self.screen.top + hud_y,
                right: self.screen.left + hud_x + hud_w,
                bottom: self.screen.top + hud_y + hud_h,
            };
            if hud.intersects(&r) {
                let right_x = w - hud_w - t::px(16, dpi);
                if right_x > 0 {
                    let hud_right = Rect {
                        left: self.screen.left + right_x,
                        top: hud.top,
                        right: self.screen.left + right_x + hud_w,
                        bottom: hud.bottom,
                    };
                    if !hud_right.intersects(&r) {
                        hud_x = right_x;
                    }
                }
            }
        }
        self.hud_rect = Rect {
            left: self.screen.left + hud_x,
            top: self.screen.top + hud_y,
            right: self.screen.left + hud_x + hud_w,
            bottom: self.screen.top + hud_y + hud_h,
        };
        fill_pixel_rect(
            &mut self.pixels,
            w,
            h,
            hud_x,
            hud_y,
            hud_w.min(w - hud_x),
            hud_h.min(h - hud_y),
            (t::TITLE_BG & 0xFF) as u8,
            ((t::TITLE_BG >> 8) & 0xFF) as u8,
            ((t::TITLE_BG >> 16) & 0xFF) as u8,
            255,
        );

        // 先写入背景像素，再用 GDI 直接绘制 HUD 文字（alpha 保持 255，不再二次覆盖）
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.pixels.as_ptr(),
                self.bits,
                self.pixels.len(),
            );
        }
        let mut title = if self.hovered != NULL_HWND {
            window::get_window_text(self.hovered)
        } else {
            "移动鼠标选择目标".to_string()
        };
        if title.chars().count() > 32 {
            title = title.chars().take(30).collect::<String>() + "…";
        }
        let meta = if self.hovered != NULL_HWND {
            format!("{} × {} px  ·  左键确认 / Esc 取消", r.width(), r.height())
        } else {
            "尚未命中任何窗口".to_string()
        };
        let s = t::scale(dpi);
        let font = gdi::create_font((12.0 * s).round() as i32, 500, t::FONT_FAMILY);
        let old = gdi::select_object(self.dc, HGDIOBJ(font.0));
        gdi::set_bk_mode_transparent(self.dc);
        gdi::set_text_color(self.dc, t::TEXT1);
        gdi::text_out(self.dc, hud_x + t::px(14, dpi), hud_y + t::px(12, dpi), &title);
        let font_sm = gdi::create_font((9.5 * s).round() as i32, 400, t::FONT_FAMILY);
        gdi::select_object(self.dc, HGDIOBJ(font_sm.0));
        gdi::set_text_color(self.dc, t::TEXT3);
        gdi::text_out(self.dc, hud_x + t::px(14, dpi), hud_y + t::px(44, dpi), &meta);
        if !old.0.is_null() {
            gdi::select_object(self.dc, old);
        }
        gdi::delete_object(HGDIOBJ(font.0));
        gdi::delete_object(HGDIOBJ(font_sm.0));

        gdi::update_layered_rgba(
            self.hwnd,
            self.screen.left,
            self.screen.top,
            w,
            h,
            self.dc,
        );
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        unsafe { let _ = ReleaseCapture(); }
        if !self.old_bmp.0.is_null() {
            gdi::select_object(self.dc, self.old_bmp);
            self.old_bmp = HGDIOBJ::default();
        }
        if !self.bmp.0.is_null() {
            gdi::delete_object(HGDIOBJ(self.bmp.0));
            self.bmp = HBITMAP::default();
        }
        if !self.dc.0.is_null() {
            gdi::delete_dc(self.dc);
            self.dc = HDC::default();
        }
        window::destroy_window(self.hwnd);
        self.hwnd = NULL_HWND;
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_pixel_rect(
    buf: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    b: u8,
    g: u8,
    r: u8,
    a: u8,
) {
    let x0 = x.max(0).min(w);
    let y0 = y.max(0).min(h);
    let x1 = (x + rw).max(0).min(w);
    let y1 = (y + rh).max(0).min(h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for py in y0..y1 {
        let row = ((h - 1 - py) * w + x0) as usize * 4;
        for px in 0..(x1 - x0) as usize {
            let idx = row + px * 4;
            if idx + 4 <= buf.len() {
                buf[idx] = b;
                buf[idx + 1] = g;
                buf[idx + 2] = r;
                buf[idx + 3] = a;
            }
        }
    }
}

fn is_ignored_shell_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

fn is_ignored(h: HWND) -> bool {
    if !window::is_window_visible(h) || window::is_iconic(h) {
        return true;
    }
    // 本进程窗口（面板/黑底板/宿主窗/拾取遮罩及未来新增窗口）按 PID 权威排除，不维护易漏的类名硬编码清单
    if window::is_own_process_window(h) {
        return true;
    }
    // cloaked 窗口（如后台挂起的 UWP 幽灵窗）虽然 IsWindowVisible=true 但屏幕上看不见，不可拾取
    if crate::win32::dwm::is_cloaked(h) {
        return true;
    }
    let cls = window::get_window_class(h);
    if window::is_internal_class(&cls) || is_ignored_shell_class(&cls) {
        return true;
    }
    let ex = window::get_window_ex_style(h);
    (ex & WS_EX_TRANSPARENT_VALUE) != 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn ignores_system_shell_classes_only_here() {
        assert!(super::is_ignored_shell_class("Shell_TrayWnd"));
        assert!(super::is_ignored_shell_class("Progman"));
        assert!(!super::is_ignored_shell_class("Notepad"));
        assert!(!super::is_ignored_shell_class("Chrome_WidgetWin_1"));
    }

    #[test]
    fn event_point_keeps_signed_client_coordinates() {
        use windows::Win32::Foundation::LPARAM;
        // x=-100, y=-30 打包为 WM_MOUSEMOVE 的 lParam（高/低 16 位有符号）
        let packed = (((-30i32 as u16) as isize) << 16) | ((-100i32 as u16) as isize);
        assert_eq!(super::event_point(LPARAM(packed), (-2560, 0)), (-2660, -30));
        let packed2 = ((15isize) << 16) | 42;
        assert_eq!(super::event_point(LPARAM(packed2), (1400, 680)), (1442, 695));
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
