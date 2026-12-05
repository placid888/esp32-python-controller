"""產生 ESP32 螢幕保護程式用的中文點陣字（固定句子）→ esp32-uac-fishing/main/zh_phrases.h

螢幕保護在 ESP32 上獨立執行（Python 沒開也會跑），所以中文要預先畫好編進韌體。
修改句子後執行：  python tools/gen_lcd_zh_phrases.py   再重新編譯韌體。
技能名稱為 12.1 台服資料庫（SpellName zhTW）的正式名稱。
"""
from __future__ import annotations

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import lcd_identity  # noqa: E402

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                   'esp32-uac-fishing', 'main', 'zh_phrases.h')

# (C 名稱, 文字, 高度)
PHRASES = [
    # 職業（標題列，12px）
    ('CLS_WARRIOR', '戰士', 12), ('CLS_MAGE', '法師', 12), ('CLS_HUNTER', '獵人', 12),
    ('CLS_PALADIN', '聖騎士', 12), ('CLS_ROGUE', '盜賊', 12), ('CLS_PRIEST', '牧師', 12),
    ('CLS_WARLOCK', '術士', 12), ('CLS_SHAMAN', '薩滿', 12), ('CLS_DRUID', '德魯伊', 12),
    # 技能（下方招式名稱，16px）
    ('SK_CHARGE', '衝鋒', 16), ('SK_WHIRLWIND', '旋風斬', 16),
    ('SK_PYROBLAST', '炎爆術', 16), ('SK_FROSTBOLT', '寒冰箭', 16),
    ('SK_AIM_SHOT', '瞄準射擊', 16), ('SK_KILL_CMD', '擊殺命令', 16),
    ('SK_HAMMER', '憤怒之錘', 16), ('SK_DIV_SHIELD', '聖盾術', 16),
    ('SK_SHADOWSTEP', '暗影閃現', 16), ('SK_EVISCERATE', '剔骨', 16),
    ('SK_MIND_BLAST', '心靈震爆', 16), ('SK_PW_SHIELD', '真言術：盾', 16),
    ('SK_CHAOS_BOLT', '混沌箭', 16), ('SK_SHADOWBOLT', '暗影箭', 16),
    ('SK_CHAIN_LGT', '閃電鏈', 16), ('SK_LAVA_BURST', '熔岩爆發', 16),
    ('SK_MOONFIRE', '月火術', 16), ('SK_STARFIRE', '星火術', 16),
    # 浮動文字（12px）
    ('FT_CRIT', '爆擊', 12), ('FT_ABSORB', '吸收', 12), ('FT_HEAL', '治療', 12),
    # 對話泡泡（12px）
    ('SAY_FOR_ALLIANCE', '為了聯盟！', 12), ('SAY_FOR_HORDE', '為了部落！', 12),
    ('SAY_TAKE_THIS', '嚐嚐這招！', 12), ('SAY_HERE_I_COME', '看招！', 12),
    ('SAY_NOT_OVER', '還沒結束！', 12), ('SAY_ULTIMATE', '全力一擊！', 12),
    ('SAY_VICTORY', '勝利屬於我們！', 12), ('SAY_HEAL_UP', '撐住！', 12),
    # 大標題（16px）
    ('BN_FIGHT', '對決開始！', 16), ('BN_ALLIANCE_WIN', '聯盟勝利！', 16),
    ('BN_HORDE_WIN', '部落勝利！', 16), ('BN_ULTIMATE', '奧義爆發！', 16),
]


def render(text: str, height: int):
    """12px 用細明體（內建點陣字，小字筆畫完整），16px 用粗體正黑體。回傳 (w, h, bytes)。"""
    if height <= 12:
        lcd_identity._FONT_CANDIDATES.insert(0, r'C:\Windows\Fonts\mingliu.ttc')
        lcd_identity._font.cache_clear()
        try:
            return lcd_identity.render_bitmap(text, height, 240)
        finally:
            lcd_identity._FONT_CANDIDATES.pop(0)
            lcd_identity._font.cache_clear()
    return lcd_identity.render_bitmap(text, height, 240)


def main():
    blob = bytearray()
    entries = []
    for name, text, h in PHRASES:
        w, hh, data = render(text, h)
        entries.append((name, text, w, hh, len(blob)))
        blob += data
    lines = [
        '// 由 python/tools/gen_lcd_zh_phrases.py 產生，請勿手動修改。',
        '// 螢幕保護程式用的中文點陣字：1 bit/像素，每列補滿 8 的倍數，最左像素在最高位元。',
        '#pragma once',
        '#include <stdint.h>',
        '',
        'typedef struct { uint8_t w, h; uint16_t off; } zh_phrase_t;',
        '',
        'typedef enum {',
    ]
    lines += [f'    ZH_{n},  // {t}' for n, t, *_ in entries]
    lines += ['    ZH_COUNT', '} zh_phrase_id_t;', '']
    lines.append('static const zh_phrase_t ZH_PHRASES[ZH_COUNT] = {')
    lines += [f'    [ZH_{n}] = {{ {w}, {h}, {off} }},' for n, t, w, h, off in entries]
    lines.append('};')
    lines.append('')
    lines.append(f'static const uint8_t ZH_BITS[{len(blob)}] = {{')
    for i in range(0, len(blob), 20):
        lines.append('    ' + ', '.join(f'0x{b:02X}' for b in blob[i:i + 20]) + ',')
    lines.append('};')
    with open(OUT, 'w', encoding='utf-8', newline='\n') as fh:
        fh.write('\n'.join(lines) + '\n')
    print(f'寫入 {OUT}：{len(entries)} 句，{len(blob)} bytes')


if __name__ == '__main__':
    main()
