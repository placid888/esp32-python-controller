"""ESP32 Wi-Fi 設定與自動尋找。

- discover()：對區網廣播 {"action":"discover"}，收集 ESP32 回覆（IP、MAC、Wi-Fi 狀態）。
- send_wifi_set()：把新的 Wi-Fi 名稱／密碼送給 ESP32，ESP32 存進自己的記憶體後重新開機。
- current_wifi_ssid() / saved_wifi_password()：讀這台 Windows 電腦目前的 Wi-Fi，方便帶入。

密碼只會送到 ESP32，本程式不寫入任何設定檔。
"""
from __future__ import annotations

import ipaddress
import json
import re
import socket
import subprocess
import sys
import time

DEFAULT_PORT = 8888
SETUP_AP_IP = "192.168.4.1"

STATE_TEXT = {
    "connected": "已連線",
    "connecting": "連線中",
    "no_config": "尚未設定 Wi-Fi",
    "no_ap": "找不到 Wi-Fi（名稱錯誤或沒開 2.4GHz）",
    "auth_fail": "密碼錯誤",
    "failed": "連線失敗",
}


def state_text(state: str) -> str:
    return STATE_TEXT.get(str(state or ""), str(state or "未知"))


def validate_credentials(ssid: str, password: str) -> str | None:
    """回傳錯誤訊息；沒問題回傳 None。規則與韌體相同。"""
    ssid = ssid or ""
    password = password or ""
    if not ssid.strip():
        return "請輸入 Wi-Fi 名稱"
    if len(ssid.encode("utf-8")) > 32:
        return "Wi-Fi 名稱太長（最多 32 位元組）"
    pl = len(password.encode("utf-8"))
    if 0 < pl < 8:
        return "密碼至少要 8 個字元（沒有密碼請留空）"
    if pl > 64:
        return "密碼太長（最多 64 個字元）"
    return None


# ------------------------------------------------------------------ Windows Wi-Fi 資訊
def _run_netsh(args: list[str]) -> str:
    if sys.platform != "win32":
        return ""
    try:
        raw = subprocess.run(
            ["netsh", "wlan", *args],
            capture_output=True,
            timeout=6,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return ""
    for enc in ("utf-8", "cp950", "mbcs"):
        try:
            return raw.decode(enc)
        except (UnicodeDecodeError, LookupError):
            continue
    return raw.decode("utf-8", "replace")


def parse_interfaces_ssid(text: str) -> str:
    """從 `netsh wlan show interfaces` 取出目前連線的 SSID（排除 BSSID 行）。"""
    for line in (text or "").splitlines():
        m = re.match(r"^\s*SSID\s*:\s*(.+?)\s*$", line)
        if m:
            return m.group(1)
    return ""


def parse_interfaces_band(text: str) -> str:
    for line in (text or "").splitlines():
        m = re.match(r"^\s*(Band|頻帶)\s*:\s*(.+?)\s*$", line)
        if m:
            return m.group(2)
    return ""


def parse_profile_key(text: str) -> str:
    """從 `netsh wlan show profile name=X key=clear` 取出密碼（英文／中文介面皆可）。"""
    for line in (text or "").splitlines():
        m = re.match(r"^\s*(Key Content|金鑰內容|關鍵內容)\s*:\s*(.*?)\s*$", line)
        if m:
            return m.group(2)
    return ""


def current_wifi_ssid() -> str:
    return parse_interfaces_ssid(_run_netsh(["show", "interfaces"]))


def current_wifi_band() -> str:
    return parse_interfaces_band(_run_netsh(["show", "interfaces"]))


def saved_wifi_password(ssid: str) -> str:
    if not ssid:
        return ""
    return parse_profile_key(_run_netsh(["show", "profile", f"name={ssid}", "key=clear"]))


# ------------------------------------------------------------------ UDP
def local_ipv4_addresses() -> list[str]:
    ips: set[str] = set()
    try:
        for info in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET):
            ips.add(info[4][0])
    except OSError:
        pass
    try:  # 預設路由那張網卡
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.connect(("192.0.2.1", 9))
        ips.add(s.getsockname()[0])
        s.close()
    except OSError:
        pass
    return sorted(ip for ip in ips if not ip.startswith("127."))


def broadcast_targets(local_ips: list[str]) -> list[str]:
    targets = ["255.255.255.255"]
    for ip in local_ips:
        try:
            net = ipaddress.ip_network(f"{ip}/24", strict=False)
        except ValueError:
            continue
        b = str(net.broadcast_address)
        if b not in targets:
            targets.append(b)
    return targets


def parse_discover_reply(data: bytes, addr: tuple[str, int]) -> dict | None:
    try:
        obj = json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        return None
    if not isinstance(obj, dict) or obj.get("device") != "esp32-wow":
        return None
    obj = dict(obj)
    obj["reply_from"] = addr[0]
    if not obj.get("ip"):
        obj["ip"] = addr[0]
    return obj


def discover(timeout: float = 1.5, port: int = DEFAULT_PORT, extra_hosts: list[str] | None = None) -> list[dict]:
    """廣播尋找 ESP32。回傳去重後的裝置清單（以 MAC 為準）。"""
    payload = b'{"action":"discover"}'
    found: dict[str, dict] = {}
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        sock.bind(("", 0))
        sock.settimeout(0.2)
        targets = broadcast_targets(local_ipv4_addresses()) + [h for h in (extra_hosts or []) if h]
        end = time.monotonic() + max(0.3, timeout)
        next_send = 0.0
        while time.monotonic() < end:
            now = time.monotonic()
            if now >= next_send:  # 送三輪，避免單一封包遺失
                for t in targets:
                    try:
                        sock.sendto(payload, (t, int(port)))
                    except OSError:
                        pass
                next_send = now + max(0.3, timeout / 3)
            try:
                data, addr = sock.recvfrom(2048)
            except socket.timeout:
                continue
            except OSError:
                break
            dev = parse_discover_reply(data, addr)
            if dev:
                found[dev.get("mac") or dev["ip"]] = dev
    finally:
        sock.close()
    return sorted(found.values(), key=lambda d: d.get("ip", ""))


def send_wifi_set(host: str, ssid: str, password: str, port: int = DEFAULT_PORT, timeout: float = 2.5) -> dict:
    """送出 wifi_set，回傳 ESP32 的回覆；逾時回傳 {"status":"timeout"}。"""
    err = validate_credentials(ssid, password)
    if err:
        return {"status": "error", "msg": err}
    payload = json.dumps({"action": "wifi_set", "ssid": ssid, "password": password},
                         ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        sock.settimeout(0.4)
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            try:
                sock.sendto(payload, (host, int(port)))
            except OSError as exc:
                return {"status": "error", "msg": str(exc)}
            try:
                data, _ = sock.recvfrom(2048)
            except socket.timeout:
                continue
            except OSError as exc:
                return {"status": "error", "msg": str(exc)}
            try:
                reply = json.loads(data.decode("utf-8"))
            except (UnicodeDecodeError, ValueError):
                continue
            if isinstance(reply, dict) and reply.get("action") == "wifi_set":
                return reply
        return {"status": "timeout"}
    finally:
        sock.close()
