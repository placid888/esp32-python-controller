"""產生天賦頁（rogue_talent_guide.py）的 Python 對照答案：data/talent_golden.json。

Rust 執行時直接讀 python/data/<職業>_talents.json，這裡只匯出比對用的輸出：
各職業 × 專精 × 流派 × 等級 × 幾種 /eab 狀態的檢查清單、Pending.lua、點數分配，以及名稱換行。
用法：python rust-app/tools/export_talent_golden.py
"""
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY = ROOT / 'python'
sys.path.insert(0, str(PY))

import rogue_talent_guide as rtg  # noqa: E402


def snapshot_json(snap):
    return {'level': snap['level'], 'spec_id': snap['spec_id'], 'spec_name': snap['spec_name'],
            'known_spells': {str(k): v for k, v in snap['known_spells'].items()},
            'known_passives': {str(k): v for k, v in snap['known_passives'].items()}}


def make_snapshot(level, spec_id, spec_name, spells, passives):
    return {'level': level, 'spec_id': spec_id, 'spec_name': spec_name, 'known_spells': spells,
            'known_passives': passives, 'known_spell_names': set(spells.values()),
            'known_passive_names': set(passives.values())}


def states_for(data, spec_id, spec, build):
    nodes = list(data['class_tree']['nodes']) + list(spec['nodes'])
    hero = data.get('hero_trees', {}).get(build.get('hero_tree'))
    if hero:
        nodes += hero['nodes']
    spells, passives = {}, {}
    for i, n in enumerate(nodes):
        if i % 2:
            continue
        ids = n.get('spell_ids') or []
        if ids:
            (spells if i % 4 == 0 else passives)[int(ids[0])] = n['name']
        else:
            passives[900000 + i] = n['name']   # 只能用名稱比對
    want = int(rtg.spec_ids_of(data).get(spec_id, 0) or 0)
    starter = sorted(rtg.starter_ids_of(data))[0]
    out = [('none', None)]
    out.append(('match', {
        'action_bar': {'enabled': True},
        'slot_rules': {2: {'enabled': False}, 3: {'dotLockSec': 0}, 5: {'dotLockSec': 6}},
        'blocks': {'interrupt': {'enabled': True}, 'lowhp': {'enabled': False}, 'x13': {'enabled': True, 'logicKey': 'target_enrage'}},
        'player_snapshot': make_snapshot(80, want, '', spells, passives),
    }))
    out.append(('starter', {
        'action_bar': {'enabled': True}, 'slot_rules': {}, 'blocks': {},
        'player_snapshot': make_snapshot(8, starter, '初始', spells, passives),
    }))
    out.append(('other', {
        'action_bar': {'enabled': False}, 'slot_rules': {'4': {'enabled': False}}, 'blocks': {'proc1': {'enabled': True}},
        'player_snapshot': make_snapshot(60, want + 1000, '別的專精', {}, {}),
    }))
    out.append(('nosnap', {'action_bar': {'enabled': True}, 'slot_rules': {}, 'blocks': {}, 'player_snapshot': None}))
    return out


def state_json(st):
    if st is None:
        return None
    return {'action_bar': st['action_bar'], 'slot_rules': {str(k): v for k, v in st['slot_rules'].items()},
            'blocks': st['blocks'],
            'player_snapshot': snapshot_json(st['player_snapshot']) if st['player_snapshot'] else None}


def sha(text):
    return hashlib.sha256(text.encode('utf-8')).hexdigest()


def checks_text(checks):
    return '\n'.join(f'{sev}\t{msg}' for sev, msg in checks)


def main():
    cases, wraps = [], []
    for cid in rtg.available_classes():
        data = rtg.load_class_data(cid)
        for sid, spec in data['specs'].items():
            for bid, build in spec['builds'].items():
                states = states_for(data, sid, spec, build)
                entry = {'class_id': cid, 'spec_id': sid, 'build_id': bid,
                         'states': {name: state_json(st) for name, st in states}, 'levels': []}
                for lv in (10, 45, 71, 90):
                    pts = rtg.resolve_build_points(build, lv, int(data.get('hero_unlock_level', 71)))
                    checks = {name: checks_text(rtg.evaluate_eab_checks(data, sid, bid, lv, st))
                              for name, st in states if lv in (10, 90) or name == 'match'}
                    lua = rtg.pending_bar_lua(data, sid, bid, lv, 'T')
                    full = not any(c['class_id'] == cid for c in cases)
                    entry['levels'].append({'level': lv, 'points': list(pts), 'lua_sha': sha(lua),
                                            'checks_sha': {k: sha(v) for k, v in checks.items()},
                                            'full': {'lua': lua, 'checks': checks} if full else None})
                cases.append(entry)
        for tree in [data['class_tree']] + list(data.get('hero_trees', {}).values()) + list(data['specs'].values()):
            for n in tree.get('nodes', []):
                for per, ml in ((3, 2), (5, 2), (4, 1)):
                    wraps.append([n['name'], per, ml, rtg.wrap_node_name(n['name'], per, ml)])
    out = Path(__file__).resolve().parents[1] / 'data' / 'talent_golden.json'
    out.write_text(json.dumps({'cases': cases, 'wraps': wraps}, ensure_ascii=False), encoding='utf-8')
    print('ok', len(cases), 'cases', len(wraps), 'wraps', out.stat().st_size, 'bytes')


if __name__ == '__main__':
    main()
