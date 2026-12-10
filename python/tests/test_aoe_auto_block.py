"""自動群怪不用進遊戲設定：Python 指定 /eab「附近敵人數」色塊，插件套用配置時寫入。"""
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import aoe_mode  # noqa: E402
import class_logic_presets as clp  # noqa: E402
import eab_sync  # noqa: E402
import game_bindings as gb  # noqa: E402

ADDON_DIR = Path(__file__).resolve().parents[2] / 'wow-addon' / 'ESP32AssistBlocks'

try:
    from lupa import luajit21 as lupa_rt
except ImportError:
    lupa_rt = None


def sv_text(blocks: str) -> str:
    return 'ESP32AssistBlocksDB = {\n["classes"] = {\n["PALADIN"] = {\n["blocks"] = {\n' + blocks + '\n},\n},\n},\n}\n'


class ChooseBlockTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.sv = self.tmp / 'ESP32AssistBlocks.lua'

    def write(self, blocks):
        self.sv.write_text(sv_text(blocks), encoding='utf-8')

    def test_no_saved_variables_uses_snare_default(self):
        blk = eab_sync.choose_enemy_count_block('paladin', self.tmp / 'missing.lua')
        self.assertEqual((blk['block'], blk['x'], blk['y'], blk['b']), ('snare', 360, 166, 255))
        self.assertFalse(blk['configured'])

    def test_existing_enemy_count_block_wins(self):
        self.write('["cd1"] = { ["enabled"] = true, ["x"] = 220, ["y"] = 166, ["logicKey"] = "enemy_count", ["pct"] = 5 },')
        blk = eab_sync.choose_enemy_count_block('paladin', self.sv)
        self.assertEqual((blk['block'], blk['param'], blk['configured']), ('cd1', 5, True))

    def test_skips_used_blocks_and_keeps_moved_position(self):
        self.write('["snare"] = { ["enabled"] = true, ["x"] = 360, ["y"] = 166 },\n'
                   '["cd1"] = { ["enabled"] = false, ["x"] = 220, ["y"] = 166, ["customName"] = "我的" },\n'
                   '["proc2"] = { ["enabled"] = false, ["x"] = 500, ["y"] = 40 },')
        blk = eab_sync.choose_enemy_count_block('paladin', self.sv)
        self.assertEqual((blk['block'], blk['x'], blk['y']), ('proc2', 500, 40))

    def test_reuses_python_marked_block(self):
        self.write('["snare"] = { ["enabled"] = false, ["x"] = 360, ["y"] = 166 },\n'
                   '["selfbuff"] = { ["enabled"] = false, ["x"] = 332, ["y"] = 166, ["customName"] = "Python 自動群怪" },')
        self.assertEqual(eab_sync.choose_enemy_count_block('paladin', self.sv)['block'], 'selfbuff')

    def test_required_blocks_on_and_off(self):
        on = {'aoe_mode': aoe_mode.validate({'enabled': True, 'auto_detect': True, 'auto_min_enemies': 4})}
        blocks, notes = gb.required_blocks(on, 'paladin', self.tmp / 'missing.lua')
        self.assertEqual(blocks, [{'key': 'snare', 'logicKey': 'enemy_count', 'pct': 4, 'enabled': True,
                                   'customName': eab_sync.PYTHON_AOE_BLOCK_NAME}])
        self.assertIn('≥4 隻', notes[0])
        # 關閉後：只熄掉 Python 之前指定的那格
        self.write('["snare"] = { ["enabled"] = true, ["x"] = 360, ["y"] = 166, ["logicKey"] = "enemy_count", '
                   '["pct"] = 4, ["customName"] = "Python 自動群怪" },')
        off = {'aoe_mode': aoe_mode.validate({'enabled': True, 'auto_detect': False})}
        blocks, _ = gb.required_blocks(off, 'paladin', self.sv)
        self.assertEqual(blocks, [{'key': 'snare', 'logicKey': 'enemy_count', 'enabled': False}])
        # 使用者自己設的（沒有 Python 標記）不會被關掉
        self.write('["cd1"] = { ["enabled"] = true, ["x"] = 220, ["y"] = 166, ["logicKey"] = "enemy_count" },')
        self.assertEqual(gb.required_blocks(off, 'paladin', self.sv)[0], [])

    def test_already_configured_same_count_keeps_user_name(self):
        self.write('["cd1"] = { ["enabled"] = true, ["x"] = 220, ["y"] = 166, ["logicKey"] = "enemy_count", ["pct"] = 3 },')
        on = {'aoe_mode': aoe_mode.validate({'enabled': True, 'auto_detect': True})}
        blocks, _ = gb.required_blocks(on, 'paladin', self.sv)
        self.assertEqual(blocks, [{'key': 'cd1', 'logicKey': 'enemy_count', 'pct': 3, 'enabled': True}])

    def test_min_enemies_validated(self):
        self.assertEqual(aoe_mode.validate(None)['auto_min_enemies'], 3)
        with self.assertRaises(ValueError):
            aoe_mode.validate({'auto_min_enemies': 1})
        with self.assertRaises(ValueError):
            aoe_mode.validate({'auto_min_enemies': 11})

    def test_pending_lua_has_eab_blocks(self):
        lua = clp.render_pending_bar_lua('paladin', 'retribution', 90, [], {}, 't', 'tok', eab_blocks=[
            {'key': 'snare', 'logicKey': 'enemy_count', 'pct': 3, 'enabled': True, 'customName': 'Python 自動群怪'}])
        self.assertIn('eabBlocks = {', lua)
        self.assertIn('{ key = "snare", logicKey = "enemy_count", enabled = true, pct = 3, customName = "Python 自動群怪" }', lua)


