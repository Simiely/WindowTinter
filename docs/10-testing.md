# 10 测试与验收门禁

> 目标：把「不需要桌面的检查」放进每次 CI 自动跑，把「需要真实交互桌面的集成回归」收敛到一个本地一键入口，避免托管 runner 上偶发红被误判成产品回归。

## 分层

| 层级 | 触发 | 命令 | 覆盖 | 环境要求 |
| --- | --- | --- | --- | --- |
| L0 无头门禁 | push / PR / 手动 | `.github/workflows/ci.yml`：`cargo test --locked --lib`、`cargo check --locked --examples`、`cargo build --locked --release --bin WindowTinter`（`RUSTFLAGS=-C target-feature=+crt-static`） | 全部单元测试（当前 44 项，含更新脚本故障注入 `apply_script_fault_injection_real_host`、临时锁重试 `apply_script_retries_transient_target_lock`、锁中毒恢复、实例作用域、坐标编码等）+ 示例编译 + 静态 CRT 发布构建 | `windows-latest` 托管 runner 即可 |
| L1 本地桌面验收 | 手工/合并前 | `python tools/accept_local.py` | 前置环境自检 → `cargo test --offline` 全量多轮（默认 3 轮）→ 静态 CRT Release 构建 → 隔离启动/退出冒烟 | 未锁定交互桌面；虚拟屏幕覆盖测试坐标；本机 Rust 工具链 |
| L2 人工视觉核对 | 改 UI 时 | 启动 `ui_demo.exe` / 正式 exe 截图 | 布局、ClearType、DPI 缩放、主题 | 人工 |

## L1：本地一键验收

```powershell
python tools/accept_local.py                 # 默认：全量测试 3 轮 + 构建 + 隔离冒烟
python tools/accept_local.py --rounds 1      # 快速冒烟
python tools/accept_local.py --skip-build    # 复用 target/release/WindowTinter.exe
python tools/accept_local.py --skip-tests    # 只做构建 + 隔离冒烟
```

脚本依次做四件事：

1. **桌面前置自检**：调用 `OpenInputDesktop` 确认处于未锁定的输入桌面；显式调用 `SetProcessDPIAware()` 后按物理像素读取虚拟屏幕范围（避免 DPI 虚拟化使 `SM_CX/YVIRTUALSCREEN` 返回缩放后的逻辑坐标），检查其至少覆盖 `x=1400..2060`、`y=680..1230`（`tests/picker_ignore_test.rs` 把测试目标窗口放在 `1400,680`、`1750,680`、`1400,980`，再用屏幕坐标拾取）。不满足直接失败并说明原因，不会误跑出假红。
2. **全量测试多轮**：连续执行 `cargo test --offline`，任一轮失败立即退出；当前 main 全量为 48 项（44 lib + 3 `core_engine_test` + 1 `picker_ignore_test`；v8.1.8 发布时为 47 项 / 43 lib）。
3. **静态 CRT Release 构建**：`RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --offline --bin WindowTinter`。
4. **隔离启动/退出冒烟**：把产物复制到临时目录、写入独立 `settings.json`，以独立实例作用域启动两次（首次从新副本启动含杀软/文件系统冷扫描，单列 `startup_cold_ms`；第二次记录稳态 `startup_ms`）；每次等待 `WindowTinter.NativePanel` 出现、发送 `WM_CLOSE`，断言退出码 0 且日志无 `panicked`；记录 `startup_ms`/`shutdown_ms` 与 sha256 到 `target/acceptance-report.json`，随后清理临时目录。

### 为什么集成测试不进托管 CI

- `picker_ignore_test` 依赖真实顶层窗口 Z 序（`SetWindowPos` 置顶）、跨进程记事本窗口、以及覆盖 `x≈2050` / `y≈1220` 的屏幕坐标，并要求桌面未被锁屏/远程断开；托管 runner 的会话、分辨率和桌面锁定状态都不可控，容易产生与代码无关的偶发红。
- `core_engine_test` 创建真实分层窗口并依赖 DWM/系统 Ticker（WinEvent 钩子带 `WINEVENT_SKIPOWNPROCESS`，同进程目标靠 500ms Ticker 收敛），同样要求可用的桌面窗口站。
- 因此 L0 只跑不依赖可见桌面的 `--lib` 单测；桌面回归不由托管 runner 背书，由 L1 在真实机器上执行。若后续接入自托管桌面 runner，可直接增加 job：`runs-on: [self-hosted, windows, desktop]`，步骤执行 `python tools/accept_local.py`（默认全量多轮 + 构建 + 隔离冒烟；不能用 `--skip-build` 跳过首次构建）。

## 实例作用域与并行验收

- 生产实例默认名固定为 `WindowTinter.Wpf`（单实例互斥体、唤起事件、更新 staging `%TEMP%\WindowTinter.Update`、更新互斥体 `Local\WindowTinter.UpdateApply` 与既有安装契约一致）。
- `WindowTinter.exe` 仅在显式设置非空环境变量 `WINDOWTINTER_INSTANCE` 时切换实例作用域；`InstanceScope` 会同步隔离互斥体、唤起事件、更新目录与更新脚本互斥体。非生产更新目录后缀与更新互斥体名会把实例名中非 ASCII 字母数字的字符替换为 `_`（如 `WindowTinter.UiDemo` → 目录 `%TEMP%\WindowTinter.Update.WindowTinter_UiDemo`、互斥体 `Local\WindowTinter.Update.WindowTinter_UiDemo.UpdateApply`）。验收脚本用 `WindowTinter.Acceptance.<pid>`，因此即使用户正式实例正在运行也不会互相唤起/抢占。演示程序 `ui_demo.exe` 固定使用 `WindowTinter.UiDemo`。
- 该环境变量仅用于验收/调试，不写入配置、不影响默认发布行为。

## 常见失败排查

- **「当前不是未锁定的交互桌面」**：锁屏、RDP 断开或服务会话下运行；回到本机桌面再执行。
- **「虚拟屏幕范围不足」**：单屏物理分辨率不足约 2060×1230，或多屏虚拟桌面布局未覆盖该物理坐标范围（自检已设 `SetProcessDPIAware`，不受系统缩放比例影响）；可调整分辨率/显示器排列或移动测试坐标。
- **`picker_ignore_test` 偶发选中错误窗口**：测试会临时把自己的测试窗置顶；执行期间避免其它 always-on-top 窗口/全屏应用盖住 `(1400..2050, 680..1220)`，也不要同时手动操作鼠标键盘。
- **更新脚本单测失败或立即退出**：需系统自带 `powershell.exe`（Windows PowerShell 5.1+）与 `%TEMP%` 写权限。`apply_script_fault_injection_real_host` 与 `apply_script_retries_transient_target_lock` 断言失败会附带 `update.log` 全文；若失败信息显示未执行替换且日志为空，先检查是否有新增测试与并行的更新脚本测试共用了同一个更新互斥体（脚本抢不到互斥体会 `exit 0` 静默退出，新增测试必须指定独立互斥体名）。若 B 组偶发报 `.bak` 不存在且日志为共享冲突，属于外部进程持续占用超过 10×200ms 重试窗口，可重跑确认。
- **`cargo` 找不到**：把 `%USERPROFILE%\.cargo\bin` 加入 PATH（验收脚本会自动尝试追加）。
