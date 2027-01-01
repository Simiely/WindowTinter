/// 效果参数的纯计算：不碰 Win32、不碰 UI，可直接单测。
pub const MAX_CORNER_RADIUS: i32 = 32;

pub fn clamp_i32(v: i32, lo: i32, hi: i32) -> i32 {
    v.clamp(lo, hi)
}

/// 压暗强度（0~100）→ 目标窗口剩余不透明度（255 全不透明，0 全黑）
pub fn alpha_from_dim_percent(dim_percent: i32) -> u8 {
    let pct = clamp_i32(dim_percent, 0, 100);
    ((100 - pct) * 255 / 100) as u8
}

/// 圆角裁到合法区间（0~32）
pub fn normalize_corner_radius(radius: i32) -> i32 {
    clamp_i32(radius, 0, MAX_CORNER_RADIUS)
}

/// 圆角逻辑半径（DIP）→ 设备像素：ceil(R * dpi / 96)
pub fn corner_radius_to_device_pixels(radius_dip: i32, dpi: u32) -> i32 {
    if radius_dip <= 0 {
        return 0;
    }
    let effective = if dpi == 0 { 96u32 } else { dpi };
    (radius_dip as f64 * effective as f64 / 96.0).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_from_dim() {
        assert_eq!(alpha_from_dim_percent(0), 255);
        assert_eq!(alpha_from_dim_percent(50), 127);
        assert_eq!(alpha_from_dim_percent(100), 0);
        assert_eq!(alpha_from_dim_percent(-5), 255);
        assert_eq!(alpha_from_dim_percent(255), 0);
    }

    #[test]
    fn corner_normalize_and_dpi() {
        assert_eq!(normalize_corner_radius(-1), 0);
        assert_eq!(normalize_corner_radius(99), 32);
        assert_eq!(corner_radius_to_device_pixels(0, 144), 0);
        assert_eq!(corner_radius_to_device_pixels(14, 96), 14);
        assert_eq!(corner_radius_to_device_pixels(14, 120), 18);
        assert_eq!(corner_radius_to_device_pixels(14, 144), 21);
        assert_eq!(corner_radius_to_device_pixels(14, 168), 25);
        assert_eq!(corner_radius_to_device_pixels(14, 0), 14);
    }
}
