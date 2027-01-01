# WindowTinter 场景走查报告（第 1–3 轮，历史归档）

> **归档状态（2027-01-01 校验，当前基线 v8.1.8）**：本文记录 v8.1.3→v8.1.5 三轮走查与修复的历史快照，已冻结；文中测试数量（30/38/40 项）、作为当前实现依据的覆盖范围以及部分“明确不改”的取舍结论均为各历史时点状态。当前实现与结论以源码、`docs/09-pitfalls.md`、`CHANGELOG.md`、`docs/10-testing.md` 为准。
>
> **后续勘误（v8.1.6–v8.1.8）**：
> - 第 2 轮“P-01 catch 只要 `.bak` 存在就回滚”的规则已被 v8.1.5 P-20 收紧为仅 `$swapped = $true` 时回滚，最终口径见 `docs/09-pitfalls.md` P-01/P-20。
> - P-22（`SnapshotWorker` 的 `done`/`expired` 集合）在本报告第 3 轮记为 rejected（当时不改），v8.1.8 已改为有界裁剪（`prune_ids`，上限 1024 / 保留最新 512）并补单测，见 P-22 与 `src/core/snapshot.rs`。
> - v8.1.8 发布时全量测试为 47 项（43 lib + 3 core_engine + 1 picker）；后续 main 新增 P-26 替换临时锁重试单测后为 48 项（44 lib + 3 core_engine + 1 picker），该重试未包含在 v8.1.8 发布包内。边界收口、拾取坐标显式化、InstanceScope、内存优化（P-25）与验证门禁见 `CHANGELOG.md` v8.1.8，未发布增量见其「未发布（main）」节。
> - 第 1–3 轮中的 `文件:行号` 引用为历史代码位置，已随重构变化，应以当前源码为准。

> 基线：v8.1.3（提交 `8d7348b`），纯 Rust Win32 + D2D/DWrite 版「暗幕」。
> 方法：`scenario-walkthrough` v3；素材 S-01～S-18（见 `scenarios.md`），能力 C-01～C-28（见 `capabilities.md`）。
> 走查方式：深度链逐层 Read 源码并核对 `文件:行号`；候选问题先列假设再回读代码证伪/证实。

## 1. 总体结论

- **18 条素材剧本**：核心渲染、压暗/黑底板计算（R-T1/R-T2）、多显示器负坐标恢复（R-T3）、单实例互斥、UIPI 提权只告警不崩溃、60 字符 UTF-8 安全截断、断网检查失败不置卡死等链路**通顺**。
- 发现 **🔴 真缺陷 3 条**（P-01、P-02、P-04）、**🟡 UX/资源/边界问题 7 条**（P-03、P-05、P-06、P-07、P-08、P-09、P-10）、**⚪ 极低 1 条**（P-12），**合计确认 11 项**。
- 另提出 3 个候选假设，经代码复核**证伪排除**（P-11 自动重绑缩略图、过滤索引错绑、恢复按钮被整卡 Hit 覆盖）。
- 若 3 个 🔴 全部修复且回归全绿，可按停止准则进入第 2 轮走查。

## 2. 问题清单（按风险分 L×I 降序）

