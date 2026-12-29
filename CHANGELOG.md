# CHANGELOG.md · 版本记录

> 按版本从新到旧。开发入口见 [DEVELOPMENT.md](DEVELOPMENT.md)；更早的问题记录见 [docs/history/](docs/history/README.md)。
> 版本号说明：WPF 重写阶段内部曾以「v11」指代；自 7.2.0 起统一使用 csproj 里的语义化版本。

## v7.6.0 — 2026-12-29（WPF 优化与重构：P2–P4 + R1）

本版本汇总 4070S 优化与重构四阶段：UI 一屏两区收口（P2 底座 3）、深色极简 UI 与资源占用优化（P3）、高 DPI 100–175% 实测修复与路由只读审计（P4）、Fowler R1 低风险重构（R1）；最终门禁：构建 0 警告、单测 89/89、`behavior` 16/16、UI + 拾取器冒烟、`check_repo.py` PASS。

> R1 基线 `12a5a9b`（P4）；4 项独立 commit（Two Hats，纯 Extract/Move，行为不变，不引框架/不新增无关抽象）；每项门禁：构建 0 警告（`-p:TreatWarningsAsErrors=true`）、单测全过（82→89）、`behavior` 16/16、UI + 拾取器冒烟、`check_repo.py` PASS；按用户指示不跑长测；实机 4070S-vm（Win11 IoT LTSC 24H2 / 1920×1080 / 100%）。

#### 重构项（每项单独 commit）
- **R1-1 落盘入口收敛**（`31ae100`）：立即写盘 10 处 + 防抖 tick 统一走 `SaveSettings()`（`MainViewModel.Commands.cs` 为唯一 `_settings.Save()` 调用点）；4 处滑块手工 `Stop/Start` 抽为 `SaveSettingsDebounced()`。现场核对：立即写盘与 200ms 防抖语义有意不同（`Shutdown()` 先停计时器再落盘、强杀依赖立即写盘），**未把立即保存改成防抖**，只收敛入口、各调用点语义不变
- **R1-2 hwnd 查找收敛**（`4d70e83`）：新增 `MainViewModel.FindEntryByHwnd`，替换 `MainViewModel.Events.cs` 4 处线性查找（最小化/销毁/冲刷刷新/冲刷快照）
- **R1-3 最小化抑制判断收敛**（`1eee4c7`）：250ms 窗口与有效抑制判断移到 `TargetState.MinimizeSuppressionWindowMs` / `IsMinimizeSuppressionActive`（唯一判断点，`EffectApplier` 与 `TargetState.Compute` 共用）；`TargetEntry` 以 `Begin/End/ResolveMinimizeSuppression` 封装置位/清零/过期清位（字段私有）；`TargetState.Compute` 签名不变（P1 语义不变）；`TargetStateTests` 新增 7 组（249/250/251 边界、目标不可见不按时间解除等）
- **R1-4 卡片属性通知 helper**（`2fa1b3e`）：`TargetViewModel` 新增 `RaiseProperties(string[])`，`RefreshCardVisuals`（15 项）/ `RefreshMeta`（7 项）/ `SetShotFailed`（2 项）改用集中清单，通知集合与原实现一致

#### 文档
- 更新 `docs/ROUTING_AUDIT.md`（B2/S1/S2 标为已完成；新增 §6：R1 落地记录、跳过项与未验证项）

#### 跳过 / 未做 / 未验证
- 跳过项：无（4 项现场核对均存在且收益成立）；R2（`SettingsStore` / `WindowPlacement`）按要求暂不做
- 未验证项：混合 DPI 多屏 / 200% 缩放 / Win10（沿用 P4 边界；本次为行为等价重构）。UI 冒烟曾因桌面其他窗口（豆包「快捷启动」）覆盖右侧面板导致点击落空，重跑后全步骤符合预期

### P4 · 高 DPI 实测修复与路由审计

> 构建 0 警告（`-p:TreatWarningsAsErrors=true`）；单测 82/82（新增 17 例）；`behavior` 16/16；UI 交互冒烟 + 拾取器冒烟通过；`check_repo.py` PASS。实机环境 4070S-vm（Win11 IoT LTSC 24H2 / 1920×1080 / 任务栏在左 77px / VMware SVGA 3D），按用户指示不跑长测；原始记录在 `wt_p4/results.jsonl`（测试机临时目录，不入库）。

