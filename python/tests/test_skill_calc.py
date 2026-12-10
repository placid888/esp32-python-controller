"""技能計算：讀條完成率、各情境建議順序、權重、移動中不放、一鍵套用／還原、效率報告的移動分類。"""

import math
import os
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import class_logic_presets as clp
import combat_efficiency as ce
import profile_store as store
import skill_calc as sc


class FormulaTest(unittest.TestCase):
    def test_completion_factor(self):
        self.assertAlmostEqual(sc.completion_factor('cast', 2.0, 0, 2.0), math.exp(-1), places=6)
        self.assertEqual(sc.completion_factor('instant', 0, 0, 2.0), 1.0)
        self.assertAlmostEqual(sc.completion_factor('channel', 0, 4.0, 2.0), 0.5 * (1 - math.exp(-2)), places=6)
        self.assertEqual(sc.completion_factor('cast', 2.5, 0, None), 1.0)        # 站樁：都放得完


class RecommendTest(unittest.TestCase):
    def test_spell_info_has_cast_types(self):
        info = clp.spell_info_table()
        self.assertEqual(info['133']['kind'], 'cast')          # 火球術
        self.assertEqual(info['15407']['kind'], 'channel')     # 精神鞭笞
        self.assertEqual(info['589']['kind'], 'instant')       # 暗言術：痛

    def test_mobile_keeps_casts_but_drops_very_long_ones(self):
        # 統一分區後火法的烈焰風暴移到 AoE 區，改用毀滅術士的混沌箭（讀條 3 秒）驗證
        r = sc.recommend('warlock', 'destruction', 'mobile', stand_s=2.0)
        out = [k for k in r['order'] if not r['rows'][k]['utility']]
        self.assertEqual(r['rows']['3']['name'], '混沌箭')
        self.assertEqual(out[-1], '3')                          # 混沌箭 讀條 3 秒 → 最後
        self.assertLess(out.index('4'), out.index('5'))         # 獻祭／燒盡維持順序（靠移動中不放切換）
        self.assertEqual(r['factors']['2'], 1.0)                # 焚燒不受影響
        self.assertTrue(any('混沌箭' in c for c in r['changes']))

    def test_stationary_and_elite_keep_order(self):
        for scen in ('stationary', 'elite'):
            r = sc.recommend('mage', 'fire', scen)
            self.assertEqual([k for k in r['order'] if not r['rows'][k]['utility']][:5], list('12345'))

    def test_quick_kill_moves_dots_back(self):
        r = sc.recommend('priest', 'shadow', 'quick')
        out = [k for k in r['order'] if not r['rows'][k]['utility']]
        self.assertGreater(out.index('4'), out.index('3'))      # 暗言術：痛 排到 暗言術：死 後面
        self.assertGreater(out.index('5'), out.index('2'))      # 吸血之觸 排到 暗言術：瘋 後面
        self.assertEqual(sc.recommend('rogue', 'outlaw', 'quick')['order'][:6], list('123456'))

    def test_weights_and_utility(self):
        rows = sc.key_table('mage', 'fire')
        self.assertEqual(rows['7']['weight'], 0.0)              # 法術反制：斷法不算輸出
        for r in rows.values():
            if not r['utility']:
                self.assertTrue(0.25 <= r['weight'] <= 4.0)
        rogue = sc.key_table('rogue', 'outlaw')
        self.assertGreater(rogue['5']['coef'], clp.spell_info_table()['2098']['coef'])   # 抹殺係數 × 星數

    def test_no_move_rules_follow_cast_types(self):
        rules = clp.build_slot_rules('mage', 'fire', 90, clp.default_knob_values('mage', 'fire', 90))
        self.assertTrue(rules[5].get('noMove'))                 # 火球術
        self.assertTrue(rules[2].get('noMove') and rules[2].get('requireGlow'))
        self.assertNotIn('noMove', rules.get(3, {}))            # 火焰衝擊瞬發
        off = clp.build_slot_rules('mage', 'fire', 90, {'no_cast_while_moving': False})
        self.assertFalse(any(r.get('noMove') for r in off.values()))
        self.assertNotIn('no_cast_while_moving', clp.default_knob_values('rogue', 'outlaw', 90))


class ApplyRestoreTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.cfg = self.tmp / 'config.json'
        shutil.copy(Path(sc.__file__).parent / 'config.example.json', self.cfg)
        data = store.read(self.cfg)
        p = data['profiles'][data['last_used']]
        p['selected_class'], p['selected_spec'] = 'mage', 'fire'
        store.write(self.cfg, data)
        self.app = mock.Mock(spec=['app_config_path', 'is_running'])
        self.app.app_config_path = str(self.cfg)
        self.app.is_running = False
        self.written = []
        patches = [mock.patch.object(clp, 'write_pending_lua_file', side_effect=lambda t: self.written.append(t) or self.tmp / 'p.lua'),
                   mock.patch('game_reload.request_game_reload', return_value=True)]
        for p in patches:
            p.start()
            self.addCleanup(p.stop)

    def test_apply_then_restore(self):
        before = store.active(self.cfg)
        out = sc.apply_plan(self.app, 'warlock', 'destruction', 90, 'mobile', 2.0)
        after = store.active(self.cfg)
        self.assertTrue(out['reload_asked'])
        self.assertEqual(after['skill_priority'][:6], [f'Skill_{k}' for k in out['normal']['order'][:6]])
        self.assertEqual(out['normal']['order'].index('3'), 5)      # 混沌箭排到輸出鍵最後（7~0 保命鍵前）
        self.assertEqual(after['boss_priority']['skill_priority'][:5], [f'Skill_{k}' for k in '12345'])
        self.assertTrue(after['class_logic']['warlock.destruction']['no_cast_while_moving'])
        rec = sc.last_record(self.cfg, 'warlock', 'destruction')
        self.assertEqual((rec['level'], rec['scenario']), (90, 'mobile'))
        self.assertIn('noMove = true', self.written[-1])
        sc.restore_last(self.app, 'warlock', 'destruction', 90)
        restored = store.active(self.cfg)
        self.assertEqual(restored['skill_priority'], before['skill_priority'])
        self.assertIsNone(sc.last_record(self.cfg, 'warlock', 'destruction'))
        self.assertEqual(len(self.written), 2)                  # 還原時遊戲端也重寫


class MovingWasteTest(unittest.TestCase):
    def test_moving_frames_classified(self):
        segs = [(0.0, 5.0, {'lit': [], 'moving': True}), (5.0, 10.0, {'lit': []})]
        out = ce._classify(segs, 0.0, 10.0)
        self.assertAlmostEqual(out['moving'], 5.0)
        self.assertAlmostEqual(out['dark'], 5.0)
        eff = {'gate_s': 10.0, 'waste_s': {'moving': 5.0}, 'spam': {}, 'utilization': 0.5}
        self.assertTrue(any('移動' in t for t in ce.suggestions(eff, {})))


if __name__ == '__main__':
    unittest.main()
