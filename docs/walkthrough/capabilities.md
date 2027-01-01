# WindowTinter（暗幕 v8.1.3）能力清单（步骤 1）

> 盘点依据：直接 grep/Read `src/native_ui/state.rs`、`src/native_ui/view.rs`、`src/core/engine.rs`、`src/ui/picker.rs`、`src/ui/tray.rs`、`src/domain/settings.rs`、`src/domain/target_state.rs`、`src/update/mod.rs`。
> 走查链路口径（桌面原生版映射）：`界面入口/热键/托盘/拾取器 → NativeApp::execute / handle_message → EffectEngine → TargetTracker / BlackPlate / EffectApplier / Settings / Updater → Win32 API（DWM/分层窗/SetWindowPos/注册表/文件系统/网络）`。
> 本清单不含任何代码中不存在的功能（铁律 P-4）。

## 1. 入口与窗口生命周期

| C-ID | 真实能力 | 入口与证据 | 硬限制 / 说明 |
|---|---|---|---|
| C-01 | 正常启动并恢复面板窗口位置尺寸 | `src/main.rs` 无参数启动 → `native_ui::state::run_native(None, "WindowTinter.Wpf", false)`；`position_from_settings`（state.rs:392） | 初始默认尺寸 385×720 DIP，`MIN_W=360` / `MIN_H=500` DIP；位置越界由 `clamp_window_bounds` 拉回虚拟屏内 |
| C-02 | `/startup`、`/silent`、`/minimized`、`/background`、`/tray` 静默驻留启动 | `src/main.rs:6` 解析启动参数；`start_hidden=true` 时不显示窗口 | 静默启动仍启动 EffectEngine、黑底板与托盘，不弹主面板 |
| C-03 | 单实例互斥与二次启动唤醒已有面板 | `run_native` `CreateMutexW`（state.rs:192）检查 `ERROR_ALREADY_EXISTS(183)` → 非静默第二实例用命名事件 `WindowTinter.Wpf.ShowWindow`（`OpenEventW`/`SetEvent`）通知首实例投递 `WM_APP_NUI_SHOW` | 首实例收到后执行 `show_main()`；`ui_demo` 使用独立互斥名 `WindowTinter.UiDemo` 与独立配置文件 |
| C-04 | 关闭面板隐藏到系统托盘 vs 直接退出 | `request_close`（state.rs:464）按 `settings.minimize_to_tray` 决定 `hide_panel` 或 `quit_now`；`MinimizeToTray` 默认 true | `hide_panel` 先 `commit_edit`、`save_window_state`、`engine.save_settings`，首次隐藏弹一次托盘气泡 |
| C-05 | 托盘驻留、托盘左键切换、右键菜单与菜单退出 | `TRAY_CALLBACK_MSG`（state.rs:1338）、`show_tray_menu`（state.rs:528） | 菜单项：切换窗口、拾取窗口、检查更新、启用/暂停、退出；退出走 `quit_now → cleanup → engine.shutdown` 还原全部目标 |

## 2. 目标绑定、拾取与状态跟踪

| C-ID | 真实能力 | 入口与证据 | 硬限制 / 说明 |
|---|---|---|---|
| C-06 | 准星拾取器添加目标窗口（全双屏遮罩、左键选中） | `Action::Pick` → `start_picker`（state.rs:920）隐藏面板并打开全虚拟屏 `WS_EX_TRANSPARENT` 蒙版 `Picker::open`（picker.rs:76）；30ms 定时轮询 + `WM_APP_PICKER_EVENT` 事件合并（picker_tick state.rs:938） | 拾取期间左键在屏上确认、右键 / Esc / 失焦取消（picker.rs:36-40、178）；确认后恢复面板显示 |
| C-07 | 拾取目标过滤与身份去重 | `picker.rs` `window_at_cursor`（picker.rs:220）取 `WindowFromPoint`/`enum_windows` + `get_ancestor_root`；`engine.add_target_from_hwnd`（engine.rs:704）按 `same_identity`（进程+标题忽略大小写、类名双方非空才比较）去重 | `is_ignored` 当前排除不可见、最小化、桌面、任务栏及 `WS_EX_TRANSPARENT` 窗（见走查问题 P-04） |
| C-08 | 进程未启动/窗口销毁后自动解绑与退避自动重绑、手动立即重连 | `try_bind_index`/`unbind_index`（engine.rs:880、935）；`TIMER_AUTO_BIND` 3s 定时器 + `auto_bind_tick` 退避（10 次后每 5 次扫一次即约 15s 一次，engine.rs:1088）；卡片展开「立即重连」`Action::RebindNow`（state.rs:858） | 自动重绑要求全局 `settings.enabled == true`；匹配按进程名 + 类名 + 标题精确/包含/唯一/最大面积，且排除已绑定的其他 HWND |
| C-09 | 目标最小化抑制与还原恢复、状态定时对账 | `handle_win_event` `EVT_MINIMIZE_START/END`（engine.rs:1015）、`TargetState::is_minimize_suppression_active`（250ms 窗口期）；`tick_now` 500ms 对账 `applied.effect_on != expected_on`（engine.rs:994） | 最小化时隐藏黑底板、恢复原始 alpha；还原或窗口尺寸变化后重新应用效果 |

