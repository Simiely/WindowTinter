use windows::Win32::Foundation::HWND;
use crate::win32::hwnd_from_val;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::win32::{lp, wp};

pub const WM_APP_TICK: u32 = 0x8000 + 1;

/// 所有目标共享的 500ms 兜底轮询驱动源：后台线程只 PostMessage 到主窗口
pub struct Ticker {
    hwnd: HWND,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    pub fn start(hwnd: HWND, interval_ms: u64) -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hwnd_val = hwnd.0 as isize;
        let stop_clone = stop.clone();
        let thread = std::thread::spawn(move || {
            while !stop_clone.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(interval_ms));
                if stop_clone.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                if hwnd_val == 0 {
                    break;
                }
                let _ = unsafe { PostMessageW(hwnd_from_val(hwnd_val), WM_APP_TICK, wp(0), lp(0)) };
            }
        });
        Self {
            hwnd,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
