"""產生 python/data/<職業>_talents.json（盜賊、牧師以外的 11 個職業）。

來源：
- Icy Veins 12.1.7 各專精 Talent Builds 頁與 Leveling 頁（內建瀏覽器讀取實際勾選的 spell ID 與逐級點法，raw/*.json）
- wago.tools 12.1.7 DB2：SpellName（zhTW／enUS）、Spell 說明、Trait* 天賦樹位置／英雄子樹、ChrSpecialization
- Python 技能設定：wow_spellbook.get_spells（鍵 1~6 依優先度重排後的實際鍵位）、HEALER_KEY_GUIDES（補師 7~0）、
  SPEC_ROTATION_GUIDES（循環說明）、AOE 白名單；非補師 7~0 見 utility_keys.py

用法：WOW_DB2_DIR=<DB2 CSV 目錄> python build_all.py <python 專案目錄> [職業...]
（預設輸出到 <python 專案目錄>/data，可用 TALENT_OUT_DIR 改到別處先比對）
"""
import json
import math
import os
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
PYDIR = Path(sys.argv[1])
sys.path.insert(0, str(PYDIR))
sys.path.insert(0, str(HERE))

import db  # noqa: E402
import utility_keys  # noqa: E402
import wow_spellbook as wsb  # noqa: E402
import class_registry  # noqa: E402

ICY_DATE = 'Icy Veins 12.1.7（2026-11-30 更新）'
ICY_LEV = 'Icy Veins 練等指南 12.1.7（2026-11-30 更新）'

CLASSES = {
    # python id: (icy slug, 英文名, 節點前綴, {icy 專精 slug: (python 專精 id, 頁面類型)})
    'warrior': ('warrior', 'Warrior', 'wr', {'arms': ('arms', 'dps'), 'fury': ('fury', 'dps'), 'protection': ('protection', 'tank')}),
    'paladin': ('paladin', 'Paladin', 'pa', {'holy': ('holy', 'healing'), 'protection': ('protection', 'tank'), 'retribution': ('retribution', 'dps')}),
    'hunter': ('hunter', 'Hunter', 'hu', {'beast-mastery': ('beast_mastery', 'dps'), 'marksmanship': ('marksmanship', 'dps'), 'survival': ('survival', 'dps')}),
    'mage': ('mage', 'Mage', 'mg', {'arcane': ('arcane', 'dps'), 'fire': ('fire', 'dps'), 'frost': ('frost', 'dps')}),
    'warlock': ('warlock', 'Warlock', 'wl', {'affliction': ('affliction', 'dps'), 'demonology': ('demonology', 'dps'), 'destruction': ('destruction', 'dps')}),
    'druid': ('druid', 'Druid', 'dr', {'balance': ('balance', 'dps'), 'feral': ('feral', 'dps'), 'guardian': ('guardian', 'tank'), 'restoration': ('restoration', 'healing')}),
    'shaman': ('shaman', 'Shaman', 'sh', {'elemental': ('elemental', 'dps'), 'enhancement': ('enhancement', 'dps'), 'restoration': ('restoration', 'healing')}),
    'death_knight': ('death-knight', 'Death Knight', 'dk', {'blood': ('blood', 'tank'), 'frost': ('frost', 'dps'), 'unholy': ('unholy', 'dps')}),
    'monk': ('monk', 'Monk', 'mk', {'brewmaster': ('brewmaster', 'tank'), 'mistweaver': ('mistweaver', 'healing'), 'windwalker': ('windwalker', 'dps')}),
    'demon_hunter': ('demon-hunter', 'Demon Hunter', 'dh', {'havoc': ('havoc', 'dps'), 'vengeance': ('vengeance', 'tank'), 'devourer': ('devourer', 'dps')}),
    'evoker': ('evoker', 'Evoker', 'ev', {'devastation': ('devastation', 'dps'), 'preservation': ('preservation', 'healing'), 'augmentation': ('augmentation', 'dps')}),
}

