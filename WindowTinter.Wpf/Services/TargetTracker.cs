using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Text;

namespace WindowTinter
{
    /// <summary>
    /// 跟踪目标窗口的位置和可见性：WinEvent 事件驱动 + 共享 500ms 兜底轮询（底座 2：单一驱动源）。
    /// 轮询源由外部注入（<see cref="ITicker"/>）并在多个目标间共享，Tracker 不依赖 Dispatcher，可在无 UI 线程的场景测试。
    /// 轮询策略：
    /// - 静止可见态（含 cloak）：每 tick 只查一次 DwmGetWindowAttribute(CLOAKED)（≤2 次/秒），状态没变零通知；
    /// - 隐藏/最小化态：只查可见性，恢复后才补全 cloak/几何；
    /// - 其余情况（初始化/恢复）：完整查询，仅在状态确实变化时触发 OnUpdate（变更守卫）。
    /// </summary>
    internal class TargetTracker : IDisposable
    {
        public IntPtr TargetHandle { get; set; } = IntPtr.Zero;

        /// <summary>目标窗口状态变化时触发：RECT（屏幕坐标）、是否可见。下游自行做差异判断。</summary>
        public event Action<Native.RECT, bool> OnUpdate;

        private readonly ITicker _ticker;

        // 最近一次已知状态（变更守卫 + RefreshForeground 复用）
        private bool _hasLast;
        private Native.RECT _lastRect;
        private bool _lastVisible;

        /// <summary>最近一次查询得到的 DWM cloak 状态（cloak 无 WinEvent，只能轮询）。</summary>
        public bool IsTargetCloaked { get; private set; }

        public TargetTracker(ITicker ticker)
        {
            _ticker = ticker;
            _ticker.Tick += OnTick;
        }

        public void RefreshNow() => Refresh();

        private void OnTick()
        {
            Win32Diag.Inc(ref Win32Diag.Ticks);
            if (TargetHandle == IntPtr.Zero) return;

            // 已处于可见态（含 cloaked）：几何/可见性变化都有 WinEvent，无事件可依赖的只有 cloak，
            // 因此稳定态每 tick 只打 1 次 DwmGetWindowAttribute；查询失败（可能已销毁）才走完整校验。
            if (_hasLast && _lastVisible)
            {
                Win32Diag.Inc(ref Win32Diag.Fast);
                Win32Diag.Inc(ref Win32Diag.Cloak);
                if (!Native.TryIsCloaked(TargetHandle, out bool cloaked)) { Refresh(); return; }
                if (cloaked == IsTargetCloaked) return;
                if (cloaked)
                {
                    IsTargetCloaked = true;
                    Win32Diag.Inc(ref Win32Diag.Updates);
                    OnUpdate?.Invoke(_lastRect, _lastVisible);
                    return;
                }
                Refresh(); // 取消 cloak：完整查询拿最新几何后通知
                return;
            }

            // 隐藏/最小化目标：只查可见性，跳过 cloak 与几何全量查询；恢复后下一轮补全
            if (_hasLast && !_lastVisible)
            {
                Win32Diag.Inc(ref Win32Diag.Hidden);
                Win32Diag.Inc(ref Win32Diag.Vis);
                if (!Native.IsWindowVisible(TargetHandle)) return;
                Win32Diag.Inc(ref Win32Diag.Iconic);
                if (Native.IsIconic(TargetHandle)) return;
                Refresh();
                return;
            }

            Refresh();
        }

        private void Refresh()
        {
            Win32Diag.Inc(ref Win32Diag.Full);
            Win32Diag.Inc(ref Win32Diag.IsWindow);
            if (TargetHandle == IntPtr.Zero || !Native.IsWindow(TargetHandle))
            {
                if (_hasLast)
                {
                    _hasLast = false; IsTargetCloaked = false; _lastVisible = false;
                    Win32Diag.Inc(ref Win32Diag.Updates);
                    OnUpdate?.Invoke(default, false);
                }
                return;
            }

            Win32Diag.Inc(ref Win32Diag.Cloak);
            bool cloaked = Native.IsCloaked(TargetHandle);
            Win32Diag.Inc(ref Win32Diag.Vis);
            bool visible = Native.IsWindowVisible(TargetHandle);
            if (visible)
            {
                Win32Diag.Inc(ref Win32Diag.Iconic);
                visible = !Native.IsIconic(TargetHandle);
            }
            Win32Diag.Inc(ref Win32Diag.Rect);
            if (!Native.GetWindowRect(TargetHandle, out Native.RECT r))
                return; // 窗口已销毁，跳过

            // 变更守卫：状态确实变化才通知下游（下游无需为未变化状态重复落系统调用）
            bool changed = !_hasLast || visible != _lastVisible || cloaked != IsTargetCloaked
                || r.Left != _lastRect.Left || r.Top != _lastRect.Top
                || r.Right != _lastRect.Right || r.Bottom != _lastRect.Bottom;
            IsTargetCloaked = cloaked;
            (_lastRect, _lastVisible, _hasLast) = (r, visible, true);
            if (!changed) return;
            Win32Diag.Inc(ref Win32Diag.Updates);
            OnUpdate?.Invoke(r, visible);
        }

        /// <summary>前台切换 / 设置变更专用：强制触发 OnUpdate（复用最近已知状态，供下游做 Z 序校验与效果重算）。</summary>
        public void RefreshForeground()
        {
            if (TargetHandle == IntPtr.Zero) return;
            Win32Diag.Inc(ref Win32Diag.IsWindow);
            if (!Native.IsWindow(TargetHandle)) return;
            if (!_hasLast) { Refresh(); return; }
            Win32Diag.Inc(ref Win32Diag.Updates);
            OnUpdate?.Invoke(_lastRect, _lastVisible);
        }

