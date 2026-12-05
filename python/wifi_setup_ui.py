"""「📶 ESP32 Wi-Fi 設定」視窗：尋找 ESP32、套用 IP、設定 ESP32 要連的 Wi-Fi。

網路動作都在背景執行緒，結果用 root.after 交回 Tk 執行緒更新畫面。
"""
from __future__ import annotations

import threading
import tkinter as tk
from tkinter import ttk

import esp32_wifi

BG = "#0d1117"
CARD = "#161b26"
FG = "#e5e7eb"
MUTED = "#94a3b8"
OK = "#34d399"
WARN = "#f59e0b"
BAD = "#f87171"
FONT = ("Microsoft JhengHei UI", 10)
FONT_B = ("Microsoft JhengHei UI", 10, "bold")
FONT_T = ("Microsoft JhengHei UI", 13, "bold")


class WifiSetupWindow:
    def __init__(self, app):
        self.app = app
        self.devices: list[dict] = []
        self.window = tk.Toplevel(app.root)
        self.window.title("📶 ESP32 Wi-Fi 設定")
        self.window.geometry("980x560")
        self.window.configure(bg=BG)
        try:
            from dashboard_layout import enable_dark_titlebar
            enable_dark_titlebar(self.window)
        except Exception:
            pass
        self._build()
        self._fit_to_content()
        self.find_devices()

    # ------------------------------------------------------------------ UI
    def _card(self, parent, title):
        box = tk.Frame(parent, bg=CARD, padx=14, pady=12, highlightthickness=1, highlightbackground="#263044")
        box.pack(fill="x", pady=(0, 10))
        tk.Label(box, text=title, bg=CARD, fg=FG, font=FONT_T, anchor="w").pack(fill="x")
        return box

    def _build(self):
        outer = tk.Frame(self.window, bg=BG, padx=14, pady=12)
        outer.pack(fill="both", expand=True)
        root = tk.Frame(outer, bg=BG)
        root.pack(side="left", fill="both", expand=True)
        side = tk.Frame(outer, bg=BG, width=320)
        side.pack(side="left", fill="y", padx=(12, 0))
        side.pack_propagate(False)

        # 1. 尋找 ESP32
        c1 = self._card(root, "① 尋找 ESP32")
        row = tk.Frame(c1, bg=CARD)
        row.pack(fill="x")
        self.btn_find = ttk.Button(row, text="🔍 重新尋找", command=self.find_devices)
        self.btn_find.pack(side="left")
        self.btn_apply_ip = ttk.Button(row, text="套用選取的 IP", command=self.apply_selected_ip, state="disabled")
        self.btn_apply_ip.pack(side="left", padx=8)
        self.find_status = tk.Label(c1, text="", bg=CARD, fg=MUTED, font=FONT, anchor="w", justify="left", wraplength=560)
        self.find_status.pack(fill="x", pady=(8, 4))
        self.dev_list = tk.Listbox(c1, height=2, bg="#0f1420", fg=FG, font=("Consolas", 10),
                                   selectbackground="#2f7cf6", activestyle="none", highlightthickness=0, borderwidth=0)
        self.dev_list.pack(fill="x")
        self.dev_list.bind("<<ListboxSelect>>", lambda _e: self._on_select())

        # 2. 設定 Wi-Fi
        c2 = self._card(root, "② 設定 ESP32 要連的 Wi-Fi")
        tk.Label(c2, text="ESP32 只能連 2.4GHz。小米等雙頻路由器 2.4G／5G 同名同密碼時，直接用電腦目前的 Wi-Fi 即可。",
                 bg=CARD, fg=MUTED, font=FONT, anchor="w", justify="left", wraplength=560).pack(fill="x", pady=(2, 8))
        form = tk.Frame(c2, bg=CARD)
        form.pack(fill="x")
        form.grid_columnconfigure(1, weight=1)
        tk.Label(form, text="Wi-Fi 名稱", bg=CARD, fg=FG, font=FONT).grid(row=0, column=0, sticky="w", pady=4)
        self.ssid_var = tk.StringVar(value=esp32_wifi.current_wifi_ssid())
        ttk.Entry(form, textvariable=self.ssid_var).grid(row=0, column=1, sticky="ew", padx=8, pady=4)
        ttk.Button(form, text="用電腦目前的", command=self.fill_current_ssid).grid(row=0, column=2, sticky="ew", pady=4)
        tk.Label(form, text="Wi-Fi 密碼", bg=CARD, fg=FG, font=FONT).grid(row=1, column=0, sticky="w", pady=4)
        self.pass_var = tk.StringVar()
        self.pass_entry = ttk.Entry(form, textvariable=self.pass_var, show="•")
        self.pass_entry.grid(row=1, column=1, sticky="ew", padx=8, pady=4)
        ttk.Button(form, text="從這台電腦帶入", command=self.fill_saved_password).grid(row=1, column=2, sticky="ew", pady=4)
        self.show_pass = tk.BooleanVar(value=False)
        ttk.Checkbutton(form, text="顯示密碼", variable=self.show_pass,
                        command=lambda: self.pass_entry.config(show="" if self.show_pass.get() else "•")
                        ).grid(row=2, column=1, sticky="w", padx=8)

        tk.Label(form, text="送到", bg=CARD, fg=FG, font=FONT).grid(row=3, column=0, sticky="w", pady=(10, 4))
        self.target_var = tk.StringVar(value=(self.app.target_ip_var.get().strip() or esp32_wifi.SETUP_AP_IP))
        ttk.Entry(form, textvariable=self.target_var).grid(row=3, column=1, sticky="ew", padx=8, pady=(10, 4))
        tk.Label(form, text="（找到的 ESP32 會自動帶入）", bg=CARD, fg=MUTED, font=FONT).grid(row=3, column=2, sticky="w", pady=(10, 4))

        self.btn_send = ttk.Button(c2, text="📤 送出到 ESP32", command=self.send_wifi)
        self.btn_send.pack(anchor="e", pady=(10, 0))
        self.send_status = tk.Label(c2, text="", bg=CARD, fg=MUTED, font=FONT, anchor="w", justify="left", wraplength=560)
        self.send_status.pack(fill="x", pady=(8, 0))

        # 3. 說明
        c3 = self._card(side, "③ 找不到 ESP32？用手機設定")
        tk.Label(
            c3,
            text=("ESP32 開機 30 秒連不上 Wi-Fi，螢幕會變成黃色「WIFI SETUP」畫面，並開一個 Wi-Fi 熱點：\n"
                  "1. 手機連上螢幕顯示的熱點（ESP32-WOW-xxxx），密碼是螢幕上 PW: 後面的數字。\n"
                  "2. 手機會自動跳出設定頁；沒跳出就用瀏覽器開 192.168.4.1。\n"
                  "3. 點選你的 Wi-Fi、輸入密碼、按「儲存並重新連線」。\n"
                  "4. 手機切回原本 Wi-Fi，回到這裡按「🔍 重新尋找」。"),
            bg=CARD, fg=MUTED, font=FONT, anchor="w", justify="left", wraplength=280,
        ).pack(fill="x", pady=(4, 0))

    def _fit_to_content(self):
        """依實際字型大小調整視窗，避免主控台字型較大時下半部被切掉。"""
        try:
            self.window.update_idletasks()
            w = self.window.winfo_reqwidth() + 8
            h = self.window.winfo_reqheight() + 8
            sw = self.window.winfo_screenwidth()
            sh = self.window.winfo_screenheight()
            w, h = min(w, sw - 40), min(h, sh - 80)
            self.window.minsize(min(w, 900), min(h, 480))
            self.window.geometry(f"{w}x{h}+{max(0, (sw - w) // 2)}+{max(0, (sh - h) // 2 - 20)}")
        except tk.TclError:
            pass

    # ------------------------------------------------------------------ 動作
    def _alive(self) -> bool:
        try:
            return bool(self.window.winfo_exists())
        except tk.TclError:
            return False

    def _later(self, fn, *args):
        try:
            self.app.root.after(0, lambda: self._alive() and fn(*args))
        except (tk.TclError, RuntimeError):
            pass

    def _port(self) -> int:
        try:
            return int(self.app.target_port_var.get())
        except (ValueError, AttributeError, tk.TclError):
            return esp32_wifi.DEFAULT_PORT

    def fill_current_ssid(self):
        ssid = esp32_wifi.current_wifi_ssid()
        if ssid:
            self.ssid_var.set(ssid)
        else:
            self.send_status.config(text="讀不到電腦目前的 Wi-Fi（可能用有線網路），請手動輸入。", fg=WARN)

    def fill_saved_password(self):
        ssid = self.ssid_var.get().strip()
        pw = esp32_wifi.saved_wifi_password(ssid)
        if pw:
            self.pass_var.set(pw)
            self.send_status.config(text=f"已帶入這台電腦記住的「{ssid}」密碼。", fg=OK)
        else:
            self.send_status.config(text=f"這台電腦沒有記住「{ssid}」的密碼，請手動輸入。", fg=WARN)

    def find_devices(self):
        self.btn_find.config(state="disabled")
        self.find_status.config(text="尋找中…（約 2 秒）", fg=MUTED)
        extra = [self.app.target_ip_var.get().strip(), esp32_wifi.SETUP_AP_IP]
        port = self._port()

        def work():
            try:
                devs = esp32_wifi.discover(timeout=2.0, port=port, extra_hosts=extra)
            except OSError as exc:
                devs, err = [], str(exc)
            else:
                err = ""
            self._later(self._show_devices, devs, err)

        threading.Thread(target=work, daemon=True).start()

    def _show_devices(self, devs: list[dict], err: str):
        self.btn_find.config(state="normal")
        self.devices = devs
        self.dev_list.delete(0, "end")
        for d in devs:
            rssi = d.get("rssi") or 0
            sig = f"  訊號 {rssi} dBm" if rssi else ""
            ap = "  ⚠️設定熱點開啟中" if d.get("setup_ap") else ""
            self.dev_list.insert("end", f"{d.get('ip')}   {esp32_wifi.state_text(d.get('wifi_state'))}  {d.get('ssid', '')}{sig}{ap}")
        if err:
            self.find_status.config(text=f"尋找失敗：{err}", fg=BAD)
        elif not devs:
            self.find_status.config(
                text="沒找到 ESP32。請確認 ESP32 已開機（拔插 USB 後等 20 秒）；如果螢幕是黃色 WIFI SETUP，請照下方 ③ 用手機設定。",
                fg=WARN)
        else:
            current = self.app.target_ip_var.get().strip()
            ips = [d.get("ip") for d in devs]
            if current in ips:
                self.find_status.config(text=f"找到 {len(devs)} 台，主控台目前的 IP {current} 正確。", fg=OK)
            else:
                self.find_status.config(text=f"找到 {len(devs)} 台。主控台目前的 IP（{current or '空白'}）不對，請選取後按「套用選取的 IP」。", fg=WARN)
            self.dev_list.selection_set(0)
            self._on_select()

    def _on_select(self):
        sel = self.dev_list.curselection()
        if not sel or sel[0] >= len(self.devices):
            self.btn_apply_ip.config(state="disabled")
            return
        self.btn_apply_ip.config(state="normal")
        self.target_var.set(self.devices[sel[0]].get("ip", ""))

    def apply_selected_ip(self):
        sel = self.dev_list.curselection()
        if not sel:
            return
        ip = self.devices[sel[0]].get("ip", "")
        if not ip:
            return
        apply = getattr(self.app, "apply_discovered_ip", None)
        if apply:
            msg = apply(ip)
        else:
            self.app.target_ip_var.set(ip)
            msg = f"已套用 IP {ip}"
        self.find_status.config(text=msg, fg=OK)

    def send_wifi(self):
        ssid = self.ssid_var.get().strip()
        pw = self.pass_var.get()
        host = self.target_var.get().strip()
        err = esp32_wifi.validate_credentials(ssid, pw)
        if err:
            self.send_status.config(text=f"⚠️ {err}", fg=BAD)
            return
        if not host:
            self.send_status.config(text="⚠️ 請先找到 ESP32，或在「送到」填入 ESP32 的 IP。", fg=BAD)
            return
        self.btn_send.config(state="disabled")
        self.send_status.config(text=f"送出中 → {host} …", fg=MUTED)
        port = self._port()

        def work():
            reply = esp32_wifi.send_wifi_set(host, ssid, pw, port=port)
            self._later(self._after_send, reply, ssid)

        threading.Thread(target=work, daemon=True).start()

    def _after_send(self, reply: dict, ssid: str):
        status = reply.get("status")
        if status == "ok":
            self.send_status.config(text=f"✅ ESP32 已收到並儲存，正在重新開機連線到「{ssid}」。約 20 秒後自動重新尋找…", fg=OK)
            self.app.root.after(20000, lambda: self._alive() and self._refind_after_send())
            return
        self.btn_send.config(state="normal")
        if status == "timeout":
            self.send_status.config(text="⚠️ ESP32 沒有回應。請先按「🔍 重新尋找」確認 IP；找不到就照 ③ 用手機設定。", fg=BAD)
        else:
            self.send_status.config(text=f"⚠️ ESP32 拒絕：{reply.get('msg', status)}", fg=BAD)

    def _refind_after_send(self):
        self.btn_send.config(state="normal")
        self.find_devices()


def open_window(app):
    existing = getattr(app, "wifi_setup_window", None)
    if existing is not None and existing._alive():
        existing.window.lift()
        return existing
    app.wifi_setup_window = WifiSetupWindow(app)
    return app.wifi_setup_window
