"""產生 python/data/spell_info_12_1.json：各專精 1~0 技能的施法類型與傷害係數（技能計算用）。

每個技能：
  kind     instant（瞬發）／cast（讀條）／channel（引導）
  cast     讀條秒數（瞬發 0）
  channel  引導秒數（非引導 0）
  coef     傷害係數合計（法術強度或攻擊強度的倍數，同一專精內可互相比較；0＝遊戲資料找不到，例如地面效果類）
           直接傷害取 EffectBonusCoefficient／BonusCoefficientFromAP；持續傷害（光環 3）為每跳係數 × 跳數；
           觸發飛彈／觸發技能（效果 32、64）順著觸發的技能再找一層。天賦、精通、增傷光環都不計，只是初版權重。

來源：wago.tools 12.1.7 DB2 SpellMisc（CastingTimeIndex、DurationIndex、Attributes_1 引導旗標）、SpellCastTimes、
SpellDuration、SpellEffect。
用法：WOW_DB2_DIR=<DB2 CSV 目錄> python build_spell_info.py <python 專案目錄>
"""
import csv
import json
import os
import sys
from collections import defaultdict
from pathlib import Path

PYDIR = Path(sys.argv[1])
sys.path.insert(0, str(PYDIR))
DB = Path(os.environ.get('WOW_DB2_DIR', Path(__file__).resolve().parent / 'db2'))
csv.field_size_limit(10 ** 9)

import class_logic_presets as clp  # noqa: E402
import class_registry  # noqa: E402

CHANNELED_FLAGS = 0x4 | 0x40       # SPELL_ATTR1_IS_CHANNELLED／IS_SELF_CHANNELLED
DIRECT_DAMAGE = {2}                # SCHOOL_DAMAGE
TRIGGERS = {32, 64, 142}           # TRIGGER_MISSILE、TRIGGER_SPELL、TRIGGER_SPELL_WITH_VALUE
APPLY_AURA = {6, 35, 119, 128}
PERIODIC_DAMAGE_AURAS = {3, 89}
PERIODIC_TRIGGER_AURAS = {23, 227}  # PERIODIC_TRIGGER_SPELL、PERIODIC_TRIGGER_SPELL_WITH_VALUE


def rows(name):
    with open(DB / f'{name}.csv', encoding='utf-8') as f:
        return list(csv.DictReader(f))


cast_ms = {int(r['ID']): int(r['Base'] or 0) for r in rows('SpellCastTimes')}
dur_ms = {int(r['ID']): int(r['Duration'] or 0) for r in rows('SpellDuration')}
misc = {}
for r in rows('SpellMisc'):
    if r['DifficultyID'] == '0':
        misc.setdefault(int(r['SpellID']), r)
effects = defaultdict(list)
for r in rows('SpellEffect'):
    if r['DifficultyID'] == '0':
        effects[int(r['SpellID'])].append(r)


def duration_s(sid):
    m = misc.get(sid)
    if not m:
        return 0.0
    d = dur_ms.get(int(m['DurationIndex'] or 0), 0)
    return max(0.0, d / 1000.0)


def coef_of(sid, depth=0):
    total = 0.0
    for e in effects.get(sid, ()):
        eff = int(e['Effect'] or 0)
        sp = float(e['EffectBonusCoefficient'] or 0)
        ap = float(e['BonusCoefficientFromAP'] or 0)
        c = max(sp, ap)
        if eff in DIRECT_DAMAGE:
            total += c
        elif eff in APPLY_AURA and int(e['EffectAura'] or 0) in PERIODIC_DAMAGE_AURAS:
            period = int(e['EffectAuraPeriod'] or 0) / 1000.0
            dur = duration_s(sid)
            ticks = max(1, round(dur / period)) if period > 0 and dur > 0 else 1
            total += c * ticks
        elif eff in APPLY_AURA and int(e['EffectAura'] or 0) in PERIODIC_TRIGGER_AURAS and depth < 2:
            # 引導技每跳觸發一次另一個技能（秘法飛彈、急速射擊）：觸發技能的係數 × 跳數
            trig = int(e['EffectTriggerSpell'] or 0)
            period = int(e['EffectAuraPeriod'] or 0) / 1000.0
            dur = duration_s(sid)
            if trig and trig != sid and period > 0 and dur > 0:
                total += coef_of(trig, depth + 1) * max(1, round(dur / period))
        elif eff in TRIGGERS and depth < 2:
            trig = int(e['EffectTriggerSpell'] or 0)
            if trig and trig != sid:
                total += coef_of(trig, depth + 1)
    return total


