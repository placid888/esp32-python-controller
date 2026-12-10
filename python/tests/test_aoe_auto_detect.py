"""自動判別群怪：插件敵人計數（LuaJIT 模擬名條）、/eab 色塊查找、Python 狀態機進出與手動優先。"""

import os
import re
import tempfile
import unittest

import aoe_mode
import eab_sync

try:
    import lupa.luajit21 as lupa_rt
except ImportError:  # pragma: no cover
    lupa_rt = None

ADDON = os.path.join(os.path.dirname(__file__), '..', '..', 'wow-addon', 'ESP32AssistBlocks', 'ESP32AssistBlocks.lua')


class Clock:
    def __init__(self):
        self.t = 100.0

    def __call__(self):
        return self.t


def _ctrl(**over):
    cfg = {'enabled': True, 'auto_detect': True, 'auto_x': 360, 'auto_y': 166,
           'skill_priority': ['Skill_5', 'Skill_6']}
    cfg.update(over)
    clock = Clock()
    return aoe_mode.AoeTargetController(cfg, clock=clock), clock


class AutoStateMachineTest(unittest.TestCase):
    def step(self, ctrl, clock, lit, ms):
        """lit 狀態維持 ms 毫秒（每 50ms 觀察一次）。"""
        end = clock.t + ms / 1000.0
        while clock.t < end - 1e-9:
            clock.t = round(clock.t + 0.05, 6)
            ctrl.observe_auto(lit)

    def test_enter_after_hold_and_exit_after_dark(self):
        ctrl, clock = _ctrl()
        ctrl.observe_auto(True)
        self.step(ctrl, clock, True, 400)
        self.assertFalse(ctrl.is_active())                 # 還沒滿 500ms
        self.step(ctrl, clock, True, 150)
        self.assertTrue(ctrl.is_active())
        # 先 AoE 白名單，再接單體順序（AoE 技能都在冷卻時不會卡住）
        self.assertEqual(ctrl.active_skill_priority(['Skill_1']), ('Skill_5', 'Skill_6', 'Skill_1'))
        self.step(ctrl, clock, False, 2500)
        self.assertTrue(ctrl.is_active())                  # 熄不到 3 秒不切回
        self.step(ctrl, clock, False, 600)
        self.assertFalse(ctrl.is_active())
        self.assertEqual(ctrl.status_snapshot()['last_reason'], 'auto_detect_exit')

    def test_brief_flicker_does_not_switch(self):
        ctrl, clock = _ctrl()
        for _ in range(5):
            self.step(ctrl, clock, True, 200)
            self.step(ctrl, clock, False, 100)
        self.assertFalse(ctrl.is_active())

    def test_manual_on_is_never_auto_closed(self):
        ctrl, clock = _ctrl()
        ctrl.toggle('hotkey')
        self.step(ctrl, clock, False, 10000)
        self.assertTrue(ctrl.is_active())

    def test_manual_off_while_lit_waits_for_dark(self):
        ctrl, clock = _ctrl()
        self.step(ctrl, clock, True, 600)
        self.assertTrue(ctrl.is_active())
        ctrl.toggle('hotkey')                              # 玩家覺得不該群怪，手動關掉
        self.step(ctrl, clock, True, 3000)
        self.assertFalse(ctrl.is_active())                 # 色塊一直亮也不會被自動打開
        self.step(ctrl, clock, False, 200)
        self.step(ctrl, clock, True, 600)
        self.assertTrue(ctrl.is_active())                  # 熄過一次後恢復自動

    def test_requires_aoe_enabled_and_auto_on(self):
        for over in ({'enabled': False}, {'auto_detect': False}):
            ctrl, clock = _ctrl(**over)
            self.step(ctrl, clock, True, 1000)
            self.assertFalse(ctrl.is_active(), over)
        self.assertFalse(_ctrl(auto_x=-1)[0].auto_detect_ready())

    def test_validate_defaults_and_ranges(self):
        cfg = aoe_mode.validate(None)
        self.assertFalse(cfg['auto_detect'])
        self.assertEqual((cfg['auto_enter_ms'], cfg['auto_exit_ms']), (500, 3000))
        with self.assertRaises(ValueError):
            aoe_mode.validate({'auto_exit_ms': 50})
        with self.assertRaises(ValueError):
            aoe_mode.validate({'auto_detect': 'yes'})

    def test_sample_auto_block(self):
        class V:
            def __init__(self, rgb):
                self.rgb = rgb

            def get_region_rgb(self, x, y, size):
                return [self.rgb] * (size * size)
        cfg = aoe_mode.validate({'auto_detect': True, 'auto_x': 360, 'auto_y': 166, 'auto_r': 0, 'auto_g': 0, 'auto_b': 255})
        self.assertTrue(aoe_mode.sample_auto_block(V((10, 5, 240)), cfg)[0])
        self.assertFalse(aoe_mode.sample_auto_block(V((0, 0, 0)), cfg)[0])


