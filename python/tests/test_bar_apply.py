"""天賦頁「套用此流派」→ 遊戲主快捷列：Python 產生的 Lua 由插件 BarApply 模組在（模擬）遊戲中套用。"""
import os
import unittest

import rogue_talent_guide as rtg
import class_logic_presets as clp
import class_registry as cr

ADDON_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                         'wow-addon', 'ESP32AssistBlocks')

try:
    from lupa import luajit21 as lupa_rt
except ImportError:
    lupa_rt = None


class PendingLuaTest(unittest.TestCase):
    def test_priest_layout_has_ids_and_ten_slots(self):
        lua = rtg.pending_bar_lua(rtg.load_class_data('priest'), 'shadow', 'leveling', 20, 'T1')
        self.assertIn('class = "PRIEST"', lua)
        self.assertIn('specID = 258', lua)
        self.assertIn('[1] = { id = 335467, name = "暗言術：瘋" }', lua)
        self.assertIn('[10] = { id = 15407, name = "精神鞭笞" }', lua)

    def test_rogue_layout_uses_names_and_rules(self):
        lua = rtg.pending_bar_lua(rtg.load_class_data('rogue'), 'outlaw', 'leveling_safe', 20, 'T2')
        self.assertIn('class = "ROGUE"', lua)
        self.assertIn('[6] = { name = "邪惡攻擊" }', lua)
        self.assertIn('rules = {', lua)
        self.assertIn('secMin = 4', lua)
        self.assertIn('enabled = false', lua)

    def test_all_40_specs_have_logic_and_rogue_starter_lv4(self):
        # 驗證全部 13 職業 × 40 專精皆已定義邏輯與色塊規則產生器
        for cid, cdef in cr.CLASSES.items():
            for sdef in cdef.specs:
                self.assertIn((cid, sdef.id), clp.SPEC_LOGIC)
                rules = clp.build_slot_rules(cid, sdef.id, 90)
                self.assertIsInstance(rules, dict)
        # 驗證盜賊 Lv.4 新手期：鍵 2 伏擊限潛行、鍵 3 剔骨 4 星以上、鍵 7/9/0 停用
        self.assertTrue(clp.is_rogue_starter('rogue', 4))
        rules4 = clp.build_slot_rules('rogue', 'outlaw', 4)
        self.assertEqual(rules4[2], {'stealthOnly': True})
        self.assertEqual(rules4[3], {'secMin': 4})
        self.assertEqual(rules4[7], {'enabled': False})
        self.assertEqual(rules4[9], {'enabled': False})
        self.assertEqual(rules4[10], {'enabled': False})
        # 驗證獵人專精隔離旗標
        self.assertTrue(clp.get_spec_logic('hunter', 'beast_mastery', 80).show_hunter_barbed)
        self.assertFalse(clp.get_spec_logic('hunter', 'marksmanship', 80).show_hunter_barbed)
        self.assertFalse(clp.get_spec_logic('rogue', 'outlaw', 80).show_hunter_mark)

    def test_lua_string_escaping(self):
        self.assertEqual(rtg._lua_str('a"b\\c\nd'), '"a\\"b\\\\c d"')


