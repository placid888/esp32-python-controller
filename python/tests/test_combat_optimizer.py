"""跨場戰鬥最佳化引擎（combat_optimizer.py）單元測試。"""
import json
import tempfile
import unittest
from pathlib import Path

import combat_optimizer as co
import skill_calc


class CombatOptimizerTest(unittest.TestCase):
    def test_estimate_stand_seconds_from_moving_frames(self):
        fight = {
            'frames': [
                {'t': 0.0, 'active': True, 'moving': False},
                {'t': 2.5, 'active': True, 'moving': True},
                {'t': 4.0, 'active': True, 'moving': False},
                {'t': 5.5, 'active': True, 'moving': True},
            ],
            'end': {'t': 6.5},
        }
        stand_s, move_pct = co.estimate_stand_seconds([fight])
        # 站立段為 2.5s 與 1.5s，中位數 2.0s；移動 2.5s / 6.5s ≈ 38.5%
        self.assertAlmostEqual(stand_s, 2.0, places=2)
        self.assertGreater(move_pct, 30.0)

    def test_clear_combat_logs_only_removes_fight_jsonl(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            (d / 'fight_20261206_000001.jsonl').write_text('{}\n', encoding='utf-8')
            (d / 'fight_20261206_000002.jsonl').write_text('{}\n', encoding='utf-8')
            (d / 'keep_me.txt').write_text('ok', encoding='utf-8')
            removed = co.clear_combat_logs(d)
            self.assertEqual(removed, 2)
            self.assertTrue((d / 'keep_me.txt').is_file())
            self.assertEqual(list(d.glob('fight_*.jsonl')), [])

    def test_skill_calc_accepts_real_damage_weights(self):
        rec = skill_calc.recommend(
            'priest',
            'shadow',
            'stationary',
            level=80,
            avg_dmg_weights={'1': 6.0, '2': 2.0},
        )
        self.assertEqual(rec['rows']['1']['coef_src'], 'real_dmg')
        self.assertGreater(rec['rows']['1']['weight'], rec['rows']['2']['weight'])

    def test_analyze_history_filters_short_accidental_fights(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            # 1 秒路過誤觸怪應被踢除
            f1 = d / 'fight_20261206_000001.jsonl'
            f1.write_text(
                json.dumps({'type': 'meta', 'class_id': 'rogue', 'spec_id': 'outlaw'}) + '\n'
                + json.dumps({'type': 'frame', 't': 0.0, 'active': True, 'gate': True, 'lit': ['6'], 'chosen': '6'}) + '\n'
                + json.dumps({'type': 'end', 't': 1.0, 'reason': 'combat_end'}) + '\n',
                encoding='utf-8',
            )
            summary = co.analyze_history(d, class_id='rogue', spec_id='outlaw')
            self.assertEqual(summary['matched_fights'], 0)


if __name__ == '__main__':
    unittest.main()
