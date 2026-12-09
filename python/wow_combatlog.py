"""WoW 12.x 完整戰鬥紀錄（Logs/WoWCombatLog-*.txt）增量解析器。

職責：
1. 自動尋找最新 WoWCombatLog-*.txt，僅從上次讀取位置（byte offset）增量讀取，不拖慢主迴圈。
2. 相容「基本紀錄」與「進階戰鬥紀錄（advancedCombatLogging=1）」兩種欄位寬度。
3. 自動透過 COMBATLOG_OBJECT_AFFILIATION_MINE | TYPE_PLAYER (0x0401) 辨識玩家本人，不依賴語系或角色名。
4. 萃取出：區域／王戰資訊、交戰目標（區分怪物 Creature 與玩家 Player）、造成傷害（含各招平均）、
   承受傷害（誰用什麼招打你最痛）、以及施法失敗／被打斷紀錄。
"""

from __future__ import annotations

import csv
import io
from pathlib import Path
from typing import Any

import eab_sync


# CombatLog 物件旗標：自己的玩家單位
_FLAG_MINE = 0x0001
_FLAG_PLAYER = 0x0400

_DAMAGE_EVENTS = frozenset({
    'SPELL_DAMAGE',
    'SPELL_PERIODIC_DAMAGE',
    'RANGE_DAMAGE',
    'SWING_DAMAGE',
    'DAMAGE_SHIELD',
    'DAMAGE_SPLIT',
})

_MISSED_EVENTS = frozenset({
    'SWING_MISSED',
    'SPELL_MISSED',
    'RANGE_MISSED',
    'SPELL_PERIODIC_MISSED',
})


def find_wow_logs_dir() -> Path | None:
    """從 SavedVariables 路徑推導魔獸 _retail_/Logs 資料夾。"""
    sv = eab_sync.find_saved_variables()
    if sv is None:
        return None
    logs = Path(sv).parents[4] / 'Logs'
    return logs if logs.is_dir() else None


def latest_combatlog_file(logs_dir: str | Path | None = None) -> Path | None:
    """找出最新的 WoWCombatLog-*.txt 檔案。"""
    d = Path(logs_dir) if logs_dir else find_wow_logs_dir()
    if d is None or not d.is_dir():
        return None
    files = sorted(d.glob('WoWCombatLog*.txt'), key=lambda p: p.stat().st_mtime, reverse=True)
    return files[0] if files else None


def cleanup_combatlog_files(logs_dir: str | Path | None = None, keep_newest: int = 1) -> int:
    """清理舊的 WoWCombatLog-*.txt 避免硬碟爆滿；回傳刪除檔案數。"""
    d = Path(logs_dir) if logs_dir else find_wow_logs_dir()
    if d is None or not d.is_dir():
        return 0
    files = sorted(d.glob('WoWCombatLog*.txt'), key=lambda p: p.stat().st_mtime, reverse=True)
    removed = 0
    for old in files[max(0, int(keep_newest)):]:
        try:
            old.unlink()
            removed += 1
        except OSError:
            pass
    return removed


def _parse_hex_flags(raw: str) -> int:
    try:
        return int(str(raw).strip(), 16)
    except ValueError:
        return 0


def _is_my_player(guid: str, flags_hex: str) -> bool:
    if not str(guid).startswith('Player-'):
        return False
    fl = _parse_hex_flags(flags_hex)
    return (fl & (_FLAG_MINE | _FLAG_PLAYER)) == (_FLAG_MINE | _FLAG_PLAYER)


def _target_kind(guid: str) -> str:
    g = str(guid or '')
    if g.startswith('Player-'):
        return 'player'
    if g.startswith('Creature-') or g.startswith('Vehicle-') or g.startswith('Pet-'):
        return 'creature'
    return 'other'


def _safe_int(val: Any, default: int = 0) -> int:
    try:
        return int(float(val))
    except (TypeError, ValueError):
        return default


