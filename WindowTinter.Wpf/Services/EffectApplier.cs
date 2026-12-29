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

        /// <summary>效果应用实现：差异计算 alpha/黑底，有变化才落系统调用。</summary>
        private static void ApplyCore(TargetEntry entry, bool visible,
            bool globallyEnabled, bool backdropEnabled, int dimPercent)
        {
            IntPtr h = entry.Tracker.TargetHandle;
            if (h == IntPtr.Zero) return;

            int bgPct = dimPercent;

            // 最小化抑制兜底：恢复后（可见且非图标化）且已过动画窗口，才允许底板重新显示
            if (entry.MinimizeSuppressed && visible &&
                Environment.TickCount64 - entry.MinimizeSuppressedAtMs >= 250)
                entry.MinimizeSuppressed = false;

            // 全局总闸关闭 / 本卡停用 / 目标不可见 / 最小化抑制：一律隐藏底板并还原窗口原透明度。
            // 单卡停用与全局暂停分层：全局关闭时各卡自己的 Enabled 状态保持不变。
            if (!globallyEnabled || !entry.Info.Enabled || !visible || entry.MinimizeSuppressed)
            {
                entry.Plate.HidePlate();
                // 目标本来就置顶时不剥掉；否则清理历史置顶残留
                SetTargetTopmost(h, entry.StateCaptured && entry.OriginalTopmost);
                // 还原到绑定前的 alpha（原本就分层的目标可能是 200 之类的自定义值，不能写死 255）
                byte restoreAlpha = entry.StateCaptured && entry.OriginalLayered ? entry.OriginalAlpha : (byte)255;
                if (entry.LastAlpha != restoreAlpha)
                {
                    SetTargetAlpha(h, restoreAlpha, entry.OriginallyLayered ?? false);
                    entry.LastAlpha = restoreAlpha;
                }
                return;
            }

            byte targetAlpha = EffectMath.AlphaFromDimPercent(bgPct);
            if (entry.LastAlpha != targetAlpha)
            {
                if (targetAlpha < 255 && entry.OriginallyLayered == null)
                {
                    Win32Diag.Inc(ref Win32Diag.ExStyle);
                    long ex = Native.GetWindowLongPtr(h, Native.GWL_EXSTYLE).ToInt64();
                    entry.OriginallyLayered = (ex & Native.WS_EX_LAYERED) != 0;
                }
                SetTargetAlpha(h, targetAlpha, entry.OriginallyLayered ?? false);
                entry.LastAlpha = targetAlpha;
            }
            // cloak 时目标不在当前桌面/已挂起：隐藏底板，否则会留下黑块（DWM 不会发事件）
            if (backdropEnabled && !entry.Tracker.IsTargetCloaked)
            {
                Win32Diag.Inc(ref Win32Diag.VRect);
                var visibleRect = Native.GetVisibleWindowRect(h);
                entry.Plate.AlignBehind(h, visibleRect);
            }
            else entry.Plate.HidePlate();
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
                if (entry.LastAlpha != 255) SetTargetAlpha(h, 255, entry.OriginallyLayered ?? false);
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
