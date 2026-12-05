"""條件式插隊（鋒銳射擊雙優先）。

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

import priority_boost  # noqa: E402
import profile_store  # noqa: E402
from detector import DetectorWorker  # noqa: E402
from profile_store import default_nodes  # noqa: E402
from skill_model import BARBED_SHOT_PRESETS, SKILL_PRIORITY  # noqa: E402

GREEN, CYAN, WHITE, RED, BLACK = (0, 255, 0), (0, 255, 255), (255, 255, 255), (255, 0, 0), (0, 0, 0)
PRESET = BARBED_SHOT_PRESETS['dual_priority']


def barbed_rule(**extra):
    return priority_boost.validate_rule({**PRESET['boost'], 'skill': 'Skill_3', **extra})


class ApplyTest(unittest.TestCase):
    PRIORITY = list(SKILL_PRIORITY)

    def test_no_boost_keeps_order(self):
        order, conds, applied = priority_boost.apply(self.PRIORITY, {'Skill_3': True, 'Boost_0': False}, [barbed_rule()])
        self.assertEqual(order, self.PRIORITY)
        self.assertEqual(applied, [])

    def test_boost_moves_skill_to_front(self):
        order, _, applied = priority_boost.apply(self.PRIORITY, {'Skill_3': True, 'Boost_0': True}, [barbed_rule()])
        self.assertEqual(order[0], 'Skill_3')
        self.assertEqual(sorted(order), sorted(self.PRIORITY))
        self.assertEqual(applied, [(0, 'Skill_3')])

    def test_requires_base_light(self):
        """青色亮但技能本身不能放（冷卻、沒射程）→ 不插隊。"""
        order, conds, applied = priority_boost.apply(self.PRIORITY, {'Skill_3': False, 'Boost_0': True}, [barbed_rule()])
        self.assertEqual(order, self.PRIORITY)
        self.assertFalse(conds['Skill_3'])

    def test_without_require_base_boost_alone_is_enough(self):
        order, conds, _ = priority_boost.apply(self.PRIORITY, {'Skill_3': False, 'Boost_0': True}, [barbed_rule(require_base=False)])
        self.assertEqual(order[0], 'Skill_3')
        self.assertTrue(conds['Skill_3'])

    def test_before_target(self):
        order, _, _ = priority_boost.apply(['Skill_1', 'Skill_2', 'Skill_3'], {'Skill_3': True, 'Boost_0': True}, [barbed_rule(before='Skill_2')])
        self.assertEqual(order, ['Skill_1', 'Skill_3', 'Skill_2'])

    def test_does_not_add_skill_missing_from_aoe_whitelist(self):
        order, _, applied = priority_boost.apply(['Skill_5', 'Skill_6'], {'Skill_3': True, 'Boost_0': True}, [barbed_rule()])
        self.assertEqual(order, ['Skill_5', 'Skill_6'])
        self.assertEqual(applied, [])

    def test_inputs_not_modified(self):
        pr, conds = list(self.PRIORITY), {'Skill_3': True, 'Boost_0': True}
        priority_boost.apply(pr, conds, [barbed_rule()])
        self.assertEqual(pr, list(self.PRIORITY))
        self.assertEqual(conds, {'Skill_3': True, 'Boost_0': True})

    def test_validate(self):
        self.assertEqual(priority_boost.validate(None), [])
        for bad in ({'skill': 'Skill_X'}, {'before': 'Skill_3'}, {'r': 300}, {'unknown': 1}, {'match_ratio': 0}):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    priority_boost.validate([{**PRESET['boost'], 'skill': 'Skill_3', **bad}])
        with self.assertRaises(ValueError):
            priority_boost.validate([PRESET['boost']] * (priority_boost.MAX_RULES + 1))


class DetectorIntegrationTest(unittest.TestCase):
    """真實 DetectorWorker：擊殺命令 (1) 與鋒銳射擊 (3) 綠燈都亮，看誰先送出。"""

    def run_detector(self, cyan_lit, barbed_green=True):
        clock = type('C', (), {'t': 10.0, '__call__': lambda self: self.t})()
        nodes = default_nodes()
        for name, n in nodes.items():
            if name.startswith('Skill_'):
                n['enabled'] = name in ('Skill_1', 'Skill_3')
                n['min_delay'] = n['max_delay'] = 1
        nodes['Node_Mark']['enabled'] = False
        nodes['Skill_3'].update(PRESET['patch'])
        rule = barbed_rule()
        colors = {(nodes['Node_Target']['x'], nodes['Node_Target']['y']): WHITE,
                  (nodes['Node_Combat']['x'], nodes['Node_Combat']['y']): RED,
                  (nodes['Skill_1']['x'], nodes['Skill_1']['y']): GREEN,
                  (nodes['Skill_3']['x'], nodes['Skill_3']['y']): GREEN if barbed_green else BLACK,
                  (rule['x'], rule['y']): CYAN if cyan_lit else BLACK}

        class Screen:
            def get_region_rgb(self, x, y, size=1):
                return [colors.get((x, y), BLACK)] * (size * size)

        sent = []
        worker = DetectorWorker(nodes, lambda cmd, **_: sent.append(cmd['key']) or 1, Screen, clock=clock,
                                heartbeat_guard={'enabled': False}, priority_boosts=[rule])
        screen = Screen()
        for _ in range(20):
            worker.step(screen)
            clock.t += 0.01
            if sent:
                break
        return sent[0] if sent else None

    def test_two_charges_barbed_first(self):
        self.assertEqual(self.run_detector(cyan_lit=True), '3')

    def test_one_charge_kill_command_first(self):
        self.assertEqual(self.run_detector(cyan_lit=False), '1')

    def test_two_charges_but_not_castable(self):
        self.assertEqual(self.run_detector(cyan_lit=True, barbed_green=False), '1')


class StorageTest(unittest.TestCase):
    def test_save_and_reload_per_spec(self):
        src = Path(HERE) / 'config.json'
        if not src.exists():
            self.skipTest('沒有 config.json')
        tmp = Path(tempfile.mkdtemp()) / 'config.json'
        shutil.copy(src, tmp)
        rule = barbed_rule()
        profile_store.update_active(tmp, {'priority_boosts': [rule]})
        self.assertEqual(profile_store.active(tmp)['priority_boosts'], [rule])
        # 存在專精層級：寫入磁碟的是 classes.<職業>.specs.<專精>.priority_boosts
        disk = json.loads(tmp.read_text(encoding='utf-8'))
        name = disk['last_used']
        p = disk['profiles'][name]
        self.assertEqual(p['classes'][p['selected_class']]['specs'][p['selected_spec']]['priority_boosts'], [rule])
        shutil.rmtree(tmp.parent)


if __name__ == '__main__':
    unittest.main()
