"""商業軟體風格的深色主題與「側欄導覽 + 頂部列 + 狀態列」版面骨架。

設計原則：
- 只負責外觀，不改變任何業務邏輯。
- 保留 app.main_tabs（ttk.Notebook）作為頁面容器，僅隱藏其頁籤列，
  因此既有的 main_tabs.select(...) 呼叫（gui / guided_tour / scene_modes）全部照常可用。
- 保留舊有樣式名稱（Primary / Gold / Danger.TButton、App.TFrame 等）以相容各子模組。
"""
import ctypes
import time
import tkinter as tk
from pathlib import Path
from tkinter import ttk

# 全域字型：微軟正黑體 UI 同時支援中英文，避免 Segoe UI 缺中文字形
FONT = 'Microsoft JhengHei UI'

PALETTE = {
    # 背景層次：側欄 < 應用底 < 卡片 < 浮起元素
    'bg_sidebar': '#0b0d12',
    'bg_app': '#0f1117',
    'bg_card': '#161922',
    'bg_card_alt': '#1b1f2b',
    'bg_input': '#0c0e14',
    'bg_btn': '#222736',
    'bg_btn_hover': '#2c3346',
    'bg_btn_active': '#1a1f2c',
    'border': '#252a39',
    'border_strong': '#343b50',
    # 文字
    'fg': '#e8ecf4',
    'fg_muted': '#8b95a8',
    'fg_disabled': '#4b5468',
    # 品牌主色（藍）
    'accent': '#4f8cff',
    'accent_hover': '#3b76ea',
    'accent_pressed': '#2f63c9',
    'accent_tint': '#15213a',
    # 語意色（保留舊鍵名以相容）
    'gold': '#f5b041',
    'gold_hover': '#e09a26',
    'gold_tint': '#2a2316',
    'green': '#22c55e',
    'green_hover': '#16a34a',
    'green_tint': '#0f2a1c',
    'red': '#ef4444',
    'red_hover': '#dc2626',
    'red_text': '#f87171',
    'cyan': '#38bdf8',
}

# 各頁面：鍵值、側欄圖示、側欄名稱、頂部列副標題
PAGES = [
    ('dashboard', '⚔', '戰鬥主控台', '連線狀態、視覺監控與即時戰鬥決策'),
    ('fishing', '🎣', '自動釣魚', '釣魚流程、音訊偵測與 UAC 監控'),
    ('profession', '⚒', '生活專業', '採集、製作與專業輔助'),
    ('skills', '🎯', '技能與採色', '職業專精、技能節點與螢幕採色校準'),
    ('settings', '⚙', '硬體與進階', 'ESP32 硬體、LCD、Wi-Fi 與備份還原'),
    ('reports', '📊', '戰鬥報告', '戰鬥紀錄分析與效率報表'),
    ('versions', '🏷', '版本資訊', 'Python 主控台、ESP32 韌體與遊戲 UI 插件版本對照'),
]

# 連線狀態徽章：文字模板、文字色、底色、框線色
BADGE_STATES = {
    'idle': ('● UDP 待命', 'fg_muted', 'bg_card', 'border'),
    'waiting': ('● UDP 等待回覆 {host}', 'gold', 'gold_tint', 'gold'),
    'connected': ('● ESP32 已連線 {host}', 'green', 'green_tint', 'green'),
}


def enable_dark_titlebar(window):
    """啟用 Windows 10/11 深色標題列（不支援的系統自動略過）。"""
    try:
        window.update_idletasks()
        hwnd = ctypes.windll.user32.GetParent(window.winfo_id())
        if not hwnd:
            hwnd = window.winfo_id()
        value = ctypes.c_int(1)
        # DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Win11 / Win10 20H1+)，舊版退回 19
        for attr in (20, 19):
            res = ctypes.windll.dwmapi.DwmSetWindowAttribute(
                hwnd, attr, ctypes.byref(value), ctypes.sizeof(value)
            )
            if res == 0:
                break
    except (AttributeError, OSError) as exc:
        # 非 Windows 或 DWM 不可用時僅提示，不中斷程式
        print(f'[UI提示] 無法啟用深色標題列：{exc}')


