"""專業輔助模組（profession_assist.py）單元測試。"""
import unittest

import profession_assist as pa


class ProfessionAssistTest(unittest.TestCase):
    def test_validate_clamps_bounds(self):
        cfg = pa.validate({
            'auto_loot': True,
            'auto_skin': True,
            'interact_key': '  F ',
            'loot_delay_ms': 10,
            'skin_delay_ms': 99999,
            'skin_attempts': 99,
            'min_combat_s': -1,
        })
        self.assertTrue(cfg['auto_loot'])
        self.assertTrue(cfg['auto_skin'])
        self.assertEqual(cfg['interact_key'], 'f')
        self.assertEqual(cfg['loot_delay_ms'], 150)
        self.assertEqual(cfg['skin_delay_ms'], 5000)
        self.assertEqual(cfg['skin_attempts'], 5)
        self.assertEqual(cfg['min_combat_s'], 0.2)

    def test_post_combat_loot_then_skin_sequence(self):
        ctrl = pa.ProfessionAssistController({
            'auto_loot': True,
            'auto_skin': True,
            'interact_key': 'f',
            'loot_delay_ms': 500,
            'skin_delay_ms': 800,
            'skin_attempts': 1,
            'min_combat_s': 1.0,
        })
        self.assertIsNone(ctrl.step(in_combat=True, moving=False, now=10.0))
        self.assertIsNone(ctrl.step(in_combat=True, moving=False, now=12.0))
        # 戰鬥結束於 t=12.5（持續 2.5s >= 1.0s）
        self.assertIsNone(ctrl.step(in_combat=False, moving=False, now=12.5))
        self.assertIsNone(ctrl.step(in_combat=False, moving=False, now=12.9))
        # t=13.0 -> 拾取
        res1 = ctrl.step(in_combat=False, moving=False, now=13.05)
        self.assertEqual(res1[1], 'PROF_LOOT')
        self.assertEqual(res1[0]['key'], 'f')
        # 移動中延後剝皮
        self.assertIsNone(ctrl.step(in_combat=False, moving=True, now=13.9))
        # 停下來 -> 剝皮
        res2 = ctrl.step(in_combat=False, moving=False, now=14.0)
        self.assertEqual(res2[1], 'PROF_SKIN')
        self.assertEqual(res2[0]['key'], 'f')
        self.assertIsNone(ctrl.step(in_combat=False, moving=False, now=15.0))

    def test_short_accidental_combat_and_re_enter_combat_abort(self):
        ctrl = pa.ProfessionAssistController({
            'auto_loot': True,
            'auto_skin': True,
            'min_combat_s': 2.0,
            'loot_delay_ms': 500,
        })
        # 0.5 秒誤觸戰鬥不應觸發
        ctrl.step(in_combat=True, moving=False, now=1.0)
        ctrl.step(in_combat=False, moving=False, now=1.5)
        self.assertIsNone(ctrl.step(in_combat=False, moving=False, now=3.0))

        # 正常戰鬥結束後，若在等待拾取時又進戰，應立刻中止排程
        ctrl.step(in_combat=True, moving=False, now=10.0)
        ctrl.step(in_combat=False, moving=False, now=13.0)
        ctrl.step(in_combat=True, moving=False, now=13.2)  # 重新進戰
        self.assertIsNone(ctrl.step(in_combat=False, moving=False, now=13.6))  # 不可送出舊排程

    def test_all_profession_presets_and_batch_runner(self):
        expected = {
            'enchanting', 'jewelcrafting', 'inscription', 'engineering', 'tailoring',
            'blacksmithing', 'leatherworking', 'alchemy', 'cooking',
            'mining', 'herbalism', 'skinning', 'archaeology', 'lootbox',
        }
        self.assertTrue(expected.issubset(set(pa.PROFESSION_PRESETS.keys())))
        for pid, info in pa.PROFESSION_PRESETS.items():
            self.assertTrue(info['label'], pid)
            self.assertGreater(info['interval_ms'], 0, pid)
            self.assertTrue(info['macro'], pid)

        cfg = pa.validate({'batch_count': 9999, 'batch_interval_ms': 10, 'gather_cast_ms': 99999})
        self.assertEqual(cfg['batch_count'], 500)
        self.assertEqual(cfg['batch_interval_ms'], 400)
        self.assertEqual(cfg['gather_cast_ms'], 6000)

        sent = []
        done_flag = []
        runner = pa.BatchCraftRunner(
            lambda c: sent.append(c),
            on_progress=lambda d, t, fin: done_flag.append((d, t, fin)),
        )
        self.assertTrue(runner.start('0', 3, 400))
        import time
        deadline = time.monotonic() + 3.0
        while runner.running and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertEqual(len(sent), 3)
        self.assertEqual(sent[0], {'action': 'tap', 'key': '0'})
        self.assertTrue(done_flag[-1][2])


if __name__ == '__main__':
    unittest.main()
