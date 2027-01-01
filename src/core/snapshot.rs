use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::app::diag::log;
use crate::win32::layered;
use crate::win32::window::{self, Rect};
use crate::win32::{hwnd_from_val, lp, wp, NULL_HWND};

pub const WM_APP_SNAPSHOT_RESULT: u32 = 0x8000 + 5;
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
const TIMEOUT_MS: u64 = 3000;
const QUEUE_CAPACITY: usize = 8;
const COOLDOWN_MS: u64 = 60_000;
/// done/expired 是单调 id 的只增集合：常驻运行时按水位线有界裁剪，避免慢泄漏
const ID_SET_LIMIT: usize = 1024;
const ID_SET_KEEP: usize = 512;

fn prune_ids(set: &mut HashSet<u64>) {
    if set.len() <= ID_SET_LIMIT {
        return;
    }
    let mut ids: Vec<u64> = set.iter().copied().collect();
    ids.sort_unstable();
    let cutoff = ids[ids.len() - ID_SET_KEEP];
    set.retain(|&id| id > cutoff);
}

/// 锁中毒恢复：worker/watchdog 任一持锁 panic 后仍能继续工作，避免缩略图永久停摆。
fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct SnapshotImage {
    pub width: i32,
    pub height: i32,
    /// 32bpp BGRA，自下而上（与 DIB 一致）
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SnapshotResult {
    pub hwnd: isize,
    pub image: Option<SnapshotImage>,
    pub failed: bool,
}

struct Request {
    id: u64,
    hwnd: isize,
    max_w: i32,
    max_h: i32,
    enqueued_ms: u64,
}

#[derive(Default)]
struct WorkerState {
    /// hwnd -> (req_id, enqueued_ms)
    pending: HashMap<isize, (u64, u64)>,
    current: Option<(u64, isize, u64)>,
    cooldown_until: HashMap<isize, u64>,
    /// 用户手动刷新时该 hwnd 正在抓图：当前任务完成后补抓一次最新画面，避免刷新请求被静默丢弃
    dirty_after_current: HashSet<isize>,
    done: HashSet<u64>,
    expired: HashSet<u64>,
}

pub struct SnapshotWorker {
    tx: mpsc::SyncSender<Request>,
    state: Arc<Mutex<WorkerState>>,
    results: Arc<Mutex<Vec<SnapshotResult>>>,
    main_hwnd: HWND,
    stop: Arc<AtomicBool>,
    next_id: Arc<AtomicU64>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl SnapshotWorker {
    pub fn new(main_hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Request>(QUEUE_CAPACITY);
        let state = Arc::new(Mutex::new(WorkerState::default()));
        let results = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let next_id = Arc::new(AtomicU64::new(1));

        let worker_state = state.clone();
        let worker_results = results.clone();
        let worker_stop = stop.clone();
        let tx_worker = tx.clone();
        let next_id_worker = next_id.clone();
        let main_hwnd_val = main_hwnd.0 as isize;
        let worker = std::thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                let Ok(job) = rx.recv() else { break };
                {
                    let mut st = lock_recover(&worker_state);
                    st.current = Some((job.id, job.hwnd, now_ms()));
                    st.pending.remove(&job.hwnd);
                }
                let expired = {
                    let st = lock_recover(&worker_state);
                    st.expired.contains(&job.id)
                };
                let image = if expired {
                    None
                } else {
                    capture(hwnd_from_val(job.hwnd), job.max_w, job.max_h)
                };
                let mut st = lock_recover(&worker_state);
                st.current = None;
                prune_ids(&mut st.done);
                prune_ids(&mut st.expired);
                if st.done.insert(job.id) {
                    let failed = image.is_none();
                    lock_recover(&worker_results).push(SnapshotResult {
                        hwnd: job.hwnd,
                        image,
                        failed,
                    });
                    let _ = unsafe { PostMessageW(hwnd_from_val(main_hwnd_val), WM_APP_SNAPSHOT_RESULT, wp(0), lp(0)) };
                }
                st.cooldown_until.remove(&job.hwnd);
                if st.dirty_after_current.remove(&job.hwnd) {
                    let id = next_id_worker.fetch_add(1, Ordering::Relaxed);
                    let now = now_ms();
                    st.pending.insert(job.hwnd, (id, now));
                    let req = Request {
                        id,
                        hwnd: job.hwnd,
                        max_w: job.max_w.max(136),
                        max_h: job.max_h.max(80),
                        enqueued_ms: now,
                    };
                    if tx_worker.try_send(req).is_err() {
                        st.pending.remove(&job.hwnd);
                    }
                }
            }
        });

        let wd_state = state.clone();
        let wd_results = results.clone();
        let wd_stop = stop.clone();
        let watchdog = std::thread::spawn(move || {
            while !wd_stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let now = now_ms();
                let mut to_expire: Vec<(u64, isize, bool)> = Vec::new();
                {
                    let mut st = lock_recover(&wd_state);
                    if let Some((id, key, started)) = st.current {
                        if now.saturating_sub(started) >= TIMEOUT_MS {
                            to_expire.push((id, key, true));
                            st.expired.insert(id);
                            st.current = None;
                            st.cooldown_until.insert(key, now + COOLDOWN_MS);
                        }
                    }
                    let queued: Vec<(u64, isize, u64)> = st
                        .pending
                        .iter()
                        .map(|(&k, &(id, enq))| (id, k, enq))
                        .collect();
                    for (id, key, enq) in queued {
                        if now.saturating_sub(enq) >= TIMEOUT_MS {
                            to_expire.push((id, key, false));
                            st.expired.insert(id);
                            st.pending.remove(&key);
                        }
                    }
                    if st.cooldown_until.len() > 32 {
                        st.cooldown_until.retain(|_, &mut until| until > now);
                    }
                    prune_ids(&mut st.done);
                    prune_ids(&mut st.expired);
                    for (id, key, failed) in to_expire {
                        if st.done.insert(id) {
                            lock_recover(&wd_results).push(SnapshotResult {
                                hwnd: key,
                                image: None,
                                failed,
                            });
                            let _ = unsafe { PostMessageW(hwnd_from_val(main_hwnd_val), WM_APP_SNAPSHOT_RESULT, wp(0), lp(0)) };
                        }
                    }
                }
            }
        });

        Self {
            tx,
            state,
            results,
            main_hwnd,
            stop,
            next_id,
            threads: vec![worker, watchdog],
        }
    }

    pub fn try_queue(&self, hwnd: HWND) -> bool {
        self.enqueue(hwnd, 128, 76, false)
    }

    /// 用户主动点击「刷新」：忽略超时冷却，抓 2 倍尺寸高清缩略图；若正在抓图中则登记补抓。
    pub fn request_fresh(&self, hwnd: HWND) -> bool {
        self.enqueue(hwnd, 136, 80, true)
    }

    fn enqueue(&self, hwnd: HWND, max_w: i32, max_h: i32, force: bool) -> bool {
        if hwnd == NULL_HWND {
            return false;
        }
        let now = now_ms();
        let key = hwnd.0 as isize;
        {
            let mut st = lock_recover(&self.state);
            if force {
                st.cooldown_until.remove(&key);
            } else if let Some(&until) = st.cooldown_until.get(&key) {
                if now < until {
                    return false;
                }
                st.cooldown_until.remove(&key);
            }
            if st.pending.contains_key(&key) {
                return true;
            }
            if st.current.map(|(_, k, _)| k == key).unwrap_or(false) {
                if force {
                    st.dirty_after_current.insert(key);
                }
                return true;
            }
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            st.pending.insert(key, (id, now));
            let req = Request {
                id,
                hwnd: key,
                max_w,
                max_h,
                enqueued_ms: now,
            };
            if self.tx.try_send(req).is_err() {
                st.pending.remove(&key);
                return false;
            }
        }
        true
    }

    pub fn drain_results(&self) -> Vec<SnapshotResult> {
        let mut v = lock_recover(&self.results);
        std::mem::take(&mut *v)
    }

    pub fn main_hwnd(&self) -> HWND {
        self.main_hwnd
    }
}

