namespace WindowTinter
{
    /// <summary>
    /// 目标窗口 + 黑底板的「期望外观状态」（单一事实来源，底座 1）。
    /// EffectApplier 是唯一计算者：由开关/暗度/可见性/cloak 算出本状态，与 TargetEntry.Applied 逐项比较，
    /// 状态没变就不落任何系统调用，变了才按差异落 Win32。纯值类型，不依赖 Win32，单测可直接验证。
    /// </summary>
    internal readonly record struct TargetState(bool EffectOn, bool PlateVisible, byte Alpha, bool Topmost)
    {
        /// <summary>最小化抑制的动画窗口（ms）：MINIMIZESTART 事件到达即隐藏底板，恢复后至少等该窗口过去才允许重显。</summary>
        public const long MinimizeSuppressionWindowMs = 250;

        /// <summary>
        /// 最小化抑制是否仍生效（唯一判断点，EffectApplier 与 <see cref="Compute"/> 共用）：
        /// 已置位且（目标不可见 或 距置位不足动画窗口）→ 仍抑制；恢复且超过窗口 → 不再抑制。
        /// </summary>
        public static bool IsMinimizeSuppressionActive(bool suppressed, bool visible, long suppressedAtMs, long nowMs)
            => suppressed && (!visible || nowMs - suppressedAtMs < MinimizeSuppressionWindowMs);

        /// <summary>
        /// 由输入条件计算期望状态：
        /// - effectOn：全局开 && 本卡启用 && 目标可见 && 未处于最小化抑制窗口 → 目标压暗
        /// - plateVisible：effectOn && 背板开关开 && 未被 DWM cloak && 几何有效 → 显示黑底板
        /// - alpha：生效时压暗值，否则还原为绑定前原值
        /// - topmost：应为的原始置顶状态（只在效果关闭时维护，显示态不动目标 Z 序）
        /// </summary>
        public static TargetState Compute(bool globallyEnabled, bool cardEnabled, bool visible, bool minimizeSuppressed,
            bool backdropEnabled, bool cloaked, bool rectValid, int dimPercent, byte restoreAlpha, bool originalTopmost)
        {
            bool effectOn = globallyEnabled && cardEnabled && visible && !minimizeSuppressed;
            bool plateVisible = effectOn && backdropEnabled && !cloaked && rectValid;
            byte alpha = effectOn ? EffectMath.AlphaFromDimPercent(dimPercent) : restoreAlpha;
            return new TargetState(effectOn, plateVisible, alpha, originalTopmost);
        }

        /// <summary>绑定后的初始已应用状态：还没有对目标落过任何改动（alpha 视为 255）。</summary>
        public static TargetState Initial(bool originalTopmost) => new TargetState(false, false, 255, originalTopmost);
    }
}
