# 事件 / 命令路由链路只读审计（T-20261229-007）

> 范围：两条主链路的**只读**代码审计，不改业务逻辑；结论用于回答「是否值得模块化、怎么拆、成本风险」。
> 基线：`agent/4070s-vm-p1` HEAD `52ebf6c`（P3 深色极简 UI）；本次仅高 DPI 修复（见 §5）落在 `EffectMath` / `BlackPlate` / `MainViewModel` 之外的文件，链路骨架未动。
> 方法：通读 `Services/`、`ViewModels/`、`Views/` 相关文件（行号即当前文件行号）+ 实机行为走查（§4）。

## 1. 链路 A：WinEvent → 16ms 合并 → TargetTracker → EffectApplier

### 1.1 数据流与线程模型

```
SetWinEventHook(OUTOFCONTEXT | SKIPOWNPROCESS, FOREGROUND..LOCATIONCHANGE)
  ↳ 回调 WinEventProcCallback（安装钩子的线程 = UI 线程消息泵；不在 Dispatcher 同步上下文里）
      ├─ idObject/idChild != 0 → 丢弃（只看顶层窗口）
      ├─ FOREGROUND        → Dispatcher.BeginInvoke(所有 entry.RefreshForeground)
      ├─ MINIMIZESTART/END → 句柄过滤(_boundHandles) → Dispatcher.BeginInvoke(抑制/恢复)
      ├─ DESTROY           → 句柄过滤 → Dispatcher.BeginInvoke(ReleaseTarget)
      └─ LOCATIONCHANGE/HIDE/SHOW/REORDER → 句柄过滤 → BeginInvoke(QueueTargetRefresh)
  ↳ UI 线程：QueueTargetRefresh → 登记 _pendingRefresh/_pendingShot → 单次 16ms DispatcherTimer(Background)
  ↳ FlushTargetRefreshes → entry.Tracker.RefreshNow()（+ 可选快照）
  ↳ TargetTracker.OnTick（共享 500ms DispatcherTicker，兜底 cloak/漏事件）
  ↳ TargetTracker.OnUpdate(rect, visible) → MainViewModel.ApplyEntryEffect → EffectApplier.Apply
      → TargetState.Compute（纯计算）→ Sync（逐项差异）→ SetTargetAlpha / SetTargetTopmost / Plate.EnsureBehind / HidePlate
```

| 阶段 | 位置 | 职责边界 | 线程 |
|---|---|---|---|
| 钩子安装 + 回调过滤 | `ViewModels/MainViewModel.Events.cs:25-116` | 全局钩子注册；只做 `idObject/idChild` 与**句柄过滤**（`_boundHandles` volatile 快照，`MainViewModel.cs:69,225-231`），不查窗口、不碰效果 | 钩子安装线程（UI 消息泵） |
| 16ms 合并 | `MainViewModel.Events.cs:118-174` | 同一 hwnd 时间窗内至多冲刷一次；`SHOW` 事件附带快照意图；`DESTROY`/`FOREGROUND` 不参与合并 | 登记与冲刷都在 UI 线程（`_pendingRefresh`/`_pendingShot` 无需加锁） |
| 几何/可见性/变更守卫 | `Services/TargetTracker.cs` | `RefreshNow/OnTick/Refresh/Foreground`；缓存最近 rect/visible/cloak，仅状态变化才 `OnUpdate`；`RefreshForeground` 复用缓存强制通知；`Dispose` 只退订共享 ticker（`TargetTracker.cs:256-259`） | UI 线程（ticker 为 `DispatcherTimer`） |
| 期望状态 | `Services/TargetState.cs:17-27` | 纯值计算：`EffectOn / PlateVisible / Alpha / Topmost`，无 Win32 依赖（单测覆盖） | 任意（纯函数） |
| 差异落地 | `Services/EffectApplier.cs` | `Apply` 唯一入口（外层 try/catch，异常只记日志）；`Sync`（57-88）逐项比较 `entry.Applied`；Win32 细节全在 `SetTargetAlpha` / `SetTargetTopmost` / `CaptureOriginalState` / `RestoreTargetState`；底板对齐委托 `BlackPlate.EnsureBehind/HidePlate` | UI 线程 |
| 底板 Z 序/几何/圆角 | `Services/BlackPlate.cs` | 物理像素直控：`SetWindowPos(insertAfter=target)`、`UpdateLayeredWindow`、`SetWindowRgn`（圆角 DIP→物理像素按窗口 DPI，见 §5）；`EnsureBehind` 内部按最小差异落系统调用并兜异常 | UI 线程 |
| 驱动源 | `Services/DispatcherTicker.cs`（共享单例由 `MainViewModel.cs:57` 持有） | 500ms 兜底轮询（cloak 无 WinEvent）；`TargetTracker.OnTick` 静止可见态每 tick 仅 1 次 `DwmGetWindowAttribute(CLOAKED)` | UI 线程 |

