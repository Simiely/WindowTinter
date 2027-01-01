# CHANGELOG

版本号唯一来源为 `Cargo.toml` 的 `package.version`（运行时显示 `env!("CARGO_PKG_VERSION")`，PE 资源版本由 `build.rs` 自动生成）。

## 未发布（main）

以下改动已在 main 工作区/源码完成，**不包含在已发布的 v8.1.8 安装包中**（版本号未 bump，仍显示 8.1.8）：

### 在线更新替换重试（P-26）
- 根因：GitHub Actions run `53136651672` 无头门禁中 `apply_script_fault_injection_real_host` 的 B 用例在 `[System.IO.File]::Replace` 替换前遭遇外部进程（杀软/索引器等）瞬时文件占用（Win32 错误码 32 `ERROR_SHARING_VIOLATION` 或 5 `ERROR_ACCESS_DENIED`），因 `$swapped=false` 正确地未回滚，但测试断言假定 B 必生成 `.bak` 而失败。
- 修复：更新脚本对原子替换步骤（`File.Replace` / `Move-Item`）仅针对 Win32 错误码 32/5 做有限重试（最多 10 次、每次间隔 200ms，沿 InnerException 链取最内层 HResult 低 16 位判断）；其余错误立即 `throw` 进入外层 catch，保持「仅 `$swapped=true` 且 `.bak` 存在才回滚」（P-20）不变。
- 测试：新增 `apply_script_retries_transient_target_lock`（以独占句柄锁定目标 exe 1 秒模拟瞬时占用，验证重试后替换成功、`.bak` 为原字节且无 `.tmp` 残留），测试使用独立更新互斥体名避免并行脚本测试互相 `exit 0` 跳过。main 全量测试变为 **48 项（44 lib + 3 core_engine + 1 picker）**（v8.1.8 发布时为 47 项）。

### 测试与门禁可观测性
- `apply_script_fault_injection_real_host` 注释更正为实际的 A–E 五组模式说明，断言失败统一附带 `update.log` 内容；单测 `apply_script_verifies_before_swap_and_always_rolls_back` 更名为 `apply_script_verifies_before_swap_and_rolls_back_after_swap` 以匹配 P-20 语义。
- `tools/accept_local.py` 桌面前置自检显式调用 `SetProcessDPIAware()`，按物理像素读取虚拟屏幕范围，避免高 DPI 缩放下虚拟坐标口径不一致。
- 全量校验文档并修正漂移：重写安装目录 `使用说明.txt`（替换旧 v7.6.0/.NET 版说明）；修正 P-22 归因与清理策略描述、测试数量口径、历史走查归档标注一致性，补录 P-26。

## v8.1.8 — 2027-01-01

边界可靠性、实例隔离、运行时内存与验证门禁加固版。

### 回调边界与失败语义
- **统一 Win32 回调边界**：`wnd_proc`/钩子统一经 `ffi_guard` 捕获 panic，`CallbackGuard`（RAII）拒绝重入；主窗口重入时仅置 `UI_DIRTY` 交 `TIMER_IDLE_POLL` 收敛，引擎宿主仅回投无指针载荷的核心消息，不构造第二个 `&mut`。模态调用移出 `&mut NativeApp` 借用窗口，经 `PENDING_MODAL` + `run_pending_modal` 调度，消除回调重入导致的未定义借用。
- **边界失败不再 panic**：`SnapshotWorker` 互斥锁全部改用 `lock_recover()`（worker/watchdog 持锁 panic 后缩略图仍可继续工作）；`RenderContext` 的 Direct2D/DirectWrite/DIB/渲染目标初始化与全部绘制入口改为可失败降级，失败只记录一次日志（`log_fault_once`）并停用绘制，不再 `unwrap` 崩溃；`view.rs` 卡片几何 O(n²) `find(...).unwrap()` 改为同序 zip。

### 拾取坐标显式化
- 拾取事件以 `PickEvent { kind, x, y }` 携带坐标：`wnd_proc` 从 `WM_MOUSEMOVE`/`WM_LBUTTONDOWN` 的 `lParam` 按有符号 16 位（等价 `GET_X_LPARAM/GET_Y_LPARAM`）解析客户区坐标换算屏幕坐标，再经 `on_left_click_at`/`on_mouse_move_at`/`window_at_point` 处理，不再事后读取全局光标；多屏负坐标与自动化测试均不依赖移动真实光标。

