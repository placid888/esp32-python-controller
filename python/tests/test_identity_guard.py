"""角色身分比對：插件身分色塊的編解碼，以及職業／專精不符時偵測器不送鍵。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import os
import sys
import unittest

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import identity_guard as ig  # noqa: E402
from detector import DetectorWorker  # noqa: E402
from profile_store import default_nodes  # noqa: E402

ADDON = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                     'wow-addon', 'ESP32AssistBlocks', 'ESP32AssistBlocks_Identity.lua')
GREEN, RED, WHITE, BLACK = (0, 255, 0), (255, 0, 0), (255, 255, 255), (0, 0, 0)


def render_row(cells, jitter=0):
    """把 56 格畫成 1 像素高的 RGB 列（每格 4 像素），可加入少量顏色誤差。"""
    row = np.zeros((1, ig.CELLS * ig.CELL_W, 3), dtype=np.uint8)
    for i, c in enumerate(cells):
        for k in range(ig.CELL_W):
            row[0, i * ig.CELL_W + k] = [max(0, min(255, v * 85 + jitter)) for v in c]
    return row


class CodecTest(unittest.TestCase):
    def test_roundtrip_chinese_name_and_hero(self):
        cells = ig.encode_cells(4, 259, 80, '死亡使者', '測試角色')
        ident = ig.decode_cells(cells)
        self.assertEqual(ident['class'], 'rogue')
        self.assertEqual(ident['spec'], 'assassination')
        self.assertEqual(ident['level'], 80)
        self.assertEqual(ident['hero'], '死亡使者')
        self.assertEqual(ident['name'], '測試角色')

    def test_long_names_truncate_on_char_boundary(self):
        cells = ig.encode_cells(5, 257, 20, '超長英雄天賦名稱測試', '一二三四五六七八九十')
        ident = ig.decode_cells(cells)
        self.assertEqual(ident['hero'], '超長英雄')          # 12 bytes = 4 個中文字
        self.assertTrue('一二三四五六七八九十'.startswith(ident['name']))
        self.assertGreater(len(ident['name']), 0)
        self.assertNotIn('�', ident['name'] + ident['hero'])

    def test_corruption_rejected(self):
        cells = ig.encode_cells(4, 259, 80, '', 'Abc')
        bad = list(cells)
        c = bad[10]
        bad[10] = ((c[0] + 1) % 4, c[1], c[2])
        self.assertIsNone(ig.decode_cells(bad))
        self.assertIsNone(ig.decode_cells([None] * ig.CELLS))
        self.assertIsNone(ig.decode_cells([(0, 0, 0)] * ig.CELLS))

    def test_quantize_tolerance(self):
        self.assertEqual(ig.quantize((90, 160, 250), 30), (1, 2, 3))
        self.assertIsNone(ig.quantize((128, 0, 0), 30))  # 介於兩階之間：不可靠

    def test_starter_spec_compares_class_only(self):
        ident = ig.decode_cells(ig.encode_cells(4, 1453, 5, '', 'Low'))
        self.assertTrue(ident['starter_spec'])
        self.assertEqual(ig.compare(ident, 'rogue', 'outlaw'), (True, 'class_only'))
        self.assertEqual(ig.compare(ident, 'priest', 'holy')[0], False)

    def test_compare(self):
        ident = ig.decode_cells(ig.encode_cells(5, 257, 20, '', 'P'))
        self.assertEqual(ig.compare(ident, 'priest', 'holy'), (True, 'ok'))
        self.assertEqual(ig.compare(ident, 'priest', 'shadow'), (False, 'spec'))
        self.assertEqual(ig.compare(ident, 'rogue', 'outlaw'), (False, 'class'))

    def test_all_spec_ids_map_to_registry(self):
        import class_registry
        for spec_id, (cls, spec) in ig.SPEC_ID_TO_KEY.items():
            self.assertEqual(class_registry.spec_definition(cls, spec).id, spec, spec_id)


@unittest.skipUnless(__import__('importlib').util.find_spec('lupa'), 'lupa 未安裝')
class AddonEncoderMatchesPythonTest(unittest.TestCase):
    """用 LuaJIT 執行真正的插件檔，確認插件畫出的顏色 Python 解得回來。"""

    def setUp(self):
        try:
            from lupa import luajit21 as rt   # 與魔獸相同：Lua 5.1 語法＋bit 函式庫
        except ImportError:
            self.skipTest('需要 lupa 的 LuaJIT 版本')
        self.lua = rt.LuaRuntime(unpack_returned_tuples=True)
        self.lua.execute('''
            CreateFrame = function()
                local f = {}
                f.RegisterEvent = function() end
                f.SetScript = function() end
                return f
            end
            pcall = pcall
            C_Item = nil
        ''')
        with open(ADDON, encoding='utf-8') as fh:
            src = fh.read()
        chunk = self.lua.eval('function(src) return loadstring(src) end')(src)
        self.ns = self.lua.table()
        chunk('ESP32AssistBlocks', self.ns)

    def lua_cells(self, *args):
        t = self.ns.IdentityBuildCells(*args)
        return [tuple(int(t[i][j]) for j in (1, 2, 3)) for i in range(1, ig.CELLS + 1)]

    def test_same_cells_as_python(self):
        for args in [(4, 259, 80, '死亡使者', '測試角色'), (5, 257, 20, '', 'Holypriest'),
                     (12, 1480, 90, '血魔殺手', '超長的角色名稱測試名稱'), (4, 1453, 1, '', '')]:
            lua_args = (args[0], args[1], args[2], args[3], args[4])
            self.assertEqual(self.lua_cells(*lua_args), ig.encode_cells(*args), args)
            self.assertIsNotNone(ig.decode_cells(self.lua_cells(*lua_args)))

    def test_loot_cells_match(self):
        for args in [(1, 3, 2, 210790, '金鱗鱘魚'), (255, 1, 1, 6303, '超長的物品名稱一二三四五六七八九十'), (7, 0, 300, 1, '')]:
            t = self.ns.LootBuildCells(*args)
            lua = [tuple(int(t[i][j]) for j in (1, 2, 3)) for i in range(1, ig.CELLS + 1)]
            self.assertEqual(lua, ig.encode_loot_cells(*args), args)
            got = ig.decode_loot_cells(lua)
            self.assertEqual((got['seq'], got['quality'], got['qty'], got['item_id']), args[:4])
            self.assertTrue(args[4].startswith(got['name']))

    def test_parse_loot_message(self):
        parse = self.ns.ParseLootMessage
        r = parse('你拾取了物品：|cnIQ3:|Hitem:210790::::::::80:::::|h[金鱗鱘魚]|h|rx2。')
        self.assertEqual((int(r[0]), r[1], int(r[2]), int(r[3])), (210790, '金鱗鱘魚', 2, 3))
        r = parse('你拾取了物品：|cff1eff00|Hitem:6303::::::::20:::::|h[生鮮的彩鰭魚]|h|r。')
        self.assertEqual((int(r[0]), r[1], int(r[2]), int(r[3])), (6303, '生鮮的彩鰭魚', 1, 2))
        self.assertIsNone(parse('你獲得了 3 銀幣。'))

    def test_drag_round_trip_keeps_position(self):
        """解鎖拖曳：把框拖到某處放開，存下的 X／Y 要對應色塊真正的位置。"""
        self.lua.execute('''
            local function stub()
                local o = {}
                return setmetatable(o, { __index = function(t, k)
                    return function(self, ...) return nil end
                end })
            end
            CreateFrame = function(_, name)
                local f = stub()
                f.scripts = {}
                f.SetScript = function(self, k, fn) self.scripts[k] = fn end
                f.CreateTexture = function() return stub() end
                f.CreateFontString = function() return stub() end
                f.SetPoint = function(self, p, rel, rp, x, y) self.px, self.py = x, y end
                f.GetLeft = function(self) return self.dropLeft end
                f.GetTop = function(self) return self.dropTop end
                if name == "EAB_IdentityDragHandle" then DRAG = f end
                return f
            end
            UIParent = stub()
            UIParent.GetHeight = function() return 1080 end
            ESP32AssistBlocksDB = {}
            print = function() end
        ''')
        self.ns.PhysToUi = self.lua.eval('function(x, y) return x, y end')
        self.ns.UiToPhys = self.lua.eval('function(x, y) return math.floor(x + 0.5), math.floor(y + 0.5) end')
        self.assertTrue(self.ns.SetIdentityStripUnlocked(True))
        drag = self.lua.globals().DRAG
        # 拖到左上角 (100, 300)：UI 座標的 top 由下往上算
        drag.dropLeft = 100
        drag.dropTop = 1080 - 300
        drag.scripts.OnDragStop(drag)
        cfg = self.lua.globals().ESP32AssistBlocksDB.identityStrip
        self.assertEqual((int(cfg.x), int(cfg.y)), (100 + 6, 300 + 6 + 4))
        self.ns.SetIdentityStripPos(412, 166)
        self.assertEqual((int(cfg.x), int(cfg.y)), (412, 166))

    def test_overlap_warning(self):
        self.lua.execute('ESP32AssistBlocksDB = { identityStrip = { enabled = true, x = 21, y = 160 } }')
        rects = self.lua.eval('''function()
            return { { name = "進戰狀態 (Combat)", x = 14, y = 156, w = 20, h = 20 },
                     { name = "心跳閃爍 (Heartbeat)", x = 380, y = 154, w = 24, h = 24 } } end''')
        self.ns.ListOccupiedRects = rects
        self.assertEqual(self.ns.IdentityStripOverlaps(), '進戰狀態 (Combat)')
        self.lua.execute('ESP32AssistBlocksDB.identityStrip.x = 412; ESP32AssistBlocksDB.identityStrip.y = 166')
        self.assertIsNone(self.ns.IdentityStripOverlaps())   # 預設位置緊貼心跳右側但不重疊

    def test_crc_matches(self):
        data = self.lua.table(0x45, 1, 3, 4, 0, 1)
        self.assertEqual(self.ns.IdentityCrc8(data), ig.crc8(bytes([0x45, 1, 3, 4, 0, 1])))


class StripConfigFromSavedVariablesTest(unittest.TestCase):
    def test_reads_position(self):
        import tempfile
        import eab_sync
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'ESP32AssistBlocks.lua')
            with open(p, 'w', encoding='utf-8') as fh:
                fh.write('ESP32AssistBlocksDB = {\n["identityStrip"] = {\n["enabled"] = true,\n'
                         '["x"] = 500,\n["y"] = 180,\n},\n}\n')
            cfg = eab_sync.identity_strip_config(p)
            self.assertEqual(cfg, {'enabled': True, 'x': 500, 'y': 180})
            self.assertEqual(ig.validate(cfg)['x'], 500)
            with open(p, 'w', encoding='utf-8') as fh:
                fh.write('ESP32AssistBlocksDB = {\n}\n')
            self.assertEqual(eab_sync.identity_strip_config(p), {})
            self.assertEqual(eab_sync.identity_strip_config(os.path.join(d, 'missing.lua')), {})


class HeartbeatPositionTest(unittest.TestCase):
    def test_reads_moved_heartbeat(self):
        import tempfile
        import eab_sync
        import heartbeat_guard
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'ESP32AssistBlocks.lua')
            with open(p, 'w', encoding='utf-8') as fh:
                fh.write('ESP32AssistBlocksDB = {\n["classes"] = {\n["PRIEST"] = {\n["blocks"] = {\n'
                         '["heartbeat"] = {\n["enabled"] = true,\n["x"] = 640,\n["y"] = 120,\n},\n},\n},\n},\n}\n')
            self.assertEqual(eab_sync.block_position('priest', 'heartbeat', p), (640, 120))
            self.assertIsNone(eab_sync.block_position('rogue', 'heartbeat', p))
            cfg = heartbeat_guard.validate({'x': 640, 'y': 120})
            self.assertEqual((cfg['x'], cfg['y']), (640, 120))


class FakeVision:
    def __init__(self):
        self.cells = None
        self.jitter = 0

    def grab_roi_rgb(self, left, top, width, height):
        if self.cells is None:
            return np.zeros((1, width, 3), dtype=np.uint8)
        return render_row(self.cells, self.jitter)


class MonitorTest(unittest.TestCase):
    def setUp(self):
        self.t = [0.0]
        self.vision = FakeVision()
        self.mon = ig.IdentityMonitor(None, 'rogue', 'assassination', clock=lambda: self.t[0])

    def step(self):
        self.t[0] += 0.3
        return self.mon.observe(self.vision)

    def test_unknown_does_not_block(self):
        blocked, _, events = self.step()
        self.assertFalse(blocked)
        self.assertEqual([e['event'] for e in events], ['IDENTITY_UNKNOWN'])
        self.assertEqual(self.step()[2], [])  # 只提醒一次

    def test_match_then_mismatch_needs_two_reads(self):
        self.vision.cells = ig.encode_cells(4, 259, 80, '', 'Rog')
        self.vision.jitter = 12
        blocked, _, events = self.step()
        self.assertFalse(blocked)
        self.assertEqual(events[0]['event'], 'IDENTITY_OK')
        self.vision.cells = ig.encode_cells(5, 257, 20, '', 'Pri')
        self.assertFalse(self.step()[0])           # 第一次不符先不擋
        blocked, _, events = self.step()
        self.assertTrue(blocked)
        self.assertEqual(events[0]['event'], 'IDENTITY_MISMATCH')
        self.assertEqual(events[0]['reason'], 'class')
        self.vision.cells = None                    # 色塊被擋住：維持暫停
        self.assertTrue(self.step()[0])
        self.vision.cells = ig.encode_cells(4, 259, 80, '', 'Rog')
        blocked, _, events = self.step()
        self.assertFalse(blocked)
        self.assertTrue(events[0]['recovered'])

    def test_throttled(self):
        self.vision.cells = ig.encode_cells(4, 259, 80, '', 'Rog')
        self.step()
        blocked, detail, events = self.mon.observe(self.vision)  # 同一時間再呼叫：不重讀
        self.assertIsNone(detail)
        self.assertEqual(events, [])


class DetectorIdentityGateTest(unittest.TestCase):
    """真實 DetectorWorker：身分不符時一個鍵都不送，並送一次 release_all。"""

    def make(self):
        clock = [50.0]
        nodes = default_nodes()
        for name, n in nodes.items():
            if name.startswith('Skill_'):
                n['enabled'] = name == 'Skill_1'
                n['min_delay'] = n['max_delay'] = 1
        nodes['Node_Mark']['enabled'] = False
        pos = {(n['x'], n['y']): name for name, n in nodes.items()}
        vision = FakeVision()

        def color_at(x, y):
            name = pos.get((x, y))
            if name == 'Node_Target':
                return WHITE
            if name == 'Node_Combat':
                return RED
            if name and name.startswith('Skill_'):
                return GREEN
            return BLACK
        vision.get_region_rgb = lambda x, y, size=1: [color_at(x, y)] * (size * size)
        sent, events = [], []

        def sender(cmd, source_node=None, schedule=None):
            sent.append((round(clock[0], 3), cmd.get('action'), source_node))
            return 1
        worker = DetectorWorker(nodes, sender, lambda: vision, clock=lambda: clock[0],
                                heartbeat_guard={'enabled': False},
                                expected_identity={'class': 'rogue', 'spec': 'assassination'})

        def run(seconds):
            end = clock[0] + seconds
            while clock[0] < end:
                worker.step(vision)
                while not worker.events.empty():
                    ev = worker.events.get_nowait()
                    if ev['event'].startswith('IDENTITY'):
                        events.append(ev['event'])
                clock[0] += 0.01
        return worker, vision, sent, events, run

    def test_mismatch_blocks_and_releases_once(self):
        worker, vision, sent, events, run = self.make()
        vision.cells = ig.encode_cells(4, 259, 80, '', 'Rog')
        run(1.0)
        before = len([s for s in sent if s[1] == 'tap'])
        self.assertGreater(before, 0)
        vision.cells = ig.encode_cells(4, 261, 80, '', 'Rog')   # 遊戲裡換成敏銳
        start = vision and worker.clock()
        run(2.0)
        late = [s for s in sent if s[1] == 'tap' and s[0] > start + 0.6]
        self.assertEqual(late, [], '身分不符後仍有送鍵')
        releases = [s for s in sent if s[1] == 'release_all']
        self.assertEqual(len(releases), 1)
        self.assertEqual(releases[0][2], 'Identity_Guard')
        self.assertIn('IDENTITY_MISMATCH', events)
        self.assertEqual(worker.identity.state, 'mismatch')

    def test_no_strip_keeps_sending(self):
        _, vision, sent, events, run = self.make()
        run(1.0)
        self.assertGreater(len([s for s in sent if s[1] == 'tap']), 0)
        self.assertEqual(events, ['IDENTITY_UNKNOWN'])


if __name__ == '__main__':
    unittest.main()