def disable_combobox_wheel(root):
    """停用所有 ttk.Combobox 的滑鼠滾輪切換選項行為，防止捲動頁面時誤改設定。

    採用在 'TCombobox' 類別層級解除滾輪綁定，而非在個別元件回傳 'break'，
    如此游標停在下拉選單上時，滾輪事件仍能正常向上冒泡給外層畫布捲動頁面，
    且點開後的下拉清單（Listbox）依然可以正常使用滾輪捲動。
    """
    wheel_sequences = (
        '<MouseWheel>',
        '<Shift-MouseWheel>',
        '<Alt-MouseWheel>',
        '<Button-4>',
        '<Button-5>',
    )
    for seq in wheel_sequences:
        try:
            root.unbind_class('TCombobox', seq)
        except tk.TclError as exc:
            # 明確捕捉並回報 Tcl 綁定解除失敗，避免靜默吞掉錯誤
            print(f'[UI警告] 無法解除 TCombobox {seq} 滾輪綁定：{exc}')


def _button_style(style, name, bg, fg, hover, pressed, disabled_bg, disabled_fg, padding=(12, 6)):
    """建立一組扁平化按鈕樣式（一般／滑過／按下／停用）。"""
    style.configure(
        name,
        background=bg,
        foreground=fg,
        bordercolor=bg,
        lightcolor=bg,
        darkcolor=bg,
        focuscolor=bg,
        font=(FONT, 9, 'bold'),
        padding=padding,
        relief='flat',
    )
    style.map(
        name,
        background=[('disabled', disabled_bg), ('pressed', pressed), ('active', hover)],
        bordercolor=[('disabled', disabled_bg), ('pressed', pressed), ('active', hover)],
        lightcolor=[('pressed', pressed), ('active', hover)],
        darkcolor=[('pressed', pressed), ('active', hover)],
        foreground=[('disabled', disabled_fg)],
    )


