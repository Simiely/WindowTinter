using System;
using Xunit;
using WindowTinter.Update;

namespace WindowTinter.Tests
{
    /// <summary>
    /// 在线更新核心的纯函数测试：版本比较、清单解析容错、替换脚本的关键约束。
    /// 这些逻辑一旦回退会直接表现为「永远提示有新版本」或「更新后起不来」，所以逐条锁住。
    /// </summary>
    public sealed class UpdateTests
    {
        // ── 版本比较 ──────────────────────────────────────────────
        [Theory]
        [InlineData("7.5.5", "7.5.4", true)]
        [InlineData("7.10.0", "7.9.9", true)]
        [InlineData("7.5.4", "7.5.4", false)]
        [InlineData("7.5.3", "7.5.4", false)]
        [InlineData("v7.5.5", "7.5.4", true)]
        [InlineData("7.5.5+build.9", "7.5.4", true)]
        [InlineData("7.5.5-preview", "7.5.4", true)]
        [InlineData("7.5", "7.5.0", false)]
        [InlineData("7.5.0.1", "7.5.0", true)]
        [InlineData("", "7.5.4", false)]
        [InlineData("7.5.4", "", false)]
        [InlineData("abc", "7.5.4", false)]
        public void VersionOrder_ComparesNumerically(string candidate, string current, bool expected)
        {
            Assert.Equal(expected, VersionOrder.IsNewer(candidate, current));
        }

        [Fact]
        public void VersionOrder_Same_IgnoresPrefixAndSuffix()
        {
            Assert.True(VersionOrder.Same("v7.5.4", "7.5.4"));
            Assert.True(VersionOrder.Same("7.5.4+build", "7.5.4"));
            Assert.False(VersionOrder.Same("7.5.4", "7.5.5"));
        }

        // ── 清单解析 ──────────────────────────────────────────────
        private const string Schema2Json = """
        {
          "schema": 2,
          "app": "WindowTinter",
          "channel": "stable",
          "version": "7.5.5",
          "min_version": "7.0.0",
          "notes": "修复若干问题",
          "pub_date": "2026-12-14T10:00:00Z",
          "platforms": {
            "windows-x86_64": {
              "variant": "win-x64",
              "url": "https://example.test/WindowTinter-v7.5.5-win-x64.zip",
              "size": 666217,
              "sha256": "ABCDEF",
              "mirrors": ["https://ghproxy.net/https://example.test/a.zip", "  ", "https://ghfast.top/x.zip"]
            }
          }
        }
        """;

        [Fact]
        public void Parse_ReadsSchema2Platform()
        {
            var release = ReleaseManifest.Parse(Schema2Json);

            Assert.Equal("WindowTinter", release.App);
            Assert.Equal("7.5.5", release.Version);
            Assert.Equal("7.0.0", release.MinVersion);
            Assert.Equal("修复若干问题", release.Notes);
            Assert.Equal("https://example.test/WindowTinter-v7.5.5-win-x64.zip", release.Windows.Url);
            Assert.Equal(666217, release.Windows.Size);
            Assert.Equal("ABCDEF", release.Windows.Sha256);
            // 空白镜像被丢弃，有效镜像按顺序保留
            Assert.Equal(2, release.Windows.Mirrors.Count);
            Assert.Equal("https://ghproxy.net/https://example.test/a.zip", release.Windows.Mirrors[0]);
        }

        [Fact]
        public void Parse_FallsBackToFirstAsset()
        {
            string json = """
            {
              "version": "7.5.5",
              "assets": [
                { "url": "", "size": 1 },
                { "url": "https://example.test/second.zip", "size": 42, "sha256": "aa" }
              ]
            }
            """;

            var release = ReleaseManifest.Parse(json);

            Assert.Equal("https://example.test/second.zip", release.Windows.Url);
            Assert.Equal(42, release.Windows.Size);
            Assert.Empty(release.Windows.Mirrors);
        }

        [Theory]
        [InlineData("")]
        [InlineData("   ")]
        [InlineData("[]")]
        [InlineData("{\"version\":\"\"}")]
        [InlineData("{\"app\":\"WindowTinter\"}")]
        [InlineData("{\"version\":\"7.5.5\",\"platforms\":{}}")]
        [InlineData("not json")]
        public void Parse_RejectsUnusableManifest(string json)
        {
            Assert.ThrowsAny<Exception>(() => ReleaseManifest.Parse(json));
        }

