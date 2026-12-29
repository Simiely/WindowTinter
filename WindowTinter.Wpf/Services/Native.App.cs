using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;

namespace WindowTinter
{
    /// <summary>PrintWindow、提权检测、黑底原生窗口、托盘菜单、应用级深色模式。</summary>
    internal static partial class Native
    {
        // ---- uxtheme锛氭繁鑹叉粴鍔ㄦ潯 ----
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
        public static extern int SetWindowTheme(IntPtr hwnd, string pszSubAppName, string pszSubIdList);

        // ---- user32锛氱獥鍙ｅ揩鐓э紙PrintWindow锛?----
        public const uint PW_RENDERFULLCONTENT = 0x00000002;

        [DllImport("user32.dll")]
        public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);

        // ---- user32锛氶噸缁?----
        [DllImport("user32.dll")]
        public static extern bool InvalidateRect(IntPtr hWnd, IntPtr lpRect, bool bErase);

        [DllImport("user32.dll")]
        public static extern bool RedrawWindow(IntPtr hWnd, IntPtr lprcUpdate, IntPtr hrgnUpdate, uint flags);

        public const uint RDW_INVALIDATE = 0x0001;
        public const uint RDW_ERASE = 0x0004;
        public const uint RDW_FRAME = 0x0400;
        public const uint RDW_ALLCHILDREN = 0x0080;

        // ---- 鎻愭潈妫€娴嬶細鐩爣绐楀彛浠ョ鐞嗗憳杩愯銆佹湰绋嬪簭闈炴彁鏉冩椂鏃犳硶淇敼鍏堕€忔槑搴?----
        public const uint PROCESS_QUERY_INFORMATION = 0x0400;
        public const uint TOKEN_QUERY = 0x0008;

        [StructLayout(LayoutKind.Sequential)]
        public struct TOKEN_ELEVATION
        {
            public uint TokenIsElevated;
        }

        [DllImport("advapi32.dll")]
        public static extern bool OpenProcessToken(IntPtr processHandle, uint desiredAccess, out IntPtr tokenHandle);

        [DllImport("advapi32.dll")]
        public static extern bool GetTokenInformation(IntPtr tokenHandle, int tokenInformationClass,
            out TOKEN_ELEVATION tokenInformation, uint tokenInformationLength, out uint returnLength);

        [DllImport("kernel32.dll")]
        public static extern IntPtr OpenProcess(uint desiredAccess, bool inheritHandle, uint processId);

        [DllImport("kernel32.dll")]
        public static extern bool CloseHandle(IntPtr hObject);

        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        private static extern bool QueryFullProcessImageNameW(IntPtr hProcess, uint flags, StringBuilder name, ref int size);

        /// <summary>
        /// 取进程映像名（不含 .exe，小写）。失败（受保护进程 / 已退出）返回 null。
        /// 重绑扫描的热路径用它替代 Process.GetProcessById：后者要建 Process 对象并走托管封装，
        /// 单次约 2–3 ms，18 个候选窗口就把一轮扫描拖到 50 ms 量级（实测）。
        /// </summary>
        public static string GetProcessImageName(uint pid)
        {
            IntPtr h = OpenProcess(0x1000 /* PROCESS_QUERY_LIMITED_INFORMATION */, false, pid);
            if (h == IntPtr.Zero) return null;
            try
            {
                var sb = new StringBuilder(1024);
                int size = sb.Capacity;
                if (!QueryFullProcessImageNameW(h, 0, sb, ref size)) return null;

                string path = sb.ToString(0, size);
                int cut = path.LastIndexOf('\\');
                string name = cut >= 0 ? path.Substring(cut + 1) : path;
                if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
                    name = name.Substring(0, name.Length - 4);
                return name.ToLowerInvariant();
            }
            catch { return null; }
            finally { CloseHandle(h); }
        }

        // ---- user32/kernel32：纯 Win32 窗口（BlackPlate 黑底，脱离 WPF 布局系统，物理像素直控）----
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct WNDCLASS
        {
            public uint style;
            public IntPtr lpfnWndProc;
            public int cbClsExtra;
            public int cbWndExtra;
            public IntPtr hInstance;
            public IntPtr hIcon;
            public IntPtr hCursor;
            public IntPtr hbrBackground;
            public string lpszMenuName;
            public string lpszClassName;
        }

        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern ushort RegisterClassW(ref WNDCLASS lpWndClass);

        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr CreateWindowExW(uint dwExStyle, string lpClassName, string lpWindowName,
            uint dwStyle, int x, int y, int nWidth, int nHeight,
            IntPtr hWndParent, IntPtr hMenu, IntPtr hInstance, IntPtr lpParam);

