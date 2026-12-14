using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Threading;
using System.Windows.Media.Imaging;
using Xunit;

namespace WindowTinter.Tests
{
    /// <summary>
    /// P-01 回归：PrintWindow 永久挂住时，排在后面的请求也必须按时超时（而不是永远等成 current），
    /// 超时后的 hwnd 进冷却，抓取返回后冷却自动解除，迟到的抓图结果被丢弃。
    /// 用注入的「挂死桩」替代真实 PrintWindow，队列与看门狗走生产同一份代码。
    /// </summary>
    public class SnapshotWorkerTests
    {
        private static readonly IntPtr HwndA = new IntPtr(0x1001);
        private static readonly IntPtr HwndB = new IntPtr(0x1002);

        private static SnapshotRequest Req(IntPtr hwnd, Action<BitmapSource> ok = null,
            Action<string> fail = null, Action done = null)
            => new SnapshotRequest(hwnd, 64, 64, ok, fail, done);

        [Fact]
        public void StuckCapture_ExpiresRunningAndQueuedRequests()
        {
            using (var gate = new ManualResetEventSlim(false))
            using (var worker = new SnapshotWorker((h, w, hh) => { gate.Wait(5000); return null; }, 150, 60_000))
            {
                var reasons = new ConcurrentQueue<string>();
                var doneA = new ManualResetEventSlim(false);
                var doneB = new ManualResetEventSlim(false);

                Assert.True(worker.TryQueue(Req(HwndA, fail: r => reasons.Enqueue("A:" + r), done: doneA.Set)));
                Assert.True(worker.TryQueue(Req(HwndB, fail: r => reasons.Enqueue("B:" + r), done: doneB.Set)));

                Assert.True(doneA.Wait(3000), "正在执行的任务未在超时后收尾");
                Assert.True(doneB.Wait(3000), "排队中的任务未在超时后收尾（P-01 原缺陷）");

                Assert.Contains("A:timeout", reasons);
                Assert.Contains("B:queue-timeout", reasons);
            }
        }

        [Fact]
        public void TimedOutHwnd_IsCooledDown_ThenReleasedWhenCaptureReturns()
        {
            using (var gate = new ManualResetEventSlim(false))
            using (var worker = new SnapshotWorker((h, w, hh) => { gate.Wait(5000); return null; }, 150, 60_000))
            {
                var done = new ManualResetEventSlim(false);
                Assert.True(worker.TryQueue(Req(HwndA, done: done.Set)));
                Assert.True(done.Wait(3000), "首个请求未超时收尾");

                // 仍卡在抓图里 → 冷却期内同一 hwnd 不再接受新请求
                Assert.False(worker.TryQueue(Req(HwndA)));

                // 抓图返回（窗口没真卡死）→ Loop 收尾时解除冷却
                gate.Set();
                bool requeued = false;
                var sw = Stopwatch.StartNew();
                while (sw.ElapsedMilliseconds < 3000)
                {
                    if (worker.TryQueue(Req(HwndA))) { requeued = true; break; }
                    Thread.Sleep(20);
                }
                Assert.True(requeued, "抓图返回后冷却未解除");
            }
        }

        [Fact]
        public void LateCaptureResult_IsDroppedAfterTimeout()
        {
            using (var gate = new ManualResetEventSlim(false))
            using (var worker = new SnapshotWorker(
                (h, w, hh) => { gate.Wait(5000); return new Bitmap(4, 4); }, 150, 60_000))
            {
                int successes = 0;
                var failures = new ConcurrentQueue<string>();
                var done = new ManualResetEventSlim(false);
                Assert.True(worker.TryQueue(Req(HwndA,
                    ok: _ => Interlocked.Increment(ref successes),
                    fail: r => failures.Enqueue(r),
                    done: done.Set)));

                Assert.True(done.Wait(3000), "请求未超时收尾");
                gate.Set();                     // 超时后迟到的结果
                Thread.Sleep(500);

                Assert.Equal(0, Volatile.Read(ref successes));
                Assert.Contains("timeout", failures);
            }
        }
    }
}
