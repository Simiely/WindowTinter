use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, UPDATE_LAYERED_WINDOW_FLAGS};

use super::window::Rect;

pub const ULW_ALPHA: UPDATE_LAYERED_WINDOW_FLAGS = UPDATE_LAYERED_WINDOW_FLAGS(0x0000_0002);
pub const DSTINVERT: u32 = 0x0055_0009;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BlendFunction {
    pub blend_op: u8,
    pub blend_flags: u8,
    pub source_constant_alpha: u8,
    pub alpha_format: u8,
}

/// 创建不透明纯黑 32bpp DIB 位图（供 UpdateLayeredWindow 使用）
pub fn create_black_bitmap(w: i32, h: i32) -> Option<HBITMAP> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default(); 1],
    };
    let mut bits = core::ptr::null_mut();
    let hbmp = unsafe {
        CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
    }
    .ok()?;
    if !bits.is_null() {
        unsafe {
            core::ptr::write_bytes(bits, 0u8, (w * h * 4) as usize);
        }
    }
    Some(hbmp)
}

pub fn update_layered_black(h: HWND, x: i32, y: i32, w: i32, hgt: i32, hbmp: HBITMAP) -> bool {
    let hdc_screen = unsafe { GetDC(None) };
    if hdc_screen.0.is_null() {
        return false;
    }
    let hdc_mem = unsafe { CreateCompatibleDC(hdc_screen) };
    if hdc_mem.0.is_null() {
        let _ = unsafe { ReleaseDC(None, hdc_screen) };
        return false;
    }
    let old = unsafe { SelectObject(hdc_mem, hbmp) };
    let blend = BlendFunction {
        blend_op: 0,
        blend_flags: 0,
        source_constant_alpha: 255,
        alpha_format: 0,
    };
    let pt_dst = POINT { x, y };
    let sz = SIZE { cx: w, cy: hgt };
    let pt_src = POINT { x: 0, y: 0 };
    let ok = unsafe {
        UpdateLayeredWindow(
            h,
            hdc_screen,
            Some(&pt_dst),
            Some(&sz),
            hdc_mem,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend as *const BlendFunction as *const BLENDFUNCTION),
            ULW_ALPHA,
        )
    }
    .is_ok();
    if !old.0.is_null() {
        let _ = unsafe { SelectObject(hdc_mem, old) };
    }
    unsafe {
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
    }
    ok
}

pub fn update_layered_rgba(
    h: HWND,
    dst_x: i32,
    dst_y: i32,
    w: i32,
    hgt: i32,
    hdc_mem: HDC,
) -> bool {
    let blend = BlendFunction {
        blend_op: 0,
        blend_flags: 0,
        source_constant_alpha: 255,
        alpha_format: 1, // AC_SRC_ALPHA
    };
    let pt_dst = POINT { x: dst_x, y: dst_y };
    let sz = SIZE { cx: w, cy: hgt };
    let pt_src = POINT { x: 0, y: 0 };
    unsafe {
        UpdateLayeredWindow(
            h,
            HDC::default(),
            Some(&pt_dst),
            Some(&sz),
            hdc_mem,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend as *const BlendFunction as *const BLENDFUNCTION),
            ULW_ALPHA,
        )
    }
    .is_ok()
}

pub fn create_round_rect_rgn(w: i32, h: i32, radius: i32) -> HRGN {
    if radius > 0 {
        let r = radius.min(w / 2).min(h / 2);
        unsafe { CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r) }
    } else {
        unsafe { CreateRectRgn(0, 0, w, h) }
    }
}

pub fn set_window_rgn(h: HWND, rgn: HRGN) -> bool {
    unsafe { SetWindowRgn(h, rgn, true) == 1 }
}

pub fn delete_object(obj: HGDIOBJ) {
    if !obj.0.is_null() {
        let _ = unsafe { DeleteObject(obj) };
    }
}

pub fn get_window_dc(h: HWND) -> HDC {
    unsafe { GetWindowDC(h) }
}