| 编号 | 级别 | 位置（文件:行号） | S-ID / 受影响链路 | L×I | 问题与影响 |
|---|---|---|---|---|---|
| P-01 | 🔴 真缺陷 | `src/update/mod.rs:415-418`（先直接覆盖 `$target` 再校验）、`src/update/mod.rs:425`（`catch` 仅当 `-not (Test-Path $target)` 才回滚） | S-15 / SM-2（C-25,C-26）：更新替换失败回滚 | 4×5=**20** | 替换中途失败若在 `$target` 留下残缺文件，`$target` 存在导致 `catch` **不回滚 `.bak`**，磁盘留下损坏 exe 且不再启动。修复前必须先复制到临时文件校验通过再原子替换，且 `catch` 只要 `.bak` 存在就强制覆盖回滚。 |
| P-02 | 🔴 真缺陷 | `src/domain/settings.rs:280-285`（`save_to` 丢弃 `write_bytes_atomic` 错误）、`settings.rs:287-319`（`apply_start_with_windows` 忽略注册表返回值）、`src/core/engine.rs:482-484,675,727,798` | S-16 / S-01（C-11,C-15,C-22）：配置与自启持久化 | 4×4=**16** | exe 目录无写权限（如只读 Program Files）或磁盘满时，写盘失败完全静默，UI 仍弹「已切换黑底板」「已开启开机自启」等成功提示；重启后参数全部回退，自启也未真正写入。 |
| P-04 | 🔴 真缺陷 | `src/ui/picker.rs:442-455`（`is_ignored` 未排除 `WindowTinter.BlackPlate` 与 cloaked），`picker.rs:220` 起 `window_at_cursor` | S-17（C-06,C-07,C-08）：准星拾取目标 | 3×5=**15** | 黑底板为 `WS_EX_LAYERED | WS_EX_TOOLWINDOW`（无 `WS_EX_TRANSPARENT`），`window_from_point` 直接命中底板时不会被忽略，用户悬停底板边缘会拾取到自家的黑底板窗口；DWM cloaked 隐藏窗口（如 UWP 后台幽灵窗）也未过滤。 |
| P-03 | 🟡 UX/状态 | `src/native_ui/state.rs:853-854`（仅 `== Some(i)` 置 `None`） | S-08（C-18,C-21）：删除第 i 张卡 | 4×3=**12** | 若当前展开/选中的是排在后面的卡 `j > i`，删除 i 后原卡下标变为 `j-1`，而 `expanded`/`selected` 仍是 `j` → 展开态串到另一张无关卡上。 |
| P-05 | 🟡 UX/行为 | `src/core/engine.rs:716-718`（重复身份直接 `return Ok(existing)` 不重连）、`state.rs:970-977`（恒提示「已添加并绑定目标窗口」） | S-17（C-07,C-08）：重复拾取已在列表的窗口 | 4×3=**12** | 已停用/未连接的旧目标被再次拾取时不触发重连，却提示「已添加并绑定」，承诺与实际不符。 |
| P-06 | 🟡 资源 | `src/native_ui/state.rs:508-514`（`drain_queues` 只 `insert` 从不清理） | S-14 / S-07 / E-1（C-17,C-18）：缩略图纹理生命周期 | 4×3=**12** | 目标窗口反复关闭重开、HWND 频繁变化时，`self.thumbs` 中失效 HWND 的 D2D 位图永远驻留，长期挂机内存缓慢增长。 |
| P-07 | 🟡 UX | `src/native_ui/state.rs:1146`（`WM_MOUSEMOVE` 无 `TrackMouseEvent(TME_LEAVE)`，`handle_message` 无 `WM_MOUSELEAVE`） | S-14（C-01,C-27）：鼠标移出窗口 | 5×2=**10** | 鼠标从按钮/滑块直接移出面板外时不再收到 `WM_MOUSEMOVE`，`hover_pos` 停留在旧坐标，悬停高亮残留不消退。 |
| P-08 | 🟡 UX | `src/native_ui/state.rs:326`（`let _ = RegisterHotKey(...)` 忽略返回值）、`src/native_ui/view.rs:294-299`（恒画正常 `Alt + D` 徽章） | S-18（C-05,C-10）：全局热键被其他程序占用 | 3×3=**9** | 另一软件已占用 `Alt+D` 时注册失败，主面板仍展示可用的 `Alt + D` 徽章，用户按键无反应也不知原因。 |
| P-09 | 🟡 边界还原 | `src/core/effect_applier.rs:204-209`（`!state_captured` 防御分支强取消 `topmost`）、`effect_applier.rs:185-194,217-220`（未保存/还原 `LWA_COLORKEY` 色键与 flags） | S-07 / S-12（C-08,C-28）：异常路径状态还原 | 2×4=**8** | 正常路径都会先 `capture_original_state`（`engine.rs:912`），防御分支实际难触发但逻辑有误；原本带 `LWA_COLORKEY` 的原生分层窗口（部分播放器/Overlay 工具）恢复 alpha 时只传 `LWA_ALPHA` 会冲掉原色键或色键失效。 |
| P-10 | 🟡 UX/行为 | `src/native_ui/state.rs:858-861`（`Action::RebindNow(_i)` 忽略索引调全局 `rebind_scan_now`） | S-07 / S-10（C-08,C-09）：单卡「立即重连」按钮 | 4×2=**8** | 点某一张离线卡的重连，却扫描并重绑所有离线卡，提示「新绑定了 N 个窗口」让用户误以为只是这张卡的结果。 |
| P-12 | ⚪ 极低 | `src/native_ui/state.rs:989-992`（`start_update_check` 只判 `downloading` 不判 `checking`） | S-11 / SM-2（C-25）：连点「检查更新」 | 2×2=**4** | 连点会并发启动多个后台检查线程（每线程 15s 超时），结果后到先覆盖，浪费连接但无数据破坏。顺手加 `checking` 守卫消除。 |

