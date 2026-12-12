import tkinter as tk
from tkinter import ttk, scrolledtext, messagebox
import copy
import json
import sys
import time
import os
import ctypes
from ctypes import wintypes
import hashlib
import subprocess
import threading
import calibration_ui
from calibration_hotkeys import CalibrationHotkeys
import queue
from detector import DetectorWorker
from pathlib import Path

import numpy as np
import pyautogui

# 匯入我們之前寫好的三個核心模組
from vision import GameVision
from decision import DecisionEngine, node_matches
from profile_ui import ProfileMixin
import profile_store
from skill_model import SKILL_PRIORITY, skill_command
from mark_trace import TracedESP32Controller as ESP32Controller
import lcd_settings
import aoe_mode
import endpoint_settings
import fishing_settings
from uac_fishing_monitor import UacFishingPanel
from hotkey_capture import F8Capture
from target_diagnostics import TargetDiagnostics
import firmware_replies
import combat_recorder
import combat_report_ui
import wow_combatlog
import class_registry
import wow_spellbook
import scene_modes

class RedirectText:
    """將 print() 與錯誤訊息寫入 GUI 的文字框。"""

    def __init__(self, text_widget):
        self.text_widget = text_widget
        self.pending = queue.Queue(maxsize=256)

    def write(self, string):
        if string:
            try:self.pending.put_nowait(string)
            except queue.Full:pass
        return len(string)

    def flush(self):
        pass