EN = {int(r['ID']): r['Name_lang'] for r in rows('SpellName_enUS')}
BY_EN = defaultdict(list)
for _sid, _n in EN.items():
    BY_EN[_n].append(_sid)


def same_name_coef(sid):
    """遊戲用程式碼觸發同名傷害技能（秘法飛彈 7268、急速射擊 257045、暴風雪每跳）：資料表沒有連結，
    改找同英文名稱、有傷害係數的技能，乘上本技能週期光環的跳數（沒有週期就算 1 跳）。"""
    name = EN.get(sid)
    if not name:
        return 0.0
    # 同名的多半還有怪物／舊版本：只看直接傷害係數，取 ID 最接近的（玩家用的觸發技能通常緊接在後）
    cands = []
    for o in BY_EN[name]:
        if o == sid:
            continue
        direct = sum(max(float(e['EffectBonusCoefficient'] or 0), float(e['BonusCoefficientFromAP'] or 0))
                     for e in effects.get(o, ()) if int(e['Effect'] or 0) in DIRECT_DAMAGE)
        if direct > 0:
            cands.append((abs(o - sid), direct))
    if not cands:
        return 0.0
    best = min(cands)[1]
    dur = duration_s(sid)
    for e in effects.get(sid, ()):
        period = int(e['EffectAuraPeriod'] or 0) / 1000.0
        if int(e['Effect'] or 0) in APPLY_AURA and period > 0 and dur > 0:
            return best * max(1, round(dur / period))
    return best


def info(sid):
    m = misc.get(sid)
    cast = cast_ms.get(int(m['CastingTimeIndex'] or 0), 0) / 1000.0 if m else 0.0
    chan = 0.0
    if m and int(m['Attributes_1'] or 0) & CHANNELED_FLAGS:
        chan = duration_s(sid)
    kind = 'channel' if chan > 0 else ('cast' if cast > 0 else 'instant')
    coef = coef_of(sid)
    src = 'db2'
    if coef <= 0:
        coef = same_name_coef(sid)
        src = 'same_name' if coef > 0 else 'none'
    return {'kind': kind, 'cast': round(cast, 2), 'channel': round(chan, 2), 'coef': round(coef, 4), 'src': src}


import re  # noqa: E402
import wow_spellbook  # noqa: E402

# 只收各專精 1~0 實際會用到的技能：技能頁（1~6）＋天賦頁資料的 7~0
wanted = set()
for cid, cdef in class_registry.CLASSES.items():
    for sdef in cdef.specs:
        ids = clp.talent_spell_ids(cid, sdef.id)
        names = {re.split(r'\s*[/／]\s*', str(e.name))[0].split('（')[0].strip()
                 for e in wow_spellbook.get_spells('retail', cid, sdef.id, 90)['all_levels']}
        names |= {h['name'] for h in clp.utility_hotkeys(cid, sdef.id)}
        wanted.update(ids[n] for n in names if n in ids)

out = {str(sid): info(sid) for sid in sorted(wanted) if sid in misc}
dest = PYDIR / 'data' / 'spell_info_12_1.json'
dest.write_text(json.dumps({
    '_note': '技能 ID → 施法類型（instant／cast／channel）、讀條秒數、引導秒數、傷害係數（wago 12.1.7 DB2；天賦與增傷不計）',
    'spells': out}, ensure_ascii=False, separators=(',', ':')), encoding='utf-8')
kinds = defaultdict(int)
for v in out.values():
    kinds[v['kind']] += 1
print('written', dest, len(out), dict(kinds), 'with coef', sum(1 for v in out.values() if v['coef'] > 0))
