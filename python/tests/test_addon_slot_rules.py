"""第二階段：插件單鍵條件（ESP32AssistBlocks_ActionBar.lua）的離線測試。

用 lupa（LuaJIT，與魔獸同為 Lua 5.1 語法）載入插件檔，WoW API 全部以假函式模擬。
沒有安裝 lupa 時自動略過（pip install lupa）。
"""
import unittest
from pathlib import Path

try:
    from lupa import luajit21 as lupa_rt
except ImportError:  # pragma: no cover
    try:
        import lupa as lupa_rt
    except ImportError:
        lupa_rt = None

ADDON = Path(__file__).resolve().parents[2] / 'wow-addon' / 'ESP32AssistBlocks'

STUBS = r'''
SECRET = setmetatable({}, {__tostring = function() return "<secret>" end})
function issecretvalue(v) return v == SECRET end
W = { power = {}, powerMax = {}, ptype = 3, spec = 260, class = "ROGUE", hasAction = {}, actions = {},
      usable = {}, charges = {}, auras = {}, overlay = {}, stealth = false, combat = false,
      target = true, thp = 100, tmax = 100, now = 100, printed = {} }
function GetTime() return W.now end
function UnitPowerType() return W.ptype, "NOPE_TOKEN" end
function UnitPower(_, pt) return W.power[pt] end
function UnitPowerMax(_, pt) return W.powerMax[pt] end
function UnitClass() return "x", W.class end
function GetSpecialization() return 1 end
function GetSpecializationInfo() return W.spec, "暴徒" end
function UnitAffectingCombat() return W.combat end
function UnitExists(u) if u == "target" then return W.target end return true end
function UnitHealth() return W.thp end
function UnitHealthMax() return W.tmax end
function HasAction(s) return W.hasAction[s] == true end
function GetActionInfo(s) local a = W.actions[s]; if a then return "spell", a end end
C_ActionBar = {
  IsUsableAction = function(s) return W.usable[s] ~= false, false end,
  IsActionInRange = function() return true end,
  GetActionCooldown = function() return { duration = 0, isOnGCD = false } end,
}
C_Spell = {
  GetSpellCharges = function(id) return W.charges[id] end,
  GetSpellInfo = function(name) if name == "劍刃亂舞" then return { spellID = 13877 } end end,
}
C_UnitAuras = {
  GetPlayerAuraBySpellID = function(id) return W.auras[id] end,
  GetAuraDataByIndex = function(_, i) local list = W.auraList or {}; return list[i] end,
}
C_SpellActivationOverlay = { IsSpellOverlayed = function(id) return W.overlay[id] == true end }
function IsStealthed() return W.stealth end
Enum = { PowerType = { ComboPoints = 4, Energy = 3 } }
local function frameStub()
  local f = {}
  return setmetatable(f, { __index = function(t, k) return function() end end })
end
function CreateFrame() return frameStub() end
UIParent = frameStub()
C_Timer = { NewTicker = function(_, fn) W.tick = fn; return { Cancel = function() W.tick = nil end } end }
function print(...) local t = {}; for i = 1, select("#", ...) do t[#t+1] = tostring(select(i, ...)) end; W.printed[#W.printed+1] = table.concat(t, " ") end
function date() return "2026-12-05 12:00:00" end
function GetBuildInfo() return "12.1.7", "71319", "", 120107 end
DB = { actionBar = { enabled = true, ignoreGcd = true } }
NS = { IsSecret = issecretvalue, GetAccountConfig = function() return DB end }
'''


