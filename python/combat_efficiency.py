"""戰鬥效率分析：不用真實傷害數字，從燈號與送鍵紀錄算「輸出時間利用率」與「浪費的時間花在哪」。

想法（使用者提議）：技能傷害是固定資料，同一套裝備下打出多少傷害主要取決於「放了幾次技能」，
真正拖慢輸出的是技能之間的卡頓——等資源（能量／集中值／法力）、等冷卻、防連發鎖太長、反應慢、
或某格亮燈卻放不出去被連按。這裡把每一段沒有在放技能的時間歸類，並估算有效施放次數。

估算方式（紀錄只有送鍵，沒有遊戲的施放成功回報）：
- 公共冷卻（GCD）：能量型專精 1.0 秒，其他以 1.3 秒估（1.5 秒受加速縮短）。
- 有效施放：同一個鍵在一個 GCD 內重複送出只算一次；不同鍵 0.75 秒內連送也只算一次（遊戲最短 GCD）。
- 利用率 = 有效施放 × GCD ÷ 可輸出時間（上限 100%）。
- 浪費的時間：兩次有效施放之間超過一個 GCD 的部分，依當時燈號分成
  等資源／冷卻（沒有燈）、防連發鎖、有燈沒按（反應延遲或被擋）。
- 估算分數 = Σ 各鍵有效施放 × 權重（預設都是 1；之後可依技能實際傷害設定權重）。
"""
from collections import Counter

# 能量型（GCD 1 秒）的專精
ONE_SECOND_GCD = {
    ('rogue', '*'), ('druid', 'feral'), ('monk', 'windwalker'), ('monk', 'brewmaster'),
}
MIN_GCD_S = 0.75

WASTE_TEXT = {
    'moving': '移動中（讀條技放不了）',
    'dark': '等資源／冷卻（沒有任何燈）',
    'locked': '有燈但在防連發鎖',
    'lit_free': '有燈沒按（反應延遲或被順位擋）',
}


def gcd_for(class_id, spec_id):
    if (class_id, '*') in ONE_SECOND_GCD or (class_id, spec_id) in ONE_SECOND_GCD:
        return 1.0
    return 1.3


def estimate_casts(sends, gcd):
    """sends：[(t, key)]（只含已排入的技能送鍵，依時間排序）。回傳有效施放 [(t, key)] 與每鍵送出次數。"""
    casts = []
    last_by_key = {}
    last_any = None
    for t, k in sends:
        if k in last_by_key and t - last_by_key[k] < gcd * 0.9:
            continue                      # 同鍵一個 GCD 內重送：前一次多半還沒放完或沒放出去
        if last_any is not None and t - last_any < MIN_GCD_S:
            continue                      # 不同鍵連送太快：至少有一個不會成功
        casts.append((t, k))
        last_by_key[k] = t
        last_any = t
    return casts


STUCK_MIN_S = 4.0
STUCK_MIN_SENDS = 4


def lit_episodes(segs, key):
    """某鍵連續亮燈的區段 [(t0, t1)]。"""
    out = []
    for t0, t1, fr in segs:
        if key in (fr.get('lit') or ()):
            if out and abs(out[-1][1] - t0) < 1e-6:
                out[-1] = (out[-1][0], t1)
            else:
                out.append((t0, t1))
    return out


COOLDOWN_CAP_S = 4.0


def drop_stuck(casts, sends, segs, cooldowns=None):
    """有冷卻（≥4 秒）的技能放出去後燈會熄（進冷卻），一段連續亮燈裡最多只能放「充能層數」次；
    超過的視為沒放出去。燈連續亮 4 秒以上、被按 4 次以上卻一直沒熄，標成疑似放不出來。
    沒有冷卻資料或沒冷卻的鍵（填充技、靠資源限制的技能）不處理。
    回傳 (修正後施放, {鍵: [(開始, 結束, 送出次數)]})。"""
    cooldowns = cooldowns or {}
    stuck = {}
    drop = set()
    for k in {key for _, key in sends}:
        info = cooldowns.get(k)
        if not info or float(info[0]) < COOLDOWN_CAP_S:
            continue
        cap = max(1, int(info[1] or 1))
        for e0, e1 in lit_episodes(segs, k):
            counted = [t for t, key in casts if key == k and e0 <= t <= e1 + 0.05]
            drop.update((t, k) for t in counted[cap:])
            inside = [t for t, key in sends if key == k and e0 <= t <= e1 + 0.05]
            if e1 - e0 >= STUCK_MIN_S and len(inside) >= STUCK_MIN_SENDS:
                stuck.setdefault(k, []).append((round(e0, 2), round(e1, 2), len(inside)))
    return [c for c in casts if c not in drop], stuck


