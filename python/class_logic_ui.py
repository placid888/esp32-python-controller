"""動態「職業與專精邏輯」子分頁：依目前選取的職業、專精與等級只顯示對應設定，完全隔離其他職業。

- 獵人既有控制項（鋒銳射擊僅野獸控制顯示；獵人印記僅獵人顯示）的 Tk 變數全程保留以相容既有存檔讀寫，
  但切換到非獵人職業或不同專精時會自動隱藏框架，不干擾畫面。
- 全 13 職業 × 40 專精（含盜賊 Lv.1~9 新手期）皆可在此調整專屬參數並一鍵聯動 Python 與遊戲 /eab 色塊。
"""

from __future__ import annotations

from pathlib import Path
import tkinter as tk
from tkinter import ttk, messagebox

import class_logic_presets as presets
import class_registry
import profile_store as store
from mark_icon import DEFAULT_ICON_ROI, DEFAULT_ICON_SIZE, DEFAULT_ICON_THRESHOLD


def build(
    app,
    notebook: ttk.Notebook,
    *,
    barbed_labels: dict[str, str],
    mark_labels: dict[str, str],
    mark_detect_labels: dict[str, str],
    skill_priority: list[str],
):
    """建立第 4 個子分頁（動態職業＋專精邏輯）並掛載到 app。"""
    tab = ttk.Frame(notebook, padding=8)
    notebook.add(tab, text='🗡️ 職業與專精邏輯')

    app.class_logic_tab = tab
    app._class_logic_vars = {}
    app._class_logic_current_key = None

    # 1. 頂部摘要（依目前職業／專精／等級自動更新）
    app.class_logic_summary_var = tk.StringVar(value='')
    summary_label = ttk.Label(
        tab,
        textvariable=app.class_logic_summary_var,
        foreground='#93c5fd',
        wraplength=760,
        justify='left',
    )
    summary_label.pack(anchor='w', fill='x', pady=(0, 6))
    # 說明文字跟著分頁寬度換行（視窗比 760 窄時原本會被切掉）
    tab.bind('<Configure>', lambda e: summary_label.configure(wraplength=max(200, e.width - 24)), add='+')

    # 2. 動態專屬控制項容器（切換職業／專精／等級時重建內容）
    app.class_logic_dynamic_frame = ttk.Frame(tab)
    app.class_logic_dynamic_frame.pack(fill='x', pady=(0, 6))

    # 3. 一鍵聯動按鈕與結果狀態列
    action_row = ttk.Frame(tab)
    action_row.pack(fill='x', pady=(2, 6))
    ttk.Button(
        action_row,
        text='🔄 套用本專精循環並同步遊戲 /eab 色塊',
        style='Primary.TButton',
        command=lambda: apply_and_sync(app),
    ).pack(side='left', padx=(0, 6))
    ttk.Button(
        action_row,
        text='🧮 技能計算／一鍵套用最佳順序',
        command=lambda: __import__('skill_calc_ui').open_skill_calc(app),
    ).pack(side='left', padx=(0, 6))
    ttk.Button(
        action_row,
        text='🎮 視覺化 20 格技能條與巨集',
        style='Gold.TButton',
        command=lambda: __import__('action_bar_designer_ui').open_action_bar_designer(app),
    ).pack(side='left', padx=(0, 10))
    app.class_logic_status_var = tk.StringVar(
        value='按下後會自動設定已解鎖輸出鍵並寫入遊戲 /eab 色塊規則，遊戲會跳出重新載入確認，按下即生效。'
    )
    ttk.Label(
        action_row,
        textvariable=app.class_logic_status_var,
        foreground='#38bdf8',
        wraplength=520,
        justify='left',
    ).pack(side='left', fill='x', expand=True)

    # 4. 獵人專屬區塊（保留所有既有 Tk 變數，但僅在選到獵人／野獸控制時 pack 顯示）
    app.hunter_barbed_frame = ttk.LabelFrame(tab, text='野獸控制專用：鋒銳射擊節奏', padding=6)
    barbed_row = ttk.Frame(app.hunter_barbed_frame)
    barbed_row.pack(fill='x', pady=(0, 4))
    ttk.Label(barbed_row, text='鋒銳射擊').pack(side='left', padx=(0, 6))
    app.barbed_mode_var = tk.StringVar(value=barbed_labels['custom'])
    app.barbed_mode_combo = ttk.Combobox(
        barbed_row,
        textvariable=app.barbed_mode_var,
        values=tuple(barbed_labels.values()),
        state='readonly',
        width=24,
    )
    app.barbed_mode_combo.pack(side='left', fill='x', expand=True, padx=(0, 6))
    app.barbed_mode_combo.bind('<<ComboboxSelected>>', lambda _e: app.apply_barbed_preset(auto=True))
    app.barbed_skill_var = tk.StringVar(value='Skill_3')
    app.barbed_skill_combo = ttk.Combobox(
        barbed_row,
        textvariable=app.barbed_skill_var,
        values=skill_priority,
        state='readonly',
        width=7,
    )
    app.barbed_skill_combo.pack(side='left', padx=(0, 6))
    ttk.Button(barbed_row, text='套用', command=app.apply_barbed_preset).pack(side='left')
    app.boost_status_var = tk.StringVar(value='')
    ttk.Label(app.hunter_barbed_frame, textvariable=app.boost_status_var, foreground='#38bdf8').pack(anchor='w')

    app.hunter_mark_frame = ttk.LabelFrame(tab, text='獵人專用：獵人印記偵測', padding=6)
    mark_row = ttk.Frame(app.hunter_mark_frame)
    mark_row.pack(fill='x')
    ttk.Label(mark_row, text='獵人印記').pack(side='left', padx=(0, 6))
    app.hunter_mark_mode_var = tk.StringVar(value=mark_labels['off'])
    app.hunter_mark_combo = ttk.Combobox(
        mark_row,
        textvariable=app.hunter_mark_mode_var,
        values=tuple(mark_labels.values()),
        state='readonly',
        width=14,
    )
    app.hunter_mark_combo.pack(side='left', padx=(0, 8))
    ttk.Label(mark_row, text='鍵').pack(side='left', padx=(0, 4))
    app.hunter_mark_key_var = tk.StringVar(value='3')
    ttk.Entry(mark_row, textvariable=app.hunter_mark_key_var, width=4).pack(side='left', padx=(0, 8))
    ttk.Label(mark_row, text='重試ms').pack(side='left', padx=(0, 4))
    app.hunter_mark_retry_var = tk.StringVar(value='500')
    ttk.Entry(mark_row, textvariable=app.hunter_mark_retry_var, width=6).pack(side='left', padx=(0, 8))
    ttk.Label(mark_row, text='上限(次)').pack(side='left', padx=(0, 4))
    app.hunter_mark_max_attempts_var = tk.StringVar(value='2')
    ttk.Entry(mark_row, textvariable=app.hunter_mark_max_attempts_var, width=3).pack(side='left')

    mark_detect_row = ttk.Frame(app.hunter_mark_frame)
    mark_detect_row.pack(fill='x', pady=(6, 0))
    ttk.Label(mark_detect_row, text='印記偵測').pack(side='left', padx=(0, 6))
    app.hunter_mark_detect_var = tk.StringVar(value=mark_detect_labels['both'])
    app.hunter_mark_detect_combo = ttk.Combobox(
        mark_detect_row,
        textvariable=app.hunter_mark_detect_var,
        values=tuple(mark_detect_labels.values()),
        state='readonly',
        width=21,
    )
    app.hunter_mark_detect_combo.pack(side='left', padx=(0, 10))
    ttk.Label(mark_detect_row, text='門檻').pack(side='left', padx=(0, 4))
    app.hunter_mark_icon_threshold_var = tk.StringVar(value=str(DEFAULT_ICON_THRESHOLD))
    ttk.Entry(mark_detect_row, textvariable=app.hunter_mark_icon_threshold_var, width=5).pack(side='left', padx=(0, 10))
    ttk.Label(mark_detect_row, text='圖示px').pack(side='left', padx=(0, 4))
    app.hunter_mark_icon_size_var = tk.StringVar(value=str(DEFAULT_ICON_SIZE))
    ttk.Entry(mark_detect_row, textvariable=app.hunter_mark_icon_size_var, width=4).pack(side='left')

    mark_roi_row = ttk.Frame(app.hunter_mark_frame)
    mark_roi_row.pack(fill='x', pady=(4, 0))
    ttk.Label(mark_roi_row, text='目標減益區 L,T,W,H').pack(side='left', padx=(0, 6))
    app.hunter_mark_icon_roi_var = tk.StringVar(value=DEFAULT_ICON_ROI)
    ttk.Entry(mark_roi_row, textvariable=app.hunter_mark_icon_roi_var, width=18).pack(side='left', padx=(0, 8))
    ttk.Button(
        mark_roi_row,
        text='測試圖示偵測',
        width=12,
        command=lambda: app.test_hunter_mark_icon(hide_window=True),
    ).pack(side='left', padx=(0, 8))
    app.mark_icon_test_var = tk.StringVar(value='尚未測試')
    ttk.Label(mark_roi_row, textvariable=app.mark_icon_test_var, foreground='#94a3b8').pack(side='left')

    refresh(app)


