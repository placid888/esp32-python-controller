"""牧師天賦頁：資料完整性、快照比對與多職業開啟的離線測試（不開視窗）。"""

import unittest

import rogue_talent_guide as rtg


def _snapshot(spec_id, level=30, spec_name='神聖', spells=None):
    return {
        'level': level, 'spec_id': spec_id, 'spec_name': spec_name,
        'known_spells': {sid: True for sid in (spells or [])}, 'known_passives': {},
        'known_spell_names': set(), 'known_passive_names': set(),
    }


class PriestDataIntegrityTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = rtg.load_class_data('priest')

    def _all_nodes(self, spec, hero_id):
        nodes = {n['id']: n for n in self.data['class_tree']['nodes']}
        nodes.update({n['id']: n for n in spec['nodes']})
        nodes.update({n['id']: n for n in self.data['hero_trees'].get(hero_id, {}).get('nodes', [])})
        return nodes

    def test_loads_priest_not_rogue(self):
        self.assertEqual(self.data['class_id'], 'priest')
        self.assertEqual(set(self.data['specs']), {'holy', 'discipline', 'shadow'})
        self.assertEqual(rtg.spec_ids_of(self.data)['holy'], 257)
        self.assertIn('priest', rtg.available_classes())
        self.assertIn('rogue', rtg.available_classes())

    def test_build_points_reference_existing_nodes_and_respect_unlock_level(self):
        for spec_id, spec in self.data['specs'].items():
            for build_id, build in spec['builds'].items():
                nodes = self._all_nodes(spec, build.get('hero_tree'))
                for key in ('class_points', 'spec_points', 'hero_points'):
                    for p in build.get(key, []):
                        with self.subTest(spec=spec_id, build=build_id, node=p['id']):
                            self.assertIn(p['id'], nodes)
                            node = nodes[p['id']]
                            self.assertGreaterEqual(int(p['at_level']), int(node['unlock_level']))
                            self.assertLessEqual(int(p['rank']), int(node['max_rank']))

    def test_nodes_inside_grid_without_overlap_and_readable_text(self):
        trees = [('class', self.data['class_tree'])]
        trees += [(f'hero:{k}', v) for k, v in self.data['hero_trees'].items()]
        trees += [(f'spec:{k}', v) for k, v in self.data['specs'].items()]
        for label, tree in trees:
            seen = set()
            for n in tree['nodes']:
                with self.subTest(tree=label, node=n['name']):
                    self.assertTrue(0 <= n['row'] < tree['rows'])
                    self.assertTrue(0 <= n['col'] < tree['cols'])
                    self.assertNotIn((n['row'], n['col']), seen)
                    seen.add((n['row'], n['col']))
                    self.assertNotIn('$', n['plain_desc'])     # 遊戲資料的變數代碼要清乾淨
                    self.assertTrue(n['name'] and n['spell_ids'])

    def test_builds_complete_with_sources(self):
        for spec_id, spec in self.data['specs'].items():
            self.assertGreaterEqual(len(spec['builds']), 5, spec_id)
            self.assertIn('leveling', spec['builds'])
            names = [b['name'] for b in spec['builds'].values()]
            self.assertEqual(len(names), len(set(names)), spec_id)
            for build_id, build in spec['builds'].items():
                with self.subTest(spec=spec_id, build=build_id):
                    for key in ('name', 'hero_tree', 'summary', 'one_liner', 'beginner_principle', 'opener_burst'):
                        self.assertTrue(build.get(key), key)
                    self.assertIn(build['hero_tree'], spec['hero_tree_options'])
                    self.assertTrue(build['hero_points'])
                    self.assertTrue(build['stage_guides'])
                    self.assertTrue(build['source']['url'].startswith('https://www.icy-veins.com/'))

    def test_hotkeys_1_to_0_and_required_talents_exist(self):
        for spec_id, spec in self.data['specs'].items():
            with self.subTest(spec=spec_id):
                self.assertEqual(sorted(hk['key'] for hk in spec['hotkeys']), sorted('1234567890'))
                ids = {n['id'] for n in spec['nodes']} | {n['id'] for n in self.data['class_tree']['nodes']}
                for hk in spec['hotkeys']:
                    if hk.get('required_talent'):
                        self.assertIn(hk['required_talent'], ids, hk['skill'])

    def test_official_zhtw_names(self):
        holy = {hk['key']: hk['skill'] for hk in self.data['specs']['holy']['hotkeys']}
        self.assertEqual(holy['8'], '聖言術：寧')
        self.assertEqual(holy['0'], '聖言術：庇')
        shadow = {hk['key']: hk['skill'] for hk in self.data['specs']['shadow']['hotkeys']}
        self.assertEqual(shadow['9'], '影散')
        self.assertEqual({t['name'] for t in self.data['hero_trees'].values()}, {'神諭者', '御靈者', '虛織者'})

    def test_leveling_build_follows_icy_veins_order(self):
        lb = self.data['specs']['holy']['builds']['leveling']
        at = {p['id']: p['at_level'] for p in lb['spec_points']}
        self.assertEqual(at['pr_hol_2050'], 11)    # Lv.11 聖言術：寧
        self.assertEqual(at['pr_hol_88625'], 13)   # Lv.13 聖言術：譴
        self.assertEqual(at['pr_hol_34861'], 23)   # Lv.23 聖言術：庇


class PriestSnapshotTest(unittest.TestCase):
    def setUp(self):
        self.data = rtg.load_class_data('priest')

    def test_starter_spec(self):
        info = rtg.describe_snapshot(_snapshot(1452, level=5), 'holy', self.data)
        self.assertFalse(info['usable'])
        self.assertIn('初始專精', info['label'])

    def test_matching_and_other_spec(self):
        self.assertTrue(rtg.describe_snapshot(_snapshot(257), 'holy', self.data)['usable'])
        self.assertFalse(rtg.describe_snapshot(_snapshot(258, spec_name='暗影'), 'holy', self.data)['usable'])

    def test_missing_eab_state_message_uses_priest(self):
        build_id = next(iter(self.data['specs']['holy']['builds']))
        checks = rtg.evaluate_eab_checks(self.data, 'holy', build_id, 20, None)
        self.assertIn('牧師', checks[0][1])

    def test_unknown_class_falls_back_to_rogue(self):
        # 13 職業都有資料檔了，用不存在的職業 ID 測試退回盜賊示範
        self.assertEqual(rtg.load_class_data('no_such_class')['class_id'], 'rogue')


if __name__ == '__main__':
    unittest.main()
