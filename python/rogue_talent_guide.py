"""職業天賦頁（WoW 12.1 Midnight）：三區模擬天賦樹、10~90 級漸進流派引導、1~0 配鍵建議與 /eab 連動檢查獨立視窗。

資料放在 data/<職業>_talents.json（13 個職業全部都有）。依主視窗選的職業開啟對應資料；
沒有資料的職業開盜賊示範。檔名沿用 rogue_talent_guide.py 以相容既有呼叫。
"""

import copy
import json
import re
from pathlib import Path
import tkinter as tk
import tkinter.font as tkfont
from tkinter import ttk, messagebox

import eab_sync
import profile_store as store
import reflex_guard
import settings_backup
from skill_model import SKILL_PRIORITY, format_skill_priority


# 各盜賊專精在 AoE 模式下的建議優先順位（將群怪核心鍵提至前段）
ROGUE_AOE_PRIORITIES = {
    'outlaw': ['Skill_4', 'Skill_1', 'Skill_2', 'Skill_3', 'Skill_5', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
    'assassination': ['Skill_1', 'Skill_3', 'Skill_2', 'Skill_4', 'Skill_5', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
    'subtlety': ['Skill_5', 'Skill_3', 'Skill_4', 'Skill_1', 'Skill_2', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
}

# 遊戲 API 的專精 ID（GetSpecializationInfo），用來比對 /eab 快照是不是正在查看的專精
ROGUE_SPEC_IDS = {
    'assassination': 259,
    'outlaw': 260,
    'subtlety': 261,
}
# 10 級前尚未選專精時的「初始專精」ID
STARTER_SPEC_IDS = {1453}


DATA_DIR = Path(__file__).parent / 'data'
DATA_PATH = DATA_DIR / 'rogue_talents.json'

# 盜賊資料檔沒有寫的欄位用這裡的預設；其他職業一律寫在資料檔（spec_ids / starter_spec_ids / aoe_priorities / draft）
ROGUE_DRAFT = {'combat_mode': 'manual_first_hit', 'lowhp_key': '9', 'interrupt_key': '7'}


def class_data_path(class_id: str) -> Path:
    return DATA_DIR / f'{class_id}_talents.json'


def available_classes() -> list[str]:
    return sorted(p.name[:-len('_talents.json')] for p in DATA_DIR.glob('*_talents.json'))


def load_class_data(class_id: str) -> dict:
    """載入指定職業的天賦資料；沒有該職業資料時回傳盜賊示範資料。"""
    path = class_data_path(class_id)
    return load_rogue_data(path if path.is_file() else None)


def spec_ids_of(data: dict) -> dict:
    return data.get('spec_ids') or ROGUE_SPEC_IDS


def starter_ids_of(data: dict) -> set:
    raw = data.get('starter_spec_ids')
    return set(int(x) for x in raw) if raw else STARTER_SPEC_IDS


def class_name_of(data: dict) -> str:
    return data.get('class_name') or '盜賊'

NODE_TYPE_LABELS = {
    'active': '主動技能（方框）',
    'passive': '被動強化（圓角）',
    'choice': '選擇節點（雙框）',
}

BLOCK_FRIENDLY_NAMES = {
    'interrupt': '自動斷法 (#5橘)',
    'lowhp': '自身低血量 (#9粉)',
    'proc1': '核心觸發 1 (#4黃)',
    'target_enrage': '目標激怒狀態（可在 /eab 任一格設為「目標激怒狀態」）',
}

# 介面配色（沿用原本的 GitHub Dark 風格）
BG = '#0d1117'
PANEL = '#161b22'
BORDER = '#30363d'
TEXT = '#e6edf3'
MUTED = '#8b949e'
GOLD = '#fbbf24'
PURPLE = '#c084fc'
BLUE = '#60a5fa'
FONT = 'Microsoft JhengHei UI'

# Tk 在 Windows 上無法穩定顯示彩色 emoji，資料或訊息若含 emoji 一律移除
# U+2605 ★ 與 U+2606 ☆ 在 Tk 可正常顯示，不在移除範圍內
_EMOJI_RE = re.compile('[\U0001F000-\U0001FFFF☀-☄☇-⛿⬀-⯿️‍]')


def strip_emoji(text: str) -> str:
    """移除 Tk 無法穩定顯示的 emoji（保留 ✔ ★ 等一般符號）。"""
    return _EMOJI_RE.sub('', str(text or '')).strip()


def load_rogue_data(path: Path | None = None) -> dict:
    """載入職業天賦樹、英雄天賦與配鍵建議 JSON 資料檔（預設盜賊）。"""
    target = Path(path) if path else DATA_PATH
    if not target.is_file():
        raise FileNotFoundError(f'找不到天賦資料檔：{target}')
    return json.loads(target.read_text(encoding='utf-8'))


def resolve_build_points(
    build: dict,
    level: int,
    hero_unlock_level: int = 71,
) -> tuple[dict[str, int], dict[str, int], dict[str, int]]:
    """依目前選擇等級計算通用樹、英雄天賦樹（Lv.71+）與專精樹各自應點的節點與點數。"""
    lv = int(level)
    cls_pts = {
        p['id']: int(p.get('rank', 1))
        for p in build.get('class_points', [])
        if int(p.get('at_level', 10)) <= lv
    }
    if lv >= int(hero_unlock_level):
        hero_pts = {
            p['id']: int(p.get('rank', 1))
            for p in build.get('hero_points', [])
            if int(p.get('at_level', hero_unlock_level)) <= lv
        }
    else:
        hero_pts = {}
    spec_pts = {
        p['id']: int(p.get('rank', 1))
        for p in build.get('spec_points', [])
        if int(p.get('at_level', 10)) <= lv
    }
    return cls_pts, hero_pts, spec_pts


def resolve_build_hotkeys(spec: dict, build: dict) -> list[dict]:
    """合併專精預設 1~0 快捷鍵與單一流派微調（hotkey_overrides）。"""
    overrides = build.get('hotkey_overrides') or {}
    merged: list[dict] = []
    for hk in spec.get('hotkeys', []):
        item = dict(hk)
        ov = overrides.get(item['key'])
        if isinstance(ov, dict):
            item.update(ov)
        merged.append(item)
    return merged


def is_node_learned_in_snapshot(node: dict, snapshot: dict | None) -> bool:
    """比對遊戲 /eab 同步的 playerSnapshot，判斷玩家是否已學會該天賦／技能。"""
    if not isinstance(snapshot, dict):
        return False
    known_spells = snapshot.get('known_spells') or {}
    known_passives = snapshot.get('known_passives') or {}
    all_names = (snapshot.get('known_spell_names') or set()) | (snapshot.get('known_passive_names') or set())
    for sid in node.get('spell_ids', []):
        if sid in known_spells or sid in known_passives:
            return True
    name = str(node.get('name', ''))
    if name and name in all_names:
        return True
    return False


def describe_snapshot(snapshot: dict | None, spec_id: str, data: dict) -> dict:
    """判斷 /eab 快照能不能拿來標示「已點／待點」。

    快照是遊戲角色「現在」的狀態；天賦頁是依滑桿等級模擬。只有快照的專精和正在查看的專精
    相同時，逐格的已點／待點徽章才有意義；否則（例如 10 級前的初始專精、或角色目前是別的專精）
    一律隱藏徽章並給出提醒，避免看起來像程式壞掉。

    回傳 {'usable': bool, 'label': 顯示用短字串, 'warning': 提醒文字或 None, 'level': int | None}
    """
    if not isinstance(snapshot, dict):
        return {'usable': False, 'label': '遊戲快照：未讀取', 'warning': None, 'level': None}

    try:
        snap_level = int(snapshot.get('level') or 0) or None
    except (TypeError, ValueError):
        snap_level = None
    try:
        snap_spec = int(snapshot.get('spec_id') or 0)
    except (TypeError, ValueError):
        snap_spec = 0
    snap_spec_name = str(snapshot.get('spec_name') or '').strip()
    lv_txt = f'Lv.{snap_level}' if snap_level else 'Lv.?'
    viewing = data.get('specs', {}).get(spec_id, {}).get('short_name') or data.get('specs', {}).get(spec_id, {}).get('name', spec_id)

    if snap_spec in starter_ids_of(data):
        return {
            'usable': False,
            'label': f'遊戲快照：{lv_txt}・初始專精',
            'warning': f'遊戲角色目前 {lv_txt}，還沒選專精（10 級前的初始專精），所以天賦格先不顯示「已點／待點」。選好專精後 /reload 再重新讀取。',
            'level': snap_level,
        }

    want = spec_ids_of(data).get(spec_id)
    if want and snap_spec and snap_spec != want:
        shown = snap_spec_name or f'專精 ID {snap_spec}'
        return {
            'usable': False,
            'label': f'遊戲快照：{lv_txt}・{shown}',
            'warning': f'遊戲角色目前是「{shown}」，和正在查看的「{viewing}」不同，天賦格先不顯示「已點／待點」。在遊戲切換專精後 /reload 再重新讀取。',
            'level': snap_level,
        }

    shown = snap_spec_name or viewing
    return {'usable': True, 'label': f'遊戲快照：{lv_txt}・{shown}', 'warning': None, 'level': snap_level}


def evaluate_eab_checks(
    data: dict,
    spec_id: str,
    build_id: str,
    level: int,
    eab_state: dict | None,
) -> list[tuple[str, str]]:
    """產生 /eab 連動白話檢查清單，回傳 [(severity, message), ...]。"""
    checks: list[tuple[str, str]] = []
    spec = data['specs'][spec_id]
    build = spec['builds'][build_id]
    hero_unlock = int(data.get('hero_unlock_level', 71))
    cls_pts, hero_pts, spec_pts = resolve_build_points(build, level, hero_unlock)
    recommended_ids = set(cls_pts) | set(hero_pts) | set(spec_pts)

    all_nodes = {n['id']: n for n in data['class_tree']['nodes']}
    all_nodes.update({n['id']: n for n in spec['nodes']})
    hero_id = build.get('hero_tree')
    if hero_id and hero_id in data.get('hero_trees', {}):
        all_nodes.update({n['id']: n for n in data['hero_trees'][hero_id]['nodes']})

    if not isinstance(eab_state, dict):
        checks.append((
            'warn',
            f'尚未讀取到{class_name_of(data)}的 /eab 存檔（SavedVariables/ESP32AssistBlocks.lua）。請在遊戲內輸入 /reload 後按「重新讀取 /eab 狀態」。',
        ))
        return checks

    raw_snap = eab_state.get('player_snapshot')
    snap_info = describe_snapshot(raw_snap, spec_id, data)
    # 專精不符或仍是初始專精時，不拿快照判斷天賦有沒有點，避免誤報
    snap = raw_snap if snap_info['usable'] else None
    if snap_info['warning']:
        checks.append(('warn', snap_info['warning']))

    ab = eab_state.get('action_bar') or {}
    slot_rules = eab_state.get('slot_rules') or {}
    blocks = eab_state.get('blocks') or {}

    if not ab.get('enabled', True):
        checks.append(('error', '目前 /eab 第三頁「啟用快捷欄 1~0 綠燈條」為關閉狀態，請先開啟並 /reload。'))

    checked_blocks: set[str] = set()
    for hk in resolve_build_hotkeys(spec, build):
        key = hk['key']
        skill = hk['skill']
        unlock_lv = int(hk.get('unlock_level', 1))
        req_tid = hk.get('required_talent')
        slot_num = 10 if key == '0' else int(key)

        # 4. 天賦前置與等級防呆
        if level < unlock_lv:
            checks.append(('info', f'[未解鎖] 鍵 {key}「{skill}」要到 Lv.{unlock_lv} 才解鎖，目前 Lv.{level} 建議先保持停用。'))
            continue

        if req_tid and req_tid not in recommended_ids:
            tname = all_nodes.get(req_tid, {}).get('name', req_tid)
            checks.append(('info', f'[前置天賦] 鍵 {key}「{skill}」需要的天賦「{tname}」在 Lv.{level} 的流派中還沒點出，請先停用此鍵或升級後再啟用。'))
            continue

        if req_tid and isinstance(snap, dict):
            node_obj = all_nodes.get(req_tid)
            if node_obj and not is_node_learned_in_snapshot(node_obj, snap):
                checks.append(('warn', f'[天賦前置] 建議使用鍵 {key}「{skill}」，但遊戲快照還沒偵測到天賦「{node_obj["name"]}」，請在遊戲中補點後 /reload，或先停用鍵 {key}。'))

        # 1. 快捷欄 1~0 格數檢查
        rule = slot_rules.get(slot_num) or slot_rules.get(str(slot_num))
        if isinstance(rule, dict) and rule.get('enabled') is False:
            checks.append(('error', f'[快捷欄] 建議將「{skill}」放在遊戲快捷鍵 {key}，但 /eab 第三頁第 {slot_num} 格目前停用，請開啟後 /reload。'))

        # 2. 防連發與觸發高亮檢查
        want_dot = hk.get('dot_lock_sec')
        if want_dot:
            cur_dot = rule.get('dotLockSec', -1) if isinstance(rule, dict) else -1
            if not isinstance(cur_dot, (int, float)) or cur_dot <= 0:
                checks.append(('warn', f'[防連發] 鍵 {key}「{skill}」屬維持型／DoT 技能，建議在 /eab 第三頁點【鍵 {key}】把防連發鎖定設為 {want_dot} 秒，避免連打浪費能量。'))

        if hk.get('proc_highlight'):
            checks.append(('info', f'[觸發搶按] 鍵 {key}「{skill}」只在觸發／暗舞高亮時搶按，請確認 /eab 對應的高亮觸發條件會正常亮燈。'))

        # 3. 第一頁狀態燈檢查
        req_block = hk.get('required_block')
        if req_block and req_block not in checked_blocks:
            checked_blocks.add(req_block)
            if req_block == 'target_enrage':
                has_enrage = any(
                    isinstance(b, dict) and b.get('enabled') and b.get('logicKey') == 'target_enrage'
                    for b in blocks.values()
                )
                if not has_enrage:
                    checks.append(('warn', f'[狀態燈] 鍵 {key}「{skill}」用來驅散激怒，但 /eab 第一頁還沒有任何色塊設為「目標激怒狀態」，請點任一格（如 #13）設定並啟用。'))
            else:
                bcfg = blocks.get(req_block)
                if not (isinstance(bcfg, dict) and bcfg.get('enabled')):
                    bname = BLOCK_FRIENDLY_NAMES.get(req_block, req_block)
                    checks.append(('warn', f'[狀態燈] 鍵 {key}「{skill}」建議搭配 /eab 第一頁的「{bname}」，目前該色塊未啟用。'))

    # 英雄天賦同步檢查（Lv.71+）
    if level >= hero_unlock and hero_id and hero_id in data.get('hero_trees', {}) and isinstance(snap, dict):
        htree = data['hero_trees'][hero_id]
        keystone = htree['nodes'][0] if htree.get('nodes') else None
        if keystone and keystone['id'] in hero_pts and not is_node_learned_in_snapshot(keystone, snap):
            checks.append((
                'warn',
                f'[英雄天賦] Lv.{level} 已解鎖【{htree["name"]}】，但遊戲快照還沒偵測到起點天賦「{keystone["name"]}」，請在遊戲中的英雄天賦欄選取並點出後 /reload。',
            ))

    if not any(sev in ('error', 'warn') for sev, _ in checks):
        checks.insert(0, ('ok', '✔ 目前 /eab 快捷欄綠燈與第一頁狀態燈設定都和本流派建議一致。'))

    return checks


def _is_utility_hotkey(hk: dict) -> bool:
    """判斷是否為斷法／保命／驅散類輔助鍵（不應在一般輸出循環中被亂按）。"""
    req_block = str(hk.get('required_block') or '')
    if req_block in ('interrupt', 'lowhp', 'target_enrage'):
        return True
    cat = str(hk.get('category') or '')
    return any(tok in cat for tok in ('斷法', '打斷', '保命', '自補', '減傷', '驅散'))


def _derive_hotkey_rule(hk: dict, class_id: str) -> dict | None:
    """從天賦建議的單一鍵位描述自動推導對應的 /eab specRules 色塊規則。"""
    if _is_utility_hotkey(hk):
        return {'enabled': False}
    rule: dict = {}
    dot_sec = hk.get('dot_lock_sec')
    if isinstance(dot_sec, (int, float)) and dot_sec > 0:
        rule['dotLockSec'] = int(dot_sec)
    if hk.get('proc_highlight'):
        rule['requireGlow'] = True
    cat = str(hk.get('category') or '')
    skill = str(hk.get('skill') or '')
    if class_id == 'rogue':
        if '終結' in cat or any(n in skill for n in ('抹殺', '正中眉心', '剔骨', '刺骨', '毒化', '毒傷', '割裂', '黑火藥', '幻影秘技')):
            rule['secMin'] = 4
        if any(n in skill for n in ('暗影打擊', '伏擊')):
            rule['stealthOnly'] = True
    elif class_id == 'priest':
        if '噬靈瘟疫' in skill or '暗言術：瘋' in skill:
            rule['pwrMin'] = 50
    return rule or None


def apply_rogue_draft_to_profile(app, spec_id: str, build_id: str, level: int, data: dict) -> Path:
    """寫入 1~0 流派配鍵到目前 Profile（寫入前自動備份，自動啟用已解鎖輸出鍵，排除斷法／保命鍵）。"""
    if getattr(app, 'is_running', False):
        raise RuntimeError('請先停止視覺監控，再套用建議草稿。')

    config_path = Path(app.app_config_path)
    backup_dir = config_path.parent / 'backups'
    backup_path = settings_backup.create_backup(config_path, backup_dir)

    active = store.active(config_path)
    nodes = copy.deepcopy(active['nodes'])
    spec = data['specs'][spec_id]
    build = spec['builds'][build_id]

    for hk in resolve_build_hotkeys(spec, build):
        node_name = 'Skill_' + hk['key']
        if node_name not in nodes:
            continue
        unlocked = int(level) >= int(hk.get('unlock_level', 1))
        is_util = _is_utility_hotkey(hk)
        # 維持型／流血技能設 1200ms 送出後防連發鎖，一般技能設 220ms 消除畫面刷新空窗期重複連按
        anti_spam_ms = 1200 if hk.get('dot_lock_sec') else 220
        nodes[node_name]['enabled'] = bool(unlocked and not is_util)
        nodes[node_name]['post_dispatch_cooldown_ms'] = anti_spam_ms
        nodes[node_name]['draft_skill_name'] = hk['skill']
        nodes[node_name]['draft_category'] = hk['category']
        nodes[node_name]['draft_resource_hint'] = hk['resource_hint']
        nodes[node_name]['draft_unlocked'] = unlocked
        nodes[node_name]['draft_build'] = f"{spec['name']} / {build['name']} (Lv.{level})"

    aoe_map = data.get('aoe_priorities') or ROGUE_AOE_PRIORITIES
    aoe_cfg = copy.deepcopy(active.get('aoe_mode') or {})
    aoe_cfg['skill_priority'] = list(aoe_map.get(spec_id, SKILL_PRIORITY))
    draft = dict(ROGUE_DRAFT)
    draft.update((data.get('draft') or {}).get(spec_id) or {})
    update = {
        'nodes': nodes,
        'skill_priority': list(SKILL_PRIORITY),
        'aoe_mode': aoe_cfg,
        # 盜賊預設手動第一擊（保護潛行起手不破隱）；其他職業依資料檔
        'combat_mode': draft.get('combat_mode') or 'manual_first_hit',
    }
    if draft.get('lowhp_key') or draft.get('interrupt_key'):
        rg_cfg = reflex_guard.validate(active.get('reflex_guard'))
        if draft.get('lowhp_key'):
            rg_cfg['lowhp_key'] = draft['lowhp_key']
        if draft.get('interrupt_key'):
            rg_cfg['interrupt_key'] = draft['interrupt_key']
        update['reflex_guard'] = rg_cfg
    store.update_active(config_path, update)

    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    if hasattr(app, 'skill_priority_var'):
        app.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))
    if hasattr(app, 'log_msg'):
        app.log_msg(
            f"已備份設定（{backup_path.name}）並聯動套用{class_name_of(data)}【{spec['name']} - {build['name']} Lv.{level}】1~0 配鍵（僅啟用已解鎖輸出鍵，保命／斷法維持停用）。"
        )
    return backup_path


def _lua_str(text) -> str:
    return '"' + str(text).replace('\\', '\\\\').replace('"', '\\"').replace('\n', ' ') + '"'


def _lua_rule_table(rule: dict) -> str:
    parts = []
    for k in sorted(rule.keys()):
        v = rule[k]
        if isinstance(v, bool):
            parts.append(f'{k} = {"true" if v else "false"}')
        elif isinstance(v, (int, float)):
            parts.append(f'{k} = {int(v)}')
        else:
            parts.append(f'{k} = {_lua_str(v)}')
    return '{ ' + ', '.join(parts) + ' }'


def pending_bar_lua(data: dict, spec_id: str, build_id: str, level: int, token: str) -> str:
    """產生 ESP32AssistBlocks_Pending.lua：主快捷列 1~0 技能＋對應 /eab specRules 色塊規則。"""
    spec = data['specs'][spec_id]
    build = spec['builds'][build_id]
    class_id = str(data.get('class_id', 'rogue'))
    wow_class = eab_sync.CLASS_ID_TO_WOW.get(class_id, 'ROGUE')
    title = f"{class_name_of(data)}・{spec.get('short_name', spec_id)}・{build['name']}（Lv.{level}）"
    lines = [
        '-- 由 Python 天賦頁「套用此流派配鍵」自動產生，請勿手動修改。',
        'local _, NS = ...',
        'NS.PendingBarLayout = {',
        f'    token = {_lua_str(token)},',
        f'    class = {_lua_str(wow_class)},',
        f'    specID = {int(spec_ids_of(data).get(spec_id, 0) or 0)},',
        f'    title = {_lua_str(title)},',
        '    slots = {',
    ]
    rules: dict[int, dict] = {}
    for hk in resolve_build_hotkeys(spec, build):
        slot = 10 if hk['key'] == '0' else int(hk['key'])
        # 「聖言術：庇 / 治療禱言」這類二選一只放第一個；括號補充說明不算名稱
        name = re.split(r'\s*[/／]\s*', str(hk['skill']))[0].split('（')[0].strip()
        sid = hk.get('spell_id')
        id_part = f'id = {int(sid)}, ' if sid else ''
        lines.append(f'        [{slot}] = {{ {id_part}name = {_lua_str(name)} }},')
        r = _derive_hotkey_rule(hk, class_id)
        if r:
            rules[slot] = r
    lines.append('    },')
    if rules:
        lines.append('    rules = {')
        for slot in sorted(rules.keys()):
            lines.append(f'        [{slot}] = {_lua_rule_table(rules[slot])},')
        lines.append('    },')
    lines += ['}', '']
    return '\n'.join(lines)


def write_pending_bar_layout(data: dict, spec_id: str, build_id: str, level: int) -> Path:
    """把 1~0 配置寫進遊戲插件資料夾；找不到插件或插件太舊時丟出 RuntimeError（說明原因）。"""
    import time
    sv = eab_sync.find_saved_variables()
    if sv is None:
        raise RuntimeError('找不到魔獸的 SavedVariables，無法定位插件資料夾。')
    addon = Path(sv).parents[4] / 'Interface' / 'AddOns' / 'ESP32AssistBlocks'
    if not (addon / 'ESP32AssistBlocks_BarApply.lua').is_file():
        raise RuntimeError(f'遊戲裡的插件版本太舊（{addon} 沒有快捷列套用功能），請先執行 INSTALL_WOW_ADDON.cmd 更新插件。')
    token = time.strftime('%Y%m%d%H%M%S')
    target = addon / 'ESP32AssistBlocks_Pending.lua'
    target.write_text(pending_bar_lua(data, spec_id, build_id, level, token), encoding='utf-8')
    return target


def short_title(text: str) -> str:
    """「暴徒專精樹（Outlaw Spec Tree）」→「暴徒專精樹」；括號內是英文或補充說明。"""
    clean = strip_emoji(text)
    return clean.split('（')[0].split('(')[0].strip() or clean


def wrap_node_name(name: str, chars_per_line: int, max_lines: int = 2) -> str:
    """把天賦名稱切成最多 max_lines 行（中文逐字斷行）；括號內的補充說明只在解析卡顯示。"""
    base = str(name).split('（')[0].split('(')[0].strip() or str(name)
    per = max(2, int(chars_per_line))
    # 「聖言術：寧」這類名稱放不下時保留冒號後面的關鍵字，縮短前綴（→「聖言：寧」），避免三格都變「聖言術…」
    if '：' in base and len(base) > per * max_lines:
        head, tail = base.split('：', 1)
        room = per * max_lines - len(tail) - 1
        if room >= 1:
            short = head[:room] + '：' + tail
            return '\n'.join(short[i:i + per] for i in range(0, len(short), per))
    lines = [base[i:i + per] for i in range(0, len(base), per)]
    if len(lines) > max_lines:
        lines = lines[:max_lines]
        lines[-1] = lines[-1][:-1] + '…'
    return '\n'.join(lines)


class _WrapLabel(tk.Label):
    """會依目前寬度自動調整 wraplength 的 Label，避免長文字被截斷。"""

    def __init__(self, master, pad: int = 8, **kw):
        kw.setdefault('justify', 'left')
        super().__init__(master, **kw)
        self._pad = pad
        self.bind('<Configure>', self._on_resize)

    def _on_resize(self, event):
        width = max(40, event.width - self._pad)
        # 差距 2px 內不更新，避免換行寬度與元件寬度互相牽動而反覆重排
        if abs(int(self.cget('wraplength') or 0) - width) > 2:
            self.configure(wraplength=width)


class RogueTalentGuideWindow:
    """獨立的職業（Midnight 12.1）三區模擬天賦樹＋10~90 漸進流派＋1~0 配鍵＋/eab 檢查視窗。"""

    def __init__(self, app, class_id: str | None = None):
        self.app = app
        wanted = class_id or getattr(app, 'selected_class', '') or 'rogue'
        self.class_id = wanted if class_data_path(wanted).is_file() else 'rogue'
        self.data = load_class_data(self.class_id)
        self.spec_id = self.data.get('default_spec') or next(iter(self.data['specs']))
        if getattr(app, 'selected_class', '') == self.class_id and getattr(app, 'selected_spec', '') in self.data['specs']:
            self.spec_id = app.selected_spec

        self.build_id = next(iter(self.data['specs'][self.spec_id]['builds']))
        init_lv = int(getattr(app, 'character_level', 10) or 10)
        self.max_level = int(self.data.get('max_level', 90))
        self.hero_unlock_level = int(self.data.get('hero_unlock_level', 71))
        self.level = max(10, min(self.max_level, init_lv))
        self.eab_state = None
        self.selected_node = None
        self._node_hitboxes: list[tuple[tk.Canvas, int, int, int, int, dict, str]] = []
        self._redraw_job = None
        self._name_font = tkfont.Font(family=FONT, size=8, weight='bold')

        self.win = tk.Toplevel(app.root)
        ver = self.data.get('game_version', '12.1 (Midnight)')
        en = self.data.get('class_en_name') or ('Rogue' if self.class_id == 'rogue' else self.class_id.title())
        self.win.title(f'{class_name_of(self.data)}（{en}）{ver} 天賦樹・10~{self.max_level} 級流派教學與 /eab 連動引導')
        sw, sh = self.win.winfo_screenwidth(), self.win.winfo_screenheight()
        width, height = min(1400, sw - 40), min(900, sh - 80)
        self.win.geometry(f'{width}x{height}')
        self.win.minsize(min(960, sw - 40), min(600, sh - 80))
        if sh < 900:
            # 例如 1920x1080 開 150% 縮放時，程式看到的只有 1280x720，直接最大化才放得下三棵樹
            try:
                self.win.state('zoomed')
            except tk.TclError:
                pass
        self.win.configure(bg=BG)
        self.win.protocol('WM_DELETE_WINDOW', self.close)

        self._build_ui()
        self.reload_eab_state(refresh=False)
        self.refresh_all()

    # ------------------------------------------------------------------ 版面
    def _build_ui(self):
        style = ttk.Style(self.win)
        style.configure('Rogue.Vertical.TScrollbar', background=PANEL, troughcolor=BG, bordercolor=BORDER, arrowcolor=MUTED)

        self._build_header()
        # 底部檢查清單先 pack（side=bottom），保證視窗變小時它不會被中間區塊擠出畫面
        self._build_eab_panel()

        body = tk.Frame(self.win, bg=BG)
        body.pack(fill='both', expand=True, padx=8, pady=2)
        body.grid_columnconfigure(0, weight=13, uniform='body')
        body.grid_columnconfigure(1, weight=7, uniform='body')
        body.grid_rowconfigure(0, weight=1)

        self._build_trees(body)
        self._build_right_column(body)

    def _build_header(self):
        # 只用兩列，把垂直空間留給天賦樹（150% 縮放的 1080p 螢幕只有約 670 px 高）
        top = tk.Frame(self.win, bg=PANEL, padx=10, pady=6, highlightbackground=BORDER, highlightthickness=1)
        top.pack(fill='x', padx=8, pady=(8, 4))

        # 第 1 列：專精切換＋流派選單＋重新讀取
        row1 = tk.Frame(top, bg=PANEL)
        row1.pack(fill='x')
        self.spec_btns: dict[str, tk.Button] = {}
        for sid, sdata in self.data['specs'].items():
            label = sdata['name'] + (' ★推薦' if sdata.get('recommended') else '')
            btn = tk.Button(
                row1, text=label, command=lambda s=sid: self.select_spec(s),
                bg='#21262d', fg='#c9d1d9', relief='flat', padx=8, pady=3,
                font=(FONT, 9, 'bold'), cursor='hand2',
            )
            btn.pack(side='left', padx=(0, 4))
            self.spec_btns[sid] = btn
        tk.Button(
            row1, text='重新讀取 /eab 狀態', command=self.reload_eab_state,
            bg='#1f6feb', fg='#ffffff', activebackground='#388bfd', activeforeground='#ffffff',
            relief='flat', padx=10, pady=3, font=(FONT, 9, 'bold'), cursor='hand2',
        ).pack(side='right')
        tk.Label(row1, text='流派：', bg=PANEL, fg='#f0f6fc', font=(FONT, 9, 'bold')).pack(side='left', padx=(8, 0))
        self.build_var = tk.StringVar()
        self.build_combo = ttk.Combobox(row1, textvariable=self.build_var, state='readonly', width=36)
        self.build_combo.pack(side='left', padx=(2, 8), fill='x', expand=True)
        self.build_combo.bind('<<ComboboxSelected>>', lambda _e: self._on_build_selected())

        # 第 2 列：等級快速按鈕＋滑桿＋目前等級＋遊戲快照狀態
        row2 = tk.Frame(top, bg=PANEL)
        row2.pack(fill='x', pady=(6, 0))
        tk.Label(row2, text='模擬等級：', bg=PANEL, fg='#93c5fd', font=(FONT, 9, 'bold')).pack(side='left')
        for lv in self.data.get('level_milestones', [10, 15, 20, 30, 45, 60, 70, 90]):
            txt = f'滿{lv}' if lv >= self.max_level else f'{lv}'
            tk.Button(
                row2, text=txt, command=lambda v=lv: self.set_level(v),
                bg='#1e293b', fg='#e2e8f0', activebackground='#334155', activeforeground='#ffffff',
                relief='flat', padx=6, pady=1, font=(FONT, 8, 'bold'), cursor='hand2',
            ).pack(side='left', padx=1)
        self.level_var = tk.IntVar(value=self.level)
        self.level_scale = tk.Scale(
            row2, from_=10, to=self.max_level, orient='horizontal', variable=self.level_var,
            command=self._on_scale_change, bg=PANEL, fg=GOLD,
            troughcolor=BG, highlightthickness=0, length=130, showvalue=False,
        )
        self.level_scale.pack(side='left', padx=(6, 4))
        self.level_badge = tk.Label(row2, text='', bg='#2a2216', fg=GOLD, padx=6, pady=1, font=(FONT, 9, 'bold'))
        self.level_badge.pack(side='left')
        self.snapshot_lbl = tk.Label(row2, text='', bg='#1c2333', fg=MUTED, padx=6, pady=1, font=(FONT, 9, 'bold'))
        self.snapshot_lbl.pack(side='right')

    def _make_tree_box(self, parent, column, border, title_fg, padx):
        box = tk.Frame(parent, bg=PANEL, highlightbackground=border, highlightthickness=1)
        box.grid(row=0, column=column, sticky='nsew', padx=padx)
        title = _WrapLabel(box, text='', bg=PANEL, fg=title_fg, font=(FONT, 9, 'bold'), pady=5, justify='center')
        title.pack(fill='x')
        canvas = tk.Canvas(box, bg=BG, highlightthickness=0, width=160, height=180)
        canvas.pack(fill='both', expand=True, padx=3, pady=(0, 3))
        canvas.bind('<Button-1>', lambda e, c=canvas: self._on_canvas_click(c, e))
        canvas.bind('<Configure>', lambda _e: self._schedule_tree_redraw())
        return title, canvas

    def _build_trees(self, body):
        left_col = tk.Frame(body, bg=BG)
        left_col.grid(row=0, column=0, sticky='nsew', padx=(0, 8))

        # 解析卡與圖例先從底部 pack，空間不夠時被壓縮的是天賦樹（會依實際大小重畫），而不是文字
        detail_card = tk.Frame(left_col, bg=PANEL, padx=10, pady=7, highlightbackground=BORDER, highlightthickness=1)
        detail_card.pack(side='bottom', fill='x', pady=(2, 0))
        _WrapLabel(
            left_col,
            text='圖例：金框＝這個等級建議點　紫框＝英雄天賦（Lv.71 起）　'
                 '右上綠點 ✔＝遊戲已學會　右上橘點 !＝建議點但遊戲還沒學　點任一格看說明',
            bg=BG, fg='#94a3b8', font=(FONT, 8), anchor='w',
        ).pack(side='bottom', fill='x', pady=(4, 2))

        trees_row = tk.Frame(left_col, bg=BG)
        trees_row.pack(fill='both', expand=True)
        trees_row.grid_columnconfigure(0, weight=10, uniform='trees')
        trees_row.grid_columnconfigure(1, weight=8, uniform='trees')
        trees_row.grid_columnconfigure(2, weight=10, uniform='trees')
        trees_row.grid_rowconfigure(0, weight=1)

        self.class_tree_title_lbl, self.class_canvas = self._make_tree_box(trees_row, 0, BORDER, BLUE, (0, 5))
        self.hero_tree_title_lbl, self.hero_canvas = self._make_tree_box(trees_row, 1, '#4c1d95', PURPLE, 3)
        self.spec_tree_title_lbl, self.spec_canvas = self._make_tree_box(trees_row, 2, BORDER, '#f59e0b', (5, 0))

        self.node_title_lbl = _WrapLabel(
            detail_card, text='點擊上方任一天賦格（通用／英雄／專精），查看中英文名稱與白話解說',
            bg=PANEL, fg=GOLD, font=(FONT, 9, 'bold'), anchor='w',
        )
        self.node_title_lbl.pack(fill='x')
        self.node_desc_lbl = _WrapLabel(
            detail_card, text='這裡會用白話說明這個天賦對打怪與按鍵的實際幫助。',
            bg=PANEL, fg=TEXT, font=(FONT, 9), anchor='w',
        )
        self.node_desc_lbl.pack(fill='x', pady=(2, 1))
        self.node_impact_lbl = _WrapLabel(detail_card, text='', bg=PANEL, fg='#34d399', font=(FONT, 9, 'bold'), anchor='w')
        self.node_impact_lbl.pack(fill='x')

    def _scrolled_text(self, parent, height):
        frame = tk.Frame(parent, bg=BG)
        text = tk.Text(
            frame, height=height, bg=BG, fg=TEXT, font=(FONT, 9), relief='flat',
            wrap='char',  # 中文逐字斷行，避免「71」與「級」被拆到不同行
            state='disabled', padx=4, pady=2,
        )
        bar = ttk.Scrollbar(frame, orient='vertical', command=text.yview, style='Rogue.Vertical.TScrollbar')
        text.configure(yscrollcommand=bar.set)
        bar.pack(side='right', fill='y')
        text.pack(side='left', fill='both', expand=True)
        return frame, text

    def _build_right_column(self, body):
        right_col = tk.Frame(body, bg=PANEL, padx=10, pady=8, highlightbackground=BORDER, highlightthickness=1)
        right_col.grid(row=0, column=1, sticky='nsew')

        # 套用按鈕固定在最底下，視窗再小也不會被擠掉
        tk.Button(
            right_col,
            text='套用此流派配鍵到目前 Profile（先備份，技能保持停用）',
            command=self._on_apply_draft,
            bg='#238636', fg='#ffffff', activebackground='#2ea043', activeforeground='#ffffff',
            relief='flat', padx=10, pady=6, font=(FONT, 9, 'bold'), cursor='hand2',
        ).pack(side='bottom', fill='x', pady=(6, 0))

        guide_card = tk.Frame(right_col, bg=BG, padx=8, pady=6, highlightbackground='#1f6feb', highlightthickness=1)
        guide_card.pack(fill='x', pady=(0, 6))
        self.stage_title_lbl = _WrapLabel(guide_card, text='當前流派與階段攻略', bg=BG, fg=BLUE, font=(FONT, 9, 'bold'), anchor='w')
        self.stage_title_lbl.pack(fill='x')
        guide_frame, self.guide_text = self._scrolled_text(guide_card, height=6)
        guide_frame.pack(fill='x', pady=(3, 0))
        self.guide_text.tag_config('oneliner', foreground=GOLD, font=(FONT, 9, 'bold'))
        self.guide_text.tag_config('heading', foreground='#38bdf8', font=(FONT, 9, 'bold'))
        self.guide_text.tag_config('body', foreground='#cbd5e1')
        self.guide_text.tag_config('source', foreground=MUTED, font=(FONT, 8))

        tk.Label(
            right_col, text='快捷鍵 1~0 建議配置（固定優先 1 > 2 > … > 0）',
            bg=PANEL, fg=GOLD, font=(FONT, 9, 'bold'), anchor='w',
        ).pack(fill='x', pady=(2, 4))

        # 快捷鍵清單放進可捲動區：空間夠就全部顯示，不夠時出現捲軸，不會蓋到按鈕
        list_wrap = tk.Frame(right_col, bg=PANEL)
        list_wrap.pack(fill='both', expand=True)
        self.hotkey_canvas = tk.Canvas(list_wrap, bg=PANEL, highlightthickness=0, height=120)
        hk_bar = ttk.Scrollbar(list_wrap, orient='vertical', command=self.hotkey_canvas.yview, style='Rogue.Vertical.TScrollbar')
        self.hotkey_canvas.configure(yscrollcommand=hk_bar.set)
        self._hotkey_bar = hk_bar
        # 捲軸固定顯示：若「需要時才出現」，捲軸出現→變窄→換行→又不需要→消失… 會無限重排版
        hk_bar.pack(side='right', fill='y')
        self.hotkey_canvas.pack(side='left', fill='both', expand=True)
        self._hotkey_wrap_width = 0
        self.hotkey_frame = tk.Frame(self.hotkey_canvas, bg=PANEL)
        self.hotkey_frame.grid_columnconfigure(0, weight=1)
        self._hotkey_window = self.hotkey_canvas.create_window(0, 0, window=self.hotkey_frame, anchor='nw')
        self.hotkey_frame.bind('<Configure>', lambda _e: self._update_hotkey_scroll())
        self.hotkey_canvas.bind('<Configure>', self._on_hotkey_canvas_resize)
        self.hotkey_canvas.bind('<Enter>', lambda _e: self.hotkey_canvas.bind_all('<MouseWheel>', self._on_hotkey_wheel))
        self.hotkey_canvas.bind('<Leave>', lambda _e: self.hotkey_canvas.unbind_all('<MouseWheel>'))

    def _on_hotkey_canvas_resize(self, event):
        self.hotkey_canvas.itemconfigure(self._hotkey_window, width=event.width)
        if abs(event.width - self._hotkey_wrap_width) > 2:
            self._hotkey_wrap_width = event.width
            self._apply_hotkey_wrap()
        self._update_hotkey_scroll()

    def _apply_hotkey_wrap(self):
        """依清單實際寬度設定每列文字的換行寬度（由外層寬度決定，不會反過來影響寬度）。"""
        width = max(160, self._hotkey_wrap_width)
        for title_lbl, hint_lbl in getattr(self, '_hotkey_labels', []):
            title_lbl.configure(wraplength=int(width * 0.52))
            hint_lbl.configure(wraplength=int(width * 0.30))

    def _update_hotkey_scroll(self):
        self.hotkey_canvas.configure(scrollregion=self.hotkey_canvas.bbox('all'))

    def _on_hotkey_wheel(self, event):
        if self.hotkey_frame.winfo_reqheight() > self.hotkey_canvas.winfo_height():
            self.hotkey_canvas.yview_scroll(int(-event.delta / 120), 'units')

    def _build_eab_panel(self):
        bottom = tk.Frame(self.win, bg=PANEL, padx=8, pady=4, highlightbackground=BORDER, highlightthickness=1)
        bottom.pack(side='bottom', fill='x', padx=8, pady=(2, 8))
        tk.Label(
            bottom, text='/eab（ESP32AssistBlocks）連動檢查清單（可捲動）',
            bg=PANEL, fg='#38bdf8', font=(FONT, 9, 'bold'), anchor='w',
        ).pack(fill='x')
        frame, self.eab_text = self._scrolled_text(bottom, height=3)
        frame.pack(fill='x', pady=(2, 0))
        self.eab_text.tag_config('ok', foreground='#34d399')
        self.eab_text.tag_config('info', foreground='#93c5fd')
        self.eab_text.tag_config('warn', foreground=GOLD)
        self.eab_text.tag_config('error', foreground='#f87171')

    # ------------------------------------------------------------------ 狀態
    def reload_eab_state(self, refresh=True):
        try:
            self.eab_state = eab_sync.load_eab_sync(self.class_id)
        except Exception:
            self.eab_state = None
        if refresh:
            self.refresh_all()

    def select_spec(self, spec_id: str):
        if spec_id not in self.data['specs']:
            return
        self.spec_id = spec_id
        self.build_id = next(iter(self.data['specs'][spec_id]['builds']))
        self.selected_node = None
        # 換專精時清掉上一個專精的天賦說明，避免說明卡顯示別的專精的技能
        self.node_title_lbl.config(text='點擊上方任一天賦格（通用／英雄／專精），查看中英文名稱與白話解說')
        self.node_desc_lbl.config(text='這裡會用白話說明這個天賦對打怪與按鍵的實際幫助。')
        self.node_impact_lbl.config(text='')
        self.refresh_all()

    def _on_build_selected(self):
        chosen_name = self.build_var.get()
        for bid, bdata in self.data['specs'][self.spec_id]['builds'].items():
            if bdata['name'] == chosen_name:
                self.build_id = bid
                break
        self.refresh_all()

    def set_level(self, lv: int):
        self.level = max(10, min(self.max_level, int(lv)))
        self.level_var.set(self.level)
        self.refresh_all()

    def _on_scale_change(self, val):
        lv = int(float(val))
        if lv != self.level:
            self.level = lv
            self.refresh_all()

    def _current(self):
        spec = self.data['specs'][self.spec_id]
        build = spec['builds'][self.build_id]
        hero_tree = self.data.get('hero_trees', {}).get(build.get('hero_tree'))
        return spec, build, hero_tree

    def _snapshot_info(self) -> dict:
        snap = self.eab_state.get('player_snapshot') if isinstance(self.eab_state, dict) else None
        info = describe_snapshot(snap, self.spec_id, self.data)
        info['snapshot'] = snap if info['usable'] else None
        return info

    def refresh_all(self):
        spec, build, hero_tree = self._current()

        for sid, btn in self.spec_btns.items():
            if sid == self.spec_id:
                btn.config(bg='#d97706', fg='#ffffff')
            else:
                btn.config(bg='#21262d', fg='#c9d1d9')

        self.build_combo['values'] = [b['name'] for b in spec['builds'].values()]
        self.build_var.set(build['name'])
        self.level_badge.config(text=f'Lv.{self.level}')

        info = self._snapshot_info()
        self.snapshot_lbl.config(text=info['label'], fg=('#34d399' if info['usable'] else GOLD) if self.eab_state else MUTED)

        # 標題只留中文主名稱（英文括號在空間不足時會被截斷），維持一行
        self.class_tree_title_lbl.config(text=short_title(self.data['class_tree'].get('title') or f'{class_name_of(self.data)}通用職業樹'))
        self.spec_tree_title_lbl.config(text=short_title(spec['tree_title']))
        if hero_tree:
            lock_tag = '' if self.level >= self.hero_unlock_level else f'・Lv.{self.hero_unlock_level}'
            self.hero_tree_title_lbl.config(text=f"英雄：{short_title(hero_tree['name'])}{lock_tag}")
        else:
            self.hero_tree_title_lbl.config(text='英雄天賦')

        self._redraw_trees()
        self._refresh_stage_guide(build, hero_tree)
        self._refresh_hotkeys(spec, build)
        self._refresh_eab_panel()

    # ------------------------------------------------------------------ 天賦樹
    def _schedule_tree_redraw(self):
        """視窗或欄寬改變時延遲重畫，拖曳縮放時不會每個像素都重畫。"""
        if self._redraw_job is not None:
            try:
                self.win.after_cancel(self._redraw_job)
            except Exception:
                pass
        self._redraw_job = self.win.after(60, self._redraw_trees)

    def _redraw_trees(self):
        self._redraw_job = None
        spec, build, hero_tree = self._current()
        cls_pts, hero_pts, spec_pts = resolve_build_points(build, self.level, self.hero_unlock_level)
        snap = self._snapshot_info()['snapshot']
        self._node_hitboxes.clear()
        self._draw_tree(self.class_canvas, self.data['class_tree'], cls_pts, snap, accent=GOLD, locked=False)
        if hero_tree:
            self._draw_tree(self.hero_canvas, hero_tree, hero_pts, snap, accent=PURPLE,
                            locked=(self.level < self.hero_unlock_level))
        else:
            self.hero_canvas.delete('all')
        self._draw_tree(self.spec_canvas, spec, spec_pts, snap, accent=GOLD, locked=False)

    @staticmethod
    def _canvas_size(canvas: tk.Canvas) -> tuple[int, int]:
        """用畫布「實際」大小排版；尚未顯示時才退回預設大小（以前用較大者，會把最右欄畫到框外）。"""
        w, h = int(canvas.winfo_width()), int(canvas.winfo_height())
        if w <= 10 or h <= 10:
            w, h = int(canvas['width']), int(canvas['height'])
        return w, h

    def _draw_tree(
        self,
        canvas: tk.Canvas,
        tree_data: dict,
        rec_points: dict[str, int],
        snapshot: dict | None,
        accent: str = GOLD,
        locked: bool = False,
    ):
        canvas.delete('all')
        cols = max(1, int(tree_data.get('cols', 4)))
        rows = max(1, int(tree_data.get('rows', 5)))
        w, h = self._canvas_size(canvas)
        footer = 30 if locked else 0

        pad_x, pad_y = 6, 10
        cell_w = (w - pad_x * 2) / cols
        cell_h = (h - pad_y * 2 - footer) / rows
        # 格子一律依格線縮放，不設固定下限，避免畫布很小時被推出框外
        box_w = max(12, min(96, int(cell_w * 0.9)))
        box_h = max(12, min(64, int(cell_h * 0.82)))

        # 依格子寬度與字型實際大小決定每行字數（中文 2 行，超過才用…）
        char_px = max(1, self._name_font.measure('字'))
        chars_per_line = max(2, int((box_w - 6) // char_px))
        line_px = self._name_font.metrics('linespace')
        rank_px = 11  # 底部「1/1」那一行
        # 有快照時右上角要放狀態圓點，名稱從圓點下方開始，避免小格子時互相重疊
        top_px = 13 if (snapshot is not None and not locked) else 2
        two_line_ok = box_h >= line_px * 2 + rank_px + top_px

        pos_map: dict[str, tuple[float, float]] = {}
        nodes_by_id: dict[str, dict] = {}
        for n in tree_data.get('nodes', []):
            cx = pad_x + (int(n['col']) + 0.5) * cell_w
            cy = pad_y + (int(n['row']) + 0.5) * cell_h
            pos_map[n['id']] = (cx, cy)
            nodes_by_id[n['id']] = n

        for src, dst in tree_data.get('edges', []):
            if src not in pos_map or dst not in pos_map:
                continue
            x1, y1 = pos_map[src]
            x2, y2 = pos_map[dst]
            both_rec = (not locked) and (src in rec_points) and (dst in rec_points)
            canvas.create_line(x1, y1, x2, y2, fill=accent if both_rec else '#263042', width=2.4 if both_rec else 1.2)

        for nid, n in nodes_by_id.items():
            cx, cy = pos_map[nid]
            x0, y0 = cx - box_w / 2, cy - box_h / 2
            x1, y1 = cx + box_w / 2, cy + box_h / 2
            rec_rank = 0 if locked else int(rec_points.get(nid, 0))
            max_rank = int(n.get('max_rank', 1))
            learned = (not locked) and is_node_learned_in_snapshot(n, snapshot)
            is_selected = self.selected_node is not None and self.selected_node.get('id') == nid
            hero_style = rec_rank > 0 and accent == PURPLE

            fill = '#1e1b2e' if hero_style else ('#2a2216' if rec_rank > 0 else '#141922')
            outline = '#38bdf8' if is_selected else (accent if rec_rank > 0 else '#334155')
            width = 3 if is_selected else (2 if rec_rank > 0 else 1)

            ntype = n.get('type', 'passive')
            if ntype in ('active', 'choice'):
                canvas.create_rectangle(x0, y0, x1, y1, fill=fill, outline=outline, width=width)
                if ntype == 'choice':
                    canvas.create_rectangle(x0 + 3, y0 + 3, x1 - 3, y1 - 3, outline=outline, width=1)
            else:
                r = 8
                pts = [
                    x0 + r, y0, x1 - r, y0, x1, y0, x1, y0 + r,
                    x1, y1 - r, x1, y1, x1 - r, y1, x0 + r, y1,
                    x0, y1, x0, y1 - r, x0, y0 + r, x0, y0,
                ]
                canvas.create_polygon(pts, smooth=True, fill=fill, outline=outline, width=width)

            label = wrap_node_name(n['name'], chars_per_line, max_lines=2 if two_line_ok else 1)
            txt_col = '#f5d0fe' if hero_style else ('#fef08a' if rec_rank > 0 else '#7d8590')
            name_top = y0 + top_px if box_h < line_px * 2 + rank_px + 12 else y0
            canvas.create_text(
                cx, (name_top + y1 - rank_px) / 2, text=label, justify='center',
                fill=txt_col, font=(FONT, 8, 'bold' if rec_rank > 0 else 'normal'),
            )
            canvas.create_text(
                cx, y1 - rank_px / 2 - 1, text=f'{rec_rank}/{max_rank}',
                fill=accent if rec_rank > 0 else '#4b5563', font=('Consolas', 7, 'bold'),
            )

            # 遊戲同步狀態：格子右上角的小圓點，畫在格子內，不會壓到隔壁格
            if learned or (rec_rank > 0 and snapshot is not None):
                dot_fill, dot_line, mark = ('#065f46', '#10b981', '✔') if learned else ('#7c2d12', '#f97316', '!')
                canvas.create_oval(x1 - 14, y0 + 2, x1 - 2, y0 + 14, fill=dot_fill, outline=dot_line)
                canvas.create_text(x1 - 8, y0 + 8, text=mark, fill='#ffffff', font=('Segoe UI Symbol', 6, 'bold'))

            if locked:
                status_desc = f'尚未解鎖（需達 Lv.{self.hero_unlock_level}）'
            elif learned:
                status_desc = '遊戲內已學會 ✔'
            elif rec_rank > 0 and snapshot is not None:
                status_desc = '目前等級建議點出（遊戲還沒學）'
            elif rec_rank > 0:
                status_desc = '目前等級建議點出'
            else:
                status_desc = '這個階段暫時不用點'
            self._node_hitboxes.append((canvas, int(x0), int(y0), int(x1), int(y1), n, status_desc))

        if locked:
            canvas.create_rectangle(6, h - footer, w - 6, h - 6, fill='#1e1b2e', outline='#7c3aed', width=1)
            canvas.create_text(
                w / 2, h - footer / 2 - 3, width=w - 20, justify='center',
                text=f'Lv.{self.hero_unlock_level} 解鎖（仍可點格子預習）',
                fill='#d8b4fe', font=(FONT, 8, 'bold'),
            )

    def _on_canvas_click(self, canvas: tk.Canvas, event):
        for c, x0, y0, x1, y1, node, status_desc in self._node_hitboxes:
            if c is canvas and x0 <= event.x <= x1 and y0 <= event.y <= y1:
                self.selected_node = node
                tlabel = NODE_TYPE_LABELS.get(node.get('type', 'passive'), '天賦')
                en_part = f" ({node['en_name']})" if node.get('en_name') else ''
                self.node_title_lbl.config(
                    text=f"【{node['name']}{en_part}】｜{tlabel}｜解鎖 Lv.{node.get('unlock_level', 10)}｜狀態：{status_desc}"
                )
                self.node_desc_lbl.config(text=f"白話解說：{strip_emoji(node.get('plain_desc', ''))}")
                self.node_impact_lbl.config(text=f"快捷鍵與 /eab 影響：{strip_emoji(node.get('hotkey_impact', '無'))}")
                self._redraw_trees()
                return

    # ------------------------------------------------------------------ 右欄與底部
    def _refresh_stage_guide(self, build: dict, hero_tree: dict | None):
        stages = build.get('stage_guides', [])
        chosen = stages[0] if stages else {'title': '階段攻略', 'text': ''}
        for st in stages:
            if self.level >= int(st.get('min_level', 10)):
                chosen = st
        self.stage_title_lbl.config(text=f"{strip_emoji(chosen['title'])}（Lv.{self.level}）")

        self.guide_text.config(state='normal')
        self.guide_text.delete('1.0', tk.END)
        if build.get('summary'):
            self.guide_text.insert(tk.END, f"流派簡介：{strip_emoji(build['summary'])}\n\n", 'body')
        if build.get('one_liner'):
            self.guide_text.insert(tk.END, f"核心打法一句話：{strip_emoji(build['one_liner'])}\n\n", 'oneliner')
        self.guide_text.insert(tk.END, f"本階段重點（Lv.{self.level}）：", 'heading')
        self.guide_text.insert(tk.END, f"{strip_emoji(chosen.get('text', ''))}\n\n", 'body')
        if build.get('beginner_principle'):
            self.guide_text.insert(tk.END, '新手運作原理：', 'heading')
            self.guide_text.insert(tk.END, f"{strip_emoji(build['beginner_principle'])}\n\n", 'body')
        if build.get('opener_burst'):
            self.guide_text.insert(tk.END, '起手與爆發循環：', 'heading')
            self.guide_text.insert(tk.END, f"{strip_emoji(build['opener_burst'])}\n", 'body')
        if hero_tree and self.level >= self.hero_unlock_level:
            self.guide_text.insert(tk.END, f"\n搭配英雄天賦【{strip_emoji(hero_tree['name'])}】：", 'heading')
            self.guide_text.insert(tk.END, strip_emoji(hero_tree.get('summary', '')) + '\n', 'body')
        src = build.get('source')
        if isinstance(src, dict) and src.get('site'):
            self.guide_text.insert(tk.END, '\n資料來源：', 'heading')
            self.guide_text.insert(tk.END, f"{src['site']}・{src.get('build', '')}\n{src.get('url', '')}", 'source')
        self.guide_text.config(state='disabled')
        self.guide_text.yview_moveto(0)

    def _refresh_hotkeys(self, spec: dict, build: dict):
        for w in self.hotkey_frame.winfo_children():
            w.destroy()
        self._hotkey_labels = []
        cls_pts, hero_pts, spec_pts = resolve_build_points(build, self.level, self.hero_unlock_level)
        rec_ids = set(cls_pts) | set(hero_pts) | set(spec_pts)

        for row_idx, hk in enumerate(resolve_build_hotkeys(spec, build)):
            unlocked = self.level >= int(hk.get('unlock_level', 1))
            req_tid = hk.get('required_talent')
            has_talent = (not req_tid) or (req_tid in rec_ids)
            active_now = unlocked and has_talent
            row_bg = BG if active_now else '#11141a'

            row = tk.Frame(self.hotkey_frame, bg=row_bg, highlightbackground=BORDER, highlightthickness=1, padx=6, pady=2)
            row.grid(row=row_idx, column=0, sticky='ew', pady=1)
            # 技能名稱與提示各自換行，窄視窗時往下長，不會互相覆蓋
            row.grid_columnconfigure(1, weight=1)

            tk.Label(
                row, text=f"鍵 {hk['key']}",
                bg='#2a2216' if active_now else '#1f2937',
                fg=GOLD if active_now else '#64748b',
                font=('Consolas', 9, 'bold'), width=5,
            ).grid(row=0, column=0, sticky='nw', padx=(0, 6))

            title_txt = f"{hk['skill']}（{hk['category']}）"
            if not unlocked:
                title_txt += f"［Lv.{hk['unlock_level']} 解鎖］"
            elif not has_talent:
                title_txt += '［待點前置］'
            title_lbl = tk.Label(
                row, text=title_txt, bg=row_bg, fg='#f0f6fc' if active_now else '#64748b',
                font=(FONT, 9, 'bold'), anchor='w', justify='left',
            )
            title_lbl.grid(row=0, column=1, sticky='w')
            hint_lbl = tk.Label(
                row, text=strip_emoji(hk['resource_hint']), bg=row_bg, justify='right',
                fg='#93c5fd' if active_now else '#475569', font=(FONT, 8), anchor='e',
            )
            hint_lbl.grid(row=0, column=2, sticky='e', padx=(6, 0))
            self._hotkey_labels.append((title_lbl, hint_lbl))
        self._apply_hotkey_wrap()
        self.hotkey_canvas.yview_moveto(0)

    def _refresh_eab_panel(self):
        checks = evaluate_eab_checks(self.data, self.spec_id, self.build_id, self.level, self.eab_state)
        self.eab_text.config(state='normal')
        self.eab_text.delete('1.0', tk.END)
        for sev, msg in checks:
            self.eab_text.insert(tk.END, strip_emoji(msg) + '\n', sev)
        self.eab_text.config(state='disabled')
        self.eab_text.yview_moveto(0)

    def _on_apply_draft(self):
        if not messagebox.askyesno(
            '確認聯動套用此流派',
            f'這會先自動備份目前的 config.json，再聯動完成：\n'
            f'1. 寫入此{class_name_of(self.data)}流派 1~0 配鍵與優先順序（僅自動啟用已解鎖輸出鍵，斷法／保命鍵維持停用）。\n'
            f'2. 同步輸出遊戲快捷列與 /eab 色塊循環規則（連擊點／發光／防連發）。\n\n確定要套用嗎？',
            parent=self.win,
        ):
            return
        try:
            backup_path = apply_rogue_draft_to_profile(self.app, self.spec_id, self.build_id, self.level, self.data)
            try:
                write_pending_bar_layout(self.data, self.spec_id, self.build_id, self.level)
                import game_reload
                if game_reload.request_game_reload(self.app, '天賦頁套用流派'):
                    bar_msg = ('遊戲聯動：已送出 1~0 技能擺位與 /eab 色塊循環規則。切回遊戲會跳出「重新載入」確認視窗，'
                               '按「立即重新載入」後自動套用到快捷列（還沒學會的技能那格不動）。')
                else:
                    bar_msg = ('遊戲聯動：已送出 1~0 技能擺位與 /eab 色塊循環規則。ESP32 沒連線，請在遊戲裡打 /reload，'
                               '跳出確認視窗按「套用到快捷列」即生效。')
            except Exception as exc:
                bar_msg = f'遊戲聯動：沒有送出（{exc}），請手動把技能拖到 1~0。'
            if hasattr(self.app, 'log_msg'):
                self.app.log_msg(bar_msg)
            messagebox.showinfo(
                '已聯動套用此流派',
                f'已自動備份原設定至：\n{backup_path.name}\n\nPython 已自動啟用本等級已解鎖的輸出鍵。\n\n{bar_msg}',
                parent=self.win,
            )
        except Exception as exc:
            messagebox.showerror('套用草稿失敗', str(exc), parent=self.win)

    def close(self):
        try:
            self.hotkey_canvas.unbind_all('<MouseWheel>')
        except Exception:
            pass
        if self._redraw_job is not None:
            try:
                self.win.after_cancel(self._redraw_job)
            except Exception:
                pass
        try:
            if self.win.winfo_exists():
                self.win.destroy()
        except Exception:
            pass
        if getattr(self.app, 'rogue_talent_window', None) is self:
            self.app.rogue_talent_window = None


def open_talent_guide(app, class_id: str | None = None):
    """開啟或置頂天賦頁；職業和已開視窗不同時重開成新職業。"""
    wanted = class_id or getattr(app, 'selected_class', '') or 'rogue'
    if not class_data_path(wanted).is_file():
        wanted = 'rogue'
    existing = getattr(app, 'rogue_talent_window', None)
    if existing is not None:
        try:
            if existing.win.winfo_exists():
                if existing.class_id == wanted:
                    existing.win.lift()
                    return existing
                existing.close()
        except Exception:
            pass
    app.rogue_talent_window = RogueTalentGuideWindow(app, wanted)
    return app.rogue_talent_window


def open_rogue_talent_guide(app):
    """相容舊呼叫：依主視窗職業開啟天賦頁。"""
    return open_talent_guide(app)
