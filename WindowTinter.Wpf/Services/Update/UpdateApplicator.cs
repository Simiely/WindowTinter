using System;
using System.Diagnostics;
using System.IO;
using System.Text;

namespace WindowTinter.Update
{
    /// <summary>
    /// 生成独立 PowerShell 脚本完成替换：等旧进程退出 → 备份当前 exe →
    /// 复制 staging 文件 → 校验 → 启动新版本；失败时回滚。
    /// 用独立脚本是因为进程不能覆盖自己正在运行的 exe。
    /// </summary>
    internal static class UpdateApplicator
    {
        public const string ExeName = "WindowTinter.exe";
        public const string MutexName = @"Local\WindowTinter.UpdateApply";

        public static string AppDirectory()
        {
            string path = Environment.ProcessPath;
            if (string.IsNullOrWhiteSpace(path)) path = AppContext.BaseDirectory;
            return Path.GetDirectoryName(Path.GetFullPath(path)) ?? AppContext.BaseDirectory;
        }

        public static DirectoryInfo StagingDirectory()
            => new DirectoryInfo(Path.Combine(AppDirectory(), "update", "staging"));

        public static FileInfo WriteApplyScript(DirectoryInfo stagedFiles, ReleaseInfo release, string restartArgs)
        {
            string appDir = AppDirectory();
            string root = Path.Combine(appDir, "update");
            string scriptPath = Path.Combine(root, "apply.ps1");
            string logPath = Path.Combine(root, "update.log");

            string exe = Path.Combine(stagedFiles.FullName, ExeName);
            if (!File.Exists(exe)) throw new FileNotFoundException("更新包缺少 " + ExeName, exe);
            var info = new FileInfo(exe);

            string script = BuildScript(
                Q(appDir), Q(stagedFiles.FullName), Q(logPath), Environment.ProcessId,
                release.Version, info.Length, UpdateDownloader.Sha256(exe), Q(restartArgs ?? ""));
            Directory.CreateDirectory(root);
            File.WriteAllText(scriptPath, script, new UTF8Encoding(encoderShouldEmitUTF8Identifier: true));
            return new FileInfo(scriptPath);
        }

        public static void Launch(FileInfo script)
        {
            var start = new ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"" + script.FullName + "\"",
                WorkingDirectory = script.DirectoryName ?? AppDirectory(),
                UseShellExecute = false,
                CreateNoWindow = true
            };
            Process.Start(start);
        }

        /// <summary>重启时透传的原始命令行参数（不含 exe 本身）。</summary>
        public static string RestartArguments()
        {
            var parts = Environment.GetCommandLineArgs();
            if (parts.Length <= 1) return "";
            var sb = new StringBuilder();
            for (int i = 1; i < parts.Length; i++)
            {
                if (sb.Length > 0) sb.Append(' ');
                sb.Append(Quote(parts[i]));
            }
            return sb.ToString();
        }

        private static string Quote(string value)
            => value.IndexOf(' ') >= 0 ? "\"" + value.Replace("\"", "\\\"") + "\"" : value;

        private static string Q(string value) => value.Replace("'", "''");

