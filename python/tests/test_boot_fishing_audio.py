"""ESP32 BOOT 鍵自動切換／還原釣魚音效與目標竿數狀態轉換測試。"""
import unittest

import uac_fishing_monitor as ufm


class BootFishingTransitionTest(unittest.TestCase):
    def test_idle_to_armed_triggers_start(self):
        self.assertEqual(ufm.classify_armed_transition(False, True, "armed"), "start")
        self.assertEqual(ufm.classify_armed_transition(None, True, "armed"), "start")
        self.assertEqual(ufm.classify_armed_transition(False, True, ""), "start")

    def test_armed_to_disarmed_or_goal_reached_triggers_stop(self):
        self.assertEqual(ufm.classify_armed_transition(True, False, "disarmed"), "stop")
        self.assertEqual(ufm.classify_armed_transition(True, False, "goal_reached"), "stop")
        self.assertEqual(ufm.classify_armed_transition(None, False, "goal_reached"), "stop")

    def test_repeated_same_state_does_not_retrigger(self):
        self.assertIsNone(ufm.classify_armed_transition(True, True, "heartbeat"))
        self.assertIsNone(ufm.classify_armed_transition(True, True, "cast"))
        self.assertIsNone(ufm.classify_armed_transition(False, False, "heartbeat"))
        self.assertIsNone(ufm.classify_armed_transition(None, False, "heartbeat"))


if __name__ == "__main__":
    unittest.main()
