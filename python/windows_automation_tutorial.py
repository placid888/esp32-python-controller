# -*- coding: utf-8 -*-
"""Windows 自動化控制教學範例腳本（繁體中文學習版）。

本腳本示範如何用純 Python 安全操控 Windows 桌面，包含五大核心單元：
1. 取得目前前景視窗名稱、滑鼠座標與螢幕解析度
2. 擷取螢幕畫面並讀取指定座標顏色（RGB）
3. 尋找並將指定視窗切到最上層（避免背景打字打錯視窗）
4. 使用 SendInput (Unicode) 輸入繁體中文／英文（不覆寫系統剪貼簿）
5. 設定 pyautogui 左上角急停（FAILSAFE）與參數驗證

使用方式：
- 安全預覽（預設，不會真的動滑鼠或打字）：
    python windows_automation_tutorial.py
- 實際執行示範（會開啟記事本、切到最前並輸入教學示範文字）：
    python windows_automation_tutorial.py --run-demo
"""

import argparse
import ctypes
from ctypes import wintypes
import subprocess
import time
from pathlib import Path

import mss
import pyautogui

# 啟用 PyAutoGUI 緊急停止：只要把滑鼠快速甩到螢幕左上角 (0, 0)，程式就會立刻拋出 FailSafeException 中止
pyautogui.FAILSAFE = True


class POINT(ctypes.Structure):
    """對應 Windows API 的滑鼠座標結構。"""
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


# =============================================================================
# 單元 1：讀取目前前景視窗、滑鼠座標與螢幕尺寸
# =============================================================================
def lesson_1_inspect_desktop() -> dict:
    """讀取目前 Windows 互動桌面的基本資訊（唯讀、無副作用）。"""
    user32 = ctypes.WinDLL("user32", use_last_error=True)

    # 取得目前最上層前景視窗的標題
    hwnd = user32.GetForegroundWindow()
    title_buf = ctypes.create_unicode_buffer(256)
    if hwnd:
        user32.GetWindowTextW(hwnd, title_buf, 256)

    # 取得目前滑鼠的螢幕絕對座標
    pt = POINT()
    cursor = None
    if user32.GetCursorPos(ctypes.byref(pt)):
        cursor = (int(pt.x), int(pt.y))

    # 使用 mss 取得主螢幕解析度
    with mss.MSS() as sct:
        mon = sct.monitors[1]
        screen_size = (mon["width"], mon["height"])

    return {
        "foreground_window": title_buf.value,
        "cursor": cursor,
        "screen_size": screen_size,
    }


# =============================================================================
# 單元 2：擷取螢幕畫面並讀取指定座標像素 RGB
# =============================================================================
def lesson_2_capture_pixel(x: int, y: int) -> tuple[int, int, int]:
    """只擷取 (x, y) 周圍 1x1 像素並回傳 (R, G, B)，比全螢幕截圖快非常多。"""
    with mss.MSS() as sct:
        mon = sct.monitors[1]
        if not (mon["left"] <= x < mon["left"] + mon["width"] and mon["top"] <= y < mon["top"] + mon["height"]):
            raise ValueError(f"座標 ({x}, {y}) 超出主螢幕範圍")
        grab = sct.grab({"left": x, "top": y, "width": 1, "height": 1})
        # mss 回傳格式為 BGRA，需轉為 (R, G, B)
        b, g, r = grab.pixel(0, 0)[:3]
        return (int(r), int(g), int(b))


# =============================================================================
# 單元 3：尋找並將指定視窗切到最上層
# =============================================================================
def lesson_3_focus_window(title_keyword: str) -> bool:
    """依視窗標題關鍵字尋找視窗，還原並切換為前景視窗。"""
    if not title_keyword or not isinstance(title_keyword, str):
        raise ValueError("title_keyword 必須為非空字串")

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    matched_hwnds = []
    enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def _callback(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd):
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length <= 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        if title_keyword.lower() in buf.value.lower():
            matched_hwnds.append(hwnd)
            return False
        return True

    user32.EnumWindows(enum_proc(_callback), 0)
    if not matched_hwnds:
        return False

    hwnd = matched_hwnds[0]
    SW_RESTORE = 9
    user32.ShowWindow(hwnd, SW_RESTORE)
    user32.SetForegroundWindow(hwnd)
    return True


