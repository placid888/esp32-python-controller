"""ESP32 韌體回覆的錯誤說明與「錯誤太多就停止」判斷。

韌體（wifi_udp.c）每個指令都會回覆 {"status":"ok"} 或 {"status":"error","action":...,"msg":代碼}。
按鍵類指令（tap/press/release/click/move/scroll）短時間內失敗太多次，代表按鍵根本沒送進遊戲
（USB 沒接好、按鍵通道一直忙碌、上一個按鍵放不開、韌體版本不對），繼續自動執行沒有意義，應該停止。

這個模組不碰 GUI、不送封包，只負責判斷。
"""
import time
from collections import deque

# 韌體回覆的錯誤代碼 → 給使用者看的說明
ERROR_TEXT = {
    'unknown_action': '韌體不認得這個指令（韌體版本可能太舊）',
    'boot_button_required': '基於安全，請按 ESP32 上的 BOOT 鍵開始釣魚',
    'busy': '按鍵通道忙碌中（另一個按鍵動作進行中）',
    'usb_not_ready': 'USB 尚未就緒（請確認 ESP32 已接上電腦）',
    'release_pending': '上一個按鍵還沒放開，已暫停新的按鍵',
    'invalid_key': '按鍵格式不支援',
    'missing_key': '指令缺少按鍵',
    'hid_failed': '按鍵送出失敗',
    'JSON parse failed': '封包格式錯誤',
}

# 會操作鍵盤滑鼠的指令；只有這些失敗才算進「自動停止」
HID_ACTIONS = frozenset({'tap', 'press', 'release', 'click', 'move', 'scroll'})

# 暫時性忙碌屬於高頻連招偶發碰撞，僅提示不觸發自動跳脫監控
TRANSIENT_ERRORS = frozenset({'busy'})


def describe(reply):
    """把一筆錯誤回覆轉成一句中文。"""
    code = str(reply.get('msg', '') or '')
    text = ERROR_TEXT.get(code, code or '未知錯誤')
    action = reply.get('action')
    return f'{action}：{text}' if action else text


class ReplyWatch:
    """統計最近 window_s 秒內「連續」致命按鍵失敗次數，達 max_errors 時要求停止（收到 ok 自動歸零）。"""

    def __init__(self, window_s=15.0, max_errors=8, clock=time.monotonic):
        self.window_s = float(window_s)
        self.max_errors = int(max_errors)
        self.clock = clock
        self.reset()

    def reset(self):
        self.errors = deque()
        self.stop_requested = False
        self.total_errors = 0

    def observe(self, reply):
        """回傳 {'is_error', 'counts', 'text', 'stop'}。stop 只會在第一次達到門檻時為 True。"""
        result = {'is_error': False, 'counts': False, 'text': '', 'stop': False}
        if not isinstance(reply, dict):
            return result
        if reply.get('status') == 'ok':
            # 只要成功送鍵回覆 ok，立即清零連續失敗計數，避免偶發抖動累積跳脫
            self.errors.clear()
            return result
        if reply.get('status') != 'error':
            return result
        result['is_error'] = True
        result['text'] = describe(reply)
        action = reply.get('action')
        code = str(reply.get('msg', '') or '')
        if code in TRANSIENT_ERRORS:
            return result
        # 沒有 action 的錯誤（例如 unknown_action）代表通訊協定不一致，也要算
        counts = action in HID_ACTIONS or not action
        result['counts'] = counts
        if not counts:
            return result
        now = self.clock()
        self.total_errors += 1
        self.errors.append(now)
        while self.errors and now - self.errors[0] > self.window_s:
            self.errors.popleft()
        if len(self.errors) >= self.max_errors and not self.stop_requested:
            self.stop_requested = True
            result['stop'] = True
        return result
