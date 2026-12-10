"""職業循環邏輯（class_logic_presets）：規則以技能名稱綁定、套到正確的鍵、快捷列檔帶技能 ID 與專精 ID。"""

import unittest
from unittest import mock

import class_logic_presets as clp
import class_registry as cr
import wow_spellbook as wsb


def _all_specs():
    for cid, cdef in cr.CLASSES.items():
        for sdef in cdef.specs:
            yield cid, sdef.id


class TemplateBindingTest(unittest.TestCase):
    def test_every_template_and_utility_key_resolves_at_lv90(self):
        for cid, sid in _all_specs():
            defn = clp.get_spec_logic(cid, sid, 90)
            keymap = clp.slot_key_map(cid, sid, 90)
            for token in list(defn.slot_templates) + list(defn.utility_keys):
                with self.subTest(cls=cid, spec=sid, token=token):
                    self.assertIsNotNone(clp.resolve_slot(token, keymap))

    def _rule_for(self, cid, sid, name, level=90):
        key = clp.slot_key_map(cid, sid, level)[name]
        rule = dict(clp.build_slot_rules(cid, sid, level).get(clp.zone_slot_number(key), {}))
        rule.pop('noMove', None)        # 讀條技的「移動中不放」另有測試（test_skill_calc）
        return rule

    def test_resource_thresholds_sit_on_spenders(self):
        """修正前門檻掛在產資源的技能上（例如焚燒要碎片、心靈震爆要狂亂值）。"""
        cases = [
            ('priest', 'shadow', '暗言術：瘋', {'pwrMin': 50}),
            ('priest', 'shadow', '吸血之觸', {'dotLockSec': 16}),
            ('priest', 'shadow', '暗言術：痛', {'dotLockSec': 12}),
            ('priest', 'shadow', '心靈震爆', {}),
            ('druid', 'balance', '星湧術', {'pwrMin': 40}),
            ('druid', 'balance', '月火術', {'dotLockSec': 12}),
            ('druid', 'balance', '憤怒', {}),
            ('druid', 'restoration', '月火術', {'dotLockSec': 12}),
            ('druid', 'restoration', '癒合', {'enabled': False}),   # 不再被 DoT 鎖；治療鍵預設不參與單刷輸出
            ('druid', 'feral', '掃擊', {'dotLockSec': 12}),
            ('warlock', 'affliction', '腐蝕術', {'dotLockSec': 10}),
            ('warlock', 'affliction', '痛苦動盪', {'secMin': 2}),
            ('warlock', 'demonology', '古爾丹之手', {'secMin': 3}),
            ('warlock', 'demonology', '召喚恐懼潛獵犬', {'secMin': 2}),
            ('warlock', 'destruction', '混沌箭', {'secMin': 2}),
            ('warlock', 'destruction', '焚燒', {}),
            ('rogue', 'outlaw', '劍刃亂舞', {'dotLockSec': 10}),
            ('paladin', 'retribution', '聖殿騎士之裁決', {'secMin': 3}),
        ]
        for cid, sid, name, want in cases:
            with self.subTest(cls=cid, spec=sid, skill=name):
                self.assertEqual(self._rule_for(cid, sid, name), want)

    def test_rules_follow_skill_when_keys_move(self):
        """使用者自訂技能書把暗言術：瘋換到鍵 6 時，門檻跟著技能走，不會留在原本的格子。"""
        real = wsb.get_spells

        def swapped(version, cid, sid, level, *a, **k):
            info = real(version, cid, sid, level, *a, **k)
            swap = {'2': '6', '6': '2'}
            info = dict(info)
            for part in ('all_levels', 'unlocked'):
                info[part] = [wsb.SpellEntry(e.unlock_level, swap.get(e.key, e.key), e.name, e.role, e.priority)
                              for e in info[part]]
            return info

        with mock.patch.object(clp.wow_spellbook, 'get_spells', swapped):
            rules = clp.build_slot_rules('priest', 'shadow', 90)
        self.assertEqual(rules.get(6), {'pwrMin': 50})
        self.assertNotIn('pwrMin', rules.get(2, {}))         # 門檻跟著技能走，不留在原本的鍵 2
        with mock.patch.object(clp.wow_spellbook, 'get_spells', swapped):
            text = clp.summary_text('mage', 'frost', 90)
        self.assertIn('鍵 5 冰霜長矛', text)            # 說明文字的鍵號也跟著技能走（暴風雪移到 AoE 區後依序排）

    def test_summary_key_numbers_match_current_layout(self):
        import re
        for cid, sid in _all_specs():
            keymap = clp.slot_key_map(cid, sid, 90)
            for key, name in re.findall(r'鍵 ([0-9]) ([^\s，、→／()（）。：；]+)', clp.summary_text(cid, sid, 90)):
                known = [n for n in keymap if name.startswith(n)]
                if known:
                    with self.subTest(cls=cid, spec=sid, skill=name):
                        self.assertEqual(keymap[max(known, key=len)], key)


