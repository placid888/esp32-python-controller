"""驗證全職業第二排（統一分區 S1~S0 / Shift+1~0）的規則、同步與決策插隊邏輯。"""
import copy
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

import class_logic_presets as clp  # noqa: E402
import decision  # noqa: E402
import eab_sync  # noqa: E402
import skill_model  # noqa: E402


class TacticalRow2Test(unittest.TestCase):
    def test_rogue_knob_default_false_and_starter_empty(self):
        d = clp.get_spec_logic('rogue', 'outlaw', 60)
        kmap = {k.key: k for k in d.knobs}
        self.assertIn('tactical_row2_enable', kmap)
        self.assertIs(kmap['tactical_row2_enable'].default, False)
        self.assertEqual(clp.tactical_row2_slots('rogue', 'outlaw', 4), [])

    def test_rogue_row2_rules_and_pending_lua(self):
        # 統一分區：S1 AoE 區（劍刃亂舞）、S7 控場（偷襲）、S8 機動／第二保命（暗影斗篷）；S6 盜賊沒有驅散
        rules = clp.build_slot_rules('rogue', 'outlaw', 60, {'tactical_row2_enable': True})
        self.assertEqual(rules[11], {'dotLockSec': 10})
        self.assertEqual(rules[17], {'targetMode': 'control', 'stealthOnly': True})
        self.assertEqual(rules[18], {'targetMode': 'self_dispel_magic', 'checkRange': False})
        self.assertNotIn(16, rules)

        slots = clp.build_spec_slots('rogue', 'outlaw', 60) + clp.row2_zone_slots('rogue', 'outlaw', 60)
        lua = clp.render_pending_bar_lua(
            'rogue', 'outlaw', 60, slots, rules, '盜賊・暴徒（Lv.60）', 'tok1',
            spec_wow_id=260, row2_enabled=True,
        )
        self.assertIn('row2Enabled = true,', lua)
        self.assertIn('[11] = { id = 13877, name = "劍刃亂舞" },', lua)
        self.assertIn('[17] = { id = 1833, name = "偷襲" },', lua)
        self.assertIn('targetMode = "control"', lua)
        self.assertIn('checkRange = false', lua)
        self.assertIn('targetMode = "self_dispel_magic"', lua)
        self.assertIn('macroName = "戰鬥換怪"', lua)              # S9 巨集區

    def test_all_13_classes_have_row2_tactical_presets(self):
        for cid in (
            'rogue', 'hunter', 'mage', 'priest', 'paladin', 'warrior',
            'monk', 'death_knight', 'shaman', 'warlock', 'druid',
            'demon_hunter', 'evoker',
        ):
            items = clp.tactical_row2_slots(cid, '', 60)
            self.assertGreaterEqual(len(items), 1, f'{cid} should have at least 1 tactical row2 slot')
            for item in items:
                self.assertIn(item['key'], tuple(f'S{k}' for k in '1234567890'))
                self.assertIn(item['slot'], range(11, 21))

    def test_decision_engine_row2_preempts_row1_and_uses_shift_keys(self):
        eng = decision.DecisionEngine(clock=lambda: 100.0, randint=lambda a, b: a)
        nodes = {
            'Node_Target': {'enabled': True},
            'Node_Combat': {'enabled': True},
            'Skill_1': {'enabled': True},
            'Skill_S1': {'enabled': True},
            'Skill_S2': {'enabled': True},
        }
        eng.observe(
            {'Node_Target': True, 'Node_Combat': True, 'Skill_1': True, 'Skill_S1': True, 'Skill_S2': False},
            nodes,
        )
        # S1 是 AoE 區：單體（優先順序裡沒有它）時不搶按，照第一排輸出
        self.assertEqual(eng.chosen_skill, 'Skill_1')
        # 群怪模式把 S1 放進優先順序時才按
        eng.observe(
            {'Node_Target': True, 'Node_Combat': True, 'Skill_1': True, 'Skill_S1': True, 'Skill_S2': False},
            nodes, skill_priority=('Skill_S1',) + skill_model.SKILL_PRIORITY,
        )
        self.assertEqual(eng.chosen_skill, 'Skill_S1')
        # 驅散／控場／機動等第二排格子（S6~S8）亮燈時照舊插隊在第一排之前
        eng2 = decision.DecisionEngine(clock=lambda: 100.0, randint=lambda a, b: a)
        nodes2 = {**nodes, 'Skill_S7': {'enabled': True}}
        eng2.observe({'Node_Target': True, 'Node_Combat': True, 'Skill_1': True, 'Skill_S7': True}, nodes2)
        self.assertEqual(eng2.chosen_skill, 'Skill_S7')
        self.assertEqual(len(skill_model.TACTICAL_SKILL_SLOTS), 10)
        self.assertEqual(len(skill_model.ALL_SKILL_SLOTS), 20)
        self.assertEqual(skill_model.skill_command('Skill_S1'), {'action': 'tap', 'key': 'shift+1'})
        self.assertEqual(skill_model.skill_command('Skill_S0'), {'action': 'tap', 'key': 'shift+0'})

        # 第二行未亮燈時，恢復正常第一行輸出
        eng.observe(
            {'Node_Target': True, 'Node_Combat': True, 'Skill_1': True, 'Skill_S1': False, 'Skill_S2': False},
            nodes,
        )
        self.assertEqual(eng.chosen_skill, 'Skill_1')

    def test_eab_sync_effective_rules_includes_row2_slots(self):
        ab = {
            'specRules': {
                260: {
                    1: {'dotLockSec': 10},
                    11: {'targetMode': 'control', 'stealthOnly': True},
                    12: {'targetMode': 'control', 'secMin': 4, 'stunGapSec': 3},
                    20: {'targetMode': 'group_ot'},
                }
            }
        }
        rules = eab_sync.effective_slot_rules(ab, 260)
        self.assertIn(1, rules)
        self.assertIn(11, rules)
        self.assertIn(12, rules)
        self.assertIn(20, rules)

    def test_warlock_multi_cc_modes_and_auto_macro_lua(self):
        d = clp.get_spec_logic('warlock', 'affliction', 60)
        kmap = {k.key: k for k in d.knobs}
        self.assertIn('multi_cc_mode', kmap)
        self.assertEqual(kmap['multi_cc_mode'].kind, 'choice')
        self.assertEqual(kmap['multi_cc_mode'].default, 'off')

        # 關閉時不產出 S7（控場區）魅惑規則
        rules_off = clp.build_slot_rules('warlock', 'affliction', 60, {'multi_cc_mode': 'off'})
        self.assertNotIn(17, rules_off)

        # 做法 A / B / 二合一都能產出正確規則與多行巨集
        for mode, expect_tm, expect_snippet in (
            ('focus', 'multi_cc_focus', '/cast [@focus,exists,harm,nodead] 魅惑'),
            ('auto_tab', 'multi_cc_auto', '/targetlasttarget'),
            ('hybrid', 'multi_cc_auto', '/stopmacro [@focus,exists,harm,nodead]'),
        ):
            rules = clp.build_slot_rules('warlock', 'affliction', 60, {'multi_cc_mode': mode})
            self.assertEqual(rules[17]['targetMode'], expect_tm)
            self.assertEqual(rules[17]['dotLockSec'], 20)
            self.assertIs(rules[17]['checkRange'], False)
            mcc = clp.warlock_multi_cc_slot(mode)
            self.assertIsNotNone(mcc)
            lua = clp.render_pending_bar_lua(
                'warlock', 'affliction', 60, [mcc], rules, '術士', 'tok2',
                spec_wow_id=265, row2_enabled=True,
            )
            self.assertIn('macroName = "EAB_魅惑"', lua)
            self.assertIn(expect_snippet, lua)
            self.assertIn('\\n', lua)

    def test_detector_end_to_end_scans_row2_and_dispatches_shift_key(self):
        import detector
        from combat_recorder import CombatRecorder

        class FakeVision:
            def __init__(self, pixels):
                self._pixels = pixels
            def get_region_rgb(self, x, y, size=1):
                return [self._pixels.get((x, y), (0, 0, 0))] * (size * size)
            def close(self):
                pass

        sent = []
        def fake_sender(cmd, **kwargs):
            sent.append(cmd)
            return True

        base_node = {
            'x': 24, 'y': 194, 'enabled': False, 'mode': 'color',
            'r': 0, 'g': 255, 'b': 0, 'tolerance': 25, 'threshold': 175,
            'sample_mode': 'single_pixel', 'min_delay': 25, 'max_delay': 25,
            'post_dispatch_cooldown_ms': 400,
        }
        nodes = {
            'Node_Target': {**base_node, 'x': 80, 'y': 166, 'enabled': True, 'r': 255, 'g': 255, 'b': 255},
            'Node_Combat': {**base_node, 'x': 24, 'y': 166, 'enabled': True, 'r': 255, 'g': 0, 'b': 0},
            'Node_Mark': {**base_node, 'x': 52, 'y': 166, 'enabled': False},
        }
        for i, ch in enumerate('1234567890'):
            nodes[f'Skill_{ch}'] = {**base_node, 'x': 24 + i * 28, 'y': 194, 'enabled': (ch == '1'), 'command': skill_model.skill_command(f'Skill_{ch}')}
        nodes['Skill_S7'] = {**base_node, 'x': 192, 'y': 220, 'enabled': True, 'command': skill_model.skill_command('Skill_S7')}

        now = [100.0]
        vision = FakeVision({
            (80, 166): (255, 255, 255),  # Node_Target
            (24, 166): (255, 0, 0),      # Node_Combat
            (24, 194): (0, 255, 0),      # Skill_1 lit
            (192, 220): (0, 255, 0),     # Skill_S7（控場區）lit -> must preempt Skill_1!
        })
        det = detector.DetectorWorker(
            nodes, fake_sender, lambda: vision,
            clock=lambda: now[0],
            heartbeat_guard={'enabled': False},
        )
        det.started = now[0]
        det.step(vision)
        now[0] += 0.05
        det.step(vision)
        self.assertEqual(sent, [{'action': 'tap', 'key': 'shift+7'}])
        self.assertEqual(det.performance()['enabled_skill_count'], 2)

    def test_profile_store_accepts_and_persists_row2_nodes(self):
        import tempfile
        import profile_store as store

        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / 'config.json'
            doc = {'last_used': 'Default', 'profiles': {'Default': {'nodes': store.default_nodes()}}}
            store.write(cfg, doc)

            active = store.active(cfg)
            nodes = copy.deepcopy(active['nodes'])
            nodes['Skill_S1'] = {
                'x': 24, 'y': 220, 'enabled': True, 'mode': 'color',
                'r': 0, 'g': 255, 'b': 0, 'tolerance': 25, 'threshold': 175,
                'sample_mode': '3x3', 'min_delay': 25, 'max_delay': 60,
                'post_dispatch_cooldown_ms': 400, 'coordinate_mode': 'desktop_absolute',
                'command': skill_model.skill_command('Skill_S1'),
            }
            store.update_active(cfg, {'nodes': nodes})
            reloaded = store.active(cfg)
            self.assertIn('Skill_S1', reloaded['nodes'])
            self.assertTrue(reloaded['nodes']['Skill_S1']['enabled'])
            self.assertEqual(reloaded['nodes']['Skill_S1']['command'], {'action': 'tap', 'key': 'shift+1'})

    def test_log_rotate_rotates_oversized_file(self):
        import tempfile
        from log_rotate import rotate_log_if_needed

        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / 'runtime.jsonl'
            log.write_text('x' * 200, encoding='utf-8')
            self.assertFalse(rotate_log_if_needed(log, max_bytes=500))
            self.assertTrue(rotate_log_if_needed(log, max_bytes=100))
            self.assertFalse(log.exists())
            bak = Path(tmp) / 'runtime.jsonl.1'
            self.assertTrue(bak.is_file())
            self.assertEqual(bak.stat().st_size, 200)

    def test_lcd_settings_history_and_dps_summary_udp(self):
        import lcd_settings
        cfg = lcd_settings.validate({})
        self.assertTrue(cfg['key_history'])
        self.assertTrue(cfg['keep_combat'])
        self.assertTrue(cfg['key_blink'])
        self.assertTrue(cfg['show_dps'])
        udp = lcd_settings.to_udp_command(cfg)
        self.assertTrue(udp['key_history'])
        self.assertTrue(udp['keep_combat'])
        self.assertTrue(udp['key_blink'])
        self.assertTrue(udp['show_dps'])

        cmd = lcd_settings.combat_summary_udp_command({'total': 18420, 'dps': 1250.4})
        self.assertEqual(cmd['action'], 'combat_summary')
        self.assertEqual(cmd['text'], 'DPS:1.3K TOT:18.4K')

        # 4 格全螢幕自訂結算測試：各選一項、僅選一項、全關、舊版相容
        c_custom = lcd_settings.validate({
            'dps_slot_1': 'in_dodge',
            'dps_slot_2': 'crit_pct',
            'dps_slot_3': 'in_parry',
            'dps_slot_4': 'interrupts',
            'summary_duration_s': 8,
            'summary_delay_s': 2,
        })
        self.assertTrue(c_custom['show_dps'])
        self.assertEqual(c_custom['summary_duration_s'], 8)
        self.assertEqual(c_custom['summary_delay_s'], 2)
        cmd_custom = lcd_settings.combat_summary_udp_command(
            {'total': 5000, 'dps': 500},
            lcd_cfg=c_custom,
            combatlog={'crit_pct': 42.5, 'in_avoid': {'dodge': 3, 'parry': 2}, 'interrupts_done': 1},
        )
        self.assertEqual(cmd_custom['text'], 'DOD:3 CRT:42%')
        self.assertEqual(cmd_custom['lines'], ['DOD:3', 'CRT:42%', 'PAR:2', 'INT:1'])
        self.assertTrue(cmd_custom['fullscreen'])
        self.assertEqual(cmd_custom['duration_ms'], 8000)

        c_one = lcd_settings.validate({
            'dps_slot_1': 'interrupts', 'dps_slot_2': 'none', 'dps_slot_3': 'none', 'dps_slot_4': 'none',
        })
        cmd_one = lcd_settings.combat_summary_udp_command(
            {'total': 5000, 'dps': 500},
            lcd_cfg=c_one,
            combatlog={'interrupts_done': 4},
        )
        self.assertEqual(cmd_one['text'], 'INT:4')
        self.assertEqual(cmd_one['lines'], ['INT:4'])

        c_off = lcd_settings.validate({
            'dps_slot_1': 'none', 'dps_slot_2': 'none', 'dps_slot_3': 'none', 'dps_slot_4': 'none',
        })
        self.assertFalse(c_off['show_dps'])
        self.assertEqual(lcd_settings.combat_summary_udp_command({'total': 5000, 'dps': 500}, lcd_cfg=c_off)['text'], '')
        self.assertEqual(lcd_settings.combat_summary_udp_command({'total': 5000, 'dps': 500}, lcd_cfg=c_off)['lines'], [])

        c_legacy_off = lcd_settings.validate({'show_dps': False})
        self.assertEqual(c_legacy_off['dps_slot_1'], 'none')
        self.assertEqual(c_legacy_off['dps_slot_4'], 'none')
        self.assertFalse(c_legacy_off['show_dps'])

        # 中文點陣圖結算生成測試
        import lcd_identity
        zh_items = lcd_settings.format_combat_summary_zh_lines(
            {'total': 18420, 'dps': 1250.4},
            lcd_cfg=c_custom,
            combatlog={'crit_pct': 42.5, 'in_avoid': {'dodge': 3, 'parry': 2}, 'interrupts_done': 1},
        )
        self.assertEqual([t for t, _ in zh_items], ['閃躲 3', '爆擊 42%', '招架 2', '斷法 1'])
        bmps = lcd_identity.combat_summary_bitmap_commands(zh_items)
        self.assertEqual([b['slot'] for b in bmps], ['sum_hdr', 'sum_0', 'sum_1', 'sum_2', 'sum_3'])
        self.assertTrue(all(b['action'] == 'lcd_bitmap' and b['w'] > 0 for b in bmps))

        # 第 2 頁技能名稱＋次數測試
        cl_spells = {
            'spells_done': [
                {'name': '普通攻擊', 'damage': 1200, 'hits': 4, 'crits': 0},
                {'name': '邪惡攻擊', 'damage': 4200, 'hits': 6, 'crits': 2},
                {'name': '剔骨', 'damage': 5400, 'hits': 2, 'crits': 1},
            ]
        }
        zh_skills = lcd_settings.format_skill_summary_zh_lines(cl_spells, lcd_cfg=c_custom)
        self.assertEqual([t for t, _ in zh_skills], ['邪惡攻 ×6 4.2K', '剔骨 ×2 5.4K'])
        zh_cnt = lcd_settings.format_skill_summary_zh_lines(cl_spells, lcd_cfg={'skill_summary_mode': 'count'})
        self.assertEqual([t for t, _ in zh_cnt], ['邪惡攻擊 ×6', '剔骨 ×2'])
        zh_dmg = lcd_settings.format_skill_summary_zh_lines(cl_spells, lcd_cfg={'skill_summary_mode': 'dmg'})
        self.assertEqual([t for t, _ in zh_dmg], ['邪惡攻擊 4.2K', '剔骨 5.4K'])
        self.assertEqual(lcd_settings.format_skill_summary_zh_lines(cl_spells, lcd_cfg={'skill_summary_mode': 'off'}), [])
        sk_cmd = lcd_settings.skill_summary_udp_command(cl_spells, lcd_cfg=c_custom)
        self.assertTrue(sk_cmd['fullscreen'])
        self.assertEqual(sk_cmd['lines'], ['S1:6', 'S2:2'])

        # damage_strip spells 備援（WoWCombatLog 尚未 flush 時仍可顯示第 2 頁）
        dmg_fb = {'spells': [{'id': 1752, 'amount': 160}, {'id': 6603, 'amount': 132}, {'id': 196819, 'amount': 79}]}
        zh_fb = lcd_settings.format_skill_summary_zh_lines(None, lcd_cfg=c_custom, summary=dmg_fb, class_id='rogue')
        self.assertEqual([t for t, _ in zh_fb], ['邪惡攻擊 160', '剔骨 79'])
        fb_cmd = lcd_settings.skill_summary_udp_command(None, lcd_cfg=c_custom, summary=dmg_fb, class_id='rogue')
        self.assertEqual(fb_cmd['lines'], ['S1:160', 'S2:79'])


if __name__ == '__main__':
    unittest.main()
