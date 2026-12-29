# 架构与主线

> 对应版本 7.3.2。所有结论来自 `WindowTinter.Wpf/` 现有代码；本机未运行验证的部分会单独标注「未验证」。

## 1. 项目边界

| 路径 | 说明 |
|---|---|
| `WindowTinter.Wpf/WindowTinter.Wpf.csproj` | **当前应用**。`net10.0-windows`、`WinExe`、`AssemblyName=WindowTinter`、`x64`、`Version=7.3.2`、`PublishSingleFile=true` |
| `WindowTinter.Wpf/Services/*` | Win32 封装与领域服务：`Native`、`BlackPlate`、`TargetTracker`、`SnapshotService`、`Settings`、`Elevation`、`TrayService`、`WindowTheme` |
| `WindowTinter.Wpf/ViewModels/*` | `MainViewModel`（领域逻辑主体）、`TargetViewModel`（单卡 UI 状态）、`ObservableObject` |
| `WindowTinter.Wpf/Views/*` | `MainWindow`（一屏两区：左目标行列表 + 右属性/设置面板）、`WindowPickerWindow`、`UpdateDialog` |
| 根目录 `WindowTinter.csproj` + `MainForm*.cs` 等 | WinForms 历史源码，仅归档，**不要构建**（会产出另一个同名程序） |

依赖：`Hardcodet.NotifyIcon.Wpf 2.0.1`（托盘）、`System.Drawing.Common 6.0.0`（快照位图）。无 DI 容器、无 MVVM 框架、无日志框架。

## 2. 启动与生命周期

- `App.OnStartup`：先 `Native.EnableDarkMenus()`（决定 Win32 原生菜单是否跟随系统深色），再创建命名 Mutex `WindowTinter.Wpf` 做单实例。第二个实例通过命名事件 `WindowTinter.Wpf.ShowWindow` 请求已有实例显示主窗口后 `Shutdown()`（带 `/startup` 的重复启动则静默退出）。
- 参数 `/startup`（兼容 `/silent`、`/minimized`、`/background`、`/tray`）：创建主窗口与托盘但从不 `Show()`，压暗效果由 `MainViewModel` 自行绑定生效；托盘构建因此提前到 `MainWindow` 构造函数，不再依赖 `Loaded`。
- `MainViewModel` 构造：加载配置 → `ApplyStartWithWindows()` → 先建目标 VM（占位）→ 按配置批量 `BindTarget` → 启动 3 秒自动重绑定时器 → 启动 200ms 保存防抖 → 安装 WinEvent 钩子 → `SyncUI()`。
- `WindowTinter` 的关闭语义：`Closing` 事件里若「最小化到托盘」开启则取消关闭并隐藏（效果继续）；真实退出（托盘退出 / 关闭该选项）才释放所有目标并保存窗口状态。
- 窗口状态（位置/尺寸/最大化）在 `SourceInitialized` 恢复，并在真实退出时保存；空列表自动收缩到 560 高，且收缩后的高度不写入配置。

## 3. 效果应用主线

```
TargetTracker（WinEvent 事件驱动 + 全部目标共享的 500ms DispatcherTicker 兜底）
        │  (rect, visible)，仅状态变化时触发（变更守卫）
        ▼
MainViewModel.ApplyEntryEffect(entry, visible)   ← 唯一入口，异常只记录，不冒到 UI 线程
        ▼
EffectApplier.ApplyCore → 计算 TargetState（唯一期望状态）
        ├─ effectOn=false / cloak / 背板关 / 背板隐藏 → TargetState.PlateVisible=false
        └─ Sync(entry, desired)：与 TargetEntry.Applied 逐项比较，没变的分支零系统调用
              ├─ Alpha 变化 → SetTargetAlpha（原本分层窗口记录 OriginallyLayered）
              ├─ 效果关闭且 Topmost 变化 → SetTargetTopmost（还原原始置顶）
              └─ 底板：PlateVisible → BlackPlate.EnsureBehind(h, visibleRect)；否则 HidePlate
```

关键设计：