def _saved_knobs_for(app, class_id: str, spec_id: str, level: int) -> dict:
    """從目前 Profile 讀取該專精儲存過的邏輯參數。"""
    try:
        active = store.active(Path(app.app_config_path))
        logic_map = active.get('class_logic') or {}
    except Exception:
        logic_map = {}
    key = f'{class_id}.starter' if presets.is_rogue_starter(class_id, level) else f'{class_id}.{spec_id}'
    return presets.validate_knob_values(class_id, spec_id, logic_map.get(key), level)


def collect_current_knobs(app) -> dict:
    """收集目前畫面上使用者調整的專精參數值。"""
    cid = getattr(app, 'selected_class', 'rogue')
    sid = getattr(app, 'selected_spec', 'outlaw')
    lv = int(getattr(app, 'character_level', 1) or 1)
    choice_maps = getattr(app, '_class_logic_choice_maps', {})
    raw = {}
    for k, var in getattr(app, '_class_logic_vars', {}).items():
        try:
            v = var.get()
            if k in choice_maps:
                v = choice_maps[k].get(v, v)
            raw[k] = v
        except Exception:
            pass
    return presets.validate_knob_values(cid, sid, raw, lv)


def refresh(app):
    """依目前職業、專精與等級刷新分頁標題與顯示區塊（完全隱藏其他職業／專精元件）。"""
    tab = getattr(app, 'class_logic_tab', None)
    nb = getattr(app, 'combat_subtabs', None)
    if tab is None or nb is None:
        return

    cid = getattr(app, 'selected_class', 'rogue')
    if cid not in class_registry.CLASSES:
        cid = 'rogue'
    cdef = class_registry.definition(cid)
    sid = getattr(app, 'selected_spec', cdef.default_spec)
    if sid not in {s.id for s in cdef.specs}:
        sid = cdef.default_spec
    sdef = class_registry.spec_definition(cid, sid)
    lv = max(1, min(90, int(getattr(app, 'character_level', 1) or 1)))

    defn = presets.get_spec_logic(cid, sid, lv)
    icon = presets.CLASS_ICONS.get(cid, '⚙️')
    spec_title = f'新手Lv.{lv}' if presets.is_rogue_starter(cid, lv) else sdef.name
    try:
        nb.tab(tab, text=f'{icon} {cdef.name}・{spec_title}')
    except Exception:
        pass

    app.class_logic_summary_var.set(presets.summary_text(cid, sid, lv))

    # 僅在需要切換專精結構時重建動態控制項，避免重複閃爍
    view_key = (cid, 'starter' if presets.is_rogue_starter(cid, lv) else sid)
    if getattr(app, '_class_logic_current_key', None) != view_key:
        app._class_logic_current_key = view_key
        for child in app.class_logic_dynamic_frame.winfo_children():
            child.destroy()
        app._class_logic_vars = {}
        saved = _saved_knobs_for(app, cid, sid, lv)

        if not defn.knobs:
            ttk.Label(
                app.class_logic_dynamic_frame,
                text='此專精無需額外資源門檻，直接點下方按鈕即可同步 1~0 技能與 /eab 色塊。',
                foreground='#94a3b8',
            ).pack(anchor='w', pady=2)
        else:
            int_row = None
            app._class_logic_choice_maps = {}
            for knob in defn.knobs:
                if knob.kind == 'int':
                    if int_row is None:
                        int_row = ttk.Frame(app.class_logic_dynamic_frame)
                        int_row.pack(fill='x', pady=(0, 4))
                    var = tk.StringVar(value=str(saved.get(knob.key, knob.default)))
                    app._class_logic_vars[knob.key] = var
                    ttk.Label(int_row, text=knob.label).pack(side='left', padx=(0, 4))
                    ttk.Spinbox(
                        int_row,
                        from_=knob.min_val,
                        to=knob.max_val,
                        textvariable=var,
                        width=4,
                    ).pack(side='left', padx=(0, 3))
                    if knob.unit:
                        ttk.Label(int_row, text=knob.unit, foreground='#94a3b8').pack(side='left', padx=(0, 12))
                elif knob.kind == 'choice':
                    crow = ttk.Frame(app.class_logic_dynamic_frame)
                    crow.pack(fill='x', pady=(2, 2))
                    ttk.Label(crow, text=knob.label + '：').pack(side='left', padx=(0, 6))
                    val_to_lbl = {v: lbl for v, lbl in knob.choices}
                    lbl_to_val = {lbl: v for v, lbl in knob.choices}
                    cur_val = str(saved.get(knob.key, knob.default))
                    cur_lbl = val_to_lbl.get(cur_val, knob.choices[0][1] if knob.choices else cur_val)
                    var = tk.StringVar(value=cur_lbl)
                    app._class_logic_vars[knob.key] = var
                    app._class_logic_choice_maps[knob.key] = lbl_to_val
                    ttk.Combobox(
                        crow,
                        textvariable=var,
                        values=[lbl for _, lbl in knob.choices],
                        state='readonly',
                        width=42,
                    ).pack(side='left', padx=(0, 4))
                else:
                    var = tk.BooleanVar(value=bool(saved.get(knob.key, knob.default)))
                    app._class_logic_vars[knob.key] = var
                    ttk.Checkbutton(
                        app.class_logic_dynamic_frame,
                        text=knob.label,
                        variable=var,
                    ).pack(anchor='w', pady=1)

    # 嚴格隔離獵人專屬區塊：非獵人不顯示；射擊／生存不顯示獸王專屬鋒銳射擊
    app.hunter_barbed_frame.pack_forget()
    app.hunter_mark_frame.pack_forget()
    if defn.show_hunter_barbed:
        app.hunter_barbed_frame.pack(fill='x', pady=(4, 4))
    if defn.show_hunter_mark:
        app.hunter_mark_frame.pack(fill='x', pady=(4, 0))


