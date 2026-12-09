"""戰鬥紀錄分析：讀 combat_recorder 寫的 fight_*.jsonl，算出每個鍵的亮燈／送出／被擋、空轉時間、反應延遲、
ESP32 回覆與順位檢查。純計算，不碰 GUI、不送封包。
"""
import json
from collections import Counter, defaultdict
from pathlib import Path

import combat_efficiency

KEYS = tuple('1234567890')
SKILL_SOURCE_PREFIX = 'Skill_'

REASON_TEXT = {
    'priority': '被更高順位擋住',
    'lock': '防連發鎖定中',
    'gate': '閘門未開（沒目標／未進戰）',
    'delay': '等待反應延遲',
    'disabled': '節點停用',
}
SOURCE_TEXT = {
    'Opener_Mark': '開怪印記',
    'Aoe_AutoTab': 'AoE 自動換目標',
    'Heartbeat_Guard': '心跳保護（全部放開）',
}

IDLE_TEXT = {
    'dark': ('完全沒燈', '資源不足、技能都在冷卻，或燈號位置／顏色沒設好'),
    'locked': ('有燈但都在防連發鎖', '防連發秒數可能設太長'),
    'lit_not_sent': ('有燈卻沒送', '被順位或閘門擋住，見下方各鍵原因'),
}
DEFAULT_IDLE_S = 1.8  # 超過這麼久沒有送出任何輸出技能，算一段空轉（公共冷卻約 1~1.5 秒）


def load(path):
    """讀一個戰鬥檔，回傳 dict(meta, frames, dispatches, acks, end, path)。壞掉的行直接略過。"""
    path = Path(path)
    out = {'path': path, 'meta': {}, 'frames': [], 'dispatches': [], 'acks': [], 'end': None, 'damage': None, 'combatlog': None}
    with path.open(encoding='utf-8') as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                rec = json.loads(line)
            except ValueError:
                continue
            kind = rec.get('type')
            if kind == 'meta':
                out['meta'] = rec
            elif kind == 'frame':
                out['frames'].append(rec)
            elif kind == 'dispatch':
                out['dispatches'].append(rec)
            elif kind == 'ack':
                out['acks'].append(rec)
            elif kind == 'end':
                out['end'] = rec
            elif kind == 'damage':
                out['damage'] = rec
            elif kind == 'combatlog':
                out['combatlog'] = rec
    for k in ('frames', 'dispatches', 'acks'):
        out[k].sort(key=lambda r: r.get('t', 0.0))
    return out


def list_fights(directory):
    d = Path(directory)
    if not d.is_dir():
        return []
    return sorted(d.glob('fight_*.jsonl'), key=lambda p: p.stat().st_mtime, reverse=True)


def _duration(fight):
    candidates = [0.0]
    if fight['end']:
        candidates.append(float(fight['end'].get('t', 0.0)))
    for k in ('frames', 'dispatches', 'acks'):
        if fight[k]:
            candidates.append(float(fight[k][-1].get('t', 0.0)))
    return max(candidates)


def _segments(fight):
    """把變化式的 frame 轉成 [(t0, t1, frame)] 連續區段。"""
    frames = fight['frames']
    dur = _duration(fight)
    segs = []
    for i, fr in enumerate(frames):
        t0 = float(fr['t'])
        t1 = float(frames[i + 1]['t']) if i + 1 < len(frames) else dur
        if t1 > t0:
            segs.append((t0, t1, fr))
    return segs


def _frame_at(segs, t):
    for t0, t1, fr in segs:
        if t0 <= t < t1:
            return fr
    return segs[-1][2] if segs and t >= segs[-1][1] else None


def _pct(values, q):
    if not values:
        return 0.0
    v = sorted(values)
    idx = min(len(v) - 1, max(0, int(round(q * (len(v) - 1)))))
    return v[idx]


def timeline(fight):
    """給時間軸圖用：每個鍵的亮燈區段、被擋區段（含原因）、送出時間點，以及戰鬥中／閘門開啟區段。"""
    segs = _segments(fight)
    lit = {k: [] for k in KEYS}
    blocked = {k: [] for k in KEYS}
    active, gate = [], []

    def push(lst, t0, t1, tag=None):
        if lst and lst[-1][1] == t0 and lst[-1][2] == tag:
            lst[-1] = (lst[-1][0], t1, tag)
        else:
            lst.append((t0, t1, tag))

    for t0, t1, fr in segs:
        if fr.get('active'):
            push(active, t0, t1)
        if fr.get('gate'):
            push(gate, t0, t1)
        for k in fr.get('lit', []):
            push(lit[k], t0, t1)
        for k, why in (fr.get('blocked') or {}).items():
            push(blocked[k], t0, t1, why)
    sends = defaultdict(list)
    for d in fight['dispatches']:
        if d.get('key'):
            sends[d['key']].append((float(d['t']), d.get('source', ''), bool(d.get('queued'))))
    return {'duration': _duration(fight), 'lit': lit, 'blocked': blocked, 'sends': dict(sends),
            'active': active, 'gate': gate}


