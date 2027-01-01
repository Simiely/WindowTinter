//! 原生渲染层：不透明 DIB 内存 DC + Direct2D 软件渲染目标（D2D1_ALPHA_MODE_IGNORE）。
//! 经本机像素级实验验证：此组合保留真 ClearType 子像素抗锯齿；不使用透明分层窗、
//! 不使用 PushLayer（两者都会使 ClearType 静默降级为灰度）。
//! 坐标约定：RenderTarget 固定 SetDpi(96, 96)，所有绘制矩形与字体大小均以**物理像素**传入。

use std::collections::HashMap;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win32::to_wide;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size_dip: f32,
    pub weight: i32,
}

impl TextStyle {
    pub const SMALL: Self = Self { size_dip: 10.5, weight: 400 };
    pub const BODY: Self = Self { size_dip: 12.0, weight: 400 };
    pub const BODY_MED: Self = Self { size_dip: 12.0, weight: 600 };
    pub const TITLE: Self = Self { size_dip: 14.0, weight: 600 };
    pub const BRAND: Self = Self { size_dip: 15.0, weight: 600 };
}

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

fn d2d_color(c: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

pub struct ThumbTexture {
    pub bitmap: ID2D1Bitmap,
    pub w: i32,
    pub h: i32,
}

pub struct RenderContext {
    d2d: Option<ID2D1Factory>,
    dw: Option<IDWriteFactory>,
    params: Option<IDWriteRenderingParams>,
    text_aa: D2D1_TEXT_ANTIALIAS_MODE,
    rt: Option<ID2D1DCRenderTarget>,
    pub mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    pub width_px: i32,
    pub height_px: i32,
    dpi: u32,
    brushes: HashMap<u64, ID2D1SolidColorBrush>,
    formats: HashMap<(i32, i32, u8), IDWriteTextFormat>,
    gdi_fonts: HashMap<(i32, i32), HFONT>,
    screen_dc: HDC,
    fault_logged: bool,
}

impl RenderContext {
    /// 渲染依赖（D2D/DirectWrite/系统参数）全部可失败：创建失败时记录一次日志并降级为空绘制，
    /// 不再在绘制路径 `unwrap` panic（否则界面会静默卡死）。
    pub fn new(dpi: u32) -> Self {
        let d2d = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok();
        let dw: Option<IDWriteFactory> = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok();

        let mut params = None;
        let text_aa = unsafe {
            // 尊重用户系统 ClearType 设置：未开启子像素平滑时自动回退灰度
            let mut smoothing_type = FE_FONTSMOOTHINGCLEARTYPE;
            let _ = SystemParametersInfoW(SPI_GETFONTSMOOTHINGTYPE, 0, Some(&mut smoothing_type as *mut u32 as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let aa = if smoothing_type == FE_FONTSMOOTHINGCLEARTYPE { D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE } else { D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE };

            if let Some(dw_ref) = dw.as_ref() {
                if let Ok(sys) = dw_ref.CreateRenderingParams() {
                    params = dw_ref
                        .CreateCustomRenderingParams(
                            sys.GetGamma(),
                            sys.GetEnhancedContrast(),
                            sys.GetClearTypeLevel(),
                            sys.GetPixelGeometry(),
                            DWRITE_RENDERING_MODE_GDI_CLASSIC,
                        )
                        .ok();
                }
            }
            aa
        };

        let screen_dc = unsafe { GetDC(None) };
        let ctx = Self {
            d2d,
            dw,
            params,
            text_aa,
            rt: None,
            mem_dc: unsafe { CreateCompatibleDC(screen_dc) },
            dib: HBITMAP::default(),
            old_obj: HGDIOBJ::default(),
            width_px: 0,
            height_px: 0,
            dpi,
            brushes: HashMap::new(),
            formats: HashMap::new(),
            gdi_fonts: HashMap::new(),
            screen_dc,
            fault_logged: false,
        };
        if ctx.d2d.is_none() || ctx.dw.is_none() || ctx.params.is_none() {
            crate::app::diag::log("render: D2D/DirectWrite 初始化失败，界面绘制降级停用");
            let mut ctx = ctx;
            ctx.fault_logged = true;
            return ctx;
        }
        ctx
    }

    fn log_fault_once(&mut self, msg: &str) {
        if !self.fault_logged {
            self.fault_logged = true;
            crate::app::diag::log(msg);
        }
    }

    pub fn scale(&self) -> f32 {
        self.dpi.max(96) as f32 / 96.0
    }

    pub fn px(&self, dip: i32) -> i32 {
        (dip as f32 * self.dpi.max(96) as f32 / 96.0).round() as i32
    }

    pub fn px_f(&self, dip: f32) -> f32 {
        (dip * self.dpi.max(96) as f32 / 96.0 * 2.0).round() / 2.0
    }

    /// 返回 true 表示重建了渲染目标（旧画刷/位图缓存已失效，调用方需清空缩略图缓存）。
    /// 任一步骤失败都清理半成品、记录一次日志并保持 `rt = None` 降级运行，不 panic。
    pub fn resize_surface(&mut self, w_px: i32, h_px: i32, dpi: u32) -> bool {
        if w_px <= 0 || h_px <= 0 {
            return false;
        }
        if self.d2d.is_none() || self.params.is_none() {
            return false;
        }
        let need_new = self.rt.is_none() || self.width_px != w_px || self.height_px != h_px || self.dpi != dpi;
        self.dpi = dpi;
        if !need_new {
            return false;
        }
        self.brushes.clear();
        unsafe {
            // 释放旧渲染目标与位图，再绑定新 DIB
            self.rt = None;
            if !self.old_obj.0.is_null() {
                let _ = SelectObject(self.mem_dc, self.old_obj);
                self.old_obj = HGDIOBJ::default();
            }
            if !self.dib.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.dib.0));
                self.dib = HBITMAP::default();
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w_px,
                    biHeight: -h_px, // 自上而下
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: (w_px * h_px * 4) as u32,
                    ..Default::default()
                },
                bmiColors: [RGBQUAD::default(); 1],
            };
            let mut bits = core::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                self.log_fault_once("render: CreateDIBSection 失败，界面绘制降级停用");
                return false;
            };
            self.old_obj = SelectObject(self.mem_dc, HGDIOBJ(dib.0));
            self.dib = dib;
            self.width_px = w_px;
            self.height_px = h_px;

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let Some(d2d) = self.d2d.as_ref() else { return false };
            let Ok(rt) = d2d.CreateDCRenderTarget(&props) else {
                self.width_px = 0;
                self.height_px = 0;
                self.log_fault_once("render: CreateDCRenderTarget 失败，界面绘制降级停用");
                return false;
            };
            let rect = RECT { left: 0, top: 0, right: w_px, bottom: h_px };
            if let Err(e) = rt.BindDC(self.mem_dc, &rect) {
                self.width_px = 0;
                self.height_px = 0;
                self.log_fault_once(&format!("render: BindDC 失败（{}），界面绘制降级停用", e.code().0));
                return false;
            }
            rt.SetDpi(96.0, 96.0);
            if let Some(p) = self.params.as_ref() {
                rt.SetTextRenderingParams(Some(p));
            }
            rt.SetTextAntialiasMode(self.text_aa);
            self.rt = Some(rt);
        }
        true
    }

    fn rt(&self) -> Option<&ID2D1DCRenderTarget> {
        self.rt.as_ref()
    }

    pub fn begin_frame(&mut self, clear_rgb: u32) -> bool {
        let Some(rt) = self.rt.as_ref() else { return false };
        unsafe {
            rt.BeginDraw();
            if let Some(p) = self.params.as_ref() {
                rt.SetTextRenderingParams(Some(p));
            }
            rt.SetTextAntialiasMode(self.text_aa);
            rt.Clear(Some(&d2d_color(clear_rgb, 1.0)));
        }
        true
    }

    pub fn end_frame(&self) {
        if let Some(rt) = self.rt.as_ref() {
            let _ = unsafe { rt.EndDraw(None, None) };
        }
    }

    /// 1:1 无损拷贝到非分层窗口 DC（ClearType 像素原样保留）
    pub fn present(&self, hwnd: HWND) {
        if self.width_px <= 0 || self.height_px <= 0 || self.rt.is_none() {
            return;
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let _ = BitBlt(hdc, 0, 0, self.width_px, self.height_px, self.mem_dc, 0, 0, SRCCOPY);
            let _ = EndPaint(hwnd, &ps);
        }
    }

    fn brush(&mut self, color: u32, alpha: f32) -> Option<ID2D1SolidColorBrush> {
        let a_bits = alpha.clamp(0.0, 1.0).to_bits() as u64;
        let key = ((color as u64) << 32) | a_bits;
        if let Some(b) = self.brushes.get(&key) {
            return Some(b.clone());
        }
        let rt = self.rt.as_ref()?;
        let Ok(b) = (unsafe { rt.CreateSolidColorBrush(&d2d_color(color, alpha), None) }) else {
            return None;
        };
        self.brushes.insert(key, b.clone());
        Some(b)
    }

    fn format(&mut self, style: TextStyle, align: HAlign) -> Option<IDWriteTextFormat> {
        let phys_sz = self.px_f(style.size_dip);
        let key_sz = (phys_sz * 10.0).round() as i32;
        let al_key = match align { HAlign::Left => 0, HAlign::Center => 1, HAlign::Right => 2 };
        let key = (key_sz, style.weight, al_key);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        let dw = self.dw.as_ref()?;
        unsafe {
            let face = to_wide("Microsoft YaHei UI");
            let loc = to_wide("zh-cn");
            let Ok(f) = dw.CreateTextFormat(
                PCWSTR(face.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT(style.weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                phys_sz,
                PCWSTR(loc.as_ptr()),
            ) else {
                return None;
            };
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = f.SetTextAlignment(if al_key == 0 { DWRITE_TEXT_ALIGNMENT_LEADING } else if al_key == 1 { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_TRAILING });
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0x2026, delimiterCount: 1 };
            let _ = f.SetTrimming(&trim, None);
            self.formats.insert(key, f.clone());
            Some(f)
        }
    }

    pub fn fill_rect(&mut self, r: crate::win32::window::Rect, color: u32, alpha: f32) {
        if r.width() <= 0 || r.height() <= 0 {
            return;
        }
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let dr = D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 };
        unsafe { rt.FillRectangle(&dr, &b) };
    }

    pub fn fill_round(&mut self, r: crate::win32::window::Rect, radius: f32, color: u32, alpha: f32) {
        if r.width() <= 0 || r.height() <= 0 {
            return;
        }
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 },
            radiusX: radius as f32,
            radiusY: radius as f32,
        };
        unsafe { rt.FillRoundedRectangle(&rr, &b) };
    }

    /// 描边圆角矩形：描边宽度取整为整数物理像素，矩形内缩半像素避免发虚
    pub fn stroke_round(&mut self, r: crate::win32::window::Rect, radius: f32, color: u32, stroke_px: i32, alpha: f32) {
        if r.width() <= 0 || r.height() <= 0 {
            return;
        }
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let sw = (stroke_px.max(1) as f32).round();
        // 内缩半个描边宽度使描边落在整数像素带上（D2D 描边以路径为中心）
        let inset = sw / 2.0;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: r.left as f32 + inset, top: r.top as f32 + inset, right: r.right as f32 - inset, bottom: r.bottom as f32 - inset },
            radiusX: (radius as f32 - inset / 2.0).max(1.0),
            radiusY: (radius as f32 - inset / 2.0).max(1.0),
        };
        unsafe { rt.DrawRoundedRectangle(&rr, &b, sw, None) };
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: f32, color: u32, alpha: f32) {
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx as f32, y: cy as f32 }, radiusX: radius, radiusY: radius };
        unsafe { rt.FillEllipse(&e, &b) };
    }

    pub fn stroke_circle(&mut self, cx: i32, cy: i32, radius: f32, color: u32, width_px: f32, alpha: f32) {
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx as f32, y: cy as f32 }, radiusX: radius, radiusY: radius };
        unsafe { rt.DrawEllipse(&e, &b, width_px, None) };
    }

    pub fn line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width_px: f32, alpha: f32) {
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let p0 = D2D_POINT_2F { x: x1 as f32, y: y1 as f32 };
        let p1 = D2D_POINT_2F { x: x2 as f32, y: y2 as f32 };
        unsafe { let _ = rt.DrawLine(p0, p1, &b, width_px, None); }
    }

    pub fn polyline(&mut self, pts: &[(i32, i32)], color: u32, width_px: f32) {
        for i in 0..pts.len().saturating_sub(1) {
            self.line(pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, color, width_px, 1.0);
        }
    }

    /// Lucide/Feather `refresh-cw` 双弧双弯头刷新图标（D2D 矢量路径 + 圆头/圆角描边）。
    /// box_px 为 24×24 viewBox 映射后的边长（物理像素），支持绕圆心旋转 angle 弧度。
    pub fn draw_refresh_glyph(&mut self, cx: f32, cy: f32, box_px: f32, angle: f32, color: u32, width: f32) {
        use windows::core::Interface;
        if box_px <= 0.0 {
            return;
        }
        let Some(d2d) = self.d2d.as_ref() else { return };
        let Ok(geom) = (unsafe { d2d.CreatePathGeometry() }) else { return };
        let Ok(sink) = (unsafe { geom.Open() }) else { return };

        let s = box_px / 24.0;
        let (ca, sa) = angle.sin_cos();
        let map_grid = |x: f32, y: f32| -> D2D_POINT_2F {
            let lx = x * s;
            let ly = y * s;
            D2D_POINT_2F { x: lx * ca - ly * sa + cx, y: lx * sa + ly * ca + cy }
        };

        // 对应 SVG：M3 12a9 9 0 0 1 15-6.7L21 8 / M21 3v5h-5（中心 (12,12)，半径 9）
        // 上半段角度 180° → atan2(-6.7, 6)（即约 311.9°），下半段绕中心旋转 180°
        let a0 = std::f32::consts::PI;
        let a1 = 2.0 * std::f32::consts::PI + (-6.7f32).atan2(6.0);
        let radius = 9.0f32;
        let mut bez_local = [((0.0f32, 0.0f32), (0.0, 0.0), (0.0, 0.0)); 2];
        for (i, item) in bez_local.iter_mut().enumerate() {
            let s0 = a0 + (a1 - a0) * (i as f32) * 0.5;
            let s1 = a0 + (a1 - a0) * ((i + 1) as f32) * 0.5;
            let r0 = s0;
            let r1 = s1;
            let k = (4.0 / 3.0) * ((r1 - r0) / 4.0).tan() * radius;
            let p0 = (radius * r0.cos(), radius * r0.sin());
            let p3 = (radius * r1.cos(), radius * r1.sin());
            let c1 = (p0.0 - k * r0.sin(), p0.1 + k * r0.cos());
            let c2 = (p3.0 + k * r1.sin(), p3.1 - k * r1.cos());
            *item = (c1, c2, p3);
        }

        for sign in [1.0f32, -1.0f32] {
            let mp = |x: f32, y: f32| map_grid(x * sign, y * sign);
            unsafe {
                sink.BeginFigure(mp(-9.0, 0.0), D2D1_FIGURE_BEGIN_HOLLOW);
                for &(c1, c2, p3) in &bez_local {
                    let seg = D2D1_BEZIER_SEGMENT {
                        point1: mp(c1.0, c1.1),
                        point2: mp(c2.0, c2.1),
                        point3: mp(p3.0, p3.1),
                    };
                    sink.AddBezier(&seg as *const D2D1_BEZIER_SEGMENT);
                }
                // 弧尾沿切线接 L21 8（局部 9, -4）
                sink.AddLine(mp(9.0, -4.0));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);

                // 弯头折线 M21 3v5h-5（局部 9,-9 → 9,-4 → 4,-4）
                sink.BeginFigure(mp(9.0, -9.0), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(mp(9.0, -4.0));
                sink.AddLine(mp(4.0, -4.0));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
        }
        if unsafe { sink.Close() }.is_err() {
            return;
        }

        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        let Ok(ss) = (unsafe { d2d.CreateStrokeStyle(&props, None) }) else { return };
        let Ok(g): windows::core::Result<ID2D1Geometry> = geom.cast() else { return };
        let Some(b) = self.brush(color, 1.0) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        unsafe {
            let _ = rt.DrawGeometry(&g, &b, width.max(1.0), Some(&ss));
        }
    }

    pub fn text(&mut self, r: crate::win32::window::Rect, s: &str, style: TextStyle, color: u32, align: HAlign) {
        self.text_alpha(r, s, style, color, align, 1.0);
    }

    pub fn text_alpha(&mut self, r: crate::win32::window::Rect, s: &str, style: TextStyle, color: u32, align: HAlign, alpha: f32) {
        if r.width() <= 0 || r.height() <= 0 || s.is_empty() {
            return;
        }
        let Some(f) = self.format(style, align) else { return };
        let Some(b) = self.brush(color, alpha) else { return };
        let Some(rt) = self.rt.as_ref() else { return };
        let dr = D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 };
        let u16s: Vec<u16> = s.encode_utf16().collect();
        unsafe { rt.DrawText(&u16s, &f, &dr, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_GDI_CLASSIC) };
    }

    pub fn push_clip(&self, r: crate::win32::window::Rect) {
        let Some(rt) = self.rt.as_ref() else { return };
        let cr = D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 };
        unsafe { let _ = rt.PushAxisAlignedClip(&cr, D2D1_ANTIALIAS_MODE_ALIASED); }
    }

    pub fn pop_clip(&self) {
        if let Some(rt) = self.rt.as_ref() {
            unsafe { let _ = rt.PopAxisAlignedClip(); }
        }
    }

    /// 用 GDI 同参数度量字宽（与 GDI_CLASSIC 度量一致），用于标签胶囊宽度和光标位置
    pub fn measure(&mut self, s: &str, style: TextStyle) -> i32 {
        if s.is_empty() {
            return 0;
        }
        let px_h = -((style.size_dip * self.dpi.max(96) as f32 / 96.0).round() as i32).max(1);
        let key = (px_h, style.weight);
        let hf = if let Some(&h) = self.gdi_fonts.get(&key) {
            h
        } else {
            let face = to_wide("Microsoft YaHei UI");
            let f = unsafe { CreateFontW(px_h, 0, 0, 0, style.weight, 0, 0, 0, 1, 0, 0, 4, 0x70, PCWSTR(face.as_ptr())) };
            self.gdi_fonts.insert(key, f);
            f
        };
        unsafe {
            let old = SelectObject(self.mem_dc, HGDIOBJ(hf.0));
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut sz = windows::Win32::Foundation::SIZE::default();
            let _ = GetTextExtentPoint32W(self.mem_dc, &w, &mut sz);
            if !old.0.is_null() {
                SelectObject(self.mem_dc, old);
            }
            sz.cx
        }
    }

    pub fn create_thumb_texture(&self, w: i32, h: i32, bgra: &[u8]) -> Option<ThumbTexture> {
        if self.rt.is_none() || w <= 0 || h <= 0 {
            return None;
        }
        let bp = D2D1_BITMAP_PROPERTIES {
            // 截图来自 GetDIBits，alpha 字节未写入；缩略图必须忽略 alpha 按不透明绘制
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let rt = self.rt.as_ref()?;
        let b = unsafe { rt.CreateBitmap(D2D_SIZE_U { width: w as u32, height: h as u32 }, Some(bgra.as_ptr() as *const _), (w * 4) as u32, &bp) }.ok()?;
        Some(ThumbTexture { bitmap: b, w, h })
    }

    /// 导出当前内存 DIB 的原始 BGRA 像素（供自动化多 DPI 截图验证使用）
    pub fn dump_bgra(&self) -> Vec<u8> {
        let w = self.width_px;
        let h = self.height_px;
        if self.dib.0.is_null() || w <= 0 || h <= 0 {
            return Vec::new();
        }
        unsafe {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: (w * h * 4) as u32,
                    ..Default::default()
                },
                bmiColors: [RGBQUAD::default(); 1],
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let _ = GetDIBits(self.mem_dc, self.dib, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS);
            buf
        }
    }

    pub fn draw_thumb(&mut self, tex: &ThumbTexture, r: crate::win32::window::Rect) {
        if r.width() <= 0 || r.height() <= 0 {
            return;
        }
        let Some(rt) = self.rt.as_ref() else { return };
        let scale = (r.width() as f32 / tex.w.max(1) as f32).min(r.height() as f32 / tex.h.max(1) as f32);
        let dw = (tex.w as f32 * scale).round() as i32;
        let dh = (tex.h as f32 * scale).round() as i32;
        let dx = r.left + (r.width() - dw) / 2;
        let dy = r.top + (r.height() - dh) / 2;
        let dest = D2D_RECT_F { left: dx as f32, top: dy as f32, right: (dx + dw) as f32, bottom: (dy + dh) as f32 };
        unsafe {
            rt.DrawBitmap(&tex.bitmap, Some(&dest), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        unsafe {
            self.rt = None;
            self.brushes.clear();
            self.formats.clear();
            for (_, f) in self.gdi_fonts.drain() {
                let _ = DeleteObject(HGDIOBJ(f.0));
            }
            if !self.old_obj.0.is_null() {
                let _ = SelectObject(self.mem_dc, self.old_obj);
            }
            if !self.dib.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.dib.0));
            }
            if !self.mem_dc.0.is_null() {
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.0.is_null() {
                let _ = ReleaseDC(None, self.screen_dc);
            }
        }
    }
}
