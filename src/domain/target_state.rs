use crate::domain::effect_math::alpha_from_dim_percent;

/// 目标窗口 + 黑底板的「期望外观状态」（单一事实来源）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TargetState {
    pub effect_on: bool,
    pub plate_visible: bool,
    pub alpha: u8,
    pub topmost: bool,
}

impl TargetState {
    pub const MINIMIZE_SUPPRESSION_WINDOW_MS: u64 = 250;

    pub fn is_minimize_suppression_active(
        suppressed: bool,
        visible: bool,
        suppressed_at_ms: u64,
        now_ms: u64,
    ) -> bool {
        suppressed
            && (!visible
                || now_ms.saturating_sub(suppressed_at_ms) < Self::MINIMIZE_SUPPRESSION_WINDOW_MS)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        globally_enabled: bool,
        card_enabled: bool,
        visible: bool,
        minimize_suppressed: bool,
        backdrop_enabled: bool,
        cloaked: bool,
        rect_valid: bool,
        dim_percent: i32,
        restore_alpha: u8,
        original_topmost: bool,
    ) -> Self {
        let effect_on = globally_enabled && card_enabled && visible && !minimize_suppressed;
        let plate_visible = effect_on && backdrop_enabled && !cloaked && rect_valid;
        // 压暗只降不升：目标原本 alpha 已低于压暗结果（或压暗为 0）时回到原透明度 restore_alpha
        let alpha = if effect_on {
            alpha_from_dim_percent(dim_percent).min(restore_alpha)
        } else {
            restore_alpha
        };
        Self {
            effect_on,
            plate_visible,
            alpha,
            topmost: original_topmost,
        }
    }

    pub fn initial(original_topmost: bool) -> Self {
        Self {
            effect_on: false,
            plate_visible: false,
            alpha: 255,
            topmost: original_topmost,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_effect_and_plate() {
        let s = TargetState::compute(
            true, true, true, false, true, false, true, 50, 255, false,
        );
        assert!(s.effect_on);
        assert!(s.plate_visible);
        assert_eq!(s.alpha, 127);

        let cloak = TargetState::compute(
            true, true, true, false, true, true, true, 50, 255, false,
        );
        assert!(cloak.effect_on);
        assert!(!cloak.plate_visible);
        assert_eq!(cloak.alpha, 127);
    }

    #[test]
    fn restore_original_alpha_when_disabled() {
        let s = TargetState::compute(
            false, true, true, false, true, false, true, 50, 200, true,
        );
        assert!(!s.effect_on);
        assert!(!s.plate_visible);
        assert_eq!(s.alpha, 200);
        assert!(s.topmost);
    }

    #[test]
    fn minimize_suppression_window() {
        assert!(TargetState::is_minimize_suppression_active(true, false, 1000, 1100));
        assert!(TargetState::is_minimize_suppression_active(true, true, 1000, 1100));
        assert!(!TargetState::is_minimize_suppression_active(true, true, 1000, 1250));
        assert!(!TargetState::is_minimize_suppression_active(false, true, 1000, 1100));
    }
}
