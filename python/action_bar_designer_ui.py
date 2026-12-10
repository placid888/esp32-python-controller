"""Python 視覺化 20 格技能條與 /eab 巨集拖放排程器（獨立大視窗）。

功能：
1. 顯示兩排共 20 格（上排 S1~S0 戰術格、下排 1~0 主快捷列），即時對照目前職業／專精／等級。
2. 整合本專精建議技能、/eab 內建全部巨集（MacrosData.lua）與遊戲自建 /m 巨集（macros-cache.txt）。
3. 支援滑鼠拖曳交換格子、從巨集／技能庫雙擊或按鈕放入選中格、即時調整單格 targetMode 規則。
4. 一鍵同步到 Python 節點與遊戲 ESP32AssistBlocks_Pending.lua（自動建立／更新巨集並拖上快捷列）。
"""
from __future__ import annotations

import copy
import time
import tkinter as tk
from pathlib import Path
from tkinter import messagebox, ttk
from typing import Any

import class_logic_presets as presets
import class_registry
import eab_macros_parser as macro_parser
import game_bindings
import profile_store as store
import settings_backup
from skill_model import SKILL_PRIORITY, TACTICAL_SKILL_SLOTS, format_skill_priority, skill_command

ROW2_SLOTS: tuple[tuple[int, str], ...] = tuple((10 + i, f'S{k}') for i, k in enumerate('1234567890', start=1))
ROW1_SLOTS: tuple[tuple[int, str], ...] = tuple((i, k) for i, k in enumerate('1234567890', start=1))
ALL_DESIGNER_SLOTS: tuple[tuple[int, str], ...] = ROW2_SLOTS + ROW1_SLOTS

TARGET_MODE_CHOICES: tuple[tuple[str, str], ...] = (
    ('any', '一般常駐（所有目標）'),
    ('control', '野外精英 / PvP 控場'),
    ('boss', '限王爆發（副本王/世界王）'),
    ('pvp', 'PvP 敵對玩家專用'),
    ('group_ot', '組隊防 OT 消仇恨'),
    ('self_lowhp', '自身低血量緊急自補'),
    ('self_cc', '被控場 / 暈眩解控'),
    ('self_dispel_magic', '驅散自身魔法負面'),
    ('self_dispel_pd', '解除自身中毒 / 疾病'),
    ('self_dispel_pc', '解除自身中毒 / 詛咒'),
    ('self_dispel_curse', '解除自身詛咒'),
    ('self_dispel_disease', '解除自身疾病'),
    ('multi_cc_focus', '多怪專注目標控場 (A)'),
    ('multi_cc_auto', '多怪自動切目標控場 (B/二合一)'),
)


def slot_key_label(slot_num: int) -> str:
    if 1 <= slot_num <= 10:
        return '0' if slot_num == 10 else str(slot_num)
    if 11 <= slot_num <= 20:
        return 'S0' if slot_num == 20 else f'S{slot_num - 10}'
    return str(slot_num)