@unittest.skipUnless(lupa_rt, '需要 lupa 的 LuaJIT 版本')
class AddonApplyTest(unittest.TestCase):
    def setUp(self):
        self.lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        self.lua.execute('''
            KNOWN = { [8092] = true, [34914] = true, [589] = true, ["暗言術：瘋"] = true }
            CURSOR = nil; PLACED = {}; POPUP = nil; COMBAT = false; PRINTS = {}
            ESP32AssistBlocksDB = {}
            HANDLERS = {}
            EVENT_HANDLER = nil; BINDINGS = {}; RELOADED = 0
            CreateFrame = function(kind, name)
                local f = { name = name }
                f.RegisterEvent = function() end
                f.Hide = function() end
                f.GetName = function(self) return self.name end
                f.SetScript = function(self, what, fn)
                    HANDLERS[#HANDLERS + 1] = fn
                    if what == "OnEvent" then EVENT_HANDLER = fn end
                    if what == "OnClick" then self.click = fn end
                end
                return f
            end
            SetOverrideBindingClick = function(owner, prio, key, button) BINDINGS[key] = button end
            ReloadUI = function() RELOADED = RELOADED + 1 end
            StaticPopupDialogs = {}
            C_Spell = { PickupSpell = function(id) if KNOWN[id] then CURSOR = id end end }
            GetCursorInfo = function() if CURSOR then return "spell" end end
            ClearCursor = function() CURSOR = nil end
            PlaceAction = function(slot) PLACED[slot] = CURSOR end
            GetActionBarPage = function() return 1 end
            UnitClass = function() return "牧師", "PRIEST", 5 end
            InCombatLockdown = function() return COMBAT end
            StaticPopup_Show = function(name, text) POPUP = text end
            print = function(s) PRINTS[#PRINTS + 1] = s end
        ''')
        self.ns = self.lua.table()
        pending = rtg.pending_bar_lua(rtg.load_class_data('priest'), 'shadow', 'leveling', 20, 'TOKEN1')
        load = self.lua.eval('function(src) return loadstring(src) end')
        load(pending)('ESP32AssistBlocks', self.ns)
        with open(os.path.join(ADDON_DIR, 'ESP32AssistBlocks_BarApply.lua'), encoding='utf-8') as fh:
            load(fh.read())('ESP32AssistBlocks', self.ns)

    def g(self, name):
        return self.lua.globals()[name]

    def test_known_spells_placed_unknown_skipped(self):
        self.ns.ApplyPendingBarLayout()
        placed = self.g('PLACED')
        self.assertEqual(placed[2], 8092)
        self.assertEqual(placed[3], 34914)
        self.assertEqual(placed[1], '暗言術：瘋')       # ID 不認得時改用台服名稱
        self.assertIsNone(placed[9])                    # 影散還沒學會：那格不動
        self.assertEqual(self.g('ESP32AssistBlocksDB').appliedBarToken, 'TOKEN1')
        self.assertTrue(any('沒放' in str(p) for p in self.g('PRINTS').values()))

    def test_popup_once_per_token_and_class_check(self):
        self.ns.ShowPendingBarLayout(False)
        self.assertIn('暗言術：瘋', self.g('POPUP'))
        self.lua.execute('POPUP = nil; ESP32AssistBlocksDB.appliedBarToken = "TOKEN1"')
        self.ns.ShowPendingBarLayout(False)
        self.assertIsNone(self.g('POPUP'))               # 同一份配置只問一次
        self.lua.execute('UnitClass = function() return "盜賊", "ROGUE", 4 end')
        self.ns.ShowPendingBarLayout(True)
        self.assertIsNone(self.g('POPUP'))               # 職業不同不套用

    def test_other_spec_is_not_applied(self):
        # 配置是暗影（258），角色目前是神聖（257）：快捷列與色塊規則都不動
        self.lua.execute('GetSpecialization = function() return 2 end; GetSpecializationInfo = function() return 257, "神聖" end')
        self.ns.ApplyPendingBarLayout()
        self.assertIsNone(self.g('PLACED')[2])
        self.assertTrue(any('專精' in str(p) for p in self.g('PRINTS').values()))
        self.ns.ShowPendingBarLayout(False)
        self.assertIsNone(self.g('POPUP'))
        # 切回暗影就正常套用
        self.lua.execute('GetSpecializationInfo = function() return 258, "暗影" end')
        self.ns.ApplyPendingBarLayout()
        self.assertEqual(self.g('PLACED')[2], 8092)

    def test_reload_prompt_key_and_auto_apply_after_reload(self):
        handler = self.g('EVENT_HANDLER')
        self.lua.execute('C_Timer = { After = function(_, fn) fn() end }')
        handler(None, 'PLAYER_ENTERING_WORLD')
        self.assertEqual(self.g('BINDINGS')['CTRL-SHIFT-F11'], 'ESP32AssistBlocksReloadPromptButton')
        self.assertIn('暗言術：瘋', self.g('POPUP'))       # 一般登入：仍跳出套用確認，不自動套用
        self.assertIsNone(self.g('PLACED')[2])
        # Python 按下 Ctrl+Shift+F11 → 跳出重新載入確認 → 按「立即重新載入」
        self.lua.execute('POPUP = nil')
        self.ns.RequestReloadForPython()
        self.assertIn('重新載入', self.g('POPUP'))
        self.g('StaticPopupDialogs')['EAB_RELOAD_FOR_PYTHON'].OnAccept()
        self.assertEqual(self.g('RELOADED'), 1)
        self.assertTrue(self.g('ESP32AssistBlocksDB').autoApplyAfterReload)
        # 重新載入後：直接套用，不再問第二次，旗標清掉
        self.lua.execute('POPUP = nil')
        handler(None, 'PLAYER_ENTERING_WORLD')
        self.assertEqual(self.g('PLACED')[2], 8092)
        self.assertIsNone(self.g('POPUP'))
        self.assertIsNone(self.g('ESP32AssistBlocksDB').autoApplyAfterReload)

    def test_reload_auto_apply_still_checks_spec(self):
        handler = self.g('EVENT_HANDLER')
        self.lua.execute('''C_Timer = { After = function(_, fn) fn() end }
            ESP32AssistBlocksDB.autoApplyAfterReload = true
            GetSpecialization = function() return 2 end
            GetSpecializationInfo = function() return 257, "神聖" end''')
        handler(None, 'PLAYER_ENTERING_WORLD')
        self.assertIsNone(self.g('PLACED')[2])             # 專精不同：不套用

    def test_waits_for_combat_end(self):
        self.lua.execute('COMBAT = true')
        self.ns.ApplyPendingBarLayout()
        self.assertIsNone(self.g('PLACED')[2])
        self.lua.execute('COMBAT = false')
        handler = self.g('EVENT_HANDLER')
        handler(None, 'PLAYER_REGEN_ENABLED')
        self.assertEqual(self.g('PLACED')[2], 8092)

    def test_applies_rogue_lv4_slot_rules_to_current_spec(self):
        self.lua.execute('''
            KNOWN = { [1752] = true, [196819] = true, [8676] = true }
            PLACED = {}; INVALIDATED = 0
            UnitClass = function() return "盜賊", "ROGUE", 4 end
            GetSpecialization = function() return 1 end
            GetSpecializationInfo = function() return 1453, "初始" end
            ESP32AssistBlocksDB = { actionBar = { specRules = { [258] = { [1] = { pwrMin = 50 } } } } }
        ''')
        self.ns.InvalidateSlotRules = self.lua.eval('function() INVALIDATED = INVALIDATED + 1 end')
        slots = clp.build_spec_slots('rogue', 'outlaw', 4)
        rules = clp.build_slot_rules('rogue', 'outlaw', 4)
        lua_src = clp.render_pending_bar_lua('rogue', 'outlaw', 4, slots, rules, '盜賊・新手期（Lv.4）', 'TOK_R4')
        load = self.lua.eval('function(src) return loadstring(src) end')
        load(lua_src)('ESP32AssistBlocks', self.ns)
        self.ns.ApplyPendingBarLayout()
        ab = self.g('ESP32AssistBlocksDB').actionBar
        # 寫入當前初始專精 1453，且不影響暗影牧師 258
        self.assertEqual(ab.specRules[1453][2].stealthOnly, True)
        self.assertEqual(ab.specRules[1453][3].secMin, 4)
        self.assertEqual(ab.specRules[1453][10].enabled, False)
        self.assertEqual(ab.specRules[258][1].pwrMin, 50)
        self.assertGreaterEqual(self.g('INVALIDATED'), 1)


if __name__ == '__main__':
    unittest.main()
