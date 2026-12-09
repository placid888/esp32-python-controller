"""一鍵場景模式切換（scene_modes.py）單元測試。"""
import unittest

import scene_modes


class SceneModesTest(unittest.TestCase):
    def test_solo_respects_rogue_manual_first_hit(self):
        rogue_p = {'selected_class': 'rogue', 'combat_mode': 'auto_engage'}
        out_r = scene_modes.apply_scene_to_profile_dict(rogue_p, 'solo')
        self.assertEqual(out_r['combat_mode'], 'manual_first_hit')
        self.assertTrue(out_r['reflex_guard']['lowhp_enabled'])
        self.assertTrue(out_r['reflex_guard']['interrupt_enabled'])
        self.assertEqual(out_r['aoe_mode']['ooc_exit_delay_ms'], 8000)

        hunter_p = {'selected_class': 'hunter', 'combat_mode': 'manual_first_hit'}
        out_h = scene_modes.apply_scene_to_profile_dict(hunter_p, 'solo')
        self.assertEqual(out_h['combat_mode'], 'auto')

    def test_dungeon_forces_manual_first_hit_and_10s_ooc(self):
        p = {'selected_class': 'hunter', 'combat_mode': 'auto'}
        out = scene_modes.apply_scene_to_profile_dict(p, 'dungeon')
        self.assertEqual(out['combat_mode'], 'manual_first_hit')
        self.assertTrue(out['reflex_guard']['lowhp_enabled'])
        self.assertTrue(out['reflex_guard']['interrupt_enabled'])
        self.assertEqual(out['aoe_mode']['ooc_exit_delay_ms'], 10000)

    def test_dummy_disables_reflex_and_enables_auto_engage(self):
        p = {'selected_class': 'rogue', 'combat_mode': 'manual_first_hit'}
        out = scene_modes.apply_scene_to_profile_dict(p, 'dummy')
        self.assertEqual(out['combat_mode'], 'auto')
        self.assertFalse(out['reflex_guard']['lowhp_enabled'])
        self.assertFalse(out['reflex_guard']['interrupt_enabled'])

    def test_invalid_scene_raises(self):
        with self.assertRaises(ValueError):
            scene_modes.get_scene('unknown_mode')

    def test_combat_logic_presets_quick_boss_mobile(self):
        mage_p = {'selected_class': 'mage', 'selected_spec': 'frost', 'combat_mode': 'auto'}
        q = scene_modes.compute_logic_patch(mage_p, 'quick', level=80)
        b = scene_modes.compute_logic_patch(mage_p, 'boss', level=80)
        m = scene_modes.compute_logic_patch(mage_p, 'mobile', level=80)
        self.assertEqual(q['active_logic_preset'], 'quick')
        self.assertEqual(b['active_logic_preset'], 'boss')
        self.assertEqual(b['combat_mode'], 'manual_first_hit')
        self.assertEqual(b['aoe_mode']['ooc_exit_delay_ms'], 10000)
        self.assertEqual(m['active_logic_preset'], 'mobile')
        self.assertEqual(len(m['skill_priority']), 10)

        # 新手 Lv.4 盜賊安全降級：保留順位與手動第一下，不報錯
        rogue4 = {'selected_class': 'rogue', 'selected_spec': 'outlaw'}
        r4 = scene_modes.compute_logic_patch(rogue4, 'quick', level=4)
        self.assertEqual(r4['combat_mode'], 'manual_first_hit')
        self.assertEqual(len(r4['skill_priority']), 10)


if __name__ == '__main__':
    unittest.main()