def build_default_bar_state(
    class_id: str,
    spec_id: str,
    level: int,
    knobs: dict[str, Any] | None = None,
    version: str = 'retail',
) -> tuple[dict[int, dict[str, Any]], dict[int, dict[str, Any]]]:
    """從目前職業／專精／等級與旋鈕建立預設 20 格槽位與規則字典。"""
    lv = max(1, min(90, int(level or 1)))
    validated = presets.validate_knob_values(class_id, spec_id, knobs, lv)
    include_utility = bool(validated.get('include_utility_bar', True)) and not presets.is_rogue_starter(class_id, lv)
    # 統一分區：第一排 1~0、第二排 S1~S3 AoE／S4~S5 核心擴充／S6 驅散／S7 控場／S8 機動／S9~S0 巨集
    base_slots = presets.build_spec_slots(class_id, spec_id, lv, version=version, include_utility=include_utility,
                                          knobs=validated)
    row2_slots = [] if presets.is_rogue_starter(class_id, lv) else \
        presets.row2_zone_slots(class_id, spec_id, lv, version, validated)

    if validated.get('use_eab_macros', True):
        base_slots = presets.attach_library_macros(class_id, base_slots)
        row2_slots = presets.attach_library_macros(class_id, row2_slots)

    # 規則包含第一排＋第二排預覽規則
    rule_knobs = dict(validated)
    rule_knobs['tactical_row2_enable'] = bool(row2_slots)
    rules = presets.build_slot_rules(class_id, spec_id, lv, rule_knobs, version=version)

    slot_map: dict[int, dict[str, Any]] = {}
    for item in base_slots:
        k = str(item['key'])
        num = 10 if k == '0' else int(k)
        slot_map[num] = {
            'key': k,
            'slot': num,
            'name': str(item.get('name') or ''),
            'id': item.get('id') or item.get('spell_id'),
            'unlock_level': int(item.get('unlock_level') or 1),
            'kind': 'macro' if item.get('macroName') else 'spell',
            'zone': str(item.get('zone') or ''),
        }
        if item.get('macroName') and item.get('macroBody'):
            slot_map[num]['macroName'] = str(item['macroName'])
            slot_map[num]['macroBody'] = str(item['macroBody'])
    for item in row2_slots:
        num = int(item['slot'])
        entry: dict[str, Any] = {
            'key': str(item['key']),
            'slot': num,
            'name': str(item.get('name') or ''),
            'id': item.get('id'),
            'unlock_level': int(item.get('unlock_level') or 10),
            'kind': 'macro' if item.get('macroName') else 'spell',
            'note': str(item.get('note') or ''),
            'zone': str(item.get('zone') or ''),
        }
        if item.get('clearIfMissing'):
            entry['clearIfMissing'] = True
        if item.get('macroName') and item.get('macroBody'):
            entry['macroName'] = str(item['macroName'])
            entry['macroBody'] = str(item['macroBody'])
        slot_map[num] = entry
    return slot_map, rules


