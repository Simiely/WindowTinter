using System;

namespace WindowTinter
{
    /// <summary>目标条目：一个已绑定目标的运行时状态。封装：配置（TargetInfo）、跟踪器（TargetTracker）、黑底（BlackPlate）。</summary>
    internal class TargetEntry
    {
        public TargetInfo Info;
        public TargetTracker Tracker;
        public BlackPlate Plate;
        public TargetState Applied;           // 已实际落到系统上的效果状态（差异应用用，唯一事实来源）
        public bool? OriginallyLayered;       // 目标窗口原生是否 WS_EX_LAYERED（首次置透明前记录，用于还原时决定是否可移除该样式）

        // ── 绑定前捕获的原始状态（释放/退出时按原值还原，而不是写死 255 / NOTOPMOST）──
        public long OriginalExStyle;          // 绑定时的原始 GWL_EXSTYLE（含 LAYERED / TOPMOST 原值）
        public bool OriginalLayered;          // 原始是否分层窗口
        public bool OriginalTopmost;          // 原始是否置顶
        public bool OriginalAlphaKnown;       // 是否成功读回原始 alpha（UpdateLayeredWindow 窗口读不到）
        public byte OriginalAlpha = 255;      // 原始 alpha（SetLayeredWindowAttributes 读回值）
        public bool StateCaptured;            // 是否成功捕获（失败时释放回退到旧逻辑）

        // ── 最小化抑制（实测：事件即隐藏 0–16ms，黑块在动画结束 ~175ms 才暴露）──
        // 状态转移只经 Begin/End/Resolve；「是否仍抑制」的判断唯一在 TargetState.IsMinimizeSuppressionActive。
        private bool _minimizeSuppressed;       // MINIMIZESTART 后抑制底板重显，直到恢复或轮询确认非最小化
        private long _minimizeSuppressedAtMs;   // 抑制起始 tick（避免动画期间的 LOCATIONCHANGE 提前解除抑制）

        /// <summary>MINIMIZESTART：立即进入抑制并记录起始 tick。</summary>
        public void BeginMinimizeSuppression()
        {
            _minimizeSuppressed = true;
            _minimizeSuppressedAtMs = Environment.TickCount64;
        }

        /// <summary>MINIMIZEEND：立即解除抑制。</summary>
        public void EndMinimizeSuppression() => _minimizeSuppressed = false;

        /// <summary>本次 Apply 的有效抑制态：恢复且超过动画窗口后自动清位并返回 false（兜底事件丢失）。</summary>
        public bool ResolveMinimizeSuppression(bool visible, long nowMs)
        {
            bool active = TargetState.IsMinimizeSuppressionActive(_minimizeSuppressed, visible, _minimizeSuppressedAtMs, nowMs);
            if (_minimizeSuppressed && !active) _minimizeSuppressed = false;
            return active;
        }
    }
}
