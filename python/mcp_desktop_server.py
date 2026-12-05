"""Local Streamable HTTP MCP Server for Windows Desktop Screen Capture & Auto-Fishing.

Run this server on your normal Windows interactive desktop (WinSta0\\Default), e.g.:
    python -B mcp_desktop_server.py

Antigravity connects via ~/.gemini/config/mcp_config.json:
    {
      "mcpServers": {
        "windows-desktop": {
          "url": "http://127.0.0.1:8765/mcp"
        }
      }
    }
"""
import argparse
import base64
import ctypes
import io
import json
import os
import subprocess
import sys
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import mss
from PIL import Image


BASE_DIR = Path(__file__).resolve().parent
DEBUG_DIR = BASE_DIR / "fishing_debug"
AUTO_FISHING_PY = BASE_DIR / "auto_fishing.py"

SERVER_INFO = {"name": "windows-desktop-mcp", "version": "1.0.0"}
SUPPORTED_PROTOCOL_VERSIONS = {"2025-06-18", "2025-03-26", "2024-11-05"}

_FISHING_LOCK = threading.Lock()
_FISHING_PROC = None
_FISHING_META = {}


class POINT(ctypes.Structure):
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


def get_desktop_info():
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    u = ctypes.WinDLL("user32", use_last_error=True)

    desk_name = ""
    hdesk = u.GetThreadDesktop(k.GetCurrentThreadId())
    if hdesk:
        buf = ctypes.create_unicode_buffer(256)
        needed = ctypes.c_ulong()
        if u.GetUserObjectInformationW(hdesk, 2, buf, 512, ctypes.byref(needed)):
            desk_name = buf.value

    hwnd = u.GetForegroundWindow()
    title_buf = ctypes.create_unicode_buffer(256)
    if hwnd:
        u.GetWindowTextW(hwnd, title_buf, 256)

    pt = POINT()
    cursor = None
    if u.GetCursorPos(ctypes.byref(pt)):
        cursor = [int(pt.x), int(pt.y)]

    with mss.MSS() as sct:
        monitors = [
            {
                "index": idx,
                "left": m["left"],
                "top": m["top"],
                "width": m["width"],
                "height": m["height"],
            }
            for idx, m in enumerate(sct.monitors)
        ]

    return {
        "desktop": desk_name,
        "is_interactive_default": desk_name.lower() == "default",
        "foreground_window": title_buf.value,
        "cursor": cursor,
        "monitors": monitors,
    }


def tool_desktop_info(_args):
    info = get_desktop_info()
    return {"content": [{"type": "text", "text": json.dumps(info, ensure_ascii=False, indent=2)}]}


def tool_capture_screen(args):
    monitor_idx = int(args.get("monitor", 1))
    max_width = int(args.get("max_width", 1280))
    include_image = bool(args.get("include_image", True))
    save_path_arg = args.get("save_path", "")

    with mss.MSS() as sct:
        if monitor_idx < 0 or monitor_idx >= len(sct.monitors):
            raise ValueError(f"monitor 索引超出範圍（有效範圍 0..{len(sct.monitors) - 1}）")
        mon = sct.monitors[monitor_idx]

        if all(k in args and args[k] is not None for k in ("left", "top", "width", "height")):
            region = {
                "left": int(args["left"]),
                "top": int(args["top"]),
                "width": int(args["width"]),
                "height": int(args["height"]),
            }
        else:
            region = {
                "left": mon["left"],
                "top": mon["top"],
                "width": mon["width"],
                "height": mon["height"],
            }

        raw = sct.grab(region)
        img = Image.frombytes("RGB", raw.size, raw.bgra, "raw", "BGRX")

    DEBUG_DIR.mkdir(parents=True, exist_ok=True)
    if save_path_arg:
        out_path = Path(save_path_arg)
        if not out_path.is_absolute():
            out_path = DEBUG_DIR / out_path
    else:
        out_path = DEBUG_DIR / "mcp_capture.png"
    out_path.parent.mkdir(parents=True, exist_ok=True)
    img.save(out_path)

    meta = {
        "saved_path": str(out_path),
        "region": region,
        "size": [img.width, img.height],
        "timestamp": time.strftime("%Y-%m-%d %H:%M:%S"),
    }
    content = [{"type": "text", "text": json.dumps(meta, ensure_ascii=False)}]

    if include_image:
        preview = img
        if max_width > 0 and preview.width > max_width:
            ratio = max_width / float(preview.width)
            preview = preview.resize((max_width, max(1, int(preview.height * ratio))), Image.LANCZOS)
        buf = io.BytesIO()
        preview.save(buf, format="JPEG", quality=82)
        b64 = base64.b64encode(buf.getvalue()).decode("ascii")
        content.append({"type": "image", "data": b64, "mimeType": "image/jpeg"})

    return {"content": content}


