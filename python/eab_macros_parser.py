"""解析 /eab 內建巨集庫（ESP32AssistBlocks_MacrosData.lua）與魔獸自建巨集（macros-cache.txt）。

單一資料源原則：直接讀取專案或魔獸插件資料夾中最新的 ESP32AssistBlocks_MacrosData.lua，
以及魔獸 WTF 帳號／角色目錄下的 macros-cache.txt，讓 Python 視覺化技能條永遠同步最新巨集。
"""
from __future__ import annotations

import re
from pathlib import Path
from typing import Any

import eab_sync

PROJECT_MACROS_LUA = Path(__file__).resolve().parents[1] / 'wow-addon' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks_MacrosData.lua'

CLASS_LABELS_ZH: dict[str, str] = {
    'COMMON': '全職業通用',
    'MAGE': '法師',
    'HUNTER': '獵人',
    'WARRIOR': '戰士',
    'PALADIN': '聖騎士',
    'ROGUE': '盜賊',
    'WARLOCK': '術士',
    'DRUID': '德魯伊',
    'PRIEST': '牧師',
    'SHAMAN': '薩滿',
    'DEATHKNIGHT': '死亡騎士',
    'MONK': '武僧',
    'DEMONHUNTER': '惡魔獵人',
    'EVOKER': '喚能師',
    'WOW_CUSTOM': '遊戲自建巨集 (/m)',
}

_LUA_TOKEN_RE = re.compile(
    r'\s*(?:--[^\n]*|(\{|\}|\[|\]|=|,)|("(?:\\.|[^"\\])*")|(true|false|nil)|(-?\d+(?:\.\d+)?)|([A-Za-z_][A-Za-z0-9_]*))'
)

_VER_LINE_RE = re.compile(r'^VER\s+\d+\s+\S+\s+"([^"]*)"\s+"([^"]*)"\s*$')


def _unescape_lua_string(raw_quoted: str) -> str:
    """還原 Lua 雙引號字串中的跳脫字元（保留多行巨集的 \\n）。"""
    inner = raw_quoted[1:-1]
    out: list[str] = []
    i = 0
    n = len(inner)
    while i < n:
        ch = inner[i]
        if ch == '\\' and i + 1 < n:
            nxt = inner[i + 1]
            if nxt == 'n':
                out.append('\n')
            elif nxt == 'r':
                out.append('\r')
            elif nxt == 't':
                out.append('\t')
            elif nxt in ('"', "'", '\\'):
                out.append(nxt)
            else:
                out.append(nxt)
            i += 2
        else:
            out.append(ch)
            i += 1
    return ''.join(out)


def _tokenize_lua(text: str) -> list[tuple[str, Any]]:
    pos = 0
    n = len(text)
    tokens: list[tuple[str, Any]] = []
    while pos < n:
        m = _LUA_TOKEN_RE.match(text, pos)
        if not m:
            pos += 1
            continue
        pos = m.end()
        punct, qstr, kw, num, ident = m.groups()
        if punct:
            tokens.append(('P', punct))
        elif qstr is not None:
            tokens.append(('S', _unescape_lua_string(qstr)))
        elif kw is not None:
            tokens.append(('K', kw))
        elif num is not None:
            tokens.append(('N', float(num) if '.' in num else int(num)))
        elif ident is not None:
            tokens.append(('I', ident))
    return tokens


def parse_builtin_macros_lua(text: str) -> dict[str, list[dict[str, Any]]]:
    """解析 ESP32AssistBlocks_MacrosData.lua 的 NS.BUILTIN_MACROS，回傳 {WOW_CLASS: [macro_dict, ...]}。"""
    anchor = text.find('NS.BUILTIN_MACROS')
    if anchor < 0:
        raise ValueError('ESP32AssistBlocks_MacrosData.lua 中找不到 NS.BUILTIN_MACROS')
    brace = text.find('{', anchor)
    if brace < 0:
        raise ValueError('NS.BUILTIN_MACROS 表格格式不完整')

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
            return True if val == 'true' else (False if val == 'false' else None)
        return val

    def parse_table():
        consume()  # '{'
        out: dict[Any, Any] = {}
        arr: list[Any] = []
        is_array = True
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
                is_array = False
                consume()
                k = parse_val()
                if peek() == ('P', ']'):
                    consume()
                if peek() == ('P', '='):
                    consume()
                out[k] = parse_val()
            elif tok[0] == 'I' and cursor[0] + 1 < len(tokens) and tokens[cursor[0] + 1] == ('P', '='):
                is_array = False
                k = consume()[1]
                consume()  # '='
                out[k] = parse_val()
            else:
                v = parse_val()
                arr.append(v)
                out[len(arr)] = v
        return arr if (is_array and arr) else out

    raw = parse_table()
    if not isinstance(raw, dict):
        raise ValueError('NS.BUILTIN_MACROS 解析結果不是有效的資料表')

    result: dict[str, list[dict[str, Any]]] = {}
    for cls_key, entries in raw.items():
        if not isinstance(cls_key, str):
            continue
        items = entries if isinstance(entries, list) else (list(entries.values()) if isinstance(entries, dict) else [])
        cleaned: list[dict[str, Any]] = []
        for entry in items:
            if not isinstance(entry, dict):
                continue
            name = str(entry.get('name') or '').strip()
            body = str(entry.get('body') or '').strip()
            if not name or not body:
                continue
            cleaned.append({
                'name': name,
                'title': str(entry.get('title') or name).strip(),
                'desc': str(entry.get('desc') or '').strip(),
                'body': body,
                'spell_id': int(entry['spellId']) if isinstance(entry.get('spellId'), (int, float)) else None,
                'icon': str(entry.get('icon') or 'INV_MISC_QUESTIONMARK'),
                'category': cls_key,
                'source': 'eab_builtin',
            })
        if cleaned:
            result[cls_key] = cleaned
    return result


