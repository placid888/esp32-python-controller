"""ESP32-S3 雙模式 LCD（240×135 ST7789）樣式設定、即時預覽編輯器與 UDP 同步模組。"""
import copy
import re
import tkinter as tk
from tkinter import colorchooser, ttk

import profile_store

DEFAULT_TEST_MESSAGE = "LCD OK"

ICON_CHOICES = (
    ("none", "無圖案"),
    ("dagger", "匕首 (盜賊)"),
    ("swords", "雙劍 (近戰)"),
    ("shield", "盾牌 (保命)"),
    ("flame", "火焰 (AoE)"),
    ("skull", "骷髏 (王戰)"),
    ("star", "星星 (重點)"),
    ("fish", "魚 (釣魚)"),
)
VALID_ICONS = frozenset(k for k, _ in ICON_CHOICES)

# 16x16 像素圖案點陣（與 ESP32-S3 lcd_ui.c 完全一致，供 Python 畫布 1:1 預覽）
ICON_BITMAPS = {
    "dagger": [
        ".............##.",
        "............###.",
        "...........###..",
        "..........###...",
        ".........###....",
        "........###.....",
        ".......###......",
        "......###.......",
        ".....###........",
        "..#####.........",
        "...###..........",
        "..###.#.........",
        ".###............",
        "###.............",
        "##..............",
        "................",
    ],
    "swords": [
        ".##..........##.",
        ".###........###.",
        "..###......###..",
        "...###....###...",
        "....###..###....",
        ".....######.....",
        "......####......",
        ".....######.....",
        "....###..###....",
        "..####....####..",
        "...##......##...",
        "..###......###..",
        ".###........###.",
        ".##..........##.",
        "................",
        "................",
    ],
    "shield": [
        "......####......",
        "...##########...",
        "..############..",
        "..###..##..###..",
        "..###..##..###..",
        "..###..##..###..",
        "..############..",
        "..###..##..###..",
        "...###.##.###...",
        "...###.##.###...",
        "....########....",
        ".....######.....",
        "......####......",
        ".......##.......",
        "................",
        "................",
    ],
    "flame": [
        ".......##.......",
        "......###.......",
        "......####......",
        ".....#####......",
        "....###.###.....",
        "...###...###....",
        "...##..#..##....",
        "..###.###.###...",
        "..###.###.###...",
        "..###.###.###...",
        "..####...####...",
        "...#########....",
        "....#######.....",
        ".....#####......",
        "................",
        "................",
    ],
    "skull": [
        "....########....",
        "..############..",
        ".##############.",
        ".##############.",
        ".###...##...###.",
        ".###...##...###.",
        ".##############.",
        "..#####..#####..",
        "..############..",
        "...##########...",
        "....##.##.##....",
        "....##.##.##....",
        "....########....",
        "................",
        "................",
        "................",
    ],
    "star": [
        ".......##.......",
        ".......##.......",
        "......####......",
        "......####......",
        ".##############.",
        "..############..",
        "...##########...",
        "....########....",
        "....########....",
        "...####..####...",
        "...###....###...",
        "..###......###..",
        "..##........##..",
        "................",
        "................",
        "................",
    ],
    "fish": [
        "................",
        "......#####.....",
        "....#########...",
        "...###########..",
        ".#..#######.###.",
        ".##.######...##.",
        ".##############.",
        ".##############.",
        ".##.###########.",
        ".#..##########..",
        "...###########..",
        "....#########...",
        "......#####.....",
        "................",
        "................",
        "................",
    ],
}

