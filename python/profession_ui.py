"""「⚒️ 專業輔助」UI 子分頁：全專業（採集／剝皮／附魔／珠寶／銘文／工程／製造／開箱）輔助集中管理。"""

from __future__ import annotations

from pathlib import Path
import tkinter as tk
from tkinter import ttk, messagebox, scrolledtext

import profession_assist as pa
import profile_store as store


def _send_via_app(app, cmd: dict):
    ctrl = getattr(app, 'controller', None)
    if ctrl is not None and hasattr(ctrl, 'send_command'):
        ctrl.send_command(cmd, source_node='Profession_Assist')


def _ensure_hw_ready(app) -> bool:
    if getattr(app, 'is_running', False):
        messagebox.showwarning('戰鬥監控執行中', '請先停止戰鬥監控再執行手動批量專業動作。', parent=getattr(app, 'root', None))
        return False
    ctrl = getattr(app, 'controller', None)
    if ctrl is None:
        return False
    if getattr(ctrl, 'output_mode', 'normal') != 'dry_run' and not getattr(ctrl, 'is_open', False):
        messagebox.showwarning('ESP32 尚未連線', '請先於「戰鬥主控台」初始化 ESP32 UDP 連線（或切到 Dry Run 測試）。', parent=getattr(app, 'root', None))
        return False
    return True