def key_profile(class_id, spec_id, names):
    """戰鬥開始時記進紀錄：各鍵的冷卻／充能，以及哪些鍵是保命／斷法／補師補血（不算輸出，權重 0）。

    names：{鍵: 技能名稱}。冷卻來自 data/spell_cooldowns_12_1.json（DB2），保命／斷法來自天賦頁資料與職業邏輯。
    """
    import json
    import re
    from pathlib import Path
    out = {'cooldowns': {}, 'utility': []}
    try:
        import class_logic_presets as clp
    except Exception:
        return out
    base = lambda s: re.split(r'\s*[/／]\s*', str(s))[0].split('（')[0].strip()
    ids = clp.talent_spell_ids(class_id, spec_id)
    try:
        table = json.loads((Path(__file__).parent / 'data' / 'spell_cooldowns_12_1.json').read_text(encoding='utf-8'))['spells']
    except (OSError, ValueError, KeyError):
        table = {}
    utility_names = set()
    data = clp._talent_data(class_id)
    for hk in ((data.get('specs') or {}).get(spec_id) or {}).get('hotkeys', []):
        if hk.get('required_block') in ('interrupt', 'lowhp', 'target_enrage'):
            utility_names.add(base(hk.get('skill', '')))
    try:
        defn = clp.get_spec_logic(class_id, spec_id, 90)
        utility_names.update(base(n) for n in defn.utility_keys if not str(n).isdigit())
    except Exception:
        pass
    for k, name in (names or {}).items():
        nm = base(name)
        sid = ids.get(nm)
        if sid and str(sid) in table:
            out['cooldowns'][str(k)] = table[str(sid)]
        if nm in utility_names:
            out['utility'].append(str(k))
    return out


def _classify(segs, a, b):
    """[a, b) 這段時間依燈號分類：沒燈、全部在防連發鎖、有可按的燈。"""
    out = Counter()
    for t0, t1, fr in segs:
        lo, hi = max(a, t0), min(b, t1)
        if hi <= lo:
            continue
        lit = fr.get('lit') or []
        blocked = fr.get('blocked') or {}
        if fr.get('moving'):
            out['moving'] += hi - lo
        elif not lit:
            out['dark'] += hi - lo
        elif all(blocked.get(k) == 'lock' for k in lit):
            out['locked'] += hi - lo
        else:
            out['lit_free'] += hi - lo
    covered = sum(out.values())
    if b - a > covered:
        out['dark'] += (b - a) - covered
    return out


def efficiency(fight, segs, gate_iv, weights=None):
    """回傳效率分析 dict（不改動 analyze 原本的欄位）。segs 是 combat_report._segments 的結果。"""
    meta = fight.get('meta') or {}
    gcd = gcd_for(meta.get('class_id'), meta.get('spec_id'))
    prof = meta.get('key_profile')
    if not isinstance(prof, dict):          # 舊紀錄沒有：依職業專精與技能名稱當場補算
        prof = key_profile(meta.get('class_id'), meta.get('spec_id'), meta.get('skill_names') or {})
    utility = set(prof.get('utility') or [])
    weights = dict(weights or meta.get('weights') or {})
    for k in utility:
        weights.setdefault(k, 0.0)          # 保命／斷法／補血鍵不算輸出
    sends = sorted((float(d['t']), str(d.get('key'))) for d in fight.get('dispatches', [])
                   if str(d.get('source', '')).startswith('Skill_') and d.get('queued'))
    gate_s = sum(g1 - g0 for g0, g1 in gate_iv)
    in_gate = [(t, k) for t, k in sends if any(g0 <= t <= g1 for g0, g1 in gate_iv)]
    casts = estimate_casts(in_gate, gcd)
    casts, stuck = drop_stuck(casts, in_gate, segs, prof.get('cooldowns'))
    utility_casts = Counter(k for _, k in casts if k in utility)

    waste = Counter()
    for g0, g1 in gate_iv:
        pts = [t for t, _ in casts if g0 <= t <= g1]
        marks = [g0] + pts
        for i, start in enumerate(marks):
            busy_until = start + (gcd if i > 0 else 0.0)
            nxt = marks[i + 1] if i + 1 < len(marks) else g1
            if nxt > busy_until:
                waste.update(_classify(segs, busy_until, nxt))
    waste_total = sum(waste.values())

    sent_by_key = Counter(k for _, k in in_gate)
    cast_by_key = Counter(k for _, k in casts)
    spam = {k: sent_by_key[k] - cast_by_key[k] for k in sent_by_key if sent_by_key[k] - cast_by_key[k] >= 3}
    score = sum(cast_by_key[k] * float(weights.get(k, 1.0)) for k in cast_by_key)
    output_casts = len(casts) - sum(utility_casts.values())
    util = min(1.0, output_casts * gcd / gate_s) if gate_s else 0.0
    return {
        'gcd_s': gcd,
        'gate_s': round(gate_s, 2),
        'casts': len(casts),
        'casts_by_key': dict(cast_by_key),
        'sent_by_key': dict(sent_by_key),
        'casts_per_min': round(len(casts) / (gate_s / 60), 1) if gate_s >= 5 else None,
        'utilization': round(util, 3),
        'waste_s': {k: round(v, 2) for k, v in waste.items()},
        'waste_total_s': round(waste_total, 2),
        'spam': spam,
        'stuck': stuck,
        'output_casts': output_casts,
        'utility_casts': dict(utility_casts),
        'score': round(score, 1),
        'score_per_min': round(score / (gate_s / 60), 1) if gate_s >= 5 else None,
        'weighted': any(float(w) != 1.0 for w in weights.values()),
    }


