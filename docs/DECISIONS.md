# 「不值得做 / 不要做」的结论

> 目的是避免后来的人重复已经排除的方案。每条都给出理由与依据；有争议的标注「未验证」。

## 1. 机制层：不要替换 UpdateLayeredWindow

**不要**改成 Magnifier API 或 WGC + Direct2D：

| 方案 | 为什么不做 |
|---|---|
| Magnifier API | 同样是 TOPMOST 真窗口，仍会挡交互；DWM 捕获屏幕像素 + 颜色矩阵，链路复杂。v2.0 走过「反色/Magnifier」弯路，已删除 |
| WGC + Direct2D | 需要 Win10 1903+ 与大量 WinRT/D3D11 基础设施，引入 SharpDX 级依赖；本工具只需要一张纯黑位图 |
| 给目标窗口加 `WS_EX_TRANSPARENT` 遮挡层 | `WS_EX_TRANSPARENT`（穿透）与接收鼠标事件互斥；曾用极短时间切换样式的方案，时序脆弱，已弃用 |

依据：`docs/history/winforms-notes-v1-v3.9.md` 第 1 节；当前 `Services/BlackPlate.cs` 用 `UpdateLayeredWindow`。

## 2. 不要重写为「全量 MVVM 框架 + DI 容器」

现状是手写 `ObservableObject` / `RelayCommand` + 构造函数里 new 服务。够用，且这套代码的价值集中在 Win32 时序与状态还原，不在分层优雅。引入 CommunityToolkit.Mvvm / Prism / DI 只会增加启动面与调试难度，不会改善任何用户可见行为。

同理**不要**把 `MainViewModel` 拆成十几个 Handler：效果应用必须保持单一入口（`ApplyEntryEffect` + 外层 try/catch），拆散后极易出现「某条路径忘了还原 alpha」。

## 3. 不要为「性能」提前重构

已有优化都是有具体证据才做的：WinEvent 按句柄过滤、`LastAlpha` 差异计算、快照去重、200ms 保存防抖、`RedrawWindow` 替代 `SetWindowPos(SWP_FRAMECHANGED)`（后者跨进程会阻塞 UI 线程）。在没有实测数据（见 `PERFORMANCE.md`）前，不要引入线程池重排、对象池、双缓冲位图复用之类的改动——收益未证实，回归风险真实。

## 4. 不要用「显示/隐藏窗口」解决点击穿透与拾取

`ShowWindow` 触发 DWM 过渡动画，既闪又慢。拾取器改用 `EnumWindows` + `PtInRect`；需要让 `WindowFromPoint` 忽略自身时用 `WS_DISABLED`（`Enabled=false`），不要用 `ShowWindow`。依据：`docs/history/winforms-notes-v1-v3.9.md` 的拾取器章节与 `WindowPickerWindow` 现有实现。

## 5. 不要把配置迁到 `%LOCALAPPDATA%` / 注册表 / 数据库

历史上试过 `%LOCALAPPDATA%`（commit `015c44a`），随后 `d7cb512` 回滚，并保留一次性反向迁移。结论：**便携工具的配置必须跟 exe 同目录**，否则「换目录/换机器配置丢失」的投诉无解。`settings.json` + 原子替换（`.tmp` + `Move`）已经足够。

## 6. 不要移除「绑定前状态捕获」

不要为了简化把 `OriginalExStyle / OriginalLayered / OriginalAlpha / OriginalTopmost` 删掉、退出时一律写 255 并移除 `WS_EX_LAYERED`。浏览器等原生分层窗口会被改坏（历史 bug）。还原必须只回滚本程序改动过的部分，这是不可简化的复杂度。

## 7. 主窗口不再做自绘圆角 / 阴影 / 渐变 / 装饰动画（P3）

P3 起主窗是普通矩形不透明窗口：`WindowChrome.CornerRadius=0`、无 `SetWindowRgn` 圆角（运行时区域为矩形 `SIMPLEREGION`）、无 `AllowsTransparency`、根 `Border` 与全部控件模板无 `CornerRadius`、全主题纯色（无 `LinearGradientBrush`）、无 `DropShadowEffect`/`BlurEffect`、无 `Storyboard` 装饰动画（刷新按钮为文字「刷新/刷新中」）。