- **唯一入口**：所有蒙版显隐都走 `EffectApplier.Apply`；外层 `try/catch`，任何 Win32 失败只记录不抛。
- **单一状态 + 差异应用（底座 1）**：`TargetState.Compute` 由开关/暗度/可见性/cloak 算出期望状态；`TargetEntry.Applied` 记录已落地的状态。alpha/topmost 值没变不落系统调用，避免拖动滑块与 WinEvent 自触发回环。
- **单一驱动源（底座 2）**：`MainViewModel` 持有一个共享 `DispatcherTicker(500ms)` 供全部 `TargetTracker` 订阅（不再每目标一个定时器）；静止可见态每 tick 只查一次 `DWMWA_CLOAKED`（每目标 ≤2 次/秒），隐藏/最小化态只查可见性，恢复时才补全 cloak 与几何；完整查询只在状态变化时触发 `OnUpdate`。
- **Z 序不变式**：底板几何/目标未变时用 `GetWindow(plate, GW_HWNDPREV) == target` 校验是否仍紧邻目标正下方，成立零 `SetWindowPos`，破坏才重排（`SWP_NOMOVE|SWP_NOSIZE`）；几何变化才 `SetWindowPos`（已显示时不带 `SWP_SHOWWINDOW`）。前台切换/REORDER/LOCATIONCHANGE 事件仍会触发 `RefreshForeground` / 刷新来校验与跟随。
- **状态捕获**（`BindTarget` 时一次性）：`OriginalExStyle`、`OriginalLayered`（目标是否本来就是 `WS_EX_LAYERED`）、`OriginalAlpha`、`OriginalTopmost`；`RestoreTargetState` 只回滚本程序改动过的部分——原本分层的窗口还原其原始 alpha（例如 200），不粗暴写 255，也不强删 `WS_EX_LAYERED`。
- **置顶**：效果关闭/隐藏态维护原始置顶状态（目标原本置顶则保留）；显示态不动目标 Z 序。
- **最小化**：`MINIMIZESTART` 事件立即隐藏底板并置 `MinimizeSuppressed`；恢复需「可见 + 非图标化 + 距抑制 ≥250ms」，另加共享 500ms 轮询兜底（防 DWM 动画期间漏事件）。
- **虚拟桌面 / UWP 挂起**：`DwmGetWindowAttribute(DWMWA_CLOAKED)` 查询，cloak 时隐藏底板（cloak 不产生任何 WinEvent）；查询失败时回退完整刷新校验（窗口可能已销毁）。

## 4. 黑底板（BlackPlate）

- 纯 Win32 分层窗口：`CreateWindowExW(WS_POPUP, WS_EX_LAYERED | WS_EX_TOOLWINDOW)`，不置顶、不穿透。
- 内容为纯黑位图 × alpha，`UpdateLayeredWindow` 提交，DWM 硬件合成；不参与 WPF 布局。
- 圆角：`CreateRoundRectRgn` + `SetWindowRgn` 裁剪窗口形状，半径按目标窗口的 DIP 值换算。
- 位置：`EnsureBehind(h, visibleRect)` 对齐目标可见区域（幂等：几何/圆角/Z 序按最小差异落调用）；目标最小化 / cloak / 不可见时 `HidePlate()`。位图缓存键只有宽高——圆角走 `SetWindowRgn`，改圆角不重建位图；仅移动位置不重绘（`UpdateLayeredWindow` 只在首次显示或尺寸变化时调用）。
- 吞掉 `WM_DPICHANGED`：底板尺寸全部用物理像素直控，窗口跨屏切换时不错位。

## 5. 主窗口：普通矩形不透明（P3 起）

P3 去掉主窗的自绘圆角外形，改为普通矩形不透明窗口（`WindowStyle=None` + `WindowChrome` 仅负责无边框拖动/缩放命中和 Win11 贴靠布局）：

