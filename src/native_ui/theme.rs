use super::render::rgb;

pub const PANEL_BG: u32 = rgb(24, 27, 34);      // #181B22
pub const CARD_BG: u32 = rgb(33, 37, 46);       // #21252E
pub const CARD_HOVER: u32 = rgb(40, 45, 55);
pub const CARD_EXP: u32 = rgb(37, 42, 53);
pub const SURFACE: u32 = rgb(33, 37, 46);
pub const INSET: u32 = rgb(17, 19, 24);
pub const LINE: u32 = rgb(52, 58, 72);
pub const LINE_SOFT: u32 = rgb(40, 45, 57);

pub const TEXT1: u32 = rgb(242, 244, 248);
pub const TEXT2: u32 = rgb(164, 173, 188);
pub const TEXT3: u32 = rgb(112, 121, 136);

pub const ACCENT: u32 = rgb(76, 141, 255);
pub const ACCENT_HOVER: u32 = rgb(104, 160, 255);
pub const ACCENT_SOFT: u32 = rgb(32, 45, 72);   // 与面板底色预混合后的不透明蓝，不损 ClearType
pub const ACCENT_TEXT: u32 = rgb(140, 186, 255);

pub const GREEN: u32 = rgb(52, 211, 153);
pub const AMBER: u32 = rgb(251, 191, 36);
pub const RED: u32 = rgb(248, 113, 113);
pub const AMBER_SOFT: u32 = rgb(58, 45, 22);
pub const SWITCH_OFF: u32 = rgb(76, 86, 106);
pub const WHITE: u32 = rgb(255, 255, 255);
