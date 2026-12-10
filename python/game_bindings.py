"""Python 送鍵需要遊戲端配合的按鍵綁定（換目標巨集、補師協助打怪巨集、小隊選人鍵）。

同步到遊戲時寫進 ESP32AssistBlocks_Pending.lua 的 bindings 清單，由插件用 override binding
（只在插件載入期間有效、不改玩家存檔裡的按鍵設定）綁上，並自動建立／更新需要的角色巨集。
只依目前 Profile 已啟用的功能產生，沒用到的功能不會綁任何鍵。
"""
from __future__ import annotations

from typing import Any

import hid_keys
from skill_model import ALL_SKILL_KEYS

# 巨集名稱與內容和 /eab 內建巨集庫（全職業通用）相同：從巨集庫自己拖出來的和自動綁定的是同一個巨集。
# 與 aoe_mode.SAFE_TARGET_MACRO_TEXT 相同：只在戰鬥中、沒有目標／目標死亡／選到友方時換怪
SAFE_TARGET_MACRO_NAME = '戰鬥換怪'
SAFE_TARGET_MACRO = '/targetenemy [combat,noexists][combat,dead][combat,help]'

# 補師補完血、隊伍健康時切回打怪：先協助專注（建議把專注設在坦克），沒有專注就選最近的敵人。
# Python 只在「戰鬥中且沒有敵對目標」時才按這顆鍵，所以第二行不會在脫戰時誤開怪。
ASSIST_MACRO_NAME = '補師打怪'
ASSIST_MACRO = '/assist [@focus,help,nodead]\n/targetenemy [combat,noharm][combat,dead]'

# 魔獸預設 F1~F5 的按鍵指令（選自己、隊友 1~4），對應小隊框架由上到下 5 格
PARTY_TARGET_COMMANDS = ('TARGETSELF', 'TARGETPARTYMEMBER1', 'TARGETPARTYMEMBER2',
                         'TARGETPARTYMEMBER3', 'TARGETPARTYMEMBER4')

_NAMED_TO_WOW = {
    'tab': 'TAB', 'enter': 'ENTER', 'return': 'ENTER', 'space': 'SPACE',
    'backspace': 'BACKSPACE', 'bs': 'BACKSPACE', 'delete': 'DELETE', 'del': 'DELETE',
    'insert': 'INSERT', 'ins': 'INSERT', 'home': 'HOME', 'end': 'END',
    'pageup': 'PAGEUP', 'pgup': 'PAGEUP', 'pagedown': 'PAGEDOWN', 'pgdn': 'PAGEDOWN',
    'up': 'UP', 'down': 'DOWN', 'left': 'LEFT', 'right': 'RIGHT',
}
# 不綁這些鍵：Esc 是遊戲選單，Enter／Space／方向鍵是聊天與移動
_NEVER_BIND = {'ESCAPE', 'ENTER', 'SPACE', 'UP', 'DOWN', 'LEFT', 'RIGHT'}


def to_wow_binding_key(spec: Any) -> str | None:
    """把 ESP32 按鍵規格（f11、ctrl+4、s1）轉成魔獸綁定字串（F11、CTRL-4、SHIFT-1）。

    只轉 F 鍵、英文字母、數字與常用具名鍵；符號鍵與不能綁的鍵回傳 None（不綁，留給玩家自己設定）。
    """
    if not hid_keys.firmware_accepts(spec):
        return None
    p = ''.join(ch for ch in str(spec) if ch not in (' ', '\t')).lower()
    mods: set[str] = set()
    prefixes = (('ctrl+', 'CTRL'), ('ctl+', 'CTRL'), ('shift+', 'SHIFT'), ('alt+', 'ALT'),
                ('c+', 'CTRL'), ('s+', 'SHIFT'), ('a+', 'ALT'))
    progressed = True
    while progressed:
        progressed = False
        for pre, mod in prefixes:
            if p.startswith(pre):
                mods.add(mod)
                p = p[len(pre):]
                progressed = True
                break
    # 韌體的 ElvUI 簡寫（c8、s1、a2），與 hid_keys／韌體同一套規則
    if not mods and len(p) == 2 and p[0] in 'csa' and not p.startswith('f'):
        mods.add({'c': 'CTRL', 's': 'SHIFT', 'a': 'ALT'}[p[0]])
        p = p[1:]
    if hid_keys._parse_fkey(p):
        base = p.upper()
    elif p in _NAMED_TO_WOW:
        base = _NAMED_TO_WOW[p]
    elif len(p) == 1 and (p.isascii() and p.isalnum()):
        base = p.upper()
    else:
        return None
    if base in _NEVER_BIND:
        return None
    order = [m for m in ('ALT', 'CTRL', 'SHIFT') if m in mods]
    return '-'.join(order + [base])


def _skill_bar_keys() -> set[str]:
    """快捷列 1~0 與第二排 Shift+1~0 已由動作條綁定，絕不覆蓋。"""
    return {k for k in (to_wow_binding_key(v) for v in ALL_SKILL_KEYS.values()) if k}