def analyze(fight, idle_s=DEFAULT_IDLE_S):
    segs = _segments(fight)
    tl = timeline(fight)
    dur = tl['duration']
    active_s = sum(t1 - t0 for t0, t1, _ in tl['active'])
    names = (fight['meta'].get('skill_names') or {})

    # ---- 各鍵統計
    per_key = {}
    skill_sends = [d for d in fight['dispatches'] if str(d.get('source', '')).startswith(SKILL_SOURCE_PREFIX)]
    for k in KEYS:
        lit_iv = tl['lit'][k]
        lit_s = sum(t1 - t0 for t0, t1, _ in lit_iv)
        sends = [d for d in skill_sends if d.get('key') == k]
        # 反應：從「輪到這個鍵」（亮燈且沒被更高順位擋、也沒在防連發鎖）到送出。
        # 被更高順位擋住的時間是順位設計，不算反應慢。
        reactions = []
        for t0, t1, _ in lit_iv:
            first = next((float(d['t']) for d in sends if t0 <= float(d['t']) <= t1 + 0.05), None)
            if first is None:
                continue
            free_at = None
            for s0, s1, fr in segs:
                if s1 <= t0 or s0 >= first:
                    continue
                if k in (fr.get('lit') or ()) and k not in (fr.get('blocked') or {}):
                    free_at = max(s0, t0)
                    break
            if free_at is not None:
                reactions.append(max(0.0, first - free_at) * 1000)
        blocked_s = Counter()
        for t0, t1, why in tl['blocked'][k]:
            blocked_s[why] += t1 - t0
        if lit_s or sends:
            per_key[k] = {
                'name': names.get(k, ''),
                'lit_s': round(lit_s, 2),
                'lit_episodes': len(lit_iv),
                'sent': len(sends),
                'sent_rejected': sum(1 for d in sends if not d.get('queued')),
                'reaction_avg_ms': round(sum(reactions) / len(reactions), 1) if reactions else None,
                'reaction_p90_ms': round(_pct(reactions, 0.9), 1) if reactions else None,
                'blocked_s': {why: round(v, 2) for why, v in blocked_s.most_common()},
            }

    # ---- 送鍵來源
    sources = Counter(str(d.get('source', '')) for d in fight['dispatches'])

    # ---- 空轉：戰鬥中且閘門開啟時，兩次輸出技能之間隔太久
    gate_iv = [(t0, t1) for t0, t1, _ in tl['gate']]
    send_ts = sorted(float(d['t']) for d in skill_sends if d.get('queued'))
    idle = []
    for g0, g1 in gate_iv:
        inner = [t for t in send_ts if g0 <= t <= g1]
        points = [g0] + inner + [g1]
        for a, b in zip(points, points[1:]):
            if b - a >= idle_s:
                # 有燈但全被防連發鎖住 ≠ 有燈卻被擋：前者要調防連發秒數，後者要看順位／閘門
                free_lit = locked_only = 0.0
                for t0, t1, fr in segs:
                    lo, hi = max(a, t0), min(b, t1)
                    if hi <= lo or not fr.get('lit'):
                        continue
                    blocked = fr.get('blocked') or {}
                    if any(blocked.get(k) != 'lock' for k in fr['lit']):
                        free_lit += hi - lo
                    else:
                        locked_only += hi - lo
                span = b - a
                share = {'lit_not_sent': free_lit, 'locked': locked_only, 'dark': max(0.0, span - free_lit - locked_only)}
                kind = max(share, key=share.get)  # 哪一種狀況佔最多時間就歸哪一類
                idle.append({'start': round(a, 2), 'end': round(b, 2), 'seconds': round(span, 2),
                             'kind': kind, 'lit_s': round(free_lit, 2), 'locked_s': round(locked_only, 2)})
    gate_s = sum(g1 - g0 for g0, g1 in gate_iv)
    idle_total = sum(x['seconds'] for x in idle)

    # ---- ESP32 回覆（韌體回覆沒有編號，依送出順序配對）
    taps = [float(d['t']) for d in fight['dispatches'] if d.get('queued') and d.get('key')]
    tap_acks = [a for a in fight['acks'] if a.get('action') in ('tap', None) or a.get('status') == 'error']
    latencies, queue_ts = [], list(taps)
    ok = err = 0
    err_msgs = Counter()
    for a in tap_acks:
        if a.get('status') == 'ok':
            ok += 1
        else:
            err += 1
            err_msgs[str(a.get('msg') or 'unknown')] += 1
        if queue_ts and queue_ts[0] <= float(a['t']):
            latencies.append((float(a['t']) - queue_ts.pop(0)) * 1000)
    # 回覆中斷：最後一次回覆之後還送了很多鍵 → ESP32 從某個時間點起沒再回覆
    last_ack_t = max((float(a['t']) for a in tap_acks), default=None)
    after = [t for t in taps if last_ack_t is None or t > last_ack_t + 1.0]
    silence = None
    if len(after) >= 5:
        silence = {'from_s': round(last_ack_t if last_ack_t is not None else 0.0, 1), 'sends_after': len(after)}
    ack = {
        'silence': silence,
        'sent': len(taps), 'ok': ok, 'error': err, 'no_reply': max(0, len(taps) - ok - err),
        'errors': dict(err_msgs),
        'latency_avg_ms': round(sum(latencies) / len(latencies), 1) if latencies else None,
        'latency_p90_ms': round(_pct(latencies, 0.9), 1) if latencies else None,
    }

    # ---- 順位檢查：送出某鍵的瞬間，是否有更高順位、亮著且沒被防連發鎖住的鍵
    inversions = []
    for d in skill_sends:
        fr = _frame_at(segs, float(d['t']))
        if not fr:
            continue
        prio = fr.get('priority') or []
        k = d.get('key')
        if k not in prio:
            continue
        higher = [h for h in prio[:prio.index(k)] if h in fr.get('lit', [])
                  and (fr.get('blocked') or {}).get(h) != 'lock']
        if higher:
            inversions.append({'t': d['t'], 'sent': k, 'higher_lit': higher})

    sequence = [d.get('key') for d in skill_sends if d.get('queued')]
    eff = combat_efficiency.efficiency(fight, segs, gate_iv)
    return {
        'efficiency': eff,
        'damage': combat_efficiency.damage_breakdown(fight.get('damage'), fight['meta'], eff),
        'combatlog': fight.get('combatlog'),
        'path': str(fight['path']), 'meta': fight['meta'], 'duration_s': round(dur, 2),
        'active_s': round(active_s, 2), 'gate_s': round(gate_s, 2),
        'per_key': per_key, 'sources': dict(sources),
        'idle': idle, 'idle_total_s': round(idle_total, 2),
        'idle_ratio': round(idle_total / gate_s, 3) if gate_s else 0.0,
        'ack': ack, 'inversions': inversions, 'sequence': sequence,
        'skill_sends_per_min': round(len(sequence) / (gate_s / 60), 1) if gate_s >= 5 else None,
        'dropped': (fight['end'] or {}).get('dropped', 0),
        'end_reason': (fight['end'] or {}).get('reason', 'unfinished'),
    }