#### 高 DPI / 特殊窗口实测（新增覆盖）
- **实时切换缩放实测 100/125/150/175%**（`DisplayConfigSetDeviceInfo` + `DISPLAYCONFIG_SOURCE_DPI_SCALE_SET`，无需注销）：主窗 DPI=96/120/144/168 且按 DPI 缩放、底板与目标 DWM 可见边界逐像素对齐、`PerMonitorV2` 生效、拾取器全屏覆盖（0,0,1920,1080）且高亮框中心偏差 ≤2px、最大化可见区恒等于工作区、快照/整窗压暗正常。200% 本机不可达（`maxScaleRel=3`）。
- **特殊窗口**：负坐标（-213,-120）与右下越界目标底板对齐；无边框全屏目标；虚拟桌面 cloak（`Win+Ctrl+D` → `DWMWA_CLOAKED=2` 时底板隐藏、alpha 保持 127 → `Win+Ctrl+F4` 恢复对齐）；目标销毁后 1.5s 内自动重绑；DPI 不感知目标（系统虚拟化）对齐；高 DPI 下保存的 780×700 DIP 恢复。

#### 修复
- **底板圆角按显示器 DPI 换算**：`EffectMath.CornerRadiusToDevicePixels`（`ceil(R*dpi/96)`，dpi=0 回退 96）+ `BlackPlate.ApplyWindowRegion` 用 `GetDpiForWindow(底板窗口)` 下发物理像素（原来把 DIP 值直接当物理像素，各档恒 14px；修复后 96/120/144/168 DPI 实测设备圆角 14/18/20-21/24-25）
- **主窗高 DPI 钳进工作区**：`MainWindow.RestoreWindowState` 新增 `WorkAreaDip()` + 纯函数 `ClampWindowBounds`（尺寸在 `[MinWidth/MinHeight, 虚拟屏 DIP]`；有保存位置钳进虚拟屏保留多屏位置；无保存位置在主屏工作区居中）。修复 175% 默认启动 `top=-73`（标题栏按钮出屏）与 150%/175% 恢复 780×700 底部溢出 30/98px；100/125/150% 默认位置不变
- **最大化钳制改用 `GetSystemMetricsForDpi(…, GetDpiForWindow(hwnd))`**（`MainWindow.OnWindowMessage`、`Native.GetSystemMetricsForDpi`）：与实测最大化边框（8/9/11/12px）一致（`GetSystemMetrics` 在 PMv2 下恒返回 8px 档）
- **回归测试**：`EffectMathTests` 新增圆角 DIP→物理像素 10 组；新增 `WindowPlacementTests` 7 组（100% 居中不变、175% 默认钳制、150%/175% 恢复钳制、副屏负坐标保留、越界钳回、小于最小窗尺寸不抛异常）

#### 文档与审计
- 新增 `docs/ROUTING_AUDIT.md`：事件链路（WinEvent→16ms 合并→TargetTracker→TargetState/EffectApplier）与命令链路（UI 输入→命令→MainViewModel→Settings）的职责边界、重复逻辑/耦合点、风险清单与「不做模块化重构」结论（附可选小步 S1–S4）
- 更新 `docs/LIMITATIONS.md` §3（高 DPI 单屏已测范围；200% 不可达；混合 DPI 多屏/跨屏拖动仍未实测及原因）、`docs/VERIFICATION.md` §9（高 DPI 实测方法：探针自身 PMv2 防混坐标、缩放切换、圆角探针、高亮描边检测、最大化 rgn 盒、cloak、恢复校验）、`docs/DECISIONS.md` §10（圆角 DIP 语义、窗口钳制、ForDpi、不模块化、单屏边界）

### P3 · 深色极简 UI 与资源占用

> 构建 0 警告；单测 65/65；`behavior` 16/16；UI 交互冒烟（含拾取器）通过；`check_repo.py` PASS。按用户指示不跑长测，同口径交替 A/B（n=2–3 轮）见 `docs/PERFORMANCE.md` §10。

