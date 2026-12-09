"""「📊 戰鬥報告」分頁：列出最近的戰鬥紀錄，顯示文字報告與時間軸圖。只讀檔，不送封包。"""
import os
from pathlib import Path
import tkinter as tk
from tkinter import ttk, messagebox

import combat_optimizer as co
import combat_report as cr
import profile_store as store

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
    def __init__(self, parent, logs_dir, config_path=None, app=None, **kw):
        super().__init__(parent, **kw)
        self.logs_dir = logs_dir
        self.config_path = Path(config_path) if config_path else None
        self.app = app
        self.paths = []
        self.current = None
        self._last_opt_summary = None

        head = ttk.Frame(self)
        head.pack(fill='x', padx=8, pady=(6, 4))
        ttk.Label(head, text='最近的戰鬥：').pack(side='left')
        self.fight_var = tk.StringVar()
        self.combo = ttk.Combobox(head, textvariable=self.fight_var, state='readonly', width=38)
        self.combo.pack(side='left', padx=(2, 6))
        self.combo.bind('<<ComboboxSelected>>', lambda _e: self.show_selected())
        ttk.Button(head, text='重新整理', command=lambda: self.refresh(select_newest=True)).pack(side='left', padx=2)
        ttk.Button(head, text='開啟紀錄資料夾', command=self.open_folder).pack(side='left', padx=2)

        ttk.Label(head, text='保留場次(0=無限):').pack(side='left', padx=(10, 2))
        self.keep_var = tk.StringVar(value=str(self._load_keep_files()))
        ttk.Entry(head, textvariable=self.keep_var, width=5, justify='center').pack(side='left', padx=2)
        ttk.Button(head, text='套用上限', command=self.save_keep_files).pack(side='left', padx=2)
        ttk.Button(head, text='🗑️ 歸零記錄', command=self.clear_records).pack(side='right', padx=2)

        self.status_var = tk.StringVar(value='開始監控並進入戰鬥後，每場戰鬥會自動存成一份紀錄。')
        ttk.Label(self, textvariable=self.status_var, style='Muted.TLabel', wraplength=900).pack(fill='x', padx=10)

        # 跨場數據最佳化區塊
        opt_box = ttk.LabelFrame(self, text='🧠 跨場數據分析與最佳化（支援長時間練功／副本／戰場分批記錄）', padding=6)
        opt_box.pack(fill='x', padx=8, pady=(4, 4))
        opt_top = ttk.Frame(opt_box)
        opt_top.pack(fill='x')
        ttk.Label(opt_top, text='剝離篩選：').pack(side='left', padx=(0, 2))
        self.cat_filter_var = tk.StringVar(value='全部')
        ttk.Combobox(
            opt_top,
            textvariable=self.cat_filter_var,
            values=('全部', '僅打怪 (world)', '僅副本 (dungeon)', '僅玩家對戰 (pvp)'),
            state='readonly',
            width=18,
        ).pack(side='left', padx=(0, 8))
        ttk.Button(opt_top, text='🔍 分析紀錄', command=self.run_optimizer_analysis).pack(side='left', padx=(0, 6))
        ttk.Button(opt_top, text='⚡ 套用防連發優化', command=self.apply_optimizer_spam).pack(side='left', padx=(0, 6))
        ttk.Button(opt_top, text='🧹 清理舊 WoWCombatLog', command=self.cleanup_wow_combatlogs).pack(side='right')
        self.opt_var = tk.StringVar(value='點「分析紀錄」可依場景剝離（打怪 / 副本 / 玩家）並統計真實移動、連點與傷害數據。')
        ttk.Label(opt_box, textvariable=self.opt_var, foreground='#93c5fd', wraplength=880, justify='left').pack(fill='x', pady=(4, 0))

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

        self._seen_newest = None
        self.refresh()
        self.after(4000, self._auto_tick)

    # ------------------------------------------------------------------ 動作
    def _auto_tick(self):
        """每 4 秒看一次：有新的戰鬥紀錄、而且已經寫完（4 秒沒變動）就自動切過去。"""
        try:
            paths = cr.list_fights(self.logs_dir)
            newest = paths[0] if paths else None
            if newest is not None and newest != self._seen_newest:
                import time
                if time.time() - newest.stat().st_mtime >= 4:
                    self.refresh(select_newest=True)
        except OSError:
            pass
        try:
            self.after(4000, self._auto_tick)
        except Exception:
            pass

    def refresh(self, select_newest=False):
        self.paths = cr.list_fights(self.logs_dir)
        self._seen_newest = self.paths[0] if self.paths else None
        labels = []
        for p in self.paths:
            stamp = p.stem.replace('fight_', '')
            pretty = f'{stamp[0:4]}-{stamp[4:6]}-{stamp[6:8]} {stamp[9:11]}:{stamp[11:13]}:{stamp[13:15]}' if len(stamp) >= 15 else stamp
            kb = max(1, p.stat().st_size // 1024)
            labels.append(f'{pretty}（{kb} KB）')
        self.combo['values'] = labels
        if labels:
            if select_newest or self.current not in self.paths:
                self.combo.current(0)
                self.show_selected()
            elif self.current in self.paths:
                self.combo.current(self.paths.index(self.current))
            keep_txt = '不限場次' if self._load_keep_files() == 0 else f'最多保留 {self._load_keep_files()} 場'
            self.status_var.set(f'共 {len(labels)} 場紀錄（{keep_txt}；可用「歸零記錄」隨時清空重算）。')
        else:
            self._set_text('還沒有戰鬥紀錄。\n\n開始監控後打一隻木樁或怪，脫戰 3 秒後這裡就會出現報告。')
            self.canvas.delete('all')

    def _load_keep_files(self) -> int:
        if self.config_path and self.config_path.is_file():
            try:
                raw = store.load(self.config_path)
                return max(0, int(raw.get('combat_log_keep_files', 0)))
            except Exception:
                return 0
        return 0

    def save_keep_files(self):
        try:
            n = max(0, int((self.keep_var.get() or '0').strip()))
        except ValueError:
            messagebox.showerror('格式錯誤', '保留場次請輸入 0 或正整數（0 = 不限制）。', parent=self)
            return
        self.keep_var.set(str(n))
        if self.config_path:
            data = store.load(self.config_path)
            data['combat_log_keep_files'] = n
            store.save(self.config_path, data)
        if self.app is not None and getattr(self.app, 'combat_recorder', None) is not None:
            self.app.combat_recorder.keep_files = n
        self.refresh()

    def clear_records(self):
        count = len(cr.list_fights(self.logs_dir))
        if count == 0:
            messagebox.showinfo('無紀錄', '目前沒有任何戰鬥紀錄需要歸零。', parent=self)
            return
        if not messagebox.askyesno(
            '確認歸零戰鬥紀錄',
            f'這會刪除目前的 {count} 場戰鬥紀錄（fight_*.jsonl），方便進副本或戰場重新開始統計。\n\n確定要全部歸零嗎？',
            parent=self,
        ):
            return
        removed = co.clear_combat_logs(self.logs_dir)
        self._last_opt_summary = None
        self.opt_var.set(f'已歸零清空 {removed} 場舊紀錄，接下來進入戰鬥就會從頭開始累計。')
        self.refresh()

    def run_optimizer_analysis(self):
        cid = getattr(self.app, 'selected_class', None) if self.app else None
        sid = getattr(self.app, 'selected_spec', None) if self.app else None
        raw_cat = self.cat_filter_var.get()
        cat_map = {'全部': 'all', '僅打怪 (world)': 'world', '僅副本 (dungeon)': 'dungeon', '僅玩家對戰 (pvp)': 'pvp'}
        summary = co.analyze_history(
            self.logs_dir,
            class_id=cid,
            spec_id=sid,
            category_filter=cat_map.get(raw_cat, 'all'),
        )
        self._last_opt_summary = summary
        self.opt_var.set(co.format_optimizer_summary(summary, class_id=cid))

    def cleanup_wow_combatlogs(self):
        import wow_combatlog
        removed = wow_combatlog.cleanup_combatlog_files(keep_newest=1)
        messagebox.showinfo('清理完成', f'已清理 {removed} 份舊的 WoWCombatLog-*.txt（保留最新一份）。', parent=self)

    def apply_optimizer_spam(self):
        if self._last_opt_summary is None:
            self.run_optimizer_analysis()
        tuning = (self._last_opt_summary or {}).get('spam_tuning') or {}
        if not tuning:
            messagebox.showinfo('無需調整', '目前沒有偵測到需要調高防連發冷卻的按鍵。', parent=self)
            return
        if not self.config_path:
            return
        changed = co.apply_spam_tuning(self.app, self.config_path, tuning)
        if changed:
            messagebox.showinfo('已套用防連發優化', f'已備份設定並自動調高以下按鍵的送出防連發冷卻：鍵 {"、".join(changed)}', parent=self)
        else:
            messagebox.showinfo('已套用', '這些按鍵目前的防連發冷卻已經足夠，無需再調高。', parent=self)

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
            # 自動和上一場同職業專精的戰鬥比較（改完設定打一次木樁，就知道有沒有變好）
            result['comparison'] = cr.previous_comparable(self.paths, path, result)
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
