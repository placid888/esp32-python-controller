"""Visual bobber + splash auto-fishing controller via ESP32 UDP HID.

Default mode is Dry Run (visual detection only; zero HID output).
Pass --live to send UDP keyboard/mouse commands to the ESP32.
Press F12 at any time for immediate emergency stop.
"""
import argparse
import ctypes
import itertools
import json
import random
import socket
import sys
import time
from pathlib import Path

import mss
import numpy as np
from PIL import Image, ImageDraw


VK_F12 = 0x7B


class POINT(ctypes.Structure):
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


class WinInput:
    """Read-only cursor position and F12 emergency stop polling."""

    def __init__(self):
        self._u = ctypes.WinDLL("user32", use_last_error=True)
        self._u.GetAsyncKeyState.argtypes = [ctypes.c_int]
        self._u.GetAsyncKeyState.restype = ctypes.c_short
        self._u.GetCursorPos.argtypes = [ctypes.POINTER(POINT)]
        self._u.GetCursorPos.restype = ctypes.c_bool

    def f12_pressed(self):
        return bool(self._u.GetAsyncKeyState(VK_F12) & 0x8000)

    def cursor_pos(self):
        pt = POINT()
        if not self._u.GetCursorPos(ctypes.byref(pt)):
            return None
        return int(pt.x), int(pt.y)


