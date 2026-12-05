"""盜賊天賦頁：資料完整性、快照比對與名稱排版的離線測試（不開視窗）。"""

import unittest

import rogue_talent_guide as rtg


def _snapshot(spec_id, level=30, spec_name='暴徒', spells=None):
    return {
        'level': level,
        'spec_id': spec_id,
        'spec_name': spec_name,
        'known_spells': {sid: True for sid in (spells or [])},
        'known_passives': {},
        'known_spell_names': set(),
        'known_passive_names': set(),
    }


class RogueDataIntegrityTest(unittest.TestCase):
    """資料檔每次修改後都要符合的基本規則。"""

    @classmethod
    def setUpClass(cls):
        cls.data = rtg.load_rogue_data()

    def _all_nodes(self, spec, hero_id):
        nodes = {n['id']: n for n in self.data['class_tree']['nodes']}
        nodes.update({n['id']: n for n in spec['nodes']})
        nodes.update({n['id']: n for n in self.data['hero_trees'].get(hero_id, {}).get('nodes', [])})
        return nodes

    def test_build_points_reference_existing_nodes_and_respect_unlock_level(self):
        for spec_id, spec in self.data['specs'].items():
            for build_id, build in spec['builds'].items():
                nodes = self._all_nodes(spec, build.get('hero_tree'))
                for key in ('class_points', 'spec_points', 'hero_points'):
                    for p in build.get(key, []):
                        with self.subTest(spec=spec_id, build=build_id, node=p['id']):
                            self.assertIn(p['id'], nodes)
                            node = nodes[p['id']]
                            self.assertGreaterEqual(
                                int(p.get('at_level', 10)), int(node.get('unlock_level', 10)),
                                f"{node['name']} 排在 Lv.{p.get('at_level')} 點，但 Lv.{node.get('unlock_level')} 才解鎖",
                            )
                            self.assertLessEqual(int(p.get('rank', 1)), int(node.get('max_rank', 1)))

    def test_nodes_stay_inside_grid_without_overlap(self):
        trees = [('class', self.data['class_tree'])]
        trees += [(f'hero:{k}', v) for k, v in self.data['hero_trees'].items()]
        trees += [(f'spec:{k}', v) for k, v in self.data['specs'].items()]
        for label, tree in trees:
            seen = set()
            ids = {n['id'] for n in tree['nodes']}
            for n in tree['nodes']:
                with self.subTest(tree=label, node=n['id']):
                    self.assertTrue(0 <= n['row'] < tree.get('rows', 5))
                    self.assertTrue(0 <= n['col'] < tree.get('cols', 4))
                    self.assertNotIn((n['row'], n['col']), seen)
                    seen.add((n['row'], n['col']))
            for src, dst in tree.get('edges', []):
                with self.subTest(tree=label, edge=(src, dst)):
                    self.assertIn(src, ids)
                    self.assertIn(dst, ids)

    def test_each_spec_has_at_least_six_builds_with_complete_text(self):
        for spec_id, spec in self.data['specs'].items():
            self.assertGreaterEqual(len(spec['builds']), 6, spec_id)
            for build_id, build in spec['builds'].items():
                with self.subTest(spec=spec_id, build=build_id):
                    for key in ('name', 'hero_tree', 'summary', 'one_liner', 'beginner_principle', 'opener_burst'):
                        self.assertTrue(build.get(key), key)
                    self.assertIn(build['hero_tree'], spec['hero_tree_options'])
                    self.assertEqual(len(build['hero_points']), 7)
                    self.assertTrue(build['stage_guides'])
                    src = build.get('source')
                    if src is not None:
                        self.assertTrue(src.get('url', '').startswith('https://'))

    def test_build_names_are_unique_per_spec(self):
        # 流派選單用名稱反查流派，名稱重複會選錯
        for spec_id, spec in self.data['specs'].items():
            names = [b['name'] for b in spec['builds'].values()]
            self.assertEqual(len(names), len(set(names)), spec_id)

    def test_each_spec_has_hotkeys_1_to_0(self):
        for spec_id, spec in self.data['specs'].items():
            with self.subTest(spec=spec_id):
                self.assertEqual(sorted(hk['key'] for hk in spec['hotkeys']), sorted('1234567890'))