def suggestions(eff, meta):
    """依浪費時間的種類給調整建議（白話）。"""
    out = []
    gate = eff['gate_s'] or 1.0
    names = meta.get('skill_names') or {}
    logic = (meta.get('settings') or {}).get('class_logic') or {}
    dark = eff['waste_s'].get('dark', 0.0)
    locked = eff['waste_s'].get('locked', 0.0)
    free = eff['waste_s'].get('lit_free', 0.0)
    moving = eff['waste_s'].get('moving', 0.0)
    if moving / gate >= 0.15:
        out.append(f'有 {moving:.1f} 秒（{moving / gate * 100:.0f}%）在移動時沒放技能：移動中多用瞬發技。'
                   '可在職業邏輯開「移動中不放讀條技」，或用「技能計算」的「高機動」順序。')
    if dark / gate >= 0.2:
        knobs = []
        for key, label in (('finisher_cp', '終結技星數'), ('spender_pwr_min', '主資源門檻'), ('shards_min', '碎片門檻'),
                           ('holy_power_min', '聖能門檻'), ('essence_min', '精華門檻'), ('chi_min', '真氣門檻')):
            if key in logic:
                knobs.append(f'{label}（目前 {logic[key]}）')
        hint = '可以試著降低' + '、'.join(knobs) if knobs else '資源型門檻設太高、或缺一個隨時能按的填充技'
        out.append(f'有 {dark:.1f} 秒（{dark / gate * 100:.0f}%）完全沒有技能可按：多半在等資源或冷卻。{hint}。')
    if locked / gate >= 0.08:
        out.append(f'有 {locked:.1f} 秒燈亮著卻都在防連發鎖：防連發秒數可能太長（職業邏輯的 DoT 防連發、或節點的送出後鎖定）。')
    if free / gate >= 0.12:
        out.append(f'有 {free:.1f} 秒有燈可按卻沒按：反應延遲偏長或被順位／閘門擋住，可縮短節點的反應延遲（Min／Max）。')
    for k, n in sorted((eff.get('utility_casts') or {}).items(), key=lambda kv: -kv[1]):
        if n < 3:
            continue
        nm = names.get(k, '')
        out.append(f'鍵 {k}{(" " + nm) if nm else ""} 是保命／斷法技能，卻被當成一般輸出放了約 {n} 次，'
                   f'花掉 {n} 個 GCD（和資源）。請在職業邏輯勾「不參與一般輸出」，交給反射守護在危急時才按。')
    for k, eps in sorted((eff.get('stuck') or {}).items()):
        nm = names.get(k, '')
        total = sum(n for _, _, n in eps)
        longest = max(e1 - e0 for e0, e1, _ in eps)
        out.append(f'鍵 {k}{(" " + nm) if nm else ""} 疑似放不出來：燈連續亮 {longest:.0f} 秒、被按了 {total} 次都沒熄'
                   '（真的放出去通常會進冷卻而熄燈）。這些按鍵是白按，還會用防連發鎖擋住其他技能；'
                   '如果它是保命／斷法鍵，請在職業邏輯勾「不參與一般輸出」，否則檢查這格的亮燈條件。')
    for k, n in sorted(eff['spam'].items(), key=lambda kv: -kv[1]):
        if k in (eff.get('stuck') or {}):
            continue
        nm = names.get(k, '')
        out.append(f'鍵 {k}{(" " + nm) if nm else ""} 多按了 {n} 次（同一個 GCD 內重複送出）：'
                   '可能反應太快重送、或技能還沒放完；若次數很多，檢查防連發與這格的亮燈條件。')
    if not out and eff['utilization'] >= 0.85:
        out.append('節奏很順：利用率高、沒有明顯卡頓，可以改試不同技能順序比較分數。')
    return out