def _split_combatlog_line(line: str) -> tuple[str, list[str]] | None:
    """拆解單行 CombatLog 為 (timestamp_str, csv_fields)。"""
    s = line.strip()
    if not s or '  ' not in s:
        return None
    ts_part, csv_part = s.split('  ', 1)
    try:
        row = next(csv.reader(io.StringIO(csv_part)))
    except Exception:
        return None
    if not row:
        return None
    return ts_part, row


def _extract_damage_fields(event: str, row: list[str]) -> tuple[str, int, bool] | None:
    """相容基本與進階紀錄，回傳 (spell_name, amount, is_crit)。"""
    is_swing = (event == 'SWING_DAMAGE')
    base_idx = 9 if is_swing else 12
    if len(row) <= base_idx + 1:
        return None
    spell_name = '普通攻擊' if is_swing else str(row[10] or '未知技能')
    # 進階紀錄在 spellSchool / dstRaidFlags 後會多出 17 欄 UnitInfo（第 1 欄是 GUID 字串）
    probe = str(row[base_idx] or '')
    adv_offset = 17 if ('-' in probe or probe == '0000000000000000') else 0
    amt_idx = base_idx + adv_offset
    if len(row) <= amt_idx:
        return None
    amount = _safe_int(row[amt_idx], 0)
    if amount <= 0:
        return None
    # critical 欄位在 amount 後第 6 格（amount, rawAmount, overkill, school, resisted, blocked, absorbed, critical）
    crit = False
    for offset in (6, 7):
        if amt_idx + offset < len(row) and str(row[amt_idx + offset]).strip() == '1':
            crit = True
            break
    return spell_name, amount, crit