@unittest.skipIf(lupa_rt is None, '需要 lupa（pip install lupa）')
class AddonSlotRuleTest(unittest.TestCase):
    def setUp(self):
        self.lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        self.lua.execute(STUBS)
        src = (ADDON / 'ESP32AssistBlocks_ActionBar.lua').read_text(encoding='utf-8')
        chunk = self.lua.eval('function(src) return assert(loadstring(src, "ActionBar")) end')(src)
        chunk('ESP32AssistBlocks', self.lua.globals().NS)
        self.g = self.lua.globals()
        self.ab = self.g.NS._ab
        self.lua.execute('W.hasAction[1] = true; W.actions[1] = 2098')

    def run_lua(self, code):
        return self.lua.execute(code)

    def evaluate(self, slot=1):
        # evaluateSlot 回傳 (ready, durObj, reason)；reason 給 /eab 診斷畫面顯示熄燈原因
        ready, _dur, reason = self.ab.evaluateSlot(slot, self.g.DB.actionBar)
        return bool(ready), reason

    def lit(self, slot=1):
        return self.evaluate(slot)[0]

    def test_reason_explains_why_slot_is_dark(self):
        self.assertEqual(self.evaluate(), (True, '就緒'))
        self.run_lua('W.usable[1] = false')
        self.assertEqual(self.evaluate(), (False, '不可用/資源不足'))
        self.assertEqual(self.evaluate(slot=5), (False, '空格'))

    def save(self, slot=1, **rule):
        t = self.lua.table_from(rule)
        self.ab.writeSlotRule(self.g.DB.actionBar, slot, t)

    # ---- 規則儲存 ----
    def test_default_rule_lights_when_usable(self):
        self.assertTrue(self.lit())
        self.run_lua('W.usable[1] = false')
        self.assertFalse(self.lit())

    def test_legacy_rogue_fields_still_work(self):
        self.run_lua('DB.actionBar.slotRules = { [1] = { minCombo = 5, minEnergy = 40 } }')
        self.ab.writeSlotRule(self.g.DB.actionBar, 9, False)  # 清快取
        rule = self.ab.getSlotRule(self.g.DB.actionBar, 1)
        self.assertEqual((rule.secMin, rule.pwrMin, rule.source), (5, 40, 'legacy'))
        self.run_lua('W.power[4] = 4; W.power[3] = 60')
        self.assertFalse(self.lit())
        self.run_lua('W.power[4] = 5')
        self.assertTrue(self.lit())

    def test_rules_are_per_spec(self):
        self.save(1, pwrMin=50)
        self.run_lua('W.power[3] = 20')
        self.assertFalse(self.lit())
        self.run_lua('W.spec = 261; NS.InvalidateSlotRules()')
        self.assertTrue(self.lit(), '其他專精應該用預設規則')
        self.run_lua('W.spec = 260; NS.InvalidateSlotRules()')
        self.assertFalse(self.lit())

    def test_reset_overrides_legacy(self):
        self.run_lua('DB.actionBar.slotRules = { [1] = { enabled = false } }')
        self.ab.writeSlotRule(self.g.DB.actionBar, 9, False)
        self.assertFalse(self.lit())
        self.ab.writeSlotRule(self.g.DB.actionBar, 1, False)
        self.assertTrue(self.lit())

    # ---- 各種條件 ----
    def test_primary_min_max(self):
        self.save(pwrMin=40, pwrMax=90)
        for value, expect in ((30, False), (40, True), (90, True), (95, False)):
            self.run_lua(f'W.power[3] = {value}')
            self.assertEqual(self.lit(), expect, value)

    def test_mana_uses_percent(self):
        self.run_lua('W.ptype = 0; W.power[0] = 30000; W.powerMax[0] = 100000; W.class = "PRIEST"')
        self.save(pwrMin=50)
        self.assertFalse(self.lit())
        self.run_lua('W.power[0] = 60000')
        self.assertTrue(self.lit())

    def test_secondary_by_class_and_spec(self):
        self.run_lua('W.class = "PALADIN"; W.power[9] = 2')
        self.save(secMin=3)
        self.assertFalse(self.lit())
        self.run_lua('W.power[9] = 3')
        self.assertTrue(self.lit())
        # 狂怒戰士沒有次要資源 → 條件永遠不成立
        self.run_lua('W.class = "WARRIOR"; W.spec = 72; NS.InvalidateSlotRules()')
        self.save(secMin=1)
        self.assertFalse(self.lit())
        # 踏風武僧用真氣
        self.run_lua('W.class = "MONK"; W.spec = 269; W.power[12] = 4; NS.InvalidateSlotRules()')
        self.save(secMin=4)
        self.assertTrue(self.lit())

    def test_secondary_max_avoids_overcap(self):
        self.save(secMax=4)
        self.run_lua('W.power[4] = 5')
        self.assertFalse(self.lit())
        self.run_lua('W.power[4] = 2')
        self.assertTrue(self.lit())

    def test_charges(self):
        self.save(minCharges=2)
        self.run_lua('W.charges[2098] = { currentCharges = 1 }')
        self.assertFalse(self.lit())
        self.run_lua('W.charges[2098] = { currentCharges = 2 }')
        self.assertTrue(self.lit())

    def test_target_hp_execute(self):
        self.save(tgtHpBelow=20)
        self.run_lua('W.thp = 50')
        self.assertFalse(self.lit())
        self.run_lua('W.thp = 19')
        self.assertTrue(self.lit())
        self.run_lua('W.target = false')
        self.assertFalse(self.lit())

    def test_buff_has_missing_and_stacks(self):
        self.save(buffId=13877, buffMode='missing')
        self.assertTrue(self.lit())
        self.run_lua('W.auras[13877] = { applications = 0 }')
        self.assertFalse(self.lit())
        self.save(buffId=344179, buffStacks=5)
        self.run_lua('W.auras[344179] = { applications = 4 }')
        self.assertFalse(self.lit())
        self.run_lua('W.auras[344179] = { applications = 5 }')
        self.assertTrue(self.lit())

    def test_glow_and_stealth(self):
        self.save(requireGlow=True)
        self.assertFalse(self.lit())
        self.run_lua('W.overlay[2098] = true')
        self.assertTrue(self.lit())
        self.save(stealthOnly=True)
        self.assertFalse(self.lit())
        self.run_lua('W.stealth = true')
        self.assertTrue(self.lit())

    def test_no_move_for_cast_time_skills(self):
        """讀條技設「移動中不放」：站著亮、移動時熄（理由顯示移動中）、觸發瞬發（發光）時移動也亮；讀不到速度不擋。"""
        self.run_lua('W.speed = 0; function GetUnitSpeed() return W.speed end')
        self.save(noMove=True)
        self.assertEqual(self.evaluate(), (True, '就緒'))
        self.run_lua('W.speed = 7')
        lit, reason = self.evaluate()
        self.assertFalse(lit)
        self.assertIn('移動中', reason)
        self.run_lua('W.overlay[2098] = true')
        self.assertTrue(self.lit())
        self.run_lua('W.overlay[2098] = nil; W.speed = SECRET')
        self.assertTrue(self.lit(), '讀不到移動速度時不擋')
        self.save()
        self.run_lua('W.speed = 7')
        self.assertTrue(self.lit(), '沒設這個條件的格子移動中照常亮')

    # ---- 讀不到（秘密值）----
    def test_secret_blocks_by_default_and_ignore_policy(self):
        self.run_lua('W.power[3] = SECRET')
        self.save(pwrMin=40)
        self.assertFalse(self.lit(), '預設：讀不到就不亮燈')
        self.save(pwrMin=40, unknownPolicy='ignore')
        self.assertTrue(self.lit(), '忽略：讀不到時跳過這個條件')
        self.run_lua('W.power[3] = 10')
        self.assertFalse(self.lit(), '讀得到時仍照條件判斷')

    def test_secret_target_hp_and_charges(self):
        self.run_lua('W.thp = SECRET; W.charges[2098] = { currentCharges = SECRET }')
        self.save(tgtHpBelow=20, minCharges=1)
        self.assertFalse(self.lit())
        self.save(tgtHpBelow=20, minCharges=1, unknownPolicy='ignore')
        self.assertTrue(self.lit())

    def test_tag_and_live_values(self):
        self.save(pwrMin=40, secMin=5, buffId=13877, buffMode='missing', unknownPolicy='ignore')
        tag = self.ab.formatSlotRuleTag(self.g.DB.actionBar, 1)
        for word in ('主>=40', '次>=5', '缺增益', '讀不到忽略'):
            self.assertIn(word, tag)
        self.run_lua('W.power[3] = SECRET; W.power[4] = 3')
        text = self.ab.describeLiveValues(1, 13877)
        self.assertIn('讀不到', text)
        self.assertIn('連擊點', text)

    # ---- /eab probe ----
    def test_probe_counts_idle_and_combat(self):
        self.run_lua('W.power[3] = 50; W.power[4] = 2; W.powerMax[3] = 100; W.auraList = { { spellId = 1126, applications = 0 } }')
        self.g.NS.StartSecretProbe(10)
        self.run_lua('W.tick()')
        self.run_lua('W.combat = true; W.power[3] = SECRET; W.auras[1126] = SECRET; W.tick()')
        self.g.NS.StopSecretProbe(True)
        res = self.g.DB.secretProbe.results
        self.assertEqual(res.power.idle, 'readable')
        self.assertEqual(res.power.combat, 'secret')
        self.assertEqual(res.secondary.combat, 'readable')
        self.assertEqual(res.auraById.combat, 'secret')
        self.assertEqual(self.g.DB.secretProbe.specID, 260)