## 3. 压暗、黑底板与外观参数控制

| C-ID | 真实能力 | 入口与证据 | 硬限制 / 说明 |
|---|---|---|---|
| C-10 | 全局总开关（面板胶囊 / 托盘菜单 / 全局热键 Alt+D） | `Action::ToggleGlobal`（state.rs:803）→ `engine.set_global_enabled`（engine.rs:504）；`WM_HOTKEY`（state.rs:1315） | 关闭全局开关时所有窗口恢复 `restore_alpha`（原分层窗还原原 alpha）并隐藏底板；打开时自动重连未绑定目标 |
| C-11 | 全局默认压暗滑块（0–100%）与未自定义卡联动 | 全局滑块 `SliderKind::GlobalDim` → `set_global_dim`（engine.rs:618） | 只作用于 `!is_customized` 的卡；滑块变动使用 200ms 防抖写盘 |
| C-12 | 全局默认圆角滑块（0–32px）与未自定义卡联动 | 设置页 `SliderKind::GlobalCorner` → `set_global_corner`（engine.rs:633） | 0 表示直角；只作用于 `!is_customized` 的卡 |
| C-13 | 单卡启停开关与行内压暗滑块 | `Action::ToggleEnabled`（state.rs:831）→ `set_target_enabled`（engine.rs:578）；`SliderKind::TargetDim` → `set_target_dim`（engine.rs:591） | 单卡调压暗即 `mark_customized(idx)`（`is_customized = true`），此后跟随全局压暗失效 |
| C-14 | 单卡圆角滑块（0–32px）与单卡「压暗与圆角恢复全局」 | 展开详情 `SliderKind::TargetCorner` → `set_target_corner`（engine.rs:603）；`Action::RestoreGlobalCard` → `restore_global(Some(i))`（engine.rs:650） | `RestoreGlobalCard` 只清 `is_customized`（压暗与圆角），**不动** `backdrop_customized`（黑底板自定义是独立维度） |
| C-15 | 单卡黑底板独立开关与「恢复与全局同步」 | 展开详情 `plate_box` → `ToggleCardBackdrop`（state.rs:836）→ `set_target_backdrop`（engine.rs:528）；`RestoreCardBackdrop` → `restore_target_backdrop`（engine.rs:545） | 拨动单卡开关即 `backdrop_customized = true` 并写入开关值；恢复同步清 `backdrop_customized = false` 并同步当前全局底板值；与压暗/圆角的 `is_customized` 互不影响 |
| C-16 | 全局默认开启黑底板开关（设置页「默认开启黑底板」） | `Action::ToggleGlobalBackdrop` → `set_backdrop_black_plate`（engine.rs:517） | 只改变全局默认；已自定义单卡继续保留自定义值 |
| C-17 | 黑底板 Z 序置于目标正后方且对齐 DWM 可视边框 | `black_plate.rs` `ensure_behind`、`is_plate_aligned_behind`（跳过不可见 0×0 等辅助窗如 IME） | 目标 cloaked 或矩形无效时不显示底板；最小化时隐藏底板 |

## 4. 列表组织、文本编辑与持久化

