"""置頂迷你控制列（無邊框視窗魔獸專用）：常用功能都做成按鈕，不用記組合鍵。

- 收合時只有一顆監控按鈕（跟以前一樣）；按「▸」展開成控制列：監控、單體／AoE、自動群怪、遊戲重新載入、場景、選單。
- 第二行顯示狀態：自動群怪偵測、遊戲端設定是否待生效、最後存檔時間；滑鼠移到按鈕上會顯示說明。
- 點按鈕不搶走魔獸視窗焦點（Win32 WS_EX_NOACTIVATE）：技能鍵照樣送進遊戲，「遊戲重新載入」也能立刻跳出確認視窗。
- 左鍵按住「⠿」或監控按鈕拖曳移動；位置與展開狀態自動記憶；右鍵開完整選單（含快捷鍵一覽）。
"""
import ctypes
import json
import os
from pathlib import Path
import tkinter as tk
from tkinter import messagebox

BG = '#1e293b'
BTN_BG = '#334155'
FG = '#f8fafc'
MUTED = '#94a3b8'
FONT = ('Microsoft JhengHei UI', 9, 'bold')
SMALL = ('Microsoft JhengHei UI', 8)

HOTKEY_HELP = (
    '⌨️ 快捷鍵一覽（迷你控制列都有對應按鈕，可以不用記）\n\n'
    'Delete　　　　啟動／停止監控\n'
    'Ctrl+Delete　開關迷你控制列\n'
    'Ctrl+Alt+1　　切換：練功升級邏輯\n'
    'Ctrl+Alt+2　　切換：副本打王邏輯\n'
    'Ctrl+Alt+3　　切換：戰場機動邏輯\n'
    'F7（可改）　　切換 單體 / AoE\n'
    'F12　　　　　急停（釣魚與監控）\n'
    'F8　　　　　　取色（設定節點座標時）\n'
    'F9 / F10　　　亮度校正\n\n'
    'Ctrl+Shift+F11 是 Python 透過 ESP32 自動按的「遊戲重新載入確認」，不用自己按。'
)