        [DllImport("user32.dll")]
        public static extern bool DestroyWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern IntPtr DefWindowProcW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr GetModuleHandleW(string lpModuleName);

        // ---- user32：托盘菜单定位（物理像素直控，绕开 WPF Left/Top DIP 换算）----
        [StructLayout(LayoutKind.Sequential)]
        public struct POINT
        {
            public int X;
            public int Y;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct MONITORINFO
        {
            public int cbSize;
            public RECT rcMonitor;
            public RECT rcWork;
            public uint dwFlags;
        }

        [DllImport("user32.dll")]
        public static extern bool GetCursorPos(out POINT lpPoint);

        [DllImport("user32.dll")]
        public static extern IntPtr MonitorFromPoint(POINT pt, uint dwFlags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool GetMonitorInfoW(IntPtr hMonitor, ref MONITORINFO lpmi);

        public const uint MONITOR_DEFAULTTONEAREST = 2;

        // ---- user32：无边框窗口最大化时按工作区钳制（WM_GETMINMAXINFO）----
        public const int WM_GETMINMAXINFO = 0x0024;
        public const int SM_CXSIZEFRAME = 32;
        public const int SM_CYSIZEFRAME = 33;
        public const int SM_CXPADDEDBORDER = 92;

        [StructLayout(LayoutKind.Sequential)]
        public struct MINMAXINFO
        {
            public POINT ptReserved;
            public POINT ptMaxSize;
            public POINT ptMaxPosition;
            public POINT ptMaxTrackSize;
            public POINT ptMinTrackSize;
        }

        [DllImport("user32.dll")]
        public static extern int GetSystemMetrics(int nIndex);

        [DllImport("user32.dll")]
        public static extern int GetSystemMetricsForDpi(int nIndex, uint dpi);

        [DllImport("user32.dll")]
        public static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

        // ---- user32：托盘菜单（Win32 原生菜单 CreatePopupMenu + TrackPopupMenu，
        //      微软官方推荐的托盘菜单模式；文字色/主题由系统自动处理，永不失明）----
        [DllImport("user32.dll")]
        public static extern IntPtr CreatePopupMenu();

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool AppendMenuW(IntPtr hMenu, uint uFlags, uint uIDNewItem, string lpNewItem);

        [DllImport("user32.dll")]
        public static extern uint TrackPopupMenu(IntPtr hMenu, uint uFlags, int x, int y, int nReserved, IntPtr hWnd, IntPtr prcRect);

        [DllImport("user32.dll")]
        public static extern bool DestroyMenu(IntPtr hMenu);

        [DllImport("user32.dll")]
        public static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

        // 菜单项标志
        public const uint MF_STRING = 0x0;
        public const uint MF_SEPARATOR = 0x800;
        public const uint MF_GRAYED = 0x1;
        public const uint MF_DISABLED = 0x2;

        // TrackPopupMenu 标志
        public const uint TPM_LEFTBUTTON = 0x0;
        public const uint TPM_RIGHTBUTTON = 0x2;
        public const uint TPM_RETURNCMD = 0x100;
        public const uint TPM_NONOTIFY = 0x80;

        // ---- uxtheme：应用级深色模式初始化（决定 Win32 原生菜单/滚动条是否跟随系统深色）----
        // 依据：微软"Win32 dark mode"社区共识（ysc3839/win32-darkmode 等）：
        // TrackPopupMenu 菜单颜色由进程级"PreferredAppMode"决定——应用不调用 SetPreferredAppMode，
        // 即使系统是深色模式，原生菜单仍是浅色。必须在任何窗口创建前调用。
        // SetPreferredAppMode(AllowDark=2)：跟随系统主题（系统深色→菜单深色，系统浅色→菜单浅色）
        // FlushMenuThemes()：刷新菜单主题缓存，让设置立即生效
        public const int PREFERRED_APP_MODE_ALLOW_DARK = 2;

        [DllImport("uxtheme.dll", EntryPoint = "#135")]
        public static extern int SetPreferredAppMode(int appMode);

        [DllImport("uxtheme.dll", EntryPoint = "#136")]
        public static extern int FlushMenuThemes();

        /// <summary>进程级深色初始化：必须在任何窗口创建之前调用一次。</summary>
        public static void EnableDarkMenus()
        {
            try
            {
                SetPreferredAppMode(PREFERRED_APP_MODE_ALLOW_DARK);
                FlushMenuThemes();
            }
            catch { } // 旧版系统无此导出时静默降级（菜单保持浅色）
        }
    }
}
