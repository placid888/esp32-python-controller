"""跨場戰鬥紀錄分析與最佳化引擎（支援 2 小時以上大量練功紀錄）。

職責：
1. 從多場 fight_*.jsonl 彙整統計（自動依職業／專精隔離，踢除 < 2.5 秒誤觸小怪）。
2. 真實移動分布擬合（estimate_stand_seconds）：算出實際平均站立秒數，供戰場／移動戰計算使用。
3. 連點冗餘（spam）偵測與防連發建議：找出送出次數遠大於實際施放次數的按鍵，建議微調 post_dispatch_cooldown_ms。
4. 真實傷害權重校正接點：若紀錄已有 damage（C_DamageMeter），換算各鍵每次施放平均傷害供 skill_calc 使用。
5. 提供「歸零戰鬥紀錄」工具，方便進副本／戰場前清空舊場次重新記錄。
"""

from __future__ import annotations

import copy
import statistics
from pathlib import Path
from typing import Any

import combat_report as cr
import profile_store as store
import settings_backup

_KEY_CHARS = tuple('1234567890')


def estimate_stand_seconds(fights: list[dict[str, Any]], default: float = 2.0) -> tuple[float, float]:
    """從多場戰鬥紀錄中的 moving 旗標算出真實「平均站立秒數」與「移動佔比 (%)」。"""
    stand_durations: list[float] = []
    total_active_s = 0.0
    total_move_s = 0.0

    for fight in fights:
        frames = fight.get('frames') or []
        if len(frames) < 2:
            continue
        end_t = float((fight.get('end') or {}).get('t') or frames[-1].get('t') or 0.0)
        stand_start: float | None = None
        for idx, fr in enumerate(frames):
            t0 = float(fr.get('t') or 0.0)
            t1 = float(frames[idx + 1].get('t') or end_t) if idx + 1 < len(frames) else end_t
            dt = max(0.0, t1 - t0)
            if not fr.get('active'):
                if stand_start is not None:
                    dur = t0 - stand_start
                    if dur >= 0.3:
                        stand_durations.append(dur)
                    stand_start = None
                continue
            total_active_s += dt
            if fr.get('moving'):
                total_move_s += dt
                if stand_start is not None:
                    dur = t0 - stand_start
                    if dur >= 0.3:
                        stand_durations.append(dur)
                    stand_start = None
            else:
                if stand_start is None:
                    stand_start = t0
        if stand_start is not None and end_t > stand_start:
            dur = end_t - stand_start
            if dur >= 0.3:
                stand_durations.append(dur)

    move_pct = (total_move_s / total_active_s * 100.0) if total_active_s > 0 else 0.0
    if not stand_durations or move_pct < 1.0:
        return round(float(default), 2), round(move_pct, 1)
    est = statistics.median(stand_durations)
    est = max(0.6, min(15.0, est))
    return round(est, 2), round(move_pct, 1)