        /// <summary>生成替换脚本正文。internal 供单测直接断言脚本里的关键约束，不落盘。</summary>
        internal static string BuildScript(
            string appDir, string staged, string logPath, int oldPid, string version,
            long expectSize, string expectSha, string restartArgs)
            => $$"""
$ErrorActionPreference = 'Stop'
$appDir = '{{appDir}}'
$staged = '{{staged}}'
$exe = '{{ExeName}}'
$oldPid = {{oldPid}}
$logPath = '{{logPath}}'
$expectSize = {{expectSize}}
$expectSha = '{{expectSha}}'
$restartArgs = '{{restartArgs}}'

function Log([string]$m) {
  try { Add-Content -LiteralPath $logPath -Value ((Get-Date).ToString('yyyy-MM-dd HH:mm:ss') + ' ' + $m) -Encoding UTF8 } catch {}
}
# 用 .NET 直接算 sha256，不依赖 PowerShell 的哈希 cmdlet（Utility 模块在某些环境里加载不到，
# 真机联调时踩过：复制已经完成，却因为找不到哈希 cmdlet 直接回滚）。
function Get-Sha256([string]$path) {
  $stream = [System.IO.File]::OpenRead($path)
  try {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    return ([System.BitConverter]::ToString($sha.ComputeHash($stream)) -replace '-', '').ToLowerInvariant()
  }
  finally { $stream.Dispose() }
}
function Launch([string]$path) {
  if ($restartArgs) { return (Start-Process -FilePath $path -WorkingDirectory $appDir -ArgumentList $restartArgs -PassThru) }
  return (Start-Process -FilePath $path -WorkingDirectory $appDir -PassThru)
}

# 只允许一个 apply 脚本在跑：两份脚本同时往安装目录复制会互相撞锁，
# 后一份失败后回滚，会把前一份刚启动的新实例一起搞死。
$mutex = New-Object System.Threading.Mutex($false, '{{MutexName}}')
$owned = $false
try { $owned = $mutex.WaitOne(0) } catch {}
if (-not $owned) {
  Log 'apply skipped: another apply is already running'
  exit 0
}

$launched = $false
try {
  Log 'apply v{{version}}: waiting for old process'
  for ($i = 0; $i -lt 40; $i++) {
    if (-not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 250
  }
  if (Get-Process -Id $oldPid -ErrorAction SilentlyContinue) {
    Stop-Process -Id $oldPid -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
  }

  $backup = Join-Path $appDir 'update\WindowTinter.exe.bak'
  $current = Join-Path $appDir $exe
  if (Test-Path -LiteralPath $backup) { Remove-Item -LiteralPath $backup -Force }
  if (Test-Path -LiteralPath $current) { Copy-Item -LiteralPath $current -Destination $backup -Force }

  Log 'copy staged files'
  for ($i = 0; $i -lt 10; $i++) {
    try {
      Copy-Item -Path (Join-Path $staged '*') -Destination $appDir -Recurse -Force
      break
    }
    catch {
      if ($i -eq 9) { throw }
      Start-Sleep -Milliseconds 300
    }
  }

  if (-not (Test-Path -LiteralPath $current)) { throw '更新包缺少 WindowTinter.exe' }

  # 复制完先自证：大小与 sha256 都要对上才允许启动，别拿半个文件去跑。
  $installed = Get-Item -LiteralPath $current
  if ($expectSize -gt 0 -and $installed.Length -ne $expectSize) {
    throw ('installed size mismatch: expect ' + $expectSize + ', got ' + $installed.Length)
  }
  if ($expectSha) {
    $actual = Get-Sha256 $current
    if ($actual -ne $expectSha) { throw ('installed sha256 mismatch: ' + $actual) }
  }

  Log 'launch new version'
  # 启动要自证：拿到进程再等 1.5 秒看它有没有立刻消失，并重试 + 兜底，
  # 别让用户更新完发现程序不见了。
  for ($n = 1; $n -le 3; $n++) {
    $proc = Launch $current
    Start-Sleep -Milliseconds 1500
    if ($proc -and -not $proc.HasExited) {
      Log ('launch ok (attempt ' + $n + ') pid=' + $proc.Id)
      $launched = $true
      break
    }
    if ($proc) {
      $code = 0
      try { $code = $proc.ExitCode } catch {}
      Log ('launch exited early (attempt ' + $n + ') code=' + $code)
    }
    else {
      Log ('launch returned no process (attempt ' + $n + ')')
    }
    Start-Sleep -Milliseconds 400
  }
  if (-not $launched) {
    # 兜底：交给资源管理器按用户正常上下文启动，绕开隐藏 PowerShell 的启动环境。
    Log 'fallback launch via explorer'
    Start-Process explorer.exe -ArgumentList ('"' + $current + '"')
    $launched = $true
  }

  Log 'apply done'
  Remove-Item -LiteralPath $staged -Recurse -Force -ErrorAction SilentlyContinue
}
catch {
  Log ('apply failed: ' + $_.Exception.Message)
  if ($launched) {
    # 新版本已经拉起来了：绝不能再拿旧文件覆盖安装目录，那会把运行中的实例搞死。
    Log 'apply failed after launch: keep installed files'
  }
  else {
    $backup = Join-Path $appDir 'update\WindowTinter.exe.bak'
    $current = Join-Path $appDir $exe
    if (Test-Path -LiteralPath $backup) {
      Log 'rollback'
      Copy-Item -LiteralPath $backup -Destination $current -Force
      Launch $current
    }
  }
  exit 1
}
finally {
  if ($owned) { try { $mutex.ReleaseMutex() } catch {} }
}
""";
    }
}