- **为什么删掉旧的 `WindowGeometry` 四参数（23/14/13/0）与 `ApplyOuterRegion`**：历史四参数是逐像素试出来的（曾因 `clip = outer - 1` 出现黑缝，commit `a30dc4f`、`565572a`），但圆角外形需要每次 `SizeChanged/StateChanged/DpiChanged` 重建 HRGN + `RectangleGeometry` 裁切，并让窗口走圆角区域合成；用户明确要求深色极简、普通矩形不透明，圆角/阴影/渐变/装饰动画全部去掉，因此不再保留任何窗口外形圆角逻辑，也不要再恢复「自动推导对齐」类规则。
- **为什么保留 `WindowChrome`（仅 `CornerRadius=0`）**：`WindowStyle=None` 下需要它提供拖动区、缩放边框命中与 Win11 贴靠布局；它不引入透明/分层或圆角（运行时区域是矩形）。若改成 `SingleBorderWindow` 会换回系统标题栏，属于未要求的 UI 改动。
- **目标窗口的圆角不在本决策范围**：黑底板仍按目标配置的圆角半径 `CreateRoundRectRgn + SetWindowRgn`（这是压暗效果的一部分，不是主窗装饰）。
- **ReadyToRun 不启用**：已实测启动无收益、体积 +244 KB（`PERFORMANCE.md` §7），P3 评估后维持。

## 8. 待议 / 明确未验证，不要据此下结论

- 「用 WinRT `Windows.UI.Composition` 替代 Win32 分层窗口」：未验证，且会引入 Win10 版本门槛。
- 「用 SetWindowDisplayAffinity / 捕获排除」：与压暗目标无关，不要混用。
- 「桌面（Progman）压暗」：未实现，且绘制桌面图标层风险高，暂不做。
- 「独占全屏支持」：未验证，不要承诺支持。

## 9. 文档与提交约定

- 数字必须注明来源与测试条件；没测过的写「未验证」。
- CHANGELOG 只写真实提交里的改动，不写计划。
- 发布版本的版本号只维护在 `WindowTinter.Wpf.csproj`。

## 10. 高 DPI 行为收口与路由审计结论（P4，T-20261229-007）

- **底板圆角语义定为「逻辑 DIP」**：配置值（0~32）按底板窗口所在显示器 DPI 换算为物理像素 `ceil(R * dpi / 96)` 再交给 `CreateRoundRectRgn`（`EffectMath.CornerRadiusToDevicePixels` + `Native.GetDpiForWindow`）。理由：旧代码把 DIP 值直接当物理像素，125/150/175% 实测圆角恒 14px（视觉随缩放变小），与旧文档声称的 `ceil(R * DpiScaleX)` 不符；按显示器 DPI 换算后目标窗口（含 DPI 不感知被系统缩放的目标）圆角在各档视觉一致。不用 `GetDpiForWindow(目标)`：目标若 DPI 不感知，该 API 返回 96，拿不到显示器真实缩放。
- **主窗尺寸/位置以 DIP 钳进可见区，不再放任 CenterScreen/恢复值溢出工作区**：`RestoreWindowState` 用 `WorkAreaDip()`（`GetMonitorInfoW` 物理工作区 ÷ 窗口 DPI）与纯函数 `ClampWindowBounds`：尺寸限制在 `[MinWidth/MinHeight, 虚拟屏 DIP]`；有保存位置时钳进虚拟屏（保留多屏位置，不被拉回主屏）；无保存位置时在主屏工作区居中。理由：175% 默认启动 `top=-73`（标题栏按钮出屏）、150%/175% 恢复 780×700 底部溢出 30/98px（底栏按钮不可达）。200% 下 1080p 工作区 540 DIP < `MinHeight=560` 时仍会受最小尺寸约束（本机不可达，记为未验证，不再为此改 MinHeight）。
- **最大化钳制边框度量改用 `GetSystemMetricsForDpi(…, GetDpiForWindow(hwnd))`**：PerMonitorV2 下 `GetSystemMetrics` 不随显示器 DPI 变化（实测 100–175% 恒 4/4/4），`ForDpi` 才给出 8/9/11/12 与实际最大化边框一致。单屏各档实测可见区=工作区；混合 DPI 多屏仍为未验证项。
- **路由链路不做模块化重构**：审计见 `docs/ROUTING_AUDIT.md`；链路 A 四段职责清晰、效果落地单一入口（`ApplyEntryEffect → EffectApplier.Apply → Sync`）；链路 B 手动通知与分散 `Save()` 是已知取舍，仅记录为可选小步（S1–S4），不做「拆 Handler / 引框架 / 异步队列」。
- **多屏相关不凭推断下结论**：本测试机单显示器（活动路径=1），跨不同 DPI 屏拖动、副屏最大化/恢复、副屏 `WM_DPICHANGED` 实测均为未验证，后续有双屏环境按 `docs/VERIFICATION.md` §9 的方法复测。
