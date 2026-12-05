"""「📊 戰鬥報告」分頁：列出最近的戰鬥紀錄，顯示文字報告與時間軸圖。只讀檔，不送封包。"""
import os
import tkinter as tk
from tkinter import ttk

import combat_report as cr

BG = '#11141b'
CARD = '#1a1e29'
GRID = '#262c3a'
FG = '#f1f5fa'
MUTED = '#94a3b8'
FONT = 'Microsoft JhengHei UI'
COLORS = {
    'active': '#161b26',
    'gate': '#1b2332',
    'lit': '#10b981',
    'priority': '#f59e0b',
    'lock': '#64748b',
    'gate_block': '#dc2626',
    'delay': '#38bdf8',
    'send': '#ffffff',
    'send_fail': '#f87171',
    'idle': '#f87171',
}
PX_PER_S = 40
ROW_H = 22
LEFT = 118
TOP = 26


class CombatReportPanel(ttk.Frame):
    def __init__(self, parent, logs_dir, **kw):
        super().__init__(parent, **kw)
        self.logs_dir = logs_dir
        self.paths = []
        self.current = None

        head = ttk.Frame(self)
        head.pack(fill='x', padx=8, pady=(6, 4))
        ttk.Label(head, text='最近的戰鬥：').pack(side='left')
        self.fight_var = tk.StringVar()
        self.combo = ttk.Combobox(head, textvariable=self.fight_var, state='readonly', width=58)
        self.combo.pack(side='left', padx=(2, 6))
        self.combo.bind('<<ComboboxSelected>>', lambda _e: self.show_selected())
        ttk.Button(head, text='重新整理', command=self.refresh).pack(side='left', padx=2)
        ttk.Button(head, text='開啟紀錄資料夾', command=self.open_folder).pack(side='left', padx=2)
        self.status_var = tk.StringVar(value='開始監控並進入戰鬥後，每場戰鬥會自動存成一份紀錄。')
        ttk.Label(self, textvariable=self.status_var, style='Muted.TLabel', wraplength=900).pack(fill='x', padx=10)

        # 時間軸
        tl_box = ttk.LabelFrame(self, text='時間軸（綠＝亮燈、橘＝被更高順位擋、灰＝防連發鎖、白線＝送出、紅框＝空轉）', padding=4)
        tl_box.pack(fill='x', padx=8, pady=(6, 4))
        self.canvas = tk.Canvas(tl_box, bg=BG, highlightthickness=0, height=TOP + ROW_H * 10 + 8)
        hbar = ttk.Scrollbar(tl_box, orient='horizontal', command=self.canvas.xview)
        self.canvas.configure(xscrollcommand=hbar.set)
        self.canvas.pack(fill='x')
        hbar.pack(fill='x')

        # 文字報告
        rep_box = ttk.LabelFrame(self, text='報告', padding=4)
        rep_box.pack(fill='both', expand=True, padx=8, pady=(4, 8))
        self.text = tk.Text(rep_box, height=24, bg='#0d1017', fg=FG, insertbackground=FG, relief='flat',
                            wrap='char', font=(FONT, 9))
        vbar = ttk.Scrollbar(rep_box, orient='vertical', command=self.text.yview)
        self.text.configure(yscrollcommand=vbar.set, state='disabled')
        vbar.pack(side='right', fill='y')
        self.text.pack(side='left', fill='both', expand=True)

        self.refresh()

    # ------------------------------------------------------------------ 動作
    def refresh(self):
        self.paths = cr.list_fights(self.logs_dir)
        labels = []
        for p in self.paths:
            stamp = p.stem.replace('fight_', '')
            pretty = f'{stamp[0:4]}-{stamp[4:6]}-{stamp[6:8]} {stamp[9:11]}:{stamp[11:13]}:{stamp[13:15]}' if len(stamp) >= 15 else stamp
            kb = max(1, p.stat().st_size // 1024)
            labels.append(f'{pretty}（{kb} KB）')
        self.combo['values'] = labels
        if labels:
            if self.current not in self.paths:
                self.combo.current(0)
                self.show_selected()
            self.status_var.set(f'共 {len(labels)} 場紀錄（最多保留 60 場，舊的自動刪除）。')
        else:
            self._set_text('還沒有戰鬥紀錄。\n\n開始監控後打一隻木樁或怪，脫戰 3 秒後這裡就會出現報告。')
            self.canvas.delete('all')

    def open_folder(self):
        try:
            os.makedirs(self.logs_dir, exist_ok=True)
            os.startfile(str(self.logs_dir))  # noqa: S606（只在 Windows 開檔案總管）
        except (OSError, AttributeError) as exc:
            self.status_var.set(f'無法開啟資料夾：{exc}')

    def show_selected(self):
        idx = self.combo.current()
        if idx < 0 or idx >= len(self.paths):
            return
        path = self.paths[idx]
        self.current = path
        try:
            fight = cr.load(path)
            result = cr.analyze(fight)
        except (OSError, ValueError) as exc:
            self._set_text(f'讀取紀錄失敗：{exc}')
            return
        self._set_text(cr.format_text(result))
        self.draw(fight, result)

    # ------------------------------------------------------------------ 繪圖
    def _set_text(self, s):
        self.text.configure(state='normal')
        self.text.delete('1.0', tk.END)
        self.text.insert(tk.END, s)
        self.text.configure(state='disabled')

    def draw(self, fight, result):
        c = self.canvas
        c.delete('all')
        tl = cr.timeline(fight)
        dur = max(1.0, tl['duration'])
        prio = [k for k in (fight['meta'].get('priority') or []) if k in cr.KEYS]
        order = prio + [k for k in cr.KEYS if k not in prio]
        # 只畫這場有亮過燈或送過的鍵，沒用到的鍵不佔版面
        rows = [k for k in order if tl['lit'][k] or tl['sends'].get(k)] or order[:3]
        width = LEFT + int(dur * PX_PER_S) + 30
        height = TOP + ROW_H * len(rows) + 8
        c.configure(scrollregion=(0, 0, width, height), height=height)

        def x(t):
            return LEFT + t * PX_PER_S

        bottom = TOP + ROW_H * len(rows)
        for t0, t1, _ in tl['active']:
            c.create_rectangle(x(t0), TOP, x(t1), bottom, fill=COLORS['active'], outline='')
        for t0, t1, _ in tl['gate']:
            c.create_rectangle(x(t0), TOP, x(t1), bottom, fill=COLORS['gate'], outline='')
        step = 5 if dur <= 120 else 10
        s = 0
        while s <= dur:
            c.create_line(x(s), TOP - 4, x(s), bottom, fill=GRID)
            c.create_text(x(s), TOP - 12, text=f'{s}s', fill=MUTED, font=(FONT, 8))
            s += step
        names = fight['meta'].get('skill_names') or {}
        for i, k in enumerate(rows):
            y0 = TOP + i * ROW_H
            label = f'鍵{k} {names.get(k, "")}'[:9]
            c.create_text(6, y0 + ROW_H / 2, text=label, fill=FG, anchor='w', font=(FONT, 8))
            c.create_line(LEFT, y0 + ROW_H, width, y0 + ROW_H, fill=GRID)
            for t0, t1, _ in tl['lit'][k]:
                c.create_rectangle(x(t0), y0 + 5, x(t1), y0 + ROW_H - 5, fill=COLORS['lit'], outline='')
            for t0, t1, why in tl['blocked'][k]:
                col = COLORS['gate_block'] if why == 'gate' else COLORS.get(why, COLORS['lock'])
                c.create_rectangle(x(t0), y0 + ROW_H - 8, x(t1), y0 + ROW_H - 4, fill=col, outline='')
            for t, _src, queued in tl['sends'].get(k, []):
                c.create_line(x(t), y0 + 2, x(t), y0 + ROW_H - 2, fill=COLORS['send'] if queued else COLORS['send_fail'], width=2)
        for gap in result['idle']:
            c.create_rectangle(x(gap['start']), TOP, x(gap['end']), bottom, outline=COLORS['idle'], width=1, dash=(3, 2))
        c.xview_moveto(0)
