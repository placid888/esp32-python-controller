"""第二排輸出擴充（1~6 放不下的核心技能）與重複佔格修正。"""
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import class_logic_presets as clp  # noqa: E402
import class_registry as cr  # noqa: E402

ADDON_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                         'wow-addon', 'ESP32AssistBlocks')

try:
    from lupa import luajit21 as lupa_rt
except ImportError:
    lupa_rt = None


class ExtSlotsTest(unittest.TestCase):
    def test_zone_plan_keys_unique_and_ext_not_duplicated(self):
        for cid, reg in cr.CLASSES.items():
            for sdef in reg.specs:
                plan = clp.zone_plan(cid, sdef.id, 90)
                keys = [x['key'] for x in plan]
                self.assertEqual(len(keys), len(set(keys)), (cid, sdef.id))
                for x in plan:
                    self.assertEqual(x['slot'], clp.zone_slot_number(x['key']))
                    if x['zone'] == 'aoe':
                        self.assertIn(x['key'], clp.AOE_ZONE_KEYS)
                    if x['zone'] == 'macro':
                        self.assertIn(x['key'], clp.MACRO_ZONE_KEYS)
                ext_names = [x['name'] for x in plan if x.get('rotation_ext')]
                others = {x['name'] for x in plan if not x.get('rotation_ext') and x['zone'] != 'macro'}
                self.assertFalse(set(ext_names) & others, (cid, sdef.id))
                for x in plan:
                    if x.get('rotation_ext'):
                        self.assertTrue(x['clearIfMissing'])

    def test_presets_are_known_active_spells(self):
        """每個擴充技能都要對得上天賦資料的主動技能與 spell id（避免放上被動或寫錯名字）。"""
        import json
        for (cid, sid), items in clp.ROTATION_EXT_PRESETS.items():
            data = json.loads((Path(clp.__file__).parent / 'data' / f'{cid}_talents.json').read_text(encoding='utf-8'))
            nodes = list((data.get('class_tree') or {}).get('nodes', [])) + list(data['specs'][sid].get('nodes', []))
            heroes = data.get('hero_trees') or []
            for h in (heroes.values() if isinstance(heroes, dict) else heroes):
                if isinstance(h, dict):
                    nodes += h.get('nodes', [])
            for item in items:
                hit = [n for n in nodes if n.get('name') == item['name']]
                self.assertTrue(hit, (cid, sid, item['name']))
                self.assertEqual(hit[0]['type'], 'active', (cid, sid, item['name']))
                self.assertIn(item['id'], hit[0]['spell_ids'], (cid, sid, item['name']))

    def test_assassination_uses_deathmark_on_bar_and_kingsbane_on_row2(self):
        bar = clp.build_spec_slots('rogue', 'assassination', 90, include_utility=True)
        names = [clp._base_name(x['name']) for x in bar]
        self.assertEqual(names.count('腳踢'), 1)                 # 只剩鍵 7 斷法
        self.assertIn('死印', names)
        ext = clp.rotation_ext_slots('rogue', 'assassination', 90)
        # 飛舞刀刃移到 AoE 區後，王禍補進第一排空出的鍵 6
        self.assertEqual([(x['key'], x['name']) for x in ext], [('6', '王禍')])

    def test_duplicates_removed(self):
        for cid, sid, name in (('rogue', 'assassination', '腳踢'), ('priest', 'shadow', '精神鞭笞')):
            names = [clp._base_name(x['name']) for x in clp.build_spec_slots(cid, sid, 90, include_utility=True)]
            self.assertEqual(names.count(name), 1, (cid, sid, name))

    def test_knob_default_on_and_rules(self):
        knobs = clp.validate_knob_values('paladin', 'retribution', {}, 90)
        self.assertTrue(knobs['rotation_ext_enable'])
        rules = clp.build_slot_rules('paladin', 'retribution', 90, knobs)
        self.assertEqual(rules[6], {'targetMode': 'any'})        # 鍵 6 神聖鳴響（神性風暴移到 AoE 區後補上）
        self.assertEqual(rules[14], {'targetMode': 'any'})       # S4 死刑宣判
        off = clp.build_slot_rules('paladin', 'retribution', 90, {'rotation_ext_enable': False})
        self.assertNotIn(14, off)
        outlaw = clp.build_slot_rules('rogue', 'outlaw', 90, clp.validate_knob_values('rogue', 'outlaw', {}, 90))
        self.assertEqual(outlaw[6], {'secMin': 6})               # 鍵 6 狂舞殘殺
        aff = clp.build_slot_rules('warlock', 'affliction', 90, clp.validate_knob_values('warlock', 'affliction', {}, 90))
        self.assertTrue(aff[6]['noMove'])                        # 鍵 6 蝕魂術（讀條）

    def test_specs_without_ext_have_no_knob(self):
        self.assertNotIn('rotation_ext_enable', clp.validate_knob_values('druid', 'balance', {}, 90))

    def test_low_level_ext_not_enabled_before_unlock(self):
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, True)
        cfg = tmp / 'config.json'
        shutil.copy(Path(clp.__file__).parent / 'config.example.json', cfg)
        app = mock.Mock(spec=['app_config_path', 'is_running'])
        app.app_config_path = str(cfg)
        app.is_running = False
        import profile_store
        written = {}
        with mock.patch.object(clp, 'write_pending_lua_file', side_effect=lambda t: written.setdefault('lua', t)):
            clp.apply_class_logic_and_sync(app, 'paladin', 'retribution', 40)
        active = profile_store.active(cfg)
        self.assertTrue(active['nodes']['Skill_6']['enabled'])           # 鍵 6 神聖鳴響 Lv26
        self.assertFalse(active['nodes'].get('Skill_S4', {}).get('enabled', False))  # S4 死刑宣判 Lv61 未解鎖
        self.assertTrue(active['nodes']['Skill_S1']['enabled'])          # S1 神性風暴（AoE 區，只在群怪模式按）
        self.assertFalse(active['nodes'].get('Skill_S9', {}).get('enabled', False))  # 巨集區不自動按
        self.assertEqual(active['aoe_mode']['skill_priority'][0], 'Skill_S1')   # 群怪先打 AoE 區
        self.assertIn('row2Enabled = true', written['lua'])
        self.assertIn('[6] = { id = 375576, name = "神聖鳴響", clearIfMissing = true }', written['lua'])


