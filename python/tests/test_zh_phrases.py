"""螢幕保護中文點陣字：韌體標頭要和產生工具的句子一致（改句子後忘了重新產生會在這裡發現）。"""
import os
import re
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'tools'))

import gen_lcd_zh_phrases as gen  # noqa: E402


class ZhPhrasesHeaderTest(unittest.TestCase):
    def test_header_matches_generator(self):
        with open(gen.OUT, encoding='utf-8') as fh:
            header = fh.read()
        for name, text, h in gen.PHRASES:
            self.assertIn(f'ZH_{name},  // {text}', header)
        sizes = re.findall(r'\[ZH_\w+\] = \{ (\d+), (\d+), (\d+) \}', header)
        self.assertEqual(len(sizes), len(gen.PHRASES))
        for w, h, _off in sizes:
            self.assertTrue(0 < int(w) <= 240 and int(h) in (12, 16))

    def test_skill_names_are_official_zhtw(self):
        names = {n: t for n, t, _ in gen.PHRASES}
        # 12.1 台服資料庫 SpellName：暗影閃現(36554)、閃電鏈(188443)、擊殺命令(34026)
        self.assertEqual(names['SK_SHADOWSTEP'], '暗影閃現')
        self.assertEqual(names['SK_CHAIN_LGT'], '閃電鏈')
        self.assertEqual(names['SK_KILL_CMD'], '擊殺命令')
        self.assertEqual(names['SK_PW_SHIELD'], '真言術：盾')


if __name__ == '__main__':
    unittest.main()