## 3. 候选假设证伪记录（走查防误报）

1. **P-11 候选「自动重绑成功后不抓缩略图」→ 证伪**：`auto_bind_tick`（`engine.rs:1098`）调用 `try_bind_index(i)`，其成功路径末尾 `engine.rs:931` 已调用 `self.queue_snapshot(idx)`，且 `add_target_from_hwnd` 也在 730 行抓图。原 `SM-1` 第 5 问中的怀疑不成立。
2. **过滤/搜索列表下标错绑候选 → 证伪**：`view.rs` 所有卡片按钮 Hit（`ToggleEnabled` / `ToggleCardBackdrop` / `RemoveCard` 等）全部传 `c.index`（`engine.targets()` 返回的真实索引），非过滤后的循环序号。
3. **黑底板整卡点击覆盖「恢复与全局同步」候选 → 证伪**：`plate_sync_btn`（`view.rs:639`）晚于 `db.plate_box`（`view.rs:632`）push 进 `hits`，点击分发用 `hits.iter().rev()`，恢复按钮优先命中。

## 4. 覆盖矩阵结论

- 6 个模块行 × 9 类场景列无整行/整列空白；`—` 格均有架构理由（列表纯单 UI 线程串行、无多账号角色体系等）。
- L4～L9 均有至少 1 条真实素材覆盖：L4=S-07/08，L5=S-09，L6=S-10/11，L7=S-12（映射 Windows UIPI 完整性级别差异），L8=S-02/13/14，L9=S-15/16。
- 本轮暴露的新覆盖盲点（已纳入对应 S-ID 预期并在回归时实跑）：
  - S-15 必须测「`$target` 已存在残缺文件」这一分支，而不只是测「`$target` 不存在」。
  - S-17 必须用真实存在的黑底板窗口与 cloaked 窗口测试，而非仅看代码黑名单。

## 5. 良好点（核实确认）

- 纯 `WS_POPUP` 根除系统强绑 `WS_EX_WINDOWEDGE` 白边，手动边缘缩放带最小尺寸与捕获释放保护。
- 渲染目标重建时同步清空画刷缓存与缩略图位图缓存并重新抓图，避免跨 `ID2D1RenderTarget` 资源失效。
- 原子写盘用 `.tmp` + `fs::rename`（`MOVEFILE_REPLACE_EXISTING`）不先删原文件；旧配置迁移保留 `.bak` 兼容 SoftwareManager 同步规范。
- 更新器已实现 size + SHA256 双重校验、镜像回退、系统代理/环境代理自适应（修复过真实断代理失败问题）。

## 6. 结论三问

1. **走完了吗？** 深度链（S-01/04/05/06/07/08/09/10/11/13/14/15/16/17）已逐行核对代码链路与状态机；真实机器交互回归在修复后统一执行。
2. **发现的都是真问题吗？** 11 项均有精确 `文件:行号` 代码证据；3 项疑似问题经回读代码主动证伪剔除，未充数。
3. **现在能发版吗？** 未修复 P-01/P-02/P-04 前不建议再推正式发版；修复 + 单测/故障注入/真机冒烟全绿后发 `v8.1.4`。

---

# 第 2 轮：根因复审（奥卡姆剃刀）与全局同类收敛

> 触发：用户要求按奥卡姆剃刀复审第 1 轮修复结论，解决根因、覆盖同类型问题，并以搜索调研与硬证据为准。
> 复审结果：**推翻了 1 项关键修复结论的完整性（原 P-09 分层状态还原不彻底）、升级了 2 项修复方案（P-01 原子替换、P-06 缓存一致性的取舍边界），发现并修正了 1 处我方新补丁引入的规则分叉（自身窗口类名两处写法不一），补齐了同根因蔓延面与 1 个新边界缺陷（P-13）。**

## 1. 被证据推翻/升级的原结论对照

