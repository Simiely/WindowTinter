using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;
using WindowTinter.Update;

namespace WindowTinter.Views
{
    /// <summary>
    /// 更新对话框：检查中 / 已是最新 / 发现新版本 / 下载中 / 安装中 / 失败，共六种可见状态。
    /// 下载完成即安装：核对过大小与 sha256 后生成替换脚本，再由回调走主窗口的正常退出流程。
    /// </summary>
    public partial class UpdateDialog : Window
    {
        private enum Stage { Checking, UpToDate, Available, Downloading, Installing, Failed }

        private readonly UpdateCoordinator _updater;
        private readonly Action _installAndQuit;
        private readonly Stopwatch _clock = new Stopwatch();

        private CancellationTokenSource _cts;
        private ReleaseInfo _release;
        private DirectoryInfo _staged;
        private bool _busy;
        private bool _closed;
        private long _lastBytes;
        private long _lastMs;

        internal UpdateDialog(UpdateCoordinator updater, Action installAndQuit)
        {
            InitializeComponent();
            _updater = updater;
            _installAndQuit = installAndQuit;
            CurrentText.Text = "当前版本 v" + UpdateCoordinator.CurrentVersion;
            WindowTheme.EnableDarkTitleBar(this);
            Loaded += async (_, _) => await CheckAsync();
            Closing += (_, _) =>
            {
                _closed = true;
                try { _cts?.Cancel(); } catch { }
            };
        }

        private async Task CheckAsync()
        {
            SetStage(Stage.Checking);
            _staged = null;
            _cts = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            try
            {
                _release = await _updater.CheckAsync(_cts.Token);
                if (!_updater.IsNewer(_release))
                {
                    UpToDateText.Text = "已是最新版本 v" + UpdateCoordinator.CurrentVersion + "。";
                    SetStage(Stage.UpToDate);
                    return;
                }

                NewVersionText.Text = "发现新版本 v" + _release.Version;
                NotesText.Text = string.IsNullOrWhiteSpace(_release.Notes) ? "本次更新没有附加说明。" : _release.Notes.Trim();
                SetStage(Stage.Available);
                Diag.Log($"update: available {_release.Version} (current {UpdateCoordinator.CurrentVersion})");
            }
            catch (OperationCanceledException)
            {
                if (!_closed) ShowFailure("检查更新超时，请稍后重试。");
            }
            catch (Exception ex)
            {
                Diag.Log("update: check failed", ex);
                if (!_closed) ShowFailure("检查更新失败：" + ex.Message);
            }
        }

        private async Task DownloadAsync()
        {
            if (_release == null || _busy) return;

            SetStage(Stage.Downloading);
            _busy = true;
            _cts = new CancellationTokenSource();
            _clock.Restart();
            _lastBytes = 0;
            _lastMs = 0;
            DownloadBar.Value = 0;
            DownloadText.Text = "准备下载…";

            var progress = new Progress<string>(text => DownloadText.Text = text);
            var transfer = new Progress<DownloadProgress>(OnTransfer);
            try
            {
                _staged = await _updater.DownloadAsync(_release, progress, transfer, _cts.Token);
                DownloadBar.Value = 100;
                Install();
            }
            catch (OperationCanceledException)
            {
                if (!_closed) ShowFailure("已取消下载。");
            }
            catch (Exception ex)
            {
                Diag.Log("update: download failed", ex);
                if (!_closed) ShowFailure("下载或校验失败：" + ex.Message);
            }
            finally
            {
                _busy = false;
            }
        }

        private void OnTransfer(DownloadProgress p)
        {
            if (p.Total > 0) DownloadBar.Value = Math.Min(100.0, p.Received * 100.0 / p.Total);

            long now = _clock.ElapsedMilliseconds;
            if (now - _lastMs < 200 && p.Received < p.Total) return;

            double seconds = (now - _lastMs) / 1000.0;
            double speed = seconds > 0 ? (p.Received - _lastBytes) / seconds : 0;
            DownloadText.Text = $"{Format(p.Received)} / {Format(p.Total)} · {Format(speed)}/s";
            _lastMs = now;
            _lastBytes = p.Received;
        }

        private void Install()
        {
            SetStage(Stage.Installing);
            try
            {
                _updater.Apply(_staged, _release);
            }
            catch (Exception ex)
            {
                Diag.Log("update: apply failed", ex);
                ShowFailure("准备安装失败：" + ex.Message);
                return;
            }

            // 先把「正在安装」画出来，再走正常退出：退出会还原窗口效果，脚本等本进程结束后替换 exe。
            Dispatcher.BeginInvoke(new Action(() =>
            {
                try { _installAndQuit(); }
                catch (Exception ex) { Diag.Log("update: quit failed", ex); }
            }), DispatcherPriority.Background);
        }

        private void ShowFailure(string message)
        {
            FailedText.Text = message;
            SetStage(Stage.Failed);
        }

        private void SetStage(Stage stage)
        {
            CheckingPanel.Visibility = stage == Stage.Checking ? Visibility.Visible : Visibility.Collapsed;
            UpToDatePanel.Visibility = stage == Stage.UpToDate ? Visibility.Visible : Visibility.Collapsed;
            AvailablePanel.Visibility = stage == Stage.Available ? Visibility.Visible : Visibility.Collapsed;
            DownloadingPanel.Visibility = stage == Stage.Downloading ? Visibility.Visible : Visibility.Collapsed;
            InstallingPanel.Visibility = stage == Stage.Installing ? Visibility.Visible : Visibility.Collapsed;
            FailedPanel.Visibility = stage == Stage.Failed ? Visibility.Visible : Visibility.Collapsed;

            PrimaryButton.Visibility = stage == Stage.Available ? Visibility.Visible : Visibility.Collapsed;
            RetryButton.Visibility = stage == Stage.Failed ? Visibility.Visible : Visibility.Collapsed;
            CloseButton.Content = stage == Stage.Downloading ? "取消" : "关闭";
            CloseButton.IsEnabled = stage != Stage.Installing;
        }

        private async void OnPrimary(object sender, RoutedEventArgs e)
        {
            try { await DownloadAsync(); }
            catch (Exception ex) { Diag.Log("update: primary failed", ex); }
        }

        private async void OnRetry(object sender, RoutedEventArgs e)
        {
            try
            {
                if (_release != null && _updater.IsNewer(_release)) await DownloadAsync();
                else await CheckAsync();
            }
            catch (Exception ex) { Diag.Log("update: retry failed", ex); }
        }

        private void OnClose(object sender, RoutedEventArgs e)
        {
            try { _cts?.Cancel(); } catch { }
            Close();
        }

        private static string Format(double bytes)
        {
            if (bytes < 1024) return bytes.ToString("0") + " B";
            if (bytes < 1024 * 1024) return (bytes / 1024).ToString("0.0") + " KB";
            return (bytes / 1024 / 1024).ToString("0.0") + " MB";
        }
    }
}
