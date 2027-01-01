//! 内核独立演示（EffectEngine）：不依赖主窗口 UI，后续 UI 重做后直接替换外层即可。
use std::io::BufRead;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, ShowWindow, WM_CLOSE, SW_MINIMIZE, SW_RESTORE,
};

use window_tinter::app::diag::Win32Diag;
use window_tinter::core::engine::{EffectEngine, EngineEvent, EngineOptions, TargetCard};
use window_tinter::win32::process::get_process_image_name;
use window_tinter::win32::window::{self, Rect};
use window_tinter::win32::{hwnd_val, NULL_HWND};

#[link(name = "kernel32")]
extern "system" {
    fn SetConsoleOutputCP(wCodePageID: u32) -> i32;
}

fn candidate_windows() -> Vec<(HWND, String, String, String, Rect)> {
    let mut out = Vec::new();
    let self_pid = std::process::id();
    window::enum_windows(|h| {
        if !window::is_window_visible(h) || window::is_iconic(h) {
            return true;
        }
        if window::get_window_pid(h) == self_pid {
            return true;
        }
        let cls = window::get_window_class(h);
        if cls.starts_with("WindowTinter.")
            || cls == "Progman"
            || cls == "WorkerW"
            || cls == "Shell_TrayWnd"
        {
            return true;
        }
        if let Some(r) = window::get_window_rect(h) {
            if r.width() >= 100 && r.height() >= 100 {
                let proc = get_process_image_name(window::get_window_pid(h)).unwrap_or_default();
                out.push((h, proc, window::get_window_text(h), cls, r));
            }
        }
        true
    });
    out
}

fn find_window_of_pid(pid: u32) -> Option<HWND> {
    let mut found = NULL_HWND;
    window::enum_windows(|h| {
        if window::get_window_pid(h) == pid && window::is_window_visible(h) {
            let cls = window::get_window_class(h);
            if !cls.starts_with("WindowTinter.") {
                if let Some(r) = window::get_window_rect(h) {
                    if r.width() >= 100 && r.height() >= 100 {
                        found = h;
                        return false;
                    }
                }
            }
        }
        true
    });
    if found == NULL_HWND { None } else { Some(found) }
}

fn print_cards(cards: &[TargetCard]) {
    if cards.is_empty() {
        println!("  (当前没有配置目标，输入 list 或 notepad 添加)");
        return;
    }
    for c in cards {
        let state = if !c.bound {
            "未连接".to_string()
        } else if c.effect_on {
            format!(
                "生效中 alpha={} plate={}",
                c.applied_alpha,
                if c.plate_visible { "显示" } else { "隐藏" }
            )
        } else {
            format!("已暂停/还原 (alpha={})", c.applied_alpha)
        };
        println!(
            "  [{}] {} | {} | dim={}% corner={}px | custom={} | hwnd={} | {}",
            c.index,
            if c.enabled { "启用" } else { "停用" },
            c.display_name,
            c.dim_percent,
            c.corner_radius,
            c.is_customized,
            if c.hwnd != 0 { format!("0x{:X}", c.hwnd) } else { "-".into() },
            state
        );
    }
}

fn print_help() {
    println!("┌─ 内核 Demo 命令 ────────────────────────────────────────────────");
    println!("│ list              列出当前桌面可绑定的顶层窗口");
    println!("│ pick <序号>       绑定 list 输出中对应序号的窗口");
    println!("│ notepad           启动一个新的记事本并绑定（默认演示目标）");
    println!("│ sel <n>           选择卡片 n 作为后续单卡命令的作用对象");
    println!("│ dim <0-100>       当前卡片压暗强度（50 = 不透明度 50%，alpha≈127）");
    println!("│ corner <0-32>     当前卡片黑底板圆角像素（0=直角）");
    println!("│ gdim <0-100>      全局默认压暗（只影响未自定义卡片）");
    println!("│ gcorner <0-32>    全局默认圆角");
    println!("│ plate             切换 BlackPlate 黑色底板 开/关");
    println!("│ global            切换全局总闸 开/关（关时还原目标原透明度，开时恢复）");
    println!("│ card              切换当前卡片启用/停用");
    println!("│ restore           当前卡片恢复跟随全局");
    println!("│ min / show        最小化 / 还原目标窗口（测试最小化抑制与底板隐藏）");
    println!("│ kill / reopen     销毁目标窗口（测试解绑）/ 重开新窗口（测试自动重绑）");
    println!("│ alias <名称>      给当前卡片设置别名");
    println!("│ del               删除当前卡片并还原窗口");
    println!("│ status            打印全部卡片状态与 Win32 热路径计数");
    println!("│ q                 退出并还原所有目标窗口原始状态");
    println!("└──────────────────────────────────────────────────────────────────");
}

