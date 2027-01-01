use crate::core::black_plate::BlackPlate;
use crate::core::target_tracker::TargetTracker;
use crate::domain::target_info::TargetInfo;
use crate::domain::target_state::TargetState;

/// 一个已绑定目标的运行时状态
pub struct TargetEntry {
    pub info: TargetInfo,
    pub tracker: TargetTracker,
    pub plate: BlackPlate,
    pub applied: TargetState,
    pub original_ex_style: isize,
    pub original_layered: bool,
    pub original_topmost: bool,
    pub original_alpha_known: bool,
    pub original_alpha: u8,
    pub original_color_key: u32,
    pub original_alpha_flags: u32,
    /// 捕获时 GetLayeredWindowAttributes 是否成功：true 为 LWA 窗口，false 为纯 UpdateLayeredWindow 逐像素窗口
    pub original_uses_lwa: bool,
    pub state_captured: bool,
    pub originally_layered: Option<bool>,
    minimize_suppressed: bool,
    minimize_suppressed_at_ms: u64,
}

impl TargetEntry {
    pub fn new<F: FnMut(crate::win32::window::Rect, bool) + 'static>(info: TargetInfo, on_update: F) -> Self {
        let tracker = TargetTracker::new(on_update);
        let plate = BlackPlate::new();
        Self {
            info,
            tracker,
            plate,
            applied: TargetState::default(),
            original_ex_style: 0,
            original_layered: false,
            original_topmost: false,
            original_alpha_known: false,
            original_alpha: 255,
            original_color_key: 0,
            original_alpha_flags: 0,
            original_uses_lwa: false,
            state_captured: false,
            originally_layered: None,
            minimize_suppressed: false,
            minimize_suppressed_at_ms: 0,
        }
    }

    pub fn begin_minimize_suppression(&mut self) {
        self.minimize_suppressed = true;
        self.minimize_suppressed_at_ms = now_ms();
    }

    pub fn end_minimize_suppression(&mut self) {
        self.minimize_suppressed = false;
    }

    pub fn resolve_minimize_suppression(&mut self, visible: bool, now_ms: u64) -> bool {
        let active = TargetState::is_minimize_suppression_active(
            self.minimize_suppressed,
            visible,
            self.minimize_suppressed_at_ms,
            now_ms,
        );
        if self.minimize_suppressed && !active {
            self.minimize_suppressed = false;
        }
        active
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl TargetEntry {
    pub fn is_minimize_suppressed(&self) -> bool {
        self.minimize_suppressed
    }
}