THEME_PRESETS = {
    "盜賊暗影金": {
        "icon": "dagger",
        "title_text": "ROGUE",
        "key_prefix": "KEY:",
        "bg_color": "#0A0D14",
        "st_header_color": "#1E3A8A",
        "aoe_header_color": "#D97706",
        "pause_header_color": "#4B5563",
        "key_color": "#FACC15",
        "stat_color": "#38BDF8",
        "icon_color": "#F59E0B",
        "header_scale": 2,
        "key_scale": 0,
    },
    "海盜藍橘": {
        "icon": "swords",
        "title_text": "OUTLAW",
        "key_prefix": "ATK:",
        "bg_color": "#0B1220",
        "st_header_color": "#0284C7",
        "aoe_header_color": "#EA580C",
        "pause_header_color": "#475569",
        "key_color": "#FDE047",
        "stat_color": "#34D399",
        "icon_color": "#FB923C",
        "header_scale": 2,
        "key_scale": 4,
    },
    "極簡高對比": {
        "icon": "none",
        "title_text": "",
        "key_prefix": "",
        "bg_color": "#000000",
        "st_header_color": "#15803D",
        "aoe_header_color": "#B91C1C",
        "pause_header_color": "#374151",
        "key_color": "#FFFFFF",
        "stat_color": "#A3E635",
        "icon_color": "#FFFFFF",
        "header_scale": 2,
        "key_scale": 4,
    },
    "經典預設": {
        "icon": "none",
        "title_text": "",
        "key_prefix": "KEY:",
        "bg_color": "#000000",
        "st_header_color": "#0040C0",
        "aoe_header_color": "#D97706",
        "pause_header_color": "#4B5563",
        "key_color": "#FFFF00",
        "stat_color": "#00FFFF",
        "icon_color": "#FFFFFF",
        "header_scale": 2,
        "key_scale": 0,
    },
}

_HEX_RE = re.compile(r"^#[0-9A-Fa-f]{6}$")


def defaults() -> dict:
    """回傳 ESP32 LCD 顯示樣式預設值。"""
    return {
        "test_message": DEFAULT_TEST_MESSAGE,
        "title_text": "",
        "key_prefix": "KEY:",
        "icon": "dagger",
        "bg_color": "#0A0D14",
        "st_header_color": "#1E3A8A",
        "aoe_header_color": "#D97706",
        "pause_header_color": "#4B5563",
        "key_color": "#FACC15",
        "stat_color": "#38BDF8",
        "icon_color": "#F59E0B",
        "header_scale": 2,
        "key_scale": 0,  # 0=自動縮放, 2=小, 3=中, 4=大
        "show_rate": True,
        "show_counts": True,
        "show_footer": True,
    }


def sanitize_ascii(text, max_len: int = 15, fallback: str = DEFAULT_TEST_MESSAGE) -> str:
    """過濾為 ESP32 內建 5×7 點陣字型支援的可列印 ASCII 字元並限制長度。"""
    raw = "".join(ch for ch in str(text or "") if 32 <= ord(ch) <= 126).strip()
    if not raw:
        return fallback
    return raw[:max_len]


def sanitize_hex_color(value, fallback: str) -> str:
    """驗證並正規化 #RRGGBB 色碼。"""
    s = str(value or "").strip().upper()
    if _HEX_RE.fullmatch(s):
        return s
    return fallback


def validate(raw=None) -> dict:
    """驗證並正規化完整 lcd_display 設定字典，相容舊版僅含 test_message 的設定檔。"""
    d = defaults()
    if not isinstance(raw, dict):
        return d

    if isinstance(raw.get("test_message"), str) and raw["test_message"].strip():
        d["test_message"] = sanitize_ascii(raw["test_message"], 15, DEFAULT_TEST_MESSAGE)
    elif isinstance(raw.get("labels"), dict) and isinstance(raw["labels"].get("test_message"), str):
        d["test_message"] = sanitize_ascii(raw["labels"]["test_message"], 15, DEFAULT_TEST_MESSAGE)

    if "title_text" in raw:
        d["title_text"] = sanitize_ascii(raw.get("title_text", ""), 12, "")
    if "key_prefix" in raw:
        d["key_prefix"] = sanitize_ascii(raw.get("key_prefix", ""), 6, "")

    icon = str(raw.get("icon", d["icon"]) or "none").lower()
    d["icon"] = icon if icon in VALID_ICONS else d["icon"]

    for ck in ("bg_color", "st_header_color", "aoe_header_color", "pause_header_color", "key_color", "stat_color", "icon_color"):
        if ck in raw:
            d[ck] = sanitize_hex_color(raw.get(ck), d[ck])

    try:
        hs = int(raw.get("header_scale", d["header_scale"]))
        d["header_scale"] = 1 if hs <= 1 else 2
    except (TypeError, ValueError):
        pass

    try:
        ks = int(raw.get("key_scale", d["key_scale"]))
        d["key_scale"] = ks if ks in (0, 2, 3, 4) else 0
    except (TypeError, ValueError):
        pass

    for bk in ("show_rate", "show_counts", "show_footer"):
        if bk in raw:
            d[bk] = bool(raw.get(bk))

    return d