def required_bindings(profile: dict[str, Any]) -> tuple[list[dict[str, Any]], list[str]]:
    """依目前 Profile（store.active() 的平面檢視）算出需要的遊戲綁定。

    回傳 (bindings, notes)：bindings 每筆含 key（魔獸綁定字串）、label，以及 macroName/macroBody
    或 command 其中一種；notes 是無法自動綁定時要提醒玩家的說明。
    """
    bindings: list[dict[str, Any]] = []
    notes: list[str] = []
    used: dict[str, str] = {}
    bar_keys = _skill_bar_keys()

    def add(raw_key: str, label: str, **action: str) -> None:
        wow_key = to_wow_binding_key(raw_key)
        if wow_key is None:
            notes.append(f'{label}的按鍵「{raw_key}」無法自動綁定，請在遊戲按鍵設定手動綁定。')
            return
        if wow_key in bar_keys:
            notes.append(f'{label}的按鍵「{raw_key}」和快捷列技能鍵相同，不自動綁定，請在 Python 改成其他鍵（例如 F11、F12）。')
            return
        if wow_key in used:
            notes.append(f'{label}的按鍵「{raw_key}」已用於{used[wow_key]}，不重複綁定。')
            return
        used[wow_key] = label
        bindings.append({'key': wow_key, 'label': label, **action})

    aoe = profile.get('aoe_mode') or {}
    if aoe.get('enabled') and aoe.get('auto_tab', True):
        tab_key = str(aoe.get('tab_key') or '')
        if tab_key.lower() == 'tab':
            pass  # 原生 Tab 換目標，不需要巨集
        elif tab_key:
            add(tab_key, 'AoE 戰鬥換目標', macroName=SAFE_TARGET_MACRO_NAME, macroBody=SAFE_TARGET_MACRO)

    party = profile.get('party_healer') or {}
    if party.get('enabled'):
        for raw_key, command, who in zip(party.get('target_keys') or (), PARTY_TARGET_COMMANDS,
                                         ('自己', '隊友 1', '隊友 2', '隊友 3', '隊友 4')):
            add(str(raw_key), f'小隊補血選{who}', command=command)
        assist = str(party.get('assist_key') or '')
        if assist:
            add(assist, '補師協助打怪', macroName=ASSIST_MACRO_NAME, macroBody=ASSIST_MACRO)
        else:
            notes.append('補師「補完血自動回去打怪」未設定協助目標鍵；在 AoE 與小隊補血頁填入（建議 f12）後再同步，就會自動建立巨集並綁定。')
    return bindings, notes


def describe_bindings(res: dict) -> str:
    """同步結果（插件自動更新＋遊戲按鍵綁定），整理成一行給日誌／狀態列顯示（沒有就回傳空字串）。"""
    parts = [f"{b['key']}＝{b['label']}" for b in (res.get('bindings') or [])]
    text = describe_addon_sync(res.get('addon_sync'))
    for note in res.get('block_notes') or []:
        text += ('；' if text else '') + note
    if parts:
        text += ('；' if text else '') + '遊戲自動綁定：' + '、'.join(parts) + '。'
    notes = res.get('binding_notes') or []
    if notes:
        text += ('；' if text else '') + '；'.join(notes)
    return text


def describe_addon_sync(sync: dict | None) -> str:
    """同步時自動更新插件的結果，整理成一行（沒有更新就回傳空字串）。"""
    if not sync:
        return ''
    if sync.get('error'):
        return str(sync['error'])
    names = sync.get('updated') or []
    if not names:
        return ''
    text = f"已自動更新遊戲插件 {len(names)} 個檔案（{'、'.join(names)}）"
    if sync.get('needs_restart'):
        text += '；有新檔案或 .toc 變更，請完全關閉魔獸再開一次（/reload 不會載入）'
    return text + '。'


def required_blocks(profile: dict[str, Any], class_id: str, saved_vars_path=None) -> tuple[list[dict[str, Any]], list[str]]:
    """Python 要插件幫忙設定的 /eab 色塊（目前只有自動群怪的「附近敵人數」）。

    開啟自動群怪：挑一格色塊（eab_sync.choose_enemy_count_block）設成附近敵人數＋隻數並啟用；
    關閉時，把之前 Python 指定的那格熄掉。回傳 (blocks, notes)。
    """
    import eab_sync
    blocks: list[dict[str, Any]] = []
    notes: list[str] = []
    aoe = profile.get('aoe_mode') or {}
    if aoe.get('enabled') and aoe.get('auto_detect'):
        blk = eab_sync.choose_enemy_count_block(class_id, saved_vars_path)
        n = int(aoe.get('auto_min_enemies') or 3)
        entry = {'key': blk['block'], 'logicKey': 'enemy_count', 'pct': n, 'enabled': True}
        if not blk.get('configured') or blk.get('param') != n:
            entry['customName'] = eab_sync.PYTHON_AOE_BLOCK_NAME
        blocks.append(entry)
        notes.append(f"自動群怪：/eab 色塊「{blk['block']}」({blk['x']}, {blk['y']}) 設為附近交戰敵人 ≥{n} 隻（需開啟敵方名條）")
    else:
        old = eab_sync.python_aoe_block(class_id, saved_vars_path)
        if old:
            blocks.append({'key': old, 'logicKey': 'enemy_count', 'enabled': False})
    return blocks, notes