#### 深色极简（仅深色、普通矩形不透明）
- **主窗改普通矩形不透明窗口**：`WindowChrome.CornerRadius=0`；删除 `WindowGeometry`、`ApplyOuterRegion()`（`CreateRoundRectRgn` + `SetWindowRgn`）与 `RootContent.Clip` 裁切及其 `SizeChanged/StateChanged/DpiChanged` 重建；运行时窗口区域 `COMPLEXREGION` → `SIMPLEREGION`（矩形），不设 `AllowsTransparency`（非 layered）
- **去圆角 / 阴影 / 渐变 / 装饰动画**：全部主题画刷改 `SolidColorBrush`（删除 4 个 `LinearGradientBrush`）；删除 4 处 `DropShadowEffect`、1 处 `BlurEffect`、2 处 `Storyboard` 循环旋转（刷新按钮为文字「刷新/刷新中」，单卡 spinner 删除）；控件/行模板/拾取器 HUD/更新对话框全部直角纯色（`CornerRadius` 27/6/8/1→0，`Ellipse` 9→0）
- **控件最简模板**：`BtnSmall`/`LinkButtonDanger`/`TrayMenuItemDanger` 合并为 `BasedOn`，`BtnCaptionClose` 并入 `BtnCaption`（ControlTemplate 25→20）；空状态插画删除；搜索框占位文案原 DataTrigger 失效问题修复（绑定 `AncestorType=TextBox`）
- **死代码清理**：`TargetViewModel.SetShot(DrawingBitmap)`/`ShotVisible`/`AliasVisible`/`SetRefreshing`/`SetAnimationsEnabled`；`MainViewModel.StatusText`/`StatusColor`/`BadgeText` 与动画开关

#### 资源占用
- **列表虚拟化**：目标列表改 `ItemsControl` 自定义模板（内嵌 `ScrollViewer(CanContentScroll=True) + ItemsPresenter + VirtualizingStackPanel`，`Recycling` + 像素滚动）；40 目标时物化行 40→10、UIA 节点 304→119（−61%），WS −6.2 MB / Priv −3.8 MB
- **缩略图按需 + 小型化**：`_uiActive`（主窗可见且非最小化）门控，静默启动 `/startup`、收托盘、最小化不抓图；重新可见只为 `HasShot=false` 补抓；抓图尺寸 100×48 → 64×36（=显示尺寸）；隐藏态 5 目标线程 16→11、句柄 407→384、WS −2.1 MB
- **可见态空闲资源**：5 目标 + 主窗可见交替 A/B：WS 136.54→128.95 MB（−5.6%）、Priv 63.89→57.85 MB（−9.5%）、空闲 CPU 中位 3.255%→0.652%（范围不重叠）；启动耗时无显著回退
- **PublishReadyToRun**：评估后维持不启用（沿用 `PERFORMANCE.md` §7 实测：无启动收益、体积 +244 KB）
- **不变项**：P1 效果层（`TargetState`/`Sync`/共享 ticker/黑底板 Z 序/自动重绑）与 `Settings` 兼容零改动

### P2 · UI 一屏两区收口（底座 3）

> 构建 0 警告；单测 65 例通过（原 66 例中 2 例调参/越界用例合并为 1 例「旧配置字段被忽略且不误标迁移」守门用例）。按用户指示，小体量 UI 改动不跑长时间测试：1 轮 16 项行为走查 + 1 次界面交互冒烟。

#### UI 一屏两区收口
- **窗口 6→3**：`SettingsDialog`、`AboutDialog` 并入主窗口右侧常驻面板；`RenameDialog` 改为右侧内联别名输入（Enter/失焦提交，留空恢复默认名）；保留 `MainWindow`、`WindowPickerWindow`、`UpdateDialog`。删除 `CardsPanel`（改为单列行列表）
- **左目标行列表 + 右属性面板**：行 = 缩略图 / 名称 / 状态点 / 副行 / 徽标（整行是 `Button`，Enter/Space 与鼠标同路径）；右侧 = 目标属性（别名、压暗、圆角、单卡启停、恢复全局、删除）+ 全局默认（压暗、圆角、全部恢复跟随全局）+ 系统（黑色底板、开机自启、最小化到托盘）+ 关于（配置文件夹、检查更新、GitHub、恢复默认）。去掉每卡内联滑块、折叠 chevron、单卡按钮、双列布局与全局折叠面板
- **调参残留移出用户面**：删除 `Ctrl+Alt` 圆角快捷键、底栏读数与 `Settings` 的 `CornerOuter/Frame/Clip/Inset`、`CornerTuned`、`DebugCorner`；圆角固定为 `WindowGeometry` 常量 23/14/13/0；旧配置里的这些字段（含 `CardsPerRow`、`GlobalPanelExpanded`）读取时安全忽略
- **零死样式**：`Theme.Controls.xaml` 删除 `BtnIcon`、`BtnIconAccent`、`CheckBox` 3 个样式；`Theme.Primitives.xaml` 清理 17 个无引用画刷（57→40 key）；`SearchBox`/`ValBox`/`ValText`/`RowButton`/`TargetRowTemplate` 从 MainWindow 迁入 `Theme.Controls.xaml`；`MainWindow.xaml` 834 行（非空 788）→ 380 行（非空 361）
- **参数 / 文案单一定义**：窗口圆角唯一来源 `WindowGeometry`（XAML `x:Static` + 代码共用）；版本号统一 `MainViewModel.AppVersion`（读程序集）
- **行为保持**：P1 差异应用 / 共享驱动源 / 底板 Z 序 / 自动重绑链路零改动；16 项 Win32 行为走查全过；界面交互冒烟（选中行 → 右侧属性、别名内联改名落盘、单卡滑块自定义 → 恢复全局、单卡启停）通过

