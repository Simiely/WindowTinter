# 09 坑库（Pitfalls）

> 维护规则：每个条目编号递增（P-xx），记录现象 / 原因 / 解决 / 预防 / 相关；状态流转 `open → fixed → verified`（误报假设记 `rejected` 并写证据，防止后续重复立案）。
> 本轮来源：`scenario-walkthrough` v3 场景走查（v8.1.3 基线）与根因复审（v8.1.4）；后续 v8.1.5–v8.1.8 及 main 未发布增量的修复/复审条目续录为 P-17～P-26。

## P-01 更新脚本替换中途失败留下残缺 exe 且不回滚
- **状态**：verified（v8.1.4）
- **现象**：在线更新替换 exe 时若中途失败并在 `$target` 留下残缺文件，`catch` 分支不恢复备份，磁盘留下损坏的 `WindowTinter.exe` 且不重启。
- **原因**：脚本先用 `Copy-Item $src $target` 直接覆盖正式文件再校验哈希；回滚条件写成 `if ((Test-Path $backup) -and -not (Test-Path $target))`——只要目标文件存在（哪怕是残缺文件）就跳过回滚。
- **解决**：改为先复制到同目录临时文件 `WindowTinter.new.tmp` 并校验 size + SHA256；通过后使用 `[System.IO.File]::Replace($tmpTarget, $target, $backup)`（底层 Win32 `ReplaceFileW`）单次原子替换并生成备份；`catch` 仅在本次替换已发生（`$swapped = $true`，v8.1.5 起按 P-20 收紧）且 `.bak` 存在时才无条件覆盖 `$target` 并重启——预校验失败或旧进程存活时不得用陈旧 `.bak` 覆盖健康程序。
- **证据与预防**：微软 `ReplaceFileW` 文档（`ERROR_UNABLE_TO_MOVE_REPLACEMENT_2` 1177 表示替换文件已让位到备份但替换未完成）；同目录临时文件保证与目标同卷（本机安装目录在 D: 盘而 `%TEMP%` 在 C: 盘，跨卷调用 ReplaceFile 必失败）。预防：禁止「先覆盖正式文件、后校验」和「目标存在即不回滚」写法，也禁止在替换尚未发生时回滚。
- **相关**：S-15、SM-2；P-20、P-26。测试 `update::tests::apply_script_fault_injection_real_host`（真实脚本宿主跑 A 哈希不符 / B 替换后目标损坏注入 / C 正常替换 / D 陈旧 `.bak` 预校验失败 / E 旧进程存活 五组用例）；main 起另有 `apply_script_retries_transient_target_lock` 覆盖瞬时文件锁重试（P-26）。

## P-02 配置写盘与开机自启注册表失败被静默吞掉
- **状态**：verified（v8.1.4）
- **现象**：程序目录无写权限或磁盘满时，UI 仍提示「已切换/已开启自启」，重启后设置全部回退。
- **原因**：`Settings::save_to` 返回 `()` 并 `let _ = write_bytes_atomic(...)`；`apply_start_with_windows` 忽略 `RegSetValueExW`/`RegDeleteValueW` 返回值；`engine.save_settings` 无失败反馈。
- **解决**：`save_to` 与 `apply_start_with_windows` 均返回 `bool`；引擎 `save_settings` 失败时按 8 秒限频发送 `EngineEvent::Status("配置写盘失败：目录无写权限或被占用，重启后还原")`；`set_start_with_windows` 在注册表失败时回滚内存开关态并通知。`write_bytes_atomic` 在 rename 失败时清理残留 `.tmp`。
- **预防**：所有持久化与外部系统写操作必须返回结果，UI 不得在未收到成功结果前展示成功承诺。
- **相关**：S-16、S-01；测试 `save_to_reports_failure_without_silent_drop`、`save_failure_emits_rate_limited_status_notice`，以及真实窗口冒烟（`settings.json.tmp` 目录占位注入后磁盘配置未变且弹告警）。

## P-03 删除卡片后展开/选中索引未前移导致串卡
- **状态**：verified（v8.1.4）
- **现象**：展开第 3 张卡时删除第 1 张卡，展开态落到另一张无关卡片上。
- **原因**：`RemoveCard` 仅将 `== Some(i)` 的索引置 `None`，未把 `j > i` 的 `expanded`/`selected` 映射为 `j - 1`。
- **解决**：纯函数 `remap_index_after_remove` 统一映射 `expanded` 与 `selected` 并同步 `expand_dirty`。
- **预防**：位置下标不作为实体长期身份；列表删除时所有持久索引统一重映射（核实过 `edit_focus` 在 `execute` 前已由 `commit_edit()` 清空，`alias_rect` 每帧重算，无其它持久下标）。
- **相关**：S-08；单测 `remap_index_after_remove_cases`。

