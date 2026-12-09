"""玩家是否正在移動（給戰鬥紀錄與效率分析用）：讀實體鍵盤／滑鼠狀態，不碰遊戲。

判斷：W、A、S、D、Q、E、方向鍵任一按著，或滑鼠左右鍵同時按住（魔獸的自動前進）。
自訂了移動鍵（例如 ESDF）或用點擊移動時會不準；只用於統計，不影響送鍵。
"""
import os

VK_MOVE = (0x57, 0x41, 0x53, 0x44, 0x51, 0x45, 0x25, 0x26, 0x27, 0x28)   # W A S D Q E ← ↑ → ↓
VK_LBUTTON, VK_RBUTTON = 0x01, 0x02

_user32 = None
if os.name == 'nt':
    try:
        import ctypes
        _user32 = ctypes.WinDLL('user32')
        _user32.GetAsyncKeyState.restype = ctypes.c_short
    except Exception:
        _user32 = None


def _down(vk):
    return bool(_user32.GetAsyncKeyState(vk) & 0x8000)


def is_moving() -> bool:
    if _user32 is None:
        return False
    try:
        if any(_down(vk) for vk in VK_MOVE):
            return True
        return _down(VK_LBUTTON) and _down(VK_RBUTTON)
    except Exception:
        return False
