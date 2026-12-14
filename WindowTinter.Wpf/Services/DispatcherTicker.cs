using System;
using System.Windows.Threading;

namespace WindowTinter
{
    /// <summary>UI 线程定时器实现：原来直接写在 TargetTracker 里的 DispatcherTimer，行为不变。</summary>
    internal sealed class DispatcherTicker : ITicker
    {
        private readonly DispatcherTimer _timer;

        public event Action Tick;

        public DispatcherTicker(TimeSpan interval)
        {
            _timer = new DispatcherTimer { Interval = interval };
            _timer.Tick += (_, _) => Tick?.Invoke();
        }

        public void Start() => _timer.Start();

        public void Stop() => _timer.Stop();

        public void Dispose()
        {
            try { _timer.Stop(); } catch { }
        }
    }
}
