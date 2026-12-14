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
        // 绑定属性：开关 / 复选框 / 滑块（setter 对应 WinForms Actions 各 Toggle*/Set* 方法）
        // ════════════════════════════════════════════════════════════════

        public bool IsEnabled
        {
            get => _settings.Enabled;
            set
            {
                if (_settings.Enabled == value) return;
                _settings.Enabled = value;
                _settings.Save();
                if (value)
                {
                    foreach (var t in _settings.Targets)
                    {
                        if (_entries.Any(e => e.Info == t)) continue;
                        BindTarget(t, refreshUI: false);
                    }
                    RebuildTargetList();
                    foreach (var e in _entries) ApplyMaskNow(e);
                }
                else
                {
                    foreach (var e in _entries) ApplyMaskNow(e);
                }
                SyncUI();
            }
        }

        /// <summary>每行卡片数（1 / 2）。切换即时生效并持久化；双列时选中的卡片自动占满整行。</summary>
        public int CardsPerRow
        {
            get => _settings.CardsPerRow;
            set
            {
                int v = value >= 2 ? 2 : 1;
                if (_settings.CardsPerRow == v) return;
                _settings.CardsPerRow = v;
                _settings.Save();
                OnPropertyChanged(nameof(CardsPerRow));
                OnPropertyChanged(nameof(IsOnePerRow));
                OnPropertyChanged(nameof(IsTwoPerRow));
            }
        }

        public bool IsOnePerRow
        {
            get => CardsPerRow == 1;
            // 点击已选中的分段时会把 IsChecked 置 false：回推一次让绑定重新读源值，避免「看起来取消了」
            set { if (value) CardsPerRow = 1; else OnPropertyChanged(nameof(IsOnePerRow)); }
        }

        public bool IsTwoPerRow
        {
            get => CardsPerRow == 2;
            set { if (value) CardsPerRow = 2; else OnPropertyChanged(nameof(IsTwoPerRow)); }
        }

        public bool BackdropBlackPlate
        {
            get => _settings.BackdropBlackPlate;
            set
            {
                if (_settings.BackdropBlackPlate == value) return;
                _settings.BackdropBlackPlate = value;
                _settings.Save();
                foreach (var e in _entries) e.Tracker.RefreshForeground();
            }
        }

        public bool StartWithWindows
        {
            get => _settings.StartWithWindows;
            set
            {
                if (_settings.StartWithWindows == value) return;
                _settings.StartWithWindows = value;
                _settings.ApplyStartWithWindows();
                _settings.Save();
            }
        }

        public bool MinimizeToTray
        {
            get => _settings.MinimizeToTray;
            set
            {
                if (_settings.MinimizeToTray == value) return;
                _settings.MinimizeToTray = value;
                _settings.Save();
            }
        }

        /// <summary>卡片内压暗强度：只作用于当前展开的这张卡，并把它标记为已自定义（此后不再跟随全局）。</summary>
        public int BackgroundAlpha
        {
            get => SelectedTarget == null ? _settings.BackgroundAlpha : EffectiveAlpha(SelectedTarget.Info);
            set
            {
                int v = Math.Clamp(value, 0, 100);
                if (SelectedTarget == null) return;
                var info = SelectedTarget.Info;
                if (EffectiveAlpha(info) == v) return;   // 值没变就不置自定义标记
                MarkCustomized(info);
                info.BackgroundAlpha = v;
                var e = FindEntry(info);
                if (e != null) ApplyMaskNow(e);
                OnPropertyChanged(nameof(BackgroundAlpha));
                OnPropertyChanged(nameof(BackgroundAlphaText));
                RaiseCustomState();
                foreach (var vm in _vmByInfo.Values) vm.RefreshMeta();
                _saveDebounceTimer.Stop();
                _saveDebounceTimer.Start();
            }
        }

        public string BackgroundAlphaText => $"{BackgroundAlpha}%";

        /// <summary>卡片内圆角：只作用于当前展开的这张卡，并把它标记为已自定义。</summary>
        public int CornerRadius
        {
            get => SelectedTarget == null ? _settings.CornerRadius : EffectiveCorner(SelectedTarget.Info);
            set
            {
                int v = Math.Clamp(value, 0, 32);
                if (SelectedTarget == null) return;
                var info = SelectedTarget.Info;
                if (EffectiveCorner(info) == v) return;  // 值没变就不置自定义标记
                MarkCustomized(info);
                info.CornerRadius = v;
                var e = FindEntry(info);
                if (e != null) SetPlateCornerRadius(e, v);
                OnPropertyChanged(nameof(CornerRadius));
                OnPropertyChanged(nameof(CornerRadiusText));
                RaiseCustomState();
                foreach (var vm in _vmByInfo.Values) vm.RefreshMeta();
                _saveDebounceTimer.Stop();
                _saveDebounceTimer.Start();
            }
        }

        public string CornerRadiusText => CornerRadius == 0 ? "关" : $"{CornerRadius}px";

        // ── 全局默认参数（底栏上方折叠面板；只推送到未自定义的卡片）──
        public int GlobalAlpha
        {
            get => _settings.BackgroundAlpha;
            set
            {
                int v = Math.Clamp(value, 0, 100);
                if (_settings.BackgroundAlpha == v) return;
                _settings.BackgroundAlpha = v;
                foreach (var e in _entries)
                    if (!e.Info.IsCustomized) ApplyMaskNow(e);
                OnPropertyChanged(nameof(GlobalAlpha));
                OnPropertyChanged(nameof(GlobalAlphaText));
                OnPropertyChanged(nameof(BackgroundAlpha));
                OnPropertyChanged(nameof(BackgroundAlphaText));
                RaiseCustomState();
                foreach (var vm in _vmByInfo.Values) vm.RefreshMeta();
                _saveDebounceTimer.Stop();
                _saveDebounceTimer.Start();
            }
        }

        public string GlobalAlphaText => $"{GlobalAlpha}%";

        public int GlobalCorner
        {
            get => _settings.CornerRadius;
            set
            {
                int v = Math.Clamp(value, 0, 32);
                if (_settings.CornerRadius == v) return;
                _settings.CornerRadius = v;
                foreach (var e in _entries)
                    if (!e.Info.IsCustomized) SetPlateCornerRadius(e, v);
                OnPropertyChanged(nameof(GlobalCorner));
                OnPropertyChanged(nameof(GlobalCornerText));
                OnPropertyChanged(nameof(CornerRadius));
                OnPropertyChanged(nameof(CornerRadiusText));
                RaiseCustomState();
                foreach (var vm in _vmByInfo.Values) vm.RefreshMeta();
                _saveDebounceTimer.Stop();
                _saveDebounceTimer.Start();
            }
        }

        public string GlobalCornerText => GlobalCorner == 0 ? "直角" : $"{GlobalCorner}px";

        /// <summary>把这张卡恢复成跟随全局（清自定义标记，之后全局改动重新作用到它）。</summary>
        private void RestoreGlobalForSelected()
        {
            var vm = SelectedTarget;
            if (vm == null) return;
            vm.Info.IsCustomized = false;
            var e = FindEntry(vm.Info);
            if (e != null)
            {
                ApplyMaskNow(e);
                SetPlateCornerRadius(e, EffectiveCorner(vm.Info));
            }
            ApplyCustomStateChange();
        }

        /// <summary>一键把全部卡片恢复为跟随全局（用户自定义后唯一回退入口）。</summary>
        public void ResetAllToGlobal()
        {
            bool changed = false;
            foreach (var t in _settings.Targets)
                if (t.IsCustomized) { t.IsCustomized = false; changed = true; }
            if (!changed) return;
            foreach (var e in _entries)
            {
                ApplyMaskNow(e);
                SetPlateCornerRadius(e, _settings.CornerRadius);
            }
            ApplyCustomStateChange();
        }

        /// <summary>自定义状态变化后的统一收尾：刷新滑块显示、卡片文案并立即落盘。</summary>
        private void ApplyCustomStateChange()
        {
            OnPropertyChanged(nameof(BackgroundAlpha));
            OnPropertyChanged(nameof(BackgroundAlphaText));
            OnPropertyChanged(nameof(CornerRadius));
            OnPropertyChanged(nameof(CornerRadiusText));
            RaiseCustomState();
            foreach (var vm in _vmByInfo.Values) vm.RefreshMeta();
            _settings.Save();
        }

        /// <summary>恢复出厂默认参数（设置面板「恢复默认」）。</summary>
        private void ResetGlobalDefaults()
        {
            GlobalAlpha = 50;
            GlobalCorner = 14;
            BackdropBlackPlate = true;
        }

        private static void SetPlateCornerRadius(TargetEntry e, int value)
        {
            e.Plate.CornerRadius = value;
            e.Tracker.RefreshForeground();
        }

    }
}
