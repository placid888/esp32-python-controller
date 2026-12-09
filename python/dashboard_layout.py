"""Figma-inspired dark gaming theme & 4-tab dashboard layout shell."""
import ctypes
import tkinter as tk
from tkinter import ttk

PALETTE = {
    'bg_app': '#11141b',
    'bg_card': '#1a1e29',
    'bg_input': '#0d1017',
    'bg_btn': '#252b3b',
    'bg_btn_hover': '#333c50',
    'bg_btn_active': '#1e2433',
    'border': '#333c50',
    'fg': '#f1f5fa',
    'fg_muted': '#94a3b8',
    'fg_disabled': '#52607a',
    'gold': '#f59e0b',
    'gold_hover': '#d97706',
    'gold_tint': '#2a2216',
    'green': '#10b981',
    'green_hover': '#059669',
    'green_tint': '#0f2922',
    'red': '#dc2626',
    'red_hover': '#b91c1c',
    'red_text': '#f87171',
    'cyan': '#38bdf8',
}


def enable_dark_titlebar(window):
    """Enable Windows 10/11 immersive dark title bar if supported."""
    try:
        window.update_idletasks()
        hwnd = ctypes.windll.user32.GetParent(window.winfo_id())
        if not hwnd:
            hwnd = window.winfo_id()
        value = ctypes.c_int(1)
        # DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Win11 / Win10 20H1+), fallback 19
        for attr in (20, 19):
            res = ctypes.windll.dwmapi.DwmSetWindowAttribute(
                hwnd, attr, ctypes.byref(value), ctypes.sizeof(value)
            )
            if res == 0:
                break
    except Exception:
        pass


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


