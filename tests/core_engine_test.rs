//! EffectEngine 真实 Win32 集成测试（不依赖任何 UI 窗口）。
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{HBRUSH};
use windows::Win32::UI::WindowsAndMessaging::*;

use window_tinter::core::engine::{EffectEngine, EngineEvent, EngineOptions};
use window_tinter::win32::window::{self, Rect, WS_EX_LAYERED_VALUE};

unsafe extern "system" fn test_wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    window::def_window_proc(h, m, w, l)
}

enum WinCmd {
    Create { title: String, layered: bool, alpha: u8, reply: mpsc::SyncSender<isize> },
    Quit,
}

fn spawn_window_host() -> mpsc::Sender<WinCmd> {
    let (tx, rx) = mpsc::channel::<WinCmd>();
    std::thread::spawn(move || {
        let h_inst = window::get_module_handle();
        let cls_name = window_tinter::win32::to_wide("WTCoreEngineTestWnd");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: h_inst,
            hbrBackground: HBRUSH(6usize as *mut core::ffi::c_void), // COLOR_WINDOW + 1
            lpszClassName: windows::core::PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        let _ = unsafe { RegisterClassW(&wc) };
        loop {
            // 非阻塞处理命令 + 泵消息
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    WinCmd::Create { title, layered, alpha, reply } => {
                        let ex = WINDOW_EX_STYLE(if layered { WS_EX_LAYERED_VALUE as u32 } else { 0 });
                        let h = unsafe {
                            CreateWindowExW(
                                ex,
                                windows::core::w!("WTCoreEngineTestWnd"),
                                windows::core::PCWSTR(window_tinter::win32::to_wide(&title).as_ptr()),
                                WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0),
                                150,
                                150,
                                680,
                                440,
                                NULL_HWND_HANDLE,
                                None,
                                h_inst,
                                None,
                            )
                        }
                        .unwrap_or(NULL_HWND_HANDLE);
                        if h != NULL_HWND_HANDLE {
                            unsafe {
                                if layered {
                                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
                                }
                                let _ = ShowWindow(h, SW_SHOWNORMAL);
                                
                            }
                        }
                        let _ = reply.send(h.0 as isize);
                    }
                    WinCmd::Quit => {
                        unsafe { PostQuitMessage(0) };
                        return;
                    }
                }
            }
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, NULL_HWND_HANDLE, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            // 背景使用白色画刷，保证 PrintWindow 非全黑
            std::thread::sleep(Duration::from_millis(3));
        }
    });
    tx
}

const NULL_HWND_HANDLE: HWND = HWND(core::ptr::null_mut());

fn layered_alpha(h: HWND) -> (bool, u8) {
    let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
    let mut a = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
    let ok = unsafe { GetLayeredWindowAttributes(h, None, Some(&mut a), Some(&mut flags)) }.is_ok();
    if ok { (true, a) } else { (((ex as usize & WS_EX_LAYERED_VALUE as usize) != 0) && ok, 255) }
}

fn visible_rect(h: HWND) -> Rect {
    let mut r = windows::Win32::Foundation::RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(9i32),
            &mut r as *mut _ as *mut core::ffi::c_void,
            16,
        )
    }
    .is_ok();
    if ok {
        Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    } else {
        window::get_window_rect(h).unwrap_or_default()
    }
}

