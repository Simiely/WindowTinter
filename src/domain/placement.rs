/// 主窗口恢复/默认布局钳制（纯计算，DIP）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn clamp_window_bounds(
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
    has_saved_position: bool,
    left: f64,
    top: f64,
    work_left: f64,
    work_top: f64,
    work_width: f64,
    work_height: f64,
    v_left: f64,
    v_top: f64,
    v_width: f64,
    v_height: f64,
) -> Bounds {
    let max_w = min_width.max(v_width);
    let max_h = min_height.max(v_height);
    let width = width.clamp(min_width, max_w);
    let height = height.clamp(min_height, max_h);
    let (mut left, mut top) = if !has_saved_position {
        (
            work_left + (work_width - width) / 2.0,
            work_top + (work_height - height) / 2.0,
        )
    } else {
        (left, top)
    };
    left = left.clamp(v_left, (v_left + v_width - width).max(v_left));
    top = top.clamp(v_top, (v_top + v_height - height).max(v_top));
    Bounds {
        left,
        top,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn default_at_100_percent_centers_in_work_area() {
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, false, 0.0, 0.0, 77.0, 0.0, 1843.0, 1080.0, 0.0,
            0.0, 1920.0, 1080.0,
        );
        assert!(approx(r.left, 608.5));
        assert!(approx(r.top, 190.0));
        assert!(approx(r.width, 780.0));
        assert!(approx(r.height, 700.0));
    }

    #[test]
    fn default_at_175_percent_clamps_height_and_centers() {
        let work_left = 135.0 / 1.75;
        let work_w = 1785.0 / 1.75;
        let v_w = 1920.0 / 1.75;
        let v_h = 1080.0 / 1.75;
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, false, 0.0, 0.0, work_left, 0.0, work_w, v_h, 0.0, 0.0,
            v_w, v_h,
        );
        assert!(approx(r.width, 780.0));
        assert!(approx(r.height, v_h));
        assert!(approx(r.left, work_left + (work_w - 780.0) / 2.0));
        assert!(approx(r.top, 0.0));
    }

    #[test]
    fn saved_bounds_at_150_percent_clamps_top_into_virtual_screen() {
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, true, 40.0, 40.0, 116.0 / 1.5, 0.0, 1804.0 / 1.5, 720.0,
            0.0, 0.0, 1280.0, 720.0,
        );
        assert!(approx(r.left, 40.0));
        assert!(approx(r.top, 20.0));
        assert!(approx(r.height, 700.0));
    }

    #[test]
    fn saved_bounds_on_secondary_monitor_is_preserved() {
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, true, -1500.0, 100.0, 0.0, 0.0, 1920.0, 1040.0, -1920.0,
            0.0, 3840.0, 1080.0,
        );
        assert!(approx(r.left, -1500.0));
        assert!(approx(r.top, 100.0));
        assert!(approx(r.width, 780.0));
        assert!(approx(r.height, 700.0));
    }

    #[test]
    fn saved_bounds_offscreen_is_clamped() {
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, true, 5000.0, -300.0, 0.0, 0.0, 1920.0, 1080.0, 0.0,
            0.0, 1920.0, 1080.0,
        );
        assert!(approx(r.left, 1920.0 - 780.0));
        assert!(approx(r.top, 0.0));
    }

    #[test]
    fn tiny_virtual_screen_keeps_min_size() {
        let r = clamp_window_bounds(
            780.0, 700.0, 740.0, 560.0, false, 0.0, 0.0, 40.0, 0.0, 880.0, 540.0, 0.0, 0.0,
            960.0, 540.0,
        );
        assert!(approx(r.width, 780.0));
        assert!(approx(r.height, 560.0));
        assert!(approx(r.left, 90.0));
        assert!(approx(r.top, 0.0));
    }
}
