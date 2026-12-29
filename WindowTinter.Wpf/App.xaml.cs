using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;
using WindowTinter.Views;

namespace WindowTinter
{
    public partial class App : Application
    {
        // 必须持有引用：Mutex 被 GC 回收等于放弃单实例占位，第二个实例可趁虚而入
        private Mutex _singleInstanceMutex;

        // 第二实例唤起第一实例：命名事件（第一实例后台等待，收到后回投 UI 线程显示主窗口）
        private const string ShowWindowEventName = "WindowTinter.Wpf.ShowWindow";
        private EventWaitHandle _showWindowEvent;

        protected override void OnStartup(StartupEventArgs e)
        {
            InstallGlobalHandlers();
            InstallBindingTrace();
            StartWatchdog();
            Diag.Log($"startup: args=[{string.Join(" ", e.Args)}]");

            // 必须在任何窗口创建前：启用进程级深色模式（决定 Win32 原生托盘菜单是否跟随系统深色）
            Native.EnableDarkMenus();

            base.OnStartup(e);

            // 开机自启（注册表 Run 项带 /startup）时只驻留托盘、不显示主窗口；
            // 手动双击 exe 不带参数，则正常显示主窗口。
            bool startHidden = e.Args.Any(a =>
                a.Equals("/startup", StringComparison.OrdinalIgnoreCase) ||
                a.Equals("/silent", StringComparison.OrdinalIgnoreCase) ||
                a.Equals("/minimized", StringComparison.OrdinalIgnoreCase) ||
                a.Equals("/background", StringComparison.OrdinalIgnoreCase) ||
                a.Equals("/tray", StringComparison.OrdinalIgnoreCase));

            _singleInstanceMutex = new Mutex(true, "WindowTinter.Wpf", out bool createdNew);
            if (!createdNew)
            {
                // 已有实例：手动启动则请求它显示主窗口；静默启动（如重复的自启项）直接退出，不打扰用户
                if (!startHidden) SignalShowWindow();
                Shutdown();
                return;
            }

            StartShowWindowListener();

            // 静默启动：创建窗口（含托盘）但不 Show，效果由 MainViewModel 自行绑定生效
            var win = new MainWindow(startHidden);
            MainWindow = win;
            if (!startHidden) win.Show();
        }

        /// <summary>通知已运行的实例显示主窗口；第一实例尚未建好事件时静默放弃。</summary>
        private static void SignalShowWindow()
        {
            try
            {
                using var evt = EventWaitHandle.OpenExisting(ShowWindowEventName);
                evt.Set();
            }
            catch { /* 第一实例还没创建事件 / 正在退出：忽略 */ }
        }

        /// <summary>后台等待唤起信号，收到后回投 UI 线程显示主窗口（不依赖主窗口是否已显示）。</summary>
        private void StartShowWindowListener()
        {
            _showWindowEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ShowWindowEventName);
            var listener = new Thread(() =>
            {
                while (true)
                {
                    if (!_showWindowEvent.WaitOne()) break;
                    try
                    {
                        Dispatcher.BeginInvoke(new Action(
                            () => (MainWindow as WindowTinter.Views.MainWindow)?.ShowFromSecondInstance()));
                    }
                    catch { /* 应用正在退出 */ }
                }
            })
            { IsBackground = true, Name = "WindowTinter.ShowWindowListener" };
            listener.Start();
        }

        // ── 运行时看门狗：UI 卡顿 + 资源采样（让"稳定"有数据，而不是等用户报障）──
        private DispatcherTimer _watchdog;
        private long _lastBeatMs;
        private long _sampleStartMs;
        private TimeSpan _sampleStartCpu;
        private long _lastWin32DumpMs;

        private void StartWatchdog()
        {
            _lastBeatMs = Environment.TickCount64;
            _sampleStartMs = _lastBeatMs;
            _lastWin32DumpMs = _lastBeatMs;
            _sampleStartCpu = Process.GetCurrentProcess().TotalProcessorTime;

            // Background 优先级：UI 线程忙时心跳会被推迟，推迟量就是卡顿量（不额外占用前台时间片）
            _watchdog = new DispatcherTimer(DispatcherPriority.Background)
            {
                Interval = TimeSpan.FromSeconds(1)
            };
            _watchdog.Tick += (_, _) => Beat();
            _watchdog.Start();
        }

