"""把中文（角色名稱、職業／專精、拾取物品）畫成 1-bit 點陣圖，送到 ESP32 LCD。

ESP32 的內建字型只有英文大寫，所以中文由這裡用 Windows 的微軟正黑體畫好，
透過 UDP 指令 {"action":"lcd_bitmap","slot":...,"w":...,"h":...,"data":base64,"color":"#RRGGBB"} 傳過去。
每列補滿 8 的倍數、最左邊像素在最高位元；與韌體 lcd_ui_set_bitmap 相同。
"""
from __future__ import annotations

import base64
import os
from functools import lru_cache

SLOT_LIMITS = {          # 韌體每個欄位的最大尺寸；name 高度限制 24 讓封包維持在 1024 bytes 內
    'title': (200, 16),
    'name': (200, 24),
    'info': (240, 16),
    'loot': (224, 16),
    'loot_big': (116, 32),   # 兩行 16px，韌體放大 2 倍 → 畫面上 232x64
    'sum_hdr': (160, 16),
    'sum_0': (220, 24),
    'sum_1': (220, 24),
    'sum_2': (220, 24),
    'sum_3': (220, 24),
}
COLORS = {
    'title': '#FFFFFF',
    'name': '#FACC15',
    'info': '#38BDF8',
    'loot': '#FFFFFF',
    'loot_big': '#FFFFFF',
    'warn': '#F87171',
    'sum_hdr': '#FFFFFF',
    'sum_0': '#22C55E',
    'sum_1': '#38BDF8',
    'sum_2': '#FACC15',
    'sum_3': '#F472B6',
}
QUALITY_COLORS = {0: '#9D9D9D', 1: '#FFFFFF', 2: '#1EFF00', 3: '#0070DD', 4: '#A335EE', 5: '#FF8000'}

_FONT_CANDIDATES = [
    r'C:\Windows\Fonts\msjhbd.ttc',
    r'C:\Windows\Fonts\msjh.ttc',
    r'C:\Windows\Fonts\mingliu.ttc',
]


@lru_cache(maxsize=16)
def _font(px: int):
    from PIL import ImageFont
    for path in _FONT_CANDIDATES:
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, px)
            except OSError:
                continue
    return ImageFont.load_default()


def _render_once(text: str, height: int, font_px: int):
    from PIL import Image, ImageDraw
    font = _font(font_px)
    left, top, right, bottom = font.getbbox(text)
    w = max(1, right - left)
    img = Image.new('L', (w, height), 0)
    draw = ImageDraw.Draw(img)
    y = (height - (bottom - top)) // 2 - top
    draw.text((-left, y), text, fill=255, font=font)
    return img


def render_bitmap(text: str, height: int, max_width: int):
    """回傳 (w, h, packed_bytes)。太寬時先縮小字型，仍太寬就截斷並加「…」。空字串回傳 (0, 0, b'')。"""
    text = (text or '').strip()
    if not text:
        return 0, 0, b''
    img = None
    for font_px in range(height, max(9, height - 4) - 1, -1):
        img = _render_once(text, height, font_px)
        if img.width <= max_width:
            break
    if img.width > max_width:
        font_px = max(9, height - 4)
        cut = len(text)
        while cut > 1:
            cut -= 1
            img = _render_once(text[:cut] + '…', height, font_px)
            if img.width <= max_width:
                break
    w, h = min(img.width, max_width), height
    px = img.load()
    stride = (w + 7) // 8
    out = bytearray(stride * h)
    for yy in range(h):
        for xx in range(w):
            if px[xx, yy] >= 110:   # 門檻偏低讓細筆畫保留下來
                out[yy * stride + (xx >> 3)] |= 0x80 >> (xx & 7)
    return w, h, bytes(out)


def bitmap_command(slot: str, text: str, color: str | None = None) -> dict:
    max_w, h = SLOT_LIMITS[slot]
    w, h2, data = render_bitmap(text, h, max_w)
    if not w:
        return {'action': 'lcd_bitmap', 'slot': slot, 'w': 0, 'h': 0}
    return {
        'action': 'lcd_bitmap', 'slot': slot, 'w': w, 'h': h2,
        'data': base64.b64encode(data).decode('ascii'),
        'color': color or COLORS[slot],
    }


def identity_commands(name: str, class_zh: str, spec_zh: str, hero: str = '') -> list[dict]:
    """一致時：標題「名稱·專精」、身分畫面大字名稱、下行「職業／專精／英雄天賦」。"""
    title = f'{name}·{spec_zh}' if name and spec_zh else (name or class_zh)
    info = '／'.join(p for p in (class_zh, spec_zh, hero) if p)
    return [
        bitmap_command('title', title),
        bitmap_command('name', name or class_zh),
        bitmap_command('info', info),
    ]