def sync_designer_bar_to_game(
    app,
    class_id: str,
    spec_id: str,
    level: int,
    slot_map: dict[int, dict[str, Any]],
    rules: dict[int, dict[str, Any]],
) -> dict[str, Any]:
    """將視覺化 20 格排程同步寫入 Python Profile 與遊戲 ESP32AssistBlocks_Pending.lua。"""
    if getattr(app, 'is_running', False):
        raise RuntimeError('請先停止視覺監控，再同步視覺化技能條。')

    lv = max(1, min(90, int(level or 1)))
    config_path = Path(app.app_config_path)
    backup_path = settings_backup.create_backup(config_path, config_path.parent / 'backups')
    active = store.active(config_path)
    nodes = copy.deepcopy(active['nodes'])

    ordered_slots: list[dict[str, Any]] = []
    enabled_keys: list[str] = []
    row2_has_any = any(n in slot_map for n in range(11, 21))

    # 第一排 1~0 節點更新
    for i, key_ch in enumerate('1234567890', start=1):
        node_name = f'Skill_{key_ch}'
        item = slot_map.get(i)
        rule = rules.get(i) or {}
        if item:
            s_entry = copy.deepcopy(item)
            s_entry['slot'] = i
            s_entry['key'] = key_ch
            ordered_slots.append(s_entry)
        if node_name in nodes:
            if item and rule.get('enabled') is not False:
                nodes[node_name]['enabled'] = True
                nodes[node_name]['post_dispatch_cooldown_ms'] = 1200 if rule.get('dotLockSec') else 220
                nodes[node_name]['draft_skill_name'] = item.get('name', '')
                enabled_keys.append(key_ch)
            else:
                nodes[node_name]['enabled'] = False

    # 第二排 S1~S0 節點更新
    base_s1 = nodes.get('Skill_1') or {}
    base_s2 = nodes.get('Skill_2') or {}
    row1_x = int(base_s1.get('x', 24))
    row1_y = int(base_s1.get('y', 194))
    step_x = int(base_s2.get('x', row1_x + 28)) - row1_x if base_s2 else 28
    if step_x <= 0:
        step_x = 28

    for idx, node_name in enumerate(TACTICAL_SKILL_SLOTS, start=1):
        slot_num = 10 + idx
        key_label = node_name.removeprefix('Skill_')
        item = slot_map.get(slot_num)
        rule = rules.get(slot_num) or {}
        if item:
            s_entry = copy.deepcopy(item)
            s_entry['slot'] = slot_num
            s_entry['key'] = key_label
            ordered_slots.append(s_entry)
            # S9~S0 是巨集區（手動用），程式不自動按；其他第二排格子照規則啟用（AoE 區 S1~S3 只在群怪模式按）
            if rule.get('enabled') is not False and key_label not in presets.MACRO_ZONE_KEYS:
                existing = copy.deepcopy(nodes.get(node_name) or {})
                existing.setdefault('mode', 'color')
                existing.setdefault('r', 0)
                existing.setdefault('g', 255)
                existing.setdefault('b', 0)
                existing.setdefault('tolerance', 25)
                existing.setdefault('sample_mode', '3x3')
                existing.setdefault('threshold', 175)
                existing.setdefault('min_delay', 25)
                existing.setdefault('max_delay', 60)
                existing['x'] = row1_x + (idx - 1) * step_x
                existing['y'] = row1_y + 26
                existing['enabled'] = True
                existing['post_dispatch_cooldown_ms'] = 400
                existing['draft_skill_name'] = item.get('name', '')
                existing['command'] = skill_command(node_name)
                nodes[node_name] = existing
                enabled_keys.append(key_label)
            elif node_name in nodes:
                nodes[node_name]['enabled'] = False
        elif node_name in nodes:
            nodes[node_name]['enabled'] = False

    # 保存自訂 20 格擺位（依 class.spec 隔離）
    logic_store = copy.deepcopy(active.get('class_logic') or {})
    custom_bars = copy.deepcopy(logic_store.get('_custom_bars') or {})
    store_key = f'{class_id}.starter' if presets.is_rogue_starter(class_id, lv) else f'{class_id}.{spec_id}'
    custom_bars[store_key] = {
        'slots': {str(k): v for k, v in slot_map.items()},
        'rules': {str(k): v for k, v in rules.items()},
    }
    logic_store['_custom_bars'] = custom_bars

    # 群怪模式白名單：AoE 區 S1~S3（排程器裡有放而且有啟用的），再接專精推薦的第一排群怪技能（依名稱找新鍵位）
    aoe_head = [f'Skill_{k}' for k in presets.AOE_ZONE_KEYS if k in enabled_keys]
    by_name = {str(v.get('name') or ''): str(v.get('key')) for v in slot_map.values() if str(v.get('key')) in '1234567890'}
    for name in presets.aoe_zone_priority(class_id, spec_id, lv) :
        key = name.removeprefix('Skill_')
        if key in '1234567890' and len(key) == 1:
            plan_name = next((x['name'] for x in presets.zone_plan(class_id, spec_id, lv) if str(x['key']) == key), '')
            new_key = by_name.get(plan_name)
            if new_key and new_key in enabled_keys and f'Skill_{new_key}' not in aoe_head:
                aoe_head.append(f'Skill_{new_key}')
    aoe_cfg = copy.deepcopy(active.get('aoe_mode') or {})
    aoe_cfg['skill_priority'] = aoe_head

    store.update_active(config_path, {
        'nodes': nodes,
        'skill_priority': list(SKILL_PRIORITY),
        'class_logic': logic_store,
        'aoe_mode': aoe_cfg,
    })

    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    if hasattr(app, 'skill_priority_var'):
        app.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))

    cdef = class_registry.definition(class_id)
    sdef = class_registry.spec_definition(class_id, spec_id)
    spec_label = '新手期' if presets.is_rogue_starter(class_id, lv) else sdef.name
    title = f'{cdef.name}・{spec_label}（Lv.{lv}｜視覺技能條）'
    token = time.strftime('%Y%m%d%H%M%S')
    wow_spec = 0 if presets.is_rogue_starter(class_id, lv) else presets.spec_wow_id(class_id, spec_id)
    active_profile = store.active(config_path)
    bindings, binding_notes = game_bindings.required_bindings(active_profile)
    eab_blocks, block_notes = game_bindings.required_blocks(active_profile, class_id)
    lua_text = presets.render_pending_bar_lua(
        class_id, spec_id, lv, ordered_slots, rules, title, token,
        spec_wow_id=wow_spec, row2_enabled=row2_has_any, bindings=bindings, eab_blocks=eab_blocks,
    )

    pending_path = None
    pending_error = None
    try:
        pending_path = presets.write_pending_lua_file(lua_text)
    except Exception as exc:
        pending_error = str(exc)

    return {
        'backup_path': backup_path,
        'pending_path': pending_path,
        'pending_error': pending_error,
        'enabled_keys': enabled_keys,
        'rule_count': len(rules),
        'row2_enabled': row2_has_any,
        'title': title,
        'bindings': bindings,
        'binding_notes': binding_notes,
        'eab_blocks': eab_blocks,
        'block_notes': block_notes,
        'addon_sync': dict(presets.LAST_ADDON_SYNC) if pending_path else None,
    }


