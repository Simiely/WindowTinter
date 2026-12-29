# 性能基线

> 对应版本：7.2.0（§1–§5 空闲基线）、7.3.1（§6 启动时间）。**注意：这是「当前机器上的运行实例」实测，不是隔离干净环境的复测**。仓库中没有更早的性能基线数据可复测（`docs/history/winforms-notes-v1-v3.9.md` 只有定性经验，没有数字）。

## 1. 本次实测（2026-11-06）

测试对象：正在运行的 `WindowTinter.exe`（7.2.0，单文件框架依赖发布，799,510 字节）。

测试方法：`Get-Process` 读取 `TotalProcessorTime`，间隔 10 秒前后各采样一次；内存取 `WorkingSet64` / `PrivateMemorySize64`；`Threads.Count`。

| 指标 | 数值 | 说明 |
|---|---|---|
| CPU（单核百分比） | **0.16%** | 10 秒窗口内 CPU 时间增量 ÷ 10s ÷ 1 核 |
| CPU（整机百分比） | **0.01%** | 28 个逻辑处理器 |
| 进程累计 CPU 时间 | 1.62 s | 自本次启动以来 |
| 工作集（Working Set） | **134.2 MB** | WPF 应用常驻 |
| 私有内存（Private） | **109.1 MB** | |
| 线程数 | 26 | |
| 句柄数 | 1,302 | `Process.HandleCount` |

## 2. 测试条件（必须连同数字一起引用）

- 操作系统：Microsoft Windows 11 IoT 企业版 LTSC
- 逻辑处理器：28
- 显示缩放：96 DPI（100%）
- 目标列表：**空**（`Targets: []`，没有任何被压暗窗口，底板未创建）
- 主窗口处于正常使用状态；桌面有其它应用程序在运行（**非干净环境**）
- 采样窗口：10 秒，单次采样；未做多次取均值
- 版本：7.2.0（`FileVersion 7.2.0.0`）

**结论**：空闲（无目标）时 CPU 占用可忽略（<0.2% 单核）；内存约 134 MB 工作集，属于 WPF + .NET 10 的常态水平。

## 3. 未测量的场景（不要引用上面的数字去推断）

- 绑定 1 个 / 3 个 / 10 个目标时的 CPU 与内存
- 拖动滑块、频繁刷新快照、目标窗口快速移动时的峰值 CPU
- 最小化/还原、切换虚拟桌面（cloak）时的瞬时开销
- 24 小时以上驻留的内存增长（是否有泄漏）
- 快照线程（`PrintWindow`）的单次耗时
- WinEvent 回调频率（桌面级 `LOCATIONCHANGE` 被句柄过滤前的事件量）

## 4. 已知的性能相关设计（代码事实）

- WinEvent 回调线程先按**已绑定句柄**过滤（`_boundHandles` 数组），不把全桌面事件投递到 UI 线程。
- `ApplyEntryEffect` 用 `LastAlpha` 差异计算，alpha 不变不调系统 API。
- 底板位置在 500ms 轮询 + WinEvent 驱动下更新，不是逐帧跟随。
- 快照改为手动/首次抓取，不再 3 秒定时抓图；同一目标已有 `PrintWindow` 在跑时不重复排队。
- 设置保存有 200ms 防抖（滑块拖动）。
- 跨进程 `SetWindowPos(SWP_FRAMECHANGED)` 会阻塞调用线程，代码里用 `RedrawWindow` 异步替代（见 `AGENTS.md`）。

## 5. 复测方法（供后续补充数据）

```powershell
$p = Get-Process WindowTinter
$c0 = $p.TotalProcessorTime.TotalMilliseconds
Start-Sleep -Seconds 10
$p.Refresh()
$c1 = $p.TotalProcessorTime.TotalMilliseconds
"单核 CPU% = " + [math]::Round(($c1-$c0)/1000/10*100,2)
"工作集 MB = " + [math]::Round($p.WorkingSet64/1MB,1)
```

复测时请记录：OS 版本、逻辑处理器数、显示缩放、绑定的目标数量与类型、是否有其它负载、采样时长。只有条件一致的数字才能对比。

