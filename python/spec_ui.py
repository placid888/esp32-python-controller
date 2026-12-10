"""Registry-driven character, version, level selector & auto-spellbook guide."""
import json
from pathlib import Path
import tkinter as tk
from tkinter import ttk
import profile_store as store
import aoe_mode
import class_logic_ui
from class_registry import CLASSES, definition, spec_definition
from skill_model import SKILL_PRIORITY, normalize_skill_priority, format_skill_priority
import wow_spellbook as spellbook
import class_logic_presets
import eab_sync

VERSION_LABELS = {k: v['name'] for k, v in spellbook.GAME_VERSIONS.items()}
LABEL_TO_VERSION = {v['name']: k for k, v in spellbook.GAME_VERSIONS.items()}


def _guide_state_path(app) -> Path:
    base = getattr(app, 'app_config_path', None)
    return (Path(base).parent if base else Path(__file__).parent) / 'guide_state.json'


def _custom_spellbook_path(app) -> Path:
    return spellbook.custom_spellbook_path(getattr(app, 'app_config_path', None))


def _load_guide_state(app) -> tuple[str, int]:
    try:
        data = json.loads(_guide_state_path(app).read_text(encoding='utf-8'))
        version = data.get('game_version', 'retail')
        if version not in spellbook.GAME_VERSIONS:
            version = 'retail'
        level = int(data.get('character_level', 20))
        level = max(1, min(spellbook.max_level_for(version), level))
        return version, level
    except Exception:
        return 'retail', 20


def _save_guide_state(app, version: str, level: int):
    try:
        _guide_state_path(app).write_text(
            json.dumps({'game_version': version, 'character_level': int(level)}, ensure_ascii=False, indent=2),
            encoding='utf-8',
        )
    except Exception:
        pass


def create_bar(app, parent=None):
    host = parent if parent is not None else getattr(app, 'character_parent', app.root)
    box = ttk.Frame(host) if parent is not None else ttk.LabelFrame(host, text='角色 / 專精', padding=8)
    box.pack(fill='x', padx=0 if parent is not None else 10, pady=(4, 0) if parent is not None else (0, 4))

    init_ver, init_lv = _load_guide_state(app)
    app.game_version = init_ver
    app.character_level = init_lv
    app.version_var = tk.StringVar(value=VERSION_LABELS[init_ver])
    app.level_var = tk.StringVar(value=str(init_lv))
    app.class_var = tk.StringVar()
    app.spec_var = tk.StringVar()
    app.active_character_var = tk.StringVar()

    # Row 1: Game Version + Level selector
    ver_row = ttk.Frame(box)
    ver_row.pack(fill='x', pady=(0, 6))
    ttk.Label(ver_row, text='版本：').pack(side='left')
    app.version_combo = ttk.Combobox(
        ver_row,
        textvariable=app.version_var,
        values=list(VERSION_LABELS.values()),
        state='readonly',
        width=16,
    )
    app.version_combo.pack(side='left', padx=(2, 12))
    app.version_combo.bind('<<ComboboxSelected>>', lambda _e: on_version_change(app))

    ttk.Label(ver_row, text='等級：').pack(side='left')
    app.level_spin = ttk.Spinbox(
        ver_row,
        from_=1,
        to=spellbook.max_level_for(init_ver),
        width=4,
        textvariable=app.level_var,
        command=lambda: on_level_change(app),
    )
    app.level_spin.pack(side='left', padx=(2, 4))
    app.level_spin.bind('<Return>', lambda _e: on_level_change(app))
    app.level_spin.bind('<FocusOut>', lambda _e: on_level_change(app))
    ttk.Button(ver_row, text='-1', width=3, command=lambda: step_level(app, -1)).pack(side='left', padx=(2, 2))
    ttk.Button(ver_row, text='+1', width=3, command=lambda: step_level(app, 1)).pack(side='left', padx=(0, 2))
    ttk.Button(ver_row, text='+5', width=3, command=lambda: step_level(app, 5)).pack(side='left')

    # Row 2: Class selector + active summary
    line = ttk.Frame(box)
    line.pack(fill='x')
    ttk.Label(line, text='職業：').pack(side='left')
    avail = spellbook.available_classes(init_ver, CLASSES)
    app.class_combo = ttk.Combobox(
        line,
        textvariable=app.class_var,
        values=[c.name for c in avail],
        state='readonly',
        width=14,
    )
    app.class_combo.pack(side='left', padx=(2, 10))
    ttk.Label(line, textvariable=app.active_character_var, foreground='#94a3b8').pack(side='right')

    # Row 3: Spec radio buttons
    app.spec_buttons_frame = ttk.Frame(box)
    app.spec_buttons_frame.pack(fill='x', pady=(6, 0))
    app.class_combo.bind('<<ComboboxSelected>>', lambda _e: request_class(app))

    refresh(app, app.profile_data['profiles'][app.active_profile_name])


