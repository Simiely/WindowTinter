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

        public RelayCommand RefreshSnapshotsCommand { get; private set; }  // 工具栏刷新快照
        public RelayCommand AddWindowCommand { get; private set; }         // 拾取目标窗口
        public RelayCommand OpenConfigFolderCommand { get; private set; }  // 配置文件夹
        public RelayCommand OpenProjectPageCommand { get; private set; }   // GitHub 项目页
        public RelayCommand OpenSettingsCommand { get; private set; }      // 托盘「设置」：显示主窗口（设置区在右侧面板）
        public RelayCommand RestoreGlobalCommand { get; private set; }     // 选中目标「恢复全局」
        public RelayCommand ResetAllToGlobalCommand { get; private set; }  // 「全部恢复跟随全局」
        public RelayCommand ResetDefaultsCommand { get; private set; }     // 全局参数「恢复默认」
        public RelayCommand RemoveSelectedCommand { get; private set; }    // 删除选中目标
        public RelayCommand CheckUpdatesCommand { get; private set; }      // 检查更新（托盘 / 面板）

        private void BuildCommands()
        {
            RefreshSnapshotsCommand = new RelayCommand(RefreshAllSnapshots);
            AddWindowCommand = new RelayCommand(PickWindow);
            OpenConfigFolderCommand = new RelayCommand(OpenConfigFolder);
            OpenProjectPageCommand = new RelayCommand(OpenProjectPage);
            OpenSettingsCommand = new RelayCommand(ShowSettings);
            RestoreGlobalCommand = new RelayCommand(RestoreGlobalForSelected);
            ResetAllToGlobalCommand = new RelayCommand(ResetAllToGlobal);
            ResetDefaultsCommand = new RelayCommand(ResetGlobalDefaults);
            RemoveSelectedCommand = new RelayCommand(() => RemoveTarget(SelectedTarget));
            CheckUpdatesCommand = new RelayCommand(CheckForUpdatesInteractive);
        }

        /// <summary>托盘「设置」：设置区常驻主窗口右侧，这里只负责把主窗口显示并激活。</summary>
        private void ShowSettings()
        {
            if (Application.Current.MainWindow is WindowTinter.Views.MainWindow mw) mw.ShowFromSecondInstance();
        }

        /// <summary>真实退出标记：MainWindow.Closing 据此走"释放+退出"而非"最小化到托盘"。</summary>
        public bool ReallyQuit { get; set; }

        /// <summary>立即落盘（开关/改名/删除/启停/退出/托盘驻留等场景的唯一写盘入口，不释放效果）。</summary>
        public void SaveSettings() => _settings.Save();

        /// <summary>200ms 防抖落盘（滑块拖动）：连续改动只写最后一次；立即写盘走 <see cref="SaveSettings"/>。</summary>
        private void SaveSettingsDebounced()
        {
            _saveDebounceTimer.Stop();
            _saveDebounceTimer.Start();
        }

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
            SaveSettings();
        }

        private void OpenConfigFolder()
        {
            var dir = Path.GetDirectoryName(Environment.ProcessPath) ?? ".";
            if (!Directory.Exists(dir)) Directory.CreateDirectory(dir);
            System.Diagnostics.Process.Start("explorer.exe", dir);
        }

        private void OpenProjectPage()
        {
            try { Process.Start(new ProcessStartInfo("https://github.com/Simiely/WindowTinter") { UseShellExecute = true }); }
            catch { }
        }
    }
}