### 1.2 重复逻辑 / 耦合点

1. **hwnd→entry 线性查找重复 4 处**：`Events.cs:65`（最小化）、`:101`（销毁）、`:162`（冲刷刷新）、`:170`（冲刷快照），外加 `MainViewModel.FindEntry`。列表通常 < 20 条，`List.FirstOrDefault` 成本可忽略；属于可读性重复，不是性能问题。
2. **刷新入口 3 条，最终汇合到 1 条**：事件冲刷 `Tracker.RefreshNow()`；前台切换 `Tracker.RefreshForeground()`；设置/选中变更 `ApplyMaskNow → RefreshForeground()`。三者都只经 `TargetTracker.OnUpdate → ApplyEntryEffect → EffectApplier.Apply`，**效果落地保持单一入口**（与 `DECISIONS.md` §2 一致）。
3. **最小化抑制跨 3 处**：`Events.cs:56-82` 置位/清零、`EffectApplier.cs:28-31` 250ms 兜底解除、`TargetState.Compute` 使用该位。属于有意分工（事件即时 + 轮询兜底），但「250ms 动画窗口」常量在效果层，事件语义在 VM 层。
4. **`EffectApplier` 读写 `entry` 可变字段**：`MinimizeSuppressed` 兜底清除（`EffectApplier.cs:29-31`）、`OriginallyLayered` 懒捕获（`:64-69`）。封装在单一入口内可控，但 `TargetEntry` 实际是「运行时状态袋」而非纯数据。
5. **Z 序维护两处**：底板由 `BlackPlate.EnsureBehind` 维护（`GetWindow(GW_HWNDPREV) != target` 才重排）；目标置顶由 `EffectApplier.SetTargetTopmost`（只在效果关闭态）维护；选中行 `BringTargetToTop` 是一次性手势（`EffectApplier.cs:113-123`，调用点 `MainViewModel.Cards.cs:37,157`）。职责清晰。

### 1.3 风险清单（按严重度）

| # | 风险 | 位置 | 现状/证据 | 建议 |
|---|---|---|---|---|
| A1 | 每条事件仍各投递一次 `Dispatcher.BeginInvoke`（合并只发生在冲刷阶段） | `Events.cs:112` | 7.5.2/7.5.3 实测记录（`Events.cs:118-122`）：改为时间窗节流后冲刷上限 ~62 次/秒，拖动 CPU 已显著下降；剩余 BeginInvoke 成本未测出问题 | **不动**；若未来 profile 显示 Dispatch 排队占比高，再考虑回调线程侧 `ConcurrentDictionary` 去重 + 单次 BeginInvoke（属性能改动，需数据驱动） |
| A2 | `RefreshForeground` 复用缓存几何，不重新查询 | `TargetTracker.cs` `RefreshForeground` | 仅用于前台切换/设置变更触发的 Z 序校验与重算；几何变化有 WinEvent + 500ms ticker 兜底 | 保留；注意新增调用点不要把它当「强制重新查询」用 |
| A3 | 异常一律吞掉只记日志（含 `Apply`/`EnsureBehind`/`HidePlate`） | `EffectApplier.cs:16-18`、`BlackPlate.cs:70-74` | 托盘工具保活优先；`App.InstallGlobalHandlers` 另有同签名 3 次/60s 熔断（`App.xaml.cs:182-204`） | 保留（不把 Win32 失败抛到 UI 线程） |
| A4 | 所有 entry 状态都在 UI 线程读写，但 `_boundHandles` 由钩子回调线程读取 | `MainViewModel.cs:69` | `volatile IntPtr[]` 整组替换（`UpdateBoundHandles` 在 UI 线程）→ 无锁且无撕裂 | 保留；新增共享状态必须走不可变快照 |
| A5 | 目标被销毁时 `DESTROY` 走 `ReleaseTarget`（含 `RestoreTargetState`）；若目标已销毁，还原调用是 no-op | `Events.cs:95-107`、`EffectApplier.cs:200-203` | `IsWindow` 守卫；`autoBindTimer` 3s/15s 退避重绑（`MainViewModel.cs:106-129`） | 保留 |
| A6 | 最大化钩子与 WPF `WindowChrome` 同时处理 `WM_GETMINMAXINFO` | `Views/MainWindow.xaml.cs:92-118` | 本次实测（100–175%）：最大化可见区（`GetWindowRgn` 盒）均精确等于工作区；钩子与 WindowChrome 给出一致结果（已把钩子度量改为 `GetSystemMetricsForDpi` 按窗口 DPI，见 §5） | 保留双保险；若未来确认 Win11 下 WindowChrome 已覆盖钩子，可评估删钩子（需 Win10 兼容性证据） |

