"""插件心跳閘門：心跳不閃時，偵測器一個鍵都不能送。

用真實的 DetectorWorker 與模擬畫面測試：所有技能綠燈一直亮著，
只要有任何一個鍵漏送出去，都會被記錄下來。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import heartbeat_guard  # noqa: E402
from detector import DetectorWorker  # noqa: E402
from profile_store import default_nodes  # noqa: E402

WHITE, ORANGE, GREEN, RED, BLACK = (255, 255, 255), (255, 128, 0), (0, 255, 0), (255, 0, 0), (0, 0, 0)
HB = (heartbeat_guard.DEFAULT_HEARTBEAT_GUARD['x'], heartbeat_guard.DEFAULT_HEARTBEAT_GUARD['y'])


class Clock:
    def __init__(self):
        self.t = 50.0

    def __call__(self):
        return self.t


class Screen:
    """依座標回傳顏色；心跳色塊的顏色由 heartbeat_mode 決定。"""

    def __init__(self, clock, nodes):
        self.clock = clock
        self.heartbeat_mode = 'blink'  # blink / white / missing
        self.pos = {(n['x'], n['y']): name for name, n in nodes.items()}

    def color_at(self, x, y):
        if (x, y) == HB:
            if self.heartbeat_mode == 'blink':
                return WHITE if int(self.clock.t / 0.05) % 2 == 0 else ORANGE
            if self.heartbeat_mode == 'white':
                return WHITE
            return BLACK
        name = self.pos.get((x, y))
        if name == 'Node_Target':
            return WHITE
        if name == 'Node_Combat':
            return RED
        if name and name.startswith('Skill_'):
            return GREEN
        return BLACK

    def get_region_rgb(self, x, y, size=1):
        return [self.color_at(x, y)] * (size * size)


def make_worker(heartbeat_cfg=None):
    clock = Clock()
    nodes = default_nodes()
    for name, n in nodes.items():
        if name.startswith('Skill_'):
            n['enabled'] = name == 'Skill_1'
            n['min_delay'] = n['max_delay'] = 1
    nodes['Node_Mark']['enabled'] = False
    sent, events = [], []
    screen = Screen(clock, nodes)

    def sender(cmd, source_node=None, schedule=None):
        sent.append((round(clock.t, 3), cmd.get('action'), cmd.get('key'), source_node))
        return 1

    worker = DetectorWorker(nodes, sender, lambda: screen, clock=clock, heartbeat_guard=heartbeat_cfg)

    def run(seconds, step=0.01):
        end = clock.t + seconds
        while clock.t < end:
            worker.step(screen)
            while not worker.events.empty():
                ev = worker.events.get_nowait()
                if ev['event'].startswith('HEARTBEAT'):
                    events.append((round(clock.t, 3), ev['event'], ev))
            clock.t += step

    return worker, screen, sent, events, run


def taps(sent):
    return [s for s in sent if s[1] == 'tap']


class HeartbeatGateTest(unittest.TestCase):
    def test_blinking_heartbeat_allows_keys(self):
        _, _, sent, events, run = make_worker()
        run(2.0)
        self.assertGreater(len(taps(sent)), 2)
        self.assertEqual([e[1] for e in events], ['HEARTBEAT_OK'])

    def test_no_heartbeat_block_sends_nothing(self):
        _, screen, sent, events, run = make_worker()
        screen.heartbeat_mode = 'missing'
        run(3.0)
        self.assertEqual(sent, [])  # 連 release_all 都不送：從來沒正常過，沒有按住的鍵
        self.assertEqual([e[1] for e in events], ['HEARTBEAT_LOST'])  # 只通知一次

    def test_white_alone_is_not_enough(self):
        """目標色塊也是白色：心跳停在白色不能算正常。"""
        _, screen, sent, events, run = make_worker()
        screen.heartbeat_mode = 'white'
        run(2.0)
        self.assertEqual(taps(sent), [])

    def test_stops_within_timeout_and_recovers(self):
        _, screen, sent, events, run = make_worker()
        run(1.0)
        before = len(taps(sent))
        self.assertGreater(before, 0)
        screen.heartbeat_mode = 'white'  # 插件卡住：心跳停在最後的顏色
        stop_at = screen.clock.t
        run(2.0)
        timeout_s = heartbeat_guard.DEFAULT_HEARTBEAT_GUARD['timeout_ms'] / 1000.0
        late = [s for s in taps(sent) if s[0] > stop_at + timeout_s + 0.02]
        self.assertEqual(late, [], f'心跳停止 {int(timeout_s * 1000)}ms 後仍有送鍵')
        releases = [s for s in sent if s[1] == 'release_all']
        self.assertEqual(len(releases), 1)
        self.assertEqual(releases[0][3], 'Heartbeat_Guard')
        screen.heartbeat_mode = 'blink'
        run(1.0)
        self.assertGreater(len(taps(sent)), before)
        names = [e[1] for e in events]
        self.assertEqual(names, ['HEARTBEAT_OK', 'HEARTBEAT_LOST', 'HEARTBEAT_OK'])
        self.assertTrue(events[-1][2]['recovered'])

    def test_disabled_keeps_old_behaviour(self):
        _, screen, sent, events, run = make_worker({'enabled': False})
        screen.heartbeat_mode = 'missing'
        run(2.0)
        self.assertGreater(len(taps(sent)), 2)
        self.assertEqual(events, [])

    def test_validate_rejects_bad_config(self):
        for bad in ({'enabled': 'yes'}, {'timeout_ms': 50}, {'x': 1.5}, {'colour': 1}, []):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    heartbeat_guard.validate(bad)


if __name__ == '__main__':
    unittest.main()
