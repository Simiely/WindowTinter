# 验证与测量方法

> 对应版本 7.5.3。这里只写「怎么拿到可信证据」，不重复 `docs/BUILD.md`（怎么构建发布）与 `docs/LIMITATIONS.md`（哪些还没验证）。
> 背景：本仓库的多数结论都来自「正在运行的实例 + 本机实测」，机器不干净、样本量小，所以**方法比数字重要**。

## 1. 先定口径，再取数

| 项 | 规则 |
|---|---|
| CPU | 进程 `TotalProcessorTime` 增量 ÷ 采样时长 ÷ 逻辑核数 = 整机百分比；**除以 1 核**则是单核百分比。本机 28 线程，两者差 28 倍，日志 `res:` 行是整机口径 |
| 内存 | `WorkingSet64` 会随缓存波动；判断泄漏看**句柄与线程斜率**，不看单点内存 |
| 句柄 | `Process.HandleCount`；单点异常（如 1382 vs 常态 434）不足以判泄漏 |
| 启动耗时 | `Process.Start` → `MainWindowHandle != 0`，5 次取中位数；含单文件解包，与日志内耗时不通用 |
| 事件/刷新次数 | 必须插桩计数，不能靠推算 |

## 2. 机器有负载时的测法：同窗交替 A/B

本机常年有 VM / IDE 负载（实测整机 11–40%），单轮前后对比会把负载漂移算成优化效果。做法：

1. 两组（改前 / 改后）在**同一时间窗内交替**跑，各 N 轮（N ≥ 3）；
2. 每轮记录整机 CPU，写进结果表；
3. 用**每事件 CPU**（CPU ÷ 事件数）归一化吞吐差异，不要用「每移动秒 CPU」当主指标；
4. 判定标准：**两组区间不重叠**才算结论；区间重叠就只报方向，不报百分比。

7.5.3 的实测就是这个流程（`p04/ab.csv`、`ab2.csv`）：首轮 −73%、复测 −79%，两轮区间无重叠 → 可下结论；而 60 次/秒一档区间重叠 → 只写「冲刷降到 0.63×，CPU 收益不可测」。

## 3. 对照组要能真正「退回去」

改行为前先想清楚对照组怎么构造，两种可行方式：

- **编译开关**（推荐）：`-p:DefineConstants=XXX` 配合 `#if`，同一份源码编出两组二进制；
- **环境变量开关**：`#if XXX` 内读 `Environment.GetEnvironmentVariable`，同一二进制跑两组，最省事。

要求：对照组必须走**同一份生产代码路径**，只切换被验证的那一段；不要另写一份模拟实现。

## 4. 故障场景：可控注入，不造假现场

需要「目标永远挂住」这类不可构造的故障时：

1. 在生产类上开一个**内部构造重载**，把外部依赖（如抓图动作）与时间常量变成参数，默认值保持生产值；
2. 测试工程通过已有的 `InternalsVisibleTo` 注入桩（如阻塞的抓图）与缩短的超时；
3. 断言要覆盖：超时回调触发、占用解除、迟到结果被丢弃、冷却期内拒绝、恢复后允许重新入队。

参考 `tests/WindowTinter.Tests/SnapshotWorkerTests.cs`（P-01）。

## 5. 反向对照：证明测试能抓到旧缺陷

新增回归测试后，**临时把修复去掉**，确认测试以旧缺陷的现象失败，再恢复。否则测试可能只是「绿得毫无意义」。

记录格式：去掉哪一段 → 报错信息是什么 → 恢复后是否回到全绿。P-01 当时报的是「排队中的任务未在超时后收尾」。

## 6. 临时插桩的纪律

1. 插桩一律用编译开关（如 `#if P04_SAMPLE`）包住，生产构建不含；
2. 采样写独立文件（如 `p04.csv`，每秒一行「时间;事件;冲刷;刷新」），**不要走 `Diag.Log`**——它有同签名 60 s 去重，会吞掉高频行；
3. 测完立刻回退插桩，`git status` 必须干净，再重建 + 跑单测确认 0 警告 0 错误；
4. 原始 CSV 与脚本留在工作区外或 `p04/`，结论写进报告，不把原始数据塞进仓库。

## 7. 端到端效果验证（不能只看「能启动」）

枚举目标窗口读 `GetWindowLongPtr(-20)` 与 `GetLayeredWindowAttributes`：应有 `WS_EX_LAYERED`，alpha = (100 − 压暗) × 255 / 100；再确认 `WindowTinter.BlackPlate` 窗口跟在目标后面、尺寸内缩约 7 px。
底板走 `UpdateLayeredWindow`，读不到 alpha 是正常的，不要当成失败。

## 8. 重启程序前后的注意事项

- 单实例 Mutex：测新版必须先结束旧进程，否则新进程直接退出或只唤起旧窗；
- 强杀进程会留下目标窗口的分层状态，新实例启动时会修复；两次操作之间不要久留；
- 部署前备份 `WindowTinter.settings.json` 不必做，但**不要把发布目录里的 settings 覆盖进部署目录**。

## 9. 高 DPI / 特殊窗口实测方法（P4，T-20261229-007）

### 9.1 前提与防混坐标