def build(app, parent: ttk.Frame | ttk.Notebook):
    """在頂層「⚒️ 生活專業」分頁建立全專業輔助介面並掛載變數到 app。"""
    if isinstance(parent, ttk.Notebook):
        tab = ttk.Frame(parent, padding=8)
        parent.add(tab, text='⚒️ 生活專業')
    else:
        tab = ttk.Frame(parent, padding=10)
        tab.pack(fill='both', expand=True)
    app.profession_tab = tab

    # ===== 區塊 1：採集系（戰後自動拾取／剝皮 ＋ 採礦／草藥採完上坐騎） =====
    gather_box = ttk.LabelFrame(tab, text='採集系（剝皮／採礦／草藥學 — 需於遊戲開啟「自動拾取」與「互動按鍵」）', padding=6)
    gather_box.pack(fill='x', pady=(0, 6))

    row1 = ttk.Frame(gather_box)
    row1.pack(fill='x', pady=(0, 4))
    app.prof_auto_loot_var = tk.BooleanVar(value=pa.DEFAULT_PROFESSION_ASSIST['auto_loot'])
    app.prof_auto_skin_var = tk.BooleanVar(value=pa.DEFAULT_PROFESSION_ASSIST['auto_skin'])
    ttk.Checkbutton(row1, text='打完怪脫戰自動拾取', variable=app.prof_auto_loot_var).pack(side='left', padx=(0, 14))
    ttk.Checkbutton(row1, text='拾取後順便自動剝皮', variable=app.prof_auto_skin_var).pack(side='left', padx=(0, 14))

    row2 = ttk.Frame(gather_box)
    row2.pack(fill='x', pady=(0, 4))
    app.prof_interact_key_var = tk.StringVar(value=pa.DEFAULT_PROFESSION_ASSIST['interact_key'])
    app.prof_skin_key_var = tk.StringVar(value=pa.DEFAULT_PROFESSION_ASSIST['skin_key'])
    app.prof_skin_attempts_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['skin_attempts']))
    app.prof_min_combat_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['min_combat_s']))

    ttk.Label(row2, text='互動鍵').pack(side='left', padx=(0, 4))
    ttk.Entry(row2, textvariable=app.prof_interact_key_var, width=5, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(row2, text='專用剝皮鍵(留空同互動)').pack(side='left', padx=(0, 4))
    ttk.Entry(row2, textvariable=app.prof_skin_key_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(row2, text='剝皮次數').pack(side='left', padx=(0, 4))
    ttk.Spinbox(row2, from_=1, to=5, textvariable=app.prof_skin_attempts_var, width=4).pack(side='left', padx=(0, 10))
    ttk.Label(row2, text='最少戰鬥(秒)').pack(side='left', padx=(0, 4))
    ttk.Entry(row2, textvariable=app.prof_min_combat_var, width=5, justify='center').pack(side='left')

    row3 = ttk.Frame(gather_box)
    row3.pack(fill='x', pady=(0, 4))
    app.prof_loot_delay_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['loot_delay_ms']))
    app.prof_skin_delay_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['skin_delay_ms']))
    app.prof_skin_interval_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['skin_interval_ms']))

    ttk.Label(row3, text='戰後等待(ms)').pack(side='left', padx=(0, 4))
    ttk.Entry(row3, textvariable=app.prof_loot_delay_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(row3, text='拾取→剝皮(ms)').pack(side='left', padx=(0, 4))
    ttk.Entry(row3, textvariable=app.prof_skin_delay_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(row3, text='多次剝皮間隔(ms)').pack(side='left', padx=(0, 4))
    ttk.Entry(row3, textvariable=app.prof_skin_interval_var, width=6, justify='center').pack(side='left')

    row_mount = ttk.Frame(gather_box)
    row_mount.pack(fill='x', pady=(2, 0))
    app.prof_mount_key_var = tk.StringVar(value=pa.DEFAULT_PROFESSION_ASSIST['mount_key'])
    app.prof_gather_cast_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['gather_cast_ms']))
    ttk.Label(row_mount, text='坐騎鍵(採礦/草)').pack(side='left', padx=(0, 4))
    ttk.Entry(row_mount, textvariable=app.prof_mount_key_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(row_mount, text='採集讀條(ms)').pack(side='left', padx=(0, 4))
    ttk.Entry(row_mount, textvariable=app.prof_gather_cast_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Button(row_mount, text='⛏️ 採集後自動上坐騎', command=lambda: trigger_gather_mount(app)).pack(side='left', padx=(0, 8))
    ttk.Button(row_mount, text='💾 儲存設定', style='Primary.TButton', command=lambda: save(app)).pack(side='right')

    # ===== 區塊 2：全專業批量加工／分解／開箱節拍器 =====
    batch_box = ttk.LabelFrame(tab, text='全專業批量節拍器（附魔分解／珠寶勘探／銘文研磨／工程拆料／裁縫／製造／開箱）', padding=6)
    batch_box.pack(fill='x', pady=(0, 4))

    b_row1 = ttk.Frame(batch_box)
    b_row1.pack(fill='x', pady=(0, 4))
    preset_labels = [v['label'] for v in pa.PROFESSION_PRESETS.values()]
    app._prof_label_to_id = {v['label']: k for k, v in pa.PROFESSION_PRESETS.items()}
    app.prof_batch_preset_var = tk.StringVar(value=pa.PROFESSION_PRESETS['enchanting']['label'])
    ttk.Label(b_row1, text='專業範本').pack(side='left', padx=(0, 4))
    cb = ttk.Combobox(b_row1, textvariable=app.prof_batch_preset_var, values=preset_labels, state='readonly', width=36)
    cb.pack(side='left', padx=(0, 8))
    cb.bind('<<ComboboxSelected>>', lambda _e: _on_preset_selected(app))
    ttk.Button(b_row1, text='📋 巨集範本與說明', command=lambda: show_preset_macro(app)).pack(side='left')

    b_row2 = ttk.Frame(batch_box)
    b_row2.pack(fill='x', pady=(0, 4))
    app.prof_batch_key_var = tk.StringVar(value=pa.DEFAULT_PROFESSION_ASSIST['batch_key'])
    app.prof_batch_count_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['batch_count']))
    app.prof_batch_interval_var = tk.StringVar(value=str(pa.DEFAULT_PROFESSION_ASSIST['batch_interval_ms']))
    ttk.Label(b_row2, text='執行按鍵').pack(side='left', padx=(0, 4))
    ttk.Entry(b_row2, textvariable=app.prof_batch_key_var, width=7, justify='center').pack(side='left', padx=(0, 10))
    ttk.Label(b_row2, text='次數上限(1~500)').pack(side='left', padx=(0, 4))
    ttk.Spinbox(b_row2, from_=1, to=500, textvariable=app.prof_batch_count_var, width=5).pack(side='left', padx=(0, 10))
    ttk.Label(b_row2, text='間隔(ms)').pack(side='left', padx=(0, 4))
    ttk.Entry(b_row2, textvariable=app.prof_batch_interval_var, width=6, justify='center').pack(side='left', padx=(0, 10))
    ttk.Button(b_row2, text='▶ 開始批量', style='Primary.TButton', command=lambda: start_batch(app)).pack(side='left', padx=(0, 6))
    ttk.Button(b_row2, text='■ 急停', command=lambda: stop_batch(app)).pack(side='left')

    app.prof_status_var = tk.StringVar(value='提示：重新進入戰鬥會立即中止剝皮；釣魚功能請切至上方「🎣 自動釣魚」分頁。')
    ttk.Label(tab, textvariable=app.prof_status_var, foreground='#38bdf8', wraplength=760, justify='left').pack(anchor='w')

    load(app)