def apply_dark_theme(root):
    """套用全域 ttk 深色主題；所有子模組的 ttk 元件會自動繼承。"""
    p = PALETTE
    root.configure(bg=p['bg_app'])
    enable_dark_titlebar(root)

    # 下拉清單（Combobox 彈出的 Listbox）與選單配色
    root.option_add('*TCombobox*Listbox.background', p['bg_card_alt'])
    root.option_add('*TCombobox*Listbox.foreground', p['fg'])
    root.option_add('*TCombobox*Listbox.selectBackground', p['accent'])
    root.option_add('*TCombobox*Listbox.selectForeground', '#ffffff')
    root.option_add('*TCombobox*Listbox.font', (FONT, 9))
    root.option_add('*TCombobox*Listbox.relief', 'flat')
    root.option_add('*Menu.background', p['bg_card_alt'])
    root.option_add('*Menu.foreground', p['fg'])
    root.option_add('*Menu.activeBackground', p['accent'])
    root.option_add('*Menu.activeForeground', '#ffffff')

    # 全域停用未展開狀態下 Combobox 的滾輪切換選項，避免誤觸改動比對模式或開戰設定
    disable_combobox_wheel(root)

    style = ttk.Style(root)
    try:
        style.theme_use('clam')
    except tk.TclError as exc:
        print(f'[UI警告] 無法切換至 clam 主題：{exc}')

    # ---- 基礎容器 ----
    style.configure('.', background=p['bg_card'], foreground=p['fg'], bordercolor=p['border'],
                    font=(FONT, 9), troughcolor=p['bg_input'], focuscolor=p['accent'])
    style.configure('App.TFrame', background=p['bg_app'])
    style.configure('TFrame', background=p['bg_card'])
    style.configure('Card.TFrame', background=p['bg_card'])

    # ---- 文字 ----
    style.configure('TLabel', background=p['bg_card'], foreground=p['fg'], font=(FONT, 9))
    style.configure('App.TLabel', background=p['bg_app'], foreground=p['fg'], font=(FONT, 9))
    style.configure('Muted.TLabel', background=p['bg_card'], foreground=p['fg_muted'], font=(FONT, 9))
    style.configure('AppMuted.TLabel', background=p['bg_app'], foreground=p['fg_muted'], font=(FONT, 9))

    # ---- 卡片（LabelFrame）：細框線 + 加大內距，標題用白色粗體 ----
    style.configure(
        'TLabelframe',
        background=p['bg_card'],
        bordercolor=p['border'],
        lightcolor=p['border'],
        darkcolor=p['border'],
        borderwidth=1,
        relief='solid',
        padding=12,
    )
    style.configure(
        'TLabelframe.Label',
        background=p['bg_card'],
        foreground=p['fg'],
        font=(FONT, 10, 'bold'),
        padding=(4, 2),
    )

    # ---- 子頁面內的 Notebook（底線式頁籤）----
    style.configure('TNotebook', background=p['bg_card'], bordercolor=p['border'],
                    tabmargins=(0, 2, 0, 0), borderwidth=0)
    style.configure(
        'TNotebook.Tab',
        background=p['bg_card'],
        foreground=p['fg_muted'],
        bordercolor=p['bg_card'],
        lightcolor=p['bg_card'],
        darkcolor=p['bg_card'],
        focuscolor=p['bg_card'],
        font=(FONT, 9, 'bold'),
        padding=(14, 7),
    )
    style.map(
        'TNotebook.Tab',
        background=[('selected', p['accent_tint']), ('active', p['bg_btn'])],
        foreground=[('selected', p['accent']), ('active', p['fg'])],
        lightcolor=[('selected', p['accent'])],
    )

    # ---- 主頁面容器：隱藏頁籤列，改由左側側欄切換 ----
    style.configure('Main.TNotebook', background=p['bg_app'], borderwidth=0, tabmargins=0,
                    bordercolor=p['bg_app'], lightcolor=p['bg_app'], darkcolor=p['bg_app'])
    style.layout('Main.TNotebook.Tab', [])
    style.layout('Main.TNotebook', [('Notebook.client', {'sticky': 'nswe'})])

    # ---- 按鈕層級：一般 / 主要（品牌藍）/ 成功（綠）/ 強調（金）/ 危險（紅）----
    _button_style(style, 'TButton', p['bg_btn'], p['fg'], p['bg_btn_hover'], p['bg_btn_active'],
                  '#151923', p['fg_disabled'], padding=(10, 5))
    style.map('TButton', foreground=[('disabled', p['fg_disabled']), ('active', '#ffffff')])
    _button_style(style, 'Primary.TButton', p['accent'], '#ffffff', p['accent_hover'],
                  p['accent_pressed'], '#18233a', '#4a5f86')
    _button_style(style, 'Success.TButton', p['green'], '#06170d', p['green_hover'],
                  '#15803d', '#13261b', '#3b6b4f')
    _button_style(style, 'Gold.TButton', p['gold'], '#1a1306', p['gold_hover'],
                  '#c2841a', '#2b2416', '#6e5a33')
    _button_style(style, 'Danger.TButton', p['red'], '#ffffff', p['red_hover'],
                  '#b91c1c', '#2b181c', '#6e3d42', padding=(10, 5))

    # ---- 輸入元件：Entry / Combobox / Spinbox，聚焦時品牌藍框線 ----
    for widget in ('TEntry', 'TCombobox', 'TSpinbox'):
        style.configure(
            widget,
            fieldbackground=p['bg_input'],
            background=p['bg_btn'],
            foreground=p['fg'],
            insertcolor=p['accent'],
            bordercolor=p['border_strong'],
            lightcolor=p['bg_input'],
            darkcolor=p['bg_input'],
            arrowcolor=p['fg_muted'],
            selectbackground=p['accent'],
            selectforeground='#ffffff',
            padding=(8, 5),
        )
        style.map(
            widget,
            fieldbackground=[('readonly', p['bg_input']), ('disabled', '#12151d')],
            foreground=[('disabled', p['fg_disabled'])],
            bordercolor=[('focus', p['accent']), ('active', p['fg_muted'])],
            lightcolor=[('focus', p['accent'])],
            arrowcolor=[('active', p['fg'])],
        )

    # ---- 核取 / 單選 ----
    for widget in ('TCheckbutton', 'TRadiobutton'):
        style.configure(
            widget,
            background=p['bg_card'],
            foreground=p['fg'],
            indicatorbackground=p['bg_input'],
            indicatorforeground='#ffffff',
            indicatormargin=(0, 0, 6, 0),
            font=(FONT, 9),
        )
        style.map(
            widget,
            background=[('active', p['bg_card'])],
            foreground=[('disabled', p['fg_disabled']), ('active', '#ffffff')],
            indicatorbackground=[('selected', p['accent']), ('active', p['bg_btn'])],
            indicatorforeground=[('selected', '#ffffff')],
        )

    # ---- 細版捲軸（移除上下箭頭，只保留滑塊）----
    for orient in ('Vertical', 'Horizontal'):
        name = f'{orient}.TScrollbar'
        sticky = 'ns' if orient == 'Vertical' else 'we'
        style.layout(name, [(f'{orient}.Scrollbar.trough', {
            'sticky': sticky,
            'children': [(f'{orient}.Scrollbar.thumb', {'expand': '1', 'sticky': 'nswe'})],
        })])
        style.configure(name, background=p['bg_btn_hover'], troughcolor=p['bg_app'],
                        bordercolor=p['bg_app'], lightcolor=p['bg_btn_hover'],
                        darkcolor=p['bg_btn_hover'], arrowsize=10, relief='flat', gripcount=0)
        style.map(name, background=[('pressed', p['accent']), ('active', p['fg_disabled'])])

    # ---- 表格（Treeview）----
    style.configure('Treeview', background=p['bg_input'], fieldbackground=p['bg_input'],
                    foreground=p['fg'], bordercolor=p['border'], lightcolor=p['border'],
                    darkcolor=p['border'], rowheight=26, font=(FONT, 9))
    style.map('Treeview', background=[('selected', p['accent_tint'])],
              foreground=[('selected', '#ffffff')])
    style.configure('Treeview.Heading', background=p['bg_card_alt'], foreground=p['fg_muted'],
                    bordercolor=p['border'], lightcolor=p['bg_card_alt'], darkcolor=p['bg_card_alt'],
                    relief='flat', font=(FONT, 9, 'bold'), padding=(8, 5))
    style.map('Treeview.Heading', background=[('active', p['bg_btn'])])

    # ---- 進度條 / 滑桿 / 分隔線 ----
    style.configure('Horizontal.TProgressbar', background=p['accent'], troughcolor=p['bg_input'],
                    bordercolor=p['border'], lightcolor=p['accent'], darkcolor=p['accent'], thickness=8)
    style.configure('Horizontal.TScale', background=p['accent'], troughcolor=p['bg_input'],
                    bordercolor=p['border'], lightcolor=p['accent'], darkcolor=p['accent'])
    style.configure('TSeparator', background=p['border'])

    return style


