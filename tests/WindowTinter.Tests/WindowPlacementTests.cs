using WindowTinter.Views;
using Xunit;

namespace WindowTinter.Tests
{
    /// <summary>主窗口恢复/默认布局钳制：高 DPI 小屏下窗口不得出屏（标题栏/底栏保持可达）。</summary>
    public class WindowPlacementTests
    {
        // 1920×1080 任务栏在左：100% 工作区 [77,0,1843,1080]，虚拟屏 [0,0,1920,1080]
        [Fact]
        public void Default_At100Percent_CentersInWorkArea_Unchanged()
        {
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, false, 0, 0,
                77, 0, 1843, 1080, 0, 0, 1920, 1080);
            Assert.Equal(608.5, r.Left, 3);
            Assert.Equal(190, r.Top, 3);
            Assert.Equal(780, r.Width, 3);
            Assert.Equal(700, r.Height, 3);
        }

        // 175%：工作区 [77.14,0,1020,617.14] DIP，默认 780×700 放不下 → 高度钳到工作区高、顶部归 0
        [Fact]
        public void Default_At175Percent_ClampsHeightAndCentersInWorkArea()
        {
            double workLeft = 135 / 1.75, workW = 1785 / 1.75, vW = 1920 / 1.75, vH = 1080 / 1.75;
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, false, 0, 0,
                workLeft, 0, workW, vH, 0, 0, vW, vH);
            Assert.Equal(780, r.Width, 3);
            Assert.Equal(vH, r.Height, 3);              // 700 → 617.14（工作区整高）
            Assert.Equal(workLeft + (workW - 780) / 2, r.Left, 3);
            Assert.Equal(0, r.Top, 3);                  // 不再出现负 Top（标题栏出屏）
        }

        // 150%：100% 保存的 780×700@ (40,40) 恢复时底部超出 720 DIP 虚拟屏 → Top 钳到 20
        [Fact]
        public void SavedBounds_At150Percent_ClampsTopIntoVirtualScreen()
        {
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, true, 40, 40,
                116 / 1.5, 0, 1804 / 1.5, 720, 0, 0, 1280, 720);
            Assert.Equal(40, r.Left, 3);
            Assert.Equal(20, r.Top, 3);                 // 720 - 700
            Assert.Equal(700, r.Height, 3);
        }

        // 175%：保存的 780×700@ (40,40) → 高度钳到 617.14、Top 归 0
        [Fact]
        public void SavedBounds_At175Percent_ShrinksToVirtualScreenHeight()
        {
            double vW = 1920 / 1.75, vH = 1080 / 1.75;
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, true, 40, 40,
                135 / 1.75, 0, 1785 / 1.75, vH, 0, 0, vW, vH);
            Assert.Equal(vH, r.Height, 3);
            Assert.Equal(0, r.Top, 3);
            Assert.Equal(40, r.Left, 3);
        }

        // 多屏：保存位置在左侧副屏负坐标 → 保留位置，不被拉回主屏
        [Fact]
        public void SavedBounds_OnSecondaryMonitor_IsPreserved()
        {
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, true, -1500, 100,
                0, 0, 1920, 1040, -1920, 0, 3840, 1080);
            Assert.Equal(-1500, r.Left, 3);
            Assert.Equal(100, r.Top, 3);
            Assert.Equal(780, r.Width, 3);
            Assert.Equal(700, r.Height, 3);
        }

        // 位置完全飞出可见区（保存后被钳）：左/上/右/下都不超出虚拟屏
        [Fact]
        public void SavedBounds_OffScreen_IsClampedIntoVirtualScreen()
        {
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, true, 5000, -300,
                0, 0, 1920, 1080, 0, 0, 1920, 1080);
            Assert.Equal(1920 - 780, r.Left, 3);
            Assert.Equal(0, r.Top, 3);
        }

        // 极端：虚拟屏小于最小窗尺寸（如 1080p@200% 工作区仅 540 DIP 高）→ 不抛异常、不低于最小尺寸
        [Fact]
        public void TinyVirtualScreen_KeepsMinSizeWithoutThrowing()
        {
            var r = MainWindow.ClampWindowBounds(780, 700, 740, 560, false, 0, 0,
                40, 0, 880, 540, 0, 0, 960, 540);
            Assert.Equal(780, r.Width, 3);
            Assert.Equal(560, r.Height, 3);
            Assert.Equal(90, r.Left, 3);
            Assert.Equal(0, r.Top, 3);
        }
    }
}