def tool_run_auto_fishing(args):
    global _FISHING_PROC, _FISHING_META
    if not AUTO_FISHING_PY.exists():
        raise FileNotFoundError(f"找不到 {AUTO_FISHING_PY}")

    # 未指定時留空，由 auto_fishing.py 讀取 config.json 的 ESP32 IP
    host = str(args.get("host", "")).strip()
    port = int(args.get("port", 8888))
    cast_key = str(args.get("cast_key", "9")).strip()
    cast_pos = str(args.get("cast_pos", "")).strip()
    interact_key = str(args.get("interact_key", "")).strip()
    raw_mc = int(args.get("max_casts", 3))
    max_casts = 0 if raw_mc <= 0 else min(9999, raw_mc)
    wait_start = max(0.0, min(30.0, float(args.get("wait_start", 4.0))))
    sensitivity = max(1.0, min(10.0, float(args.get("sensitivity", 2.8))))
    live = bool(args.get("live", False))

    if not cast_key and not cast_pos:
        raise ValueError("請指定 cast_key（例如 '9'）或 cast_pos（例如 '1280,960'）。")

    cmd = [
        sys.executable,
        "-B",
        str(AUTO_FISHING_PY),
        "--port",
        str(port),
        "--max-casts",
        str(max_casts),
        "--wait-start",
        str(wait_start),
        "--sensitivity",
        str(sensitivity),
    ]
    if host:
        cmd += ["--host", host]
    if cast_key:
        cmd += ["--cast-key", cast_key]
    if cast_pos:
        cmd += ["--cast-pos", cast_pos]
    if interact_key:
        cmd += ["--interact-key", interact_key]
    if live:
        cmd.append("--live")

    DEBUG_DIR.mkdir(parents=True, exist_ok=True)
    log_path = DEBUG_DIR / "mcp_last_run.log"

    with _FISHING_LOCK:
        if _FISHING_PROC is not None and _FISHING_PROC.poll() is None:
            return {
                "content": [
                    {
                        "type": "text",
                        "text": json.dumps(
                            {
                                "status": "already_running",
                                "pid": _FISHING_PROC.pid,
                                "meta": _FISHING_META,
                            },
                            ensure_ascii=False,
                        ),
                    }
                ]
            }

        log_fh = log_path.open("w", encoding="utf-8")
        proc = subprocess.Popen(
            cmd,
            cwd=str(BASE_DIR),
            stdout=log_fh,
            stderr=subprocess.STDOUT,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        _FISHING_PROC = proc
        _FISHING_META = {
            "pid": proc.pid,
            "started_at": time.strftime("%Y-%m-%d %H:%M:%S"),
            "live": live,
            "host": host or "(config.json)",
            "port": port,
            "cast_key": cast_key or None,
            "cast_pos": cast_pos or None,
            "interact_key": interact_key or None,
            "max_casts": max_casts,
            "wait_start": wait_start,
            "sensitivity": sensitivity,
            "log_path": str(log_path),
        }

    return {
        "content": [
            {
                "type": "text",
                "text": json.dumps({"status": "started", **_FISHING_META}, ensure_ascii=False, indent=2),
            }
        ]
    }


def tool_fishing_status(args):
    tail = max(1, min(200, int(args.get("tail", 30))))
    with _FISHING_LOCK:
        running = _FISHING_PROC is not None and _FISHING_PROC.poll() is None
        returncode = None if (_FISHING_PROC is None or running) else _FISHING_PROC.returncode
        meta = dict(_FISHING_META)

    events_path = DEBUG_DIR / "events.jsonl"
    events = []
    if events_path.exists():
        lines = events_path.read_text(encoding="utf-8", errors="replace").splitlines()
        for line in lines[-tail:]:
            try:
                events.append(json.loads(line))
            except json.JSONDecodeError:
                events.append({"raw": line})

    log_path = DEBUG_DIR / "mcp_last_run.log"
    log_tail = ""
    if log_path.exists():
        log_lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()
        log_tail = "\n".join(log_lines[-tail:])

    debug_images = sorted(str(p) for p in DEBUG_DIR.glob("cast_*.png")) if DEBUG_DIR.exists() else []

    result = {
        "running": running,
        "returncode": returncode,
        "meta": meta,
        "events": events,
        "log_tail": log_tail,
        "debug_images": debug_images,
    }
    return {"content": [{"type": "text", "text": json.dumps(result, ensure_ascii=False, indent=2)}]}


def tool_stop_auto_fishing(_args):
    global _FISHING_PROC
    with _FISHING_LOCK:
        if _FISHING_PROC is None or _FISHING_PROC.poll() is not None:
            return {"content": [{"type": "text", "text": json.dumps({"status": "not_running"}, ensure_ascii=False)}]}
        pid = _FISHING_PROC.pid
        _FISHING_PROC.terminate()
        try:
            _FISHING_PROC.wait(timeout=3.0)
        except subprocess.TimeoutExpired:
            _FISHING_PROC.kill()
        rc = _FISHING_PROC.returncode

    return {
        "content": [
            {"type": "text", "text": json.dumps({"status": "stopped", "pid": pid, "returncode": rc}, ensure_ascii=False)}
        ]
    }


# 允許透過 MCP 啟動的安全應用程式白名單，避免任意執行未授權指令
_ALLOWED_LAUNCH_APPS = {
    "notepad": "notepad.exe",
    "calc": "calc.exe",
    "mspaint": "mspaint.exe",
    "explorer": "explorer.exe",
}

_ALLOWED_KEY_NAMES = frozenset({
    "enter", "return", "tab", "esc", "escape", "space", "backspace", "delete",
    "up", "down", "left", "right", "home", "end", "pageup", "pagedown",
    "ctrl", "alt", "shift", "win",
    *{chr(c) for c in range(ord("a"), ord("z") + 1)},
    *{str(d) for d in range(10)},
    *{f"f{n}" for n in range(1, 13)},
})


def _get_pyautogui():
    """延遲載入 pyautogui 並強制開啟左上角急停保護（FAILSAFE）。"""
    import pyautogui
    pyautogui.FAILSAFE = True
    return pyautogui


def _send_unicode_text(text: str, interval: float = 0.01):
    """使用 Windows SendInput (KEYEVENTF_UNICODE) 直接輸入中英文，不覆寫系統剪貼簿。"""
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    INPUT_KEYBOARD = 1
    KEYEVENTF_UNICODE = 0x0004
    KEYEVENTF_KEYUP = 0x0002

    class KEYBDINPUT(ctypes.Structure):
        _fields_ = [
            ("wVk", ctypes.c_ushort),
            ("wScan", ctypes.c_ushort),
            ("dwFlags", ctypes.c_ulong),
            ("time", ctypes.c_ulong),
            ("dwExtraInfo", ctypes.POINTER(ctypes.c_ulong)),
        ]

    class _INPUT_UNION(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("padding", ctypes.c_ubyte * 32)]

    class INPUT(ctypes.Structure):
        _fields_ = [("type", ctypes.c_ulong), ("union", _INPUT_UNION)]

    extra = ctypes.c_ulong(0)
    for ch in text:
        if ch == "\n":
            ch_code = 0x000D  # Enter
        else:
            ch_code = ord(ch)
        down = INPUT(type=INPUT_KEYBOARD)
        down.union.ki = KEYBDINPUT(0, ch_code, KEYEVENTF_UNICODE, 0, ctypes.pointer(extra))
        up = INPUT(type=INPUT_KEYBOARD)
        up.union.ki = KEYBDINPUT(0, ch_code, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, 0, ctypes.pointer(extra))
        arr = (INPUT * 2)(down, up)
        sent = user32.SendInput(2, arr, ctypes.sizeof(INPUT))
        if sent != 2:
            raise OSError(f"SendInput 寫入字元失敗，錯誤碼：{ctypes.get_last_error()}")
        if interval > 0:
            time.sleep(interval)


def tool_desktop_click(args):
    """在指定桌面螢幕座標執行滑鼠點擊（含邊界與按鈕白名單驗證）。"""
    if "x" not in args or "y" not in args:
        raise ValueError("必須提供 x 與 y 整數座標")
    x = int(args["x"])
    y = int(args["y"])
    button = str(args.get("button", "left")).strip().lower()
    clicks = int(args.get("clicks", 1))
    if button not in ("left", "right", "middle"):
        raise ValueError("button 僅允許 left / right / middle")
    if not (1 <= clicks <= 2):
        raise ValueError("clicks 僅允許 1 或 2")

    with mss.MSS() as sct:
        virt = sct.monitors[0]
        min_x, min_y = virt["left"], virt["top"]
        max_x, max_y = min_x + virt["width"] - 1, min_y + virt["height"] - 1
    if not (min_x <= x <= max_x and min_y <= y <= max_y):
        raise ValueError(f"座標 ({x}, {y}) 超出螢幕範圍 ({min_x}..{max_x}, {min_y}..{max_y})")

    pag = _get_pyautogui()
    pag.click(x=x, y=y, clicks=clicks, button=button)
    return {"content": [{"type": "text", "text": json.dumps({"status": "clicked", "x": x, "y": y, "button": button, "clicks": clicks}, ensure_ascii=False)}]}


def tool_desktop_type(args):
    """在目前前景視窗輸入文字（支援繁體中文與英文）。"""
    text = args.get("text")
    if not isinstance(text, str) or not text:
        raise ValueError("text 必須為非空字串")
    if len(text) > 500:
        raise ValueError("單次輸入長度不可超過 500 字元")
    interval = float(args.get("interval", 0.015))
    if not (0.0 <= interval <= 0.2):
        raise ValueError("interval 需介於 0.0 到 0.2 秒之間")

    _send_unicode_text(text, interval=interval)
    return {"content": [{"type": "text", "text": json.dumps({"status": "typed", "length": len(text)}, ensure_ascii=False)}]}


def tool_desktop_press_key(args):
    """在目前前景視窗送出單鍵或組合熱鍵（例如 ['ctrl', 's']）。"""
    raw_keys = args.get("keys")
    if not isinstance(raw_keys, list) or not (1 <= len(raw_keys) <= 3):
        raise ValueError("keys 必須為 1 至 3 個按鍵名稱的陣列")
    keys = []
    for k in raw_keys:
        if not isinstance(k, str):
            raise ValueError("按鍵名稱必須為字串")
        norm = k.strip().lower()
        if norm not in _ALLOWED_KEY_NAMES:
            raise ValueError(f"不允許或無效的按鍵名稱：{k!r}")
        keys.append(norm)

    pag = _get_pyautogui()
    if len(keys) == 1:
        pag.press(keys[0])
    else:
        pag.hotkey(*keys)
    return {"content": [{"type": "text", "text": json.dumps({"status": "pressed", "keys": keys}, ensure_ascii=False)}]}


def tool_desktop_launch_app(args):
    """啟動白名單內的 Windows 內建應用程式（notepad / calc / mspaint / explorer）。"""
    app = str(args.get("app", "")).strip().lower()
    exe = _ALLOWED_LAUNCH_APPS.get(app)
    if exe is None:
        raise ValueError(f"僅允許啟動白名單應用：{sorted(_ALLOWED_LAUNCH_APPS.keys())}")
    try:
        proc = subprocess.Popen([exe])
    except OSError as exc:
        raise RuntimeError(f"無法啟動 {exe}：{exc}") from exc
    return {"content": [{"type": "text", "text": json.dumps({"status": "launched", "app": app, "pid": proc.pid}, ensure_ascii=False)}]}


TOOLS = [
    {
        "name": "desktop_info",
        "description": "取得目前 Windows 互動桌面狀態（桌面名稱、螢幕解析度、前景視窗標題與滑鼠座標）。",
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False},
    },
    {
        "name": "capture_screen",
        "description": "使用 mss 擷取目前 Windows 實際桌面畫面（全螢幕或指定區域），儲存 PNG 並回傳截圖供檢視。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "monitor": {"type": "integer", "default": 1, "description": "螢幕編號（1=主螢幕，0=全部螢幕）"},
                "left": {"type": "integer", "description": "選填：截圖區域左上角 X"},
                "top": {"type": "integer", "description": "選填：截圖區域左上角 Y"},
                "width": {"type": "integer", "description": "選填：截圖寬度"},
                "height": {"type": "integer", "description": "選填：截圖高度"},
                "max_width": {"type": "integer", "default": 1280, "description": "回傳預覽圖最大寬度（預設 1280）"},
                "include_image": {"type": "boolean", "default": True, "description": "是否回傳圖片內容供檢視"},
                "save_path": {"type": "string", "description": "選填：儲存 PNG 路徑"},
            },
            "additionalProperties": False,
        },
    },
    {
        "name": "run_auto_fishing",
        "description": "在 Windows 互動桌面啟動 auto_fishing.py（預設 Dry Run；設 live=true 才會透過 ESP32 UDP 送出鍵鼠操作，隨時按 F12 急停）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "host": {"type": "string", "default": "", "description": "ESP32 IP 位址（留空則讀取 config.json）"},
                "port": {"type": "integer", "default": 8888, "description": "ESP32 UDP Port"},
                "cast_key": {"type": "string", "default": "9", "description": "拋竿快捷鍵（例如 9 或 f）"},
                "cast_pos": {"type": "string", "default": "", "description": "選填：滑鼠點擊拋竿座標 X,Y"},
                "interact_key": {"type": "string", "default": "", "description": "選填：魔獸互動鍵"},
                "max_casts": {"type": "integer", "default": 3, "description": "拋竿次數上限（1..9999；設 0 代表無限次）"},
                "wait_start": {"type": "number", "default": 4.0, "description": "啟動前倒數秒數"},
                "sensitivity": {"type": "number", "default": 2.8, "description": "水花偵測靈敏度倍數"},
                "live": {"type": "boolean", "default": False, "description": "是否啟用實際 ESP32 HID 輸出"},
            },
            "additionalProperties": False,
        },
    },
    {
        "name": "fishing_status",
        "description": "查詢 auto_fishing.py 目前執行狀態、最新 events.jsonl 紀錄與 fishing_debug 截圖清單。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "tail": {"type": "integer", "default": 30, "description": "回傳最後幾筆事件紀錄"},
            },
            "additionalProperties": False,
        },
    },
    {
        "name": "stop_auto_fishing",
        "description": "立即停止目前執行中的 auto_fishing.py。",
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False},
    },
    {
        "name": "desktop_click",
        "description": "在指定桌面座標執行滑鼠點擊（支援左鍵／右鍵／雙擊，內建螢幕邊界檢查與 FAILSAFE）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "x": {"type": "integer", "description": "螢幕 X 座標"},
                "y": {"type": "integer", "description": "螢幕 Y 座標"},
                "button": {"type": "string", "default": "left", "description": "滑鼠按鍵：left / right / middle"},
                "clicks": {"type": "integer", "default": 1, "description": "點擊次數：1 或 2"},
            },
            "required": ["x", "y"],
            "additionalProperties": False,
        },
    },
    {
        "name": "desktop_type",
        "description": "在目前前景視窗輸入文字（使用 SendInput Unicode，支援繁體中文與英文，不覆寫剪貼簿）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "要輸入的文字（1–500 字元）"},
                "interval": {"type": "number", "default": 0.015, "description": "字元間隔秒數（0.0–0.2）"},
            },
            "required": ["text"],
            "additionalProperties": False,
        },
    },
    {
        "name": "desktop_press_key",
        "description": "在目前前景視窗送出單鍵或組合熱鍵（例如 ['ctrl', 's']）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "keys": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "1 至 3 個按鍵名稱（如 ['enter'] 或 ['ctrl', 'a']）",
                }
            },
            "required": ["keys"],
            "additionalProperties": False,
        },
    },
    {
        "name": "desktop_launch_app",
        "description": "安全啟動白名單內的 Windows 內建應用程式（notepad / calc / mspaint / explorer）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "app": {"type": "string", "description": "應用程式代號：notepad / calc / mspaint / explorer"}
            },
            "required": ["app"],
            "additionalProperties": False,
        },
    },
]