def create_spellbook_card(app, parent):
    """Create the level-aware unlocked skills & recommended hotkeys panel."""
    card = ttk.LabelFrame(parent, text='📖 該等級已學會技能與建議快捷鍵（隨版本／職業／等級自動更新）', padding=10)
    card.pack(fill='x', padx=10, pady=(0, 6))

    app.spellbook_summary_var = tk.StringVar(value='載入技能表中…')
    ttk.Label(
        card,
        textvariable=app.spellbook_summary_var,
        foreground='#38bdf8',
        font=('Microsoft JhengHei UI', 9, 'bold'),
        wraplength=840,
        justify='left',
    ).pack(anchor='w', pady=(0, 6))

    action_row = ttk.Frame(card)
    action_row.pack(fill='x', pady=(0, 6))
    ttk.Button(
        action_row,
        text='⚡ 一鍵套用建議快捷鍵與順位',
        style='Gold.TButton',
        command=lambda: apply_recommended_hotkeys(app),
    ).pack(side='left', padx=(0, 8))
    ttk.Button(
        action_row,
        text='🎨 單點 6 色 WA 色塊',
        style='Primary.TButton',
        command=lambda: open_wa_six_color_dialog(app),
    ).pack(side='left', padx=(0, 8))
    ttk.Button(
        action_row,
        text='✏️ 編輯技能表',
        command=lambda: open_spellbook_editor(app),
    ).pack(side='left', padx=(0, 8))
    ttk.Button(
        action_row,
        text='🌳 模擬天賦樹與流派配鍵引導',
        style='Primary.TButton',
        command=lambda: open_talent_guide_window(app),
    ).pack(side='left', padx=(0, 8))
    ttk.Button(
        action_row,
        text='🎮 視覺化 20 格技能條與巨集',
        style='Gold.TButton',
        command=lambda: __import__('action_bar_designer_ui').open_action_bar_designer(app),
    ).pack(side='left')

    app.spellbook_grid = ttk.Frame(card)
    app.spellbook_grid.pack(fill='x', pady=(2, 4))

    app.spellbook_upcoming_var = tk.StringVar(value='')
    ttk.Label(
        card,
        textvariable=app.spellbook_upcoming_var,
        foreground='#94a3b8',
        wraplength=840,
        justify='left',
    ).pack(anchor='w', pady=(4, 4))

    app.spellbook_guide_var = tk.StringVar(value='')
    ttk.Label(
        card,
        textvariable=app.spellbook_guide_var,
        foreground='#a7f3d0',
        font=('Microsoft JhengHei UI', 8),
        wraplength=840,
        justify='left',
    ).pack(anchor='w', pady=(2, 4))

    app.spellbook_healer_frame = ttk.Frame(card)
    app.spellbook_healer_frame.pack(fill='x', pady=(2, 4))

    app.spellbook_tactical_frame = ttk.Frame(card)
    app.spellbook_tactical_frame.pack(fill='x', pady=(2, 4))

    ttk.Label(
        card,
        text='📋 本天賦「全等級」建議快捷鍵總覽（依 Lv.1 ～ 滿級排序，方便隨時對照擺放）：',
        foreground='#f59e0b',
        font=('Microsoft JhengHei UI', 9, 'bold'),
    ).pack(anchor='w', pady=(4, 2))
    app.spellbook_all_frame = ttk.Frame(card)
    app.spellbook_all_frame.pack(fill='x', pady=(0, 2))

    refresh_spellbook(app)


