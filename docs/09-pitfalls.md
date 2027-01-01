# 09 坑库（Pitfalls）

> 维护规则：每个条目编号递增（P-xx），记录现象 / 原因 / 解决 / 预防 / 相关；状态流转 `open → fixed → verified`（误报假设记 `rejected` 并写证据，防止后续重复立案）。
> 本轮来源：`scenario-walkthrough` v3 场景走查（v8.1.3 基线）与根因复审（v8.1.4）。

## P-01 更新脚本替换中途失败留下残缺 exe 且不回滚
- **状态**：verified（v8.1.4）
- **现象**：在线更新替换 exe 时若中途失败并在 `$target` 留下残缺文件，`catch` 分支不恢复备份，磁盘留下损坏的 `WindowTinter.exe` 且不重启。
- **原因**：脚本先用 `Copy-Item $src $target` 直接覆盖正式文件再校验哈希；回滚条件写成 `if ((Test-Path $backup) -and -not (Test-Path $target))`——只要目标文件存在（哪怕是残缺文件）就跳过回滚。
- **解决**：改为先复制到同目录临时文件 `WindowTinter.new.tmp` 并校验 size + SHA256；通过后使用 `[System.IO.File]::Replace($tmpTarget, $target, $backup)`（底层 Win32 `ReplaceFileW`）单次原子替换并生成备份；`catch` 中只要 `$backup` 存在就**无条件覆盖 `$target`** 并重启。
- **证据与预防**：微软 `ReplaceFileW` 文档（`ERROR_UNABLE_TO_MOVE_REPLACEMENT_2` 1177 表示替换文件已让位到备份但替换未完成）；同目录临时文件保证与目标同卷（本机安装目录在 D: 盘而 `%TEMP%` 在 C: 盘，跨卷调用 ReplaceFile 必失败）。预防：禁止「先覆盖正式文件、后校验」和「目标存在即不回滚」写法。
- **相关**：S-15、SM-2；测试 `update::tests::apply_script_fault_injection_real_host`（真实脚本宿主跑 A 哈希不符 / B 替换后目标损坏注入 / C 正常替换三组用例）。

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
  - 脚本 `apply.ps1`、日志 `update.log` 与下载/解压 staging 全部移到 `%TEMP%\WindowTinter.Update\`（固定文件名覆盖，安装目录零脚本/安装包残留）；
  - 替换临时文件固定为安装目录下 `WindowTinter.new.tmp`（同卷满足 `ReplaceFile` 约束，`.tmp` 后缀被 SoftwareManager 内置排除，脚本 `finally` 强制清理）；
  - 备份固定为 `WindowTinter.exe.bak`（`.bak` 命中内置排除，固定一份覆盖不累积）。
- **相关**：S-15、S-11；P-01。

## P-16 ShellExecuteW 与恢复路径返回值丢弃（同根因「副作用静默」收尾）
- **状态**：verified（v8.1.4）
- **原因**：「打开配置目录」「打开 GitHub」忽略 `ShellExecuteW` 返回值（微软官方规范：返回值 `> 32` 才表示成功）；`restore_target_state` 有 4 处 `let _ =` 丢弃 `SetLayeredWindowAttributes` / `set_window_ex_style` / `set_window_pos` 结果，违背 `effect_applier` 文件头「任何 Win32 失败只记录」的自身契约。
- **解决**：`ShellExecuteW` 返回值 `<= 32` 时在底部提示胶囊显示错误码；`restore_layered_state_only` / `restore_target_state` 全部 Win32 写失败记录日志。
- **相关**：S-12、S-16。