TOOL_HANDLERS = {
    "desktop_info": tool_desktop_info,
    "capture_screen": tool_capture_screen,
    "run_auto_fishing": tool_run_auto_fishing,
    "fishing_status": tool_fishing_status,
    "stop_auto_fishing": tool_stop_auto_fishing,
    "desktop_click": tool_desktop_click,
    "desktop_type": tool_desktop_type,
    "desktop_press_key": tool_desktop_press_key,
    "desktop_launch_app": tool_desktop_launch_app,
}


def handle_rpc_message(msg, session_id):
    if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
        return {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid Request"}}, session_id

    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    # JSON-RPC notifications have no id -> return None (HTTP 202)
    if req_id is None:
        return None, session_id

    if method == "initialize":
        client_ver = params.get("protocolVersion", "2025-03-26")
        proto = client_ver if client_ver in SUPPORTED_PROTOCOL_VERSIONS else "2025-03-26"
        new_session = session_id or uuid.uuid4().hex
        return (
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": proto,
                    "capabilities": {"tools": {"listChanged": False}},
                    "serverInfo": SERVER_INFO,
                },
            },
            new_session,
        )

    if method == "ping":
        return {"jsonrpc": "2.0", "id": req_id, "result": {}}, session_id

    if method == "tools/list":
        return {"jsonrpc": "2.0", "id": req_id, "result": {"tools": TOOLS}}, session_id

    if method == "tools/call":
        name = params.get("name")
        tool_args = params.get("arguments") or {}
        handler = TOOL_HANDLERS.get(name)
        if handler is None:
            return (
                {"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": f"Unknown tool: {name}"}},
                session_id,
            )
        try:
            res = handler(tool_args)
            res.setdefault("isError", False)
            return {"jsonrpc": "2.0", "id": req_id, "result": res}, session_id
        except Exception as exc:
            return (
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {"content": [{"type": "text", "text": f"Error: {exc}"}], "isError": True},
                },
                session_id,
            )

    return (
        {"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": f"Method not found: {method}"}},
        session_id,
    )


class McpHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        if sys.stderr is None:
            return
        try:
            ts = time.strftime("%H:%M:%S")
            sys.stderr.write(f"[{ts}] {self.address_string()} - {fmt % args}\n")
            sys.stderr.flush()
        except Exception:
            pass

    def _send_json(self, status, payload, session_id=None):
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        if session_id:
            self.send_header("Mcp-Session-Id", session_id)
        self.end_headers()
        self.wfile.write(body)

    def do_OPTIONS(self):
        self.send_response(204)
        self.send_header("Allow", "POST, DELETE, OPTIONS")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        if self.path == "/health":
            self._send_json(200, {"status": "ok", "server": SERVER_INFO, **get_desktop_info()})
            return
        if self.path == "/mcp":
            self.send_response(405)
            self.send_header("Allow", "POST, DELETE, OPTIONS")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self._send_json(404, {"error": "not_found"})

    def do_DELETE(self):
        if self.path == "/mcp":
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self._send_json(404, {"error": "not_found"})

    def do_POST(self):
        if self.path != "/mcp":
            self._send_json(404, {"error": "not_found"})
            return

        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length) if length > 0 else b""
        try:
            data = json.loads(raw.decode("utf-8"))
        except Exception:
            self._send_json(400, {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}})
            return

        session_id = self.headers.get("Mcp-Session-Id")
        if isinstance(data, list):
            responses = []
            for item in data:
                resp, session_id = handle_rpc_message(item, session_id)
                if resp is not None:
                    responses.append(resp)
            if not responses:
                self.send_response(202)
                self.send_header("Content-Length", "0")
                if session_id:
                    self.send_header("Mcp-Session-Id", session_id)
                self.end_headers()
                return
            self._send_json(200, responses, session_id=session_id)
            return

        resp, session_id = handle_rpc_message(data, session_id)
        if resp is None:
            self.send_response(202)
            self.send_header("Content-Length", "0")
            if session_id:
                self.send_header("Mcp-Session-Id", session_id)
            self.end_headers()
            return
        self._send_json(200, resp, session_id=session_id)


