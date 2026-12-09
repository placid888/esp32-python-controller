"""技能計算（虛擬，不需要真實傷害）：依遊戲資料估每個鍵的價值，算出不同情境的建議技能順序。

資料：
- 施法類型／讀條／引導秒數／傷害係數：data/spell_info_12_1.json（DB2；天賦、精通、增傷不計，是初版權重）
- 冷卻／充能：data/spell_cooldowns_12_1.json
- 目前鍵位與條件：Python 技能頁（wow_spellbook）＋職業邏輯（class_logic_presets）

情境：
- stationary 站樁：讀條都放得完，順序維持攻略（目前設定）。
- mobile     高機動（類 PvP 環境、一直移動）：站著不動的時間平均 stand_s 秒（指數分布），
             讀條技能放完機率 = e^(-讀條/stand_s)，引導技平均能引導的比例 = stand_s/引導 × (1 - e^(-引導/stand_s))。
             站著時讀條優先、移動中「移動中不放」讓讀條熄燈改放瞬發，所以一般讀條維持順序；
             完成率低於三成的超長讀條／引導排到最後（觸發瞬發的照舊）。
- quick      練等快殺：怪一兩招就死，持續傷害（DoT）來不及跳完，往後排到填充技前面。
- elite      精英／王長戰：維持攻略順序（持續傷害、大招照常），當「王色塊亮」時的順序。

只調整「順序」這種保守的變動；門檻數值的優化交給木樁實驗比較。所有建議都是估算，
套用後用戰鬥報告的「和上一場比較」確認有沒有變好。
"""
import math
import re
import statistics

import class_logic_presets as clp
import class_registry
import wow_spellbook

SCENARIOS = {
    'stationary': ('站樁打王／木樁', '讀條都放得完，維持目前攻略順序'),
    'mobile': ('高機動（類 PvP、一直移動）', '站著先讀條、移動改放瞬發；太長的讀條排最後'),
    'quick': ('練等快殺（一兩招就死）', '持續傷害來不及跳完：DoT 往後排'),
    'elite': ('精英／王長戰', '維持攻略順序，持續傷害與大招照常'),
}
DEFAULT_STAND_S = 2.0
MOBILE_DROP_FACTOR = 0.3      # 高機動時完成率低於三成的讀條／引導排到最後
WEIGHT_CLAMP = (0.25, 4.0)
DOT_NAMES = ('痛苦', '腐蝕術', '獻祭', '月火術', '日炎術', '烈焰震擊', '掃擊', '撕扯', '疫病爆發', '吸血之觸', '暗言術：痛',
             '割裂', '絞喉', '蝕魂術')


def _base(name):
    return re.split(r'\s*[/／]\s*', str(name))[0].split('（')[0].strip()


def completion_factor(kind, cast_s, channel_s, stand_s):
    """在「平均站 stand_s 秒就要移動」的環境裡，這個技能平均能打出幾成。"""
    if stand_s is None or stand_s <= 0:
        return 1.0
    if kind == 'cast' and cast_s > 0:
        return math.exp(-cast_s / stand_s)
    if kind == 'channel' and channel_s > 0:
        return min(1.0, stand_s / channel_s * (1 - math.exp(-channel_s / stand_s)))
    return 1.0


