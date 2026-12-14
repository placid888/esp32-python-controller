#!/usr/bin/env python3
"""
將 Windows 微軟正黑體粗體 (msjhbd.ttc) 打包為 ESP32 CYD Flash 分區專用 4-bit 抗鋸齒字庫 (cyd_zh_font.bin)。

檔案格式（Little-Endian，4-byte 對齊，支援 esp_partition_mmap 零 RAM 佔用直讀）：
Header (16 bytes):
  magic[4]     = b"CYDF"
  version      = uint16 (1)
  table_count  = uint16 (2: 16px 與 22px)
  table0_off   = uint32 (16px FontTable 位移)
  table1_off   = uint32 (22px FontTable 位移)

每個 FontTable:
  line_height  = uint16 (行高 px，例如 16 或 22)
  glyph_count  = uint16 (排序後的 Unicode BMP 字元數量)
  glyphs[glyph_count] (每筆 12 bytes，依 codepoint 遞增排序供 O(log N) 二分搜尋):
    codepoint  = uint16
    adv_w      = uint8   (水平步進寬度 px)
    box_w      = uint8   (非空白緊湊點陣寬度 px)
    box_h      = uint8   (非空白緊湊點陣高度 px)
    x_off      = int8    (相對游標 X 偏移)
    y_off      = int8    (相對行頂 Y 偏移)
    reserved   = uint8   (0)
    data_off   = uint32  (相對於檔案開頭的 4-bit 點陣資料位移)

每個字元點陣資料:
  共 (box_w * box_h + 1) // 2 bytes；高 4 bit 為偶數像素 alpha (0..15)，低 4 bit 為奇數像素 alpha (0..15)。
"""

from __future__ import annotations

import os
import struct
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

FONT_CANDIDATES = [
    r"C:\Windows\Fonts\msjhbd.ttc",
    r"C:\Windows\Fonts\msjh.ttc",
]

EXTRA_SYMBOLS = (
    "●○★☆▲▼▶◀■□◆◇×÷±·—–…「」『』【】（）《》〈〉、，。：；！？／％℃°"
    "←→↑↓↔✓✕⚠⚡"
)


def collect_big5_charsets() -> tuple[list[int], list[int]]:
    """回傳 (16px 完整 Big5 13000+ 字集 codepoints, 22px 常用 Big5 第一字面 + 專案詞彙 codepoints)。"""
    base_cp: set[int] = set(range(0x20, 0x7F))
    for ch in EXTRA_SYMBOLS:
        if ord(ch) <= 0xFFFF:
            base_cp.add(ord(ch))

    lvl1_cp: set[int] = set(base_cp)
    all_cp: set[int] = set(base_cp)

    # Big5 第一字面常用字區 (0xA440..0xC67E) + 符號區 (0xA140..0xA3BF)
    # Big5 第二字面次常用字區 (0xC940..0xF9FE)
    for hi in range(0xA1, 0xFA):
        for lo in list(range(0x40, 0x7F)) + list(range(0xA1, 0xFF)):
            raw = bytes([hi, lo])
            try:
                ch = raw.decode("cp950")
            except UnicodeDecodeError:
                continue
            if len(ch) == 1 and 0x20 <= ord(ch) <= 0xFFFF:
                cp = ord(ch)
                all_cp.add(cp)
                if hi <= 0xC6:
                    lvl1_cp.add(cp)

    # 額外掃描專案內 Rust / Lua 原始碼出現過的所有 BMP 中文字（確保角色名、技能名、簡繁字 100% 涵蓋）
    repo_root = Path(__file__).resolve().parents[2]
    for sub in ("rust-app/src", "wow-addon"):
        scan_dir = repo_root / sub
        if not scan_dir.is_dir():
            continue
        for fp in scan_dir.rglob("*"):
            if fp.suffix in (".rs", ".lua", ".json") and fp.is_file():
                try:
                    txt = fp.read_text(encoding="utf-8", errors="ignore")
                except OSError:
                    continue
                for ch in txt:
                    cp = ord(ch)
                    if 0x20 <= cp <= 0xFFEF and not (0xD800 <= cp <= 0xDFFF):
                        all_cp.add(cp)
                        lvl1_cp.add(cp)

    return sorted(all_cp), sorted(lvl1_cp)