def apply_dark_theme(root):
    p = PALETTE
    root.configure(bg=p['bg_app'])
    enable_dark_titlebar(root)

    # Style combobox dropdown popups and menus
    root.option_add('*TCombobox*Listbox.background', p['bg_card'])
    root.option_add('*TCombobox*Listbox.foreground', p['fg'])
    root.option_add('*TCombobox*Listbox.selectBackground', p['gold'])
    root.option_add('*TCombobox*Listbox.selectForeground', p['bg_app'])
    root.option_add('*TCombobox*Listbox.font', ('Microsoft JhengHei UI', 9))

    # 全域停用未展開狀態下 Combobox 的滾輪切換選項，避免誤觸改動比對模式或開戰設定
    disable_combobox_wheel(root)

    style = ttk.Style(root)
    try:
        style.theme_use('clam')
    except Exception:
        pass

    # Base containers
    style.configure('.', background=p['bg_card'], foreground=p['fg'], bordercolor=p['border'])
    style.configure('App.TFrame', background=p['bg_app'])
    style.configure('TFrame', background=p['bg_card'])

    # Labels
    style.configure('TLabel', background=p['bg_card'], foreground=p['fg'], font=('Microsoft JhengHei UI', 9))
    style.configure('App.TLabel', background=p['bg_app'], foreground=p['fg'], font=('Microsoft JhengHei UI', 9))
    style.configure('Muted.TLabel', background=p['bg_card'], foreground=p['fg_muted'], font=('Microsoft JhengHei UI', 9))
    style.configure('AppMuted.TLabel', background=p['bg_app'], foreground=p['fg_muted'], font=('Microsoft JhengHei UI', 9))

    # Cards (LabelFrame)
    style.configure(
        'TLabelframe',
        background=p['bg_card'],
        bordercolor=p['border'],
        lightcolor=p['border'],
        darkcolor=p['border'],
        borderwidth=1,
        relief='solid',
    )
    style.configure(
        'TLabelframe.Label',
        background=p['bg_card'],
        foreground=p['gold'],
        font=('Microsoft JhengHei UI', 10, 'bold'),
        padding=(6, 0),
    )

    # Notebook & Tabs
    style.configure(
        'TNotebook',
        background=p['bg_app'],
        bordercolor=p['border'],
        tabmargins=(2, 4, 2, 6),
        borderwidth=0,
    )
    style.configure(
        'TNotebook.Tab',
        background=p['bg_card'],
        foreground=p['fg_muted'],
        bordercolor=p['border'],
        lightcolor=p['bg_card'],
        darkcolor=p['bg_card'],
        font=('Microsoft JhengHei UI', 10, 'bold'),
        padding=(16, 8),
        focuscolor=p['bg_card'],
    )
    style.map(
        'TNotebook.Tab',
        background=[('selected', p['gold_tint']), ('active', p['bg_btn'])],
        foreground=[('selected', p['gold']), ('active', p['fg'])],
        bordercolor=[('selected', p['gold'])],
    )

    # Buttons
    style.configure(
        'TButton',
        background=p['bg_btn'],
        foreground=p['fg'],
        bordercolor=p['border'],
        lightcolor=p['bg_btn'],
        darkcolor=p['bg_btn'],
        focuscolor=p['border'],
        font=('Microsoft JhengHei UI', 9, 'bold'),
        padding=(10, 5),
        relief='flat',
    )
    style.map(
        'TButton',
        background=[('disabled', '#161a24'), ('pressed', p['bg_btn_active']), ('active', p['bg_btn_hover'])],
        foreground=[('disabled', p['fg_disabled']), ('active', p['fg'])],
        bordercolor=[('active', p['fg_muted']), ('disabled', '#232938')],
    )

    style.configure(
        'Primary.TButton',
        background=p['green'],
        foreground='#071a12',
        bordercolor=p['green'],
        lightcolor=p['green'],
        darkcolor=p['green'],
        font=('Microsoft JhengHei UI', 9, 'bold'),
        padding=(12, 5),
    )
    style.map(
        'Primary.TButton',
        background=[('disabled', '#162822'), ('pressed', '#047857'), ('active', p['green_hover'])],
        foreground=[('disabled', '#3b6b59'), ('active', '#ffffff')],
    )

    style.configure(
        'Gold.TButton',
        background=p['gold'],
        foreground='#11141b',
        bordercolor=p['gold'],
        lightcolor=p['gold'],
        darkcolor=p['gold'],
        font=('Microsoft JhengHei UI', 9, 'bold'),
        padding=(12, 5),
    )
    style.map(
        'Gold.TButton',
        background=[('disabled', '#2b2416'), ('pressed', '#b45309'), ('active', p['gold_hover'])],
        foreground=[('disabled', '#6e5a33'), ('active', '#11141b')],
    )

    style.configure(
        'Danger.TButton',
        background=p['red'],
        foreground='#ffffff',
        bordercolor=p['red'],
        lightcolor=p['red'],
        darkcolor=p['red'],
        font=('Microsoft JhengHei UI', 9, 'bold'),
        padding=(10, 5),
    )
    style.map(
        'Danger.TButton',
        background=[('disabled', '#2b181c'), ('pressed', '#991b1b'), ('active', p['red_hover'])],
        foreground=[('disabled', '#6e3d42'), ('active', '#ffffff')],
    )

    # Inputs: Entry, Combobox, Spinbox
    for widget in ('TEntry', 'TCombobox', 'TSpinbox'):
        style.configure(
            widget,
            fieldbackground=p['bg_input'],
            background=p['bg_btn'],
            foreground=p['fg'],
            insertcolor=p['gold'],
            bordercolor=p['border'],
            lightcolor=p['border'],
            darkcolor=p['border'],
            arrowcolor=p['fg_muted'],
            selectbackground=p['gold'],
            selectforeground=p['bg_app'],
            padding=(6, 4),
        )
        style.map(
            widget,
            fieldbackground=[('readonly', p['bg_input']), ('disabled', '#141822')],
            foreground=[('disabled', p['fg_disabled'])],
            bordercolor=[('focus', p['gold'])],
            arrowcolor=[('active', p['fg'])],
        )

    # Checkbutton & Radiobutton
    for widget in ('TCheckbutton', 'TRadiobutton'):
        style.configure(
            widget,
            background=p['bg_card'],
            foreground=p['fg'],
            indicatorbackground=p['bg_input'],
            indicatorforeground=p['gold'],
            font=('Microsoft JhengHei UI', 9),
        )
        style.map(
            widget,
            background=[('active', p['bg_card'])],
            foreground=[('disabled', p['fg_disabled']), ('active', p['fg'])],
            indicatorbackground=[('selected', p['gold']), ('active', p['bg_btn'])],
            indicatorforeground=[('selected', p['bg_app'])],
        )

    # Scrollbar
    style.configure(
        'Vertical.TScrollbar',
        background=p['bg_btn'],
        troughcolor=p['bg_app'],
        bordercolor=p['bg_app'],
        arrowcolor=p['fg_muted'],
        relief='flat',
    )
    style.map(
        'Vertical.TScrollbar',
        background=[('active', p['bg_btn_hover']), ('pressed', p['gold'])],
    )

    # Separator
    style.configure('TSeparator', background=p['border'])

    return style