def key_table(class_id, spec_id, level=90, version='retail', avg_dmg_weights=None):
    """各鍵的資料（依目前鍵位 1~0）：名稱、施法類型、讀條／引導、冷卻、係數、權重、是否 DoT／保命。"""
    keymap = clp.slot_key_map(class_id, spec_id, level, version)
    kinds = clp.cast_kinds(class_id, spec_id, level, version)
    ids = clp.talent_spell_ids(class_id, spec_id)
    try:
        import json
        from pathlib import Path
        cds = json.loads((Path(clp.__file__).parent / 'data' / 'spell_cooldowns_12_1.json').read_text(encoding='utf-8'))['spells']
    except (OSError, ValueError, KeyError):
        cds = {}
    defn = clp.get_spec_logic(class_id, spec_id, level)
    knobs = clp.default_knob_values(class_id, spec_id, level)
    rules = clp.build_slot_rules(class_id, spec_id, level, knobs, version)
    utility = {_base(n) for n in defn.utility_keys if not str(n).isdigit()} | {_base(n) for n in defn.heal_keys}
    utility |= {h['name'] for h in clp.utility_hotkeys(class_id, spec_id) if h['utility']}

    rows = {}
    for slot in clp.build_spec_slots(class_id, spec_id, level, version, include_utility=True):
        name = slot['name']
        k = slot['key']
        info = kinds.get(name) or {}
        sid = ids.get(name)
        cd = cds.get(str(sid)) if sid else None
        slot_no = 10 if k == '0' else int(k)
        rule = rules.get(slot_no) or {}
        tpl = next((v for kk, v in defn.slot_templates.items() if _base(kk) == name), {})
        coef = float(info.get('coef') or 0)
        if '@finisher_cp' in tpl.values():
            coef *= float(knobs.get('finisher_cp', 5))      # 終結技係數是「每星」，乘上星數門檻
        rows[k] = {
            'key': k, 'name': name, 'full_name': slot.get('full_name', name), 'spell_id': sid,
            'unlock_level': slot.get('unlock_level', 1),
            'kind': info.get('kind', 'instant'), 'cast': float(info.get('cast') or 0), 'channel': float(info.get('channel') or 0),
            'coef': coef, 'coef_src': info.get('src', 'none'),
            'cd': float(cd[0]) if cd else 0.0, 'charges': int(cd[1]) if cd else 1,
            'proc_instant': bool(rule.get('requireGlow')),
            'dot': name in DOT_NAMES,
            'utility': name in utility or rule.get('enabled') is False and k in '7890',
        }
    # 若有實測每次施放平均傷害（C_DamageMeter），優先覆蓋 DB2 理論係數
    if isinstance(avg_dmg_weights, dict):
        for k, r in rows.items():
            real_dmg = avg_dmg_weights.get(k)
            if isinstance(real_dmg, (int, float)) and real_dmg > 0 and not r['utility']:
                r['coef'] = float(real_dmg)
                r['coef_src'] = 'real_dmg'
    # 權重：同專精輸出技能係數的中位數 = 1；找不到係數的用 1；限制在 0.25～4 倍避免離群值
    vals = [r['coef'] for r in rows.values() if r['coef'] > 0 and not r['utility']]
    med = statistics.median(vals) if vals else 0
    for r in rows.values():
        if r['utility']:
            r['weight'] = 0.0
        elif r['coef'] > 0 and med > 0:
            r['weight'] = round(min(WEIGHT_CLAMP[1], max(WEIGHT_CLAMP[0], r['coef'] / med)), 2)
        else:
            r['weight'] = 1.0
    return rows


def recommend(class_id, spec_id, scenario, level=90, version='retail', stand_s=DEFAULT_STAND_S, current=None,
              avg_dmg_weights=None):
    """回傳 {'order': [鍵...], 'changes': [說明...], 'rows': key_table, 'factors': {鍵: 放完比例}}。

    current：目前順序（鍵字元），預設是技能頁的 1~0。
    """
    rows = key_table(class_id, spec_id, level, version, avg_dmg_weights=avg_dmg_weights)
    base = [k for k in (current or list('1234567890')) if k in rows]
    base += [k for k in '1234567890' if k in rows and k not in base]
    output = [k for k in base if not rows[k]['utility']]
    tail = [k for k in base if rows[k]['utility']]
    changes = []
    factors = {k: 1.0 for k in rows}

    if scenario == 'mobile':
        # 站著時讀條技優先、移動時「移動中不放」條件讓讀條技熄燈改放瞬發 —— 所以一般讀條技維持原順序；
        # 只有完成率太低（站不到那麼久）的超長讀條／引導排到最後，免得常常讀一半被打斷
        for k in output:
            r = rows[k]
            if not r['proc_instant']:
                factors[k] = round(completion_factor(r['kind'], r['cast'], r['channel'], stand_s), 2)
        late = [k for k in output if factors[k] < MOBILE_DROP_FACTOR]
        order = [k for k in output if k not in late] + late
        casts = [k for k in output if rows[k]['kind'] != 'instant' and not rows[k]['proc_instant'] and k not in late]
        if casts:
            changes.append('讀條／引導技（' + '、'.join(f"鍵{k} {rows[k]['name']}" for k in casts) +
                           '）維持順序：站著時先讀條，移動時「移動中不放」會讓它們熄燈、自動改放瞬發技')
        for k in late:
            r = rows[k]
            sec = r['cast'] or r['channel']
            what = '讀條' if r['kind'] == 'cast' else '引導'
            changes.append(f"鍵 {k} {r['name']}（{what} {sec:.1f} 秒）：平均站 {stand_s:.1f} 秒的環境只有約 "
                           f"{factors[k] * 100:.0f}% 打得完 → 排到最後，有空檔才放")
    elif scenario == 'quick':
        dots = [k for k in output if rows[k]['dot']]
        filler = output[-1:] if output and not rows[output[-1]]['dot'] else []
        rest = [k for k in output if k not in dots and k not in filler]
        order = rest + dots + filler
        for k in dots:
            changes.append(f"鍵 {k} {rows[k]['name']}（持續傷害）：怪一兩招就死、跳不完 → 排到直接傷害技能後面")
        for k in output:
            if rows[k]['dot']:
                factors[k] = 0.4
    else:
        order = list(output)
    order += tail
    if order[:len(output)] == output and not changes:
        changes.append('維持目前順序（這個情境不需要調整）')
    return {'scenario': scenario, 'order': order, 'changes': changes, 'rows': rows, 'factors': factors,
            'stand_s': stand_s}


