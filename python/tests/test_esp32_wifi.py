import json
import socket
import threading
import unittest

import esp32_wifi


class FakeEsp32:
    """本機假 ESP32：回覆 discover／wifi_set。"""

    def __init__(self):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.sock.settimeout(0.2)
        self.port = self.sock.getsockname()[1]
        self.received = []
        self.running = True
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self):
        while self.running:
            try:
                data, addr = self.sock.recvfrom(2048)
            except socket.timeout:
                continue
            except OSError:
                return
            msg = json.loads(data.decode("utf-8"))
            self.received.append(msg)
            if msg.get("action") == "discover":
                reply = {"status": "ok", "action": "discover", "device": "esp32-wow", "ip": "127.0.0.1",
                         "mac": "AA:BB:CC:DD:EE:FF", "ssid": "Home", "wifi_state": "connected", "rssi": -50}
            elif msg.get("action") == "wifi_set":
                reply = {"status": "ok", "action": "wifi_set", "ssid": msg.get("ssid"), "restarting": True}
            else:
                reply = {"status": "error", "msg": "unknown_action"}
            self.sock.sendto(json.dumps(reply).encode(), addr)

    def close(self):
        self.running = False
        self.thread.join(1)
        self.sock.close()


class Esp32WifiTest(unittest.TestCase):
    def test_validate(self):
        self.assertIsNone(esp32_wifi.validate_credentials("Home", "12345678"))
        self.assertIsNone(esp32_wifi.validate_credentials("Open", ""))
        self.assertIn("名稱", esp32_wifi.validate_credentials("  ", "12345678"))
        self.assertIn("8", esp32_wifi.validate_credentials("Home", "1234"))
        self.assertIsNotNone(esp32_wifi.validate_credentials("x" * 33, "12345678"))
        self.assertIsNotNone(esp32_wifi.validate_credentials("Home", "p" * 65))

    def test_parse_interfaces(self):
        text = ("    Name                   : Wi-Fi\n"
                "    SSID                   : HomeWiFi_24G\n"
                "    AP BSSID               : 64:64:4a:a4:66:0c\n"
                "    Band                   : 5 GHz\n")
        self.assertEqual(esp32_wifi.parse_interfaces_ssid(text), "HomeWiFi_24G")
        self.assertEqual(esp32_wifi.parse_interfaces_band(text), "5 GHz")
        self.assertEqual(esp32_wifi.parse_interfaces_ssid("    BSSID : aa\n"), "")

    def test_parse_profile_key(self):
        self.assertEqual(esp32_wifi.parse_profile_key("    Key Content            : abc 123\n"), "abc 123")
        self.assertEqual(esp32_wifi.parse_profile_key("    金鑰內容               : pw\n"), "pw")
        self.assertEqual(esp32_wifi.parse_profile_key("    Security key : Present\n"), "")

    def test_broadcast_targets(self):
        t = esp32_wifi.broadcast_targets(["192.168.1.208", "10.0.0.5"])
        self.assertEqual(t[0], "255.255.255.255")
        self.assertIn("192.168.1.255", t)
        self.assertIn("10.0.0.255", t)

    def test_parse_discover_reply_filters_other_devices(self):
        self.assertIsNone(esp32_wifi.parse_discover_reply(b'{"status":"ok"}', ("1.2.3.4", 8888)))
        self.assertIsNone(esp32_wifi.parse_discover_reply(b"garbage", ("1.2.3.4", 8888)))
        dev = esp32_wifi.parse_discover_reply(b'{"device":"esp32-wow","ip":""}', ("1.2.3.4", 8888))
        self.assertEqual(dev["ip"], "1.2.3.4")

    def test_discover_and_wifi_set_with_fake_device(self):
        fake = FakeEsp32()
        try:
            devs = esp32_wifi.discover(timeout=0.8, port=fake.port, extra_hosts=["127.0.0.1"])
            self.assertEqual(len(devs), 1)  # 多輪送出仍以 MAC 去重
            self.assertEqual(devs[0]["mac"], "AA:BB:CC:DD:EE:FF")

            reply = esp32_wifi.send_wifi_set("127.0.0.1", "新家 WiFi", "12345678", port=fake.port)
            self.assertEqual(reply["status"], "ok")
            sent = [m for m in fake.received if m.get("action") == "wifi_set"][-1]
            self.assertEqual(sent["ssid"], "新家 WiFi")
            self.assertEqual(sent["password"], "12345678")
        finally:
            fake.close()

    def test_wifi_set_rejects_bad_input_without_sending(self):
        reply = esp32_wifi.send_wifi_set("127.0.0.1", "Home", "123", port=9)
        self.assertEqual(reply["status"], "error")

    def test_wifi_set_timeout(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
        try:
            reply = esp32_wifi.send_wifi_set("127.0.0.1", "Home", "12345678", port=port, timeout=0.5)
            self.assertEqual(reply["status"], "timeout")
        finally:
            s.close()

    def test_state_text(self):
        self.assertEqual(esp32_wifi.state_text("auth_fail"), "密碼錯誤")
        self.assertEqual(esp32_wifi.state_text("weird"), "weird")


if __name__ == "__main__":
    unittest.main()
