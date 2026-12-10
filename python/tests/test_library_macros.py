"""技能推薦自動帶入 /eab 內建巨集庫（attach_library_macros）。"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import class_logic_presets as P  # noqa: E402

LIB = {
    'ROGUE': [
        {'name': '滑鼠腳踢', 'title': '腳踢（專注→滑鼠→目標）', 'spell_id': 1766,
         'body': '#showtooltip 腳踢\n/cast [@focus,harm,nodead][@mouseover,harm,nodead][] 腳踢'},
        {'name': '消失停手', 'title': '消失', 'spell_id': 0,
         'body': '#showtooltip 消失\n/stopattack\n/cast 消失'},
    ],
    'COMMON': [
        {'name': '通用腳踢', 'title': '別的版本', 'spell_id': 1766,
         'body': '#showtooltip 腳踢\n/cast 腳踢'},
        {'name': '飾品', 'title': '飾品', 'spell_id': 0, 'body': '/use 13'},
    ],
}


class LibraryMacroTest(unittest.TestCase):
    def test_primary_spell(self):
        self.assertEqual(P.macro_primary_spell('#showtooltip 腳踢\n/cast 腳踢'), '腳踢')
        self.assertEqual(P.macro_primary_spell('/cast [@mouseover,harm][] 毒襲'), '毒襲')
        self.assertEqual(P.macro_primary_spell('/use 13'), '')

    def test_class_macro_preferred_over_common_and_by_spell_id(self):
        m = P.find_library_macro('rogue', '腳踢', 1766, LIB)
        self.assertEqual(m['name'], '滑鼠腳踢')          # 不指定格子時純比對：本職業優先

    def test_match_by_tooltip_name_when_no_id(self):
        m = P.find_library_macro('rogue', '消失（隱形）', None, LIB)
        self.assertEqual(m['name'], '消失停手')

    def test_no_match_keeps_spell(self):
        slots = [{'key': '1', 'name': '毀滅', 'id': 1}]
        out = P.attach_library_macros('rogue', slots, LIB)
        self.assertNotIn('macroName', out[0])

    def test_attach_does_not_override_existing_or_mutate_input(self):
        slots = [
            {'key': '7', 'name': '腳踢', 'id': 1766, 'utility': True},
            {'key': 'S2', 'name': '腳踢', 'macroName': 'EAB_自訂', 'macroBody': '/cast 腳踢'},
        ]
        out = P.attach_library_macros('rogue', slots, LIB)
        self.assertEqual(out[0]['macroName'], '通用腳踢')
        self.assertIn('\n', out[0]['macroBody'])
        self.assertEqual(out[0]['name'], '腳踢')        # 技能名稱與 id 不變，亮燈仍照技能判斷
        self.assertEqual(out[0]['id'], 1766)
        self.assertEqual(out[1]['macroName'], 'EAB_自訂')
        self.assertNotIn('macroName', slots[0])

    def test_pending_lua_keeps_multiline_macro(self):
        out = P.attach_library_macros('rogue', [{'key': '7', 'name': '腳踢', 'id': 1766, 'utility': True}], LIB)
        lua = P.render_pending_bar_lua('rogue', 'assassination', 90, out, {}, 't', 'tok')
        self.assertIn('macroName = "通用腳踢"', lua)
        self.assertIn('macroBody', lua)

    def test_harm_retarget_never_auto_placed(self):
        for key in ('2', '7', 'S3'):
            out = P.attach_library_macros('rogue', [{'key': key, 'name': '腳踢', 'id': 1766, 'utility': True}], LIB)
            self.assertEqual(out[0]['macroName'], '通用腳踢', key)   # 本職業版有 @focus，退回不改對象的通用版

    def test_help_retarget_only_on_row2(self):
        lib = {'ROGUE': [{'name': '嫁禍坦焦', 'spell_id': 57934,
                          'body': '#showtooltip 偷天換日\n/cast [@focus,help,nodead][@targettarget,help] 偷天換日'}]}
        self.assertEqual(P.attach_library_macros('rogue', [{'key': 'S3', 'name': '偷天換日', 'id': 57934}], lib)[0]['macroName'], '嫁禍坦焦')
        self.assertNotIn('macroName', P.attach_library_macros('rogue', [{'key': '8', 'name': '偷天換日', 'id': 57934}], lib)[0])

    def test_retarget_kind(self):
        self.assertEqual(P.macro_retarget_kind('/cast [@mouseover,harm][] X'), 'harm')
        self.assertEqual(P.macro_retarget_kind('/cast [@focus] X'), 'harm')
        self.assertEqual(P.macro_retarget_kind('/cast [target=focus,help] X'), 'help')
        self.assertIsNone(P.macro_retarget_kind('/cast [@player] X'))
        self.assertIsNone(P.macro_retarget_kind('/cast [@target,harm] X\n/use 13'))
        self.assertIsNone(P.macro_retarget_kind('#showtooltip X\n/stopattack\n/cast X'))

    def test_toggle_and_self_cancel_macros_rejected(self):
        self.assertFalse(P.macro_safe_for_auto_press('#showtooltip 巨龜守護\n/cancelaura 巨龜守護\n/cast 巨龜守護'))
        self.assertFalse(P.macro_safe_for_auto_press('#showtooltip 魔眼光束\n/cast 魔眼光束\n/cqs\n/stopcasting'))
        self.assertTrue(P.macro_safe_for_auto_press('#showtooltip 假死\n/stopcasting\n/stopattack\n/cast 假死'))
        self.assertTrue(P.macro_safe_for_auto_press('#showtooltip 崩解\n/cancelaura 深層吐息\n/cast 崩解'))
        self.assertTrue(P.macro_safe_for_auto_press('#showtooltip 狂野怒火\n/cast 狂野怒火\n/use 13\n/use 14'))

    def test_knob_defaults_on(self):
        knobs = P.validate_knob_values('rogue', 'assassination', {}, 90)
        self.assertTrue(knobs['use_eab_macros'])
        off = P.validate_knob_values('rogue', 'assassination', {'use_eab_macros': False}, 90)
        self.assertFalse(off['use_eab_macros'])

    def test_real_library_attaches_some_macros(self):
        lib = P._builtin_macro_library()
        if not lib:
            self.skipTest('找不到 ESP32AssistBlocks_MacrosData.lua')
        slots = P.build_spec_slots('hunter', 'beast_mastery', 90, include_utility=True)
        out = P.attach_library_macros('hunter', slots)
        self.assertTrue(any(s.get('macroName') for s in out))
        for s in out:
            if s.get('macroName'):
                self.assertLessEqual(len(s['macroName'].encode('utf-8')), 16)
                self.assertLessEqual(len(s['macroBody'].encode('utf-8')), 255)


if __name__ == '__main__':
    unittest.main()