class SimpleEsp32Udp:
    """Lightweight UDP JSON sender for fishing commands."""

    def __init__(self, host, port=8888, live=False):
        self.host = host
        self.port = int(port)
        self.live = bool(live)
        self._sock = None
        if self.live:
            if not self.host:
                raise ValueError("Live 模式必須指定 ESP32 IP（--host 或 config.json）")
            self._sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            self._sock.settimeout(0.5)

    def send(self, command):
        if not self.live:
            return {"status": "dry_run", "command": command}
        # Drain any stale late replies before sending a new command.
        self._sock.setblocking(False)
        try:
            while True:
                self._sock.recvfrom(2048)
        except (BlockingIOError, OSError):
            pass
        finally:
            self._sock.settimeout(0.5)
        payload = json.dumps(command, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        self._sock.sendto(payload, (self.host, self.port))
        try:
            data, _ = self._sock.recvfrom(2048)
            return json.loads(data.decode("utf-8", errors="replace"))
        except socket.timeout:
            return {"status": "timeout"}

    def tap(self, key):
        return self.send({"action": "tap", "key": str(key)})

    def click(self, btn="left"):
        return self.send({"action": "click", "btn": btn})

    def move_rel(self, dx, dy):
        dx = max(-127, min(127, int(dx)))
        dy = max(-127, min(127, int(dy)))
        if dx == 0 and dy == 0:
            return {"status": "noop"}
        return self.send({"action": "move", "x": dx, "y": dy})

    def release_all(self):
        if self.live and self._sock is not None:
            try:
                self.send({"action": "release_all"})
            except OSError:
                pass

    def close(self):
        self.release_all()
        if self._sock is not None:
            self._sock.close()
            self._sock = None


def move_mouse_to(esp, win, target_x, target_y, max_steps=18, tol=4):
    """Closed-loop relative mouse movement via ESP32 HID."""
    if not esp.live:
        return True
    for _ in range(max_steps):
        if win.f12_pressed():
            return False
        pos = win.cursor_pos()
        if pos is None:
            return False
        dx = target_x - pos[0]
        dy = target_y - pos[1]
        if abs(dx) <= tol and abs(dy) <= tol:
            return True
        # Damped step to account for Windows pointer acceleration.
        step_x = int(max(-100, min(100, round(dx * 0.65))))
        step_y = int(max(-100, min(100, round(dy * 0.65))))
        if step_x == 0 and dx != 0:
            step_x = 1 if dx > 0 else -1
        if step_y == 0 and dy != 0:
            step_y = 1 if dy > 0 else -1
        esp.move_rel(step_x, step_y)
        time.sleep(0.018)
    return True


def grab_rgb(sct, region):
    last_err = None
    for _ in range(3):
        try:
            raw = sct.grab(region)
            arr = np.asarray(raw, dtype=np.uint8)
            return arr[:, :, 2::-1].copy()  # BGRA -> RGB
        except Exception as exc:
            last_err = exc
            try:
                from PIL import ImageGrab
                bbox = (region["left"], region["top"], region["left"] + region["width"], region["top"] + region["height"])
                img = ImageGrab.grab(bbox=bbox)
                return np.asarray(img.convert("RGB"), dtype=np.uint8)
            except Exception as exc2:
                last_err = exc2
            time.sleep(0.08)
    raise RuntimeError(f"螢幕擷取失敗（請確認畫面未鎖定且魔獸為「視窗化(全螢幕)」）：{last_err}")


def grab_avg_rgb(sct, region, frames=4, interval=0.065):
    """Capture multiple frames and average them to suppress shimmering water ripples."""
    acc = None
    for i in range(frames):
        frame = grab_rgb(sct, region).astype(np.float32)
        acc = frame if acc is None else (acc + frame)
        if i + 1 < frames:
            time.sleep(interval)
    return np.clip(acc / float(frames), 0, 255).astype(np.uint8)


def locate_bobber(before_rgb, after_rgb, region, block=12):
    """Find the most likely bobber center by comparing pre-cast vs post-cast water."""
    before_i = before_rgb.astype(np.int16)
    after_i = after_rgb.astype(np.int16)
    diff = np.abs(after_i - before_i).mean(axis=2)

    # Emphasize newly appeared warm/red feather and bright cork pixels only where the image changed.
    before_red = np.clip(before_i[:, :, 0] - np.maximum(before_i[:, :, 1], before_i[:, :, 2]), 0, 255)
    after_red = np.clip(after_i[:, :, 0] - np.maximum(after_i[:, :, 1], after_i[:, :, 2]), 0, 255)
    red_diff = np.clip(after_red - before_red, 0, 255)

    bright_diff = np.clip(after_i.mean(axis=2) - before_i.mean(axis=2), 0, 255)
    score = np.where(diff > 10.0, diff + red_diff * 1.5 + bright_diff * 0.5, 0.0)

    h, w = score.shape
    bh = max(2, h // block)
    bw = max(2, w // block)
    trimmed = score[: bh * block, : bw * block]
    grid = trimmed.reshape(bh, block, bw, block).mean(axis=(1, 3))
    # 2x2 overlapping windows (24x24 px with 12px stride) so a bobber is never split across a grid boundary.
    win_grid = grid[:-1, :-1] + grid[:-1, 1:] + grid[1:, :-1] + grid[1:, 1:]
    best_idx = int(np.argmax(win_grid))
    gy, gx = divmod(best_idx, bw - 1)
    best_score = float(win_grid[gy, gx]) / 4.0

    # Refine to the weighted centroid inside the winning 2x2 window.
    y0, y1 = gy * block, (gy + 2) * block
    x0, x1 = gx * block, (gx + 2) * block
    patch = score[y0:y1, x0:x1]
    total = float(patch.sum())
    if total > 0:
        ys, xs = np.indices(patch.shape)
        ry = float((patch * ys).sum() / total)
        rx = float((patch * xs).sum() / total)
    else:
        ry, rx = float(block), float(block)

    cx = region["left"] + int(round(x0 + rx))
    cy = region["top"] + int(round(y0 + ry))
    return cx, cy, best_score


def save_debug_bobber(rgb, region, bx, by, out_path, box_size=90):
    """Save water ROI image with crosshair & splash box so we can visually tune detection."""
    img = Image.fromarray(rgb, mode="RGB")
    draw = ImageDraw.Draw(img)
    lx = bx - region["left"]
    ly = by - region["top"]
    half = box_size // 2
    draw.rectangle([lx - half, ly - half, lx + half, ly + half], outline=(255, 255, 0), width=2)
    draw.line([lx - 14, ly, lx + 14, ly], fill=(255, 40, 40), width=2)
    draw.line([lx, ly - 14, lx, ly + 14], fill=(255, 40, 40), width=2)
    img.save(out_path)


def detect_splash(sct, win, bx, by, timeout_sec=20.0, sensitivity=2.8, box_size=90, debug_bite_path=None):
    """Watch a small ROI around (bx, by) for white-water splash / bobber dip."""
    half = box_size // 2
    roi = {
        "left": max(0, bx - half),
        "top": max(0, by - half),
        "width": box_size,
        "height": box_size,
    }
    prev = grab_rgb(sct, roi).astype(np.int16)
    baseline_samples = []
    start = time.monotonic()
    hits = 0
    peak_energy = 0.0
    last_baseline = 2.0

    while time.monotonic() - start < timeout_sec:
        if win.f12_pressed():
            return "stopped", peak_energy, last_baseline
        time.sleep(0.055)
        curr_u8 = grab_rgb(sct, roi)
        curr = curr_u8.astype(np.int16)
        frame_diff = np.abs(curr - prev).mean(axis=2)
        # Bright splash pixels that appeared since previous frame.
        bright_jump = ((curr.mean(axis=2) > 155) & (frame_diff > 18)).sum()
        motion_energy = float(frame_diff.mean()) + float(bright_jump) * 0.15
        prev = curr

        elapsed = time.monotonic() - start
        if elapsed < 2.2:
            baseline_samples.append(motion_energy)
            continue

        last_baseline = max(1.5, float(np.median(baseline_samples)) if baseline_samples else 2.0)
        if motion_energy > peak_energy:
            peak_energy = motion_energy
        threshold = max(6.0, last_baseline * sensitivity)
        if motion_energy >= threshold:
            hits += 1
            if hits >= 2 or motion_energy >= threshold * 1.6:
                if debug_bite_path is not None:
                    Image.fromarray(curr_u8, mode="RGB").save(debug_bite_path)
                return "bite", motion_energy, last_baseline
        else:
            hits = max(0, hits - 1)

    return "timeout", peak_energy, last_baseline


def load_endpoint_from_config():
    cfg = Path(__file__).resolve().with_name("config.json")
    if not cfg.exists():
        return "", 8888
    try:
        data = json.loads(cfg.read_text(encoding="utf-8"))
        last = data.get("last_used")
        ep = data.get("profiles", {}).get(last, {}).get("udp_endpoint", {})
        return str(ep.get("host", "")), int(ep.get("port", 8888))
    except Exception:
        return "", 8888


def parse_pos(text):
    if not text:
        return None
    parts = [p.strip() for p in text.split(",")]
    if len(parts) != 2:
        raise ValueError("座標格式應為 X,Y，例如 1280,960")
    return int(parts[0]), int(parts[1])


def parse_roi(text):
    if not text:
        return None
    parts = [p.strip() for p in text.split(",")]
    if len(parts) != 4:
        raise ValueError("水面區格式應為 left,top,width,height，例如 690,150,730,370")
    left, top, width, height = (int(p) for p in parts)
    if width < 60 or height < 60:
        raise ValueError("自訂水面區寬高至少需 60 像素")
    return {"left": left, "top": top, "width": width, "height": height}


DEBUG_LOG_FILE = None


def log(event, **fields):
    row = {"event": event, "time": time.strftime("%H:%M:%S"), **fields}
    line = json.dumps(row, ensure_ascii=False)
    print(line, flush=True)
    if DEBUG_LOG_FILE is not None:
        try:
            with DEBUG_LOG_FILE.open("a", encoding="utf-8") as f:
                f.write(line + "\n")
        except OSError:
            pass


def main():
    global DEBUG_LOG_FILE
    default_host, default_port = load_endpoint_from_config()
    parser = argparse.ArgumentParser(description="ESP32 視覺自動釣魚工具")
    parser.add_argument("--live", action="store_true", help="啟用實際 ESP32 UDP 鍵鼠輸出（預設為 Dry Run）")
    parser.add_argument("--host", default=default_host, help="ESP32 IP 位址（預設讀取 config.json）")
    parser.add_argument("--port", type=int, default=default_port, help="ESP32 UDP Port（預設 8888）")
    parser.add_argument("--cast-key", default="", help="拋竿快捷鍵（例如 9 或 f）")
    parser.add_argument("--cast-pos", default="", help="若未設快捷鍵，改用滑鼠點擊釣魚圖示座標 X,Y")
    parser.add_argument("--interact-key", default="", help="選填：魔獸互動鍵（設定後免移鼠直接按鍵收竿）")
    parser.add_argument("--max-casts", type=int, default=50, help="拋竿次數上限（預設 50；設 0 代表無限次，直到按 F12 或停止）")
    parser.add_argument("--wait-start", type=float, default=4.0, help="啟動前倒數秒數，讓你切回魔獸視窗（預設 4 秒）")
    parser.add_argument("--sensitivity", type=float, default=2.8, help="水花偵測靈敏度倍數，越小越靈敏（預設 2.8）")
    parser.add_argument("--min-bobber-score", type=float, default=8.0, help="浮標定位最低分數，低於此值提早重拋（預設 8.0）")
    parser.add_argument("--lure-key", default="", help="選填：自動補魚餌快捷鍵")
    parser.add_argument("--lure-interval-min", type=float, default=10.0, help="自動補魚餌間隔分鐘數（預設 10 分鐘）")
    parser.add_argument("--water-roi", default="", help="選填：自訂水面區 left,top,width,height")
    parser.add_argument("--no-debug", action="store_true", help="停用 fishing_debug/ 診斷截圖與日誌")
    args = parser.parse_args()
    if args.max_casts < 0:
        args.max_casts = 0

    debug_dir = None
    if not args.no_debug:
        debug_dir = Path(__file__).resolve().with_name("fishing_debug")
        debug_dir.mkdir(parents=True, exist_ok=True)
        DEBUG_LOG_FILE = debug_dir / "events.jsonl"
        DEBUG_LOG_FILE.write_text("", encoding="utf-8")

    cast_pos = parse_pos(args.cast_pos)
    roi_text = args.water_roi
    if not roi_text:
        try:
            import fishing_settings
            roi_text = fishing_settings.load(Path(__file__).resolve().with_name("config.json")).get("water_roi", "")
        except Exception:
            roi_text = ""
    custom_roi = parse_roi(roi_text)
    if not args.cast_key and cast_pos is None:
        log("error", message="請指定 --cast-key（例如 9 或 f）或 --cast-pos X,Y（釣魚圖示座標）。")
        sys.exit(2)

    win = WinInput()
    esp = SimpleEsp32Udp(args.host, args.port, live=args.live)

    try:
        log(
            "init",
            live=args.live,
            host=args.host or "(none)",
            port=args.port,
            cast_key=args.cast_key or None,
            cast_pos=cast_pos,
            interact_key=args.interact_key or None,
            max_casts=args.max_casts,
            cursor=win.cursor_pos(),
        )
        if args.wait_start > 0:
            log("countdown", message=f"請於 {args.wait_start:.0f} 秒內切回魔獸畫面；隨時按 F12 急停。")
            deadline = time.monotonic() + args.wait_start
            while time.monotonic() < deadline:
                if win.f12_pressed():
                    log("stop_F12")
                    return
                time.sleep(0.1)

        with mss.MSS() as sct:
            mon = sct.monitors[1]
            # Water search zone: custom ROI or default center 38% width (36%..74%), 14%..48% height.
            water_region = custom_roi or {
                "left": mon["left"] + int(mon["width"] * 0.36),
                "top": mon["top"] + int(mon["height"] * 0.14),
                "width": int(mon["width"] * 0.38),
                "height": int(mon["height"] * 0.34),
            }
            log("water_region", **water_region)

            catches = 0
            timeouts = 0
            skipped = 0
            last_lure_at = -1e9
            lure_interval_sec = max(30.0, float(args.lure_interval_min) * 60.0)
            cast_iter = itertools.count(1) if args.max_casts <= 0 else range(1, args.max_casts + 1)
            completed_casts = 0
            stopped_by_hotkey = False

            for cast_num in cast_iter:
                if win.f12_pressed():
                    log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                    stopped_by_hotkey = True
                    break

                # 0. Optional periodic lure application.
                if args.lure_key and (time.monotonic() - last_lure_at >= lure_interval_sec):
                    lure_res = esp.tap(args.lure_key)
                    last_lure_at = time.monotonic()
                    log("lure", cast=cast_num, key=args.lure_key, reply=lure_res)
                    for _ in range(22):
                        if win.f12_pressed():
                            log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                            return
                        time.sleep(0.1)

                # 1. Park cursor outside water_region & capture multi-frame baseline before casting.
                if not args.interact_key and args.live:
                    cur = win.cursor_pos()
                    if cur and (
                        water_region["left"] - 20 <= cur[0] <= water_region["left"] + water_region["width"] + 20
                        and water_region["top"] - 20 <= cur[1] <= water_region["top"] + water_region["height"] + 20
                    ):
                        park_x = max(20, water_region["left"] - 60)
                        park_y = max(20, water_region["top"])
                        move_mouse_to(esp, win, park_x, park_y)
                        time.sleep(0.08)
                before = grab_avg_rgb(sct, water_region, frames=4, interval=0.06)

                # 2. Cast fishing.
                if args.cast_key:
                    res = esp.tap(args.cast_key)
                    completed_casts = cast_num
                    log("cast", cast=cast_num, method="key", key=args.cast_key, reply=res)
                else:
                    if not move_mouse_to(esp, win, cast_pos[0], cast_pos[1]):
                        log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                        stopped_by_hotkey = True
                        break
                    res = esp.click("left")
                    completed_casts = cast_num
                    log("cast", cast=cast_num, method="click", pos=cast_pos, reply=res)

                # Wait for bobber to land on water.
                for _ in range(16):
                    if win.f12_pressed():
                        log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                        return
                    time.sleep(0.1)

                # 3. Locate bobber using multi-frame average (with 1 retry if score is weak).
                after = grab_avg_rgb(sct, water_region, frames=4, interval=0.065)
                bx, by, score = locate_bobber(before, after, water_region)
                if score < 14.0:
                    time.sleep(0.25)
                    after2 = grab_avg_rgb(sct, water_region, frames=3, interval=0.06)
                    bx2, by2, score2 = locate_bobber(before, after2, water_region)
                    if score2 > score:
                        after, bx, by, score = after2, bx2, by2, score2
                log("bobber_located", cast=cast_num, x=bx, y=by, score=round(score, 1))
                if debug_dir is not None and cast_num <= 5:
                    save_debug_bobber(after, water_region, bx, by, debug_dir / f"cast_{cast_num:02d}_bobber.png")

                # Early recast when bobber score is too low (missed cast / not in water).
                if args.min_bobber_score > 0 and score < args.min_bobber_score:
                    skipped += 1
                    log("bobber_low_score", cast=cast_num, score=round(score, 1), min_score=args.min_bobber_score, message="浮標分數過低，提早重拋")
                    for _ in range(12):
                        if win.f12_pressed():
                            log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                            return
                        time.sleep(0.1)
                    continue

                # 4. Pre-position cursor near bobber if not using interact key.
                if not args.interact_key and args.live:
                    move_mouse_to(esp, win, bx, by)

                # 5. Wait for splash.
                bite_img = (debug_dir / f"cast_{cast_num:02d}_bite.png") if (debug_dir is not None and cast_num <= 5) else None
                outcome, energy, baseline = detect_splash(
                    sct, win, bx, by, timeout_sec=20.0, sensitivity=args.sensitivity, debug_bite_path=bite_img
                )
                if outcome == "stopped":
                    log("stop_F12", cast=cast_num, casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped, baseline=round(baseline, 2), peak=round(energy, 2))
                    stopped_by_hotkey = True
                    break
                if outcome == "bite":
                    catches += 1
                    if args.interact_key:
                        r = esp.tap(args.interact_key)
                        if isinstance(r, dict) and r.get("status") == "timeout":
                            time.sleep(0.12)
                            r = esp.tap(args.interact_key)
                        log("reel", cast=cast_num, method="interact_key", key=args.interact_key, baseline=round(baseline, 2), energy=round(energy, 2), reply=r)
                    else:
                        if args.live:
                            move_mouse_to(esp, win, bx, by)
                        r = esp.click("right")
                        if isinstance(r, dict) and r.get("status") == "timeout":
                            time.sleep(0.12)
                            r = esp.click("right")
                        log("reel", cast=cast_num, method="right_click", x=bx, y=by, baseline=round(baseline, 2), energy=round(energy, 2), reply=r)
                else:
                    timeouts += 1
                    log("cast_timeout", cast=cast_num, baseline=round(baseline, 2), peak=round(energy, 2), message="20秒未偵測到水花，準備重拋")

                # Randomized human-like pause before next cast.
                pause = random.uniform(1.6, 2.4)
                end_pause = time.monotonic() + pause
                while time.monotonic() < end_pause:
                    if win.f12_pressed():
                        log("stop_F12", casts=completed_casts, catches=catches, timeouts=timeouts, skipped=skipped)
                        return
                    time.sleep(0.1)

            if not stopped_by_hotkey:
                log("finished", casts=completed_casts, max_casts=args.max_casts, catches=catches, timeouts=timeouts, skipped=skipped)
    finally:
        esp.close()


if __name__ == "__main__":
    main()
