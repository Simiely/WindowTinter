//! 原生 UI 绘制层：严格复刻已定稿的 HTML 原型（主视图 + 设置抽屉 + 底部提示胶囊）。
//! 所有矩形与滑块轨道均使用整数物理像素；Hit 矩形与绘制矩形由同一布局函数生成，
//! 列表与设置页内部命中区域裁剪到各自可视区，避免穿透误触。

use crate::core::engine::TargetCard;
use crate::win32::window::Rect;

use super::render::{HAlign, RenderContext, TextStyle};
use super::state::{Action, EditField, Hit, HitKind, NativeApp, SliderKind, View, HEADER_H_DIP};
use super::theme as t;
use super::widgets::{self, BtnKind};

const CARD_TITLE: TextStyle = TextStyle { size_dip: 12.5, weight: 600 };
const CARD_SUB: TextStyle = TextStyle { size_dip: 11.0, weight: 400 };
const TINY: TextStyle = TextStyle { size_dip: 10.0, weight: 400 };

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
    Rect { left: l, top: t, right: r, bottom: b }
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = rect(a.left.max(b.left), a.top.max(b.top), a.right.min(b.right), a.bottom.min(b.bottom));
    if r.width() > 0 && r.height() > 0 { Some(r) } else { None }
}

fn inside(pt: (i32, i32), r: Rect) -> bool {
    r.contains(pt.0, pt.1)
}

fn push_btn(hits: &mut Vec<Hit>, clip: Option<Rect>, r: Rect, act: Action) {
    let final_r = match clip {
        Some(c) => intersect(r, c),
        None => Some(r),
    };
    if let Some(fr) = final_r {
        hits.push(Hit { rect: fr, kind: HitKind::Button(act) });
    }
}

fn push_slider(hits: &mut Vec<Hit>, clip: Option<Rect>, r: Rect, kind: SliderKind) {
    // 只裁剪上下，保持 track.left 与 track.width 与绘制轨道完全一致（拖动换算依赖这两个值）
    let clipped = match clip {
        Some(c) => intersect(rect(r.left, r.top.max(c.top), r.right, r.bottom.min(c.bottom)), r),
        None => Some(r),
    };
    if let Some(cr) = clipped {
        hits.push(Hit { rect: cr, kind: HitKind::Slider(kind) });
    }
}

/// 小型状态/属性标签，返回右边缘 X
fn mini_tag(ctx: &mut RenderContext, left_x: i32, center_y: i32, text: &str, fg: u32, bg: u32) -> i32 {
    let h = ctx.px(17).max(14);
    let pad = ctx.px(5);
    let w = ctx.measure(text, CARD_SUB) + pad * 2;
    let r = rect(left_x, center_y - h / 2, left_x + w, center_y + h / 2);
    ctx.fill_round(r, ctx.px(4) as f32, bg, 1.0);
    ctx.text(r, text, CARD_SUB, fg, HAlign::Center);
    r.right
}

fn draw_back_icon(ctx: &mut RenderContext, cx: i32, cy: i32, color: u32) {
    let s = ctx.px(6);
    ctx.line(cx - s, cy, cx + s, cy, color, 1.7, 1.0);
    ctx.polyline(&[(cx - s + ctx.px(5), cy - ctx.px(5)), (cx - s, cy), (cx - s + ctx.px(5), cy + ctx.px(5))], color, 1.7);
}

struct DetailBoxes {
    total_h: i32,
    alias_lbl: Rect,
    alias_box: Rect,
    plate_lbl: Rect,
    plate_box: Rect,
    plate_sync_btn: Option<Rect>,
    corner_lbl: Rect,
    corner_slider: Rect,
    rebind_btn: Option<Rect>,
    link_row: Rect,
    proc_row: Rect,
}

fn detail_boxes(ctx: &RenderContext, card_top: i32, card_left: i32, card_right: i32, plate_custom: bool, bound: bool) -> DetailBoxes {
    let pad_x = ctx.px(12);
    let l = card_left + pad_x;
    let r = card_right - pad_x;
    let row_h = ctx.px(58);
    let detail_top = card_top + row_h;

    let mut y = detail_top + ctx.px(4) + ctx.px(9); // border + grid padding-top
    let lbl_h = ctx.px(20);

    let alias_lbl = rect(l, y, r, y + lbl_h);
    y += lbl_h + ctx.px(4);
    let alias_box = rect(l, y, r, y + ctx.px(30));
    y += ctx.px(30) + ctx.px(10);

    let plate_lbl = rect(l, y, r, y + lbl_h);
    y += lbl_h + ctx.px(5);
    let plate_box = rect(l, y, r, y + ctx.px(50));
    y += ctx.px(50);
    let plate_sync_btn = if plate_custom {
        y += ctx.px(4);
        let w = ctx.px(120);
        let br = rect(r - w, y, r, y + ctx.px(22));
        y += ctx.px(22) + ctx.px(6);
        Some(br)
    } else {
        y += ctx.px(10);
        None
    };

    let corner_lbl = rect(l, y, r, y + lbl_h);
    y += lbl_h + ctx.px(2);
    let corner_slider = rect(l, y, r, y + ctx.px(20));
    y += ctx.px(20) + ctx.px(8);

    let rebind_btn = if !bound {
        let br = rect(l, y, (l + ctx.px(116)).min(r), y + ctx.px(28));
        y += ctx.px(28) + ctx.px(6);
        Some(br)
    } else {
        None
    };

    let link_row = rect(l, y, r, y + ctx.px(26));
    y += ctx.px(26) + ctx.px(4);
    let proc_row = rect(l, y, r, y + ctx.px(16));
    y += ctx.px(16) + ctx.px(11);

    DetailBoxes {
        total_h: y - card_top,
        alias_lbl,
        alias_box,
        plate_lbl,
        plate_box,
        plate_sync_btn,
        corner_lbl,
        corner_slider,
        rebind_btn,
        link_row,
        proc_row,
    }
}