## 6. 启动时间实测（2026-11-15，v7.3.1）

测试对象：`WindowTinter.exe` 7.3.1，单文件框架依赖发布，796,830 字节；每次启动前均为**热文件缓存**（连续重复启动），且保证没有其它实例占用单实例 Mutex。

测试方法：C# 计时器在 `Process.Start` 前启动，每 3–5ms 轮询 `EnumWindows`：
- 托盘就绪 = 进程出现 `WPFTaskbarIcon_*` 窗口类（`TaskbarIcon` 已创建）
- 主窗口可见 = 进程出现可见的 `HwndWrapper[WindowTinter*` 顶层窗口
- 压暗生效 = 进程出现可见的 `WindowTinter.BlackPlate` 底板窗口（需目标窗口存在）
- UI 输入空闲 = `Process.WaitForInputIdle(5000)` 返回

| 场景 | 指标 | 中位数 | 范围 | 样本 |
|---|---|---|---|---|
| 静默启动 `/startup`，无目标 | 托盘就绪 | **306 ms** | 290–312 ms | 10 |
| 静默启动 `/startup`，1 个目标（记事本） | 压暗生效（底板可见） | **320 ms** | 317–340 ms | 3 |
| 静默启动 `/startup`，1 个目标（记事本） | 托盘就绪 | **351 ms** | 348–372 ms | 3 |
| 正常启动，显示主窗口 | 主窗口可见 | **392 ms** | 389–404 ms | 5 |
| 正常启动，显示主窗口 | UI 输入空闲 | **418 ms** | 416–433 ms | 5 |
| 对照：7.2.0 正常启动 | 主窗口可见 | 403 ms | 391–405 ms | 5 |
| 新拷贝首次运行（近似冷启动） | 主窗口可见 | 439 ms | 单次 | 1 |

启动时资源（静默 / 正常）：

| 指标 | 静默启动 | 正常启动（窗口可见） |
|---|---|---|
| 启动累计 CPU 时间 | 312 ms（中位数） | 484 ms（中位数） |
| 工作集 | 72 MB | 126 MB |

> CPU 时间大于墙钟时间是因为 JIT / GC / 渲染线程并行，属于正常现象。

**测试条件**：

- Windows 11 IoT 企业版 LTSC 24H2（26100），Intel i7-14700F（20C/28T），64 GB 内存，96 DPI（100%）
- 文件缓存已热（非重启后的首次运行）；桌面有其它应用程序在运行（**非干净环境**）
- 计时包含 .NET 主机启动，不含用户双击/资源管理器启动的点击延迟

**结论**：静默启动约 0.3 s 托盘就绪、1 个目标时约 0.32 s 压暗生效；正常启动约 0.39 s 窗口可见、0.42 s UI 空闲。单文件发布与多文件构建（热缓存约 392 ms）没有可测差异。7.3.1 与 7.2.0 的启动差异在噪声范围内。

**未测量 / 不要据此推断**：

- 严格冷启动（需要清空系统文件缓存 / standby list，本机未安装相应工具，未执行）
- 开机登录瞬间与其它自启项、杀毒软件扫描并发时的启动耗时
- 机械硬盘、USB 便携盘、网络盘上的启动耗时

## 7. WinEvent 刷新节流（2026-12-14，v7.5.3）

### 改了什么

`MainViewModel.QueueTargetRefresh` 从「同一 hwnd 每轮 Dispatcher 至多一次冲刷」改为 `DispatcherTimer(16 ms, Background)` 时间窗节流：窗口内事件合并，窗口结束统一冲刷，上限约 62 次/秒；跟随延迟增量 0–16 ms（产品已确认可接受）。

### 为什么改

先测旧实现：`WINEVENT_OUTOFCONTEXT` 钩子回调在本进程 UI 线程投递，每条事件之后 Background 冲刷都会立刻执行完（一次 `RefreshNow` 约 0.3–0.4 ms），**下一个事件到达前没有可合并的窗口**。实测 60 次/秒与 900 次/秒两档，冲刷次数都等于事件数（合并率仅 0.6%），即 7.5.1 的合并等于没做。