class MiniHudOverlay:
    """置頂迷你控制列（可直接浮在魔獸畫面上方操作）。"""

    DRAG_THRESHOLD_PX = 5

    def __init__(self, app):
        self.app = app
        self._press_root_x = 0
        self._press_root_y = 0
        self._win_start_x = 0
        self._win_start_y = 0
        self._dragging = False
        self._refresh_job = None
        self._hover_hint = None
        self._status_text = ''
        self._pos_file = self._resolve_pos_file()
        x, y, expanded = self._load_state()
        self.expanded = expanded

        self.window = tk.Toplevel(app.root)
        self.window.overrideredirect(True)
        self.window.attributes('-topmost', True)
        try:
            self.window.attributes('-alpha', 0.92)
        except Exception:
            pass
        self.window.configure(bg='#11141b')
        self.window.geometry(f'+{x}+{y}')

        self.frame = tk.Frame(self.window, bg=BG, highlightthickness=2, highlightbackground='#475569', padx=2, pady=2)
        self.frame.pack(fill='both', expand=True)
        self.row1 = tk.Frame(self.frame, bg=BG)
        self.row1.pack(fill='x')

        self.grip = tk.Label(self.row1, text='⠿', bg=BG, fg=MUTED, font=FONT, padx=3, cursor='fleur')
        self.grip.pack(side='left')
        # 監控按鈕：短按＝開始／停止監控，按住拖曳＝移動
        self.btn = tk.Label(self.row1, text='▶ 監控', bg=BG, fg=FG, font=FONT, padx=10, pady=5, cursor='hand2')
        self.btn.pack(side='left', fill='y')

        self.extra = tk.Frame(self.row1, bg=BG)
        self.btn_aoe = self._mk_button(self.extra, '🎯 單體', self._toggle_aoe, '切換 單體 / AoE（同 F7）')
        self.btn_auto = self._mk_button(self.extra, '🤖 自動', self._toggle_auto_aoe, '自動判別群怪 開／關（會自動存檔）')
        self.logic_buttons = {
            'quick': self._mk_button(self.extra, '練功', lambda: self._switch_logic('quick'), '練功升級邏輯（Ctrl+Alt+1）：瞬發優先、DoT 往後'),
            'boss': self._mk_button(self.extra, '打王', lambda: self._switch_logic('boss'), '副本打王邏輯（Ctrl+Alt+2）：完整爆發＋手動起手防 ADD'),
            'mobile': self._mk_button(self.extra, '戰場', lambda: self._switch_logic('mobile'), '戰場機動邏輯（Ctrl+Alt+3）：站著讀條、移動改瞬發'),
        }
        self.btn_reload = self._mk_button(self.extra, '⟳ 遊戲', self._game_reload, '在遊戲跳出「立即重新載入」確認視窗')
        self.btn_scene = self._mk_button(self.extra, '🗺️ 場景', self._scene_menu, '一鍵場景模式')
        self.btn_more = self._mk_button(self.extra, '☰', self._more_menu, '更多：快捷鍵一覽、全部停止、重設位置')

        self.toggle = tk.Label(self.row1, text='◂', bg=BG, fg=MUTED, font=FONT, padx=4, cursor='hand2')
        self.toggle.pack(side='right')
        self.toggle.bind('<ButtonRelease-1>', lambda e: self.set_expanded(not self.expanded))

        self.status = tk.Label(self.frame, text='', bg=BG, fg=MUTED, font=SMALL, anchor='w', justify='left', padx=4)

        for w in (self.frame, self.btn, self.grip):
            w.bind('<ButtonPress-1>', self._on_press)
            w.bind('<B1-Motion>', self._on_motion)
            w.bind('<ButtonRelease-1>', self._on_release)
        for w in (self.frame, self.btn, self.grip, self.toggle, self.status):
            w.bind('<Button-3>', self._on_right_click)

        self.menu = tk.Menu(self.window, tearoff=0, bg='#161b22', fg='#f0f6fc')
        self.menu.add_command(label='▶ 開始／停止監控', command=self._toggle_monitor)
        self.menu.add_command(label='🔥 切換 單體 / AoE', command=self._toggle_aoe)
        self.menu.add_command(label='🤖 自動判別群怪 開／關', command=self._toggle_auto_aoe)
        self.menu.add_command(label='⟳ 遊戲重新載入（套用 Python 設定）', command=self._game_reload)
        self.scene_menu = tk.Menu(self.menu, tearoff=0, bg='#161b22', fg='#f0f6fc')
        self.scene_menu.add_command(label='🗺️ 練等單刷', command=lambda: self._switch_scene('solo'))
        self.scene_menu.add_command(label='🏰 5人副本（手動開怪）', command=lambda: self._switch_scene('dungeon'))
        self.scene_menu.add_command(label='🎯 打木樁測試', command=lambda: self._switch_scene('dummy'))
        self.scene_menu.add_command(label='🎣 自動釣魚', command=lambda: self._switch_scene('fishing'))
        self.menu.add_cascade(label='🎯 一鍵場景模式', menu=self.scene_menu)
        self.logic_menu = tk.Menu(self.menu, tearoff=0, bg='#161b22', fg='#f0f6fc')
        self.logic_menu.add_command(label='🗡️ 練功升級 (Ctrl+Alt+1)', command=lambda: self._switch_logic('quick'))
        self.logic_menu.add_command(label='🏰 副本打王 (Ctrl+Alt+2)', command=lambda: self._switch_logic('boss'))
        self.logic_menu.add_command(label='⚡ 戰場機動 (Ctrl+Alt+3)', command=lambda: self._switch_logic('mobile'))
        self.menu.add_cascade(label='⚡ 快速技能邏輯', menu=self.logic_menu)
        self.menu.add_command(label='⚒️ 戰後自動拾取／剝皮 開／關', command=self._toggle_profession_assist)
        self.menu.add_separator()
        self.menu.add_command(label='⌨️ 快捷鍵一覽', command=self._show_hotkeys)
        self.menu.add_command(label='⛔ 全部停止（監控＋釣魚，並斷開 ESP32）', command=self._stop_everything)
        self.menu.add_command(label='📍 重設位置', command=self._reset_position)
        self.menu.add_command(label='✕ 關閉迷你控制列', command=self.close)

        self.set_expanded(expanded, save=False)
        self.window.after(50, self._apply_no_activate)
        self._poll()

    # ---------- 外觀 ----------
    def _mk_button(self, parent, text, command, tip):
        b = tk.Label(parent, text=text, bg=BTN_BG, fg=FG, font=FONT, padx=7, pady=4, cursor='hand2')
        b.pack(side='left', padx=(3, 0), fill='y')
        b.bind('<ButtonRelease-1>', lambda e: command())
        b.bind('<Button-3>', self._on_right_click)
        b.bind('<Enter>', lambda e, t=tip: self._hint(t))
        b.bind('<Leave>', lambda e: self._hint(None))
        return b

    def _hint(self, text):
        self._hover_hint = text
        self._render_status()

    def set_expanded(self, expanded: bool, save: bool = True):
        self.expanded = bool(expanded)
        if self.expanded:
            self.extra.pack(side='left', fill='y', after=self.btn)
            self.status.pack(fill='x', pady=(2, 0))
        else:
            self.extra.pack_forget()
            self.status.pack_forget()
        self.toggle.config(text='◂' if self.expanded else '▸')
        if save:
            self._save_state()

    def _apply_no_activate(self):
        """點擊不搶走魔獸視窗焦點：WS_EX_NOACTIVATE＋WS_EX_TOOLWINDOW（不出現在工作列）。"""
        if os.name != 'nt' or not self.window.winfo_exists():
            return
        try:
            from ctypes import wintypes
            user = ctypes.WinDLL('user32', use_last_error=True)
            hwnd = user.GetParent(self.window.winfo_id()) or self.window.winfo_id()
            get_long = getattr(user, 'GetWindowLongPtrW', None) or user.GetWindowLongW
            set_long = getattr(user, 'SetWindowLongPtrW', None) or user.SetWindowLongW
            get_long.argtypes = [wintypes.HWND, ctypes.c_int]
            get_long.restype = ctypes.c_ssize_t
            set_long.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_ssize_t]
            set_long.restype = ctypes.c_ssize_t
            GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW = -20, 0x08000000, 0x00000080
            style = get_long(hwnd, GWL_EXSTYLE)
            set_long(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
        except Exception:
            pass

    # ---------- 位置／展開狀態 ----------
    def _resolve_pos_file(self) -> Path | None:
        cfg_path = getattr(self.app, 'app_config_path', None)
        if not cfg_path:
            return None
        return Path(cfg_path).parent / 'mini_hud_pos.json'

    def _default_position(self) -> tuple[int, int]:
        sw = max(800, int(self.app.root.winfo_screenwidth()))
        return (max(24, sw - 420), 28)

    def _load_state(self) -> tuple[int, int, bool]:
        dx, dy = self._default_position()
        if not self._pos_file or not self._pos_file.is_file():
            return dx, dy, True
        try:
            raw = json.loads(self._pos_file.read_text(encoding='utf-8'))
            x = int(raw.get('x', dx))
            y = int(raw.get('y', dy))
            sw = max(800, int(self.app.root.winfo_screenwidth()))
            sh = max(600, int(self.app.root.winfo_screenheight()))
            x = max(0, min(sw - 60, x))
            y = max(0, min(sh - 32, y))
            return x, y, bool(raw.get('expanded', True))
        except (OSError, ValueError, TypeError):
            return dx, dy, True

    def _save_state(self):
        if not self._pos_file:
            return
        try:
            self._pos_file.write_text(json.dumps({
                'x': int(self.window.winfo_x()), 'y': int(self.window.winfo_y()), 'expanded': self.expanded,
            }), encoding='utf-8')
        except (OSError, tk.TclError):
            pass

    def _reset_position(self):
        x, y = self._default_position()
        self.window.geometry(f'+{x}+{y}')
        self.window.update_idletasks()
        self._save_state()

    # ---------- 拖曳 ----------
    def _on_press(self, event):
        self._press_root_x = event.x_root
        self._press_root_y = event.y_root
        self._win_start_x = self.window.winfo_x()
        self._win_start_y = self.window.winfo_y()
        self._dragging = False

    def _on_motion(self, event):
        dx = event.x_root - self._press_root_x
        dy = event.y_root - self._press_root_y
        if not self._dragging and (abs(dx) >= self.DRAG_THRESHOLD_PX or abs(dy) >= self.DRAG_THRESHOLD_PX):
            self._dragging = True
        if self._dragging:
            self.window.geometry(f'+{self._win_start_x + dx}+{self._win_start_y + dy}')

    def _on_release(self, event):
        if self._dragging:
            self._dragging = False
            self._save_state()
        elif event.widget is self.btn:
            self._toggle_monitor()

    def _on_right_click(self, event):
        try:
            self.menu.tk_popup(event.x_root, event.y_root)
        finally:
            self.menu.grab_release()

    # ---------- 動作 ----------
    def _toggle_monitor(self):
        # 只停監控、保留 ESP32 連線（以前用 stop_all 會連 UDP 一起斷，再按一次就開不起來）
        if self.app.is_running:
            self.app.stop_loop('mini_hud')
        else:
            self.app.start_loop()

    def _stop_everything(self):
        self.app.stop_all()

    def _toggle_aoe(self):
        if hasattr(self.app, 'toggle_aoe_from_ui'):
            self.app.toggle_aoe_from_ui()

    def _toggle_auto_aoe(self):
        """開關自動判別群怪：改設定頁的勾選框並自動存檔（監控中會用新設定重新啟動）。"""
        var = getattr(self.app, 'aoe_auto_detect_var', None)
        if var is None:
            return
        on = not bool(var.get())
        var.set(on)
        if on and hasattr(self.app, 'aoe_enabled_var') and not self.app.aoe_enabled_var.get():
            self.app.aoe_enabled_var.set(True)          # 自動判別需要先啟用 AoE 切換
        if hasattr(self.app, 'save_config_from_entries'):
            self.app.save_config_from_entries(auto=True)
        if hasattr(self.app, 'log_msg'):
            self.app.log_msg('🤖 自動判別群怪：' + ('開啟' if on else '關閉'))

    def _game_reload(self):
        import game_reload
        game_reload.request_game_reload(self.app, '迷你控制列：遊戲重新載入')

    def _switch_scene(self, scene_id: str):
        if hasattr(self.app, 'apply_scene_mode'):
            self.app.apply_scene_mode(scene_id)

    def _switch_logic(self, preset_id: str):
        if hasattr(self.app, 'apply_combat_logic_preset'):
            self.app.apply_combat_logic_preset(preset_id)

    def _toggle_profession_assist(self):
        v_loot = getattr(self.app, 'prof_auto_loot_var', None)
        v_skin = getattr(self.app, 'prof_auto_skin_var', None)
        if v_loot is None or v_skin is None:
            return
        next_on = not (bool(v_loot.get()) or bool(v_skin.get()))
        v_loot.set(next_on)
        v_skin.set(next_on)
        import profession_ui
        profession_ui.save(self.app, quiet=True)
        if hasattr(self.app, 'log_msg'):
            self.app.log_msg('⚒️ 戰後自動拾取＋剝皮：' + ('開啟' if next_on else '關閉'))

    def _popup_below(self, menu, widget):
        try:
            menu.tk_popup(widget.winfo_rootx(), widget.winfo_rooty() + widget.winfo_height())
        finally:
            menu.grab_release()

    def _scene_menu(self):
        self._popup_below(self.scene_menu, self.btn_scene)

    def _more_menu(self):
        self._popup_below(self.menu, self.btn_more)

    def _show_hotkeys(self):
        messagebox.showinfo('快捷鍵一覽', HOTKEY_HELP, parent=self.window)

    # ---------- 狀態更新 ----------
    def _render_status(self):
        if self._hover_hint:
            self.status.config(text=self._hover_hint, fg='#fde68a')
        else:
            self.status.config(text=self._status_text or '就緒', fg=MUTED)

    @staticmethod
    def _short(text, n=24):
        text = str(text or '').strip()
        return text if len(text) <= n else text[:n - 1] + '…'

    def status_parts(self, snap: dict, running: bool) -> list[str]:
        """第二行狀態文字（拆出來方便測試）。"""
        parts = []
        auto_var = getattr(self.app, 'aoe_auto_detect_var', None)
        auto_on = bool(auto_var.get()) if auto_var is not None else False
        if not snap.get('enabled'):
            parts.append('AoE 未啟用')
        elif auto_on:
            if running and snap.get('auto_detect') and not snap.get('auto_ready'):
                parts.append('自動群怪：/eab 沒設「附近敵人數」')
            elif running and snap.get('auto_ready'):
                parts.append('自動群怪：' + ('偵測到多隻怪' if snap.get('auto_lit') else '偵測中'))
            else:
                parts.append('自動群怪：開始監控後偵測')
        game = getattr(self.app, 'game_sync_status_var', None)
        game_txt = game.get() if game is not None else ''
        if game_txt:
            parts.append(self._short(game_txt))
        saved = getattr(self.app, 'autosave_status_var', None)
        saved_txt = saved.get() if saved is not None else ''
        if saved_txt.startswith('💾 已存檔'):
            parts.append(saved_txt.split('（')[0].replace('💾 已存檔', '已存檔'))
        elif saved_txt.startswith(('✏️', '⚠️')):
            parts.append(self._short(saved_txt))
        return parts

    def _poll(self):
        if not self.window.winfo_exists():
            return
        snap = self.app.get_aoe_snapshot() if hasattr(self.app, 'get_aoe_snapshot') else {'enabled': False, 'active': False}
        running = bool(self.app.is_running)
        if running:
            is_dry = getattr(getattr(self.app, 'controller', None), 'output_mode', 'normal') == 'dry_run'
            if is_dry:
                txt, bg, fg, bd = '● DRY', '#7f1d1d', '#fecaca', '#ef4444'
            elif snap.get('enabled') and snap.get('active'):
                txt, bg, fg, bd = '🔥 AoE', '#c2410c', '#ffffff', '#fb923c'
            else:
                txt, bg, fg, bd = '● 監控中', '#15803d', '#ffffff', '#22c55e'
        else:
            txt, bg, fg, bd = '▶ 監控', BG, '#e2e8f0', '#475569'
        self.btn.config(text=txt, bg=bg, fg=fg)
        self.frame.config(highlightbackground=bd)

        if self.expanded:
            active = bool(snap.get('enabled') and snap.get('active'))
            self.btn_aoe.config(text='🔥 AoE' if active else '🎯 單體', bg='#c2410c' if active else BTN_BG)
            auto_var = getattr(self.app, 'aoe_auto_detect_var', None)
            auto_on = bool(auto_var.get()) if auto_var is not None else False
            self.btn_auto.config(text='🤖 自動' if auto_on else '🤖 手動', bg='#1d4ed8' if auto_on else BTN_BG)
            cur_logic = getattr(self.app, 'active_logic_preset', '')
            logic_colors = {'quick': '#15803d', 'boss': '#b45309', 'mobile': '#7e22ce'}
            for lid, lbtn in getattr(self, 'logic_buttons', {}).items():
                lbtn.config(bg=logic_colors[lid] if cur_logic == lid else BTN_BG)
            self._status_text = '｜'.join(self.status_parts(snap, running))
            self._render_status()
        self._refresh_job = self.window.after(250, self._poll)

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