## v7.5.5 — 2026-12-14

### 版本发布（用于在线更新端到端验证）

- 程序行为与 7.5.4 完全一致；本次发布只用于验证「7.5.4 客户端 → 检查更新 → 下载校验 → 重启替换 → 7.5.5」整条链路
- Release 同时上传 `latest.json` 与 `WindowTinter-v7.5.5-win-x64.zip`，`latest.json` 的 `url` / `size` / `sha256` 与 zip 一致

## v7.5.4 — 2026-12-14

### 新功能（在线更新）

- **手动检查更新**：设置面板底栏（打开即见）、托盘菜单与「关于」都有「检查更新…」，读本仓库 Release 的固定资产 `latest.json`（`releases/latest/download/latest.json`），显示新版本号与更新说明；已是最新、检查失败、超时都有明确状态
- **下载与校验**：直链失败自动切 3 个镜像（ghproxy.net / ghfast.top / gh-proxy.com）；包大小与 sha256 双校验，校验不过不进入安装
- **安装**：生成独立 PowerShell 替换脚本，正常退出后替换 exe 并重启。脚本约束：单实例互斥（`Local\WindowTinter.UpdateApply`）、等旧进程退出再强杀、备份 `WindowTinter.exe.bak`、复制后自证大小与 sha256、启动重试 3 次 + explorer 兜底、失败回滚旧 exe；重启透传原命令行参数（`/startup` 自启不弹窗）
- **退出必须走还原链路**：安装前调用 `MainViewModel.ExitApplication`（而非 `Environment.Exit`），先把目标窗口 alpha / LAYERED / TOPMOST 还原，避免更新后残留半透明
- **启动静默探测**：启动 8 秒后检查一次（5 秒超时、失败静默、24 小时去重、记录 `LastUpdateCheckUtc`），有新版本只弹托盘气泡提示，不自动下载

### 发布

- `release.yml` 打包后生成 `latest.json`（version / url / size / sha256 / mirrors / notes / pub_date）并随 Release 上传，客户端无需额外仓库与分支

### 测试

- 新增更新模块单测 34 例（总 56 例）：版本比较（1.9 < 1.10、v 前缀、+build / -preview 后缀）、清单解析容错（schema 2 与 assets 回退）、清单地址覆盖白名单、替换脚本关键约束（互斥 / 自证 / 回滚 / 参数透传）

## v7.5.3 — 2026-12-14

### 性能（拖动/缩放跟随）

- **WinEvent 刷新改为 16 ms 时间窗节流**：7.5.1 的「同一 hwnd 每轮 Dispatcher 至多一次」实测只合并 0.6%——`WINEVENT_OUTOFCONTEXT` 回调在本进程 UI 线程投递，每条事件之后 Background 冲刷都会立刻执行完，没有可合并的窗口。改为 `DispatcherTimer(16 ms)` 后冲刷上限约 62 次/秒，跟随延迟增量 0–16 ms（用户已确认可接受）
- 实测（单目标微信主窗，`SetWindowPos` 驱动往返；nomerge / coalesce 同一时间窗交替，两轮独立复测各 3 轮，测试机整机负载 11–40%）：900 次/秒时冲刷由 ≈900/s 降到 ≈30/s，**每事件 CPU 中位数 0.583 → 0.158 ms（首轮，−73%）与 0.665 → 0.138 ms（复测，−79%），两轮区间无重叠**；真实拖动频率 60 次/秒时冲刷稳定降到 0.63×，CPU 差异落在负载噪声内，**不断言省 CPU**
- 附带：`Shutdown()` 停掉刷新定时器

### 测试

- P-01 挂死场景回归：`SnapshotWorker` 增加内部注入构造（抓图动作 + 超时/冷却时长，默认值仍是 3000 ms / 60 s），新增 3 例覆盖排队超时、冷却期内拒绝、抓图返回后解冷却、超时后迟到结果丢弃；单测 19 → 22

## v7.5.2 — 2026-12-14

### 内部质量（行为不变，纯结构拆分）