class EabLogicBlockTest(unittest.TestCase):
    def test_finds_enabled_block_with_enemy_count_logic(self):
        sv = '''ESP32AssistBlocksDB = {
  ["classes"] = {
    ["WARRIOR"] = {
      ["blocks"] = {
        ["proc2"] = { ["enabled"] = false, ["x"] = 164, ["y"] = 166, ["logicKey"] = "enemy_count" },
        ["snare"] = { ["enabled"] = true, ["x"] = 361.4, ["y"] = 166, ["logicKey"] = "enemy_count", ["pct"] = 4 },
        ["combat"] = { ["enabled"] = true, ["x"] = 24, ["y"] = 166 },
      },
    },
  },
}
'''
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, 'ESP32AssistBlocks.lua')
            with open(path, 'w', encoding='utf-8') as fh:
                fh.write(sv)
            blk = eab_sync.logic_block('warrior', 'enemy_count', path)
            self.assertEqual(blk, {'block': 'snare', 'x': 361, 'y': 166, 'r': 0, 'g': 0, 'b': 255, 'param': 4})
            self.assertIsNone(eab_sync.logic_block('priest', 'enemy_count', path))

    def test_block_colors_match_addon(self):
        with open(ADDON, encoding='utf-8') as fh:
            src = fh.read()
        for key, r, g, b in re.findall(r'\{ key = "(\w+)",.*?r = ([\d.]+), g = ([\d.]+),\s*b = ([\d.]+)', src):
            if key in eab_sync.BLOCK_COLORS:
                want = tuple(int(round(float(v) * 255)) for v in (r, g, b))
                for got, exp in zip(eab_sync.BLOCK_COLORS[key], want):
                    self.assertLessEqual(abs(got - exp), 1, key)


@unittest.skipUnless(lupa_rt, '需要 lupa 的 LuaJIT 版本')
class AddonEnemyCountTest(unittest.TestCase):
    def setUp(self):
        with open(ADDON, encoding='utf-8') as fh:
            src = fh.read()
        start = src.index('local function countEngagedEnemies()')
        end = src.index('NS.CountEngagedEnemies = countEngagedEnemies')
        self.lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        self.lua.execute('''
            SECRET = setmetatable({}, {})
            function issecretvalue(v) return v == SECRET end
            local function isSecret(v) return issecretvalue(v) end
            UNITS = {}
            C_NamePlate = { GetNamePlates = function()
                local t = {}
                for token in pairs(UNITS) do t[#t + 1] = { namePlateUnitToken = token } end
                return t
            end }
            function UnitExists(u) return UNITS[u] ~= nil end
            function UnitCanAttack(_, u) return UNITS[u].hostile end
            function UnitIsDead(u) return UNITS[u].dead or false end
            function UnitThreatSituation(_, u) return UNITS[u].threat end
            function UnitAffectingCombat(u) return UNITS[u].combat end
        ''' + src[start:end] + '\nCOUNT = countEngagedEnemies\n')

    def count(self, units_lua):
        self.lua.execute('UNITS = ' + units_lua)
        return tuple(self.lua.globals().COUNT())

    def test_counts_only_engaged_living_hostiles(self):
        n = self.count('''{
            nameplate1 = { hostile = true, threat = 0 },              -- 在我的仇恨表上
            nameplate2 = { hostile = true, threat = 3 },
            nameplate3 = { hostile = true, threat = nil, combat = true },  -- 不在仇恨表：不算
            nameplate4 = { hostile = true, threat = 1, dead = true },  -- 死了
            nameplate5 = { hostile = false, threat = 0 },             -- 友方
        }''')
        self.assertEqual(n, (2, 0))

    def test_secret_threat_falls_back_to_combat_then_counts_unknown(self):
        n = self.count('''{
            nameplate1 = { hostile = true, threat = SECRET, combat = true },
            nameplate2 = { hostile = true, threat = SECRET, combat = false },
            nameplate3 = { hostile = true, threat = SECRET, combat = SECRET },
        }''')
        self.assertEqual(n, (2, 1))