def refresh_spellbook(app):
    if not hasattr(app, 'spellbook_grid'):
        return
    ver = getattr(app, 'game_version', 'retail')
    lv = getattr(app, 'character_level', 20)
    cid = getattr(app, 'selected_class', 'hunter')
    sid = getattr(app, 'selected_spec', 'beast_mastery')

    snap = eab_sync.load_player_snapshot(cid)
    info = spellbook.get_spells(ver, cid, sid, lv, custom_path=_custom_spellbook_path(app), player_snapshot=snap)
    reg = definition(cid)
    spec = spec_definition(cid, sid)
    ver_label = '正式服 12.1' if ver == 'retail' else '經典服'
    src_tag = '自訂預設' if info.get('is_custom') else '內建預設'
    snap_tag = f"｜🟢 遊戲快照 Lv.{snap['level']} {snap['spec_name']}" if snap else ''

    app.spellbook_summary_var.set(
        f"{ver_label} Lv.{info['level']} {reg.name}（{spec.name}｜{src_tag}{snap_tag}）｜已解鎖 {len(info['unlocked'])} 招｜控制順序預設 1~0｜AoE 白名單：{info['recommended_aoe_priority']}"
    )

    if hasattr(app, 'spellbook_guide_var'):
        rg = info.get('rotation_guide') or {}
        guide_lines = []
        if rg.get('talents'):
            guide_lines.append('🧭 ' + rg['talents'])
        if rg.get('rotation'):
            guide_lines.append('⚔️ ' + rg['rotation'])
        if rg.get('aoe'):
            guide_lines.append('🌀 ' + rg['aoe'])
        if rg and getattr(spellbook, 'SPEC_ROTATION_SOURCE', ''):
            guide_lines.append(f'（循環依據：{spellbook.SPEC_ROTATION_SOURCE}）')
        for note in info.get('snapshot_notes') or []:
            guide_lines.append(note)
        app.spellbook_guide_var.set('\n'.join(guide_lines))

    if hasattr(app, 'spellbook_healer_frame'):
        for child in app.spellbook_healer_frame.winfo_children():
            child.destroy()
        healer_keys = info.get('healer_keys') or []
        if healer_keys:
            ttk.Label(
                app.spellbook_healer_frame,
                text='🩺 補師專用補血鍵位（對應「5人本小隊補血」設定 鍵 7 / 8 / 9 / 0）：',
                foreground='#34d399',
                font=('Microsoft JhengHei UI', 9, 'bold'),
            ).pack(anchor='w', pady=(2, 2))
            hgrid = ttk.Frame(app.spellbook_healer_frame)
            hgrid.pack(fill='x')
            hgrid.columnconfigure(0, weight=1)
            hgrid.columnconfigure(1, weight=1)
            for hidx, (hkey, htag, hspell) in enumerate(healer_keys):
                hr, hc = divmod(hidx, 2)
                hcell = tk.Frame(hgrid, bg='#0d1a16', highlightbackground='#10b981', highlightthickness=1, padx=8, pady=4)
                hcell.grid(row=hr, column=hc, sticky='ew', padx=(0 if hc == 0 else 6, 6 if hc == 0 else 0), pady=2)
                tk.Label(hcell, text=f'鍵 {hkey}', bg='#064e3b', fg='#6ee7b7', font=('Microsoft JhengHei UI', 8, 'bold'), padx=6, pady=1).pack(side='left', padx=(0, 6))
                tk.Label(hcell, text=f'{htag}：{hspell}', bg='#0d1a16', fg='#ecfdf5', font=('Microsoft JhengHei UI', 8), anchor='w').pack(side='left', fill='x', expand=True)

    if hasattr(app, 'spellbook_tactical_frame'):
        for child in app.spellbook_tactical_frame.winfo_children():
            child.destroy()
        row2_items = class_logic_presets.tactical_row2_slots(cid, sid, lv)
        if row2_items:
            ttk.Label(
                app.spellbook_tactical_frame,
                text='🎯 第二行智能目標情境戰術建議（Shift+1~0／Dominos 第二排，合計 20 格；需於上方職業專欄勾選啟用並同步 /eab）：',
                foreground='#c084fc',
                font=('Microsoft JhengHei UI', 9, 'bold'),
                wraplength=840,
                justify='left',
            ).pack(anchor='w', pady=(2, 2))
            tgrid = ttk.Frame(app.spellbook_tactical_frame)
            tgrid.pack(fill='x')
            tgrid.columnconfigure(0, weight=1)
            tgrid.columnconfigure(1, weight=1)
            for tidx, titem in enumerate(row2_items):
                tr, tc = divmod(tidx, 2)
                tcell = tk.Frame(tgrid, bg='#161124', highlightbackground='#7c3aed', highlightthickness=1, padx=8, pady=4)
                tcell.grid(row=tr, column=tc, sticky='ew', padx=(0 if tc == 0 else 6, 6 if tc == 0 else 0), pady=2)
                tk.Label(
                    tcell,
                    text=f"鍵 {titem['key']}",
                    bg='#3b1d6b',
                    fg='#e9d5ff',
                    font=('Microsoft JhengHei UI', 8, 'bold'),
                    padx=6,
                    pady=1,
                ).pack(side='left', padx=(0, 6))
                tmode = (titem.get('rule') or {}).get('targetMode', '')
                mode_label = class_logic_presets.TACTICAL_TARGET_MODE_LABELS.get(tmode, '自動情境')
                note = titem.get('note', '')
                tk.Label(
                    tcell,
                    text=f"{titem['name']} [{mode_label}] — {note}",
                    bg='#161124',
                    fg='#f3e8ff',
                    font=('Microsoft JhengHei UI', 8),
                    anchor='w',
                ).pack(side='left', fill='x', expand=True)

    for child in app.spellbook_grid.winfo_children():
        child.destroy()

    if not info['unlocked']:
        ttk.Label(
            app.spellbook_grid,
            text='目前等級尚未解鎖此專精核心技能（可調高等級查看，例如 Lv.10 選擇專精後）。',
            foreground='#f59e0b',
        ).pack(anchor='w', pady=4)
    else:
        app.spellbook_grid.columnconfigure(0, weight=1)
        app.spellbook_grid.columnconfigure(1, weight=1)
        for idx, sp in enumerate(info['unlocked']):
            r, c = divmod(idx, 2)
            cell = tk.Frame(
                app.spellbook_grid,
                bg='#0d1017',
                highlightbackground='#333c50',
                highlightthickness=1,
                padx=10,
                pady=6,
            )
            cell.grid(row=r, column=c, sticky='ew', padx=(0 if c == 0 else 6, 6 if c == 0 else 0), pady=3)

            badge = tk.Label(
                cell,
                text=f'鍵 {sp.key}',
                bg='#2a2216',
                fg='#f59e0b',
                font=('Microsoft JhengHei UI', 9, 'bold'),
                padx=7,
                pady=2,
            )
            badge.pack(side='left', padx=(0, 8))

            tk.Label(
                cell,
                text=sp.name,
                bg='#0d1017',
                fg='#f1f5fa',
                font=('Microsoft JhengHei UI', 9, 'bold'),
            ).pack(side='left')

            tk.Label(
                cell,
                text=f' (Lv.{sp.unlock_level})',
                bg='#0d1017',
                fg='#64748b',
                font=('Microsoft JhengHei UI', 8),
            ).pack(side='left')

            tk.Label(
                cell,
                text=sp.role,
                bg='#0d1017',
                fg='#94a3b8',
                font=('Microsoft JhengHei UI', 8),
            ).pack(side='right')

    if info['upcoming']:
        next_parts = [f"Lv.{s.unlock_level} [鍵{s.key}] {s.name}" for s in info['upcoming']]
        app.spellbook_upcoming_var.set('🔜 即將解鎖預告：' + '   ·   '.join(next_parts))
    else:
        app.spellbook_upcoming_var.set('✨ 此職業專精核心練級技能已全部解鎖！把技能拖到遊戲對應快捷鍵後，用 F8 採色即可自動施放。')

    if hasattr(app, 'spellbook_all_frame'):
        for child in app.spellbook_all_frame.winfo_children():
            child.destroy()
        all_levels = info.get('all_levels', [])
        if all_levels:
            app.spellbook_all_frame.columnconfigure(3, weight=1)
            for row_idx, sp in enumerate(all_levels):
                unlocked_flag = sp.unlock_level <= info['level']
                status_txt = '✅ 已學會' if unlocked_flag else f'🔒 Lv.{sp.unlock_level}'
                status_fg = '#10b981' if unlocked_flag else '#94a3b8'
                tk.Label(
                    app.spellbook_all_frame,
                    text=status_txt,
                    bg='#0d1017',
                    fg=status_fg,
                    font=('Microsoft JhengHei UI', 8, 'bold'),
                    width=10,
                    anchor='w',
                    padx=6,
                    pady=3,
                ).grid(row=row_idx, column=0, sticky='w', pady=1)
                tk.Label(
                    app.spellbook_all_frame,
                    text=f'Lv.{sp.unlock_level:<2d}',
                    bg='#0d1017',
                    fg='#cbd5e1',
                    font=('Consolas', 8),
                    width=6,
                    anchor='w',
                    pady=3,
                ).grid(row=row_idx, column=1, sticky='w', pady=1)
                tk.Label(
                    app.spellbook_all_frame,
                    text=f'放 鍵 {sp.key}',
                    bg='#1e293b' if unlocked_flag else '#0d1017',
                    fg='#fbbf24' if unlocked_flag else '#64748b',
                    font=('Microsoft JhengHei UI', 8, 'bold'),
                    width=9,
                    anchor='center',
                    padx=4,
                    pady=3,
                ).grid(row=row_idx, column=2, sticky='w', padx=(0, 8), pady=1)
                tk.Label(
                    app.spellbook_all_frame,
                    text=f'{sp.name}  —  {sp.role}',
                    bg='#0d1017',
                    fg='#f1f5fa' if unlocked_flag else '#64748b',
                    font=('Microsoft JhengHei UI', 8),
                    anchor='w',
                    padx=4,
                    pady=3,
                ).grid(row=row_idx, column=3, sticky='ew', pady=1)