- `MainWindow.xaml.cs` 447 → `MainWindow.xaml.cs` 323 + `MainWindow.Lifecycle.cs` 138（窗口位置恢复/托盘开合/关闭拦截/真实退出归到后者）
- `Themes/Dark.xaml` 836 → `Theme.Primitives.xaml` 83（颜色 Token）+ `Theme.Controls.xaml` 759（控件样式）。合并顺序有约束：控件样式里全是指向原语画刷的 `StaticResource`，原语必须在前
- `Services/Native.cs` 448 → `Native.Window.cs` 90 / `Native.Layered.cs` 74 / `Native.Dwm.cs` 71 / `Native.Events.cs` 41 / `Native.App.cs` 225（`partial`）。核对：`[DllImport]` 62 处、`public` 成员 155 个，拆分前后完全一致
- **卡片 `DataTemplate` 未拆**：模板内含 4 个事件处理器，独立 `ResourceDictionary` 需要 `x:Class` + 代码隐藏才能编译（XAML 编译器 MC6024），属于事件接线改造而非纯搬移，本轮不做



## v7.5.1 — 2026-12-14

### 修复（场景走查发现）

- **快照排队请求永不超时**：看门狗只盯「正在跑」的任务，前一个 `PrintWindow` 挂死时后面排队的请求永远轮不到超时 → spinner 永转、`_snapshotInFlight` 永不清除、该目标此后无法再刷新。现在排队请求按「入队时刻」计时，超时同样回调并解除占用；超时过的 hwnd 进入 60 s 冷却，避免连点反复塞给已挂死的窗口
- **拾取受保护窗口产生死卡片**：`Process.GetProcessById` 对受保护/跨权限进程抛异常被吞，`ProcessName` 为空仍写入配置，而 `FindMatch` 永远匹配不上。现在退回 Syscall 级取映像名，仍取不到则当场提示「以管理员身份运行后重试」，不写配置
- **删除目标无确认**：解绑会立刻还原窗口且写盘，误点不可撤销；现在先弹确认（默认「否」）
- **`SetWindowRgn` 失败泄漏 HRGN**：黑底板未判返回值，失败时区域仍归调用方。现在失败即 `DeleteObject` 并下次重试
- **配置重复条目**：手改/迁移产生的重复目标会让第二张卡永远「待激活」；解析期按窗口身份去重（保留第一条）

### 可观测性（行为不变）

- 失败路径从 `Debug.WriteLine` 改为 `Diag.Log`（Release 下原本整条被剔除，黑块/无效果现场零痕迹）
- 异常日志补上前 4 帧「类型.方法」与 InnerException，生产日志可定位到代码
- UI 心跳：1 s 定时器（Background 优先级）测真实延迟，≥1 s 记 `ui-stall`
- 资源采样：每 10 分钟记一行 `cpu / ws / handles / threads`
- 数据绑定错误写入日志（XAML 改名后绑定静默失效是 WPF 最常见回归）
- 提权提示改为按 hwnd 记忆：同一窗口不重复弹，目标被提权重启（hwnd 变化）会再提示一次

### 性能（行为不变）

- 同 hwnd 的 WinEvent 合并：拖动/缩放时 LOCATIONCHANGE 可达 60–200 次/秒，原实现逐条投递并各自跑一次完整 Refresh（4 个系统调用 + 效果应用）；现在每轮 Dispatcher 至多刷新一次（DESTROY 仍立即处理）
- 主窗圆角 `Clip` 几何只在参数变化时重建（`SizeChanged` 也会被非窗口尺寸的布局变化触发）

## v7.5.0 — 2026-12-14

### 运行时

- **目标框架 `net6.0-windows` → `net10.0-windows`**：.NET 6 已停止支持，本机已装 .NET 10 Desktop Runtime（10.0.2）。实测启动到就绪 138 ms 中位数，与 net6 持平；单文件 822 KB（net6 808 KB）
- **未启用 ReadyToRun**：实测中位数 152 ms、单文件涨到 1066 KB（+244 KB），无收益即不引入
- 移除 `System.Drawing.Common` 包引用（.NET 10 起由 WindowsDesktop 框架提供，保留会触发 NU1510）

### 稳定性

- **异常风暴熔断**：`DispatcherUnhandledException` 原为无条件 `Handled=true`，死循环故障会无声刷屏；现按「异常类型 + 抛出方法」签名统计，60 秒内同签名第 3 次即写日志并 `Shutdown(1)`
- **快照队列容量 1→8 + 同 hwnd 去重**：容量 1 时「刷新所有卡片快照」只有 1 跑 1 排，其余目标直接丢弃且不转 spinner；现在一次刷新能覆盖全部目标，连点 ⟳ 不会堆积

