import base64
import json
import unittest

import lcd_identity as L


class LcdIdentityTest(unittest.TestCase):
    def test_packing_matches_firmware_format(self):
        w, h, data = L.render_bitmap('測試角色', 16, 200)
        self.assertEqual(h, 16)
        self.assertEqual(len(data), ((w + 7) // 8) * h)
        self.assertTrue(any(data), '中文應畫出像素')

    def test_every_slot_fits_udp_limit(self):
        long = '超長的角色名稱一二三四五六七八九十'
        for slot, (max_w, max_h) in L.SLOT_LIMITS.items():
            cmd = L.bitmap_command(slot, long)
            self.assertLessEqual(cmd['w'], max_w)
            self.assertEqual(cmd['h'], max_h)
            raw = base64.b64decode(cmd['data'])
            self.assertEqual(len(raw), ((cmd['w'] + 7) // 8) * cmd['h'])
            size = len(json.dumps(cmd, ensure_ascii=False, separators=(',', ':')).encode('utf-8'))
            self.assertLessEqual(size, 1024, slot)

    def test_empty_text_clears_slot(self):
        self.assertEqual(L.bitmap_command('title', ''), {'action': 'lcd_bitmap', 'slot': 'title', 'w': 0, 'h': 0})

    def test_identity_and_mismatch_commands(self):
        cmds = L.identity_commands('測試角色', '盜賊', '刺殺', '死亡使者')
        self.assertEqual([c['slot'] for c in cmds], ['title', 'name', 'info'])
        self.assertTrue(all(c['w'] > 0 for c in cmds))
        bad = L.mismatch_commands('牧師／神聖', '盜賊／刺殺')
        self.assertEqual(bad[0]['w'], 0)            # 標題交給韌體顯示 WRONG CLASS
        self.assertEqual(bad[1]['color'], L.COLORS['warn'])

    def test_loot_text_and_clear(self):
        self.assertEqual(L.loot_command('')['w'], 0)
        one = L.loot_command('金鱗鱘魚', 1, total=1)
        more = L.loot_command('金鱗鱘魚', 2, total=7)
        self.assertGreater(more['w'], one['w'])   # 多了「×2 共7」

    def test_loot_big_two_lines_and_size(self):
        short = L.loot_big_command('17磅重的鯰魚', 1, 3)
        self.assertEqual(short['h'], 16)
        long = L.loot_big_command('超長的物品名稱一二三四五六七八九十', 1)
        self.assertEqual(long['h'], 32)          # 自動分兩行
        for c in (short, long):
            self.assertLessEqual(c['w'], 116)
            self.assertEqual(len(base64.b64decode(c['data'])), ((c['w'] + 7) // 8) * c['h'])
            self.assertLessEqual(len(json.dumps(c, separators=(',', ':')).encode()), 1024)
        self.assertEqual(short['color'], '#0070DD')
        self.assertEqual(L.loot_big_command('')['w'], 0)

    def test_loot_quality_color(self):
        self.assertEqual(L.loot_command('金鱗鱘魚', 3, 3)['color'], '#0070DD')
        self.assertEqual(L.loot_command('魚', 1)['color'], L.COLORS['loot'])


if __name__ == '__main__':
    unittest.main()
