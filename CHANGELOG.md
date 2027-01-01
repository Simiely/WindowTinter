# CHANGELOG

版本号唯一来源为 `Cargo.toml` 的 `package.version`（运行时显示 `env!("CARGO_PKG_VERSION")`，PE 资源版本由 `build.rs` 自动生成）。

## v8.1.5 — 2027-01-01

第 3 轮场景走查（奥卡姆剃刀 + 官方契约 + 本机实测复审）修复版。闭环 5 个新问题（3 项核心根因统一在「进程终止与残留状态」因果链上），奥卡姆拒绝 1 项非必要改动（P-22）。坑库详见 `docs/09-pitfalls.md`，报告见 `docs/walkthrough/report.md`。

### 关键修复
- **P-19 边框拖拽后光标卡在缩放箭头**（用户实测反馈）：`register_class` 默认光标由 NULL 改为标准箭头；新增 `WM_SETCURSOR` 处理与非拖拽 `WM_MOUSEMOVE` 光标同步；松手释放捕获立即恢复箭头；边框判据 `border_hit_ht` 与 `nc_hit_test` 共用。
- **P-17 外部终止被当成「最小化到托盘」导致超时强杀**：`Alt+F4` 改为拦截 `WM_SYSCOMMAND(SC_CLOSE)` 保持用户托盘偏好；外部 `WM_CLOSE`（普通 `taskkill`、任务管理器对可见窗口、重启管理器补发）直接完整还原目标并退出；补齐 `WM_QUERYENDSESSION` / `WM_ENDSESSION` 关机注销契约。
- **P-18 强杀/断电后目标残留半透明被误当原始状态**：新增目标窗口属性 `WindowTinter.DimGuard.v1`（`SetPropW` 编码 56 位原 LWA 快照，跨进程实测一致），压暗前打标、统一恢复原亮度入口清标；重启捕获发现上次异常退出的残留标记先按快照还原真原状态再走正常捕获。无外部守护进程、无磁盘恢复文件对账。
- **P-20 在线更新预校验失败误用陈旧 `.bak` 覆盖健康程序**：更新脚本引入 `$swapped` 标志，仅在本次原子替换真正完成后才允许 `catch` 从本次备份回滚，旧进程仍存活时也不重复拉起副本；真实脚本宿主故障注入扩至 5 组。
- **P-21** Win10 无 DWM 圆角时的 `SetWindowRgn` 回退区域随窗口缩放和 DPI 变化自动重算（`WM_SIZE`）。

## v8.1.4 — 2027-01-01

场景走查（`scenario-walkthrough` v3）+ 根因复审修复版。共闭环 15 项已确认问题，排除 1 项误报候选（P-11），详细证据与坑库见 `docs/09-pitfalls.md` 与 `docs/walkthrough/`。

### 关键修复（🔴）
- **P-01 在线更新回滚漏洞**：废弃直接覆盖 `$target` 再校验的两步写法，改为同目录 `WindowTinter.new.tmp` 先校验 size/SHA256，再经 `[System.IO.File]::Replace`（Win32 `ReplaceFileW`）单次原子替换并自动备份；`catch` 无条件从 `.bak` 回滚并重启。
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