### 实测（同窗交替 A/B，两轮独立复测）

单目标（微信主窗），用 `SetWindowPos(SWP_NOSIZE|NOZORDER|NOACTIVATE)` 驱动往返，`nomerge`（旧行为）与 `coalesce`（16 ms 节流）交替跑；测试机整机负载 11–40%（`vmware-vmx` 常驻），因此只用**每事件 CPU**比较。

| 速率 | 模式 | 每事件 CPU（中位） | 冲刷/事件 |
|---|---|---|---|
| 900 次/秒 | nomerge | 0.583 ms / 0.665 ms（两轮） | 0.95–0.99 |
| 900 次/秒 | coalesce | **0.158 ms / 0.138 ms** | 0.030–0.040 |
| 60 次/秒 | nomerge | 0.962 / 0.864 ms | 1.000 |
| 60 次/秒 | coalesce | 0.673 / 0.683 ms | 0.628–0.634 |

**结论**：密集事件（高频拖动/缩放）下每事件 CPU 降 73%（首轮）与 79%（复测），两轮区间不重叠；真实拖动频率下冲刷稳定降到 0.63×（省 37% 刷新），但 CPU 效应量小于当前负载噪声，**不断言省 CPU**。

**未测量**：连续拖动时的视觉跟随延迟（只能体感）；多目标同时拖动；真正空闲机器上的复测。

- 125% / 150% / 200% 高 DPI、混合 DPI 多屏下的首帧渲染时间
- 首帧真正呈现时间（只测到 `IsWindowVisible` 与 `WaitForInputIdle`，不是 DWM 上屏时间）


## 7. v7.5.0 补测（2026-12-14）

**A. 空闲 CPU / 内存（真实配置：5 个目标，其中 2 个进程在运行）**

- 版本 7.5.0（`net10.0-windows`，单文件框架依赖，821,643 字节），静默启动 `/startup`
- 方法：`Get-Process` 读 `TotalProcessorTime`，启动后先让首轮绑定/快照落定，再取 120 秒窗口
- 结果：**CPU 0.143%（单核，120 秒窗口）**、工作集 102 MB、15 线程、439 句柄
- 同机 7.4.0 同类条件测得 0.195%（60 秒窗口）；两者差距在窗口长度与噪声范围内，**不能据此断言版本间有性能改善**

**B. 启动（热缓存，`/startup`，n=7，计时到 `Diag` 写入 `startup:` 日志行）**

| 构建 | 中位数 | 范围 | 单文件体积 |
|---|---|---|---|
| net6.0（7.4.0） | 138 ms | 136–184 ms | 808 KB |
| net10.0（7.5.0） | 138 ms | 138–405 ms | 822 KB |
| net10.0 + ReadyToRun | 152 ms | 137–3033 ms | 1066 KB |

- 结论：**.NET 10 与 .NET 6 启动持平；ReadyToRun 无收益且体积 +244 KB，故未启用**
- 方法局限：计时点是日志落盘（含主机启动，不含 DWM 上屏）；`Start-Process` 有毫秒级抖动；首次运行样本受冷缓存影响

## 8. P1 底座 1+2（2026-12-29，基于 v7.5.5）

改动：① 效果应用改为单一 `TargetState` + `Sync` 差异落地（`EffectApplier`），底板 `EnsureBehind` 只在几何变化时 `SetWindowPos`、Z 序用 `GetWindow(plate, GW_HWNDPREV)==target` 校验，仅移动不 ULW，位图缓存键去掉圆角；② 全部目标共享一个 500ms `DispatcherTicker`，静止可见态每 tick 只查 `DWMWA_CLOAKED`，隐藏/最小化只查可见性，`Refresh` 恢复变更守卫；全部已绑定时 autoBind 不扫描。新增 `Win32Diag` 计数，每 60 秒在 `WindowTinter.log` 写一行 `win32:` 累计值。

