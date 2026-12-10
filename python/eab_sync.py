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
    'Skill_S1': '戰術鍵 S1 綠燈',
    'Skill_S2': '戰術鍵 S2 綠燈',
    'Skill_S3': '戰術鍵 S3 綠燈',
    'Skill_S4': '戰術鍵 S4 綠燈',
    'Skill_S5': '戰術鍵 S5 綠燈',
    'Skill_S6': '戰術鍵 S6 綠燈',
    'Skill_S7': '戰術鍵 S7 綠燈',
    'Skill_S8': '戰術鍵 S8 綠燈',
    'Skill_S9': '戰術鍵 S9 綠燈',
    'Skill_S0': '戰術鍵 S0 綠燈',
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
    snap_root = db.get('playerSnapshot') if isinstance(db.get('playerSnapshot'), dict) else {}
    raw_snap = snap_root.get(wow_class) if isinstance(snap_root.get(wow_class), dict) else None
    player_snapshot = _normalize_snapshot(raw_snap) if raw_snap else None
    spec_id = player_snapshot['spec_id'] if player_snapshot else 0
    slot_rules = effective_slot_rules(ab, spec_id)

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
        rule = slot_rules.get(slot_num)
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

    # 2b. 第二排戰術格 S1~S0（共 10 格，僅在 actionBar.row2Enabled 為真時啟用）
    row2_enabled = bool(ab.get('row2Enabled', False)) and bool(ab.get('enabled', True))
    row2_y = bar_y + int(ab.get('row2OffsetY', 26))
    for i, key_ch in enumerate('1234567890', start=1):
        slot_num = 10 + i
        rule = slot_rules.get(slot_num)
        slot_enabled = row2_enabled
        if isinstance(rule, dict) and rule.get('enabled') is False:
            slot_enabled = False
        if row2_enabled or isinstance(rule, dict):
            node_patches[f'Skill_S{key_ch}'] = {
                'x': start_x + (i - 1) * step_x,
                'y': row2_y,
                'enabled': slot_enabled,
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
        'secret_probe': db.get('secretProbe') if isinstance(db.get('secretProbe'), dict) else None,
        'summary': summary,
    }


def _lua_get(table, key):
    """Lua 表的鍵可能被解析成 int 或 str，兩種都試。"""
    if not isinstance(table, dict):
        return None
    if key in table:
        return table[key]
    return table.get(str(key))


def effective_slot_rules(ab: dict, spec_id: int) -> dict:
    """照插件邏輯取得目前專精實際生效的單鍵規則 {格號: 規則}。

    順序：actionBar.specRules[專精][格] → 舊版全角色共用 actionBar.slotRules[格] → 預設（不列出）。
    specRules 的值為 false 代表「此專精明確使用預設」。
    """
    ab = ab if isinstance(ab, dict) else {}
    by_spec = _lua_get(ab.get('specRules'), int(spec_id or 0))
    legacy = ab.get('slotRules') if isinstance(ab.get('slotRules'), dict) else {}
    out = {}
    for slot in range(1, 21):
        rule = _lua_get(by_spec, slot) if isinstance(by_spec, dict) else None
        if rule is False:
            continue
        if not isinstance(rule, dict):
            rule = _lua_get(legacy, slot)
        if isinstance(rule, dict):
            out[slot] = rule
    return out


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


def _resolve_spec_id(class_id: str, spec_name: str, wow_spec_id: int) -> str | None:
    """從遊戲專精名稱或 ID 對應回 Python class_registry 的 spec_id。"""
    try:
        import class_registry
        cdef = class_registry.definition(class_id)
    except Exception:
        return None
    sname = str(spec_name or '').strip()
    if sname:
        for s in cdef.specs:
            if s.name == sname or sname in s.name or s.name.split(' / ')[0] == sname:
                return s.id
    # 常見初始專精（Lv.1~9）沒有對應專精名稱時回傳 None
    return None


