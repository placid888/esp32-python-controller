"""「💓 心跳與緊急反射」設定分頁。

兩組設定都存在 profile 的 global（每個角色一份，換職業／專精共用）：
- heartbeat_guard：插件 v4.1 心跳色塊停止閃爍時，暫停所有送鍵。
- reflex_guard：自身低血量保命、目標施法自動斷法（優先於驅散與一般輸出）。

這個模組只處理介面欄位 ↔ 設定物件；驗證規則在 heartbeat_guard.py 與 reflex_guard.py。
"""
import copy
import tkinter as tk
from tkinter import ttk

import heartbeat_guard
import reflex_guard

_REFLEX_PARTS = (
    ('lowhp', '🩸 自身低血量保命'),
    ('interrupt', '✋ 目標施法自動斷法'),
)
_SAMPLE_MODES = ('single_pixel', '3x3', '5x5')


def _int(var, label):
    text = var.get().strip()
    try:
        return int(text)
    except ValueError:
        raise ValueError(f'{label}必須是整數（目前是「{text}」）') from None


def _entry(row, label, var, width):
    ttk.Label(row, text=label).pack(side='left', padx=(0, 3))
    ttk.Entry(row, textvariable=var, width=width).pack(side='left', padx=(0, 8))


def build(app, notebook):
    tab = ttk.Frame(notebook, padding=8)
    notebook.add(tab, text='💓 心跳與緊急反射')

    # --- 插件心跳 ---
    hb = ttk.LabelFrame(tab, text='插件心跳（需要 ESP32AssistBlocks v4.1）', padding=6)
    hb.pack(fill='x')
    d = heartbeat_guard.DEFAULT_HEARTBEAT_GUARD
    row = ttk.Frame(hb)
    row.pack(fill='x')
    app.hb_enabled_var = tk.BooleanVar(value=d['enabled'])
    ttk.Checkbutton(row, text='心跳停止時暫停所有送鍵（建議開啟）', variable=app.hb_enabled_var).pack(side='left', padx=(0, 10))
    app.hb_x_var = tk.StringVar(value=str(d['x']))
    app.hb_y_var = tk.StringVar(value=str(d['y']))
    app.hb_timeout_var = tk.StringVar(value=str(d['timeout_ms']))
    _entry(row, 'X', app.hb_x_var, 6)
    _entry(row, 'Y', app.hb_y_var, 6)
    _entry(row, '逾時ms', app.hb_timeout_var, 6)

    row2 = ttk.Frame(hb)
    row2.pack(fill='x', pady=(4, 0))
    ttk.Button(row2, text='測試心跳', width=10, command=lambda: test_heartbeat(app)).pack(side='left', padx=(0, 8))
    app.hb_test_var = tk.StringVar(value='尚未測試')
    ttk.Label(row2, textvariable=app.hb_test_var, foreground='#94a3b8').pack(side='left', padx=(0, 10))
    ttk.Label(hb, text='座標就是遊戲內 /eab 色塊清單「心跳閃爍」那一列顯示的 (X, Y)。測試時本視窗會暫時隱藏 1 秒。',
              foreground='#38bdf8').pack(anchor='w', pady=(4, 0))

    # --- 緊急反射層 ---
    rf = ttk.LabelFrame(tab, text='緊急反射層（優先於驅散與一般輸出；色塊來自 /eab 第一排）', padding=6)
    rf.pack(fill='x', pady=(8, 0))
    r = reflex_guard.DEFAULT_REFLEX_GUARD
    app.reflex_vars = {}
    for prefix, title in _REFLEX_PARTS:
        v = {
            'enabled': tk.BooleanVar(value=r[f'{prefix}_enabled']),
            'key': tk.StringVar(value=r[f'{prefix}_key']),
            'x': tk.StringVar(value=str(r[f'{prefix}_x'])),
            'y': tk.StringVar(value=str(r[f'{prefix}_y'])),
            'rgb': tk.StringVar(value=f"{r[f'{prefix}_r']},{r[f'{prefix}_g']},{r[f'{prefix}_b']}"),
            'tolerance': tk.StringVar(value=str(r[f'{prefix}_tolerance'])),
            'cooldown_ms': tk.StringVar(value=str(r[f'{prefix}_cooldown_ms'])),
        }
        app.reflex_vars[prefix] = v
        line = ttk.Frame(rf)
        line.pack(fill='x', pady=(0, 4))
        ttk.Checkbutton(line, text=title, variable=v['enabled'], width=18).pack(side='left', padx=(0, 6))
        _entry(line, '按鍵', v['key'], 6)
        _entry(line, 'X', v['x'], 5)
        _entry(line, 'Y', v['y'], 5)
        _entry(line, 'RGB', v['rgb'], 11)
        _entry(line, '誤差', v['tolerance'], 4)
        _entry(line, '冷卻ms', v['cooldown_ms'], 6)
    common = ttk.Frame(rf)
    common.pack(fill='x')
    ttk.Label(common, text='取樣').pack(side='left', padx=(0, 3))
    app.reflex_sample_var = tk.StringVar(value=r['sample_mode'])
    ttk.Combobox(common, textvariable=app.reflex_sample_var, values=_SAMPLE_MODES, state='readonly', width=11).pack(side='left', padx=(0, 8))
    app.reflex_ratio_var = tk.StringVar(value=str(r['match_ratio']))
    _entry(common, '符合比例', app.reflex_ratio_var, 5)
    ttk.Label(rf, text='按下「儲存設定」後生效。兩者都觸發時，低血量保命優先。',
              foreground='#38bdf8').pack(anchor='w', pady=(4, 0))
    return tab


