using System;
using System.ComponentModel;
using System.Windows;

namespace WindowTinter.Views
{
    /// <summary>
    /// 主窗口「生命周期与托盘」：窗口位置恢复/保存、托盘开合、关闭拦截、真实退出。
    /// 与 MainWindow.xaml.cs（圆角/DPI/窗口消息/卡片输入）同属一个 partial 类，仅按关注点分文件。
    /// </summary>
    public partial class MainWindow
    {
        /// <summary>从 Settings 恢复窗口位置/尺寸/最大化（SourceInitialized 时调用，确保 DPI/屏幕信息就绪）。</summary>
        private void RestoreWindowState()
        {
            var s = _vm.GetSettings();
            if (s.WindowWidth > 50) Width = s.WindowWidth;
            if (s.WindowHeight > 50) Height = s.WindowHeight;
            if (s.WindowLeft >= 0 && s.WindowTop >= 0)
            {
                // 校验位置在可见屏幕内（多屏拔掉后防止窗口飞出）
                var vLeft = SystemParameters.VirtualScreenLeft;
                var vTop = SystemParameters.VirtualScreenTop;
                var vRight = vLeft + SystemParameters.VirtualScreenWidth;
                var vBottom = vTop + SystemParameters.VirtualScreenHeight;
                if (s.WindowLeft + Width > vLeft + 50 && s.WindowLeft < vRight - 50 &&
                    s.WindowTop + Height > vTop + 50 && s.WindowTop < vBottom - 50)
                {
                    WindowStartupLocation = WindowStartupLocation.Manual;
                    Left = s.WindowLeft;
                    Top = s.WindowTop;
                }
            }
            if (s.WindowMaximized) WindowState = WindowState.Maximized;
        }

        /// <summary>保存窗口最终位置/尺寸/最大化到 Settings（真实退出时调用）。</summary>
        private void SaveWindowState()
        {
            var s = _vm.GetSettings();
            s.WindowMaximized = WindowState == WindowState.Maximized;
            // 最大化时保存还原尺寸（Left/Top/Width/Height=RestoreBounds 才有值）
            if (WindowState == WindowState.Normal)
            {
                s.WindowLeft = Left;
                s.WindowTop = Top;
                s.WindowWidth = Width;
                // 空状态自动收缩的高度不写入配置，避免下次启动把 560 当成用户尺寸
                s.WindowHeight = _autoShrunk ? (_heightBeforeEmpty > 0 ? _heightBeforeEmpty : 720) : Height;
            }
            else if (RestoreBounds != Rect.Empty)
            {
                s.WindowLeft = RestoreBounds.Left;
                s.WindowTop = RestoreBounds.Top;
                s.WindowWidth = RestoreBounds.Width;
                s.WindowHeight = RestoreBounds.Height;
            }
        }

        private void BuildTray() => _tray = new TrayService(_vm, IsWindowOpen, ToggleWindow);

        /// <summary>窗口是否真正"打开"（可见且非最小化）——托盘菜单文案与开合判断。</summary>
        private bool IsWindowOpen() => IsVisible && WindowState != WindowState.Minimized;

        /// <summary>仅在窗口可见且非最小化时允许循环动画（spinner）播放。</summary>
        private void SyncAnimations() => _vm.SetAnimationsEnabled(IsWindowOpen());

        /// <summary>开合切换（对齐 WinForms Tray.ToggleWindow）。</summary>
        private void ToggleWindow()
        {
            if (IsWindowOpen())
            {
                Hide();
                ShowInTaskbar = false;
            }
            else
            {
                ShowFromTray();
            }
        }

        /// <summary>
        /// 从托盘打开主窗口：只把「最小化」还原为普通态，保留上次最大化的还原状态。
        /// 静默启动后首次 Show 时，RestoreWindowState 会在 SourceInitialized 里设最大化，不能在这里无条件改写。
        /// </summary>
        private void ShowFromTray()
        {
            ShowInTaskbar = true;
            Show();
            if (WindowState == WindowState.Minimized) WindowState = WindowState.Normal;
            Activate();
        }

        /// <summary>第二实例（用户又双击了 exe）请求显示主窗口。</summary>
        public void ShowFromSecondInstance()
        {
            if (IsWindowOpen())
            {
                Activate();
                return;
            }
            ShowFromTray();
        }

        /// <summary>
        /// 退出请求（托盘「退出」）。窗口从未显示过时 IsLoaded=false，Close() 的 Closing 链路不可依赖，
        /// 这里直接完成同一套释放流程，避免进程残留或目标窗口状态没还原。
        /// </summary>
        public void RequestQuit()
        {
            if (IsLoaded)
            {
                Close();
                return;
            }
            try { _tray?.Dispose(); } catch { }
            _vm.Shutdown();   // 内含 SaveSettings + 释放全部目标
            Application.Current.Shutdown();
        }

        private void OnClosing(object sender, CancelEventArgs e)
        {
            CommitAliasEdit();
            if (!_vm.ReallyQuit && _vm.MinimizeToTray)
            {
                // 最小化到托盘：只存盘，效果继续运行
                _vm.SaveSettings();
                e.Cancel = true;
                Hide();
                ShowInTaskbar = false;
                return;
            }
            // 真实退出：保存窗口状态 → 释放托盘 → 全部还原（托盘释放异常不得中断还原流程）
            try { SaveWindowState(); _vm.SaveSettings(); } catch { }
            try { _tray?.Dispose(); } catch { }
            _vm.Shutdown();
        }
    }
}