## 2. 链路 B：UI 输入 → 命令 → MainViewModel → Settings

### 2.1 数据流

```
XAML 绑定/命令（Views/MainWindow.xaml、Theme.Controls.xaml）
  ├─ 开关（总闸/背板/自启/托盘） → MainViewModel.Settings.cs 属性 setter
  ├─ 滑块（单卡 BackgroundAlpha/CornerRadius；全局 GlobalAlpha/GlobalCorner） → setter
  ├─ 命令 RelayCommand（Commands.cs:25-48）→ 方法
  ├─ 行点击/Enter/Space → TargetViewModel.SelectCommand → MainViewModel.SelectTarget (Cards.cs:30-38)
  ├─ 行启用开关 → TargetViewModel.IsEnabled → SetTargetEnabled (Cards.cs:78-97)
  └─ 别名 TextBox → SelectedAlias setter → RenameSelected (Cards.cs:44-64)
        ↓
MainViewModel：改 _settings / TargetInfo → 立即效果应用（ApplyMaskNow / SetPlateCornerRadius / BindTarget / ReleaseTarget）
        ↓
Settings：立即 Save()（开关/改名/删除/单卡启停）或 200ms 防抖 Save（滑块，MainViewModel.cs:131-132）；退出时 SaveWindowState + SaveSettings
        ↓
SyncUI()（Ui.cs:60-66）单点回刷：RebuildTargetList + RaiseSliderProperties + 每卡 RefreshCardVisuals/RefreshMeta + RefreshView（筛选/搜索/概览）
```

| 关注点 | 位置 | 说明 |
|---|---|---|
| 命令表 | `Commands.cs:25-48` | 10 个 `RelayCommand`，全部为无参方法包装；`RemoveTarget(SelectedTarget)`（`:46`）在 `SelectedTarget==null` 时由 `RemoveTarget(TargetViewModel)` 空守卫返回（`Cards.cs:175-176`） |
| 设置属性 | `Settings.cs:25-181` | 开关类立即 `Save()`；滑块类 clamp → `MarkCustomized`（先把全局值抄入卡片，避免另一项跳变，`Ui.cs:210-216`）→ 应用效果 → 通知 → 200ms 防抖保存 |
| 单卡动作 | `Cards.cs` | `SelectTarget`（切展开 + `BringTargetToTop`）、`SetTargetEnabled`、`PickWindow`（隐藏主窗 → 拾取器 `ShowDialog` → 恢复/激活 → 进程/标题/类名 → 去重 → 添加/绑定 → 选中 → 补快照）、`RemoveTarget`（确认 → 核心 `MainViewModel.RemoveTarget`） |
| 卡片 VM | `TargetViewModel.cs` | 语义文案属性现算（`AlphaText/CornerText/FollowStateText` 向 owner 取 `EffectiveAlpha/Corner`）；`RefreshCardVisuals/RefreshMeta` 由 owner 统一调用 |
| 持久化 | `Services/Settings.cs` | `Load`（含旧格式迁移/去重）、`Save`（`.tmp` + `File.Move` 原子替换）；`ApplyStartWithWindows` 写 HKCU Run |
| 视图层 | `Views/MainWindow.xaml.cs` + `.Lifecycle.cs` | 别名编辑提交（PreviewMouseDown/Enter/Esc/Closing）、窗口状态恢复/保存、最大化钳制、托盘开合、空态高度自适应（`AdaptEmptyHeight`） |

