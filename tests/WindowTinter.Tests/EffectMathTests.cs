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
    }
}
