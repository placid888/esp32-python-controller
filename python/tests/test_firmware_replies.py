"""ESP32 回覆錯誤：中文說明與「短時間錯誤太多就停止」。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import firmware_replies  # noqa: E402


class Clock:
    def __init__(self):
        self.t = 0.0

    def __call__(self):
        return self.t


def err(action='tap', msg='busy'):
    r = {'status': 'error', 'msg': msg}
    if action:
        r['action'] = action
    return r


class ReplyWatchTest(unittest.TestCase):
    def test_ok_reply_is_ignored(self):
        w = firmware_replies.ReplyWatch()
        self.assertFalse(w.observe({'status': 'ok', 'action': 'tap'})['is_error'])

    def test_describe(self):
        self.assertEqual(firmware_replies.describe(err('tap', 'usb_not_ready')), 'tap：USB 尚未就緒（請確認 ESP32 已接上電腦）')
        self.assertEqual(firmware_replies.describe(err(None, 'unknown_action')), '韌體不認得這個指令（韌體版本可能太舊）')
        self.assertEqual(firmware_replies.describe(err('tap', 'weird_code')), 'tap：weird_code')

    def test_stops_after_five_errors_within_ten_seconds_only_once(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        stops = []
        for _ in range(8):
            stops.append(w.observe(err())['stop'])
            c.t += 1.0
        self.assertEqual(stops, [False, False, False, False, True, False, False, False])

    def test_spread_out_errors_do_not_stop(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        for _ in range(20):
            self.assertFalse(w.observe(err())['stop'])
            c.t += 3.0  # 每 3 秒一次，10 秒內最多 4 次

    def test_non_key_errors_do_not_count(self):
        """釣魚要按 BOOT 鍵、LCD 設定錯誤等，不是戰鬥按鍵失敗。"""
        w = firmware_replies.ReplyWatch(clock=Clock())
        for _ in range(10):
            r = w.observe(err('fish_start', 'boot_button_required'))
            self.assertTrue(r['is_error'])
            self.assertFalse(r['counts'])
            self.assertFalse(r['stop'])

    def test_protocol_mismatch_counts(self):
        w = firmware_replies.ReplyWatch(clock=Clock())
        results = [w.observe(err(None, 'unknown_action')) for _ in range(5)]
        self.assertTrue(results[-1]['stop'])

    def test_reset_allows_new_stop(self):
        w = firmware_replies.ReplyWatch(clock=Clock())
        for _ in range(5):
            w.observe(err())
        w.reset()
        self.assertEqual([w.observe(err())['stop'] for _ in range(5)][-1], True)


if __name__ == '__main__':
    unittest.main()
