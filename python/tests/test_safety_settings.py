"""「💓 心跳與緊急反射」分頁：欄位 ↔ 設定往返、錯誤訊息、存檔位置。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import json
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, HERE)

import heartbeat_guard  # noqa: E402
import profile_store  # noqa: E402
import reflex_guard  # noqa: E402
import safety_ui  # noqa: E402


class Var:
    def __init__(self, v=''):
        self.v = v

    def get(self):
        return self.v

    def set(self, v):
        self.v = v


class FakeApp:
    """只有欄位變數、沒有視窗的設定頁替身。"""

    def __init__(self):
        self.hb_enabled_var, self.hb_x_var, self.hb_y_var, self.hb_timeout_var = Var(), Var(), Var(), Var()
        self.reflex_vars = {p: {k: Var() for k in ('enabled', 'key', 'x', 'y', 'rgb', 'tolerance', 'cooldown_ms')}
                            for p in ('lowhp', 'interrupt')}
        self.reflex_sample_var, self.reflex_ratio_var = Var(), Var()


class FieldRoundTripTest(unittest.TestCase):
    def test_load_then_edit_returns_same_settings(self):
        app = FakeApp()
        profile = {'heartbeat_guard': {'x': 400, 'y': 170, 'timeout_ms': 350, 'enabled': False},
                   'reflex_guard': {'lowhp_enabled': True, 'lowhp_key': 'shift+?', 'interrupt_key': 'f13',
                                    'interrupt_r': 1, 'sample_mode': '5x5', 'match_ratio': 0.5}}
        safety_ui.load(app, profile)
        self.assertEqual(safety_ui.edited_heartbeat(app), heartbeat_guard.validate(profile['heartbeat_guard']))
        self.assertEqual(safety_ui.edited_reflex(app), reflex_guard.validate(profile['reflex_guard']))

    def test_defaults_when_profile_has_nothing(self):
        app = FakeApp()
        safety_ui.load(app, {})
        self.assertTrue(safety_ui.edited_heartbeat(app)['enabled'])
        rg = safety_ui.edited_reflex(app)
        self.assertFalse(rg['lowhp_enabled'] or rg['interrupt_enabled'])

    def test_readable_errors(self):
        app = FakeApp()
        safety_ui.load(app, {})
        app.hb_x_var.set('abc')
        with self.assertRaisesRegex(ValueError, '心跳 X'):
            safety_ui.edited_heartbeat(app)
        app.hb_x_var.set('392')
        app.reflex_vars['interrupt']['rgb'].set('1,2')
        with self.assertRaisesRegex(ValueError, '自動斷法 RGB'):
            safety_ui.edited_reflex(app)
        app.reflex_vars['interrupt']['rgb'].set('255,128,0')
        app.reflex_vars['lowhp']['key'].set('abc')
        with self.assertRaises(ValueError):
            safety_ui.edited_reflex(app)


class StorageTest(unittest.TestCase):
    def test_saved_under_global_and_reloaded(self):
        src = Path(HERE) / 'config.json'
        if not src.exists():
            self.skipTest('沒有 config.json')
        tmp = Path(tempfile.mkdtemp()) / 'config.json'
        shutil.copy(src, tmp)
        hb = heartbeat_guard.validate({'x': 401, 'timeout_ms': 500})
        rg = reflex_guard.validate({'lowhp_enabled': True})
        profile_store.update_active(tmp, {'heartbeat_guard': hb, 'reflex_guard': rg})
        active = profile_store.active(tmp)
        self.assertEqual(active['heartbeat_guard'], hb)
        self.assertEqual(active['reflex_guard'], rg)
        disk = json.loads(tmp.read_text(encoding='utf-8'))
        g = disk['profiles'][disk['last_used']]['global']
        self.assertEqual((g['heartbeat_guard'], g['reflex_guard']), (hb, rg))
        shutil.rmtree(tmp.parent)


if __name__ == '__main__':
    unittest.main()