def _selected_preset_id(app) -> str:
    lbl = getattr(app, 'prof_batch_preset_var', None)
    if lbl is None:
        return 'enchanting'
    return getattr(app, '_prof_label_to_id', {}).get(lbl.get(), 'enchanting')


def _on_preset_selected(app):
    pid = _selected_preset_id(app)
    info = pa.PROFESSION_PRESETS.get(pid)
    if not info:
        return
    app.prof_batch_interval_var.set(str(info['interval_ms']))
    app.prof_status_var.set(f"{info['label']}：{info['note']}")


def show_preset_macro(app):
    pid = _selected_preset_id(app)
    info = pa.PROFESSION_PRESETS.get(pid) or pa.PROFESSION_PRESETS['enchanting']
    win = tk.Toplevel(getattr(app, 'root', None))
    win.title(f"巨集範本：{info['label']}")
    win.geometry('540x240')
    ttk.Label(win, text=info['note'], wraplength=500, justify='left').pack(anchor='w', padx=10, pady=(10, 4))
    txt = scrolledtext.ScrolledText(win, height=7, font=('Consolas', 10))
    txt.pack(fill='both', expand=True, padx=10, pady=4)
    txt.insert('1.0', info['macro'])

    def copy_it():
        win.clipboard_clear()
        win.clipboard_append(info['macro'])
        app.prof_status_var.set(f"已複製【{info['label']}】巨集到剪貼簿！")

    ttk.Button(win, text='📋 複製巨集內容', command=copy_it).pack(pady=(2, 10))


def trigger_gather_mount(app):
    if not _ensure_hw_ready(app):
        return
    cfg = save(app, quiet=True)
    app.prof_status_var.set(f"已啟動採集 ({cfg['interact_key']}) → 上坐騎 ({cfg['mount_key'] or '未設'})...")

    def done_cb(msg: str):
        root = getattr(app, 'root', None)
        if root is not None:
            root.after(0, lambda: app.prof_status_var.set(msg))

    pa.run_gather_and_mount(
        lambda cmd: _send_via_app(app, cmd),
        cfg['interact_key'],
        cfg['mount_key'],
        cfg['gather_cast_ms'],
        on_done=done_cb,
    )


def start_batch(app):
    if not _ensure_hw_ready(app):
        return
    cfg = save(app, quiet=True)
    runner = getattr(app, '_prof_batch_runner', None)
    if runner is not None and runner.running:
        messagebox.showinfo('執行中', '批量節拍器已在執行中，若要重設請先按「■ 急停」。', parent=getattr(app, 'root', None))
        return

    def on_prog(done: int, total: int, finished: bool):
        root = getattr(app, 'root', None)
        txt = f"批量執行完成：{done}/{total} 次" if finished else f"批量執行中：{done}/{total} 次..."
        if root is not None:
            root.after(0, lambda t=txt: app.prof_status_var.set(t))

    runner = pa.BatchCraftRunner(lambda cmd: _send_via_app(app, cmd), on_progress=on_prog)
    app._prof_batch_runner = runner
    runner.start(cfg['batch_key'], cfg['batch_count'], cfg['batch_interval_ms'])


