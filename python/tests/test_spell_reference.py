"""技能資料對照 12.1 正式服台服名稱（data/spell_reference_12_1.json，來源見檔內 _source）。

改技能表、補師鍵位、英雄天賦名稱或盜賊天賦資料時，這裡會擋下：
- 名稱打錯或用到簡中翻譯（例如「斬擊」應為「抹殺」）
- 用到別的專精才有的技能（例如敏銳的「割裂」）
- 12.1 已移除的技能
"""

import json
import re
import unittest
from pathlib import Path

import class_registry
import dispel_guard
import wow_spellbook as wsb

DATA = Path(__file__).resolve().parents[1] / 'data'
REF = json.loads((DATA / 'spell_reference_12_1.json').read_text(encoding='utf-8'))['classes']


def split_names(text):
    text = re.sub(r'（[^）]*）|\([^)]*\)', '', text)
    return [p.strip() for p in re.split(r'\s*/\s*|／', text) if p.strip()]


def available(cls, spec, name):
    spells = REF[cls]['spells']
    if name not in spells:
        return f'「{name}」不是 12.1 {REF[cls]["name"]}的技能'
    who = spells[name]
    if who != '*' and spec not in who:
        names = '、'.join(REF[cls]['specs'][s]['name'] for s in who if s in REF[cls]['specs'])
        return f'「{name}」只有 {names} 可用，{REF[cls]["specs"][spec]["name"]} 學不到'
    return None


class SpellbookNamesTest(unittest.TestCase):
    def test_retail_spellbook_names_exist_for_spec(self):
        for cls, specs in wsb.SPELLBOOK['retail'].items():
            for spec, entries in specs.items():
                for e in entries:
                    for name in split_names(e.name):
                        with self.subTest(cls=cls, spec=spec, key=e.key, name=name):
                            self.assertIsNone(available(cls, spec, name))

    def test_healer_key_guide_names_exist_for_spec(self):
        for (cls, spec), rows in wsb.HEALER_KEY_GUIDES.items():
            for key, _label, text in rows:
                for name in split_names(text):
                    with self.subTest(cls=cls, spec=spec, key=key, name=name):
                        self.assertIsNone(available(cls, spec, name))

    def test_hero_tree_names_in_guides(self):
        for (cls, spec), guide in wsb.SPEC_ROTATION_GUIDES.items():
            text = guide.get('talents', '')
            if '英雄天賦' not in text:
                continue
            tail = text.split('英雄天賦', 1)[1]
            for chunk in re.findall(r'「([^」]+)」', tail):
                for name in re.split(r'／|/', chunk):
                    with self.subTest(cls=cls, spec=spec, hero=name):
                        self.assertIn(name.strip(), REF[cls]['heroes'])


class RotationGuideCoverageTest(unittest.TestCase):
    # 曾經出現在口訣裡、但 12.1 已移除或屬於簡中翻譯的名稱，不應再出現
    OLD_NAMES = ('貓鼬撕咬', '協同進攻', '冰寒脈動', '鳳凰之焰', '倒刺射擊', '殺戮命令', '寒冰寶珠', '冰槍術',
                 '天神下凡', '巨人打擊', '公正之劍', '酒桶', '活血術', '精華之泉', '青翠擁抱', '活化烈焰',
                 '夢境吐息', '黑檀之力', '眼稜', '刃舞', '混亂打擊', '湮滅', '天災打擊', '凋零纏繞', '鐵鬃')

    def test_every_spec_has_talents_rotation_and_aoe(self):
        for cls_id, c in class_registry.CLASSES.items():
            for s in c.specs:
                with self.subTest(cls=cls_id, spec=s.id):
                    g = wsb.SPEC_ROTATION_GUIDES.get((cls_id, s.id))
                    self.assertIsNotNone(g, '缺少循環口訣')
                    for key in ('talents', 'rotation', 'aoe'):
                        self.assertTrue(g.get(key), f'缺少 {key}')

    def test_every_healer_has_four_keys(self):
        for cls_id, c in class_registry.CLASSES.items():
            for s in c.specs:
                if s.role != 'healer':
                    continue
                with self.subTest(cls=cls_id, spec=s.id):
                    rows = wsb.HEALER_KEY_GUIDES.get((cls_id, s.id))
                    self.assertEqual([r[0] for r in rows], ['7', '8', '9', '0'])

    def test_no_outdated_names_in_guides(self):
        for (cls, spec), g in wsb.SPEC_ROTATION_GUIDES.items():
            text = ''.join(g.values())
            for old in self.OLD_NAMES:
                with self.subTest(cls=cls, spec=spec, name=old):
                    self.assertNotIn(old, text)


class RegistryNamesTest(unittest.TestCase):
    def test_spec_names_match_game(self):
        for cls_id, c in class_registry.CLASSES.items():
            self.assertEqual(c.name, REF[cls_id]['name'])
            for s in c.specs:
                with self.subTest(cls=cls_id, spec=s.id):
                    game = REF[cls_id]['specs'][s.id]['name']
                    # 盜賊暴徒保留「暴徒 / 戰鬥」，讓經典服玩家也認得
                    self.assertIn(game, s.name.split(' / '))

    def test_dispel_skill_names(self):
        for cls_id, info in dispel_guard.CLASS_DISPEL_HINTS.items():
            if not info['can_dispel'] or cls_id not in REF or '惡魔犬' in info['skill']:
                continue  # 術士的吞噬魔法是寵物技能，不在職業技能表
            for name in split_names(info['skill']):
                with self.subTest(cls=cls_id, name=name):
                    self.assertIn(name, REF[cls_id]['spells'])


class RogueTalentDataTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = json.loads((DATA / 'rogue_talents.json').read_text(encoding='utf-8'))
        cls.rogue = REF['rogue']

    def _nodes(self):
        yield None, self.data['class_tree']['nodes']
        for h in self.data['hero_trees'].values():
            yield None, h['nodes']
        for sid, s in self.data['specs'].items():
            yield sid, s['nodes']

    def test_node_names_and_spell_ids(self):
        for spec, nodes in self._nodes():
            for n in nodes:
                base = re.sub(r'（[^）]*）', '', n['name'])
                with self.subTest(node=n['id'], name=n['name']):
                    if spec:
                        self.assertIsNone(available('rogue', spec, base))
                    else:
                        self.assertIn(base, self.rogue['spells'])
                    self.assertTrue(n['spell_ids'])
                    for sid in n['spell_ids']:
                        self.assertIn(str(sid), self.rogue['ids'], f'spell ID {sid} 不是 12.1 盜賊技能')

    def test_hero_tree_names(self):
        for h in self.data['hero_trees'].values():
            self.assertIn(h['name'], self.rogue['heroes'])

    def test_hero_tree_matches_spec_options(self):
        # 英雄天賦樹的節點必須是允許該專精選的那一棵
        for spec_id, spec in self.data['specs'].items():
            for hero_id in spec['hero_tree_options']:
                for n in self.data['hero_trees'][hero_id]['nodes']:
                    base = re.sub(r'（[^）]*）', '', n['name'])
                    with self.subTest(spec=spec_id, hero=hero_id, node=n['id']):
                        self.assertIsNone(available('rogue', spec_id, base))


if __name__ == '__main__':
    unittest.main()