fn print_status(engine: &EffectEngine, last_thumbs: &std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let s = engine.summary();
    let cards = engine.targets();
    println!(
        "\n[status] 配置={} 已绑定={} 未连接={} 启用卡={} 全局={} 黑底板={} | 已收缩略图={}",
        s.configured,
        s.bound,
        s.pending,
        s.active_cards,
        if s.globally_enabled { "开" } else { "关" },
        if s.backdrop_enabled { "开" } else { "关" },
        last_thumbs.load(std::sync::atomic::Ordering::Relaxed)
    );
    print_cards(&cards);
    println!("  {}", Win32Diag::snapshot());
}

fn main() {
    unsafe {
        SetConsoleOutputCP(65001);
    }
    println!("================================================================");
    println!("  暗幕 WindowTinter · 纯内核演示 (EffectEngine v{})", env!("CARGO_PKG_VERSION"));
    println!("  说明：内核独立运行，不带最终 UI；后续新 UI 只需调用同一套 API。");
    println!("================================================================");

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let cfg_path = exe_dir.join("core_demo.settings.json");
    println!("演示配置（独立于正式配置）: {}", cfg_path.display());

    let last_thumbs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let lt_cb = last_thumbs.clone();
    let opts = EngineOptions {
        config_path: Some(cfg_path.clone()),
        silent_startup: false,
        install_win_event: true,
        start_timers: true,
        listener: Some(Box::new(move |ev| match ev {
            EngineEvent::Thumbnail { hwnd, image } => {
                lt_cb.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                println!(
                    "[event] 缩略图就绪 hwnd=0x{:X} {}x{}",
                    hwnd, image.width, image.height
                );
            }
            EngineEvent::ElevationWarning { hwnd, title } => {
                println!(
                    "[warn] 目标「{}」(0x{:X}) 以管理员权限运行，当前进程未提权，透明度可能无法修改。",
                    title, hwnd
                );
            }
            EngineEvent::Status(s) => println!("[status] {}", s),
            EngineEvent::TargetsChanged => {}
        })),
    };
    let mut engine = EffectEngine::create(opts);

    let mut current: Option<usize> = if engine.summary().configured > 0 { Some(0) } else { None };
    let mut listed: Vec<HWND> = Vec::new();
    let mut last_demo_title = String::new();
    let mut last_demo_class = String::new();

    let args: Vec<String> = std::env::args().collect();
    let explicit_hwnd = args
        .iter()
        .position(|a| a == "--hwnd")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| {
            let t = s.trim_start_matches("0x").trim_start_matches("0X");
            if s.starts_with("0x") || s.starts_with("0X") {
                i64::from_str_radix(t, 16).ok()
            } else {
                s.parse::<i64>().ok()
            }
        });

    if let Some(hv) = explicit_hwnd {
        let h = HWND(hv as *mut core::ffi::c_void);
        match engine.add_target_from_hwnd(h) {
            Ok(i) => {
                current = Some(i);
                println!("[init] 已绑定指定窗口 0x{:X} 到卡片 [{}]", hv, i);
            }
            Err(e) => println!("[init] 绑定指定窗口失败: {}", e),
        }
    } else {
        println!("[init] 启动演示记事本作为默认目标…");
        if let Ok(child) = std::process::Command::new("notepad.exe").spawn() {
            let pid = child.id();
            for _ in 0..50 {
                engine.pump_once();
                if let Some(h) = find_window_of_pid(pid) {
                    match engine.add_target_from_hwnd(h) {
                        Ok(i) => {
                            current = Some(i);
                            let cards = engine.targets();
                            if let Some(c) = cards.get(i) {
                                last_demo_title = c.window_title.clone();
                                last_demo_class = c.window_class.clone();
                            }
                            println!(
                                "[init] 演示记事本已绑定：卡片 [{}] hwnd=0x{:X} dim={}%",
                                i,
                                hwnd_val(h),
                                engine.settings.background_alpha
                            );
                        }
                        Err(e) => println!("[init] 绑定记事本失败: {}", e),
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        engine.pump_for(Duration::from_millis(400));
    }

    engine.request_snapshots();
    engine.pump_for(Duration::from_millis(300));
    print_help();
    print_status(&engine, &last_thumbs);

    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let mut quit = false;
    while !quit {
        for _ in 0..10 {
            engine.pump_once();
            std::thread::sleep(Duration::from_millis(10));
        }
        while let Ok(line) = rx.try_recv() {
            let parts: Vec<&str> = line.trim().split_whitespace().collect();
            if parts.is_empty() {
                continue;
            }
            let cmd = parts[0].to_ascii_lowercase();
            match cmd.as_str() {
                "q" | "quit" | "exit" => {
                    quit = true;
                    break;
                }
                "help" | "?" => print_help(),
                "list" => {
                    let wins = candidate_windows();
                    listed = wins.iter().map(|w| w.0).collect();
                    println!("当前可绑定窗口 {} 个：", wins.len());
                    for (i, (h, proc, title, cls, r)) in wins.iter().enumerate().take(40) {
                        println!(
                            "  {:2}. 0x{:X} [{}] {}  (class={} {}x{})",
                            i,
                            hwnd_val(*h),
                            proc,
                            if title.is_empty() { "(无标题)" } else { title.as_str() },
                            cls,
                            r.width(),
                            r.height()
                        );
                    }
                }
                "pick" => {
                    if let Some(n) = parts.get(1).and_then(|s| s.parse::<usize>().ok()) {
                        if let Some(&h) = listed.get(n) {
                            match engine.add_target_from_hwnd(h) {
                                Ok(idx) => {
                                    current = Some(idx);
                                    println!("[ok] 已添加并绑定窗口 0x{:X} -> 卡片 {}", hwnd_val(h), idx);
                                }
                                Err(e) => println!("[err] {}", e),
                            }
                        } else {
                            println!("序号超出范围，请先 list");
                        }
                    } else {
                        println!("用法: pick <list序号>");
                    }
                }
                "notepad" => {
                    if let Ok(child) = std::process::Command::new("notepad.exe").spawn() {
                        let pid = child.id();
                        for _ in 0..50 {
                            engine.pump_once();
                            if let Some(h) = find_window_of_pid(pid) {
                                match engine.add_target_from_hwnd(h) {
                                    Ok(idx) => {
                                        current = Some(idx);
                                        if let Some(c) = engine.targets().into_iter().find(|c| c.index == idx) {
                                            last_demo_title = c.window_title;
                                            last_demo_class = c.window_class;
                                        }
                                        println!("[ok] 新记事本已绑定为卡片 {}", idx);
                                    }
                                    Err(e) => println!("[err] {}", e),
                                }
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
                "sel" => {
                    if let Some(n) = parts.get(1).and_then(|s| s.parse::<usize>().ok()) {
                        if n < engine.targets().len() {
                            current = Some(n);
                            println!("[ok] 当前选中卡片 {}", n);
                        } else {
                            println!("卡片序号无效");
                        }
                    }
                }
                "dim" => {
                    let v = parts.get(1).and_then(|s| s.parse::<i32>().ok());
                    if let (Some(i), Some(v)) = (current, v) {
                        engine.set_target_dim(i, v);
                    } else {
                        println!("请先 sel 或 notepad 添加目标，并给出 0-100 数值");
                    }
                }
                "corner" => {
                    let v = parts.get(1).and_then(|s| s.parse::<i32>().ok());
                    if let (Some(i), Some(v)) = (current, v) {
                        engine.set_target_corner(i, v);
                    } else {
                        println!("用法: corner <0-32>（需先选中卡片）");
                    }
                }
                "gdim" => {
                    if let Some(v) = parts.get(1).and_then(|s| s.parse::<i32>().ok()) {
                        engine.set_global_dim(v);
                    }
                }
                "gcorner" => {
                    if let Some(v) = parts.get(1).and_then(|s| s.parse::<i32>().ok()) {
                        engine.set_global_corner(v);
                    }
                }
                "plate" => {
                    let next = !engine.settings.backdrop_black_plate;
                    engine.set_backdrop_black_plate(next);
                    println!("[ok] BlackPlate 黑色底板 -> {}", if next { "开" } else { "关" });
                }
                "global" => {
                    let next = !engine.settings.enabled;
                    engine.set_global_enabled(next);
                    println!("[ok] 全局总闸 -> {}", if next { "开" } else { "关" });
                }
                "card" => {
                    if let Some(i) = current {
                        if i < engine.settings.targets.len() {
                            let next = !engine.settings.targets[i].enabled;
                            engine.set_target_enabled(i, next);
                            println!("[ok] 卡片 {} 启用 -> {}", i, next);
                        }
                    }
                }
                "restore" => {
                    engine.restore_global(current);
                    println!("[ok] 已恢复跟随全局");
                }
                "min" | "show" => {
                    if let Some(i) = current {
                        if let Some(c) = engine.targets().into_iter().find(|c| c.index == i) {
                            if c.hwnd != 0 {
                                let h = HWND(c.hwnd as *mut core::ffi::c_void);
                                let _ = unsafe {
                                    ShowWindow(h, if cmd == "min" { SW_MINIMIZE } else { SW_RESTORE })
                                };
                            }
                        }
                    }
                }
                "kill" => {
                    if let Some(i) = current {
                        if let Some(c) = engine.targets().into_iter().find(|c| c.index == i) {
                            last_demo_title = c.window_title.clone();
                            last_demo_class = c.window_class.clone();
                            if c.hwnd != 0 {
                                let _ = unsafe {
                                    PostMessageW(
                                        HWND(c.hwnd as *mut core::ffi::c_void),
                                        WM_CLOSE,
                                        windows::Win32::Foundation::WPARAM(0),
                                        windows::Win32::Foundation::LPARAM(0),
                                    )
                                };
                            }
                            println!("[ok] 已发送关闭消息；未连接后内核将按 3s→15s 退避自动重绑");
                        }
                    }
                }
                "reopen" => {
                    if let Ok(child) = std::process::Command::new("notepad.exe").spawn() {
                        let _ = child.id();
                        let _ = (&last_demo_title, &last_demo_class);
                        println!("[ok] 已重新启动演示窗口，等待 3s 自动重绑…");
                    }
                }
                "alias" => {
                    if let (Some(i), Some(rest)) = (current, line.trim().get(parts[0].len()..)) {
                        engine.set_alias(i, rest.trim());
                    }
                }
                "del" => {
                    if let Some(i) = current {
                        engine.remove_target(i);
                        current = if engine.targets().is_empty() {
                            None
                        } else {
                            Some(i.saturating_sub(1))
                        };
                        println!("[ok] 已删除并还原");
                    }
                }
                "status" => print_status(&engine, &last_thumbs),
                _ => println!("未知命令 '{}'，输入 help 查看帮助", cmd),
            }
            if !quit {
                engine.pump_for(Duration::from_millis(80));
                if cmd != "status" && cmd != "list" {
                    print_cards(&engine.targets());
                }
            }
        }
    }

    println!("\n正在退出并还原所有目标窗口的原始透明度 / LAYERED / 置顶状态…");
    engine.shutdown();
    println!("完成。演示用的记事本窗口已保留并恢复原样，可直接关闭。");
}
