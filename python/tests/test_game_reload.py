"""遊戲重新載入確認：Python 寫好遊戲設定後，只在 ESP32 連線、魔獸在前景、不在戰鬥中時按 Ctrl+Shift+F11。"""

import unittest

import game_reload


class Ctrl:
    def __init__(self, open_=True, mode='normal'):
        self.is_open = open_
        self.output_mode = mode
        self.sent = []

    def send_command(self, cmd, source_node=None, schedule=None):
        self.sent.append((cmd, source_node))
        return 10


class Det:
    def __init__(self, combat):
        self.last_snapshot = {'Node_Combat': combat}


class App:
    def __init__(self, ctrl, running=False, combat=False):
        self.controller = ctrl
        self.is_running = running
        self.detector = Det(combat)
        self.logs = []
        self.root = None

    def log_msg(self, m):
        self.logs.append(m)


class Clock:
    t = 0.0

    def __call__(self):
        return self.t


class ReloadPrompterTest(unittest.TestCase):
    def make(self, app, fg=True):
        clock = Clock()
        state = {'fg': fg}
        p = game_reload.ReloadPrompter(app, clock=clock, foreground=lambda: state['fg'])
        p._schedule = lambda ms: None          # 測試裡手動呼叫 tick
        return p, clock, state

    def test_sends_key_when_safe(self):
        app = App(Ctrl())
        p, _, _ = self.make(app)
        self.assertTrue(p.request('職業邏輯套用'))
        p.tick()
        self.assertEqual(app.controller.sent, [({'action': 'tap', 'key': 'ctrl+shift+f11'}, 'Game_Reload_Prompt')])
        self.assertIn('重新載入', app.logs[-1])

    def test_waits_for_foreground_and_out_of_combat(self):
        app = App(Ctrl(), running=True, combat=True)
        p, clock, state = self.make(app, fg=False)
        p.request('天賦頁套用流派')
        p.tick()
        self.assertEqual(app.controller.sent, [])
        state['fg'] = True
        p.tick()
        self.assertEqual(app.controller.sent, [])        # 還在戰鬥中
        app.detector.last_snapshot['Node_Combat'] = False
        clock.t = 5
        p.tick()
        self.assertEqual(len(app.controller.sent), 1)
        p.tick()
        self.assertEqual(len(app.controller.sent), 1)    # 只按一次

    def test_no_esp32_or_dry_run_asks_manual_reload(self):
        for ctrl in (Ctrl(open_=False), Ctrl(mode='dry_run')):
            app = App(ctrl)
            p, _, _ = self.make(app)
            self.assertFalse(p.request('x'))
            self.assertEqual(ctrl.sent, [])
            self.assertIn('/reload', app.logs[-1])

    def test_gives_up_after_timeout(self):
        app = App(Ctrl())
        p, clock, _ = self.make(app, fg=False)
        p.request('x')
        clock.t = game_reload.RETRY_SECONDS + 1
        p.tick()
        self.assertEqual(app.controller.sent, [])
        self.assertIn('/reload', app.logs[-1])
        self.assertIsNone(p.pending_reason)

    def test_key_matches_addon_binding(self):
        import os
        path = os.path.join(os.path.dirname(__file__), '..', '..', 'wow-addon', 'ESP32AssistBlocks',
                            'ESP32AssistBlocks_BarApply.lua')
        with open(path, encoding='utf-8') as fh:
            src = fh.read()
        self.assertIn('NS.RELOAD_PROMPT_KEY = "CTRL-SHIFT-F11"', src)
        self.assertEqual(game_reload.RELOAD_PROMPT_KEY.upper().replace('+', '-'), 'CTRL-SHIFT-F11')


if __name__ == '__main__':
    unittest.main()
