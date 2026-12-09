"""Python 寫好遊戲端設定（ESP32AssistBlocks_Pending.lua）後，請遊戲跳出「重新載入」確認視窗。

插件把 Ctrl+Shift+F11 綁到一顆隱藏按鈕，按下就跳出確認視窗；玩家按「立即重新載入」才會 ReloadUI，
重新載入後若有新的快捷列配置就直接套用。這裡負責用 ESP32 按這個組合鍵，並且只在安全時按：
ESP32 已連線（不是試跑模式）、魔獸視窗在最前面、監控中看得到的話不在戰鬥中。條件不符就每秒重試，
最多等 RETRY_SECONDS 秒，逾時就提示玩家手動 /reload。
"""

import time

RELOAD_PROMPT_KEY = 'ctrl+shift+f11'   # 與插件 NS.RELOAD_PROMPT_KEY（CTRL-SHIFT-F11）一致
RETRY_SECONDS = 120
POLL_MS = 1000


def _wow_foreground() -> bool:
    try:
        from dry_monitor import wow_foreground_ready
        return bool(wow_foreground_ready())
    except Exception:
        return False


def _in_combat(app) -> bool:
    det = getattr(app, 'detector', None)
    snap = getattr(det, 'last_snapshot', None) if getattr(app, 'is_running', False) else None
    return bool(isinstance(snap, dict) and snap.get('Node_Combat'))


class ReloadPrompter:
    def __init__(self, app, clock=time.monotonic, foreground=_wow_foreground):
        self.app = app
        self.clock = clock
        self.foreground = foreground
        self.pending_reason = None
        self.deadline = None
        self._after_id = None
        self._waiting_logged = False

    def _log(self, msg):
        if hasattr(self.app, 'log_msg'):
            self.app.log_msg(msg)

    def _status(self, msg):
        var = getattr(self.app, 'game_sync_status_var', None)
        if var is not None:
            try:
                var.set(msg)
            except Exception:
                pass

    def esp32_ready(self) -> bool:
        ctrl = getattr(self.app, 'controller', None)
        return bool(ctrl is not None and getattr(ctrl, 'is_open', False)
                    and getattr(ctrl, 'output_mode', 'normal') == 'normal')

    def request(self, reason: str):
        """要求遊戲跳出重新載入確認（同時多個要求只會按一次）。"""
        self.pending_reason = reason
        self.deadline = self.clock() + RETRY_SECONDS
        self._waiting_logged = False
        if not self.esp32_ready():
            self.pending_reason = None
            msg = f'{reason}：已寫入遊戲設定。ESP32 沒有連線，請在遊戲輸入 /reload 讓它生效。'
            self._log('⚠️ ' + msg)
            self._status('⚠️ 遊戲端設定待生效：請在遊戲輸入 /reload')
            return False
        self._schedule(0)
        return True

    def _schedule(self, ms):
        root = getattr(self.app, 'root', None)
        if root is None:
            self.tick()
            return
        if self._after_id is not None:
            try:
                root.after_cancel(self._after_id)
            except Exception:
                pass
        self._after_id = root.after(ms, self.tick)

    def tick(self):
        self._after_id = None
        reason = self.pending_reason
        if not reason:
            return
        if self.clock() > self.deadline:
            self.pending_reason = None
            self._log(f'⚠️ {reason}：等了 {RETRY_SECONDS} 秒都沒切回遊戲，請在遊戲輸入 /reload 讓設定生效。')
            self._status('⚠️ 遊戲端設定待生效：請在遊戲輸入 /reload')
            return
        if not self.esp32_ready():
            self.pending_reason = None
            self._log(f'⚠️ {reason}：ESP32 連線中斷，請在遊戲輸入 /reload。')
            return
        if _in_combat(self.app) or not self.foreground():
            if not self._waiting_logged:
                self._waiting_logged = True
                self._log(f'⏳ {reason}：切回遊戲（而且脫戰）時會自動跳出「重新載入」確認視窗。')
                self._status('⏳ 等你切回遊戲：會跳出重新載入確認')
            self._schedule(POLL_MS)
            return
        self.pending_reason = None
        sent = self.app.controller.send_command({'action': 'tap', 'key': RELOAD_PROMPT_KEY}, source_node='Game_Reload_Prompt')
        if sent:
            self._log(f'🔁 {reason}：已在遊戲跳出「重新載入」確認視窗，按「立即重新載入」就會生效。')
            self._status('🔁 已在遊戲跳出重新載入確認')
        else:
            self._log(f'⚠️ {reason}：送出按鍵失敗，請在遊戲輸入 /reload。')
            self._status('⚠️ 遊戲端設定待生效：請在遊戲輸入 /reload')


def request_game_reload(app, reason: str) -> bool:
    prompter = getattr(app, 'reload_prompter', None)
    if prompter is None:
        prompter = ReloadPrompter(app)
        try:
            app.reload_prompter = prompter
        except Exception:
            pass
    return prompter.request(reason)
