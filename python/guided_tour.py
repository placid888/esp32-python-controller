"""互動式新手導覽模組：在主控台與擬真魔獸模擬畫面中以動態滑鼠指標逐步演示設定與操作流程。"""

import math
import tkinter as tk
from tkinter import ttk


TOUR_STEPS = [
    {
        'id': 'spec',
        'tab': 'skills',
        'target': 'skill_priority_entry',
        'title': '步驟 1 / 7｜確認專精與技能順序',
        'body': (
            '先在上方選好職業與專精（目前為牧師／暗影）。\n'
            '「技能順序」由左到右優先判斷：\n'
            '建議填 4,2,3,1,5,6 —— 爆發與上狀態放前面，\n'
            '無冷卻的精神鞭笞 (6) 放最後，影散 (7) 留著手動保命！'
        ),
        'wow_mode': 'priority',
    },
    {
        'id': 'f8_capture',
        'tab': 'skills',
        'target': 'btn_track',
        'title': '步驟 2 / 7｜用 F8 自動抓座標與顏色',
        'body': (
            '不用自己算螢幕座標！\n'
            '點「切換座標採集模式（F8）」後，切回《魔獸世界》，\n'
            '把滑鼠移到右方示範的 WA 色塊或目標血條上按一下 F8，\n'
            'X、Y 與 RGB 顏色就會自動填進表格。'
        ),
        'wow_mode': 'f8',
    },
    {
        'id': 'cast_guard',
        'tab': 'skills',
        'target': 'cast_guard_chk',
        'title': '步驟 3 / 7｜施法條防打斷（已幫你校準）',
        'body': (
            '勾選「施法條防打斷」後，讀條或引導法術期間會自動暫停送鍵，\n'
            '不會把精神鞭笞或吸血之觸中途打斷。\n'
            '右方模擬畫面可看到：讀條時偵測點 (518, 750) 變暗即自動鎖定！'
        ),
        'wow_mode': 'cast_guard',
    },
    {
        'id': 'save',
        'tab': 'skills',
        'target': 'btn_save_profile',
        'title': '步驟 4 / 7｜改完記得按「儲存設定」',
        'body': (
            '每次調整完技能順序、F8 採集或防打斷參數後，\n'
            '請按一下右上或工具列的「儲存設定（目前 Profile）」，\n'
            '設定才會正式寫入 config.json 並立即生效。'
        ),
        'wow_mode': 'idle',
    },
    {
        'id': 'udp',
        'tab': 'dashboard',
        'target': 'btn_connect',
        'title': '步驟 5 / 7｜初始化 UDP 連線 ESP32',
        'body': (
            '切回「⚔️ 戰鬥主控台」，確認 ESP32 IP 與 Port 正確後，\n'
            '點「初始化 UDP」，看到右上角亮起綠燈代表連線就緒。\n'
            '（可先按「測試螢幕顯示」確認硬體有收到訊號。）'
        ),
        'wow_mode': 'idle',
    },
    {
        'id': 'start',
        'tab': 'dashboard',
        'target': 'btn_start',
        'title': '步驟 6 / 7｜啟動視覺監控並切回遊戲',
        'body': (
            '按下「啟動視覺監控」後，切回《魔獸世界》選取敵人，\n'
            '控制器就會依序送出按鍵、並在讀條時自動防打斷！\n'
            '（右方為模擬實戰時技能欄與防打斷聯動的樣子。）'
        ),
        'wow_mode': 'combat',
    },
    {
        'id': 'stop',
        'tab': 'dashboard',
        'target': 'btn_stop_all',
        'title': '步驟 7 / 7｜隨時按「停止全部」立刻煞車',
        'body': (
            '打完怪或要手動操作時，隨時點右上角紅色「⏹ 停止全部」，\n'
            '就能立刻停止監控並釋放按鍵。\n'
            '祝你練功順利！現在可以關閉導覽開始使用。'
        ),
        'wow_mode': 'idle',
    },
]


