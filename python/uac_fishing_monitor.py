"""ESP32-S3 UAC Audio Fishing Monitor, Logger & Full Control Dashboard.

Provides both:
- `UacFishingPanel(parent, ip_var=None, port_var=None)`: embeddable ttk.Frame
  for integration into `gui.py` (automatically sharing the main ESP32 IP/Port).
- Standalone window when run directly via `START_UAC_FISHING.cmd`.
"""

import csv
import datetime as dt
import json
import queue
import ipaddress
import firmware_replies
import socket
import threading
import time
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, scrolledtext, ttk

import audio_switcher
from wow_loot_tracker import WowChatLogTailer, guess_chatlog_path
import lcd_identity


BASE_DIR = Path(__file__).resolve().parent
DEBUG_DIR = BASE_DIR / "fishing_debug"
DEBUG_DIR.mkdir(parents=True, exist_ok=True)
CSV_LOG_PATH = DEBUG_DIR / "uac_fishing_log.csv"
LOOT_CSV_PATH = DEBUG_DIR / "uac_fishing_loot.csv"
UI_CFG_PATH = DEBUG_DIR / "uac_fishing_ui_config.json"

WOW_MACROS_TEXT = """【1. 自動上釣餌巨集（預設綁在 8，建議間隔 600 秒）】
/use 亮閃閃的小珠
/use 夜蟲
/use 水下誘魚器
/use 16

（說明：把你背包裡用的釣餌名稱填上去，16 = 主手魚竿欄位）

【2. 自動開物品巨集（預設綁在 9，建議每 15 竿）】
/use 巨型蚌殼
/use 厚殼蚌
/use 密封的箱子
/use 沉重的箱子
/use 浸水的箱子

（說明：把會釣到的貝殼、箱子、瓶子名稱列上去即可）

【3. 自動清灰色廢物巨集（預設綁在 0，建議每 20 竿）】
/run for b=0,4 do for s=1,C_Container.GetContainerNumSlots(b) do local i=C_Container.GetContainerItemInfo(b,s) if i and i.quality==0 then C_Container.PickupContainerItem(b,s) DeleteCursorItem() end end end

（警告：此巨集會直接刪除背包所有「灰色品質」物品！
  若只想刪特定廢物魚，請改用 /run 判斷 itemID 或搭配 Dejunk/Scrap 插件）

【4. 遊戲內一鍵切釣魚音效巨集（關音樂/環境音，拉高水花音效）】
/run SetCVar("Sound_EnableMusic",0);SetCVar("Sound_EnableAmbience",0);SetCVar("Sound_EnableDialog",0);SetCVar("Sound_SFXVolume",1);SetCVar("Sound_MasterVolume",1)

【5. 遊戲內一鍵回復原本音效巨集】
/run SetCVar("Sound_EnableMusic",1);SetCVar("Sound_EnableAmbience",1);SetCVar("Sound_EnableDialog",1);SetCVar("Sound_MasterVolume",0.5)
"""



# 錯誤代碼說明集中在 firmware_replies.py
FIRMWARE_ERROR_TEXT = firmware_replies.ERROR_TEXT

def classify_armed_transition(prev_armed: bool | None, new_armed: bool, event: str = "") -> str | None:
    """判斷 ESP32 釣魚狀態轉換：回傳 'start' | 'stop' | None（防重複觸發）。"""
    ev = str(event or "").strip().lower()
    if ev == "goal_reached" or (ev == "disarmed" and prev_armed is not False):
        return "stop"
    if ev == "armed" and prev_armed is not True:
        return "start"
    if prev_armed is False and new_armed is True:
        return "start"
    if prev_armed is True and new_armed is False:
        return "stop"
    return None


