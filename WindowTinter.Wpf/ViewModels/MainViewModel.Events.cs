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
                try
                {
                    app.Dispatcher.BeginInvoke(new Action(() =>
                    {
                        var match = _entries.FirstOrDefault(e => e.Tracker.TargetHandle == targetHwnd);
                        if (match == null) return;
                        if (eventType == Native.EVENT_OBJECT_DESTROY)
                            ReleaseTarget(match, "destroyed");
                        else
                        {
                            match.Tracker.RefreshNow();
                            // 目标窗口显示/启动 → 自动快照（用户运行时新启动的目标首次可见即有图）
                            if (eventType == Native.EVENT_OBJECT_SHOW)
                                RefreshTargetSnapshot(match.Info);
                        }
                    }));
                }
                catch { }
            }
        }

    }
}