def pack_4bit_alpha(img_l: Image.Image) -> bytes:
    """將灰階 L (0..255) 影像壓縮為 4-bit (0..15) 緊湊點陣（每 byte 存 2 個像素）。"""
    raw = img_l.tobytes()
    nibbles = [(b * 15 + 127) // 255 for b in raw]
    if len(nibbles) & 1:
        nibbles.append(0)
    out = bytearray(len(nibbles) // 2)
    for i in range(0, len(nibbles), 2):
        out[i // 2] = (nibbles[i] << 4) | nibbles[i + 1]
    return bytes(out)


def build_font_table(
    font_path: str,
    px_size: int,
    codepoints: list[int],
) -> tuple[list[tuple[int, int, int, int, int, int, bytes]], int]:
    """渲染單一字號所有字元，回傳 (glyph_entries, line_height)。"""
    font = ImageFont.truetype(font_path, px_size, index=0)
    ascent, descent = font.getmetrics()
    # 微軟正黑體 metrics 留白較多，將基準頂點微調讓字體在 line_height 內垂直置中飽滿
    canvas_w = px_size * 2
    canvas_h = px_size * 2
    origin_x = 4
    origin_y = max(0, (px_size - ascent) // 2 + 1)

    entries: list[tuple[int, int, int, int, int, int, bytes]] = []
    canvas = Image.new("L", (canvas_w, canvas_h), 0)
    draw = ImageDraw.Draw(canvas)

    for cp in codepoints:
        ch = chr(cp)
        adv = int(round(font.getlength(ch)))
        if adv <= 0:
            adv = px_size // 2

        canvas.paste(0, (0, 0, canvas_w, canvas_h))
        draw.text((origin_x, origin_y), ch, fill=255, font=font)
        bbox = canvas.getbbox()
        if bbox is None:
            # 空白字元
            entries.append((cp, max(4, min(adv, 255)), 0, 0, 0, 0, b""))
            continue

        x0, y0, x1, y1 = bbox
        bw = min(x1 - x0, 255)
        bh = min(y1 - y0, 255)
        x_off = max(-120, min(120, x0 - origin_x))
        y_off = max(-120, min(120, y0))
        cropped = canvas.crop((x0, y0, x0 + bw, y0 + bh))
        packed = pack_4bit_alpha(cropped)
        adv_clamped = max(bw + max(0, x_off), adv)
        entries.append((cp, min(adv_clamped, 255), bw, bh, x_off, y_off, packed))

    return entries, px_size


def serialize_font_bin(
    t16: tuple[list[tuple[int, int, int, int, int, int, bytes]], int],
    t22: tuple[list[tuple[int, int, int, int, int, int, bytes]], int],
) -> bytes:
    tables = [t16, t22]
    # 先計算兩個 FontTable header+index 區段位移，再將所有點陣緊接在後
    cur_off = 16
    table_offs: list[int] = []
    for entries, _ in tables:
        table_offs.append(cur_off)
        cur_off += 4 + len(entries) * 12
        if cur_off & 3:
            cur_off += 4 - (cur_off & 3)

    bitmap_pool = bytearray()
    data_base = cur_off
    table_blobs: list[bytes] = []

    for entries, line_h in tables:
        tbl = bytearray()
        tbl += struct.pack("<HH", line_h, len(entries))
        for cp, adv, bw, bh, xo, yo, bmp in entries:
            if bmp:
                doff = data_base + len(bitmap_pool)
                bitmap_pool += bmp
            else:
                doff = 0
            tbl += struct.pack("<HBBBbbBI", cp, adv, bw, bh, xo, yo, 0, doff)
        while len(tbl) & 3:
            tbl.append(0)
        table_blobs.append(bytes(tbl))

    header = struct.pack("<4sHHII", b"CYDF", 1, 2, table_offs[0], table_offs[1])
    return header + table_blobs[0] + table_blobs[1] + bytes(bitmap_pool)


def main() -> int:
    font_path = next((p for p in FONT_CANDIDATES if os.path.isfile(p)), None)
    if not font_path:
        print("錯誤：找不到系統微軟正黑體 (msjhbd.ttc / msjh.ttc)", file=sys.stderr)
        return 1

    out_path = Path(__file__).resolve().parents[1] / "build_assets" / "cyd_zh_font.bin"
    out_path.parent.mkdir(parents=True, exist_ok=True)

    cp_16, cp_22 = collect_big5_charsets()
    print(f"使用字型：{font_path}")
    print(f"字集統計：16px 共 {len(cp_16)} 字 ｜ 22px 共 {len(cp_22)} 字")

    t16 = build_font_table(font_path, 16, cp_16)
    t20 = build_font_table(font_path, 20, cp_22)
    blob = serialize_font_bin(t16, t20)

    max_part_bytes = 0x280000  # 2,560 KB (2.5 MB)
    if len(blob) > max_part_bytes:
        print(
            f"錯誤：字庫大小 {len(blob):,} bytes 超過分區上限 {max_part_bytes:,} bytes",
            file=sys.stderr,
        )
        return 2

    out_path.write_bytes(blob)
    print(
        f"成功產生抗鋸齒字庫：{out_path} ({len(blob):,} bytes / {len(blob)/1024/1024:.2f} MB，分區餘裕 {(max_part_bytes-len(blob))//1024} KB)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