def locate_latest_macros_lua() -> Path | None:
    """挑選專案或魔獸 AddOns 目錄中較新的一份 ESP32AssistBlocks_MacrosData.lua。"""
    candidates: list[Path] = []
    if PROJECT_MACROS_LUA.is_file():
        candidates.append(PROJECT_MACROS_LUA)
    sv = eab_sync.find_saved_variables()
    if sv is not None:
        addon_macros = Path(sv).parents[4] / 'Interface' / 'AddOns' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks_MacrosData.lua'
        if addon_macros.is_file():
            candidates.append(addon_macros)
    if not candidates:
        return None
    candidates.sort(key=lambda p: p.stat().st_mtime, reverse=True)
    return candidates[0]


def parse_wow_macros_cache(text: str, scope_label: str = '帳號共用') -> list[dict[str, Any]]:
    """解析魔獸 macros-cache.txt（VER 3 ... END 格式）。"""
    out: list[dict[str, Any]] = []
    cur_name: str | None = None
    cur_icon: str = 'INV_MISC_QUESTIONMARK'
    body_lines: list[str] = []

    for line in text.splitlines():
        if cur_name is None:
            m = _VER_LINE_RE.match(line.strip())
            if m:
                cur_name = m.group(1).strip()
                cur_icon = m.group(2).strip() or 'INV_MISC_QUESTIONMARK'
                body_lines = []
        else:
            if line.strip() == 'END':
                body = '\n'.join(body_lines).strip()
                if cur_name and body:
                    out.append({
                        'name': cur_name,
                        'title': f'{cur_name}（{scope_label}）',
                        'desc': f'來自遊戲內 /m 巨集（{scope_label}）',
                        'body': body,
                        'spell_id': None,
                        'icon': cur_icon,
                        'category': 'WOW_CUSTOM',
                        'source': 'wow_cache',
                    })
                cur_name = None
                body_lines = []
            else:
                body_lines.append(line)
    return out


def load_wow_custom_macros() -> list[dict[str, Any]]:
    """從魔獸 WTF 帳號與角色目錄讀取玩家於遊戲內自建的 macros-cache.txt。"""
    sv = eab_sync.find_saved_variables()
    if sv is None:
        return []
    account_dir = Path(sv).parents[1]  # ...\WTF\Account\<ACCOUNT>
    if not account_dir.is_dir():
        return []

    found: list[dict[str, Any]] = []
    seen: set[tuple[str, str]] = set()
    for p in sorted(account_dir.rglob('macros-cache.txt')):
        try:
            rel = p.relative_to(account_dir)
            scope = '帳號共用' if len(rel.parts) == 1 else f'角色:{rel.parts[-2]}'
            text = p.read_text(encoding='utf-8', errors='replace')
            for item in parse_wow_macros_cache(text, scope_label=scope):
                sig = (item['name'], item['body'])
                if sig not in seen:
                    seen.add(sig)
                    found.append(item)
        except OSError:
            continue
    return found


def load_all_macros(class_id: str | None = None) -> dict[str, Any]:
    """一次載入 /eab 內建巨集（自動抓最新版）與遊戲自建 /m 巨集。"""
    lua_path = locate_latest_macros_lua()
    by_class: dict[str, list[dict[str, Any]]] = {}
    error: str | None = None
    if lua_path is not None:
        try:
            by_class = parse_builtin_macros_lua(lua_path.read_text(encoding='utf-8', errors='replace'))
        except Exception as exc:
            error = f'解析 {lua_path.name} 失敗：{exc}'
    else:
        error = '找不到 ESP32AssistBlocks_MacrosData.lua'

    custom = load_wow_custom_macros()
    if custom:
        by_class['WOW_CUSTOM'] = custom

    wow_cls = eab_sync.CLASS_ID_TO_WOW.get(str(class_id or '').lower(), str(class_id or '').upper())
    total_builtin = sum(len(v) for k, v in by_class.items() if k != 'WOW_CUSTOM')
    return {
        'by_class': by_class,
        'wow_class': wow_cls,
        'lua_path': lua_path,
        'total_builtin': total_builtin,
        'total_custom': len(custom),
        'error': error,
    }