WA_SIX_COLOR_PRESET = [
    ('Skill_1', '1', '紅', (255, 0, 0), '#ef4444'),
    ('Skill_2', '2', '綠', (0, 255, 0), '#22c55e'),
    ('Skill_3', '3', '藍', (0, 0, 255), '#3b82f6'),
    ('Skill_4', '4', '黃', (255, 255, 0), '#eab308'),
    ('Skill_5', '5', '紫', (255, 0, 255), '#d946ef'),
    ('Skill_6', '6', '青', (0, 255, 255), '#06b6d4'),
]


def open_talent_guide_window(app):
    """開啟獨立的模擬天賦樹與配鍵引導視窗（13 個職業都有資料；找不到資料檔時才顯示盜賊示範）。"""
    import rogue_talent_guide
    rogue_talent_guide.open_rogue_talent_guide(app)


def open_wa_six_color_dialog(app):
    """Open a dark dialog to apply a single-coordinate 6-color WA block preset to Skill_1..Skill_6."""
    if app.is_running:
        app.log_msg('⚠️ 請先停止監控再套用 WA 色塊設定。')
        return

    # Pre-fill X/Y from Skill_1 if available
    init_x, init_y = 24, 194
    if hasattr(app, 'config_entries') and 'Skill_1' in app.config_entries:
        try:
            cx = int(app.config_entries['Skill_1']['x'].get().strip())
            cy = int(app.config_entries['Skill_1']['y'].get().strip())
            if cx > 0 and cy > 0:
                init_x, init_y = cx, cy
        except ValueError:
            pass

    ver = getattr(app, 'game_version', 'retail')
    lv = getattr(app, 'character_level', 20)
    info = spellbook.get_spells(ver, app.selected_class, app.selected_spec, lv, custom_path=_custom_spellbook_path(app))
    key_to_spell = {sp.key: sp.name for sp in info['unlocked']}

    win = tk.Toplevel(app.root)
    win.title('單點 6 色 WeakAuras 色塊一鍵設定')
    win.geometry('520x430')
    win.configure(bg='#11141b')
    win.transient(app.root)
    win.grab_set()
    try:
        from dashboard_layout import enable_dark_titlebar
        enable_dark_titlebar(win)
    except Exception:
        pass

    body = ttk.Frame(win, padding=16)
    body.pack(fill='both', expand=True)

    ttk.Label(
        body,
        text='🎨 單點 6 色 WA 色塊一鍵套用',
        foreground='#f59e0b',
        font=('Microsoft JhengHei UI', 12, 'bold'),
    ).pack(anchor='w', pady=(0, 4))
    ttk.Label(
        body,
        text='先用 F8 點一次遊戲裡 WA 色塊的座標，再按套用即可一次設定 Skill_1～Skill_6 的 RGB 純色與容差。',
        foreground='#94a3b8',
        wraplength=480,
        justify='left',
    ).pack(anchor='w', pady=(0, 12))

    # Coordinate + Tolerance row
    coord_row = ttk.Frame(body)
    coord_row.pack(fill='x', pady=(0, 10))
    x_var = tk.StringVar(value=str(init_x))
    y_var = tk.StringVar(value=str(init_y))
    tol_var = tk.StringVar(value='25')

    ttk.Label(coord_row, text='色塊座標 X：').pack(side='left')
    ttk.Entry(coord_row, textvariable=x_var, width=6).pack(side='left', padx=(2, 10))
    ttk.Label(coord_row, text='Y：').pack(side='left')
    ttk.Entry(coord_row, textvariable=y_var, width=6).pack(side='left', padx=(2, 14))
    ttk.Label(coord_row, text='容差：').pack(side='left')
    ttk.Entry(coord_row, textvariable=tol_var, width=5).pack(side='left', padx=(2, 0))

    # Color preview table
    table = tk.Frame(body, bg='#0d1017', highlightbackground='#333c50', highlightthickness=1, padx=10, pady=8)
    table.pack(fill='x', pady=(0, 10))
    for i, (node, key, cname, rgb, hex_c) in enumerate(WA_SIX_COLOR_PRESET):
        row = tk.Frame(table, bg='#0d1017')
        row.pack(fill='x', pady=3)
        tk.Label(row, text='  ', bg=hex_c, width=3).pack(side='left', padx=(0, 8))
        tk.Label(
            row,
            text=f'{node}（鍵 {key}）',
            bg='#0d1017',
            fg='#f1f5fa',
            font=('Microsoft JhengHei UI', 9, 'bold'),
            width=14,
            anchor='w',
        ).pack(side='left')
        tk.Label(
            row,
            text=f'{cname} RGB{rgb}',
            bg='#0d1017',
            fg='#94a3b8',
            font=('Consolas', 9),
            width=20,
            anchor='w',
        ).pack(side='left')
        spell_hint = key_to_spell.get(key, '（未解鎖／自訂）')
        tk.Label(
            row,
            text=spell_hint,
            bg='#0d1017',
            fg='#38bdf8' if key in key_to_spell else '#64748b',
            font=('Microsoft JhengHei UI', 9),
        ).pack(side='right')

    only_unlocked_var = tk.BooleanVar(value=False)
    ttk.Checkbutton(
        body,
        text='只啟用目前等級已解鎖的技能格（取消勾選則全部 6 格都啟用）',
        variable=only_unlocked_var,
    ).pack(anchor='w', pady=(2, 10))

    err_var = tk.StringVar(value='')
    ttk.Label(body, textvariable=err_var, foreground='#f87171').pack(anchor='w')

    def do_apply():
        try:
            px = int(x_var.get().strip())
            py = int(y_var.get().strip())
            tol = int(tol_var.get().strip())
            if px < 0 or py < 0 or not (1 <= tol <= 120):
                raise ValueError
        except ValueError:
            err_var.set('⚠️ 請輸入有效的非負座標與容差（1～120）。')
            return

        unlocked_nodes = {'Skill_' + sp.key for sp in info['unlocked']}
        only_unlocked = only_unlocked_var.get()

        for node, key, _cname, (r, g, b), _hex in WA_SIX_COLOR_PRESET:
            enable_flag = (node in unlocked_nodes) if only_unlocked else True
            patch = {
                'x': px,
                'y': py,
                'mode': 'color',
                'r': r,
                'g': g,
                'b': b,
                'tolerance': tol,
                'sample_mode': '3x3',
                'enabled': enable_flag,
            }
            if hasattr(app, 'editing_nodes') and node in app.editing_nodes:
                app.editing_nodes[node].update(patch)
            if hasattr(app, 'config_entries') and node in app.config_entries:
                for field in ('x', 'y'):
                    ent = app.config_entries[node].get(field)
                    if ent is not None:
                        ent.delete(0, tk.END)
                        ent.insert(0, str(patch[field]))
            if hasattr(app, 'node_vars') and node in app.node_vars:
                app.node_vars[node]['enabled'].set(enable_flag)
                app.node_vars[node]['mode'].set('color')

        if hasattr(app, 'refresh_node_visibility'):
            app.refresh_node_visibility()

        app.log_msg(
            f'🎨 已將單點 6 色 WA 色塊（X={px}, Y={py}, 容差={tol}）套用到 Skill_1～Skill_6！請按「儲存設定」寫入 Profile。'
        )
        win.destroy()

    btn_row = ttk.Frame(body)
    btn_row.pack(fill='x', pady=(8, 0))
    ttk.Button(btn_row, text='取消', command=win.destroy).pack(side='right', padx=(6, 0))
    ttk.Button(btn_row, text='✅ 套用至 Skill_1～Skill_6', style='Primary.TButton', command=do_apply).pack(side='right')