测试条件：4070S-vm（VMware，Win11 IoT LTSC 26100，8 逻辑 CPU，12 GB，96 DPI，1920×1080）；VM 内有 Docker/Trae/Doubao 等常驻负载，CPU 噪声见下；目标为 5 个 WinForms 固定窗（480×320）。

**Win32 调用计数（确定性，相邻两行 `win32:` 求差，60 秒窗口）**

| 场景 | 旧（v7.5.5） | 新（P1） | 变化 |
|---|---|---|---|
| idle 5 目标，每目标每秒 | **14.00 次**（iswin/cloak/vis/iconic/rect/vrect 各 1 + swp_plate 1，×2Hz） | **2.05 次**（仅 cloak 2Hz） | −85% |
| idle 5 目标，`SetWindowPos` | 10.0 次/秒（几何未变也落） | **0** | 归零 |
| 单目标连续移动，Win32 合计 | 417.8 次/秒（刷新 31.0/s，每次 ULW+6 GDI） | 140.3 次/秒（刷新 20.1/s，ULW/GDI=0） | 每刷新 13.5→7.0 次（−48%）；总速率受移动频率影响不可直接比 |
| 0 目标 idle，autoBind 扫描 | 11 次 / 105 秒 | **0** | 不扫描 |

**CPU（同窗交替 A/B）**

- 5 目标 idle 90 秒窗口，3 轮：旧 `0.503 / 0.712 / 0.799%` 单核（中位 0.712），新 `0.469 / 0.503 / 0.833%`（中位 0.503）。两组区间重叠（VM 负载噪声），**不断言 idle CPU 百分比下降**，以调用计数为准。
- 单目标 30 次/秒移动，每移动 CPU 2 轮：旧 `1.233 / 1.107 ms`（中位 1.17），新 `0.908 / 0.981 ms`（中位 0.945），新组全部低于旧组，约 **−19%**。
- 0 目标 idle 单次 90 秒：旧 0.191%，新 0.278%（噪声范围内；该场景无目标轮询，仅剩 WPF 基础开销与心跳）。

**内存 / 启动 / 行为**（与旧版同窗交替，n=1 或 n=7）

- 5 目标 idle：WS 82.87–83.05 → 82.49–82.81 MB；Priv 26.05–26.24 → 25.95–26.45 MB；线程 14；GDI 18；USER 22（无回归）。
- 启动 n=7：静默托盘中位 387.6 → 384.0 ms；正常主窗 594.1 → 593.7 ms（无回退）。
- 行为走查 16 项全过：Z 序紧邻（含前台切换）、alpha=127、隐藏/显示、最小化/还原、移动跟随（plate 与 DWM 扩展框架边界逐像素一致）、目标销毁板消失、目标重启 22 秒内自动重绑。
- 单测 56 → 66（`TargetStateTests` 10 例）；Release 0 警告。
- 未测：虚拟桌面 cloak 实机切换、高 DPI、24h soak（本 VM 无多桌面交互条件）。

## 9. P2 底座 3：UI 一屏两区收口（结构指标与短验证）

> 用户指示：小体量 UI 改动不跑长时间测试。本节只记录结构性指标与短验证，不做 CPU/内存长时 A/B（P1 的性能结论仍然有效，P2 未改效果/渲染/定时链路）。

