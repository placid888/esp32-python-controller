"""傷害結算色塊：插件（LuaJIT 執行真正的插件檔）與 Python 編碼一致、分頁收齊、紀錄器補寫、戰鬥報告顯示。"""

import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path

import combat_recorder
import combat_report as cr
import damage_strip as ds
import identity_guard as ig

ADDON = os.path.join(os.path.dirname(__file__), '..', '..', 'wow-addon', 'ESP32AssistBlocks', 'ESP32AssistBlocks_Identity.lua')


class CodecTest(unittest.TestCase):
    def test_roundtrip_large_numbers(self):
        cells = ds.encode_cells(9, 2, 3, True, 123_456_789_012, 75.3, [(1752, 9_876_543_210), (2098, 5), (13877, 0)])
        got = ds.decode_cells(cells)
        self.assertEqual((got['seq'], got['page'], got['pages'], got['readable']), (9, 2, 3, True))
        self.assertEqual(got['total'], 123_456_789_012)
        self.assertAlmostEqual(got['duration'], 75.3)
        self.assertEqual(got['spells'], [{'id': 1752, 'amount': 9_876_543_210}, {'id': 2098, 'amount': 5},
                                         {'id': 13877, 'amount': 0}])

    def test_not_confused_with_loot_strip(self):
        self.assertIsNone(ds.decode_cells(ig.encode_loot_cells(1, 1, 1, 1, 'x')))


class CollectorTest(unittest.TestCase):
    def pages(self, seq, spells, total=1000, dur=10.0, readable=True):
        n = max(1, (len(spells) + 2) // 3)
        return [ds.decode_cells(ds.encode_cells(seq, p, n, readable, total, dur, spells[(p - 1) * 3:p * 3]))
                for p in range(1, n + 1)]

    def test_first_seen_is_old_and_pages_collected(self):
        c = ds.Collector()
        for p in self.pages(1, [(1, 10)]):
            self.assertIsNone(c.feed(p))                      # 開始監控時畫面上的舊結算
        p2 = self.pages(2, [(i, 100 - i) for i in range(1, 8)], total=500, dur=20.0)
        self.assertIsNone(c.feed(p2[2]))
        self.assertIsNone(c.feed(p2[0]))
        out = c.feed(p2[1])
        self.assertEqual(out['total'], 500)
        self.assertEqual(out['dps'], 25.0)
        self.assertEqual([s['id'] for s in out['spells']], list(range(1, 8)))
        self.assertIsNone(c.feed(p2[0]))                      # 同一場不重複回報
        self.assertIsNone(c.feed(None))

    def test_unreadable(self):
        c = ds.Collector()
        c.feed(self.pages(1, [])[0])
        out = c.feed(self.pages(2, [], total=0, dur=0, readable=False)[0])
        self.assertFalse(out['readable'])
        self.assertIsNone(out['dps'])


@unittest.skipUnless(__import__('importlib').util.find_spec('lupa'), 'lupa 未安裝')
class AddonMatchesPythonTest(unittest.TestCase):
    def setUp(self):
        try:
            from lupa import luajit21 as rt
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
            SECRET = setmetatable({}, {})
            function issecretvalue(v) return v == SECRET end
            function UnitGUID() return "Player-1" end
            Enum = { DamageMeterSessionType = { Current = 1 }, DamageMeterType = { DamageDone = 0 } }
            DM = { total = 4321, spells = { { spellID = 2098, totalAmount = 1000 }, { spellID = 1752, totalAmount = 3000 } } }
            C_DamageMeter = {
                GetCombatSessionSourceFromType = function(st, t, guid)
                    return { totalAmount = DM.total, combatSpells = DM.spells }
                end,
                GetSessionDurationSeconds = function() return 12.5 end,
            }
        ''')
        with open(ADDON, encoding='utf-8') as fh:
            src = fh.read()
        self.ns = self.lua.table()
        self.lua.eval('function(src) return loadstring(src) end')(src)('ESP32AssistBlocks', self.ns)
        self.ns.IsSecret = self.lua.eval('function(v) return issecretvalue(v) end')

    def cells(self, t):
        return [tuple(int(t[i][j]) for j in (1, 2, 3)) for i in range(1, ig.CELLS + 1)]

    def test_build_cells_match_python(self):
        spells = self.lua.eval('{ { id = 1752, amount = 9876543210 }, { id = 2098, amount = 5 } }')
        lua = self.cells(self.ns.DamageBuildCells(7, 1, 1, True, 123456789012, 75.3, spells))
        self.assertEqual(lua, ds.encode_cells(7, 1, 1, True, 123456789012, 75.3, [(1752, 9876543210), (2098, 5)]))

    def test_read_summary_sorted_and_secret(self):
        readable, total, dur, spells = self.ns.ReadDamageSummary()
        self.assertTrue(readable)
        self.assertEqual((total, dur), (4321, 12.5))
        self.assertEqual([spells[i].id for i in (1, 2)], [1752, 2098])     # 依傷害排序
        self.lua.execute('DM.total = SECRET')
        readable, total, _, _ = self.ns.ReadDamageSummary()
        self.assertFalse(readable)
        self.assertEqual(total, 0)


class RecorderAndReportTest(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir, True)

    def test_late_damage_appended_to_finished_fight_and_reported(self):
        t = [0.0]
        rec = combat_recorder.CombatRecorder(self.dir, clock=lambda: t[0], start_thread=False)
        rec.set_meta(class_id='rogue', spec_id='outlaw', skill_names={'6': '邪惡攻擊', '5': '抹殺'})
        rec.process(('frame', 0.0, {**self._frame(True)}))
        rec.process(('dispatch', 1.0, {'source': 'Skill_6', 'key': '6', 'queued': True, 'delay_ms': 0, 'sched_err_ms': 0}))
        rec.process(('frame', 10.0, {**self._frame(False)}))
        rec.process(('frame', 14.0, {**self._frame(False)}))      # 超過 3 秒：檔案關閉
        self.assertEqual(len(rec.finished_paths), 1)
        rec.process(('damage', 15.0, {'readable': True, 'total': 5000, 'duration': 10.0, 'dps': 500.0,
                                      'spells': [{'id': 1752, 'amount': 4000}, {'id': 999999, 'amount': 1000}]}))
        fight = cr.load(rec.finished_paths[0])
        self.assertEqual(fight['damage']['total'], 5000)
        r = cr.analyze(fight)
        self.assertEqual(r['damage']['spells'][0]['key'], '6')
        text = cr.format_text(r)
        self.assertIn('【實際傷害】', text)
        self.assertIn('DPS 500', text)
        self.assertIn('邪惡攻擊', text)

    @staticmethod
    def _frame(active):
        return {'active': active, 'gate': active, 'lit': [], 'chosen': None, 'blocked': {}, 'priority': ['6'],
                'cast': False, 'aoe': False, 'reason': '', 'moving': False}


if __name__ == '__main__':
    unittest.main()