HARNESS = r'''
local function stub()
  local o = {}
  return setmetatable(o, {__index = function(t, k) local v = stub(); rawset(t, k, v); return v end,
                          __call = function() return stub() end})
end
FRAMES = {}
CreateFrame = function(kind, name)
  local f = stub()
  rawset(f, "SetScript", function(self, what, fn) rawset(self, "on" .. what, fn) end)
  FRAMES[#FRAMES + 1] = f
  return f
end
Enum = { PowerType = { Mana = 0, Rage = 1, Focus = 2, Energy = 3, ComboPoints = 4, Runes = 5, RunicPower = 6,
  SoulShards = 7, LunarPower = 8, HolyPower = 9, Maelstrom = 11, Chi = 12, Insanity = 13, ArcaneCharges = 16,
  Fury = 17, Pain = 18, Essence = 19 } }
UnitClass = function() return "聖騎士", "PALADIN", 2 end
GetSpecialization = function() return 3 end
GetSpecializationInfo = function() return 70, "懲戒" end
GetScreenWidth = function() return 1920 end
GetScreenHeight = function() return 1080 end
GetPhysicalScreenSize = function() return 1920, 1080 end
InCombatLockdown = function() return false end
GetActionBarPage = function() return 1 end
ClearCursor = function() end
GetCursorInfo = function() return nil end
C_Spell = { PickupSpell = function() end }
print = function() end
UIParent = { GetWidth = function() return 1920 end, GetHeight = function() return 1080 end,
             GetEffectiveScale = function() return 1 end }
issecretvalue = function() return false end
ESP32AssistBlocksDB = {}
ESP32AssistBlocksCharDB = {}
setmetatable(_G, {__index = function(t, k) local s = stub(); rawset(t, k, s); return s end})
'''


@unittest.skipUnless(lupa_rt, '需要 lupa 的 LuaJIT 版本')
class AddonAppliesBlocksTest(unittest.TestCase):
    """載入整個插件（假 WoW API），確認 Pending 的 eabBlocks 會寫進 /eab 色塊設定。"""

    def load_addon(self, pending_src):
        lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        lua.execute(HARNESS)
        ns = lua.table()
        load = lua.eval('function(src, name) local fn, err = loadstring(src, name); if not fn then error(err) end; return fn end')
        toc = [x.strip() for x in (ADDON_DIR / 'ESP32AssistBlocks.toc').read_text(encoding='utf-8').splitlines()
               if x.strip().endswith('.lua')]
        for name in toc:
            src = pending_src if name == 'ESP32AssistBlocks_Pending.lua' else (ADDON_DIR / name).read_text(encoding='utf-8')
            load(src, name)('ESP32AssistBlocks', ns)
        for f in list(lua.globals().FRAMES.values()):
            if f.onOnEvent:
                try:
                    f.onOnEvent(f, 'ADDON_LOADED', 'ESP32AssistBlocks')
                except lupa_rt.LuaError:
                    pass   # 色塊資料在 ensureDB() 已建好；之後建立畫面的繪圖 API 假物件做不出來，不影響本測試
        self.assertIsNotNone(lua.globals().ESP32AssistBlocksDB.classes.PALADIN)
        return lua, ns

    def test_apply_pending_sets_enemy_count_block(self):
        pending = clp.render_pending_bar_lua('paladin', 'retribution', 90, [], {}, 't', 'TOK1', spec_wow_id=70,
                                             eab_blocks=[{'key': 'snare', 'logicKey': 'enemy_count', 'pct': 4,
                                                          'enabled': True, 'customName': 'Python 自動群怪'}])
        lua, ns = self.load_addon(pending)
        blk = lua.globals().ESP32AssistBlocksDB.classes.PALADIN.blocks.snare
        self.assertFalse(blk.enabled)                       # 預設沒啟用
        ns.ApplyPendingBarLayout()
        self.assertTrue(blk.enabled)
        self.assertEqual(blk.logicKey, 'enemy_count')
        self.assertEqual(blk.pct, 4)
        self.assertEqual(blk.customName, 'Python 自動群怪')

    def test_ignores_heartbeat_and_unknown_logic(self):
        lua, ns = self.load_addon('local _, NS = ...')
        req = lua.eval('{ { key = "heartbeat", logicKey = "enemy_count", enabled = true },'
                       '  { key = "cd1", logicKey = "bogus", enabled = true } }')
        done = ns.ApplyPythonBlocks(req)
        self.assertEqual(len(list(done.values())), 0)
        blocks = lua.globals().ESP32AssistBlocksDB.classes.PALADIN.blocks
        self.assertIsNone(blocks.heartbeat.logicKey)
        self.assertFalse(blocks.cd1.enabled)


if __name__ == '__main__':
    unittest.main()
