using System;

namespace WindowTinter
{
    /// <summary>
    /// 周期性驱动源：把「多久刷一次」从 Tracker 里拆出去。
    /// 生产用 DispatcherTicker（UI 线程 DispatcherTimer）；单测可注入手动推时钟的假实现，
    /// TargetTracker 因此不再直接依赖 WPF Dispatcher。
    /// </summary>
    internal interface ITicker : IDisposable
    {
        event Action Tick;
        void Start();
        void Stop();
    }
}
