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

        /// <summary>缩略图抓取尺寸 = 行内显示尺寸（64×36），不再先抓 100×48 再缩放显示。</summary>
        private const int SnapshotWidth = 64;
        private const int SnapshotHeight = 36;

        /// <summary>是否有卡片快照抓图在进行（工具栏刷新按钮据此把文字切到「刷新中」）。</summary>
        public bool IsRefreshing
        {
            get { lock (_snapshotInFlight) return _snapshotInFlight.Count > 0; }
        }

        /// <summary>主窗当前是否可见且非最小化（默认 false：静默启动从不 Show，不在启动时抓图）。</summary>
        private bool _uiActive;

        /// <summary>
        /// 主窗口可见性变化时切换 UI 激活态。按需抓图：仅在 UI 激活时自动抓快照；
        /// 重新激活时只为没有缩略图的卡片补抓（已有图不重复抓）。
        /// </summary>
        public void SetUiActive(bool active)
        {
            if (_uiActive == active) return;
            _uiActive = active;
            if (!active) return;
            foreach (var vm in _vmByInfo.Values)
                if (!vm.HasShot) RefreshTargetSnapshot(vm.Info);
        }

        private void RaiseRefreshing() => OnPropertyChanged(nameof(IsRefreshing));

        /// <summary>
        /// 刷新单张卡片快照（手动全量 / 按需补抓）。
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
                return;
            }
            IntPtr h = entry.Tracker.TargetHandle;
            lock (_snapshotInFlight)
            {
                if (!_snapshotInFlight.Add(h)) return; // 同一目标已有抓图在跑，本次跳过
            }

            // 单线程队列 + 3s 看门狗：PrintWindow 卡住时不会吞线程池，也不会让刷新态永久挂着
            _snapshotWorker ??= new SnapshotWorker();
            bool queued = _snapshotWorker.TryQueue(new SnapshotRequest(h, SnapshotWidth, SnapshotHeight,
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
                    RaiseRefreshing();
                }))));

            if (!queued)
            {
                lock (_snapshotInFlight) _snapshotInFlight.Remove(h);
                return;
            }

            RaiseRefreshing();
        }

        /// <summary>全量刷新所有目标卡片快照（工具栏「刷新」/ 手动）。</summary>
        public void RefreshAllSnapshots()
        {
            foreach (var t in _settings.Targets) RefreshTargetSnapshot(t);
        }

        private TargetViewModel FindVm(TargetInfo info)
            => _vmByInfo.TryGetValue(info, out var vm) ? vm : null;

    }
}