def fit_window_to_screen(root, preferred_w=1180, preferred_h=840, min_w=960, min_h=620):
    """Size and place the main window inside the usable desktop work area."""
    work_left, work_top = 0, 0
    work_w = max(800, int(root.winfo_screenwidth()))
    work_h = max(600, int(root.winfo_screenheight()))
    try:
        from ctypes import wintypes
        rect = wintypes.RECT()
        if ctypes.windll.user32.SystemParametersInfoW(0x0030, 0, ctypes.byref(rect), 0):
            rw = int(rect.right - rect.left)
            rh = int(rect.bottom - rect.top)
            if rw >= 640 and rh >= 480:
                work_left, work_top, work_w, work_h = int(rect.left), int(rect.top), rw, rh
    except Exception:
        pass

    w = max(320, min(preferred_w, work_w - 40))
    h = max(320, min(preferred_h, work_h - 60))
    root.minsize(min(min_w, w), min(min_h, h))
    x = work_left + max(10, (work_w - w) // 2)
    y = work_top + 16
    root.geometry(f'{w}x{h}+{x}+{y}')


def shell(app):
    p = PALETTE
    apply_dark_theme(app.root)
    fit_window_to_screen(app.root)

    header = ttk.Frame(app.root, style='App.TFrame', padding=(16, 12, 16, 8))
    header.pack(fill='x')
    header.columnconfigure(0, weight=1)

    title_col = ttk.Frame(header, style='App.TFrame')
    title_col.grid(row=0, column=0, sticky='w')
    ttk.Label(
        title_col,
        text='ESP32 控制器控制台',
        style='App.TLabel',
        font=('Microsoft JhengHei UI', 15, 'bold'),
    ).pack(anchor='w')
    ttk.Label(
        title_col,
        text='魔獸世界硬體 HID 自動化 · 戰鬥 · 釣魚 · 視覺採色',
        style='AppMuted.TLabel',
    ).pack(anchor='w', pady=(1, 0))

    # Top-right guided tour button, ESP32 badge, and emergency stop
    tk.Button(
        header,
        text='🎓 新手教學',
        command=getattr(app, 'start_guided_tour', lambda: None),
        bg='#1d4ed8',
        fg='#ffffff',
        activebackground='#2563eb',
        activeforeground='#ffffff',
        font=('Microsoft JhengHei UI', 9, 'bold'),
        relief='flat',
        padx=12,
        pady=6,
        cursor='hand2',
    ).grid(row=0, column=1, sticky='e', padx=(8, 0))

    app.header_badge = tk.Label(
        header,
        text='● UDP 待命',
        bg=p['bg_card'],
        fg=p['fg_muted'],
        font=('Microsoft JhengHei UI', 9, 'bold'),
        padx=12,
        pady=5,
        highlightthickness=1,
        highlightbackground=p['border'],
    )
    app.header_badge.grid(row=0, column=2, sticky='e', padx=(8, 8))

    app.btn_stop_all = tk.Button(
        header,
        text='⏹ 停止全部',
        command=app.stop_all,
        bg=p['red'],
        fg='#ffffff',
        activebackground=p['red_hover'],
        activeforeground='#ffffff',
        font=('Microsoft JhengHei UI', 9, 'bold'),
        relief='flat',
        padx=14,
        pady=6,
        cursor='hand2',
    )
    app.btn_stop_all.grid(row=0, column=3, sticky='e')

    app.main_tabs = ttk.Notebook(app.root)
    app.main_tabs.pack(fill='both', expand=True, padx=14, pady=(2, 12))

    canvases = {}
    bodies = {}
    app.view_pages = {}
    tabs = [
        ('dashboard', '⚔️ 戰鬥主控台'),
        ('fishing', '🎣 自動釣魚'),
        ('profession', '⚒️ 生活專業'),
        ('skills', '🎯 技能與採色設定'),
        ('settings', '⚙️ 硬體與進階'),
        ('reports', '📊 戰鬥報告'),
    ]
    for key, title in tabs:
        page = ttk.Frame(app.main_tabs, style='App.TFrame')
        app.main_tabs.add(page, text=title)
        app.view_pages[key] = page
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

    def wheel(event):
        # 在純文字紀錄區或展開的下拉清單內捲動時，不要連帶捲動外層頁面
        if isinstance(event.widget, (tk.Text, tk.Listbox)):
            return
        current = app.main_tabs.index(app.main_tabs.select())
        canvas = list(canvases.values())[current]
        canvas.yview_scroll(int(-event.delta / 120), 'units')

    app.root.bind('<MouseWheel>', wheel, add='+')

    app.dashboard_body = bodies['dashboard']
    app.fishing_body = bodies['fishing']
    app.profession_body = bodies['profession']
    app.skills_body = bodies['skills']
    app.settings_body = bodies['settings']
    app.reports_body = bodies['reports']
    app.view_canvases = canvases

    # Compatibility aliases for profile / spec / backup sub-modules.
    app.profile_parent = app.skills_body
    app.character_parent = app.skills_body
    app.advanced_parent = app.settings_body
    app.body = app.settings_body
    app.body_canvas = canvases['settings']