def load_latest_character_snapshot(saved_vars_path=None) -> dict | None:
    """讀取最近一次登入／/reload 的遊戲角色名稱、職業、專精與等級。"""
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        if path is None or not path.is_file():
            return None
        db = parse_saved_variables_lua(path.read_text(encoding='utf-8', errors='replace'))
        if not isinstance(db, dict):
            return None

        wow_to_cls = {v: k for k, v in CLASS_ID_TO_WOW.items()}
        cand = db.get('lastPlayer') if isinstance(db.get('lastPlayer'), dict) else None
        if not cand:
            snaps = db.get('playerSnapshot') if isinstance(db.get('playerSnapshot'), dict) else {}
            best = None
            best_ts = -1
            for _, item in snaps.items():
                if isinstance(item, dict):
                    ts = int(item.get('updatedAt') or 0)
                    if ts >= best_ts:
                        best_ts = ts
                        best = item
            cand = best
        if not isinstance(cand, dict):
            return None

        wow_cls = str(cand.get('classFile') or '').upper()
        cls_id = wow_to_cls.get(wow_cls)
        if not cls_id:
            return None
        lv = max(1, min(90, int(cand.get('level') or 1)))
        wow_spec = int(cand.get('specID') or 0)
        spec_name = str(cand.get('specName') or '').strip()
        spec_id = _resolve_spec_id(cls_id, spec_name, wow_spec)
        return {
            'player_name': str(cand.get('playerName') or '').strip(),
            'realm': str(cand.get('realm') or '').strip(),
            'class_id': cls_id,
            'spec_id': spec_id,
            'spec_name': spec_name,
            'wow_spec_id': wow_spec,
            'level': lv,
            'updated_at': int(cand.get('updatedAt') or 0),
        }
    except Exception:
        return None


def resolve_best_character_snapshot(vision=None, identity_cfg=None, saved_vars_path=None) -> dict | None:
    """合併「即時螢幕身分色塊（免 /reload）」與「SavedVariables 存檔」，優先採用即時最新資料。"""
    live_snap = None
    try:
        import identity_guard
        cfg = identity_guard.validate(identity_cfg or identity_strip_config_cached(saved_vars_path))
        if vision is not None:
            raw = identity_guard.decode_cells(identity_guard.read_cells(vision, cfg))
        else:
            from vision import GameVision
            v = GameVision()
            try:
                raw = identity_guard.decode_cells(identity_guard.read_cells(v, cfg))
            finally:
                if hasattr(v, 'close'):
                    v.close()
        if isinstance(raw, dict) and raw.get('class') and raw.get('name'):
            live_snap = {
                'source': 'live_strip',
                'player_name': str(raw.get('name') or '').strip(),
                'class_id': str(raw['class']),
                'spec_id': (raw.get('spec') or None) if not raw.get('starter_spec') else None,
                'spec_name': '',
                'level': max(1, min(90, int(raw.get('level') or 1))),
                'hero': str(raw.get('hero') or ''),
            }
    except Exception:
        live_snap = None

    if live_snap is not None:
        return live_snap

    disk_snap = load_latest_character_snapshot(saved_vars_path=saved_vars_path)
    if isinstance(disk_snap, dict):
        disk_snap['source'] = 'saved_vars'
    return disk_snap


def load_player_snapshot(class_id: str, saved_vars_path=None) -> dict | None:
    """靜默讀取目前職業的遊戲真實法術書與天賦快照；尚未匯出時回傳 None。"""
    try:
        data = load_eab_sync(class_id, saved_vars_path=saved_vars_path)
        return data.get('player_snapshot')
    except Exception:
        return None


_STRIP_CACHE = {}   # path → (mtime, 設定)，SavedVariables 沒變就不重新解析


def identity_strip_config_cached(saved_vars_path=None) -> dict:
    """同 identity_strip_config，但只在 SavedVariables 檔案更新（/reload 後）才重新讀取。"""
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        mtime = path.stat().st_mtime if path is not None and path.is_file() else None
    except OSError:
        return {}
    if mtime is None:
        return {}
    hit = _STRIP_CACHE.get(str(path))
    if hit and hit[0] == mtime:
        return dict(hit[1])
    cfg = identity_strip_config(path)
    _STRIP_CACHE[str(path)] = (mtime, cfg)
    return dict(cfg)