pub fn get_dc(h: HWND) -> HDC {
    unsafe { GetDC(h) }
}

pub fn release_dc(h: HWND, dc: HDC) {
    if !dc.0.is_null() {
        let _ = unsafe { ReleaseDC(h, dc) };
    }
}

pub fn create_compatible_dc(dc: HDC) -> HDC {
    unsafe { CreateCompatibleDC(dc) }
}

pub fn delete_dc(dc: HDC) {
    if !dc.0.is_null() {
        let _ = unsafe { DeleteDC(dc) };
    }
}

pub fn select_object(dc: HDC, obj: HGDIOBJ) -> HGDIOBJ {
    unsafe { SelectObject(dc, obj) }
}

pub fn create_compatible_bitmap(dc: HDC, w: i32, h: i32) -> HBITMAP {
    unsafe { CreateCompatibleBitmap(dc, w, h) }
}

pub fn create_solid_brush(rgb: u32) -> HBRUSH {
    unsafe { CreateSolidBrush(COLORREF(rgb)) }
}

pub fn fill_rect(dc: HDC, r: &Rect, rgb: u32) {
    let brush = create_solid_brush(rgb);
    let wr = r.to_win();
    unsafe { FillRect(dc, &wr, brush) };
    delete_object(HGDIOBJ(brush.0));
}

pub fn frame_rect(dc: HDC, r: &Rect, rgb: u32) {
    let brush = create_solid_brush(rgb);
    let wr = r.to_win();
    unsafe { FrameRect(dc, &wr, brush) };
    delete_object(HGDIOBJ(brush.0));
}

pub fn set_bk_mode_transparent(dc: HDC) {
    let _ = unsafe { SetBkMode(dc, TRANSPARENT) };
}

pub fn set_text_color(dc: HDC, rgb: u32) -> u32 {
    unsafe { SetTextColor(dc, COLORREF(rgb)).0 }
}

pub fn create_font(height: i32, weight: i32, face: &str) -> HFONT {
    let f = super::to_wide(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            windows::core::PCWSTR(f.as_ptr()),
        )
    }
}

pub fn text_out(dc: HDC, x: i32, y: i32, text: &str) {
    let w = super::to_wide(text);
    let _ = unsafe { TextOutW(dc, x, y, &w[..w.len() - 1]) };
}

pub fn text_size(dc: HDC, text: &str) -> (i32, i32) {
    let w = super::to_wide(text);
    let mut sz = SIZE::default();
    let ok = unsafe { GetTextExtentPoint32W(dc, &w[..w.len() - 1], &mut sz) };
    if ok.as_bool() {
        (sz.cx, sz.cy)
    } else {
        (0, 0)
    }
}

pub fn bit_blt(dst: HDC, x: i32, y: i32, src: HDC, sx: i32, sy: i32, w: i32, h: i32, rop: u32) -> bool {
    unsafe { BitBlt(dst, x, y, w, h, src, sx, sy, ROP_CODE(rop)) }.is_ok()
}

pub fn stretch_blt(
    dst: HDC,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    src: HDC,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
) -> bool {
    let _ = unsafe { SetStretchBltMode(dst, HALFTONE) };
    unsafe { StretchBlt(dst, x, y, w, h, src, sx, sy, sw, sh, SRCCOPY) }.as_bool()
}

pub fn pat_blt_invert(dc: HDC, x: i32, y: i32, w: i32, h: i32) -> bool {
    unsafe { PatBlt(dc, x, y, w, h, ROP_CODE(DSTINVERT)) }.as_bool()
}


/// 从 32bpp BGRA（自下而上）创建 DIB 位图（UI 线程持有）
pub fn create_dib_from_bgra(w: i32, h: i32, bgra: &[u8]) -> Option<HBITMAP> {
    if w <= 0 || h <= 0 || bgra.len() < (w * h * 4) as usize {
        return None;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default(); 1],
    };
    let mut bits = core::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if !bits.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len()) };
    }
    Some(bmp)
}