def apply_and_sync(app):
    """套用目前專精邏輯到 Python Profile，並同步寫出遊戲 ESP32AssistBlocks_Pending.lua。"""
    cid = getattr(app, 'selected_class', 'rogue')
    sid = getattr(app, 'selected_spec', class_registry.definition(cid).default_spec)
    lv = max(1, min(90, int(getattr(app, 'character_level', 1) or 1)))
    ver = getattr(app, 'game_version', 'retail')
    knobs = collect_current_knobs(app)
    try:
        res = presets.apply_class_logic_and_sync(app, cid, sid, lv, knobs, version=ver)
    except Exception as exc:
        messagebox.showerror('套用失敗', str(exc), parent=getattr(app, 'root', None))
        return

    keys_txt = '、'.join(res['enabled_keys']) if res['enabled_keys'] else '無（該等級尚無已解鎖輸出鍵）'
    rk = res.get('reflex_keys') or {}
    if rk:
        keys_txt += '；反射守護：' + '、'.join(
            f"{'斷法' if k == 'interrupt_key' else '保命'}鍵 {v}" for k, v in sorted(rk.items()))
    if res['pending_path']:
        msg = (
            f"已套用【{res['title']}】！Python 已啟用鍵：{keys_txt}；"
            f"已寫入 {res['rule_count']} 條 /eab 色塊規則。"
        )
        import game_reload
        if game_reload.request_game_reload(app, '職業邏輯套用'):
            msg += '切回遊戲會跳出「重新載入」確認視窗，按「立即重新載入」後自動生效。'
        else:
            msg += 'ESP32 沒連線：請在遊戲輸入 /reload 並點「套用」。'
    else:
        msg = (
            f"Python 已套用【{res['title']}】（啟用鍵：{keys_txt}），"
            f"但尚未同步到魔獸插件：{res['pending_error']}"
        )
    import game_bindings
    bind_txt = game_bindings.describe_bindings(res)
    if bind_txt and res['pending_path']:
        msg += ' ' + bind_txt
    app.class_logic_status_var.set(msg)
    if hasattr(app, 'log_msg'):
        app.log_msg(msg)
