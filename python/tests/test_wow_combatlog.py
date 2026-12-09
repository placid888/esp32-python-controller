"""WoWCombatLog 完整戰鬥紀錄解析與分類剝離測試（含基本／進階欄位、怪物 vs 玩家、承受傷害與中斷）。"""
import json
import tempfile
import unittest
from pathlib import Path

import combat_optimizer as co
import wow_combatlog as wcl


class WowCombatLogParserTest(unittest.TestCase):
    def test_parses_creature_and_damage_taken_basic_format(self):
        lines = [
            '12/6 20:45:01.100  ZONE_CHANGE,2552,"多恩島",0',
            '12/6 20:45:02.000  SPELL_DAMAGE,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"訓練假人",0x10a28,0x0,1752,"邪惡攻擊",0x1,1850,1850,-1,1,0,0,0,1',
            '12/6 20:45:03.000  SWING_DAMAGE,Creature-0-1-99,"訓練假人",0x10a28,0x0,Player-1-0001,"烏答答",0x511,0x0,420,420,-1,1,0,0,0,nil',
            '12/6 20:45:04.000  SPELL_CAST_FAILED,Player-1-0001,"烏答答",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,116,"寒冰箭",0x10,"移動中"',
        ]
        res = wcl.parse_lines(lines)
        self.assertEqual(res['category'], 'world')
        self.assertEqual(res['total_done'], 1850)
        self.assertEqual(res['total_taken'], 420)
        self.assertTrue(res['has_creature_target'])
        self.assertFalse(res['has_player_target'])
        self.assertEqual(res['targets'][0]['name'], '訓練假人')
        self.assertEqual(res['spells_done'][0]['crits'], 1)
        self.assertEqual(res['damage_taken'][0]['source'], '訓練假人')
        self.assertEqual(res['cast_fails'][0]['spell'], '寒冰箭')

    def test_parses_advanced_format_and_detects_pvp_player(self):
        # 進階戰鬥紀錄在 spellSchool 後多了 17 欄 UnitInfo（開頭為 infoGUID）
        adv_info = ','.join([
            'Player-1-0001', '0000000000000000', '1000', '1000', '200', '0', '50', '0',
            '3', '100', '100', '40', '0.50', '0.50', '2552', '1.2', '80',
        ])
        line = (
            '12/6 20:46:00.250  SPELL_DAMAGE,Player-1-0001,"烏答答",0x511,0x0,'
            'Player-2-0099,"敵對玩家",0x10548,0x0,196819,"剔骨",0x1,'
            f'{adv_info},5400,5400,-1,1,0,0,0,nil'
        )
        res = wcl.parse_lines([line])
        self.assertEqual(res['category'], 'pvp')
        self.assertTrue(res['has_player_target'])
        self.assertEqual(res['total_done'], 5400)
        self.assertEqual(res['targets'][0]['kind'], 'player')

    def test_tailer_incremental_offset_and_optimizer_category_filter(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            log_file = d / 'WoWCombatLog-120626_204500.txt'
            log_file.write_text('12/6 20:44:00.000  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,0\n', encoding='utf-8')
            tailer = wcl.CombatLogTailer(d)
            tailer.mark_fight_start()
            with log_file.open('a', encoding='utf-8') as fh:
                fh.write('12/6 20:45:02.000  SPELL_DAMAGE,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"野狼",0x10a28,0x0,1752,"邪惡攻擊",0x1,900,900,-1,1,0,0,0,nil\n')
            summary = tailer.collect_since_start()
            self.assertIsNotNone(summary)
            self.assertEqual(summary['total_done'], 900)
            self.assertEqual(summary['category'], 'world')

            # 驗證 combat_optimizer 剝離篩選
            fights_dir = d / 'fights'
            fights_dir.mkdir()
            (fights_dir / 'fight_20261206_204502.jsonl').write_text(
                json.dumps({'type': 'meta', 'class_id': 'rogue', 'spec_id': 'outlaw', 'skill_names': {'6': '邪惡攻擊'}}) + '\n'
                + json.dumps({'type': 'frame', 't': 0.0, 'active': True, 'gate': True, 'lit': ['6'], 'chosen': '6'}) + '\n'
                + json.dumps({'type': 'combatlog', **summary}) + '\n'
                + json.dumps({'type': 'end', 't': 5.0, 'reason': 'combat_end'}) + '\n',
                encoding='utf-8',
            )
            only_pvp = co.analyze_history(fights_dir, class_id='rogue', spec_id='outlaw', category_filter='pvp')
            only_world = co.analyze_history(fights_dir, class_id='rogue', spec_id='outlaw', category_filter='world')
            self.assertEqual(only_pvp['matched_fights'], 0)
            self.assertEqual(only_world['matched_fights'], 1)
            self.assertEqual(only_world['avg_dmg_by_key'].get('6'), 900.0)

    def test_parses_avoidance_crit_interrupts_and_report(self):
        import combat_report
        lines = [
            '12/6 20:50:01.000  SPELL_DAMAGE,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"訓練假人",0x10a28,0x0,1752,"邪惡攻擊",0x1,1000,1000,-1,1,0,0,0,1',
            '12/6 20:50:02.000  SWING_DAMAGE,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"訓練假人",0x10a28,0x0,500,500,-1,1,0,0,0,nil',
            '12/6 20:50:02.500  SWING_MISSED,Creature-0-1-99,"訓練假人",0x10a28,0x0,Player-1-0001,"烏答答",0x511,0x0,DODGE,nil',
            '12/6 20:50:03.000  SWING_MISSED,Creature-0-1-99,"訓練假人",0x10a28,0x0,Player-1-0001,"烏答答",0x511,0x0,PARRY,nil',
            '12/6 20:50:03.500  SPELL_MISSED,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"訓練假人",0x10a28,0x0,1752,"邪惡攻擊",0x1,MISS,nil',
            '12/6 20:50:04.000  SPELL_INTERRUPT,Player-1-0001,"烏答答",0x511,0x0,Creature-0-1-99,"訓練假人",0x10a28,0x0,1766,"腳踢",0x1,116,"寒冰箭",16',
        ]
        res = wcl.parse_lines(lines)
        self.assertEqual(res['total_hits'], 2)
        self.assertEqual(res['total_crits'], 1)
        self.assertEqual(res['crit_pct'], 50.0)
        self.assertEqual(res['interrupts_done'], 1)
        self.assertEqual(res['in_avoid'].get('dodge'), 1)
        self.assertEqual(res['in_avoid'].get('parry'), 1)
        self.assertEqual(res['out_avoid'].get('miss'), 1)

        report_txt = combat_report.format_text({
            'meta': {}, 'duration_s': 4.0, 'active_s': 4.0, 'gate_s': 4.0,
            'skill_sends_per_min': 0, 'dropped': 0, 'idle': [], 'idle_total_s': 0.0, 'idle_ratio': 0.0,
            'per_key': {}, 'sources': {},
            'ack': {'sent': 0, 'ok': 0, 'error': 0, 'no_reply': 0, 'latency_avg_ms': None, 'latency_p90_ms': None, 'errors': {}},
            'inversions': [], 'sequence': [], 'combatlog': res,
        })
        self.assertIn('閃躲／格檔統計', report_txt)
        self.assertIn('斷法 1', report_txt)


if __name__ == '__main__':
    unittest.main()
