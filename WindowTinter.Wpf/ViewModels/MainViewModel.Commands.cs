using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Data;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using WindowTinter.Views;

namespace WindowTinter.ViewModels
{
    internal partial class MainViewModel : ObservableObject
    {
        // ════════════════════════════════════════════════════════════════
        // 命令（操作栏 / 卡头）
        // ════════════════════════════════════════════════════════════════

        public RelayCommand RefreshSnapshotsCommand { get; private set; }  // 卡头 ⟳
        public RelayCommand AddWindowCommand { get; private set; }         // + 添加窗口（D 阶段：WindowPickerWindow）
        public RelayCommand SaveCommand { get; private set; }              // 💾 保存配置
        public RelayCommand ExitCommand { get; private set; }              // 🚪 退出
        public RelayCommand OpenConfigFolderCommand { get; private set; }  // 📂 配置文件夹
        public RelayCommand AboutCommand { get; private set; }             // ℹ 关于
        public RelayCommand OpenSettingsCommand { get; private set; }      // 设置面板
        public RelayCommand RestoreGlobalCommand { get; private set; }     // 卡片「恢复全局」
        public RelayCommand ResetAllToGlobalCommand { get; private set; }  // 全局面板「全部恢复跟随全局」
        public RelayCommand ResetDefaultsCommand { get; private set; }     // 设置「恢复默认」
        public RelayCommand CheckUpdatesCommand { get; private set; }      // 检查更新（托盘 / 关于页）

        private void BuildCommands()
        {
            RefreshSnapshotsCommand = new RelayCommand(RefreshAllSnapshots);
            AddWindowCommand = new RelayCommand(PickWindow);
            SaveCommand = new RelayCommand(() => _settings.Save());
            ExitCommand = new RelayCommand(ExitApplication);
            OpenConfigFolderCommand = new RelayCommand(OpenConfigFolder);
            AboutCommand = new RelayCommand(ShowAbout);
            OpenSettingsCommand = new RelayCommand(ShowSettings);
            RestoreGlobalCommand = new RelayCommand(RestoreGlobalForSelected);
            ResetAllToGlobalCommand = new RelayCommand(ResetAllToGlobal);
            ResetDefaultsCommand = new RelayCommand(ResetGlobalDefaults);
            CheckUpdatesCommand = new RelayCommand(CheckForUpdatesInteractive);
        }

        private void ShowSettings()
        {
            var owner = Application.Current.MainWindow;
            // 托盘菜单唤起时主窗口可能已隐藏——先显示，避免模态面板无可见宿主
            if (owner != null && !owner.IsVisible)
            {
                owner.ShowInTaskbar = true;
                owner.Show();
                owner.WindowState = WindowState.Normal;
            }
            var dlg = new SettingsDialog { Owner = owner, DataContext = this };
            dlg.ShowDialog();
        }

        /// <summary>真实退出标记：MainWindow.Closing 据此走"释放+退出"而非"最小化到托盘"。</summary>
        public bool ReallyQuit { get; set; }

        /// <summary>托盘驻留时的保存（不释放效果）。</summary>
        public void SaveSettings() => _settings.Save();

        /// <summary>暴露 Settings 引用（用于窗口状态保存/恢复，View 直接读写字段）。</summary>
        public Settings GetSettings() => _settings;

        /// <summary>退出：置真实退出标记 → 关主窗（Closing 兜底释放全部）。</summary>
        public void ExitApplication()
        {
            ReallyQuit = true;
            // 走主窗口的统一退出入口：窗口从未显示过时不能依赖 Close() 的 Closing 链路
            if (Application.Current.MainWindow is WindowTinter.Views.MainWindow mw)
            {
                mw.RequestQuit();
                return;
            }
            Shutdown();
            Application.Current.Shutdown();
        }

        /// <summary>窗体关闭兜底（MainWindow.Closing）：不托盘时直接退出；托盘逻辑 D 阶段接入。</summary>
        public void Shutdown()
        {
            _autoBindTimer?.Stop();
            _saveDebounceTimer?.Stop();
            _refreshTimer?.Stop();
            try { _ticker.Stop(); _ticker.Dispose(); } catch { }
            try { _snapshotWorker?.Dispose(); } catch { }
            if (_winEventHook != IntPtr.Zero)
            {
                Native.UnhookWinEvent(_winEventHook);
                _winEventHook = IntPtr.Zero;
            }
            foreach (var e in _entries.ToList())
            {
                try { ReleaseTarget(e, "quit", updateUI: false); } catch { }
            }
            _settings.Save();
        }

        private void OpenConfigFolder()
        {
            var dir = Path.GetDirectoryName(Environment.ProcessPath) ?? ".";
            if (!Directory.Exists(dir)) Directory.CreateDirectory(dir);
            System.Diagnostics.Process.Start("explorer.exe", dir);
        }

        private void ShowAbout()
        {
            var dlg = new AboutDialog { Owner = Application.Current.MainWindow };
            dlg.ShowDialog();
            // 关于页的「检查更新」在对话框关闭后再进更新流程，避免模态嵌套
            if (dlg.CheckUpdatesRequested) CheckForUpdatesInteractive();
        }
    }
}
