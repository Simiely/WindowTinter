# AGENTS.md — 暗幕 WindowTinter（Rust 版）维护基线

> **当前基线**：`v8.1.8`（纯 Rust Win32 + Direct2D/DirectWrite 自绘单文件版）。版本号唯一来源 `Cargo.toml` 的 `package.version`（PE 资源版本由 `build.rs` 生成）。原 C#/WPF 版本冻结在 GitHub 分支 `legacy-wpf`，不再维护。
> **关键坑速查（详细证据见 `docs/09-pitfalls.md`）**：
> 1. **分层窗口两范式不可混还原（P-14）**：对纯 `UpdateLayeredWindow` 窗口调用 `SetLayeredWindowAttributes` 会锁死其后续 ULW 绘制（微软官方明确说明）。所有恢复原亮度/还原状态必须走 `effect_applier::restore_layered_state_only` 统一入口：纯 ULW 窗口清除重设 `WS_EX_LAYERED` 解锁，绝不调 `SetLayeredWindowAttributes` 收尾。新增「恢复原透明度」代码禁止绕过该入口直接调 `set_target_alpha(255)`。
> 2. **更新替换必须同卷原子替换（P-01/P-15/P-20/P-26）**：禁止直接 `Copy-Item` 覆盖正式 exe 再校验。必须先用同目录 `WindowTinter.new.tmp`（与目标同卷，且 `.tmp` 后缀命中 SoftwareManager `BUILTIN_EXCLUDES`）校验哈希，再 `[System.IO.File]::Replace` 原子替换并保留 `WindowTinter.exe.bak` 备份；`catch` 仅在本次替换已发生（`$swapped`）且 `.bak` 存在时回滚，禁止在预校验失败/旧进程存活时拿陈旧 `.bak` 覆盖健康 exe。原子替换步骤对 Win32 错误码 32（共享冲突）/5（拒绝访问）做有限重试（10 次×200ms，main 未发布增量 P-26），其余错误立即抛出。脚本/staging/日志生产实例放 `%TEMP%\WindowTinter.Update`（非生产实例由 `InstanceScope` 派生 `WindowTinter.Update.<清洗后实例名>`，非 ASCII 字母数字字符替换为 `_`，如 `WindowTinter.Update.WindowTinter_UiDemo`；更新互斥体生产为 `Local\WindowTinter.UpdateApply`，非生产为 `Local\<update_root_name>.UpdateApply`），不放安装目录 `update/`（安装目录现存 `update/` 仅为历史残留，当前代码不再读写）。注意本机安装目录在 D: 盘、TEMP 在 C: 盘，跨卷不可 `ReplaceFile`。
> 3. **SoftwareManager 配置规范**：主配置固定为 `<exe_dir>/settings.json`；不要放 `config-sync.manifest.json`（会强制覆盖成本地 AppData 同步规则）；`.bak` / `.tmp` / `logs/` 已被内置排除；台账在 `D:\Tool\SoftwareManager\data\`（`catalog.user.json` 的 `recipe.preserve`/`process_names` 与 `state/installed.json`），修改后同步版本和 sha256。
> 4. **持久化不得静默失败（P-02）**：`Settings::save_to` / `apply_start_with_windows` 返回 `bool`；UI 不得在引擎失败未确认前弹「已开启自启/已切换持久化成功」提示，统一走 `engine.save_settings()` 限频告警。
> 5. **自身窗口排除用 PID（P-04）**：拾取器判断「自家窗口」用 `win32::window::is_own_process_window`（PID 比对），不要维护类名硬编码列表；引擎 `add_target_from_hwnd` 只拒自身 UI 类名，以便测试宿主同进程目标可绑定。
> 6. **HWND 可复用**：不要长期按裸 HWND 缓存资源不清理（微软 `IsWindow` 备注明确回收机制）。
> 7. **关闭消息分流（P-17）**：`Alt+F4` 走 `WM_SYSCOMMAND(SC_CLOSE)` → `request_close()`（保留最小化到托盘）；外部 `WM_CLOSE`（普通 `taskkill` 等）与 `WM_ENDSESSION` 必须 `quit_now()` 完整还原退出；`WM_QUERYENDSESSION` 立即返回 TRUE。严禁把外部 `WM_CLOSE` 再藏回托盘导致被超时强杀。
> 8. **强杀残留自愈（P-18）**：压暗前在目标窗口 `SetPropW("WindowTinter.DimGuard.v1")` 记录原 LWA 快照（纯整数编码），统一恢复入口 `restore_layered_state_only` 负责 `RemovePropW` 清标；`capture_original_state` 遇到残留标先按快照还原真原状态再捕获。切勿绕过恢复入口直接改 alpha。
> 9. **光标与 Win10 圆角（P-19/P-21）**：类光标默认 `IDC_ARROW`（非 NULL）；自定义 `WM_MOUSEMOVE` 不走 DefWindowProc，必须配合 `WM_SETCURSOR` 与释放捕获重置光标；Win10 `SetWindowRgn` 回退靠 `WM_SIZE` 按新尺寸/DPI 重算。
> 10. **默认尺寸 360×600 与刷新按钮（P-23）**：默认尺寸常量为 `PANEL_W_DIP = 360`、`DEF_H_DIP = 600`（最小 360×500；已保存用户尺寸优先于默认值）；图标类自绘优先用 `RenderContext::draw_refresh_glyph` 这类 D2D 路径几何（贝塞尔圆弧+圆角描边），禁用整数折线拼接箭头。手动刷新统一走 `engine.manual_refresh()`（重连未绑定目标+同步几何+强制高清抓图），提示文案须用返回的真实统计；改 `request_snapshots`/`SnapshotWorker` 时不得让用户主动刷新被在途去重或冷却静默吞掉。
> 11. **同进程测试目标收不到 WinEvent（P-24）**：引擎 WinEvent 钩子带 `WINEVENT_SKIPOWNPROCESS`，测试进程自建的测试目标不会触发最小化/位置回调，只能靠 500ms `Ticker` 兜底收敛；涉及最小化/还原的集成测试断言必须按条件轮询（上限 ≥1000ms）而不是固定泵 200ms。
> 12. **统一回调边界与拾取坐标显式化（v8.1.8 方案 D/E）**：`enter_callback()` 返回 None（回调重入）时主窗口只置 `UI_DIRTY` 并交 `DefWindowProcW`/`TIMER_IDLE_POLL` 收敛，引擎宿主只回投 `WM_APP_TICK`/`WM_CORE_WINEVENT`/`WM_CORE_ENTRY_UPDATE`/`WM_APP_SNAPSHOT_RESULT`/`WM_TIMER` 等无指针载荷消息；禁止重入构造第二个 `&mut NativeApp`/`&mut EffectEngine`。拾取事件 `PickEvent` 坐标从消息 `lParam` 按有符号 16 位解析（支持多屏负坐标），不要再读全局光标；互斥锁用 `lock_recover` 抗中毒，渲染初始化/绘制可失败降级不 `unwrap`。

## 构建与测试
- 离线环境前缀：`RUSTUP_HOME=C:/Users/wandou/.rustup`、`CARGO_HOME=C:/Users/wandou/.cargo`、`PATH` 加入 `/c/Users/wandou/.cargo/bin`，命令加 `--offline`。
- 发布包必须带静态 CRT：`python tools/release_package.py --out release/v<ver> --notes "..."`（脚本内已设 `RUSTFLAGS=-C target-feature=+crt-static`）。
- 测试：`cargo test --offline`。当前 main 全量为 **48 项（44 lib + 3 core_engine_test + 1 picker_ignore_test）**（v8.1.8 发布时为 47 项）。其中 `apply_script_fault_injection_real_host` 会调用系统脚本宿主在临时目录执行 A–E 5 组更新故障注入，`apply_script_retries_transient_target_lock` 独占锁定目标 exe 验证瞬时占用重试（均为 main 上的更新脚本测试）；请保留其隔离临时目录逻辑、失败输出 `update.log` 的诊断与超时/清理保护。**新增并行更新脚本测试必须使用独立更新互斥体名**，避免争抢生产 `Local\WindowTinter.UpdateApply` 导致脚本 `WaitOne(0)` 直接 `exit 0` 产生假结果。
- 验证门禁分层（详见 `docs/10-testing.md`）：托管 CI `.github/workflows/ci.yml` 只跑无头 `cargo test --locked --lib` + examples 编译 + 静态 Release 构建；`tests/core_engine_test.rs`、`tests/picker_ignore_test.rs` 需要未锁定的交互桌面与覆盖 `x=1400..2060 / y=680..1230` 的虚拟屏幕，统一走本地一键验收 `python tools/accept_local.py`（默认全量测试 3 轮 + Release 构建 + 隔离冒烟）。验收/调试可用环境变量 `WINDOWTINTER_INSTANCE` 切换实例作用域，生产默认 `WindowTinter.Wpf` 不变。

## 标准发版与在线更新契约
- Git 鉴权交给系统凭据管理器；在 Bash 中 push 用 `env -u GIT_TERMINAL_PROMPT git push`，绝不向用户索要或打印 token。`gh` 需要鉴权时在 Python 子进程内通过 `git credential fill` 提取并仅注入子进程环境变量 `GH_TOKEN`。
- Tag 格式 `v<ver>`，正式 Release（非 draft、非 prerelease、`--latest`）。
- 资产：`WindowTinter-<ver>-windows-x64.zip`（根目录仅 `WindowTinter.exe`）+ `latest.json`（`schema:2`，`platforms["windows-x86_64"]` 含 `url`/`size`/`sha256`/`mirrors`）。
- 更新器需走系统代理（`ureq` 特性 `proxy-from-env` + 注册表 `Internet Settings` 回退）；刚发版后 GitHub `/releases/latest` CDN 可能有几十秒旧跳转缓存，稍等复查。

## 窗口与渲染硬性约束
- 主面板为纯 `WS_POPUP`（**禁止加回 `WS_THICKFRAME`**，否则系统自动附 `WS_EX_WINDOWEDGE` 白边框）；边缘缩放由自管 `WM_NCLBUTTONDOWN`/`SetCapture`/`WM_MOUSEMOVE` 实现。
- 渲染使用非分层窗 + 软件 `ID2D1DCRenderTarget` + ClearType `GDI_CLASSIC` + DIB `BitBlt`；禁用 `PushLayer`（用 `PushAxisAlignedClip`）；`resize_surface` 重建渲染目标后必须清空画刷与缩略图位图缓存并重新抓图。
- 退出正式实例请通过托盘菜单「退出暗幕」优雅退出（`engine.shutdown` 才会完整还原目标 alpha 与黑底板），也可直接用普通 `taskkill /PID <pid>`（不带 `/F`）触发外部 `WM_CLOSE` 优雅退出（v8.1.5 起已闭环验证），绝不要 `/F` 强杀后让分层状态残留。
