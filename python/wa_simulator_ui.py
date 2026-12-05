"""Offline WeakAuras 6-color block simulator for testing vision & ESP32 without launching WoW."""
import tkinter as tk
from tkinter import ttk

COLORS = [
    ('⚫ 黑（無觸發）', '#000000', '#94a3b8'),
    ('🔴 紅 → 鍵 1', '#ff0000', '#ffffff'),
    ('🟢 綠 → 鍵 2', '#00ff00', '#000000'),
    ('🔵 藍 → 鍵 3', '#0000ff', '#ffffff'),
    ('🟡 黃 → 鍵 4', '#ffff00', '#000000'),
    ('🟣 紫 → 鍵 5', '#ff00ff', '#ffffff'),
    ('🩵 青 → 鍵 6', '#00ffff', '#000000'),
]


class WaColorSimulator:
    def __init__(self, app):
        self.app = app
        self.auto_job = None
        self.auto_idx = 1

        # Read current Skill_1 (x, y) as default target position
        tx, ty = 24, 194
        if hasattr(app, 'config_entries') and 'Skill_1' in app.config_entries:
            try:
                cx = int(app.config_entries['Skill_1']['x'].get().strip())
                cy = int(app.config_entries['Skill_1']['y'].get().strip())
                if cx > 0 and cy > 0:
                    tx, ty = cx, cy
            except ValueError:
                pass
        self.target_x = tx
        self.target_y = ty

        # 1. Floating borderless color swatch positioned right over (target_x, target_y)
        self.swatch_win = tk.Toplevel(app.root)
        self.swatch_win.overrideredirect(True)
        self.swatch_win.attributes('-topmost', True)
        self.swatch_size = 44
        self.swatch_box = tk.Frame(
            self.swatch_win,
            bg='#000000',
            width=self.swatch_size,
            height=self.swatch_size,
            highlightthickness=1,
            highlightbackground='#ffffff',
        )
        self.swatch_box.pack(fill='both', expand=True)
        self.move_swatch(tx, ty)

        # 2. Compact dark control window
        self.window = tk.Toplevel(app.root)
        self.window.title('離線 WA 色塊模擬測試器（免開魔獸）')
        self.window.geometry('430x330')
        self.window.configure(bg='#11141b')
        self.window.attributes('-topmost', True)
        self.window.protocol('WM_DELETE_WINDOW', self.close)
        try:
            from dashboard_layout import enable_dark_titlebar
            enable_dark_titlebar(self.window)
        except Exception:
            pass

        body = ttk.Frame(self.window, padding=14)
        body.pack(fill='both', expand=True)

        ttk.Label(
            body,
            text='🧪 離線 WA 6 色模擬測試器',
            foreground='#f59e0b',
            font=('Microsoft JhengHei UI', 11, 'bold'),
        ).pack(anchor='w')
        ttk.Label(
            body,
            text='會在指定 (X, Y) 座標顯示一個置頂純色方塊，不用開魔獸就能直接測試採色與送鍵！',
            foreground='#94a3b8',
            wraplength=390,
        ).pack(anchor='w', pady=(2, 10))

        pos_row = ttk.Frame(body)
        pos_row.pack(fill='x', pady=(0, 10))
        self.x_var = tk.StringVar(value=str(tx))
        self.y_var = tk.StringVar(value=str(ty))
        ttk.Label(pos_row, text='方塊中心 X：').pack(side='left')
        ttk.Entry(pos_row, textvariable=self.x_var, width=6).pack(side='left', padx=(2, 8))
        ttk.Label(pos_row, text='Y：').pack(side='left')
        ttk.Entry(pos_row, textvariable=self.y_var, width=6).pack(side='left', padx=(2, 8))
        ttk.Button(pos_row, text='移動色塊', command=self.apply_pos).pack(side='left')

        grid = ttk.Frame(body)
        grid.pack(fill='x', pady=(0, 10))
        grid.columnconfigure(0, weight=1)
        grid.columnconfigure(1, weight=1)
        for idx, (label, hex_bg, hex_fg) in enumerate(COLORS):
            r, c = divmod(idx, 2)
            tk.Button(
                grid,
                text=label,
                bg=hex_bg,
                fg=hex_fg,
                activebackground=hex_bg,
                activeforeground=hex_fg,
                font=('Microsoft JhengHei UI', 9, 'bold'),
                relief='flat',
                pady=5,
                cursor='hand2',
                command=lambda h=hex_bg, lbl=label: self.set_color(h, lbl),
            ).grid(row=r, column=c, sticky='ew', padx=3, pady=3)

        ctrl = ttk.Frame(body)
        ctrl.pack(fill='x', pady=(6, 0))
        self.btn_auto = ttk.Button(ctrl, text='▶ 自動輪播 6 色 (每秒切換)', style='Primary.TButton', command=self.toggle_auto)
        self.btn_auto.pack(side='left')
        self.status_var = tk.StringVar(value='目前：⚫ 黑')
        ttk.Label(ctrl, textvariable=self.status_var, foreground='#38bdf8').pack(side='right')

    def move_swatch(self, cx: int, cy: int):
        half = self.swatch_size // 2
        self.swatch_win.geometry(f'{self.swatch_size}x{self.swatch_size}+{max(0, cx - half)}+{max(0, cy - half)}')

    def apply_pos(self):
        try:
            cx = int(self.x_var.get().strip())
            cy = int(self.y_var.get().strip())
            self.target_x, self.target_y = cx, cy
            self.move_swatch(cx, cy)
            self.status_var.set(f'已移至 ({cx}, {cy})')
        except ValueError:
            self.status_var.set('⚠️ 座標格式錯誤')

    def set_color(self, hex_color: str, label: str):
        self.swatch_box.config(bg=hex_color)
        self.status_var.set(f'目前：{label}')

    def toggle_auto(self):
        if self.auto_job is not None:
            self.window.after_cancel(self.auto_job)
            self.auto_job = None
            self.btn_auto.config(text='▶ 自動輪播 6 色 (每秒切換)')
            return
        self.btn_auto.config(text='⏹ 停止輪播')
        self._tick_auto()

    def _tick_auto(self):
        if not self.window.winfo_exists():
            return
        label, hex_bg, _ = COLORS[self.auto_idx]
        self.set_color(hex_bg, label)
        self.auto_idx = 1 + (self.auto_idx % (len(COLORS) - 1))
        self.auto_job = self.window.after(1000, self._tick_auto)

    def close(self):
        if self.auto_job is not None:
            try:
                self.window.after_cancel(self.auto_job)
            except Exception:
                pass
            self.auto_job = None
        for w in (self.swatch_win, self.window):
            try:
                if w.winfo_exists():
                    w.destroy()
            except Exception:
                pass