def previous_comparable(paths, current_path, result, min_gate_s=5.0, limit=15):
    """在 current_path 之前（較舊）的紀錄裡，找第一場同職業專精、有可輸出時間的戰鬥，回傳其 analyze 結果。

    paths 依新到舊排列（list_fights 的順序）。最多往回看 limit 場。
    """
    meta = result.get('meta') or {}
    try:
        idx = [str(p) for p in paths].index(str(current_path))
    except ValueError:
        return None
    for p in paths[idx + 1: idx + 1 + limit]:
        try:
            other = analyze(load(p))
        except (OSError, ValueError):
            continue
        om = other.get('meta') or {}
        if (om.get('class_id'), om.get('spec_id')) != (meta.get('class_id'), meta.get('spec_id')):
            continue
        if om.get('dry_run') != meta.get('dry_run'):
            continue
        if other['efficiency']['gate_s'] >= min_gate_s:
            return other
    return None


def _fmt_ms(v):
    return '—' if v is None else f'{v:.0f}ms'


def format_text(r):
    """把 analyze() 的結果轉成給玩家看的中文報告。"""
    m = r['meta']
    lines = []
    who = ' '.join(x for x in (m.get('class_name'), m.get('spec_name')) if x)
    lines.append(f"■ 戰鬥 {m.get('started_at', '')}　{who}　Profile：{m.get('profile', '')}")
    lines.append(f"  長度 {r['duration_s']:.1f} 秒｜戰鬥中 {r['active_s']:.1f} 秒｜可輸出（閘門開啟）{r['gate_s']:.1f} 秒"
                 + (f"｜每分鐘送出 {r['skill_sends_per_min']} 次技能" if r['skill_sends_per_min'] else ''))
    if r['dropped']:
        lines.append(f"  ⚠ 紀錄佇列滿，遺失 {r['dropped']} 筆（數字可能偏低）")
    lines.append('')
    if r.get('efficiency'):
        lines.extend(combat_efficiency.format_section(r['efficiency'], m))
        lines.extend(combat_efficiency.format_damage(r.get('damage')))
        if r.get('comparison'):
            prev = r['comparison']
            lines.append(f"【和上一場比較】（{prev['meta'].get('started_at', '')}，同職業專精）")
            lines.extend(combat_efficiency.compare(r, prev))
        lines.append('')
    lines.append('【空轉】')
    if r['gate_s']:
        lines.append(f"  共 {r['idle_total_s']:.1f} 秒（佔可輸出時間 {r['idle_ratio'] * 100:.0f}%），"
                     f"超過 {DEFAULT_IDLE_S:.1f} 秒沒有送出任何輸出技能就算一段")
        by_kind = {k: sum(x['seconds'] for x in r['idle'] if x['kind'] == k) for k in IDLE_TEXT}
        if r['idle']:
            lines.append('  其中' + '，'.join(f"「{IDLE_TEXT[k][0]}」{v:.1f} 秒（{IDLE_TEXT[k][1]}）"
                                             for k, v in by_kind.items() if v))
        for x in sorted(r['idle'], key=lambda x: -x['seconds'])[:5]:
            parts = []
            if x.get('locked_s', 0) >= 0.1:
                parts.append(f"被防連發鎖 {x['locked_s']:.1f} 秒")
            if x.get('lit_s', 0) >= 0.1:
                parts.append(f"有燈被擋 {x['lit_s']:.1f} 秒")
            extra = f"（{'、'.join(parts)}）" if parts else ''
            lines.append(f"   · {x['start']:.1f}~{x['end']:.1f} 秒，{x['seconds']:.1f} 秒，主要是{IDLE_TEXT[x['kind']][0]}{extra}")
    else:
        lines.append('  這場閘門沒有開過（沒有目標或未進戰），沒有輸出紀錄')
    lines.append('')
    lines.append('【各鍵】亮燈秒數／送出次數／反應（輪到它到送出，不含被高順位擋住的時間）／被擋原因')
    prio = (r['meta'].get('priority') or list(KEYS))
    order = [k for k in prio if k in r['per_key']] + [k for k in KEYS if k in r['per_key'] and k not in prio]
    for k in order:
        s = r['per_key'][k]
        why = '、'.join(f"{REASON_TEXT.get(w, w)} {v:.1f}秒" for w, v in s['blocked_s'].items()) or '—'
        rej = f"（{s['sent_rejected']} 次排入失敗）" if s['sent_rejected'] else ''
        name = f" {s['name']}" if s['name'] else ''
        lines.append(f"  鍵 {k}{name}：亮 {s['lit_s']:.1f} 秒／送 {s['sent']} 次{rej}／反應 平均 {_fmt_ms(s['reaction_avg_ms'])}、"
                     f"慢的 10% 約 {_fmt_ms(s['reaction_p90_ms'])}／被擋：{why}")
        if s['lit_s'] >= 2 and s['sent'] == 0:
            lines.append(f"     ⚠ 亮了 {s['lit_s']:.1f} 秒卻一次都沒送：可能一直被更高順位擋住，或節點停用")
    lines.append('')
    other = {k: v for k, v in r['sources'].items() if not k.startswith(SKILL_SOURCE_PREFIX)}
    if other:
        lines.append('【其他送鍵】' + '、'.join(f"{SOURCE_TEXT.get(k, k)} {v} 次" for k, v in other.items()))
        lines.append('')
    a = r['ack']
    lines.append('【ESP32 回覆】')
    lines.append(f"  送出 {a['sent']} 次｜成功回覆 {a['ok']}｜錯誤 {a['error']}｜沒收到回覆 {a['no_reply']}｜"
                 f"回覆延遲 平均 {_fmt_ms(a['latency_avg_ms'])}、慢的 10% 約 {_fmt_ms(a['latency_p90_ms'])}")
    if a['errors']:
        lines.append('  錯誤原因：' + '、'.join(f'{k} ×{v}' for k, v in a['errors'].items()))
    if a.get('silence'):
        sl = a['silence']
        lines.append(f"  ⚠ 第 {sl['from_s']} 秒之後 ESP32 沒有再回覆（之後又送了 {sl['sends_after']} 次）："
                     '可能 Wi-Fi 斷線、ESP32 重開機，或主控台處理不過來；這段時間的按鍵不一定有按到遊戲裡。')
    lines.append('')
    lines.append('【順位檢查】')
    if r['inversions']:
        lines.append(f"  有 {len(r['inversions'])} 次送出時，更高順位的鍵也亮著且沒被鎖（通常是插隊規則或燈號剛好在送出瞬間亮起）")
        for x in r['inversions'][:5]:
            lines.append(f"   · {x['t']:.2f} 秒送鍵 {x['sent']}，當時亮著的更高順位：{'、'.join(x['higher_lit'])}")
    else:
        lines.append('  送鍵都符合設定的順位')
    seq = r['sequence'][:40]
    if seq:
        lines.append('  送鍵順序（前 40 次）：' + ' '.join(seq))
    guide = r['meta'].get('rotation_guide')
    if guide:
        lines.append('')
        lines.append('【攻略對照】（口訣含條件，紀錄只有燈號，請對照上面送鍵順序人工判斷）')
        lines.append('  ' + guide)
    cl = r.get('combatlog')
    if isinstance(cl, dict):
        cat_labels = {'world': '野外打怪', 'dungeon': '副本／首領', 'pvp': '玩家對戰 (PK)'}
        z = cl.get('zone') or {}
        z_name = z.get('zone_name') or '未知區域'
        enc = '／'.join(cl.get('encounters') or [])
        lines.append('')
        lines.append(f"【完整戰鬥紀錄（{cat_labels.get(cl.get('category'), '一般')}｜{z_name}" + (f"・{enc}" if enc else "") + "）】")
        dur_s = max(1.0, float(r.get('duration_s') or 1.0))
        done = int(cl.get('total_done') or 0)
        taken = int(cl.get('total_taken') or 0)
        crit_pct = float(cl.get('crit_pct') or 0.0)
        ints = int(cl.get('interrupts_done') or 0)
        disps = int(cl.get('dispels_done') or 0)
        lines.append(
            f"  造成總傷害：{done:,}（DPS {done / dur_s:,.0f}｜暴擊 {crit_pct:.1f}%）"
            f"｜承受總傷害：{taken:,}｜斷法 {ints}｜驅散 {disps}"
        )
        in_av = cl.get('in_avoid') or {}
        out_av = cl.get('out_avoid') or {}
        in_parts = [f"{lbl} {in_av.get(k, 0)}" for k, lbl in (('dodge', '閃躲'), ('parry', '招架'), ('block', '格檔'), ('miss', '閃過'), ('absorb', '吸收')) if in_av.get(k, 0)]
        out_parts = [f"被{lbl} {out_av.get(k, 0)}" for k, lbl in (('dodge', '閃躲'), ('parry', '招架'), ('block', '格檔'), ('miss', '未命中')) if out_av.get(k, 0)]
        if in_parts or out_parts:
            lines.append('  閃躲／格檔統計：' + '｜'.join(in_parts + out_parts))
        tgts = cl.get('targets') or []
        if tgts:
            t_str = '、'.join(f"{t['name']}({'玩家' if t.get('kind') == 'player' else '怪'} {t['damage']:,})" for t in tgts[:5])
            lines.append(f"  交戰目標：{t_str}")
        sps = cl.get('spells_done') or []
        if sps:
            s_str = '、'.join(f"{s['name']}({s['damage']:,}/{s['hits']}下)" for s in sps[:5])
            lines.append(f"  輸出技能：{s_str}")
        tk = cl.get('damage_taken') or []
        if tk:
            tk_str = '、'.join(f"{t['source']}的{t['spell']}({t['damage']:,})" for t in tk[:4])
            lines.append(f"  承受傷害來源：{tk_str}")
        cf = cl.get('cast_fails') or []
        if cf:
            cf_str = '、'.join(f"{c['spell']}×{c['count']}" for c in cf[:4])
            lines.append(f"  施法中斷／失敗：{cf_str}")
    return '\n'.join(lines)
