"""第一階段：戰鬥紀錄器、報告分析與偵測器掛鉤的測試（不開視窗、不送封包）。"""
import json
import shutil
import tempfile
import unittest
from pathlib import Path

import combat_recorder as crec
import combat_report as cr
from detector import DetectorWorker
from skill_model import SKILL_PRIORITY

GREEN = (0, 255, 0)
BLACK = (0, 0, 0)


def write_fight(path, records):
    with open(path, 'w', encoding='utf-8') as f:
        for r in records:
            f.write(json.dumps(r, ensure_ascii=False) + '\n')


def frame(t, lit, chosen=None, blocked=None, active=True, gate=True, priority=tuple('1234567890')):
    return {'type': 'frame', 't': t, 'active': active, 'gate': gate, 'lit': list(lit), 'chosen': chosen,
            'blocked': blocked or {}, 'priority': list(priority), 'cast': False, 'aoe': False, 'reason': ''}


def send(t, key, queued=True):
    return {'type': 'dispatch', 't': t, 'source': f'Skill_{key}', 'key': key, 'queued': queued,
            'delay_ms': 30, 'sched_err_ms': 0.1}


class RecorderTest(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.rec = crec.CombatRecorder(self.dir, start_thread=False, end_grace_s=3.0, wall=lambda: 1_800_000_000)
        self.rec.set_meta(class_name='盜賊', spec_name='暴徒', priority=list('1234567890'))

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def drain(self):
        while not self.rec._q.empty():
            self.rec.process(self.rec._q.get_nowait())

    def _frame(self, t, active, lit=(), chosen=None):
        self.rec.frame(t, active=active, gate=active, lit=set(lit), chosen=chosen,
                       arbitration={n: 'blocked_by_priority=Skill_1' for n in lit if n != chosen},
                       priority=SKILL_PRIORITY)

    def test_one_file_per_fight_and_end_after_grace(self):
        self._frame(10.0, False)
        self._frame(10.5, True, ['Skill_1', 'Skill_2'], 'Skill_1')
        self.rec.dispatch(10.6, source='Skill_1', key='1', queued=True)
        self._frame(12.0, False)
        self._frame(14.0, False, ['Skill_3'])   # 還在 3 秒緩衝內
        self._frame(15.5, False)                # 超過 3 秒 → 結束
        self.drain()
        files = list(self.dir.glob('fight_*.jsonl'))
        self.assertEqual(len(files), 1)
        fight = cr.load(files[0])
        self.assertEqual(fight['meta']['spec_name'], '暴徒')
        self.assertEqual(fight['end']['reason'], 'combat_end')
        self.assertAlmostEqual(fight['end']['t'], 1.5, places=3)  # 12.0 - 10.5
        self.assertEqual(fight['frames'][0]['blocked'], {'2': 'priority'})
        self.assertEqual(len(fight['dispatches']), 1)

    def test_unchanged_frames_are_not_queued(self):
        for t in (1.0, 1.01, 1.02, 1.03):
            self._frame(t, True, ['Skill_1'], 'Skill_1')
        self.assertEqual(self.rec._q.qsize(), 1)

    def test_full_queue_counts_drops_without_raising(self):
        for i in range(crec.QUEUE_SIZE + 10):
            self.rec.dispatch(float(i), source='Skill_1', key='1', queued=True)
        self.assertEqual(self.rec.dropped, 10)

    def test_close_writes_end_record(self):
        self._frame(1.0, True, ['Skill_1'], 'Skill_1')
        self.rec._put(('close', 2.0, {'reason': 'user_stop'}))
        self.drain()
        fight = cr.load(next(self.dir.glob('fight_*.jsonl')))
        self.assertEqual(fight['end']['reason'], 'user_stop')

    def test_old_files_are_pruned(self):
        rec = crec.CombatRecorder(self.dir, start_thread=False, keep_files=2, wall=lambda: 1_800_000_000)
        for i in range(4):
            rec.process(('frame', float(i * 10), {'active': True, 'gate': True, 'lit': [], 'chosen': None,
                                                  'blocked': {}, 'priority': [], 'cast': False, 'aoe': False, 'reason': ''}))
            rec.process(('close', float(i * 10 + 1), {'reason': 'x'}))
        self.assertEqual(len(list(self.dir.glob('fight_*.jsonl'))), 2)


class AnalyzeTest(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.path = self.dir / 'fight_20260101_000000.jsonl'
        write_fight(self.path, [
            {'type': 'meta', 'priority': list('1234567890'), 'skill_names': {'1': '手槍射擊', '2': '正中眉心'},
             'class_name': '盜賊', 'spec_name': '暴徒', 'rotation_guide': '單體：…'},
            frame(0.0, ['1', '2'], chosen='1', blocked={'2': 'priority'}),
            send(0.05, '1'),
            frame(0.1, ['2'], chosen='2', blocked={'1': 'lock'}),
            send(0.15, '2'),
            frame(0.2, []),                      # 之後 3.8 秒完全沒燈 → 空轉（沒燈）
            frame(4.0, ['1'], chosen='1'),
            send(4.03, '1'),
            frame(4.1, ['3']),                   # 鍵 3 亮 2 秒卻沒送 → 空轉（有燈）
            frame(6.1, [], active=False, gate=False),
            {'type': 'ack', 't': 0.07, 'status': 'ok', 'action': 'tap'},
            {'type': 'ack', 't': 0.18, 'status': 'ok', 'action': 'tap'},
            {'type': 'ack', 't': 4.05, 'status': 'error', 'action': 'tap', 'msg': 'busy'},
            {'type': 'end', 't': 6.1, 'reason': 'combat_end', 'dropped': 0},
        ])
        self.r = cr.analyze(cr.load(self.path))

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_per_key_counts_and_reaction(self):
        k1 = self.r['per_key']['1']
        self.assertEqual(k1['sent'], 2)
        self.assertEqual(k1['name'], '手槍射擊')
        self.assertAlmostEqual(k1['reaction_avg_ms'], (50 + 30) / 2, places=1)
        self.assertAlmostEqual(self.r['per_key']['2']['blocked_s']['priority'], 0.1, places=3)
        self.assertEqual(self.r['per_key']['3']['sent'], 0)

    def test_idle_gaps_split_dark_and_lit(self):
        kinds = {(round(x['start'], 2), x['kind']) for x in self.r['idle']}
        self.assertIn((0.15, 'dark'), kinds)
        self.assertIn((4.03, 'lit_not_sent'), kinds)
        self.assertAlmostEqual(self.r['gate_s'], 6.1, places=3)

    def test_idle_with_only_locked_lights(self):
        p = self.dir / 'fight_lock.jsonl'
        write_fight(p, [{'type': 'meta'}, frame(0.0, ['1'], chosen='1'), send(0.01, '1'),
                        frame(0.02, ['1'], blocked={'1': 'lock'}),
                        {'type': 'end', 't': 3.0, 'reason': 'x', 'dropped': 0}])
        r = cr.analyze(cr.load(p))
        self.assertEqual([x['kind'] for x in r['idle']], ['locked'])
        self.assertIn('有燈但都在防連發鎖', cr.format_text(r))

    def test_ack_pairing(self):
        a = self.r['ack']
        self.assertEqual((a['sent'], a['ok'], a['error'], a['no_reply']), (3, 2, 1, 0))
        self.assertEqual(a['errors'], {'busy': 1})
        self.assertAlmostEqual(a['latency_avg_ms'], (20 + 30 + 20) / 3, places=1)

    def test_no_priority_inversion_when_higher_is_locked(self):
        self.assertEqual(self.r['inversions'], [])

    def test_inversion_detected(self):
        p = self.dir / 'fight_inv.jsonl'
        write_fight(p, [{'type': 'meta'}, frame(0.0, ['1', '3'], chosen='3'), send(0.02, '3'),
                        {'type': 'end', 't': 1.0, 'reason': 'x', 'dropped': 0}])
        r = cr.analyze(cr.load(p))
        self.assertEqual(r['inversions'][0]['higher_lit'], ['1'])

    def test_text_report_mentions_key_sections(self):
        text = cr.format_text(self.r)
        for word in ('【空轉】', '【各鍵】', '【ESP32 回覆】', '【順位檢查】', '鍵 1 手槍射擊', '亮了 2.0 秒卻一次都沒送'):
            self.assertIn(word, text)

    def test_broken_lines_are_skipped(self):
        with open(self.path, 'a', encoding='utf-8') as f:
            f.write('{not json\n')
        self.assertEqual(len(cr.load(self.path)['dispatches']), 3)


class FakeVision:
    """依座標回傳顏色：(0,0)=目標燈、(10,0)=鍵 1、(20,0)=鍵 2。"""
    def __init__(self, lit):
        self.lit = set(lit)

    def get_region_rgb(self, x, y, size):
        return [GREEN if (x, y) in self.lit else BLACK] * (size * size)


def make_nodes():
    base = {'enabled': False, 'mode': 'color', 'x': 900, 'y': 900, 'r': 0, 'g': 255, 'b': 0, 'tolerance': 25,
            'threshold': 175, 'sample_mode': 'single_pixel', 'match_ratio': 0.3, 'min_delay': 1, 'max_delay': 1,
            'post_dispatch_cooldown_ms': 400}
    nodes = {n: dict(base) for n in SKILL_PRIORITY + ('Node_Target', 'Node_Combat', 'Node_Mark')}
    nodes['Node_Target'].update(enabled=True, x=0, y=0)
    nodes['Skill_1'].update(enabled=True, x=10, y=0)
    nodes['Skill_2'].update(enabled=True, x=20, y=0)
    return nodes


class Clock:
    def __init__(self):
        self.t = 100.0

    def __call__(self):
        return self.t


class DetectorHookTest(unittest.TestCase):
    def _run(self, recorder):
        clock = Clock()
        sent = []
        # 模擬畫面沒有插件心跳燈，關掉心跳保護，否則偵測器會（正確地）停止送鍵
        w = DetectorWorker(make_nodes(), lambda cmd, **kw: (sent.append(cmd), 10)[1], lambda: None,
                           clock=clock, combat_recorder=recorder, heartbeat_guard={'enabled': False})
        vision = FakeVision({(0, 0), (10, 0), (20, 0)})
        for _ in range(5):
            w.step(vision)
            clock.t += 0.01
        return sent

    def test_hooks_record_frames_and_dispatches(self):
        d = Path(tempfile.mkdtemp())
        try:
            rec = crec.CombatRecorder(d, start_thread=False, wall=lambda: 1_800_000_000)
            sent = self._run(rec)
            # 鍵 1 送出後進入防連發鎖，鍵 2 接著輪到
            self.assertEqual([c['key'] for c in sent], ['1', '2'])
            items = []
            while not rec._q.empty():
                items.append(rec._q.get_nowait())
            kinds = [i[0] for i in items]
            self.assertIn('frame', kinds)
            dispatch = [i for i in items if i[0] == 'dispatch']
            self.assertEqual([d[2]['key'] for d in dispatch], ['1', '2'])
            self.assertTrue(all(d[2]['source'].startswith('Skill_') for d in dispatch))
            first = next(i for i in items if i[0] == 'frame')[2]
            self.assertTrue(first['active'])
            self.assertEqual(first['lit'], ['1', '2'])
            self.assertEqual(first['blocked'], {'2': 'priority'})
        finally:
            shutil.rmtree(d, ignore_errors=True)

    def test_broken_recorder_never_changes_dispatch(self):
        class Broken:
            def __getattr__(self, name):
                def boom(*a, **k):
                    raise RuntimeError('recorder broken')
                return boom
        self.assertEqual([c['key'] for c in self._run(Broken())], [c['key'] for c in self._run(None)])


if __name__ == '__main__':
    unittest.main()
