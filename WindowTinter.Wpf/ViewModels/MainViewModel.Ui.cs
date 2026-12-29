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
        // UI 编排（WinForms RebuildTargetList/UpdateUI → XAML 绑定 + 属性通知）
        // ════════════════════════════════════════════════════════════════

        /// <summary>重建卡片集合：按配置顺序，复用既有 VM（保住快照），只刷新绑定状态。</summary>
        private void RebuildTargetList()
        {
            // 移出已不在配置中的 VM
            foreach (var kv in _vmByInfo.ToList())
            {
                if (!_settings.Targets.Contains(kv.Key))
                {
                    _vmByInfo.Remove(kv.Key);
                    Targets.Remove(kv.Value);
                }
            }
            // 按配置顺序补齐 / 刷新
            foreach (var info in _settings.Targets)
            {
                if (_vmByInfo.TryGetValue(info, out var vm))
                {
                    vm.UpdateEntry(FindEntry(info));
                }
                else
                {
                    var nvm = new TargetViewModel(this, info);
                    nvm.SetAnimationsEnabled(_animationsEnabled);
                    nvm.UpdateEntry(FindEntry(info));
                    _vmByInfo[info] = nvm;
                    Targets.Add(nvm);
                }
            }
            // 选中目标失效则清空（如删除）
            if (SelectedTarget != null && !_vmByInfo.ContainsKey(SelectedTarget.Info))
                SelectedTarget = null;
        }

        private TargetEntry FindEntry(TargetInfo info) => _entries.FirstOrDefault(e => e.Info == info);

        /// <summary>UI 同步单点：重建目标列表 + 刷新状态栏/徽标/滑块。</summary>
        private void SyncUI()
        {
            try { RebuildTargetList(); } catch { }
            OnPropertyChanged(nameof(StatusText));
            OnPropertyChanged(nameof(BadgeText));
            RaiseSliderProperties();
            foreach (var vm in _vmByInfo.Values) { vm.RefreshCardVisuals(); vm.RefreshMeta(); }
            RefreshView();
        }

        private void RaiseSliderProperties()
        {
            OnPropertyChanged(nameof(BackgroundAlpha));
            OnPropertyChanged(nameof(BackgroundAlphaText));
            OnPropertyChanged(nameof(CornerRadius));
            OnPropertyChanged(nameof(CornerRadiusText));
            OnPropertyChanged(nameof(GlobalDefaultsText));
            RaiseCustomState();
        }

        // ════════════════════════════════════════════════════════════════
        // 列表视图 / 概览（纯表现层：筛选、搜索、汇总文案）
        // ════════════════════════════════════════════════════════════════

        private bool FilterTarget(object item)
        {
            if (item is not TargetViewModel vm) return false;
            bool stateMatch = _targetFilter switch
            {
                "active" => !vm.IsPending && vm.IsEnabled,   // 停用的卡片不算「生效中」，仍留在「全部」里
                "pending" => vm.IsPending,
                _ => true
            };
            if (!stateMatch) return false;

            var q = (_searchText ?? "").Trim();
            if (q.Length == 0) return true;
            return vm.WindowName.IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0
                || vm.AliasText.IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0
                || (vm.Info.ProcessName ?? "").IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0;
        }

        private void SetFilter(string filter)
        {
            if (_targetFilter == filter) return;
            _targetFilter = filter;
            RefreshView();
        }

        public bool IsFilterAllChecked
        {
            get => _targetFilter == "all";
            set { if (value) SetFilter("all"); }
        }
        public bool IsFilterActiveChecked
        {
            get => _targetFilter == "active";
            set { if (value) SetFilter("active"); }
        }
        public bool IsFilterPendingChecked
        {
            get => _targetFilter == "pending";
            set { if (value) SetFilter("pending"); }
        }

        public string SearchText
        {
            get => _searchText;
            set
            {
                if (!SetProperty(ref _searchText, value ?? "")) return;
                RefreshView();
            }
        }

        private void RefreshView()
        {
            try { TargetsView?.Refresh(); } catch { }
            OnPropertyChanged(nameof(IsFilterAllChecked));
            OnPropertyChanged(nameof(IsFilterActiveChecked));
            OnPropertyChanged(nameof(IsFilterPendingChecked));
            RaiseOverview();
        }

        private void RaiseOverview()
        {
            OnPropertyChanged(nameof(TotalCount));
            OnPropertyChanged(nameof(ActiveCount));
            OnPropertyChanged(nameof(PendingCount));
            OnPropertyChanged(nameof(DisabledCount));
            OnPropertyChanged(nameof(IsEmpty));
            OnPropertyChanged(nameof(ActiveSummary));
            OnPropertyChanged(nameof(MissingSummary));
            OnPropertyChanged(nameof(HasMissing));
            OnPropertyChanged(nameof(TargetSubtitle));
            OnPropertyChanged(nameof(FooterTone));
        }

        public int TotalCount => _settings.Targets.Count;
        /// <summary>生效中 = 已绑定且该卡自身启用（全局总闸关闭时仍按单卡状态统计）。</summary>
        public int ActiveCount => _entries.Count(e => e.Info.Enabled);
        public int DisabledCount => _settings.Targets.Count(t => !t.Enabled);
        /// <summary>待激活 = 配置里有、当前找不到窗口（与单卡启停无关）。</summary>
        public int PendingCount => _settings.Targets.Count(t => !_entries.Any(e => e.Info == t));
        public bool IsEmpty => TotalCount == 0;
        public bool HasMissing => _settings.Enabled && PendingCount > 0;

        public string ActiveSummary => !_settings.Enabled
            ? $"已暂停 · {TotalCount} 个目标"
            : TotalCount == 0 ? "暂无绑定目标"
            : DisabledCount > 0 ? $"{ActiveCount} / {TotalCount} 目标生效 · {DisabledCount} 已停用"
            : $"{ActiveCount} / {TotalCount} 目标生效";

        public string MissingSummary => HasMissing ? $"{PendingCount} 个窗口未找到" : "";

        public string TargetSubtitle => TotalCount == 0 ? "WindowTinter · 暂无目标" : $"WindowTinter · {TotalCount} 个目标";

        /// <summary>底栏状态点语义：ok / warn / off（颜色在 XAML 里选）。全部停用时同样给 warn。</summary>
        public string FooterTone => !_settings.Enabled || TotalCount == 0 ? "off"
            : ActiveCount == 0 || PendingCount > 0 ? "warn" : "ok";

        // ── 全局默认面板（底栏上方独立折叠区）──
        public string CustomSummaryText => $"已自定义 {CustomizedCount} 张 · 跟随全局 {FollowingCount} 张";
        public int CustomizedCount => _settings.Targets.Count(t => t.IsCustomized);
        public int FollowingCount => _settings.Targets.Count - CustomizedCount;
        public bool HasCustomized => CustomizedCount > 0;
        public string GlobalDefaultsText => $"全局默认：暗度 {_settings.BackgroundAlpha}% · 圆角 {_settings.CornerRadius}px";

        // ── 右侧属性面板（一屏两区）：选中态可见性 / 恢复全局入口 / 版本号 ──
        public string AppVersion
        {
            get
            {
                var ver = typeof(MainViewModel).Assembly.GetName().Version;
                return ver != null ? $"v{ver.Major}.{ver.Minor}.{ver.Build}" : "";
            }
        }

        public Visibility SelectionVisibility => SelectedTarget == null ? Visibility.Collapsed : Visibility.Visible;
        public Visibility NoSelectionVisibility => SelectedTarget == null ? Visibility.Visible : Visibility.Collapsed;
        public Visibility RestoreGlobalVisible => SelectedTarget?.Info.IsCustomized == true ? Visibility.Visible : Visibility.Collapsed;

        /// <summary>目标当前生效的暗度：已自定义取卡片自己的值，否则跟随全局默认值。</summary>
        public int EffectiveAlpha(TargetInfo info)
            => info != null && info.IsCustomized ? info.BackgroundAlpha : _settings.BackgroundAlpha;

        /// <summary>目标当前生效的圆角：已自定义取卡片自己的值，否则跟随全局默认值；越界值收敛到 0~32。</summary>
        public int EffectiveCorner(TargetInfo info)
            => EffectMath.NormalizeCornerRadius(
                info != null && info.IsCustomized ? info.CornerRadius : _settings.CornerRadius);

        /// <summary>首次自定义：先把当前生效的全局值抄进卡片字段，再改被拖动的那一项，避免另一项凭空跳变。</summary>
        private void MarkCustomized(TargetInfo info)
        {
            if (info == null || info.IsCustomized) return;
            info.BackgroundAlpha = _settings.BackgroundAlpha;
            info.CornerRadius = _settings.CornerRadius;
            info.IsCustomized = true;
        }

        private void RaiseCustomState()
        {
            OnPropertyChanged(nameof(CustomizedCount));
            OnPropertyChanged(nameof(FollowingCount));
            OnPropertyChanged(nameof(HasCustomized));
            OnPropertyChanged(nameof(CustomSummaryText));
            OnPropertyChanged(nameof(GlobalDefaultsText));
            OnPropertyChanged(nameof(RestoreGlobalVisible));
        }

        // ── 状态文案（对齐 UI_REDESIGN：无 ● 前缀、无 — 破折号，状态由左侧/右侧圆点表达）──
        public string StatusText
        {
            get
            {
                int total = _settings.Targets.Count;
                int active = ActiveCount;
                int pending = PendingCount;
                int disabled = DisabledCount;
                return !_settings.Enabled ? "⏸ 已暂停"
                    : total == 0 ? "等待选择窗口…"
                    : pending > 0 ? $"{active} 个监控中, {pending} 个待激活"
                    : disabled > 0 ? $"{active} 个监控中, {disabled} 个已停用"
                    : $"监控中 {active} 个窗口";
            }
        }

        private static readonly Brush StatusOnBrush = Freeze(new SolidColorBrush(Color.FromRgb(0xFF, 0x92, 0x92)));
        private static readonly Brush StatusOffBrush = Freeze(new SolidColorBrush(Color.FromRgb(0x6B, 0x72, 0x80)));
        public Brush StatusColor => _settings.Enabled ? StatusOnBrush : StatusOffBrush;

        private static Brush Freeze(SolidColorBrush b) { b.Freeze(); return b; }

        public string BadgeText
        {
            get
            {
                if (_settings.Targets.Count == 0) return "";
                int a = ActiveCount;
                int p = PendingCount;
                string text = p > 0 ? $"{a} 监控 · {p} 待激活" : $"{a} 监控";
                return DisabledCount > 0 ? $"{text} · {DisabledCount} 停用" : text;
            }
        }

    }
}