def load(app, profile):
    """把 profile 的設定填進欄位，並記錄成執行中設定。"""
    hb = heartbeat_guard.validate(profile.get('heartbeat_guard'))
    rg = reflex_guard.validate(profile.get('reflex_guard'))
    app.runtime_heartbeat_guard = hb
    app.runtime_reflex_guard = rg
    if not hasattr(app, 'hb_enabled_var'):
        return
    app.hb_enabled_var.set(hb['enabled'])
    app.hb_x_var.set(str(hb['x']))
    app.hb_y_var.set(str(hb['y']))
    app.hb_timeout_var.set(str(hb['timeout_ms']))
    for prefix, _ in _REFLEX_PARTS:
        v = app.reflex_vars[prefix]
        v['enabled'].set(rg[f'{prefix}_enabled'])
        v['key'].set(rg[f'{prefix}_key'])
        v['x'].set(str(rg[f'{prefix}_x']))
        v['y'].set(str(rg[f'{prefix}_y']))
        v['rgb'].set(f"{rg[f'{prefix}_r']},{rg[f'{prefix}_g']},{rg[f'{prefix}_b']}")
        v['tolerance'].set(str(rg[f'{prefix}_tolerance']))
        v['cooldown_ms'].set(str(rg[f'{prefix}_cooldown_ms']))
    app.reflex_sample_var.set(rg['sample_mode'])
    app.reflex_ratio_var.set(str(rg['match_ratio']))


def edited_heartbeat(app):
    base = copy.deepcopy(getattr(app, 'runtime_heartbeat_guard', heartbeat_guard.DEFAULT_HEARTBEAT_GUARD))
    if not hasattr(app, 'hb_enabled_var'):
        return heartbeat_guard.validate(base)
    base.update(
        enabled=bool(app.hb_enabled_var.get()),
        x=_int(app.hb_x_var, '心跳 X '),
        y=_int(app.hb_y_var, '心跳 Y '),
        timeout_ms=_int(app.hb_timeout_var, '心跳逾時 '),
    )
    return heartbeat_guard.validate(base)