def parse_lines(lines: list[str], *, zone_hint: dict[str, Any] | None = None) -> dict[str, Any]:
    """將一批 CombatLog 文字行解析成結構化戰鬥摘要（含怪物／玩家／副本／輸出與承受傷害）。"""
    zone = dict(zone_hint or {})
    encounters: list[str] = []
    targets_out: dict[str, dict[str, Any]] = {}
    dmg_done_spells: dict[str, dict[str, Any]] = {}
    dmg_taken_sources: dict[str, dict[str, Any]] = {}
    cast_fails: dict[str, dict[str, Any]] = {}
    total_done = 0
    total_taken = 0
    total_hits = 0
    total_crits = 0
    interrupts_done = 0
    dispels_done = 0
    out_avoid = {'dodge': 0, 'parry': 0, 'block': 0, 'miss': 0, 'absorb': 0, 'immune': 0}
    in_avoid = {'dodge': 0, 'parry': 0, 'block': 0, 'miss': 0, 'absorb': 0, 'immune': 0}
    has_player_target = False
    has_creature_target = False

    for line in lines:
        parsed = _split_combatlog_line(line)
        if not parsed:
            continue
        _, row = parsed
        ev = str(row[0] or '').strip()

        if ev == 'ZONE_CHANGE' and len(row) >= 4:
            zone = {
                'zone_id': _safe_int(row[1]),
                'zone_name': str(row[2] or ''),
                'difficulty_id': _safe_int(row[3]),
            }
            continue
        if ev == 'ENCOUNTER_START' and len(row) >= 4:
            enc_name = str(row[2] or '').strip()
            if enc_name and enc_name not in encounters:
                encounters.append(enc_name)
            zone['encounter'] = enc_name
            zone['difficulty_id'] = _safe_int(row[3])
            continue

        if len(row) < 9:
            continue
        src_guid, src_name, src_flags = row[1], str(row[2] or ''), row[3]
        dst_guid, dst_name, dst_flags = row[5], str(row[6] or ''), row[7]
        src_is_me = _is_my_player(src_guid, src_flags)
        dst_is_me = _is_my_player(dst_guid, dst_flags)

        if ev in _DAMAGE_EVENTS:
            extracted = _extract_damage_fields(ev, row)
            if not extracted:
                continue
            spell_name, amount, is_crit = extracted

            if src_is_me and not dst_is_me:
                total_done += amount
                total_hits += 1
                if is_crit:
                    total_crits += 1
                tk = _target_kind(dst_guid)
                if tk == 'player':
                    has_player_target = True
                elif tk == 'creature':
                    has_creature_target = True
                t_rec = targets_out.setdefault(dst_name or dst_guid, {'name': dst_name or dst_guid, 'kind': tk, 'damage': 0, 'hits': 0})
                t_rec['damage'] += amount
                t_rec['hits'] += 1

                sp_rec = dmg_done_spells.setdefault(spell_name, {'name': spell_name, 'damage': 0, 'hits': 0, 'crits': 0})
                sp_rec['damage'] += amount
                sp_rec['hits'] += 1
                if is_crit:
                    sp_rec['crits'] += 1

            elif dst_is_me and not src_is_me:
                total_taken += amount
                sk = _target_kind(src_guid)
                if sk == 'player':
                    has_player_target = True
                elif sk == 'creature':
                    has_creature_target = True
                key = f'{src_name or "未知"}::{spell_name}'
                tk_rec = dmg_taken_sources.setdefault(key, {
                    'source': src_name or '未知',
                    'source_kind': sk,
                    'spell': spell_name,
                    'damage': 0,
                    'hits': 0,
                })
                tk_rec['damage'] += amount
                tk_rec['hits'] += 1

        elif ev in _MISSED_EVENTS:
            miss_idx = 9 if ev == 'SWING_MISSED' else 12
            miss_type = str(row[miss_idx] if len(row) > miss_idx else '').strip().upper()
            bucket = None
            if miss_type == 'DODGE':
                bucket = 'dodge'
            elif miss_type == 'PARRY':
                bucket = 'parry'
            elif miss_type == 'BLOCK':
                bucket = 'block'
            elif miss_type == 'ABSORB':
                bucket = 'absorb'
            elif miss_type == 'IMMUNE':
                bucket = 'immune'
            elif miss_type in ('MISS', 'DEFLECT', 'EVADE', 'RESIST', 'REFLECT'):
                bucket = 'miss'
            if bucket:
                if src_is_me and not dst_is_me:
                    out_avoid[bucket] += 1
                elif dst_is_me and not src_is_me:
                    in_avoid[bucket] += 1

        elif ev == 'SPELL_CAST_FAILED' and src_is_me and len(row) >= 13:
            sp_name = str(row[10] or '未知')
            reason = str(row[12] or '中斷')
            cf = cast_fails.setdefault(sp_name, {'spell': sp_name, 'count': 0, 'reasons': {}})
            cf['count'] += 1
            cf['reasons'][reason] = cf['reasons'].get(reason, 0) + 1

        elif ev == 'SPELL_DISPEL' and src_is_me:
            dispels_done += 1

        elif ev == 'SPELL_INTERRUPT':
            if src_is_me and not dst_is_me:
                interrupts_done += 1
            elif dst_is_me and len(row) >= 14:
                sp_name = str(row[13] or row[10] or '未知')
                cf = cast_fails.setdefault(sp_name, {'spell': sp_name, 'count': 0, 'reasons': {}})
                cf['count'] += 1
                cf['reasons']['被打斷'] = cf['reasons'].get('被打斷', 0) + 1

    # 判定本場戰鬥分類標籤：pvp（有玩家交戰）／ dungeon（副本或首領戰）／ world（野外打怪）
    if has_player_target:
        category = 'pvp'
    elif encounters or _safe_int(zone.get('difficulty_id')) > 0:
        category = 'dungeon'
    else:
        category = 'world'

    top_targets = sorted(targets_out.values(), key=lambda x: x['damage'], reverse=True)[:8]
    top_spells = sorted(dmg_done_spells.values(), key=lambda x: x['damage'], reverse=True)[:12]
    top_taken = sorted(dmg_taken_sources.values(), key=lambda x: x['damage'], reverse=True)[:8]
    top_fails = sorted(cast_fails.values(), key=lambda x: x['count'], reverse=True)[:6]

    crit_pct = round((total_crits * 100.0 / total_hits), 1) if total_hits > 0 else 0.0
    return {
        'category': category,
        'zone': zone,
        'encounters': encounters,
        'has_player_target': has_player_target,
        'has_creature_target': has_creature_target,
        'total_done': total_done,
        'total_taken': total_taken,
        'total_hits': total_hits,
        'total_crits': total_crits,
        'crit_pct': crit_pct,
        'interrupts_done': interrupts_done,
        'dispels_done': dispels_done,
        'out_avoid': out_avoid,
        'in_avoid': in_avoid,
        'targets': top_targets,
        'spells_done': top_spells,
        'damage_taken': top_taken,
        'cast_fails': top_fails,
    }


