# WindowTinter 场景走查报告（第 1 轮）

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