HERO_EN = {
    21: 'Druid of the Claw', 22: 'Wildstalker', 23: 'Keeper of the Grove', 24: "Elune's Chosen",
    31: "San'layn", 32: 'Rider of the Apocalypse', 33: 'Deathbringer', 34: 'Fel-Scarred', 35: 'Aldrachi Reaver',
    36: 'Scalecommander', 37: 'Flameshaper', 38: 'Chronowarden', 39: 'Sunfury', 40: 'Spellslinger', 41: 'Frostfire',
    42: 'Sentinel', 43: 'Pack Leader', 44: 'Dark Ranger', 48: 'Templar', 49: 'Lightsmith', 50: 'Herald of the Sun',
    54: 'Totemic', 55: 'Stormbringer', 56: 'Farseer', 57: 'Soul Harvester', 58: 'Hellcaller', 59: 'Diabolist',
    60: 'Slayer', 61: 'Mountain Thane', 62: 'Colossus', 64: 'Conduit of the Celestials', 65: 'Shado-Pan',
    66: 'Master of Harmony', 124: 'Annihilator', 126: 'Void-Scarred',
}

DOT_NAMES = ('痛苦', '腐蝕術', '獻祭', '月火術', '日炎術', '烈焰震擊', '掃擊', '撕扯', '疫病爆發', '吸血之觸', '暗言術：痛', '割裂')

COND = re.compile(r'\$\?[!a-zA-Z0-9&|()]+\[([^\[\]]*)\](?:\[([^\[\]]*)\])?')


def clean_text(t, limit=90):
    t = t or ''
    for _ in range(6):
        t2 = COND.sub(lambda m: m.group(2) if m.group(2) is not None else '', t)
        if t2 == t:
            break
        t = t2
    t = re.sub(r'\$\{[^}]*\}', 'X', t)
    t = re.sub(r'\$@\w+\d*', '', t)
    t = re.sub(r'\$[<>\w.]+', 'X', t)
    t = re.sub(r'\$\?\S*', '', t)
    t = re.sub(r'\|c[0-9a-fA-F]{8}|\|r|\|T[^|]*\|t|\|n', '', t)
    t = re.sub(r'\[[^\]]*\]', '', t)
    t = re.sub(r'\s+', '', t)
    t = t.replace('X%', '一定比例').replace('X秒', '數秒').replace('X碼', '一段距離').replace('X點', '大量').replace('X次', '數次')
    t = t.replace('X', '')
    t = t.replace('持續。', '持續一段時間。').replace('持續，', '持續一段時間，')
    if limit and len(t) > limit:
        cut = t[:limit]
        p = max(cut.rfind('。'), cut.rfind('，'))
        t = (cut[:p] if p > 40 else cut) + '…'
    return t


def parse_ids(s):
    out = []
    for tok in s.split():
        if 'x' in tok:
            a, b = tok.split('x')
            out.append((int(a), int(b)))
        else:
            out.append((int(tok), 1))
    return out


def parse_order(s):
    out = []
    for part in s.split('|'):
        lv, name = part.split(' ', 1)
        out.append((int(lv), name.strip()))
    return out


def first_name(text):
    return re.split(r'\s*[/／]\s*', str(text))[0].split('（')[0].strip()


