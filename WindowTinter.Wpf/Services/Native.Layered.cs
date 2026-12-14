using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;

namespace WindowTinter
{
    /// <summary>Win32 分层窗口 UpdateLayeredWindow、GDI DC/位图、区域与 SetWindowRgn。</summary>
    internal static partial class Native
    {
        // ---- user32锛歎pdateLayeredWindow锛堥€愬儚绱?alpha 鍚堟垚锛?---
        public const uint ULW_ALPHA = 0x00000002;
        public const byte AC_SRC_ALPHA = 1;

        [StructLayout(LayoutKind.Sequential)]
        public struct BLENDFUNCTION
        {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        [DllImport("user32.dll")]
        public static extern bool UpdateLayeredWindow(
            IntPtr hWnd, IntPtr hdcDst,
            ref Point pptDst, ref Size psize,
            IntPtr hdcSrc, ref Point pptSrc,
            uint crKey, ref BLENDFUNCTION pblend, uint dwFlags);

        // ---- gdi32锛欴C / 浣嶅浘绠＄悊 ----
        [DllImport("gdi32.dll")]
        public static extern IntPtr CreateCompatibleDC(IntPtr hdc);

        [DllImport("gdi32.dll")]
        public static extern IntPtr SelectObject(IntPtr hdc, IntPtr hgdiobj);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteDC(IntPtr hdc);

        [DllImport("user32.dll")]
        public static extern IntPtr GetDC(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

        // ---- user32锛氱獥鍙?DC锛堟嬀鍙栧櫒楂樹寒杈规鐢級----
        [DllImport("user32.dll")]
        public static extern IntPtr GetWindowDC(IntPtr hWnd);

        // ---- gdi32锛歅atBlt锛堝弽杞粯鍒讹紝鎷惧彇鍣ㄩ珮浜竟妗嗭級----
        public const uint DSTINVERT = 0x00550009;

        [DllImport("gdi32.dll")]
        public static extern bool PatBlt(IntPtr hdc, int nXLeft, int nYLeft, int nWidth, int nHeight, uint dwRop);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteObject(IntPtr hObject);

        // ---- gdi32锛氬尯鍩熷垱寤猴紙鍦嗚鐭╁舰瑁佸壀鐢級----
        [DllImport("gdi32.dll")]
        public static extern IntPtr CreateRoundRectRgn(int x1, int y1, int x2, int y2, int cx, int cy);

        [DllImport("gdi32.dll")]
        public static extern IntPtr CreateRectRgn(int x1, int y1, int x2, int y2);

        // ---- user32锛氳缃獥鍙ｅ尯鍩?----
        [DllImport("user32.dll")]
        public static extern int SetWindowRgn(IntPtr hWnd, IntPtr hRgn, bool bRedraw);

    }
}
