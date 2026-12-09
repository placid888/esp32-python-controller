"""戰鬥效率分析（不用傷害數字）：有效施放估算、卡住的鍵、浪費時間分類、兩場比較。"""

import json
import os
import tempfile
import unittest

import combat_efficiency as ce
import combat_report as cr


def write_fight(path, frames, sends, meta=None, end_t=None):
    """frames: [(t, lit, blocked)]；sends: [(t, key)]。"""
    m = {'type': 'meta', 'class_id': 'warrior', 'spec_id': 'arms', 'skill_names': {}, 'priority': list('1234567890')}
    m.update(meta or {})
    with open(path, 'w', encoding='utf-8') as fh:
        fh.write(json.dumps(m) + '\n')
        for t, lit, blocked in frames:
            fh.write(json.dumps({'type': 'frame', 't': t, 'active': True, 'gate': True, 'lit': lit,
                                 'chosen': lit[0] if lit else None, 'blocked': blocked,
                                 'priority': list('1234567890')}) + '\n')
        for t, k in sends:
            fh.write(json.dumps({'type': 'dispatch', 't': t, 'source': f'Skill_{k}', 'key': k, 'queued': True}) + '\n')
        fh.write(json.dumps({'type': 'end', 't': end_t if end_t is not None else frames[-1][0] + 0.1, 'reason': 'ooc'}) + '\n')


class EstimateTest(unittest.TestCase):
    def test_same_key_within_gcd_counts_once_and_min_gcd(self):
        sends = [(0.0, '1'), (0.3, '1'), (1.4, '1'), (1.5, '2'), (3.0, '2')]
        casts = ce.estimate_casts(sends, 1.3)
        self.assertEqual(casts, [(0.0, '1'), (1.4, '1'), (3.0, '2')])

    def test_gcd_by_spec(self):
        self.assertEqual(ce.gcd_for('rogue', 'outlaw'), 1.0)
        self.assertEqual(ce.gcd_for('druid', 'feral'), 1.0)
        self.assertEqual(ce.gcd_for('mage', 'fire'), 1.3)


class FightAnalysisTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()

    def tearDown(self):
        import shutil
        shutil.rmtree(self.dir, ignore_errors=True)

    def analyze(self, name, frames, sends, meta=None):
        p = os.path.join(self.dir, name)
        write_fight(p, frames, sends, meta)
        return cr.analyze(cr.load(p))

    def test_smooth_rotation_high_utilization(self):
        # 20 秒，每 1.3 秒放一次，燈一直亮
        frames = [(i * 0.5, ['1'], {}) for i in range(41)]
        sends = [(round(i * 1.3, 2), '1') for i in range(16)]
        e = self.analyze('fight_20260101_000001.jsonl', frames, sends)['efficiency']
        self.assertGreaterEqual(e['utilization'], 0.95)
        self.assertEqual(e['stuck'], {})

    def test_resource_starvation_is_dark_waste(self):
        # 前 10 秒正常，後 10 秒沒有任何燈（等資源）
        frames = [(i * 0.5, ['1'] if i < 20 else [], {}) for i in range(41)]
        sends = [(round(i * 1.3, 2), '1') for i in range(8)]
        e = self.analyze('fight_20260101_000002.jsonl', frames, sends)['efficiency']
        self.assertGreater(e['waste_s'].get('dark', 0), 8.0)
        self.assertLess(e['utilization'], 0.6)
        tips = ce.suggestions(e, {'settings': {'class_logic': {'spender_pwr_min': 40}}})
        self.assertTrue(any('主資源門檻（目前 40）' in t for t in tips))

    def test_cooldown_skill_lit_whole_fight_counts_once(self):
        # 鍵 3 有 30 秒冷卻，整場亮燈被一直按但燈從沒熄：放出去會進冷卻熄燈，所以只算 1 次並標成放不出來
        frames = [(i * 0.5, ['3'], {}) for i in range(21)]
        sends = [(i * 0.5, '3') for i in range(20)]
        meta = {'key_profile': {'cooldowns': {'3': [30.0, 1]}, 'utility': []}}
        e = self.analyze('fight_20260101_000003.jsonl', frames, sends, meta)['efficiency']
        self.assertEqual(e['casts_by_key'], {'3': 1})
        self.assertIn('3', e['stuck'])
        self.assertTrue(any('疑似放不出來' in t for t in ce.suggestions(e, {})))

    def test_two_charges_allow_two_casts_per_episode(self):
        frames = [(i * 0.5, ['3'], {}) for i in range(21)]
        sends = [(i * 1.5, '3') for i in range(7)]
        meta = {'key_profile': {'cooldowns': {'3': [15.0, 2]}, 'utility': []}}
        e = self.analyze('fight_20260101_000005.jsonl', frames, sends, meta)['efficiency']
        self.assertEqual(e['casts_by_key'], {'3': 2})

    def test_filler_without_cooldown_not_capped(self):
        frames = [(i * 0.5, ['5'], {}) for i in range(41)]
        sends = [(round(i * 1.3, 2), '5') for i in range(16)]
        e = self.analyze('fight_20260101_000006.jsonl', frames, sends, {'key_profile': {'cooldowns': {}, 'utility': []}})['efficiency']
        self.assertEqual(e['casts_by_key'], {'5': 16})
        self.assertEqual(e['stuck'], {})

    def test_defensive_used_as_output_lowers_utilization(self):
        # 真實紀錄的狀況：盜賊鍵 0 佯攻（1 秒冷卻、吃能量）被當輸出一直放
        frames = [(i * 0.5, ['0', '6'], {'6': 'priority'}) for i in range(21)]
        sends = [(float(i), '0') for i in range(10)]
        meta = {'class_id': 'rogue', 'spec_id': 'outlaw', 'skill_names': {'0': '佯攻 / 閃避', '6': '邪惡攻擊'}}
        e = self.analyze('fight_20260101_000007.jsonl', frames, sends, meta)['efficiency']
        self.assertEqual(e['utility_casts'], {'0': 10})
        self.assertLess(e['utilization'], 0.1)
        self.assertTrue(any('保命／斷法技能' in t for t in ce.suggestions(e, meta)))

    def test_key_profile_from_data(self):
        kp = ce.key_profile('rogue', 'outlaw', {'1': '劍刃亂舞', '6': '邪惡攻擊', '0': '佯攻 / 閃避'})
        self.assertEqual(kp['cooldowns']['1'], [30.0, 1])
        self.assertNotIn('6', kp['cooldowns'])
        self.assertIn('0', kp['utility'])

    def test_lock_waste_classified(self):
        frames = [(i * 0.5, ['1'], {'1': 'lock'}) for i in range(21)]
        sends = [(0.0, '1'), (6.0, '1')]
        e = self.analyze('fight_20260101_000004.jsonl', frames, sends)['efficiency']
        self.assertGreater(e['waste_s'].get('locked', 0), 6.0)

    def test_compare_previous_fight_and_settings_diff(self):
        frames = [(i * 0.5, ['1'], {}) for i in range(61)]
        slow = [(round(i * 2.0, 2), '1') for i in range(15)]
        fast = [(round(i * 1.3, 2), '1') for i in range(23)]
        old_meta = {'settings': {'priority': list('123'), 'class_logic': {'finisher_cp': 5}}}
        new_meta = {'settings': {'priority': list('123'), 'class_logic': {'finisher_cp': 4}}}
        old_path = os.path.join(self.dir, 'fight_20260101_000010.jsonl')
        write_fight(old_path, frames, slow, old_meta)
        write_fight(os.path.join(self.dir, 'fight_20260101_000020.jsonl'), frames, fast, new_meta)
        os.utime(old_path, (1_000_000, 1_000_000))       # 舊的那場時間較早（list_fights 依修改時間排序）
        paths = cr.list_fights(self.dir)
        newest = paths[0]
        r = cr.analyze(cr.load(newest))
        r['comparison'] = cr.previous_comparable(paths, newest, r)
        self.assertIsNotNone(r['comparison'])
        text = cr.format_text(r)
        self.assertIn('【和上一場比較】', text)
        self.assertIn('finisher_cp 5 → 4', text)
        self.assertIn('這場比較好', text)

    def test_other_spec_not_compared(self):
        frames = [(i * 0.5, ['1'], {}) for i in range(21)]
        old_path = os.path.join(self.dir, 'fight_20260101_000030.jsonl')
        write_fight(old_path, frames, [(0.0, '1')], {'spec_id': 'fury'})
        write_fight(os.path.join(self.dir, 'fight_20260101_000040.jsonl'), frames, [(0.0, '1')])
        os.utime(old_path, (1_000_000, 1_000_000))
        paths = cr.list_fights(self.dir)
        r = cr.analyze(cr.load(paths[0]))
        self.assertIsNone(cr.previous_comparable(paths, paths[0], r))


if __name__ == '__main__':
    unittest.main()