def _settings_diff(a, b):
    sa, sb = (a or {}).get('settings') or {}, (b or {}).get('settings') or {}
    diffs = []
    if sa.get('priority') != sb.get('priority') and sa.get('priority') and sb.get('priority'):
        diffs.append(f"順序 {''.join(sb['priority'][:6])} → {''.join(sa['priority'][:6])}")
    la, lb = sa.get('class_logic') or {}, sb.get('class_logic') or {}
    for k in sorted(set(la) | set(lb)):
        if la.get(k) != lb.get(k):
            diffs.append(f'{k} {lb.get(k)} → {la.get(k)}')
    na, nb = sa.get('nodes') or {}, sb.get('nodes') or {}
    for k in sorted(set(na) | set(nb)):
        if na.get(k) != nb.get(k):
            diffs.append(f'鍵{k} 延遲／鎖定 {nb.get(k)} → {na.get(k)}')
    return diffs


def compare(cur, prev):
    """比較兩場（cur 新、prev 舊）的效率，回傳文字行。兩場都要是同職業專精。"""
    ec, ep = cur['efficiency'], prev['efficiency']
    lines = []

    def delta(a, b, unit='', pct=False, digits=1):
        if a is None or b is None:
            return '—'
        d = a - b
        if pct:
            return f'{a * 100:.0f}%（{"+" if d >= 0 else ""}{d * 100:.0f}）'
        return f'{a:.{digits}f}{unit}（{"+" if d >= 0 else ""}{d:.{digits}f}）'
    lines.append(f"  利用率 {delta(ec['utilization'], ep['utilization'], pct=True)}｜"
                 f"有效施放／分 {delta(ec['casts_per_min'], ep['casts_per_min'])}｜"
                 f"估算分數／分 {delta(ec['score_per_min'], ep['score_per_min'])}")
    wc = {k: ec['waste_s'].get(k, 0) / max(ec['gate_s'], 1) for k in WASTE_TEXT}
    wp = {k: ep['waste_s'].get(k, 0) / max(ep['gate_s'], 1) for k in WASTE_TEXT}
    lines.append('  浪費比例：' + '、'.join(f'{WASTE_TEXT[k].split("（")[0]} {wc[k] * 100:.0f}%（{(wc[k] - wp[k]) * 100:+.0f}）'
                                         for k in WASTE_TEXT))
    diffs = _settings_diff(cur['meta'], prev['meta'])
    lines.append('  設定差異：' + ('；'.join(diffs) if diffs else '沒有記錄到差異（舊紀錄可能沒有設定快照）'))
    if ep['gate_s'] < 15 or ec['gate_s'] < 15:
        lines.append('  ⚠ 有一場可輸出時間不到 15 秒，比較結果參考就好；木樁建議各打 30 秒以上。')
    verdict = None
    dc, dp = cur.get('damage') or {}, prev.get('damage') or {}
    if dc.get('readable') and dp.get('readable') and dc.get('dps') and dp.get('dps'):
        gain = (dc['dps'] - dp['dps']) / dp['dps']
        lines.append(f"  實際 DPS {dc['dps']:,.0f}（上一場 {dp['dps']:,.0f}，{gain * 100:+.1f}%）")
        if abs(gain) < 0.03:
            verdict = '兩場差不多（實際 DPS 差 3% 以內，可能只是隨機觸發的差異）'
        elif gain > 0:
            verdict = f'這場比較好：實際 DPS 高 {gain * 100:.0f}%'
        else:
            verdict = f'上一場比較好：這場實際 DPS 低 {-gain * 100:.0f}%'
    elif ec['score_per_min'] and ep['score_per_min']:
        gain = (ec['score_per_min'] - ep['score_per_min']) / ep['score_per_min']
        if abs(gain) < 0.03:
            verdict = '兩場差不多（差距 3% 以內，可能只是隨機觸發的差異）'
        elif gain > 0:
            verdict = f'這場比較好：估算分數多 {gain * 100:.0f}%'
        else:
            verdict = f'上一場比較好：這場估算分數少 {-gain * 100:.0f}%'
    if verdict:
        lines.append('  結論：' + verdict)
    return lines