if __name__ == '__main__':
    unittest.main()


class DetectorIntegrationTest(unittest.TestCase):
    """真實 DetectorWorker＋模擬畫面：色塊亮滿 0.5 秒後送出的鍵從單體 1 換成群怪白名單 5，熄 3 秒後換回。"""

    def test_switches_priority_from_block(self):
        from detector import DetectorWorker
        from profile_store import default_nodes

        clock = Clock()
        nodes = default_nodes()
        for name, n in nodes.items():
            if name.startswith('Skill_'):
                n['enabled'] = name in ('Skill_1', 'Skill_5')
                n['min_delay'] = n['max_delay'] = 1
        nodes['Node_Mark']['enabled'] = False
        pos = {(n['x'], n['y']): name for name, n in nodes.items()}
        state = {'aoe': False}

        class Screen:
            def get_region_rgb(self, x, y, size=1):
                if (x, y) == (360, 140):
                    c = (0, 0, 255) if state['aoe'] else (0, 0, 0)
                else:
                    name = pos.get((x, y))
                    c = {'Node_Target': (255, 255, 255), 'Node_Combat': (255, 0, 0)}.get(name)
                    if c is None:
                        c = (0, 255, 0) if name and name.startswith('Skill_') else (0, 0, 0)
                return [c] * (size * size)

            def get_pixel_rgb(self, x, y):
                return self.get_region_rgb(x, y, 1)[0]

        screen = Screen()
        sent = []

        def sender(cmd, source_node=None, schedule=None):
            sent.append((round(clock.t, 3), cmd.get('key')))
            return 1

        aoe_cfg = {'enabled': True, 'auto_detect': True, 'auto_x': 360, 'auto_y': 140, 'auto_r': 0, 'auto_g': 0,
                   'auto_b': 255, 'skill_priority': ['Skill_5'], 'auto_tab': False}
        worker = DetectorWorker(nodes, sender, lambda: screen, clock=clock, heartbeat_guard={'enabled': False},
                                aoe_mode=aoe_cfg, skill_priority=['Skill_1', 'Skill_5'])

        def run(seconds):
            start = len(sent)
            end = clock.t + seconds
            while clock.t < end:
                worker.step(screen)
                while not worker.events.empty():
                    worker.events.get_nowait()
                clock.t = round(clock.t + 0.01, 6)
            return [k for _, k in sent[start:]]

        st_keys = run(1.0)
        self.assertIn('1', st_keys)                         # 單體：照一般順序（1 優先，1 鎖住時補 5）
        state['aoe'] = True
        run(0.6)                                             # 亮滿 0.5 秒切群怪
        self.assertTrue(worker.aoe_controller.is_active())
        keys = run(1.0)
        # 群怪：白名單的 5 優先，5 鎖住時接單體順序的 1，不會卡住（單體時則是 1 優先）
        self.assertGreaterEqual(st_keys.count('1'), st_keys.count('5'))
        self.assertGreaterEqual(keys.count('5'), keys.count('1'))
        self.assertIn('1', keys)
        both_ready = [i for i in range(1, len(keys)) if keys[i - 1] != keys[i]]
        self.assertTrue(both_ready)
        state['aoe'] = False
        self.assertIn('5', run(2.5))                        # 熄不到 3 秒仍是群怪（5 仍優先）
        self.assertTrue(worker.aoe_controller.is_active())
        run(0.7)
        self.assertFalse(worker.aoe_controller.is_active())
        self.assertIn('1', run(1.0))                        # 回到單體
