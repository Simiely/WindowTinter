//! 深色极简主题：纯色、直角、无渐变/阴影（COLORREF = 0x00BBGGRR）
pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (b << 16) | (g << 8) | r
}

pub const WIN_BG: u32 = rgb(0x1E, 0x1E, 0x1E);
pub const CARD_BG: u32 = rgb(0x26, 0x26, 0x29);
pub const CARD_HOVER_BG: u32 = rgb(0x2D, 0x2D, 0x31);
pub const CARD_SEL_BG: u32 = rgb(0x2C, 0x2F, 0x36);
pub const CONTROL_BG: u32 = rgb(0x2D, 0x2D, 0x30);
pub const CONTROL_HOVER_BG: u32 = rgb(0x38, 0x38, 0x3C);
pub const INSET_BG: u32 = rgb(0x17, 0x17, 0x19);
pub const TITLE_BG: u32 = rgb(0x24, 0x24, 0x27);
pub const FOOTER_BG: u32 = rgb(0x1F, 0x1F, 0x22);
pub const LINE: u32 = rgb(0x3A, 0x3A, 0x3C);
pub const LINE_SOFT: u32 = rgb(0x33, 0x33, 0x35);
pub const TEXT1: u32 = rgb(0xE9, 0xE9, 0xEC);
pub const TEXT2: u32 = rgb(0xA3, 0xA3, 0xAB);
pub const TEXT3: u32 = rgb(0x88, 0x88, 0x8F);
pub const ACCENT: u32 = rgb(0x0A, 0x84, 0xFF);
pub const ACCENT_HOVER: u32 = rgb(0x2F, 0x9B, 0xFF);
pub const DANGER: u32 = rgb(0xFF, 0x45, 0x3A);
pub const OK: u32 = rgb(0x30, 0xD1, 0x58);
pub const WARN: u32 = rgb(0xFF, 0x9F, 0x0A);
pub const OFF: u32 = rgb(0x5A, 0x5A, 0x60);
pub const BADGE_TEXT: u32 = rgb(0x8E, 0xC8, 0xFF);
pub const BADGE_BG: u32 = rgb(0x21, 0x0A, 0x84);
pub const SHOT_PLACEHOLDER: u32 = rgb(0x1B, 0x1E, 0x24);
pub const WHITE: u32 = 0x00FF_FFFF;

pub const FONT_FAMILY: &str = "Microsoft YaHei UI";

pub fn scale(dpi: u32) -> f64 {
    (dpi.max(96) as f64) / 96.0
}

pub fn px(dip: i32, dpi: u32) -> i32 {
    (dip as f64 * scale(dpi)).round() as i32
}
