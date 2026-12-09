"""DB2 讀取與職業範圍內的技能名稱→spell ID 解析（全職業天賦產生器共用）。"""
import csv
from collections import defaultdict
from functools import lru_cache
from pathlib import Path

import os

# wago.tools 12.1.7 DB2 CSV 目錄（SpellName、SpellName_enUS、Spell、SpellMisc、SpellLevels、Trait*、ChrSpecialization、
# ChrClasses、SkillLine、SkillLineAbility、SpecializationSpells），用環境變數 WOW_DB2_DIR 指定
DB = Path(os.environ.get('WOW_DB2_DIR', Path(__file__).resolve().parent / 'db2'))
csv.field_size_limit(10 ** 9)


@lru_cache(None)
def rows(name):
    with open(DB / f'{name}.csv', encoding='utf-8') as f:
        return list(csv.DictReader(f))


TW = {int(r['ID']): r['Name_lang'] for r in rows('SpellName')}
EN = {int(r['ID']): r['Name_lang'] for r in rows('SpellName_enUS')}
DESC = {int(r['ID']): r['Description_lang'] for r in rows('Spell')}

CLASS_WOWID = {'warrior': 1, 'paladin': 2, 'hunter': 3, 'rogue': 4, 'priest': 5, 'death_knight': 6, 'shaman': 7,
               'mage': 8, 'warlock': 9, 'monk': 10, 'druid': 11, 'demon_hunter': 12, 'evoker': 13}

SPECS_BY_CLASS = defaultdict(dict)       # wow class id → {OrderIndex: (specID, zh name)}
for r in rows('ChrSpecialization'):
    SPECS_BY_CLASS[int(r['ClassID'])][int(r['OrderIndex'])] = (int(r['ID']), r['Name_lang'])

TREES_OF_SPEC = defaultdict(set)
for r in rows('TraitTreeLoadout'):
    TREES_OF_SPEC[int(r['ChrSpecializationID'])].add(int(r['TraitTreeID']))
# 目前（12.1.7）主天賦樹：英雄子樹（TraitSubTree）實際掛在的樹
MAIN_TREE = {'warrior': 850, 'paladin': 790, 'hunter': 774, 'rogue': 852, 'priest': 795, 'death_knight': 750,
             'shaman': 786, 'mage': 658, 'warlock': 720, 'monk': 1000, 'druid': 793, 'demon_hunter': 854, 'evoker': 872}
TREE_OF_SPEC = {}
for _cid, _wid in CLASS_WOWID.items():
    for _oi, (_sid, _n) in SPECS_BY_CLASS[_wid].items():
        TREE_OF_SPEC[_sid] = MAIN_TREE[_cid]
SUBTREE_NAME = {int(r['ID']): r['Name_lang'] for r in rows('TraitSubTree')}

defn_spell = {int(r['ID']): int(r['SpellID']) for r in rows('TraitDefinition')}
entry = {int(r['ID']): (int(r['TraitDefinitionID']), int(r['MaxRanks']), int(r['TraitSubTreeID'])) for r in rows('TraitNodeEntry')}
node = {int(r['ID']): (int(r['TraitTreeID']), int(r['PosX']), int(r['PosY']), int(r['TraitSubTreeID'])) for r in rows('TraitNode')}

# tree → spell → (x, y, maxRanks, nodeID, subtreeID)
TREE_POS = defaultdict(dict)
for r in rows('TraitNodeXTraitNodeEntry'):
    nid, eid = int(r['TraitNodeID']), int(r['TraitNodeEntryID'])
    if eid not in entry or nid not in node:
        continue
    did, maxr, esub = entry[eid]
    sp = defn_spell.get(did)
    tree, x, y, nsub = node[nid]
    if sp:
        TREE_POS[tree].setdefault(sp, (x, y, maxr, nid, esub or nsub))

SPEC_SPELLS = defaultdict(set)
for r in rows('SpecializationSpells'):
    SPEC_SPELLS[int(r['SpecID'])].add(int(r['SpellID']))

BASE_LEVEL = {}
for r in rows('SpellLevels'):
    if int(r['DifficultyID']) == 0:
        BASE_LEVEL.setdefault(int(r['SpellID']), int(r['BaseLevel']) or int(r['SpellLevel']))


def class_skill_lines():
    """ChrClasses 名稱 = SkillLine 名稱（CategoryID 7 = 職業）。"""
    cls_name = {}
    for r in rows('ChrClasses'):
        cls_name[r['Name_lang']] = r
    out = {}
    for r in rows('SkillLine'):
        if r['CategoryID'] == '7':
            out.setdefault(r['DisplayName_lang'], set()).add(int(r['ID']))
    return out


_SKL = class_skill_lines()
_SLA = defaultdict(set)
for r in rows('SkillLineAbility'):
    _SLA[int(r['SkillLine'])].add(int(r['Spell']))

CLASS_ZH = {}
for r in rows('ChrClasses'):
    pass


def class_spell_pool(class_id):
    wid = CLASS_WOWID[class_id]
    pool = set()
    for _, (spec_id, _n) in SPECS_BY_CLASS[wid].items():
        pool |= SPEC_SPELLS[spec_id]
        for t in TREES_OF_SPEC.get(spec_id, ()):
            pool |= set(TREE_POS[t])
    zh = CLASS_NAME_ZH[class_id]
    for sl in _SKL.get(zh, ()):  # 職業技能書
        pool |= _SLA[sl]
    return pool


CLASS_NAME_ZH = {'warrior': '戰士', 'paladin': '聖騎士', 'hunter': '獵人', 'rogue': '盜賊', 'priest': '牧師',
                 'death_knight': '死亡騎士', 'shaman': '薩滿', 'mage': '法師', 'warlock': '術士', 'monk': '武僧',
                 'druid': '德魯伊', 'demon_hunter': '惡魔獵人', 'evoker': '喚能師'}

_BY_NAME = defaultdict(list)
for sid, n in TW.items():
    _BY_NAME[n].append(sid)


def resolve(class_id, name, spec_wow_id=None):
    """回傳 (spell_id, 候選數)；找不到回傳 (None, 0)。優先專精技能、天賦樹，其次職業技能書。"""
    cands = _BY_NAME.get(name, [])
    if not cands:
        return None, 0
    pool = class_spell_pool(class_id)
    inpool = [c for c in cands if c in pool]
    if not inpool:
        return None, len(cands)
    tree = TREE_OF_SPEC.get(spec_wow_id or -1, -1)

    def score(c):
        s = 0
        if spec_wow_id and c in SPEC_SPELLS[spec_wow_id]:
            s += 4
        if c in TREE_POS[tree]:
            s += 3
        if c in BASE_LEVEL:
            s += 1
        return (-s, c)
    inpool.sort(key=score)
    return inpool[0], len(inpool)

# SpellMisc Attributes_0 & 0x40 = 被動技能（SPELL_ATTR0_PASSIVE）
PASSIVE = {}
for _r in rows('SpellMisc'):
    if _r['DifficultyID'] == '0':
        PASSIVE.setdefault(int(_r['SpellID']), bool(int(_r['Attributes_0']) & 0x40))
