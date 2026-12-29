using Xunit;

namespace WindowTinter.Tests
{
    /// <summary>压暗强度 → 窗口不透明度、圆角合法区间。</summary>
    public class EffectMathTests
    {
        [Theory]
        [InlineData(0, 255)]
        [InlineData(10, 229)]
        [InlineData(50, 127)]
        [InlineData(100, 0)]
        public void AlphaFromDimPercent_MapsPercentToRemainingOpacity(int dimPercent, int expected)
            => Assert.Equal((byte)expected, EffectMath.AlphaFromDimPercent(dimPercent));

        [Theory]
        [InlineData(-5, 255)]
        [InlineData(150, 0)]
        [InlineData(255, 0)]
        public void AlphaFromDimPercent_ClampsOutOfRange(int dimPercent, int expected)
            => Assert.Equal((byte)expected, EffectMath.AlphaFromDimPercent(dimPercent));

        [Theory]
        [InlineData(0, 0)]
        [InlineData(14, 14)]
        [InlineData(32, 32)]
        [InlineData(-1, 0)]
        [InlineData(99, 32)]
        public void NormalizeCornerRadius_StaysWithinSupportedRange(int radius, int expected)
            => Assert.Equal(expected, EffectMath.NormalizeCornerRadius(radius));

        [Theory]
        [InlineData(14, 96, 14)]    // 100%
        [InlineData(14, 120, 18)]   // 125%: 17.5 → 18
        [InlineData(14, 144, 21)]   // 150%
        [InlineData(14, 168, 25)]   // 175%: 24.5 → 25
        [InlineData(14, 192, 28)]   // 200%
        [InlineData(32, 192, 64)]
        [InlineData(1, 168, 2)]
        [InlineData(14, 0, 14)]     // DPI 无效回退 96
        [InlineData(0, 168, 0)]     // 关闭圆角保持 0
        [InlineData(-3, 168, 0)]
        public void CornerRadiusToDevicePixels_ScalesByMonitorDpi(int radiusDip, uint dpi, int expected)
            => Assert.Equal(expected, EffectMath.CornerRadiusToDevicePixels(radiusDip, dpi));
    }
}
