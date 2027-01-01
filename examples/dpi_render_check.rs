//! 多 DPI 离屏渲染验证：在真实 RenderContext / NativeApp 上以 120 (125%) / 144 (150%) DPI 渲染并导出像素。
use std::path::PathBuf;

use windows::Win32::Foundation::{HANDLE, HWND};
use window_tinter::core::engine::{EffectEngine, EngineOptions};
use window_tinter::domain::target_info::TargetInfo;
use window_tinter::native_ui::render::RenderContext;
use window_tinter::native_ui::state::{EditField, NativeApp, View, PANEL_W_DIP, DEF_H_DIP};

fn main() {
    let out_dir = std::env::args().nth(1).map(PathBuf::from).expect("out dir arg");
    let config_path = out_dir.join("dpi_check.settings.json");
    let _ = std::fs::remove_file(&config_path);

    for &dpi in &[96u32, 120, 144] {
        let opts = EngineOptions {
            config_path: Some(config_path.clone()),
            silent_startup: true,
            install_win_event: false,
            start_timers: false,
            listener: None,
        };
        let mut engine = EffectEngine::create(opts);
        engine.settings.targets.clear();
        let mut t1 = TargetInfo::new("cloudmusic.exe", "我喜欢的音乐 - 网易云音乐", "OrpheusBrowserHost");
        t1.alias = "我喜欢的音乐".into();
        engine.settings.targets.push(t1);
        let mut t2 = TargetInfo::new("chrome.exe", "【4K】星际穿越混剪 - 哔哩哔哩", "Chrome_WidgetWin_1");
        t2.alias = "B站播放器".into();
        t2.is_customized = true;
        t2.background_alpha = 35;
        t2.corner_radius = 22;
        t2.backdrop_customized = true;
        t2.backdrop_black_plate = false;
        engine.settings.targets.push(t2);
        let mut t3 = TargetInfo::new("windowsterminal.exe", "Terminal - cargo build --release", "CASCADIA_HOSTING_WINDOW_CLASS");
        t3.alias = "构建终端".into();
        engine.settings.targets.push(t3);
        engine.settings.window_left = 0.0;
        engine.settings.window_top = 0.0;

        let render = RenderContext::new(dpi);
        let mut app = NativeApp {
            hwnd: HWND::default(),
            engine,
            render,
            scope: window_tinter::app::scope::InstanceScope::named("WindowTinter.DpiCheck"),
            thumbs: Default::default(),
            tray: None,
            view: View::Main,
            filter: 0,
            search_text: String::new(),
            search_open: false,
            expanded: Some(1),
            expand_dirty: true,
            selected: Some(1),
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
            show_event: HANDLE::default(),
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

        let w = app.render.px(PANEL_W_DIP);
        let h = app.render.px(DEF_H_DIP);
        assert!(app.render.resize_surface(w, h, dpi));
        app.set_notice("黑底板已恢复与全局同步".to_string());
        app.draw();
        let bgra = app.render.dump_bgra();
        std::fs::write(out_dir.join(format!("dpi_{dpi}.bgra")), bgra).unwrap();

        // Also render settings view at this DPI
        app.view = View::Settings;
        app.notice = None;
        app.update_progress = "当前已是最新版本 v8.0.0".into();
        app.draw();
        std::fs::write(out_dir.join(format!("settings_{dpi}.bgra")), app.render.dump_bgra()).unwrap();

        let _ = EditField::Search;
        app.engine.shutdown();
        println!("rendered dpi={dpi} size={w}x{h} hits={}", app.hits.len());
    }
    let _ = std::fs::remove_file(&config_path);
}
