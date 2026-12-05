"""Compact always-on-top draggable Mini HUD overlay for borderless-windowed WoW play."""
import tkinter as tk


class MiniHudOverlay:
    def __init__(self, app):
        self.app = app
        self._drag_x = 0
        self._drag_y = 0
        self._refresh_job = None

        self.window = tk.Toplevel(app.root)
        self.window.overrideredirect(True)
        self.window.attributes('-topmost', True)
        try:
            self.window.attributes('-alpha', 0.92)
        except Exception:
            pass
        self.window.configure(bg='#11141b')
        hud_x = max(24, app.root.winfo_screenwidth() - 560)
        self.window.geometry(f'+{hud_x}+20')

        bar = tk.Frame(
            self.window,
            bg='#11141b',
            highlightthickness=1,
            highlightbackground='#333c50',
            padx=10,
            pady=6,
        )
        bar.pack(fill='both', expand=True)

        drag = tk.Label(bar, text='⋮⋮', bg='#11141b', fg='#64748b', font=('Microsoft JhengHei UI', 9, 'bold'), cursor='fleur')
        drag.pack(side='left', padx=(0, 8))
        for w in (bar, drag):
            w.bind('<ButtonPress-1>', self._start_drag)
            w.bind('<B1-Motion>', self._on_drag)

        self.lbl_udp = tk.Label(bar, text='● UDP', bg='#11141b', fg='#94a3b8', font=('Microsoft JhengHei UI', 9, 'bold'))
        self.lbl_udp.pack(side='left', padx=(0, 10))

        self.lbl_mon = tk.Label(bar, text='待命', bg='#1a1e29', fg='#94a3b8', font=('Microsoft JhengHei UI', 9, 'bold'), padx=8, pady=2)
        self.lbl_mon.pack(side='left', padx=(0, 10))

        # 緊湊顯示目前單體／AoE 模式，並支援一鍵手動切換
        self.btn_aoe = tk.Button(
            bar,
            text='單體',
            command=self._toggle_aoe,
            bg='#1a1e29',
            fg='#64748b',
            activebackground='#333c50',
            activeforeground='#ffffff',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            relief='flat',
            padx=7,
            pady=2,
            state='disabled',
            cursor='hand2',
        )
        self.btn_aoe.pack(side='left', padx=(0, 8))

        self.lbl_last = tk.Label(bar, text='最近：尚無', bg='#11141b', fg='#f59e0b', font=('Microsoft JhengHei UI', 9, 'bold'))
        self.lbl_last.pack(side='left', padx=(0, 10))

        self.btn_toggle = tk.Button(
            bar,
            text='▶ 啟動',
            command=self._toggle_monitor,
            bg='#10b981',
            fg='#071a12',
            activebackground='#059669',
            activeforeground='#ffffff',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            relief='flat',
            padx=8,
            pady=2,
            cursor='hand2',
        )
        self.btn_toggle.pack(side='left', padx=(0, 6))

        tk.Button(
            bar,
            text='⏹ 急停',
            command=app.stop_all,
            bg='#dc2626',
            fg='#ffffff',
            activebackground='#b91c1c',
            activeforeground='#ffffff',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            relief='flat',
            padx=8,
            pady=2,
            cursor='hand2',
        ).pack(side='left', padx=(0, 6))

        tk.Button(
            bar,
            text='✕',
            command=self.close,
            bg='#1a1e29',
            fg='#94a3b8',
            activebackground='#333c50',
            activeforeground='#f1f5fa',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            relief='flat',
            padx=5,
            pady=2,
            cursor='hand2',
        ).pack(side='left')

        self._poll()

    def _start_drag(self, event):
        self._drag_x = event.x
        self._drag_y = event.y

    def _on_drag(self, event):
        x = self.window.winfo_x() + (event.x - self._drag_x)
        y = self.window.winfo_y() + (event.y - self._drag_y)
        self.window.geometry(f'+{x}+{y}')

    def _toggle_monitor(self):
        if self.app.is_running:
            self.app.stop_all()
        else:
            self.app.start_loop()

    def _toggle_aoe(self):
        """從迷你浮窗手動切換單體／AoE 模式。"""
        if hasattr(self.app, 'toggle_aoe_from_ui'):
            self.app.toggle_aoe_from_ui()

    def _poll(self):
        if not self.window.winfo_exists():
            return
        # UDP badge
        if self.app.controller.is_open:
            if self.app.last_udp_ack_at is not None:
                self.lbl_udp.config(text='● ESP32', fg='#10b981')
            else:
                self.lbl_udp.config(text='● 等待ACK', fg='#f59e0b')
        else:
            self.lbl_udp.config(text='● 離線', fg='#64748b')

        # Monitor status
        if self.app.is_running:
            is_dry = self.app.controller.output_mode == 'dry_run'
            self.lbl_mon.config(
                text='DRY 監控中' if is_dry else '戰鬥監控 ON',
                bg='#2b181c' if is_dry else '#0f2922',
                fg='#f87171' if is_dry else '#10b981',
            )
            self.btn_toggle.config(text='⏸ 暫停', bg='#f59e0b', fg='#11141b')
        else:
            self.lbl_mon.config(text='待命中', bg='#1a1e29', fg='#94a3b8')
            self.btn_toggle.config(text='▶ 啟動', bg='#10b981', fg='#071a12')

        # 同步顯示單目標／AoE 模式與自動換目標進度
        snap = self.app.get_aoe_snapshot() if hasattr(self.app, 'get_aoe_snapshot') else {'enabled': False, 'active': False}
        if self.app.is_running and snap.get('enabled'):
            if snap.get('active'):
                if snap.get('tab_pending'):
                    txt = f"🔄 AoE {snap.get('tab_attempts', 0)}/{snap.get('tab_max_attempts', 4)}"
                    bg, fg = '#c2410c', '#ffffff'
                else:
                    txt = '🔥 AoE'
                    bg, fg = '#9a3412', '#ffffff'
            else:
                txt = f"單體 [{snap.get('hotkey', 'F7')}]"
                bg, fg = '#1a1e29', '#38bdf8'
            self.btn_aoe.config(text=txt, bg=bg, fg=fg, state='normal')
        else:
            self.btn_aoe.config(text='單體', bg='#1a1e29', fg='#64748b', state='disabled')

        # Last key & total casts
        last_key = getattr(self.app, 'last_cast_key', None)
        total = sum(getattr(self.app, 'cast_counts', {}).values())
        if last_key:
            self.lbl_last.config(text=f'最近：鍵 {last_key}（共 {total}）')
        else:
            self.lbl_last.config(text=f'最近：尚無（共 {total}）')

        self._refresh_job = self.window.after(300, self._poll)

    def close(self):
        if self._refresh_job is not None:
            try:
                self.window.after_cancel(self._refresh_job)
            except Exception:
                pass
            self._refresh_job = None
        try:
            if self.window.winfo_exists():
                self.window.destroy()
        except Exception:
            pass
