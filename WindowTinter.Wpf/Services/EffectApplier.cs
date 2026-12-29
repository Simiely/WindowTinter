using System;

namespace WindowTinter
{
    /// <summary>
    /// 目标窗口效果的落地点：透明度、置顶、原始状态捕获/还原、黑底板对齐。
    /// VM 只决定「该不该生效」，Win32 细节全部收敛在这里——改透明度策略不用再翻 UI 层。
    /// 所有方法都是幂等的差异应用：值没变就不落系统调用（避免 WinEvent 自触发回环）。
    /// </summary>
    internal static class EffectApplier
    {
        /// <summary>效果应用（唯一入口）：任何 Win32 失败都记录后继续，不得冒到 UI 线程。</summary>
        public static void Apply(TargetEntry entry, bool visible,
            bool globallyEnabled, bool backdropEnabled, int dimPercent)
        {
            Win32Diag.Inc(ref Win32Diag.Apply);
            try { ApplyCore(entry, visible, globallyEnabled, backdropEnabled, dimPercent); }
            catch (Exception ex) { Diag.Log("ApplyEntryEffect", ex); }
        }

        /// <summary>效果应用实现：算出唯一期望状态（TargetState），交给 Sync 做差异落地。</summary>
        private static void ApplyCore(TargetEntry entry, bool visible,
            bool globallyEnabled, bool backdropEnabled, int dimPercent)
        {
            IntPtr h = entry.Tracker.TargetHandle;
            if (h == IntPtr.Zero) return;

            // 最小化抑制兜底：恢复后（可见且非图标化）且已过动画窗口，才允许底板重新显示
            if (entry.MinimizeSuppressed && visible &&
                Environment.TickCount64 - entry.MinimizeSuppressedAtMs >= 250)
                entry.MinimizeSuppressed = false;

            bool effectOn = globallyEnabled && entry.Info.Enabled && visible && !entry.MinimizeSuppressed;

            // 只有期望显示底板时才查询几何（隐藏态不查 DWM 扩展边界）
            Native.RECT rect = default;
            bool plateWanted = effectOn && backdropEnabled && !entry.Tracker.IsTargetCloaked;
            if (plateWanted)
            {
                Win32Diag.Inc(ref Win32Diag.VRect);
                rect = Native.GetVisibleWindowRect(h);
            }
            bool rectValid = plateWanted && rect.Width > 0 && rect.Height > 0;

            // 还原到绑定前的 alpha（原本就分层的目标可能是 200 之类的自定义值，不能写死 255）
            byte restoreAlpha = entry.StateCaptured && entry.OriginalLayered ? entry.OriginalAlpha : (byte)255;

            var desired = TargetState.Compute(
                globallyEnabled, entry.Info.Enabled, visible, entry.MinimizeSuppressed,
                backdropEnabled, entry.Tracker.IsTargetCloaked, rectValid,
                dimPercent, restoreAlpha, entry.StateCaptured && entry.OriginalTopmost);

            Sync(entry, h, desired, rect);
        }

        /// <summary>差异落地：期望状态与已应用状态逐项比较，没变的分支零系统调用。</summary>
        private static void Sync(TargetEntry entry, IntPtr h, in TargetState desired, Native.RECT rect)
        {
            var applied = entry.Applied;

            // 1) 目标透明度：值没变不落任何系统调用（避免 WinEvent 自触发回环）
            if (desired.Alpha != applied.Alpha)
            {
                if (desired.EffectOn && desired.Alpha < 255 && entry.OriginallyLayered == null)
                {
                    Win32Diag.Inc(ref Win32Diag.ExStyle);
                    long ex = Native.GetWindowLongPtr(h, Native.GWL_EXSTYLE).ToInt64();
                    entry.OriginallyLayered = (ex & Native.WS_EX_LAYERED) != 0;
                }
                SetTargetAlpha(h, desired.Alpha, entry.OriginallyLayered ?? false);
                applied = applied with { Alpha = desired.Alpha };
            }

            // 2) 置顶：只在效果关闭/隐藏态维护原始置顶状态；显示态不动目标 Z 序
            if (!desired.EffectOn && desired.Topmost != applied.Topmost)
            {
                SetTargetTopmost(h, desired.Topmost);
                applied = applied with { Topmost = desired.Topmost };
            }

            // 3) 底板：期望显示则幂等对齐（内部做几何/圆角/Z 序的最小差异），否则幂等隐藏
            if (desired.PlateVisible)
                entry.Plate.EnsureBehind(h, rect);
            else
                entry.Plate.HidePlate();

            entry.Applied = applied with { PlateVisible = desired.PlateVisible, EffectOn = desired.EffectOn };
        }

