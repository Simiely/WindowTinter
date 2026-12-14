using System;
using System.Collections.Concurrent;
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
        }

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
    /// 串行 + 队列容量 1 + 看门狗超时，卡死最多占用这一条后台线程，
    /// UI 侧 3 秒后解除 in-flight 并停 spinner，不会把线程池吃干。
    /// </summary>
    internal sealed class SnapshotWorker : IDisposable
    {
        private const int TimeoutMs = 3000;

        private readonly BlockingCollection<SnapshotRequest> _queue = new BlockingCollection<SnapshotRequest>(1);
        private readonly object _gate = new object();
        private readonly Thread _thread;
        private readonly Timer _watchdog;
        private SnapshotRequest _current;
        private long _currentStartMs;

        public SnapshotWorker()
        {
            _thread = new Thread(Loop) { IsBackground = true, Name = "WindowTinter.Snapshot" };
            _thread.Start();
            _watchdog = new Timer(CheckTimeout, null, 500, 500);
        }

        /// <summary>入队（队列满返回 false，调用方负责撤销 in-flight 标记）。</summary>
        public bool TryQueue(SnapshotRequest request)
            => request != null && !_queue.IsAddingCompleted && _queue.TryAdd(request);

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
                        job.DoneOnce();
                    }
                }
            }
            catch (ObjectDisposedException) { /* 退出时正常 */
            }
            catch (Exception ex) { Diag.Log("SnapshotWorker.Loop", ex); }
        }

        private static void CaptureAndEncode(SnapshotRequest job)
        {
            var bmp = SnapshotService.Capture(job.Hwnd, job.MaxW, job.MaxH);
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
            SnapshotRequest job;
            long started;
            lock (_gate) { job = _current; started = _currentStartMs; }
            if (job == null || job.TimedOut) return;
            if (Environment.TickCount64 - started < TimeoutMs) return;

            job.MarkTimedOut();
            Diag.Log($"snapshot timeout >{TimeoutMs}ms hwnd=0x{job.Hwnd.ToInt64():X}");
            Safe(() => job.OnFail?.Invoke("timeout"));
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
