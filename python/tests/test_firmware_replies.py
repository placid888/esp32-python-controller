"""ESP32 回覆錯誤：中文說明與「連續致命錯誤太多才停止」。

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


def err(action='tap', msg='usb_not_ready'):
    r = {'status': 'error', 'msg': msg}
    if action:
        r['action'] = action
    return r


class ReplyWatchTest(unittest.TestCase):
    def test_ok_reply_is_ignored_and_resets_streak(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        for _ in range(7):
            self.assertFalse(w.observe(err())['stop'])
            c.t += 1.0
        # 收到一次 ok 就把連續失敗計數歸零
        ok_res = w.observe({'status': 'ok', 'action': 'tap'})
        self.assertFalse(ok_res['is_error'])
        for _ in range(7):
            self.assertFalse(w.observe(err())['stop'])
            c.t += 1.0

    def test_transient_busy_never_stops(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        for _ in range(30):
            r = w.observe(err('tap', 'busy'))
            self.assertTrue(r['is_error'])
            self.assertFalse(r['counts'])
            self.assertFalse(r['stop'])
            c.t += 0.1

    def test_describe(self):
        self.assertEqual(firmware_replies.describe(err('tap', 'usb_not_ready')), 'tap：USB 尚未就緒（請確認 ESP32 已接上電腦）')
        self.assertEqual(firmware_replies.describe(err(None, 'unknown_action')), '韌體不認得這個指令（韌體版本可能太舊）')
        self.assertEqual(firmware_replies.describe(err('tap', 'weird_code')), 'tap：weird_code')

    def test_stops_after_eight_consecutive_fatal_errors_only_once(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        stops = []
        for _ in range(10):
            stops.append(w.observe(err())['stop'])
            c.t += 1.0
        self.assertEqual(stops, [False, False, False, False, False, False, False, True, False, False])

    def test_spread_out_errors_do_not_stop(self):
        c = Clock()
        w = firmware_replies.ReplyWatch(clock=c)
        for _ in range(20):
            self.assertFalse(w.observe(err())['stop'])
            c.t += 2.5  # 每 2.5 秒一次，15 秒內最多 7 次

    def test_non_key_errors_do_not_count(self):
        """釣魚要按 BOOT 鍵、LCD 設定錯誤等，不是戰鬥按鍵失敗。"""
        w = firmware_replies.ReplyWatch(clock=Clock())
        for _ in range(15):
            r = w.observe(err('fish_start', 'boot_button_required'))
            self.assertTrue(r['is_error'])
            self.assertFalse(r['counts'])
            self.assertFalse(r['stop'])

    def test_protocol_mismatch_counts(self):
        w = firmware_replies.ReplyWatch(clock=Clock())
        results = [w.observe(err(None, 'unknown_action')) for _ in range(8)]
        self.assertTrue(results[-1]['stop'])

    def test_reset_allows_new_stop(self):
        w = firmware_replies.ReplyWatch(clock=Clock())
        for _ in range(8):
            w.observe(err())
        w.reset()
        self.assertEqual([w.observe(err())['stop'] for _ in range(8)][-1], True)


if __name__ == '__main__':
    unittest.main()
