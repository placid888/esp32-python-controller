"""從 main/*.c 的字串收集用到的字，產生 4 位元灰階字庫 main/ui_font.h。改了畫面文字就重跑一次。"""
import pathlib, re
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent
src = re.sub(r"//[^\n]*", "", (root / "main/screen.c").read_text(encoding="utf-8"))
notices = [s for a in re.findall(r'screen_notice\((.*)\);', (root / "main/main.c").read_text(encoding="utf-8")) for s in re.findall(r'"([^"]*)"', a)]
chars = {c for s in re.findall(r'"((?:[^"\\]|\\.)*)"', src) + notices for c in s if ord(c) >= 0x80}
chars |= {chr(c) for c in range(32, 127)}


def make(name, path, size, chars, index=0, fallback=None):
    font = ImageFont.truetype(path, size, index=index)
    fb = ImageFont.truetype(fallback, size) if fallback else None
    asc, desc = font.getmetrics()
    if name != "TEXT":           # 只有數字：去掉上下空白
        top, bot = font.getbbox("0123456789")[1], font.getbbox("0123456789")[3]
        asc_off, line = top - 4, bot - top + 24
    else:
        asc_off, line = 0, asc + desc
    missing = font.getmask("\U0010ffff").getbbox(), bytes(font.getmask("\U0010ffff"))
    bits, glyphs = bytearray(), []
    for c in sorted(chars):
        f = font
        if c != " " and bytes(font.getmask(c)) == missing[1]:
            if not fb:
                raise SystemExit(f"{name} 缺字 {c}")
            f = fb
        x0, y0, x1, y1 = f.getbbox(c) if c != " " else (0, 0, 0, 0)
        w, h = x1 - x0, y1 - y0
        off = len(bits)
        if w and h:
            im = Image.new("L", (w, h))
            ImageDraw.Draw(im).text((-x0, -y0), c, font=f, fill=255)
            px = [min(15, (v + 8) // 17) for v in im.tobytes()]
            px += [0] * (len(px) & 1)
            bits += bytes(px[i] << 4 | px[i + 1] for i in range(0, len(px), 2))
        glyphs.append((ord(c), off, w, h, x0, y0 - asc_off, round(f.getlength(c))))
    out = [f"static const uint8_t {name}_BITS[] = {{"]
    out += ["    " + ",".join(str(b) for b in bits[i:i + 32]) + "," for i in range(0, len(bits), 32)]
    out += ["};", f"static const ui_glyph_t {name}_GLYPHS[] = {{"]
    out += ["    {%d,%d,%d,%d,%d,%d,%d}," % g for g in glyphs]
    out += ["};", f"static const ui_font_t FONT_{name} = {{ {name}_GLYPHS, {name}_BITS, {len(glyphs)}, {line} }};", ""]
    print(name, len(glyphs), "字", len(bits), "bytes 行高", line)
    return out


out = ["#pragma once", "// 由 tools/gen_font.py 產生，請勿手改", "#include <stdint.h>",
       "typedef struct { uint32_t cp, off; uint16_t w, h; int16_t dx, dy; uint16_t adv; } ui_glyph_t;",
       "typedef struct { const ui_glyph_t *glyphs; const uint8_t *bits; int count, line; } ui_font_t;", ""]
F = "C:/Windows/Fonts/"
out += make("CLOCK", F + "bahnschrift.ttf", 220, set("0123456789:-"))
out += make("MID", F + "bahnschrift.ttf", 72, set("0123456789:-"))
out += make("TEXT", F + "msjhbd.ttc", 32, chars, fallback=F + "seguisym.ttf")
(root / "main/ui_font.h").write_text("\n".join(out), encoding="utf-8")