@unittest.skipUnless(lupa_rt, '需要 lupa 的 LuaJIT 版本')
class AddonClearIfMissingTest(unittest.TestCase):
    def test_unlearned_ext_slot_is_cleared_but_normal_slot_kept(self):
        lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        lua.execute('''
            CURSOR = nil; BAR = { [1] = "舊技能", [72] = "舊巨集", [73] = "舊動作" }; ESP32AssistBlocksDB = {}
            CreateFrame = function(kind, name)
                local f = { name = name }
                f.RegisterEvent = function() end
                f.Hide = function() end
                f.GetName = function(self) return self.name end
                f.SetScript = function() end
                return f
            end
            StaticPopupDialogs = {}
            KNOWN = {}
            C_Spell = { PickupSpell = function(id) if KNOWN[id] then CURSOR = id end end }
            GetCursorInfo = function() if CURSOR then return "spell" end end
            ClearCursor = function() CURSOR = nil end
            PlaceAction = function(slot) BAR[slot] = CURSOR end
            HasAction = function(slot) return BAR[slot] ~= nil end
            PickupAction = function(slot) CURSOR = BAR[slot]; BAR[slot] = nil end
            GetActionBarPage = function() return 1 end
            UnitClass = function() return "聖騎士", "PALADIN", 2 end
            InCombatLockdown = function() return false end
            print = function() end
            NS_RESOLVE = function(n) return 60 + n end
        ''')
        ns = lua.table()
        ns.ResolveActionSlot = lua.eval('function(n) return 60 + n end')
        src = '''local _, NS = ...
NS.PendingBarLayout = { token = "T", class = "PALADIN", specID = 0, title = "t", row2Enabled = true, slots = {
  [1] = { id = 1, name = "未學會技能" },
  [12] = { id = 375576, name = "神聖鳴響", clearIfMissing = true },
} }'''
        load = lua.eval('function(src) return loadstring(src) end')
        load(src)('ESP32AssistBlocks', ns)
        with open(os.path.join(ADDON_DIR, 'ESP32AssistBlocks_BarApply.lua'), encoding='utf-8') as fh:
            load(fh.read())('ESP32AssistBlocks', ns)
        ns.ApplyPendingBarLayout()
        bar = lua.globals().BAR
        self.assertEqual(bar[1], '舊技能')      # 一般格：沒學會就保持原樣
        self.assertIsNone(bar[72])              # 擴充格（S2 → 動作槽 72）：沒學會就清空
        self.assertEqual(bar[73], '舊動作')     # 其他格不動


if __name__ == '__main__':
    unittest.main()