def value_table(result):
    """給畫面顯示：每鍵的類型、秒數、權重、這個情境的打完比例與期望值。"""
    out = []
    for k in result['order']:
        r = result['rows'][k]
        f = result['factors'].get(k, 1.0)
        sec = r['cast'] or r['channel']
        kind = {'instant': '瞬發', 'cast': f'讀條 {sec:.1f}s', 'channel': f'引導 {sec:.1f}s'}[r['kind']]
        if r['proc_instant'] and r['kind'] != 'instant':
            kind += '（觸發瞬發）'
        out.append({
            'key': k, 'name': r['name'], 'kind': kind,
            'cd': (f"{r['cd']:.0f}s" + (f"×{r['charges']}" if r['charges'] > 1 else '')) if r['cd'] >= 1 else '—',
            'weight': r['weight'], 'factor': f, 'value': round(r['weight'] * f, 2),
            'note': '保命／斷法／補血（不算輸出）' if r['utility'] else ('估算權重' if r['coef_src'] == 'none' else ''),
        })
    return out


def priority_list(order):
    return [f'Skill_{k}' for k in order] + [f'Skill_{k}' for k in '1234567890' if k not in order]


def scenario_label(sid):
    return SCENARIOS.get(sid, (sid, ''))[0]


def spec_supported(class_id, spec_id):
    try:
        class_registry.spec_definition(class_id, spec_id)
    except Exception:
        return False
    return bool(wow_spellbook.get_spells('retail', class_id, spec_id, 90)['all_levels'])


# ---------------------------------------------------------------- 一鍵套用／還原
def _store_key(class_id, spec_id):
    return f'{class_id}.{spec_id}'


def last_record(config_path, class_id, spec_id):
    """上次套用的計算紀錄（等級、情境、時間、備份檔），沒有回傳 None。"""
    import profile_store as store
    try:
        rec = (store.active(config_path).get('skill_calc') or {}).get(_store_key(class_id, spec_id))
    except (OSError, ValueError, KeyError):
        return None
    return rec if isinstance(rec, dict) else None