impl Drop for SnapshotWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // 不 join：PrintWindow 在目标进程无响应时可能长时间阻塞，退出不能卡在 join 上；
        // 分离线程句柄，进程退出时由系统回收。
        for t in self.threads.drain(..) {
            drop(t);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// PrintWindow 抓图 → 空白检测 → 缩放到 maxW×maxH 内，返回 BGRA 位图
pub fn capture(hwnd: HWND, max_w: i32, max_h: i32) -> Option<SnapshotImage> {
    if hwnd == NULL_HWND || !crate::win32::is_window(hwnd) || window::is_iconic(hwnd) {
        return None;
    }
    let r = window::get_window_rect(hwnd)?;
    let w = r.width();
    let h = r.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(1.0);
    let tw = ((w as f64 * scale).round() as i32).max(1);
    let th = ((h as f64 * scale).round() as i32).max(1);

    let screen_dc = layered::get_dc(NULL_HWND);
    if screen_dc.0.is_null() {
        return None;
    }
    let bmp = layered::create_compatible_bitmap(screen_dc, w, h);
    let src_dc = layered::create_compatible_dc(screen_dc);
    let dst_bmp = layered::create_compatible_bitmap(screen_dc, tw, th);
    let dst_dc = layered::create_compatible_dc(screen_dc);
    if bmp.0.is_null() || src_dc.0.is_null() || dst_bmp.0.is_null() || dst_dc.0.is_null() {
        layered::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(bmp.0));
        layered::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(dst_bmp.0));
        layered::delete_dc(src_dc);
        layered::delete_dc(dst_dc);
        layered::release_dc(NULL_HWND, screen_dc);
        return None;
    }

    let old_src = layered::select_object(src_dc, windows::Win32::Graphics::Gdi::HGDIOBJ(bmp.0));
    let ok = unsafe { PrintWindow(hwnd, src_dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) }.as_bool();
    let blank = ok && is_blank(src_dc, w, h);
    if ok && !blank {
        layered::select_object(dst_dc, windows::Win32::Graphics::Gdi::HGDIOBJ(dst_bmp.0));
        // HALFTONE 半色调缩放：默认 BLACKONWHITE 缩略图会丢像素产生锯齿杂点
        let _ = unsafe { SetStretchBltMode(dst_dc, HALFTONE) };
        let _ = unsafe { SetBrushOrgEx(dst_dc, 0, 0, None) };
        layered::stretch_blt(dst_dc, 0, 0, tw, th, src_dc, 0, 0, w, h);
    }
    let image = if ok && !blank {
        read_bitmap_bits(dst_dc, dst_bmp, tw, th)
    } else {
        None
    };

    if !old_src.0.is_null() {
        layered::select_object(src_dc, old_src);
    }
    layered::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(bmp.0));
    layered::delete_object(windows::Win32::Graphics::Gdi::HGDIOBJ(dst_bmp.0));
    layered::delete_dc(src_dc);
    layered::delete_dc(dst_dc);
    layered::release_dc(NULL_HWND, screen_dc);
    image
}

