"""迷你控制列：狀態文字、監控按鈕只停監控（不斷 ESP32）、自動群怪開關會順便啟用 AoE 並存檔。"""

import types
import unittest

import mini_hud


class Var:
    def __init__(self, v):
        self.v = v

    def get(self):
        return self.v

    def set(self, v):
        self.v = v


class App:
    def __init__(self, running=False):
        self.is_running = running
        self.calls = []
        self.aoe_auto_detect_var = Var(False)
        self.aoe_enabled_var = Var(False)
        self.game_sync_status_var = Var('')
        self.autosave_status_var = Var('💾 已存檔 08:43:22（Python 設定，存檔即生效）')
        self.logs = []

    def stop_loop(self, reason='user_stop'):
        self.calls.append(('stop_loop', reason))

    def stop_all(self):
        self.calls.append(('stop_all',))

    def start_loop(self):
        self.calls.append(('start_loop',))

    def save_config_from_entries(self, auto=False):
        self.calls.append(('save', auto))

    def log_msg(self, m):
        self.logs.append(m)


def hud_for(app):
    h = types.SimpleNamespace(app=app, _short=mini_hud.MiniHudOverlay._short)
    for name in ('status_parts', '_toggle_monitor', '_toggle_auto_aoe', '_stop_everything'):
        setattr(h, name, types.MethodType(getattr(mini_hud.MiniHudOverlay, name), h))
    return h


class MiniHudTest(unittest.TestCase):
    def test_monitor_button_keeps_esp32_connected(self):
        app = App(running=True)
        hud_for(app)._toggle_monitor()
        self.assertEqual(app.calls, [('stop_loop', 'mini_hud')])
        app.is_running = False
        hud_for(app)._toggle_monitor()
        self.assertEqual(app.calls[-1], ('start_loop',))
        hud_for(app)._stop_everything()
        self.assertEqual(app.calls[-1], ('stop_all',))     # 「全部停止」才會斷線

    def test_auto_toggle_enables_aoe_and_saves(self):
        app = App()
        hud_for(app)._toggle_auto_aoe()
        self.assertTrue(app.aoe_auto_detect_var.get())
        self.assertTrue(app.aoe_enabled_var.get())
        self.assertIn(('save', True), app.calls)
        hud_for(app)._toggle_auto_aoe()
        self.assertFalse(app.aoe_auto_detect_var.get())

    def test_status_parts(self):
        app = App(running=True)
        h = hud_for(app)
        self.assertEqual(h.status_parts({'enabled': False}, True), ['AoE 未啟用', '已存檔 08:43:22'])
        app.aoe_auto_detect_var.set(True)
        snap = {'enabled': True, 'auto_detect': True, 'auto_ready': True, 'auto_lit': True}
        self.assertEqual(h.status_parts(snap, True)[0], '自動群怪：偵測到多隻怪')
        snap['auto_ready'] = False
        self.assertIn('沒設「附近敵人數」', h.status_parts(snap, True)[0])
        app.game_sync_status_var.set('⏳ 等你切回遊戲：會跳出重新載入確認')
        self.assertTrue(any(p.startswith('⏳') for p in h.status_parts(snap, True)))
        app.autosave_status_var.set('✏️ 輸入中，尚未存檔：AoE 緩衝必須填入整數')
        self.assertTrue(h.status_parts(snap, True)[-1].startswith('✏️'))


if __name__ == '__main__':
    unittest.main()