def _ensure_stdio():
    """Under pythonw.exe on Windows, sys.stdout/sys.stderr are None."""
    if sys.stdout is None or sys.stderr is None:
        DEBUG_DIR.mkdir(parents=True, exist_ok=True)
        log_fh = (DEBUG_DIR / "mcp_server.log").open("a", encoding="utf-8")
        if sys.stdout is None:
            sys.stdout = log_fh
        if sys.stderr is None:
            sys.stderr = log_fh


def main():
    _ensure_stdio()
    parser = argparse.ArgumentParser(description="Windows Desktop MCP Server (Streamable HTTP)")
    parser.add_argument("--host", default="127.0.0.1", help="監聽位址（預設 127.0.0.1，僅限本機）")
    parser.add_argument("--port", type=int, default=8765, help="監聽埠號（預設 8765）")
    args = parser.parse_args()

    info = get_desktop_info()
    print(f"=== Windows Desktop MCP Server ===", flush=True)
    print(f"Endpoint : http://{args.host}:{args.port}/mcp", flush=True)
    print(f"Health   : http://{args.host}:{args.port}/health", flush=True)
    print(f"Desktop  : {info['desktop']} (interactive={info['is_interactive_default']})", flush=True)
    print(f"Monitors : {len(info['monitors']) - 1} screen(s)", flush=True)
    if not info["is_interactive_default"]:
        print("WARNING: Not running on WinSta0\\Default! Please launch from your normal Windows desktop.", flush=True)

    server = ThreadingHTTPServer((args.host, args.port), McpHandler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopping MCP server...", flush=True)
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