| 原结论/原改法 | 新证据（外部权威 + 本机实测） | 根因与收敛后的统一方案 |
|---|---|---|
| 原 P-09：保存还原 `LWA_COLORKEY`/`LWA_ALPHA` 并去掉防御分支 topmost 修改即完整还原 | ① 微软 `SetLayeredWindowAttributes` 官方备注：一旦调用，后续 `UpdateLayeredWindow` 全部失败，直到清除并重新设置分层样式位；② 微软 `GetLayeredWindowAttributes` 官方备注：纯 ULW 窗口调用此函数会失败；③ 本机 Rust 探针实测：纯 ULW 窗口初始 ULW=`true`，调 `SetLayeredWindowAttributes` 后 ULW=`false`，仅还原 alpha 不清位仍 `false`，清除重设 `WS_EX_LAYERED` 后 ULW 恢复 `true` | **P-14**：用 `GetLayeredWindowAttributes` 成功/失败区分 LWA 与 ULW 范式，合并为一个唯一原外观恢复函数 `restore_layered_state_only`（LWA 精确还原 flags/key/alpha；ULW 清位重设 `WS_EX_LAYERED` 解锁不再调 LWA；非原分层直接摘 `WS_EX_LAYERED`）；所有恢复原透明度路径（暂停/0% 压暗/解绑/退出）都收口到它，且 `alpha = min(压暗alpha, restore_alpha)` 只降不升 |
| 原 P-01 改法：先 `Copy-Item` 备份、`Move-Item` 覆盖再校验 | 微软 `ReplaceFileW` 文档：单函数组合替换+备份，保留原 DACL/创建时间/属性；错误码 1176/1177 明确部分让位场景 | **P-01**：`[System.IO.File]::Replace` 单次原子替换；`.new.tmp` 先校验 size/SHA256；catch 只要 `.bak` 在就强制覆盖回滚。真机脚本测试验证 `.bak` 逐字节等于原 exe |
| 原 P-01/P-15：更新脚本与 staging 放安装目录 `update/` | ① 本机磁盘实证 `D:/Tool/WindowTinter/update/` 残留 12 月 14 日旧 `WindowTinter.exe.bak`（870,853B）；② SoftwareManager PYZ 提取 `BUILTIN_EXCLUDES = ('logs/**','cache/**','**/.git/**','**/*.log','**/*.tmp','**/*.lock','**/*.bak','**/~$*')` **不含 `update/`**；③ 其 `_install_bound_in_place` 用整目录改名交换（字节码字符串证据）；④ 本机安装目录在 **D:**、TEMP 在 **C:**，跨卷不可 ReplaceFile | 脚本、日志、staging 全部放 `%TEMP%\WindowTinter.Update\`（跨卷但脚本不执行跨卷原子替换）；临时替换文件用安装目录下固定名 `WindowTinter.new.tmp`（同卷 + `.tmp` 后缀命中 SoftwareManager 排除规则） |
| 我方 P-04 新补丁造成的分叉：`picker.rs` 写死 4 个类名 `matches!`，`engine.rs` 写 `starts_with("WindowTinter.")` | 同一提交内两处规则不一致；后续若加第 5 个自家窗口类就会漏过滤 | 本进程窗口身份统一用 PID 比对 `is_own_process_window`（覆盖所有现有与未来自家窗口），类前缀兜底收敛在单一函数 `is_internal_class`；分层职责：拾取器 UI 层按 PID 广排除，引擎 API 层只精确拒自身 UI 类名（避免误伤同进程测试宿主窗口——实测全量测试抓住了这条过度拦截） |
| 原 P-06：`thumbs.retain(live)` 即彻底解决 | 微软 `IsWindow` 文档明确 HWND 会被回收复用；但 `SnapshotWorker` 单线程且同 HWND 单飞去重 | 保留轻量 `live` 过滤 + 引擎投递前 `find_index_by_hwnd` 存活校验；**明确拒绝过度设计**（不给单线程队列加 generation 标签管道），在坑库中如实记录极低概率毫秒级 HWND 复用残余风险 |

## 2. 同根因蔓延面与第 2 轮探索新发现

- **副作用静默根因蔓延（P-16）**：
  - `ShellExecuteW`（打开配置目录/打开 GitHub）忽略返回值——微软官方文档规定返回值 `> 32` 才代表成功 → 已加 `<= 32` 错误提示。
  - `effect_applier` 文件头承诺「任何 Win32 失败只记录」，但 `restore_target_state` 原有 4 处 `let _ =` 丢弃错误 → 统一恢复函数内全部记录失败日志。
  - 引擎持久化统一走 `save_settings()`（含 `reset_defaults`、`add_target_from_hwnd`、`shutdown` 原先直接调 `save_to` 的漏网点）。
- **E-3 探索新发现 P-13**：`insert_text` 只对单次片段 `.take(60)`，未限制缓冲区总长（50 字再粘贴 50 字可达 100 字），违反 S-13 → 已按剩余额度截取并在 `engine.set_alias` 兜底。
- **明确不做过度重构的部分（奥卡姆保留项）**：
  - P-03 索引映射：核实 `NativeApp` 持久卡片索引只有 `expanded`/`selected`（`EditField` 在 `execute` 前已被 `commit_edit` 清空），故 2 字段纯函数重映射就是完整解，无需把整套 UI 状态改 Stable-ID。
  - P-08 热键冲突：琥珀徽章与提示已消除误导，不加后台定时轮询重试占用热键。

## 3. 第 2/3 轮验证与停止准则判断

- **测试回归（全绿）**：
  - 单元测试 **30 passed / 0 failed**（含真实脚本宿主 `ReplaceFile` 原子替换 + A/B/C 三组故障注入、真实 ULW 分层窗口压暗锁死→暂停解锁→解绑解锁、LWA 色键/TOPMOST 精确还原、60 字总长 UTF-8 边界、写失败 bool 返回、索引重映射、自身窗口 PID 判定）。
  - 集成测试 **3 passed / 0 failed**：`effect_engine_end_to_end`、`save_failure_emits_rate_limited_status_notice`、`picker_ignores_own_process_but_picks_cross_process_window`（跨进程记事本可选中，本进程黑底板与辅助窗均不可选中）。
  - 真实面板 Win32 冒烟（v8.1.4）：热键占用 → 琥珀色「Alt+D 冲突」徽章（琥珀像素 341 vs 正常 128）与提示弹出；释放占用重启 → 真实 Alt+D 切换 `Enabled False -> True` 并落盘；注入写失败（`settings.json.tmp` 目录占位）→ 磁盘 `Enabled` 保持不变、日志记录失败、底部告警弹窗出现；两次实例均经托盘菜单优雅退出。
- **停止准则核对**：
  1. 🔴 真缺陷清零：是（原 P-01/P-02/P-04 全部修复并实测回归）。
  2. 新发现递减：第 1 轮 11 项确认问题 → 根因复审轮新增核心根因缺陷 P-14、边界 P-13 及同类收敛项，逐项以官方文档/本机实测证据闭环修复，未遗留未解 🔴；后续复核未再发现新的 🔴。
  3. 回归全绿：是（单测 + 集成测试 + 真实面板冒烟全绿）。
  4. 探索会话：第 1 轮 E-1/E-2 发现问题已闭环；第 2 轮 E-3/E-4（输入边界、异步队列、持久化蔓延、范式恢复）发现的问题亦全部闭环或给出带证据的奥卡姆取舍说明（P-06 残余风险已明确记录，无隐瞒）。

---

# 第 3 轮走查：v8.1.4 基线复审与用户实测光标 bug 闭环（v8.1.5）

> 日期：2027-01-01 ｜ 走查基线：`v8.1.4`（提交 `288611d`）→ 修复基线：`v8.1.5`
> 方法：`scenario-walkthrough` v3 交叉链复审 + 用户实时反馈场景（S-CUR 边框拖拽光标）+ 官方文档契约 + 隔离进程物理输入/终止信号实测。
> 用户追加要求：按奥卡姆剃刀复审修复方案本身，用证据决定取舍，拒绝过度设计。

## 1. 本轮总体结论

上一轮（v8.1.4）的 P-01～P-16 修复项复核仍在位（P-14 ULW 解锁与 P-15 路径隔离未回退），但**沿「外部终止 → 进程死亡 → 重启重绑」这条跨进程生命周期链往深挖一层**发现了同一个根因引出的连锁后果，加上用户当场反馈的光标问题，共确认 **5 个新问题**（2 🔴、2 🟡、1 🟢/⚪），全部在 v8.1.5 闭环并验证。另证伪/拒改候选 3 项。

## 2. 问题清单（B8 分级与 L×I 风险分）

| 编号 | 级别 | L×I | 位置与剧本映射 | 问题与后果 | 状态 |
|---|---|---|---|---|---|
| P-17 | 🔴 真缺陷 | 4×4=**16** | C-04 / S-11,S-15,S-16 / `state.rs` `WM_CLOSE` | `MinimizeToTray=True` 时 `WM_CLOSE` 只藏面板。普通 `taskkill`（实测投递 `WM_CLOSE`）与关机/重启管理器补发 `WM_CLOSE` 都触发不了退出清理 → 对方超时 `TerminateProcess` 强杀 → `engine.shutdown` 不执行。 | 已修复（verified） |
| P-18 | 🔴 真缺陷 | 4×4=**16** | S-04,S-07,S-13 / `effect_applier::capture_original_state` | 目标窗口 LWA alpha 属于窗口本身，跨进程实测子进程 `os._exit(1)` 后窗口仍残留 `alpha=128`。重启重绑把 128 当 `original_alpha`，此后**永远回不到 255**。 | 已修复（verified） |
| P-19 | 🟡 UX | 5×2=**10** | 面板边缘缩放 / `register_class`、`WM_MOUSEMOVE`、缺 `WM_SETCURSOR` | 用户反馈「拖动边框后鼠标在窗口内显示拖动的箭头」。基线探针实测移入中心仍为 `IDC_SIZEWE`；`hCursor=NULL` + `WM_MOUSEMOVE` 不走 DefWindowProc + `SetCapture` 期间无 `WM_SETCURSOR` 共同造成。 | 已修复（verified） |
| P-20 | 🟡 边界 | 2×5=**10** | S-15 / `update/mod.rs` `catch` 分支 | P-01 回滚写得过宽：预校验失败或旧进程未退出（尚未动 `$target`）时也用上次遗留的陈旧 `WindowTinter.exe.bak` 覆盖当前健康 `$target` 并尝试重启。 | 已修复（verified） |
| P-21 | ⚪/🟢 平台回退 | 2×3=**6** | 多 DPI / Win10 兼容 / `WM_DPICHANGED`、自定义缩放 | 仅 Win10 无 DWM 圆角回退路径：启动设一次固定 `SetWindowRgn` 后不重算，拉伸或跨 DPI 改尺寸后右下被裁。 | 已修复（verified） |

## 3. 奥卡姆剃刀复审：方案本身的取舍与证据

| 方案 / 候选假设 | 证据 | 决策 |
|---|---|---|
| **抽 `SetPropW` 属性快照 vs 外部看门狗进程 vs `%TEMP%` 恢复文件** | ① 官方 `SetPropW` 文档：`hData` 允许任意应用值；受 UIPI 约束（同级或低完整性窗口可写），与 `SetLayeredWindowAttributes` 权限域一致；② 本机跨进程探针：子进程写后 `os._exit(1)`，父进程读回 `0xa500112233c801` 逐位一致；③ 属性挂在窗口自身，窗口销毁由系统管理，无需 PID/HWND 复用对账，而恢复文件必须额外对账 HWND 回收。 | **采用 `SetPropW` 快照 + 复用唯一恢复入口 `restore_layered_state_only` 清标/恢复**。拒绝外部看门狗守护进程，拒绝额外磁盘文件对账子系统。 |
| `WM_CLOSE` 直接全部退出（不分流 `Alt+F4`） | 官方 `WM_SYSCOMMAND` 文档：`wParam & 0xFFF0 == SC_CLOSE` 是用户系统命令入口，`DefWindowProc` 才会派生 `WM_CLOSE`。自绘最小化按钮走 `Action::HidePanel` 不依赖 `WM_CLOSE`。 | **按消息来源分流（见 R-T4）**，既不误伤 `Alt+F4` 托盘习惯，又保证外部终止清理退出。 |
| 隐藏窗口在任务管理器「结束任务」用注入/钩子强行捕获 `TerminateProcess` | 微软官方问答与工程师实测确认：`TerminateProcess` 不会给进程发任何窗口消息，强制结束无法可靠拦截。 | **不做过度的进程注入钩子**，用 P-18 窗口快照在下次启动自愈兜底（低成本、100% 状态一致）。 |
| 候选：`WM_PAINT` 没有 `BeginPaint` 会空转重绘 | 回读 `render.rs` `present()`：`BeginPaint` → `BitBlt` → `EndPaint` 完整成对。 | **证伪（rejected）**，不修改。 |
| 候选：跨 DPI 切换后缩略图纹理分辨率过期 | `WM_DPICHANGED` 触发窗口尺寸改变，下一次 `WM_PAINT` 调 `resize_surface`，其中 `self.dpi != dpi` 会返回 `true` 并清空 `self.thumbs` 重新抓图。 | **证伪（rejected）**，不修改。 |
| P-22：`SnapshotWorker` 的 `done`/`expired` 集合无界增长 | 去重需要保留已完成 ID，按每天数百次抓图估算增长为百 KB 量级，远不构成用户可见问题。 | **奥卡姆拒改（rejected）**，记录权衡不改动并发去重逻辑。 |

## 4. 规则真值表 R-T4：关闭与终止消息分流（v8.1.5）

| 触发来源 | 窗口消息 | 动作 | `minimize_to_tray` 偏好 | 执行 `engine.shutdown` 还原 | 进程是否退出 |
|---|---|---|---|---|---|
| 用户点自绘最小化按钮 | 无（`Action::HidePanel`） | `hide_panel()` | 总是最小化 | 否 | 否 |
| 用户按 `Alt+F4` / 系统菜单关闭 | `WM_SYSCOMMAND` (`SC_CLOSE`) | `request_close()` | 是→藏托盘；否→退出 | 仅否时执行 | 取决于偏好 |
| 普通 `taskkill /PID`（不带 `/F`） | 外部 `WM_CLOSE` | `quit_now()` | 忽略，必须清理退出 | 是 | 是 |
| 任务管理器结束可见窗口任务（第一步） | 外部 `WM_CLOSE` | `quit_now()` | 忽略，必须清理退出 | 是 | 是 |
| Windows 关机 / 注销 / 重启管理器 | `WM_QUERYENDSESSION` → `WM_ENDSESSION(wParam=1)` | 查询立即返回 `TRUE`；`WM_ENDSESSION` 调 `quit_now()` | 忽略，必须清理退出 | 是 | 是 |
| 任务管理器对隐藏窗口 / `taskkill /F` / 断电 | `TerminateProcess`（无消息） | 无法捕获；目标窗口残留 LWA | — | 下次启动由 P-18 自愈 | 立即强杀 |

## 5. 状态机时序 5 问（SM-3：自定义边缘缩放与光标捕获）

1. **进入态**：`nc_hit_test` 在 6 DIP 边框内返回 `HTLEFT` 等 → 系统置缩放光标；移入非边框立即由 `WM_SETCURSOR` / `WM_MOUSEMOVE` 恢复箭头。
2. **捕获态（`SetCapture` + `resize_ht = code`）**：Windows 因捕获不再自动发 `WM_SETCURSOR`（官方文档）；本程序 `WM_SETCURSOR` 在 `resize_ht != 0` 时返回 `TRUE` 且不改光标，保持拖拽视觉。
3. **释放态（`WM_LBUTTONUP` / `WM_CAPTURECHANGED`）**：统一先清 `resize_ht = 0` → `ReleaseCapture` → 立即 `apply_cursor_for_ht(HTCLIENT)` 把光标改回箭头 → 保存窗口位置尺寸。两条路径覆盖正常松手与 Esc/切窗导致的捕获丢失。
4. **异常/竞态**：`WM_CAPTURECHANGED` 由系统在窗口销毁或第三方抢捕获时发送，同样重置光标并持久化尺寸；拖动中切到别的 DPI 显示器按 `get_dpi_for_window` 实时算 `min_w/min_h`。
5. **不可逆副作用**：全程只动自身窗口的宽高与光标句柄（标准共享系统光标，无需释放），退出前 `save_window_state` 已落盘。

## 6. 验证证据汇总（基线 vs 修复后）

| 验证项 | v8.1.4 基线 | v8.1.5 结果 |
|---|---|---|
| 物理光标在右边框后再移入窗口中心（`GetCursorInfo`） | 中心仍是 `IDC_SIZEWE` (`0x10011`)，`is_arrow=False` | 边框 `sizewe=True`；真实拖拽松手后移入中心 `is_arrow=True`（`sizewe=False`） |
| `Alt+F4`（投递 `WM_SYSCOMMAND` `SC_CLOSE`） | 隐藏面板（与外部终止不分流） | `alive=True`、`panel_visible=False`（保留托盘偏好） |
| 普通 `taskkill /PID`（不带 `/F`） | 返回成功，1.5s 后进程仍存活 | 返回成功，1.2s 内进程退出（完整还原） |
| 关机序列（仅 `WM_QUERYENDSESSION` + `WM_ENDSESSION(1,LOGOFF)`，不补发 `WM_CLOSE`） | 1.5s 后仍存活（原基线连发序列也存活） | 1.2s 内进程退出 |
| 跨进程 LWA 残留（子进程 `os._exit(1)` 后） | 窗口残留 `alpha=128`，`capture` 会误记为 `original_alpha=128` | `capture_original_state` 先按 `DimGuard` 快照恢复，普通窗口恢复无 `WS_EX_LAYERED`、原 LWA 200+色键窗口恢复 `alpha=200` |
| 更新脚本预校验失败 + 预置陈旧 `.bak` / 旧进程仍存活 | 原 `catch` 会拿陈旧 `.bak` 覆盖健康 exe | 故障注入组 D/E 验证 `$target` 字节不变、`.bak` 不被误用，5 组全过 |
| `cargo test --offline` | 33 passed | **38 passed / 0 failed**（35 lib + 2 core_engine + 1 picker_ignore） |
| 离屏多 DPI 渲染 `dpi_render_check` | 通过 | 96/120/144 DPI 通过（404×720 / 505×900 / 606×1080） |

## 7. 迭代停止准则判断

- 本轮 2 个 🔴、2 个 🟡、1 个 ⚪/🟢 全部修复并回归通过；P-01～P-16 既有回归测试保持全绿。
- 奥卡姆拒改项与非可拦截强杀残余边界已记录证据与自愈路径。满足「无新增未闭环 🔴/🟡」停止准则，发版 **`v8.1.5`**。

## 8. 发版与部署实测闭环（v8.1.5）

- **GitHub 正式 Release**：提交 `4879d74` 推送 `main`；Release `v8.1.5` 为正式版（`isDraft=false`、`isPrerelease=false`、`--latest`）。资产 `WindowTinter-8.1.5-windows-x64.zip`（1,442,576 B，远端 digest 与本地 sha256 一致：`b1fabf61f743bf7aba7191660a6a28b6245bdb623993c0ed031b83b3090948f8`）与 `latest.json`（`version=8.1.5`）。zip 内 exe 大小 2,878,464 B，SHA256 `ecbbeae73ea09baf429385d2a26ad8b09cd69e45ca5d39f2d4bce839aeebe93d`。
- **在线更新链路实测**：`update_probe`（静态 CRT release 构建）真实拉取 `latest.json` 识别 `8.1.5`，下载 zip 并校验 sha256 后解压至 staging，产物字节数与哈希均一致。
- **本机正式实例原地升级（SoftwareManager 兼容路径）**：
  - 旧 v8.1.4 实例（PID 45532）经托盘右键菜单「退出暗幕」优雅退出（退出码 0，日志记录 `core engine shutdown: all targets restored`），备份原 exe 至 `D:\Tool\WindowTinter\backup\WindowTinter-8.1.4.exe` 后原地覆盖 `D:\Tool\WindowTinter\WindowTinter.exe` 与工作区 `dist\WindowTinter.exe`（SHA256 与线上资产一致，PE 文件版本 `8.1.5.0`）。
  - SoftwareManager 台账 `installed.json` 中 `windowtinter` 条目同步为 `version="8.1.5"`、新 sha256 与 `previous_version="8.1.4"`（原 JSON 已备份）；`HKCU Run\WindowTinter` 自启项未改动。
  - 启动新实例后实测普通 `taskkill /PID`（不带 `/F`）在 **<1.5s 内以退出码 0 完成清理退出**，日志输出 `core engine shutdown: all targets restored` 与 `native_ui: exit and all targets restored`，证明 P-17 在真实生产配置（`MinimizeToTray=True`）下已闭环；重启后 `settings.json` 的 2 个目标配置与 `Enabled: True` 完整保留。