def load(path) -> dict:
    """從目前啟用 Profile 載入並驗證 lcd_display 設定。"""
    try:
        saved = profile_store.active(path).get("lcd_display", {})
        return validate(saved)
    except (OSError, ValueError, KeyError, TypeError):
        return defaults()


def to_udp_command(settings: dict) -> dict:
    """轉換為 ESP32-S3 韌體可解析的輕量 lcd_style UDP JSON 指令（不超過 512 bytes）。"""
    cfg = validate(settings)
    return {
        "action": "lcd_style",
        "title": cfg["title_text"],
        "key_prefix": cfg["key_prefix"],
        "icon": cfg["icon"],
        "bg": cfg["bg_color"],
        "hdr_st": cfg["st_header_color"],
        "hdr_aoe": cfg["aoe_header_color"],
        "hdr_pause": cfg["pause_header_color"],
        "key_col": cfg["key_color"],
        "stat_col": cfg["stat_color"],
        "icon_col": cfg["icon_color"],
        "hdr_scale": cfg["header_scale"],
        "key_scale": cfg["key_scale"],
        "show_rate": cfg["show_rate"],
        "show_counts": cfg["show_counts"],
        "show_footer": cfg["show_footer"],
    }


def commands(settings) -> list[dict]:
    """回傳同步至 ESP32-S3 LCD 的指令清單。"""
    return [to_udp_command(settings)]


