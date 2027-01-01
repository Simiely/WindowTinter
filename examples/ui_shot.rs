//! 临时/调试预览工具：离屏渲染主界面（真实绑定测试窗口 + 缩略图抓图），导出 BGRA 供转 PNG 检查。
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use window_tinter::core::engine::{EffectEngine, EngineEvent, EngineOptions};
use window_tinter::core::snapshot::SnapshotImage;
use window_tinter::native_ui::render::RenderContext;
use window_tinter::native_ui::state::{NativeApp, View, DEF_H_DIP};

static THUMBS: Mutex<Vec<(isize, SnapshotImage)>> = Mutex::new(Vec::new());

unsafe extern "system" fn target_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT | 0x0317 => {
            // WM_PAINT or WM_PRINTCLIENT
            let mut ps = PAINTSTRUCT::default();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                HDC(lp.0 as *mut core::ffi::c_void)
            };
            let mut rc = windows::Win32::Foundation::RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (c1, c2, c3) = match hwnd.0 as usize % 3 {
                0 => (0xB47A3Eu32, 0xE8B44Cu32, 0x2B1D12u32), // warm
                1 => (0x2D6A4Fu32, 0x95D5B2u32, 0x0B2545u32), // green/blue
                _ => (0x3A0CA3u32, 0x4CC9F0u32, 0x14213Du32), // purple/cyan
            };
            let _ = FillRect(dc, &rc, CreateSolidBrush(COLORREF(c1)));
            let band = |l: i32, t: i32, r: i32, b: i32, c: u32| {
                let br = CreateSolidBrush(COLORREF(c));
                let rr = windows::Win32::Foundation::RECT { left: l, top: t, right: r, bottom: b };
                let _ = FillRect(dc, &rr, br);
                let _ = DeleteObject(HGDIOBJ(br.0));
            };
            band(rc.right / 3, 0, rc.right / 3 + 24, rc.bottom, c2);
            band(0, rc.bottom / 2, rc.right, rc.bottom / 2 + 18, c3);
            if msg == WM_PAINT {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).unwrap() };
    let out_dir = std::env::args().nth(1).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("ui_shot_out"));
    let _ = std::fs::create_dir_all(&out_dir);
    let cfg_path = out_dir.join("shot.settings.json");
    let _ = std::fs::remove_file(&cfg_path);

    let class_name: Vec<u16> = "UiShotTargetWnd\0".encode_utf16().collect();
    let hinst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap() };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(target_proc),
        hInstance: HINSTANCE(hinst.0),
        lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let titles = ["我喜欢的音乐 - 网易云音乐", "【4K】星际穿越混剪 - 哔哩哔哩", "Terminal - cargo build --release"];
    let mut hwnds = Vec::new();
    for (i, t) in titles.iter().enumerate() {
        let w: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(w.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                1300 + (i as i32) * 60,
                100 + (i as i32) * 80,
                960,
                600,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(hinst.0),
                None,
            )
            .unwrap()
        };
        hwnds.push(h);
    }
    let _ = &hwnds;


    for &dpi in &[96u32, 144] {
        for h in &hwnds {
            let _ = unsafe { InvalidateRect(*h, None, true) };
        }
        let opts = EngineOptions {
            config_path: Some(cfg_path.clone()),
            silent_startup: true,
            install_win_event: false,
            start_timers: false,
            listener: Some(Box::new(|ev| {
                if let EngineEvent::Thumbnail { hwnd, image } = ev {
                    THUMBS.lock().unwrap().push((hwnd, image));
                }
            })),
        };
        let mut engine = EffectEngine::create(opts);
        let aliases = ["我喜欢的音乐", "B站播放器", "构建终端"];
        for (i, h) in hwnds.iter().enumerate() {
            if let Ok(idx) = engine.add_target_from_hwnd(*h) {
                engine.settings.targets[idx].alias = aliases[i].to_string();
                if i == 1 {
                    engine.set_target_dim(idx, 35);
                }
            }
        }
        engine.settings.enabled = true;
        engine.settings.window_left = 0.0;
        engine.settings.window_top = 0.0;
        engine.refresh_bound_targets();

        let mut app = NativeApp {
            hwnd: HWND::default(),
            engine,
            render: RenderContext::new(dpi),
            scope: window_tinter::app::scope::InstanceScope::named("WindowTinter.UiShot"),
            thumbs: Default::default(),
            tray: None,
            view: View::Main,
            filter: 0,
            search_text: String::new(),
            search_open: false,
            expanded: None,
            expand_dirty: true,
            selected: None,
            list_scroll: 0,
            list_max_scroll: 0,
            settings_scroll: 0,
            settings_max_scroll: 0,
            hover_pos: (-1, -1),
            hits: Vec::new(),
            active_slider: None,
            edit_focus: None,
            alias_buf: String::new(),
            cursor_char: 0,
            caret_active: false,
            search_rect: Default::default(),
            alias_rect: (usize::MAX, Default::default()),
            show_event: windows::Win32::Foundation::HANDLE::default(),
            really_quit: false,
            balloon_shown: false,
            picker: None,
            picker_owner_visible: false,
            notice: None,
            release: None,
            downloading: false,
            update_progress: String::new(),
            resize_ht: 0,
            resize_origin: (0, 0, 0, 0, 0, 0),
            hotkey_registered: true,
            checking_update: false,
            region_round_fallback: false,
            last_refresh_at: None,
        };

        let w = app.render.px(window_tinter::native_ui::state::PANEL_W_DIP);
        let h = app.render.px(DEF_H_DIP);
        assert!(app.render.resize_surface(w, h, dpi));
        app.engine.request_snapshots();

        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(2500) {
            unsafe {
                let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let batch: Vec<_> = THUMBS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
            for (k, img) in batch {
                if let Some(tex) = app.render.create_thumb_texture(img.width, img.height, &img.bgra) {
                    app.thumbs.insert(k, tex);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("dpi={} thumbs={}", dpi, app.thumbs.len());
        app.draw();
        let bgra = app.render.dump_bgra();
        std::fs::write(out_dir.join(format!("main_{dpi}.bgra")), bgra).unwrap();
        let ref_r = app.hits.iter().find_map(|h| match h.kind {
            window_tinter::native_ui::state::HitKind::Button(window_tinter::native_ui::state::Action::RefreshShots) => Some(h.rect),
            _ => None,
        });
        if let Some(rr) = ref_r {
            app.hover_pos = ((rr.left + rr.right) / 2, (rr.top + rr.bottom) / 2);
            app.draw();
            std::fs::write(out_dir.join(format!("main_hover_{dpi}.bgra")), app.render.dump_bgra()).unwrap();
            app.hover_pos = (-1, -1);
        }

        // 再渲染一张「刷新中 + 悬停高亮」状态，验证旋转角度与配色
        let ref_rect = app.hits.iter().find_map(|h| match h.kind {
            window_tinter::native_ui::state::HitKind::Button(window_tinter::native_ui::state::Action::RefreshShots) => Some(h.rect),
            _ => None,
        });
        if let Some(rr) = ref_rect {
            app.hover_pos = ((rr.left + rr.right) / 2, (rr.top + rr.bottom) / 2);
            app.last_refresh_at = Some(Instant::now() - Duration::from_millis(200));
            app.draw();
            std::fs::write(out_dir.join(format!("main_spin_{dpi}.bgra")), app.render.dump_bgra()).unwrap();
        }
        app.engine.shutdown();
    }
}