### 2.2 重复逻辑 / 耦合点

1. **手动通知是主风险面**：`SyncUI()` / `RaiseSliderProperties()` / `ApplyCustomStateChange()` 与多个 setter 里的 `OnPropertyChanged` 列表手工维护（`Settings.cs:100-105`、`:147-154`、`:214-223`；`Ui.cs:68-76`）。新增字段时容易漏通知或重复通知；当前由 UI 冒烟 + behavior 16 项兜底。
2. **`_settings.Save()` 约 10 处分散调用**（开关/改名/删除/启停/全局状态收尾/Shutdown/托盘收起/退出），防抖保存 1 处。语义差异（立即 vs 防抖）是有意的，但入口分散。
3. **View 直接读写 VM 的 Settings**：`GetSettings()/SaveSettings()`（`Commands.cs:60-63`）供 `MainWindow.Lifecycle` 存取窗口状态。这是窗口生命周期与配置耦合的唯一通道，改动窗口状态字段时需同步改两处（`RestoreWindowState`/`SaveWindowState`）。
4. **`TargetInfo` 作为字典键 + 列表 `Contains`**：`Equals` 允许任一方 `WindowClass` 为空时忽略类名，而 `GetHashCode` 只含进程+标题（`Settings.cs:34-50`）；同一进程同标题但类名不同时判等但哈希可能不同，靠 `Dictionary` 使用场景（`_vmByInfo` 的键来自同一批对象引用/相等条目）与去重逻辑维持自洽。改动身份规则时需同步迁移与去重。
5. **`PickWindow` 对 `Application.Current.MainWindow` 的假定**：隐藏/恢复主窗依赖 `MainWindow` 引用（单窗口应用成立）；`ShowSettings` 同样依赖（`Commands.cs:51-54`）。
6. **UI 输入与效果应用不经过独立「Controller」层**：命令直接调 VM 方法，VM 直接调 `EffectApplier`；这是手写 MVVM 的既定取舍（`DECISIONS.md` §2：不引框架/DI/拆 Handler）。

### 2.3 风险清单

| # | 风险 | 位置 | 现状/证据 | 建议 |
|---|---|---|---|---|
| B1 | 手工属性通知遗漏 → UI 不刷新但数据已改 | `Settings.cs` / `Ui.cs` | 82 个单测覆盖纯逻辑；UI 冒烟覆盖选中/改名/滑块/启停/打开设置；新增字段需人工同步 | 不重构；新增属性时同时更新 `RefreshCardVisuals/RefreshMeta/SyncUI` 并在冒烟里加一步 |
| B2 | 保存入口分散 | 约 10 处 `_settings.Save()` | 均在 UI 线程同步写小 JSON（原子替换）；退出时 `Shutdown()` 兜底 `Save()`（`Commands.cs:96`） | 已完成（R1-1，`31ae100`）：立即写盘统一 `SaveSettings()`、滑块防抖 `SaveSettingsDebounced()`，各调用点语义不变 |
| B3 | 防抖保存窗口内强杀进程会丢最后一次滑块值 | `MainViewModel.cs:131-132` | 200ms 窗口；正常退出/托盘收起/退出均由同步 `Save()` 覆盖 | 保留（实测拖动不卡顿的前提） |
| B4 | `GetSettings()` 暴露可变配置对象 | `Commands.cs:63` | 仅窗口状态保存/恢复使用 | 保留；新增使用者应限于窗口生命周期 |
| B5 | `PickWindow` 内弹模态 `MessageBox`（已添加/无法识别进程） | `Cards.cs:120-122,144` | 阻塞 UI 线程属预期提示；静默启动阶段不经过此命令 | 保留 |

## 3. 评审结论：是否值得模块化 / 怎么拆 / 成本与风险

**结论：当前不值得为模块化而重构，保持现有拆分。**