- `WindowChrome` 参数：`CaptionHeight=48`、`ResizeBorderThickness=6`、`GlassFrameThickness=0`、`UseAeroCaptionButtons=False`、`CornerRadius=0`。
- **无分层透明**：不设 `AllowsTransparency`（`WS_EX_LAYERED` 不出现，进程不落软件渲染路径）。
- **无 HRGN 圆角**：删除原 `WindowGeometry` 常量与 `ApplyOuterRegion()`（不再 `CreateRoundRectRgn` + `SetWindowRgn`），也删除 `RootContent.Clip` 的 `RectangleGeometry` 与 `SizeChanged/StateChanged/DpiChanged` 重算；根 `Border` 无 `CornerRadius`。运行时 `GetWindowRgn` 为 `SIMPLEREGION`（WindowChrome 的矩形区域，无圆角；旧版为 `COMPLEXREGION` 圆角区域）。
- **无阴影/渐变/装饰动画**：主题画刷全部 `SolidColorBrush`；删除 `DropShadowEffect`/`BlurEffect`、`LinearGradientBrush`、`Storyboard`（刷新按钮改为文字「刷新/刷新中」，单卡 spinner 删除）；控件模板全部直角、纯色。
- **最大化**：`WM_GETMINMAXINFO` 钩子仍把最大化矩形钳制到显示器工作区，Win10 下不压任务栏。
- 旧配置里的 `CornerOuter/Frame/Clip/Inset`、`CornerTuned`、`DebugCorner` 仍被反序列化器忽略，不影响其它字段；目标窗口的圆角（黑底板 `SetWindowRgn`）不受影响。

## 6. 纯函数 / 副作用边界

**无 Win32 副作用（可在任意线程/单测中调用）**：

- `TargetInfo.Equals / GetHashCode / ToString`：身份判定（进程 + 标题，类名仅双方非空时参与）。
- `Settings.Load` 中的格式迁移：0~255 alpha → 0~100、单窗口字段 → 列表、`GlobalTransparency` / `GlobalCornerRadius` 开关语义、`.exe` 后缀剥离、重复条目去重。旧调参 / 布局字段（`DebugCorner`、`Corner*`、`CornerTuned`、`CardsPerRow`、`GlobalPanelExpanded`）由 `System.Text.Json` 忽略，属兼容输入。`LegacyUnifiedFlag` 是纯 JSON 读取。
- 效果差异计算：`EffectiveAlpha` / `EffectiveCorner`（读配置算值）、`targetAlpha = (100 - bgPct) * 255 / 100`。
- 换行 / 副行 / 徽标 / 占位文案等纯 UI 派生属性（`TargetViewModel` / `MainViewModel.Ui`）。

**有系统副作用（只在 UI 线程或指定线程调用）**：

- `Native` 的全部 P/Invoke；`BlackPlate` 的窗口创建/定位/显隐；`Settings.Save`（临时文件 + `File.Move` 原子替换）；注册表开机自启；托盘；快照 `PrintWindow`。
- WinEvent 回调线程只做句柄过滤（`_boundHandles` 快照，`volatile` 数组），命中后才 `Dispatcher` 投递到 UI 线程；快照在后台线程完成后回投 UI。

## 7. 拾取器

- 全屏覆盖层：四块 scrim 拼出「挖空」目标区域 + 蓝色描边四角标 + 左侧 HUD（与目标重叠时自动换到右侧）。
- 目标判定：`WindowFromPoint` 命中后做合法性校验；命中自身/桌面/任务栏等不可交互窗口时退回 `EnumWindows` Z 序枚举。
- 排除：`Progman`、`WorkerW`、`Shell_TrayWnd`、`Shell_SecondaryTrayWnd`、不可见、最小化、透明覆盖层、自身。
- 取消：`Esc`（隧道阶段 `e.Handled=true`，不泄漏给后台窗口）、鼠标右键、HUD 取消按钮。取消路径只关闭对话框（`DialogResult=false`），不写配置、不绑定、不改任何目标状态。

## 8. 配置存储