        // ── 清单地址解析 ──────────────────────────────────────────
        [Fact]
        public void ManifestUrl_DefaultPointsToLatestReleaseAsset()
        {
            Assert.Equal(
                "https://github.com/Simiely/WindowTinter/releases/latest/download/latest.json",
                UpdateCoordinator.DefaultManifestUrl);
        }

        [Theory]
        [InlineData("http://127.0.0.1:8123/latest.json", "http://127.0.0.1:8123/latest.json")]
        [InlineData("  https://example.test/m.json  ", "https://example.test/m.json")]
        [InlineData("", "https://fallback.test/latest.json")]
        [InlineData(null, "https://fallback.test/latest.json")]
        [InlineData("file:///C:/tmp/latest.json", "https://fallback.test/latest.json")]
        [InlineData("not a url", "https://fallback.test/latest.json")]
        public void ManifestUrl_OverrideOnlyAcceptsHttp(string candidate, string expected)
        {
            Assert.Equal(expected, UpdateCoordinator.ResolveManifestUrl(candidate, "https://fallback.test/latest.json"));
        }

        // ── 替换脚本约束 ──────────────────────────────────────────
        private static string Script(string restartArgs = "") => UpdateApplicator.BuildScript(
            appDir: @"D:\Tool\WindowTinter",
            staged: @"D:\Tool\WindowTinter\update\staging\files",
            logPath: @"D:\Tool\WindowTinter\update\update.log",
            oldPid: 4321,
            version: "7.5.5",
            expectSize: 830000,
            expectSha: "deadbeef",
            restartArgs: restartArgs);

        [Fact]
        public void Script_UsesDedicatedMutexAndBackup()
        {
            string script = Script();

            Assert.Contains(@"Local\WindowTinter.UpdateApply", script);
            // 两份脚本并发会互相撞锁并回滚掉对方刚启动的实例：必须有单实例互斥
            Assert.Contains("$mutex.WaitOne(0)", script);
            Assert.Contains(@"update\WindowTinter.exe.bak", script);
            Assert.Contains("'WindowTinter.exe'", script);
        }

        [Fact]
        public void Script_WaitsOldProcessThenVerifiesInstalledExe()
        {
            string script = Script();

            // 等旧进程退出（最多 40 * 250ms），否则覆盖会失败
            Assert.Contains("$oldPid = 4321", script);
            Assert.Contains("-lt 40", script);
            Assert.Contains("Start-Sleep -Milliseconds 250", script);
            // 复制后自证：大小 + sha256 都对上才允许启动（sha256 用 .NET 算，不依赖 Get-FileHash）
            Assert.Contains("$expectSize = 830000", script);
            Assert.Contains("$expectSha = 'deadbeef'", script);
            Assert.Contains("SHA256]::Create()", script);
            Assert.DoesNotContain("Get-FileHash", script);
            Assert.Contains("installed sha256 mismatch", script);
            // 失败且未启动新版本时必须回滚旧 exe
            Assert.Contains("'rollback'", script);
        }

        [Fact]
        public void Script_SelfProvesLaunchAndFallsBack()
        {
            string script = Script();

            Assert.Contains("$proc.HasExited", script);
            Assert.Contains("attempt", script);
            Assert.Contains("explorer.exe", script);
            // 新版本已拉起后失败不得再覆盖安装目录
            Assert.Contains("apply failed after launch: keep installed files", script);
        }

        [Fact]
        public void Script_PropagatesRestartArguments()
        {
            string script = Script(restartArgs: "/startup");

            Assert.Contains("$restartArgs = '/startup'", script);
            Assert.Contains("-ArgumentList $restartArgs", script);
        }

        [Fact]
        public void Script_DoesNotHardExitProcess()
        {
            // 本程序退出必须走主窗口还原链路，脚本里不允许出现杀掉整个进程树的写法
            Assert.DoesNotContain("taskkill", Script(), StringComparison.OrdinalIgnoreCase);
        }
    }
}