def identity_strip_config(saved_vars_path=None) -> dict:
    """讀插件 /eab「身分／拾取」分頁存的色塊位置；讀不到回傳 {}（使用預設 412, 166）。

    回傳格式可直接給 identity_guard.validate（只含 enabled/x/y）。
    """
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        if path is None or not path.is_file():
            return {}
        db = parse_saved_variables_lua(path.read_text(encoding='utf-8', errors='replace'))
    except (OSError, ValueError):
        return {}
    raw = db.get('identityStrip') if isinstance(db, dict) else None
    if not isinstance(raw, dict):
        return {}
    out = {}
    if isinstance(raw.get('enabled'), bool):
        out['enabled'] = raw['enabled']
    for key in ('x', 'y'):
        try:
            out[key] = int(round(float(raw.get(key))))
        except (TypeError, ValueError):
            pass
    return out


# 插件第一頁色塊的固定顏色（ESP32AssistBlocks.lua DEFAULT_BLOCKS 的 r/g/b × 255）；改邏輯不會改顏色
BLOCK_COLORS = {
    'combat': (255, 0, 0), 'mark': (0, 255, 0), 'target': (255, 255, 255), 'proc1': (255, 255, 0),
    'interrupt': (255, 128, 0), 'proc2': (0, 255, 255), 'boss': (255, 0, 255), 'cd1': (0, 128, 255),
    'lowhp': (255, 0, 128), 'resource': (128, 255, 0), 'execute': (255, 64, 64), 'selfbuff': (255, 199, 0),
    'snare': (0, 0, 255),
}


# 插件 DEFAULT_BLOCKS 的預設座標（存檔裡沒有該色塊時使用）
BLOCK_DEFAULT_POS = {
    'combat': (24, 166), 'mark': (52, 166), 'target': (80, 166), 'proc1': (108, 166), 'interrupt': (136, 166),
    'proc2': (164, 166), 'boss': (192, 166), 'cd1': (220, 166), 'lowhp': (248, 166), 'resource': (276, 166),
    'execute': (304, 166), 'selfbuff': (332, 166), 'snare': (360, 166),
}
# Python 指定給自動群怪用的色塊名稱標記（插件 customName），之後關閉功能時才認得出是哪一格
PYTHON_AOE_BLOCK_NAME = 'Python 自動群怪'
# 可借用的色塊順序：防逃跑（純藍，舊說明就建議用這格）優先；Python 自己會讀的 combat／target／mark／
# boss／lowhp／interrupt／heartbeat 一律不借
AOE_BLOCK_CANDIDATES = ('snare', 'cd1', 'proc2', 'selfbuff', 'resource', 'execute')


def _class_blocks(class_id: str, saved_vars_path=None):
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        if path is None or not path.is_file():
            return None
        db = parse_saved_variables_lua(path.read_text(encoding='utf-8', errors='replace'))
    except (OSError, ValueError):
        return None
    wow_class = CLASS_ID_TO_WOW.get(str(class_id or '').lower())
    classes = db.get('classes') if isinstance(db, dict) else None
    cls = classes.get(wow_class) if isinstance(classes, dict) and wow_class else None
    blocks = cls.get('blocks') if isinstance(cls, dict) else None
    return blocks if isinstance(blocks, dict) else None


