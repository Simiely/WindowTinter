//! GDI+ 抗锯齿绘图的安全封装（圆角矩形、胶囊、圆钮与图标折线）。
use std::sync::OnceLock;

use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::GdiPlus::*;

use super::window::Rect;

#[inline]
fn argb(colorref: u32) -> u32 {
    // COLORREF = 0x00BBGGRR → GDI+ ARGB = 0xAARRGGBB
    0xFF00_0000 | ((colorref & 0xFF) << 16) | (colorref & 0xFF00) | ((colorref >> 16) & 0xFF)
}

fn ensure_startup() {
    static TOKEN: OnceLock<usize> = OnceLock::new();
    TOKEN.get_or_init(|| unsafe {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: false.into(),
            SuppressExternalCodecs: false.into(),
        };
        if GdiplusStartup(&mut token, &input, std::ptr::null_mut()).0 == 0 {
            token
        } else {
            0
        }
    });
}

pub struct Canvas {
    g: *mut GpGraphics,
}

unsafe fn round_path(x: i32, y: i32, w: i32, h: i32, radius: i32) -> *mut GpPath {
    let mut path: *mut GpPath = std::ptr::null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 || path.is_null() {
        return std::ptr::null_mut();
    }
    let r = radius.max(0).min(w / 2).min(h / 2);
    let d = 2 * r;
    if d <= 0 {
        GdipAddPathRectangleI(path, x, y, w, h);
    } else {
        GdipAddPathArcI(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArcI(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArcI(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArcI(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
    }
    path
}

impl Canvas {
    pub fn new(hdc: HDC) -> Option<Self> {
        ensure_startup();
        unsafe {
            let mut g: *mut GpGraphics = std::ptr::null_mut();
            if GdipCreateFromHDC(hdc, &mut g).0 != 0 || g.is_null() {
                return None;
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            Some(Self { g })
        }
    }

    pub fn fill_rect(&self, r: Rect, colorref: u32) {
        if !r.valid() {
            return;
        }
        unsafe {
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(argb(colorref), &mut brush).0 == 0 && !brush.is_null() {
                GdipFillRectangleI(self.g, brush as *mut GpBrush, r.left, r.top, r.width(), r.height());
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn fill_round_rect(&self, r: Rect, radius: i32, colorref: u32) {
        if !r.valid() {
            return;
        }
        unsafe {
            let path = round_path(r.left, r.top, r.width(), r.height(), radius);
            if path.is_null() {
                return;
            }
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(argb(colorref), &mut brush).0 == 0 && !brush.is_null() {
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn stroke_round_rect(&self, r: Rect, radius: i32, colorref: u32, width: f32) {
        if !r.valid() {
            return;
        }
        unsafe {
            let path = round_path(r.left, r.top, r.width(), r.height(), radius);
            if path.is_null() {
                return;
            }
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(argb(colorref), width.max(0.8), UnitPixel, &mut pen).0 == 0 && !pen.is_null() {
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_circle(&self, cx: i32, cy: i32, diameter: i32, colorref: u32) {
        if diameter <= 0 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 || path.is_null() {
                return;
            }
            GdipAddPathEllipseI(path, cx - diameter / 2, cy - diameter / 2, diameter, diameter);
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(argb(colorref), &mut brush).0 == 0 && !brush.is_null() {
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn line(&self, x1: i32, y1: i32, x2: i32, y2: i32, colorref: u32, width: f32) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(argb(colorref), width.max(0.8), UnitPixel, &mut pen).0 == 0 && !pen.is_null() {
                let mut path: *mut GpPath = std::ptr::null_mut();
                if GdipCreatePath(FillModeAlternate, &mut path).0 == 0 && !path.is_null() {
                    GdipAddPathLineI(path, x1, y1, x2, y2);
                    GdipDrawPath(self.g, pen, path);
                    GdipDeletePath(path);
                }
                GdipDeletePen(pen);
            }
        }
    }

    pub fn polyline(&self, pts: &[(i32, i32)], colorref: u32, width: f32) {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() - 1 {
            self.line(pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, colorref, width);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if !self.g.is_null() {
            unsafe { GdipDeleteGraphics(self.g) };
            self.g = std::ptr::null_mut();
        }
    }
}
