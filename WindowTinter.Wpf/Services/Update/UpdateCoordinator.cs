using System;
using System.IO;
using System.Net.Http;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;

namespace WindowTinter.Update
{
    /// <summary>
    /// 在线更新编排：读清单 → 比版本 → 下载校验 → 生成替换脚本。
    /// 清单固定放在本仓库 Release 的固定资产名上（方案 B：单 tag、不引入额外仓库）。
    /// </summary>
    internal sealed class UpdateCoordinator : IDisposable
    {
        /// <summary>固定入口：GitHub 会把 latest 指到最新一个正式 Release，资产名固定。</summary>
        public const string DefaultManifestUrl =
            "https://github.com/Simiely/WindowTinter/releases/latest/download/latest.json";

        /// <summary>
        /// 清单地址：默认走 GitHub 固定入口；本地联调/离线验证可用环境变量指向临时 HTTP 源
        /// （只在值为合法绝对 URL 时生效，发布版行为不变）。
        /// </summary>
        public static string ManifestUrl => ResolveManifestUrl(
            Environment.GetEnvironmentVariable("WINDOWTINTER_UPDATE_FEED"), DefaultManifestUrl);

        internal static string ResolveManifestUrl(string overrideUrl, string fallback)
        {
            if (!string.IsNullOrWhiteSpace(overrideUrl))
            {
                string candidate = overrideUrl.Trim();
                Uri parsed;
                if (Uri.TryCreate(candidate, UriKind.Absolute, out parsed) &&
                    (parsed.Scheme == Uri.UriSchemeHttps || parsed.Scheme == Uri.UriSchemeHttp))
                    return candidate;
            }
            return fallback;
        }

        private readonly HttpClient _http;
        private readonly UpdateDownloader _downloader;

        public UpdateCoordinator(HttpClient http)
        {
            _http = http ?? throw new ArgumentNullException(nameof(http));
            _downloader = new UpdateDownloader(http);
        }

        /// <summary>当前运行版本，取自程序集（csproj 是唯一来源）。</summary>
        public static string CurrentVersion
        {
            get
            {
                var ver = Assembly.GetExecutingAssembly().GetName().Version;
                return ver == null ? "0.0.0" : $"{ver.Major}.{ver.Minor}.{ver.Build}";
            }
        }

        public static HttpClient CreateHttpClient()
        {
            var http = new HttpClient { Timeout = TimeSpan.FromSeconds(100) };
            try
            {
                http.DefaultRequestHeaders.UserAgent.ParseAdd("WindowTinter-Updater/" + CurrentVersion);
            }
            catch { }
            return http;
        }

        /// <summary>拉清单并判断是否有更新；网络/解析异常原样抛出，由调用方决定静默还是提示。</summary>
        public async Task<ReleaseInfo> CheckAsync(CancellationToken token)
        {
            return await _downloader.FetchManifestAsync(ManifestUrl, token).ConfigureAwait(false);
        }

        public bool IsNewer(ReleaseInfo release)
            => release != null && VersionOrder.IsNewer(release.Version, CurrentVersion);

        public Task<DirectoryInfo> DownloadAsync(
            ReleaseInfo release,
            IProgress<string> progress,
            IProgress<DownloadProgress> transfer,
            CancellationToken token)
        {
            var staging = UpdateApplicator.StagingDirectory();
            return _downloader.DownloadAndStageAsync(release, staging, progress, transfer, token);
        }

        /// <summary>
        /// 生成并启动替换脚本。返回后调用方必须立刻走正常退出流程
        /// （MainViewModel.ExitApplication，释放窗口效果），脚本会等本进程退出再替换。
        /// </summary>
        public void Apply(DirectoryInfo staged, ReleaseInfo release)
        {
            var script = UpdateApplicator.WriteApplyScript(staged, release, UpdateApplicator.RestartArguments());
            Diag.Log($"update: apply script ready, version={release.Version}, staged={staged.FullName}");
            UpdateApplicator.Launch(script);
        }

        public void Dispose()
        {
            try { _http.Dispose(); } catch { }
        }
    }
}
