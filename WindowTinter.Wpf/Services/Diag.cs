using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace WindowTinter
{
    /// <summary>
    /// 轻量诊断日志：Release 下也生效（Debug.WriteLine 会被编译器整条剔除）。
    /// 与 exe 同目录的 WindowTinter.log，超过 256 KB 轮转为 .1；同类消息 60 秒内只记一次。
    /// 任何异常都不得冒到调用方（日志失败不能影响业务）。
    /// </summary>
    internal static class Diag
    {
        private const long MaxBytes = 256 * 1024;
        private const int ThrottleMs = 60_000;
        private static readonly object Gate = new object();
        private static readonly Dictionary<string, long> LastByKey = new Dictionary<string, long>();

        public static string LogPath =>
            Path.Combine(Path.GetDirectoryName(Environment.ProcessPath) ?? ".", "WindowTinter.log");

        public static void Log(string message)
        {
            if (string.IsNullOrEmpty(message)) return;
            try
            {
                long now = Environment.TickCount64;
                string key = message.Length > 120 ? message.Substring(0, 120) : message;

                lock (Gate)
                {
                    if (LastByKey.TryGetValue(key, out long last) && now - last < ThrottleMs) return;
                    if (LastByKey.Count > 512) LastByKey.Clear();
                    LastByKey[key] = now;

                    Rotate();
                    File.AppendAllText(LogPath,
                        $"{DateTime.Now:yyyy-MM-dd HH:mm:ss.fff}  {message}{Environment.NewLine}",
                        Encoding.UTF8);
                }
            }
            catch { /* 日志失败不得影响业务 */ }
        }

        public static void Log(string where, Exception ex)
        {
            if (ex == null) { Log($"{where}: (no exception object)"); return; }
            string head = $"{where}: {ex.GetType().Name}: {ex.Message}";
            if (ex.InnerException != null)
                head += $" / inner: {ex.InnerException.GetType().Name}: {ex.InnerException.Message}";
            string frames = FirstFrames(ex, 4);
            Log(frames.Length == 0 ? head : $"{head} | {frames}");
        }

        /// <summary>取前 N 帧「类型.方法」：只写 message 的日志在生产里定位不到行，等于没记。</summary>
        private static string FirstFrames(Exception ex, int count)
        {
            try
            {
                var st = new System.Diagnostics.StackTrace(ex, false);
                var sb = new StringBuilder();
                for (int i = 0; i < st.FrameCount && i < count; i++)
                {
                    var m = st.GetFrame(i)?.GetMethod();
                    if (m == null) continue;
                    if (sb.Length > 0) sb.Append(" <- ");
                    sb.Append(m.DeclaringType?.Name).Append('.').Append(m.Name);
                }
                return sb.ToString();
            }
            catch { return ""; }
        }

        private static void Rotate()
        {
            var fi = new FileInfo(LogPath);
            if (!fi.Exists || fi.Length < MaxBytes) return;
            string bak = LogPath + ".1";
            try
            {
                if (File.Exists(bak)) File.Delete(bak);
                File.Move(LogPath, bak);
            }
            catch { /* 轮转失败就继续追加 */ }
        }
    }

    /// <summary>
    /// Win32 调用计数（只观测，不改任何执行路径）：用来量化热路径每轮打了多少次系统调用。
    /// 只在热路径（TargetTracker / EffectApplier / BlackPlate / WinEvent 合并）计数；
    /// App.Beat 每分钟把累计值写成一行 win32: 日志，相邻两行求差 ÷ 间隔 = 调用速率。
    /// </summary>
    internal static class Win32Diag
    {
        public static long Apply, Ticks, Full, Fast, Hidden, Updates, Flush, AutoBindScan;

        public static long IsWindow, Cloak, Vis, Iconic, Rect, VRect, ExStyle;
        public static long GetWindow;               // Z 序校验
        public static long SwpPlate, SwpTarget;     // SetWindowPos：底板 / 目标窗口
        public static long Lwa, Ulw, Rgn;           // SetLayeredWindowAttributes / UpdateLayeredWindow / SetWindowRgn
        public static long Gdi;                     // GetDC/CreateCompatibleDC/SelectObject/DeleteDC/ReleaseDC

        public static void Inc(ref long counter) => System.Threading.Interlocked.Increment(ref counter);

        public static string Snapshot() =>
            $"win32: apply={Apply} ticks={Ticks} full={Full} fast={Fast} hidden={Hidden} upd={Updates} flush={Flush} autobind={AutoBindScan} " +
            $"iswin={IsWindow} cloak={Cloak} vis={Vis} iconic={Iconic} rect={Rect} vrect={VRect} exstyle={ExStyle} getwin={GetWindow} " +
            $"swp_plate={SwpPlate} swp_target={SwpTarget} lwa={Lwa} ulw={Ulw} rgn={Rgn} gdi={Gdi}";
    }
}