class MacroDashboard(ProfileMixin):
    """
    這是圖形化介面（GUI）的主程式類別。
    我們用它來取代原本 main.py 裡面的終端機黑畫面。
    """
    # 預設以正常 UDP 模式啟動，免去每次手動切換；若需安全模擬仍可由下拉選單切換至 Dry Run
    def __init__(self, root, config_path=None, output_mode='normal'):
        self.root = root
        self.root.title("WoW 硬體巨集戰術面板 — " + ('Dry Run' if output_mode == 'dry_run' else 'UDP 測試'))
        try:
            ico_file = Path(__file__).resolve().parent / 'assets' / 'esp32_console.ico'
            if ico_file.is_file():
                self.root.iconbitmap(default=str(ico_file))
        except Exception:
            pass
        
        # 實例化三個核心模組
        self.detector = None
        self.detector_after_id = None
        self.vision = GameVision()
        self.brain = DecisionEngine()
        # Mode changes replace the process; this guard is NEVER removed in-place.
        from output_guard import install_process_output_guard
        self.output_guard=install_process_output_guard() if output_mode=='dry_run' else None
        self.controller = ESP32Controller(output_mode=output_mode)
        self.dry_start_after_id=None;self.dry_stop_after_id=None;self.dry_start_deadline=None
        self.last_udp_ack_at = None
        self._tx_display_records = {}
        self.request_close = None
        
        # 標控變數：用來紀錄「視覺監控」是否正在執行中
        self.is_running = False
        self.is_tracking = False
        self.tracking_after_id = None
        self.udp_poll_after_id = None
        self.fishing_proc = None
        self.fishing_output_queue = queue.Queue(maxsize=256)
        self.fishing_poll_after_id = None
        self.lcd_test_counter = 0
        self.cast_counts = {}
        self.last_cast_key = None
        self.wa_simulator = None
        self.mini_hud = None
        self.runtime_aoe_mode = aoe_mode.validate(None)
        self.aoe_hotkey_listener = None
        self.aoe_hotkey_after_id = None
        self.aoe_overlay = None
        self.aoe_overlay_unlocked = False
        self.app_config_path = Path(config_path) if config_path else Path(__file__).with_name("config.json")
        from dry_monitor import DryDiagnostics
        self.dry_diagnostics=DryDiagnostics(self.app_config_path.parent/'diagnostics/dry_monitor_runtime.jsonl',guard=self.output_guard)
        self.controller.dry_diagnostics=self.dry_diagnostics
        self.controller.evidence_path = self.app_config_path.resolve().parent / "diagnostics" / "udp_tx_runtime.jsonl"
        self.controller.mark_trace.path = self.app_config_path.resolve().parent / "logs" / "mark_trace.log"
        self.profile_data = profile_store.read(self.app_config_path)
        if json.loads(self.app_config_path.read_text(encoding="utf-8")) != profile_store.disk_document(self.profile_data):
            profile_store.write(self.app_config_path, self.profile_data)
        self.active_profile_name = self.profile_data["last_used"]
        self.capture_generation = 0
        self.vision_after_id = None
        self.dispatch_after_id = None
        self.current_conditions = {}
        self.runtime_nodes = {}
        # 診斷明細僅寫入 jsonl 檔案，不傾印至 GUI 文字框，避免大量長 JSON 造成 Tkinter 主執行緒卡頓
        self.target_diag = TargetDiagnostics(sink=None, path=self.app_config_path.parent / "diagnostics" / "node_target_runtime.jsonl")
        self.calibration_jobs = []
        self.node_editor = None
        self.hotkey_capture = F8Capture()
        self._hotkey_epoch = 0
        self.capture_target_var = tk.StringVar(value="Node_Target")
        self.capture_hint_var = tk.StringVar(value="選取節點後啟用採集；切到目標畫面按 F8，自動填入 X / Y / RGB。")
        self.capture_samples = {}
        self.capture_target_var.trace_add("write", self.on_capture_target_change)
        self.lcd_display = lcd_settings.load(self.app_config_path)
        self.lcd_editor = None
        lcd_power = self.load_lcd_power_config()
        self.screensaver_enabled_var = tk.BooleanVar(value=lcd_power["screensaver_enabled"])
        self.screensaver_seconds_var = tk.IntVar(value=lcd_power["screensaver_seconds"])
        self.lcd_sleep_enabled_var = tk.BooleanVar(value=lcd_power["sleep_enabled"])
        self.lcd_sleep_seconds_var = tk.IntVar(value=lcd_power["sleep_seconds"])
        self.auto_combatlog_var = tk.BooleanVar(value=self.load_auto_combatlog_config())
        
        # 建立畫面上的所有元件 (UI佈局)
        self.create_widgets()
        self.load_config_into_entries(show_log=False)
        self.original_stdout = sys.stdout
        self.original_stderr = sys.stderr
        self.redirect_text = RedirectText(self.txt_log)
        sys.stdout = self.redirect_text
        sys.stderr = self.redirect_text
        self.udp_poll_after_id = self.root.after(250, self.poll_udp)
        self.report_runtime_source()
        self.calibration_hotkeys = CalibrationHotkeys(self)
        self.calibration_hotkeys.start()
        self._monitor_hk_stop = threading.Event()
        self._monitor_hk_tid = None
        self._monitor_hk_thread = None
        self._start_monitor_hotkeys()

    def report_runtime_source(self):
        nodes = self.runtime_nodes
        self.controller.evidence_context = {"gui_file":str(Path(__file__).resolve()),
            "config_path":str(self.app_config_path.resolve()), "profile":self.active_profile_name}
        record = {"event":"GUI_RUNTIME_SOURCE", "pid":os.getpid(), "sys.executable":sys.executable,
            "__file__":__file__, "gui_absolute_path":str(Path(__file__).resolve()),
            "gui_sha256":hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
            "transport_absolute_path":str(Path(sys.modules[ESP32Controller.__module__].__file__).resolve()),
            "config_path":str(self.app_config_path.resolve()), "profile":self.active_profile_name,
            "combat_mode":self.runtime_combat_mode,
            "selected_class":self.selected_class,"selected_spec":self.selected_spec,
            **self.runtime_mark_settings,
            "nodes":{name:{"enabled":n["enabled"],"command":n["command"]} for name,n in nodes.items()},
            "skill_priority":list(getattr(self,'runtime_skill_priority',SKILL_PRIORITY))}
        self.target_diag.emit("GUI_RUNTIME_SOURCE", **{k:v for k,v in record.items() if k!="event"})
        # Also save alongside bytes-level TX evidence, with the same process id.
        if self.controller.output_mode=='dry_run':self.dry_diagnostics.runtime_source(record)
        else:self.controller._append_evidence(record)

    def create_widgets(self):
        """建立整合後的四分頁介面：戰鬥主控台、自動釣魚、技能與採色設定、硬體與進階。"""
        from dashboard_layout import shell
        import settings_backup_ui
        shell(self)

        # ================= 分頁 1：戰鬥主控台 =================
        frame_hw = ttk.LabelFrame(self.dashboard_body, text="ESP32 UDP 連線與輸出模式", padding=10)
        frame_hw.pack(fill="x", padx=10, pady=(8, 6))

        mode_row = ttk.Frame(frame_hw)
        mode_row.pack(fill="x", pady=(0, 6))
        ttk.Label(mode_row, text="模式：").pack(side="left")
        self.output_mode_var = tk.StringVar(value='Dry Run' if self.controller.output_mode == 'dry_run' else 'UDP 測試')
        # 將預設輸出模式「UDP 測試」置於第一項，Dry Run 保留為手動切換選項
        self.output_mode_choice = ttk.Combobox(
            mode_row,
            textvariable=self.output_mode_var,
            values=('UDP 測試', 'Dry Run'),
            state='readonly',
            width=11,
        )
        self.output_mode_choice.pack(side="left", padx=(4, 10))
        self.output_mode_choice.bind('<<ComboboxSelected>>', self.change_output_mode)
        self.output_banner = ttk.Label(
            mode_row,
            text='DRY RUN（禁止傳送 UDP）' if self.controller.output_mode == 'dry_run' else 'UDP 測試（可透過 ESP32 發送 HID 按鍵）',
            foreground='#f87171' if self.controller.output_mode == 'dry_run' else '#10b981',
            font=('Microsoft JhengHei UI', 9, 'bold'),
        )
        self.output_banner.pack(side="left")

        endpoint_row = ttk.Frame(frame_hw)
        endpoint_row.pack(fill="x", pady=(0, 6))
        ttk.Label(endpoint_row, text="IP：").pack(side="left")
        saved_host, saved_port = endpoint_settings.load(self.app_config_path)
        self.target_ip_var = tk.StringVar(value=saved_host)
        self.target_port_var = tk.StringVar(value=str(saved_port))
        self.ip_entry = ttk.Entry(endpoint_row, textvariable=self.target_ip_var, width=15)
        self.ip_entry.pack(side="left", padx=(2, 10))
        ttk.Label(endpoint_row, text="Port：").pack(side="left")
        self.port_entry = ttk.Entry(endpoint_row, textvariable=self.target_port_var, width=6)
        self.port_entry.pack(side="left", padx=(2, 12))

        self.btn_connect = ttk.Button(
            endpoint_row,
            text='UDP 已封鎖（Dry Run）' if self.controller.output_mode == 'dry_run' else '初始化 UDP',
            command=self.connect_hw,
            state='disabled' if self.controller.output_mode == 'dry_run' else 'normal',
            style='Primary.TButton' if self.controller.output_mode != 'dry_run' else 'TButton',
        )
        self.btn_connect.pack(side="left", padx=(0, 6))
        self.btn_disconnect = ttk.Button(endpoint_row, text="停止 UDP", width=8, command=self.disconnect_hw, state="disabled")
        self.btn_disconnect.pack(side="left", padx=(0, 8))
        self.btn_lcd_test = ttk.Button(endpoint_row, text="測試 LCD", width=8, command=self.test_lcd, state="disabled")
        self.btn_lcd_test.pack(side="left")

        wifi_row = ttk.Frame(frame_hw)
        wifi_row.pack(fill="x", pady=(0, 6))
        self.btn_find_esp32 = ttk.Button(wifi_row, text="🔍 自動尋找 ESP32", command=self.find_esp32_ip)
        self.btn_find_esp32.pack(side="left", padx=(0, 6))
        ttk.Button(wifi_row, text="📶 ESP32 Wi-Fi 設定…", command=self.open_wifi_setup).pack(side="left")
        self.find_esp32_var = tk.StringVar(value="IP 不確定時按「自動尋找」；ESP32 要換 Wi-Fi 或密碼按「Wi-Fi 設定」。")
        ttk.Label(wifi_row, textvariable=self.find_esp32_var, foreground="#94a3b8").pack(side="left", padx=(10, 0))

        self.lbl_udp = ttk.Label(frame_hw, text="UDP 未初始化；請填寫 ESP32 IPv4", foreground="#94a3b8", wraplength=860, justify="left")
        self.lbl_udp.pack(fill="x", pady=(0, 2))
        self.last_tx_var = tk.StringVar(value='最近發送：尚無')
        self.last_reply_var = tk.StringVar(value='最近回覆：尚無')
        ttk.Label(frame_hw, textvariable=self.last_tx_var, foreground="#94a3b8", wraplength=860, justify="left").pack(anchor="w", pady=(2, 0))
        ttk.Label(frame_hw, textvariable=self.last_reply_var, foreground="#94a3b8", wraplength=860, justify="left").pack(anchor="w", pady=(2, 0))

        self.identity_warning_var = tk.StringVar(value='🪪 遊戲角色：開始監控後自動比對')
        self.identity_warning_label = ttk.Label(frame_hw, textvariable=self.identity_warning_var, foreground="#94a3b8", wraplength=860, justify="left")
        self.identity_warning_label.pack(anchor="w", pady=(2, 0))

        # --- 區塊 1.5：一鍵場景模式切換 ---
        frame_scene = ttk.LabelFrame(self.dashboard_body, text="一鍵場景模式（自動調整開戰、保命、斷法與脫戰延遲）", padding=8)
        frame_scene.pack(fill="x", padx=10, pady=(0, 6))
        scene_btn_row = ttk.Frame(frame_scene)
        scene_btn_row.pack(fill="x")
        self.scene_buttons = {}
        self.active_scene_mode = 'solo'
        for sc in scene_modes.SCENE_MODES:
            btn = ttk.Button(
                scene_btn_row,
                text=sc.label,
                command=lambda sid=sc.id: self.apply_scene_mode(sid),
            )
            btn.pack(side="left", padx=(0, 8))
            self.scene_buttons[sc.id] = btn
        self.scene_status_var = tk.StringVar(value="選擇場景即可一鍵套用對應開戰與保護開關（也可在懸浮小按鈕按右鍵切換）。")
        ttk.Label(frame_scene, textvariable=self.scene_status_var, foreground="#38bdf8", wraplength=860, justify="left").pack(anchor="w", pady=(6, 0))

        # --- 區塊 2：自動戰鬥監控 ---
        frame_vision = ttk.LabelFrame(self.dashboard_body, text="自動戰鬥監控", padding=10)
        frame_vision.pack(fill="x", padx=10, pady=(0, 6))
        frame_vision_controls = ttk.Frame(frame_vision)
        frame_vision_controls.pack(fill="x")
        self.btn_start = ttk.Button(
            frame_vision_controls,
            text='啟動 Dry Monitor（25 秒）' if self.controller.output_mode == 'dry_run' else '啟動視覺監控 (Delete)',
            command=self.start_loop,
            style='Primary.TButton',
        )
        self.btn_start.pack(side="left", padx=(0, 6))
        self.btn_stop = ttk.Button(frame_vision_controls, text="⏹ 停止監控 (Delete)", command=self.stop_all, state="disabled", style='Danger.TButton')
        self.btn_stop.pack(side="left", padx=4)
        self.lbl_status = ttk.Label(frame_vision_controls, text="狀態：待命中", foreground="#94a3b8", font=('Microsoft JhengHei UI', 9, 'bold'))
        self.lbl_status.pack(side="right", padx=(12, 5))

        frame_vision_tools = ttk.Frame(frame_vision)
        frame_vision_tools.pack(fill="x", pady=(6, 0))
        ttk.Button(frame_vision_tools, text="📌 迷你控制列 (Ctrl+Del)", command=self.toggle_mini_hud).pack(side="left", padx=(0, 6))
        ttk.Button(frame_vision_tools, text="🧪 離線 WA 測試", command=self.open_wa_simulator).pack(side="left", padx=(0, 6))
        ttk.Button(frame_vision_tools, text="前往技能設定 →", command=lambda: self.main_tabs.select(2)).pack(side="left", padx=(0, 6))
        ttk.Button(frame_vision_tools, text="前往自動釣魚 →", command=lambda: self.main_tabs.select(1)).pack(side="left")
        self.btn_aoe_toggle = ttk.Button(frame_vision_tools, text="單目標（切換 AoE）", command=self.toggle_aoe_from_ui, state="disabled")
        self.btn_aoe_toggle.pack(side="left", padx=(8, 6))
        self.lbl_aoe_badge = tk.Label(
            frame_vision_tools,
            text="模式：單體",
            bg="#1a1e29",
            fg="#94a3b8",
            font=("Microsoft JhengHei UI", 9, "bold"),
            padx=8,
            pady=2,
        )
        self.lbl_aoe_badge.pack(side="left")

        self.dashboard_summary_var = tk.StringVar(value="目前設定：載入中…")
        ttk.Label(frame_vision, textvariable=self.dashboard_summary_var, foreground="#94a3b8", wraplength=860, justify="left").pack(anchor="w", pady=(6, 0))

        stats_row = ttk.Frame(frame_vision)
        stats_row.pack(fill="x", pady=(6, 0))
        self.cast_stats_var = tk.StringVar(value="📊 本次送鍵統計：尚無送鍵紀錄")
        ttk.Label(stats_row, textvariable=self.cast_stats_var, foreground="#f59e0b", font=('Microsoft JhengHei UI', 9, 'bold'), wraplength=780, justify="left").pack(side="left")
        ttk.Button(stats_row, text="歸零", width=5, command=self.reset_cast_stats).pack(side="right")

        # --- 區塊 3：系統日誌 ---
        frame_log = ttk.LabelFrame(self.dashboard_body, text="系統日誌", padding=10)
        frame_log.pack(fill="both", expand=True, padx=10, pady=(0, 10))
        log_bar = ttk.Frame(frame_log)
        log_bar.pack(fill="x", pady=(0, 4))
        ttk.Label(log_bar, text="即時顯示連線、偵測與送鍵紀錄", foreground="#94a3b8").pack(side="left")
        ttk.Button(log_bar, text="清除日誌", command=self.clear_log).pack(side="right")
        self.txt_log = scrolledtext.ScrolledText(
            frame_log,
            wrap=tk.WORD,
            height=18,
            font=('Consolas', 9),
            bg='#0d1017',
            fg='#e2e8f0',
            insertbackground='#f59e0b',
            selectbackground='#f59e0b',
            selectforeground='#11141b',
            relief='flat',
            highlightthickness=1,
            highlightbackground='#333c50',
            highlightcolor='#f59e0b',
        )
        self.txt_log.pack(fill="both", expand=True)

        # ================= 分頁 2：自動釣魚（ESP32 UAC 音效釣魚） =================
        self.uac_fishing_panel = UacFishingPanel(
            self.fishing_body,
            ip_var=self.target_ip_var,
            port_var=self.target_port_var,
            dark_theme=True,
        )
        self.uac_fishing_panel.pack(fill="both", expand=True, padx=4, pady=4)

        # ================= 分頁 2.5：生活專業輔助（全專業） =================
        import profession_ui
        profession_ui.build(self, self.profession_body)

        # ================= 分頁 5：戰鬥報告（第一階段：回放與診斷） =================
        self.combat_recorder = None
        self.combat_logs_dir = self.app_config_path.parent / 'diagnostics' / 'combat_logs'
        self.combat_report_panel = combat_report_ui.CombatReportPanel(
            self.reports_body,
            self.combat_logs_dir,
            config_path=self.app_config_path,
            app=self,
        )
        self.combat_report_panel.pack(fill="both", expand=True, padx=4, pady=4)

        # ================= 分頁 3：技能與採色設定 =================
        self.create_profile_bar()

        capture_box = ttk.LabelFrame(self.skills_body, text="F8 座標與顏色採集", padding=8)
        capture_box.pack(fill="x", padx=10, pady=(0, 6))
        cap_row = ttk.Frame(capture_box)
        cap_row.pack(fill="x")
        self.btn_track = ttk.Button(cap_row, text="切換座標採集模式（F8）", command=self.toggle_tracking)
        self.btn_track.pack(side="left", padx=(0, 10))
        ttk.Label(cap_row, textvariable=self.capture_hint_var, foreground="#94a3b8", wraplength=740).pack(side="left", fill="x", expand=True)

        frame_config = ttk.LabelFrame(self.skills_body, text="技能與狀態色塊採色參數", padding=10)
        frame_config.pack(fill="x", padx=10, pady=(0, 10))
        self.create_node_table(frame_config)

        # ================= 分頁 4：硬體與進階 =================
        frame_lcd = ttk.LabelFrame(self.settings_body, text="ESP32 LCD 雙模式顯示與電源設定", padding=10)
        frame_lcd.pack(fill="x", padx=10, pady=(8, 6))
        ttk.Label(
            frame_lcd,
            text="釣魚時顯示音訊／門檻／上鉤數；打怪送鍵時自動切換 COMBAT 大字畫面；閒置自動進入螢幕保護與背光睡眠（NVS 記憶）。",
            foreground="#94a3b8",
            wraplength=780,
        ).pack(anchor="w", pady=(0, 6))
        saver_row = ttk.Frame(frame_lcd)
        saver_row.pack(fill="x", pady=2)
        ttk.Checkbutton(saver_row, text="啟用螢幕保護", variable=self.screensaver_enabled_var).pack(side="left")
        ttk.Label(saver_row, text="閒置").pack(side="left", padx=(10, 4))
        ttk.Spinbox(saver_row, from_=5, to=86400, width=7, textvariable=self.screensaver_seconds_var).pack(side="left")
        ttk.Label(saver_row, text="秒後啟動").pack(side="left", padx=(4, 0))

        sleep_row = ttk.Frame(frame_lcd)
        sleep_row.pack(fill="x", pady=2)
        ttk.Checkbutton(sleep_row, text="啟用 LCD 睡眠", variable=self.lcd_sleep_enabled_var).pack(side="left")
        ttk.Label(sleep_row, text="閒置").pack(side="left", padx=(10, 4))
        ttk.Spinbox(sleep_row, from_=5, to=86400, width=7, textvariable=self.lcd_sleep_seconds_var).pack(side="left")
        ttk.Label(sleep_row, text="秒後關閉背光／面板").pack(side="left", padx=(4, 0))

        lcd_btn_row = ttk.Frame(frame_lcd)
        lcd_btn_row.pack(fill="x", pady=(8, 0))
        ttk.Button(lcd_btn_row, text="LCD 測試與雙模式說明…", command=self.open_lcd_editor).pack(side="left")
        self.btn_lcd_apply = ttk.Button(lcd_btn_row, text="套用並儲存 LCD 電源設定", command=self.apply_lcd_power_settings)
        self.btn_lcd_apply.pack(side="right")

        settings_backup_ui.add_controls(self)

        frame_combatlog = ttk.LabelFrame(self.settings_body, text="遊戲戰鬥紀錄聯動 (/combatlog)", padding=10)
        frame_combatlog.pack(fill="x", padx=10, pady=(4, 6))
        ttk.Checkbutton(
            frame_combatlog,
            text="連動開啟遊戲戰鬥紀錄 (/combatlog + 進階紀錄，提供暴擊／閃躲／格檔／斷法統計)",
            variable=self.auto_combatlog_var,
            command=self.toggle_auto_combatlog,
        ).pack(anchor="w")
        ttk.Label(
            frame_combatlog,
            text="切換後會同步寫入遊戲 ESP32AssistBlocks 插件設定並提示一次 /reload 生效（也可在遊戲內輸入 /eab combatlog on|off）。",
            foreground="#94a3b8",
            wraplength=780,
        ).pack(anchor="w", pady=(4, 0))

        # ================= 分頁 7：版本資訊 =================
        import version_ui
        self.version_panel = version_ui.build_version_panel(self.versions_body)

        self.log_msg("整合控制台已載入。日常使用請切換「戰鬥主控台」或「自動釣魚」，微調參數請至「技能與採色設定」。")
        self.refresh_scene_buttons()

    def apply_scene_mode(self, scene_id: str):
        """套用一鍵場景模式（練等單刷 / 5人副本 / 打木樁 / 自動釣魚）。"""
        try:
            sc = scene_modes.apply_scene(self, scene_id)
            if hasattr(self, 'scene_status_var'):
                self.scene_status_var.set(f'目前場景：【{sc.label}】— {sc.description}')
        except Exception as exc:
            self.log_msg(f'切換場景失敗：{exc}')

    def apply_combat_logic_preset(self, preset_id: str):
        """熱切換快速技能邏輯（練功升級 / 副本打王 / 戰場機動），支援監控中即時生效。"""
        try:
            preset, _ = scene_modes.apply_combat_logic_preset(self, preset_id)
            if hasattr(self, 'scene_status_var'):
                self.scene_status_var.set(f'目前邏輯：【{preset.label}】({preset.hotkey_label}) — {preset.description}')
            self.refresh_dashboard_summary()
        except Exception as exc:
            self.log_msg(f'切換技能邏輯失敗：{exc}')

    def refresh_scene_buttons(self):
        """高亮目前啟用的場景模式按鈕。"""
        cur = getattr(self, 'active_scene_mode', 'solo')
        for sid, btn in getattr(self, 'scene_buttons', {}).items():
            try:
                btn.configure(style='Primary.TButton' if sid == cur else 'TButton')
            except Exception:
                pass

    def refresh_dashboard_summary(self):
        if not hasattr(self, 'dashboard_summary_var'):
            return
        from skill_model import BARBED_SHOT_PRESETS, format_skill_priority
        mode_text = '手動第一下' if getattr(self, 'runtime_combat_mode', 'auto') == 'manual_first_hit' else '自動開戰'
        prio = format_skill_priority(getattr(self, 'runtime_skill_priority', SKILL_PRIORITY))
        barbed_cfg = getattr(self, 'runtime_barbed_settings', {'barbed_shot_mode': 'custom', 'barbed_shot_skill': 'Skill_3'})
        barbed_label = BARBED_SHOT_PRESETS.get(barbed_cfg['barbed_shot_mode'], {}).get('label', '自訂')
        mark_cfg = getattr(self, 'runtime_mark_settings', {'hunter_mark_mode': 'off', 'hunter_mark_key': '=', 'hunter_mark_max_attempts': 2, 'hunter_mark_detect_mode': 'both'})
        mark_mode = mark_cfg.get('hunter_mark_mode', 'off')
        mark_key = mark_cfg.get('hunter_mark_key', '=')
        mark_max = mark_cfg.get('hunter_mark_max_attempts', 2)
        detect_short = {'both': 'WA+圖示', 'debuff_icon': '原生圖示', 'wa_node': '僅WA'}.get(
            mark_cfg.get('hunter_mark_detect_mode', 'both'), 'WA+圖示'
        )
        if mark_mode == 'pre_combat':
            mark_label = f'A－開戰前(鍵 {mark_key}, {detect_short}, 上限{mark_max}次)'
        elif mark_mode == 'post_combat':
            mark_label = f'B－開戰後(鍵 {mark_key}, {detect_short}, 上限{mark_max}次)'
        else:
            mark_label = '關閉'
        cast_cfg = getattr(self, 'runtime_cast_guard', {'enabled': False})
        cast_suffix = f"  |  施法防打斷：ON({cast_cfg.get('mode', 'dark')})" if cast_cfg.get('enabled') else ""
        aoe_cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        if aoe_cfg.get('enabled'):
            aoe_prio = aoe_mode.format_aoe_skill_priority(aoe_cfg.get('skill_priority')) or '沿用單體'
            tab_desc = f"換目標[{aoe_cfg.get('tab_key', 'f11')}]" if aoe_cfg.get('auto_tab', True) else '不自動換目標'
            aoe_suffix = f"  |  AoE：{aoe_cfg.get('hotkey', 'F7')} ({aoe_prio}, {tab_desc})"
        else:
            aoe_suffix = "  |  AoE：關閉"
        self.dashboard_summary_var.set(
            f"Profile：{self.active_profile_name}  |  開戰：{mode_text}  |  順位：{prio[:9]}…  |  鋒銳射擊：{barbed_label}  |  獵人印記：{mark_label}{cast_suffix}{aoe_suffix}"
        )

    def clear_log(self):
        self.txt_log.delete("1.0", tk.END)

    def _sync_fish_endpoint_label(self, *_):
        if not hasattr(self, 'fish_endpoint_var'):
            return
        host = self.target_ip_var.get().strip() or '未設定'
        port = self.target_port_var.get().strip() or '8888'
        self.fish_endpoint_var.set(f"ESP32 目標：{host}:{port}")

    def set_fish_casts(self, count):
        self.fish_max_casts_var.set(str(int(count)))

    def _refresh_fish_casts_hint(self, *_):
        if not hasattr(self, 'fish_casts_hint_var'):
            return
        raw = self.fish_max_casts_var.get().strip()
        if raw in ('無限', '無限次', '∞', 'inf', 'unlimited'):
            self.fish_casts_hint_var.set('（∞ 無限拋竿，按「停止釣魚」或 F12 結束）')
            return
        try:
            n = int(raw)
        except ValueError:
            self.fish_casts_hint_var.set('（請輸入 1–9999 整數，或 0 代表無限次）')
            return
        if n == 0:
            self.fish_casts_hint_var.set('（∞ 無限拋竿，按「停止釣魚」或 F12 結束）')
        elif 1 <= n <= 9999:
            self.fish_casts_hint_var.set(f'（共拋 {n} 竿後自動停止）')
        else:
            self.fish_casts_hint_var.set('（請輸入 1–9999 整數，或 0 代表無限次）')

    def collect_fishing_settings(self):
        return fishing_settings.validate({
            'cast_key': self.fish_cast_key_var.get(),
            'cast_pos': self.fish_cast_pos_var.get(),
            'interact_key': self.fish_interact_key_var.get(),
            'max_casts': self.fish_max_casts_var.get(),
            'sensitivity': self.fish_sensitivity_var.get(),
            'wait_start': self.fish_wait_start_var.get(),
            'min_bobber_score': self.fish_min_score_var.get(),
            'lure_key': self.fish_lure_key_var.get(),
            'lure_interval_min': self.fish_lure_interval_var.get(),
            'water_roi': self.fish_water_roi_var.get(),
        })

    def load_fishing_settings_into_ui(self):
        if not hasattr(self, 'fish_cast_key_var'):
            return
        cfg = fishing_settings.load(self.app_config_path)
        self.fish_cast_key_var.set(cfg['cast_key'])
        self.fish_cast_pos_var.set(cfg['cast_pos'])
        self.fish_interact_key_var.set(cfg['interact_key'])
        self.fish_max_casts_var.set(str(cfg['max_casts']))
        self.fish_sensitivity_var.set(str(cfg['sensitivity']))
        self.fish_wait_start_var.set(str(cfg['wait_start']))
        self.fish_min_score_var.set(str(cfg['min_bobber_score']))
        self.fish_lure_key_var.set(cfg['lure_key'])
        self.fish_lure_interval_var.set(str(cfg['lure_interval_min']))
        self.fish_water_roi_var.set(cfg['water_roi'])
        self.fish_target_casts = cfg['max_casts']
        self._update_fish_stats_display()

    def save_fishing_settings(self, show_log=True):
        try:
            clean = fishing_settings.save(self.app_config_path, self.collect_fishing_settings())
            self.load_fishing_settings_into_ui()
            if show_log:
                casts_text = "無限次" if clean['max_casts'] == 0 else f"最多 {clean['max_casts']} 竿"
                self.log_msg(f"💾 已儲存自動釣魚設定（拋竿={clean['cast_key'] or clean['cast_pos']}，{casts_text}，靈敏度 {clean['sensitivity']}）。")
            return clean
        except (OSError, ValueError, TypeError) as exc:
            self.log_msg(f"❌ 釣魚設定錯誤：{exc}")
            return None

    def _update_fish_stats_display(self, last_event=None):
        st = self.fish_stats
        denom = st['catches'] + st['timeouts']
        rate = f"{(st['catches'] / denom * 100):.0f}%" if denom > 0 else "--%"
        target = getattr(self, 'fish_target_casts', 0)
        target_label = "∞" if target == 0 else str(target)
        self.fish_stats_var.set(
            f"已拋竿：{st['casts']} / {target_label}   |   上魚數：{st['catches']}   |   逾時：{st['timeouts']}   |   低分重拋：{st['skipped']}   |   成功率：{rate}"
        )
        if last_event is not None:
            self.fish_last_event_var.set(f"最近事件：{last_event}")

    def _ingest_fishing_event_line(self, line):
        try:
            row = json.loads(line)
        except Exception:
            return
        if not isinstance(row, dict):
            return
        ev = row.get("event")
        if ev == "cast":
            self.fish_stats["casts"] = max(self.fish_stats["casts"] + 1, int(row.get("cast", 0)))
            self._update_fish_stats_display(f"第 {row.get('cast')} 竿拋出")
        elif ev == "bobber_located":
            self._update_fish_stats_display(f"第 {row.get('cast')} 竿定位 ({row.get('x')},{row.get('y')}) 分數 {row.get('score')}")
        elif ev == "bobber_low_score":
            self.fish_stats["skipped"] += 1
            self._update_fish_stats_display(f"第 {row.get('cast')} 竿分數過低 ({row.get('score')})，提早重拋")
        elif ev == "reel":
            self.fish_stats["catches"] += 1
            self._update_fish_stats_display(f"第 {row.get('cast')} 竿偵測水花並收竿！(energy={row.get('energy')})")
        elif ev == "cast_timeout":
            self.fish_stats["timeouts"] += 1
            self._update_fish_stats_display(f"第 {row.get('cast')} 竿逾時未咬餌")
        elif ev == "lure":
            self.fish_stats["lures"] += 1
            self._update_fish_stats_display(f"已自動補魚餌（按鍵 {row.get('key')}）")
        elif ev == "finished":
            if row.get("max_casts") == 0:
                self._update_fish_stats_display(f"完成：共拋 {row.get('casts', 0)} 竿，{row.get('catches', 0)} 竿上魚")
            else:
                self._update_fish_stats_display(f"完成：{row.get('catches', 0)}/{row.get('casts', 0)} 竿上魚")
        elif ev == "stop_F12":
            self._update_fish_stats_display("已由 F12 急停")

    def start_fishing(self, live=False):
        if self.fishing_proc is not None and self.fishing_proc.poll() is None:
            self.log_msg("自動釣魚已在執行中。")
            return
        # 啟動自動釣魚前僅檢查主控台監控與座標採集是否仍在執行（獵人 1/2/3 試驗已移除）
        if self.is_running or self.is_tracking:
            messagebox.showwarning("請先停止", "請先停止目前監控或座標採集，再啟動自動釣魚。", parent=self.root)
            return
        cfg = self.save_fishing_settings(show_log=False)
        if cfg is None:
            messagebox.showwarning("釣魚設定格式錯誤", "請檢查釣魚參數數值（詳細錯誤已顯示於系統日誌）。", parent=self.root)
            return
        cast_key = cfg['cast_key']
        cast_pos = cfg['cast_pos']
        interact_key = cfg['interact_key']
        if not cast_key and not cast_pos:
            messagebox.showwarning("缺少拋竿設定", "請填寫「拋竿按鍵」（例如 - 或 9）或「圖示座標 X,Y」。", parent=self.root)
            return
        host = self.target_ip_var.get().strip()
        port = self.target_port_var.get().strip() or "8888"
        casts_desc = "無限次（直到手動停止或按 F12）" if cfg['max_casts'] == 0 else f"最多 {cfg['max_casts']} 竿"
        if live:
            if not host:
                messagebox.showwarning("缺少 ESP32 IP", "請先在主控台填寫 ESP32 目標 IP（例如 192.168.1.50）。", parent=self.root)
                return
            if self.controller.is_open:
                messagebox.showwarning("避免雙重輸出", "請先點擊「停止 UDP」再啟動 Live 自動釣魚。", parent=self.root)
                return
            if not messagebox.askyesno(
                "確認啟動 Live 自動釣魚",
                f"將連線至 ESP32（{host}:{port}）進行自動拋竿（{casts_desc}）、找浮標與水花收竿。\n"
                f"啟動後有 {cfg['wait_start']:.0f} 秒可切回魔獸視窗，隨時按 F12 急停。\n\n是否繼續？",
                parent=self.root,
                default="no",
            ):
                return
        script = Path(__file__).resolve().with_name("auto_fishing.py")
        if not script.exists():
            self.log_msg("❌ 找不到 auto_fishing.py。")
            return
        cmd = [
            sys.executable, "-B", str(script),
            "--host", host, "--port", port,
            "--max-casts", str(cfg['max_casts']),
            "--sensitivity", str(cfg['sensitivity']),
            "--wait-start", str(cfg['wait_start']),
            "--min-bobber-score", str(cfg['min_bobber_score']),
            "--lure-interval-min", str(cfg['lure_interval_min']),
        ]
        if cast_key:
            cmd.extend(["--cast-key", cast_key])
        if cast_pos:
            cmd.extend(["--cast-pos", cast_pos])
        if interact_key:
            cmd.extend(["--interact-key", interact_key])
        if cfg['lure_key']:
            cmd.extend(["--lure-key", cfg['lure_key']])
        if cfg['water_roi']:
            cmd.extend(["--water-roi", cfg['water_roi']])
        if live:
            cmd.append("--live")
        try:
            self.fishing_proc = subprocess.Popen(
                cmd,
                cwd=str(script.parent),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                encoding="utf-8",
                errors="replace",
                bufsize=1,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
        except Exception as exc:
            self.fishing_proc = None
            self.log_msg(f"❌ 無法啟動自動釣魚：{exc}")
            return

        self.fish_target_casts = cfg['max_casts']
        self.fish_stats = {"casts": 0, "catches": 0, "timeouts": 0, "skipped": 0, "lures": 0}
        self._update_fish_stats_display(f"已啟動（倒數 {cfg['wait_start']:.0f} 秒）")
        self.btn_fish_dry.config(state="disabled")
        self.btn_fish_live.config(state="disabled")
        self.btn_fish_stop.config(state="normal")
        mode_text = "Live" if live else "Dry Run"
        self.lbl_fish_status.config(text=f"釣魚執行中（{mode_text}）— F12 急停", foreground="#10b981" if live else "#f87171")
        self.log_msg(f"🎣 已啟動自動釣魚（{mode_text}，{casts_desc}），請於 {cfg['wait_start']:.0f} 秒內切回魔獸畫面。")

        proc = self.fishing_proc
        def reader():
            try:
                assert proc.stdout is not None
                for line in proc.stdout:
                    text = line.rstrip()
                    if text:
                        try:
                            self.fishing_output_queue.put_nowait(("line", text))
                        except queue.Full:
                            pass
            finally:
                rc = proc.wait()
                try:
                    self.fishing_output_queue.put_nowait(("exit", rc))
                except queue.Full:
                    pass

        threading.Thread(target=reader, name="auto-fishing-reader", daemon=True).start()
        self.fishing_poll_after_id = self.root.after(150, self._poll_fishing)

    def _poll_fishing(self):
        self.fishing_poll_after_id = None
        finished = False
        for _ in range(32):
            try:
                kind, payload = self.fishing_output_queue.get_nowait()
            except queue.Empty:
                break
            if kind == "line":
                self._ingest_fishing_event_line(payload)
                self.log_msg(f"[釣魚] {payload}")
            elif kind == "exit":
                finished = True
                self.log_msg(f"⏹ 自動釣魚已結束（exit code={payload}）。")
        if finished or (self.fishing_proc is not None and self.fishing_proc.poll() is not None and self.fishing_output_queue.empty()):
            self.fishing_proc = None
            self.btn_fish_dry.config(state="normal")
            self.btn_fish_live.config(state="normal")
            self.btn_fish_stop.config(state="disabled")
            self.lbl_fish_status.config(text="釣魚狀態：已結束", foreground="#94a3b8")
            return
        self.fishing_poll_after_id = self.root.after(150, self._poll_fishing)

    def stop_fishing(self):
        panel = getattr(self, "uac_fishing_panel", None)
        if panel is not None and panel.sock is not None:
            panel.send_cmd({"action": "fish_stop"})

    def log_msg(self, msg):
        """
        將文字印到介面的日誌框中，取代原本終端機的 print()。
        """
        timestamp = time.strftime("%H:%M:%S")
        self.txt_log.insert(tk.END, f"[{timestamp}] {msg}\n")
        if int(self.txt_log.index('end-1c').split('.')[0]) > 1200:self.txt_log.delete('1.0','400.0')
        self.txt_log.see(tk.END) # 自動捲動到最底端

    def load_lcd_power_config(self):
        """從既有 config.json 讀取 LCD 電源設定；保留其他視覺設定不動。"""
        defaults = {
            "screensaver_enabled": True,
            "screensaver_seconds": 60,
            "sleep_enabled": True,
            "sleep_seconds": 300,
        }
        try:
            data = profile_store.active(self.app_config_path)
            saved = data.get("lcd_power", {}) if isinstance(data, dict) else {}
            if isinstance(saved, dict):
                defaults.update(saved)
        except (OSError, json.JSONDecodeError):
            pass
        for key in ("screensaver_seconds", "sleep_seconds"):
            try:
                defaults[key] = max(5, min(86400, int(defaults[key])))
            except (TypeError, ValueError):
                defaults[key] = 60 if key == "screensaver_seconds" else 300
        defaults["screensaver_enabled"] = bool(defaults["screensaver_enabled"])
        defaults["sleep_enabled"] = bool(defaults["sleep_enabled"])
        return defaults

    def load_auto_combatlog_config(self) -> bool:
        """從 config.json 讀取是否連動開啟遊戲戰鬥紀錄（預設開啟）。"""
        try:
            data = profile_store.active(self.app_config_path)
            if isinstance(data, dict) and "auto_combatlog" in data:
                return bool(data["auto_combatlog"])
        except Exception:
            pass
        return True

    def toggle_auto_combatlog(self):
        """儲存自動戰鬥紀錄設定，並同步寫入魔獸插件 Pending 檔與提示 /reload。"""
        enabled = bool(self.auto_combatlog_var.get())
        try:
            profile_store.update_active(self.app_config_path, {"auto_combatlog": enabled})
        except Exception as exc:
            self.log_msg(f"⚠️ 儲存自動戰鬥紀錄設定失敗：{exc}")
        try:
            target = wow_combatlog.sync_combatlog_to_wow_addon(enabled)
            state_txt = "開啟" if enabled else "關閉"
            self.log_msg(f"📝 已將遊戲自動戰鬥紀錄（{state_txt}）同步寫入：{target}")
            import game_reload
            game_reload.request_game_reload(self, f"切換自動戰鬥紀錄（{state_txt}）")
        except Exception as exc:
            self.log_msg(f"⚠️ 無法寫入遊戲插件同步檔（不影響 Python 設定）：{exc}")

    def apply_lcd_power_settings(self):
        """驗證並保存設定；連線時立即同步至 ESP32。"""
        try:
            saver_seconds = int(self.screensaver_seconds_var.get())
            sleep_seconds = int(self.lcd_sleep_seconds_var.get())
        except (tk.TclError, ValueError):
            self.log_msg("⚠️ LCD 閒置時間需輸入 5 到 86400 秒的整數。")
            return
        if not 5 <= saver_seconds <= 86400 or not 5 <= sleep_seconds <= 86400:
            self.log_msg("⚠️ LCD 閒置時間範圍為 5 到 86400 秒。")
            return
        if (self.screensaver_enabled_var.get() and self.lcd_sleep_enabled_var.get()
                and sleep_seconds <= saver_seconds):
            self.log_msg("⚠️ 睡眠時間需大於螢幕保護時間，否則螢幕保護階段不會顯示。")
            return

        power_config = {
            "screensaver_enabled": self.screensaver_enabled_var.get(),
            "screensaver_seconds": saver_seconds,
            "sleep_enabled": self.lcd_sleep_enabled_var.get(),
            "sleep_seconds": sleep_seconds,
        }
        try:
            profile_store.update_active(self.app_config_path, {"lcd_power": power_config})
        except (OSError, json.JSONDecodeError, ValueError) as exc:
            self.log_msg(f"❌ 無法儲存 LCD 設定：{exc}")
            return

        self.log_msg("💾 LCD 螢幕保護與睡眠設定已儲存。")
        if self.controller.is_open:
            self.send_lcd_power_config(power_config)
        else:
            self.log_msg("ℹ️ 尚未連線；設定會在下次連線時同步到 ESP32。")

    def send_lcd_power_config(self, power_config=None):
        """把目前設定透過 JSON 傳給韌體。"""
        if power_config is None:
            try:
                saver_seconds = int(self.screensaver_seconds_var.get())
                sleep_seconds = int(self.lcd_sleep_seconds_var.get())
            except (tk.TclError, ValueError):
                self.log_msg("⚠️ LCD 閒置時間需輸入 5 到 86400 秒的整數；尚未同步。")
                return
            power_config = {
                "screensaver_enabled": self.screensaver_enabled_var.get(),
                "screensaver_seconds": saver_seconds,
                "sleep_enabled": self.lcd_sleep_enabled_var.get(),
                "sleep_seconds": sleep_seconds,
            }
        command = {"action": "lcd_config", **power_config}
        written = self.controller.send_command(command, source_node="GUI.lcd_config")
        if written:
            self.log_msg("📟 LCD 電源設定已排入 UDP 佇列，等待 ESP32 確認。")
        else:
            self.log_msg("❌ LCD 電源設定未送出，請確認 ESP32 連線。")

    def change_output_mode(self, event=None):
        current = self.controller.output_mode
        selected = self.output_mode_var.get()
        desired = 'normal' if selected == 'UDP 測試' else 'dry_run'
        self.output_mode_var.set('Dry Run' if current == 'dry_run' else 'UDP 測試')
        if desired == current:
            return
        worker = self.controller._thread
        if (self.is_running or self.dry_start_after_id is not None or self.is_tracking
                or self.controller.is_open or (worker and worker.is_alive())
                or calibration_ui.busy(self)):
            messagebox.showwarning('請先停止', '請先按「停止全部」，並停止座標採集／校正，再切換模式。', parent=self.root)
            return
        if not self.request_close or not self.profile_guard():
            return
        if desired == 'normal' and not messagebox.askyesno('確認 UDP 測試',
                'UDP 測試可透過 ESP32 發送 HID 鍵盤指令，可能操作遊戲或其他視窗。\n'
                '將以獨立程序開啟；仍須手動初始化 UDP 及啟動監控。\n'
                '停止時的 release_all 不保證裝置已解除按鍵。\n\n是否開啟 UDP 測試？',
                parent=self.root, default='no'):
            return
        from output_mode_session import launch_session
        # 切換模式會啟動新視窗並關閉本程序，先釋放單例鎖避免新視窗誤判重複開啟
        _SINGLE_INSTANCE_LOCK.release()
        try:
            launch_session(desired)
        except Exception as exc:
            _SINGLE_INSTANCE_LOCK.acquire()
            messagebox.showerror('無法切換模式', str(exc), parent=self.root)
            return
        self.request_close()

    def stop_all(self):
        self.stop_fishing()
        self.stop_loop('user_stop_all')
        self.disconnect_hw()

    def connect_hw(self):
        """Initialize a local UDP socket; receipt of an ACK proves peer response."""
        if self.controller.output_mode=='dry_run':
            self.log_msg('DRY RUN / OUTPUT BLOCKED：禁止初始化 UDP。');return
        self.controller.host = self.target_ip_var.get().strip()
        self.controller.port = self.target_port_var.get().strip()
        if self.controller.connect():
            try:
                endpoint_settings.save(self.app_config_path, self.controller.host, self.controller.port)
                self.log_msg("IP 與 Port 已儲存，下次啟動將自動帶入（不自動連線）。")
            except (OSError, ValueError, TypeError) as exc:
                self.log_msg(f"UDP 已初始化，但無法儲存網路位置：{exc}")
            self.last_udp_ack_at = None
            self.lbl_udp.config(text=f"UDP 已初始化 → {self.controller.host}:{self.controller.port}；等待回覆", foreground="#f59e0b")
            if hasattr(self, 'header_badge'):
                from dashboard_layout import set_status_badge
                set_status_badge(self, 'waiting', self.controller.host)
            self.log_msg("UDP 已初始化；尚未確認 ESP32 在線。")
            self.btn_connect.config(state="disabled")
            self.btn_disconnect.config(state="normal")
            self.btn_lcd_test.config(state="normal")
            self.ip_entry.config(state="disabled")
            self.port_entry.config(state="disabled")
            self.send_lcd_power_config()
            self.push_lcd_identity()
        else:
            self.log_msg(f"UDP 初始化失敗：{self.controller.last_error}")
            self.lbl_udp.config(text="初始化失敗；請檢查 IP/Port，必要時稍後重試")

    def disconnect_hw(self):
        if self.is_running:
            self.stop_loop()
        self.controller.disconnect()
        self.log_msg("UDP 停止中；背景嘗試送出 release_all，UDP 不保證送達。")
        self.lbl_udp.config(text="UDP 已停止（不代表遠端按鍵已確認釋放）", foreground="#94a3b8")
        if hasattr(self, 'header_badge'):
            from dashboard_layout import set_status_badge
            set_status_badge(self, 'idle')
        self.btn_connect.config(state="disabled" if self.controller.output_mode=='dry_run' else 'normal')
        self.btn_disconnect.config(state="disabled")
        self.btn_lcd_test.config(state="disabled")
        self.ip_entry.config(state="normal")
        self.port_entry.config(state="normal")

    def open_wa_simulator(self):
        import wa_simulator_ui
        if self.wa_simulator and self.wa_simulator.window.winfo_exists():
            self.wa_simulator.window.lift()
            return
        self.wa_simulator = wa_simulator_ui.WaColorSimulator(self)
        self.log_msg("🧪 已開啟離線 WA 6 色模擬測試器（不用開魔獸即可測試色塊採色）。")

    def toggle_mini_hud(self):
        import mini_hud
        if self.mini_hud and self.mini_hud.window.winfo_exists():
            self.mini_hud.close()
            self.mini_hud = None
            self.log_msg("📌 已關閉置頂迷你浮窗 HUD。")
            return
        self.mini_hud = mini_hud.MiniHudOverlay(self)
        self.log_msg("📌 已開啟置頂迷你浮窗 HUD（可拖曳至遊戲角落，隨時查看狀態與一鍵急停）。")

    def _toggle_monitor_by_hotkey(self):
        """全域 Delete 熱鍵回呼（於 Tk 主執行緒執行）：一鍵啟動或停止視覺監控。"""
        try:
            if self.is_running:
                self.stop_all()
                self.log_msg("⌨️ [Delete] 已停止視覺監控。")
            else:
                self.start_loop()
                if self.is_running:
                    self.log_msg("⌨️ [Delete] 已啟動視覺監控！")
        except Exception as exc:
            self.log_msg(f"⚠️ Delete 熱鍵切換監控失敗：{exc}")

    def _start_monitor_hotkeys(self):
        """註冊常駐全域熱鍵：Delete（啟動／停止監控）、Ctrl+Delete（開關迷你監視浮窗）。"""
        if sys.platform != 'win32':
            return
        self._monitor_hk_stop.clear()

        def worker():
            import ctypes
            from ctypes import wintypes
            user32 = ctypes.windll.user32
            kernel32 = ctypes.windll.kernel32
            self._monitor_hk_tid = kernel32.GetCurrentThreadId()
            VK_DELETE = 0x2E
            MOD_ALT = 0x0001
            MOD_CONTROL = 0x0002
            MOD_NOREPEAT = 0x4000
            ID_TOGGLE_MON = 0x7b31
            ID_TOGGLE_HUD = 0x7b32
            ID_LOGIC_QUICK = 0x7b33
            ID_LOGIC_BOSS = 0x7b34
            ID_LOGIC_MOBILE = 0x7b35
            WM_HOTKEY = 0x0312
            ok_mon = bool(user32.RegisterHotKey(None, ID_TOGGLE_MON, MOD_NOREPEAT, VK_DELETE))
            ok_hud = bool(user32.RegisterHotKey(None, ID_TOGGLE_HUD, MOD_CONTROL | MOD_NOREPEAT, VK_DELETE))
            logic_hks = (
                (ID_LOGIC_QUICK, 0x31, 'quick'),   # Ctrl+Alt+1
                (ID_LOGIC_BOSS, 0x32, 'boss'),     # Ctrl+Alt+2
                (ID_LOGIC_MOBILE, 0x33, 'mobile'), # Ctrl+Alt+3
            )
            ok_logic = {
                hid: bool(user32.RegisterHotKey(None, hid, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, vk))
                for hid, vk, _ in logic_hks
            }
            if ok_mon:
                self.root.after(0, lambda: self.log_msg("⌨️ 全域熱鍵就緒：[Delete] 監控、[Ctrl+Delete] 迷你列、[Ctrl+Alt+1/2/3] 練功/打王/戰場。"))
            else:
                self.root.after(0, lambda: self.log_msg("⚠️ 無法註冊全域 Delete 熱鍵（可能已被其他程式佔用）。"))
            msg = wintypes.MSG()
            try:
                while not self._monitor_hk_stop.is_set():
                    ret = user32.GetMessageW(ctypes.byref(msg), None, 0, 0)
                    if ret <= 0:
                        break
                    if msg.message == WM_HOTKEY:
                        if msg.wParam == ID_TOGGLE_MON:
                            self.root.after(0, self._toggle_monitor_by_hotkey)
                        elif msg.wParam == ID_TOGGLE_HUD:
                            self.root.after(0, self.toggle_mini_hud)
                        else:
                            for hid, _, lid in logic_hks:
                                if msg.wParam == hid:
                                    self.root.after(0, lambda p=lid: self.apply_combat_logic_preset(p))
                                    break
            finally:
                if ok_mon:
                    user32.UnregisterHotKey(None, ID_TOGGLE_MON)
                if ok_hud:
                    user32.UnregisterHotKey(None, ID_TOGGLE_HUD)
                for hid, _, _ in logic_hks:
                    if ok_logic.get(hid):
                        user32.UnregisterHotKey(None, hid)
                self._monitor_hk_tid = None

        self._monitor_hk_thread = threading.Thread(target=worker, name="monitor-delete-hotkey", daemon=True)
        self._monitor_hk_thread.start()

    def _stop_monitor_hotkeys(self):
        """關閉主控台時安全註銷 Delete／Ctrl+Delete 全域熱鍵。"""
        self._monitor_hk_stop.set()
        tid = getattr(self, '_monitor_hk_tid', None)
        if tid and sys.platform == 'win32':
            try:
                import ctypes
                ctypes.windll.user32.PostThreadMessageW(int(tid), 0x0012, 0, 0)  # WM_QUIT
            except Exception:
                pass

    def get_aoe_snapshot(self) -> dict:
        """取得目前 AoE 模式狀態快照（未啟動監控時回傳待命設定）。"""
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        if self.is_running and self.detector is not None:
            return self.detector.aoe_status()
        return {
            'enabled': bool(cfg.get('enabled', False)),
            'active': False,
            'hotkey': cfg.get('hotkey', 'F7'),
            'auto_tab': bool(cfg.get('auto_tab', True)),
            'tab_key': cfg.get('tab_key', 'f11'),
            'tab_pending': False,
            'tab_attempts': 0,
            'tab_max_attempts': int(cfg.get('tab_max_attempts', 4)),
            'tab_exhausted': False,
            'saw_combat': False,
            'ooc_pending': False,
            'auto_exit_on_ooc': bool(cfg.get('auto_exit_on_ooc', True)),
            'last_reason': 'idle',
        }

    def _ensure_aoe_overlay(self):
        """延遲建立螢幕點擊穿透 AoE 狀態字標浮層，只在需要時建立視窗。"""
        if self.aoe_overlay is not None and self.aoe_overlay.window.winfo_exists():
            return self.aoe_overlay
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        self.aoe_overlay = aoe_mode.AoeStatusOverlay(
            self.root,
            x=cfg.get('overlay_x', -1),
            y=cfg.get('overlay_y', 90),
            on_position_changed=self._on_aoe_overlay_moved,
        )
        return self.aoe_overlay

    def _on_aoe_overlay_moved(self, x, y):
        """浮層拖曳放開後寫回目前專精的 AoE 浮層座標並持久化。"""
        cfg = copy.deepcopy(getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE))
        cfg['overlay_x'] = int(x)
        cfg['overlay_y'] = int(y)
        self.runtime_aoe_mode = aoe_mode.validate(cfg)
        try:
            profile_store.update_active(self.app_config_path, {'aoe_mode': copy.deepcopy(self.runtime_aoe_mode)})
            self.log_msg(f"📌 AoE 提示浮層座標已記憶：({x}, {y})")
        except (OSError, ValueError, TypeError) as exc:
            self.log_msg(f"⚠️ 無法儲存 AoE 浮層座標：{exc}")

    def toggle_aoe_overlay_move(self):
        """切換 AoE 浮層位置解鎖拖曳／鎖定點擊穿透。"""
        overlay = self._ensure_aoe_overlay()
        self.aoe_overlay_unlocked = not self.aoe_overlay_unlocked
        overlay.set_unlocked(self.aoe_overlay_unlocked)
        if hasattr(self, 'btn_aoe_overlay_pos'):
            self.btn_aoe_overlay_pos.config(
                text='鎖定浮層位置' if self.aoe_overlay_unlocked else '調整浮層位置'
            )
        if self.aoe_overlay_unlocked:
            self.log_msg("✥ AoE 提示浮層已解鎖：請拖曳藍色字標到顯眼處，再按「鎖定浮層位置」恢復點擊穿透。")
        else:
            self._refresh_aoe_ui()
            self.log_msg("🔒 AoE 提示浮層已鎖定並恢復點擊穿透。")

    def _refresh_aoe_ui(self):
        """依最新狀態快照同步更新主控台 AoE 按鈕、狀態徽章與螢幕浮層。"""
        snap = self.get_aoe_snapshot()
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        can_toggle = bool(self.is_running and self.detector is not None and snap.get('enabled'))

        if hasattr(self, 'btn_aoe_toggle'):
            if not snap.get('enabled'):
                self.btn_aoe_toggle.config(text='AoE 已停用', state='disabled')
            elif not can_toggle:
                self.btn_aoe_toggle.config(text=f"單目標 [{snap.get('hotkey', 'F7')}]", state='disabled')
            elif snap.get('active'):
                self.btn_aoe_toggle.config(text=f"🔥 切回單體 [{snap.get('hotkey', 'F7')}]", state='normal')
            else:
                self.btn_aoe_toggle.config(text=f"單目標 → 切 AoE [{snap.get('hotkey', 'F7')}]", state='normal')

        if hasattr(self, 'lbl_aoe_badge'):
            if not snap.get('enabled'):
                self.lbl_aoe_badge.config(text='模式：單體 (AoE 停用)', bg='#1a1e29', fg='#94a3b8')
            elif snap.get('active'):
                if snap.get('tab_pending'):
                    txt = f"🔄 AoE 換目標 ({snap.get('tab_attempts', 0)}/{snap.get('tab_max_attempts', 4)})"
                else:
                    txt = f"🔥 AOE 模式 ON ({snap.get('hotkey', 'F7')})"
                self.lbl_aoe_badge.config(text=txt, bg='#9a3412', fg='#ffffff')
            else:
                self.lbl_aoe_badge.config(text=f"模式：單體 (熱鍵 {snap.get('hotkey', 'F7')})", bg='#1a1e29', fg='#38bdf8')

        overlay_enabled = bool(cfg.get('overlay_enabled', True))
        if self.aoe_overlay_unlocked or (self.is_running and snap.get('active') and overlay_enabled):
            overlay = self._ensure_aoe_overlay()
            overlay.update_status(snap, overlay_enabled=overlay_enabled)
        elif self.aoe_overlay is not None and self.aoe_overlay.window.winfo_exists():
            self.aoe_overlay.update_status(snap, overlay_enabled=overlay_enabled)

    def push_esp32_combat_status(self, state=None, mode=None):
        """僅在監控啟停、切換專精或單體↔AoE 變更時，單向同步狀態摘要到 ESP32-S3 LCD。"""
        ctrl = getattr(self, 'controller', None)
        if ctrl is None or not hasattr(ctrl, 'send_combat_status'):
            return
        spec_raw = getattr(self, 'selected_spec', '') or getattr(self, 'selected_class', '') or 'COMBAT'
        spec_short = {
            'outlaw': 'OUTLAW',
            'assassination': 'ASSA',
            'subtlety': 'SUBTLETY',
        }.get(str(spec_raw).lower(), str(spec_raw).upper()[:10])
        if mode is None:
            is_aoe = bool(self.detector and self.detector.aoe_status().get('active'))
            mode = 'AOE' if is_aoe else 'ST'
        if state is None:
            state = 'RUN' if self.is_running else 'PAUSED'
        try:
            ctrl.send_combat_status(spec=spec_short, mode=mode, state=state)
        except Exception:
            pass

    def _on_aoe_hotkey_triggered(self, _hotkey):
        """背景熱鍵執行緒即時回呼：直接切換 DetectorWorker AoE 狀態與提示音，絕不觸碰 Tk 元件。"""
        if not self.is_running or self.detector is None:
            return
        new_state = self.detector.toggle_aoe_mode('hotkey')
        self.push_esp32_combat_status(state='RUN', mode='AOE' if new_state else 'ST')
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        if cfg.get('sound_enabled', True):
            aoe_mode.play_mode_beep(new_state)

    def _start_aoe_hotkey(self):
        """啟動 AoE 全域切換熱鍵監聽與 Tk 事件輪詢。"""
        self._stop_aoe_hotkey()
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        if not cfg.get('enabled'):
            return
        try:
            listener = aoe_mode.AoeHotkeyListener(cfg.get('hotkey', 'F7'), on_toggle=self._on_aoe_hotkey_triggered)
        except ValueError as exc:
            self.log_msg(f"❌ AoE 熱鍵設定無效：{exc}")
            return
        self.aoe_hotkey_listener = listener
        if not listener.start():
            for ev in listener.poll():
                if ev.get('message'):
                    self.log_msg(f"⚠️ {ev['message']}")
            return
        self.aoe_hotkey_after_id = self.root.after(50, self._poll_aoe_hotkey)

    def _stop_aoe_hotkey(self):
        """停止 AoE 全域熱鍵監聽與輪詢定時器。"""
        if self.aoe_hotkey_after_id is not None:
            self.root.after_cancel(self.aoe_hotkey_after_id)
            self.aoe_hotkey_after_id = None
        listener = getattr(self, 'aoe_hotkey_listener', None)
        if listener is not None:
            listener.stop()
            self.aoe_hotkey_listener = None

    def _poll_aoe_hotkey(self):
        """在 Tk 主執行緒輪詢熱鍵狀態事件並更新介面提示。"""
        self.aoe_hotkey_after_id = None
        listener = getattr(self, 'aoe_hotkey_listener', None)
        if listener is None:
            return
        for ev in listener.poll():
            kind = ev.get('kind')
            if kind == 'ready':
                self.log_msg(f"🔥 AoE 切換熱鍵已就緒（{ev.get('hotkey')}），遊戲前景按下即可切換單體／AoE。")
            elif kind == 'toggle':
                self._refresh_aoe_ui()
            elif kind in ('error', 'callback_error'):
                self.log_msg(f"⚠️ AoE 熱鍵錯誤：{ev.get('message', '未知錯誤')}")
        if self.is_running and listener.alive:
            self.aoe_hotkey_after_id = self.root.after(50, self._poll_aoe_hotkey)

    def toggle_aoe_from_ui(self):
        """從主控台或迷你浮窗按鈕手動切換單體／AoE 模式。"""
        if not self.is_running or self.detector is None:
            self.log_msg("⚠️ 請先啟動視覺監控再切換 AoE 模式。")
            return
        cfg = getattr(self, 'runtime_aoe_mode', aoe_mode.DEFAULT_AOE_MODE)
        if not cfg.get('enabled'):
            self.log_msg("⚠️ 目前專精尚未勾選「啟用 AoE 熱鍵切換」。")
            return
        new_state = self.detector.toggle_aoe_mode('ui_button')
        if cfg.get('sound_enabled', True):
            aoe_mode.play_mode_beep(new_state)
        self._refresh_aoe_ui()

    def record_cast_key(self, key):
        if not key:
            return
        k = str(key)
        self.last_cast_key = k
        self.cast_counts[k] = self.cast_counts.get(k, 0) + 1
        self._refresh_cast_stats_label()

    def reset_cast_stats(self):
        self.cast_counts.clear()
        self.last_cast_key = None
        self._refresh_cast_stats_label()

    def _refresh_cast_stats_label(self):
        if not hasattr(self, 'cast_stats_var'):
            return
        total = sum(self.cast_counts.values())
        if total == 0:
            self.cast_stats_var.set("📊 本次送鍵統計：尚無送鍵紀錄")
            return
        parts = [f"鍵{k}×{cnt}" for k, cnt in sorted(self.cast_counts.items(), key=lambda kv: -kv[1])]
        self.cast_stats_var.set(f"📊 本次送鍵：{'  |  '.join(parts)}   （總計 {total} 次）")

    def open_wifi_setup(self):
        import wifi_setup_ui
        wifi_setup_ui.open_window(self)

    def apply_discovered_ip(self, ip):
        """套用找到的 ESP32 IP；UDP 已初始化時自動重新連線到新 IP。"""
        ip = str(ip or "").strip()
        if not ip:
            return "沒有可套用的 IP"
        if ip == self.target_ip_var.get().strip() and self.controller.is_open:
            return f"IP {ip} 已在使用中"
        was_open = self.controller.is_open
        if was_open:
            self.disconnect_hw()
        self.target_ip_var.set(ip)
        try:
            endpoint_settings.save(self.app_config_path, ip, self.target_port_var.get().strip())
        except (OSError, ValueError, TypeError) as exc:
            self.log_msg(f"IP 已套用但無法儲存：{exc}")
        if was_open:
            self.connect_hw()
            return f"已改用 {ip} 並重新初始化 UDP"
        return f"已套用 IP {ip}（已儲存）；按「初始化 UDP」開始使用"

    def find_esp32_ip(self):
        import threading
        import esp32_wifi
        self.btn_find_esp32.config(state="disabled")
        self.find_esp32_var.set("尋找中…")
        try:
            port = int(self.target_port_var.get())
        except ValueError:
            port = esp32_wifi.DEFAULT_PORT
        extra = [self.target_ip_var.get().strip()]

        def work():
            try:
                devs = esp32_wifi.discover(timeout=2.0, port=port, extra_hosts=extra)
            except OSError:
                devs = []
            self.root.after(0, lambda: self._on_find_esp32(devs))

        threading.Thread(target=work, daemon=True).start()

    def _on_find_esp32(self, devs):
        self.btn_find_esp32.config(state="normal")
        if not devs:
            self.find_esp32_var.set("沒找到 ESP32：確認已開機；螢幕若是黃色 WIFI SETUP，請按「Wi-Fi 設定」看手機設定步驟。")
            self.log_msg("自動尋找 ESP32：沒有回應。")
            return
        if len(devs) > 1:
            self.find_esp32_var.set(f"找到 {len(devs)} 台 ESP32，請在「Wi-Fi 設定」視窗選擇要用哪一台。")
            self.open_wifi_setup()
            return
        dev = devs[0]
        msg = self.apply_discovered_ip(dev.get("ip", ""))
        self.find_esp32_var.set(f"✅ 找到 ESP32 {dev.get('ip')}（{dev.get('ssid', '')}）— {msg}")
        self.log_msg(f"自動尋找 ESP32：{dev.get('ip')} MAC {dev.get('mac', '')}；{msg}")

    def open_lcd_editor(self):
        if self.lcd_editor and self.lcd_editor.window.winfo_exists():
            self.lcd_editor.window.lift()
            return
        self.lcd_editor = lcd_settings.LcdEditor(self)

    def send_lcd_display_config(self):
        if not self.controller.is_open:
            return False
        all_queued = True
        for command in lcd_settings.commands(self.lcd_display):
            all_queued = bool(self.controller.send_command(command, source_node="GUI." + command["action"])) and all_queued
        self.log_msg("LCD 文字設定已排入 UDP；請確認 lcd_style／lcd_labels 回覆。" if all_queued else "LCD 文字設定未全部排入；請稍後重新套用。")
        return all_queued

    def test_lcd(self):
        """送出不會操作 HID 的 LCD 測試命令。"""
        self.lcd_test_counter += 1
        message = lcd_settings.sanitize_ascii(self.lcd_display.get("test_message", "LCD OK"))
        if self.controller.send_command({"action": "lcd_test", "message": message}, source_node="GUI.test_lcd"):
            self.log_msg(f"LCD 測試已排入 UDP 佇列：{message}（不觸發 HID）")
        else:
            self.log_msg(f"LCD 測試未排入：{self.controller.last_error}")

    def poll_udp(self):
        """Only the Tk thread renders events; network worker never calls widgets."""
        inserted=False
        for _ in range(16):
            try:self.txt_log.insert(tk.END,self.redirect_text.pending.get_nowait());inserted=True
            except queue.Empty:break
        if inserted:
            # 與 log_msg 相同的上限：print() 輸出也不能讓日誌框無限長大
            if int(self.txt_log.index('end-1c').split('.')[0]) > 1200:self.txt_log.delete('1.0','400.0')
            self.txt_log.see(tk.END)
        for event in self.controller.poll_events(limit=16):
            if event["kind"] == "ack":
                self.last_udp_ack_at = event["received_at"]
                reply = event["reply"]
                if getattr(self, 'combat_recorder', None) is not None:
                    self.combat_recorder.ack(event["received_at"], reply)
                from datetime import datetime
                reply_summary = json.dumps(reply, ensure_ascii=False)
                if len(reply_summary) > 48:
                    reply_summary = reply_summary[:45] + '...'
                self.last_reply_var.set('最近裝置回覆：' + datetime.now().astimezone().isoformat(timespec='seconds') + '  ' + reply_summary)
                watch = getattr(self, 'reply_watch', None)
                if watch is None:
                    watch = self.reply_watch = firmware_replies.ReplyWatch()
                verdict = watch.observe(reply)
                if verdict['is_error']:
                    self.lbl_udp.config(text=f"ESP32 回覆錯誤：{verdict['text']}", foreground="#ef4444")
                    self.log_msg(f"⚠️ ESP32 拒絕或執行失敗：{verdict['text']}")
                    if verdict['stop'] and self.is_running:
                        self.stop_loop('firmware_errors')
                        self.log_msg(f"⛔ {watch.window_s:.0f} 秒內按鍵失敗 {watch.max_errors} 次，已自動停止監控。"
                                     f"最後原因：{verdict['text']}。請檢查 ESP32 USB 連線與韌體版本後再開始。")
                else:
                    self.lbl_udp.config(text=f"已收到 ESP32 回覆：{reply.get('status')} / {reply.get('action', reply.get('msg', ''))}", foreground="#10b981")
                if hasattr(self, 'header_badge'):
                    from dashboard_layout import set_status_badge
                    set_status_badge(self, 'connected', self.controller.host)
                self.log_msg("ESP32 回覆: " + json.dumps(reply, ensure_ascii=False))
            elif event["kind"] == "tx_evidence":
                record = event['record']
                tx_id = record.get('tx_id')
                if record.get('event') == 'UDP_TX':
                    self._tx_display_records[tx_id] = record
                    cmd = record.get('command') or {}
                    if isinstance(cmd, dict) and cmd.get('action') == 'tap' and cmd.get('key'):
                        self.record_cast_key(cmd.get('key'))
                    if len(self._tx_display_records) > 64:
                        self._tx_display_records.pop(next(iter(self._tx_display_records)))
                elif record.get('event') == 'UDP_TX_RESULT':
                    source = self._tx_display_records.pop(tx_id, {})
                    cmd_summary = json.dumps(source.get('command'), ensure_ascii=False)
                    if len(cmd_summary) > 42:
                        cmd_summary = cmd_summary[:39] + '...'
                    self.last_tx_var.set('最近發送結果：' + record.get('timestamp', '') + '  ' +
                        cmd_summary + '  ' + record.get('outcome', 'unknown') +
                        '（不代表裝置或遊戲已執行）')
                self.log_msg("[" + event["record"]["event"] + "] " + json.dumps(event["record"], ensure_ascii=False))
            elif event["kind"] == "error":
                self.log_msg("UDP: " + event["message"])
            elif event["kind"] == "closed" and not self.controller.is_open:
                if self.is_running:
                    self.stop_loop()
                self.lbl_udp.config(text="UDP 已停止；重新初始化可再次測試")
                self.btn_connect.config(state='disabled' if self.controller.output_mode=='dry_run' else 'normal')
                self.btn_disconnect.config(state="disabled")
                self.btn_lcd_test.config(state="disabled")
                self.ip_entry.config(state="normal")
                self.port_entry.config(state="normal")
        if self.controller.is_open and self.last_udp_ack_at is not None and time.monotonic() - self.last_udp_ack_at > 30:
            self.lbl_udp.config(text="超過 30 秒未收到回覆（未必離線；請送 LCD 測試確認）")
        self.udp_poll_after_id = self.root.after(250, self.poll_udp)

    def start_loop(self):
        if calibration_ui.busy(self):
            self.log_msg('亮度校正仍在取樣／結束中，請稍後再啟動 Monitor。')
            return
        if self.is_running:
            return
        dry=self.controller.output_mode=='dry_run'
        if dry:
            from dry_monitor import wow_foreground_ready
            try:ready=wow_foreground_ready()
            except Exception as exc:
                self.dry_diagnostics.record('START_REJECTED',decision='stop',reason=getattr(exc,'code',type(exc).__name__),error=str(exc));return
            if not ready:
                if self.dry_start_deadline is None:self.dry_start_deadline=time.monotonic()+30
                if time.monotonic()>self.dry_start_deadline:
                    self.stop_loop('foreground_wait_timeout');return
                self.lbl_status.config(text='等待 WoW 前景｜OUTPUT BLOCKED',foreground='#f87171')
                self.btn_start.config(state='disabled')
                self.btn_stop.config(state='normal')
                self.dry_start_after_id=self.root.after(150,self.start_loop)
                return
            self.dry_start_deadline=None
            if self.dry_start_after_id is not None:
                self.root.after_cancel(self.dry_start_after_id);self.dry_start_after_id=None
        if not dry and not self.controller.is_open:
            self.log_msg("請先初始化 UDP。")
            return
        if dry:
            # Formal config only. No save/migration or edited-node substitution.
            if not self.load_config_into_entries(show_log=False):return
            self.output_guard.check()
            self.dry_diagnostics.context={'profile':self.active_profile_name,'class':self.selected_class,'spec':self.selected_spec}
            self.dry_diagnostics.current=None
        elif not self.save_config_from_entries():return
        if (
            not dry
            and getattr(self, 'runtime_party_healer', {}).get('enabled')
            and not getattr(self, 'runtime_party_healer', {}).get('roi_calibrated', False)
        ):
            go_fix = messagebox.askyesno(
                '⚠️ 小隊血條位置尚未捕捉',
                '您已啟用【5人本小隊支援/補血】，但「小隊血條區域 (ROI)」尚未重新捕捉或測試成功。\n\n'
                '若小隊框位置不正確，進副本後會掃不到隊友血量而無法補血！\n\n'
                '要現在前往「🔥 AoE 與小隊補血」框選小隊血條嗎？\n'
                '（點「否」將忽略提醒直接啟動監控）',
                parent=self.root,
            )
            if go_fix:
                if hasattr(self, 'main_tabs') and hasattr(self, 'view_pages') and 'skills' in self.view_pages:
                    self.main_tabs.select(self.view_pages['skills'])
                if hasattr(self, 'combat_subtabs'):
                    self.combat_subtabs.select(2)
                self.log_msg('⚠️ 已暫停啟動：請先按「📐 框選小隊血條」捕捉位置後再啟動監控。')
                return
        if self.is_tracking:
            self.toggle_tracking()
        if self.aoe_overlay_unlocked:
            # 啟動戰鬥監控前自動鎖定浮層為點擊穿透，避免擋住遊戲滑鼠點擊
            self.aoe_overlay_unlocked = False
            if self.aoe_overlay is not None and self.aoe_overlay.window.winfo_exists():
                self.aoe_overlay.set_unlocked(False)
            if hasattr(self, 'btn_aoe_overlay_pos'):
                self.btn_aoe_overlay_pos.config(text='調整浮層位置')
        self.capture_generation += 1
        self.brain.reset()
        self.target_diag.reset()
        self.report_runtime_source()
        self.target_diag.emit("ACTIVE_SPEC", **{"class":self.selected_class,"spec":self.selected_spec})
        self.target_diag.emit("MONITOR_START", profile=self.active_profile_name, combat_mode=self.runtime_combat_mode, **self.runtime_mark_settings, target_gate_skills=getattr(self,'runtime_skill_priority',SKILL_PRIORITY))
        self.current_conditions = {}
        self.is_running = True
        self.btn_start.config(state="disabled")
        self.btn_stop.config(state="normal")
        self.lbl_status.config(text='Monitor: ON | DRY RUN / BLOCKED' if dry else '狀態：監控中',foreground='#f87171' if dry else '#10b981')
        self.log_msg("監控已啟動；最高優先技能每次發送後重新等待 Min/Max Delay，發送前重查條件。")
        self.controller.mark_trace.gui_context = {"config_path":str(self.app_config_path.resolve()),"profile":self.active_profile_name,"selected_class":self.selected_class,"selected_spec":self.selected_spec}
        active_prof = self.profile_data.get('profiles', {}).get(self.active_profile_name, {})
        self.combat_recorder = self._new_combat_recorder(dry)
        self._dmg_collector = None   # 傷害結算色塊：每次開始監控重新收（畫面上的舊結算不算）
        self.detector = DetectorWorker(self.runtime_nodes, self.controller.send_command, GameVision, combat_mode=self.runtime_combat_mode, cast_guard=getattr(self,'runtime_cast_guard',None), mark_trace=self.controller.mark_trace, output_observer=self.dry_diagnostics if dry else None, skill_priority=getattr(self,'runtime_skill_priority',SKILL_PRIORITY), boss_priority=getattr(self,'runtime_boss_priority',None), aoe_mode=self._aoe_mode_config(), party_healer=getattr(self,'runtime_party_healer',None), dispel_guard=getattr(self,'runtime_dispel_guard',None), reflex_guard=getattr(self,'runtime_reflex_guard',active_prof.get('reflex_guard')), heartbeat_guard=self._heartbeat_guard_config(active_prof), identity_guard=self._identity_guard_config(active_prof), expected_identity={'class':self.selected_class,'spec':self.selected_spec}, priority_boosts=getattr(self,'runtime_priority_boosts',None), combat_recorder=self.combat_recorder, profession_assist_cfg=getattr(self,'runtime_profession_assist',active_prof.get('profession_assist')), **self.runtime_mark_settings)
        self.reply_watch = firmware_replies.ReplyWatch()
        self.detector.start()
        self._start_aoe_hotkey()
        self._refresh_aoe_ui()
        # 啟動監控時自動單向同步目前 Profile 的 LCD 樣式與戰鬥狀態
        try:
            if hasattr(self, 'lcd_display') and self.controller.output_mode == 'normal' and self.controller.is_open:
                self.controller.send_command(lcd_settings.to_udp_command(self.lcd_display), source_node="LCD_StyleSync")
        except Exception:
            pass
        self.push_esp32_combat_status(state='RUN', mode='ST')
        self.detector_after_id = self.root.after(250, self.detector_ui_tick)
        if dry:
            self.dry_diagnostics.record('MONITOR_START',reason='25_second_output_blocked_observation')
            self.dry_stop_after_id=self.root.after(25000,lambda:self.stop_loop('duration_elapsed'))

    def _new_combat_recorder(self, dry=False):
        """建立這次監控用的戰鬥紀錄器；失敗時回傳 None（不影響監控）。"""
        try:
            cls_id = getattr(self, 'selected_class', '') or ''
            spec_id = getattr(self, 'selected_spec', '') or ''
            cls_name = spec_name = ''
            try:
                reg = class_registry.definition(cls_id)
                cls_name = reg.name
                spec_name = class_registry.spec_definition(cls_id, spec_id).name
            except Exception:
                pass
            names = {}
            guide = ''
            try:
                info = wow_spellbook.get_spells(getattr(self, 'game_version', 'retail'), cls_id, spec_id,
                                                int(getattr(self, 'character_level', 90) or 90))
                for sp in info.get('unlocked') or []:
                    names.setdefault(str(sp.key), sp.name)
                guide = (info.get('rotation_guide') or {}).get('rotation', '')
            except Exception:
                pass
            for node_name, node in (self.runtime_nodes or {}).items():
                if node_name.startswith('Skill_') and isinstance(node, dict) and node.get('draft_skill_name'):
                    names[node_name.removeprefix('Skill_')] = node['draft_skill_name']
            priority = [str(n).removeprefix('Skill_') for n in getattr(self, 'runtime_skill_priority', SKILL_PRIORITY)]
            keep_files = 0
            try:
                raw_cfg = profile_store.load(self.app_config_path)
                keep_files = max(0, int(raw_cfg.get('combat_log_keep_files', 0)))
            except Exception:
                keep_files = 0
            summary_delay = float((getattr(self, 'lcd_display', {}) or {}).get('summary_delay_s', 1))
            rec = combat_recorder.CombatRecorder(
                self.combat_logs_dir,
                end_grace_s=max(0.5, summary_delay),
                keep_files=keep_files,
                combatlog_tailer=wow_combatlog.CombatLogTailer(),
            )
            # 設定快照：效率報告比較兩場時，列出設定差在哪（順序、門檻、反應延遲、防連發）
            settings = {'priority': priority}
            try:
                logic = (profile_store.active(self.app_config_path).get('class_logic') or {}).get(f'{cls_id}.{spec_id}')
                if logic:
                    settings['class_logic'] = logic
            except Exception:
                pass
            nodes_cfg = {}
            for node_name, node in (self.runtime_nodes or {}).items():
                if node_name.startswith('Skill_') and isinstance(node, dict) and node.get('enabled'):
                    nodes_cfg[node_name.removeprefix('Skill_')] = [node.get('min_delay'), node.get('max_delay'),
                                                                    node.get('post_dispatch_cooldown_ms')]
            settings['nodes'] = nodes_cfg
            try:
                import combat_efficiency
                kp = combat_efficiency.key_profile(cls_id, spec_id, names)
            except Exception:
                kp = None
            rec.set_meta(class_id=cls_id, spec_id=spec_id, class_name=cls_name, spec_name=spec_name,
                         profile=self.active_profile_name, priority=priority, skill_names=names,
                         rotation_guide=guide, dry_run=bool(dry), combat_mode=self.runtime_combat_mode,
                         settings=settings, key_profile=kp)
            return rec
        except Exception as exc:
            self.log_msg(f'⚠️ 戰鬥紀錄器啟動失敗（不影響監控）：{exc}')
            return None

    def stop_loop(self,reason='user_stop'):
        was_running=self.is_running
        self._stop_aoe_hotkey()
        for attr in ('dry_start_after_id','dry_stop_after_id'):
            ident=getattr(self,attr,None)
            if ident is not None:self.root.after_cancel(ident);setattr(self,attr,None)
        self.dry_start_deadline=None
        self.is_running = False
        if self.detector is not None:
            self.detector.stop()
        if getattr(self, 'combat_recorder', None) is not None:
            try:
                self.combat_recorder.close(reason, timeout=1.0)
            except Exception:
                pass
            self.combat_recorder = None
            if hasattr(self, 'combat_report_panel'):
                self.root.after(300, self.combat_report_panel.refresh)
        if self.aoe_overlay is not None and self.aoe_overlay.window.winfo_exists() and not self.aoe_overlay_unlocked:
            self.aoe_overlay.hide()
        self._refresh_aoe_ui()
        if self.detector_after_id is not None:
            self.root.after_cancel(self.detector_after_id)
            self.detector_after_id = None
        for attr in ("vision_after_id", "dispatch_after_id"):
            timer = getattr(self, attr, None)
            if timer is not None:
                self.root.after_cancel(timer)
                setattr(self, attr, None)
        self.brain.reset()
        self.current_conditions = {}
        self.btn_start.config(state="normal")
        self.btn_stop.config(state="disabled")
        self.lbl_status.config(text="狀態：待命", foreground="#94a3b8")
        self.push_esp32_combat_status(state='PAUSED', mode='ST')
        if was_running and self.controller.output_mode=='dry_run':
            self.dry_diagnostics.current=None
            self.dry_diagnostics.record('MONITOR_STOP',decision='stop',reason=reason,
                would_send_count=self.dry_diagnostics.would_send_count,guard_attempts=len(self.output_guard.attempts))
        self.log_msg("監控已停止，所有尚未排入 UDP 的待送事件已取消。")

    def capture_context(self):
        node=getattr(self,'editing_nodes',{}).get(self.capture_target_var.get(),{})
        return (self._hotkey_epoch, self.active_profile_name, self.capture_target_var.get(), self.selected_class, self.selected_spec,node.get('coordinate_mode','desktop_absolute'))

    def on_capture_target_change(self, *_):
        if self.is_tracking:
            self.hotkey_capture.set_context(self.capture_context())
        name = self.capture_target_var.get()
        sample = self.capture_samples.get(name)
        suffix = "F8 採集已啟用" if self.is_tracking else "請啟用座標採集模式"
        if sample:
            suffix += f"｜X={sample['x']} Y={sample['y']} RGB={sample['rgb']}（尚需儲存）"
        mode=getattr(self,'editing_nodes',{}).get(name,{}).get('coordinate_mode','desktop_absolute')
        label='WoW Client' if mode=='wow_client' else 'Desktop'
        self.capture_hint_var.set(f"採集對象：{name}｜座標：{label}｜{suffix}")

    def toggle_tracking(self):
        if self.is_tracking:
            self.stop_tracking()
            return
        if self.is_running:
            self.stop_loop()
        self.capture_generation += 1
        self._hotkey_epoch += 1
        if not self.hotkey_capture.start(self.capture_context()):
            self.log_msg("無法開始 F8 採集：舊監聽正在結束，請稍後重試，或檢查 Windows 支援。")
            for event in self.hotkey_capture.poll():
                if event.get("message"):
                    self.log_msg(event["message"])
            return
        self.is_tracking = True
        self.btn_track.config(text="停止座標採集（F8）")
        self.lbl_status.config(text="狀態：正在註冊全域 F8…", foreground="#38bdf8")
        self.on_capture_target_change()
        self.tracking_loop_tick()

    def stop_tracking(self):
        self.is_tracking = False
        self._hotkey_epoch += 1
        self.hotkey_capture.stop()
        if self.tracking_after_id is not None:
            self.root.after_cancel(self.tracking_after_id)
            self.tracking_after_id = None
        self.btn_track.config(text="切換座標採集模式（F8）")
        self.lbl_status.config(text="狀態：待命", foreground="#94a3b8")
        self.push_esp32_combat_status(state='PAUSED', mode='ST')
        self.on_capture_target_change()
        self.log_msg("F8 採集已停止，舊事件已失效；背景解除系統熱鍵。")

    def apply_capture_event(self, event):
        # Runs exclusively on Tk's thread. Reject events from old target/profile/session.
        if not self.is_tracking or event.get("context") != self.capture_context():
            return False
        name = self.capture_target_var.get()
        if name not in self.config_entries:
            return False
        mode=self.editing_nodes[name].get('coordinate_mode','desktop_absolute')
        if event.get('coordinate_mode','desktop_absolute')!=mode:
            self.log_msg('拒絕座標模式不符的 F8 採集結果。')
            return False
        x, y = event["x"], event["y"]
        rgb = tuple(event["rgb"])
        if type(x) is not int or type(y) is not int or len(rgb) != 3 or any(type(c) is not int or not 0 <= c <= 255 for c in rgb):
            self.log_msg("忽略無效的採集數值。")
            return False
        for key, value in (("x", x), ("y", y)):
            entry = self.config_entries[name][key]
            entry.delete(0, tk.END)
            entry.insert(0, str(value))
        for key, value in zip(("r", "g", "b"), rgb):
            self.editing_nodes[name][key] = value
            if (self.node_editor is not None and self.node_editor.winfo_exists()
                    and getattr(self, "node_editor_name", None) == name):
                self.node_editor_vars[key].set(str(value))
        self.capture_samples[name] = {"x": x, "y": y, "rgb": rgb}
        self.on_capture_target_change()
        self.log_msg(f"F8 → {name}：X={x}, Y={y}, RGB={rgb}；已填入，請按儲存設定。")
        return True

    def tracking_loop_tick(self):
        self.tracking_after_id = None
        if not self.is_tracking:
            return
        for event in self.hotkey_capture.poll():
            kind = event.get("kind")
            if kind == "ready":
                self.lbl_status.config(text="狀態：F8 全域採集已就緒", foreground="#38bdf8")
                self.log_msg("F8 已註冊；切到遊戲按 F8，僅採集一次，不發送 HID。")
            elif kind == "capture":
                self.apply_capture_event(event)
            elif kind == "capture_error":
                if event.get("context") == self.capture_context():
                    self.log_msg("F8 像素擷取失敗：" + event["message"])
            elif kind in ("error", "stopped"):
                if kind == "error":
                    self.log_msg("F8 註冊／監聽失敗：" + event.get("message", "未知錯誤"))
                if self.is_tracking:
                    self.stop_tracking()
                break
        if self.is_tracking:
            self.tracking_after_id = self.root.after(25, self.tracking_loop_tick)

    def restore_output(self):
        """關閉視窗前恢復原本的標準輸出與錯誤輸出。"""
        if getattr(self,'calibration_hotkeys',None):self.calibration_hotkeys.stop()
        sys.stdout = self.original_stdout
        sys.stderr = self.original_stderr

    def _poll_damage_strip(self):
        """讀插件脫戰後的傷害結算色塊；收齊一場就附到戰鬥紀錄（讀不到時戰鬥報告改用戰鬥紀錄檔）。"""
        rec = getattr(self, 'combat_recorder', None)
        if rec is None or not self.is_running:
            return
        pending_lcd = rec.pop_pending_lcd_summary() if hasattr(rec, 'pop_pending_lcd_summary') else None
        if pending_lcd is not None:
            p_sum, p_cl = pending_lcd
            self._push_lcd_combat_summary(p_sum, cl_stats=p_cl)
        now_m = time.monotonic()
        if now_m - getattr(self, '_last_dmg_strip_poll', 0.0) < 1.0:
            return
        self._last_dmg_strip_poll = now_m
        try:
            import damage_strip
            import eab_sync
            if getattr(self, '_dmg_vision', None) is None:
                from vision import GameVision
                self._dmg_vision = GameVision()
            if getattr(self, '_dmg_collector', None) is None:
                self._dmg_collector = damage_strip.Collector()
            cfg = eab_sync.identity_strip_config_cached() or None
            summary = self._dmg_collector.feed(damage_strip.read(self._dmg_vision, cfg))
        except Exception:
            return

        if not summary:
            return
        rec.damage(summary)
        if summary.get('readable'):
            dps = f"、DPS {summary['dps']:,.0f}" if summary.get('dps') else ''
            self.log_msg(f"💥 本場傷害結算：總傷害 {summary['total']:,}、{summary['duration']:.1f} 秒{dps}（已附到戰鬥報告）")
            self._push_lcd_combat_summary(summary, cl_stats=getattr(rec, 'last_combatlog', None))
        else:
            self.log_msg('💥 本場傷害結算讀不到（遊戲把數值設成秘密值）；之後改用戰鬥紀錄檔。')

    def _push_lcd_combat_summary(self, summary: dict, cl_stats: dict | None = None):
        """將戰鬥結算（英文＋中文點陣圖）推播至 ESP32-S3 LCD。"""
        try:
            lcd_cfg = getattr(self, 'lcd_display', {}) or {}
            has_slot = any(lcd_cfg.get(f'dps_slot_{i}', 'none' if i > 2 else ('dps' if i == 1 else 'total')) != 'none' for i in range(1, 5))
            show_summary = lcd_cfg.get('show_dps', True) and has_slot
            if not (
                show_summary
                and getattr(self, 'controller', None) is not None
                and self.controller.output_mode == 'normal'
                and self.controller.is_open
            ):
                return
            cmd = lcd_settings.combat_summary_udp_command(summary, lcd_cfg=lcd_cfg, combatlog=cl_stats)
            if cmd.get('lines') or cmd.get('text'):
                try:
                    import lcd_identity
                    zh_items = lcd_settings.format_combat_summary_zh_lines(summary, lcd_cfg=lcd_cfg, combatlog=cl_stats)
                    for bcmd in lcd_identity.combat_summary_bitmap_commands(zh_items):
                        self.controller.send_command(bcmd, source_node="LCD_CombatSummaryBmp")
                except Exception:
                    pass
                self.controller.send_command(cmd, source_node="LCD_CombatSummary")
                # 排程第 2 頁「技能名稱＋次數」（僅在未開始下一場戰鬥時切換）
                old_aid = getattr(self, '_skill_summary_after_id', None)
                if old_aid is not None:
                    try:
                        self.root.after_cancel(old_aid)
                    except Exception:
                        pass
                    self._skill_summary_after_id = None
                if lcd_cfg.get('show_skill_summary', True):
                    cls_id = getattr(self, 'selected_class', '') or ''
                    zh_skills = lcd_settings.format_skill_summary_zh_lines(
                        cl_stats, lcd_cfg=lcd_cfg, summary=summary, class_id=cls_id
                    )
                    if zh_skills:
                        seq = getattr(self.detector, 'dispatch_count', 0) if getattr(self, 'detector', None) else 0
                        delay_ms = max(2000, int(cmd.get('duration_ms', 6000)))
                        self._skill_summary_after_id = self.root.after(
                            delay_ms,
                            lambda c=cl_stats, lc=dict(lcd_cfg), sq=seq, sm=dict(summary), ci=cls_id: self._push_lcd_skill_summary_page(c, lc, sq, sm, ci),
                        )
        except Exception:
            pass

    def _push_lcd_skill_summary_page(
        self, cl_stats: dict | None, lcd_cfg: dict, expected_seq: int,
        summary: dict | None = None, class_id: str = '',
    ):
        """戰鬥結算第 2 頁：顯示前 4 招技能名稱＋命中／施放次數＋傷害。"""
        self._skill_summary_after_id = None
        try:
            if not (
                self.is_running
                and getattr(self, 'controller', None) is not None
                and self.controller.output_mode == 'normal'
                and self.controller.is_open
            ):
                return
            cur_seq = getattr(self.detector, 'dispatch_count', 0) if getattr(self, 'detector', None) else 0
            if cur_seq != expected_seq:
                return
            # 若第 1 頁當下 WoWCombatLog 尚未寫入磁碟，第 2 頁觸發時再向 recorder 補取一次
            if not (cl_stats and cl_stats.get('spells_done')):
                rec = getattr(self, 'combat_recorder', None)
                if rec is not None and getattr(rec, 'last_combatlog', None):
                    cl_stats = rec.last_combatlog
            import lcd_identity
            zh_skills = lcd_settings.format_skill_summary_zh_lines(
                cl_stats, lcd_cfg=lcd_cfg, summary=summary, class_id=class_id
            )
            if not zh_skills:
                return
            title_zh = '技能傷害' if lcd_cfg.get('skill_summary_mode') == 'dmg' else '技能統計'
            for bcmd in lcd_identity.combat_summary_bitmap_commands(zh_skills, title_zh=title_zh):
                self.controller.send_command(bcmd, source_node="LCD_SkillSummaryBmp")
            scmd = lcd_settings.skill_summary_udp_command(cl_stats, lcd_cfg=lcd_cfg, summary=summary, class_id=class_id)
            if scmd.get('lines'):
                self.controller.send_command(scmd, source_node="LCD_SkillSummary")
        except Exception:
            pass

    def detector_ui_tick(self):
        # Main thread only; bounded work and low-frequency rendering.
        self.detector_after_id = None
        worker=self.detector
        if worker is None:return
        self._poll_damage_strip()
        aoe_dirty=False
        for _ in range(32):
            try:record=worker.events.get_nowait()
            except queue.Empty:break
            event=record.pop('event')
            self.target_diag.emit(event, **record)
            if event=='AOE_MODE_CHANGED':
                aoe_dirty=True
                active_flag=bool(record.get('active'))
                reason=record.get('reason','')
                reason_txt={'auto_detect':'自動偵測：附近交戰敵人達門檻','auto_detect_exit':'自動偵測：附近敵人變少',
                            'ooc_auto_exit':'脫戰','hotkey':'熱鍵','ui_button':'按鈕'}.get(reason,reason)
                if str(reason).startswith('auto_detect') and getattr(self,'runtime_aoe_mode',{}).get('sound_enabled',True):
                    aoe_mode.play_mode_beep(active_flag)
                if active_flag:
                    self.log_msg(f"🔥 已切換至 AoE 群怪模式（觸發：{reason_txt}）")
                else:
                    if reason=='ooc_auto_exit' and getattr(self,'runtime_aoe_mode',{}).get('sound_enabled',True):
                        aoe_mode.play_mode_beep(False)
                    self.log_msg(f"🎯 已切回單目標模式（原因：{reason_txt}）")
            elif event=='AOE_TAB_BLOCKED':
                aoe_dirty=True
                self.log_msg("⚠️ AoE 自動換目標已攔截：請先啟用 Node_Combat 紅塊作為進戰判斷依據。")
            elif event=='AOE_TAB_DISPATCH':
                aoe_dirty=True
                self.log_msg(
                    f"🔄 AoE 自動換目標：送出鍵 [{record.get('key')}] "
                    f"({record.get('attempt')}/{record.get('max_attempts')}) -> {record.get('outcome')}"
                )
            elif event=='REFLEX_DISPATCH':
                self.log_msg(f"🛡️ 緊急反射插隊 ({record.get('kind')})：送出鍵 [{record.get('key')}] ({record.get('reason')}) -> {record.get('outcome')}")
            elif event=='DISPEL_DISPATCH':
                self.log_msg(f"✨ 目標增益優先驅散：送出鍵 [{record.get('key')}] -> {record.get('outcome')}")
            elif event=='HEARTBEAT_LOST':
                self.log_msg(f"⛔ 插件心跳停止，已暫停所有送鍵：{record.get('reason','')}")
            elif event in ('IDENTITY_MISMATCH','IDENTITY_OK','IDENTITY_UNKNOWN'):
                self._on_identity_event(event, record)
            elif event=='HEARTBEAT_OK':
                self.log_msg("💓 插件心跳正常，恢復送鍵" if record.get('recovered') else "💓 已偵測到插件心跳，開始送鍵")
            elif event=='DETECTOR_ERROR':
                self.log_msg(f"⛔ 監控發生錯誤已停止：{record.get('message', '未知錯誤')}")
                self.stop_loop('detector_error');return
        if aoe_dirty or self.is_running:
            self._refresh_aoe_ui()
        if self.is_running:self.detector_after_id=self.root.after(250,self.detector_ui_tick)

    def _heartbeat_guard_config(self, active_prof):
        """心跳色塊座標以插件設定為準（在 /eab 拖曳移動心跳後，/reload 即自動跟上）。"""
        cfg = getattr(self, 'runtime_heartbeat_guard', active_prof.get('heartbeat_guard'))
        try:
            import eab_sync
            pos = eab_sync.block_position(self.selected_class, 'heartbeat')
        except Exception:
            pos = None
        if not pos:
            return cfg
        merged = dict(cfg or {})
        if merged.get('x') != pos[0] or merged.get('y') != pos[1]:
            self.log_msg(f"💓 心跳色塊位置依插件設定：({pos[0]}, {pos[1]})")
        merged['x'], merged['y'] = pos
        return merged

    def _aoe_mode_config(self):
        """自動判別群怪開啟時，色塊位置／顏色以 /eab 存檔為準（第一頁判斷邏輯設為「附近敵人數」的色塊）。"""
        cfg = dict(getattr(self, 'runtime_aoe_mode', None) or aoe_mode.DEFAULT_AOE_MODE)
        if not (cfg.get('enabled') and cfg.get('auto_detect')):
            return cfg
        try:
            import eab_sync
            # 已設成「附近敵人數」的色塊優先；沒有的話用 Python 同步時指定的那格（插件套用配置後才會亮）
            blk = eab_sync.choose_enemy_count_block(self.selected_class)
        except Exception:
            blk = None
        if not blk:
            cfg['auto_x'] = -1
            self.log_msg('⚠️ 自動判別群怪：找不到可用的 /eab 色塊，本次只能手動切換。')
            return cfg
        cfg.update({'auto_x': blk['x'], 'auto_y': blk['y'], 'auto_r': blk['r'], 'auto_g': blk['g'], 'auto_b': blk['b']})
        n = blk.get('param') or cfg.get('auto_min_enemies') or 3
        if blk.get('configured'):
            self.log_msg(f"🔥 自動判別群怪：使用 /eab 色塊「{blk['block']}」({blk['x']}, {blk['y']})，附近交戰敵人 ≥{n} 隻自動切 AoE。")
        else:
            self.log_msg(f"🔥 自動判別群怪：使用 Python 指定的 /eab 色塊「{blk['block']}」({blk['x']}, {blk['y']})，"
                         f"附近交戰敵人 ≥{n} 隻自動切 AoE；還沒套用過的話，請在職業頁按「套用」並在遊戲確認一次。")
        if not cfg.get('skill_priority'):
            self.log_msg('⚠️ AoE 技能白名單是空的：切到群怪模式時會沿用單體順序。請在「AoE 與小隊補血」頁填白名單。')
        return cfg

    def _identity_guard_config(self, active_prof):
        """Profile 有 identity_guard 就用它；沒有時讀插件 /eab「身分／拾取」分頁存的座標。"""
        cfg = active_prof.get('identity_guard')
        if cfg is not None:
            return cfg
        try:
            import eab_sync
            return eab_sync.identity_strip_config() or None
        except Exception:
            return None

    def push_lcd_identity(self, mismatch_record=None):
        """把角色身分畫成中文點陣圖送到 ESP32 LCD（標題列、閒置身分畫面）。

        有遊戲身分色塊時用遊戲裡的名稱／英雄天賦；還沒讀到時用 Python 選的職業與 Profile 名稱。
        """
        ctrl = getattr(self, 'controller', None)
        if ctrl is None or not getattr(ctrl, 'is_open', False):
            return
        try:
            import identity_guard
            import lcd_identity
            import class_registry
            if mismatch_record is not None:
                cmds = lcd_identity.mismatch_commands(
                    identity_guard.describe(mismatch_record.get('identity')).split('／', 1)[-1],
                    identity_guard.describe_expected(self.selected_class, self.selected_spec))
            else:
                ident = getattr(self, 'last_game_identity', None)
                cls = self.selected_class
                try:
                    spec_zh = class_registry.spec_definition(cls, self.selected_spec).name
                except (KeyError, StopIteration):
                    spec_zh = ''
                class_zh = identity_guard.CLASS_NAME_ZH.get(cls, cls)
                if ident and ident.get('class') == cls:
                    name, hero = ident.get('name', ''), ident.get('hero', '')
                    if ident.get('starter_spec'):
                        spec_zh = '未選專精'
                else:
                    name, hero = str(getattr(self, 'active_profile_name', '') or ''), ''
                cmds = lcd_identity.identity_commands(name, class_zh, spec_zh, hero)
        except Exception as exc:  # 字型或 PIL 問題不能影響送鍵
            self.log_msg(f"LCD 中文身分畫面產生失敗：{exc}")
            return
        for cmd in cmds:
            ctrl.send_command(cmd, source_node='LCD_Identity')

    def _on_identity_event(self, event, record):
        """角色身分比對結果：不符時警告並同步 ESP32 LCD（送鍵已由偵測執行緒暫停）。"""
        import identity_guard
        ident = record.get('identity')
        if event == 'IDENTITY_MISMATCH':
            got = identity_guard.describe(ident)
            want = identity_guard.describe_expected(self.selected_class, self.selected_spec)
            what = '職業' if record.get('reason') == 'class' else '專精'
            msg = f"⛔ {what}不符，已暫停所有送鍵！遊戲裡：{got}；Python 選的：{want}。請切換 Python 職業／專精，或在遊戲裡換回正確角色。"
            self.log_msg(msg)
            self.identity_warning_var.set(msg)
            self.identity_warning_label.config(foreground='#f87171')
            self.push_esp32_combat_status(state='MISMATCH')
            self.push_lcd_identity(mismatch_record=record)
            try:
                self.root.bell()
            except tk.TclError:
                pass
        elif event == 'IDENTITY_OK':
            text = identity_guard.describe(ident)
            self.last_game_identity = dict(ident) if ident else None
            self.push_lcd_identity()
            if record.get('recovered'):
                self.log_msg(f"✅ 角色身分已一致（{text}），恢復送鍵。")
                self.push_esp32_combat_status()
            else:
                self.log_msg(f"🪪 遊戲角色：{text}（與 Python 設定一致）")
            self.identity_warning_var.set(f"🪪 遊戲角色：{text}（一致）")
            self.identity_warning_label.config(foreground='#34d399')
        else:
            msg = "🪪 沒讀到插件身分色塊，職業比對暫不生效（請更新插件到 v4.3 並 /reload）。"
            self.log_msg(msg)
            self.identity_warning_var.set(msg)
            self.identity_warning_label.config(foreground='#94a3b8')

    def start_guided_tour(self):
        """開啟互動式新手導覽與擬真魔獸示範畫面。"""
        import guided_tour
        existing = getattr(self, 'guided_tour', None)
        if existing is not None:
            try:
                if existing.card.winfo_exists():
                    existing.card.lift()
                    return
            except Exception:
                pass
        self.guided_tour = guided_tour.GuidedTourController(self)

    def vision_loop_tick(self):
        # Compatibility entry point; never runs detection on Tk.
        return

    def dispatch_loop_tick(self):
        # Dispatch is exclusively owned by DetectorWorker.
        return


