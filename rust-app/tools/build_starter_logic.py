"""產生 rust-app/data/starter_logic.json：各職業還沒選專精時（未滿 10 級）的循環。

技能與學習等級來自 wago.tools 的 DB2 CSV（SkillLineAbility、SpellLevels、SpellName 的 zhTW）。
只有下面 PLAN 的「哪個鍵、什麼條件」是人工排的；編號、名稱、等級都從資料表查，查不到就停下來。

用法：WOW_DB2_DIR=C:/esp/db2-版本 python tools/build_starter_logic.py
"""
import csv
import json
import os
from pathlib import Path

DB = Path(os.environ['WOW_DB2_DIR'])
OUT = Path(__file__).resolve().parents[1] / 'data' / 'starter_logic.json'
LINE = {'warrior': 840, 'paladin': 800, 'hunter': 795, 'rogue': 921, 'priest': 804, 'death_knight': 796, 'shaman': 924,
        'mage': 904, 'warlock': 849, 'monk': 829, 'druid': 798, 'demon_hunter': 1848, 'evoker': 2810}
START = {'death_knight': 8, 'demon_hunter': 8}

DOT = {'dotLockSec': '@dot_lock_12'}
STILL = {'noMove': '@no_cast_while_moving'}
HURT = {'targetMode': 'self_lowhp', 'selfHpBelow': '@self_heal_hp'}

# 職業 → (說明, [(鍵, 技能編號, 用途, 條件)])；鍵 1~6 越前面越優先，7 斷法、9 保命交給防護去按
PLAN = {
    'warrior': ('勝利衝擊亮了先補血，再打盾牌猛擊（要拿盾），怒氣夠就猛擊；距離夠遠時用衝鋒接近。', [
        ('1', 34428, 'builder', {}), ('2', 23922, 'builder', {}), ('3', 1464, 'spender', {}), ('4', 100, 'gap_closer', {}),
        ('7', 6552, 'interrupt', {})]),
    'paladin': ('三點聖能打公正之盾（要拿盾），再來審判、十字軍聖擊；奉獻進入戰鬥後才放。', [
        ('1', 53600, 'spender', {}), ('2', 20271, 'builder', {}), ('3', 35395, 'builder', {}), ('4', 26573, 'aoe', {'combatOnly': True}),
        ('9', 19750, 'lowhp', {})]),
    'hunter': ('集中值夠就打秘法射擊，不夠用穩固射擊回復（可以邊走邊放）。', [
        ('1', 185358, 'spender', {}), ('2', 56641, 'builder', {}), ('9', 109304, 'lowhp', {})]),
    'rogue': ('鍵 6 邪惡攻擊存連擊點，存滿打鍵 3 剔骨；鍵 2 潛行起手（7 級前偷襲、7 級起伏擊）只在潛行時亮。', [
        ('2', 1833, 'stealth_opener', {}), ('2', 8676, 'stealth_opener', {'stealthOnly': '@stealth_only_opener'}),
        ('3', 196819, 'finisher', {'secMin': '@finisher_cp'}), ('6', 1752, 'builder', {}),
        ('7', 1766, 'interrupt', {}), ('9', 185311, 'lowhp', {})]),
    'priest': ('血量偏低先套真言術：盾，再上暗言術：痛，其餘時間用懲擊。', [
        ('1', 17, 'defensive', HURT), ('2', 589, 'dot', DOT), ('3', 585, 'filler', STILL), ('9', 2061, 'lowhp', {})]),
    'death_knight': ('符能夠就放死亡纏繞，其餘用符文打擊。', [
        ('1', 47541, 'spender', {}), ('2', 316239, 'builder', {})]),
    'shaman': ('先上烈焰震擊，近身打原始之擊，其餘用閃電箭。', [
        ('1', 470411, 'dot', DOT), ('2', 73899, 'builder', {}), ('3', 188196, 'filler', STILL), ('9', 8004, 'lowhp', {})]),
    'mage': ('火焰衝擊好了就放，其餘用寒冰箭。', [
        ('1', 319836, 'builder', {}), ('2', 116, 'filler', STILL), ('7', 2139, 'interrupt', {})]),
    'warlock': ('先上腐蝕術，其餘用暗影箭。小鬼要自己先召喚。', [
        ('1', 172, 'dot', DOT), ('2', 686, 'filler', STILL), ('9', 104773, 'lowhp', {})]),
    'monk': ('血量偏低先用斗轉星移，真氣夠打滅寂腿，其餘用虎掌。', [
        ('1', 322101, 'defensive', HURT), ('2', 100784, 'spender', {}), ('3', 100780, 'builder', {}), ('9', 116670, 'lowhp', {})]),
    'druid': ('維持人形打：先上月火術，其餘用憤怒。變成獵豹或熊時這些技能不能用。', [
        ('1', 8921, 'dot', DOT), ('2', 5176, 'filler', STILL), ('9', 8936, 'lowhp', {})]),
    'demon_hunter': ('魔怒夠就放混沌之擊，其餘用惡魔之咬。', [
        ('1', 344862, 'spender', {}), ('2', 344859, 'builder', {})]),
    'evoker': ('站著用生命烈焰，移動時用蒼藍打擊。', [
        ('1', 361469, 'filler', STILL), ('2', 362969, 'builder', {})]),
}


