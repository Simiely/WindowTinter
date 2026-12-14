using System;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;
using WindowTinter.Update;
using WindowTinter.Views;

namespace WindowTinter.ViewModels
{
    /// <summary>
    /// 在线更新：托盘/关于页手动检查 + 启动后静默探测（只提示，不下载）。
    /// 清单固定读本仓库 Release 的 latest.json（方案 B）。
    /// </summary>
    internal partial class MainViewModel
    {
        private UpdateCoordinator _updater;
        private DispatcherTimer _startupUpdateTimer;
        private bool _updateCheckRunning;

        /// <summary>后台探测到新版本（参数为版本号）：托盘用它弹气泡提示。</summary>
        public event Action<string> UpdateFound;

        private UpdateCoordinator Updater
            => _updater ?? (_updater = new UpdateCoordinator(UpdateCoordinator.CreateHttpClient()));

        /// <summary>托盘菜单 / 关于页「检查更新」：打开更新对话框。</summary>
        private void CheckForUpdatesInteractive()
        {
            var owner = Application.Current.MainWindow;
            // 托盘唤起时主窗口可能已隐藏：先显示，避免模态面板没有可见宿主
            if (owner != null && !owner.IsVisible)
            {
                owner.ShowInTaskbar = true;
                owner.Show();
                owner.WindowState = WindowState.Normal;
            }

            var dlg = new UpdateDialog(Updater, InstallAndQuit) { Owner = owner };
            dlg.ShowDialog();
        }

        /// <summary>
        /// 安装前退出：必须走正常退出链路（ReallyQuit → 还原 alpha/LAYERED/TOPMOST），
        /// 不能像通用更新器那样 Environment.Exit，否则用户窗口会残留半透明。
        /// </summary>
        private void InstallAndQuit()
        {
            Diag.Log("update: installing, quitting for exe replacement");
            ExitApplication();
        }

        /// <summary>启动后 8 秒静默探测：5 秒超时、失败静默、24 小时内不重复。</summary>
        public void StartBackgroundUpdateCheck()
        {
            if (!_settings.CheckUpdatesOnStartup) return;

            var last = _settings.LastUpdateCheckUtc;
            if (last.HasValue && DateTime.UtcNow - last.Value < TimeSpan.FromHours(24)) return;

            _startupUpdateTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(8) };
            _startupUpdateTimer.Tick += async (_, _) =>
            {
                _startupUpdateTimer.Stop();
                await CheckUpdatesInBackgroundAsync();
            };
            _startupUpdateTimer.Start();
        }

        private async Task CheckUpdatesInBackgroundAsync()
        {
            if (_updateCheckRunning) return;
            _updateCheckRunning = true;

            // 记录尝试时间：失败也写盘，避免离线时每次启动都去撞网络
            _settings.LastUpdateCheckUtc = DateTime.UtcNow;
            _settings.Save();

            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            try
            {
                var release = await Updater.CheckAsync(cts.Token);
                if (!Updater.IsNewer(release)) return;
                if (!string.IsNullOrEmpty(_settings.SkippedVersion) && VersionOrder.Same(_settings.SkippedVersion, release.Version))
                    return;

                Diag.Log($"update: background found {release.Version}");
                try { UpdateFound?.Invoke(release.Version); } catch { }
            }
            catch (OperationCanceledException)
            {
                Diag.Log("update: background check timeout");
            }
            catch (Exception ex)
            {
                Diag.Log("update: background check failed", ex);
            }
            finally
            {
                _updateCheckRunning = false;
            }
        }
    }
}