#[test]
fn effect_engine_end_to_end() {
    let cfg: PathBuf = std::env::temp_dir().join(format!("wt_engine_test_{}.json", std::process::id()));
    let _ = std::fs::remove_file(&cfg);

    let host_tx = spawn_window_host();
    let thumbs = Arc::new(AtomicUsize::new(0));
    let thumbs_cb = thumbs.clone();
    let mut engine = EffectEngine::create(EngineOptions {
        config_path: Some(cfg.clone()),
        silent_startup: true,
        install_win_event: true,
        start_timers: true,
        listener: Some(Box::new(move |ev| {
            if let EngineEvent::Thumbnail { .. } = ev {
                thumbs_cb.fetch_add(1, Ordering::Relaxed);
            }
        })),
    });

    // 1. 创建普通非分层窗口，绑定后 alpha=127（dim 50）
    let (tx1, rx1) = mpsc::sync_channel(1);
    host_tx
        .send(WinCmd::Create { title: "CoreTestPrimary".into(), layered: false, alpha: 255, reply: tx1 })
        .unwrap();
    let h1_val = rx1.recv_timeout(Duration::from_secs(5)).expect("create h1");
    let h1 = HWND(h1_val as *mut core::ffi::c_void);
    assert_ne!(h1.0, std::ptr::null_mut());
    engine.pump_for(Duration::from_millis(150));

    let idx = engine.add_target_from_hwnd(h1).expect("add target h1");
    engine.pump_for(Duration::from_millis(400));
    let (is_layered, alpha) = layered_alpha(h1);
    assert!(is_layered, "target should have WS_EX_LAYERED");
    assert_eq!(alpha, 127, "dim 50% => alpha 127");

    // 2. BlackPlate：存在、可见、在目标正下方、几何与 DWM 扩展边界一致
    let cards = engine.targets();
    let plate_hwnd = HWND(cards[idx].plate_hwnd as *mut core::ffi::c_void);
    assert!(cards[idx].plate_visible && plate_hwnd.0 as isize != 0, "BlackPlate should be visible");
    assert!(unsafe { IsWindowVisible(plate_hwnd).as_bool() });
    assert!(window_tinter::core::black_plate::is_plate_aligned_behind(plate_hwnd, h1), "BlackPlate must be immediately behind target ignoring invisible IME helpers");
    let pr = window::get_window_rect(plate_hwnd).unwrap();
    let dr = visible_rect(h1);
    assert!((pr.left - dr.left).abs() <= 2 && (pr.top - dr.top).abs() <= 2 && (pr.width() - dr.width()).abs() <= 2 && (pr.height() - dr.height()).abs() <= 2,
        "plate rect {:?} should match DWM extended bounds {:?}", pr, dr);

    // 3. 自定义压暗 80% → alpha = 51；恢复全局 → alpha 回 127
    engine.set_target_dim(idx, 80);
    assert_eq!(layered_alpha(h1).1, 51);
    assert!(engine.targets()[idx].is_customized);
    engine.restore_global(Some(idx));
    engine.pump_for(Duration::from_millis(50));
    assert_eq!(layered_alpha(h1).1, 127);
    assert!(!engine.targets()[idx].is_customized);

    // 3b. 单卡黑底板自定义 / 跟随全局 / 恢复与全局同步
    assert!(engine.targets()[idx].backdrop_on && engine.targets()[idx].plate_visible);
    engine.set_target_backdrop(idx, false);
    engine.pump_for(Duration::from_millis(80));
    {
        let c = &engine.targets()[idx];
        assert!(c.backdrop_customized && !c.backdrop_on);
        assert!(c.effect_on, "card stays dimmed even with custom plate off");
        assert!(!c.plate_visible, "plate hidden when custom plate off");
        assert!(!unsafe { IsWindowVisible(plate_hwnd).as_bool() });
    }
    // 改全局开关不影响已自定义的卡
    engine.set_backdrop_black_plate(false);
    engine.set_backdrop_black_plate(true);
    engine.pump_for(Duration::from_millis(60));
    assert!(!engine.targets()[idx].backdrop_on, "custom card plate stays off despite global toggle");
    // 恢复与全局同步
    engine.restore_target_backdrop(idx);
    engine.pump_for(Duration::from_millis(80));
    assert!(!engine.targets()[idx].backdrop_customized && engine.targets()[idx].backdrop_on);
    assert!(engine.targets()[idx].plate_visible);

    // 4. 全局总闸关闭/开启与单卡启停
    engine.set_global_enabled(false);
    engine.pump_for(Duration::from_millis(50));
    assert!(!layered_alpha(h1).0, "disable global should clear WS_EX_LAYERED on non-layered target");
    engine.set_global_enabled(true);
    engine.pump_for(Duration::from_millis(50));
    assert_eq!(layered_alpha(h1).1, 127);

    engine.set_target_enabled(idx, false);
    engine.pump_for(Duration::from_millis(50));
    assert_eq!(layered_alpha(h1).1, 255);
    engine.set_target_enabled(idx, true);
    engine.pump_for(Duration::from_millis(50));
    assert_eq!(layered_alpha(h1).1, 127);

    // 5. 最小化抑制：最小化后底板隐藏、还原后恢复效果。
    // 注意：测试目标窗口与引擎同属一个进程，被钩子的 WINEVENT_SKIPOWNPROCESS 跳过，
    // 只能靠 500ms 周期 Ticker 兜底收敛，因此这里按条件轮询（上限 1500ms）而非固定短 sleep。
    let _ = unsafe { ShowWindow(h1, SW_MINIMIZE) };
    let min_deadline = std::time::Instant::now() + Duration::from_millis(1500);
    while std::time::Instant::now() < min_deadline && unsafe { IsWindowVisible(plate_hwnd).as_bool() } {
        engine.pump_for(Duration::from_millis(30));
    }
    assert!(!unsafe { IsWindowVisible(plate_hwnd).as_bool() }, "plate hidden while minimized");
    let _ = unsafe { ShowWindow(h1, SW_RESTORE) };
    let restore_deadline = std::time::Instant::now() + Duration::from_millis(1500);
    while std::time::Instant::now() < restore_deadline && layered_alpha(h1).1 != 127 {
        engine.pump_for(Duration::from_millis(30));
    }
    assert_eq!(layered_alpha(h1).1, 127, "alpha should recover after restore from minimize");

    // 6. 原本就是 LAYERED 且 alpha=200 的目标：停用/解绑后还原 200，且保留 LAYERED 位
    let (tx2, rx2) = mpsc::sync_channel(1);
    host_tx
        .send(WinCmd::Create { title: "CoreTestCustomAlpha".into(), layered: true, alpha: 200, reply: tx2 })
        .unwrap();
    let h2_val = rx2.recv_timeout(Duration::from_secs(5)).expect("create h2");
    let h2 = HWND(h2_val as *mut core::ffi::c_void);
    engine.pump_for(Duration::from_millis(100));
    let idx2 = engine.add_target_from_hwnd(h2).expect("add target h2");
    engine.pump_for(Duration::from_millis(200));
    assert_eq!(layered_alpha(h2).1, 127);
    assert!(engine.remove_target(idx2));
    assert_eq!(layered_alpha(h2), (true, 200), "originally layered target restored to alpha=200 with LAYERED preserved");

    // 7. 窗口销毁 → 解绑 → 新同名窗口自动重绑（3s 定时器）
    let _ = unsafe { PostMessageW(h1, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(4) && engine.targets().get(0).map(|c| c.bound).unwrap_or(false) {
        engine.pump_for(Duration::from_millis(60));
    }
    assert!(!engine.targets().get(0).map(|c| c.bound).unwrap_or(true), "destroyed target should become unbound");

    let (tx1b, rx1b) = mpsc::sync_channel(1);
    host_tx
        .send(WinCmd::Create { title: "CoreTestPrimary".into(), layered: false, alpha: 255, reply: tx1b })
        .unwrap();
    let h1b_val = rx1b.recv_timeout(Duration::from_secs(5)).expect("create h1 replacement");
    let h1b = HWND(h1b_val as *mut core::ffi::c_void);
    // 新窗口一出现可能马上被 WinEvent/重绑定时器抓绑；给它充足泵时间触发 3s 自动重绑
    let t1 = std::time::Instant::now();
    while t1.elapsed() < Duration::from_secs(9) {
        engine.pump_for(Duration::from_millis(100));
        if engine.targets().iter().any(|c| c.window_title == "CoreTestPrimary" && c.bound) { break; }
    }
    let card_after = engine.targets().into_iter().find(|c| c.display_name.contains("CoreTestPrimary") || c.window_title == "CoreTestPrimary").expect("card still present");
    assert!(card_after.bound, "auto-rebind should reconnect new window within 3s window");
    assert_eq!(card_after.hwnd, h1b.0 as isize);
    assert_eq!(layered_alpha(h1b).1, 127);

    // 8. 快照线程产出过缩略图（PrintWindow 工作正常）
    engine.request_snapshots();
    engine.pump_for(Duration::from_millis(800));
    assert!(thumbs.load(Ordering::Relaxed) > 0, "snapshot worker should deliver at least one thumbnail");

    // 9. 持久化 + 引擎重建：保存 dim=65 到独立配置文件，销毁引擎后用同一配置重建自动绑回
    engine.set_global_dim(65);
    engine.save_settings();
    assert!(cfg.exists(), "settings file persisted");
    engine.shutdown();
    drop(engine);
    assert!(!layered_alpha(h1b).0 && layered_alpha(h1b).1 == 255, "h1b restored on shutdown");

    let mut engine2 = EffectEngine::create(EngineOptions {
        config_path: Some(cfg.clone()),
        silent_startup: true,
        install_win_event: true,
        start_timers: true,
        listener: None,
    });
    engine2.pump_for(Duration::from_millis(600));
    assert_eq!(engine2.settings.background_alpha, 65, "persisted global dim loaded");
    let c2 = engine2.targets();
    assert_eq!(c2.len(), 1);
    assert!(c2[0].bound, "persisted target auto-bound on engine restart");
    assert_eq!(c2[0].dim_percent, 65);
    assert_eq!(layered_alpha(h1b).1, window_tinter::domain::effect_math::alpha_from_dim_percent(65), "restarted engine applies persisted dim");

    // 10. 新内核退出：所有窗口恢复原始状态
    engine2.shutdown();
    assert!(!layered_alpha(h1b).0 && layered_alpha(h1b).1 == 255, "h1b restored to opaque non-layered on shutdown");

    let _ = host_tx.send(WinCmd::Quit);
    let _ = unsafe { PostMessageW(h2, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    let _ = std::fs::remove_file(&cfg);
}

#[test]
fn save_failure_emits_rate_limited_status_notice() {
    use std::sync::{Arc, Mutex};
    let dir = std::env::temp_dir().join(format!("wt_eng_save_fail_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake_parent = dir.join("not_a_dir");
    std::fs::write(&fake_parent, b"x").unwrap();
    let cfg = fake_parent.join("settings.json");

    let statuses: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let s2 = statuses.clone();
    let mut eng = EffectEngine::create(EngineOptions {
        config_path: Some(cfg.clone()),
        silent_startup: true,
        install_win_event: false,
        start_timers: false,
        listener: Some(Box::new(move |ev| {
            if let EngineEvent::Status(msg) = ev {
                s2.lock().unwrap().push(msg);
            }
        })),
    });
    assert!(!eng.save_settings(), "save_settings must return false on unwritable dir");
    assert!(!eng.save_settings(), "still false on immediate retry");
    let msgs = statuses.lock().unwrap().clone();
    assert_eq!(msgs.len(), 1, "failure notice should be rate-limited, got {:?}", msgs);
    assert!(msgs[0].contains("配置写盘失败"), "notice must mention config write failure: {}", msgs[0]);
    assert!(eng.save_settings() == false);

    eng.shutdown();
    drop(eng);
    let _ = std::fs::remove_file(&fake_parent);
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn manual_refresh_binds_unbound_even_when_global_paused_and_delivers_thumbs() {
    let cfg: PathBuf = std::env::temp_dir().join(format!("wt_manual_refresh_{}.json", std::process::id()));
    let _ = std::fs::remove_file(&cfg);
    let host_tx = spawn_window_host();
    let thumbs = Arc::new(AtomicUsize::new(0));
    let thumbs_cb = thumbs.clone();
    let mut engine = EffectEngine::create(EngineOptions {
        config_path: Some(cfg.clone()),
        silent_startup: true,
        install_win_event: false,
        start_timers: false,
        listener: Some(Box::new(move |ev| {
            if let EngineEvent::Thumbnail { .. } = ev {
                thumbs_cb.fetch_add(1, Ordering::Relaxed);
            }
        })),
    });

    // 先建窗口加入目标再销毁 → 目标变成「未连接」配置
    let (tx1, rx1) = mpsc::sync_channel(1);
    host_tx.send(WinCmd::Create { title: "ManualRefreshRebindWnd".into(), layered: false, alpha: 255, reply: tx1 }).unwrap();
    let h1_val = rx1.recv_timeout(Duration::from_secs(5)).expect("create h1");
    let h1 = HWND(h1_val as *mut core::ffi::c_void);
    engine.pump_for(Duration::from_millis(150));
    let idx = engine.add_target_from_hwnd(h1).expect("add target h1");
    let _ = unsafe { PostMessageW(h1, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(3) {
        engine.tick_now();
        engine.pump_for(Duration::from_millis(50));
        if !engine.targets()[idx].bound { break; }
    }
    assert!(!engine.targets()[idx].bound, "closed window must become unbound");

    // 新建同名窗口，但保持自动定时器关闭且全局压暗暂停：旧刷新逻辑只会刷已绑定目标、完全不重连
    let (tx2, rx2) = mpsc::sync_channel(1);
    host_tx.send(WinCmd::Create { title: "ManualRefreshRebindWnd".into(), layered: false, alpha: 255, reply: tx2 }).unwrap();
    let h2_val = rx2.recv_timeout(Duration::from_secs(5)).expect("create h2");
    let h2 = HWND(h2_val as *mut core::ffi::c_void);
    engine.pump_for(Duration::from_millis(150));
    engine.set_global_enabled(false);
    assert!(!engine.targets()[idx].bound);

    let sum = engine.manual_refresh();
    assert_eq!(sum.bound, 1, "manual_refresh should reconnect unbound target even when global dim paused");
    assert_eq!(sum.newly_bound, 1);
    assert_eq!(sum.unbound, 0);
    assert_eq!(sum.queued_snapshots, 1);
    assert_eq!(engine.targets()[idx].hwnd, h2.0 as isize);

    // 连续立即再点一次：不得 panic，且在途抓图应合并补抓而不是报错
    let sum2 = engine.manual_refresh();
    assert_eq!(sum2.unbound, 0);

    engine.pump_for(Duration::from_millis(1500));
    assert!(thumbs.load(Ordering::Relaxed) > 0, "manual refresh should deliver fresh thumbnails");
    // 全局暂停期间手动重连只恢复/对齐状态，不得偷偷压暗窗口
    assert!(!layered_alpha(h2).0 && layered_alpha(h2).1 == 255, "manual refresh must not dim when global paused");

    // 无目标时统计为 0
    engine.shutdown();
    drop(engine);

    // 清理窗口线程
    let _ = host_tx.send(WinCmd::Quit);
    let _ = unsafe { PostMessageW(h2, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    let _ = std::fs::remove_file(&cfg);
}