def open_spellbook_editor(app):
    """Open a dark dialog to customize & save the selected class/spec's default spell list."""
    if app.is_running:
        app.log_msg('⚠️ 請先停止監控再編輯技能表。')
        return

    ver = getattr(app, 'game_version', 'retail')
    cid = getattr(app, 'selected_class', 'hunter')
    sid = getattr(app, 'selected_spec', 'beast_mastery')
    cpath = _custom_spellbook_path(app)
    entries, is_custom = spellbook.get_raw_entries(ver, cid, sid, custom_path=cpath)
    reg = definition(cid)
    spec = spec_definition(cid, sid)
    ver_label = '正式服 12.1' if ver == 'retail' else '經典服'

    win = tk.Toplevel(app.root)
    win.title(f'編輯技能表預設 — {ver_label} {reg.name}（{spec.name}）')
    win.geometry('740x480')
    win.configure(bg='#11141b')
    win.transient(app.root)
    win.grab_set()
    try:
        from dashboard_layout import enable_dark_titlebar
        enable_dark_titlebar(win)
    except Exception:
        pass

    body = ttk.Frame(win, padding=14)
    body.pack(fill='both', expand=True)

    ttk.Label(
        body,
        text=f'✏️ {ver_label} {reg.name}（{spec.name}）技能表預設' + ('（目前為自訂）' if is_custom else '（目前為內建 12.1）'),
        foreground='#f59e0b',
        font=('Microsoft JhengHei UI', 11, 'bold'),
    ).pack(anchor='w', pady=(0, 4))
    ttk.Label(
        body,
        text='可依版本變動新增、修改或刪除技能；「順位」數字越小越優先施放。儲存後寫入 custom_spellbook.json。',
        foreground='#94a3b8',
    ).pack(anchor='w', pady=(0, 8))

    table_wrap = ttk.Frame(body)
    table_wrap.pack(fill='both', expand=True)

    headers = [('解鎖Lv', 0), ('按鍵', 1), ('技能名稱', 2), ('順位', 3), ('角色說明 / 備註', 4), ('', 5)]
    for text, col in headers:
        ttk.Label(table_wrap, text=text, font=('Microsoft JhengHei UI', 9, 'bold')).grid(row=0, column=col, sticky='w', padx=3, pady=(0, 4))
    table_wrap.columnconfigure(2, weight=1)
    table_wrap.columnconfigure(4, weight=2)

    row_records = []
    err_var = tk.StringVar(value='')

    def rebuild_grid():
        for idx, rec in enumerate(row_records, start=1):
            for col, w in enumerate(rec['widgets']):
                w.grid(row=idx, column=col, sticky='ew' if col in (2, 4) else 'w', padx=3, pady=2)

    def add_row(sp=None):
        if len(row_records) >= 10:
            err_var.set('每個專精最多支援 10 個技能列（鍵 1～0）。')
            return
        lv_v = tk.StringVar(value=str(sp.unlock_level if sp else 10))
        key_v = tk.StringVar(value=sp.key if sp else '1')
        name_v = tk.StringVar(value=sp.name if sp else '')
        prio_v = tk.StringVar(value=str(sp.priority if sp else 2))
        role_v = tk.StringVar(value=sp.role if sp else '')

        e_lv = ttk.Entry(table_wrap, textvariable=lv_v, width=5)
        c_key = ttk.Combobox(table_wrap, textvariable=key_v, values=list('1234567890'), state='readonly', width=4)
        e_name = ttk.Entry(table_wrap, textvariable=name_v, width=18)
        e_prio = ttk.Entry(table_wrap, textvariable=prio_v, width=4)
        e_role = ttk.Entry(table_wrap, textvariable=role_v, width=26)

        rec = {'lv': lv_v, 'key': key_v, 'name': name_v, 'prio': prio_v, 'role': role_v, 'widgets': []}

        def remove_this():
            if len(row_records) <= 1:
                err_var.set('至少需保留 1 個技能。')
                return
            for w in rec['widgets']:
                w.destroy()
            row_records.remove(rec)
            rebuild_grid()

        b_del = ttk.Button(table_wrap, text='✕', width=3, command=remove_this)
        rec['widgets'] = [e_lv, c_key, e_name, e_prio, e_role, b_del]
        row_records.append(rec)
        rebuild_grid()

    for sp in entries:
        add_row(sp)

    ttk.Label(body, textvariable=err_var, foreground='#f87171').pack(anchor='w', pady=(6, 4))

    def do_save():
        try:
            new_entries = []
            for rec in row_records:
                new_entries.append(spellbook.SpellEntry(
                    unlock_level=int(rec['lv'].get().strip()),
                    key=rec['key'].get().strip(),
                    name=rec['name'].get().strip(),
                    role=rec['role'].get().strip(),
                    priority=int(rec['prio'].get().strip()),
                ))
            spellbook.save_custom_spec_spells(ver, cid, sid, new_entries, path=cpath)
        except Exception as exc:
            err_var.set(str(exc))
            return
        refresh_spellbook(app)
        app.log_msg(f'💾 已儲存 {ver_label} {reg.name}（{spec.name}）自訂技能表預設（共 {len(new_entries)} 招）。')
        win.destroy()

    def do_reset():
        spellbook.reset_custom_spec_spells(ver, cid, sid, path=cpath)
        refresh_spellbook(app)
        app.log_msg(f'↩️ 已將 {ver_label} {reg.name}（{spec.name}）還原為內建 12.1 技能表預設。')
        win.destroy()

    btn_row = ttk.Frame(body)
    btn_row.pack(fill='x', pady=(6, 0))
    ttk.Button(btn_row, text='➕ 新增技能', command=lambda: add_row(None)).pack(side='left', padx=(0, 6))
    ttk.Button(btn_row, text='↩️ 還原內建 12.1 預設', command=do_reset).pack(side='left')
    ttk.Button(btn_row, text='取消', command=win.destroy).pack(side='right', padx=(6, 0))
    ttk.Button(btn_row, text='💾 儲存為專精預設', style='Primary.TButton', command=do_save).pack(side='right')