## P-04 准星拾取器可误拾自家黑底板与 cloaked 隐藏窗口
- **状态**：verified（v8.1.4）
- **现象**：悬停在黑底板边缘或 UWP 后台幽灵窗口上可拾取到黑底板或不可见窗口。
- **原因**：`picker::is_ignored` 只排除不可见/最小化、Shell 桌面任务栏类、`WS_EX_TRANSPARENT`；黑底板是 `WS_EX_LAYERED | WS_EX_TOOLWINDOW`（无 `TRANSPARENT`）会被 `window_from_point` 直接命中；未过滤 DWM `is_cloaked`。
- **解决（根因统一）**：新增 `win32::window::is_own_process_window(h)`（比较窗口所属进程 PID 与当前进程 PID）作为**本进程窗口权威判据**在拾取器中使用，覆盖所有现有及未来新增自家窗口，不维护易漏类名清单；`is_internal_class`（`WindowTinter.` 前缀）作跨进程同名前缀兜底；同时过滤 `dwm::is_cloaked`。引擎 `add_target_from_hwnd` 只精确拒绝暗幕自身的面板/底板/宿主/拾取器类名（不误伤同进程测试宿主创建的普通目标窗口）。
- **相关**：S-17；测试 `tests/picker_ignore_test.rs`（本进程黑底板与辅助窗均不被拾取、跨进程记事本正常被选中）。

## P-05 重复拾取已存在目标时提示「已添加并绑定」且未重连
- **状态**：verified（v8.1.4）
- **现象**：再次拾取列表里已停用/未连接的目标，不触发连接却提示新添加并绑定成功。
- **原因**：`engine.add_target_from_hwnd` 重复身份分支直接 `return Ok(existing)`；UI `picker_tick` 对所有 `Ok` 一律提示「已添加并绑定目标窗口」。
- **解决**：重复身份分支自动恢复 `enabled=true`、`try_bind_index` 重连、刷新与抓图；UI 对比调用前后目标数与绑定状态区分 4 种真实文案，重复项自动清除筛选/搜索以定位卡片。
- **相关**：S-17。

## P-06 缩略图纹理缓存按 HWND 只增不减
- **状态**：verified（v8.1.4）
- **现象**：目标窗口反复销毁重开，旧 HWND 对应的 D2D 缩略图位图长期驻留内存。
- **原因**：`drain_queues` 只 `insert` 不清理失效 HWND；`EngineEvent::Thumbnail` 投递时也未校验目标是否仍绑定。
- **解决**：UI 每次 `drain_queues` 仅接收并保留当前 `bound` 卡片 HWND 对应的缩略图；引擎 `WM_APP_SNAPSHOT_RESULT` 发出事件前校验 HWND 仍绑定在当前条目上。
- **残余风险说明（奥卡姆取舍）**：微软 `IsWindow` 文档指出 HWND 会被系统回收；若旧窗口销毁后毫秒内同 HWND 被另一个同样处于绑定状态的新窗口复用，理论上存在极低概率旧图短暂错位（下次刷新即恢复）。`SnapshotWorker` 仅 1 个工作线程且对同 HWND 请求单飞去重，为避免极小概率的视觉问题给整个队列加 generation 管道属于过度设计，故不加。
- **相关**：S-07、S-14、E-1。

## P-07 鼠标移出面板后悬停高亮残留
- **状态**：verified（v8.1.4）
- **原因**：未注册 `TrackMouseEvent(TME_LEAVE)`，也未处理 `WM_MOUSELEAVE`，移出窗口后不再收到 `WM_MOUSEMOVE`。
- **解决**：`WM_MOUSEMOVE` 注册 `TME_LEAVE`（不含缩放拖拽中分支），新增 `WM_MOUSELEAVE` 分支将 `hover_pos` 重置为 `(-1, -1)` 并重绘。
- **相关**：S-14。

## P-08 全局热键 Alt+D 注册失败无提示仍显示可用
- **状态**：verified（v8.1.4）
- **原因**：`let _ = RegisterHotKey(...)` 忽略返回值，界面恒画正常 `Alt + D` 徽章。
- **解决**：记录 `hotkey_registered`；失败时徽章改琥珀色填充/边框与文字「Alt+D 冲突」，并弹出提示「全局热键 Alt+D 已被占用，可用开关或托盘切换」（文案控制在胶囊宽度内完整显示）。
- **相关**：S-18；真实冒烟截图验证琥珀徽章出现（琥珀像素 341 vs 正常 128），释放占用后热键实际生效并落盘。

## P-09 状态恢复防御分支误取消 TOPMOST 且 COLORKEY 未保存
- **状态**：verified（v8.1.4；ULW 深层问题另见 P-14）
- **原因**：`restore_target_state` 在 `!state_captured` 分支调用 `set_target_topmost(h, false)`；原分层窗口只还原 `LWA_ALPHA` 丢失 `LWA_COLORKEY`。
- **解决**：防御分支不再动 TOPMOST；捕获并保存 `original_color_key`、`original_alpha_flags`，在 LWA 窗口上精确还原。
- **相关**：S-07、S-12；测试 `restores_colorkey_alpha_and_preserves_topmost`。

## P-10 单卡「立即重连」执行全局扫描
- **状态**：verified（v8.1.4）
- **原因**：`Action::RebindNow(_i)` 忽略卡片索引直接调用 `rebind_scan_now()`。
- **解决**：新增 `engine.rebind_index_now(idx)`（已绑定则刷新对齐与抓图，未绑定则单卡 `try_bind_index`），UI 提示该卡名称与真实结果。
- **相关**：S-07、S-10。

## P-11 （候选误报）自动重绑成功后不抓缩略图
- **状态**：rejected（2027-01-01 核实排除）
- **复核证据**：`auto_bind_tick`（`src/core/engine.rs`）调用 `try_bind_index(i)`，其成功路径末尾已执行 `self.queue_snapshot(idx)`。不存在该缺陷，记录于此防止后续走查重复立案。