class SnapshotMatchingTest(unittest.TestCase):
    def setUp(self):
        self.data = rtg.load_rogue_data()

    def test_starter_spec_is_not_usable_and_explains_why(self):
        info = rtg.describe_snapshot(_snapshot(1453, level=1, spec_name=''), 'outlaw', self.data)
        self.assertFalse(info['usable'])
        self.assertIn('初始專精', info['label'])
        self.assertIn('Lv.1', info['warning'])

    def test_other_spec_is_not_usable(self):
        info = rtg.describe_snapshot(_snapshot(261, spec_name='敏銳'), 'outlaw', self.data)
        self.assertFalse(info['usable'])
        self.assertIn('敏銳', info['warning'])

    def test_matching_spec_is_usable(self):
        info = rtg.describe_snapshot(_snapshot(260), 'outlaw', self.data)
        self.assertTrue(info['usable'])
        self.assertIsNone(info['warning'])

    def test_missing_snapshot(self):
        info = rtg.describe_snapshot(None, 'outlaw', self.data)
        self.assertFalse(info['usable'])
        self.assertIsNone(info['warning'])

    def test_checks_skip_talent_warnings_when_snapshot_spec_differs(self):
        build_id = next(iter(self.data['specs']['outlaw']['builds']))
        state = {'player_snapshot': _snapshot(1453, level=1), 'action_bar': {}, 'slot_rules': {}, 'blocks': {}}
        checks = rtg.evaluate_eab_checks(self.data, 'outlaw', build_id, 30, state)
        messages = [m for _, m in checks]
        self.assertTrue(any('初始專精' in m for m in messages))
        self.assertFalse(any('遊戲快照還沒偵測到天賦' in m for m in messages))

    def test_checks_report_missing_talent_when_snapshot_matches(self):
        build_id = next(iter(self.data['specs']['outlaw']['builds']))
        state = {'player_snapshot': _snapshot(260, level=30), 'action_bar': {}, 'slot_rules': {}, 'blocks': {}}
        checks = rtg.evaluate_eab_checks(self.data, 'outlaw', build_id, 30, state)
        self.assertTrue(any('遊戲快照還沒偵測到天賦' in m for _, m in checks))

    def test_check_messages_have_no_emoji(self):
        build_id = next(iter(self.data['specs']['outlaw']['builds']))
        state = {'player_snapshot': _snapshot(260), 'action_bar': {'enabled': False}, 'slot_rules': {}, 'blocks': {}}
        for _, msg in rtg.evaluate_eab_checks(self.data, 'outlaw', build_id, 90, state):
            self.assertEqual(msg, rtg.strip_emoji(msg))


class TextLayoutTest(unittest.TestCase):
    def test_wrap_node_name_two_lines(self):
        self.assertEqual(rtg.wrap_node_name('命運交易', 2), '命運\n交易')

    def test_wrap_node_name_drops_parenthetical_and_ellipsis(self):
        self.assertEqual(rtg.wrap_node_name('掘墓子彈（頂點天賦）', 5), '掘墓子彈')
        self.assertEqual(rtg.wrap_node_name('超長的天賦名稱測試', 2), '超長\n的…')

    def test_short_title(self):
        self.assertEqual(rtg.short_title('暴徒專精樹（Outlaw Spec Tree）'), '暴徒專精樹')
        self.assertEqual(rtg.short_title('命運縛靈（命縛者）'), '命運縛靈')

    def test_strip_emoji_keeps_plain_symbols(self):
        self.assertEqual(rtg.strip_emoji('🔒 鍵 1 ✔ ★'), '鍵 1 ✔ ★')


if __name__ == '__main__':
    unittest.main()