- 先只读探测显示能力：`GetSystemMetrics(SM_CMONITORS/SM_XVIRTUALSCREEN/…)`、`EnumDisplayMonitors + GetMonitorInfoW + GetDpiForMonitor`、`QueryDisplayConfig + DisplayConfigGetDeviceInfo`。4070S-vm：单屏 1920×1080@96DPI、主屏、工作区左偏移 77px（任务栏在左）、VMware SVGA 3D（`QueryDisplayConfig` 活动路径=1）。
- **探测脚本自身必须 PerMonitorV2 感知**：先调 `SetProcessDpiAwarenessContext(-4)`（或线程 `SetThreadDpiAwarenessContext(-4)`）。否则 `GetWindowRect` 会被 DPI 虚拟化，而 `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 仍是物理像素，坐标混用会误判「底板错位」（本次踩坑：未感知探针在 125% 看到 target 逻辑 rect 与 DWM 物理 rect 按 1.25 倍错开，实际底板对齐正确）。
- 目标夹具（`wt_p4/harness.ps1`）同样 `-Awareness -4` 创建 PMv2 目标；另用 `-Awareness -1` 创建 DPI 不感知目标（测系统虚拟化）。
- 拾取器高亮 = 目标 `GetWindowRect`（外框）加角标外扩：实测 overshoot 左/上 8px、右/下 6px（100%），125/150/175% 按比例 10/13/15 与 7/10/12，中心偏差 ≤2px。

### 9.2 实时切换缩放（无需注销）

- `DisplayConfigGetDeviceInfo` type=-3（`DISPLAYCONFIG_SOURCE_DPI_SCALE_GET`）：`{header(20B); minScaleRel; curScaleRel; maxScaleRel}`；`DisplayConfigSetDeviceInfo` type=-4（`SET`）：`{header; scaleRel}`（见 `wt_p4/dpi_scale.ps1`、`dpi_suite.py`）。`scaleRel` 为相对推荐缩放的步进（每步 25%）；本机 min=0 cur=0 max=3 → 100/125/150/175%。
- `scaleRel` 超过 max 时调用返回 0 但实际不生效（实测 `set 4`：cur 字段变 4，但 `GetDpiForMonitor` 仍 168 → 200% 不可达）。
- 切换后等 1.5–2s 待 `WM_DPICHANGED` 传播；**刚切完 `GetSystemMetrics` 可能返回上一档缓存值**（实测 `set 0` 后首个进程读到 5/5/7，稍后同调用为 4/4/4）。测试结束必须在 `finally` 里恢复原 `cur`。
- 切换会真实改变当前会话桌面缩放（测试 VM 上执行，勿在生产桌面随手跑）。

### 9.3 关键量测法

- **底板对齐 / Z 序**：枚举 Z 序，目标下一窗口类名须为 `WindowTinter.BlackPlate`；`GetWindowRect(plate) == DwmGetWindowAttribute(target, DWMWA_EXTENDED_FRAME_BOUNDS)`；`GetLayeredWindowAttributes` 读目标 alpha=127。
- **圆角物理像素**：`GetWindowRgn(plate, hrgn)` 后 `PtInRegion(hrgn, x, 0)` 扫首个为真的 x（`first_x`，同理 `first_y`）。GDI 栅格化下有效设备半径 ≈ `2*(first_x+1)`（实测 R=14 时：期望设备半径 14/18/21/25 → first_x 6/8/9/11，误差 ±1）。修复前各档 first_x 恒 6（缺陷）；修复后 6/8/9/11。
- **拾取器高亮对齐**：UIA 找文本「拾取目标窗口」的 `BoundingRectangle` 中心点击（勿用固定坐标）；打开后显式 `SetWindowPos(target, HWND_TOPMOST)` 再 `SetWindowPos(picker, HWND_TOPMOST)` 保证 Z 序（picker 在最上层接 MouseMove，兜底枚举命中 target）；屏截 BitBlt 后用严格阈值（`b>215, r<30, 105<g<145`，即 `#0A84FF`/`#E6` 叠色；`#8EC8FF` 徽标被 r 滤掉）求描边包围盒并对比 overshoot/中心偏差；右键取消并确认关闭。桌面有其它应用窗口时勿依赖 `SetForegroundWindow`（前台锁会拒绝），也别把测试目标放到主窗下方。
- **最大化**：`ShowWindow(SW_MAXIMIZE)` 后读 `GetWindowRect` + `GetWindowRgn+GetRgnBox`；可见区 = `win_origin + rgn_origin`、尺寸取 rgn 盒；应精确等于工作区物理像素（含左任务栏 77/96/116/135px 偏移）。
- **虚拟桌面 cloak**：`keybd_event` 发 `Win+Ctrl+D` → 等 2.5s → 读目标 `DwmGetWindowAttribute(DWMWA_CLOAKED)`（应=2）与底板可见性（应隐藏、alpha 保持 127）→ `Win+Ctrl+F4` 返回 → cloak=0、底板重新可见且对齐。
- **窗口状态恢复**：写入含 `WindowLeft/Top/Width/Height` 的 settings 后启动，检查窗口 rect 是否完整落在工作区（fits_work、溢出像素）。

### 9.4 结果与证据位置

- 脚本：`wt_p4/dpi_suite.py`（probe/set/suite/neg/desktop/restart/persist/unaware）、`wt_p4/dpi_scale.ps1`、`wt_p4/harness.ps1`、`wt_p4/uia_rect.ps1`；原始记录 `wt_p4/results.jsonl`；截图 `wt_p4/shot_*_picker.png`（均在测试机 `%TEMP%`，不随仓库提交）。
- 汇总：见 `docs/ROUTING_AUDIT.md` §5 与 `CHANGELOG.md` P4 条目。