- 链路 A 已经形成「钩子过滤与合并（Events）→ 跟踪与变更守卫（TargetTracker）→ 纯期望状态（TargetState）→ 差异落地（EffectApplier/BlackPlate）」四段，边界清楚、效果落地单一入口；不存在跨层重复的 Win32 效果逻辑。把 `Events.cs` 的合并器再抽成独立类只会搬家 ~60 行，无独立复用，反而增加一层间接。
- 链路 B 的 `MainViewModel` 已按关注点拆成 6 个 partial（生命周期/事件/命令/设置与绑定/卡片回调/UI 编排/快照），单文件最大 ~250 行；真正的耦合是 WPF 手写 MVVM 固有的「手动通知 + Settings 直接引用」，改框架的收益低、回归风险高（与 `DECISIONS.md` §2 一致）。
- 本次高 DPI 实测与审计引入的改动全部是**局部小步**（见 §5），没有触碰路由骨架。

**若未来确有需求，仅建议以下小步（按性价比排序，均非现在必须）：**

| 项 | 做法 | 成本 | 风险 | 触发条件 |
|---|---|---|---|---|
| S1 | 把 `_settings.Save()` 收敛为 `Persist()`（或统一走防抖/立即两入口） | 低（~10 行替换 + 回归） | 低 | **已做（R1-1，`31ae100`：`SaveSettings()` / `SaveSettingsDebounced()` 两入口）** |
| S2 | `Events.cs` 4 处 `_entries.FirstOrDefault(hwnd)` 收敛为 VM 内 `FindEntryByHandle` | 低 | 极低 | **已做（R1-2，`4d70e83`：`FindEntryByHwnd`）** |
| S3 | 回调线程侧去重（减少 `BeginInvoke` 次数） | 中（涉及线程安全与观测） | 中（需插桩验证收益） | profile 显示 Dispatcher 排队成为瓶颈时 |
| S4 | 抽出 `WindowPlacement` 静态类承载 `ClampWindowBounds/WorkAreaDip` | 低 | 极低 | 主窗放置逻辑继续增长（多屏适配）时 |

**明确不做**：不拆「十几个 Handler」、不引入 DI/消息总线/Prism/CommunityToolkit、不把 `Settings` 改成异步队列（见 `DECISIONS.md` §2、§3）。

## 4. 验证依据（本次实测）

- 实机走查（`wt_p4/dpi_suite.py suite/neg/restart/desktop/unaware`，结果 `wt_p4/results.jsonl`）：底板对齐、圆角区域、拾取器高亮与全屏覆盖、最大化/还原、最大化工作区钳制、负坐标/越界/全屏无边框目标、虚拟桌面 cloak、目标销毁后自动重绑、DPI 不感知目标。
- 行为回归：`wt_p1/wt_p1.py behavior` 16 项（见 CHANGELOG P4）；高 DPI 修复前后对比见 `docs/VERIFICATION.md` §9。
- 单元测试：82 通过（含新增 `EffectMathTests` 圆角换算 10 组、`WindowPlacementTests` 7 组）。

## 5. 本次审计附带的高 DPI 实测修复（仅列证据与边界）

| 修复 | 位置 | 依据 | 实测结果 |
|---|---|---|---|
| 底板圆角按显示器 DPI 换算成物理像素：`ceil(R * dpi / 96)`（`GetDpiForWindow(底板窗口)`） | `Services/EffectMath.cs`（新增 `CornerRadiusToDevicePixels`）、`Services/BlackPlate.cs` `ApplyWindowRegion` | 旧代码把配置圆角（DIP）直接当物理像素传给 `CreateRoundRectRgn`，与文档声称的 `ceil(R * DpiScaleX)` 不符；`GetWindowRgn`+`PtInRegion` 实测 96/120/144/168 DPI 下 `first_x` 恒为 6（设备圆角恒 14px），视觉随缩放变小 | 修复后 `first_x` 实测 6/8/9/11（96/120/144/168 DPI，对应设备圆角约 14/18/20/24，与 `ceil(14*dpi/96)`=14/18/21/25 在 GDI 栅格化误差 ±1 内）；`SetWindowRgn` 缓存键含设备半径，DPI/几何变化会重建区域 |
| 主窗默认/恢复尺寸按所在显示器工作区钳制（DIP），无保存位置时在工作区居中 | `Views/MainWindow.Lifecycle.cs` `RestoreWindowState` / `WorkAreaDip` / `ClampWindowBounds` | 175% 默认启动 `top=-73`（标题栏按钮出屏）；150% 恢复 780×700 底部溢出 30px；175% 恢复溢出 98px（底栏按钮不可达） | 修复后 100% 默认位置不变（609,190）；125/150/175% 保存位置恢复后 `fits_work` 均为真（150%：Top 60→30、bottom=1080；175%：Top 70→0、高 1080）；默认启动 175% 为 `(345,0,1365,1080)` 完整可见 |
| 最大化钳制边框度量改用 `GetSystemMetricsForDpi(…, GetDpiForWindow(hwnd))` | `Views/MainWindow.xaml.cs` `OnWindowMessage`、`Services/Native.App.cs` 声明 | PMv2 下 `GetSystemMetrics` 返回系统 DPI 缩放值（实测 100–175% 始终 4/4/4），实际最大化边框随 DPI 为 8/9/11/12；旧写法与 `WindowChrome` 结果不一致 | 修复后 100/125/150/175% 最大化可见区（`rgn_box`）均精确等于工作区（含任务栏在左的 77/96/116/135px 偏移） |

