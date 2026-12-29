using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace WindowTinter
{
    /// <summary>
    /// 下层纯黑底板：紧贴目标窗口正后方的不透明纯黑分层窗口（纯 Win32 实现，脱离 WPF 布局系统）。
    /// 铁律对齐 WinForms 版 BlackPlate（逻辑原样搬）：
    /// - CreateWindowEx 创建时直接带 WS_EX_LAYERED，SetWindowPos / UpdateLayeredWindow / SetWindowRgn
    ///   全部用「物理像素」直控，坐标系一致，无需任何 DIP 换算；
    /// - 自定义 WndProc 吞掉 WM_DPICHANGED——框架（WinForms/WPF）会把 SetWindowPos 设定的物理像素坐标
    ///   按新旧 DPI 比例重算，导致黑底偏移/尺寸不对（v11 WPF Window 容器实测根因）。
    /// 圆角通过 SetWindowRgn + CreateRoundRectRgn（不依赖逐像素 Alpha），渲染用 UpdateLayeredWindow 不透明纯黑。
    /// </summary>
    internal class BlackPlate : IDisposable
    {
        private const int WM_DPICHANGED = 0x02E0;
        private const uint WS_POPUP = 0x80000000;
        private const uint WS_EX_TOOLWINDOW = 0x00000080;
        private const string ClassName = "WindowTinter.BlackPlate";

        // 委托必须静态持有，防止被 GC 回收导致 WndProc 失效
        private delegate IntPtr WndProcDelegate(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
        private static readonly WndProcDelegate _wndProc = WndProc;
        private static IntPtr _wndProcPtr;
        private static IntPtr _hInstance;
        private static bool _classRegistered;

        private IntPtr _hwnd = IntPtr.Zero;

        private Bitmap _cachedBmp;
        private int _cachedW, _cachedH;       // 纯黑位图缓存键：只由宽高决定（圆角走 SetWindowRgn，不影响位图内容）
        private IntPtr _hBmp = IntPtr.Zero;   // 由 _cachedBmp 派生的 GDI 位图句柄，跨帧缓存减少句柄抖动
        private int _renderedW, _renderedH;   // 最近一次 UpdateLayeredWindow 成功的尺寸

        private int _rgnW, _rgnH, _rgnRadius; // 窗口区域缓存（SetWindowRgn 传入后由系统管理）

        private IntPtr _shownTarget = IntPtr.Zero; // 最近一次成功落下的目标与几何
        private int _shownX, _shownY, _shownW, _shownH;
        private bool _isShown; // 当前是否处于显示态（避免停用时/重复对齐时无谓 SetWindowPos）

        /// <summary>圆角半径（逻辑 DIP：0=关，矩形；1~32=px）。设值后下次 EnsureBehind 生效（走 RefreshForeground 触发）。</summary>
        public int CornerRadius { get; set; } = 14;

        private static void RegisterClassIfNeeded()
        {
            if (_classRegistered) return;
            _hInstance = Native.GetModuleHandleW(null);
            _wndProcPtr = Marshal.GetFunctionPointerForDelegate(_wndProc);
            var wc = new Native.WNDCLASS
            {
                style = 0,
                lpfnWndProc = _wndProcPtr,
                cbClsExtra = 0,
                cbWndExtra = 0,
                hInstance = _hInstance,
                hIcon = IntPtr.Zero,
                hCursor = IntPtr.Zero,
                hbrBackground = IntPtr.Zero,
                lpszMenuName = null,
                lpszClassName = ClassName
            };
            Native.RegisterClassW(ref wc);
            _classRegistered = true;
        }

        /// <summary>吞掉 WM_DPICHANGED：黑底由 SetWindowPos 物理像素直控，禁止框架按 DIP 重缩放。</summary>
        private static IntPtr WndProc(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam)
        {
            if (msg == WM_DPICHANGED) return IntPtr.Zero;
            return Native.DefWindowProcW(hWnd, msg, wParam, lParam);
        }

        /// <summary>懒创建：注册窗口类 + CreateWindowEx（WS_POPUP + WS_EX_LAYERED + WS_EX_TOOLWINDOW，不置顶不穿透）。</summary>
        private void EnsureHandle()
        {
            if (_hwnd != IntPtr.Zero) return;
            RegisterClassIfNeeded();
            _hwnd = Native.CreateWindowExW(Native.WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                ClassName, "WindowTinter.BlackPlate", WS_POPUP,
                0, 0, 1, 1, IntPtr.Zero, IntPtr.Zero, _hInstance, IntPtr.Zero);
            if (_hwnd == IntPtr.Zero)
                Diag.Log("BlackPlate.CreateWindowEx failed: plate window not created");
        }

        /// <summary>
        /// 确保底板紧贴目标正后方（hWndInsertAfter = 目标句柄）。幂等且按最小差异落系统调用（底座 1）：
        /// - 几何/目标未变且 Z 序不变式成立（GetWindow(plate, GW_HWNDPREV) == target）：零 SetWindowPos；
        /// - 只有 Z 序破坏：仅重排（SWP_NOMOVE|SWP_NOSIZE，不重绘）；
        /// - 几何变化：SetWindowPos（已显示时不带 SWP_SHOWWINDOW）；尺寸变化才重建位图并 ULW；圆角变化只换窗口区域。
        /// </summary>
        public void EnsureBehind(IntPtr targetHandle, Native.RECT r)
        {
            // 摆板失败不得抛到 UI 线程（事件回调/轮询都在 UI 线程）
            try { EnsureBehindCore(targetHandle, r); }
            catch (Exception ex) { Diag.Log($"BlackPlate.EnsureBehind failed: {ex.Message}"); }
        }

        private void EnsureBehindCore(IntPtr targetHandle, Native.RECT r)
        {
            int w = r.Width;
            int h = r.Height;
            if (w <= 0 || h <= 0) { HidePlate(); return; }

            EnsureHandle();
            if (_hwnd == IntPtr.Zero) return;

            bool sameTarget = targetHandle == _shownTarget;
            bool sameGeom = _isShown && sameTarget
                && r.Left == _shownX && r.Top == _shownY && w == _shownW && h == _shownH;

            if (sameGeom)
            {
                // 几何未变：只校验 Z 序不变式（底板应紧邻目标正下方），成立就不再碰目标窗口
                Win32Diag.Inc(ref Win32Diag.GetWindow);
                if (Native.GetWindow(_hwnd, Native.GW_HWNDPREV) != targetHandle)
                {
                    Win32Diag.Inc(ref Win32Diag.SwpPlate);
                    if (!Native.SetWindowPos(_hwnd, targetHandle, 0, 0, 0, 0,
                        Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE))
                    {
                        Diag.Log($"BlackPlate.SetWindowPos(reorder) failed: hwnd=0x{_hwnd:X} target=0x{targetHandle:X}");
                        return;
                    }
                }
                ApplyWindowRegion(w, h, CornerRadius); // 圆角变化时仅更新裁剪区域
                return;
            }

            // 关键：用目标句柄作为 hWndInsertAfter，使底板在 Z 序中紧挨目标之下。
            uint flags = Native.SWP_NOACTIVATE | (_isShown ? 0u : Native.SWP_SHOWWINDOW);
            Win32Diag.Inc(ref Win32Diag.SwpPlate);
            if (!Native.SetWindowPos(_hwnd, targetHandle,
                r.Left, r.Top, w, h, flags))
            {
                Diag.Log($"BlackPlate.SetWindowPos failed: hwnd=0x{_hwnd:X} target=0x{targetHandle:X} rect=({r.Left},{r.Top},{w},{h})");
                return; // 位置没落下去，不写缓存，下次继续尝试
            }
            _isShown = true;
            (_shownTarget, _shownX, _shownY, _shownW, _shownH) = (targetHandle, r.Left, r.Top, w, h);

            ApplyWindowRegion(w, h, CornerRadius);

            // 只有首次显示或尺寸变化才重建位图 + 重绘；仅移动位置时内容随窗口移动，无需 ULW
            if (w != _renderedW || h != _renderedH)
                RenderSolidBlack(r.Left, r.Top, w, h);
        }

        /// <summary>隐藏底板（SWP_NOZORDER：隐藏时明确不改 Z 序）。幂等：已隐藏时不再发系统调用。</summary>
        public void HidePlate()
        {
            if (_hwnd == IntPtr.Zero || !_isShown) return;
            try
            {
                Win32Diag.Inc(ref Win32Diag.SwpPlate);
                bool ok = Native.SetWindowPos(_hwnd, IntPtr.Zero, 0, 0, 0, 0,
                    Native.SWP_HIDEWINDOW | Native.SWP_NOZORDER | Native.SWP_NOACTIVATE);
                if (!ok)
                {
                    Diag.Log($"BlackPlate.HidePlate failed: hwnd=0x{_hwnd:X}");
                    return; // 保留 _isShown，下次轮询/事件再试
                }
                _isShown = false;
            }
            catch (Exception ex) { Diag.Log($"BlackPlate.HidePlate failed: {ex.Message}"); }
        }

        /// <summary>
        /// 通过 SetWindowRgn 裁剪窗口形状。radius 为逻辑圆角（DIP），按底板所在显示器 DPI 换算成设备像素
        /// （ceil(R * dpi / 96)）后下发；0 恢复全矩形。
        /// </summary>
        private void ApplyWindowRegion(int w, int h, int radius)
        {
            int deviceRadius = EffectMath.CornerRadiusToDevicePixels(radius, Native.GetDpiForWindow(_hwnd));
            int clamped = deviceRadius > 0 ? Math.Min(deviceRadius, Math.Min(w / 2, h / 2)) : 0;

            if (w == _rgnW && h == _rgnH && clamped == _rgnRadius)
                return;

            IntPtr hrgn = clamped > 0
                ? Native.CreateRoundRectRgn(0, 0, w + 1, h + 1, clamped, clamped)
                : Native.CreateRectRgn(0, 0, w, h);

            if (hrgn != IntPtr.Zero)
            {
                Win32Diag.Inc(ref Win32Diag.Rgn);
                if (Native.SetWindowRgn(_hwnd, hrgn, true) == 0)
                {
                    // 失败时区域仍归调用方，不删就泄漏；不写缓存，下次几何变化再重试
                    Diag.Log($"BlackPlate.SetWindowRgn failed: hwnd=0x{_hwnd:X} {w}x{h} r={clamped}");
                    Native.DeleteObject(hrgn);
                    return;
                }
                (_rgnW, _rgnH, _rgnRadius) = (w, h, clamped); // 区域句柄所有权已移交系统，不手动释放
            }
        }

        private void RenderSolidBlack(int x, int y, int w, int h)
        {
            // 纯黑位图内容与圆角无关（圆角由 SetWindowRgn 裁剪）：缓存键只用宽高，改圆角不重建位图
            if (_cachedBmp == null || w != _cachedW || h != _cachedH)
            {
                if (_hBmp != IntPtr.Zero) { Native.DeleteObject(_hBmp); _hBmp = IntPtr.Zero; }
                _cachedBmp?.Dispose();
                _cachedBmp = new Bitmap(w, h, PixelFormat.Format32bppRgb);
                using (var g = Graphics.FromImage(_cachedBmp))
                    g.Clear(Color.Black);
                _cachedW = w; _cachedH = h;
            }

            IntPtr hdcScreen = Native.GetDC(IntPtr.Zero);
            Win32Diag.Inc(ref Win32Diag.Gdi);
            if (hdcScreen == IntPtr.Zero) return;

            IntPtr hdcMem = Native.CreateCompatibleDC(hdcScreen);
            Win32Diag.Inc(ref Win32Diag.Gdi);
            if (hdcMem == IntPtr.Zero) { Win32Diag.Inc(ref Win32Diag.Gdi); Native.ReleaseDC(IntPtr.Zero, hdcScreen); return; }

            if (_hBmp == IntPtr.Zero)
                _hBmp = _cachedBmp.GetHbitmap();
            IntPtr hOld = IntPtr.Zero;
            try
            {
                Win32Diag.Inc(ref Win32Diag.Gdi);
                hOld = Native.SelectObject(hdcMem, _hBmp);

                var ptDst = new Point(x, y);
                var ptSrc = new Point(0, 0);
                var sz = new Size(w, h);
                var blend = new Native.BLENDFUNCTION
                {
                    BlendOp = 0,
                    BlendFlags = 0,
                    SourceConstantAlpha = 255, // 不透明纯黑
                    AlphaFormat = 0            // 全局不透明（圆角由 SetWindowRgn 裁剪）
                };

                Win32Diag.Inc(ref Win32Diag.Ulw);
                if (!Native.UpdateLayeredWindow(_hwnd, hdcScreen,
                    ref ptDst, ref sz, hdcMem, ref ptSrc,
                    0, ref blend, Native.ULW_ALPHA))
                {
                    Diag.Log($"BlackPlate.UpdateLayeredWindow failed: hwnd=0x{_hwnd:X} rect=({w},{h})");
                }
                _renderedW = w; _renderedH = h;
            }
            finally
            {
                if (hOld != IntPtr.Zero) { Win32Diag.Inc(ref Win32Diag.Gdi); Native.SelectObject(hdcMem, hOld); }
                Win32Diag.Inc(ref Win32Diag.Gdi);
                Native.DeleteDC(hdcMem);
                Win32Diag.Inc(ref Win32Diag.Gdi);
                Native.ReleaseDC(IntPtr.Zero, hdcScreen);
            }
        }

        public void Dispose()
        {
            if (_hBmp != IntPtr.Zero) { Native.DeleteObject(_hBmp); _hBmp = IntPtr.Zero; }
            _cachedBmp?.Dispose();
            try { HidePlate(); } catch { }
            if (_hwnd != IntPtr.Zero)
            {
                Native.DestroyWindow(_hwnd);
                _hwnd = IntPtr.Zero;
            }
        }
    }
}
