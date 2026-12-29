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
    /// <summary>
    /// 主 VM：目标生命周期（绑定/释放/删除）+ UI 状态；窗口效果（alpha/置顶/黑底/原始状态还原）
    /// 已收口到 <see cref="EffectApplier"/>，这里只决定「该不该生效」。
    /// 铁律：领域逻辑（BindTarget/ReleaseTarget/ApplyEntryEffect/RemoveTarget）原样搬自 WinForms 版 MainForm，不改逻辑；
    /// 仅容器适配：Timer→DispatcherTimer、BeginInvoke→Dispatcher.BeginInvoke、托盘气泡→MessageBox（D 阶段换回托盘）。
    /// </summary>
    internal partial class MainViewModel : ObservableObject
    {
        private readonly Settings _settings = Settings.Load();
        private readonly List<TargetEntry> _entries = new();
        private readonly Dictionary<TargetInfo, TargetViewModel> _vmByInfo = new();

        public ObservableCollection<TargetViewModel> Targets { get; } = new();

        // ── 列表视图（纯表现层：筛选 + 搜索，不改变目标集合本身）──
        public ICollectionView TargetsView { get; }
        private string _targetFilter = "all";       // all / active / pending
        private string _searchText = "";

        private TargetViewModel _selectedTarget;
        public TargetViewModel SelectedTarget
        {
            get => _selectedTarget;
            private set
            {
                if (ReferenceEquals(_selectedTarget, value)) return;
                _selectedTarget = value;
                foreach (var vm in _vmByInfo.Values) vm.RefreshCardVisuals();
                RaiseSliderProperties();
                OnPropertyChanged(nameof(SelectedTarget));
                OnPropertyChanged(nameof(SelectionVisibility));
                OnPropertyChanged(nameof(NoSelectionVisibility));
                OnPropertyChanged(nameof(RestoreGlobalVisible));
                OnPropertyChanged(nameof(SelectedAlias));
            }
        }

        // ── 定时器（WPF DispatcherTimer，UI 线程）──
        private readonly DispatcherTicker _ticker = new DispatcherTicker(TimeSpan.FromMilliseconds(500)); // 全部目标共享的 500ms 兜底轮询（底座 2）
        private readonly DispatcherTimer _autoBindTimer;    // 3s 兜底重绑
        private readonly DispatcherTimer _saveDebounceTimer; // 200ms 滑块防抖写盘

        // UI 线程 Dispatcher（构造时捕获；后台快照线程回投用）
        private readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;

        // ── WinEvent 钩子（前台切换/移动/销毁即时响应）──
        private Native.WinEventProc _winEventProc;
        private IntPtr _winEventHook = IntPtr.Zero;

        // 已绑定目标句柄快照：WinEvent 回调线程只读，用于过滤无关窗口事件（不把全桌面事件投递到 UI 线程）
        private volatile IntPtr[] _boundHandles = Array.Empty<IntPtr>();
        // 正在抓图的目标句柄：同一目标已有 PrintWindow 在跑时不重复排队
        private readonly HashSet<IntPtr> _snapshotInFlight = new HashSet<IntPtr>();
        private SnapshotWorker _snapshotWorker;

        // ── 自动重绑退避计数 ──
        private int _autoBindTicks;

        // 提权提示按 hwnd 记：同一窗口不重复弹；目标被提权重启（hwnd 变化）会再提示一次
        private readonly HashSet<IntPtr> _elevationWarned = new HashSet<IntPtr>();

        /// <summary>静默启动（/startup）：启动绑定阶段不弹模态框，避免开机被提权警告打断；窗口打开后复位。</summary>
        public bool SilentStartup { get; set; }

        public MainViewModel(bool silentStartup = false)
        {
            SilentStartup = silentStartup;
            TargetsView = CollectionViewSource.GetDefaultView(Targets);
            TargetsView.Filter = FilterTarget;

            BuildCommands();
            _settings.ApplyStartWithWindows();

            // 先建卡片 VM（占位态），再绑定——绑定成功时快照能立即落到卡片上
            RebuildTargetList();
            _ticker.Start();

            // 启动绑定：按配置顺序全部尝试（批量，不逐次重建 UI）
            if (_settings.Enabled)
            {
                foreach (var t in _settings.Targets)
                {
                    if (_entries.Any(e => e.Info == t)) continue;
                    BindTarget(t, refreshUI: false);
                }
            }

            // 3s 自动重绑（窗口销毁→待激活→重开自动绑回）
            _autoBindTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
            _autoBindTimer.Tick += (_, _) =>
            {
                if (!_settings.Enabled) return;

                // 退避：有未连接目标时，前 30 秒按 3 秒扫；之后每 15 秒扫一次。
                // 扫描要枚举全桌面顶层窗口，常驻运行时不值得每 3 秒全量跑。
                // 全部目标已绑定：不枚举全桌面（底座 2：无未绑定目标不扫描）
                if (_entries.Count >= _settings.Targets.Count) { _autoBindTicks = 0; return; }

                _autoBindTicks++;
                if (_autoBindTicks > 10 && _autoBindTicks % 5 != 0) return;
                Win32Diag.Inc(ref Win32Diag.AutoBindScan);

                bool anyBound = false;
                foreach (var t in _settings.Targets)
                {
                    if (_entries.Any(e => e.Info == t)) continue;
                    if (BindTarget(t, refreshUI: false)) anyBound = true;
                }
                if (anyBound) SyncUI();
            };
            _autoBindTimer.Start();

            _saveDebounceTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(200) };
            _saveDebounceTimer.Tick += (_, _) => { _saveDebounceTimer.Stop(); SaveSettings(); };

            // 快照改为手动模式：仅「⟳ 刷新快照」按钮触发，不做 3s 定时自动刷新

            InstallWinEventHook();

            // 启动 8 秒后静默探测更新（失败静默、24h 去重、只提示不下载）
            StartBackgroundUpdateCheck();

            SyncUI();
        }

        // ════════════════════════════════════════════════════════════════
        // 领域逻辑：目标生命周期（原样搬自 MainForm.cs / MainForm.Actions.cs）
        // ════════════════════════════════════════════════════════════════

        /// <summary>创建条目并挂载 OnUpdate——所有蒙版显示逻辑的唯一入口。</summary>
        private TargetEntry CreateEntry(TargetInfo info)
        {
            // 共享 500ms 兜底轮询（WinEvent 之外的后备：cloak / 动画过程中不发事件的情况）
            var tracker = new TargetTracker(_ticker);
            var plate = new BlackPlate();
            var entry = new TargetEntry { Info = info, Tracker = tracker, Plate = plate };
            plate.CornerRadius = EffectiveCorner(info);
            tracker.OnUpdate += (r, visible) => ApplyEntryEffect(entry, visible);
            return entry;
        }

        /// <summary>效果应用：VM 只提供开关与暗度，Win32 细节交给 EffectApplier。</summary>
        private void ApplyEntryEffect(TargetEntry entry, bool visible)
            => EffectApplier.Apply(entry, visible, _settings.Enabled, _settings.BackdropBlackPlate,
                EffectiveAlpha(entry.Info));

        /// <summary>触发刷新——走 OnUpdate 完整路径（透明度 + 下方垫黑）。</summary>
        private void ApplyMaskNow(TargetEntry e) => e.Tracker.RefreshForeground();

        /// <summary>统一绑定入口（原样搬，托盘气泡改 MessageBox）。</summary>
        private bool BindTarget(TargetInfo info, bool refreshUI = true)
        {
            if (_entries.Any(e => e.Info == info)) return true;

            var boundHandles = new HashSet<IntPtr>(_entries.Select(e => e.Tracker.TargetHandle));
            var (h, matchKind) = TargetTracker.FindMatch(info.WindowTitle, info.ProcessName, boundHandles, info.WindowClass);
            if (h == IntPtr.Zero) return false;
            if (_entries.Any(e => e.Tracker.TargetHandle == h)) return false;

            Debug.WriteLine($"BindTarget: [{info}] -> 0x{h:X} (依据:{matchKind})");

            var entry = CreateEntry(info);
            entry.Tracker.TargetHandle = h;
            EffectApplier.CaptureOriginalState(entry, h);
            entry.Applied = TargetState.Initial(entry.StateCaptured && entry.OriginalTopmost);
            _entries.Add(entry);
            UpdateBoundHandles();
            entry.Tracker.RefreshNow();
            // 按需快照：主窗可见时才抓（静默启动 /startup 不抓，首次显示时由 SetUiActive 补抓）
            if (_uiActive) RefreshTargetSnapshot(info);

            if (refreshUI) SyncUI();

            if (!SilentStartup && !_elevationWarned.Contains(h) && !Elevation.IsCurrentProcessElevated())
            {
                bool? elevated = Elevation.IsTargetElevated(h);
                if (elevated == true)
                {
                    if (_elevationWarned.Count > 64) _elevationWarned.Clear(); // 长跑上限：hwnd 会随重启变化
                    _elevationWarned.Add(h);
                    MessageBox.Show("目标窗口以管理员身份运行，而本程序不是。请右键“以管理员身份运行”本程序。",
                        "无法修改此窗口透明度", MessageBoxButton.OK, MessageBoxImage.Warning);
                }
            }
            return true;
        }

        /// <summary>统一释放入口（原样搬）。</summary>
        private void ReleaseTarget(TargetEntry entry, string reason, bool updateUI = true)
        {
            Debug.WriteLine($"ReleaseTarget: [{entry.Info}] ({reason})");

            // 按绑定前原值还原（alpha / LAYERED / TOPMOST），不再写死 255 与 NOTOPMOST
            try { EffectApplier.RestoreTargetState(entry); } catch { }
            try { entry.Plate.HidePlate(); } catch { }

            try { entry.Tracker.Dispose(); } catch { }
            try { entry.Plate.Dispose(); } catch { }

            _entries.Remove(entry);
            UpdateBoundHandles();

            if (updateUI) SyncUI();
        }

        /// <summary>刷新已绑定句柄快照（仅供 WinEvent 回调线程做事件过滤）。</summary>
        private void UpdateBoundHandles()
        {
            _boundHandles = _entries
                .Select(e => e.Tracker.TargetHandle)
                .Where(h => h != IntPtr.Zero)
                .ToArray();
        }

        /// <summary>按目标句柄查找已绑定条目（事件回调与 16ms 冲刷共用；目标数通常 &lt; 20，线性查找成本可忽略）。</summary>
        private TargetEntry FindEntryByHwnd(IntPtr hwnd) => _entries.FirstOrDefault(e => e.Tracker.TargetHandle == hwnd);

        /// <summary>统一删除入口：从配置移除 + 解绑（若有）+ 同步 UI + 保存。</summary>
        private void RemoveTarget(TargetInfo info)
        {
            if (SelectedTarget != null && SelectedTarget.Info.Equals(info)) SelectedTarget = null;

            _settings.Targets.Remove(info);
            var entry = _entries.FirstOrDefault(e => e.Info == info);
            if (entry != null) ReleaseTarget(entry, "removed");
            else SyncUI();
            SaveSettings();
        }

    }
}
