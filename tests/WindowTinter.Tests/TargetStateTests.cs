using Xunit;

namespace WindowTinter.Tests
{
    /// <summary>底座 1：TargetState.Compute 是效果期望状态的唯一计算者，保证各分支语义与旧实现一致。</summary>
    public class TargetStateTests
    {
        private static TargetState Compute(
            bool globallyEnabled = true, bool cardEnabled = true, bool visible = true, bool minimizeSuppressed = false,
            bool backdropEnabled = true, bool cloaked = false, bool rectValid = true,
            int dimPercent = 50, byte restoreAlpha = 255, bool originalTopmost = false)
            => TargetState.Compute(globallyEnabled, cardEnabled, visible, minimizeSuppressed,
                backdropEnabled, cloaked, rectValid, dimPercent, restoreAlpha, originalTopmost);

        [Fact]
        public void Visible_Enabled_BackdropOn_DimsAndShowsPlate()
        {
            var s = Compute(originalTopmost: true);
            Assert.True(s.EffectOn);
            Assert.True(s.PlateVisible);
            Assert.Equal((byte)127, s.Alpha);
            Assert.True(s.Topmost);
        }

        [Fact]
        public void Cloaked_KeepsDimButHidesPlate()
        {
            var s = Compute(cloaked: true);
            Assert.True(s.EffectOn);
            Assert.False(s.PlateVisible);
            Assert.Equal((byte)127, s.Alpha);
        }

        [Fact]
        public void BackdropOff_KeepsDimButHidesPlate()
        {
            var s = Compute(backdropEnabled: false);
            Assert.True(s.EffectOn);
            Assert.False(s.PlateVisible);
        }

        [Fact]
        public void InvalidRect_HidesPlateOnly()
        {
            var s = Compute(rectValid: false);
            Assert.True(s.EffectOn);
            Assert.False(s.PlateVisible);
        }

        [Theory]
        [InlineData(false, true, true, false)]
        [InlineData(true, false, true, false)]
        [InlineData(true, true, false, false)]
        [InlineData(true, true, true, true)]
        public void SuppressedContexts_RestoreAlphaAndHidePlate(bool global, bool card, bool visible, bool suppressed)
        {
            var s = Compute(global, card, visible, suppressed, restoreAlpha: 200);
            Assert.False(s.EffectOn);
            Assert.False(s.PlateVisible);
            Assert.Equal((byte)200, s.Alpha);
        }

        [Fact]
        public void Initial_IsNeutralAndNotEqualToVisibleDesired()
        {
            var initial = TargetState.Initial(false);
            Assert.False(initial.EffectOn);
            Assert.False(initial.PlateVisible);
            Assert.Equal((byte)255, initial.Alpha);
            Assert.False(initial.Topmost);
            Assert.NotEqual(initial, Compute());
        }

        [Fact]
        public void RecordStruct_UsesValueEquality()
        {
            Assert.Equal(Compute(), Compute());
            Assert.NotEqual(Compute(dimPercent: 50), Compute(dimPercent: 60));
        }

        [Fact]
        public void MinimizeSuppressionWindow_Is250ms()
        {
            Assert.Equal(250, TargetState.MinimizeSuppressionWindowMs);
        }

        [Theory]
        [InlineData(false, true, 1000, 1000, false)]    // 未置位：始终不抑制
        [InlineData(true, false, 0, 10_000, true)]      // 目标仍不可见：抑制保持（不按时间解除）
        [InlineData(true, true, 1000, 1000, true)]      // 恢复瞬间：动画窗口内仍抑制
        [InlineData(true, true, 1000, 1249, true)]      // 窗口内最后一毫秒
        [InlineData(true, true, 1000, 1250, false)]     // 到达 250ms 边界：解除
        [InlineData(true, true, 1000, 1350, false)]     // 超过窗口：解除
        public void IsMinimizeSuppressionActive_CoversWindowAndVisibility(
            bool suppressed, bool visible, long atMs, long nowMs, bool expected)
        {
            Assert.Equal(expected, TargetState.IsMinimizeSuppressionActive(suppressed, visible, atMs, nowMs));
        }
    }
}