def apply_plan(app, class_id, spec_id, level, normal_scenario, stand_s=DEFAULT_STAND_S, version='retail'):
    """一鍵套用：平常用 normal_scenario 的順序、王／精英色塊亮時用長戰順序，讀條技加「移動中不放」，
    同步遊戲快捷列與色塊條件（會先備份設定，遊戲跳出重新載入確認）。回傳摘要 dict。"""
    import copy
    import time as _time
    import profile_store as store
    import boss_priority as bp_mod
    from skill_model import format_skill_priority

    was_running = bool(getattr(app, 'is_running', False))
    if was_running and hasattr(app, 'stop_loop'):
        app.stop_loop('skill_calc_apply')
    cfg = app.app_config_path
    active = store.active(cfg)
    knobs = dict((active.get('class_logic') or {}).get(_store_key(class_id, spec_id)) or {})
    knobs = clp.validate_knob_values(class_id, spec_id, knobs, level)
    if 'no_cast_while_moving' in knobs:
        knobs['no_cast_while_moving'] = True
    res = clp.apply_class_logic_and_sync(app, class_id, spec_id, level, knobs, version=version)

    normal = recommend(class_id, spec_id, normal_scenario, level, version, stand_s)
    elite = recommend(class_id, spec_id, 'elite', level, version, stand_s)
    active = store.active(cfg)
    boss = copy.deepcopy(active.get('boss_priority') or {})
    boss = bp_mod.validate(boss) if boss else bp_mod.validate(None)
    boss['skill_priority'] = priority_list(elite['order'])
    calc = copy.deepcopy(active.get('skill_calc') or {})
    calc[_store_key(class_id, spec_id)] = {
        'level': int(level), 'scenario': normal_scenario, 'stand_s': float(stand_s),
        'time': _time.strftime('%Y-%m-%d %H:%M'), 'backup': str(res['backup_path']),
        'order': normal['order'], 'boss_order': elite['order'],
    }
    store.update_active(cfg, {'skill_priority': priority_list(normal['order']), 'boss_priority': boss, 'skill_calc': calc})
    if hasattr(app, 'runtime_boss_priority'):
        app.runtime_boss_priority = boss
    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    if hasattr(app, 'skill_priority_var'):
        app.skill_priority_var.set(format_skill_priority(priority_list(normal['order'])))
    reload_asked = False
    if res.get('pending_path'):
        try:
            import game_reload
            reload_asked = game_reload.request_game_reload(app, f'技能計算套用（{scenario_label(normal_scenario)}）')
        except Exception:
            reload_asked = False
    if was_running and hasattr(app, 'start_loop'):
        app.root.after(80, app.start_loop) if hasattr(app, 'root') else app.start_loop()
    return {
        'normal': normal, 'elite': elite, 'backup_path': res['backup_path'], 'pending_path': res.get('pending_path'),
        'pending_error': res.get('pending_error'), 'reload_asked': reload_asked,
        'boss_enabled': bool(boss.get('enabled')), 'restarted': was_running,
    }


def restore_last(app, class_id, spec_id, level, version='retail'):
    """還原上一套：設定檔回到套用前的備份，並把遊戲端快捷列／色塊條件也改回那時的職業邏輯參數。"""
    import time as _time
    import settings_backup
    from pathlib import Path
    rec = last_record(app.app_config_path, class_id, spec_id)
    if not rec or not rec.get('backup') or not Path(rec['backup']).is_file():
        raise RuntimeError('找不到上次套用前的備份，無法還原。')
    was_running = bool(getattr(app, 'is_running', False))
    if was_running and hasattr(app, 'stop_loop'):
        app.stop_loop('skill_calc_restore')
    cfg = Path(app.app_config_path)
    current = settings_backup.digest(cfg.read_bytes())
    settings_backup.restore(cfg, rec['backup'], cfg.parent / 'backups', current)
    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    # 遊戲端：依還原後的職業邏輯參數重新產生快捷列／色塊條件（不動 Python 設定）
    import profile_store as store
    knobs = (store.active(cfg).get('class_logic') or {}).get(_store_key(class_id, spec_id))
    reload_asked = False
    try:
        knobs = clp.validate_knob_values(class_id, spec_id, knobs, level)
        slots = clp.build_spec_slots(class_id, spec_id, level, version,
                                     include_utility=bool(knobs.get('include_utility_bar')))
        rules = clp.build_slot_rules(class_id, spec_id, level, knobs, version)
        lua = clp.render_pending_bar_lua(class_id, spec_id, level, slots, rules, '還原上一套設定',
                                         _time.strftime('%Y%m%d%H%M%S'), spec_wow_id=clp.spec_wow_id(class_id, spec_id))
        clp.write_pending_lua_file(lua)
        import game_reload
        reload_asked = game_reload.request_game_reload(app, '技能計算：還原上一套')
    except Exception:
        pass
    if was_running and hasattr(app, 'start_loop'):
        app.root.after(80, app.start_loop) if hasattr(app, 'root') else app.start_loop()
    return {'reload_asked': reload_asked}