| C-ID | 真实能力 | 入口与证据 | 硬限制 / 说明 |
|---|---|---|---|
| C-18 | 卡片展开手风琴、筛选分段（全部/生效中/待激活）与自动滚动入可视区 | `Action::SelectCard`（state.rs:824）设置 `expanded` 与 `expand_dirty`；`Filter` 重置滚动；`view.rs` 手风琴高度由 `detail_boxes` 统一计算 | 单展开（展开另一卡自动收起前一卡）；筛选条件变化不保留旧滚动偏移 |
| C-19 | 搜索框展开/收起、关键词过滤（名称/标题/进程）与文本光标编辑 | `Action::ToggleSearch` / `SearchBox`；`on_key_down`（state.rs:695）支持左右/Home/End/Backspace/Delete/Ctrl+V/Enter/Esc；`WM_CHAR`/`WM_IME_CHAR` 输入 | 单次插入过滤控制字符且上限 60 字符；`WM_CHAR` 显式忽略 8/13/27 防止重复退格/回车 |
| C-20 | 单卡别名编辑与提交/取消 | 展开详情别名框 `Action::AliasBox` → `focus_field`（state.rs:576）先 `commit_edit()` 上一个焦点；Enter 提交（`set_alias`），Esc 取消（`cancel_edit` 不落盘修改） | 提交时 `trim()` 后写盘；空别名回退显示原标题 |
| C-21 | 移除目标卡片并立即还原窗口（确认弹窗） | `Action::RemoveCard`（state.rs:846）弹 `MB_YESNO` 确认 → `engine.remove_target(i)`（engine.rs:691） | 删除配置项、解绑并还原该目标；同时清理 `entries`/`entry_ids` 并写盘 |
| C-22 | 配置文件同目录 `settings.json` 读写、旧文件迁移、错误兜底 | `Settings::load_from`（settings.rs:188）优先读 `<exe_dir>/settings.json`；首次缺省自动迁移 `WindowTinter.settings.json`（改名 `.bak`）或读 `%LOCALAPPDATA%` 历史副本；`save_to` 用 `<name>.tmp` + `rename` 原子替换 | 配置解析兼容 PascalCase/大小写、剥离 `.exe`、去重、旧 0–255 alpha 转换；`KNOWN_FIELDS` 过滤遗留字段 |
| C-23 | 设置页「恢复默认参数」、自启注册表与最小化托盘设置 | `Action::ResetDefaults` → `engine.reset_defaults`（engine.rs:671）；`ToggleAutoStart` → `set_start_with_windows`（写 HKCU Run `/startup`）；`ToggleMinTray` | `ResetDefaults` 只重置全局压暗 50%、全局圆角 14、全局默认黑底板 true（不改单卡自定义标记与自启/托盘设置） |

## 5. 系统集成、托盘、在线更新与渲染

| C-ID | 真实能力 | 入口与证据 | 硬限制 / 说明 |
|---|---|---|---|
| C-24 | 窗口设置持久化（WindowLeft/Top/Width/Height）与多显示器负坐标支持 | `save_window_state`（state.rs:475）在 `WM_EXITSIZEMOVE`、`hide_panel`、`cleanup` 保存；`position_from_settings`（state.rs:392）用 `window_width > 0` 判 `has_pos` | 8.1.1 起支持负坐标副屏恢复；不支持最大化记忆（`window_maximized` 恒写 false） |
| C-25 | 在线更新检查（后台线程拉取 `latest.json`）与版本比较 | `Action::CheckUpdate` → `start_update_check`（state.rs:989）后台线程 `update::check_manifest` → `WM_APP_NUI_UPDATE` 回传 → `is_newer(info.version, CARGO_PKG_VERSION)` | 默认地址 `.../releases/latest/download/latest.json`；支持 `WINDOWTINTER_UPDATE_FEED` 环境变量覆盖；走系统代理/`HTTPS_PROXY`；结果在设置页显示，若发现新版本显示「下载并安装新版本」按钮 |
| C-26 | 在线更新下载、校验、退出还原、脚本替换与重启 | `Action::DownloadUpdate` → `start_update_download`（state.rs:1005）下载 zip 校验 `size`/`sha256` 解压到 `<exe_dir>/update/staging/` → `write_apply_script`（update/mod.rs:371）生成 `update/apply.ps1`（UTF-8 BOM）→ `launch_apply_script` → `quit_now` 还原后由脚本备份 `.bak`、替换并重启 | `downloading` 状态防重复下载；脚本用互斥量 `Local\WindowTinter.UpdateApply` 防并发；替换后校验 size+SHA256（回滚分支缺陷见走查 P-01） |
| C-27 | 原生渲染与高 DPI / 主题 / 缩略图 | `RenderContext`（render.rs）非分层不透明窗 + 软件 `ID2D1DCRenderTarget`（`B8G8R8A8` + `ALPHA_MODE_IGNORE` + ClearType `GDI_CLASSIC`），物理像素布局；缩略图后台 PrintWindow 截图 | `resize_surface` 重建渲染目标时清画刷并触发缩略图重抓；不使用分层透明主面板以保 ClearType |
| C-28 | 权限差异（目标为管理员权限进程而本程序非管理员） | `try_bind_index` 检测 `is_target_elevated(h) == Some(true)` 且本进程非提权且非静默启动 → 每 HWND 一次 `ElevationWarning`（engine.rs:918） | 非管理员下对管理员窗口的部分 Win32 调用受 UIPI 限制，程序发警告提示而不崩溃 |