def open_action_bar_designer(app):
    """開啟獨立大視窗「視覺化 20 格技能條與 /eab 巨集排程器」。"""
    existing = getattr(app, '_bar_designer_win', None)
    if existing is not None and existing.winfo_exists():
        existing.lift()
        existing.focus_force()
        return

    cid = getattr(app, 'selected_class', 'rogue')
    cdef = class_registry.definition(cid)
    sid = getattr(app, 'selected_spec', cdef.default_spec)
    sdef = class_registry.spec_definition(cid, sid)
    lv = max(1, min(90, int(getattr(app, 'character_level', 60) or 60)))
    ver = getattr(app, 'game_version', 'retail')

    macro_bundle = macro_parser.load_all_macros(cid)
    wow_cls = macro_bundle['wow_class']

    # 讀取已保存的自訂排法，否則載入預設建議
    active = store.active(Path(app.app_config_path))
    logic_store = active.get('class_logic') or {}
    store_key = f'{cid}.starter' if presets.is_rogue_starter(cid, lv) else f'{cid}.{sid}'
    saved_knobs = logic_store.get(store_key) if isinstance(logic_store.get(store_key), dict) else None
    saved_bar = (logic_store.get('_custom_bars') or {}).get(store_key)

    if isinstance(saved_bar, dict) and isinstance(saved_bar.get('slots'), dict):
        slot_map: dict[int, dict[str, Any]] = {int(k): copy.deepcopy(v) for k, v in saved_bar['slots'].items()}
        rules: dict[int, dict[str, Any]] = {int(k): copy.deepcopy(v) for k, v in (saved_bar.get('rules') or {}).items()}
    else:
        slot_map, rules = build_default_bar_state(cid, sid, lv, saved_knobs, version=ver)

    win = tk.Toplevel(getattr(app, 'root', None))
    app._bar_designer_win = win
    win.title(f'🎮 視覺化 20 格技能條與 /eab 巨集排程 — {cdef.name}・{sdef.name}（Lv.{lv}）')
    win.geometry('1120x740')
    win.configure(bg='#0b0f17')

    state: dict[str, Any] = {
        'selected_slot': 1,
        'drag_from': None,
        'lib_items': [],
        'selected_lib_item': None,
    }

    # --- 頂部操作列 ---
    top = ttk.Frame(win, padding=(12, 10))
    top.pack(fill='x')
    ttk.Label(
        top,
        text=f'🎮 {cdef.name}・{sdef.name}（Lv.{lv}）｜20 格技能條（拖曳交換格子、從下方巨集／技能庫雙擊放入）',
        foreground='#f59e0b',
        font=('Microsoft JhengHei UI', 10, 'bold'),
    ).pack(side='left')

    btn_bar = ttk.Frame(top)
    btn_bar.pack(side='right')

    def on_load_preset():
        nonlocal slot_map, rules
        slot_map, rules = build_default_bar_state(cid, sid, lv, saved_knobs, version=ver)
        refresh_board()
        refresh_inspector()
        status_var.set('📥 已重載本專精預設 20 格建議（含天賦技能＋第二排戰術格）。')

    def on_sync_game():
        try:
            res = sync_designer_bar_to_game(app, cid, sid, lv, slot_map, rules)
        except Exception as exc:
            messagebox.showerror('同步失敗', str(exc), parent=win)
            return
        keys_txt = '、'.join(res['enabled_keys']) if res['enabled_keys'] else '無'
        if res['pending_path']:
            msg = f"已同步【{res['title']}】！啟用鍵：{keys_txt}（寫入 {res['rule_count']} 條規則）。"
            try:
                import game_reload
                if game_reload.request_game_reload(app, '視覺化技能條同步'):
                    msg += '\n切回遊戲按「立即重新載入」後，點「套用到快捷列」即自動建巨集並上格！'
                else:
                    msg += '\n請切回魔獸輸入 /reload 後點「套用到快捷列」。'
            except Exception:
                msg += '\n請切回魔獸輸入 /reload 後點「套用到快捷列」。'
            bind_txt = game_bindings.describe_bindings(res)
            if bind_txt:
                msg += '\n' + bind_txt
            status_var.set('✅ ' + msg.replace('\n', ' '))
            if hasattr(app, 'log_msg'):
                app.log_msg('🎮 ' + msg.replace('\n', ' '))
            messagebox.showinfo('同步完成', msg, parent=win)
        else:
            messagebox.showwarning('僅更新 Python', f"Python 已更新，但未寫入遊戲：{res['pending_error']}", parent=win)

    ttk.Button(btn_bar, text='📥 重載本專精建議', command=on_load_preset).pack(side='left', padx=(0, 6))
    ttk.Button(btn_bar, text='🔄 套用並同步到遊戲 /eab', style='Gold.TButton', command=on_sync_game).pack(side='left')

    # --- 20 格視覺化技能條（上排 S1~S0、下排 1~0） ---
    board_wrap = ttk.LabelFrame(win, text='🧩 魔獸 20 格快捷列預覽（左鍵選取／按住拖曳交換格子／右鍵清空）', padding=8)
    board_wrap.pack(fill='x', padx=12, pady=(0, 6))

    slot_widgets: dict[int, dict[str, Any]] = {}

    def _rule_short_badge(slot_num: int) -> str:
        item = slot_map.get(slot_num)
        rule = rules.get(slot_num) or {}
        if not item:
            return ''
        parts: list[str] = []
        if item.get('macroName'):
            parts.append('巨集')
        if rule.get('enabled') is False:
            parts.append('不亮燈')
        else:
            tm = rule.get('targetMode')
            if tm and tm != 'any':
                parts.append(presets.TACTICAL_TARGET_MODE_LABELS.get(tm, tm))
        return '·'.join(parts)

    def _find_slot_under_pointer(x_root: int, y_root: int) -> int | None:
        for snum, winfo in slot_widgets.items():
            fr = winfo['frame']
            rx = fr.winfo_rootx()
            ry = fr.winfo_rooty()
            if rx <= x_root <= rx + fr.winfo_width() and ry <= y_root <= ry + fr.winfo_height():
                return snum
        return None

    def _on_slot_press(snum: int):
        state['selected_slot'] = snum
        state['drag_from'] = snum
        refresh_board()
        refresh_inspector()

    def _on_slot_release(event):
        src = state.get('drag_from')
        state['drag_from'] = None
        if src is None:
            return
        dst = _find_slot_under_pointer(event.x_root, event.y_root)
        if dst is not None and dst != src:
            # 交換兩格的技能／巨集與對應規則
            a_item, b_item = slot_map.get(src), slot_map.get(dst)
            a_rule, b_rule = rules.get(src), rules.get(dst)
            if b_item is not None:
                slot_map[src] = b_item
                slot_map[src]['slot'] = src
                slot_map[src]['key'] = slot_key_label(src)
            else:
                slot_map.pop(src, None)
            if a_item is not None:
                slot_map[dst] = a_item
                slot_map[dst]['slot'] = dst
                slot_map[dst]['key'] = slot_key_label(dst)
            else:
                slot_map.pop(dst, None)

            if b_rule is not None:
                rules[src] = b_rule
            else:
                rules.pop(src, None)
            if a_rule is not None:
                rules[dst] = a_rule
            else:
                rules.pop(dst, None)

            state['selected_slot'] = dst
            refresh_board()
            refresh_inspector()
            status_var.set(f'🔀 已交換鍵 {slot_key_label(src)} 與鍵 {slot_key_label(dst)}。')

    def _on_slot_right_click(snum: int):
        slot_map.pop(snum, None)
        rules.pop(snum, None)
        state['selected_slot'] = snum
        refresh_board()
        refresh_inspector()
        status_var.set(f'🗑️ 已清空鍵 {slot_key_label(snum)}（同步時保留遊戲原格不覆蓋）。')

    for row_title, row_slots, accent_bg in (
        ('第二排戰術格（Shift+1～Shift+0）', ROW2_SLOTS, '#1a132c'),
        ('第一排主快捷列（1～0）', ROW1_SLOTS, '#111827'),
    ):
        ttk.Label(board_wrap, text=row_title, foreground='#94a3b8', font=('Microsoft JhengHei UI', 8, 'bold')).pack(anchor='w')
        rframe = ttk.Frame(board_wrap)
        rframe.pack(fill='x', pady=(2, 6))
        for col_idx, (snum, lbl) in enumerate(row_slots):
            rframe.columnconfigure(col_idx, weight=1, uniform='slotcol')
            card = tk.Frame(rframe, bg=accent_bg, highlightbackground='#334155', highlightthickness=2, padx=4, pady=4, height=74)
            card.grid(row=0, column=col_idx, sticky='nsew', padx=2)
            card.grid_propagate(False)

            k_lbl = tk.Label(card, text=lbl, bg='#1e293b', fg='#fbbf24' if snum <= 10 else '#d8b4fe',
                             font=('Microsoft JhengHei UI', 8, 'bold'), padx=4)
            k_lbl.pack(anchor='nw')
            n_lbl = tk.Label(card, text='（空）', bg=accent_bg, fg='#f8fafc',
                             font=('Microsoft JhengHei UI', 8, 'bold'), wraplength=92, justify='center')
            n_lbl.pack(expand=True, fill='both')
            t_lbl = tk.Label(card, text='', bg=accent_bg, fg='#38bdf8',
                             font=('Microsoft JhengHei UI', 7), wraplength=94)
            t_lbl.pack(anchor='s')

            for w in (card, k_lbl, n_lbl, t_lbl):
                w.bind('<ButtonPress-1>', lambda _e, s=snum: _on_slot_press(s))
                w.bind('<ButtonRelease-1>', _on_slot_release)
                w.bind('<Button-3>', lambda _e, s=snum: _on_slot_right_click(s))

            slot_widgets[snum] = {'frame': card, 'key': k_lbl, 'name': n_lbl, 'tag': t_lbl, 'base_bg': accent_bg}

    # --- 選中格詳細規則調整列 ---
    insp = ttk.LabelFrame(win, text='⚙️ 目前選中格設定', padding=(10, 6))
    insp.pack(fill='x', padx=12, pady=(0, 6))

    insp_title_var = tk.StringVar(value='')
    ttk.Label(insp, textvariable=insp_title_var, foreground='#38bdf8', font=('Microsoft JhengHei UI', 9, 'bold')).pack(side='left', padx=(0, 10))

    tm_val_to_lbl = {v: l for v, l in TARGET_MODE_CHOICES}
    tm_lbl_to_val = {l: v for v, l in TARGET_MODE_CHOICES}
    tm_var = tk.StringVar(value=TARGET_MODE_CHOICES[0][1])
    ttk.Label(insp, text='自動情境：').pack(side='left')
    tm_combo = ttk.Combobox(insp, textvariable=tm_var, values=[l for _, l in TARGET_MODE_CHOICES], state='readonly', width=26)
    tm_combo.pack(side='left', padx=(0, 8))

    no_range_var = tk.BooleanVar(value=False)
    ttk.Checkbutton(insp, text='免射程檢查(自補/巨集)', variable=no_range_var).pack(side='left', padx=(0, 8))

    slot_enable_var = tk.BooleanVar(value=True)
    ttk.Checkbutton(insp, text='參與自動亮燈', variable=slot_enable_var).pack(side='left', padx=(0, 8))

    _updating_inspector = [False]

    def on_inspector_change(*_args):
        if _updating_inspector[0]:
            return
        snum = state['selected_slot']
        if snum not in slot_map:
            return
        r = copy.deepcopy(rules.get(snum) or {})
        tm_val = tm_lbl_to_val.get(tm_var.get(), 'any')
        if tm_val == 'any':
            r.pop('targetMode', None)
        else:
            r['targetMode'] = tm_val
        if no_range_var.get():
            r['checkRange'] = False
        else:
            r.pop('checkRange', None)
        if not slot_enable_var.get():
            r['enabled'] = False
        else:
            r.pop('enabled', None)
        if r:
            rules[snum] = r
        else:
            rules.pop(snum, None)
        refresh_board()

    tm_combo.bind('<<ComboboxSelected>>', on_inspector_change)
    no_range_var.trace_add('write', on_inspector_change)
    slot_enable_var.trace_add('write', on_inspector_change)

    ttk.Button(insp, text='🗑️ 清空此格', command=lambda: _on_slot_right_click(state['selected_slot'])).pack(side='right')

    # --- 下方：技能與 /eab 巨集庫（左列表＋右預覽） ---
    lib_wrap = ttk.LabelFrame(
        win,
        text=f"📚 技能與巨集庫（已載入 /eab 內建 {macro_bundle['total_builtin']} 顆 ＋ 遊戲自建 /m {macro_bundle['total_custom']} 顆；雙擊或點按鈕放入選中格）",
        padding=8,
    )
    lib_wrap.pack(fill='both', expand=True, padx=12, pady=(0, 6))

    filter_row = ttk.Frame(lib_wrap)
    filter_row.pack(fill='x', pady=(0, 6))
    cat_var = tk.StringVar(value='class_macros')
    search_var = tk.StringVar(value='')

    for val, label in (
        ('class_macros', f'🔥 {cdef.name} /eab 巨集'),
        ('common_macros', '🌐 全職業通用巨集'),
        ('wow_custom', '⭐ 遊戲自建巨集 (/m)'),
        ('spec_spells', '⚔️ 本專精建議技能'),
        ('all_macros', '🔍 全部巨集'),
    ):
        ttk.Radiobutton(filter_row, text=label, value=val, variable=cat_var).pack(side='left', padx=(0, 8))

    ttk.Label(filter_row, text='搜尋：').pack(side='left', padx=(10, 2))
    ttk.Entry(filter_row, textvariable=search_var, width=18).pack(side='left')

    split = ttk.Frame(lib_wrap)
    split.pack(fill='both', expand=True)
    split.columnconfigure(0, weight=3)
    split.columnconfigure(1, weight=2)
    split.rowconfigure(0, weight=1)

    list_frame = ttk.Frame(split)
    list_frame.grid(row=0, column=0, sticky='nsew', padx=(0, 8))
    lb = tk.Listbox(list_frame, bg='#0f172a', fg='#e2e8f0', selectbackground='#2563eb',
                    font=('Microsoft JhengHei UI', 9), activestyle='none')
    sb = ttk.Scrollbar(list_frame, orient='vertical', command=lb.yview)
    lb.configure(yscrollcommand=sb.set)
    lb.pack(side='left', fill='both', expand=True)
    sb.pack(side='right', fill='y')

    prev_frame = ttk.Frame(split)
    prev_frame.grid(row=0, column=1, sticky='nsew')
    prev_title_var = tk.StringVar(value='點選左側技能或巨集查看詳情')
    ttk.Label(prev_frame, textvariable=prev_title_var, foreground='#f59e0b',
              font=('Microsoft JhengHei UI', 9, 'bold'), wraplength=380, justify='left').pack(anchor='w')
    prev_text = tk.Text(prev_frame, height=10, bg='#0f172a', fg='#cbd5e1',
                        font=('Consolas', 9), wrap='word', state='disabled')
    prev_text.pack(fill='both', expand=True, pady=(4, 6))

    def place_selected_lib_item():
        item = state.get('selected_lib_item')
        if not item:
            return
        snum = state['selected_slot']
        k_lbl = slot_key_label(snum)
        if item.get('kind') == 'macro':
            slot_map[snum] = {
                'key': k_lbl,
                'slot': snum,
                'name': item['name'],
                'id': item.get('spell_id'),
                'kind': 'macro',
                'macroName': item['name'],
                'macroBody': item['body'],
                'note': item.get('desc', ''),
            }
            # 巨集預設保留原規則或補上免射程（若尚無規則）
            if snum not in rules:
                rules[snum] = {'checkRange': False}
        else:
            slot_map[snum] = {
                'key': k_lbl,
                'slot': snum,
                'name': item['name'],
                'id': item.get('id'),
                'kind': 'spell',
                'unlock_level': int(item.get('unlock_level') or 1),
            }
        refresh_board()
        refresh_inspector()
        status_var.set(f"✅ 已將「{item['name']}」放入鍵 {k_lbl}。")

    ttk.Button(prev_frame, text='➕ 放入目前選中的快捷鍵格', style='Primary.TButton',
               command=place_selected_lib_item).pack(fill='x')

    status_var = tk.StringVar(value='提示：在上方 20 格可按住拖曳交換位置；下方雙擊巨集或技能即可放入選中格。')
    ttk.Label(win, textvariable=status_var, foreground='#94a3b8', padding=(12, 4)).pack(anchor='w')

    def refresh_board():
        sel = state['selected_slot']
        for snum, winfo in slot_widgets.items():
            item = slot_map.get(snum)
            bg = '#1e3a5f' if snum == sel else winfo['base_bg']
            border = '#f59e0b' if snum == sel else ('#7c3aed' if (snum > 10 and item) else '#334155')
            winfo['frame'].configure(bg=bg, highlightbackground=border)
            winfo['name'].configure(bg=bg, text=(item['name'] if item else '（空）'),
                                    fg='#f8fafc' if item else '#475569')
            winfo['tag'].configure(bg=bg, text=_rule_short_badge(snum))

    def refresh_inspector():
        _updating_inspector[0] = True
        try:
            snum = state['selected_slot']
            k_lbl = slot_key_label(snum)
            item = slot_map.get(snum)
            rule = rules.get(snum) or {}
            if item:
                kind_txt = '巨集' if item.get('macroName') else '技能'
                insp_title_var.set(f'鍵 {k_lbl}：{item["name"]}（{kind_txt}）')
            else:
                insp_title_var.set(f'鍵 {k_lbl}：（目前為空）')
            tm_var.set(tm_val_to_lbl.get(rule.get('targetMode', 'any'), TARGET_MODE_CHOICES[0][1]))
            no_range_var.set(rule.get('checkRange') is False)
            slot_enable_var.set(rule.get('enabled') is not False)
        finally:
            _updating_inspector[0] = False

    def refresh_library(*_args):
        cat = cat_var.get()
        q = search_var.get().strip().lower()
        by_cls = macro_bundle['by_class']
        items: list[dict[str, Any]] = []
        if cat == 'class_macros':
            for m in by_cls.get(wow_cls, []):
                items.append({**m, 'kind': 'macro'})
        elif cat == 'common_macros':
            for m in by_cls.get('COMMON', []):
                items.append({**m, 'kind': 'macro'})
        elif cat == 'wow_custom':
            for m in by_cls.get('WOW_CUSTOM', []):
                items.append({**m, 'kind': 'macro'})
        elif cat == 'spec_spells':
            for sp in presets.build_spec_slots(cid, sid, lv, version=ver, include_utility=True):
                items.append({
                    'kind': 'spell',
                    'name': sp['name'],
                    'title': f"[鍵 {sp['key']}] {sp['name']}（Lv.{sp.get('unlock_level', 1)}）",
                    'desc': f"本專精建議技能（預設鍵 {sp['key']}）",
                    'id': sp.get('id') or sp.get('spell_id'),
                    'unlock_level': sp.get('unlock_level', 1),
                })
            for sp in presets.tactical_row2_slots(cid, sid, lv):
                items.append({
                    'kind': 'spell',
                    'name': sp['name'],
                    'title': f"[戰術 {sp['key']}] {sp['name']} — {sp.get('note', '')}",
                    'desc': sp.get('note', ''),
                    'id': sp.get('id'),
                    'unlock_level': sp.get('unlock_level', 10),
                })
        else:
            for cls_k, mlist in by_cls.items():
                cls_lbl = macro_parser.CLASS_LABELS_ZH.get(cls_k, cls_k)
                for m in mlist:
                    items.append({**m, 'kind': 'macro', 'title': f"[{cls_lbl}] {m['title']}"})

        if q:
            items = [
                it for it in items
                if q in str(it.get('name', '')).lower()
                or q in str(it.get('title', '')).lower()
                or q in str(it.get('desc', '')).lower()
                or q in str(it.get('body', '')).lower()
            ]

        state['lib_items'] = items
        lb.delete(0, tk.END)
        for it in items:
            prefix = '📜 ' if it.get('kind') == 'macro' else '⚔️ '
            lb.insert(tk.END, prefix + (it.get('title') or it['name']))

    def on_lb_select(_event=None):
        sel = lb.curselection()
        if not sel:
            return
        idx = sel[0]
        if idx >= len(state['lib_items']):
            return
        it = state['lib_items'][idx]
        state['selected_lib_item'] = it
        prev_title_var.set(it.get('title') or it['name'])
        prev_text.configure(state='normal')
        prev_text.delete('1.0', tk.END)
        if it.get('kind') == 'macro':
            prev_text.insert('1.0', f"【說明】{it.get('desc', '')}\n\n【巨集內容】\n{it.get('body', '')}")
        else:
            prev_text.insert('1.0', f"【技能名稱】{it['name']}\n【Spell ID】{it.get('id') or '自動比對'}\n【說明】{it.get('desc', '')}")
        prev_text.configure(state='disabled')

    lb.bind('<<ListboxSelect>>', on_lb_select)
    lb.bind('<Double-Button-1>', lambda _e: place_selected_lib_item())
    cat_var.trace_add('write', refresh_library)
    search_var.trace_add('write', refresh_library)

    refresh_board()
    refresh_inspector()
    refresh_library()
