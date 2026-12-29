using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Shell;
using WindowTinter.ViewModels;

namespace WindowTinter.Views
{
    /// <summary>主窗口圆角四参数（逐像素定稿；唯一来源，XAML 通过 x:Static 引用）。</summary>
    public static class WindowGeometry
    {
        public const int OuterRadius = 23;   // 窗口外轮廓（HRGN / WindowChrome）
        public const int FrameRadius = 14;   // 根 Border 描边弧
        public const int ClipRadius = 13;    // 根内容裁切
        public const int ClipInset = 0;      // 裁切矩形相对窗口边缘的内缩
        public static CornerRadius OuterCorner => new CornerRadius(OuterRadius);
        public static CornerRadius FrameCorner => new CornerRadius(FrameRadius);
    }

    /// <summary>
    /// 主窗口：一屏两区（左目标行列表 + 右属性/设置面板）。DataContext = MainViewModel。
    /// 关闭拦截：勾选"最小化到托盘"时隐藏驻留（效果继续）；真实退出（托盘退出）才释放全部。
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
            // 收托盘 / 最小化时关闭 spinner 等循环动画（WPF 不会因不可见自动停）
            IsVisibleChanged += (_, _) => SyncAnimations();
            StateChanged += (_, _) => SyncAnimations();
            // 加载 → 恢复窗口状态 → 构建托盘
            SourceInitialized += (_, _) => { RestoreWindowState(); InstallMaximizeClamp(); };
            // 托盘必须在这里建：静默启动时窗口从不 Show，Loaded 永不到达，托盘图标不能依赖它
            BuildTray();
            Loaded += (_, _) =>
            {
                _vm.SilentStartup = false;   // 窗口已打开：之后重新绑定恢复提权提示
                AdaptEmptyHeight();
            };
            _vm.Targets.CollectionChanged += (_, _) => AdaptEmptyHeight();
            // 标题栏深色（immersive dark mode），与背景 #1E1E1E 协调
            WindowTheme.EnableDarkTitleBar(this);
            // 主窗圆角：根 Border 描弧；内容按内圆角裁切，最大化时窗口为直角则同步取消
            RootContent.SizeChanged += (_, _) => UpdateFrameClip();
            StateChanged += (_, _) => UpdateFrameClip();
            DpiChanged += (_, _) => UpdateFrameClip();
        }

        /// <summary>
        /// 圆角收口：根 Border 画外轮廓与 1px 描边，根内容 Grid 按内圆角裁切，
        /// 避免标题栏/底栏的矩形底色越过 1px 弧线。最大化时切直角并取消裁切。
        /// </summary>
        // Clip 缓存：SizeChanged 也会被非窗口尺寸的布局变化触发，参数没变就不重建几何对象
        private double _lastClipW = -1, _lastClipH = -1, _lastClipInset = -1;
        private int _lastClipRadius = -1;
        private bool _lastClipMaximized;

        private void UpdateFrameClip()
        {
            if (RootFrame == null || RootContent == null) return;
            bool maximized = WindowState == WindowState.Maximized;
            RootFrame.CornerRadius = new CornerRadius(maximized ? 0 : WindowGeometry.FrameRadius);

            double w = RootContent.ActualWidth, h = RootContent.ActualHeight;
            double inset = maximized ? 0 : WindowGeometry.ClipInset;

            bool same = Math.Abs(w - _lastClipW) < 0.5 && Math.Abs(h - _lastClipH) < 0.5
                && inset == _lastClipInset && WindowGeometry.ClipRadius == _lastClipRadius
                && maximized == _lastClipMaximized;
            if (!same)
            {
                _lastClipW = w; _lastClipH = h; _lastClipInset = inset;
                _lastClipRadius = WindowGeometry.ClipRadius; _lastClipMaximized = maximized;

                if (maximized || w <= 0 || h <= 0 || w - inset * 2 <= 0 || h - inset * 2 <= 0)
                {
                    RootContent.Clip = null;
                }
                else
                {
                    RootContent.Clip = new RectangleGeometry(
                        new Rect(inset, inset, w - inset * 2, h - inset * 2),
                        WindowGeometry.ClipRadius, WindowGeometry.ClipRadius);
                }
            }

            ApplyOuterRegion(maximized);
        }

        /// <summary>
        /// 直接 SetWindowRgn 重画外轮廓：WindowChrome 的 CornerRadius 运行时改动只触发重绘，
        /// 其 _SetRoundingRegion 在窗口状态未变时直接 return，不会重建 HRGN，所以按同一算法自己重建。
        /// 最大化仍交给 WindowChrome 的直角区域，避免在满屏窗口里挖圆角。
        /// </summary>
        private void ApplyOuterRegion(bool maximized)
        {
            if (maximized || WindowState == WindowState.Minimized) return;
            var hwnd = new WindowInteropHelper(this).Handle;
            if (hwnd == IntPtr.Zero || ActualWidth <= 0 || ActualHeight <= 0) return;

            var dpi = VisualTreeHelper.GetDpi(this);
            int pw = (int)Math.Ceiling(ActualWidth * dpi.DpiScaleX);
            int ph = (int)Math.Ceiling(ActualHeight * dpi.DpiScaleY);
            int r = (int)Math.Ceiling(WindowGeometry.OuterRadius * dpi.DpiScaleX);
            // 与 WindowChromeWorker 一致：右下各补 1px，半径按设备像素取整
            IntPtr rgn = Native.CreateRoundRectRgn(0, 0, pw + 1, ph + 1, r, r);
            if (rgn == IntPtr.Zero) return;
            if (Native.SetWindowRgn(hwnd, rgn, true) == 0)
                Native.DeleteObject(rgn);   // 失败时区域仍归我们；成功由系统接管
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
            int fx = Native.GetSystemMetrics(Native.SM_CXSIZEFRAME) + Native.GetSystemMetrics(Native.SM_CXPADDEDBORDER);
            int fy = Native.GetSystemMetrics(Native.SM_CYSIZEFRAME) + Native.GetSystemMetrics(Native.SM_CXPADDEDBORDER);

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