class CombatLogTailer:
    """增量追蹤最新 WoWCombatLog-*.txt，每次戰鬥結束只讀取該場新增的行。"""

    def __init__(self, logs_dir: str | Path | None = None):
        self.logs_dir = Path(logs_dir) if logs_dir else None
        self._path: Path | None = None
        self._offset: int = 0
        self._zone_hint: dict[str, Any] = {}

    def _resolve_file(self) -> Path | None:
        return latest_combatlog_file(self.logs_dir)

    def mark_fight_start(self):
        """開戰時把游標對齊檔案目前尾端，避免把戰前雜訊算進這場。"""
        p = self._resolve_file()
        if p is None:
            self._path = None
            self._offset = 0
            return
        try:
            size = p.stat().st_size
        except OSError:
            return
        self._path = p
        self._offset = size

    def collect_since_start(self) -> dict[str, Any] | None:
        """脫戰後讀取自 mark_fight_start() 以來新增的所有戰鬥紀錄行並回傳摘要。"""
        p = self._resolve_file()
        if p is None:
            return None
        try:
            size = p.stat().st_size
        except OSError:
            return None

        if self._path != p or size < self._offset:
            # 換了新檔或被清空，只讀最後一小段（最多 256 KB）避免首次卡頓
            start_off = max(0, size - 262144)
        else:
            start_off = self._offset

        if size <= start_off:
            return None

        try:
            with p.open('r', encoding='utf-8', errors='replace') as fh:
                fh.seek(start_off)
                chunk = fh.read()
                self._offset = fh.tell()
                self._path = p
        except OSError:
            return None

        lines = chunk.splitlines()
        if not lines:
            return None
        summary = parse_lines(lines, zone_hint=self._zone_hint)
        if summary.get('zone'):
            self._zone_hint = dict(summary['zone'])
        if summary['total_done'] == 0 and summary['total_taken'] == 0 and not summary['cast_fails']:
            return None
        return summary


def sync_combatlog_to_wow_addon(enabled: bool) -> Path:
    """將 Python 的自動戰鬥紀錄設定同步寫入 ESP32AssistBlocks_Pending.lua（保留既有快捷列配置）。"""
    import eab_sync

    sv = eab_sync.find_saved_variables()
    if sv is None:
        raise RuntimeError('找不到魔獸的 SavedVariables，無法定位插件資料夾。')
    addon = Path(sv).parents[4] / 'Interface' / 'AddOns' / 'ESP32AssistBlocks'
    if not addon.is_dir():
        raise RuntimeError(f'找不到魔獸插件資料夾：{addon}')
    target = addon / 'ESP32AssistBlocks_Pending.lua'
    flag_line = f"NS.PendingCombatLog = {'true' if enabled else 'false'}"
    if target.is_file():
        old_lines = target.read_text(encoding='utf-8', errors='replace').splitlines()
        kept = [ln for ln in old_lines if 'NS.PendingCombatLog' not in ln]
        if not any('NS' in ln for ln in kept):
            kept.insert(0, 'local _, NS = ...')
        kept.append(flag_line)
        content = '\n'.join(kept).rstrip() + '\n'
    else:
        content = '\n'.join([
            '-- 由 Python 自動同步戰鬥紀錄設定，請勿手動修改。',
            'local _, NS = ...',
            'NS.PendingBarLayout = nil',
            flag_line,
            '',
        ])
    target.write_text(content, encoding='utf-8')
    return target
