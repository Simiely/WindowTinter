#!/usr/bin/env python3
"""本地一键验收：桌面环境自检 -> 全量测试多轮 -> 静态 CRT Release 构建 -> 隔离启动/退出冒烟。

为什么需要本脚本：`tests/core_engine_test.rs` 与 `tests/picker_ignore_test.rs` 依赖真实 Win32 窗口、
未锁定的交互桌面以及足够大的虚拟屏幕坐标，GitHub 托管的 windows-latest runner 无法稳定满足，
因此 CI 只跑无头单元测试（见 .github/workflows/ci.yml 与 docs/10-testing.md）。

用法：
    python tools/accept_local.py [--rounds 3] [--skip-build] [--skip-tests]

退出码 0 表示全部通过；非 0 表示环境不满足或某一门禁失败。
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent

# tests/picker_ignore_test.rs 使用的屏幕坐标范围（窗口 1400..2050 × 680..1220）
NEED_LEFT_MAX = 1400
NEED_TOP_MAX = 680
NEED_RIGHT_MIN = 2060
NEED_BOTTOM_MIN = 1230


def fail(msg: str) -> None:
    print(f"[accept] 失败: {msg}", file=sys.stderr)
    raise SystemExit(1)


def ensure_cargo() -> str:
    cargo = shutil.which("cargo")
    if cargo:
        return cargo
    cand = Path.home() / ".cargo" / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    if cand.exists():
        os.environ["PATH"] = f"{cand.parent}{os.pathsep}{os.environ.get('PATH', '')}"
        return str(cand)
    fail("找不到 cargo，请先安装 Rust 工具链或把 ~/.cargo/bin 加入 PATH")


def check_desktop() -> None:
    """桌面回归前置条件：未锁定的交互桌面 + 足够大的虚拟屏幕。"""
    if os.name != "nt":
        fail("本脚本只支持 Windows 桌面")
    u = ctypes.windll.user32
    # 统一按物理像素读取虚拟屏幕范围（与 SetWindowPos/WindowFromPoint 的屏幕坐标一致，避免 DPI 虚拟化）
    u.SetProcessDPIAware()
    u.OpenInputDesktop.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
    u.OpenInputDesktop.restype = wt.HANDLE
    u.CloseDesktop.argtypes = [wt.HANDLE]
    desk = u.OpenInputDesktop(0, False, 0x0001)  # DESKTOP_READOBJECTS
    if not desk:
        fail("当前不是未锁定的交互桌面（锁屏/远程断开/服务会话）——请在本机桌面会话中运行")
    u.CloseDesktop(desk)

    left = u.GetSystemMetrics(76)   # SM_XVIRTUALSCREEN
    top = u.GetSystemMetrics(77)    # SM_YVIRTUALSCREEN
    width = u.GetSystemMetrics(78)  # SM_CXVIRTUALSCREEN
    height = u.GetSystemMetrics(79)  # SM_CYVIRTUALSCREEN
    right, bottom = left + width, top + height
    if left > NEED_LEFT_MAX or top > NEED_TOP_MAX or right < NEED_RIGHT_MIN or bottom < NEED_BOTTOM_MIN:
        fail(
            "虚拟屏幕范围不足：拾取器集成测试按固定屏幕坐标放置目标窗口，"
            f"当前 virt=({left},{top})..({right},{bottom})，"
            f"至少需要覆盖 x={NEED_LEFT_MAX}..{NEED_RIGHT_MIN}、y={NEED_TOP_MAX}..{NEED_BOTTOM_MIN}"
        )
    print(f"[accept] 桌面自检通过：virt=({left},{top})..({right},{bottom})")


def run_tests(cargo: str, rounds: int) -> None:
    for i in range(1, rounds + 1):
        print(f"[accept] 全量测试 第 {i}/{rounds} 轮：cargo test --offline", flush=True)
        res = subprocess.run([cargo, "test", "--offline"], cwd=ROOT)
        if res.returncode != 0:
            fail(f"第 {i} 轮 cargo test 失败（exit={res.returncode}）")


def build_release(cargo: str) -> Path:
    env = os.environ.copy()
    env["RUSTFLAGS"] = "-C target-feature=+crt-static"
    print("[accept] 构建静态 CRT Release：cargo build --release --offline --bin WindowTinter", flush=True)
    res = subprocess.run(
        [cargo, "build", "--release", "--offline", "--bin", "WindowTinter"],
        cwd=ROOT,
        env=env,
    )
    if res.returncode != 0:
        fail(f"release 构建失败（exit={res.returncode}）")
    exe = ROOT / "target" / "release" / "WindowTinter.exe"
    if not exe.exists():
        fail(f"未找到构建产物 {exe}")
    return exe


def _find_panel(pid: int):
    u = ctypes.windll.user32
    WNDENUMPROC = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
    u.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
    found = []

    @WNDENUMPROC
    def cb(h, _lp):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value != pid:
            return True
        buf = ctypes.create_unicode_buffer(128)
        u.GetClassNameW(h, buf, 128)
        if buf.value == "WindowTinter.NativePanel":
            found.append(h)
            return False
        return True

    u.EnumWindows(cb, 0)
    return found[0] if found else None


def smoke_isolated(exe: Path) -> dict:
    """独立目录 + 独立实例作用域启动 release exe，验证主窗口出现、WM_CLOSE 优雅退出且日志无 panic。"""
    u = ctypes.windll.user32
    u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
    u.PostMessageW.restype = wt.BOOL

    tmp = Path(tempfile.mkdtemp(prefix="wt_accept_"))
    try:
        local_exe = tmp / "WindowTinter.exe"
        shutil.copy2(exe, local_exe)
        cfg = {
            "Targets": [
                {
                    "ProcessName": "nonexistent_accept_check.exe",
                    "WindowTitle": "ACCEPT_CHECK",
                    "WindowClass": "",
                    "Alias": "验收假目标",
                    "Enabled": True,
                }
            ],
            "Enabled": False,
            "StartWithWindows": False,
            "CheckUpdatesOnStartup": False,
            "WindowLeft": 200.0,
            "WindowTop": 100.0,
            "WindowWidth": 360.0,
            "WindowHeight": 600.0,
        }
        (tmp / "settings.json").write_text(json.dumps(cfg, ensure_ascii=False, indent=2), encoding="utf-8")
        env = os.environ.copy()
        # 与用户可能正在运行的正式实例（WindowTinter.Wpf）隔离：互斥体/事件/更新目录全部独立命名。
        env["WINDOWTINTER_INSTANCE"] = f"WindowTinter.Acceptance.{os.getpid()}"

        def launch_once():
            t0 = time.perf_counter()
            p = subprocess.Popen([str(local_exe)], cwd=str(tmp), env=env)
            hwnd = None
            try:
                deadline = t0 + 10.0
                while time.perf_counter() < deadline:
                    if p.poll() is not None:
                        fail(f"隔离冒烟进程提前退出（rc={p.returncode}）")
                    hwnd = _find_panel(p.pid)
                    if hwnd:
                        break
                    time.sleep(0.02)
                if not hwnd:
                    fail("隔离冒烟：10 秒内未出现主窗口 WindowTinter.NativePanel")
                startup_ms = (time.perf_counter() - t0) * 1000.0
                time.sleep(0.5)

                t1 = time.perf_counter()
                u.PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE -> 外部关闭应走完整还原并退出
                try:
                    rc = p.wait(timeout=10.0)
                except subprocess.TimeoutExpired:
                    fail("隔离冒烟：WM_CLOSE 后 10 秒未退出")
                shutdown_ms = (time.perf_counter() - t1) * 1000.0
                if rc != 0:
                    fail(f"隔离冒烟：优雅退出返回码非 0（rc={rc}）")
                log_path = tmp / "logs" / "WindowTinter.log"
                body = log_path.read_text(encoding="utf-8", errors="replace") if log_path.exists() else ""
                if "panicked" in body.lower():
                    fail("隔离冒烟的日志出现 panicked")
                return startup_ms, shutdown_ms, rc
            finally:
                if p.poll() is None:
                    p.terminate()
                    try:
                        p.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        p.kill()

        # 首次从新副本启动会包含杀软/文件系统冷扫描，不计入稳态启动指标；两次都必须通过完整启动/退出检查。
        cold_ms, _, _ = launch_once()
        startup_ms, shutdown_ms, rc = launch_once()
        return {
            "startup_cold_ms": round(cold_ms, 1),
            "startup_ms": round(startup_ms, 1),
            "shutdown_ms": round(shutdown_ms, 1),
            "rc": rc,
            "log_panic": False,
        }
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> None:
    ap = argparse.ArgumentParser(description="WindowTinter 本地一键验收")
    ap.add_argument("--rounds", type=int, default=3, help="全量 cargo test 轮数（默认 3）")
    ap.add_argument("--skip-tests", action="store_true", help="跳过 cargo test 多轮回归")
    ap.add_argument("--skip-build", action="store_true", help="复用 target/release/WindowTinter.exe，跳过构建")
    args = ap.parse_args()
    if args.rounds < 1:
        fail("--rounds 必须 >= 1")

    cargo = ensure_cargo()
    check_desktop()

    if not args.skip_tests:
        run_tests(cargo, args.rounds)

    if args.skip_build:
        exe = ROOT / "target" / "release" / "WindowTinter.exe"
        if not exe.exists():
            fail(f"--skip-build 但未找到 {exe}")
    else:
        exe = build_release(cargo)

    print("[accept] 隔离启动/退出冒烟（独立实例作用域） ...", flush=True)
    smoke = smoke_isolated(exe)
    sha256 = hashlib.sha256(exe.read_bytes()).hexdigest()
    report = {
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "rounds": 0 if args.skip_tests else args.rounds,
        "exe": str(exe),
        "sha256": sha256,
        **smoke,
        "ok": True,
    }
    report_path = ROOT / "target" / "acceptance-report.json"
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(
        f"[accept] 通过：startup={smoke['startup_ms']}ms（首次冷启动 {smoke['startup_cold_ms']}ms）"
        f" shutdown={smoke['shutdown_ms']}ms sha256={sha256[:12]}… 报告={report_path}"
    )


if __name__ == "__main__":
    main()