## P-12 连点「检查更新」并发启动多个检查线程
- **状态**：verified（v8.1.4）
- **解决**：`NativeApp` 增加 `checking_update` 守卫，收到 `UpdateMsg::Checked` 后复位；检查中与下载中均忽略重复触发。
- **相关**：S-11、SM-2。

## P-13 输入框只截断单次片段未限制缓冲区总长
- **状态**：verified（v8.1.4）
- **现象**：别名框已有 50 个字符时再粘贴 50 个字符，缓冲区长度变成 100，突破 60 字上限。
- **原因**：`insert_text` 对输入片段 `.take(60)`，未按「剩余额度 `60 - 当前总长`」截取；`cursor_char` 也未夹取到合法范围。
- **解决**：纯函数 `insert_capped_text` 按剩余额度截取并过滤控制字符、夹取光标；`engine.set_alias` 增加 `.chars().take(60)` 服务端兜底。
- **相关**：S-13、E-3；单测 `insert_capped_text_limits_total_length_and_utf8_boundaries`。

## P-14 对纯 UpdateLayeredWindow 窗口调 SetLayeredWindowAttributes 锁死逐像素渲染
- **状态**：verified（v8.1.4）
- **现象**：原生分层窗口若用 `UpdateLayeredWindow`（逐像素 alpha）渲染，一旦被暗幕压暗，**后续目标自身的 ULW 绘制全部失败**；即使用户暂停压暗把 alpha 拉回 255 也依旧失效，直到退出软件且重开目标进程。
- **权威证据**：
  1. 微软官方 `SetLayeredWindowAttributes` 备注原文：「一旦为分层窗口调用 `SetLayeredWindowAttributes`，后续的 `UpdateLayeredWindow` 调用将失败，直到清除并再次设置分层样式位。」
  2. 微软官方 `GetLayeredWindowAttributes` 备注原文：「如果分层窗口是使用 `UpdateLayeredWindow` 设置的，则函数将失败。」
  3. 本机实测探针：初始 ULW `true` → 调 `SetLayeredWindowAttributes` 后 ULW `false` → 不清位仅恢复 alpha 仍 `false` → **清除并重新设置 `WS_EX_LAYERED` 后 ULW 恢复 `true`**；纯 ULW 窗口 `GetLayeredWindowAttributes` 实测返回失败。
- **根因**：把「LWA 常量 alpha/色键分层」和「ULW 逐像素分层」两种互斥范式混为一谈，所有恢复原亮度的路径（暂停、0% 压暗、解绑、退出）都各自调 `set_target_alpha(255)`，每次都重复施加 LWA 锁。
- **解决（单一收敛入口）**：
  - 捕获时用 `GetLayeredWindowAttributes` 是否成功记录 `original_uses_lwa`；
  - 新建唯一原外观还原函数 `restore_layered_state_only`，所有恢复原透明度路径（`sync` 中 `desired.alpha >= restore_alpha` 分支、`restore_target_state`）统一调用：非原分层去 `WS_EX_LAYERED`；原 LWA 还原原 flags/colorkey/alpha；纯 ULW 清位+重设 `WS_EX_LAYERED` 解锁且不再调 SetLayeredWindowAttributes；
  - `TargetState::compute` 改为 `alpha_from_dim_percent(dim).min(restore_alpha)`（只降不升，dim 0% 自然等价于恢复原亮度）；
  - 所有恢复分支 Win32 失败均记录日志（对齐 `effect_applier` 文件头契约）。
- **已知设计边界**：压暗进行中 ULW 窗口仍需临时借用 LWA 常量 alpha（否则无法压暗全屏不透明像素），但暂停/回零/解绑/退出均保证解锁恢复。
- **相关**：S-04、S-07、S-13；测试 `pure_ulw_window_recovers_on_pause_and_on_restore`（真实 ULW 窗口验证压暗锁死→暂停恢复→再压暗→解绑恢复全链）。