| 指标 | 收口前（HEAD 110b8a2） | 收口后 | 说明 |
|---|---|---|---|
| `Window` 类窗口 | 6 | 3 | 删除 `SettingsDialog`、`AboutDialog`、`RenameDialog`（+`CardsPanel`），保留 `MainWindow`/`WindowPickerWindow`/`UpdateDialog` |
| `MainWindow.xaml` 行数 | 834（非空 788） | 380（非空 361） | 行模板/控件样式移入 `Theme.Controls.xaml`，只保留两区布局 |
| 未引用 `x:Key`（死样式/画刷） | 14（样式 1 + 画刷 13） | 0 / 0 | 删 `BtnIcon`、`BtnIconAccent`、`CheckBox`；画刷 57→40 key（删 17 个，含删窗后失效的 4 个） |
| `Theme.Controls.xaml` 样式 / ControlTemplate | 27 / 44 | 35 / 42 | 迁入 `SearchBox`/`ValBox`/`ValText`/`RowButton` + 行模板；`TargetRowTemplate` 的旧内联 caret 模板删除 |
| `Settings` 序列化属性 | 25 | 17 | 移除 `CardsPerRow`、`GlobalPanelExpanded`、`CornerOuter/Frame/Clip/Inset`、`CornerTuned`、`DebugCorner`；旧 json 字段忽略，`SettingsMigrationTests` 守门 |
| 视图文件 | 9 个（含 xaml/cs） | 删 7 个文件 | SettingsDialog/RenameDialog/AboutDialog 各 2 + CardsPanel.cs |

短验证（Release，`dotnet 10.0.405`）：

- 构建：`dotnet build WindowTinter.Wpf -c Release` 0 警告 0 错误。
- 单测：65 通过（0 失败，2s）。
- 行为回归：`wt_p1.py behavior` 16/16 通过（Z 序紧邻、alpha=127、隐藏/显示、最小化/还原、移动跟随 1px 对齐、前台切换、目标销毁、22s 自动重绑）。
- 界面交互冒烟（真机发布 exe，1920×1080@96DPI）：选中第一行 → 右侧显示别名/压暗 50%/圆角 14/单卡启用开/跟随全局文案；内联改名 `TestAlias` → `settings.json` 写盘且行副行同步；拖单卡压暗到 96% → `IsCustomized=true`、行徽标「已自定义」、出现「恢复全局/全部恢复跟随全局」；点恢复全局 → `IsCustomized=false`；点单卡开关关/开 → `Enabled=false/true`，行灰罩 +「已停用」徽标 + 底栏「1 / 2 目标生效 · 1 已停用」。
- 落盘字段实测：`settings.json` 仅 17 个字段（无 `Corner*`/`CardsPerRow`/`GlobalPanelExpanded`/`DebugCorner`）。

## 10. P3：深色极简 UI 与资源占用（2026-12-29，基于 debdc93）

### 10.1 调研与证据等级

| 结论 | 证据等级 | 来源 / 事实 |
|---|---|---|
| ListBox/ListView 默认启用 UI 虚拟化；ItemsControl 需 ItemsPanel 为 `VirtualizingStackPanel` + `IsVirtualizing=True`，`CanContentScroll=False` 会静默失效；容器回收用 `VirtualizationMode=Recycling` | A1（一手文档）+ B（本机实测） | Microsoft Learn《Optimizing performance: Controls》/《优化控件性能》；本仓库旧结构 `ScrollViewer > ItemsControl` 默认 `StackPanel` → 40 目标实测 40 行全物化 |
| `BitmapEffect` 已废弃且强制软件渲染；`Effect`（`DropShadowEffect`/`BlurEffect`）为 GPU 着色器，但增加离屏渲染通道，动画其属性时开销放大 | A1（一手文档）+ A2（代码事实） | Microsoft Learn《Bitmap Effects Overview》《What's New for Performance in WPF in .NET 3.5 SP1》；旧模板含 3 处 `DropShadowEffect` + 1 处滑块 `BlurEffect` + 2 处 `Storyboard` 循环旋转 |
| `WindowChrome.CornerRadius` 仅在 `GlassFrameThickness=0` 时生效（即走 HRGN 圆角区域路径） | A1（一手文档）+ A2 | Microsoft Learn《WindowChrome.CornerRadius Property》；旧版自建 `CreateRoundRectRgn` + `SetWindowRgn` + `RectangleGeometry` 裁切，运行时 `GetWindowRgn` = `COMPLEXREGION` |
| PublishReadyToRun 在 WPF/.NET 10 无启动收益且体积 +244 KB | B（本仓库实测，§7） | 维持不启用 |

### 10.2 结构指标（改动前 HEAD debdc93 → 改动后）

