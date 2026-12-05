"""讀取魔獸世界 ESP32AssistBlocks (/eab) SavedVariables 設定檔並同步至 Python 控制台。"""

import glob
import os
import re
from pathlib import Path


CLASS_ID_TO_WOW = {
    'warrior': 'WARRIOR',
    'paladin': 'PALADIN',
    'hunter': 'HUNTER',
    'rogue': 'ROGUE',
    'priest': 'PRIEST',
    'death_knight': 'DEATHKNIGHT',
    'deathknight': 'DEATHKNIGHT',
    'shaman': 'SHAMAN',
    'mage': 'MAGE',
    'warlock': 'WARLOCK',
    'monk': 'MONK',
    'druid': 'DRUID',
    'demon_hunter': 'DEMONHUNTER',
    'demonhunter': 'DEMONHUNTER',
    'evoker': 'EVOKER',
}

DEFAULT_SEARCH_ROOTS = (
    r'D:\World of Warcraft',
    r'C:\Program Files (x86)\World of Warcraft',
    r'C:\Program Files\World of Warcraft',
    r'C:\World of Warcraft',
    r'E:\World of Warcraft',
)

NODE_FRIENDLY_LABELS = {
    'Node_Target': '敵對目標 (#3白)',
    'Node_Combat': '進戰狀態 (#1紅)',
    'Node_Mark': '目標印記 (#2綠)',
    'Skill_1': '鍵 1 綠燈',
    'Skill_2': '鍵 2 綠燈',
    'Skill_3': '鍵 3 綠燈',
    'Skill_4': '鍵 4 綠燈',
    'Skill_5': '鍵 5 綠燈',
    'Skill_6': '鍵 6 綠燈',
    'Skill_7': '鍵 7 綠燈',
    'Skill_8': '鍵 8 綠燈',
    'Skill_9': '鍵 9 綠燈',
    'Skill_0': '鍵 0 綠燈',
}

_TOKEN_RE = re.compile(
    r'\s*(?:--[^\n]*|(\{|\}|\[|\]|=|,)|("(?:\\.|[^"\\])*")|(true|false|nil)|(-?\d+(?:\.\d+)?))'
)


def _tokenize_lua(text: str):
    pos = 0
    n = len(text)
    tokens = []
    while pos < n:
        m = _TOKEN_RE.match(text, pos)
        if not m:
            pos += 1
            continue
        pos = m.end()
        punct, string, kw, num = m.groups()
        if punct:
            tokens.append(('P', punct))
        elif string is not None:
            raw = string[1:-1]
            raw = raw.replace('\\"', '"').replace('\\\\', '\\').replace('\\n', '\n')
            tokens.append(('S', raw))
        elif kw is not None:
            tokens.append(('K', kw))
        elif num is not None:
            tokens.append(('N', float(num) if '.' in num else int(num)))
    return tokens


def parse_saved_variables_lua(text: str) -> dict:
    """安全解析 WoW SavedVariables 裡的 ESP32AssistBlocksDB Lua 表格。"""
    idx = text.find('ESP32AssistBlocksDB')
    if idx < 0:
        raise ValueError('檔案中找不到 ESP32AssistBlocksDB 資料表')
    brace = text.find('{', idx)
    if brace < 0:
        raise ValueError('ESP32AssistBlocksDB 格式不完整')

    tokens = _tokenize_lua(text[brace:])
    cursor = [0]

    def peek():
        return tokens[cursor[0]] if cursor[0] < len(tokens) else None

    def consume():
        tok = tokens[cursor[0]]
        cursor[0] += 1
        return tok

    def parse_val():
        tok = peek()
        if tok is None:
            return None
        kind, val = tok
        if kind == 'P' and val == '{':
            return parse_table()
        consume()
        if kind in ('S', 'N'):
            return val
        if kind == 'K':
            if val == 'true':
                return True
            if val == 'false':
                return False
            return None
        return None

    def parse_table():
        consume()  # '{'
        out = {}
        auto_idx = 1
        while True:
            tok = peek()
            if tok is None:
                break
            if tok == ('P', '}'):
                consume()
                break
            if tok == ('P', ','):
                consume()
                continue
            if tok == ('P', '['):
                consume()  # '['
                k = parse_val()
                if peek() == ('P', ']'):
                    consume()
                if peek() == ('P', '='):
                    consume()
                v = parse_val()
                if k is not None:
                    out[k] = v
            else:
                out[auto_idx] = parse_val()
                auto_idx += 1
        return out

    result = parse_val()
    if not isinstance(result, dict):
        raise ValueError('無法解析 ESP32AssistBlocksDB 為表格')
    return result


