"""hid_keys 必須與韌體 usb_hid_parse_key_spec() 判斷完全一致。

下表的預期結果取自韌體 esp32-uac-fishing（2026-12-05 版）實際編譯後的解析結果（含新增的 " : < > ? { | } ~）。
韌體按鍵支援有變動時，請同步更新 hid_keys.py 與本表。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import aoe_mode  # noqa: E402
import fishing_settings  # noqa: E402
import hid_keys  # noqa: E402
import party_healer  # noqa: E402

FIRMWARE_ACCEPTS = [
    '-', 'f', '8', '0', 'ctrl+8', 'shift+1', 'alt+2', 'c8', 's1', 'a2', 'f1', 'f9', 'F12', 'f13', 'f24',
    'tab', 'shift+tab', 'space', 'esc', 'escape', 'enter', 'return', '\t', ' ',
    'home', 'end', 'delete', 'del', 'insert', 'ins', 'backspace', 'bs',
    'pageup', 'pgup', 'pagedown', 'pgdn', 'up', 'down', 'left', 'right',
    'ctrl+home', 'ctrl+shift+f5', 'c+s+a+1', 'sf', 'ca', '!', '@', '+', '=', '[', ']', ';', "'", '`', ',', '.', '/', '\\',
    'Ctrl+8', 'SHIFT+TAB', ' 1', 'c 8',
    '"', ':', '<', '>', '?', '{', '|', '}', '~', 'shift+?', 'ctrl+:', 'alt+~', 'a?', 'c|',
]
FIRMWARE_REJECTS = [
    '', 'abc', 'shift+abc', 'f0', 'f25', 'f01x', 'home2',
    'a' * 24, '中', 'é', 'shift+??',
]


class FirmwareParityTest(unittest.TestCase):
    def test_accepts(self):
        for spec in FIRMWARE_ACCEPTS:
            with self.subTest(spec=spec):
                self.assertTrue(hid_keys.firmware_accepts(spec))

    def test_rejects(self):
        for spec in FIRMWARE_REJECTS:
            with self.subTest(spec=spec):
                self.assertFalse(hid_keys.firmware_accepts(spec))


class ValidatorsUseFirmwareRulesTest(unittest.TestCase):
    """所有設定頁的按鍵驗證都要跟韌體同一套規則。"""

    def test_party_healer_validator(self):
        self.assertEqual(party_healer.validate_hid_key_spec('Ctrl + Home', 'k'), 'ctrl+home')
        self.assertEqual(party_healer.validate_hid_key_spec('f13', 'k'), 'f13')
        self.assertEqual(party_healer.validate_hid_key_spec('shift+?', 'k'), 'shift+?')
        for bad in ('abc', 'f25', ''):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    party_healer.validate_hid_key_spec(bad, 'k')

    def test_aoe_target_key(self):
        self.assertEqual(aoe_mode.validate_target_key('tab'), 'tab')
        self.assertEqual(aoe_mode.validate_target_key('Shift+Ctrl+F11'), 'ctrl+shift+f11')
        self.assertEqual(aoe_mode.validate_target_key('f20'), 'f20')
        self.assertEqual(aoe_mode.validate_target_key('home'), 'home')
        self.assertEqual(aoe_mode.validate_target_key('ctrl+~'), 'ctrl+~')
        for bad in ('abc', 'f25', ''):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    aoe_mode.validate_target_key(bad)

    def test_fishing_keys(self):
        cfg = fishing_settings.validate({'cast_key': '-', 'interact_key': 'F', 'lure_key': ''})
        self.assertEqual((cfg['cast_key'], cfg['interact_key'], cfg['lure_key']), ('-', 'f', ''))
        self.assertEqual(fishing_settings.validate({'cast_key': '?'})['cast_key'], '?')
        with self.assertRaises(ValueError):
            fishing_settings.validate({'cast_key': 'f25'})
        with self.assertRaises(ValueError):
            fishing_settings.validate({'interact_key': 'interact'})


if __name__ == '__main__':
    unittest.main()
