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
        // 卡片回调（TargetViewModel 命令 → 主 VM）
        // ════════════════════════════════════════════════════════════════

        /// <summary>
        /// 点击卡片：切换展开态——未展开 → 展开并带到前台；已展开 → 收起（再次点击同一张卡）。
        /// 新版卡片是「选中即内联展开」，选中态是唯一的展开入口；
        /// 卡片内滑块改的是这张卡自己的参数（首次改动即置「已自定义」，此后不再跟随全局）。
        /// </summary>
        public void SelectTarget(TargetViewModel vm)
        {
            if (vm == null) return;
            if (ReferenceEquals(SelectedTarget, vm)) { CollapseTarget(); return; }
            SelectedTarget = vm;
            SyncUI();
            var entry = _entries.FirstOrDefault(e => e.Info == vm.Info);
            if (entry != null) EffectApplier.BringTargetToTop(entry.Tracker.TargetHandle);
        }

        /// <summary>展开卡片（键盘 Enter/Space）：已展开时保持展开，不切换成收起。</summary>
        public void ExpandTarget(TargetViewModel vm)
        {
            if (vm == null || ReferenceEquals(SelectedTarget, vm)) return;
            SelectTarget(vm);
        }

        /// <summary>
        /// chevron 单独点击：只折叠/展开这张卡。
        /// 不把目标窗口带到前台、不刷新列表视图，因此不会改变列表滚动位置；同一时刻仍只有一张卡展开。
        /// </summary>
        public void ToggleExpandedFromCaret(TargetViewModel vm)
        {
            if (vm == null) return;
            if (ReferenceEquals(SelectedTarget, vm)) CollapseTarget();
            else SelectedTarget = vm;   // setter 已负责逐卡刷新 IsSelected 与滑块可用性
        }

        /// <summary>收起当前展开卡片：纯视图状态，不改目标绑定/滑块值/停用态，也不写 settings.json。</summary>
        public void CollapseTarget()
        {
            if (SelectedTarget == null) return;
            SelectedTarget = null;
        }

        /// <summary>
        /// 单卡启用/停用（卡片右侧开关）。
        /// 停用：只还原该目标的遮罩（底板隐藏 + 原透明度/置顶还原），配置与位置全部保留，卡片留在列表里；
        /// 启用：若尚未绑定则先尝试重绑，再立即刷新效果。全局总闸关闭时只记录状态，不产生视觉变化。
        /// </summary>
        public void SetTargetEnabled(TargetViewModel vm, bool enabled)
        {
            if (vm == null || vm.Info.Enabled == enabled) return;
            vm.Info.Enabled = enabled;
            _settings.Save();

            if (enabled)
            {
                if (!_entries.Any(e => e.Info == vm.Info)) BindTarget(vm.Info, refreshUI: false);
                var entry = FindEntry(vm.Info);
                if (entry != null) ApplyMaskNow(entry);
                RefreshTargetSnapshot(vm.Info);
            }
            else
            {
                var entry = FindEntry(vm.Info);
                if (entry != null) ApplyMaskNow(entry);
            }
            SyncUI();
        }

        /// <summary>重命名（✎）：弹 RenameDialog，空输入 = 清除别名（原样搬 WinForms Actions.RenameTarget）。</summary>
        public void RenameTarget(TargetViewModel vm)
        {
            var dlg = new RenameDialog(vm.Info.Alias) { Owner = Application.Current.MainWindow };
            if (dlg.ShowDialog() != true) return;
            vm.Info.Alias = dlg.RenameText.Trim();
            _settings.Save();
            SyncUI();
        }

        /// <summary>添加窗口（＋）：弹拾取器，原样搬 WinForms Actions.PickWindow。</summary>
        private void PickWindow()
        {
            var main = Application.Current.MainWindow;
            bool wasVisible = main != null && main.IsVisible;
            if (wasVisible) main.Hide();

            var picker = new WindowPickerWindow();
            bool result = picker.ShowDialog() == true;
            if (wasVisible && main != null) { main.Show(); main.Activate(); }

            if (!result || picker.SelectedHandle == IntPtr.Zero) return;

            Native.GetWindowThreadProcessId(picker.SelectedHandle, out uint pid);
            string procName = "";
            // 受保护进程 / 跨权限进程：Process.GetProcessById 会抛异常，退回 Syscall 级取映像名
            try { procName = System.Diagnostics.Process.GetProcessById((int)pid).ProcessName ?? ""; } catch { }
            if (string.IsNullOrEmpty(procName)) procName = Native.GetProcessImageName(pid) ?? "";
            if (string.IsNullOrEmpty(procName))
            {
                // 没有进程名 = 后续 FindMatch 永远匹配不上，只会得到一张永久「待激活」的死卡片
                MessageBox.Show("无法识别该窗口所属的进程（可能受保护或权限不足）。\n请尝试以管理员身份运行本程序后重试。",
                    "WindowTinter", MessageBoxButton.OK, MessageBoxImage.Warning);
                return;
            }

            string title = "";
            int len = Native.GetWindowTextLength(picker.SelectedHandle);
            if (len > 0)
            {
                var sb = new StringBuilder(len + 1);
                Native.GetWindowText(picker.SelectedHandle, sb, len + 1);
                title = sb.ToString();
            }
            var info = new TargetInfo
            {
                ProcessName = procName,
                WindowTitle = title,
                WindowClass = TargetTracker.GetWindowClass(picker.SelectedHandle)
            };
            info.BackgroundAlpha = _settings.BackgroundAlpha;
            info.CornerRadius = _settings.CornerRadius;

            if (_settings.Targets.Contains(info))
            {
                MessageBox.Show("此窗口已添加。", "WindowTinter", MessageBoxButton.OK, MessageBoxImage.Information);
                return;
            }

            _settings.Targets.Add(info);

            if (_settings.Enabled)
            {
                if (BindTarget(info))
                {
                    var entry = FindEntry(info);
                    if (entry != null)
                    {
                        EffectApplier.BringTargetToTop(entry.Tracker.TargetHandle);
                        ApplyMaskNow(entry);
                    }
                }
                else SyncUI();
            }
            else SyncUI();

            // 新卡片直接展开（选中态 = 展开态），全局统一模式下也一样
            var vm = FindVm(info);
            if (vm != null) SelectedTarget = vm;
            SyncUI();
            // 添加窗口后立即生成快照：BindTarget 内的快照发生在 SyncUI（建卡片 VM）之前，
            // FindVm 为 null 会被丢弃——此处 SyncUI 已完成，必须补一次才能让新卡片立刻出图。
            RefreshTargetSnapshot(info);
        }

        /// <summary>删除目标（×）：先确认再移除——解绑会立刻还原窗口，误点无法撤销。</summary>
        public void RemoveTarget(TargetViewModel vm)
        {
            if (vm == null) return;
            var answer = MessageBox.Show(
                $"从列表移除「{vm.DisplayName}」并还原该窗口？",
                "WindowTinter", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No);
            if (answer != MessageBoxResult.Yes) return;
            RemoveTarget(vm.Info);
        }

    }
}