def find_saved_variables(extra_roots=()) -> Path | None:
    """自動搜尋本機魔獸目錄中最新更新的 ESP32AssistBlocks.lua SavedVariables。"""
    candidates = []
    for root in (*extra_roots, *DEFAULT_SEARCH_ROOTS):
        for flavor in ('_retail_', '_classic_', '_classic_era_'):
            pattern = os.path.join(root, flavor, 'WTF', 'Account', '*', 'SavedVariables', 'ESP32AssistBlocks.lua')
            for match in glob.glob(pattern):
                if os.path.isfile(match):
                    candidates.append(Path(match))
    if not candidates:
        return None
    return max(candidates, key=lambda p: p.stat().st_mtime)


def load_eab_sync(class_id: str, saved_vars_path=None) -> dict:
    """讀取魔獸 /eab 設定並轉換為 Python 控制台可直接套用的節點與摘要資料。"""
    path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
    if path is None or not path.is_file():
        raise FileNotFoundError(
            '找不到魔獸 /eab 設定檔 (SavedVariables/ESP32AssistBlocks.lua)。請先在遊戲內輸入 /reload 存檔一次。'
        )

    raw_text = path.read_text(encoding='utf-8', errors='replace')
    db = parse_saved_variables_lua(raw_text)

    wow_class = CLASS_ID_TO_WOW.get(str(class_id or '').lower(), 'PRIEST')
    classes_map = db.get('classes') if isinstance(db.get('classes'), dict) else {}
    cls_data = classes_map.get(wow_class) if isinstance(classes_map.get(wow_class), dict) else {}
    blocks = cls_data.get('blocks') if isinstance(cls_data.get('blocks'), dict) else {}

    ab = db.get('actionBar') if isinstance(db.get('actionBar'), dict) else {}
    start_x = int(ab.get('startX', 24))
    step_x = int(ab.get('stepX', 28))
    bar_y = int(ab.get('y', 194))
    slot_rules = ab.get('slotRules') if isinstance(ab.get('slotRules'), dict) else {}

    node_patches = {}

    # 1. 第一排核心狀態燈（Combat / Mark / Target）
    block_to_node = {
        'combat': ('Node_Combat', (255, 0, 0)),
        'mark': ('Node_Mark', (0, 255, 0)),
        'target': ('Node_Target', (255, 255, 255)),
    }
    for bkey, (node_name, (r, g, b)) in block_to_node.items():
        bcfg = blocks.get(bkey)
        if isinstance(bcfg, dict):
            node_patches[node_name] = {
                'x': int(bcfg.get('x', 24)),
                'y': int(bcfg.get('y', 166)),
                'enabled': bool(bcfg.get('enabled', True)),
                'mode': 'color',
                'r': r,
                'g': g,
                'b': b,
                'tolerance': 25,
                'sample_mode': '3x3',
            }

    # 2. 第二排快捷欄 1~0 綠燈條
    for idx, key in enumerate('1234567890'):
        slot_num = idx + 1
        rule = slot_rules.get(slot_num) or slot_rules.get(str(slot_num))
        slot_enabled = True
        if isinstance(rule, dict) and rule.get('enabled') is False:
            slot_enabled = False
        node_patches[f'Skill_{key}'] = {
            'x': start_x + idx * step_x,
            'y': bar_y,
            'enabled': slot_enabled if bool(ab.get('enabled', True)) else False,
            'mode': 'color',
            'r': 0,
            'g': 255,
            'b': 0,
            'tolerance': 25,
            'sample_mode': '3x3',
        }

    # 3. 高血量/王 (Boss)
    boss_patch = None
    boss_cfg = blocks.get('boss')
    if isinstance(boss_cfg, dict):
        boss_patch = {
            'x': int(boss_cfg.get('x', 192)),
            'y': int(boss_cfg.get('y', 166)),
            'enabled': bool(boss_cfg.get('enabled', False)),
        }

    enabled_blocks = [
        (bcfg.get('customName') or bcfg.get('logicKey') or k)
        for k, bcfg in blocks.items()
        if isinstance(bcfg, dict) and bcfg.get('enabled')
    ]
    custom_slot_count = sum(1 for v in slot_rules.values() if isinstance(v, dict))

    snap_root = db.get('playerSnapshot') if isinstance(db.get('playerSnapshot'), dict) else {}
    raw_snap = snap_root.get(wow_class) if isinstance(snap_root.get(wow_class), dict) else None
    player_snapshot = _normalize_snapshot(raw_snap) if raw_snap else None

    snap_suffix = ''
    if player_snapshot:
        snap_suffix = (
            f"｜已同步法術書 Lv.{player_snapshot['level']} {player_snapshot['spec_name']}"
            f"（主動 {len(player_snapshot['known_spells'])} / 被動 {len(player_snapshot['known_passives'])}）"
        )

    summary = (
        f"已讀取 /eab（{wow_class}）：狀態燈啟用 {len(enabled_blocks)} 顆"
        f"（{', '.join(str(x) for x in enabled_blocks[:5])}{'…' if len(enabled_blocks) > 5 else ''}）"
        f"｜快捷欄綠燈 Y={bar_y}（起點 X={start_x}，間距 {step_x}，單鍵自訂 {custom_slot_count} 格）{snap_suffix}"
    )

    return {
        'path': str(path),
        'wow_class': wow_class,
        'node_patches': node_patches,
        'boss_patch': boss_patch,
        'blocks': blocks,
        'slot_rules': slot_rules,
        'action_bar': {
            'enabled': bool(ab.get('enabled', True)),
            'startX': start_x,
            'stepX': step_x,
            'y': bar_y,
            'ignoreGcd': bool(ab.get('ignoreGcd', True)),
        },
        'player_snapshot': player_snapshot,
        'summary': summary,
    }


