using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;

namespace WindowTinter
{
    /// <summary>DWM 深色标题栏、扩展框架边界、cloak 查询、可见矩形。</summary>
    internal static partial class Native
    {
        // ---- dwmapi锛氭爣棰樻爮娣辫壊妯″紡 (Windows 10 2004+) ----
        public const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;

        [DllImport("dwmapi.dll")]
        public static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int pvAttr, int cbAttr);

        // ---- dwmapi锛氭墿灞曟鏋惰竟鐣岋紙鎺掗櫎 DWM 闃村奖鍚庣殑鐪熷疄鍙鐭╁舰锛?---
        public const int DWMWA_EXTENDED_FRAME_BOUNDS = 9;

        [DllImport("dwmapi.dll")]
        public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out RECT pvAttribute, int cbAttribute);

        // ---- dwmapi: DWM cloak state (query only; setting DWMWA_CLOAK cross-process returns ACCESS_DENIED) ----
        public const int DWMWA_CLOAKED = 14;

        [DllImport("dwmapi.dll")]
        public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out int pvAttribute, int cbAttribute);

        /// <summary>
        /// 查询目标是否被 DWM cloak（切虚拟桌面 / UWP 挂起）。cloak 不会产生任何 WinEvent，
        /// 只能靠轮询；查询失败（跨完整性级别等）按“未 cloak”处理，不影响正常显示。
        /// </summary>
        public static bool IsCloaked(IntPtr hwnd)
        {
            return TryIsCloaked(hwnd, out bool cloaked) && cloaked;
        }

        /// <summary>查询 cloak；DwmGetWindowAttribute 失败返回 false（调用方需走完整校验，例如窗口已销毁）。</summary>
        public static bool TryIsCloaked(IntPtr hwnd, out bool cloaked)
        {
            int v = 0;
            if (DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, out v, 4) == 0)
            {
                cloaked = v != 0;
                return true;
            }
            cloaked = false;
            return false;
        }

        /// <summary>鍙栫湡瀹炲彲瑙佺煩褰紙鎺掗櫎 DWM 闃村奖锛夛紝澶辫触鏃跺洖閫€ GetWindowRect銆?/summary>
        public static RECT GetVisibleWindowRect(IntPtr hwnd)
        {
            var r = default(RECT);
            // DwmGetWindowAttribute 浠呭湪 Windows Vista+ 鍙敤锛屾垜浠殑 target 鏄?net6-windows 娌￠棶棰?
            int hr = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, out r, Marshal.SizeOf<RECT>());
            if (hr != 0 && !GetWindowRect(hwnd, out r))
                r = default; // 鍙岄噸鍥為€€鍧囧け璐ワ紝杩斿洖鍏ㄩ浂锛堣皟鐢ㄦ柟鏈?w<=0 闃叉姢锛?
            return r;
        }

        // ---- user32锛氭嬀鍙栫獥鍙?----
        [DllImport("user32.dll")]
        public static extern IntPtr GetAncestor(IntPtr hwnd, uint gaFlags);

        public const uint GA_ROOT = 2;

        /// <summary>鍙栨寚瀹氬睆骞曠偣涓?Z 搴忔渶闈犲墠锛堜笖閫氳繃鍛戒腑娴嬭瘯锛夌殑绐楀彛锛屽惈瀛愮獥鍙ｃ€傛瘮 EnumWindows+鐭╁舰鍖呭惈绮剧‘寰楀銆?/summary>
        [DllImport("user32.dll")]
        public static extern IntPtr WindowFromPoint(Point pt);

        /// <summary>鑾峰彇绐楀彛绫诲悕锛堢敤浜庢嬀鍙栬繃婊や笌閲嶇粦瀹氬尮閰嶏級銆?/summary>
        [DllImport("user32.dll", CharSet = CharSet.Auto, SetLastError = true)]
        public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

        /// <summary>鍙栫獥鍙ｆ墍鍦ㄧ洃瑙嗗櫒鐨?DPI锛圥erMonitorV2 杩涚▼涓嬪仛鐗╃悊鈫旈€昏緫鍧愭爣鎹㈢畻鐢級銆傚け璐ヨ繑鍥?0銆?/summary>
        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hwnd);

    }
}