def build_kind(title):
    t = title.lower()
    if 'delve' in t:
        kind, zh = 'delve', '探究單刷'
    elif 'mythic' in t or 'dungeon' in t or 'high-key' in t or 'key' in t:
        kind, zh = 'mplus', '傳奇鑰石'
    elif 'raid' in t:
        kind, zh = 'raid', '團本'
    elif 'open-world' in t or 'legacy' in t:
        kind, zh = 'world', '野外／舊內容'
    elif 'beginner' in t:
        kind, zh = 'beginner', '新手'
    else:
        kind, zh = 'general', '通用'
    qual, qzh = '', ''
    if 'single-target' in t or 'single target' in t:
        qual, qzh = 'st', '單體'
    elif 'aoe' in t or 'multi-target' in t:
        qual, qzh = 'aoe', '群怪'
    elif 'cleave' in t:
        qual, qzh = 'cleave', '順劈'
    if 'beginner' in t and kind != 'beginner':
        qual, qzh = (qual + '_easy').strip('_'), qzh + '・新手友善'
    if 'defensive' in t:
        qual, qzh = (qual + '_def').strip('_'), qzh + '・偏防禦'
    if 'offensive' in t:
        qual, qzh = (qual + '_off').strip('_'), qzh + '・偏進攻'
    if 'high-key' in t:
        qual, qzh = (qual + '_high').strip('_'), qzh + '・高層'
    if 'pet' in t:
        qual, qzh = (qual + '_pet').strip('_'), qzh + '・寵物'
    if 'blightfall' in t:
        qual, qzh = (qual + '_blight').strip('_'), qzh + '・凋零'
    if 'keeper' in t and 'alternative' in t:
        qual, qzh = (qual + '_alt').strip('_'), qzh + '・替代'
    if 'dps' in t and 'build' in t:
        qual, qzh = (qual + '_dps').strip('_'), qzh + '・輸出'
    return kind, zh, qual, qzh


def slug(en):
    return re.sub(r'[^a-z]+', '_', en.lower()).strip('_')