- 文件：`Path.GetDirectoryName(Environment.ProcessPath)` + `WindowTinter.settings.json`（exe 同目录）。
- 写入：序列化到 `.tmp` 再 `File.Move(overwrite)`，避免半截文件；失败静默（调试输出）。
- 时机：右侧面板参数改动即时或 200ms 防抖保存（别名 Enter / 失焦即存）；窗口状态在真实退出保存。
- 字段：`Targets`、`BackgroundAlpha`、`CornerRadius`（**全局默认圆角**，与窗口 UI 外形圆角无关）、`Enabled`、`StartWithWindows`、`MinimizeToTray`、`BackdropBlackPlate`、`CheckUpdatesOnStartup`、`LastUpdateCheckUtc`、`SkippedVersion`、`WindowLeft/Top/Width/Height`、`WindowMaximized`；迁移专用的 `TargetProcessName/Title` 仅读不写。旧字段 `CardsPerRow`、`GlobalPanelExpanded`、`Corner*`、`CornerTuned`、`DebugCorner` 不再写出且读时忽略。

## 9. 一屏两区 UI 结构（P2 底座 3）

- 窗口只剩 3 个：`MainWindow`（主窗口）+ `WindowPickerWindow`（全屏拾取层）+ `UpdateDialog`（更新流程）。原 `SettingsDialog` / `AboutDialog` / `RenameDialog` 已收口进主窗口右侧面板，`CardsPanel` 随单列行列表删除。
- `MainWindow.xaml` 只做布局：左侧目标行列表（筛选 / 搜索 / 刷新 / 行模板 / 空态 / 底栏），右侧 288px 常驻属性面板（目标属性：别名就地编辑、压暗、圆角、单卡启停、恢复全局、删除；全局默认；系统开关；关于 / 配置文件夹 / 检查更新 / GitHub / 恢复默认）。
- 目标行模板 `TargetRowTemplate` 与 `RowButton`、`SearchBox`、`ValBox`、`ValText` 统一放 `Themes/Theme.Controls.xaml`；行本质是 `Button`（`Command=SelectCommand`），键盘 Enter/Space 与鼠标点击同路径，MainWindow 代码隐藏不再持有行点击处理器。
- 选中目标的状态变化通过 `SelectedTarget` 变更通知驱动右侧嵌套绑定（`SelectedTarget.IsEnabled` / `SelectedTarget.FollowStateText`）；别名编辑在切换行 / 收起 / 关窗前由窗口级 `PreviewMouseLeftButtonDown` / `PreviewKeyDown` / `OnClosing` 提交。

## 10. 列表虚拟化与按需缩略图（P3）

- **虚拟化**：目标列表是 `ItemsControl` + 自定义 `ControlTemplate`（`ScrollViewer` 用 `DarkScrollViewer` 模板 + `CanContentScroll=True`，内容为 `ItemsPresenter`），`ItemsPanel=VirtualizingStackPanel`、`VirtualizingPanel.IsVirtualizing=True`、`VirtualizationMode=Recycling`、`ScrollUnit=Pixel`。不能把 `ItemsControl` 放进外部 `ScrollViewer`（视口高度变无限 → 虚拟化静默失效，只物化可视行 + 缓存区）；行模板不持有实例状态，容器回收安全。
- **按需缩略图**：`MainViewModel._uiActive` 由 `MainWindow` 在 `IsVisibleChanged/StateChanged` 同步（`SetUiActive`，可见且非最小化才为 true）。静默启动 `/startup`、收托盘、最小化时不抓快照；重新可见时只为 `HasShot=false` 的卡片补抓（已有图不重复抓）。手动「刷新」不受限。
- **抓图尺寸 = 显示尺寸**：`SnapshotRequest(64×36)`，与行内缩略图框一致，不再先抓 100×48 再缩放显示。
- **PublishReadyToRun**：维持不启用（实测无启动收益、体积 +244 KB，见 `PERFORMANCE.md` §7）。
- 死代码清理：`TargetViewModel.SetShot(DrawingBitmap)` / `ShotVisible` / `AliasVisible` / `SetRefreshing` / `SetAnimationsEnabled`，`MainViewModel.StatusText` / `StatusColor` / `BadgeText` 与动画开关。