class LcdEditor:
    """ESP32-S3（240×135 ST7789）所見即所得 LCD 樣式編輯器與測試視窗。"""

    def __init__(self, app):
        self.app = app
        self.cfg = validate(getattr(app, "lcd_display", None))
        self.preview_mode = tk.StringVar(value="ST")

        self.window = tk.Toplevel(app.root)
        self.window.title("🖥️ ESP32-S3 LCD 樣式與資訊自訂編輯器（240×135 ST7789）")
        self.window.geometry("940x620")
        self.window.minsize(880, 580)
        self.window.configure(bg="#0d1117")
        try:
            from dashboard_layout import enable_dark_titlebar
            enable_dark_titlebar(self.window)
        except Exception:
            pass

        self._build_ui()
        self._redraw_preview()

    def _build_ui(self):
        root_box = tk.Frame(self.window, bg="#0d1117", padx=12, pady=10)
        root_box.pack(fill="both", expand=True)
        root_box.grid_columnconfigure(0, weight=5)
        root_box.grid_columnconfigure(1, weight=6)
        root_box.grid_rowconfigure(0, weight=1)

        # === 左欄：即時預覽畫布 (480x270 = 240x135 2x) + 主題快速套用 + 測試按鈕 ===
        left = tk.Frame(root_box, bg="#161b22", padx=12, pady=10, highlightbackground="#30363d", highlightthickness=1)
        left.grid(row=0, column=0, sticky="nsew", padx=(0, 10))

        tk.Label(
            left, text="📺 ST7789 即時預覽（240×135 等比例 2 倍顯示）",
            bg="#161b22", fg="#38bdf8", font=("Microsoft JhengHei UI", 10, "bold"),
        ).pack(anchor="w")

        mode_row = tk.Frame(left, bg="#161b22")
        mode_row.pack(fill="x", pady=(6, 8))
        tk.Label(mode_row, text="預覽狀態：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).pack(side="left")
        for mid, mlabel in (("ST", "單體 ST"), ("AOE", "群怪 AoE"), ("PAUSED", "暫停 PAUSED")):
            tk.Radiobutton(
                mode_row, text=mlabel, value=mid, variable=self.preview_mode,
                command=self._redraw_preview, bg="#161b22", fg="#e2e8f0",
                selectcolor="#0d1117", activebackground="#161b22", activeforeground="#ffffff",
                font=("Microsoft JhengHei UI", 8, "bold"),
            ).pack(side="left", padx=6)

        # 模擬硬體外框 + 480x270 Canvas
        bezel = tk.Frame(left, bg="#020617", padx=8, pady=8, highlightbackground="#475569", highlightthickness=2)
        bezel.pack(pady=(2, 10))
        self.preview_canvas = tk.Canvas(bezel, width=480, height=270, bg="#000000", highlightthickness=0)
        self.preview_canvas.pack()

        # 快速主題列
        theme_box = tk.Frame(left, bg="#161b22")
        theme_box.pack(fill="x", pady=(4, 8))
        tk.Label(theme_box, text="🎨 快速套用主題：", bg="#161b22", fg="#fbbf24", font=("Microsoft JhengHei UI", 9, "bold")).pack(anchor="w", pady=(0, 4))
        tbtn_row = tk.Frame(theme_box, bg="#161b22")
        tbtn_row.pack(fill="x")
        for tname in THEME_PRESETS:
            tk.Button(
                tbtn_row, text=tname, command=lambda n=tname: self._apply_theme(n),
                bg="#21262d", fg="#e6edf3", activebackground="#30363d", activeforeground="#ffffff",
                relief="flat", padx=8, pady=4, font=("Microsoft JhengHei UI", 8), cursor="hand2",
            ).pack(side="left", padx=(0, 6))

        # 測試文字與切回釣魚
        test_row = tk.Frame(left, bg="#161b22")
        test_row.pack(fill="x", pady=(8, 6))
        tk.Label(test_row, text="測試訊息（英數 ≤15字）：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).pack(side="left")
        self.test_msg_var = tk.StringVar(value=self.cfg["test_message"])
        tk.Entry(test_row, textvariable=self.test_msg_var, width=16, bg="#0d1117", fg="#f0f6fc", insertbackground="#ffffff", relief="flat").pack(side="left", padx=6)
        tk.Button(
            test_row, text="送出測試字", command=self.send_test_only,
            bg="#1f6feb", fg="#ffffff", relief="flat", padx=8, pady=3, font=("Microsoft JhengHei UI", 8, "bold"), cursor="hand2",
        ).pack(side="left")

        self.message = tk.StringVar(value="提示：ESP32 內建 5×7 ASCII 點陣字型，文字欄位請輸入英數字與符號；設定將存入 ESP32 NVS 斷電記憶。")
        tk.Label(
            left, textvariable=self.message, bg="#161b22", fg="#94a3b8",
            font=("Microsoft JhengHei UI", 8), wraplength=480, justify="left",
        ).pack(anchor="w", pady=(6, 0))

        # === 右欄：文字、圖案、顏色、字體大小與顯示項目設定 ===
        right = tk.Frame(root_box, bg="#161b22", padx=12, pady=10, highlightbackground="#30363d", highlightthickness=1)
        right.grid(row=0, column=1, sticky="nsew")

        tk.Label(right, text="⚙️ 自訂顯示內容與樣式", bg="#161b22", fg="#f0f6fc", font=("Microsoft JhengHei UI", 10, "bold")).pack(anchor="w", pady=(0, 8))

        # 1. 文字與圖案
        f_txt = tk.Frame(right, bg="#161b22")
        f_txt.pack(fill="x", pady=(0, 8))

        tk.Label(f_txt, text="自訂標題 (留空=自動專精)：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).grid(row=0, column=0, sticky="w", pady=3)
        self.title_var = tk.StringVar(value=self.cfg["title_text"])
        self.title_var.trace_add("write", lambda *_: self._sync_vars_to_preview())
        tk.Entry(f_txt, textvariable=self.title_var, width=18, bg="#0d1117", fg="#f0f6fc", insertbackground="#ffffff", relief="flat").grid(row=0, column=1, sticky="w", padx=6)

        tk.Label(f_txt, text="按鍵前綴 (如 KEY: / 空)：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).grid(row=1, column=0, sticky="w", pady=3)
        self.prefix_var = tk.StringVar(value=self.cfg["key_prefix"])
        self.prefix_var.trace_add("write", lambda *_: self._sync_vars_to_preview())
        tk.Entry(f_txt, textvariable=self.prefix_var, width=12, bg="#0d1117", fg="#f0f6fc", insertbackground="#ffffff", relief="flat").grid(row=1, column=1, sticky="w", padx=6)

        tk.Label(f_txt, text="像素圖案 (16×16)：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).grid(row=2, column=0, sticky="w", pady=3)
        self._icon_label_to_id = {lbl: kid for kid, lbl in ICON_CHOICES}
        self._icon_id_to_label = {kid: lbl for kid, lbl in ICON_CHOICES}
        self.icon_var = tk.StringVar(value=self._icon_id_to_label.get(self.cfg["icon"], "無圖案"))
        icon_cb = ttk.Combobox(f_txt, textvariable=self.icon_var, values=[lbl for _, lbl in ICON_CHOICES], state="readonly", width=16)
        icon_cb.grid(row=2, column=1, sticky="w", padx=6)
        icon_cb.bind("<<ComboboxSelected>>", lambda _e: self._sync_vars_to_preview())

        # 2. 字體大小
        f_sz = tk.Frame(right, bg="#161b22")
        f_sz.pack(fill="x", pady=(4, 8))
        tk.Label(f_sz, text="標題字體：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).grid(row=0, column=0, sticky="w", pady=3)
        self.hdr_scale_var = tk.IntVar(value=self.cfg["header_scale"])
        for col_i, (val, txt) in enumerate(((1, "小 (1x)"), (2, "標準 (2x)")), start=1):
            tk.Radiobutton(
                f_sz, text=txt, value=val, variable=self.hdr_scale_var, command=self._sync_vars_to_preview,
                bg="#161b22", fg="#e2e8f0", selectcolor="#0d1117", activebackground="#161b22", font=("Microsoft JhengHei UI", 8),
            ).grid(row=0, column=col_i, sticky="w", padx=4)

        tk.Label(f_sz, text="主按鍵字體：", bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8)).grid(row=1, column=0, sticky="w", pady=3)
        self.key_scale_var = tk.IntVar(value=self.cfg["key_scale"])
        for col_i, (val, txt) in enumerate(((0, "自動"), (2, "小 2x"), (3, "中 3x"), (4, "大 4x")), start=1):
            tk.Radiobutton(
                f_sz, text=txt, value=val, variable=self.key_scale_var, command=self._sync_vars_to_preview,
                bg="#161b22", fg="#e2e8f0", selectcolor="#0d1117", activebackground="#161b22", font=("Microsoft JhengHei UI", 8),
            ).grid(row=1, column=col_i, sticky="w", padx=3)

        # 3. 7 組顏色選色器
        tk.Label(right, text="🎨 顏色設定（點擊色塊開啟調色盤）：", bg="#161b22", fg="#fbbf24", font=("Microsoft JhengHei UI", 9, "bold")).pack(anchor="w", pady=(4, 4))
        f_col = tk.Frame(right, bg="#161b22")
        f_col.pack(fill="x", pady=(0, 8))
        self.color_btns: dict[str, tk.Button] = {}
        color_specs = [
            ("bg_color", "背景底色"),
            ("st_header_color", "單體標題列"),
            ("aoe_header_color", "AoE 標題列"),
            ("pause_header_color", "暫停標題列"),
            ("key_color", "主按鍵文字"),
            ("stat_color", "統計數據字"),
            ("icon_color", "像素圖案色"),
        ]
        for idx, (ck, clabel) in enumerate(color_specs):
            r, c = divmod(idx, 2)
            cell = tk.Frame(f_col, bg="#161b22")
            cell.grid(row=r, column=c, sticky="w", padx=(0, 14), pady=3)
            tk.Label(cell, text=clabel, bg="#161b22", fg="#cbd5e1", font=("Microsoft JhengHei UI", 8), width=10, anchor="w").pack(side="left")
            btn = tk.Button(
                cell, text=self.cfg[ck], width=9, bg=self.cfg[ck], fg=self._contrast_fg(self.cfg[ck]),
                command=lambda k=ck: self._pick_color(k), relief="flat", font=("Consolas", 8, "bold"), cursor="hand2",
            )
            btn.pack(side="left", padx=4)
            self.color_btns[ck] = btn

        # 4. 顯示項目開關
        tk.Label(right, text="📋 畫面顯示項目：", bg="#161b22", fg="#fbbf24", font=("Microsoft JhengHei UI", 9, "bold")).pack(anchor="w", pady=(4, 2))
        f_chk = tk.Frame(right, bg="#161b22")
        f_chk.pack(fill="x", pady=(0, 10))
        self.show_rate_var = tk.BooleanVar(value=self.cfg["show_rate"])
        self.show_counts_var = tk.BooleanVar(value=self.cfg["show_counts"])
        self.show_footer_var = tk.BooleanVar(value=self.cfg["show_footer"])
        for var, txt in (
            (self.show_rate_var, "顯示右上速率 (X/S)"),
            (self.show_counts_var, "顯示計數列 (CNT / HID)"),
            (self.show_footer_var, "顯示底部 UDP / IP 資訊"),
        ):
            tk.Checkbutton(
                f_chk, text=txt, variable=var, command=self._sync_vars_to_preview,
                bg="#161b22", fg="#e2e8f0", selectcolor="#0d1117", activebackground="#161b22",
                font=("Microsoft JhengHei UI", 8),
            ).pack(anchor="w")

        # 5. 底部按鈕列
        btns = tk.Frame(right, bg="#161b22")
        btns.pack(fill="x", side="bottom", pady=(8, 0))
        tk.Button(
            btns, text="🎣 切回釣魚畫面", command=self.switch_to_fishing,
            bg="#21262d", fg="#e6edf3", relief="flat", padx=8, pady=6, font=("Microsoft JhengHei UI", 8), cursor="hand2",
        ).pack(side="left")
        tk.Button(
            btns, text="關閉", command=self.window.destroy,
            bg="#21262d", fg="#e6edf3", relief="flat", padx=10, pady=6, font=("Microsoft JhengHei UI", 8), cursor="hand2",
        ).pack(side="right")
        tk.Button(
            btns, text="💾 儲存並同步至 ESP32", command=self.save_and_sync,
            bg="#238636", fg="#ffffff", activebackground="#2ea043", activeforeground="#ffffff",
            relief="flat", padx=12, pady=6, font=("Microsoft JhengHei UI", 9, "bold"), cursor="hand2",
        ).pack(side="right", padx=(0, 8))

    @staticmethod
    def _contrast_fg(hex_col: str) -> str:
        try:
            r = int(hex_col[1:3], 16)
            g = int(hex_col[3:5], 16)
            b = int(hex_col[5:7], 16)
            return "#000000" if (0.299 * r + 0.587 * g + 0.114 * b) > 150 else "#ffffff"
        except Exception:
            return "#ffffff"

    def _pick_color(self, key: str):
        _, hex_col = colorchooser.askcolor(color=self.cfg[key], title="選擇 ESP32 LCD 顏色", parent=self.window)
        if not hex_col:
            return
        norm = sanitize_hex_color(hex_col, self.cfg[key])
        self.cfg[key] = norm
        btn = self.color_btns[key]
        btn.config(text=norm, bg=norm, fg=self._contrast_fg(norm))
        self._redraw_preview()

    def _apply_theme(self, name: str):
        preset = THEME_PRESETS.get(name)
        if not preset:
            return
        self.cfg.update(preset)
        self.title_var.set(self.cfg["title_text"])
        self.prefix_var.set(self.cfg["key_prefix"])
        self.icon_var.set(self._icon_id_to_label.get(self.cfg["icon"], "無圖案"))
        self.hdr_scale_var.set(self.cfg["header_scale"])
        self.key_scale_var.set(self.cfg["key_scale"])
        for ck, btn in self.color_btns.items():
            btn.config(text=self.cfg[ck], bg=self.cfg[ck], fg=self._contrast_fg(self.cfg[ck]))
        self._redraw_preview()
        self.message.set(f"已預覽主題「{name}」，點擊「儲存並同步至 ESP32」即可寫入硬體！")

    def _collect_current_cfg(self) -> dict:
        raw = copy.deepcopy(self.cfg)
        raw["title_text"] = self.title_var.get()
        raw["key_prefix"] = self.prefix_var.get()
        raw["icon"] = self._icon_label_to_id.get(self.icon_var.get(), "none")
        raw["header_scale"] = self.hdr_scale_var.get()
        raw["key_scale"] = self.key_scale_var.get()
        raw["show_rate"] = self.show_rate_var.get()
        raw["show_counts"] = self.show_counts_var.get()
        raw["show_footer"] = self.show_footer_var.get()
        raw["test_message"] = self.test_msg_var.get()
        return validate(raw)

    def _sync_vars_to_preview(self):
        self.cfg = self._collect_current_cfg()
        self._redraw_preview()

    def _redraw_preview(self):
        c = self.preview_canvas
        c.delete("all")
        S = 2  # 240x135 -> 480x270
        cfg = self.cfg
        mode = self.preview_mode.get()

        # 背景
        c.create_rectangle(0, 0, 240 * S, 135 * S, fill=cfg["bg_color"], outline="")

        # 頂部狀態列（24px 高）
        if mode == "PAUSED":
            hdr_col = cfg["pause_header_color"]
            base_t = cfg["title_text"] or "OUTLAW"
            title_str = f"{base_t[:7]} PAUSE"
        elif mode == "AOE":
            hdr_col = cfg["aoe_header_color"]
            base_t = cfg["title_text"] or "OUTLAW"
            title_str = f"{base_t[:8]} AOE"
        else:
            hdr_col = cfg["st_header_color"]
            base_t = cfg["title_text"] or "OUTLAW"
            title_str = f"{base_t[:9]} ST"

        c.create_rectangle(0, 0, 240 * S, 24 * S, fill=hdr_col, outline="")
        hdr_x = 6
        if cfg["icon"] in ICON_BITMAPS:
            bmp = ICON_BITMAPS[cfg["icon"]]
            for ry, row_str in enumerate(bmp):
                for rx, ch in enumerate(row_str):
                    if ch == "#":
                        c.create_rectangle(
                            (hdr_x + rx) * S, (4 + ry) * S,
                            (hdr_x + rx + 1) * S, (5 + ry) * S,
                            fill=cfg["icon_color"], outline="",
                        )
            hdr_x += 20

        hdr_font_sz = 10 if cfg["header_scale"] == 1 else 16
        c.create_text(hdr_x * S, 12 * S, text=title_str, fill="#FFFFFF", anchor="w", font=("Consolas", hdr_font_sz, "bold"))
        if cfg["show_rate"]:
            c.create_text(234 * S, 12 * S, text="4/S", fill="#00FFFF", anchor="e", font=("Consolas", 14, "bold"))

        # 中央大字按鍵
        big_str = f"{cfg['key_prefix']}2" if cfg["key_prefix"] else "2"
        kscale = cfg["key_scale"]
        if kscale == 0:
            kscale = 2 if len(big_str) > 12 else (3 if len(big_str) > 9 else 4)
        key_font_sz = {2: 18, 3: 26, 4: 34}.get(kscale, 34)
        c.create_text(120 * S, 48 * S, text=big_str, fill=cfg["key_color"], anchor="center", font=("Consolas", key_font_sz, "bold"))

        # 分隔線
        c.create_rectangle(6 * S, 70 * S, 234 * S, 72 * S, fill="#1E293B", outline="")

        # 計數列
        if cfg["show_counts"]:
            c.create_text(8 * S, 83 * S, text="CNT:18", fill=cfg["stat_color"], anchor="w", font=("Consolas", 14, "bold"))
            c.create_text(122 * S, 83 * S, text="HID:142", fill="#22C55E", anchor="w", font=("Consolas", 14, "bold"))

        # 底部資訊列
        if cfg["show_footer"]:
            c.create_text(8 * S, 103 * S, text="UDP:156", fill="#94A3B8", anchor="w", font=("Consolas", 12, "bold"))
            c.create_text(122 * S, 103 * S, text="TAP", fill="#FACC15", anchor="w", font=("Consolas", 12, "bold"))
            c.create_text(8 * S, 122 * S, text="192.168.1.88", fill="#64748B", anchor="w", font=("Consolas", 12, "bold"))

    def save_and_sync(self):
        cfg = self._collect_current_cfg()
        self.cfg = cfg
        self.title_var.set(cfg["title_text"])
        self.prefix_var.set(cfg["key_prefix"])
        self.test_msg_var.set(cfg["test_message"])
        try:
            profile_store.update_active(self.app.app_config_path, {"lcd_display": cfg})
            self.app.lcd_display = copy.deepcopy(cfg)
        except (OSError, ValueError, TypeError) as exc:
            self.message.set(f"❌ 儲存失敗：{exc}")
            return
        cmd = to_udp_command(cfg)
        ok = self.app.controller.send_command(cmd, source_node="GUI.lcd_style")
        if hasattr(self.app, "push_esp32_combat_status"):
            self.app.push_esp32_combat_status()
        if ok:
            self.message.set("✅ 已儲存並同步樣式至 ESP32-S3（已寫入硬體 NVS 斷電記憶）！")
        else:
            self.message.set("💾 樣式已儲存至 Profile；請先初始化 UDP 連線再同步至 ESP32。")

    def send_test_only(self):
        msg = sanitize_ascii(self.test_msg_var.get(), 15, DEFAULT_TEST_MESSAGE)
        self.test_msg_var.set(msg)
        ok = self.app.controller.send_command({"action": "lcd_test", "message": msg}, source_node="GUI.test_lcd")
        self.message.set(f"✅ 已送出測試文字「{msg}」，請查看 ESP32 LCD。" if ok else "⚠️ 請先初始化 UDP 通訊再測試。")

    def switch_to_fishing(self):
        ok = self.app.controller.send_command({"action": "fish_stop"}, source_node="GUI.lcd_fishing")
        self.message.set("✅ 已送出切回釣魚畫面指令。" if ok else "⚠️ 未送出；請先初始化 UDP 通訊。")