def analyze_history(
    logs_dir: str | Path,
    *,
    class_id: str | None = None,
    spec_id: str | None = None,
    category_filter: str | None = None,
    min_duration_s: float = 2.5,
    max_files: int = 500,
) -> dict[str, Any]:
    """掃描指定資料夾的戰鬥紀錄，產出跨場統計、移動擬合、連點調整與實測傷害校正資料。"""
    paths = cr.list_fights(Path(logs_dir))[:max(1, int(max_files))]
    matched_fights: list[dict[str, Any]] = []
    durations: list[float] = []
    short_count = 0
    long_count = 0
    utils_sum = []
    casts_by_key: dict[str, int] = {}
    sent_by_key: dict[str, int] = {}
    spam_by_key: dict[str, int] = {}
    dmg_by_key: dict[str, float] = {}
    dmg_casts_by_key: dict[str, int] = {}
    skill_names: dict[str, str] = {}
    fights_with_dmg = 0
    cat_counts: dict[str, int] = {'world': 0, 'dungeon': 0, 'pvp': 0}

    cat_want = (category_filter or '').strip().lower()
    if cat_want in ('', 'all', '全部'):
        cat_want = ''

    for p in paths:
        try:
            fight = cr.load(p)
        except Exception:
            continue
        meta = fight.get('meta') or {}
        if class_id and meta.get('class_id') and meta.get('class_id') != class_id:
            continue
        if spec_id and meta.get('spec_id') and meta.get('spec_id') != spec_id:
            continue

        cl = fight.get('combatlog')
        f_cat = cl.get('category', 'world') if isinstance(cl, dict) else 'world'
        if f_cat in cat_counts:
            cat_counts[f_cat] += 1
        if cat_want and f_cat != cat_want:
            continue

        rep = cr.analyze(fight)
        dur = float(rep.get('duration_s') or 0.0)
        if dur < min_duration_s:
            continue

        matched_fights.append(fight)
        durations.append(dur)
        if dur < 8.0:
            short_count += 1
        elif dur >= 12.0:
            long_count += 1

        for k, nm in (meta.get('skill_names') or {}).items():
            skill_names.setdefault(str(k), str(nm))

        eff = rep.get('efficiency') or {}
        if isinstance(eff.get('utilization'), (int, float)):
            utils_sum.append(float(eff['utilization']))
        for k, cnt in (eff.get('casts_by_key') or {}).items():
            casts_by_key[k] = casts_by_key.get(k, 0) + int(cnt)
        for k, cnt in (eff.get('sent_by_key') or {}).items():
            sent_by_key[k] = sent_by_key.get(k, 0) + int(cnt)
        for k, cnt in (eff.get('spam') or {}).items():
            spam_by_key[k] = spam_by_key.get(k, 0) + int(cnt)

        dmg = rep.get('damage')
        if isinstance(dmg, dict) and dmg.get('readable') and dmg.get('total', 0) > 0:
            fights_with_dmg += 1
            for sp in dmg.get('spells') or []:
                mk = str(sp.get('key') or '')
                if mk in _KEY_CHARS and float(sp.get('damage') or 0) > 0:
                    dmg_by_key[mk] = dmg_by_key.get(mk, 0.0) + float(sp['damage'])
                    dmg_casts_by_key[mk] = dmg_casts_by_key.get(mk, 0) + int((eff.get('casts_by_key') or {}).get(mk, 0))
        elif isinstance(cl, dict) and int(cl.get('total_done') or 0) > 0:
            fights_with_dmg += 1
            name_to_key = {str(nm).split('（')[0].strip(): str(k) for k, nm in (meta.get('skill_names') or {}).items()}
            for sp in cl.get('spells_done') or []:
                sname = str(sp.get('name') or '').split('（')[0].strip()
                mk = name_to_key.get(sname, '')
                if mk in _KEY_CHARS and float(sp.get('damage') or 0) > 0:
                    dmg_by_key[mk] = dmg_by_key.get(mk, 0.0) + float(sp['damage'])
                    dmg_casts_by_key[mk] = dmg_casts_by_key.get(mk, 0) + max(1, int(sp.get('hits') or 1))

    # 計算連點冗餘（spam）防呆建議：多按次數 >= 3 且平均每招多按 >= 0.8 次
    spam_tuning: dict[str, dict[str, Any]] = {}
    for k in _KEY_CHARS:
        sp = spam_by_key.get(k, 0)
        ca = casts_by_key.get(k, 0)
        if sp >= 3 and ca > 0 and (sp / ca) >= 0.8:
            extra_ratio = sp / ca
            suggested_ms = 450 if extra_ratio >= 1.5 else 360
            spam_tuning[k] = {
                'key': k,
                'name': skill_names.get(k, f'鍵 {k}'),
                'casts': ca,
                'sent': sent_by_key.get(k, ca + sp),
                'spam': sp,
                'suggested_cooldown_ms': suggested_ms,
            }

    # 實測每次施放平均傷害權重（僅在有對到鍵位的傷害數據時產生）
    avg_dmg_weights: dict[str, float] = {}
    for k, tot in dmg_by_key.items():
        cnt = dmg_casts_by_key.get(k, 0)
        if cnt > 0:
            avg_dmg_weights[k] = round(tot / cnt, 1)

    stand_s, move_pct = estimate_stand_seconds(matched_fights)
    total = len(matched_fights)
    avg_dur = round(sum(durations) / total, 1) if total > 0 else 0.0
    avg_util = round((sum(utils_sum) / len(utils_sum)) * 100.0, 1) if utils_sum else 0.0
    short_ratio = round(short_count / total, 2) if total > 0 else 0.0

    return {
        'total_scanned': len(paths),
        'matched_fights': total,
        'short_fights': short_count,
        'long_fights': long_count,
        'short_ratio': short_ratio,
        'avg_duration_s': avg_dur,
        'avg_utilization_pct': avg_util,
        'stand_s': stand_s,
        'move_pct': move_pct,
        'fights_with_damage': fights_with_dmg,
        'avg_dmg_by_key': avg_dmg_weights,
        'spam_tuning': spam_tuning,
        'skill_names': skill_names,
    }


