"""送出後防連發鎖定：未設定時預設 400ms，明確設定（含 0）時照設定。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from decision import DEFAULT_POST_DISPATCH_COOLDOWN_MS, DecisionEngine  # noqa: E402
from skill_model import SKILL_PRIORITY  # noqa: E402


class Clock:
    def __init__(self):
        self.t = 100.0

    def __call__(self):
        return self.t


def make_nodes(**skill_extra):
    nodes = {'Node_Target': {'enabled': True}, 'Node_Combat': {'enabled': True}}
    for name in SKILL_PRIORITY:
        nodes[name] = {'enabled': name == 'Skill_1', 'min_delay': 1, 'max_delay': 1, **skill_extra}
    return nodes


def dispatch_times(nodes, seconds=1.0, step=0.005):
    """色塊一直亮著，記錄 Skill_1 在 seconds 秒內被送出的時間點。"""
    clock = Clock()
    engine = DecisionEngine(clock=clock, randint=lambda a, b: a)
    conditions = {'Node_Target': True, 'Node_Combat': True, 'Skill_1': True}
    start = clock.t
    sent = []
    while clock.t - start < seconds:
        engine.observe(conditions, nodes)
        for ev in engine.poll():
            sent.append(round(clock.t - start, 3))
            engine.complete_dispatch(ev['node'])
        clock.t += step
    return sent


class LockoutTest(unittest.TestCase):
    def test_default_is_400ms(self):
        self.assertEqual(DEFAULT_POST_DISPATCH_COOLDOWN_MS, 400)
        sent = dispatch_times(make_nodes())
        self.assertGreaterEqual(len(sent), 2)
        gaps = [b - a for a, b in zip(sent, sent[1:])]
        self.assertTrue(all(g >= 0.4 for g in gaps), gaps)

    def test_explicit_zero_keeps_old_behaviour(self):
        sent = dispatch_times(make_nodes(post_dispatch_cooldown_ms=0))
        self.assertGreater(len(sent), 50)

    def test_explicit_value_wins(self):
        sent = dispatch_times(make_nodes(post_dispatch_cooldown_ms=200))
        gaps = [b - a for a, b in zip(sent, sent[1:])]
        self.assertTrue(all(0.2 <= g < 0.4 for g in gaps), gaps)


if __name__ == '__main__':
    unittest.main()