### 内部质量（行为不变）

- 新增 `tests/WindowTinter.Tests`（xUnit，18 例）+ `.github/workflows/ci.yml`（Release + 警告即错误构建 + 单测）；`Settings.Load` 拆出纯解析 `Settings.Parse(json, out needsSave)` 供测试
- 新增 `Services/EffectApplier.cs`：透明度/置顶/Z 序/原始状态捕获与还原/黑底对齐从 VM 收口，`MainViewModel` 内 `Native.*` 引用 97 → 22
- 新增 `Services/ITicker.cs` + `DispatcherTicker`：`TargetTracker` 构造注入轮询源，不再直接依赖 `DispatcherTimer`
- `MainViewModel` 1143 行拆成 7 个 partial 文件（229 / 265 / 269 / 171 / 110 / 113 / 118），逻辑零改动

## 文档维护 · 2026-11-17

- 接入 knowledge-base 的**单项目规范**（spec 2.1.3 / repo-kit 2.7.2，profile `link-only`）
- 新增 `schema/taxonomy.json`、`tools/repo-kit/`、`tools/update-repo-kit.ps1`、`schema/kit.lock.json` 与 CI
- 只查链接与入口，**不要求 frontmatter**
- 16 个相对链接纳入检查
- 文档结构（两份开发笔记、根目录计划/报告）另行重构
- 验收：`REPO CHECK: PASS`（ERROR=0）、`KIT LOCK: PASS (v2.7.2, spec=2.1.3)`

## v7.4.0 — 2026-12-14

### 稳定性 / 效率

- 新增 `Services/Diag.cs`：Release 也可用的滚动日志（256 KB 轮转、同类消息 60 s 限频、写盘失败静默），并在 `App` 注册 `DispatcherUnhandledException` / `AppDomain.UnhandledException` / `TaskScheduler.UnobservedTaskException` 三个兜底。此前全部错误处理走 `Debug.WriteLine`，Release 下被编译器整条剔除，线上无任何痕迹
- 快照改为专用单线程队列 + 3 s 看门狗（`Services/SnapshotWorker.cs`）：`PrintWindow` 阻塞时最多占用一条后台线程；UI 侧 3 s 后解除 in-flight 并停 spinner，超时后迟到的结果直接丢弃；失败/超时写日志并带 hwnd
- spinner 循环动画改为「主窗可见且非最小化」才播放（`MainViewModel.SetAnimationsEnabled` + 主窗 `IsVisibleChanged`/`StateChanged`）。WPF 动画不会因窗口不可见自动停止，此前收托盘后仍会持续播放
- **修复空闲 CPU 占用 6.6%→0.5%（实测）**：3 秒自动重绑对每个候选窗口调用 `Process.GetProcessById`（单次 2–3 ms），一轮扫描约 150–300 ms。改用 `QueryFullProcessImageNameW`（Syscall 级取映像名，实测一轮 1.3 ms），并对长期未连接的目标退避到 15 秒一轮

## v7.3.2 — 2026-11-15

- 版本展示统一从程序集版本读取（窗口标题、标题栏、关于页、托盘提示），版本号唯一来源仍是 csproj，消除硬编码版本号的漂移风险
- `AGENTS.md` 更新为当前 WPF 单文件发布的真实约定（构建目录、zip 内容、无 CI 现状、静默启动/退出/版本号规则）
- 文档版本号与 `docs/BUILD.md` 发布命令同步到 7.3.2

## v7.3.1 — 2026-11-15

- 主窗口标题栏左上角显示版本号（`暗幕 vX.Y.Z`，从程序集版本自动读取，不再靠手改 XAML）

## v7.3.0 — 2026-11-15

### 开机静默启动

- `App` 解析 `/startup`（兼容 `/silent`、`/minimized`、`/background`、`/tray`）：自启时只驻留托盘，不创建可见窗口、不占任务栏按钮
- 托盘创建从 `MainWindow.Loaded` 提前到构造函数，保证窗口从未 `Show()` 时托盘图标也存在
- 静默启动期间跳过提权警告模态框，窗口打开后恢复提示
- 第二个实例通过命名事件唤起已有实例的主窗口；重复的 `/startup` 静默退出
- 新增「窗口从未显示过」的退出路径，托盘「退出暗幕」不再依赖 `Close()` 的 `Closing` 链路，避免进程残留
- 版本号升至 7.3.0；构建 0 警告 0 错误

