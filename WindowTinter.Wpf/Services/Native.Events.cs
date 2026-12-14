using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;

namespace WindowTinter
{
    /// <summary>WinEvent 钩子声明。</summary>
    internal static partial class Native
    {
        // ---- user32锛歐inEvent 閽╁瓙锛堜簨浠堕┍鍔ㄦ洿鏂帮紝鏇夸唬楂橀杞锛?---
        public const uint WINEVENT_OUTOFCONTEXT = 0x0000;
        public const uint WINEVENT_SKIPOWNPROCESS = 0x0002;

        public const uint EVENT_OBJECT_LOCATIONCHANGE = 0x800B;
        public const uint EVENT_OBJECT_HIDE = 0x8003;        // 淇锛氭鍓嶈鍐欎负 0x8004锛圧EORDER锛?
        public const uint EVENT_OBJECT_SHOW = 0x8002;        // 淇锛氭鍓嶈鍐欎负 0x8006锛圫ELECTION锛?
        public const uint EVENT_OBJECT_REORDER = 0x8004;     // Z 搴忓彉鍖栵紙鍘熷瀷 B锛氭敹鍒板嵆閲嶆彃榛戝簳锛?
        public const uint EVENT_OBJECT_DESTROY = 0x8001;
        public const uint EVENT_SYSTEM_FOREGROUND = 0x0003;
        // Minimize events: measured black-plate exposure happens ~175 ms after the command
        // (when the animation ends), so hide on MINIMIZESTART instead of waiting for polling.
        public const uint EVENT_SYSTEM_MINIMIZESTART = 0x0016;
        public const uint EVENT_SYSTEM_MINIMIZEEND = 0x0017;

        public delegate void WinEventProc(
            IntPtr hWinEventHook, uint eventType, IntPtr hwnd,
            int idObject, int idChild, uint dwEventThread, uint dwmsEventTime);

        [DllImport("user32.dll")]
        public static extern IntPtr SetWinEventHook(
            uint eventMin, uint eventMax, IntPtr hmodWinEventProc,
            WinEventProc pfnWinEventProc, uint idProcess, uint idThread, uint dwFlags);

        [DllImport("user32.dll")]
        public static extern bool UnhookWinEvent(IntPtr hWinEventHook);

    }
}