### 实例作用域（InstanceScope）
- 新增 `src/app/scope.rs`：生产实例保持 `WindowTinter.Wpf` / `WindowTinter.Update` / `Local\WindowTinter.UpdateApply` 既有契约不变；非生产实例自动派生独立互斥体、唤起事件、更新 staging 目录与更新脚本互斥体。更新下载与替换脚本参数显式化（`download_and_stage(..., staging_dir)`、`write_apply_script(..., root, mutex_name)`）。
- `WindowTinter.exe` 支持以非空环境变量 `WINDOWTINTER_INSTANCE` 切换实例作用域（仅验收/调试使用，默认行为不变），可与正在运行的正式实例互不干扰。

### 运行时内存优化（P-25）
- **黑底板不再常驻全尺寸位图**：`BlackPlate` 原先为每个目标长期缓存一份与目标窗口等大的 32bpp DIB（1600×900 约 5.5MB/个，4K 约 33MB/个）。改为 `render_solid_black` 在需要更新内容时临时创建 DIB、`UpdateLayeredWindow` 返回后立即释放；实测 `UpdateLayeredWindow` 不拉伸小位图，故保留临时全尺寸位图而非 1×1 替代。
- **实测**（真实目标窗口）：1×1600×900 目标 private 21.89→16.77MB、WS 52.36→47.20MB；4×1600×900 private 39.44→18.02MB、WS 85.61→64.62MB、峰值 WS 91.05→69.60MB；4×800×600 private 25.04→17.65MB。剩余为 DWM 每窗口合成表面、固定渲染 DIB（约 0.86MB）、缩略图（约 43KB/目标）与抓图瞬时峰值。

### 验证门禁分层
- 新增 `.github/workflows/ci.yml`：`windows-latest` 无头门禁运行 `cargo test --locked --lib`、`cargo check --locked --examples`、静态 CRT Release 构建。
- 新增 `tools/accept_local.py`：本地一键验收（未锁定交互桌面与虚拟屏幕范围自检 → 全量 `cargo test --offline` 多轮 → 静态 CRT Release 构建 → 独立实例冷/热启动 + `WM_CLOSE` 优雅退出冒烟，输出 `target/acceptance-report.json`），详见 `docs/10-testing.md`。
- 交付验证：`cargo test --offline` 43 lib + 3 core_engine + 1 picker = 47 项全绿，连续 3 轮通过；`examples` 编译通过；一键验收隔离冒烟热启动 30.4ms、优雅退出约 521ms、退出码 0、日志无 panic。

## v8.1.7 — 2027-01-01

最后走查后的默认尺寸定稿版：默认窗口尺寸调整为 **宽 360 DIP、高 600 DIP**（`PANEL_W_DIP = 360`、`DEF_H_DIP = 600`，最小尺寸仍为 360×500 DIP），覆盖 v8.1.6 的 376 默认宽；未保存过窗口尺寸或恢复默认后的窗口按 360×600 显示，已手动调整并保存过尺寸的用户配置继续沿用。360 宽度下拾取按钮仍有 232 DIP 宽，与右置 92 DIP「图标+刷新」次按钮排布宽松（经 96/120/144 DPI 渲染与常态/悬停/展开卡片/设置页人工看图核对）。

### 走查闭环（P-24）
- **集成测试偶发红修复（非产品回归）**：`effect_engine_end_to_end` 最小化底板断言原先固定泵 200ms 后检查，并行跑时约半数概率失败。定位为 WinEvent 钩子带 `WINEVENT_SKIPOWNPROCESS`，同进程测试窗口收不到最小化/位置 WinEvent，只能靠 500ms Ticker 兜底收敛，200ms 短于一个 tick 周期属于赌相位。改为带 1500ms 上限的条件轮询（隐藏/恢复即提前退出），连续 4 轮全量 `cargo test --offline` 40/40 通过。

## v8.1.6 — 2027-01-01

默认面板宽度调整为 **376 DIP**，并按用户在 HTML 对比 Demo 中选定的方案重做刷新按钮（A：右置 92px「图标 + 刷新」次按钮 ＋ 双弧双弯头矢量图标 ＋ 10px 圆角）。详见坑库 P-23。