## v7.2.0 — 2026-11-06（首个 WPF 正式版本）

### 本轮新增 / 修复（2026-11-05 ~ 11-06）

- **单卡参数独立于全局默认**：每个目标带「已自定义」标记，只有改动过的维度才脱离全局；旧配置的 `GlobalTransparency` / `GlobalCornerRadius` 开关无损迁移，不把全局值硬拷贝成单卡值
- **单卡启用开关**：`TargetInfo.Enabled` 分层于全局总闸——全局暂停时，各卡自己的启用状态保持不变
- **每行卡片数可持久化**（1 / 2）；选中卡在双列布局中占满整行；副行改单行省略，双列窄卡不再横向溢出
- **卡片折叠**：整卡点击展开、chevron 单独折叠（不把目标带到前台、不滚动列表）、`Esc` 收起；滑块拖动中按 `Esc` 只结束拖动、不收起卡片
- **拾取器取消**：`Esc` / 鼠标右键 / HUD 取消按钮。取消不写配置、不绑定、不触碰目标窗口状态；`Esc` 在隧道阶段吞掉，不泄漏给后台窗口
- **底栏「全局默认」折叠面板**；撤掉底栏「解除绑定」入口；刷新按钮改为图标 + 文字（只有图标随刷新旋转）
- **窗口圆角收口**：根 Border 画外轮廓与 1px 描边、根内容按 `RectangleGeometry` 内圆角裁切，消除四角断线与双弧；最大化切直角并取消裁切
- **圆角参数定稿 23 / 14 / 13 / 0**（窗口外轮廓 / 根边框描边弧 / 内容裁切 / 裁切内缩），升级为正式配置字段 `Corner*`；旧调参版的 `DebugCorner` 段启动时自动迁移并清除
- **圆角调试快捷键保留**：`Ctrl+Alt+方向键`（`Shift` 切到第二组），±1px 即时生效；底栏读数只在调过之后显示，正常使用不可见
- 版本号升至 7.2.0；构建 0 警告 0 错误

### 自 WPF 重写以来累计（节选）

- 无边框窗 + `WindowChrome` + 自绘窗控（右上 46×32，hover `#3A3A3A` / 关闭 `#C42B1C`）
- 深色 token 重构（`Themes/Dark.xaml`）；卡片 / 拾取器 / 设置面板 / 托盘菜单统一深色
- 托盘常驻（`Hardcodet.NotifyIcon.Wpf` + 自绘深色 WPF 菜单）；关闭主窗口 = 收进托盘
- 黑底板改为纯 Win32 分层窗口（`CreateWindowExW` + `UpdateLayeredWindow` + `SetWindowRgn`），物理像素直控，吞 `WM_DPICHANGED`
- 最小化 / 还原：`MINIMIZESTART` 立即隐藏底板 + 250ms 抑制窗口 + 500ms 轮询兜底；`DWMWA_CLOAKED` 时隐藏底板，避免切换虚拟桌面后留下黑块
- 释放还原：绑定前记录原始 `ExStyle` / `WS_EX_LAYERED` / alpha / topmost，只回滚本程序改动过的部分
- 无边框窗最大化按显示器工作区钳制（`WM_GETMINMAXINFO`），Win10 下不再压住任务栏
- 提权探测：目标以管理员身份运行而本程序不是时，提示「以管理员身份运行」
- 单实例（命名 Mutex `WindowTinter.Wpf`）；启动时按配置批量重绑目标
- 快照：后台线程抓图，绑定 / 窗口首次显示时自动抓图，失败显示占位

## v11 (WPF) — UI 全面重写 + 单文件发布（proto-shadow 分支）

- **迁移到 WPF**：为 1:1 还原 UI 设计稿（3 列扑克牌卡片 + 窗口快照 + teal 胶囊开关 + 圆角卡片），从 WinForms 迁移到 WPF（XAML 原生圆角/阴影/数据绑定/DPI 矢量）
- **MVVM 架构**：手写 `ObservableObject` / `RelayCommand`（无第三方框架）；`TargetViewModel` / `MainViewModel` 承载全部领域逻辑
- **托盘**：Hardcodet.NotifyIcon.Wpf 图标 + Win32 `TrackPopupMenu` 原生菜单；`SetPreferredAppMode(AllowDark)` 跟随系统深浅色；专用隐藏辅助窗口 owner，右键托盘不影响主窗口 Z 序
- **窗口拾取器 / 重命名对话框 / 关于对话框**：WPF 深色风格重写
- **黑底 DPI 修复**：BlackPlate 重写为纯 Win32 分层窗口（`CreateWindowExW` + `UpdateLayeredWindow` + 吞 `WM_DPICHANGED`），物理像素直控，DPI 切换不错位；进程 manifest 声明 `PerMonitorV2`
- **快照优化**：抓图移后台线程；绑定 / 窗口首次出现（EVENT_OBJECT_SHOW）自动抓图，也可手动刷新
- **UI 交互**：卡片整卡点击选中（全局统一时不可选）、主色调 #FF9292、深色标题栏（沉浸式 DWM）、全局字体调大 8%（真实参数，无渲染缩放）
- **单文件发布**：app.ico 嵌入程序集，`PublishSingleFile` 框架依赖发布 → 仅 1 个 `WindowTinter.exe`（~730KB）