def _apply_default_slot_patch(app, name: str) -> bool:
    """Fill default action-bar coordinates for an uncalibrated (0,0) skill slot."""
    patch = spellbook.DEFAULT_ACTION_BAR_SLOTS.get(name)
    if not patch or not hasattr(app, 'editing_nodes') or name not in app.editing_nodes:
        return False
    node = app.editing_nodes[name]
    if node.get('x', 0) != 0 or node.get('y', 0) != 0:
        return False
    node.update(patch)
    if hasattr(app, 'config_entries') and name in app.config_entries:
        for key in ('x', 'y', 'threshold', 'min_delay', 'max_delay'):
            entry = app.config_entries[name][key]
            entry.delete(0, tk.END)
            entry.insert(0, str(node[key]))
    if hasattr(app, 'node_vars') and name in app.node_vars:
        app.node_vars[name]['mode'].set(node['mode'])
    return True


def apply_recommended_hotkeys(app, auto=False):
    """Apply unlocked spells' priority, enable Skill_1..6, and prefill uncalibrated default slots."""
    if app.is_running:
        app.log_msg('⚠️ 請先停止監控再套用建議快捷鍵。')
        return
    ver = getattr(app, 'game_version', 'retail')
    lv = getattr(app, 'character_level', 20)
    info = spellbook.get_spells(ver, app.selected_class, app.selected_spec, lv, custom_path=_custom_spellbook_path(app))
    # 統一快捷列分區（純群怪技能在第二排 S1~S3）：依分區後的第一排鍵位啟用，群怪順序也用分區後的鍵位
    import class_logic_presets as clp
    try:
        row1 = clp.build_spec_slots(app.selected_class, app.selected_spec, lv, version=ver)
        unlocked_nodes = {'Skill_' + str(x['key']) for x in row1 if lv >= int(x.get('unlock_level', 1))}
        aoe_priority = clp.aoe_zone_priority(app.selected_class, app.selected_spec, lv, ver)
    except Exception:
        unlocked_nodes = {'Skill_' + sp.key for sp in info['unlocked']}
        aoe_priority = info['recommended_aoe_priority']

    if hasattr(app, 'skill_priority_var'):
        # 預設技能順序固定為 1~0 順排，不再依天賦亂跳號，避免切換職業時搞混
        app.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))
    if hasattr(app, 'aoe_priority_var'):
        # 僅帶入建議的 AoE 嚴格白名單，保留使用者原先的熱鍵切換勾選狀態
        app.aoe_priority_var.set(aoe_mode.format_aoe_skill_priority(aoe_priority))

    prefilled = []
    for name in SKILL_PRIORITY:
        flag = name in unlocked_nodes
        if hasattr(app, 'editing_nodes') and name in app.editing_nodes:
            app.editing_nodes[name]['enabled'] = flag
        if hasattr(app, 'node_vars') and name in app.node_vars:
            app.node_vars[name]['enabled'].set(flag)
        if flag and _apply_default_slot_patch(app, name):
            prefilled.append(name)
    if hasattr(app, 'refresh_node_visibility'):
        app.refresh_node_visibility()

    summary = '、'.join(f"[{sp.key}]{sp.name}" for sp in info['unlocked'])
    slot_note = f"（已自動帶入 {len(prefilled)} 格預設動作列座標）" if prefilled else "（保留既有的 F8 採色座標）"
    prefix = '✨ 偵測到此專精尚未設定，已自動帶入' if auto else '⚡ 已套用'
    app.log_msg(
        f"{prefix} Lv.{info['level']} 建議鍵位與順位（單體 {info['recommended_priority']}｜AoE {info['recommended_aoe_priority']}）：{summary}{slot_note}。"
        "請按「儲存設定」寫入 Profile！"
    )