def stop_batch(app):
    runner = getattr(app, '_prof_batch_runner', None)
    if runner is not None:
        runner.stop()
        app.prof_status_var.set('已急停批量專業節拍器。')


def collect(app) -> dict:
    """收集目前畫面上使用者填寫的專業輔助設定並驗證。"""
    raw = {
        'auto_loot': bool(app.prof_auto_loot_var.get()),
        'auto_skin': bool(app.prof_auto_skin_var.get()),
        'interact_key': app.prof_interact_key_var.get(),
        'skin_key': app.prof_skin_key_var.get(),
        'loot_delay_ms': app.prof_loot_delay_var.get(),
        'skin_delay_ms': app.prof_skin_delay_var.get(),
        'skin_interval_ms': app.prof_skin_interval_var.get(),
        'skin_attempts': app.prof_skin_attempts_var.get(),
        'min_combat_s': app.prof_min_combat_var.get(),
        'mount_key': app.prof_mount_key_var.get() if hasattr(app, 'prof_mount_key_var') else '',
        'gather_cast_ms': app.prof_gather_cast_var.get() if hasattr(app, 'prof_gather_cast_var') else 2400,
        'batch_preset': _selected_preset_id(app),
        'batch_key': app.prof_batch_key_var.get() if hasattr(app, 'prof_batch_key_var') else '0',
        'batch_count': app.prof_batch_count_var.get() if hasattr(app, 'prof_batch_count_var') else 20,
        'batch_interval_ms': app.prof_batch_interval_var.get() if hasattr(app, 'prof_batch_interval_var') else 2200,
    }
    return pa.validate(raw)


def load(app):
    """從目前 Profile 載入專業輔助設定到介面。"""
    if not hasattr(app, 'prof_auto_loot_var'):
        return
    try:
        active = store.active(Path(app.app_config_path))
        cfg = pa.validate(active.get('profession_assist'))
    except Exception:
        cfg = pa.validate(None)
    app.prof_auto_loot_var.set(cfg['auto_loot'])
    app.prof_auto_skin_var.set(cfg['auto_skin'])
    app.prof_interact_key_var.set(cfg['interact_key'])
    app.prof_skin_key_var.set(cfg['skin_key'])
    app.prof_loot_delay_var.set(str(cfg['loot_delay_ms']))
    app.prof_skin_delay_var.set(str(cfg['skin_delay_ms']))
    app.prof_skin_interval_var.set(str(cfg['skin_interval_ms']))
    app.prof_skin_attempts_var.set(str(cfg['skin_attempts']))
    app.prof_min_combat_var.set(str(cfg['min_combat_s']))
    if hasattr(app, 'prof_mount_key_var'):
        app.prof_mount_key_var.set(cfg['mount_key'])
        app.prof_gather_cast_var.set(str(cfg['gather_cast_ms']))
        preset = pa.PROFESSION_PRESETS.get(cfg['batch_preset']) or pa.PROFESSION_PRESETS['enchanting']
        app.prof_batch_preset_var.set(preset['label'])
        app.prof_batch_key_var.set(cfg['batch_key'])
        app.prof_batch_count_var.set(str(cfg['batch_count']))
        app.prof_batch_interval_var.set(str(cfg['batch_interval_ms']))
    app.runtime_profession_assist = cfg


def save(app, quiet: bool = False) -> dict:
    """儲存專業輔助設定至目前 Profile 並熱更新執行中的偵測器。"""
    cfg = collect(app)
    store.update_active(Path(app.app_config_path), {'profession_assist': cfg})
    app.runtime_profession_assist = cfg
    det = getattr(app, 'detector', None)
    if det is not None and hasattr(det, 'profession_assist'):
        det.profession_assist.update_config(cfg)
    msg = (
        f"已儲存專業輔助：拾取={'開' if cfg['auto_loot'] else '關'}、"
        f"剝皮={'開' if cfg['auto_skin'] else '關'}（互動鍵={cfg['interact_key']}）"
    )
    if hasattr(app, 'prof_status_var'):
        app.prof_status_var.set(msg)
    if hasattr(app, 'log_msg') and not quiet:
        app.log_msg('⚒️ ' + msg)
    return cfg