fn is_blank(dc: HDC, w: i32, h: i32) -> bool {
    let cx = w / 2;
    let cy = h / 2;
    let mut samples = 0;
    let mut black = 0;
    let mut y = (cy - 30).max(0);
    while y < (cy + 30).min(h) && samples < 40 {
        let mut x = (cx - 30).max(0);
        while x < (cx + 30).min(w) && samples < 40 {
            let px = unsafe { GetPixel(dc, x, y) };
            samples += 1;
            if px.0 & 0xFF < 10 && (px.0 >> 8) & 0xFF < 10 && (px.0 >> 16) & 0xFF < 10 {
                black += 1;
            }
            x += 6;
        }
        y += 6;
    }
    samples > 0 && black * 10 > samples * 8
}

fn read_bitmap_bits(dc: HDC, bmp: HBITMAP, w: i32, h: i32) -> Option<SnapshotImage> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: h, // 正数 = 自下而上
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default(); 1],
    };
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let rows = unsafe {
        GetDIBits(
            dc,
            bmp,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut core::ffi::c_void),
            &bmi as *const BITMAPINFO as *mut BITMAPINFO,
            DIB_RGB_COLORS,
        )
    };
    if rows == 0 {
        return None;
    }
    let _ = COLORREF(0);
    Some(SnapshotImage {
        width: w,
        height: h,
        bgra,
    })
}

pub fn log_snapshot(msg: &str) {
    log(msg);
}

#[allow(dead_code)]
fn unused_rect(_: Rect) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_sets_are_bounded_and_keep_recent_ids() {
        let mut done: HashSet<u64> = (1..=2000).collect();
        let mut expired: HashSet<u64> = (1..=2000).map(|i| i * 2).collect();
        prune_ids(&mut done);
        prune_ids(&mut expired);
        assert!(done.len() <= ID_SET_KEEP, "done len={}", done.len());
        assert!(done.contains(&2000));
        assert!(!done.contains(&1));
        assert!(expired.len() <= ID_SET_KEEP, "expired len={}", expired.len());
        assert!(expired.contains(&4000));
        assert!(!expired.contains(&2));
    }

    #[test]
    fn lock_recover_keeps_worker_alive_after_poison() {
        let m = Arc::new(Mutex::new(vec![1u32]));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("simulated worker panic while holding lock");
        })
        .join();
        assert!(m.lock().is_err(), "mutex should be poisoned after holder panic");
        let mut g = lock_recover(&m);
        g.push(2);
        assert_eq!(*g, vec![1, 2]);
    }
}
