"""/eab 巨集庫：產生的 MacrosData.lua 合法（長度、名稱、專精標記），介面輔助函式正確。"""

import importlib.util
import os
import re
import unittest

ADDON = os.path.join(os.path.dirname(__file__), '..', '..', 'wow-addon', 'ESP32AssistBlocks')
DATA = os.path.join(ADDON, 'ESP32AssistBlocks_MacrosData.lua')
UI = os.path.join(ADDON, 'ESP32AssistBlocks_MacrosUI.lua')
CLASSES = ['MAGE', 'HUNTER', 'WARRIOR', 'PALADIN', 'ROGUE', 'WARLOCK', 'DRUID', 'PRIEST', 'SHAMAN',
           'DEATHKNIGHT', 'MONK', 'DEMONHUNTER', 'EVOKER']
HAS_LUPA = importlib.util.find_spec('lupa') is not None


def lua_runtime():
    from lupa import luajit21 as rt
    return rt.LuaRuntime(unpack_returned_tuples=True)


@unittest.skipUnless(HAS_LUPA, 'lupa 未安裝')
class MacroDataTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lua = lua_runtime()
        cls.ns = cls.lua.table()
        with open(DATA, encoding='utf-8') as fh:
            cls.lua.eval('function(src) return loadstring(src) end')(fh.read())('ESP32AssistBlocks', cls.ns)

    def entries(self, key):
        lst = self.ns.BUILTIN_MACROS[key]
        return [lst[i] for i in range(1, len(lst) + 1)]

    def test_every_class_has_many_macros_with_intro(self):
        self.assertGreaterEqual(len(self.entries('COMMON')), 15)
        for key in CLASSES:
            es = self.entries(key)
            self.assertGreaterEqual(len(es), 12, key)
            for e in es:
                self.assertTrue(e.desc and len(e.desc) >= 6, (key, e.name))
                self.assertTrue(e.spec, (key, e.name))

    def test_wow_limits_and_no_placeholders(self):
        for key in ['COMMON'] + CLASSES:
            names = set()
            for e in self.entries(key):
                body = e.body
                self.assertLessEqual(len(body.encode('utf-8')), 255, (key, e.name))
                self.assertLessEqual(len(e.name.encode('utf-8')), 16, (key, e.name))
                self.assertNotIn(e.name, names, (key, e.name))
                names.add(e.name)
                self.assertIsNone(re.search(r'\{[A-Za-z]', body), (key, e.name, body))
                if key != 'COMMON':          # 職業巨集的技能名稱都應已換成中文，不該殘留英文單字
                    rest = re.sub(r'/[a-z]+|\[[^\]]*\]|#showtooltip|reset=\d+|null|PetDismiss\(\)', '', body)
                    self.assertIsNone(re.search(r'[A-Za-z]{3,}', rest), (key, e.name, body))

    def test_spec_index_matches_label(self):
        e = next(x for x in self.entries('MAGE') if x.name == '游標暴風')
        self.assertEqual(list(e.specIdx.values()), [3])
        self.assertEqual(e.spec, '冰霜')
        self.assertIsNone(next(x for x in self.entries('MAGE') if x.name == '停法反制').specIdx)

    def test_known_wrong_names_fixed(self):
        bodies = {key: '\n'.join(e.body for e in self.entries(key)) for key in CLASSES}
        for key, wrong in [('HUNTER', '反制射擊'), ('DEMONHUNTER', '瓦解'), ('EVOKER', '鎮壓'), ('PRIEST', '天堂之羽'),
                           ('DRUID', '迎頭痛擊'), ('MONK', '平心之環'), ('MAGE', '移除詛咒'), ('WARRIOR', '天神下凡')]:
            self.assertNotIn(wrong, bodies[key])
        self.assertIn('駁火反擊', bodies['HUNTER'])
        self.assertIn('干擾', bodies['DEMONHUNTER'])


@unittest.skipUnless(HAS_LUPA, 'lupa 未安裝')
class MacroUiHelpersTest(unittest.TestCase):
    def setUp(self):
        self.lua = lua_runtime()
        self.lua.execute('function UnitClass() return "法師", "MAGE" end')
        self.ns = self.lua.table()
        with open(UI, encoding='utf-8') as fh:
            self.lua.eval('function(src) return loadstring(src) end')(fh.read())('ESP32AssistBlocks', self.ns)

    def test_utf8_truncate_keeps_whole_chars(self):
        t = self.ns.Utf8Truncate
        self.assertEqual(t('abc', 16), 'abc')
        self.assertEqual(t('一二三四五六', 16), '一二三四五')       # 18 bytes → 15，不切壞字
        self.assertEqual(t('ab一二三四五', 16), 'ab一二三四')       # 2+15=17 → 14
        self.assertEqual(t('abcdefghijklmnopq', 16), 'abcdefghijklmnop')

    def test_entry_fits_spec(self):
        fits = self.ns.MacroEntryFitsSpec
        e_all = self.lua.eval('{ name = "x" }')
        e_frost = self.lua.eval('{ specIdx = { 3 } }')
        self.assertTrue(fits(e_all, 1))
        self.assertTrue(fits(e_frost, 3))
        self.assertFalse(fits(e_frost, 1))
        self.assertTrue(fits(e_frost, None))


@unittest.skipUnless(os.environ.get('WOW_DB2_DIR'), '需要 DB2（WOW_DB2_DIR）')
class BuilderInSyncTest(unittest.TestCase):
    def test_generated_file_matches_source(self):
        import sys
        sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'tools', 'macro_data'))
        import build_macros
        with open(DATA, encoding='utf-8') as fh:
            self.assertEqual(fh.read(), build_macros.render(build_macros.build()))


if __name__ == '__main__':
    unittest.main()
