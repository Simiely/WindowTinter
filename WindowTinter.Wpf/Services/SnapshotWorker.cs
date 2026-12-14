using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Drawing;
using System.Threading;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media.Imaging;

namespace WindowTinter
{
    /// <summary>一次快照请求：抓图 → 编码为 BitmapSource → 回调（回调线程由调用方决定）。</summary>
    internal sealed class SnapshotRequest
    {
        public readonly IntPtr Hwnd;
        public readonly int MaxW;
        public readonly int MaxH;
        public readonly Action<BitmapSource> OnSuccess;
        public readonly Action<string> OnFail;
        public readonly Action OnDone;

        /// <summary>入队时刻：排队等待也计入超时，否则前面的任务挂死会让后面的请求永远等不到超时。</summary>
        public readonly long EnqueuedMs;

        private int _done;
        private int _timedOut;

        public SnapshotRequest(IntPtr hwnd, int maxW, int maxH,
            Action<BitmapSource> onSuccess, Action<string> onFail, Action onDone)
        {
            Hwnd = hwnd;
            MaxW = maxW;
            MaxH = maxH;
            OnSuccess = onSuccess;
            OnFail = onFail;
            OnDone = onDone;
            EnqueuedMs = Environment.TickCount64;
        }

        public long AgeMs => Environment.TickCount64 - EnqueuedMs;

        public bool TimedOut => Volatile.Read(ref _timedOut) != 0;
        public void MarkTimedOut() => Volatile.Write(ref _timedOut, 1);

        /// <summary>OnDone 只触发一次（超时与真正结束可能先后到达）。</summary>
        public void DoneOnce()
        {
            if (Interlocked.Exchange(ref _done, 1) != 0) return;
            try { OnDone?.Invoke(); } catch { }
        }
    }

    /// <summary>
    /// 快照专用单线程队列。
    /// PrintWindow 是阻塞同步调用，目标无响应时可能长时间不返回：
    /// 串行 + 有界队列 + 看门狗超时，卡死最多占用这一条后台线程，
    /// UI 侧 3 秒后解除 in-flight 并停 spinner，不会把线程池吃干。
    /// 队列容量 1 时「刷新全部快照」只有 1 个在跑 + 1 个排队，其余目标直接被丢弃
    /// （点了按钮没反应），所以放到 8：手动刷新一次最多排入「目标数」条请求，8 覆盖典型规模并留余量。
    /// 同一 hwnd 在排队/执行期间不重复入队（连点 ⟳ 不会堆积），队列因此天然有界于目标数。
    /// 超时分两层：正在跑的按「开始执行」计时，排队中的按「入队」计时——只盯正在跑的那一个，
    /// 会让前面任务挂死时后面的请求永远等不到超时（spinner 永转、in-flight 永不清）。
    /// 超时过的 hwnd 进 60 s 冷却，避免用户连点把任务反复塞给一个已经挂死的窗口。
    /// </summary>
    internal sealed class SnapshotWorker : IDisposable
    {
        private const int TimeoutMs = 3000;
        private const int QueueCapacity = 8;
        private const int CooldownMs = 60_000;

        private readonly Func<IntPtr, int, int, Bitmap> _capture;
        private readonly int _timeoutMs;
        private readonly int _cooldownMs;
        private readonly BlockingCollection<SnapshotRequest> _queue = new BlockingCollection<SnapshotRequest>(QueueCapacity);
        private readonly object _gate = new object();
        private readonly HashSet<IntPtr> _pending = new HashSet<IntPtr>();
        private readonly Dictionary<IntPtr, long> _cooldownUntil = new Dictionary<IntPtr, long>();
        private readonly Thread _thread;
        private readonly Timer _watchdog;
        private SnapshotRequest _current;
        private long _currentStartMs;

        public SnapshotWorker() : this(SnapshotService.Capture, TimeoutMs, CooldownMs) { }

        /// <summary>测试注入：替换抓图动作与超时/冷却时长，队列与看门狗逻辑保持生产同一份代码。</summary>
        internal SnapshotWorker(Func<IntPtr, int, int, Bitmap> capture, int timeoutMs, int cooldownMs)
        {
            _capture = capture;
            _timeoutMs = timeoutMs;
            _cooldownMs = cooldownMs;
            _thread = new Thread(Loop) { IsBackground = true, Name = "WindowTinter.Snapshot" };
            _thread.Start();
            _watchdog = new Timer(CheckTimeout, null, 500, 500);
        }

        /// <summary>入队（队列满、同一 hwnd 已在排队/执行、或该 hwnd 处于超时冷却时返回 false）。</summary>
        public bool TryQueue(SnapshotRequest request)
        {
            if (request == null || _queue.IsAddingCompleted) return false;

            long now = Environment.TickCount64;
            lock (_gate)
            {
                if (_cooldownUntil.TryGetValue(request.Hwnd, out long until))
                {
                    if (now < until) return false;   // 刚超时过：别再塞给同一个卡住的窗口
                    _cooldownUntil.Remove(request.Hwnd);
                }
                if (!_pending.Add(request.Hwnd)) return false; // 同一目标已有请求在排队/执行
            }

            if (_queue.TryAdd(request)) return true;

            lock (_gate) _pending.Remove(request.Hwnd);
            return false;
        }