class UacFishingPanel(ttk.Frame):
    """Embeddable UAC Audio Fishing tab for MacroDashboard (gui.py) or standalone."""

    def __init__(self, parent, ip_var=None, port_var=None, dark_theme=False):
        super().__init__(parent)
        self.root = self.winfo_toplevel()
        self.dark_theme = dark_theme

        self.sock: socket.socket | None = None
        self._expected_host: str = ""
        self.rx_thread: threading.Thread | None = None
        self.running = True
        self.ev_queue: queue.Queue = queue.Queue()
        self._after_id = None

        self.session_start = time.time()
        self.bite_peaks: list[int] = []
        self.loot_counts: dict[str, int] = {}
        self.loot_total: int = 0
        self._last_loot_poll = 0.0
        # 插件拾取色塊（即時）：聊天紀錄檔不是即時寫入，ESP32 畫面改看色塊
        self._loot_vision = None
        self._loot_seq = None
        self._strip_loot_seen = False
        self._strip_counts: dict[str, int] = {}
        self._last_strip_poll = 0.0
        self._last_armed: bool | None = None
        self._last_uptime_ms: int | None = None
        self._synced_cfg_once: bool = False
        self._fish_sound_toggled: bool = False

        self._ensure_csv_header()
        self._load_ui_cfg()

        chatlog_default = self.cfg.get("chatlog_path") or str(guess_chatlog_path())
        self.loot_tailer = WowChatLogTailer(chatlog_default)

        self.var_host = ip_var if ip_var is not None else tk.StringVar(value=str(self.cfg["host"]))
        self.var_port = port_var if port_var is not None else tk.StringVar(value=str(self.cfg["port"]))
        self._shared_endpoint = ip_var is not None

        self._build_ui()
        self._poll_queue()
        self.after(700, self._auto_subscribe_on_startup)

    def _ensure_csv_header(self):
        if not CSV_LOG_PATH.exists():
            with CSV_LOG_PATH.open("w", newline="", encoding="utf-8-sig") as f:
                w = csv.writer(f)
                w.writerow([
                    "timestamp", "event", "state", "casts", "catches", "timeouts",
                    "success_rate_pct", "level", "peak", "threshold", "elapsed_ms",
                    "lures", "opens", "trashes"
                ])
        if not LOOT_CSV_PATH.exists():
            with LOOT_CSV_PATH.open("w", newline="", encoding="utf-8-sig") as f:
                w = csv.writer(f)
                w.writerow(["timestamp", "item_name", "qty", "session_item_total", "session_grand_total"])

    def _load_ui_cfg(self):
        self.cfg = {
            "host": "192.168.1.100",
            "port": 8888,
            "threshold": 60,
            "cast_key": "-",
            "interact_key": "f",
            "lure_key": "8",
            "lure_interval_s": 600,
            "open_key": "9",
            "open_every": 15,
            "trash_key": "0",
            "trash_every": 20,
            "max_casts": 0,
            "max_catches": 0,
            "boot_auto_audio": True,
            "sync_game_sound": False,
            "game_sound_hotkey": "ctrl+shift+f10",
        }
        if UI_CFG_PATH.exists():
            try:
                data = json.loads(UI_CFG_PATH.read_text(encoding="utf-8"))
                self.cfg.update(data)
                if str(self.cfg.get("game_sound_hotkey", "")).strip().lower() in ("f10", "ctrl+f10"):
                    self.cfg["game_sound_hotkey"] = "ctrl+shift+f10"
            except Exception:
                pass

    def _save_ui_cfg(self):
        try:
            UI_CFG_PATH.write_text(json.dumps(self.cfg, ensure_ascii=False, indent=2), encoding="utf-8")
        except Exception:
            pass

    def _build_ui(self):
        pad = {"padx": 8, "pady": 4}

        # ---- Connection Row ----
        conn_f = ttk.LabelFrame(self, text="ESP32-S3 UAC 音效釣魚連線（共用主控台 IP / UDP 8888）", padding=8)
        conn_f.pack(fill="x", **pad)

        ttk.Label(conn_f, text="ESP32 IP:").pack(side="left", padx=4)
        ttk.Entry(conn_f, textvariable=self.var_host, width=16).pack(side="left", padx=4)

        ttk.Label(conn_f, text="Port:").pack(side="left", padx=4)
        ttk.Entry(conn_f, textvariable=self.var_port, width=6).pack(side="left", padx=4)

        ttk.Button(conn_f, text="連線並訂閱事件", command=self.connect_and_subscribe).pack(side="left", padx=6)
        ttk.Button(conn_f, text="刷新狀態", command=lambda: self.send_cmd({"action": "fish_status"})).pack(side="left", padx=4)
        ttk.Button(conn_f, text="魔獸巨集範本", command=self.show_macros).pack(side="right", padx=6)

        self.var_conn = tk.StringVar(value="未連線")
        ttk.Label(conn_f, textvariable=self.var_conn, foreground="#38bdf8").pack(side="right", padx=6)

        # ---- Stats Dashboard ----
        stat_f = ttk.LabelFrame(self, text="即時釣魚統計（每竿自動寫入 CSV）", padding=8)
        stat_f.pack(fill="x", **pad)

        self.var_state = tk.StringVar(value="狀態：--")
        self.var_rate = tk.StringVar(value="實際成功率：-- %")
        self.var_counts = tk.StringVar(value="甩竿：0   上鉤：0   逾時：0")
        self.var_maint = tk.StringVar(value="釣餌：0   開物品：0   清廢物：0")
        self.var_audio = tk.StringVar(value="音量 L:0  峰值 P:0  門檻:60  平均水花:--")
        self.var_eff = tk.StringVar(value="效率：-- 竿/小時  |  -- 魚/小時")

        ttk.Label(stat_f, textvariable=self.var_state, font=("Microsoft JhengHei UI", 11, "bold")).grid(row=0, column=0, sticky="w", padx=6, pady=2)
        ttk.Label(stat_f, textvariable=self.var_rate, font=("Microsoft JhengHei UI", 11, "bold"), foreground="#22c55e").grid(row=0, column=1, sticky="e", padx=6, pady=2)
        ttk.Label(stat_f, textvariable=self.var_counts, font=("Microsoft JhengHei UI", 10)).grid(row=1, column=0, sticky="w", padx=6, pady=2)
        ttk.Label(stat_f, textvariable=self.var_eff, font=("Microsoft JhengHei UI", 10)).grid(row=1, column=1, sticky="e", padx=6, pady=2)
        ttk.Label(stat_f, textvariable=self.var_audio, font=("Microsoft JhengHei UI", 10)).grid(row=2, column=0, sticky="w", padx=6, pady=2)
        ttk.Label(stat_f, textvariable=self.var_maint, font=("Microsoft JhengHei UI", 10)).grid(row=2, column=1, sticky="e", padx=6, pady=2)
        stat_f.columnconfigure(0, weight=1)
        stat_f.columnconfigure(1, weight=1)

        # ---- Audio One-Click Switcher ----
        aud_f = ttk.LabelFrame(self, text="Windows 音效一鍵／BOOT 鍵全自動切換（不需重開魔獸）", padding=6)
        aud_f.pack(fill="x", **pad)

        aud_top = ttk.Frame(aud_f)
        aud_top.pack(fill="x")
        ttk.Button(aud_top, text="🔊 一鍵切換釣魚音效 (ESP32)", command=self.switch_to_fishing_audio).pack(side="left", padx=6, pady=2)
        ttk.Button(aud_top, text="↩ 一鍵回復原本音效", command=self.restore_original_audio).pack(side="left", padx=4, pady=2)
        self.var_audio_dev = tk.StringVar(value="目前輸出：偵測中...")
        ttk.Label(aud_top, textvariable=self.var_audio_dev, foreground="#f59e0b").pack(side="right", padx=6)

        aud_auto = ttk.Frame(aud_f)
        aud_auto.pack(fill="x", pady=(4, 0))
        self.var_boot_auto_audio = tk.BooleanVar(value=bool(self.cfg.get("boot_auto_audio", True)))
        ttk.Checkbutton(
            aud_auto,
            text="壓 BOOT 鍵自動切換／還原電腦音效",
            variable=self.var_boot_auto_audio,
            command=self._save_audio_auto_prefs,
        ).pack(side="left", padx=6)
        self.var_sync_game_sound = tk.BooleanVar(value=bool(self.cfg.get("sync_game_sound", False)))
        ttk.Checkbutton(
            aud_auto,
            text="同時送出遊戲靜音熱鍵（需在 /eab 第三頁右鍵「釣魚純淨音效」綁定）",
            variable=self.var_sync_game_sound,
            command=self._save_audio_auto_prefs,
        ).pack(side="left", padx=(8, 4))
        self.var_game_sound_hotkey = tk.StringVar(value=str(self.cfg.get("game_sound_hotkey", "ctrl+shift+f10")))
        ttk.Entry(aud_auto, textvariable=self.var_game_sound_hotkey, width=12).pack(side="left", padx=2)
        self._refresh_audio_device_label()

        # ---- Control Buttons (Hardware BOOT Start Only + Emergency Stop) ----
        ctrl_f = ttk.LabelFrame(self, text="啟動與測試（啟動請按 ESP32 板載 BOOT 鍵，避免誤觸）", padding=6)
        ctrl_f.pack(fill="x", **pad)

        ttk.Label(ctrl_f, text="▶ 啟動：按 ESP32 BOOT 鍵", foreground="#f59e0b", font=("Microsoft JhengHei UI", 9, "bold")).pack(side="left", padx=6, pady=2)
        ttk.Button(ctrl_f, text="■ 遠端急停", command=lambda: self.send_cmd({"action": "fish_stop"})).pack(side="left", padx=4, pady=2)
        ttk.Separator(ctrl_f, orient="vertical").pack(side="left", fill="y", padx=8, pady=2)
        ttk.Button(ctrl_f, text="測試：上釣餌", command=lambda: self.send_cmd({"action": "fish_action", "what": "lure"})).pack(side="left", padx=4, pady=2)
        ttk.Button(ctrl_f, text="測試：開物品", command=lambda: self.send_cmd({"action": "fish_action", "what": "open"})).pack(side="left", padx=4, pady=2)
        ttk.Button(ctrl_f, text="測試：清廢物", command=lambda: self.send_cmd({"action": "fish_action", "what": "trash"})).pack(side="left", padx=4, pady=2)
        ttk.Button(ctrl_f, text="歸零統計", command=self.reset_stats).pack(side="right", padx=6, pady=2)

        # ---- Fishing Settings ----
        cfg_f = ttk.LabelFrame(self, text="釣魚功能與目標設定（按鍵支援組合鍵如 ctrl+8 / shift+1 / alt+2 / c8 / f9；設 0 = 停用/無限）", padding=8)
        cfg_f.pack(fill="x", **pad)

        self.var_thr = tk.StringVar(value=str(self.cfg["threshold"]))
        self.var_cast = tk.StringVar(value=str(self.cfg["cast_key"]))
        self.var_int = tk.StringVar(value=str(self.cfg["interact_key"]))
        self.var_lure_k = tk.StringVar(value=str(self.cfg["lure_key"]))
        self.var_lure_s = tk.StringVar(value=str(self.cfg["lure_interval_s"]))
        self.var_open_k = tk.StringVar(value=str(self.cfg["open_key"]))
        self.var_open_n = tk.StringVar(value=str(self.cfg["open_every"]))
        self.var_trash_k = tk.StringVar(value=str(self.cfg["trash_key"]))
        self.var_trash_n = tk.StringVar(value=str(self.cfg["trash_every"]))
        self.var_max_casts = tk.StringVar(value=str(self.cfg.get("max_casts", 0)))
        self.var_max_catches = tk.StringVar(value=str(self.cfg.get("max_catches", 0)))

        ttk.Label(cfg_f, text="水花門檻 (10-950):").grid(row=0, column=0, sticky="e", padx=4, pady=3)
        ttk.Entry(cfg_f, textvariable=self.var_thr, width=8).grid(row=0, column=1, sticky="w", padx=4)
        ttk.Label(cfg_f, text="甩竿鍵:").grid(row=0, column=2, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_cast, width=8).grid(row=0, column=3, sticky="w", padx=4)
        ttk.Label(cfg_f, text="互動收竿鍵:").grid(row=0, column=4, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_int, width=8).grid(row=0, column=5, sticky="w", padx=4)

        ttk.Label(cfg_f, text="目標甩竿數 (0=無限):").grid(row=1, column=0, sticky="e", padx=4, pady=3)
        ttk.Entry(cfg_f, textvariable=self.var_max_casts, width=8).grid(row=1, column=1, sticky="w", padx=4)
        ttk.Label(cfg_f, text="目標上鉤數 (0=無限):").grid(row=1, column=2, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_max_catches, width=8).grid(row=1, column=3, sticky="w", padx=4)
        preset_f = ttk.Frame(cfg_f)
        preset_f.grid(row=1, column=4, columnspan=2, sticky="w", padx=4)
        for v, lbl in ((30, "30竿"), (50, "50竿"), (100, "100竿"), (0, "無限")):
            ttk.Button(preset_f, text=lbl, width=5, command=lambda x=v: self.var_max_casts.set(str(x))).pack(side="left", padx=2)

        ttk.Label(cfg_f, text="上釣餌鍵:").grid(row=2, column=0, sticky="e", padx=4, pady=3)
        ttk.Entry(cfg_f, textvariable=self.var_lure_k, width=8).grid(row=2, column=1, sticky="w", padx=4)
        ttk.Label(cfg_f, text="每幾秒上一次 (建議600):").grid(row=2, column=2, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_lure_s, width=8).grid(row=2, column=3, sticky="w", padx=4)

        ttk.Label(cfg_f, text="開物品鍵:").grid(row=3, column=0, sticky="e", padx=4, pady=3)
        ttk.Entry(cfg_f, textvariable=self.var_open_k, width=8).grid(row=3, column=1, sticky="w", padx=4)
        ttk.Label(cfg_f, text="每幾竿開一次 (建議15):").grid(row=3, column=2, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_open_n, width=8).grid(row=3, column=3, sticky="w", padx=4)

        ttk.Label(cfg_f, text="清廢物鍵:").grid(row=4, column=0, sticky="e", padx=4, pady=3)
        ttk.Entry(cfg_f, textvariable=self.var_trash_k, width=8).grid(row=4, column=1, sticky="w", padx=4)
        ttk.Label(cfg_f, text="每幾竿清一次 (建議20):").grid(row=4, column=2, sticky="e", padx=4)
        ttk.Entry(cfg_f, textvariable=self.var_trash_n, width=8).grid(row=4, column=3, sticky="w", padx=4)

        ttk.Button(cfg_f, text="💾 套用並永久存檔", command=self.apply_config).grid(row=2, column=4, rowspan=3, columnspan=2, padx=10, pady=4, sticky="nsew")

        # ---- Bottom Split: Caught Items List + Live Event Log ----
        bottom_f = ttk.Frame(self)
        bottom_f.pack(fill="both", expand=True, **pad)
        bottom_f.columnconfigure(0, weight=5)
        bottom_f.columnconfigure(1, weight=6)
        bottom_f.rowconfigure(0, weight=1)

        # Left: Caught Items List (from WoWChatLog.txt)
        loot_f = ttk.LabelFrame(bottom_f, text="🎣 釣起物品清單（需遊戲內輸入 /chatlog）", padding=6)
        loot_f.grid(row=0, column=0, sticky="nsew", padx=(0, 6))

        loot_top = ttk.Frame(loot_f)
        loot_top.pack(fill="x", pady=(0, 4))
        self.var_loot_status = tk.StringVar(value="")
        ttk.Label(loot_top, textvariable=self.var_loot_status, foreground="#38bdf8").pack(side="left", padx=2)
        ttk.Button(loot_top, text="清空清單", command=self.clear_loot_list).pack(side="right", padx=2)
        ttk.Button(loot_top, text="載入歷史", command=self.load_history_loot).pack(side="right", padx=2)
        ttk.Button(loot_top, text="選擇 Log", command=self.choose_chatlog_file).pack(side="right", padx=2)

        cols = ("item", "qty", "pct")
        self.loot_tree = ttk.Treeview(loot_f, columns=cols, show="headings", height=10)
        self.loot_tree.heading("item", text="物品名稱")
        self.loot_tree.heading("qty", text="數量")
        self.loot_tree.heading("pct", text="佔比")
        self.loot_tree.column("item", width=180, anchor="w")
        self.loot_tree.column("qty", width=55, anchor="center")
        self.loot_tree.column("pct", width=60, anchor="e")
        loot_scroll = ttk.Scrollbar(loot_f, orient="vertical", command=self.loot_tree.yview)
        self.loot_tree.configure(yscrollcommand=loot_scroll.set)
        self.loot_tree.pack(side="left", fill="both", expand=True)
        loot_scroll.pack(side="right", fill="y")
        self._refresh_loot_status()

        # Right: Event Log
        log_f = ttk.LabelFrame(bottom_f, text=f"即時事件日誌（CSV：{CSV_LOG_PATH.name}）", padding=6)
        log_f.grid(row=0, column=1, sticky="nsew")

        log_kwargs = {"height": 10, "font": ("Consolas", 9)}
        if self.dark_theme:
            log_kwargs.update({
                "bg": "#0d1017",
                "fg": "#e2e8f0",
                "insertbackground": "#f59e0b",
                "relief": "flat",
            })
        self.log_box = scrolledtext.ScrolledText(log_f, **log_kwargs)
        self.log_box.pack(fill="both", expand=True, padx=2, pady=2)

    def _log(self, msg: str):
        ts = dt.datetime.now().strftime("%H:%M:%S")
        self.log_box.insert("end", f"[{ts}] {msg}\n")
        self.log_box.see("end")

    def _refresh_audio_device_label(self):
        cur_id = audio_switcher.get_default_playback_id()
        label = audio_switcher.label_for_id(cur_id)
        self.var_audio_dev.set(f"目前輸出：{label}")

    def _save_audio_auto_prefs(self):
        self.cfg["boot_auto_audio"] = bool(self.var_boot_auto_audio.get())
        self.cfg["sync_game_sound"] = bool(self.var_sync_game_sound.get())
        hk = (self.var_game_sound_hotkey.get() or "ctrl+shift+f10").strip().lower()[:15] or "ctrl+shift+f10"
        self.cfg["game_sound_hotkey"] = hk
        self._save_ui_cfg()

    def _auto_subscribe_on_startup(self):
        host = (self.var_host.get() or "").strip()
        if not host or host == "192.168.1.100":
            return
        try:
            self._ensure_socket()
            local_port = self.sock.getsockname()[1]
            self.send_cmd({"action": "fish_subscribe", "port": local_port})
        except Exception:
            pass

    def push_saved_config_to_esp32(self, log_it: bool = False):
        """將已存檔的竿數上限、魚餌、開物、清包與門檻同步送到 ESP32（重連／拔插後自動補同步）。"""
        cmd = {
            "action": "fish_config",
            "threshold": int(self.cfg.get("threshold", 60)),
            "cast_key": str(self.cfg.get("cast_key", "-"))[:15] or "-",
            "interact_key": str(self.cfg.get("interact_key", "f"))[:15] or "f",
            "lure_key": str(self.cfg.get("lure_key", "8"))[:15] or "8",
            "lure_interval_s": int(self.cfg.get("lure_interval_s", 600)),
            "open_key": str(self.cfg.get("open_key", "9"))[:15] or "9",
            "open_every": int(self.cfg.get("open_every", 15)),
            "trash_key": str(self.cfg.get("trash_key", "0"))[:15] or "0",
            "trash_every": int(self.cfg.get("trash_every", 20)),
            "max_casts": int(self.cfg.get("max_casts", 0)),
            "max_catches": int(self.cfg.get("max_catches", 0)),
        }
        self.send_cmd(cmd)
        if log_it:
            mc = cmd["max_casts"]
            mc_txt = f"{mc} 竿" if mc > 0 else "無限"
            self._log(f"已自動同步釣魚記憶至 ESP32（目標：{mc_txt}，魚餌：{cmd['lure_interval_s']}s，清包：每 {cmd['trash_every']} 竿）")

    def switch_to_fishing_audio(self, quiet: bool = False):
        esp = audio_switcher.find_esp32_speaker()
        if not esp:
            if quiet:
                self._log("BOOT 自動切換音效略過：找不到 ESP32 Fishing Speaker（請確認原生 USB 已插）")
            else:
                messagebox.showwarning("找不到裝置", "找不到 ESP32 Fishing Speaker，請確認 ESP32 原生 USB 已插入。")
            return
        esp_id, esp_label = esp
        cur_id = audio_switcher.get_default_playback_id()
        if cur_id and cur_id.lower() != esp_id.lower():
            self.cfg["saved_audio_id"] = cur_id
            self.cfg["saved_audio_label"] = audio_switcher.label_for_id(cur_id)
            self._save_ui_cfg()
        if audio_switcher.set_default_playback_id(esp_id):
            self._log(f"已切換 Windows 預設輸出 -> {esp_label}")
        else:
            self._log("切換釣魚音效失敗（COM 回傳非 0）")
        self._refresh_audio_device_label()

    def restore_original_audio(self, quiet: bool = False):
        esp = audio_switcher.find_esp32_speaker()
        esp_id = esp[0].lower() if esp else ""

        target_id = self.cfg.get("saved_audio_id", "")
        active_ids = {d.lower(): (d, lbl) for d, lbl in audio_switcher.list_active_playback_devices()}

        # If no saved device or saved device is ESP32 / unplugged, pick first non-ESP32 active speaker
        if not target_id or target_id.lower() == esp_id or target_id.lower() not in active_ids:
            target_id = ""
            for dev_id, lbl in audio_switcher.list_active_playback_devices():
                if dev_id.lower() != esp_id and "esp32" not in lbl.lower():
                    target_id = dev_id
                    break

        if not target_id:
            if quiet:
                self._log("自動回復原本音效略過：找不到其他可用的喇叭或耳機裝置。")
            else:
                messagebox.showwarning("找不到原音效裝置", "找不到其他可用的喇叭或耳機裝置。")
            return

        label = audio_switcher.label_for_id(target_id)
        if audio_switcher.set_default_playback_id(target_id):
            self._log(f"已回復 Windows 預設輸出 -> {label}")
        else:
            self._log("回復原本音效失敗（COM 回傳非 0）")
        self._refresh_audio_device_label()

    def show_macros(self):
        win = tk.Toplevel(self.root)
        win.title("魔獸世界 釣魚巨集範本")
        win.geometry("620x420")
        txt = scrolledtext.ScrolledText(win, font=("Consolas", 10))
        txt.pack(fill="both", expand=True, padx=8, pady=8)
        txt.insert("1.0", WOW_MACROS_TEXT)

    def _ensure_socket(self):
        if self.sock is not None:
            return
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("0.0.0.0", 0))
        self.sock.settimeout(0.3)
        self.rx_thread = threading.Thread(target=self._rx_loop, daemon=True)
        self.rx_thread.start()

    def _rx_loop(self):
        while self.running and self.sock is not None:
            try:
                data, source = self.sock.recvfrom(4096)
                # 只接受目前設定的 ESP32 位址送來的封包，忽略區網內其他來源
                expected_host = self._expected_host
                if expected_host and source[0] != expected_host:
                    continue
                obj = json.loads(data.decode("utf-8", errors="replace"))
                if isinstance(obj, dict):
                    self.ev_queue.put(obj)
            except socket.timeout:
                continue
            except OSError:
                break
            except Exception:
                continue

    def _send_lcd_quiet(self, payload: dict):
        """送 LCD 顯示用指令：沒填 IP 或送不出去時只記錄，不跳出錯誤視窗。"""
        host = self.var_host.get().strip()
        try:
            port = int(self.var_port.get().strip())
        except ValueError:
            return
        if not host:
            return
        try:
            self._ensure_socket()
            raw = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
            self.sock.sendto(raw, (host, port))
        except (OSError, ValueError, TypeError) as e:
            self._log(f"LCD 拾取顯示送出失敗: {e}")

    def send_cmd(self, payload: dict):
        host = self.var_host.get().strip()
        try:
            port = int(self.var_port.get().strip())
        except ValueError:
            messagebox.showerror("錯誤", "Port 必須是數字")
            return
        if not host:
            messagebox.showerror("錯誤", "請先輸入 ESP32 IP")
            return
        # 只在填的是 IPv4 位址時過濾來源；填主機名稱時無法比對，維持原本行為
        try:
            self._expected_host = str(ipaddress.IPv4Address(host))
        except ValueError:
            self._expected_host = ""
        self._ensure_socket()
        raw = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        try:
            self.sock.sendto(raw, (host, port))
        except OSError as e:
            self._log(f"傳送失敗: {e}")

    def connect_and_subscribe(self):
        self.cfg["host"] = self.var_host.get().strip()
        try:
            self.cfg["port"] = int(self.var_port.get().strip())
        except ValueError:
            pass
        self._save_ui_cfg()
        self._ensure_socket()
        local_port = self.sock.getsockname()[1]
        self.send_cmd({"action": "fish_subscribe", "port": local_port})
        self._log(f"已送出訂閱請求 (本機監聽 UDP:{local_port})")

    def apply_config(self):
        try:
            cmd = {
                "action": "fish_config",
                "threshold": int(self.var_thr.get().strip()),
                "cast_key": self.var_cast.get().strip()[:15] or "-",
                "interact_key": self.var_int.get().strip()[:15] or "f",
                "lure_key": self.var_lure_k.get().strip()[:15] or "8",
                "lure_interval_s": int(self.var_lure_s.get().strip()),
                "open_key": self.var_open_k.get().strip()[:15] or "9",
                "open_every": int(self.var_open_n.get().strip()),
                "trash_key": self.var_trash_k.get().strip()[:15] or "0",
                "trash_every": int(self.var_trash_n.get().strip()),
                "max_casts": int(self.var_max_casts.get().strip()),
                "max_catches": int(self.var_max_catches.get().strip()),
            }
        except ValueError:
            messagebox.showerror("錯誤", "數值欄位請填整數")
            return
        self.cfg.update({k: v for k, v in cmd.items() if k != "action"})
        self.cfg["boot_auto_audio"] = bool(self.var_boot_auto_audio.get())
        self.cfg["sync_game_sound"] = bool(self.var_sync_game_sound.get())
        self.cfg["game_sound_hotkey"] = (self.var_game_sound_hotkey.get() or "f10").strip().lower()[:15] or "f10"
        self._save_ui_cfg()
        self.send_cmd(cmd)
        self._synced_cfg_once = True
        self._log(f"已套用並永久存檔: {cmd}")

    def reset_stats(self):
        self.session_start = time.time()
        self.bite_peaks.clear()
        self.clear_loot_list()
        self.send_cmd({"action": "fish_reset_stats"})
        self._log("已歸零統計")

    def _refresh_loot_status(self):
        if self.loot_tailer.exists():
            self.var_loot_status.set(f"監聽中 | 共 {self.loot_total} 件")
        else:
            self.var_loot_status.set("待遊戲輸入 /chatlog")

    def choose_chatlog_file(self):
        chosen = filedialog.askopenfilename(
            title="選擇魔獸 Logs\\WoWChatLog.txt",
            initialdir=str(self.loot_tailer.path.parent) if self.loot_tailer.path.parent.exists() else None,
            filetypes=[("WoW Chat Log", "*.txt"), ("All Files", "*.*")],
        )
        if chosen:
            self.loot_tailer.set_path(chosen)
            self.cfg["chatlog_path"] = chosen
            self._save_ui_cfg()
            self._refresh_loot_status()
            self._log(f"已指定戰利品日誌：{chosen}")

    def clear_loot_list(self):
        self.loot_counts.clear()
        self._strip_counts.clear()
        self.loot_total = 0
        self._send_lcd_quiet(lcd_identity.loot_command(''))   # 同步清掉 ESP32 釣魚畫面的拾取行
        for row in self.loot_tree.get_children():
            self.loot_tree.delete(row)
        self._refresh_loot_status()

    def load_history_loot(self):
        items = self.loot_tailer.read_all_loot()
        self.loot_counts.clear()
        self.loot_total = 0
        for name, qty in items:
            self.loot_counts[name] = self.loot_counts.get(name, 0) + qty
            self.loot_total += qty
        for row in self.loot_tree.get_children():
            self.loot_tree.delete(row)
        for name, cnt in sorted(self.loot_counts.items(), key=lambda kv: (-kv[1], kv[0])):
            pct = (cnt / self.loot_total * 100.0) if self.loot_total > 0 else 0.0
            self.loot_tree.insert("", "end", values=(name, cnt, f"{pct:.1f}%"))
        self._refresh_loot_status()
        self._log(f"已從 Log 載入歷史拾取：共 {self.loot_total} 件（{len(self.loot_counts)} 種）")

    def _poll_loot_strip(self):
        """讀插件拾取色塊；序號改變代表剛拾取新物品 → 立刻送到 ESP32 釣魚畫面（含品質顏色）。"""
        try:
            if self._loot_vision is None:
                from vision import GameVision
                self._loot_vision = GameVision()
            import eab_sync
            import identity_guard
            # /eab 分頁存的色塊位置；遊戲 /reload 後設定檔更新就會自動換新座標
            cfg = eab_sync.identity_strip_config_cached() or None
            loot = identity_guard.read_loot(self._loot_vision, cfg)
        except Exception:
            return
        if not loot:
            return
        self._strip_loot_seen = True
        if self._loot_seq is None:
            self._loot_seq = loot['seq']   # 開啟時已在畫面上的是舊拾取，不重複顯示
            return
        if loot['seq'] == self._loot_seq:
            return
        self._loot_seq = loot['seq']
        name, qty = loot['name'], loot['qty'] or 1
        self._strip_counts[name] = self._strip_counts.get(name, 0) + qty
        total = self._strip_counts[name]
        self._send_lcd_quiet(lcd_identity.loot_command(name, qty, quality=loot['quality'], total=total))
        self._send_lcd_quiet(lcd_identity.loot_big_command(name, qty, quality=loot['quality']))
        self._log(f"🎣 即時拾取：{name} x{qty}")

    def _poll_loot_log(self):
        new_items = self.loot_tailer.poll_new_loot()
        if not new_items:
            self._refresh_loot_status()
            return
        ts = dt.datetime.now().isoformat(timespec="seconds")
        with LOOT_CSV_PATH.open("a", newline="", encoding="utf-8-sig") as f:
            w = csv.writer(f)
            for name, qty in new_items:
                self.loot_counts[name] = self.loot_counts.get(name, 0) + qty
                self.loot_total += qty
                w.writerow([ts, name, qty, self.loot_counts[name], self.loot_total])
                self._log(f"🎣 拾取：{name} x{qty} (累計 {self.loot_counts[name]})")
        # ESP32 釣魚畫面顯示最新一筆；有插件即時色塊時以色塊為準（聊天紀錄會晚很久才寫入，避免蓋掉新資料）
        if not self._strip_loot_seen:
            last_name, last_qty = new_items[-1]
            self._send_lcd_quiet(lcd_identity.loot_command(last_name, last_qty, total=self.loot_counts.get(last_name, 0)))
            self._send_lcd_quiet(lcd_identity.loot_big_command(last_name, last_qty))

        for row in self.loot_tree.get_children():
            self.loot_tree.delete(row)
        for name, cnt in sorted(self.loot_counts.items(), key=lambda kv: (-kv[1], kv[0])):
            pct = (cnt / self.loot_total * 100.0) if self.loot_total > 0 else 0.0
            self.loot_tree.insert("", "end", values=(name, cnt, f"{pct:.1f}%"))
        self._refresh_loot_status()

    def _append_csv(self, msg: dict, rate_pct: float):
        ev = msg.get("event", "")
        if ev in ("", "heartbeat"):
            return
        with CSV_LOG_PATH.open("a", newline="", encoding="utf-8-sig") as f:
            w = csv.writer(f)
            w.writerow([
                dt.datetime.now().isoformat(timespec="seconds"),
                ev,
                msg.get("state", ""),
                msg.get("casts", 0),
                msg.get("catches", 0),
                msg.get("timeouts", 0),
                f"{rate_pct:.1f}",
                msg.get("level", 0),
                msg.get("peak", 0),
                msg.get("threshold", 0),
                msg.get("elapsed_ms", 0),
                msg.get("lures", 0),
                msg.get("opens", 0),
                msg.get("trashes", 0),
            ])

    def _update_ui_from_msg(self, msg: dict):
        self.var_conn.set("已連線")
        casts = int(msg.get("casts", 0))
        catches = int(msg.get("catches", 0))
        run_casts = int(msg.get("run_casts", casts))
        run_catches = int(msg.get("run_catches", catches))
        cfg_obj = msg.get("config") or {}
        max_casts = int(msg.get("max_casts", cfg_obj.get("max_casts", self.cfg.get("max_casts", 0))))
        max_catches = int(msg.get("max_catches", cfg_obj.get("max_catches", self.cfg.get("max_catches", 0))))
        timeouts = int(msg.get("timeouts", 0))
        lures = int(msg.get("lures", 0))
        opens = int(msg.get("opens", 0))
        trashes = int(msg.get("trashes", 0))
        lvl = int(msg.get("level", 0))
        pk = int(msg.get("peak", 0))
        thr = int(msg.get("threshold", 60))
        state = msg.get("state", "--")
        armed = msg.get("armed", False)

        done_casts = catches + timeouts
        rate_pct = (catches / done_casts * 100.0) if done_casts > 0 else 0.0

        ev = msg.get("event", "")
        if ev == "bite" and pk > 0:
            self.bite_peaks.append(pk)

        avg_pk = (sum(self.bite_peaks) / len(self.bite_peaks)) if self.bite_peaks else 0.0
        elapsed_hr = max((time.time() - self.session_start) / 3600.0, 1e-4)
        cph = casts / elapsed_hr if casts > 0 else 0.0
        fph = catches / elapsed_hr if catches > 0 else 0.0

        goal_parts = []
        if max_casts > 0:
            goal_parts.append(f"本輪 {run_casts}/{max_casts}竿")
        if max_catches > 0:
            goal_parts.append(f"上鉤 {run_catches}/{max_catches}")
        goal_txt = f"  [{' | '.join(goal_parts)}]" if goal_parts else ""

        self.var_state.set(f"狀態：{state} ({'執行中' if armed else '待機'}){goal_txt}")
        self.var_rate.set(f"實際成功率：{rate_pct:.1f}% ({catches}/{done_casts})" if done_casts > 0 else "實際成功率：-- %")
        self.var_counts.set(f"甩竿：{casts}   上鉤：{catches}   逾時：{timeouts}")
        self.var_maint.set(f"釣餌：{lures}   開物品：{opens}   清廢物：{trashes}")
        self.var_audio.set(f"音量 L:{lvl}  峰值 P:{pk}  門檻:{thr}  平均水花:{avg_pk:.0f}" if avg_pk > 0 else f"音量 L:{lvl}  峰值 P:{pk}  門檻:{thr}")
        self.var_eff.set(f"效率：{cph:.0f} 竿/小時  |  {fph:.0f} 魚/小時")

        if ev == "goal_reached":
            self._append_csv(msg, rate_pct)
            self._log(f"★ 已達設定目標（本輪 竿={run_casts} 上鉤={run_catches}），ESP32 已自動停止！")
        elif ev and ev != "heartbeat":
            self._append_csv(msg, rate_pct)
            self._log(f"事件={ev:8s} 竿={casts} 收={catches} 逾時={timeouts} L={lvl} P={pk} 耗時={msg.get('elapsed_ms', 0)}ms")

        # 偵測 ESP32 首次連線或拔插重開機（uptime_ms 歸零）：自動補送已存檔的 100 竿與魚餌／清包設定
        raw_up = msg.get("uptime_ms")
        up_ms = int(raw_up) if isinstance(raw_up, (int, float)) else None
        rebooted = (up_ms is not None and self._last_uptime_ms is not None and up_ms < self._last_uptime_ms)
        if up_ms is not None:
            self._last_uptime_ms = up_ms
        if (not self._synced_cfg_once) or rebooted:
            self._synced_cfg_once = True
            self.push_saved_config_to_esp32(log_it=True)

        # 偵測實體 BOOT 鍵開釣 / 停釣 / 達標停手：全自動切換／還原電腦與遊戲音效
        new_armed = bool(armed)
        action = classify_armed_transition(self._last_armed, new_armed, ev)
        self._last_armed = new_armed
        if action == "start":
            if bool(self.var_boot_auto_audio.get()):
                self.switch_to_fishing_audio(quiet=True)
            if bool(self.var_sync_game_sound.get()) and not self._fish_sound_toggled:
                hk = (self.var_game_sound_hotkey.get() or "ctrl+shift+f10").strip().lower()[:15] or "ctrl+shift+f10"
                # 延遲 650ms 讓 Windows 完成切換預設音效裝置後，魔獸再重啟音效引擎才會抓到 ESP32
                self.after(650, lambda k=hk: self.send_cmd({"action": "tap", "key": k}))
                self._fish_sound_toggled = True
                self._log(f"BOOT 開釣：已排程送出遊戲釣魚純淨音效鍵 ({hk})")
        elif action == "stop":
            if bool(self.var_boot_auto_audio.get()):
                self.restore_original_audio(quiet=True)
            if bool(self.var_sync_game_sound.get()):
                hk = (self.var_game_sound_hotkey.get() or "ctrl+shift+f10").strip().lower()[:15] or "ctrl+shift+f10"
                # 預設 ctrl+shift+f10 對應專用還原鍵 ctrl+shift+f12（避開 F11 重載熱鍵，冪等不反轉）
                off_hk = "ctrl+shift+f12" if hk == "ctrl+shift+f10" else hk
                if hk != "ctrl+shift+f10" and not self._fish_sound_toggled:
                    off_hk = ""
                if off_hk:
                    self.after(700, lambda k=off_hk: self.send_cmd({"action": "tap", "key": k}))
                    self._log(f"已停釣：已排程送出遊戲音效還原鍵 ({off_hk})")
                self._fish_sound_toggled = False

    def _poll_queue(self):
        try:
            while True:
                msg = self.ev_queue.get_nowait()
                if "casts" in msg:
                    self._update_ui_from_msg(msg)
                elif msg.get("status") == "ok":
                    self._log(f"ACK: {msg.get('action')}")
                elif msg.get("status") == "error":
                    # 韌體拒絕或執行失敗時一定要讓使用者看到原因
                    code = str(msg.get("msg", ""))
                    reason = FIRMWARE_ERROR_TEXT.get(code, code or "未知錯誤")
                    self._log(f"⚠ ESP32 回覆失敗：{msg.get('action', '')} → {reason}")
        except queue.Empty:
            pass
        now = time.monotonic()
        if now - self._last_strip_poll >= 0.3:
            self._last_strip_poll = now
            self._poll_loot_strip()
        if now - self._last_loot_poll >= 0.8:
            self._last_loot_poll = now
            self._poll_loot_log()
        if self.running:
            self._after_id = self.after(100, self._poll_queue)

    def close(self):
        self.running = False
        if self._after_id is not None:
            try:
                self.after_cancel(self._after_id)
            except Exception:
                pass
            self._after_id = None
        if self.sock:
            try:
                self.sock.close()
            except OSError:
                pass
            self.sock = None


def main():
    root = tk.Tk()
    root.title("ESP32 UAC 釣魚控制台 & 成功率紀錄器")
    root.geometry("760x680")
    panel = UacFishingPanel(root)
    panel.pack(fill="both", expand=True)

    def on_close():
        panel.close()
        root.destroy()

    root.protocol("WM_DELETE_WINDOW", on_close)
    root.mainloop()


if __name__ == "__main__":
    main()