## v5.6.0 — 主逻辑重构（状态机化）

- 目标生命周期收敛为显式状态机：`待激活 ↔ 监控中`，统一 `BindTarget / ReleaseTarget / RemoveTarget` 三个入口（原 6 处散落清理逻辑收敛为 1 处）
- WinEvent 事件即时驱动：窗口销毁 → 立即转"待激活"（不再等 3s 定时器兜底）
- 窗口身份 = 进程 + 类名（`TargetInfo.WindowClass` 参与判等，旧配置兼容）；匹配链：类名收窄 → 标题精确 → 标题包含 → 唯一窗口 → 面积最大
- **无标题窗口可自动重绑定**（此前 title 为空永远绑不回）
- 透明度恢复兼容原生分层窗口（浏览器等）：不再粗暴移除 `WS_EX_LAYERED`，还原无异常色块
- 效果应用差异计算（`ApplyEntryEffect`，entry 持 `LastAlpha/OriginallyLayered`），拖动不再高频刷新
- 列表 UI 统一 `RebuildTargetList` 重建，删除 `AddTargetUI/AddPendingUI/RemovePendingUI` 三份代码与 `SetChildIndex` hack
- 选中目标仅一次性带到前台（`HWND_TOP`），不永久置顶，Z 序遵循 Windows 默认逻辑
- 构建 0 警告 0 错误；冒烟通过；发布产物 `dist/WindowTinter-v5.6.0-win-x64/`

## v5.5.3 — 置顶语义修正 + 产物版本化

- 选中目标改为一次性带到前台（不抢焦点），移除轮询里的强制置顶；窗口前后遮挡完全遵循 Windows 默认逻辑
- 发布产物版本化到 `dist/WindowTinter-v<版本>-win-x64/`；`.gitignore` 增补 `dist/`

## v5.5.2 — 版本号统一

- 版本号升至 5.5.2（csproj + 代码 fallback，关于页与 Release 一致）

## v3.9.0 — 文档与仓库清理

- 版本号推进 3.9.0；README/DEV.md 文档更新；清理游离文件；确保仓库可直接 dotnet build

## v3.7.0 — 全局/单窗口透明度 + 稳定化

- 全局/单窗口透明度开关 + 目标选中按钮；动态标题子串匹配回退；GDI 位图缓存（HBITMAP 复用）；提权检测气泡；UI 遮挡修复

## v3.6.2 — UI 重构 + CI/CD

- UI 重构（按钮下移 + 状态栏整合）+ GitHub Actions CI/CD（tag 自动发布）+ GitHub Pages 落地页 + 多项稳定性修复

## v3.2.2 — 配置迁移 + 拾取器零闪烁

- 配置路径迁移（%AppData% → exe 同目录）+ 启动透明度恢复 + 后台点击激活 + 拾取器零闪烁方案（EnumWindows）+ 提示窗修复

## v3.0.1 — 全面审计修复

- BeginInvoke 闪白修复 + .exe 兼容迁移 + CloseReason 修复 + TargetInfo 值语义 + 设置即时持久化 + app.ico 绝对路径 + KeepTransparency + 超椭圆图标 + 深色滚动条

## v2.6 — 后台透明 + 死循环修复

- 后台透明 + 独立滑块 + WinEvent 死循环修复 + 全面审计

## v1.0 ~ v2.5 — 早期演进

- v1.0 蒙版+反色+热键+单窗口 → v1.1 删热键加多窗口 → v2.0 删反色（Magnifier 弯路）→ v2.3 恢复蒙版+前景检查 → v2.5 CreateHandle + 100ms Timer + ApplyMaskNow

## 备注

- 版本日志原在 DEV.md「架构演进」章节，本文件为提炼版
