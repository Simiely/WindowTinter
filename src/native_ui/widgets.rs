use crate::win32::window::Rect;

use super::render::{HAlign, RenderContext, TextStyle};
use super::theme as t;

#[derive(Clone, Copy)]
pub enum BtnKind {
    Primary,
    Secondary,
    Danger,
}

pub fn switch(ctx: &mut RenderContext, r: Rect, on: bool, hover: bool) {
    let bg = if on { if hover { t::ACCENT_HOVER } else { t::ACCENT } } else { t::SWITCH_OFF };
    ctx.fill_round(r, (r.height() as f32) / 2.0, bg, 1.0);
    let pad = (r.height() as f32 * 0.16).round();
    let d = ((r.height() as f32) - pad * 2.0).max(6.0);
    let rad = d / 2.0;
    let cx = if on { r.right as f32 - pad - rad } else { r.left as f32 + pad + rad };
    let cy = r.top + r.height() / 2;
    ctx.fill_circle(cx.round() as i32, cy, rad, t::WHITE, 1.0);
}

pub fn slider(ctx: &mut RenderContext, r: Rect, value: i32, max: i32, hover: bool) {
    let track_h = ctx.px(4).max(2);
    let cy = r.top + r.height() / 2;
    let track = Rect { left: r.left, top: cy - track_h / 2, right: r.right, bottom: cy + track_h / 2 };
    ctx.fill_round(track, track_h as f32 / 2.0, t::INSET, 1.0);
    let frac = (value.clamp(0, max.max(1)) as f32 / max.max(1) as f32).min(1.0);
    let fw = (track.width() as f32 * frac).round() as i32;
    if fw > 0 {
        let fr = Rect { left: track.left, top: track.top, right: (track.left + fw).min(track.right), bottom: track.bottom };
        ctx.fill_round(fr, track_h as f32 / 2.0, t::ACCENT, 1.0);
    }
    let kx = track.left + fw.clamp(0, track.width());
    ctx.fill_circle(kx, cy, ctx.px(7) as f32, if hover { t::ACCENT_HOVER } else { t::ACCENT }, 1.0);
    ctx.fill_circle(kx, cy, ctx.px(3) as f32, t::WHITE, 1.0);
}

pub fn value_pill(ctx: &mut RenderContext, r: Rect, s: &str) {
    ctx.fill_round(r, ctx.px(6) as f32, t::INSET, 1.0);
    ctx.stroke_round(r, ctx.px(6) as f32, t::LINE_SOFT, 1, 1.0);
    ctx.text(r, s, TextStyle::SMALL, t::TEXT1, HAlign::Center);
}

pub fn button(ctx: &mut RenderContext, r: Rect, label: &str, kind: BtnKind, hover: bool) {
    match kind {
        BtnKind::Primary => {
            ctx.fill_round(r, ctx.px(9) as f32, if hover { t::ACCENT_HOVER } else { t::ACCENT }, 1.0);
            ctx.text(r, label, TextStyle::BODY_MED, t::WHITE, HAlign::Center);
        }
        BtnKind::Secondary => {
            ctx.fill_round(r, ctx.px(8) as f32, if hover { t::CARD_HOVER } else { t::SURFACE }, 1.0);
            ctx.stroke_round(r, ctx.px(8) as f32, t::LINE, 1, 1.0);
            ctx.text(r, label, TextStyle::BODY, t::TEXT1, HAlign::Center);
        }
        BtnKind::Danger => {
            ctx.fill_round(r, ctx.px(8) as f32, if hover { t::CARD_HOVER } else { t::SURFACE }, 1.0);
            ctx.stroke_round(r, ctx.px(8) as f32, if hover { t::RED } else { t::LINE }, 1, 1.0);
            ctx.text(r, label, TextStyle::BODY, if hover { t::RED } else { t::TEXT2 }, HAlign::Center);
        }
    }
}

/// 标签胶囊，返回右边缘 X，供顺序排列多个标签
pub fn tag_pill(ctx: &mut RenderContext, left_x: i32, center_y: i32, text: &str, fg: u32, bg: u32) -> i32 {
    let h = ctx.px(18).max(14);
    let pad = ctx.px(7);
    let tw = ctx.measure(text, TextStyle::SMALL);
    let w = tw + pad * 2;
    let r = Rect { left: left_x, top: center_y - h / 2, right: left_x + w, bottom: center_y + h / 2 };
    ctx.fill_round(r, h as f32 / 2.0, bg, 1.0);
    ctx.text(r, text, TextStyle::SMALL, fg, HAlign::Center);
    r.right
}