def fit_window_to_screen(root, preferred_w=1280, preferred_h=860, min_w=980, min_h=620):
    """依桌面可用工作區大小，置中擺放主視窗。"""
    work_left, work_top = 0, 0
    work_w = max(800, int(root.winfo_screenwidth()))
    work_h = max(600, int(root.winfo_screenheight()))
    try:
        from ctypes import wintypes
        rect = wintypes.RECT()
        # SPI_GETWORKAREA：取得扣除工作列後的可用區域
        if ctypes.windll.user32.SystemParametersInfoW(0x0030, 0, ctypes.byref(rect), 0):
            rw = int(rect.right - rect.left)
            rh = int(rect.bottom - rect.top)
            if rw >= 640 and rh >= 480:
                work_left, work_top, work_w, work_h = int(rect.left), int(rect.top), rw, rh
    except (AttributeError, OSError) as exc:
        print(f'[UI提示] 無法取得桌面工作區，改用螢幕尺寸：{exc}')

    w = max(320, min(preferred_w, work_w - 40))
    h = max(320, min(preferred_h, work_h - 60))
    root.minsize(min(min_w, w), min(min_h, h))
    x = work_left + max(10, (work_w - w) // 2)
    y = work_top + 16
    root.geometry(f'{w}x{h}+{x}+{y}')


def _flat_button(parent, text, command, bg, hover, fg='#ffffff', padx=14, pady=6):
    """建立帶滑過變色效果的扁平 tk.Button。"""
    btn = tk.Button(
        parent, text=text, command=command, bg=bg, fg=fg,
        activebackground=hover, activeforeground=fg,
        font=(FONT, 9, 'bold'), relief='flat', bd=0,
        padx=padx, pady=pady, cursor='hand2',
    )
    btn.bind('<Enter>', lambda e: btn.configure(bg=hover))
    btn.bind('<Leave>', lambda e: btn.configure(bg=bg))
    return btn


def _load_logo(root, size=30):
    """載入品牌圖示並縮放；載入失敗時回傳 None 改用文字圖示。"""
    logo_path = Path(__file__).resolve().parent / 'assets' / 'esp32_console.png'
    if not logo_path.is_file():
        return None
    try:
        from PIL import Image, ImageTk
        img = Image.open(logo_path).convert('RGBA').resize((size, size), Image.LANCZOS)
        return ImageTk.PhotoImage(img, master=root)
    except (ImportError, OSError, ValueError) as exc:
        print(f'[UI提示] 品牌圖示載入失敗，改用文字圖示：{exc}')
        return None


def set_status_badge(app, state, host=''):
    """更新頂部連線徽章與底部狀態列（state：idle / waiting / connected）。"""
    if state not in BADGE_STATES:
        raise ValueError(f'未知的連線狀態：{state!r}')
    p = PALETTE
    template, fg_key, bg_key, border_key = BADGE_STATES[state]
    text = template.format(host=host).strip()
    badge = getattr(app, 'header_badge', None)
    if badge is not None:
        badge.config(text=text, fg=p[fg_key], bg=p[bg_key], highlightbackground=p[border_key])
    conn = getattr(app, 'status_conn_label', None)
    if conn is not None:
        conn.config(text=text, fg=p[fg_key] if state != 'idle' else p['fg_muted'])


def _build_sidebar(app, root):
    """左側導覽列：品牌、頁面選單、底部快捷操作。"""
    p = PALETTE
    sidebar = tk.Frame(root, bg=p['bg_sidebar'], width=212)
    sidebar.pack(side='left', fill='y')
    sidebar.pack_propagate(False)
    tk.Frame(root, bg=p['border'], width=1).pack(side='left', fill='y')

    # 品牌區
    brand = tk.Frame(sidebar, bg=p['bg_sidebar'])
    brand.pack(fill='x', padx=16, pady=(18, 20))
    app._brand_logo = _load_logo(root)
    if app._brand_logo is not None:
        tk.Label(brand, image=app._brand_logo, bg=p['bg_sidebar']).pack(side='left')
    else:
        tk.Label(brand, text='◆', bg=p['bg_sidebar'], fg=p['accent'],
                 font=(FONT, 18, 'bold')).pack(side='left')
    brand_text = tk.Frame(brand, bg=p['bg_sidebar'])
    brand_text.pack(side='left', padx=(10, 0))
    tk.Label(brand_text, text='ESP32 Controller', bg=p['bg_sidebar'], fg=p['fg'],
             font=(FONT, 11, 'bold')).pack(anchor='w')
    tk.Label(brand_text, text='WoW HID Console', bg=p['bg_sidebar'], fg=p['fg_muted'],
             font=(FONT, 8)).pack(anchor='w')

    tk.Label(sidebar, text='功能選單', bg=p['bg_sidebar'], fg=p['fg_disabled'],
             font=(FONT, 8, 'bold')).pack(anchor='w', padx=18, pady=(0, 6))

    app.nav_items = {}

    def make_item(key, icon, label):
        # 每個選單項目：左側 3px 指示條 + 圖示 + 名稱
        row = tk.Frame(sidebar, bg=p['bg_sidebar'], cursor='hand2')
        row.pack(fill='x', padx=10, pady=1)
        bar = tk.Frame(row, bg=p['bg_sidebar'], width=3)
        bar.pack(side='left', fill='y')
        ico = tk.Label(row, text=icon, bg=p['bg_sidebar'], fg=p['fg_muted'],
                       font=('Segoe UI Emoji', 11), width=2)
        ico.pack(side='left', padx=(10, 6), pady=8)
        txt = tk.Label(row, text=label, bg=p['bg_sidebar'], fg=p['fg_muted'],
                       font=(FONT, 10, 'bold'), anchor='w')
        txt.pack(side='left', fill='x', expand=True)
        parts = (row, ico, txt)

        def on_click(_e=None):
            app.main_tabs.select(app.view_pages[key])

        def on_enter(_e=None):
            if app._active_page != key:
                for w in parts:
                    w.configure(bg=p['bg_card'])
                ico.configure(fg=p['fg'])
                txt.configure(fg=p['fg'])

        def on_leave(_e=None):
            if app._active_page != key:
                _paint_nav(app, key, False)

        for w in parts:
            w.bind('<Button-1>', on_click)
            w.bind('<Enter>', on_enter)
            w.bind('<Leave>', on_leave)
        app.nav_items[key] = (row, bar, ico, txt)

    for key, icon, label, _sub in PAGES:
        make_item(key, icon, label)

    # 底部：新手教學
    footer = tk.Frame(sidebar, bg=p['bg_sidebar'])
    footer.pack(side='bottom', fill='x', padx=14, pady=14)
    _flat_button(footer, '🎓  新手教學', getattr(app, 'start_guided_tour', lambda: None),
                 p['bg_btn'], p['bg_btn_hover'], fg=p['fg']).pack(fill='x')


def _paint_nav(app, key, active):
    """繪製選單項目的選取／未選取狀態。"""
    p = PALETTE
    row, bar, ico, txt = app.nav_items[key]
    bg = p['accent_tint'] if active else p['bg_sidebar']
    for w in (row, ico, txt):
        w.configure(bg=bg)
    bar.configure(bg=p['accent'] if active else p['bg_sidebar'])
    ico.configure(fg=p['accent'] if active else p['fg_muted'])
    txt.configure(fg=p['fg'] if active else p['fg_muted'])


def _build_statusbar(app, root):
    """底部狀態列：輸出模式、連線狀態、時鐘。"""
    p = PALETTE
    tk.Frame(root, bg=p['border'], height=1).pack(side='bottom', fill='x')
    bar = tk.Frame(root, bg=p['bg_sidebar'], height=26)
    bar.pack(side='bottom', fill='x')
    bar.pack_propagate(False)

    controller = getattr(app, 'controller', None)
    is_dry = getattr(controller, 'output_mode', '') == 'dry_run'
    mode_text = '◉ Dry Run 模擬模式' if is_dry else '◉ UDP 實機輸出'
    tk.Label(bar, text=mode_text, bg=p['bg_sidebar'], fg=p['gold'] if is_dry else p['cyan'],
             font=(FONT, 8, 'bold')).pack(side='left', padx=(12, 14))
    app.status_conn_label = tk.Label(bar, text='● UDP 待命', bg=p['bg_sidebar'],
                                     fg=p['fg_muted'], font=(FONT, 8))
    app.status_conn_label.pack(side='left')

    clock = tk.Label(bar, text='', bg=p['bg_sidebar'], fg=p['fg_muted'], font=(FONT, 8))
    clock.pack(side='right', padx=12)
    try:
        from version_info import APP_VERSION
        ver_label = f'v{APP_VERSION} · ESP32-S3 · HID over UDP'
    except Exception:
        ver_label = 'ESP32-S3 · HID over UDP'
    tk.Label(bar, text=ver_label, bg=p['bg_sidebar'], fg=p['fg_disabled'],
             font=(FONT, 8)).pack(side='right', padx=(0, 14))

    def tick():
        # 每秒更新時鐘；視窗關閉後元件已銷毀則停止排程
        try:
            clock.configure(text=time.strftime('%Y-%m-%d  %H:%M:%S'))
            root.after(1000, tick)
        except tk.TclError:
            return

    tick()


def shell(app):
    """建立主視窗骨架並回填各頁面 body 給 gui.py 使用。"""
    p = PALETTE
    root = app.root
    apply_dark_theme(root)
    fit_window_to_screen(root)
    app._active_page = None

    _build_statusbar(app, root)
    _build_sidebar(app, root)

    content = tk.Frame(root, bg=p['bg_app'])
    content.pack(side='left', fill='both', expand=True)

    # ---- 頂部列：頁面標題 / 副標 + 連線徽章 + 停止全部 ----
    header = tk.Frame(content, bg=p['bg_app'])
    header.pack(fill='x', padx=24, pady=(16, 10))
    title_col = tk.Frame(header, bg=p['bg_app'])
    title_col.pack(side='left', fill='x', expand=True)
    app.page_title_label = tk.Label(title_col, text='', bg=p['bg_app'], fg=p['fg'],
                                    font=(FONT, 16, 'bold'))
    app.page_title_label.pack(anchor='w')
    app.page_subtitle_label = tk.Label(title_col, text='', bg=p['bg_app'], fg=p['fg_muted'],
                                       font=(FONT, 9))
    app.page_subtitle_label.pack(anchor='w', pady=(2, 0))

    app.btn_stop_all = _flat_button(header, '⏹  停止全部', app.stop_all, p['red'], p['red_hover'], padx=16, pady=7)
    app.btn_stop_all.pack(side='right')
    app.header_badge = tk.Label(
        header, text='● UDP 待命', bg=p['bg_card'], fg=p['fg_muted'],
        font=(FONT, 9, 'bold'), padx=12, pady=6,
        highlightthickness=1, highlightbackground=p['border'],
    )
    app.header_badge.pack(side='right', padx=(0, 10))
    tk.Frame(content, bg=p['border'], height=1).pack(fill='x', padx=24)

    # ---- 頁面容器：隱藏頁籤的 Notebook，保留 select() 相容性 ----
    app.main_tabs = ttk.Notebook(content, style='Main.TNotebook')
    app.main_tabs.pack(fill='both', expand=True, padx=(14, 6), pady=(8, 6))

    canvases = {}
    bodies = {}
    app.view_pages = {}
    page_meta = {}
    for key, _icon, label, subtitle in PAGES:
        page = ttk.Frame(app.main_tabs, style='App.TFrame')
        app.main_tabs.add(page, text=label)
        app.view_pages[key] = page
        page_meta[str(page)] = (key, label, subtitle)
        canvas = tk.Canvas(page, bg=p['bg_app'], highlightthickness=0, bd=0)
        bar = ttk.Scrollbar(page, orient='vertical', command=canvas.yview)
        canvas.configure(yscrollcommand=bar.set)
        bar.pack(side='right', fill='y')
        canvas.pack(side='left', fill='both', expand=True)
        body = ttk.Frame(canvas, style='App.TFrame')
        item = canvas.create_window((0, 0), window=body, anchor='nw')
        body.bind('<Configure>', lambda e, c=canvas: c.configure(scrollregion=c.bbox('all')))
        canvas.bind('<Configure>', lambda e, c=canvas, i=item: c.itemconfigure(i, width=e.width))
        canvases[key] = canvas
        bodies[key] = body

    def on_tab_changed(_e=None):
        # 無論是點側欄或程式呼叫 select()，都同步側欄高亮與頂部標題
        meta = page_meta.get(app.main_tabs.select())
        if meta is None:
            return
        key, label, subtitle = meta
        if app._active_page:
            _paint_nav(app, app._active_page, False)
        app._active_page = key
        _paint_nav(app, key, True)
        app.page_title_label.configure(text=label)
        app.page_subtitle_label.configure(text=subtitle)

    app.main_tabs.bind('<<NotebookTabChanged>>', on_tab_changed, add='+')
    on_tab_changed()

    def wheel(event):
        # 在純文字紀錄區或展開的下拉清單內捲動時，不要連帶捲動外層頁面
        if isinstance(event.widget, (tk.Text, tk.Listbox)):
            return
        current = app.main_tabs.index(app.main_tabs.select())
        canvas = list(canvases.values())[current]
        canvas.yview_scroll(int(-event.delta / 120), 'units')

    root.bind('<MouseWheel>', wheel, add='+')

    app.dashboard_body = bodies['dashboard']
    app.fishing_body = bodies['fishing']
    app.profession_body = bodies['profession']
    app.skills_body = bodies['skills']
    app.settings_body = bodies['settings']
    app.reports_body = bodies['reports']
    app.versions_body = bodies['versions']
    app.view_canvases = canvases

    # 相容子模組（profile / spec / backup）使用的別名
    app.profile_parent = app.skills_body
    app.character_parent = app.skills_body
    app.advanced_parent = app.settings_body
    app.body = app.settings_body
    app.body_canvas = canvases['settings']