| 指标 | 改动前 | 改动后 | 说明 |
|---|---|---|---|
| `Theme.Controls.xaml` ControlTemplate 数 | 25 | **20** | `BtnSmall`/`LinkButtonDanger`/`TrayMenuItemDanger` 改为 `BasedOn` 合并；`BtnCaptionClose` 并入 `BtnCaption` |
| `DropShadowEffect` / `BlurEffect` / `Storyboard` | 4 / 1 / 2 | **0 / 0 / 0** | 含 `WindowPickerWindow` HUD 的阴影；刷新按钮改为文字「刷新/刷新中」，单卡 spinner 删除 |
| `LinearGradientBrush` | 4 | **0** | 标题栏/底栏改纯色 |
| `CornerRadius`（Controls / MainWindow / Picker / UpdateDialog） | 27 / 6 / 8 / 1 | **0 / 0 / 0 / 0** | 全部直角；`Ellipse` 9→0 |
| `MainWindow.xaml` 行数 | 380 | 368 | 列表改为 `ItemsControl` 自定义模板内嵌 `ScrollViewer + ItemsPresenter + VirtualizingStackPanel` |
| 主窗运行时区域 / 分层样式 | `COMPLEXREGION` / 非 layered | **`SIMPLEREGION`（矩形）/ 非 layered** | `WS_EX_LAYERED` 始终未设置 |
| 死代码 | `TargetViewModel.SetShot(DrawingBitmap)`/`ShotVisible`/`AliasVisible`/`SetRefreshing`/`SetAnimationsEnabled`；`MainViewModel.StatusText`/`StatusColor`/`BadgeText` | 删除 | 同步删除 `MainWindow` 裁切/HRGN/动画同步逻辑（`WindowGeometry`、`ApplyOuterRegion`、`UpdateFrameClip`） |
| 缩略图抓取尺寸 | 100×48（显示 64×36 再缩放） | **64×36**（=显示尺寸） | 按需：`_uiActive` 门控，隐藏/最小化不抓，重新可见补抓 `HasShot=false` |

### 10.3 同口径 A/B（交替运行，4070S-vm，Windows 11 IoT LTSC，8 vCPU，12 GB，96 DPI，1920×1080）

测试条件：目标为 5 个 WinForms 固定窗（480×320，位于主窗右侧）；`wt_p3.py` 采样（`GetProcessTimes` CPU、`GetProcessMemoryInfo` WS/Priv、`GetGuiResources` GDI/USER、句柄/线程、`GetWindowRgn`、UIA 树）；VM 内有 Docker/Trae/Doubao 等常驻负载；**按用户指示不跑长测**，每组 n=2–3 轮交替，取中位数。

**A. 主窗可见 + 5 目标（n=3 轮交替，每轮 settle 8s + 采样 12s）**

| 指标 | 旧（debdc93） | 新（P3） | 变化 |
|---|---|---|---|
| 工作集 WS | 136.54 MB（135.40–137.01） | **128.95 MB**（128.57–129.84） | −7.6 MB（−5.6%） |
| 私有内存 Priv | 63.89 MB（63.81–64.25） | **57.85 MB**（57.30–58.60） | −6.0 MB（−9.5%） |
| 空闲 CPU（单核 %，含目标轮询） | 3.255%（2.474 / 3.255 / 3.776） | **0.652%**（1.823 / 0.652 / 0.520） | 中位数 −80%；两轮区间不重叠（旧最低 2.474 > 新最高 1.823） |
| GDI / USER / 句柄 / 线程 | 43 / 49 / 586 / 33 | 42 / 48 / 583 / 33 | 各 −1 / −1 / −3 / 0 |
| 主窗区域 | `COMPLEXREGION` | `SIMPLEREGION` | 圆角 HRGN 已去掉 |

> 两帧差分（间隔 0.45s）新旧均为 0 像素变化 → 旧版可见态并非装饰动画在跑；空闲 CPU 差异的根因未逐项拆解（候选：圆角 HRGN 窗口区域与主题/行模板 Effect 在可见窗上的合成开销），只记录实测差异，不断言单一原因。