        /// <summary>取消目标窗口的置顶残留（TOPMOST 还原为普通 Z 序）。幂等。</summary>
        public static void SetTargetTopmost(IntPtr hwnd, bool topmost)
        {
            if (hwnd == IntPtr.Zero || !Native.IsWindow(hwnd)) return;
            try
            {
                Win32Diag.Inc(ref Win32Diag.ExStyle);
                int ex = (int)Native.GetWindowLongPtr(hwnd, Native.GWL_EXSTYLE);
                bool isTop = (ex & Native.WS_EX_TOPMOST) != 0;
                if (isTop == topmost) return;

                Win32Diag.Inc(ref Win32Diag.SwpTarget);
                if (!Native.SetWindowPos(hwnd, topmost ? Native.HWND_TOPMOST : Native.HWND_NOTOPMOST,
                    0, 0, 0, 0,
                    Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE))
                {
                    Diag.Log($"SetTargetTopmost({topmost}) failed for 0x{hwnd:X}");
                }
            }
            catch (Exception ex2) { Diag.Log($"SetTargetTopmost failed for 0x{hwnd:X}: {ex2.Message}"); }
        }

        /// <summary>把目标窗口一次性带到 Z 序顶部（不激活、不抢焦点）。仅选中/指定目标那一刻调用。</summary>
        public static void BringTargetToTop(IntPtr hwnd)
        {
            if (hwnd == IntPtr.Zero || !Native.IsWindow(hwnd)) return;
            try
            {
                Win32Diag.Inc(ref Win32Diag.SwpTarget);
                Native.SetWindowPos(hwnd, Native.HWND_TOP, 0, 0, 0, 0,
                    Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE);
            }
            catch (Exception ex) { Diag.Log($"BringTargetToTop failed for 0x{hwnd:X}: {ex.Message}"); }
        }

        /// <summary>设置目标窗口整体透明度（原样搬）。</summary>
        public static void SetTargetAlpha(IntPtr hwnd, byte alpha, bool originallyLayered = false)
        {
            if (hwnd == IntPtr.Zero || !Native.IsWindow(hwnd)) return;
            try
            {
                Win32Diag.Inc(ref Win32Diag.ExStyle);
                int ex = (int)Native.GetWindowLongPtr(hwnd, Native.GWL_EXSTYLE);
                bool hasLayered = (ex & Native.WS_EX_LAYERED) != 0;

                if (alpha >= 255)
                {
                    if (hasLayered && !originallyLayered)
                    {
                        if (Native.SetWindowLongPtr(hwnd, Native.GWL_EXSTYLE, (IntPtr)(ex & ~Native.WS_EX_LAYERED)) == IntPtr.Zero)
                            Diag.Log($"SetWindowLongPtr(clear LAYERED) failed for 0x{hwnd:X}");
                        Native.RedrawWindow(hwnd, IntPtr.Zero, IntPtr.Zero,
                            Native.RDW_INVALIDATE | Native.RDW_ERASE | Native.RDW_FRAME | Native.RDW_ALLCHILDREN);
                    }
                    else if (hasLayered)
                    {
                        Win32Diag.Inc(ref Win32Diag.Lwa);
                        if (!Native.SetLayeredWindowAttributes(hwnd, 0, 255, Native.LWA_ALPHA))
                            Diag.Log($"SetLayeredWindowAttributes(255) failed for 0x{hwnd:X}");
                        Native.InvalidateRect(hwnd, IntPtr.Zero, true);
                    }
                }
                else
                {
                    if (!hasLayered &&
                        Native.SetWindowLongPtr(hwnd, Native.GWL_EXSTYLE, (IntPtr)(ex | Native.WS_EX_LAYERED)) == IntPtr.Zero)
                        Diag.Log($"SetWindowLongPtr(set LAYERED) failed for 0x{hwnd:X}");
                    Win32Diag.Inc(ref Win32Diag.Lwa);
                    if (!Native.SetLayeredWindowAttributes(hwnd, 0, alpha, Native.LWA_ALPHA))
                        Diag.Log($"SetLayeredWindowAttributes({alpha}) failed for 0x{hwnd:X}");
                    Native.InvalidateRect(hwnd, IntPtr.Zero, true);
                }
            }
            catch (Exception ex2) { Diag.Log($"SetTargetAlpha failed for 0x{hwnd:X}: {ex2.Message}"); }
        }