class EabSyncSpecRulesTest(unittest.TestCase):
    """Python 端讀設定檔時要跟插件一樣：專精專用 → 舊版共用 → 預設。"""

    SAVED = '''ESP32AssistBlocksDB = {
["actionBar"] = {
["y"] = 194, ["startX"] = 24, ["stepX"] = 28, ["enabled"] = true,
["slotRules"] = { [2] = { ["enabled"] = false, }, [3] = { ["enabled"] = false, }, },
["specRules"] = { [260] = { [1] = { ["enabled"] = false, ["pwrMin"] = 40, }, [3] = false, }, },
},
["playerSnapshot"] = { ["ROGUE"] = { ["specID"] = 260, ["level"] = 80, ["specName"] = "暴徒", }, },
["secretProbe"] = { ["specID"] = 260, ["results"] = { ["power"] = { ["combat"] = "readable", }, }, },
}
'''

    def test_effective_rules_and_node_patches(self):
        import tempfile
        import eab_sync
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / 'ESP32AssistBlocks.lua'
            p.write_text(self.SAVED, encoding='utf-8')
            data = eab_sync.load_eab_sync('rogue', saved_vars_path=p)
        rules = data['slot_rules']
        self.assertEqual(rules[1]['pwrMin'], 40)          # 專精專用
        self.assertFalse(rules[2]['enabled'])             # 沿用舊版共用
        self.assertNotIn(3, rules)                        # 此專精明確還原預設
        patches = data['node_patches']
        self.assertFalse(patches['Skill_1']['enabled'])
        self.assertFalse(patches['Skill_2']['enabled'])
        self.assertTrue(patches['Skill_3']['enabled'])
        self.assertEqual(data['secret_probe']['results']['power']['combat'], 'readable')

    def test_other_spec_falls_back_to_legacy(self):
        import eab_sync
        ab = {'slotRules': {1: {'enabled': False}}, 'specRules': {261: {1: {'pwrMin': 5}}}}
        self.assertFalse(eab_sync.effective_slot_rules(ab, 260)[1]['enabled'])
        self.assertEqual(eab_sync.effective_slot_rules(ab, 261)[1]['pwrMin'], 5)
        self.assertEqual(eab_sync.effective_slot_rules({}, 0), {})


if __name__ == '__main__':
    unittest.main()
