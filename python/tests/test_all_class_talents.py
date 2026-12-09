"""全職業天賦頁資料（盜賊、牧師以外 11 職業）：完整性與三方聯動（Python 技能頁／遊戲快捷列／身分檢查）離線測試。"""

import re
import unittest

import class_registry
import identity_guard
import rogue_talent_guide as rtg
import wow_spellbook as wsb

NEW_CLASSES = ('warrior', 'paladin', 'hunter', 'mage', 'warlock', 'druid', 'shaman',
               'death_knight', 'monk', 'demon_hunter', 'evoker')


def _first(name):
    return re.split(r'\s*[/／]\s*', str(name))[0].split('（')[0].strip()


class AllClassTalentDataTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = {c: rtg.load_class_data(c) for c in NEW_CLASSES}

    def test_every_class_has_its_own_file(self):
        avail = set(rtg.available_classes())
        for c in NEW_CLASSES:
            with self.subTest(cls=c):
                self.assertIn(c, avail)
                self.assertEqual(self.data[c]['class_id'], c)
                self.assertEqual(set(self.data[c]['specs']), {s.id for s in class_registry.CLASSES[c].specs})

    def test_spec_ids_match_identity_guard(self):
        for c, d in self.data.items():
            for spec, wow_id in rtg.spec_ids_of(d).items():
                with self.subTest(cls=c, spec=spec):
                    self.assertEqual(identity_guard.SPEC_ID_TO_KEY[wow_id], (c, spec))
            with self.subTest(cls=c, starter=True):
                self.assertTrue(rtg.starter_ids_of(d))
                self.assertTrue(rtg.starter_ids_of(d) <= identity_guard.STARTER_SPEC_IDS)

    def test_hotkeys_follow_python_skill_page(self):
        """鍵 1~6 = Python 技能頁 Lv.90 實際鍵位；補師 7~0 = 補師配鍵指南；每格都有 DB2 spell ID。"""
        for c, d in self.data.items():
            for spec_id, spec in d['specs'].items():
                with self.subTest(cls=c, spec=spec_id):
                    hks = spec['hotkeys']
                    self.assertEqual([h['key'] for h in hks], list('1234567890'))
                    py = {e.key: e.name for e in wsb.get_spells('retail', c, spec_id, 90)['all_levels']}
                    for h in hks[:6]:
                        self.assertEqual(h['skill'], py[h['key']])
                    heal = wsb.HEALER_KEY_GUIDES.get((c, spec_id))
                    if heal:
                        self.assertEqual([h['key'] for h in hks[6:]], [k for k, _, _ in heal])
                        for h, (_k, _cat, text) in zip(hks[6:], heal):
                            self.assertEqual(_first(h['skill']), _first(text))
                    else:
                        self.assertEqual(hks[6].get('required_block'), 'interrupt')
                        self.assertEqual(hks[8].get('required_block'), 'lowhp')
                        self.assertEqual(hks[9].get('required_block'), 'lowhp')
                    for h in hks:
                        self.assertIsInstance(h.get('spell_id'), int, h['skill'])
                        self.assertGreaterEqual(int(h['unlock_level']), 1)

    def test_build_points_reference_existing_nodes(self):
        for c, d in self.data.items():
            cls_nodes = {n['id']: n for n in d['class_tree']['nodes']}
            for spec_id, spec in d['specs'].items():
                names = [b['name'] for b in spec['builds'].values()]
                self.assertEqual(len(names), len(set(names)), (c, spec_id))
                self.assertIn('leveling', spec['builds'])
                for build_id, build in spec['builds'].items():
                    nodes = dict(cls_nodes)
                    nodes.update({n['id']: n for n in spec['nodes']})
                    hero = d['hero_trees'].get(build['hero_tree'])
                    with self.subTest(cls=c, spec=spec_id, build=build_id):
                        self.assertIsNotNone(hero)
                        self.assertIn(build['hero_tree'], spec['hero_tree_options'])
                        self.assertIn(spec_id, hero['specs'])
                        nodes.update({n['id']: n for n in hero['nodes']})
                        self.assertTrue(build['class_points'] and build['spec_points'] and build['hero_points'])
                        for key in ('class_points', 'spec_points', 'hero_points'):
                            for p in build[key]:
                                self.assertIn(p['id'], nodes)
                                self.assertGreaterEqual(int(p['at_level']), int(nodes[p['id']]['unlock_level']))
                                self.assertLessEqual(int(p['rank']), int(nodes[p['id']]['max_rank']))
                        self.assertTrue(build['source']['url'].startswith('https://www.icy-veins.com/wow/'))
                        for hk in spec['hotkeys']:
                            if hk.get('required_talent'):
                                self.assertIn(hk['required_talent'], nodes)

    def test_trees_fit_grid_and_text_is_clean(self):
        for c, d in self.data.items():
            trees = [('class', d['class_tree'])] + [(k, v) for k, v in d['hero_trees'].items()] + list(d['specs'].items())
            for label, tree in trees:
                seen = set()
                for n in tree['nodes']:
                    with self.subTest(cls=c, tree=label, node=n['name']):
                        self.assertTrue(0 <= n['row'] < tree['rows'] and 0 <= n['col'] < tree['cols'])
                        self.assertNotIn((n['row'], n['col']), seen)
                        seen.add((n['row'], n['col']))
                        self.assertNotIn('$', n['plain_desc'])
                        self.assertIn(n['type'], ('active', 'passive'))

    def test_aoe_priorities_and_draft_are_valid(self):
        valid = {f'Skill_{k}' for k in '1234567890'}
        for c, d in self.data.items():
            for spec_id in d['specs']:
                with self.subTest(cls=c, spec=spec_id):
                    aoe = d['aoe_priorities'][spec_id]
                    self.assertTrue(set(aoe) <= valid)
                    self.assertEqual(len(aoe), len(set(aoe)))
                    draft = d['draft'][spec_id]
                    for k in ('lowhp_key', 'interrupt_key'):
                        self.assertIn(draft[k], (None, *'1234567890'))

    def test_pending_bar_lua_for_every_build(self):
        """遊戲快捷列聯動：每套流派都能產生 10 格擺位，職業代碼與專精 ID 正確，斷法／保命格規則關閉。"""
        for c, d in self.data.items():
            for spec_id, spec in d['specs'].items():
                for build_id in spec['builds']:
                    with self.subTest(cls=c, spec=spec_id, build=build_id):
                        lua = rtg.pending_bar_lua(d, spec_id, build_id, 90, 'tok')
                        self.assertIn(f'class = "{rtg.eab_sync.CLASS_ID_TO_WOW[c]}"', lua)
                        self.assertIn(f'specID = {d["spec_ids"][spec_id]},', lua)
                        self.assertEqual(len(re.findall(r'^\s+\[\d+\] = \{ id = \d+, name = ', lua, re.M)), 10)
                        for hk in spec['hotkeys']:
                            if hk.get('required_block') in ('interrupt', 'lowhp'):
                                slot = 10 if hk['key'] == '0' else int(hk['key'])
                                self.assertIn(f'[{slot}] = {{ enabled = false }}', lua)


if __name__ == '__main__':
    unittest.main()