def _spell_names(class_id):
    """技能 ID → 台服名稱（天賦頁資料與 12.1 技能參考表）。"""
    out = {}
    try:
        import class_logic_presets as clp
        for sid_txt, name in clp._spell_reference_ids(class_id).items():
            out[int(sid_txt)] = name
        data = clp._talent_data(class_id)
        for spec in (data.get('specs') or {}).values():
            for hk in spec.get('hotkeys', []):
                if isinstance(hk.get('spell_id'), int):
                    out.setdefault(hk['spell_id'], clp._base_name(hk.get('skill', '')))
    except Exception:
        pass
    return out


def damage_breakdown(dmg, meta, eff):
    """插件脫戰結算 → 各技能傷害、佔比、對到的鍵位與每次施放平均傷害（施放次數用估算值）。"""
    if not isinstance(dmg, dict):
        return None
    if not dmg.get('readable'):
        return {'readable': False}
    import re
    names = _spell_names(meta.get('class_id'))
    key_of = {}
    for k, nm in (meta.get('skill_names') or {}).items():
        key_of.setdefault(re.split(r'\s*[/／]\s*', str(nm))[0].split('（')[0].strip(), str(k))
    total = float(dmg.get('total') or 0)
    rows = []
    for sp in dmg.get('spells') or []:
        nm = names.get(int(sp['id']), f"技能 #{sp['id']}")
        k = key_of.get(nm)
        casts = (eff or {}).get('casts_by_key', {}).get(k) if k else None
        rows.append({'id': sp['id'], 'name': nm, 'key': k, 'amount': sp['amount'],
                     'share': round(sp['amount'] / total, 3) if total else 0.0,
                     'per_cast': round(sp['amount'] / casts) if casts else None})
    return {'readable': True, 'total': int(total), 'duration': dmg.get('duration'), 'dps': dmg.get('dps'),
            'spells': rows}


def format_damage(d):
    if d is None:
        return []
    lines = ['【實際傷害】（遊戲內建傷害統計，脫戰後結算）']
    if not d.get('readable'):
        lines.append('  這場結算讀不到（遊戲把數值設成秘密值）；之後改用戰鬥紀錄檔 /combatlog。')
        return lines
    dps = f"｜DPS {d['dps']:,.0f}" if d.get('dps') else ''
    lines.append(f"  總傷害 {d['total']:,}｜戰鬥 {d['duration']:.1f} 秒{dps}")
    for r in d['spells'][:8]:
        key = f"鍵{r['key']} " if r['key'] else ''
        per = f"，每次約 {r['per_cast']:,}" if r['per_cast'] else ''
        lines.append(f"   · {key}{r['name']}：{r['amount']:,}（{r['share'] * 100:.0f}%{per}）")
    others = [r for r in d['spells'] if not r['key']]
    if others:
        lines.append('  沒有對到鍵位的多半是寵物、觸發效果或被動傷害。')
    return lines


def format_section(eff, meta):
    lines = ['【效率分析】（不需要傷害數字：看技能之間卡了多久）']
    if not eff['gate_s']:
        lines.append('  這場沒有可輸出時間')
        return lines
    names = meta.get('skill_names') or {}
    util_note = f"，另有保命／斷法 {sum(eff['utility_casts'].values())} 次不算" if eff.get('utility_casts') else ''
    lines.append(f"  利用率 {eff['utilization'] * 100:.0f}%（估計輸出施放 {eff['output_casts']} 次{util_note} × GCD {eff['gcd_s']:.1f} 秒 ÷ "
                 f"可輸出 {eff['gate_s']:.1f} 秒）｜有效施放每分鐘 {eff['casts_per_min'] or '—'} 次"
                 + (f"｜估算分數每分鐘 {eff['score_per_min']}" if eff['weighted'] else ''))
    if eff['waste_total_s']:
        lines.append(f"  沒在放技能的時間 {eff['waste_total_s']:.1f} 秒：" + '、'.join(
            f"{WASTE_TEXT[k]} {v:.1f} 秒" for k, v in sorted(eff['waste_s'].items(), key=lambda kv: -kv[1]) if v >= 0.05))
    per = []
    for k in sorted(eff['sent_by_key'], key=lambda x: -eff['casts_by_key'].get(x, 0)):
        nm = names.get(k, '')
        per.append(f"鍵{k}{nm} {eff['casts_by_key'].get(k, 0)}/{eff['sent_by_key'][k]}")
    if per:
        lines.append('  各鍵 有效施放／送出：' + '、'.join(per))
    for s in suggestions(eff, meta):
        lines.append('  💡 ' + s)
    return lines