def mismatch_commands(game_desc: str, expected_desc: str) -> list[dict]:
    """不符時：大字「職業不符」，下行寫遊戲裡實際是什麼（標題列由韌體顯示紅色 WRONG CLASS）。"""
    return [
        bitmap_command('title', ''),
        bitmap_command('name', '職業不符', COLORS['warn']),
        bitmap_command('info', f'遊戲：{game_desc}　設定：{expected_desc}', '#FFC837'),
    ]


def loot_command(item: str, qty: int = 1, quality: int | None = None, total: int = 0) -> dict:
    """釣魚畫面最新拾取，例如「金鱗鱘魚 ×2 共7」。空字串會清除這一行。"""
    text = f'{item} ×{qty}' if qty and qty > 1 else (item or '')
    if text and total and total > max(1, qty or 1):
        text += f' 共{total}'
    color = QUALITY_COLORS.get(quality, COLORS['loot']) if quality is not None else COLORS['loot']
    return bitmap_command('loot', text, color)


def render_two_lines(text: str, line_h: int = 16, max_width: int = 116):
    """把文字拆成最多兩行（每行不超過 max_width），回傳 (w, h, packed_bytes)。"""
    from PIL import Image
    text = (text or '').strip()
    if not text:
        return 0, 0, b''
    for font_px in range(line_h, 10, -1):
        lines, cur = [], ''
        for ch in text:
            trial = cur + ch
            if cur and _render_once(trial, line_h, font_px).width > max_width:
                lines.append(cur)
                cur = ch
            else:
                cur = trial
        lines.append(cur)
        if len(lines) <= 2 and all(_render_once(l, line_h, font_px).width <= max_width for l in lines):
            break
    else:
        lines = lines[:2]
        while lines[1] and _render_once(lines[1] + '…', line_h, font_px).width > max_width:
            lines[1] = lines[1][:-1]
        lines[1] += '…'
    imgs = [_render_once(l, line_h, font_px) for l in lines]
    w = min(max_width, max(i.width for i in imgs))
    canvas = Image.new('L', (w, line_h * len(imgs)), 0)
    for k, im in enumerate(imgs):
        canvas.paste(im.crop((0, 0, min(im.width, w), line_h)), ((w - min(im.width, w)) // 2, k * line_h))
    px = canvas.load()
    stride = (w + 7) // 8
    out = bytearray(stride * canvas.height)
    for yy in range(canvas.height):
        for xx in range(w):
            if px[xx, yy] >= 110:
                out[yy * stride + (xx >> 3)] |= 0x80 >> (xx & 7)
    return w, canvas.height, bytes(out)


def loot_big_command(item: str, qty: int = 1, quality: int | None = None) -> dict:
    """拾取瞬間的大字畫面（韌體放大 2 倍顯示 4 秒）。"""
    text = f'{item}×{qty}' if qty and qty > 1 else (item or '')
    w, h, data = render_two_lines(text)
    if not w:
        return {'action': 'lcd_bitmap', 'slot': 'loot_big', 'w': 0, 'h': 0}
    color = QUALITY_COLORS.get(quality, COLORS['loot']) if quality is not None else COLORS['loot']
    return {'action': 'lcd_bitmap', 'slot': 'loot_big', 'w': w, 'h': h,
            'data': base64.b64encode(data).decode('ascii'), 'color': color}


def combat_summary_bitmap_commands(
    zh_items: list[tuple[str, str]],
    title_zh: str = '戰鬥結算',
) -> list[dict]:
    """將戰鬥結算標題與最多 4 格中文項目轉為 lcd_bitmap UDP 指令清單。"""
    cmds: list[dict] = [bitmap_command('sum_hdr', title_zh, color='#FFFFFF')]
    cnt = min(4, len(zh_items))
    max_w = 210 if cnt <= 2 else 104
    height = 24 if cnt <= 2 else 22
    for idx in range(4):
        slot = f'sum_{idx}'
        if idx < cnt:
            txt, col = zh_items[idx]
            w, h2, data = render_bitmap(txt, height, max_w)
            if w > 0:
                cmds.append({
                    'action': 'lcd_bitmap', 'slot': slot, 'w': w, 'h': h2,
                    'data': base64.b64encode(data).decode('ascii'), 'color': col,
                })
                continue
        cmds.append({'action': 'lcd_bitmap', 'slot': slot, 'w': 0, 'h': 0})
    return cmds