class SingleInstanceLock:
    """Windows 單一實例 Mutex 鎖，防止同時開啟多個主控台視窗造成搶圖與卡頓。"""

    ERROR_ALREADY_EXISTS = 183

    def __init__(self, mutex_name='Local\\ESP32MacroDashboard_SingleInstance'):
        self.mutex_name = mutex_name
        self._handle = None

    def acquire(self) -> bool:
        """嘗試取得系統單例鎖；若已有其他實例正在執行則回傳 False。"""
        if self._handle is not None:
            return True
        if os.name != 'nt':
            return True
        kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)
        kernel32.CreateMutexW.argtypes = [wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR]
        kernel32.CreateMutexW.restype = wintypes.HANDLE
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.restype = wintypes.BOOL

        handle = kernel32.CreateMutexW(None, False, self.mutex_name)
        if not handle:
            raise OSError(f'無法建立單例鎖：{ctypes.get_last_error()}')
        if ctypes.get_last_error() == self.ERROR_ALREADY_EXISTS:
            kernel32.CloseHandle(handle)
            return False
        self._handle = handle
        return True

    def release(self):
        """釋放單例鎖（於關閉視窗或切換輸出模式交接時呼叫）。"""
        if self._handle is None:
            return
        if os.name == 'nt':
            try:
                kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)
                kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
                kernel32.CloseHandle.restype = wintypes.BOOL
                kernel32.CloseHandle(self._handle)
            except OSError:
                pass
        self._handle = None