        private void Beat()
        {
            long now = Environment.TickCount64;
            long lag = now - _lastBeatMs - 1000;
            _lastBeatMs = now;
            if (lag >= 1000) Diag.Log($"ui-stall {lag} ms");

            // 每 60 秒一行 Win32 调用累计值（只观测；相邻行求差即调用速率）
            if (now - _lastWin32DumpMs >= 60_000)
            {
                _lastWin32DumpMs = now;
                Diag.Log(Win32Diag.Snapshot());
            }

            long window = now - _sampleStartMs;
            if (window < 600_000) return; // 每 10 分钟一行资源曲线

            try
            {
                var p = Process.GetCurrentProcess();
                var cpu = p.TotalProcessorTime;
                double pct = (cpu - _sampleStartCpu).TotalMilliseconds / window / Environment.ProcessorCount * 100.0;
                p.Refresh();
                Diag.Log($"res: cpu={pct:0.00}% ws={p.WorkingSet64 / 1048576}MB handles={p.HandleCount} threads={p.Threads.Count}");
                _sampleStartCpu = cpu;
            }
            catch { /* 采样失败不影响业务 */ }
            _sampleStartMs = now;
        }

        /// <summary>数据绑定错误写进日志：XAML 改名/重构后绑定静默失效，是 WPF 最常见的回归。</summary>
        private void InstallBindingTrace()
        {
            try
            {
                PresentationTraceSources.Refresh();
                var src = PresentationTraceSources.DataBindingSource;
                src.Listeners.Add(new DiagTraceListener());
                src.Switch.Level = SourceLevels.Error;
            }
            catch { }
        }

        private sealed class DiagTraceListener : TraceListener
        {
            private readonly StringBuilder _buf = new StringBuilder();

            public override void Write(string message) => _buf.Append(message);

            public override void WriteLine(string message)
            {
                _buf.Append(message);
                string text = _buf.ToString().Trim();
                _buf.Clear();
                if (text.Length == 0) return;
                if (text.Length > 300) text = text.Substring(0, 300);
                Diag.Log("binding: " + text);
            }
        }

        /// <summary>
        /// 全局异常兜底：Release 下也要留下痕迹（Debug.WriteLine 会被编译器剔除）。
        /// UI 线程异常记录后继续运行；后台未观察异常只记录；致命异常只记录。
        /// 熔断：同一处代码 60 秒内重复抛 3 次说明已进入死循环（如 WinEvent 自触发），
        /// 继续 Handled=true 只会无声刷屏，改为记录后退出，避免满载空转。
        /// </summary>
        private void InstallGlobalHandlers()
        {
            DispatcherUnhandledException += (_, args) =>
            {
                Diag.Log("DispatcherUnhandledException", args.Exception);
                args.Handled = true; // 托盘工具优先保活，细节看日志
                if (IsFaultLoop(args.Exception))
                {
                    Diag.Log($"fault loop: same signature >= {MaxSameFaults} times in {FaultWindowMs} ms, shutting down");
                    Shutdown(1);
                }
            };

            AppDomain.CurrentDomain.UnhandledException += (_, args) =>
                Diag.Log($"AppDomain.UnhandledException(fatal={args.IsTerminating})",
                    args.ExceptionObject as Exception);

            TaskScheduler.UnobservedTaskException += (_, args) =>
            {
                Diag.Log("TaskScheduler.UnobservedTaskException", args.Exception);
                args.SetObserved();
            };
        }

        // ── 异常风暴熔断 ──────────────────────────────────────────────
        private const int MaxSameFaults = 3;
        private const int FaultWindowMs = 60_000;
        private static readonly Dictionary<string, (int Count, long AtMs)> Faults = new();

        /// <summary>同一签名在窗口期内累计到阈值则返回 true（只统计，不改行为）。</summary>
        private static bool IsFaultLoop(Exception ex)
        {
            string sig = FaultSignature(ex);
            if (sig == null) return false;

            long now = Environment.TickCount64;
            lock (Faults)
            {
                Faults.TryGetValue(sig, out var last);
                int count = now - last.AtMs <= FaultWindowMs ? last.Count + 1 : 1;
                Faults[sig] = (count, now);
                if (Faults.Count > 64) PruneFaults(now);
                return count >= MaxSameFaults;
            }
        }

        /// <summary>签名 = 异常类型 + 抛出方法。刻意不含 Message：消息里常带 hwnd/句柄，会把同一次故障拆成无数条。</summary>
        private static string FaultSignature(Exception ex)
        {
            if (ex == null) return null;
            var method = new StackTrace(ex, false).GetFrame(0)?.GetMethod();
            return $"{ex.GetType().FullName}@{method?.DeclaringType?.Name}.{method?.Name}";
        }

        private static void PruneFaults(long now)
        {
            foreach (var key in Faults.Where(kv => now - kv.Value.AtMs > FaultWindowMs).Select(kv => kv.Key).ToList())
                Faults.Remove(key);
        }

        protected override void OnExit(ExitEventArgs e)
        {
            Diag.Log($"exit: code={e.ApplicationExitCode}");
            try { _showWindowEvent?.Dispose(); } catch { }
            try { _singleInstanceMutex?.Dispose(); } catch { }
            base.OnExit(e);
        }
    }
}