fn filter_card(c: &TargetCard, filter: usize, query: &str) -> bool {
    if filter == 1 && !(c.bound && c.enabled) {
        return false;
    }
    if filter == 2 && c.bound {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    c.display_name.to_lowercase().contains(query)
        || c.window_title.to_lowercase().contains(query)
        || c.process_name.to_lowercase().contains(query)
}

impl NativeApp {
    pub fn draw(&mut self) {
        let w = self.render.width_px;
        let h = self.render.height_px;
        if w <= 0 || h <= 0 {
            return;
        }
        self.hits.clear();
        if !self.render.begin_frame(t::PANEL_BG) {
            return;
        }

        let footer_h = self.render.px(32);
        let footer_top = (h - footer_h).max(self.render.px(120));
        let footer_r = rect(0, footer_top, w, h);

        match self.view {
            View::Main => self.draw_main(w, footer_r),
            View::Settings => self.draw_settings(w, footer_r),
        }

        // 底部状态栏
        let summary = self.engine.summary();
        self.render.fill_rect(footer_r, t::CARD_BG, 1.0);
        self.render.line(0, footer_top, w, footer_top, t::LINE_SOFT, 1.0, 1.0);
        let foot_left = if summary.globally_enabled {
            format!("生效中 {} · 已连接 {}/{}", summary.active_cards, summary.bound, summary.configured)
        } else {
            "已暂停 · 所有窗口保持原样".to_string()
        };
        let foot_right = format!("v{} · 纯 Rust", env!("CARGO_PKG_VERSION"));
        self.render.text(
            rect(self.render.px(16), footer_top, w - self.render.px(140), footer_top + footer_h),
            &foot_left,
            TextStyle::SMALL,
            t::TEXT3,
            HAlign::Left,
        );
        self.render.text(
            rect(w - self.render.px(150), footer_top, w - self.render.px(14), footer_top + footer_h),
            &foot_right,
            TextStyle::SMALL,
            t::TEXT3,
            HAlign::Right,
        );

        self.draw_notice(w, footer_top);
        self.render.end_frame();
        self.update_caret_pos();
    }

    fn draw_main(&mut self, w: i32, footer_r: Rect) {
        let hp = self.hover_pos;
        let header_h = self.render.px(HEADER_H_DIP);

        // ── 头部 ──
        let logo_r = rect(self.render.px(16), self.render.px(11), self.render.px(50), self.render.px(45));
        widgets::icon_moon_logo(&mut self.render, logo_r);
        self.render.text(rect(self.render.px(61), self.render.px(10), w - self.render.px(160), self.render.px(32)), "暗幕", TextStyle::BRAND, t::TEXT1, HAlign::Left);

        let summary = self.engine.summary();
        let hdr_sub = format!("已连接 {}/{} 个窗口", summary.bound, summary.configured);
        self.render.text(rect(self.render.px(61), self.render.px(31), w - self.render.px(160), self.render.px(48)), &hdr_sub, TextStyle::SMALL, t::TEXT3, HAlign::Left);

        // 右侧按钮：最小化、设置、总开关胶囊
        let r_min = rect(w - self.render.px(42), self.render.px(12), w - self.render.px(12), self.render.px(42));
        let r_gear = rect(r_min.left - self.render.px(34), self.render.px(12), r_min.left - self.render.px(4), self.render.px(42));

        if inside(hp, r_min) {
            let pr_8 = self.render.px(8);
            self.render.fill_round(r_min, pr_8 as f32, t::CARD_HOVER, 1.0);
        }
        self.render.line(r_min.left + self.render.px(9), r_min.top + r_min.height() / 2, r_min.right - self.render.px(9), r_min.top + r_min.height() / 2, t::TEXT2, 1.6, 1.0);
        self.hits.push(Hit { rect: r_min, kind: HitKind::Button(Action::HidePanel) });

        if inside(hp, r_gear) {
            let pr_8 = self.render.px(8);
            self.render.fill_round(r_gear, pr_8 as f32, t::CARD_HOVER, 1.0);
        }
        let pr_8 = self.render.px(8);
        widgets::icon_gear(&mut self.render, r_gear.left + r_gear.width() / 2, r_gear.top + r_gear.height() / 2, pr_8, t::TEXT2);
        self.hits.push(Hit { rect: r_gear, kind: HitKind::Button(Action::ToggleSettings) });

        // 总开关胶囊（与 HTML .master-switch 一致：文本 + 迷你滑钮）
        let label = if summary.globally_enabled { "运行中" } else { "已暂停" };
        let mini_w = self.render.px(30);
        let mini_h = self.render.px(17);
        let pill_w = self.render.px(10) + self.render.measure(label, TextStyle::BODY_MED) + self.render.px(7) + mini_w + self.render.px(9);
        let pill_h = self.render.px(28);
        let r_pill = rect(r_gear.left - self.render.px(6) - pill_w, (header_h - pill_h) / 2, r_gear.left - self.render.px(6), (header_h + pill_h) / 2);
        let pill_hov = inside(hp, r_pill);
        self.render.fill_round(r_pill, (pill_h as f32) / 2.0, if summary.globally_enabled { t::ACCENT_SOFT } else { t::SURFACE }, 1.0);
        self.render.stroke_round(r_pill, (pill_h as f32) / 2.0, if pill_hov { t::ACCENT } else { t::LINE_SOFT }, 1, 1.0);
        let text_x = r_pill.left + self.render.px(10);
        self.render.text(rect(text_x, r_pill.top, r_pill.right - mini_w - self.render.px(7), r_pill.bottom), label, TextStyle::SMALL, if summary.globally_enabled { t::ACCENT_TEXT } else { t::TEXT2 }, HAlign::Left);
        let mini_sw = rect(r_pill.right - self.render.px(9) - mini_w, r_pill.top + (pill_h - mini_h) / 2, r_pill.right - self.render.px(9), r_pill.top + (pill_h + mini_h) / 2);
        widgets::switch(&mut self.render, mini_sw, summary.globally_enabled, false);
        self.hits.push(Hit { rect: r_pill, kind: HitKind::Button(Action::ToggleGlobal) });

        // ── 全局默认压暗条 ──
        let gs_top = header_h + self.render.px(2);
        let gs_bot = gs_top + self.render.px(68);
        let gs_r = rect(self.render.px(14), gs_top, w - self.render.px(14), gs_bot);
        let pr_12 = self.render.px(12);
        self.render.fill_round(gs_r, pr_12 as f32, t::SURFACE, 1.0);
        self.render.stroke_round(gs_r, pr_12 as f32, t::LINE_SOFT, 1, 1.0);

        let dot_cy = gs_top + self.render.px(20);
        self.render.fill_circle(gs_r.left + self.render.px(18), dot_cy, self.render.px_f(3.5), if summary.globally_enabled { t::GREEN } else { t::AMBER }, 1.0);

        // Alt + D 徽章（热键注册失败时琥珀色警示，不谎称可用）
        let kbd_label = if self.hotkey_registered { "Alt + D" } else { "Alt+D 冲突" };
        let kbd_w = self.render.measure(kbd_label, TextStyle::SMALL) + self.render.px(12);
        let kbd_r = rect(gs_r.right - self.render.px(13) - kbd_w, gs_top + self.render.px(10), gs_r.right - self.render.px(13), gs_top + self.render.px(29));
        let pr_5 = self.render.px(5);
        if self.hotkey_registered {
            self.render.fill_round(kbd_r, pr_5 as f32, t::INSET, 1.0);
            self.render.stroke_round(kbd_r, pr_5 as f32, t::LINE_SOFT, 1, 1.0);
            self.render.text(kbd_r, kbd_label, TextStyle::SMALL, t::TEXT3, HAlign::Center);
        } else {
            self.render.fill_round(kbd_r, pr_5 as f32, t::AMBER_SOFT, 1.0);
            self.render.stroke_round(kbd_r, pr_5 as f32, t::AMBER, 1, 1.0);
            self.render.text(kbd_r, kbd_label, TextStyle::SMALL, t::AMBER, HAlign::Center);
        }

        let gs_label = if summary.globally_enabled {
            if summary.active_cards > 0 { format!("{} 个目标正在压暗", summary.active_cards) } else { "已开启 · 暂无生效中的窗口".to_string() }
        } else {
            "全局压暗已暂停 · 窗口已恢复原亮度".to_string()
        };
        self.render.text(rect(gs_r.left + self.render.px(28), gs_top + self.render.px(7), kbd_r.left - self.render.px(8), gs_top + self.render.px(33)), &gs_label, TextStyle::BODY_MED, t::TEXT1, HAlign::Left);

        let cap_w = self.render.px(80);
        let val_w = self.render.px(46);
        let val_r = rect(gs_r.right - self.render.px(13) - val_w, gs_top + self.render.px(37), gs_r.right - self.render.px(13), gs_top + self.render.px(59));
        widgets::value_pill(&mut self.render, val_r, &format!("{}%", self.engine.settings.background_alpha));
        self.render.text(rect(gs_r.left + self.render.px(13), val_r.top, gs_r.left + self.render.px(13) + cap_w, val_r.bottom), "全局默认压暗", TextStyle::SMALL, t::TEXT2, HAlign::Left);
        let gtr = rect(gs_r.left + self.render.px(13) + cap_w + self.render.px(8), val_r.top, val_r.left - self.render.px(10), val_r.bottom);
        widgets::slider(&mut self.render, gtr, self.engine.settings.background_alpha, 100, inside(hp, gtr));
        self.hits.push(Hit { rect: gtr, kind: HitKind::Slider(SliderKind::GlobalDim) });

        // ── 拾取主按钮 + 刷新按钮 ──
        let pick_top = gs_bot + self.render.px(10);
        let pick_h = self.render.px(36);
        let ref_w = self.render.px(92);
        let r_ref = rect(w - self.render.px(14) - ref_w, pick_top, w - self.render.px(14), pick_top + pick_h);
        let r_pick = rect(self.render.px(14), pick_top, r_ref.left - self.render.px(8), pick_top + pick_h);
        // 圆角统一为 10px 与主按钮呼应
        let pr_10 = self.render.px(10);
        let hov_ref = inside(hp, r_ref);
        let spin_t = self
            .last_refresh_at
            .map(|t| t.elapsed().as_millis() as f32 / super::state::REFRESH_SPIN_MS as f32)
            .filter(|p| *p < 1.0);
        let spin_angle = spin_t
            .map(|p| {
                let e = if p < 0.5 { 2.0 * p * p } else { 1.0 - (-2.0 * p + 2.0).powi(2) / 2.0 };
                e * std::f32::consts::TAU
            })
            .unwrap_or(0.0);
        let ref_bg = if spin_t.is_some() { t::ACCENT_SOFT } else if hov_ref { t::CARD_HOVER } else { t::SURFACE };
        let ref_border = if spin_t.is_some() || hov_ref { t::ACCENT } else { t::LINE };
        let ref_fg = if spin_t.is_some() || hov_ref { t::ACCENT_TEXT } else { t::TEXT1 };
        self.render.fill_round(r_ref, pr_10 as f32, ref_bg, 1.0);
        self.render.stroke_round(r_ref, pr_10 as f32, ref_border, 1, 1.0);
        let icon_box = self.render.px(15);
        let ref_gap = self.render.px(6);
        let ref_lw = self.render.measure("刷新", TextStyle::BODY_MED);
        let ref_group_w = icon_box + ref_gap + ref_lw;
        let ref_gx = r_ref.left + (r_ref.width() - ref_group_w) / 2;
        let ref_cy = r_ref.top + r_ref.height() / 2;
        let ref_box_px = self.render.px_f(15.0);
        let ref_sw = ref_box_px * (1.95 / 24.0);
        self.render.draw_refresh_glyph(
            (ref_gx + icon_box / 2) as f32,
            ref_cy as f32,
            ref_box_px,
            spin_angle,
            ref_fg,
            ref_sw,
        );
        self.render.text(
            rect(ref_gx + icon_box + ref_gap, r_ref.top, r_ref.right, r_ref.bottom),
            "刷新",
            TextStyle::BODY_MED,
            ref_fg,
            HAlign::Left,
        );
        self.hits.push(Hit { rect: r_ref, kind: HitKind::Button(Action::RefreshShots) });

        let pr_10 = self.render.px(10);
        self.render.fill_round(r_pick, pr_10 as f32, if inside(hp, r_pick) { t::ACCENT_HOVER } else { t::ACCENT }, 1.0);
        let pk_txt = "拾取目标窗口";
        let pk_tw = self.render.measure(pk_txt, TextStyle::BODY_MED);
        let icon_gap = self.render.px(7);
        let group_w = self.render.px(15) + icon_gap + pk_tw;
        let gx = r_pick.left + (r_pick.width() - group_w) / 2;
        let pcy = r_pick.top + r_pick.height() / 2;
        let pr_7 = self.render.px(7);
        widgets::icon_crosshair(&mut self.render, gx + pr_7, pcy, pr_7, t::WHITE);
        self.render.text(rect(gx + self.render.px(15) + icon_gap, r_pick.top, r_pick.right, r_pick.bottom), pk_txt, TextStyle::BODY_MED, t::WHITE, HAlign::Left);
        self.hits.push(Hit { rect: r_pick, kind: HitKind::Button(Action::Pick) });

        // ── 筛选分段 + 搜索按钮 ──
        let f_top = pick_top + pick_h + self.render.px(10);
        let f_h = self.render.px(28);
        let all_n = summary.configured;
        let act_n = summary.active_cards;
        let pen_n = summary.pending;
        let labels = [format!("全部 {}", all_n), format!("生效中 {}", act_n), format!("待激活 {}", pen_n)];
        let mut seg_w = self.render.px(6);
        let mut tab_ws = [0i32; 3];
        for (i, s) in labels.iter().enumerate() {
            tab_ws[i] = self.render.measure(s, TextStyle::BODY) + self.render.px(20);
            seg_w += tab_ws[i];
        }
        let seg_r = rect(self.render.px(14), f_top, self.render.px(14) + seg_w, f_top + f_h);
        let pr_9 = self.render.px(9);
        self.render.fill_round(seg_r, pr_9 as f32, t::INSET, 1.0);
        let mut tx = seg_r.left + self.render.px(3);
        for i in 0..3 {
            let tr = rect(tx, seg_r.top + self.render.px(3), tx + tab_ws[i], seg_r.bottom - self.render.px(3));
            let active = self.filter == i;
            let pr_6 = self.render.px(6);
            if active {
                self.render.fill_round(tr, pr_6 as f32, t::CARD_EXP, 1.0);
            } else if inside(hp, tr) {
                self.render.fill_round(tr, pr_6 as f32, t::SURFACE, 1.0);
            }
            self.render.text(tr, &labels[i], if active { TextStyle::BODY_MED } else { TextStyle::BODY }, if active { t::TEXT1 } else { t::TEXT2 }, HAlign::Center);
            self.hits.push(Hit { rect: tr, kind: HitKind::Button(Action::Filter(i)) });
            tx += tab_ws[i];
        }

        let r_sch = rect(w - self.render.px(42), f_top, w - self.render.px(14), f_top + f_h);
        if self.search_open || inside(hp, r_sch) {
            let pr_8 = self.render.px(8);
            self.render.fill_round(r_sch, pr_8 as f32, t::CARD_HOVER, 1.0);
        }
        let pr_1 = self.render.px(1);
        let pr_7 = self.render.px(7);
        widgets::icon_search(&mut self.render, r_sch.left + r_sch.width() / 2 - pr_1, r_sch.top + r_sch.height() / 2 - pr_1, pr_7, if self.search_open { t::ACCENT_TEXT } else { t::TEXT2 });
        self.hits.push(Hit { rect: r_sch, kind: HitKind::Button(Action::ToggleSearch) });

        // ── 搜索输入框（可选展开） ──
        let mut list_top = f_top + f_h + self.render.px(7);
        self.search_rect = Rect::default();
        if self.search_open {
            let sb_top = f_top + f_h + self.render.px(2);
            let sb_r = rect(self.render.px(14), sb_top, w - self.render.px(14), sb_top + self.render.px(32));
            let focused = self.edit_focus == Some(EditField::Search);
            let pr_9 = self.render.px(9);
            self.render.fill_round(sb_r, pr_9 as f32, t::INSET, 1.0);
            self.render.stroke_round(sb_r, pr_9 as f32, if focused { t::ACCENT } else { t::LINE }, 1, 1.0);
            let pad = self.render.px(10);
            let text_r = rect(sb_r.left + pad, sb_r.top, sb_r.right - pad, sb_r.bottom);
            self.search_rect = text_r;
            self.render.push_clip(text_r);
            if self.search_text.is_empty() && !focused {
                self.render.text(text_r, "搜索窗口名称、别名或进程名…", TextStyle::BODY, t::TEXT3, HAlign::Left);
            } else {
                let sub: String = self.search_text.chars().take(self.cursor_char.min(self.search_text.chars().count())).collect();
                let tw = self.render.measure(&sub, TextStyle::BODY);
                let off = (text_r.left + tw - (text_r.right - pad)).max(0);
                let draw_r = rect(text_r.left - off, text_r.top, text_r.right - off + self.render.px(40), text_r.bottom);
                self.render.text(draw_r, &self.search_text, TextStyle::BODY, t::TEXT1, HAlign::Left);
            }
            self.render.pop_clip();
            push_btn(&mut self.hits, None, text_r, Action::SearchBox);
            list_top = sb_r.bottom + self.render.px(8);
        }

        // ── 目标卡片列表 ──
        let list_bot = footer_r.top - self.render.px(2);
        let list_clip = rect(self.render.px(14), list_top, w - self.render.px(14), list_bot);
        let cards = self.target_cards();
        let query = self.search_text.trim().to_lowercase();

        let mut visible: Vec<TargetCard> = cards.iter().filter(|c| filter_card(c, self.filter, &query)).cloned().collect();
        visible.sort_by_key(|c| c.index);

        let gap = self.render.px(7);
        let card_left = self.render.px(14);
        let card_right = w - self.render.px(14);

        // 预先计算每张卡高度（detail_boxes 用相对 top=0 测量高度，绘制时再按屏幕 card_top 实例化）
        let mut geom: Vec<(usize, i32, i32)> = Vec::with_capacity(visible.len());
        let mut y_acc = self.render.px(2);
        for c in &visible {
            let exp = self.expanded == Some(c.index);
            let db = detail_boxes(&self.render, 0, card_left, card_right, c.backdrop_customized, c.bound);
            let h = if exp { db.total_h } else { self.render.px(58) };
            geom.push((c.index, y_acc, h));
            y_acc += h + gap;
        }
        let total_h = (y_acc - gap + self.render.px(8)).max(0);
        let view_h = (list_bot - list_top).max(0);
        self.list_max_scroll = (total_h - view_h).max(0);

        if self.expand_dirty {
            if let Some(idx) = self.expanded {
                if let Some((_, top_rel, card_h)) = geom.iter().find(|(i, _, _)| *i == idx) {
                    let card_top = *top_rel;
                    let card_bot = card_top + *card_h;
                    if card_top < self.list_scroll {
                        self.list_scroll = card_top - self.render.px(4);
                    } else if card_bot > self.list_scroll + view_h {
                        self.list_scroll = card_bot - view_h + self.render.px(4);
                    }
                }
            }
            self.expand_dirty = false;
        }
        self.list_scroll = self.list_scroll.clamp(0, self.list_max_scroll);

        self.render.push_clip(list_clip);
        if geom.is_empty() {
            let msg1 = if cards.is_empty() { "还没有绑定任何窗口" } else { "当前筛选条件下没有匹配的窗口" };
            let msg2 = if cards.is_empty() { "点击上方「拾取目标窗口」开始" } else { "可尝试切换筛选条件或清空搜索词" };
            let cy = list_top + view_h / 3;
            self.render.text(rect(list_clip.left, cy, list_clip.right, cy + self.render.px(24)), msg1, TextStyle::BODY, t::TEXT3, HAlign::Center);
            self.render.text(rect(list_clip.left, cy + self.render.px(22), list_clip.right, cy + self.render.px(46)), msg2, TextStyle::SMALL, t::TEXT3, HAlign::Center);
        } else {
            // geom 与 visible 同序同长（上方按 visible 顺序构建），直接 zip，避免 O(n²) 查找与 unwrap
            for (c, &(_idx, top_rel, _)) in visible.iter().zip(geom.iter()) {
                let exp = self.expanded == Some(c.index);
                let card_top = top_rel - self.list_scroll + list_top;
                let db = detail_boxes(&self.render, card_top, card_left, card_right, c.backdrop_customized, c.bound);
                let card_h = if exp { db.total_h } else { self.render.px(58) };
                self.draw_card(c, rect(card_left, card_top, card_right, card_top + card_h), exp, &db, list_clip);
            }
        }
        self.render.pop_clip();

        // 滚动条
        if self.list_max_scroll > 0 && view_h > 0 {
            let bar_track = rect(w - self.render.px(6), list_top + self.render.px(2), w - self.render.px(3), list_bot - self.render.px(2));
            let th_h = ((view_h as i64 * bar_track.height() as i64) / total_h.max(1) as i64).max(self.render.px(24) as i64) as i32;
            let th_h = th_h.min(bar_track.height());
            let max_off = (bar_track.height() - th_h).max(1);
            let th_top = bar_track.top + (self.list_scroll as i64 * max_off as i64 / self.list_max_scroll.max(1) as i64) as i32;
            self.render.fill_round(rect(bar_track.left, th_top, bar_track.right, th_top + th_h), (bar_track.width() as f32) / 2.0, t::LINE, 1.0);
        }
    }

    fn draw_card(&mut self, c: &TargetCard, card: Rect, expanded: bool, db: &DetailBoxes, clip: Rect) {
        let hp = self.hover_pos;
        let row_bottom = card.top + self.render.px(58);
        let card_hov = inside(hp, card) && inside(hp, clip);

        let bg = if expanded { t::CARD_EXP } else if card_hov { t::CARD_HOVER } else { t::CARD_BG };
        let pr_13 = self.render.px(13);
        self.render.fill_round(card, pr_13 as f32, bg, 1.0);
        let border_col = if self.selected == Some(c.index) || self.expanded == Some(c.index) { t::ACCENT } else { t::LINE_SOFT };
        self.render.stroke_round(card, pr_13 as f32, border_col, 1, 1.0);

        // 展开区域在 header 之下做深色内嵌底（保留底部圆角）
        if expanded {
            let det_top = row_bottom + self.render.px(6);
            let det_r = rect(card.left, det_top, card.right, card.bottom);
            let pr_13 = self.render.px(13);
            self.render.fill_round(det_r, pr_13 as f32, t::CARD_BG, 1.0);
            self.render.fill_rect(rect(card.left, row_bottom, card.right, det_top + 1), t::CARD_BG, 1.0);
            self.render.line(card.left, row_bottom, card.right, row_bottom, t::LINE_SOFT, 1.0, 1.0);
        }
        {
            let pr_13b = self.render.px(13);
            self.render.stroke_round(card, pr_13b as f32, border_col, 1, 1.0);
        }

        // 卡片整行点击展开（先推入 Hit，后续右侧控件推入在其之上优先生效）
        let meta_l = card.left + self.render.px(10) + self.render.px(68) + self.render.px(11);
        let right_r = self.render.px(104);
        let right_l = card.right - self.render.px(10) - right_r;
        let right_r_rect = rect(right_l, card.top, card.right - self.render.px(10), row_bottom);

        push_btn(&mut self.hits, Some(clip), rect(card.left, card.top, right_l - self.render.px(6), row_bottom), Action::SelectCard(c.index));

        // 缩略图（悬停显示未压暗原画面）
        let th_r = rect(card.left + self.render.px(10), card.top + self.render.px(9), card.left + self.render.px(78), card.top + self.render.px(49));
        let pr_7 = self.render.px(7);
        self.render.fill_round(th_r, pr_7 as f32, t::INSET, 1.0);
        self.render.push_clip(th_r);
        if let Some(tex) = self.thumbs.get(&c.hwnd) {
            self.render.draw_thumb(tex, th_r);
        } else {
            self.render.text(th_r, "预览", TextStyle::SMALL, t::TEXT3, HAlign::Center);
        }
        if c.effect_on && !inside(hp, th_r) {
            let dim_frac = (c.dim_percent.clamp(0, 100) as f32) / 100.0;
            self.render.fill_rect(th_r, 0x000000, dim_frac);
        }
        self.render.pop_clip();
        let pr_7 = self.render.px(7);
        self.render.stroke_round(th_r, pr_7 as f32, t::LINE, 1, 1.0);

        // 标题 + 副标题状态与标签
        let title_col = if c.enabled { t::TEXT1 } else { t::TEXT3 };
        self.render.push_clip(rect(meta_l, card.top, right_l - self.render.px(6), row_bottom));
        self.render.text(rect(meta_l, card.top + self.render.px(8), right_l - self.render.px(6), card.top + self.render.px(30)), &c.display_name, CARD_TITLE, title_col, HAlign::Left);

        let sub_cy = card.top + self.render.px(40);
        let (st_text, st_col) = if !c.bound {
            ("未连接", t::AMBER)
        } else if !c.enabled {
            ("已停用", t::TEXT3)
        } else if c.minimize_suppressed {
            ("最小化暂停", t::AMBER)
        } else {
            ("生效中", t::GREEN)
        };
        self.render.fill_circle(meta_l + self.render.px(3), sub_cy, self.render.px_f(2.5), st_col, 1.0);
        let st_w = self.render.measure(st_text, CARD_SUB);
        self.render.text(rect(meta_l + self.render.px(10), sub_cy - self.render.px(9), right_l, sub_cy + self.render.px(9)), st_text, CARD_SUB, if !c.bound { t::AMBER } else { t::TEXT3 }, HAlign::Left);
        let mut tag_x = meta_l + self.render.px(16) + st_w + self.render.px(5);
        if c.is_customized || c.backdrop_customized {
            if tag_x < right_l - self.render.px(40) {
                let pr_5 = self.render.px(5);
                tag_x = mini_tag(&mut self.render, tag_x, sub_cy, "自定义", t::ACCENT_TEXT, t::ACCENT_SOFT) + pr_5;
            }
        }
        if c.bound && c.enabled && !c.backdrop_on && tag_x < right_l - self.render.px(40) {
            mini_tag(&mut self.render, tag_x, sub_cy, "无底板", t::AMBER, t::AMBER_SOFT);
        }
        self.render.pop_clip();

        // 右侧：启停小开关 + 百分比 + 行内压暗滑块
        let mini_sw = rect(right_r_rect.left, card.top + self.render.px(11), right_r_rect.left + self.render.px(28), card.top + self.render.px(27));
        widgets::switch(&mut self.render, mini_sw, c.enabled, inside(hp, mini_sw));
        push_btn(&mut self.hits, Some(clip), rect(mini_sw.left - self.render.px(3), mini_sw.top - self.render.px(5), mini_sw.right + self.render.px(3), mini_sw.bottom + self.render.px(5)), Action::ToggleEnabled(c.index));

        self.render.text(rect(mini_sw.right, card.top + self.render.px(8), right_r_rect.right, card.top + self.render.px(30)), &format!("{}%", c.dim_percent), TextStyle::BODY_MED, title_col, HAlign::Right);

        let dim_tr = rect(right_r_rect.left, card.top + self.render.px(34), right_r_rect.right, card.top + self.render.px(48));
        widgets::slider(&mut self.render, dim_tr, c.dim_percent, 100, inside(hp, dim_tr));
        push_slider(&mut self.hits, Some(clip), dim_tr, SliderKind::TargetDim(c.index));

        if !expanded {
            return;
        }

        // ── 展开详情 ──
        // 1) 显示名称（别名）
        self.render.text(db.alias_lbl, "显示名称", TextStyle::SMALL, t::TEXT3, HAlign::Left);
        self.render.text(db.alias_lbl, "留空恢复窗口原标题", TextStyle::SMALL, t::TEXT3, HAlign::Right);
        let focused_alias = self.edit_focus == Some(EditField::Alias(c.index));
        let pr_7 = self.render.px(7);
        self.render.fill_round(db.alias_box, pr_7 as f32, t::INSET, 1.0);
        self.render.stroke_round(db.alias_box, pr_7 as f32, if focused_alias { t::ACCENT } else { t::LINE }, 1, 1.0);
        let pad = self.render.px(10);
        let alias_text_r = rect(db.alias_box.left + pad, db.alias_box.top, db.alias_box.right - pad, db.alias_box.bottom);
        if focused_alias {
            self.alias_rect = (c.index, db.alias_box);
        }
        self.render.push_clip(alias_text_r);
        if focused_alias {
            let sub: String = self.alias_buf.chars().take(self.cursor_char.min(self.alias_buf.chars().count())).collect();
            let tw = self.render.measure(&sub, TextStyle::BODY);
            let off = (alias_text_r.left + tw - (alias_text_r.right - pad)).max(0);
            self.render.text(rect(alias_text_r.left - off, alias_text_r.top, alias_text_r.right - off + self.render.px(40), alias_text_r.bottom), &self.alias_buf, TextStyle::BODY, t::TEXT1, HAlign::Left);
        } else if !c.alias.is_empty() {
            self.render.text(alias_text_r, &c.alias, TextStyle::BODY, t::TEXT1, HAlign::Left);
        } else {
            self.render.text(alias_text_r, &c.window_title, TextStyle::BODY, t::TEXT3, HAlign::Left);
        }
        self.render.pop_clip();
        push_btn(&mut self.hits, Some(clip), db.alias_box, Action::AliasBox(c.index));

        // 2) 黑底板 BlackPlate 开关卡片
        self.render.text(db.plate_lbl, "黑底板 BlackPlate", TextStyle::SMALL, t::TEXT3, HAlign::Left);
        if c.backdrop_customized {
            let badge = "自定义";
            let bw = self.render.measure(badge, CARD_SUB) + self.render.px(12);
            mini_tag(&mut self.render, db.plate_lbl.right - bw, db.plate_lbl.top + db.plate_lbl.height() / 2, badge, t::ACCENT_TEXT, t::ACCENT_SOFT);
        } else {
            self.render.text(db.plate_lbl, "跟随全局默认", TextStyle::SMALL, t::TEXT3, HAlign::Right);
        }

        let pc_hov = inside(hp, db.plate_box) && inside(hp, clip);
        let pr_9 = self.render.px(9);
        self.render.fill_round(db.plate_box, pr_9 as f32, if pc_hov { t::SURFACE } else { t::INSET }, 1.0);
        self.render.stroke_round(db.plate_box, pr_9 as f32, if pc_hov { t::LINE } else { t::LINE_SOFT }, 1, 1.0);
        let pc_title = if c.backdrop_on { "开启黑色底板" } else { "关闭黑色底板" };
        let pc_sub = if c.backdrop_on { "窗口后方垫纯黑底板" } else { "窗口后方直接透出背景" };
        self.render.text(rect(db.plate_box.left + self.render.px(11), db.plate_box.top + self.render.px(5), db.plate_box.right - self.render.px(56), db.plate_box.top + self.render.px(27)), pc_title, TextStyle::BODY_MED, t::TEXT1, HAlign::Left);
        self.render.text(rect(db.plate_box.left + self.render.px(11), db.plate_box.top + self.render.px(26), db.plate_box.right - self.render.px(56), db.plate_box.top + self.render.px(45)), pc_sub, TextStyle::SMALL, t::TEXT3, HAlign::Left);
        let sw_w = self.render.px(36);
        let sw_h = self.render.px(20);
        let sw_r = rect(db.plate_box.right - self.render.px(11) - sw_w, db.plate_box.top + (db.plate_box.height() - sw_h) / 2, db.plate_box.right - self.render.px(11), db.plate_box.top + (db.plate_box.height() + sw_h) / 2);
        widgets::switch(&mut self.render, sw_r, c.backdrop_on, pc_hov);
        push_btn(&mut self.hits, Some(clip), db.plate_box, Action::ToggleCardBackdrop(c.index));

        if let Some(br) = db.plate_sync_btn {
            let sync_hov = inside(hp, br) && inside(hp, clip);
            if sync_hov {
                let pr_6 = self.render.px(6);
                self.render.fill_round(br, pr_6 as f32, t::ACCENT_SOFT, 1.0);
            }
            self.render.text(br, "↺ 恢复与全局同步", TextStyle::SMALL, t::ACCENT_TEXT, HAlign::Center);
            push_btn(&mut self.hits, Some(clip), br, Action::RestoreCardBackdrop(c.index));
        }

        // 3) 黑底板圆角滑块
        self.render.text(db.corner_lbl, "黑底板圆角", TextStyle::SMALL, t::TEXT3, HAlign::Left);
        let c_hint = if c.corner_radius == 0 { "直角（关闭圆角）".to_string() } else { format!("{} px", c.corner_radius) };
        self.render.text(db.corner_lbl, &c_hint, TextStyle::SMALL, t::TEXT3, HAlign::Right);
        widgets::slider(&mut self.render, db.corner_slider, c.corner_radius, 32, inside(hp, db.corner_slider));
        push_slider(&mut self.hits, Some(clip), db.corner_slider, SliderKind::TargetCorner(c.index));

        // 4) 未连接重连按钮（按需）
        if let Some(rb) = db.rebind_btn {
            widgets::button(&mut self.render, rb, "立即重连", BtnKind::Secondary, inside(hp, rb) && inside(hp, clip));
            push_btn(&mut self.hits, Some(clip), rb, Action::RebindNow(c.index));
        }

        // 5) 底部链接行：恢复全局 / 跟随提示 与 移除目标
        let link_cy = db.link_row.top + db.link_row.height() / 2;
        let rm_w = self.render.measure("移除目标", TextStyle::BODY) + self.render.px(16);
        let rm_r = rect(db.link_row.right - rm_w, link_cy - self.render.px(12), db.link_row.right, link_cy + self.render.px(12));
        let rm_hov = inside(hp, rm_r) && inside(hp, clip);
        if rm_hov {
            let pr_6 = self.render.px(6);
            self.render.fill_round(rm_r, pr_6 as f32, t::AMBER_SOFT, 1.0);
        }
        self.render.text(rm_r, "移除目标", TextStyle::SMALL, t::RED, HAlign::Center);
        push_btn(&mut self.hits, Some(clip), rm_r, Action::RemoveCard(c.index));

        if c.is_customized {
            let lbl = "↺ 恢复压暗与圆角";
            let lw = self.render.measure(lbl, TextStyle::BODY) + self.render.px(12);
            let lr = rect(db.link_row.left, link_cy - self.render.px(12), (db.link_row.left + lw).min(rm_r.left - self.render.px(4)), link_cy + self.render.px(12));
            if inside(hp, lr) && inside(hp, clip) {
                let pr_6 = self.render.px(6);
                self.render.fill_round(lr, pr_6 as f32, t::ACCENT_SOFT, 1.0);
            }
            self.render.text(lr, lbl, TextStyle::SMALL, t::ACCENT_TEXT, HAlign::Left);
            push_btn(&mut self.hits, Some(clip), lr, Action::RestoreGlobalCard(c.index));
        } else {
            self.render.text(rect(db.link_row.left + self.render.px(4), db.link_row.top, rm_r.left - self.render.px(4), db.link_row.bottom), "压暗与圆角正跟随全局", TextStyle::SMALL, t::TEXT3, HAlign::Left);
        }

        // 6) 进程与类名
        let proc_txt = if c.window_class.trim().is_empty() { c.process_name.clone() } else { format!("{} · {}", c.process_name, c.window_class) };
        self.render.text(db.proc_row, &proc_txt, TINY, t::TEXT3, HAlign::Left);
    }

    fn draw_settings(&mut self, w: i32, footer_r: Rect) {
        let hp = self.hover_pos;
        let header_h = self.render.px(HEADER_H_DIP);

        let back_r = rect(self.render.px(14), self.render.px(12), self.render.px(44), self.render.px(42));
        if inside(hp, back_r) {
            let pr_8 = self.render.px(8);
            self.render.fill_round(back_r, pr_8 as f32, t::CARD_HOVER, 1.0);
        }
        draw_back_icon(&mut self.render, back_r.left + back_r.width() / 2, back_r.top + back_r.height() / 2, t::TEXT2);
        self.hits.push(Hit { rect: back_r, kind: HitKind::Button(Action::BackToMain) });
        self.render.text(rect(back_r.right + self.render.px(8), self.render.px(12), w - self.render.px(130), header_h), "偏好设置", TextStyle::BRAND, t::TEXT1, HAlign::Left);
        self.render.text(rect(w - self.render.px(130), self.render.px(12), w - self.render.px(14), header_h), "即时生效并写盘", TextStyle::SMALL, t::TEXT3, HAlign::Right);

        let body_top = header_h;
        let body_bot = footer_r.top - self.render.px(2);
        let clip = rect(0, body_top, w, body_bot);
        let view_h = (body_bot - body_top).max(0);

        // 先测量三组的物理像素高度，得到总高度与滚动上限
        let pad = self.render.px(14);
        let gx0 = pad;
        let gx1 = w - pad;
        let inset_x = self.render.px(13);

        // 组 1：默认外观（标题20 + 滑块标签22+滑块20 + 说明18 + 分隔 + 开关行）
        let g1_title = self.render.px(24);
        let g1_slider_lbl = self.render.px(22);
        let g1_slider = self.render.px(22);
        let g1_desc = self.render.px(24);
        let g1_row = self.render.px(58);
        let g1_h = self.render.px(12) * 2 + g1_title + g1_slider_lbl + g1_slider + g1_desc + self.render.px(8) + g1_row;

        let g2_title = self.render.px(24);
        let g2_row = self.render.px(56);
        let g2_h = self.render.px(12) * 2 + g2_title + g2_row * 2 + self.render.px(10);

        let has_release = self.release.is_some();
        let has_prog = !self.update_progress.is_empty();
        let g3_h = self.render.px(12) * 2
            + g2_title
            + self.render.px(32)
            + (if has_release { self.render.px(38) } else { 0 })
            + (if has_prog { self.render.px(38) } else { self.render.px(6) })
            + self.render.px(32)
            + self.render.px(24);

        let total_h = g1_h + g2_h + g3_h + self.render.px(12) * 2 + self.render.px(8);
        self.settings_max_scroll = (total_h - view_h).max(0);
        self.settings_scroll = self.settings_scroll.clamp(0, self.settings_max_scroll);

        self.render.push_clip(clip);
        let mut y = body_top - self.settings_scroll + self.render.px(4);

        // ── 组 1：默认外观 ──
        let g1_top = y;
        let g1_r = rect(gx0, g1_top, gx1, g1_top + g1_h);
        let pr_12 = self.render.px(12);
        self.render.fill_round(g1_r, pr_12 as f32, t::SURFACE, 1.0);
        self.render.stroke_round(g1_r, pr_12 as f32, t::LINE_SOFT, 1, 1.0);
        let l = g1_r.left + inset_x;
        let r = g1_r.right - inset_x;
        let mut cy = g1_top + self.render.px(12);
        self.render.text(rect(l, cy, r, cy + g1_title), "默认外观", TextStyle::BODY_MED, t::TEXT2, HAlign::Left);
        cy += g1_title;
        self.render.text(rect(l, cy, r - self.render.px(60), cy + g1_slider_lbl), "默认圆角半径", TextStyle::BODY, t::TEXT2, HAlign::Left);
        let gc = self.engine.settings.corner_radius;
        let gc_val = if gc == 0 { "关".to_string() } else { format!("{}px", gc) };
        self.render.text(rect(r - self.render.px(80), cy, r, cy + g1_slider_lbl), &gc_val, TextStyle::BODY_MED, t::ACCENT_TEXT, HAlign::Right);
        cy += g1_slider_lbl;
        let gc_tr = rect(l, cy, r, cy + g1_slider);
        widgets::slider(&mut self.render, gc_tr, gc, 32, inside(hp, gc_tr));
        push_slider(&mut self.hits, Some(clip), gc_tr, SliderKind::GlobalCorner);
        cy += g1_slider;
        self.render.text(rect(l, cy, r, cy + g1_desc), "圆角 0 表示直角；作用于所有未单独调过圆角的卡片底板。", TextStyle::SMALL, t::TEXT3, HAlign::Left);
        cy += g1_desc + self.render.px(8);
        self.render.line(l, cy, r, cy, t::LINE_SOFT, 1.0, 1.0);

        let row1 = rect(l, cy, r, cy + g1_row);
        self.draw_switch_item(row1, "默认开启黑底板", "拨动单卡开关即转为自定义，可随时恢复与全局同步", self.engine.settings.backdrop_black_plate, hp, clip);
        push_btn(&mut self.hits, Some(clip), row1, Action::ToggleGlobalBackdrop);

        y += g1_h + self.render.px(12);

        // ── 组 2：系统与托盘 ──
        let g2_r = rect(gx0, y, gx1, y + g2_h);
        let pr_12 = self.render.px(12);
        self.render.fill_round(g2_r, pr_12 as f32, t::SURFACE, 1.0);
        self.render.stroke_round(g2_r, pr_12 as f32, t::LINE_SOFT, 1, 1.0);
        let mut cy2 = y + self.render.px(12);
        self.render.text(rect(l, cy2, r, cy2 + g2_title), "系统与托盘", TextStyle::BODY_MED, t::TEXT2, HAlign::Left);
        cy2 += g2_title;
        let r_auto = rect(l, cy2, r, cy2 + g2_row);
        self.draw_switch_item(r_auto, "开机自动启动", "写入当前用户启动项，带 /startup 静默驻留", self.engine.settings.start_with_windows, hp, clip);
        push_btn(&mut self.hits, Some(clip), r_auto, Action::ToggleAutoStart);
        cy2 += g2_row;
        self.render.line(l, cy2, r, cy2, t::LINE_SOFT, 1.0, 1.0);
        let r_tray = rect(l, cy2, r, cy2 + g2_row);
        self.draw_switch_item(r_tray, "最小化到系统托盘", "关闭面板只隐藏窗口，效果继续运行", self.engine.settings.minimize_to_tray, hp, clip);
        push_btn(&mut self.hits, Some(clip), r_tray, Action::ToggleMinTray);

        y += g2_h + self.render.px(12);

        // ── 组 3：配置与更新 ──
        let g3_r = rect(gx0, y, gx1, y + g3_h);
        let pr_12 = self.render.px(12);
        self.render.fill_round(g3_r, pr_12 as f32, t::SURFACE, 1.0);
        self.render.stroke_round(g3_r, pr_12 as f32, t::LINE_SOFT, 1, 1.0);
        let mut cy3 = y + self.render.px(12);
        self.render.text(rect(l, cy3, r, cy3 + g2_title), "配置与更新", TextStyle::BODY_MED, t::TEXT2, HAlign::Left);
        cy3 += g2_title;

        let half_gap = self.render.px(8);
        let half_w = (r - l - half_gap) / 2;
        let b_chk = rect(l, cy3, l + half_w, cy3 + self.render.px(32));
        let b_rst = rect(l + half_w + half_gap, cy3, r, cy3 + self.render.px(32));
        widgets::button(&mut self.render, b_chk, "检查更新", BtnKind::Secondary, inside(hp, b_chk));
        widgets::button(&mut self.render, b_rst, "恢复默认", BtnKind::Danger, inside(hp, b_rst));
        push_btn(&mut self.hits, Some(clip), b_chk, Action::CheckUpdate);
        push_btn(&mut self.hits, Some(clip), b_rst, Action::ResetDefaults);
        cy3 += self.render.px(32);

        if let Some(info) = &self.release {
            cy3 += self.render.px(6);
            let b_dl = rect(l, cy3, r, cy3 + self.render.px(32));
            let label = if self.downloading { "正在下载更新…" } else { "下载并安装新版本" };
            widgets::button(&mut self.render, b_dl, label, BtnKind::Primary, inside(hp, b_dl) && !self.downloading);
            if !self.downloading {
                push_btn(&mut self.hits, Some(clip), b_dl, Action::DownloadUpdate);
            }
            let _ = info;
            cy3 += self.render.px(32);
        }

        if has_prog {
            cy3 += self.render.px(4);
            let pr = rect(l, cy3, r, cy3 + self.render.px(30));
            self.render.text(pr, &self.update_progress.clone(), TextStyle::SMALL, t::TEXT2, HAlign::Left);
            cy3 += self.render.px(30);
        } else {
            cy3 += self.render.px(6);
        }

        let b_dir = rect(l, cy3, l + half_w, cy3 + self.render.px(32));
        let b_gh = rect(l + half_w + half_gap, cy3, r, cy3 + self.render.px(32));
        widgets::button(&mut self.render, b_dir, "配置目录", BtnKind::Secondary, inside(hp, b_dir));
        widgets::button(&mut self.render, b_gh, "GitHub 主页", BtnKind::Secondary, inside(hp, b_gh));
        push_btn(&mut self.hits, Some(clip), b_dir, Action::OpenConfigDir);
        push_btn(&mut self.hits, Some(clip), b_gh, Action::OpenGithub);
        cy3 += self.render.px(32);

        let ver_line = format!("同目录 settings.json · 日志在 logs/ · v{}", env!("CARGO_PKG_VERSION"));
        self.render.text(rect(l, cy3 + self.render.px(4), r, cy3 + self.render.px(24)), &ver_line, TextStyle::SMALL, t::TEXT3, HAlign::Left);

        self.render.pop_clip();

        // 设置页滚动条
        if self.settings_max_scroll > 0 && view_h > 0 {
            let bar_track = rect(w - self.render.px(6), body_top + self.render.px(2), w - self.render.px(3), body_bot - self.render.px(2));
            let th_h = ((view_h as i64 * bar_track.height() as i64) / total_h.max(1) as i64).max(self.render.px(24) as i64) as i32;
            let th_h = th_h.min(bar_track.height());
            let max_off = (bar_track.height() - th_h).max(1);
            let th_top = bar_track.top + (self.settings_scroll as i64 * max_off as i64 / self.settings_max_scroll.max(1) as i64) as i32;
            self.render.fill_round(rect(bar_track.left, th_top, bar_track.right, th_top + th_h), (bar_track.width() as f32) / 2.0, t::LINE, 1.0);
        }
    }

    fn draw_switch_item(&mut self, row: Rect, title: &str, desc: &str, on: bool, hp: (i32, i32), clip: Rect) {
        let hov = inside(hp, row) && inside(hp, clip);
        if hov {
            let pr_6 = self.render.px(6);
            self.render.fill_round(row, pr_6 as f32, t::CARD_HOVER, 1.0);
        }
        let sw_w = self.render.px(36);
        let sw_h = self.render.px(20);
        let sw_r = rect(row.right - sw_w - self.render.px(2), row.top + (row.height() - sw_h) / 2, row.right - self.render.px(2), row.top + (row.height() + sw_h) / 2);
        let tw = sw_r.left - row.left - self.render.px(10);
        self.render.text(rect(row.left + self.render.px(2), row.top + self.render.px(6), row.left + tw, row.top + self.render.px(29)), title, TextStyle::BODY_MED, t::TEXT1, HAlign::Left);
        self.render.text(rect(row.left + self.render.px(2), row.top + self.render.px(29), row.left + tw, row.bottom - self.render.px(3)), desc, TextStyle::SMALL, t::TEXT3, HAlign::Left);
        widgets::switch(&mut self.render, sw_r, on, hov);
    }

    fn draw_notice(&mut self, w: i32, footer_top: i32) {
        let Some((msg, when)) = self.notice.as_ref() else { return };
        if when.elapsed().as_millis() > 4200 {
            return;
        }
        let h = self.render.px(34);
        let pad = self.render.px(14);
        let dot_gap = self.render.px(16);
        let max_w = w - self.render.px(28);
        let mut tw = self.render.measure(msg, TextStyle::BODY) + pad * 2 + dot_gap + self.render.px(12);
        if tw > max_w {
            tw = max_w;
        }
        let left = (w - tw) / 2;
        let bot = footer_top - self.render.px(10);
        let r = rect(left, bot - h, left + tw, bot);
        // 使用不透明深蓝灰底色保证胶囊内文字维持 ClearType 锐利渲染
        self.render.fill_round(r, (h as f32) / 2.0, super::render::rgb(38, 48, 72), 1.0);
        self.render.stroke_round(r, (h as f32) / 2.0, t::ACCENT, 1, 1.0);
        self.render.fill_circle(r.left + pad + self.render.px(2), bot - h / 2, self.render.px(3) as f32, t::ACCENT_TEXT, 1.0);
        self.render.text(rect(r.left + pad + dot_gap, r.top, r.right - pad, r.bottom), msg, TextStyle::BODY, t::TEXT1, HAlign::Left);
    }
}
