using System;

namespace WindowTinter
{
    /// <summary>
    /// 效果参数的纯计算：不碰 Win32、不碰 WPF，便于单测直接覆盖。
    /// </summary>
    internal static class EffectMath
    {
        /// <summary>圆角上限（DIP）。UI 滑块与配置迁移都收敛到这个区间，0 表示直角。</summary>
        public const int MaxCornerRadius = 32;

        /// <summary>
        /// 压暗强度（0~100）→ 目标窗口剩余不透明度（255 全不透明，0 全黑）。
        /// 越界值先夹到 [0,100]，避免旧配置里的 255 被当作 255% 压暗算出负数字节。
        /// </summary>
        public static byte AlphaFromDimPercent(int dimPercent)
        {
            int pct = Math.Clamp(dimPercent, 0, 100);
            return (byte)((100 - pct) * 255 / 100);
        }

        /// <summary>圆角裁到合法区间（0~32）。</summary>
        public static int NormalizeCornerRadius(int radius) => Math.Clamp(radius, 0, MaxCornerRadius);

        /// <summary>
        /// 圆角逻辑半径（DIP）→ 设备像素：ceil(R * dpi / 96)。
        /// 底板 SetWindowRgn 用物理像素，按显示器 DPI 换算后各缩放下视觉圆角一致；dpi 无效（0）回退 96。
        /// </summary>
        public static int CornerRadiusToDevicePixels(int radiusDip, uint dpi)
        {
            if (radiusDip <= 0) return 0;
            uint effective = dpi == 0 ? 96u : dpi;
            return (int)Math.Ceiling(radiusDip * effective / 96.0);
        }
    }
}