def rows(name):
    csv.field_size_limit(10 ** 9)
    with open(DB / f'{name}.csv', encoding='utf-8') as f:
        yield from csv.DictReader(f)


def knob(key, label, default, kind='bool', lo=0, hi=100, unit='', hint=''):
    return {'key': key, 'label': label, 'kind': kind, 'default': default, 'min_val': lo, 'max_val': hi, 'unit': unit, 'hint': hint,
            'choices': []}


def main():
    want = {s for _, p in PLAN.values() for _, s, _, _ in p}
    names = {int(r['ID']): r['Name_lang'] for r in rows('SpellName') if int(r['ID']) in want}
    level = {int(r['SpellID']): max(int(r['BaseLevel']), int(r['SpellLevel'])) for r in rows('SpellLevels')
             if int(r['SpellID']) in want and r['DifficultyID'] == '0'}
    # AcquireMethod 2＝到了等級自動學會（天賦是別的值）
    auto = {(int(r['SkillLine']), int(r['Spell'])) for r in rows('SkillLineAbility') if r['AcquireMethod'] == '2'}
    out = {}
    for cid, (text, plan) in PLAN.items():
        slots, tpl, knobs = [], [], []
        for key, sid, role, rule in plan:
            assert (LINE[cid], sid) in auto, f'{cid} {sid} 不是升級自動學會的技能'
            lv = max(level.get(sid, 0), 1)
            assert lv < 10, f'{cid} {sid} 要 {lv} 級'
            slots.append({'key': key, 'name': names[sid], 'id': sid, 'unlock_level': lv, 'role': role})
            if rule:
                tpl.append([key, rule])
        by = {r: '、'.join(s['name'] for s in slots if s['role'] == r) for r in ('dot', 'filler', 'defensive', 'interrupt', 'lowhp')}
        if cid == 'rogue':
            knobs += [knob('finisher_cp', '剔骨最低連擊點', 4, 'int', 1, 6, '星', '存滿此星數才亮綠燈施放終結技'),
                      knob('stealth_only_opener', '鍵 2 潛行起手（偷襲／Lv.7 起伏擊）限潛行亮燈', True)]
        if by['dot']:
            knobs.append(knob('dot_lock_enable', f'{by["dot"]}啟用 12 秒防連發', True))
        if by['filler']:
            knobs.append(knob('no_cast_while_moving', f'移動中不放讀條技（{by["filler"]}）', True))
        if by['defensive']:
            knobs.append(knob('self_heal_hp', f'血量低於多少就用{by["defensive"]}', 55, 'int', 10, 90, '%'))
        util = [s['key'] for s in slots if s['role'] in ('interrupt', 'lowhp')]
        if util:
            what = '／'.join(f'鍵 {s["key"]} {s["name"]}' for s in slots if s['key'] in util)
            knobs.append(knob('exclude_utility_keys', f'{what} 不參與一般輸出（交給自動斷法與保命）', True))
            text += f'{what} 交給自動斷法與低血保命。'
        out[cid] = {
            'logic': {'summary': f'新手期（{START.get(cid, 1)}～9 級，還沒選專精）：{text}', 'knobs': knobs, 'slot_templates': tpl,
                      'utility_keys': util, 'show_hunter_barbed': False, 'show_hunter_mark': False,
                      'default_combat_mode': 'manual_first_hit' if cid == 'rogue' else None, 'heal_keys': []},
            'slots': slots,
        }
        print(cid, ' '.join(f'{s["key"]}:{s["name"]}({s["unlock_level"]})' for s in slots))
    OUT.write_text(json.dumps(out, ensure_ascii=False, indent=1) + '\n', encoding='utf-8', newline='\n')


if __name__ == '__main__':
    main()
