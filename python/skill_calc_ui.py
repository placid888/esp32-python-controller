"""技能計算視窗：選情境 → 看每個技能的估算價值與建議順序 → 一鍵套用（Python 設定＋遊戲快捷列與色塊）／還原上一套。"""
import tkinter as tk
from tkinter import ttk, messagebox

import class_registry
import skill_calc as sc

NORMAL_CHOICES = ('stationary', 'mobile', 'quick')
COLUMNS = (('key', '鍵', 40), ('name', '技能', 120), ('kind', '施法', 140), ('cd', '冷卻', 70),
           ('weight', '權重', 60), ('factor', '打得完', 70), ('value', '期望值', 70), ('note', '備註', 200))


class SkillCalcWindow:
    def __init__(self, app):
        self.app = app
        self.class_id = getattr(app, 'selected_class', '') or 'rogue'
        cdef = class_registry.definition(self.class_id)
        self.spec_id = getattr(app, 'selected_spec', '') or cdef.default_spec
        self.level = max(1, min(90, int(getattr(app, 'character_level', 90) or 90)))
        self.version = getattr(app, 'game_version', 'retail')
        spec_name = class_registry.spec_definition(self.class_id, self.spec_id).name

        self.win = tk.Toplevel(app.root)
        self.win.title(f'技能計算 — {cdef.name}・{spec_name} Lv.{self.level}')
        self.win.geometry('980x760')
        self.win.minsize(820, 600)
        style = ttk.Style(self.win)
        style.configure('Calc.Treeview', background='#0d1017', fieldbackground='#0d1017', foreground='#e2e8f0',
                        rowheight=24)
        style.configure('Calc.Treeview.Heading', foreground='#f8fafc', background='#1e293b')
        style.map('Calc.Treeview', background=[('selected', '#1d4ed8')], foreground=[('selected', '#ffffff')])
        # 按鈕列先放在底部，視窗小時也不會被擠掉
        bottom = ttk.Frame(self.win, padding=(10, 0, 10, 10))
        bottom.pack(side='bottom', fill='x')
        top = ttk.Frame(self.win, padding=10)
        top.pack(fill='both', expand=True)

        intro = ('用遊戲資料估算每個技能的價值（施法時間、冷卻、傷害係數），算出不同情境的建議順序。'
                 '這是估算：套用後用「戰鬥報告」的「和上一場比較」確認有沒有變好，覺得不好按「還原上一套」。')
        ttk.Label(top, text=intro, wraplength=860, justify='left', foreground='#94a3b8').pack(anchor='w')
        self.record_var = tk.StringVar()
        ttk.Label(top, textvariable=self.record_var, foreground='#fbbf24', wraplength=860, justify='left').pack(anchor='w', pady=(4, 0))

        row = ttk.Frame(top)
        row.pack(fill='x', pady=8)
        ttk.Label(row, text='平常（打小怪）用：').pack(side='left')
        self.scenario_var = tk.StringVar()
        labels = [sc.scenario_label(s) for s in NORMAL_CHOICES]
        self.scenario_combo = ttk.Combobox(row, values=labels, state='readonly', width=24, textvariable=self.scenario_var)
        self.scenario_combo.pack(side='left', padx=(2, 12))
        self.scenario_combo.bind('<<ComboboxSelected>>', lambda e: self.recalc())
        ttk.Label(row, text='高機動時平均能站').pack(side='left')
        self.stand_var = tk.StringVar(value=str(sc.DEFAULT_STAND_S))
        sp = ttk.Spinbox(row, from_=0.5, to=10, increment=0.5, width=5, textvariable=self.stand_var, command=self.recalc)
        sp.pack(side='left', padx=2)
        sp.bind('<KeyRelease>', lambda e: self.recalc())
        ttk.Label(row, text='秒就要移動').pack(side='left')
        ttk.Label(row, text='　王／精英（王色塊亮）用：' + sc.scenario_label('elite')).pack(side='left', padx=(16, 0))

        self.tree = ttk.Treeview(top, columns=[c for c, _, _ in COLUMNS], show='headings', height=10,
                                 style='Calc.Treeview')
        for cid, title, width in COLUMNS:
            self.tree.heading(cid, text=title)
            self.tree.column(cid, width=width, anchor='w')
        self.tree.pack(fill='x')

        self.order_var = tk.StringVar()
        ttk.Label(top, textvariable=self.order_var, font=('Microsoft JhengHei UI', 10, 'bold')).pack(anchor='w', pady=(8, 2))
        self.changes = tk.Text(top, height=6, wrap='char', relief='flat', bg='#0d1017', fg='#e2e8f0')
        self.changes.pack(fill='both', expand=True)

        btns = ttk.Frame(bottom)
        btns.pack(fill='x', pady=(4, 0))
        ttk.Button(btns, text='⚡ 一鍵套用（Python 設定＋遊戲快捷列）', style='Primary.TButton', command=self.apply).pack(side='left')
        self.btn_restore = ttk.Button(btns, text='↩ 還原上一套', command=self.restore)
        self.btn_restore.pack(side='left', padx=8)
        ttk.Button(btns, text='關閉', command=self.win.destroy).pack(side='right')
        self.status_var = tk.StringVar()
        ttk.Label(bottom, textvariable=self.status_var, foreground='#34d399', wraplength=900, justify='left').pack(anchor='w', pady=(6, 0))

        rec = sc.last_record(app.app_config_path, self.class_id, self.spec_id)
        start = rec.get('scenario') if rec and rec.get('scenario') in NORMAL_CHOICES else 'stationary'
        if rec and rec.get('stand_s'):
            self.stand_var.set(str(rec['stand_s']))
        self.scenario_var.set(sc.scenario_label(start))
        self._show_record(rec)
        self.recalc()

    def _scenario(self):
        label = self.scenario_var.get()
        return next((s for s in NORMAL_CHOICES if sc.scenario_label(s) == label), 'stationary')

    def _stand(self):
        try:
            return max(0.5, min(10.0, float(self.stand_var.get())))
        except ValueError:
            return sc.DEFAULT_STAND_S

    def _show_record(self, rec):
        if not rec:
            self.record_var.set('這個專精還沒套用過計算結果。')
            self.btn_restore.state(['disabled'])
            return
        msg = f"上次套用：{rec.get('time', '')}，Lv.{rec.get('level')}，平常用「{sc.scenario_label(rec.get('scenario'))}」。"
        if int(rec.get('level') or 0) != self.level:
            msg += f'　⚠ 現在是 Lv.{self.level}，等級變了（可能解鎖新技能），建議重新套用。'
        self.record_var.set(msg)
        self.btn_restore.state(['!disabled'])

    def recalc(self):
        try:
            res = sc.recommend(self.class_id, self.spec_id, self._scenario(), self.level, self.version, self._stand())
            elite = sc.recommend(self.class_id, self.spec_id, 'elite', self.level, self.version, self._stand())
        except Exception as exc:
            self.status_var.set(f'計算失敗：{exc}')
            return
        self.result = res
        for item in self.tree.get_children():
            self.tree.delete(item)
        for row in sc.value_table(res):
            self.tree.insert('', 'end', values=(row['key'], row['name'], row['kind'], row['cd'], row['weight'],
                                                f"{row['factor'] * 100:.0f}%", row['value'], row['note']))
        out_order = [k for k in res['order'] if not res['rows'][k]['utility']]
        boss_order = [k for k in elite['order'] if not elite['rows'][k]['utility']]
        self.order_var.set(f"平常順序：{' → '.join(out_order)}　｜　王／精英：{' → '.join(boss_order)}")
        self.changes.configure(state='normal')
        self.changes.delete('1.0', 'end')
        self.changes.insert('end', f"【{sc.scenario_label(res['scenario'])}】{sc.SCENARIOS[res['scenario']][1]}\n")
        for line in res['changes']:
            self.changes.insert('end', '・' + line + '\n')
        self.changes.insert('end', '・讀條／引導技一律加上「移動中不放」（觸發瞬發時照放），套用時一起寫進遊戲色塊條件。\n')
        self.changes.insert('end', '・權重來自遊戲資料的傷害係數（不含天賦加成），「估算權重」表示資料裡找不到、先當作 1。')
        self.changes.configure(state='disabled')

    def apply(self):
        if not messagebox.askyesno(
                '一鍵套用', '會先自動備份目前設定，再：\n1. 改 Python 技能順序（平常／王戰）\n'
                            '2. 讀條技加「移動中不放」並同步遊戲快捷列與色塊條件（遊戲會跳出重新載入確認）\n\n確定套用嗎？',
                parent=self.win):
            return
        try:
            out = sc.apply_plan(self.app, self.class_id, self.spec_id, self.level, self._scenario(), self._stand(), self.version)
        except Exception as exc:
            messagebox.showerror('套用失敗', str(exc), parent=self.win)
            return
        msg = f"已套用「{sc.scenario_label(self._scenario())}」順序（備份：{out['backup_path'].name}）。"
        if out['pending_error']:
            msg += f"遊戲端沒有同步：{out['pending_error']}"
        elif out['reload_asked']:
            msg += '切回遊戲會跳出「重新載入」確認，按下就生效。'
        else:
            msg += '請在遊戲輸入 /reload 讓快捷列與色塊條件生效。'
        if not out['boss_enabled']:
            msg += '（王／精英順序已存好，但「高血量／王自動切順位」沒有啟用，需要時在「防打斷與王戰」頁勾選。）'
        if out['restarted']:
            msg += '監控已用新設定重新啟動。'
        self.status_var.set(msg)
        if hasattr(self.app, 'log_msg'):
            self.app.log_msg('🧮 ' + msg)
        self._show_record(sc.last_record(self.app.app_config_path, self.class_id, self.spec_id))

    def restore(self):
        if not messagebox.askyesno('還原上一套', '把設定還原到上次「一鍵套用」之前，遊戲快捷列與色塊條件也一起改回。確定嗎？',
                                   parent=self.win):
            return
        try:
            out = sc.restore_last(self.app, self.class_id, self.spec_id, self.level, self.version)
        except Exception as exc:
            messagebox.showerror('還原失敗', str(exc), parent=self.win)
            return
        msg = '已還原上一套設定。' + ('切回遊戲會跳出重新載入確認。' if out['reload_asked'] else '請在遊戲輸入 /reload。')
        self.status_var.set(msg)
        if hasattr(self.app, 'log_msg'):
            self.app.log_msg('↩ ' + msg)
        self._show_record(sc.last_record(self.app.app_config_path, self.class_id, self.spec_id))
        self.recalc()


def open_skill_calc(app):
    existing = getattr(app, '_skill_calc_window', None)
    if existing is not None:
        try:
            if existing.win.winfo_exists():
                existing.win.lift()
                return existing
        except tk.TclError:
            pass
    app._skill_calc_window = SkillCalcWindow(app)
    return app._skill_calc_window
