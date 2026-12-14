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
        // 快照
        // ════════════════════════════════════════════════════════════════

        /// <summary>是否有卡片快照抓图在进行（工具栏刷新按钮据此只旋转图标，文字保持「刷新」）。</summary>
        public bool IsRefreshing
        {
            get { lock (_snapshotInFlight) return _animationsEnabled && _snapshotInFlight.Count > 0; }
        }

        private bool _animationsEnabled = true;

        /// <summary>
        /// 主窗口可见性变化时统一切换动画开关。
        /// WPF 动画不会因为窗口不可见而停，收托盘后必须显式关掉，否则 spinner 会一直空转。
        /// </summary>
        public void SetAnimationsEnabled(bool enabled)
        {
            if (_animationsEnabled == enabled) return;
            _animationsEnabled = enabled;
            foreach (var t in Targets) t.SetAnimationsEnabled(enabled);
            OnPropertyChanged(nameof(IsRefreshing));
        }

        private void RaiseRefreshing() => OnPropertyChanged(nameof(IsRefreshing));

        /// <summary>
        /// 刷新单张卡片快照（绑定即时 / 移动即时 / 定时 / 手动全量）。
        /// 性能：抓图（PrintWindow GDI）+ 缩放 + 转 BitmapSource 全部放后台线程（Task.Run），
        /// UI 线程只收尾设置已 Freeze 的 BitmapSource——消除每 3s 全量刷新造成的界面卡顿。
        /// </summary>
        public void RefreshTargetSnapshot(TargetInfo info)
        {
            var entry = _entries.FirstOrDefault(e => e.Info == info);
            var vm = FindVm(info);
            if (vm == null) return;
            if (entry == null || entry.Tracker.TargetHandle == IntPtr.Zero || !Native.IsWindow(entry.Tracker.TargetHandle))
            {
                // 窗口不在：保留上一帧，只把占位文案切到「窗口未找到」
                vm.SetShotFailed(true);
                vm.SetRefreshing(false);
                return;
            }
            IntPtr h = entry.Tracker.TargetHandle;
            lock (_snapshotInFlight)
            {
                if (!_snapshotInFlight.Add(h)) return; // 同一目标已有抓图在跑，本次跳过
            }

            // 单线程队列 + 3s 看门狗：PrintWindow 卡住时不会吞线程池，也不会让 spinner 永久转
            _snapshotWorker ??= new SnapshotWorker();
            bool queued = _snapshotWorker.TryQueue(new SnapshotRequest(h, 100, 48,
                src => _dispatcher.BeginInvoke(new Action(() =>
                {
                    vm.SetShotSource(src);
                    vm.SetShotFailed(false);
                })),
                reason => _dispatcher.BeginInvoke(new Action(() =>
                {
                    Diag.Log($"snapshot fail: {reason} hwnd=0x{h.ToInt64():X}");
                    vm.SetShotFailed(true); // 保留上一帧，占位文案切到「未能抓取」
                })),
                () => _dispatcher.BeginInvoke(new Action(() =>
                {
                    lock (_snapshotInFlight) _snapshotInFlight.Remove(h);
                    vm.SetRefreshing(false);
                    RaiseRefreshing();
                }))));

            if (!queued)
            {
                lock (_snapshotInFlight) _snapshotInFlight.Remove(h);
                return;
            }

            vm.SetRefreshing(true);
            RaiseRefreshing();
        }

        /// <summary>全量刷新所有目标卡片快照（卡头「⟳ 刷新快照」/ 3s 定时）。</summary>
        public void RefreshAllSnapshots()
        {
            foreach (var t in _settings.Targets) RefreshTargetSnapshot(t);
        }

        private TargetViewModel FindVm(TargetInfo info)
            => _vmByInfo.TryGetValue(info, out var vm) ? vm : null;

    }
}
