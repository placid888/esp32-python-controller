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
    if name not in ("TEXT", "SMALL"):           # 只有數字：去掉上下空白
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


def icons(size):
    """主頁按鈕的圖示，自己畫的線條圖：24×24 格，放大 8 倍畫完再縮小。順序對應 screen.c 的 I_*"""
    S, k = 24 * 8 * 2, 16
    bits, glyphs = bytearray(), []

    def draw(shapes):
        im = Image.new("L", (S, S))
        d = ImageDraw.Draw(im)
        for kind, *a in shapes:
            ink = 255
            if kind == "cut":                    # 挖掉一塊
                kind, ink = a[0], 0
                a = a[1:]
            p = [v * k for v in a[0]]
            if kind == "line":
                pts = list(zip(p[::2], p[1::2]))
                d.line(pts, fill=ink, width=2 * k, joint="curve")
                for x, y in (pts[0], pts[-1]):
                    d.ellipse((x - k, y - k, x + k, y + k), fill=ink)
            elif kind == "arc":
                d.arc(p, a[1], a[2], fill=ink, width=2 * k)
            elif kind == "ring":
                d.ellipse(p, outline=ink, width=2 * k)
            elif kind == "dot":
                d.ellipse(p, fill=ink)
            elif kind == "box":
                d.rounded_rectangle(p, radius=a[1] * k, outline=ink, width=2 * k)
            elif kind == "poly":
                d.polygon(p, fill=ink)
        return im.resize((size, size), Image.LANCZOS)

    gear = [("line", (12 + 7 * x, 12 + 7 * y, 12 + 9.5 * x, 12 + 9.5 * y)) for x, y in ((1, 0), (.707, .707), (0, 1), (-.707, .707), (-1, 0), (-.707, -.707), (0, -1), (.707, -.707))]
    for n, shapes in enumerate([
        [("arc", (1, 6, 19, 24), 215, 325), ("arc", (1, 0, 19, 18), 35, 145), ("line", (17, 12, 22, 7.5, 22, 16.5, 17, 12)), ("dot", (5.5, 9.2, 7.9, 11.6))],      # 釣魚
        [("line", (9, 6, 21, 6)), ("line", (9, 12, 21, 12)), ("line", (9, 18, 21, 18)), ("dot", (2.5, 4.5, 5.5, 7.5)), ("dot", (2.5, 10.5, 5.5, 13.5)), ("dot", (2.5, 16.5, 5.5, 19.5))],   # 清單
        [("box", (6, 1.5, 18, 22.5), 3), ("line", (11, 18.5, 13, 18.5))],                                                          # 手機
        [("box", (2, 14, 22, 22), 2.5), ("line", (12, 10, 12, 2.5)), ("line", (8, 6.5, 12, 2.5, 16, 6.5))],                        # 放開：鍵往上彈
        [("arc", (3, 4, 21, 22), 300, 600), ("line", (12, 2, 12, 11))],                                                           # 電源
        [("poly", (2, 9, 6, 9, 12, 4, 12, 20, 6, 15, 2, 15)), ("arc", (9, 7.5, 18, 16.5), 305, 415), ("arc", (6, 4, 22, 20), 310, 410)],   # 喇叭
        [("line", (3, 7, 21, 7)), ("line", (3, 17, 21, 17)), ("dot", (12.5, 3.5, 19.5, 10.5)), ("dot", (4.5, 13.5, 11.5, 20.5)), ("cut", "dot", (14.5, 5.5, 17.5, 8.5)), ("cut", "dot", (6.5, 15.5, 9.5, 18.5))],   # 控制台
        gear + [("ring", (5, 5, 19, 19)), ("dot", (9.5, 9.5, 14.5, 14.5))],                                                        # 設定
        [("box", (1.5, 6, 22.5, 18.5), 6), ("line", (5.5, 12.2, 10.5, 12.2)), ("line", (8, 9.7, 8, 14.7)), ("dot", (14, 12.2, 17, 15.2)), ("dot", (16.8, 9.2, 19.8, 12.2))],   # 遊戲
        [("line", (4, 12, 20, 12)), ("line", (10.5, 5.5, 4, 12, 10.5, 18.5))],                                                     # 返回
    ]):
        px = [min(15, (v + 8) // 17) for v in draw(shapes).tobytes()]
        glyphs.append((0xE001 + n, len(bits), size, size, 0, 0, size))
        px += [0] * (len(px) & 1)
        bits += bytes(px[i] << 4 | px[i + 1] for i in range(0, len(px), 2))
    out = ["static const uint8_t ICON_BITS[] = {"]
    out += ["    " + ",".join(str(b) for b in bits[i:i + 32]) + "," for i in range(0, len(bits), 32)]
    out += ["};", "static const ui_glyph_t ICON_GLYPHS[] = {"]
    out += ["    {%d,%d,%d,%d,%d,%d,%d}," % g for g in glyphs]
    out += ["};", f"static const ui_font_t FONT_ICON = {{ ICON_GLYPHS, ICON_BITS, {len(glyphs)}, {size} }};", ""]
    return out


out = ["#pragma once", "// 由 tools/gen_font.py 產生，請勿手改", "#include <stdint.h>",
       "typedef struct { uint32_t cp, off; uint16_t w, h; int16_t dx, dy; uint16_t adv; } ui_glyph_t;",
       "typedef struct { const ui_glyph_t *glyphs; const uint8_t *bits; int count, line; } ui_font_t;", ""]
F = "C:/Windows/Fonts/"
out += make("CLOCK", F + "bahnschrift.ttf", 220, set("0123456789:-"))
out += make("MID", F + "bahnschrift.ttf", 72, set("0123456789:-"))
out += make("TEXT", F + "msjhbd.ttc", 32, chars, fallback=F + "seguisym.ttf")
out += make("SMALL", F + "msjhbd.ttc", 22, chars, fallback=F + "seguisym.ttf")
out += icons(36)
(root / "main/ui_font.h").write_text("\n".join(out), encoding="utf-8")
