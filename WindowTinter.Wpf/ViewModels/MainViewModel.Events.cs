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
        // WinEvent 全局钩子（原样搬自 MainForm.Events.cs，BeginInvoke→Dispatcher）
        // ════════════════════════════════════════════════════════════════

        private void InstallWinEventHook()
        {
            _winEventProc = WinEventProcCallback;
            _winEventHook = Native.SetWinEventHook(
                Native.EVENT_SYSTEM_FOREGROUND, Native.EVENT_OBJECT_LOCATIONCHANGE,
                IntPtr.Zero, _winEventProc, 0, 0,
                Native.WINEVENT_OUTOFCONTEXT | Native.WINEVENT_SKIPOWNPROCESS);
        }

        private void WinEventProcCallback(IntPtr hWinEventHook, uint eventType, IntPtr hwnd,
            int idObject, int idChild, uint dwEventThread, uint dwmsEventTime)
        {
            if (idObject != 0 || idChild != 0) return;
            var app = Application.Current;
            if (app == null) return;

            if (eventType == Native.EVENT_SYSTEM_FOREGROUND)
            {
                try
                {
                    app.Dispatcher.BeginInvoke(new Action(() =>
                    {
                        foreach (var e in _entries) e.Tracker.RefreshForeground();
                    }));
                }
                catch { }
                return;
            }

            // 最小化/恢复：实测事件到达 0–16ms 即可隐藏，而黑块要等动画结束 ~175ms 才暴露。
            // 事件丢失时由 TargetTracker 的 500ms 轮询（IsIconic）兜底。
            if (eventType is Native.EVENT_SYSTEM_MINIMIZESTART or Native.EVENT_SYSTEM_MINIMIZEEND)
            {
                var minHwnd = hwnd;
                if (Array.IndexOf(_boundHandles, minHwnd) < 0) return;
                bool start = eventType == Native.EVENT_SYSTEM_MINIMIZESTART;
                try
                {
                    app.Dispatcher.BeginInvoke(new Action(() =>
                    {
                        var match = _entries.FirstOrDefault(e => e.Tracker.TargetHandle == minHwnd);
                        if (match == null) return;
                        if (start)
                        {
                            match.MinimizeSuppressed = true;
                            match.MinimizeSuppressedAtMs = Environment.TickCount64;
                            match.Plate.HidePlate();
                        }
                        else
                        {
                            match.MinimizeSuppressed = false;
                            match.Tracker.RefreshNow();
                        }
                    }));
                }
                catch { }
                return;
            }

            if (eventType is Native.EVENT_OBJECT_LOCATIONCHANGE or Native.EVENT_OBJECT_HIDE
                               or Native.EVENT_OBJECT_SHOW or Native.EVENT_OBJECT_REORDER
                               or Native.EVENT_OBJECT_DESTROY)
            {
                var targetHwnd = hwnd;
                // 先在本线程按句柄过滤：桌面级 LOCATIONCHANGE 量很大，无关窗口不投递到 UI 线程
                if (Array.IndexOf(_boundHandles, targetHwnd) < 0) return;

                // DESTROY 必须立刻处理（后面还要解绑/还原）；其余事件合并：
                // 拖动/缩放一个窗口时 LOCATIONCHANGE 可达 60–200 次/秒，逐条投递会把
                // UI 线程和每次 Refresh 的 4 个系统调用成倍放大。
                if (eventType == Native.EVENT_OBJECT_DESTROY)
                {
                    try
                    {
                        app.Dispatcher.BeginInvoke(new Action(() =>
                        {
                            var match = _entries.FirstOrDefault(e => e.Tracker.TargetHandle == targetHwnd);
                            if (match != null) ReleaseTarget(match, "destroyed");
                        }));
                    }
                    catch { }
                    return;
                }

                bool wantShot = eventType == Native.EVENT_OBJECT_SHOW;
                try
                {
                    app.Dispatcher.BeginInvoke(new Action(() => QueueTargetRefresh(targetHwnd, wantShot)));
                }
                catch { }
            }
        }

        // ── WinEvent 合并：同一 hwnd 每轮 Dispatcher 至多刷新一次（事件回调只负责投递）──
        private readonly HashSet<IntPtr> _pendingRefresh = new HashSet<IntPtr>();
        private readonly HashSet<IntPtr> _pendingShot = new HashSet<IntPtr>();
        private bool _refreshFlushQueued;

        /// <summary>UI 线程调用：登记待刷新句柄，并保证只排一次 Background 冲刷。</summary>
        private void QueueTargetRefresh(IntPtr hwnd, bool wantSnapshot)
        {
            _pendingRefresh.Add(hwnd);
            if (wantSnapshot) _pendingShot.Add(hwnd);
            if (_refreshFlushQueued) return;
            _refreshFlushQueued = true;
            _dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(FlushTargetRefreshes));
        }

        private void FlushTargetRefreshes()
        {
            _refreshFlushQueued = false;
            if (_pendingRefresh.Count == 0) { _pendingShot.Clear(); return; }

            var handles = _pendingRefresh.ToArray();
            var shots = _pendingShot.ToArray();
            _pendingRefresh.Clear();
            _pendingShot.Clear();

            foreach (var h in handles)
            {
                var match = _entries.FirstOrDefault(e => e.Tracker.TargetHandle == h);
                match?.Tracker.RefreshNow();
            }
            // 快照放在刷新之后：几何已更新，抓图更接近最终画面
            foreach (var h in shots)
            {
                var match = _entries.FirstOrDefault(e => e.Tracker.TargetHandle == h);
                if (match != null) RefreshTargetSnapshot(match.Info);
            }
        }

    }
}
