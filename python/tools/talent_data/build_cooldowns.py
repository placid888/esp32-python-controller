"""產生 python/data/spell_cooldowns_12_1.json：各專精 1~0 用到的技能 → [冷卻秒數, 充能層數]。

戰鬥效率分析用：有冷卻的技能放出去後燈會熄（進冷卻），一段連續亮燈裡最多只能放「充能層數」次；
燈一直亮卻被一直按，就是放不出去。沒有冷卻的填充技不受影響。

來源：wago.tools 12.1.7 DB2 SpellCooldowns（RecoveryTime／CategoryRecoveryTime）、SpellCategories（ChargeCategory）、
SpellCategory（MaxCharges、ChargeRecoveryTime）。
用法：WOW_DB2_DIR=<DB2 CSV 目錄> python build_cooldowns.py <python 專案目錄>
"""
import csv
import json
import os
import sys
from pathlib import Path

PYDIR = Path(sys.argv[1])
sys.path.insert(0, str(PYDIR))
DB = Path(os.environ.get('WOW_DB2_DIR', Path(__file__).resolve().parent / 'db2'))
csv.field_size_limit(10 ** 9)

import class_logic_presets as clp  # noqa: E402
import class_registry  # noqa: E402


def rows(name):
    with open(DB / f'{name}.csv', encoding='utf-8') as f:
        return list(csv.DictReader(f))


cooldown = {}
for r in rows('SpellCooldowns'):
    if r['DifficultyID'] != '0':
        continue
    ms = max(int(r['RecoveryTime'] or 0), int(r['CategoryRecoveryTime'] or 0))
    cooldown[int(r['SpellID'])] = ms
charge_cat = {}
for r in rows('SpellCategories'):
    if r['DifficultyID'] == '0' and int(r['ChargeCategory'] or 0):
        charge_cat[int(r['SpellID'])] = int(r['ChargeCategory'])
cat = {int(r['ID']): (int(r['MaxCharges'] or 0), int(r['ChargeRecoveryTime'] or 0)) for r in rows('SpellCategory')}

wanted = set()
for cid, cdef in class_registry.CLASSES.items():
    for sdef in cdef.specs:
        wanted.update(clp.talent_spell_ids(cid, sdef.id).values())

out = {}
for sid in sorted(wanted):
    charges, cd_ms = 1, cooldown.get(sid, 0)
    cc = charge_cat.get(sid)
    if cc and cc in cat and cat[cc][0] > 1:
        charges = cat[cc][0]
        cd_ms = max(cd_ms, cat[cc][1])
    if cd_ms or charges > 1:
        out[str(sid)] = [round(cd_ms / 1000, 1), charges]

dest = PYDIR / 'data' / 'spell_cooldowns_12_1.json'
dest.write_text(json.dumps({'_note': '技能 ID → [冷卻秒數, 充能層數]（wago 12.1.7 DB2；天賦改冷卻不計）', 'spells': out},
                           ensure_ascii=False, indent=0), encoding='utf-8')
print('written', dest, len(out), 'of', len(wanted))