**B. 静默启动 `/startup` + 5 目标（主窗隐藏；n=3 轮交替，settle 8s + 采样 12s）**

| 指标 | 旧（debdc93） | 新（P3） | 变化 |
|---|---|---|---|
| 工作集 WS | 83.94 MB（83.86–84.10） | **81.87 MB**（81.86–81.91） | −2.1 MB（−2.5%） |
| 私有内存 Priv | 27.58 MB（27.44–27.68） | **26.67 MB**（26.66–26.77） | −0.9 MB（−3.3%） |
| 线程 / 句柄 / GDI / USER | 16 / 407 / 18 / 22 | **11 / 384 / 17 / 20** | −5 / −23 / −1 / −2 |
| 空闲 CPU（单核 %） | 1.042%（1.172 / 0.651 / 1.042） | 0.651%（0.651 / 0.521 / 0.652） | 中位数下降但区间相接（旧最低 = 新最高），受噪声影响，不单独断言 |

> 差异来源（代码事实）：旧版 `/startup` 在 `BindTarget` 时对每个目标立即 `PrintWindow` 抓图并保留缩略图位图与抓图工作线程；新版按需抓图，隐藏态零抓图（重新显示主窗时补抓 `HasShot=false`）。

**C. 40 目标列表虚拟化（5 实 + 35 不存在；主窗可见；n=2 轮交替）**

| 指标 | 旧（debdc93） | 新（P3） | 变化 |
|---|---|---|---|
| UIA 树节点总数（已物化视觉树代理） | 304 | **119** | −185（−61%） |
| 行容器（DataItem）/ 缩略图 Image / Button | 40 / 40 / 62 | **10 / 10 / 30** | 只物化可视 10 行（视口 ~8 行 + 缓存） |
| 工作集 WS / 私有 Priv | 148.24 / 74.04 MB | **142.07 / 70.21 MB** | −6.2 MB（−4.2%）/ −3.8 MB（−5.2%） |
| 空闲 CPU（单核 %） | 0.625%（0.938 / 0.313） | 1.094%（0.938 / 1.250） | 2 轮噪声大（autoBind 扫描周期与 VM 负载），不据此下结论 |

**D. 启动耗时（0 目标，热缓存，n=7 × 2 轮交替；计时到托盘 `TaskbarIcon` / 可见主窗 / `WaitForInputIdle`）**

| 场景 | 指标 | 旧（debdc93） | 新（P3） |
|---|---|---|---|
| 静默 `/startup` | 托盘就绪 | 396.2 / 369.0 ms | 369.7 / 378.0 ms |
| 正常启动 | 主窗可见 | 594.2 / 597.9 ms | 689.3 / 565.9 ms |
| 正常启动 | UI 空闲 | 710.0 / 720.1 ms | 789.9 / 682.6 ms |

> 正常启动 4 组区间重叠（新 r0 受 VM 负载抖动偏高、r1 反向偏低），**结论：启动无显著回退**；静默启动差异在噪声范围内。ReadyToRun 沿用 §7 结论（不启用）。

### 10.4 回归（Release，`dotnet 10.0.405`）

- 构建：`dotnet build WindowTinter.Wpf -c Release` 0 警告 0 错误；单测 65/65 通过（`SettingsMigrationTests` 等旧配置兼容守门保持通过）。
- 行为回归：`wt_p1.py behavior` 16/16 通过（Z 序紧邻、alpha=127、隐藏/显示、最小化/还原、移动跟随、前台切换、目标销毁、22s 自动重绑）。
- 界面交互冒烟（最终发布 exe）：选中/别名落盘/滑块自定义→恢复全局/单卡停用→启用全部通过；拾取器 HUD（无圆角阴影）命中目标并绑定成功、行缩略图出现。
- 仓库检查 `check_repo.py` PASS；死样式审计仅剩 3 个文件内自引用 key（`ScrollThumb`/`FocusRingInner`/`RowButton`）。
- 未测：高 DPI、24h soak（用户明确不跑长测）、真实干净桌面环境、旧版可见态空闲 CPU 差异的逐项拆解。
