using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using WindowTinter.ViewModels;

namespace WindowTinter.Views
{
    /// <summary>
    /// 主窗口：普通矩形不透明窗口（无圆角 HRGN、无内容裁切、无阴影/渐变），一屏两区（左目标行列表 + 右属性/设置面板）。
    /// DataContext = MainViewModel。关闭拦截：勾选"最小化到托盘"时隐藏驻留（效果继续）；真实退出（托盘退出）才释放全部。
    /// </summary>
    public partial class MainWindow : Window
    {
        private readonly MainViewModel _vm;
        private TrayService _tray;

        public MainWindow(bool startHidden = false)
        {
            InitializeComponent();

            _vm = new MainViewModel(startHidden);
            DataContext = _vm;
            // 版本展示统一从程序集读取（csproj 是唯一来源，禁止硬编码版本号）
            Title = string.IsNullOrEmpty(_vm.AppVersion) ? "暗幕" : $"暗幕 {_vm.AppVersion}";
            Closing += OnClosing;
            // 窗口可见/最小化切换：主窗不可见时不自动抓快照（按需），重新可见时补齐缺失缩略图
            IsVisibleChanged += (_, _) => SyncUiActive();
            StateChanged += (_, _) => SyncUiActive();
            // 加载 → 恢复窗口状态 + 最大化钳制
            SourceInitialized += (_, _) => { RestoreWindowState(); InstallMaximizeClamp(); };
            // 托盘必须在这里建：静默启动时窗口从不 Show，Loaded 永不到达，托盘图标不能依赖它
            BuildTray();
            Loaded += (_, _) =>
            {
                _vm.SilentStartup = false;   // 窗口已打开：之后重新绑定恢复提权提示
                AdaptEmptyHeight();
            };
            _vm.Targets.CollectionChanged += (_, _) => AdaptEmptyHeight();
        }

        /// <summary>
        /// 点击任意其它控件前（切行 / 滑块 / 按钮）先提交别名输入框里尚未失焦提交的文本，
        /// 避免「改完别名直接点另一行」时编辑丢失。
        /// </summary>
        private void OnWindowPreviewMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
        {
            if (AliasBox != null && AliasBox.IsKeyboardFocused) CommitAliasEdit();
        }

        /// <summary>别名输入 Enter 提交（LostFocus 由绑定自身处理）。</summary>
        private void OnAliasKeyDown(object sender, KeyEventArgs e)
        {
            if (e.Key != Key.Enter) return;
            CommitAliasEdit();
            Keyboard.ClearFocus();
            e.Handled = true;
        }

        /// <summary>把右侧别名输入框里尚未失焦提交的文本落盘（切换行 / 收起 / 关闭窗口前调用）。</summary>
        private void CommitAliasEdit()
        {
            AliasBox?.GetBindingExpression(TextBox.TextProperty)?.UpdateSource();
        }

        /// <summary>Esc 取消选中（收起右侧属性）；滑块拖动中先释放捕获结束拖动（本次不取消选中）。</summary>
        private void OnWindowPreviewKeyDown(object sender, KeyEventArgs e)
        {
            if (e.Key != Key.Escape) return;
            if (Mouse.Captured is Thumb)
            {
                Mouse.Capture(null);
                e.Handled = true;
                return;
            }
            if (_vm.SelectedTarget == null) return;
            CommitAliasEdit();
            _vm.CollapseTarget();
            e.Handled = true;
        }

        // ── 无边框窗口最大化：按显示器工作区钳制（否则 Win10 会连任务栏区域一起盖掉 + 顶部越界 7px）──
        private void InstallMaximizeClamp()
        {
            if (PresentationSource.FromVisual(this) is HwndSource src)
                src.AddHook(OnWindowMessage);
        }

        private IntPtr OnWindowMessage(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
        {
            if (msg != Native.WM_GETMINMAXINFO) return IntPtr.Zero;

            var mmi = Marshal.PtrToStructure<Native.MINMAXINFO>(lParam);
            var mi = new Native.MONITORINFO { cbSize = Marshal.SizeOf<Native.MONITORINFO>() };
            if (!Native.GetMonitorInfoW(Native.MonitorFromWindow(hwnd, Native.MONITOR_DEFAULTTONEAREST), ref mi))
                return IntPtr.Zero;

            // 最大化矩形 = 工作区向外扩一圈不可见缩放边框（客户区正好等于工作区）
            // 用 ForDpi 按窗口所在显示器 DPI 取边框度量（GetSystemMetrics 不随每显示器 DPI 变化）
            uint dpi = Native.GetDpiForWindow(hwnd);
            int fx = dpi > 0
                ? Native.GetSystemMetricsForDpi(Native.SM_CXSIZEFRAME, dpi) + Native.GetSystemMetricsForDpi(Native.SM_CXPADDEDBORDER, dpi)
                : Native.GetSystemMetrics(Native.SM_CXSIZEFRAME) + Native.GetSystemMetrics(Native.SM_CXPADDEDBORDER);
            int fy = dpi > 0
                ? Native.GetSystemMetricsForDpi(Native.SM_CYSIZEFRAME, dpi) + Native.GetSystemMetricsForDpi(Native.SM_CXPADDEDBORDER, dpi)
                : Native.GetSystemMetrics(Native.SM_CYSIZEFRAME) + Native.GetSystemMetrics(Native.SM_CXPADDEDBORDER);

            mmi.ptMaxPosition.X = mi.rcWork.Left - fx;
            mmi.ptMaxPosition.Y = mi.rcWork.Top - fy;
            mmi.ptMaxSize.X = mi.rcWork.Width + 2 * fx;
            mmi.ptMaxSize.Y = mi.rcWork.Height + 2 * fy;

            Marshal.StructureToPtr(mmi, lParam, false);
            return IntPtr.Zero;
        }

        // ── 标题栏窗控（自绘 chrome）──
        private void OnMinClick(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;

        private void OnMaxClick(object sender, RoutedEventArgs e)
            => WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;

        private void OnCloseClick(object sender, RoutedEventArgs e) => Close();

        // ── 空状态高度自适应（空列表最小 560，恢复时回到用户原高度）──
        private double _heightBeforeEmpty;
        private bool _autoShrunk;

        private void AdaptEmptyHeight()
        {
            if (WindowState != WindowState.Normal) return;
            if (_vm.IsEmpty)
            {
                if (Height > 560)
                {
                    _heightBeforeEmpty = Height;
                    Height = 560;
                    _autoShrunk = true;
                }
            }
            else if (_autoShrunk && Height <= 560.5)
            {
                Height = _heightBeforeEmpty > 0 ? _heightBeforeEmpty : 700;
                _autoShrunk = false;
            }
        }

    }
}