        // ── 静态查找方法 ──────────────────────────────────────────

        private const int MIN_TARGET_SIZE = 100;

        public static bool IsAcceptableTarget(IntPtr hwnd)
        {
            if (!Native.IsWindowVisible(hwnd) || Native.IsIconic(hwnd)) return false;
            Native.GetWindowRect(hwnd, out Native.RECT r);
            return r.Width >= MIN_TARGET_SIZE && r.Height >= MIN_TARGET_SIZE;
        }

        /// <summary>取窗口类名，失败返回空串。</summary>
        public static string GetWindowClass(IntPtr hwnd)
        {
            try
            {
                var sb = new StringBuilder(256);
                return Native.GetClassName(hwnd, sb, sb.Capacity) > 0 ? sb.ToString() : "";
            }
            catch { return ""; }
        }

        private static string NormalizeProcessName(string processName)
        {
            string proc = processName.ToLowerInvariant();
            if (proc.EndsWith(".exe")) proc = proc[..^4]; // 兼容旧配置带 .exe 后缀
            return proc;
        }

        private struct WinCandidate
        {
            public IntPtr Handle;
            public string Title;  // 小写
            public string Class;
            public int Area;
        }

        /// <summary>枚举指定进程的全部可接受顶层窗口（可见、非最小化、尺寸达标、未被占用）。</summary>
        private static List<WinCandidate> EnumerateProcessWindows(string proc, HashSet<IntPtr> excludeHandles)
        {
            var list = new List<WinCandidate>();
            Native.EnumWindows((hwnd, _) =>
            {
                if (!IsAcceptableTarget(hwnd)) return true;
                if (excludeHandles?.Contains(hwnd) == true) return true;
                Native.GetWindowThreadProcessId(hwnd, out uint pid);
                // 用 Syscall 级取映像名，替代 Process.GetProcessById（实测 18 个候选 × 2–3 ms）
                if (Native.GetProcessImageName(pid) != proc) return true;

                int len = Native.GetWindowTextLength(hwnd);
                string wtitle = "";
                if (len > 0)
                {
                    var sb = new StringBuilder(len + 1);
                    Native.GetWindowText(hwnd, sb, len + 1);
                    wtitle = sb.ToString();
                }
                Native.GetWindowRect(hwnd, out Native.RECT r);
                list.Add(new WinCandidate
                {
                    Handle = hwnd,
                    Title = wtitle.ToLowerInvariant(),
                    Class = GetWindowClass(hwnd),
                    Area = r.Width * r.Height
                });
                return true;
            }, IntPtr.Zero);
            return list;
        }

        /// <summary>
        /// 按标题+进程名查找目标窗口（重绑定 / 重新查找入口）。
        /// 匹配策略（title 为空时自动跳过标题条件，无标题窗口也能按 进程+类名/仅进程 绑回）：
        ///   1) 窗口类名收窄候选池（配置了类名且能在该进程匹配到时，只在同类窗口里选）
        ///   2) 标题完全一致（title 非空时）
        ///   3) 标题包含关键词（title 非空时）
        ///   4) 候选池唯一窗口直接绑
        ///   5) 面积最大者（同进程多窗口启发式）
        /// </summary>
        public static IntPtr FindByTitleAndProcess(string title, string processName, HashSet<IntPtr> excludeHandles = null, string windowClass = null)
            => FindByTitleAndProcessInternal(title, processName, excludeHandles, windowClass).Handle;

        /// <summary>公开的匹配详情（句柄 + 匹配依据），供绑定流程记录日志、排查绑定结果。</summary>
        public static (IntPtr Handle, string MatchKind) FindMatch(
            string title, string processName, HashSet<IntPtr> excludeHandles, string windowClass)
            => FindByTitleAndProcessInternal(title, processName, excludeHandles, windowClass);

        /// <summary>内部实现：附带匹配依据（供日志排查绑到了哪个窗口、依据什么）。</summary>
        private static (IntPtr Handle, string MatchKind) FindByTitleAndProcessInternal(
            string title, string processName, HashSet<IntPtr> excludeHandles, string windowClass)
        {
            string proc = NormalizeProcessName(processName);
            if (proc.Length == 0) return (IntPtr.Zero, "no-process");

            var candidates = EnumerateProcessWindows(proc, excludeHandles);
            if (candidates.Count == 0) return (IntPtr.Zero, "no-window");

            // 类名收窄候选池：配置了类名且进程内有同类窗口时，只在同类里选，降低同进程多窗口绑错概率
            var pool = candidates;
            if (!string.IsNullOrWhiteSpace(windowClass))
            {
                var byClass = candidates.Where(c =>
                    string.Equals(c.Class, windowClass, StringComparison.OrdinalIgnoreCase)).ToList();
                if (byClass.Count > 0) pool = byClass;
            }

            string kw = title?.Trim().ToLowerInvariant() ?? "";
            bool hasTitle = kw.Length > 0;

            if (hasTitle)
            {
                var exact = pool.Find(c => c.Title.Equals(kw, StringComparison.Ordinal));
                if (exact.Handle != IntPtr.Zero) return (exact.Handle, "exact-title");

                var contains = pool.Find(c => c.Title.Contains(kw));
                if (contains.Handle != IntPtr.Zero) return (contains.Handle, "contains-title");
            }

            if (pool.Count == 1) return (pool[0].Handle, "unique-window");

            var sorted = new List<WinCandidate>(pool);
            sorted.Sort((a, b) => b.Area.CompareTo(a.Area));
            return (sorted[0].Handle, "largest-area");
        }

        public void Dispose()
        {
            // 驱动源由 MainViewModel 共享持有：这里只退订，不 Stop/Dispose 共享 ticker
            _ticker.Tick -= OnTick;
            OnUpdate = null;
        }
    }
}