def choose_enemy_count_block(class_id: str, saved_vars_path=None) -> dict:
    """自動群怪要用哪一格色塊（不用進遊戲設定）。

    順序：已經設成「附近敵人數」的色塊 → 之前 Python 指定過的色塊 → 第一個沒啟用、也沒改過判斷邏輯的候選色塊。
    回傳 {'block', 'x', 'y', 'r', 'g', 'b', 'param', 'configured'}；configured=True 代表插件存檔裡已經設好。
    """
    found = logic_block(class_id, 'enemy_count', saved_vars_path)
    if found:
        return {**found, 'configured': True}
    blocks = _class_blocks(class_id, saved_vars_path) or {}

    def pos(key):
        b = blocks.get(key) if isinstance(blocks.get(key), dict) else {}
        try:
            return int(round(float(b['x']))), int(round(float(b['y'])))
        except (KeyError, TypeError, ValueError):
            return BLOCK_DEFAULT_POS[key]

    chosen = None
    for key in AOE_BLOCK_CANDIDATES:
        b = blocks.get(key)
        if isinstance(b, dict) and b.get('customName') == PYTHON_AOE_BLOCK_NAME:
            chosen = key
            break
    if chosen is None:
        for key in AOE_BLOCK_CANDIDATES:
            b = blocks.get(key)
            if not isinstance(b, dict):
                chosen = key
                break
            if not b.get('enabled') and b.get('logicKey') in (None, '', key) and not b.get('customName'):
                chosen = key
                break
    if chosen is None:
        chosen = AOE_BLOCK_CANDIDATES[0]
    x, y = pos(chosen)
    r, g, bb = BLOCK_COLORS[chosen]
    return {'block': chosen, 'x': x, 'y': y, 'r': r, 'g': g, 'b': bb, 'param': None, 'configured': False}


def python_aoe_block(class_id: str, saved_vars_path=None) -> str | None:
    """之前 Python 指定給自動群怪、而且目前還啟用的色塊名稱（關閉自動群怪時用來熄掉它）。"""
    blocks = _class_blocks(class_id, saved_vars_path) or {}
    for key in AOE_BLOCK_CANDIDATES:
        b = blocks.get(key)
        if isinstance(b, dict) and b.get('customName') == PYTHON_AOE_BLOCK_NAME and b.get('enabled'):
            return key
    return None


def logic_block(class_id: str, logic_key: str, saved_vars_path=None) -> dict | None:
    """找出 /eab 第一頁「判斷邏輯」設為 logic_key 而且有啟用的色塊（例如自動群怪的 enemy_count）。

    回傳 {'block', 'x', 'y', 'r', 'g', 'b', 'param'}；找不到回傳 None。
    """
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        if path is None or not path.is_file():
            return None
        db = parse_saved_variables_lua(path.read_text(encoding='utf-8', errors='replace'))
    except (OSError, ValueError):
        return None
    wow_class = CLASS_ID_TO_WOW.get(str(class_id or '').lower())
    classes = db.get('classes') if isinstance(db, dict) else None
    cls = classes.get(wow_class) if isinstance(classes, dict) and wow_class else None
    blocks = cls.get('blocks') if isinstance(cls, dict) else None
    if not isinstance(blocks, dict):
        return None
    for key in sorted(blocks):
        b = blocks[key]
        if not (isinstance(b, dict) and b.get('enabled') and b.get('logicKey') == logic_key and key in BLOCK_COLORS):
            continue
        try:
            x, y = int(round(float(b['x']))), int(round(float(b['y'])))
        except (KeyError, TypeError, ValueError):
            continue
        r, g, bb = BLOCK_COLORS[key]
        try:
            param = int(float(b.get('pct'))) if b.get('pct') is not None else None
        except (TypeError, ValueError):
            param = None
        return {'block': key, 'x': x, 'y': y, 'r': r, 'g': g, 'b': bb, 'param': param}
    return None


def block_position(class_id: str, block_key: str, saved_vars_path=None):
    """讀插件存的某個色塊座標（例如心跳 heartbeat）；回傳 (x, y) 或 None。"""
    try:
        path = Path(saved_vars_path) if saved_vars_path else find_saved_variables()
        if path is None or not path.is_file():
            return None
        db = parse_saved_variables_lua(path.read_text(encoding='utf-8', errors='replace'))
    except (OSError, ValueError):
        return None
    wow_class = CLASS_ID_TO_WOW.get(str(class_id or '').lower())
    classes = db.get('classes') if isinstance(db, dict) else None
    cls = classes.get(wow_class) if isinstance(classes, dict) and wow_class else None
    blocks = cls.get('blocks') if isinstance(cls, dict) else None
    b = blocks.get(block_key) if isinstance(blocks, dict) else None
    if not isinstance(b, dict):
        return None
    try:
        return int(round(float(b['x']))), int(round(float(b['y'])))
    except (KeyError, TypeError, ValueError):
        return None
