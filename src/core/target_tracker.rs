use windows::Win32::Foundation::HWND;

use crate::diag_inc;
use crate::win32::dwm;
use crate::win32::window::{
    self, get_dpi_for_window, get_window_class, get_window_pid, get_window_text, Rect,
};
use crate::win32::NULL_HWND;

pub const MIN_TARGET_SIZE: i32 = 100;

pub struct TargetTracker {
    pub target_handle: HWND,
    pub is_target_cloaked: bool,
    has_last: bool,
    last_rect: Rect,
    last_visible: bool,
    on_update: Box<dyn FnMut(Rect, bool)>,
}

impl TargetTracker {
    pub fn new<F: FnMut(Rect, bool) + 'static>(on_update: F) -> Self {
        Self {
            target_handle: NULL_HWND,
            is_target_cloaked: false,
            has_last: false,
            last_rect: Rect::default(),
            last_visible: false,
            on_update: Box::new(on_update),
        }
    }

    pub fn on_tick(&mut self) {
        diag_inc!(ticks);
        let h = self.target_handle;
        if h == NULL_HWND {
            return;
        }
        if self.has_last && self.last_visible {
            diag_inc!(fast);
            diag_inc!(cloak);
            let Some(cloaked) = dwm::try_is_cloaked(h) else {
                self.refresh();
                return;
            };
            if cloaked == self.is_target_cloaked {
                return;
            }
            if cloaked {
                self.is_target_cloaked = true;
                diag_inc!(updates);
                (self.on_update)(self.last_rect, self.last_visible);
                return;
            }
            self.refresh();
            return;
        }
        if self.has_last && !self.last_visible {
            diag_inc!(hidden);
            diag_inc!(vis);
            if !window::is_window_visible(h) {
                return;
            }
            diag_inc!(iconic);
            if window::is_iconic(h) {
                return;
            }
            self.refresh();
            return;
        }
        self.refresh();
    }

    pub fn refresh(&mut self) {
        diag_inc!(full);
        diag_inc!(is_window);
        let h = self.target_handle;
        if h == NULL_HWND || !crate::win32::is_window(h) {
            if self.has_last {
                self.has_last = false;
                self.is_target_cloaked = false;
                self.last_visible = false;
                diag_inc!(updates);
                (self.on_update)(Rect::default(), false);
            }
            return;
        }
        diag_inc!(cloak);
        let cloaked = dwm::is_cloaked(h);
        diag_inc!(vis);
        let mut visible = window::is_window_visible(h);
        if visible {
            diag_inc!(iconic);
            visible = !window::is_iconic(h);
        }
        diag_inc!(rect);
        let Some(r) = window::get_window_rect(h) else {
            return;
        };
        let changed = !self.has_last
            || visible != self.last_visible
            || cloaked != self.is_target_cloaked
            || r != self.last_rect;
        self.is_target_cloaked = cloaked;
        self.last_rect = r;
        self.last_visible = visible;
        self.has_last = true;
        if !changed {
            return;
        }
        diag_inc!(updates);
        (self.on_update)(r, visible);
    }

    pub fn last_visible(&self) -> bool {
        self.last_visible
    }

    pub fn refresh_now(&mut self) {
        self.refresh();
    }

    /// 前台切换/设置变更专用：复用最近已知状态强制触发 OnUpdate
    pub fn refresh_foreground(&mut self) {
        diag_inc!(is_window);
        let h = self.target_handle;
        if h == NULL_HWND || !crate::win32::is_window(h) {
            return;
        }
        if !self.has_last {
            self.refresh();
            return;
        }
        diag_inc!(updates);
        (self.on_update)(self.last_rect, self.last_visible);
    }

    pub fn is_acceptable_target(h: HWND) -> bool {
        if !window::is_window_visible(h) || window::is_iconic(h) {
            return false;
        }
        window::get_window_rect(h)
            .map(|r| r.width() >= MIN_TARGET_SIZE && r.height() >= MIN_TARGET_SIZE)
            .unwrap_or(false)
    }
}

#[derive(Clone)]
struct Candidate {
    handle: HWND,
    title: String,
    class: String,
    area: i64,
}

fn normalize_process_name(proc: &str) -> String {
    let lower = proc.to_lowercase();
    lower
        .strip_suffix(".exe")
        .map(|s| s.to_string())
        .unwrap_or(lower)
}

/// 枚举指定进程全部可接受顶层窗口
fn enumerate_process_windows(proc: &str, exclude: &[HWND]) -> Vec<Candidate> {
    let mut list = Vec::new();
    window::enum_acceptable_windows(proc, exclude, |h, r, class| {
        list.push(Candidate {
            handle: h,
            title: get_window_text(h).to_lowercase(),
            class: class.to_string(),
            area: (r.width() as i64) * (r.height() as i64),
        });
    });
    list
}

/// 按 进程 + 类名/标题 重绑匹配，返回 (句柄, 匹配依据)
pub fn find_match(
    title: &str,
    process_name: &str,
    exclude: &[HWND],
    window_class: &str,
) -> (HWND, &'static str) {
    let proc = normalize_process_name(process_name);
    if proc.is_empty() {
        return (NULL_HWND, "no-process");
    }
    let candidates = enumerate_process_windows(&proc, exclude);
    if candidates.is_empty() {
        return (NULL_HWND, "no-window");
    }
    let mut pool = candidates;
    if !window_class.trim().is_empty() {
        let by_class: Vec<Candidate> = pool
            .iter()
            .filter(|c| c.class.eq_ignore_ascii_case(window_class))
            .cloned()
            .collect();
        if !by_class.is_empty() {
            pool = by_class;
        }
    }
    let kw = title.trim().to_lowercase();
    if !kw.is_empty() {
        if let Some(c) = pool.iter().find(|c| c.title == kw) {
            return (c.handle, "exact-title");
        }
        if let Some(c) = pool.iter().find(|c| c.title.contains(&kw)) {
            return (c.handle, "contains-title");
        }
    }
    if pool.len() == 1 {
        return (pool[0].handle, "unique-window");
    }
    pool.sort_by(|a, b| b.area.cmp(&a.area));
    (pool[0].handle, "largest-area")
}

pub fn target_identity(h: HWND) -> (String, String, String) {
    (
        crate::win32::process::get_process_image_name(get_window_pid(h)).unwrap_or_default(),
        get_window_text(h),
        get_window_class(h),
    )
}

pub fn dpi_for(h: HWND) -> u32 {
    get_dpi_for_window(h)
}