## 6. R1 低风险重构落地（T-20261229-019）

> 基线 `12a5a9b` → 4 个独立 commit（Two Hats，纯 Extract/Move Function，外部行为不变，不引框架/不新增抽象）；每项门禁：Release 0 警告、单测全过（82→89）、`behavior` 16/16、UI + 拾取器冒烟、`check_repo.py` PASS（不跑长测）。

| 项 | commit | 改动 | 现状核对 / 语义保持 |
|---|---|---|---|
| R1-1 落盘入口收敛 | `31ae100` | 立即写盘 10 处（开关/改名/删除/启停/全局状态收尾/Shutdown/更新检查时间）+ 防抖 tick 统一调用 `SaveSettings()`（`MainViewModel.Commands.cs` 为唯一 `_settings.Save()` 调用点）；4 处滑块手工 `Stop/Start` 抽为 `SaveSettingsDebounced()` | 现场核对：立即写盘与 200ms 防抖语义有意不同（`Shutdown()` 先停计时器再落盘；强杀也依赖立即写盘），**未把立即保存改为防抖**，只收敛入口、各调用点原语义不变 |
| R1-2 hwnd 查找收敛 | `4d70e83` | 新增 `MainViewModel.FindEntryByHwnd`，替换 `MainViewModel.Events.cs` 4 处 `_entries.FirstOrDefault(e => e.Tracker.TargetHandle == h)`（最小化/销毁/冲刷刷新/冲刷快照） | 仍为线性查找（目标数 < 20，可读性问题非性能问题），行为不变 |
| R1-3 最小化抑制判断收敛 | `1eee4c7` | 250ms 动画窗口与有效抑制判断移到 `TargetState.MinimizeSuppressionWindowMs` / `IsMinimizeSuppressionActive`（唯一判断点，`EffectApplier` 与 `TargetState.Compute` 共用）；`TargetEntry` 以 `Begin/End/ResolveMinimizeSuppression` 封装置位/清零/过期清位（字段私有）；`EffectApplier` 不再自写 250ms 条件、不再直接改字段；`TargetState.Compute` 签名不变（P1 语义不变）。`TargetStateTests` 新增 7 组（249/250/251 边界、目标不可见不按时间解除等） | 行为等价：原「`suppressed && visible && elapsed >= 250` 清位」与新判断逐分支一致；事件仍即时置位/清零，兜底仍由 Apply 触发 |
| R1-4 卡片属性通知 helper | `2fa1b3e` | `TargetViewModel` 新增 `RaiseProperties(string[])`，`RefreshCardVisuals`（15 项）/ `RefreshMeta`（7 项）/ `SetShotFailed`（2 项）改用集中清单 | 未合并两份清单（各刷新触发点通知集合与原逐项 `OnPropertyChanged` 完全一致），行为不变 |

**跳过项**：无（4 项现场核对均存在且收益成立）。
**未做（R2）**：`SettingsStore` / `WindowPlacement`（S4）按要求暂不做；S3 回调线程去重（需 profile 数据驱动）仍不做。
**未验证项**：混合 DPI 多屏 / 200% 缩放 / Win10（沿用 §4 边界；本次为行为等价重构）。