## P-15 更新脚本与 staging 留在安装目录造成垃圾残留且替换非原子
- **状态**：verified（v8.1.4）
- **现象与证据**：
  - 本机 `D:\Tool\WindowTinter\update\` 实测残留 12 月旧版 `WindowTinter.exe.bak`（870,853 字节）及旧 `staging`。
  - 从 SoftwareManager PYZ 提取的 `BUILTIN_EXCLUDES` 常量为 `logs/**`、`cache/**`、`**/.git/**`、`**/*.log`、`**/*.tmp`、`**/*.lock`、`**/*.bak`、`**/~$*`——**不含 `update/**`**；其绑定目录原地更新采用「暂存新目录 → 旧目录改名备份 → 暂存目录落回原位」并迁移 preserve/额外文件（`app_manager.engine` `_install_bound_in_place` 字节码字符串证据）。
- **解决（奥卡姆收敛）**：
  - 脚本 `apply.ps1`、日志 `update.log` 与下载/解压 staging 全部移到 `%TEMP%\WindowTinter.Update\`（固定文件名覆盖，安装目录零脚本/安装包残留；`D:\Tool\WindowTinter\update\` 现存文件为旧版历史残留，当前代码不再读写）；v8.1.8 起生产实例路径不变，非生产实例由 `InstanceScope` 派生 `%TEMP%\WindowTinter.Update.<清洗后实例名>`（非 ASCII 字母数字字符替换为 `_`，如实例名 `WindowTinter.UiDemo` → 目录 `WindowTinter.Update.WindowTinter_UiDemo`、互斥体 `Local\WindowTinter.Update.WindowTinter_UiDemo.UpdateApply`）并隔离脚本互斥体，避免与正式实例争用同一更新资源；
  - 替换临时文件固定为安装目录下 `WindowTinter.new.tmp`（同卷满足 `ReplaceFile` 约束，`.tmp` 后缀被 SoftwareManager 内置排除，脚本 `finally` 强制清理）；
  - 备份固定为 `WindowTinter.exe.bak`（`.bak` 命中内置排除，固定一份覆盖不累积）。
- **相关**：S-15、S-11；P-01。

## P-16 ShellExecuteW 与恢复路径返回值丢弃（同根因「副作用静默」收尾）
- **状态**：verified（v8.1.4）
- **原因**：「打开配置目录」「打开 GitHub」忽略 `ShellExecuteW` 返回值（微软官方规范：返回值 `> 32` 才表示成功）；`restore_target_state` 有 4 处 `let _ =` 丢弃 `SetLayeredWindowAttributes` / `set_window_ex_style` / `set_window_pos` 结果，违背 `effect_applier` 文件头「任何 Win32 失败只记录」的自身契约。
- **解决**：`ShellExecuteW` 返回值 `<= 32` 时在底部提示胶囊显示错误码；`restore_layered_state_only` / `restore_target_state` 全部 Win32 写失败记录日志。
- **相关**：S-12、S-16。

## P-17 外部终止请求与 Alt+F4 用户关闭混为一谈，WM_CLOSE 一律最小化到托盘导致超时强杀
- **状态**：verified（v8.1.5）
- **现象与权威/实测证据**：
  1. 本机 `settings.json` 为 `MinimizeToTray: true`（默认即 `true`），旧 `WM_CLOSE` 无条件走 `request_close()` → `hide_panel()`，进程不退出，`engine.shutdown()` 不执行。
  2. SoftwareManager `app_manager.platform_win` 字节码字符串实证：进程停止策略为「**先普通 taskkill（请求 GUI 正常关闭）→ 超时后强制结束**」。普通 `taskkill /PID`（不带 `/F`）实测返回 `rc=0`（「成功: 给进程发送了终止信号」），即投递 `WM_CLOSE`。
  3. 微软官方《重启管理器 - 应用程序指南》：「重启管理器还会为**未在处理 WM_ENDSESSION 时关闭**的 GUI 应用发送 WM_CLOSE 消息」；微软官方 `WM_ENDSESSION`/`WM_QUERYENDSESSION` 文档要求收到 `WM_QUERYENDSESSION` 立即返回 TRUE，将清理延后到 `WM_ENDSESSION`。
  4. v8.1.4 隔离实例实测（PID 34876）：模拟关机序列（`WM_QUERYENDSESSION` 返回 1 → `WM_ENDSESSION(1,LOGOFF)` → 补发 `WM_CLOSE`）1.5s 后 `alive=True`；普通 `taskkill /PID` 后 1.5s 仍 `alive=True`。
- **根因**：自绘最小化按钮（`Action::HidePanel → hide_panel`）本就不依赖 `WM_CLOSE`，但 `WM_CLOSE` 被当成「用户点关闭」处理；同时缺失 `WM_SYSCOMMAND(SC_CLOSE)` 单独分流与 `WM_QUERYENDSESSION`/`WM_ENDSESSION` 关机契约处理。
- **解决（统一关闭语义分流，见报告 R-T4 真值表）**：
  - `WM_SYSCOMMAND` 且 `(wparam & 0xFFF0) == SC_CLOSE`（Alt+F4 / 系统菜单关闭）→ `request_close()`（保留 `minimize_to_tray` 偏好），不调 DefWindowProc 以免派生 `WM_CLOSE`；
  - 纯外部 `WM_CLOSE`（普通 taskkill、任务管理器对可见窗口结束任务、重启管理器补发）→ `quit_now()`（先 `engine.shutdown` 还原目标 alpha/底板/解锁 ULW 再退出）；
  - `WM_QUERYENDSESSION` 立即返回 `LRESULT(1)`；`WM_ENDSESSION` 在 `wparam != 0` 时 `quit_now()`。
- **实测回归（v8.1.5 探针）**：`Alt+F4/SC_CLOSE` → `alive=True, visible=False`；普通 `taskkill /PID` → 1.2s 内退出；仅 `WM_QUERYENDSESSION + WM_ENDSESSION` → 1.2s 内退出。
- **已知残余边界（不过度设计）**：面板已隐藏到托盘（不可见窗口）时在任务管理器点「结束任务」，微软工程师实测证实 Task Manager 直接 `TerminateProcess`（不发消息、不可拦截）。该场景由 P-18 的下次启动自愈兜底。
- **相关**：S-11、S-15、S-16、C-04；P-18。

## P-18 强杀/断电后目标窗口残留 LWA 半透明，重启重绑把残留 alpha 误当「原始状态」
- **状态**：verified（v8.1.5）
- **跨进程实测铁证**：父进程建测试窗口（消息泵正常驱动），子进程对该窗口设置 `WS_EX_LAYERED` + `SetLayeredWindowAttributes(alpha=128)` 后直接 `os._exit(1)`（无任何清理）：父进程读取仍为 `ex_has_layered=True, GetLWA ok=1, alpha=128, flags=0x2`。LWA 属性属于目标窗口本身，不随压暗进程消亡清除。
- **连锁后果**：一旦被 SoftwareManager 守卫强杀、任务管理器强杀或断电，目标进程（如常驻 IDE/终端/explorer）未重启，下次暗幕启动 `try_bind_index → capture_original_state` 会把残留的 `WS_EX_LAYERED` 和 `alpha=128` 捕获为 `original_layered=true, original_alpha=128`；此后暂停全局、dim=0%、解绑、退出都只能回到 128，**永远恢复不到 255**，形成二次永久污染。
- **官方契约证据**：微软 `SetPropW` 文档明确 `hData`（句柄参数）「The data handle can identify any value useful to the application」（可传任意应用自定义值，不要求真内核句柄），且受 UIPI 约束（同级或低完整性窗口可写，被拦截时错误码 5）——与 `SetLayeredWindowAttributes` 权限边界完全一致；`RemovePropW` 文档明确只能移除本进程添加的同名属性。本机跨进程 `SetProp`→子进程 `os._exit`→父进程 `GetProp` 探针读回 56 位整数 `0xa500112233c801` 逐位一致。
- **拒绝的更复杂方案**：外部看门狗守护进程（违背奥卡姆）、`%TEMP%` 磁盘恢复清单文件（需额外做 PID+窗口类名对账防 HWND 复用误还原，且崩溃时文件写一致性难保证）。
- **解决（挂在窗口自身的 56 位快照）**：
  - `effect_applier::sync` 在真正进入压暗分支前 `mark_dim_guard`（仅未打标且 `state_captured` 时写一次），把打标前 `original_layered / original_uses_lwa / LWA flags / original_alpha / original_color_key` 编码进 `WindowTinter.DimGuard.v1` 属性；
  - 唯一恢复入口 `restore_layered_state_only` 入口统一 `RemovePropW` 清标（暂停、dim=0、解绑、正常退出全覆盖）；
  - `capture_original_state` 开头发现非空属性且魔数 `0xA5` 校验通过时，按解码出的原状态驱动同一恢复函数把窗口恢复干净并清标，随后继续正常窗口状态捕获。
- **测试**：`guard_bit_encoding_roundtrip`、`non_layered_target_recovers_after_unclean_kill_on_rebind`（普通窗口模拟强杀→重绑恢复无 `WS_EX_LAYERED` 并可再次压暗/还原）、`lwa_original_alpha_and_colorkey_survive_unclean_kill`（原 LWA alpha=200+colorkey 窗口残留 127 后重绑仍恢复 200 与原色键）。
- **相关**：S-04、S-07、S-13；P-14、P-17。

## P-19 边框拖拽缩放后鼠标移入窗口仍显示缩放箭头（用户实测反馈）
- **状态**：verified（v8.1.5）
- **基线实测**：v8.1.4 探针上把真实光标移到右边框（`GetCursorInfo` 得 `0x10011` = `IDC_SIZEWE`），再移到窗口中心，`GetCursorInfo` 仍为 `0x10011`（`is_arrow=False`）。
- **根因（微软官方 `WM_SETCURSOR` 契约佐证）**：文档规定「鼠标在窗口内移动且**未捕获鼠标输入**时发送 `WM_SETCURSOR`；`DefWindowProc` 用其把光标设为箭头（非客户区）或注册类光标（客户区）」。本程序三条同时违反常规链路：① `register_class` 的 `hCursor` 为 `NULL`；② 全工程没有 `WM_SETCURSOR`/`SetCursor` 处理；③ `WM_MOUSEMOVE` 直接 `return 0` 绕过 `DefWindowProc`，加上自管缩放 `SetCapture` 期间系统不发 `WM_SETCURSOR`，松手后光标永远没人切回箭头。
- **解决**：
  - `win32::window::register_class` 统一设置有效默认光标 `IDC_ARROW`（不再为 NULL）；
  - 新增纯函数 `cursor_id_for_ht` 与 `border_hit_ht`（与 `nc_hit_test` 共用同一 6 DIP 阈值，杜绝判据分叉）；
  - `WM_SETCURSOR` 按命中码显式设置箭头/边框光标并返回 `TRUE`（拖拽期间 `resize_ht != 0` 返回 `TRUE` 保持当前光标不被改写）；
  - `WM_MOUSEMOVE` 非拖拽分支显式刷新光标；`WM_LBUTTONUP`/`WM_CAPTURECHANGED` 结束缩放时立即设回箭头，不等鼠标移动。
- **实测回归**：右边框上仍为 `sizewe=True`，松手后移入窗口中心立即 `is_arrow=True, sizewe=False`。纯函数单测 `interior_and_caption_map_to_arrow_and_border_to_size_cursors`、`border_hit_shared_threshold_keeps_inside_arrow` 通过。
- **相关**：C-04 之外的面板窗口生命周期与 `WM_NCHITTEST` 边缘缩放能力。

## P-20 在线更新预校验失败却拿上一次遗留的陈旧 .bak 覆盖健康程序
- **状态**：verified（v8.1.5）
- **根因**：P-01 修复时把 `catch` 写成「只要 `.bak` 存在就覆盖 `$target`」，未区分「替换已发生后的失败」与「替换尚未发生的前置失败」。若上次更新遗留 `WindowTinter.exe.bak`（如旧版 8.1.3），本次预校验失败（`.new.tmp` 哈希不符、磁盘满 `Copy-Item` 失败）或旧进程 30 秒未退出而 `throw` 时，会把健康的当前 `$target` 覆盖成旧 `.bak`，并尝试再启动一次。
- **同类顺带收敛**：`catch` 中重启逻辑在旧进程仍存活时不应重复拉起（依赖单实例兜底也不如不发起）。
- **解决**：引入单一状态 `$swapped = $false`，仅在 `File.Replace` / `Move-Item` 真正成功后置 `$true`；`catch` 仅当 `$swapped -and (Test-Path $backup)` 才回滚；仅当旧 PID 已不存活时才在 catch 重启 `$target`。
- **测试**：`apply_script_fault_injection_real_host` 扩至 5 组真实系统宿主执行：新增 `D_stale_bak_pre_swap_fail`（预置陈旧 `.bak` + 错误 sha → `$target` 仍为原健康字节且 `.bak` 原封不动）与 `E_old_pid_alive`（旧 PID 存活触发替换前中止 → `$target` 不变、不生成 `.bak`）。全部通过。
- **相关**：S-15、S-11 在线更新；P-01、P-15、P-26。

## P-21 Win10 无 DWM 圆角时回退 `SetWindowRgn` 固定不变导致缩放/DPI 切换裁边
- **状态**：verified（v8.1.5）
- 仅在 `apply_panel_corners`（即 `DWMWA_WINDOW_CORNER_PREFERENCE`）不可用的系统（如 Win10）触发。旧代码只在启动创建固定区域一次，窗口拖拽缩放或跨 DPI `WM_DPICHANGED` 改尺寸后，HRGN 区域仍是旧宽高，窗口右侧/下侧圆角外被裁掉；且原传 16 未按 DPI 缩放。
- **解决**：新增 `region_round_fallback` 标记，在 `WM_SIZE`（非最小化）统一按当前窗口尺寸与 DPI 重算圆角区域（16 DIP 椭圆直径对应约 8 DIP 半径），同步重绘。Win10 路径已通过编译与逻辑验证（本机 Win11 24H2 `apply_panel_corners` 返回 true 不走此分支）。

## P-22 `SnapshotWorker` 的 done/expired 集合无界增长（当时拒改，v8.1.8 已做有界裁剪）
- **状态**：verified（v8.1.8）
- **历史结论（v8.1.4 / v8.1.5 当时按奥卡姆拒改）**：`done` 用于 watchdog 与 worker 结果去重，按每天数百次截屏估算长期驻留增长也在百 KB 量级；当时为防止给并发去重集合引入重入/漏判风险，明确不改。
- **最终解决（v8.1.8 方案 D，提交 `7fc85fd`）**：统一回调边界时顺带将 `done`/`expired` 改为有界集合——`prune_ids` 在长度超过 `ID_SET_LIMIT = 1024` 时按 id 排序取第 `len - ID_SET_KEEP` 名为水位线 `cutoff`，仅保留严格大于 `cutoff` 的 id（`ID_SET_KEEP = 512`）；worker 每完成一个任务后与 watchdog 每周期都执行裁剪。其余集合按各自生命周期收敛：`current` 在任务完成/超时清空，`pending` 按 hwnd 入队/完成移除，`cooldown_until` 在任务完成或冷却到期请求时移除条目，并在 watchdog 周期检测到 `len() > 32` 时清理已到期项。单测 `id_sets_are_bounded_and_keep_recent_ids` 覆盖。既有并发去重语义（`done.insert` 判重、watchdog 超时 `expired` 标记）保持不变。（注：本条由提交 `7fc85fd` 引入，不是方案 F 批次 1；方案 F 批次 1 在 `cfc8609` 为 snapshot 增加的是 `lock_recover`。）

## P-23 刷新按钮图标粗糙折线拼接且「刷新」名不副实（默认宽度调为 376px）
- **状态**：verified（v8.1.6）
- **用户反馈与证据**：默认宽度定为 376px 时用户要求重做刷新按钮，随后指出「刷新按钮都好丑」。回读 `view.rs` 的 `draw_refresh_icon`：用 21 个 `(i32, i32)` 取整坐标点拼 280° 圆弧，且 `polyline` 是逐段调 `DrawLine`（分段端点无圆角连接、拐角鼓包）；箭头两翅偏移 `(-0.35, -0.05)`、`(0.2, 0.3)` 未沿切线对称；描边宽写死 `1.7` 物理像素不随 DPI 缩放。对比原 HTML 设计稿 `ui-design/index.html`，原稿用的是标准单环弯头 SVG 路径，Rust 移植时把矢量路径退化成了整数折线。功能上 `RefreshShots` 只调 `refresh_bound_targets()`（只管已绑定句柄）+ `request_snapshots()`（`try_queue` 在 hwnd 正在抓图时直接丢弃请求，超时后还有 60 秒冷却期一律丢弃），且提示语写死「已刷新目标几何与缩略图」，属于假反馈；抓图尺寸 64×36 小于卡片框 68×40 DIP（高分屏更模糊），`StretchBlt` 默认模式丢像素。
- **方案选型**：先在 HTML 中提供 6 种位置 × 4 种图标造型 × 圆角的可交互对比 Demo（`refresh_button_demo.html`）让用户按真实 376px 面板挑选，用户截图确认「方案 A（右置 92px 图标+文字次按钮）+ 双弧双弯头图标 + 10px 圆角」。
- **解决**：
  - `PANEL_W_DIP = 376`；按钮布局 `92×36 DIP`、圆角 10 DIP，图标框 15 DIP + 间距 6 DIP + 「刷新」`BODY_MED` 居中。
  - `RenderContext::draw_refresh_glyph` 用三次贝塞尔精确拟合 Lucide `refresh-cw` 的两段圆弧与弯头折线，`ID2D1StrokeStyle` 设 `ROUND` 端点与连接、笔画宽随图标框和 DPI 同比缩放；支持绕圆心旋转矩阵角（650ms 缓动，`TIMER_REFRESH_ANIM` 33ms 驱动）。
  - `engine.manual_refresh()`：清失效句柄 → 立即对所有未连接目标 `try_bind_index`（不受 `settings.enabled` 阻断连接与预览，`apply_index` 自身尊重全局开关不偷压暗）→ 刷新几何与效果对齐 → `snapshot_worker.request_fresh` 抓 136×80 缩略图。`SnapshotWorker` 新增 `dirty_after_current` 补抓集合（在途任务完成后自动补抓最新帧）与手动刷新绕过冷却；`capture` 跳过最小化窗口并启用 `HALFTONE` 缩放。
  - `try_bind_index` 补齐 `idx >= self.entries.len()` 越界保护（在离屏预览工具直接改配置列表时实测触发过一次 panic 并顺手根除）。
- **测试与验证**：新增单测 `default_panel_width_is_376_dip_and_fits_toolbar`（v8.1.7 起改为 `default_panel_size_is_360x600_dip_and_fits_toolbar`）；集成测试 `manual_refresh_binds_unbound_even_when_global_paused_and_delivers_thumbs` 在 `start_timers:false` + 全局暂停下验证手动重连、不偷压暗目标、缩略图真实到达。全量 `cargo test --offline` 40/40 通过。`ui_shot` 离屏渲染 96/144 DPI 的常态、悬停、旋转中三态与 `dpi_render_check` 96/120/144 DPI 均通过并人工看图复核。
- **后续尺寸调整（v8.1.7）**：用户最终走查后决定默认尺寸改为 **宽 360 × 高 600 DIP**（`PANEL_W_DIP = 360`、`DEF_H_DIP = 600`），覆盖本条目的 376 默认宽；刷新按钮保持本条目的方案 A + 双弧双弯头 + 10px 圆角不变。

## P-24 同进程集成测试最小化断言偶发失败（WinEvent 跳过自身进程 + 200ms 赌 500ms tick 相位）
- **状态**：verified（v8.1.7）
- **现象与证据**：`effect_engine_end_to_end` 在 `ShowWindow(h1, SW_MINIMIZE)` 后固定 `pump_for(200ms)` 断言 `!IsWindowVisible(plate_hwnd)`，并行全量测试约一半概率失败，单线程或连续重跑又能通过。根因有两层：1) `win32/events.rs` 安装 WinEvent 钩子用 `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS`，而测试目标 `h1` 由测试进程内的 host 线程创建（同进程），最小化/位置 WinEvent 全被系统过滤，永远走不到 `EVT_MINIMIZE_START` 的即时隐藏；2) 兜底路径是 500ms `Ticker` 投递 `WM_APP_TICK` → `tick_now`（`engine.rs` 中对账 `applied.effect_on != expected_on`），而测试只泵 200ms（<500ms），是否隐藏取决于 200ms 是否恰好覆盖一次 tick 相位。还原后断言原先等 700ms（>500ms）所以从不失败，反证了这一机制。
- **结论与原则**：这不是生产引擎缺陷——外部进程目标的 WinEvent 正常送达（最小化即时 `hide_plate` + 16ms `TIMER_WIN_EVENT_FLUSH` 对账），500ms Ticker 只是兜底对账。不要为了迁就测试去改生产钩子的进程过滤策略（否则自家窗口会被高频位置事件灌入）。
- **解决**：测试改为带 1500ms 截止时间的条件轮询（最小化隐藏/还原 alpha=127 满足条件即提前结束），既消除相位随机性又保留真实行为断言。修复后连续 4 轮全量并行 `cargo test --offline` 40/40 通过（当时 40 项；v8.1.8 发布时全量为 47 项：43 lib + 3 core_engine + 1 picker；后续 main 新增 P-26 锁重试单测后为 48 项：44 lib + 3 core_engine + 1 picker）。

## P-25 黑底板每目标常驻全窗口尺寸 DIB 造成内存随目标面积放大；且 UpdateLayeredWindow 不拉伸小位图
- **状态**：verified（v8.1.8）
- **现象与证据**：实测真实目标窗口下 private/WS 随目标数量与面积显著增长：1×1600×900 plate-on 21.89/52.36MB，4×1600×900 达 39.44/85.61MB（峰值 WS 91.05MB）。对照 plate-off（16.88/41.70MB）与 1600×900 面积×4=5.49MB 的差值，定位到 `BlackPlate` 为每个目标缓存 `cached_bmp`（全尺寸 32bpp DIB，4K 窗口约 33MB/个）。
- **实测关键约束**：用 1×1 / 2×2 / 8×8 源位图调 `UpdateLayeredWindow`（psize=300×200）后仅左上角源尺寸区域被绘制，其余保持透明/背景；源位图必须与 `psize` 等大。因此不能用 1×1 纯黑位图替代。
- **解决**：删除 `BlackPlate.cached_bmp/cached_w/cached_h`；`render_solid_black` 只在几何变化需要刷新内容时 `create_black_bitmap(w,h)`，`update_layered_black` 返回后立即 `DeleteObject`（ULW 已把像素拷贝进窗口合成表面）。实测改善：1×1600×900 private 21.89→16.77MB（WS 52.36→47.20MB）；4×1600×900 private 39.44→18.02MB、WS 85.61→64.62MB、峰值 WS 91.05→69.60MB；4×800×600 private 25.04→17.65MB。
- **剩余成本**：DWM 每窗口合成表面（plate on vs off WS 仍约 +5.6MB/1600×900）、固定渲染 DIB 约 0.86MB、缩略图约 43KB/目标、抓图 `PrintWindow` 瞬时峰值与目标面积成正比（抓完即释放）。
- **相关**：`src/core/black_plate.rs`、`src/win32/layered.rs`；内存实测脚本探针（真实窗口宿主 + 隔离配置）。

## P-26 在线更新 ReplaceFile 遇外部进程瞬时共享锁失败，无头 CI 故障注入 B 组误触 `.bak` 断言
- **状态**：verified（本机验收口径：main 全量 48 项 + 更新脚本 6 项并行测试全通过，L1 构建与隔离冒烟通过；远端托管 CI 不作为本地验收前置）
- **现象与证据**：
  - GitHub Actions run `53136651672`（job `Headless gate (windows-latest)`，`windows-latest` 托管 runner）在 `Unit tests (headless)` 步骤失败：`apply_script_fault_injection_real_host` panic 于 `src/update/mod.rs:663` 的 `.bak` 存在性断言，同批 43 项 lib 测试 42 过 1 败。
  - 状态排除法定位是 B（`B_partial_target`）而非 A：A 组在替换前哈希校验即 `throw`，断言 `!bak_exists` 不可能失败；B 组失败时 `$target` 仍为原始字节、`.new.tmp` 已被 `finally` 清理（这两条前置断言均通过），但 `.bak` 不存在——说明脚本在 `$swapped = $true` 之前失败，根本没进入「替换后目标损坏回滚」分支。
  - 本机 PowerShell 用 `[System.IO.File]::Open(..., FileShare.None)` 对目标持锁后调 `[System.IO.File]::Replace` 实测抛「另一个进程正在使用此文件」：`HResult = 0x80070020`（Win32 错误码 `hr -band 0xFFFF = 32`，`ERROR_SHARING_VIOLATION`），脚本状态恰为 `swapped=False, bakExists=False, targetContent=ORIG`，与 CI 现场完全吻合。推断托管 runner 上杀软/Windows Defender 实时扫描或索引器在替换瞬间短时持有 `$target`（或新建句柄同步扫描）导致 `ReplaceFileW` 返回共享冲突。
- **根因（双因叠加）**：
  1. 生产侧：`ReplaceFileW` 对目标文件共享锁冲突（Win32 32，或锁句柄未带删除共享导致的 5 `ERROR_ACCESS_DENIED`）零重试，外部进程百毫秒级瞬时扫描就会被当成致命替换失败。
  2. 测试侧：故障注入测试只根据模式名推断 `.bak` 必然存在/不存在，未考虑「B 在替换前就失败」这一第三态；且断言不打印 `update.log`，CI 失败后无法直接看到脚本内捕获的异常文本；测试名 `..._always_rolls_back` 与 P-20 后「仅替换后回滚」语义不符，注释还写「3 种故障注入」（实际已扩为 A–E 5 组）。
- **解决（最小侵入）**：
  - `build_apply_script_body` 中原子替换块（`[System.IO.File]::Replace` 或目标不存在时的 `Move-Item`）包入 `for ($swapTry = 1; $swapTry -le 10; $swapTry++)` 有限重试循环：捕获异常后沿 `InnerException` 链走到最内层取 `HResult`，仅当低 16 位 Win32 错误码为 `32`（共享冲突）或 `5`（拒绝访问）且 `$swapTry -lt 10` 时 `Start-Sleep -Milliseconds 200` 重试；其余错误码或第 10 次仍失败立即 `throw` 交给原外层 `catch`。
  - 重试全部失败且 `$swapped` 仍为 `$false` 时，外层 `catch` 严格遵循 P-20（不拿 `.bak` 覆盖健康 `$target`、不重启新副本），语义不回退。`$swapped = $true` 只在替换成功后执行，位于循环之外。
  - 单测改名 `apply_script_verifies_before_swap_and_rolls_back_after_swap` 并新增静态断言 `$swapTry -ge 10` 与 `$code -ne 32 -and $code -ne 5`；故障注入测试注释改为准确的 A–E 说明，全部失败断言输出 `update.log` 文本，A/B 的 `.bak` 断言收敛为 `assert_eq!(bak_exists, mode == "B_partial_target", ...)`；新增 `apply_script_retries_transient_target_lock`（Rust `OpenOptionsExt::share_mode(0)` 独占锁目标 exe 1 秒由线程释放，验证脚本重试后替换成功、`.bak` 等于原字节、无 `.new.tmp` 残留）。
- **测试互斥体隔离教训**：更新脚本开头 `$mutex.WaitOne(0)` 抢不到互斥体直接 `exit 0`。新增测试若与 `apply_script_fault_injection_real_host` 并行共用默认 `Local\WindowTinter.UpdateApply` 互斥体，会直接退出码 0 而不做任何替换（造成假通过或假失败）。因此新测试显式使用独立互斥体 `Local\WindowTinter.UpdateApply.LockRetryTest`；**后续任何新增并行执行 `apply.ps1` 的测试都必须使用独立更新互斥体名**。
- **相关**：P-01、P-15、P-20；S-15、SM-2；`docs/10-testing.md`。