def _normalize_snapshot(raw_snap: dict) -> dict:
    known_spells = {}
    if isinstance(raw_snap.get('knownSpells'), dict):
        for k, v in raw_snap['knownSpells'].items():
            try:
                known_spells[int(k)] = str(v)
            except (TypeError, ValueError):
                continue
    known_passives = {}
    if isinstance(raw_snap.get('knownPassives'), dict):
        for k, v in raw_snap['knownPassives'].items():
            try:
                known_passives[int(k)] = str(v)
            except (TypeError, ValueError):
                continue
    action_bar = {}
    if isinstance(raw_snap.get('actionBar'), dict):
        for k, v in raw_snap['actionBar'].items():
            try:
                action_bar[int(k)] = str(v)
            except (TypeError, ValueError):
                continue
    return {
        'level': int(raw_snap.get('level', 1) or 1),
        'class_file': str(raw_snap.get('classFile', '')),
        'spec_id': int(raw_snap.get('specID', 0) or 0),
        'spec_name': str(raw_snap.get('specName', '')),
        'known_spells': known_spells,
        'known_passives': known_passives,
        'known_spell_names': set(known_spells.values()),
        'known_passive_names': set(known_passives.values()),
        'action_bar': action_bar,
    }


def load_player_snapshot(class_id: str, saved_vars_path=None) -> dict | None:
    """靜默讀取目前職業的遊戲真實法術書與天賦快照；尚未匯出時回傳 None。"""
    try:
        data = load_eab_sync(class_id, saved_vars_path=saved_vars_path)
        return data.get('player_snapshot')
    except Exception:
        return None