class BarLayoutTest(unittest.TestCase):
    def test_slots_carry_spell_ids_and_all_levels(self):
        for cid, sid in _all_specs():
            with self.subTest(cls=cid, spec=sid):
                slots = clp.build_spec_slots(cid, sid, 90)
                # 統一分區：純群怪技能移到第二排 S1~S3，第一排 1~6 可能少一格
                keys = [s['key'] for s in slots]
                self.assertEqual(keys, sorted(keys, key=int))
                # 補師：7~0 已有的補血技能不在 1~6 重複放，所以第一排可能只剩輸出技
                healer = cr.spec_definition(cid, sid).role == 'healer'
                self.assertGreaterEqual(len(keys), 2 if healer else 5)
                names = [s['name'] for s in clp.build_spec_slots(cid, sid, 90, include_utility=True)]
                if healer:
                    self.assertFalse(set(n for n in names[:len(keys)]) & set(names[len(keys):]), names)
                self.assertTrue(set(keys) <= set('123456'))
                self.assertTrue(all(isinstance(s.get('id'), int) for s in slots), [s['name'] for s in slots if not s.get('id')])
        # 低等級也列出全部 6 格（還沒學會的由遊戲端跳過），原本只列已解鎖＋接下來 3 個
        self.assertEqual(len(clp.build_spec_slots('death_knight', 'frost', 10)), 6)

    def test_pending_lua_has_spec_id(self):
        slots = clp.build_spec_slots('priest', 'shadow', 90)
        rules = clp.build_slot_rules('priest', 'shadow', 90)
        lua = clp.render_pending_bar_lua('priest', 'shadow', 90, slots, rules, 't', 'tok',
                                         spec_wow_id=clp.spec_wow_id('priest', 'shadow'))
        self.assertIn('specID = 258,', lua)
        self.assertIn('[2] = { id = 335467, name = "暗言術：瘋" }', lua)
        self.assertEqual(clp.spec_wow_id('demon_hunter', 'devourer'), 1480)
        self.assertEqual(clp.spec_wow_id('rogue', 'no_such_spec'), 0)


if __name__ == '__main__':
    unittest.main()