        /// <summary>请求生命周期结束（完成或超时）时解除 hwnd 占用，允许同一目标重新排队。</summary>
        private void Forget(SnapshotRequest job)
        {
            lock (_gate) _pending.Remove(job.Hwnd);
        }

        private void SetCooldown(IntPtr hwnd, long now)
        {
            lock (_gate)
            {
                if (_cooldownUntil.Count > 32)
                {
                    foreach (var k in new List<IntPtr>(_cooldownUntil.Keys))
                        if (_cooldownUntil[k] <= now) _cooldownUntil.Remove(k);
                }
                _cooldownUntil[hwnd] = now + _cooldownMs;
            }
        }

        private void ClearCooldown(IntPtr hwnd)
        {
            lock (_gate) _cooldownUntil.Remove(hwnd);
        }

        private void Loop()
        {
            try
            {
                foreach (var job in _queue.GetConsumingEnumerable())
                {
                    lock (_gate) { _current = job; _currentStartMs = Environment.TickCount64; }
                    try
                    {
                        if (!job.TimedOut) CaptureAndEncode(job);
                    }
                    catch (Exception ex) { Diag.Log("SnapshotWorker", ex); }
                    finally
                    {
                        lock (_gate) { _current = null; }
                        ClearCooldown(job.Hwnd); // 抓取已返回（无论成败）：窗口没卡死，冷却随即解除
                        Forget(job);
                        job.DoneOnce();
                    }
                }
            }
            catch (ObjectDisposedException) { /* 退出时正常 */
            }
            catch (Exception ex) { Diag.Log("SnapshotWorker.Loop", ex); }
        }

        private void CaptureAndEncode(SnapshotRequest job)
        {
            var bmp = _capture(job.Hwnd, job.MaxW, job.MaxH);
            if (bmp == null)
            {
                if (!job.TimedOut) Safe(() => job.OnFail?.Invoke("capture-failed"));
                return;
            }

            BitmapSource src = null;
            try
            {
                IntPtr hbit = bmp.GetHbitmap();
                try
                {
                    src = Imaging.CreateBitmapSourceFromHBitmap(
                        hbit, IntPtr.Zero, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
                }
                finally { Native.DeleteObject(hbit); }
                src.Freeze(); // Freeze 后跨线程安全
            }
            catch (Exception ex) { Diag.Log("Snapshot encode", ex); }
            finally { bmp.Dispose(); }

            if (job.TimedOut) return; // 超时后迟到的结果直接丢弃
            if (src == null) Safe(() => job.OnFail?.Invoke("encode-failed"));
            else Safe(() => job.OnSuccess?.Invoke(src));
        }

        private void CheckTimeout(object _)
        {
            long now = Environment.TickCount64;

            // 1) 正在跑的任务：从开始执行算超时
            SnapshotRequest job;
            long started;
            lock (_gate) { job = _current; started = _currentStartMs; }
            if (job != null && !job.TimedOut && now - started >= _timeoutMs)
                Expire(job, now, "timeout");

            // 2) 排队中的任务：从入队算超时。不做这一步的话，前面任务挂死会让后面所有请求
            //    永远轮不到成为 current、永远等不到超时（spinner 永转、in-flight 永不清）。
            SnapshotRequest[] waiting;
            try { waiting = _queue.ToArray(); }
            catch (ObjectDisposedException) { return; }
            foreach (var q in waiting)
            {
                if (q == null || q.TimedOut) continue;
                if (now - q.EnqueuedMs < _timeoutMs) continue;
                Expire(q, now, "queue-timeout");
            }
        }

        /// <summary>超时收尾：标记 → 回调失败 → 解除占用 → 记录冷却 → 只会触发一次的 OnDone。</summary>
        private void Expire(SnapshotRequest job, long now, string reason)
        {
            job.MarkTimedOut();
            Diag.Log($"snapshot {reason} >{_timeoutMs}ms hwnd=0x{job.Hwnd.ToInt64():X}");
            Safe(() => job.OnFail?.Invoke(reason));
            Forget(job);
            if (reason == "timeout")
            {
                // 只有「确实还卡在 PrintWindow 里」才冷却：偶发慢一次（大窗口/GPU 合成）不该封 60 s
                bool stillStuck;
                lock (_gate) stillStuck = _current == job;
                if (stillStuck) SetCooldown(job.Hwnd, now);
            }
            job.DoneOnce(); // 立即解除 UI 侧 in-flight / 停 spinner
        }

        private static void Safe(Action a)
        {
            try { a?.Invoke(); } catch { }
        }

        public void Dispose()
        {
            try { _queue.CompleteAdding(); } catch { }
            try { _watchdog.Dispose(); } catch { }
            try { _queue.Dispose(); } catch { }
        }
    }
}