# =============================================================================
# 單元 4：安全輸入繁體中文／英文（SendInput Unicode）
# =============================================================================
def lesson_4_type_unicode(text: str, interval: float = 0.02) -> None:
    """透過 Windows SendInput 直接送出 Unicode 字元，支援中文且不影響剪貼簿。"""
    if not isinstance(text, str) or not text:
        raise ValueError("text 必須為非空字串")

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    INPUT_KEYBOARD = 1
    KEYEVENTF_UNICODE = 0x0004
    KEYEVENTF_KEYUP = 0x0002

    class KEYBDINPUT(ctypes.Structure):
        _fields_ = [
            ("wVk", ctypes.c_ushort),
            ("wScan", ctypes.c_ushort),
            ("dwFlags", ctypes.c_ulong),
            ("time", ctypes.c_ulong),
            ("dwExtraInfo", ctypes.POINTER(ctypes.c_ulong)),
        ]

    class _INPUT_UNION(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("padding", ctypes.c_ubyte * 32)]

    class INPUT(ctypes.Structure):
        _fields_ = [("type", ctypes.c_ulong), ("union", _INPUT_UNION)]

    extra = ctypes.c_ulong(0)
    for ch in text:
        code = 0x000D if ch == "\n" else ord(ch)
        down = INPUT(type=INPUT_KEYBOARD)
        down.union.ki = KEYBDINPUT(0, code, KEYEVENTF_UNICODE, 0, ctypes.pointer(extra))
        up = INPUT(type=INPUT_KEYBOARD)
        up.union.ki = KEYBDINPUT(0, code, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, 0, ctypes.pointer(extra))
        arr = (INPUT * 2)(down, up)
        if user32.SendInput(2, arr, ctypes.sizeof(INPUT)) != 2:
            raise OSError(f"SendInput 失敗，錯誤碼：{ctypes.get_last_error()}")
        if interval > 0:
            time.sleep(interval)


# =============================================================================
# 單元 5：完整實戰示範（開啟記事本 → 確認前景 → 輸入文字）
# =============================================================================
def run_notepad_demo(dry_run: bool = True) -> None:
    """示範安全的桌面自動化標準流程：先檢查狀態，確認目標視窗後再操作。"""
    info = lesson_1_inspect_desktop()
    print("=== [單元 1] 目前桌面狀態 ===")
    print(f"  螢幕解析度：{info['screen_size']}")
    print(f"  目前滑鼠座標：{info['cursor']}")
    print(f"  目前前景視窗：{info['foreground_window']!r}")

    if info["cursor"] is not None:
        cx, cy = info["cursor"]
        rgb = lesson_2_capture_pixel(cx, cy)
        print(f"=== [單元 2] 滑鼠所在像素 ({cx}, {cy}) 顏色 ===")
        print(f"  RGB = {rgb}")

    if dry_run:
        print("\n[安全預覽模式] 未實際開啟程式或送出按鍵。")
        print("若要看實際自動開啟記事本並打字的示範，請加上 --run-demo 參數執行：")
        print(f"  python {Path(__file__).name} --run-demo")
        return

    print("\n=== [單元 3 & 4] 啟動記事本並切換至前景 ===")
    subprocess.Popen(["notepad.exe"])
    time.sleep(1.0)
    if not lesson_3_focus_window("記事本") and not lesson_3_focus_window("Notepad"):
        print("⚠️ 找不到記事本視窗，為避免誤觸其他程式，已安全中止輸入！")
        return

    time.sleep(0.3)
    lesson_4_type_unicode("你好！這是 Python Windows 自動化教學示範。\n若要隨時急停，請把滑鼠甩到左上角 (0, 0)！\n")
    print("✅ 示範輸入完成！")


def main() -> None:
    parser = argparse.ArgumentParser(description="Windows 自動化控制教學範例腳本")
    parser.add_argument(
        "--run-demo",
        action="store_true",
        help="實際執行開啟記事本並輸入文字示範（預設為安全預覽模式）",
    )
    args = parser.parse_args()
    run_notepad_demo(dry_run=not args.run_demo)


if __name__ == "__main__":
    main()