def step_level(app, delta: int):
    max_lv = spellbook.max_level_for(getattr(app, 'game_version', 'retail'))
    try:
        cur = int(app.level_var.get())
    except ValueError:
        cur = getattr(app, 'character_level', 20)
    nxt = max(1, min(max_lv, cur + delta))
    app.level_var.set(str(nxt))
    on_level_change(app)


def on_level_change(app):
    ver = getattr(app, 'game_version', 'retail')
    max_lv = spellbook.max_level_for(ver)
    try:
        lv = int(app.level_var.get().strip())
    except ValueError:
        lv = getattr(app, 'character_level', 20)
    lv = max(1, min(max_lv, lv))
    app.character_level = lv
    app.level_var.set(str(lv))
    _save_guide_state(app, ver, lv)
    _update_active_character_label(app)
    refresh_spellbook(app)
    class_logic_ui.refresh(app)


def on_version_change(app):
    ver = LABEL_TO_VERSION.get(app.version_var.get(), 'retail')
    app.game_version = ver
    max_lv = spellbook.max_level_for(ver)
    if hasattr(app, 'level_spin'):
        app.level_spin.config(to=max_lv)
    if app.character_level > max_lv:
        app.character_level = max_lv
        app.level_var.set(str(max_lv))

    avail = spellbook.available_classes(ver, CLASSES)
    app.class_combo.config(values=[c.name for c in avail])
    _save_guide_state(app, ver, app.character_level)

    # If currently selected class is not available in Classic (e.g. Demon Hunter), switch to Hunter
    if ver == 'classic' and not definition(app.selected_class).classic_available:
        request(app, 'hunter', 'beast_mastery')
    else:
        _update_active_character_label(app)
        refresh_spellbook(app)