def focus_existing_dashboard(title_prefix='WoW 硬體巨集戰術面板') -> bool:
    """尋找並喚醒已開啟的主控台視窗到最上層。"""
    if os.name != 'nt':
        return False
    user32 = ctypes.windll.user32
    found = []
    enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def callback(hwnd, _lparam):
        length = user32.GetWindowTextLengthW(hwnd)
        if length <= 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        if buf.value.startswith(title_prefix):
            found.append(hwnd)
            return False
        return True

    user32.EnumWindows(enum_proc(callback), 0)
    if not found:
        return False
    hwnd = found[0]
    user32.ShowWindow(hwnd, 9)  # SW_RESTORE：若最小化則還原
    user32.SetForegroundWindow(hwnd)
    return True


_SINGLE_INSTANCE_LOCK = SingleInstanceLock()


# --- 程式進入點 ---
if __name__ == "__main__":
    # 建立主視窗
    root = tk.Tk()

    # 強制單一實例執行：若已有主控台開啟中，喚醒原視窗並提示後退出
    if not _SINGLE_INSTANCE_LOCK.acquire():
        root.withdraw()
        focus_existing_dashboard()
        messagebox.showinfo('已在執行中', 'ESP32 控制器控制台已經在執行中，已為您切回視窗。', parent=root)
        root.destroy()
        raise SystemExit(0)
    
    # 確保關閉視窗時，會安全斷開硬體連線
    from output_mode_session import startup_mode
    app = MacroDashboard(root,output_mode=startup_mode())
    
    # 攔截視窗右上角的「X」關閉按鈕，停止 UDP 工作執行緒
    def on_closing():
        if not app.profile_guard():
            return
        if app.wa_simulator:
            app.wa_simulator.close()
        if app.mini_hud:
            app.mini_hud.close()
        if getattr(app, "guided_tour", None) is not None:
            app.guided_tour.close()
        app._stop_aoe_hotkey()
        app._stop_monitor_hotkeys()
        if app.aoe_overlay:
            app.aoe_overlay.close()
        app.calibration_hotkeys.stop()
        calibration_ui.cancel_all(app)
        app.stop_fishing()
        if getattr(app, "uac_fishing_panel", None) is not None:
            app.uac_fishing_panel.close()
        app.capture_generation += 1
        app.stop_tracking()
        app.disconnect_hw()
        deadline = time.monotonic() + 0.3
        def finish_close():
            worker = app.controller._thread
            aoe_hk = getattr(app, 'aoe_hotkey_listener', None)
            if ((worker is not None and worker.is_alive()) or app.hotkey_capture.alive or calibration_ui.busy(app) or app.calibration_hotkeys.alive or (aoe_hk is not None and aoe_hk.alive)):
                root.after(10, finish_close)
                return
            app.vision.close()
            app.controller.mark_trace.close()
            app.restore_output()
            _SINGLE_INSTANCE_LOCK.release()
            root.destroy()
        finish_close()

    root.protocol("WM_DELETE_WINDOW", on_closing)
    app.request_close = on_closing
    
    # 啟動圖形化介面
    root.mainloop()
