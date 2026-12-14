using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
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
    /// 串行 + 有界队列 + 看门狗超时，卡死最多占用这一条后台线程，
    /// UI 侧 3 秒后解除 in-flight 并停 spinner，不会把线程池吃干。
    /// 队列容量 1 时「刷新全部快照」只有 1 个在跑 + 1 个排队，其余目标直接被丢弃
    /// （点了按钮没反应），所以放到 8：手动刷新一次最多排入「目标数」条请求，8 覆盖典型规模并留余量。
    /// 同一 hwnd 在排队/执行期间不重复入队（连点 ⟳ 不会堆积），队列因此天然有界于目标数。
    /// </summary>
    internal sealed class SnapshotWorker : IDisposable
    {
        private const int TimeoutMs = 3000;
        private const int QueueCapacity = 8;

        private readonly BlockingCollection<SnapshotRequest> _queue = new BlockingCollection<SnapshotRequest>(QueueCapacity);
        private readonly object _gate = new object();
        private readonly HashSet<IntPtr> _pending = new HashSet<IntPtr>();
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

        /// <summary>入队（队列满或同一 hwnd 已在排队/执行时返回 false，调用方负责撤销 in-flight 标记）。</summary>
        public bool TryQueue(SnapshotRequest request)
        {
            if (request == null || _queue.IsAddingCompleted) return false;

            lock (_gate)
            {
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
                        Forget(job);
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
            Forget(job);      // 超时后允许同一目标重试（原调用可能仍卡在 PrintWindow 里，但那只是后台串行代价）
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