def format_optimizer_summary(summary: dict[str, Any], class_id: str | None = None) -> str:
    """將 analyze_history() 結果格式化成白話中文建議。"""
    n = summary.get('matched_fights', 0)
    if n == 0:
        return '尚無符合目前專精的有效戰鬥紀錄（至少需 > 2.5 秒）。打幾場怪或木樁後按「重新分析」即可演算。'

    lines = [
        f"有效樣本：{n} 場（短戰<8s：{summary['short_fights']} 場｜長戰>=12s：{summary['long_fights']} 場｜平均時長：{summary['avg_duration_s']} 秒）",
        f"平均技能利用率：{summary['avg_utilization_pct']}% ｜ 實測移動佔比：{summary['move_pct']}%（擬合站立秒數：{summary['stand_s']} 秒）",
    ]
    if summary.get('fights_with_damage', 0) > 0:
        lines.append(f"已取得 {summary['fights_with_damage']} 場實測傷害結算，可用於校正技能權重。")
    else:
        lines.append("實測傷害：尚無 C_DamageMeter 結算（目前使用利用率＋冷卻＋移動分布演算）。")

    if summary.get('short_ratio', 0.0) >= 0.6:
        if class_id == 'rogue':
            lines.append("💡 練功節奏提醒：多數怪物 8 秒內擊殺！建議切到【練功 (Ctrl+Alt+1)】，並可把終結技連擊點降成 2~3 星，避免存滿前怪就死了。")
        else:
            lines.append("💡 練功節奏提醒：多數怪物 8 秒內擊殺！建議切到【練功 (Ctrl+Alt+1)】，優先放瞬發高直傷、慢熱 DoT 往後排。")

    tuning = summary.get('spam_tuning') or {}
    if tuning:
        items = [f"鍵{k}({v['name']}): 送{v['sent']}次放{v['casts']}招→建議冷卻{v['suggested_cooldown_ms']}ms"
                 for k, v in sorted(tuning.items())]
        lines.append("🔧 連點冗餘優化：" + "；".join(items))
    else:
        lines.append("✔ 各按鍵送出節奏良好，目前沒有明顯連點冗餘。")

    return "\n".join(lines)


def apply_spam_tuning(app, config_path: str | Path, spam_tuning: dict[str, dict[str, Any]]) -> list[str]:
    """將建議的防連發冷卻寫入目前 Profile（寫前自動備份），回傳已調整的鍵位清單。"""
    if not spam_tuning:
        return []
    cfg_p = Path(config_path)
    settings_backup.create_backup(cfg_p, cfg_p.parent / 'backups')
    active = store.active(cfg_p)
    nodes = copy.deepcopy(active['nodes'])
    changed: list[str] = []
    for k, item in spam_tuning.items():
        node_name = f'Skill_{k}'
        if node_name not in nodes:
            continue
        new_cd = int(item['suggested_cooldown_ms'])
        cur_cd = int(nodes[node_name].get('post_dispatch_cooldown_ms') or 0)
        if new_cd > cur_cd:
            nodes[node_name]['post_dispatch_cooldown_ms'] = new_cd
            changed.append(k)
            if app is not None and isinstance(getattr(app, 'runtime_nodes', None), dict) and node_name in app.runtime_nodes:
                app.runtime_nodes[node_name]['post_dispatch_cooldown_ms'] = new_cd
    if changed:
        store.update_active(cfg_p, {'nodes': nodes})
        if app is not None and hasattr(app, 'load_config_into_entries'):
            try:
                app.load_config_into_entries(show_log=False)
            except Exception:
                pass
    return changed


def clear_combat_logs(logs_dir: str | Path) -> int:
    """刪除指定資料夾內所有 fight_*.jsonl 戰鬥紀錄，回傳刪除筆數。"""
    d = Path(logs_dir)
    if not d.is_dir():
        return 0
    removed = 0
    for p in d.glob('fight_*.jsonl'):
        try:
            p.unlink()
            removed += 1
        except OSError:
            pass
    return removed