def _update_active_character_label(app):
    reg = definition(app.selected_class)
    spec = spec_definition(reg.id, app.selected_spec)
    ver_short = '正式服' if getattr(app, 'game_version', 'retail') == 'retail' else '經典服'
    app.active_character_var.set(f"{ver_short} Lv.{getattr(app, 'character_level', 20)} · {reg.name} / {spec.name}")


def refresh(app, profile):
    app.selected_class = profile['selected_class']
    app.selected_spec = profile['selected_spec']
    reg = definition(app.selected_class)
    app.class_var.set(reg.name)
    app.spec_var.set(app.selected_spec)
    _update_active_character_label(app)
    if hasattr(app, 'push_lcd_identity'):
        app.push_lcd_identity()   # 切換職業／專精後同步 ESP32 中文身分畫面（UDP 未初始化時不送）

    for child in app.spec_buttons_frame.winfo_children():
        child.destroy()
    app.spec_buttons = {}
    for spec in reg.specs:
        button = ttk.Radiobutton(
            app.spec_buttons_frame,
            text=spec.name,
            variable=app.spec_var,
            value=spec.id,
            command=lambda cid=reg.id, sid=spec.id: request(app, cid, sid),
        )
        button.pack(side='left', padx=(0, 14))
        app.spec_buttons[spec.id] = button

    refresh_spellbook(app)
    class_logic_ui.refresh(app)


def request_class(app):
    reg = next(c for c in CLASSES.values() if c.name == app.class_var.get())
    return request(app, reg.id, reg.default_spec)


def request(app, class_id, spec_id):
    if app.is_running:
        app.class_var.set(definition(app.selected_class).name)
        app.spec_var.set(app.selected_spec)
        app.log_msg('請先停止 Monitor 再切換職業或專精')
        return False
    if (class_id, spec_id) == (app.selected_class, app.selected_spec):
        return True
    if not app.profile_guard():
        app.class_var.set(definition(app.selected_class).name)
        app.spec_var.set(app.selected_spec)
        return False
    try:
        # Stop F8 and destroy calibration context before selecting new data.
        app.capture_generation += 1
        if app.is_tracking:
            app.stop_tracking()
        else:
            app._hotkey_epoch += 1
        for name in ('node_editor', 'lcd_editor'):
            editor = getattr(app, name, None)
            window = getattr(editor, 'window', editor)
            if window is not None and window.winfo_exists():
                window.destroy()
        store.select_character(app.app_config_path, class_id, spec_id)
        app.profile_data = store.read(app.app_config_path)
        if not app.load_config_into_entries(show_log=False):
            raise ValueError('專精已儲存，但畫面載入失敗，請重新載入')
        app.capture_samples.clear()
        app.capture_target_var.set('Node_Target')
        app.on_capture_target_change()
        if hasattr(app, 'editing_nodes') and not any(app.editing_nodes.get(n, {}).get('enabled') for n in SKILL_PRIORITY):
            apply_recommended_hotkeys(app, auto=True)
        app.log_msg(app.active_character_var.get() + '；監控仍停止，UDP連線保持原樣。')
        return True
    except (OSError, ValueError, KeyError, TypeError) as exc:
        app.class_var.set(definition(app.selected_class).name)
        app.spec_var.set(app.selected_spec)
        app.log_msg('切換失敗：' + str(exc))
        return False