def layout(spells, pos, cols):
    ordered = sorted(spells, key=lambda sp: (pos[sp][1], pos[sp][0]))
    return [(sp, i // cols, i % cols) for i, sp in enumerate(ordered)], max(1, math.ceil(len(ordered) / cols))


def build_class(cid):
    icy_cls, cls_en, pre, spec_map = CLASSES[cid]
    raw = json.loads((HERE / 'raw' / f'{icy_cls}.json').read_text(encoding='utf-8'))
    wid = db.CLASS_WOWID[cid]
    main_tree = db.MAIN_TREE[cid]
    POS = dict(db.TREE_POS[main_tree])
    cdef = class_registry.CLASSES[cid]
    reg_specs = {s.id: s for s in cdef.specs}
    wow_spec = {}
    starter = []
    for _oi, (sid, zh) in db.SPECS_BY_CLASS[wid].items():
        hit = [s.id for s in cdef.specs if s.name.split(' ')[0] == zh or zh.startswith(s.name[:2])]
        if zh == '初始':
            starter.append(sid)
        elif hit:
            wow_spec[hit[0]] = sid
    for icy_spec, (pspec, _k) in spec_map.items():
        assert pspec in wow_spec, (cid, pspec, wow_spec)

    EN_TO_SPELLS = defaultdict(set)
    for sp in POS:
        if sp in db.EN:
            EN_TO_SPELLS[db.EN[sp].lower()].add(sp)

    # 同一個 spell 可能同時屬於兩棵英雄子樹（例如惡魔獵人魔痕／虛無之痕共用節點）
    SUBS = defaultdict(set)
    for r in db.rows('TraitNodeXTraitNodeEntry'):
        nid, eid = int(r['TraitNodeID']), int(r['TraitNodeEntryID'])
        if eid in db.entry and nid in db.node and db.node[nid][0] == main_tree:
            did, _mx, esub = db.entry[eid]
            sp = db.defn_spell.get(did)
            sub = esub or db.node[nid][3]
            if sp and sub:
                SUBS[sp].add(sub)

    def hero_of(spell_list, title='', prefer=()):
        c = Counter()
        for sp, _ in spell_list:
            for sub in SUBS.get(sp, ()):
                c[sub] += 1
        if not c:
            return None
        top = c.most_common(1)[0][1]
        cands = [sub for sub, n in c.items() if n == top]
        for sub in cands:
            if HERO_EN.get(sub, '#').lower() in title.lower():
                return sub
        for sub in prefer:
            if sub in cands:
                return sub
        return cands[0]

    # ---------------------------------------------------------------- 讀取每個專精的流派
    specs_raw = {}
    for item in raw:
        pspec, kind = spec_map[item['s']]
        L = item['L']
        builds = []
        seen = set()
        for b in item['B']:
            title, ci, si, hi = b.rsplit('~', 3)
            triple = (int(ci), int(si), int(hi))
            if triple in seen:
                continue
            seen.add(triple)
            cl, spl, hl = (parse_ids(L[i]) for i in triple)
            title = title.replace('  ', ' ').strip()
            builds.append({'t': title, 'class': cl, 'spec': spl, 'hero': hl, 'sub': hero_of(hl, title)})
        # 標題明寫的英雄天賦和抓到的英雄節點不一致時（Icy 頁面把別套流派的英雄樹沿用過來），
        # 以標題為準，英雄點法改取同專精、同英雄天賦的另一套流派
        class_subs = {sub for v in SUBS.values() for sub in v}
        for b in builds:
            named = [sub for sub in class_subs if HERO_EN.get(sub, '#').lower() in b['t'].lower()]
            if len(named) == 1 and named[0] != b['sub']:
                sib = next((x for x in builds if x['sub'] == named[0] and x is not b), None)
                if sib:
                    b['hero'], b['sub'] = sib['hero'], named[0]
                    b['note'] = f'（Icy Veins 此流派頁面的英雄天賦格與標題不一致，英雄點法改用同為【{db.SUBTREE_NAME[named[0]]}】的「{sib["t"]}」）'
        ci, si, hi = (int(x) for x in item['LB'].split('~'))
        lb = {'class': parse_ids(L[ci]), 'spec': parse_ids(L[si]), 'hero': parse_ids(L[hi])}
        lb['sub'] = hero_of(lb['hero'], prefer=[b['sub'] for b in builds])
        order = parse_order(item['O'])
        specs_raw[pspec] = {'icy': item['s'], 'kind': kind, 'builds': builds, 'lb': lb, 'order': order}

    # ---------------------------------------------------------------- 等級：逐級點法
    def order_levels(order):
        lv = {}
        for level, name in order:
            for sp in EN_TO_SPELLS.get(name.lower(), ()):
                lv.setdefault(sp, level)
        return lv
    SPEC_LEVEL = {s: order_levels(r['order']) for s, r in specs_raw.items()}

    # ---------------------------------------------------------------- 快捷鍵
    def hotkeys_for(pspec):
        sw = wow_spec[pspec]
        info = wsb.get_spells('retail', cid, pspec, 90)
        entries = sorted(info['all_levels'], key=lambda e: '1234567890'.index(e.key))
        hk = []
        for e in entries:
            name = first_name(e.name)
            sid, _n = db.resolve(cid, name, sw)
            item = {'key': e.key, 'skill': e.name, 'spell_id': sid, 'category': e.role.split('（')[0][:14] or '輸出',
                    'unlock_level': int(e.unlock_level), 'resource_hint': e.role}
            if name in DOT_NAMES:
                item['dot_lock_sec'] = 12
            hk.append(item)
        heal = wsb.HEALER_KEY_GUIDES.get((cid, pspec))
        if heal:
            for key, cat, text in heal:
                name = first_name(text)
                sid, _n = db.resolve(cid, name, sw)
                alts = [a.strip() for a in re.split(r'\s*[/／]\s*', text.split('（')[0])[1:] if a.strip()]
                paren = text.split('（', 1)[1].rstrip('）') if '（' in text else ''
                hint = '｜'.join(x for x in (('可改用 ' + '、'.join(alts)) if alts else '', paren) if x)
                hk.append({'key': key, 'skill': text.split('（')[0].strip(), 'spell_id': sid, 'category': cat,
                           'unlock_level': 0, 'resource_hint': hint or cat})
        else:
            for key, (name, cat, hint, extra) in zip('7890', utility_keys.UTILITY[(cid, pspec)]):
                sid, _n = db.resolve(cid, name, sw)
                item = {'key': key, 'skill': name, 'spell_id': sid, 'category': cat, 'unlock_level': 0, 'resource_hint': hint}
                item.update(extra)
                hk.append(item)
        for item in hk:
            if not item['spell_id']:
                del item['spell_id']
                UNRESOLVED.append(f'{cid}/{pspec} 鍵{item["key"]} {item["skill"]}')
        return hk, info

    HK = {s: hotkeys_for(s) for s in specs_raw}

    # ---------------------------------------------------------------- 節點選擇
    cls_count, hero_count, spec_count = Counter(), Counter(), {s: Counter() for s in specs_raw}
    for s, r in specs_raw.items():
        for b in r['builds']:
            cls_count.update(sp for sp, _ in b['class'])
            spec_count[s].update(sp for sp, _ in b['spec'])
            hero_count.update(sp for sp, _ in b['hero'])
        cls_count.update({sp: 2 for sp, _ in r['lb']['class']})
        spec_count[s].update({sp: 2 for sp, _ in r['lb']['spec']})
        hero_count.update(sp for sp, _ in r['lb']['hero'])

    def top_nodes(counter, limit, must=()):
        chosen = [sp for sp in must if sp in POS and counter.get(sp)]
        for sp, _ in counter.most_common():
            if len(chosen) >= limit:
                break
            if sp in POS and sp not in chosen:
                chosen.append(sp)
        return chosen[:max(limit, len(chosen))]

    all_hk_spells = {s: {h['spell_id']: h['key'] for h in HK[s][0] if h.get('spell_id')} for s in specs_raw}

    def est_level(sp, group):
        ys = sorted({POS[x][1] for x in group})
        r = ys.index(POS[sp][1]) / max(1, len(ys) - 1)
        return int(10 + r * 60)

    def node_entry(sp, tree, row, col, unlock, hotkey_of):
        en = db.EN.get(sp, '')
        has_cd = sp in db.BASE_LEVEL or 'passive' not in (db.DESC.get(sp) or '').lower()
        if sp in hotkey_of:
            impact = f'放在【鍵 {hotkey_of[sp]}】，由本程式依燈號與條件自動施放。'
            typ = 'active'
        else:
            typ = 'passive' if db.PASSIVE.get(sp, True) else 'active'
            impact = ('主動技能：需要時手動施放，或放到 1~0 空出來的格子再設定條件。' if typ == 'active'
                      else '被動強化：點了就自動生效，不新增按鍵。')
        return {
            'id': f'{pre}_{tree}_{sp}', 'name': db.TW.get(sp, en), 'en_name': en, 'row': row, 'col': col,
            'type': typ, 'max_rank': POS[sp][2], 'unlock_level': unlock, 'spell_ids': [sp],
            'plain_desc': clean_text(db.DESC.get(sp)) or f'{db.TW.get(sp, en)}（{en}）',
            'hotkey_impact': impact,
        }

    # 主動技能判定：在任何專精的 SpellBook／1~0 用到，或說明含「冷卻」「施放」等；被動以 DB2 說明判斷不可靠，採保守規則
    ACTIVE = set()
    for s in specs_raw:
        ACTIVE |= set(all_hk_spells[s])
    for sp in POS:
        d = db.DESC.get(sp) or ''
        if re.search(r'(召喚|施放後|持續\$d|擊退|昏迷|恐懼|使你免疫)', d) and not re.match(r'^(你的|使你的|提高|增加)', d):
            ACTIVE.add(sp)

    hk_any = {}
    for s in specs_raw:
        for sp, key in all_hk_spells[s].items():
            hk_any.setdefault(sp, key)

    data = {
        'schema_version': 2,
        'game_version': '12.1 (Midnight)',
        'class_id': cid,
        'class_name': db.CLASS_NAME_ZH[cid],
        'class_en_name': cls_en,
        'default_spec': cdef.specs[0].id,
        'max_level': 90,
        'hero_unlock_level': 71,
        'level_milestones': [10, 15, 20, 30, 45, 60, 70, 90],
        'spec_ids': {s: wow_spec[s] for s in specs_raw},
        'starter_spec_ids': starter,
    }

    # 職業樹
    must_cls = [sp for sp in hk_any if sp in POS and cls_count.get(sp)]
    cls_sp = top_nodes(cls_count, 20, must_cls)
    cls_level = {}
    for sp in cls_sp:
        lvs = [SPEC_LEVEL[s][sp] for s in specs_raw if sp in SPEC_LEVEL[s]]
        cls_level[sp] = min(lvs) if lvs else est_level(sp, cls_sp)
    placed, nrows = layout(cls_sp, POS, 4)
    data['class_tree'] = {
        'title': f'{db.CLASS_NAME_ZH[cid]}通用職業樹（Class Tree）', 'cols': 4, 'rows': nrows,
        'nodes': [node_entry(sp, 'cls', r, c, cls_level[sp], hk_any) for sp, r, c in placed], 'edges': [],
    }
    CLASS_IDS = {sp: f'{pre}_cls_{sp}' for sp in cls_sp}

    # 英雄樹
    subs = []
    for s, r in specs_raw.items():
        for b in r['builds'] + [r['lb']]:
            if b['sub'] and b['sub'] not in subs:
                subs.append(b['sub'])
    HERO_KEY = {sub: slug(HERO_EN[sub]) for sub in subs}
    hero_level = {}
    for s, r in specs_raw.items():
        for level, name in r['order']:
            if level >= 71:
                for sp in EN_TO_SPELLS.get(name.lower(), ()):
                    hero_level.setdefault(sp, level)
    data['hero_trees'] = {}
    for sub in subs:
        key = HERO_KEY[sub]
        spells = [sp for sp in POS if sub in SUBS.get(sp, ())]
        used = Counter({sp: hero_count.get(sp, 0) for sp in spells})
        chosen = [sp for sp, n in used.most_common() if n][:12]
        if len(chosen) < 12:
            chosen += [sp for sp in sorted(spells, key=lambda x: (POS[x][1], POS[x][0])) if sp not in chosen][:12 - len(chosen)]
        top_y = min(POS[sp][1] for sp in chosen)
        placed, nrows = layout(chosen, POS, 3)
        nodes = []
        for sp, r_, c_ in placed:
            lv = hero_level.get(sp) or (71 if POS[sp][1] == top_y else 71 + min(19, (POS[sp][1] - top_y) // 300 * 3 + 2))
            nodes.append(node_entry(sp, key[:4], r_, c_, max(71, lv), {}))
        nodes.sort(key=lambda n: (n['unlock_level'], n['row'], n['col']))
        sub_row = next(r for r in db.rows('TraitSubTree') if int(r['ID']) == sub)
        data['hero_trees'][key] = {
            'id': key, 'name': db.SUBTREE_NAME[sub], 'en_name': HERO_EN[sub], 'specs': [],
            'summary': clean_text(sub_row['Description_lang'], 120), 'cols': 3, 'rows': nrows, 'nodes': nodes, 'edges': [],
        }
    HERO_NODE = {k: {n['spell_ids'][0]: n['id'] for n in t['nodes']} for k, t in data['hero_trees'].items()}
    HERO_UNLOCK = {k: {n['spell_ids'][0]: n['unlock_level'] for n in t['nodes']} for k, t in data['hero_trees'].items()}

    def points(spell_list, ids, unlock_of, order_lv=None):
        out = []
        for sp, rank in spell_list:
            if sp in ids:
                at = (order_lv or {}).get(sp, unlock_of.get(sp, 10))
                out.append({'id': ids[sp], 'rank': min(rank, POS[sp][2]), 'at_level': at})
        return sorted(out, key=lambda p: p['at_level'])

    rot_default = {'talents': '', 'rotation': '', 'aoe': ''}
    data['specs'] = {}
    data['aoe_priorities'] = {}
    data['draft'] = {}
    data['sources'] = []
    for s, r in specs_raw.items():
        sdef = reg_specs[s]
        icy_spec = r['icy']
        url = f'https://www.icy-veins.com/wow/{icy_spec}-{icy_cls}-pve-{r["kind"]}-spec-builds-talents'
        lev_url = f'https://www.icy-veins.com/wow/{icy_spec}-{icy_cls}-leveling-guide'
        data['sources'] += [{'site': ICY_DATE, 'url': url}, {'site': ICY_LEV, 'url': lev_url}]
        hotkeys, info = HK[s]
        must = [sp for sp in all_hk_spells[s] if sp in POS and spec_count[s].get(sp)]
        sp_list = top_nodes(spec_count[s], 20, must)
        lv = {sp: SPEC_LEVEL[s].get(sp, est_level(sp, sp_list)) for sp in sp_list}
        placed, nrows = layout(sp_list, POS, 4)
        tag = re.sub(r'[^a-z]', '', s)[:3]
        nodes = [node_entry(sp, tag, rr, cc, lv[sp], all_hk_spells[s]) for sp, rr, cc in placed]
        SPEC_IDS = {n['spell_ids'][0]: n['id'] for n in nodes}
        talent_id = {**CLASS_IDS, **SPEC_IDS}
        for h in hotkeys:
            sid = h.get('spell_id')
            if not h['unlock_level']:
                h['unlock_level'] = SPEC_LEVEL[s].get(sid) or cls_level.get(sid) or max(10, min(80, db.BASE_LEVEL.get(sid) or 10))
            if sid in talent_id and sid not in db.SPEC_SPELLS[wow_spec[s]] and h['unlock_level'] >= 10:
                h['required_talent'] = talent_id[sid]

        rot = wsb.SPEC_ROTATION_GUIDES.get((cid, s), rot_default)
        talents_txt = rot.get('talents', '')
        core = talents_txt.split('核心：', 1)[1] if '核心：' in talents_txt else talents_txt
        healer = sdef.role == 'healer'
        principle = rot.get('rotation', '')
        if healer:
            principle = ('【補師先顧血再打怪】隊友掉血時依 7→8→9→0 補（' +
                         '、'.join(first_name(h['skill']) for h in hotkeys[6:]) + '）；沒人掉血就用 1～6 打怪。' + principle)
        opener = rot.get('aoe', '')

        def stages(hero_key):
            out = []
            by_lv = defaultdict(list)
            for h in hotkeys:
                by_lv[h['unlock_level']].append(h)
            for lvl in sorted(by_lv):
                if lvl > 70:
                    continue
                hs = by_lv[lvl]
                keys = '、'.join(f'【鍵 {h["key"]} {first_name(h["skill"])}】' for h in hs)
                cats = '；'.join(f'{first_name(h["skill"])}：{h["category"]}' for h in hs)
                out.append({'min_level': lvl, 'title': f'Lv.{lvl} 解鎖 ' + '、'.join(first_name(h['skill']) for h in hs),
                            'text': f'{keys}可以開始用。{cats}。'})
            # 合併成最多 6 段，保留第一段
            while len(out) > 6:
                i = min(range(1, len(out) - 1), key=lambda k: out[k + 1]['min_level'] - out[k]['min_level'])
                a, b = out[i], out.pop(i + 1)
                a['title'] = a['title'] + '／' + b['title'].split(' 解鎖 ', 1)[1]
                a['title'] = f'Lv.{a["min_level"]}～{b["min_level"]} 解鎖 ' + a['title'].split(' 解鎖 ', 1)[1]
                a['text'] = a['text'] + b['text']
            hz = data['hero_trees'][hero_key]['name'] if hero_key in data['hero_trees'] else '英雄天賦'
            out.append({'min_level': 71, 'title': 'Lv.71 英雄天賦',
                        'text': f'照流派點【{hz}】英雄天賦（多為被動強化），按鍵不變。'})
            return out

        builds = {}
        lh = HERO_KEY.get(r['lb']['sub'])
        builds['leveling'] = {
            'name': f'練等流（Icy Veins 逐級點法・{data["hero_trees"][lh]["name"]}）' if lh else '練等流（Icy Veins 逐級點法）',
            'hero_tree': lh,
            'summary': 'Icy Veins 練等指南的逐級點法：每升一級點哪一格都照順序排好。',
            'one_liner': core,
            'beginner_principle': principle,
            'opener_burst': opener,
            'class_points': points(r['lb']['class'], CLASS_IDS, cls_level, SPEC_LEVEL[s]),
            'hero_points': points(r['lb']['hero'], HERO_NODE.get(lh, {}), HERO_UNLOCK.get(lh, {}), hero_level) if lh else [],
            'spec_points': points(r['lb']['spec'], SPEC_IDS, lv, SPEC_LEVEL[s]),
            'stage_guides': stages(lh),
            'source': {'site': ICY_LEV, 'url': lev_url, 'build': 'Leveling Talents（逐級點法）'},
        }
        hero_opts = []
        if lh:
            hero_opts.append(lh)
        for b in r['builds']:
            hk_ = HERO_KEY.get(b['sub'])
            if not hk_:
                continue
            if hk_ not in hero_opts:
                hero_opts.append(hk_)
            kind, kzh, qual, qzh = build_kind(b['t'])
            bid = '_'.join(x for x in (kind, qual, hk_) if x)
            n = 2
            base = bid
            while bid in builds:
                bid = f'{base}_{n}'
                n += 1
            hz = data['hero_trees'][hk_]['name']
            builds[bid] = {
                'name': f'{kzh}{qzh}流（{hz}）' + ('' if bid == base else f'・方案{"二三四五"[n - 3]}'),
                'hero_tree': hk_,
                'summary': f'{ICY_DATE.split("（")[0]} 滿級配點（{b["t"]}），英雄天賦【{hz}】：{data["hero_trees"][hk_]["summary"]}' + b.get('note', ''),
                'one_liner': core,
                'beginner_principle': principle,
                'opener_burst': opener,
                'class_points': points(b['class'], CLASS_IDS, cls_level),
                'hero_points': points(b['hero'], HERO_NODE[hk_], HERO_UNLOCK[hk_]),
                'spec_points': points(b['spec'], SPEC_IDS, lv),
                'stage_guides': stages(hk_),
                'source': {'site': ICY_DATE, 'url': url, 'build': b['t']},
            }
        for hk_ in hero_opts:
            if s not in data['hero_trees'][hk_]['specs']:
                data['hero_trees'][hk_]['specs'].append(s)
        spec_en = icy_spec.replace('-', ' ').title()
        zh = sdef.name.split(' ')[0]
        data['specs'][s] = {
            'name': f'{zh}（{spec_en}）', 'short_name': zh, 'recommended': s == cdef.specs[0].id,
            'hero_tree_options': hero_opts, 'tree_title': f'{zh}專精樹（{spec_en} Spec Tree）',
            'cols': 4, 'rows': nrows, 'nodes': nodes, 'edges': [],
            'hotkeys': hotkeys, 'builds': builds,
        }
        # AoE 白名單：Python 技能頁 Lv.90 的 AoE 順序（已含刻意排除的鍵），後面接 7~0
        aoe_keys = [k for k in info['recommended_aoe_priority'].split(',') if k]
        data['aoe_priorities'][s] = [f'Skill_{k}' for k in aoe_keys + [k for k in '7890' if k not in aoe_keys]]
        data['draft'][s] = ({'combat_mode': 'auto', 'lowhp_key': None, 'interrupt_key': None} if healer
                            else {'combat_mode': 'auto', 'lowhp_key': '9', 'interrupt_key': '7'})
    # specs 依 Python 技能頁順序
    data['specs'] = {s.id: data['specs'][s.id] for s in cdef.specs if s.id in data['specs']}
    return data


UNRESOLVED = []
if __name__ == '__main__':
    out_dir = Path(os.environ.get('TALENT_OUT_DIR', PYDIR / 'data'))
    out_dir.mkdir(exist_ok=True)
    which = sys.argv[2:] or list(CLASSES)
    for cid in which:
        d = build_class(cid)
        p = out_dir / f'{cid}_talents.json'
        p.write_text(json.dumps(d, ensure_ascii=False, indent=1), encoding='utf-8')
        nb = sum(len(s['builds']) for s in d['specs'].values())
        print(f'{cid}: specs={list(d["specs"])} builds={nb} heroes={[h["name"] for h in d["hero_trees"].values()]}')
    if UNRESOLVED:
        print('UNRESOLVED:', UNRESOLVED)