class WowMiniScene:
    """在導覽卡內繪製擬真的《魔獸世界》模擬畫面與動畫（純視覺演示，不影響遊戲）。"""

    WIDTH = 460
    HEIGHT = 225

    def __init__(self, parent: tk.Misc):
        self.canvas = tk.Canvas(
            parent,
            width=self.WIDTH,
            height=self.HEIGHT,
            bg='#152414',
            highlightthickness=1,
            highlightbackground='#3b4a5e',
        )
        self.mode = 'idle'
        self._tick = 0
        self._after_id = None
        self._build_static_scene()

    def _build_static_scene(self):
        c = self.canvas
        # 草地地形漸層與紋理
        c.create_rectangle(0, 0, self.WIDTH, 75, fill='#1b2d1b', outline='')
        c.create_rectangle(0, 75, self.WIDTH, self.HEIGHT, fill='#1e351a', outline='')
        for gx, gy in [(45, 95), (130, 120), (310, 88), (400, 115), (255, 130)]:
            c.create_oval(gx, gy, gx + 28, gy + 10, fill='#254421', outline='')

        # 標題標籤
        c.create_rectangle(0, 0, self.WIDTH, 20, fill='#0d131c', outline='')
        c.create_text(
            8, 10, anchor='w', fill='#93c5fd',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            text='🎮 魔獸世界畫面模擬（擬真演示）',
        )
        self.status_text = c.create_text(
            self.WIDTH - 8, 10, anchor='e', fill='#fbbf24',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            text='待命中',
        )

        # 左上角 WA 狀態色塊（模擬玩家真實畫面）
        wa_colors = ['#10b981', '#10b981', '#0f172a', '#10b981', '#0f172a', '#0f172a']
        for idx, col in enumerate(wa_colors):
            x0 = 10 + idx * 14
            c.create_rectangle(x0, 28, x0 + 11, 39, fill=col, outline='#334155')
        self.wa_target_box = c.create_rectangle(10, 46, 22, 58, fill='#2563eb', outline='#60a5fa')
        c.create_rectangle(36, 46, 48, 58, fill='#9333ea', outline='#c084fc')

        # 敵人目標（蜘蛛模型簡筆 + 血條）
        c.create_oval(215, 58, 245, 82, fill='#2e1065', outline='#a855f7', width=2)
        c.create_text(230, 48, text='森林蜘蛛 Lv.12', fill='#f87171', font=('Microsoft JhengHei UI', 8, 'bold'))
        c.create_rectangle(195, 36, 265, 42, fill='#1f2937', outline='#000000')
        self.mob_hp_bar = c.create_rectangle(196, 37, 264, 41, fill='#ef4444', outline='')

        # 玩家 ElvUI 單元框（左側）
        c.create_rectangle(52, 128, 198, 162, fill='#111827', outline='#000000', width=1)
        self.player_hp_fill = c.create_rectangle(53, 129, 197, 153, fill='#a8a29e', outline='')
        self.player_cast_fill = c.create_rectangle(53, 129, 53, 153, fill='#4b5563', outline='')
        self.player_cast_bg = c.create_rectangle(53, 129, 197, 153, fill='', outline='')
        c.create_rectangle(53, 154, 197, 161, fill='#312e81', outline='')
        self.player_label = c.create_text(
            58, 141, anchor='w', fill='#f8fafc',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            text='烏躂躂  Lv.13   100%',
        )
        # 施法防打斷偵測點 (518, 750) 標記
        self.guard_dot = c.create_oval(57, 140, 65, 148, fill='#e5e7eb', outline='#f59e0b', width=2)
        self.guard_tag = c.create_text(
            52, 118, anchor='w', fill='#fbbf24',
            font=('Microsoft JhengHei UI', 7, 'bold'),
            text='',
        )

        # 目標 ElvUI 單元框（右側）
        c.create_rectangle(262, 128, 408, 162, fill='#111827', outline='#000000', width=1)
        self.target_hp_fill = c.create_rectangle(263, 129, 407, 153, fill='#dc2626', outline='')
        c.create_rectangle(263, 154, 407, 161, fill='#1e3a8a', outline='')
        c.create_text(
            268, 141, anchor='w', fill='#f8fafc',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            text='森林蜘蛛 Lv.12',
        )

        # 底部快捷鍵列 1~7
        skills = [
            ('1', '痛', '#b91c1c'),
            ('2', '震爆', '#d97706'),
            ('3', '吸血', '#1d4ed8'),
            ('4', '瘟', '#3730a3'),
            ('5', '盾', '#eab308'),
            ('6', '鞭笞', '#0284c7'),
            ('7', '影散', '#6b21a8'),
        ]
        self.skill_boxes = {}
        start_x = 114
        for idx, (key, name, bg) in enumerate(skills):
            x0 = start_x + idx * 34
            y0 = 178
            rect = c.create_rectangle(x0, y0, x0 + 30, y0 + 30, fill=bg, outline='#64748b', width=2)
            c.create_text(x0 + 4, y0 + 6, anchor='w', text=key, fill='#ffffff', font=('Consolas', 8, 'bold'))
            c.create_text(x0 + 15, y0 + 19, text=name, fill='#f8fafc', font=('Microsoft JhengHei UI', 7, 'bold'))
            self.skill_boxes[key] = (rect, x0, y0)

        # F8 採樣成功提示泡泡
        self.f8_badge = c.create_text(
            85, 52, anchor='w', fill='#38bdf8',
            font=('Microsoft JhengHei UI', 8, 'bold'),
            text='',
        )

        # 模擬遊戲內滑鼠游標
        self.wow_cursor = c.create_polygon(
            0, 0, 0, 14, 4, 11, 7, 16, 9, 15, 6, 10, 11, 10,
            fill='#ffffff', outline='#0f172a', width=1, state='hidden',
        )

    def set_mode(self, mode: str):
        self.mode = mode
        self._tick = 0
        self._reset_visuals()

    def _reset_visuals(self):
        c = self.canvas
        c.itemconfig(self.player_hp_fill, fill='#a8a29e')
        c.coords(self.player_cast_fill, 53, 129, 53, 153)
        c.itemconfig(self.player_cast_bg, fill='')
        c.itemconfig(self.player_label, text='烏躂躂  Lv.13   100%')
        c.itemconfig(self.guard_dot, fill='#e5e7eb')
        c.itemconfig(self.guard_tag, text='')
        c.itemconfig(self.f8_badge, text='')
        c.itemconfig(self.wow_cursor, state='hidden')
        c.coords(self.mob_hp_bar, 196, 37, 264, 41)
        c.coords(self.target_hp_fill, 263, 129, 407, 153)
        for rect, _, _ in self.skill_boxes.values():
            c.itemconfig(rect, outline='#64748b', width=2)

    def _highlight_key(self, active_key: str | None):
        for key, (rect, _, _) in self.skill_boxes.items():
            if key == active_key:
                self.canvas.itemconfig(rect, outline='#facc15', width=3)
            else:
                self.canvas.itemconfig(rect, outline='#64748b', width=2)

    def _move_cursor(self, x: float, y: float):
        pts = [x, y, x, y + 14, x + 4, y + 11, x + 7, y + 16, x + 9, y + 15, x + 6, y + 10, x + 11, y + 10]
        self.canvas.coords(self.wow_cursor, *pts)
        self.canvas.itemconfig(self.wow_cursor, state='normal')

    def start(self):
        if self._after_id is None:
            self._loop()

    def stop(self):
        if self._after_id is not None:
            try:
                self.canvas.after_cancel(self._after_id)
            except Exception:
                pass
            self._after_id = None

    def _loop(self):
        self._tick = (self._tick + 1) % 120
        t = self._tick
        c = self.canvas

        if self.mode == 'priority':
            order = ['4', '2', '3', '1', '5', '6']
            idx = (t // 15) % len(order)
            k = order[idx]
            self._highlight_key(k)
            _, kx, ky = self.skill_boxes[k]
            self._move_cursor(kx + 15, ky + 15)
            c.itemconfig(self.status_text, text=f'建議優先順序：4 → 2 → 3 → 1 → 5 → 6（目前 {k}）', fill='#fde047')

        elif self.mode == 'f8':
            # 滑鼠從中央移動到 WA 目標方塊或目標血條，模擬按 F8 採集
            if t < 40:
                p = t / 40.0
                self._move_cursor(180 - 164 * p, 120 - 68 * p)
                c.itemconfig(self.f8_badge, text='')
                c.itemconfig(self.status_text, text='切回遊戲，將滑鼠移到目標色塊…', fill='#38bdf8')
            elif t < 80:
                self._move_cursor(16, 52)
                c.itemconfig(self.f8_badge, text='📸 按下 F8！已抓取 (X, Y, RGB)')
                c.itemconfig(self.status_text, text='✅ 已自動填入採色表格！', fill='#34d399')
            else:
                p = (t - 80) / 40.0
                self._move_cursor(16 + 310 * p, 52 + 88 * p)
                c.itemconfig(self.f8_badge, text='')
                c.itemconfig(self.status_text, text='也可對準目標血條按 F8 採集', fill='#38bdf8')

        elif self.mode == 'cast_guard':
            if t < 65:
                prog = t / 65.0
                c.itemconfig(self.player_hp_fill, fill='#1f2937')
                c.coords(self.player_cast_fill, 53, 129, 53 + int(144 * prog), 153)
                c.itemconfig(self.player_cast_fill, fill='#4b5563')
                c.itemconfig(self.player_label, text=f'吸血之觸  {prog * 1.5:.1f} / 1.5 秒')
                c.itemconfig(self.guard_dot, fill='#374151')
                c.itemconfig(self.guard_tag, text='🛡️ (518,750) 變暗：暫停按鍵，保護讀條！', fill='#fbbf24')
                c.itemconfig(self.status_text, text='🛡️ 施法條防打斷生效中', fill='#fbbf24')
                self._highlight_key('3')
            else:
                c.itemconfig(self.player_hp_fill, fill='#a8a29e')
                c.coords(self.player_cast_fill, 53, 129, 53, 153)
                c.itemconfig(self.player_label, text='烏躂躂  Lv.13   100%')
                c.itemconfig(self.guard_dot, fill='#e5e7eb')
                c.itemconfig(self.guard_tag, text='✅ 讀條結束恢復亮色：放行下一招', fill='#34d399')
                c.itemconfig(self.status_text, text='✅ 讀條完成，放行送鍵', fill='#34d399')
                self._highlight_key('2' if t < 95 else '4')

        elif self.mode == 'combat':
            hp_ratio = max(0.15, 1.0 - (t / 120.0) * 0.75)
            c.coords(self.mob_hp_bar, 196, 37, 196 + int(68 * hp_ratio), 41)
            c.coords(self.target_hp_fill, 263, 129, 263 + int(144 * hp_ratio), 153)
            if t < 25:
                self._highlight_key('2')
                c.itemconfig(self.status_text, text='⚡ 送出 [2] 心靈震爆', fill='#34d399')
                c.itemconfig(self.guard_tag, text='')
            elif t < 50:
                self._highlight_key('4')
                c.itemconfig(self.status_text, text='⚡ 送出 [4] 暗言術：瘟', fill='#34d399')
            elif t < 95:
                prog = (t - 50) / 45.0
                c.itemconfig(self.player_hp_fill, fill='#1f2937')
                c.coords(self.player_cast_fill, 53, 129, 53 + int(144 * prog), 153)
                c.itemconfig(self.player_label, text=f'精神鞭笞  {prog * 3.0:.1f} / 3.0 秒')
                c.itemconfig(self.guard_dot, fill='#374151')
                c.itemconfig(self.guard_tag, text='🛡️ 防打斷暫停中', fill='#fbbf24')
                c.itemconfig(self.status_text, text='🛡️ 引導 [6] 精神鞭笞（防打斷保護中）', fill='#fbbf24')
                self._highlight_key('6')
            else:
                c.itemconfig(self.player_hp_fill, fill='#a8a29e')
                c.coords(self.player_cast_fill, 53, 129, 53, 153)
                c.itemconfig(self.player_label, text='烏躂躂  Lv.13   100%')
                c.itemconfig(self.guard_dot, fill='#e5e7eb')
                c.itemconfig(self.guard_tag, text='')
                self._highlight_key('1')
                c.itemconfig(self.status_text, text='⚡ 送出 [1] 暗言術：痛', fill='#34d399')
        else:
            self._highlight_key(None)
            c.itemconfig(self.status_text, text='依照左側控制台指引操作即可', fill='#94a3b8')

        self._after_id = c.after(50, self._loop)


class GuidedTourController:
    """管理主控台互動導覽：虛擬滑鼠平滑移動、發光目標框、以及內嵌魔獸示範視窗。"""

    def __init__(self, app):
        self.app = app
        self.step_index = 0
        self.autoplay = True
        self._closed = False
        self._anim_after = None
        self._auto_after = None
        self._pulse_after = None
        self._pulse_phase = 0
        self._cur_x = 0.0
        self._cur_y = 0.0

        # 1. 透明浮層（繪製高亮紅/金框 + 虛擬滑鼠游標）
        self.overlay = tk.Toplevel(app.root)
        self.overlay.overrideredirect(True)
        self.overlay.attributes('-topmost', True)
        self._transparent_key = '#010203'
        try:
            self.overlay.attributes('-transparentcolor', self._transparent_key)
        except Exception:
            self._transparent_key = ''
        self.overlay_canvas = tk.Canvas(
            self.overlay,
            bg=self._transparent_key or '#0b101b',
            highlightthickness=0,
            bd=0,
        )
        self.overlay_canvas.pack(fill='both', expand=True)
        self.ring_id = self.overlay_canvas.create_rectangle(0, 0, 0, 0, outline='#facc15', width=3, state='hidden')
        self.ripple_id = self.overlay_canvas.create_oval(0, 0, 0, 0, outline='#38bdf8', width=2, state='hidden')
        self.pointer_id = self.overlay_canvas.create_polygon(
            0, 0, 0, 22, 6, 17, 11, 25, 14, 23, 9, 15, 17, 15,
            fill='#facc15', outline='#0f172a', width=2, state='hidden',
        )

        # 2. 解說與擬真魔獸示範卡片視窗
        self.card = tk.Toplevel(app.root)
        self.card.title('🎓 新手引導教學（互動演示）')
        self.card.configure(bg='#111827')
        self.card.attributes('-topmost', True)
        self.card.resizable(False, False)
        self.card.protocol('WM_DELETE_WINDOW', self.close)
        self.card.bind('<Escape>', lambda _e: self.close())

        frame = tk.Frame(self.card, bg='#111827', padx=14, pady=12, highlightbackground='#f59e0b', highlightthickness=2)
        frame.pack(fill='both', expand=True)

        self.title_lbl = tk.Label(
            frame, text='', bg='#111827', fg='#fbbf24',
            font=('Microsoft JhengHei UI', 11, 'bold'), anchor='w',
        )
        self.title_lbl.pack(fill='x')

        self.body_lbl = tk.Label(
            frame, text='', bg='#111827', fg='#e5e7eb',
            font=('Microsoft JhengHei UI', 9), justify='left', anchor='w',
        )
        self.body_lbl.pack(fill='x', pady=(6, 8))

        self.wow_scene = WowMiniScene(frame)
        self.wow_scene.canvas.pack(pady=(0, 10))
        self.wow_scene.start()

        btn_row = tk.Frame(frame, bg='#111827')
        btn_row.pack(fill='x')
        self.btn_auto = tk.Button(
            btn_row, text='⏸ 暫停自動播放', command=self.toggle_autoplay,
            bg='#1d4ed8', fg='#ffffff', relief='flat', padx=10, pady=5,
            font=('Microsoft JhengHei UI', 9, 'bold'), cursor='hand2',
        )
        self.btn_auto.pack(side='left')
        tk.Button(
            btn_row, text='◀ 上一步', command=self.prev_step,
            bg='#374151', fg='#f9fafb', relief='flat', padx=10, pady=5,
            font=('Microsoft JhengHei UI', 9), cursor='hand2',
        ).pack(side='left', padx=(8, 4))
        tk.Button(
            btn_row, text='下一步 ▶', command=self.next_step,
            bg='#059669', fg='#ffffff', relief='flat', padx=10, pady=5,
            font=('Microsoft JhengHei UI', 9, 'bold'), cursor='hand2',
        ).pack(side='left', padx=4)
        tk.Button(
            btn_row, text='✕ 關閉', command=self.close,
            bg='#7f1d1d', fg='#fecaca', relief='flat', padx=10, pady=5,
            font=('Microsoft JhengHei UI', 9), cursor='hand2',
        ).pack(side='right')

        self._sync_overlay_geometry()
        self._cur_x = self.overlay.winfo_width() / 2.0
        self._cur_y = 60.0
        self._place_card()
        self._pulse_loop()
        self.show_step(0)

    def _sync_overlay_geometry(self):
        root = self.app.root
        root.update_idletasks()
        x = root.winfo_rootx()
        y = root.winfo_rooty()
        w = max(root.winfo_width(), 600)
        h = max(root.winfo_height(), 400)
        self.overlay.geometry(f'{w}x{h}+{x}+{y}')

    def _place_card(self):
        root = self.app.root
        self.card.update_idletasks()
        sw = self.card.winfo_screenwidth()
        sh = self.card.winfo_screenheight()
        cw = 492
        ch = self.card.winfo_reqheight()
        x = min(sw - cw - 16, max(16, root.winfo_rootx() + root.winfo_width() - cw - 20))
        y = min(sh - ch - 48, max(20, root.winfo_rooty() + 68))
        self.card.geometry(f'+{x}+{y}')

    def _resolve_widget(self, attr_name: str):
        return getattr(self.app, attr_name, None)

    def _scroll_into_view(self, tab_key: str, widget):
        canvases = getattr(self.app, 'view_canvases', {})
        canvas = canvases.get(tab_key)
        if canvas is None or widget is None:
            return
        try:
            self.app.root.update_idletasks()
            body = getattr(self.app, f'{tab_key}_body', None)
            if body is None:
                return
            total_h = max(body.winfo_height(), 1)
            wy = widget.winfo_rooty() - body.winfo_rooty()
            frac = max(0.0, min(1.0, (wy - 90) / total_h))
            canvas.yview_moveto(frac)
            self.app.root.update_idletasks()
        except Exception:
            pass

    def show_step(self, index: int):
        if self._closed:
            return
        if self._auto_after is not None:
            self.card.after_cancel(self._auto_after)
            self._auto_after = None

        self.step_index = index % len(TOUR_STEPS)
        step = TOUR_STEPS[self.step_index]

        self.title_lbl.config(text=step['title'])
        self.body_lbl.config(text=step['body'])
        self.wow_scene.set_mode(step.get('wow_mode', 'idle'))

        # 自動切換主控台分頁並捲動到目標元件
        pages = getattr(self.app, 'view_pages', {})
        if step['tab'] in pages:
            self.app.main_tabs.select(pages[step['tab']])
            self.app.root.update_idletasks()

        target = self._resolve_widget(step['target'])
        self._scroll_into_view(step['tab'], target)
        self._sync_overlay_geometry()

        if target is not None and target.winfo_exists():
            rx = self.app.root.winfo_rootx()
            ry = self.app.root.winfo_rooty()
            tx = target.winfo_rootx() - rx
            ty = target.winfo_rooty() - ry
            tw = target.winfo_width()
            th = target.winfo_height()
            self.overlay_canvas.coords(self.ring_id, tx - 4, ty - 4, tx + tw + 4, ty + th + 4)
            self.overlay_canvas.itemconfig(self.ring_id, state='normal')
            self._animate_pointer_to(tx + tw * 0.5, ty + th * 0.5)
        else:
            self.overlay_canvas.itemconfig(self.ring_id, state='hidden')
            self.overlay_canvas.itemconfig(self.pointer_id, state='hidden')

        if self.autoplay:
            self._auto_after = self.card.after(6500, self.next_step)

    def _animate_pointer_to(self, dest_x: float, dest_y: float):
        if self._anim_after is not None:
            self.overlay.after_cancel(self._anim_after)
            self._anim_after = None
        start_x, start_y = self._cur_x, self._cur_y
        steps = 22

        def _step(i: int):
            if self._closed:
                return
            t = i / float(steps)
            # 平滑 ease-out 移動軌跡
            ease = 1.0 - (1.0 - t) ** 3
            cx = start_x + (dest_x - start_x) * ease
            cy = start_y + (dest_y - start_y) * ease
            self._cur_x, self._cur_y = cx, cy
            pts = [cx, cy, cx, cy + 22, cx + 6, cy + 17, cx + 11, cy + 25, cx + 14, cy + 23, cx + 9, cy + 15, cx + 17, cy + 15]
            self.overlay_canvas.coords(self.pointer_id, *pts)
            self.overlay_canvas.itemconfig(self.pointer_id, state='normal')
            if i < steps:
                self._anim_after = self.overlay.after(20, lambda: _step(i + 1))
            else:
                self._show_click_ripple(dest_x, dest_y)

        _step(0)

    def _show_click_ripple(self, x: float, y: float):
        def _expand(r: int):
            if self._closed:
                return
            if r > 22:
                self.overlay_canvas.itemconfig(self.ripple_id, state='hidden')
                return
            self.overlay_canvas.coords(self.ripple_id, x - r, y - r, x + r, y + r)
            self.overlay_canvas.itemconfig(self.ripple_id, state='normal')
            self.overlay.after(22, lambda: _expand(r + 3))

        _expand(4)

    def _pulse_loop(self):
        if self._closed:
            return
        self._pulse_phase = (self._pulse_phase + 1) % 20
        color = '#facc15' if self._pulse_phase < 10 else '#38bdf8'
        try:
            self.overlay_canvas.itemconfig(self.ring_id, outline=color)
        except Exception:
            return
        self._pulse_after = self.overlay.after(120, self._pulse_loop)

    def toggle_autoplay(self):
        self.autoplay = not self.autoplay
        if self.autoplay:
            self.btn_auto.config(text='⏸ 暫停自動播放', bg='#1d4ed8')
            self._auto_after = self.card.after(5500, self.next_step)
        else:
            self.btn_auto.config(text='▶ 繼續自動播放', bg='#0284c7')
            if self._auto_after is not None:
                self.card.after_cancel(self._auto_after)
                self._auto_after = None

    def next_step(self):
        self.show_step(self.step_index + 1)

    def prev_step(self):
        self.show_step(self.step_index - 1)

    def close(self):
        if self._closed:
            return
        self._closed = True
        for wid, aid in ((self.overlay, self._anim_after), (self.card, self._auto_after), (self.overlay, self._pulse_after)):
            if aid is not None:
                try:
                    wid.after_cancel(aid)
                except Exception:
                    pass
        self.wow_scene.stop()
        for win in (self.overlay, self.card):
            try:
                if win.winfo_exists():
                    win.destroy()
            except Exception:
                pass
        if getattr(self.app, 'guided_tour', None) is self:
            self.app.guided_tour = None
