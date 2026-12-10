"""驗證 /eab 巨集解析器（含玩家新增巨集與 macros-cache.txt）與視覺化 20 格技能條狀態建構。"""
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

import action_bar_designer_ui as designer  # noqa: E402
import class_logic_presets as clp  # noqa: E402
import eab_macros_parser as mp  # noqa: E402


class ActionBarDesignerTest(unittest.TestCase):
    def test_parse_live_macros_data_lua_all_classes(self):
        path = mp.PROJECT_MACROS_LUA
        self.assertTrue(path.is_file(), f'缺少 {path}')
        parsed = mp.parse_builtin_macros_lua(path.read_text(encoding='utf-8', errors='replace'))
        self.assertIn('COMMON', parsed)
        for cls_key in ('ROGUE', 'WARLOCK', 'HUNTER', 'MAGE', 'PRIEST', 'WARRIOR', 'PALADIN'):
            self.assertIn(cls_key, parsed)
            self.assertGreaterEqual(len(parsed[cls_key]), 10)
        total = sum(len(v) for v in parsed.values())
        self.assertGreaterEqual(total, 150)

    def test_parse_wow_macros_cache_format(self):
        sample = (
            'VER 3 0000000000000001 "測試巨集" "INV_MISC_QUESTIONMARK"\n'
            '#showtooltip 魅惑\n'
            '/cast [@focus,exists,harm,nodead] 魅惑\n'
            'END\n'
        )
        items = mp.parse_wow_macros_cache(sample, scope_label='帳號共用')
        self.assertEqual(len(items), 1)
        self.assertEqual(items[0]['name'], '測試巨集')
        self.assertIn('/cast [@focus', items[0]['body'])
        self.assertEqual(items[0]['category'], 'WOW_CUSTOM')

    def test_build_default_bar_state_includes_row1_and_row2_for_rogue_and_warlock(self):
        # 統一分區：S1 AoE（劍刃亂舞）、S7 控場（偷襲）、S8 機動（暗影斗篷）、S9 戰鬥換怪巨集
        smap, rules = designer.build_default_bar_state('rogue', 'outlaw', 60)
        self.assertEqual((smap[11]['name'], smap[11]['zone']), ('劍刃亂舞', 'aoe'))
        self.assertEqual((smap[17]['name'], smap[17]['zone']), ('偷襲', 'tactical'))
        self.assertEqual(rules[17]['targetMode'], 'control')
        self.assertEqual(smap[18]['name'], '暗影斗篷')
        self.assertEqual((smap[19]['macroName'], smap[19]['zone']), ('戰鬥換怪', 'macro'))

        wsmap, wrules = designer.build_default_bar_state('warlock', 'affliction', 60, {'multi_cc_mode': 'hybrid'})
        self.assertIn(17, wsmap)
        self.assertEqual(wsmap[17]['macroName'], 'EAB_魅惑')
        self.assertEqual(wrules[17]['targetMode'], 'multi_cc_auto')

        # 驗證可正確轉出含自動巨集的 Pending Lua
        ordered = [wsmap[k] for k in sorted(wsmap.keys())]
        lua = clp.render_pending_bar_lua('warlock', 'affliction', 60, ordered, wrules, '測試', 'tok', spec_wow_id=265, row2_enabled=True)
        self.assertIn('row2Enabled = true,', lua)
        self.assertIn('macroName = "EAB_魅惑"', lua)


if __name__ == '__main__':
    unittest.main()