def edited_reflex(app):
    base = copy.deepcopy(getattr(app, 'runtime_reflex_guard', reflex_guard.DEFAULT_REFLEX_GUARD))
    if not hasattr(app, 'reflex_vars'):
        return reflex_guard.validate(base)
    for prefix, title in _REFLEX_PARTS:
        v = app.reflex_vars[prefix]
        name = title.split(' ', 1)[-1]
        rgb = [p.strip() for p in v['rgb'].get().split(',') if p.strip()]
        if len(rgb) != 3:
            raise ValueError(f'{name} RGB 格式需為 R,G,B（例如 255,0,128）')
        try:
            r, g, b = (int(p) for p in rgb)
        except ValueError:
            raise ValueError(f'{name} RGB 必須是整數') from None
        base.update({
            f'{prefix}_enabled': bool(v['enabled'].get()),
            f'{prefix}_key': v['key'].get().strip(),
            f'{prefix}_x': _int(v['x'], f'{name} X '),
            f'{prefix}_y': _int(v['y'], f'{name} Y '),
            f'{prefix}_r': r, f'{prefix}_g': g, f'{prefix}_b': b,
            f'{prefix}_tolerance': _int(v['tolerance'], f'{name}誤差 '),
            f'{prefix}_cooldown_ms': _int(v['cooldown_ms'], f'{name}冷卻 '),
        })
    base['sample_mode'] = app.reflex_sample_var.get()
    try:
        base['match_ratio'] = float(app.reflex_ratio_var.get().strip())
    except ValueError:
        raise ValueError('緊急反射層符合比例必須是 0–1 之間的數字') from None
    return reflex_guard.validate(base)


def test_heartbeat(app, duration_ms=1000, step_ms=20):
    """隱藏視窗 1 秒，持續取樣心跳位置，回報有沒有看到白／橘交替。"""
    try:
        cfg = edited_heartbeat(app)
    except ValueError as exc:
        app.hb_test_var.set('設定錯誤')
        app.log_msg(f'❌ 心跳測試失敗：{exc}')
        return
    cfg = {**cfg, 'enabled': True}
    import time
    monitor = heartbeat_guard.HeartbeatMonitor(cfg, clock=time.monotonic)
    seen = {'changes': 0, 'last': None, 'colors': set(), 'alive': False, 'reason': ''}
    deadline = time.monotonic() + duration_ms / 1000.0

    def restore():
        try:
            if app.root.winfo_exists():
                app.root.deiconify()
                app.root.lift()
        except Exception:
            pass

    def tick():
        try:
            alive, detail, events = monitor.observe(app.vision)
            seen['colors'].add(detail['color'])
            if seen['last'] in ('white', 'orange') and detail['color'] in ('white', 'orange') and detail['color'] != seen['last']:
                seen['changes'] += 1
            seen['last'] = detail['color']
            seen['alive'] = seen['alive'] or alive
            seen['rgb'] = detail['actual_rgb']
            for ev in events:
                if ev['event'] == 'HEARTBEAT_LOST':
                    seen['reason'] = ev['reason']
        except Exception as exc:
            restore()
            app.hb_test_var.set('測試失敗')
            app.log_msg(f'❌ 心跳測試失敗：{exc}')
            return
        if time.monotonic() < deadline:
            app.root.after(step_ms, tick)
            return
        restore()
        if seen['changes'] >= 3:
            msg = f"心跳正常：1 秒內白／橘交替 {seen['changes']} 次"
            app.hb_test_var.set(msg)
            app.log_msg(f"💓 {msg}（X={cfg['x']} Y={cfg['y']}）")
        else:
            reason = seen['reason'] or f"只看到 {', '.join(sorted(seen['colors']))}，RGB={seen.get('rgb')}"
            app.hb_test_var.set('沒有偵測到心跳')
            app.log_msg(f"⛔ 心跳測試：沒有偵測到白／橘交替（{reason}）。請確認插件為 v4.1、/eab 心跳已啟用、座標正確。")

    app.hb_test_var.set('測試中…')
    app.root.withdraw()
    app.root.update_idletasks()
    app.root.after(250, tick)