### 外观与交互
- **默认宽度 376px**：`PANEL_W_DIP` 由 385 改为 376（未保存过窗口尺寸的首次运行默认 376 DIP；已保存尺寸的用户配置继续沿用）。
- **刷新按钮重做**：原先 20 段整数折线拼出的圆弧加不对称小箭头废弃，改为 Direct2D 矢量路径（`draw_refresh_glyph`，三次贝塞尔精确拟合圆弧 + 圆头端点/圆角连接 `ID2D1StrokeStyle`）绘制与 HTML 稿一致的 Lucide `refresh-cw` 双弧双弯头图标；右置次按钮宽 92 DIP、高 36 DIP、圆角 10 DIP，图标+「刷新」文字居中。常态 `SURFACE/LINE/TEXT1`，悬停蓝边蓝字高亮，点击后按钮进入蓝色软底高亮并驱动图标旋转一圈（650ms 缓动，33ms 定时器刷新）。

### 刷新逻辑根因修复（P-23）
- **重连未连接目标**：新增 `EffectEngine::manual_refresh()`。手动刷新先清理失效句柄，再立即对所有未连接目标执行一次绑定扫描——即使全局压暗暂停（`Enabled=false`）也会重连窗口并刷新位置与预览缩略图（`apply_index` 尊重全局开关，不会偷压暗）。结果提示按真实统计生成（「新连上 N 个窗口，已全部刷新」「已刷新 N 个 · M 个未连接」「暂无目标可刷新，请先拾取窗口」等），不再一律写死「已刷新目标几何与缩略图」。
- **抓图不再静默丢弃**：`SnapshotWorker::request_fresh` 手动刷新清除 60 秒超时冷却限制；若目标正在抓图中则登记 `dirty_after_current` 补抓标记，当前帧完成后自动补抓一次最新画面；已在队列中的不重复入队。
- **缩略图更清晰**：自动抓图由 64×36 提升到 128×76，手动刷新抓 136×80（2 倍卡片框尺寸，覆盖 200% DPI）；`StretchBlt` 启用 `HALFTONE` 半色调缩放消除默认丢像素锯齿；最小化窗口跳过抓图。
- **防御加固**：`try_bind_index` 首行补齐 `idx >= self.entries.len()` 边界判断，杜绝 `settings.targets` 与内部 `entries` 数量不一致时的越界 panic。

## v8.1.5 — 2027-01-01

第 3 轮场景走查（奥卡姆剃刀 + 官方契约 + 本机实测复审）修复版。闭环 5 个新问题（3 项核心根因统一在「进程终止与残留状态」因果链上），奥卡姆当时拒绝 1 项非必要改动（P-22；后于 v8.1.8 以有界裁剪方式纳入）。坑库详见 `docs/09-pitfalls.md`，报告见 `docs/walkthrough/report.md`。

### 关键修复
- **P-19 边框拖拽后光标卡在缩放箭头**（用户实测反馈）：`register_class` 默认光标由 NULL 改为标准箭头；新增 `WM_SETCURSOR` 处理与非拖拽 `WM_MOUSEMOVE` 光标同步；松手释放捕获立即恢复箭头；边框判据 `border_hit_ht` 与 `nc_hit_test` 共用。
- **P-17 外部终止被当成「最小化到托盘」导致超时强杀**：`Alt+F4` 改为拦截 `WM_SYSCOMMAND(SC_CLOSE)` 保持用户托盘偏好；外部 `WM_CLOSE`（普通 `taskkill`、任务管理器对可见窗口、重启管理器补发）直接完整还原目标并退出；补齐 `WM_QUERYENDSESSION` / `WM_ENDSESSION` 关机注销契约。
- **P-18 强杀/断电后目标残留半透明被误当原始状态**：新增目标窗口属性 `WindowTinter.DimGuard.v1`（`SetPropW` 编码 56 位原 LWA 快照，跨进程实测一致），压暗前打标、统一恢复原亮度入口清标；重启捕获发现上次异常退出的残留标记先按快照还原真原状态再走正常捕获。无外部守护进程、无磁盘恢复文件对账。
- **P-20 在线更新预校验失败误用陈旧 `.bak` 覆盖健康程序**：更新脚本引入 `$swapped` 标志，仅在本次原子替换真正完成后才允许 `catch` 从本次备份回滚，旧进程仍存活时也不重复拉起副本；真实脚本宿主故障注入扩至 5 组。
- **P-21** Win10 无 DWM 圆角时的 `SetWindowRgn` 回退区域随窗口缩放和 DPI 变化自动重算（`WM_SIZE`）。