        /// <summary>绑定前捕获原始 ExStyle / alpha / topmost。失败只标记 StateCaptured=false，释放时回退旧逻辑。</summary>
        public static void CaptureOriginalState(TargetEntry entry, IntPtr h)
        {
            try
            {
                long ex = Native.GetWindowLongPtr(h, Native.GWL_EXSTYLE).ToInt64();
                entry.OriginalExStyle = ex;
                entry.OriginalLayered = (ex & Native.WS_EX_LAYERED) != 0;
                entry.OriginalTopmost = (ex & Native.WS_EX_TOPMOST) != 0;
                entry.OriginallyLayered = entry.OriginalLayered; // 与既有 SetTargetAlpha 判定保持一致
                entry.OriginalAlphaKnown = false;
                entry.OriginalAlpha = 255;

                // 原生分层窗口：读回它自己的 alpha（UpdateLayeredWindow 窗口读不到，保持 Unknown）
                if (entry.OriginalLayered &&
                    Native.GetLayeredWindowAttributes(h, out _, out byte a, out uint flags) &&
                    (flags & Native.LWA_ALPHA) != 0)
                {
                    entry.OriginalAlpha = a;
                    entry.OriginalAlphaKnown = true;
                }
                entry.StateCaptured = true;
            }
            catch (Exception ex)
            {
                entry.StateCaptured = false;
                Diag.Log($"CaptureOriginalState failed for 0x{h:X}: {ex.Message}");
            }
        }

        /// <summary>
        /// 按绑定前原值还原：只回滚本程序可能改动的 LAYERED / TOPMOST 位与 alpha，
        /// 不整体覆盖 ExStyle（避免把目标自身期间改过的其它样式一并回滚）。
        /// </summary>
        public static void RestoreTargetState(TargetEntry entry)
        {
            IntPtr h = entry.Tracker.TargetHandle;
            if (h == IntPtr.Zero || !Native.IsWindow(h)) return;

            if (!entry.StateCaptured)
            {
                // 捕获失败：退回旧逻辑（alpha 255 + 取消置顶）
                if (entry.Applied.Alpha != 255) SetTargetAlpha(h, 255, entry.OriginallyLayered ?? false);
                SetTargetTopmost(h, false);
                return;
            }

            try
            {
                long ex = Native.GetWindowLongPtr(h, Native.GWL_EXSTYLE).ToInt64();
                if (entry.OriginalLayered)
                {
                    if ((ex & Native.WS_EX_LAYERED) == 0)
                        Native.SetWindowLongPtr(h, Native.GWL_EXSTYLE, (IntPtr)(ex | Native.WS_EX_LAYERED));
                    if (entry.OriginalAlphaKnown)
                        Native.SetLayeredWindowAttributes(h, 0, entry.OriginalAlpha, Native.LWA_ALPHA);
                    Native.InvalidateRect(h, IntPtr.Zero, true);
                }
                else if ((ex & Native.WS_EX_LAYERED) != 0)
                {
                    Native.SetWindowLongPtr(h, Native.GWL_EXSTYLE, (IntPtr)(ex & ~Native.WS_EX_LAYERED));
                    Native.RedrawWindow(h, IntPtr.Zero, IntPtr.Zero,
                        Native.RDW_INVALIDATE | Native.RDW_ERASE | Native.RDW_FRAME | Native.RDW_ALLCHILDREN);
                }

                bool isTopNow = (Native.GetWindowLongPtr(h, Native.GWL_EXSTYLE).ToInt64()
                    & Native.WS_EX_TOPMOST) != 0;
                if (isTopNow != entry.OriginalTopmost)
                {
                    Native.SetWindowPos(h, entry.OriginalTopmost ? Native.HWND_TOPMOST : Native.HWND_NOTOPMOST,
                        0, 0, 0, 0, Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE);
                }
            }
            catch (Exception ex2)
            {
                Diag.Log($"RestoreTargetState failed for 0x{h:X}: {ex2.Message}");
            }
        }
    }
}
