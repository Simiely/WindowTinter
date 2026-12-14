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
    }
}