pub fn switch_pill_row(ctx: &mut RenderContext, r: Rect, on: bool) {
    let sw_w = ctx.px(36);
    let sw_h = ctx.px(20);
    let sr = Rect { left: r.right - sw_w, top: r.top + (r.height() - sw_h) / 2, right: r.right, bottom: r.top + (r.height() + sw_h) / 2 };
    switch(ctx, sr, on, false);
}

/// 面板左上角 Logo：与 app.ico（方案 A2 钢灰蓝弯月星夜）同一几何比例缩放绘制
pub fn icon_moon_logo(ctx: &mut RenderContext, r: Rect) {
    use super::render::rgb;
    let w = r.width() as f32;
    let cx = r.left + r.width() / 2;
    let cy = r.top + r.height() / 2;
    let border_col = rgb(0x5F, 0x76, 0x99);
    let inner_bg = rgb(0x1D, 0x24, 0x30);
    let moon_white = rgb(0xF6, 0xF8, 0xFC);
    let dot_col = rgb(0x81, 0x98, 0xBC);

    ctx.fill_round(r, w * (31.0 / 242.0), border_col, 1.0);
    let inset = (w * (6.0 / 242.0)).round() as i32;
    let inner = Rect { left: r.left + inset, top: r.top + inset, right: r.right - inset, bottom: r.bottom - inset };
    ctx.fill_round(inner, w * (26.0 / 230.0), inner_bg, 1.0);

    // 弯月（外圆 - 右上内圆裁切，比例对应 242x242 内框）
    let mx = (cx as f32 - w * (4.0 / 242.0)).round() as i32;
    let my = (cy as f32 + w * (4.0 / 242.0)).round() as i32;
    let outer_r = w * (68.0 / 242.0);
    ctx.fill_circle(mx, my, outer_r, moon_white, 1.0);
    let cut_x = (cx as f32 + w * (18.0 / 242.0)).round() as i32;
    let cut_y = (cy as f32 - w * (18.0 / 242.0)).round() as i32;
    ctx.fill_circle(cut_x, cut_y, w * (61.0 / 242.0), inner_bg, 1.0);

    // 右上小光点
    let dot_x = (cx as f32 + w * (44.0 / 242.0)).round() as i32;
    let dot_y = (cy as f32 - w * (46.0 / 242.0)).round() as i32;
    ctx.fill_circle(dot_x, dot_y, (w * (12.5 / 242.0)).max(1.5), dot_col, 1.0);
}

pub fn icon_crosshair(ctx: &mut RenderContext, cx: i32, cy: i32, r: i32, color: u32) {
    ctx.stroke_circle(cx, cy, r as f32 * 0.68, color, 1.8, 1.0);
    let inner = (r as f32 * 0.28) as i32;
    ctx.line(cx - r, cy, cx - inner, cy, color, 1.8, 1.0);
    ctx.line(cx + inner, cy, cx + r, cy, color, 1.8, 1.0);
    ctx.line(cx, cy - r, cx, cy - inner, color, 1.8, 1.0);
    ctx.line(cx, cy + inner, cx, cy + r, color, 1.8, 1.0);
}

pub fn icon_gear(ctx: &mut RenderContext, cx: i32, cy: i32, r: i32, color: u32) {
    ctx.stroke_circle(cx, cy, r as f32 * 0.32, color, 1.6, 1.0);
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        let r0 = r as f32 * 0.55;
        let r1 = r as f32 * 0.88;
        let x0 = cx as f32 + ang.cos() * r0;
        let y0 = cy as f32 + ang.sin() * r0;
        let x1 = cx as f32 + ang.cos() * r1;
        let y1 = cy as f32 + ang.sin() * r1;
        ctx.line(x0.round() as i32, y0.round() as i32, x1.round() as i32, y1.round() as i32, color, 1.7, 1.0);
    }
}

pub fn icon_search(ctx: &mut RenderContext, cx: i32, cy: i32, r: i32, color: u32) {
    ctx.stroke_circle(cx - r / 6, cy - r / 6, r as f32 * 0.6, color, 1.6, 1.0);
    ctx.line(cx + r / 3, cy + r / 3, cx + r, cy + r, color, 1.8, 1.0);
}

pub fn icon_close(ctx: &mut RenderContext, cx: i32, cy: i32, half: i32, color: u32) {
    ctx.line(cx - half, cy - half, cx + half, cy + half, color, 1.5, 1.0);
    ctx.line(cx + half, cy - half, cx - half, cy + half, color, 1.5, 1.0);
}