class UtilityAndHealKeysTest(unittest.TestCase):
    def test_dps_utility_keys_disabled_burst_key_kept(self):
        rules = clp.build_slot_rules('warrior', 'arms', 90, clp.default_knob_values('warrior', 'arms', 90))
        self.assertEqual(rules[7], {'enabled': False})      # 斷法交給反射守護
        self.assertEqual(rules[9], {'enabled': False})      # 回血
        self.assertEqual(rules[10], {'enabled': False})     # 保命
        self.assertNotIn(8, rules)                          # 額外爆發照一般輸出
        slots = clp.build_spec_slots('warrior', 'arms', 90, include_utility=True)
        self.assertEqual([s['key'] for s in slots], list('1234567890'))
        self.assertTrue(all(isinstance(s.get('id'), int) for s in slots))

    def test_utility_bar_can_be_turned_off(self):
        rules = clp.build_slot_rules('warrior', 'arms', 90, {'include_utility_bar': False})
        self.assertFalse({7, 8, 9, 10} & set(rules))
        self.assertEqual(len(clp.build_spec_slots('warrior', 'arms', 90)), 6)

    def test_healer_heal_keys_excluded_from_solo_output(self):
        knobs = clp.default_knob_values('druid', 'restoration', 90)
        self.assertTrue(knobs['exclude_heal_keys'])
        rules = clp.build_slot_rules('druid', 'restoration', 90, knobs)
        # 統一分區：補師 1~4 輸出（月火術、憤怒），7~0 補血；7~0 已有的補血不在 1~6 重複放
        for slot in (3, 4, 5, 6):
            self.assertIn(rules.get(slot, {'enabled': False}), ({'enabled': False},), slot)
        for slot in (7, 8, 9, 10):
            self.assertEqual(rules[slot], {'enabled': False}, slot)
        self.assertEqual(rules[1], {'dotLockSec': 12})      # 月火術照常輸出
        self.assertNotEqual(rules.get(2, {}).get('enabled'), False)   # 憤怒照常輸出（讀條技會多一個移動中不放）
        rules_off = clp.build_slot_rules('druid', 'restoration', 90, {'exclude_heal_keys': False, 'include_utility_bar': False})
        self.assertNotIn(3, rules_off)

    def test_every_healer_spec_has_heal_keys_that_resolve(self):
        for cid, sid in _all_specs():
            if cr.spec_definition(cid, sid).role != 'healer':
                continue
            defn = clp.get_spec_logic(cid, sid, 90)
            keymap = clp.slot_key_map(cid, sid, 90)
            with self.subTest(cls=cid, spec=sid):
                self.assertTrue(defn.heal_keys)
                for name in defn.heal_keys:
                    self.assertIsNotNone(clp.resolve_slot(name, keymap), name)

    def test_shadow_word_death_execute_knob(self):
        self.assertEqual(clp.build_slot_rules('priest', 'shadow', 90)[3], {'tgtHpBelow': 20})
        self.assertNotIn(3, clp.build_slot_rules('priest', 'shadow', 90, {'swd_execute': 0}))

    def test_rogue_starter_has_no_utility_knob_effects(self):
        rules = clp.build_slot_rules('rogue', 'outlaw', 4)
        self.assertEqual(rules[2], {'stealthOnly': True})
        self.assertNotIn('include_utility_bar', clp.default_knob_values('rogue', 'outlaw', 4))


class ApplyFlowTest(unittest.TestCase):
    def _app(self):
        import shutil
        import tempfile
        from pathlib import Path
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, True)
        cfg = tmp / 'config.json'
        shutil.copy(Path(clp.__file__).parent / 'config.example.json', cfg)
        app = mock.Mock(spec=['app_config_path', 'is_running'])
        app.app_config_path = str(cfg)
        app.is_running = False
        return app, cfg

    def test_apply_sets_reflex_keys_and_writes_spec_id(self):
        import profile_store
        app, cfg = self._app()
        written = {}
        with mock.patch.object(clp, 'write_pending_lua_file', side_effect=lambda t: written.setdefault('lua', t)):
            res = clp.apply_class_logic_and_sync(app, 'warrior', 'arms', 90)
        self.assertEqual(res['reflex_keys'], {'lowhp_key': '9', 'interrupt_key': '7'})
        active = profile_store.active(cfg)
        self.assertEqual(active['reflex_guard']['interrupt_key'], '7')
        self.assertTrue(active['nodes']['Skill_8']['enabled'])      # 劍刃風暴
        self.assertFalse(active['nodes']['Skill_7']['enabled'])     # 拳擊交給反射守護
        self.assertIn('specID = 71,', written['lua'])
        self.assertIn('[7] = { id = 6552, name = "拳擊"', written['lua'])   # 斷法鍵可帶 /eab 巨集

    def test_healer_apply_leaves_reflex_untouched(self):
        import profile_store
        app, cfg = self._app()
        before = profile_store.active(cfg).get('reflex_guard')
        with mock.patch.object(clp, 'write_pending_lua_file', return_value=None):
            res = clp.apply_class_logic_and_sync(app, 'priest', 'holy', 90)
        self.assertEqual(res['reflex_keys'], {})
        active = profile_store.active(cfg)
        self.assertEqual(active.get('reflex_guard'), before)
        # 統一分區：1 神聖之火、2 神聖新星、3 懲擊輸出；4~0 補血（小隊補血負責，不參與輸出）
        for k in '4567890':
            self.assertFalse(active['nodes'][f'Skill_{k}']['enabled'], k)
        for k in '123':
            self.assertTrue(active['nodes'][f'Skill_{k}']['enabled'], k)