## v8.1.4 — 2027-01-01

场景走查（`scenario-walkthrough` v3）+ 根因复审修复版。共闭环 15 项已确认问题，排除 1 项误报候选（P-11），详细证据与坑库见 `docs/09-pitfalls.md` 与 `docs/walkthrough/`。

### 关键修复（🔴）
- **P-01 在线更新回滚漏洞**：废弃直接覆盖 `$target` 再校验的两步写法，改为同目录 `WindowTinter.new.tmp` 先校验 size/SHA256，再经 `[System.IO.File]::Replace`（Win32 `ReplaceFileW`）单次原子替换并自动备份；`catch` 从 `.bak` 回滚并重启（v8.1.5 起按 P-20 收紧为仅 `$swapped` 后回滚）。
- **P-02 持久化静默失败**：`Settings::save_to` / `apply_start_with_windows` 返回 `bool`；引擎写盘失败限频弹可见告警（重启后还原提示），开机自启注册表写入失败自动回滚内存开关态。
- **P-04 拾取误选自家黑底板与隐藏窗**：拾取器按本进程 PID 权威排除所有自身窗口（覆盖未来新增窗口类型），并过滤 DWM `cloaked` 窗口。

### 根因与同类收敛
- **P-14 纯 ULW 分层窗口锁死**（官方文档 + 本机探针实证）：对 `UpdateLayeredWindow` 窗口调 `SetLayeredWindowAttributes` 会锁死其后续 ULW 绘制，连暂停回 alpha=255 也解不开。现用 `GetLayeredWindowAttributes` 区分渲染范式，新建唯一原外观恢复入口，纯 ULW 窗口在暂停/压暗回零/解绑/退出时通过清除重设 `WS_EX_LAYERED` 立即解锁；`alpha` 改为只降不升（dim 0% 即恢复原透明度）。
- **P-15 更新垃圾与 SoftwareManager 兼容**：更新脚本、日志、下载解压 staging 移至 `%TEMP%\WindowTinter.Update\`；安装目录临时文件只用命中 SoftwareManager `BUILTIN_EXCLUDES` 的 `WindowTinter.new.tmp` 与 `WindowTinter.exe.bak`。
- **P-16 副作用失败契约对齐**：`ShellExecuteW` 返回值 `<= 32` 时提示错误码；状态还原所有 Win32 失败记录日志（落实模块自身注释契约）。

### 交互与资源
- **P-03** 删除卡片后 `expanded`/`selected` 统一重映射。
- **P-05** 重复拾取已有目标时尝试重连并按真实结果提示，自动清除过滤定位卡片。
- **P-06** 缩略图缓存只保留当前绑定句柄，引擎投递缩略图前校验存活绑定。
- **P-07** 支持 `TrackMouseEvent` + `WM_MOUSELEAVE` 消除移出窗口悬停残留。
- **P-08** `Alt+D` 热键被占用时主面板琥珀色「Alt+D 冲突」徽章 + 提示。
- **P-10** 单卡「立即重连」只重连该卡并反馈该卡结果。
- **P-12** 「检查更新」增加 `checking_update` 并发守卫。
- **P-13** 输入框按缓冲区剩余额度限制总长 60 字符（UTF-8/emoji 安全），引擎 `set_alias` 同步兜底。

### 测试
- 单元测试 30 项全绿（含真实脚本宿主 A/B/C 三组故障注入、真实 ULW 窗口锁释放、色键与 TOPMOST 还原、UTF-8 60 字总长截断、写盘失败返回）。
- 集成测试 3 项全绿：引擎端到端绑定/最小化/重绑/持久化/退出还原、引擎写盘失败限频告警、跨进程真实记事本拾取与本进程黑底板排除。
- 真实面板冒烟：热键占用琥珀徽章与恢复后 Alt+D 真实切换、写盘失败注入后磁盘配置不变与告警弹窗、多 DPI 离屏渲染正常。
