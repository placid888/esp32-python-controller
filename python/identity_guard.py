"""角色身分比對：讀取插件 v4.3 的身分色塊，確認遊戲裡的職業／專精與 Python 選的一致。

格式與 wow-addon/ESP32AssistBlocks/ESP32AssistBlocks_Identity.lua 相同：
  56 格、每格 4x8 實體像素，R/G/B 各 0/85/170/255 四階（每格 6 bits）。
  第 0 格洋紅 (3,0,3)、第 1 格青 (0,3,3) 為定位記號；
  之後是位元組串 ['E'][版本 1][長度 N][資料 N][CRC-8]。
  資料：classID(1) specID(2) level(1) 英雄天賦長度(1) 英雄天賦 UTF-8 + 角色名稱 UTF-8。

判斷原則：
- 讀不到色塊（插件舊版、被擋住、位置不對）→ 狀態 unknown，「不擋送鍵」，只提醒。
- CRC 正確、且連續 confirm_reads 次都判定不符 → mismatch，暫停所有送鍵。
- 低等級還沒選專精（新手專精）時只比對職業。
"""
from __future__ import annotations

import copy

CELLS = 56
CELL_W = 4
CELL_H = 8
LEVEL_STEP = 85
SYNC = ((3, 0, 3), (0, 3, 3))
MAGIC = 0x45
VERSION = 1

DEFAULT_IDENTITY_GUARD = {
    'enabled': True,
    'x': 412,             # 第一格左緣（實體像素，與插件 identityStrip.x 相同）
    'y': 166,             # 色塊中線
    'tolerance': 30,      # 每個顏色通道允許的誤差
    'interval_ms': 250,   # 多久讀一次（不必每一輪偵測都讀）
    'confirm_reads': 2,   # 連續幾次不符才暫停，避免單次讀錯
}

CLASS_ID_TO_KEY = {
    1: 'warrior', 2: 'paladin', 3: 'hunter', 4: 'rogue', 5: 'priest', 6: 'death_knight',
    7: 'shaman', 8: 'mage', 9: 'warlock', 10: 'monk', 11: 'druid', 12: 'demon_hunter', 13: 'evoker',
}
CLASS_NAME_ZH = {
    'warrior': '戰士', 'paladin': '聖騎士', 'hunter': '獵人', 'rogue': '盜賊', 'priest': '牧師',
    'death_knight': '死亡騎士', 'shaman': '薩滿', 'mage': '法師', 'warlock': '術士', 'monk': '武僧',
    'druid': '德魯伊', 'demon_hunter': '惡魔獵人', 'evoker': '喚能師',
}
# WoW specID → (職業, Python 專精 key)
SPEC_ID_TO_KEY = {
    71: ('warrior', 'arms'), 72: ('warrior', 'fury'), 73: ('warrior', 'protection'),
    65: ('paladin', 'holy'), 66: ('paladin', 'protection'), 70: ('paladin', 'retribution'),
    253: ('hunter', 'beast_mastery'), 254: ('hunter', 'marksmanship'), 255: ('hunter', 'survival'),
    259: ('rogue', 'assassination'), 260: ('rogue', 'outlaw'), 261: ('rogue', 'subtlety'),
    256: ('priest', 'discipline'), 257: ('priest', 'holy'), 258: ('priest', 'shadow'),
    250: ('death_knight', 'blood'), 251: ('death_knight', 'frost'), 252: ('death_knight', 'unholy'),
    262: ('shaman', 'elemental'), 263: ('shaman', 'enhancement'), 264: ('shaman', 'restoration'),
    62: ('mage', 'arcane'), 63: ('mage', 'fire'), 64: ('mage', 'frost'),
    265: ('warlock', 'affliction'), 266: ('warlock', 'demonology'), 267: ('warlock', 'destruction'),
    268: ('monk', 'brewmaster'), 269: ('monk', 'windwalker'), 270: ('monk', 'mistweaver'),
    102: ('druid', 'balance'), 103: ('druid', 'feral'), 104: ('druid', 'guardian'), 105: ('druid', 'restoration'),
    577: ('demon_hunter', 'havoc'), 581: ('demon_hunter', 'vengeance'), 1480: ('demon_hunter', 'devourer'),
    1467: ('evoker', 'devastation'), 1468: ('evoker', 'preservation'), 1473: ('evoker', 'augmentation'),
}
# 新手（未選專精）專精 ID
STARTER_SPEC_IDS = {1444, 1446, 1447, 1448, 1449, 1450, 1451, 1452, 1453, 1454, 1455, 1456, 1465}


def validate(raw):
    cfg = copy.deepcopy(DEFAULT_IDENTITY_GUARD)
    if raw is None:
        return cfg
    if not isinstance(raw, dict):
        raise ValueError('identity_guard 必須是物件')
    unknown = set(raw) - set(DEFAULT_IDENTITY_GUARD)
    if unknown:
        raise ValueError('identity_guard 有未知欄位：' + ', '.join(sorted(unknown)))
    cfg.update(raw)
    if type(cfg['enabled']) is not bool:
        raise ValueError('identity_guard.enabled 必須是 true 或 false')
    for key in ('x', 'y', 'tolerance', 'interval_ms', 'confirm_reads'):
        if type(cfg[key]) is not int:
            raise ValueError(f'identity_guard.{key} 必須是整數')
    if not 0 <= cfg['tolerance'] <= 42:
        raise ValueError('identity_guard.tolerance 需介於 0–42')
    if not 50 <= cfg['interval_ms'] <= 5000:
        raise ValueError('identity_guard.interval_ms 需介於 50–5000')
    if not 1 <= cfg['confirm_reads'] <= 10:
        raise ValueError('identity_guard.confirm_reads 需介於 1–10')
    return cfg


# ------------------------------------------------------------------ 編解碼
def crc8(data) -> int:
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def quantize(rgb, tolerance=30):
    """(r,g,b) → (0~3 階 ×3)；任一通道離四階太遠回傳 None。"""
    out = []
    for v in rgb:
        lv = int(round(int(v) / LEVEL_STEP))
        lv = max(0, min(3, lv))
        if abs(int(v) - lv * LEVEL_STEP) > tolerance:
            return None
        out.append(lv)
    return tuple(out)


def _utf8_truncate(raw: bytes, max_bytes: int) -> bytes:
    if len(raw) <= max_bytes:
        return raw
    cut = max_bytes
    while cut > 0 and (raw[cut] & 0xC0) == 0x80:
        cut -= 1
    return raw[:cut]


MAX_PAYLOAD = (CELLS - 2) * 6 // 8 - 4
LOOT_MAGIC = 0x4C


def encode_cells(class_id: int, spec_id: int, level: int, hero: str, name: str):
    """與插件 buildCells 相同的編碼（供測試與模擬器使用）。"""
    hero_b = _utf8_truncate(hero.encode('utf-8'), 12)
    name_b = _utf8_truncate(name.encode('utf-8'), MAX_PAYLOAD - 5 - len(hero_b))
    payload = bytes([class_id & 0xFF, (spec_id >> 8) & 0xFF, spec_id & 0xFF,
                     max(0, min(255, level)), len(hero_b)]) + hero_b + name_b
    return frame_to_cells(MAGIC, payload)


def encode_loot_cells(seq: int, quality: int, qty: int, item_id: int, name: str):
    """與插件 NS.LootBuildCells 相同。"""
    name_b = _utf8_truncate(name.encode('utf-8'), MAX_PAYLOAD - 7)
    qty = max(0, min(65535, qty))
    item_id = max(0, min(0xFFFFFF, item_id))
    payload = bytes([seq & 0xFF, quality & 0xFF, qty >> 8, qty & 0xFF,
                     (item_id >> 16) & 0xFF, (item_id >> 8) & 0xFF, item_id & 0xFF]) + name_b
    return frame_to_cells(LOOT_MAGIC, payload)


def frame_to_cells(magic: int, payload: bytes):
    data = bytes([magic, VERSION, len(payload)]) + payload
    data += bytes([crc8(data)])
    cells = [SYNC[0], SYNC[1]]
    bits = ''.join(f'{b:08b}' for b in data)
    bits = bits.ljust((CELLS - 2) * 6, '0')
    for i in range(CELLS - 2):
        v = int(bits[i * 6:i * 6 + 6], 2)
        cells.append((v >> 4, (v >> 2) & 3, v & 3))
    return cells


def decode_frame(cells, magic):
    """解出資料位元組；定位記號、magic、長度或 CRC 不對時回傳 None。"""
    if len(cells) < CELLS or tuple(cells[0] or ()) != SYNC[0] or tuple(cells[1] or ()) != SYNC[1]:
        return None
    bits = []
    for c in cells[2:CELLS]:
        if c is None:
            return None
        v = (c[0] << 4) | (c[1] << 2) | c[2]
        bits.append(f'{v:06b}')
    bitstr = ''.join(bits)
    raw = bytes(int(bitstr[i:i + 8], 2) for i in range(0, len(bitstr) - 7, 8))
    if len(raw) < 4 or raw[0] != magic or raw[1] != VERSION:
        return None
    n = raw[2]
    if 3 + n + 1 > len(raw):
        return None
    body = raw[:3 + n]
    if crc8(body) != raw[3 + n]:
        return None
    return raw[3:3 + n]


def decode_loot_cells(cells):
    p = decode_frame(cells, LOOT_MAGIC)
    if p is None or len(p) < 7:
        return None
    return {
        'seq': p[0],
        'quality': p[1],
        'qty': (p[2] << 8) | p[3],
        'item_id': (p[4] << 16) | (p[5] << 8) | p[6],
        'name': p[7:].decode('utf-8', 'replace'),
    }


def decode_cells(cells):
    """cells：每格 (0~3,0~3,0~3) 或 None。成功回傳身分 dict；格式錯誤回傳 None。"""
    payload = decode_frame(cells, MAGIC)
    if payload is None or len(payload) < 5:
        return None
    n = len(payload)
    hero_len = payload[4]
    if 5 + hero_len > n:
        return None
    hero = payload[5:5 + hero_len].decode('utf-8', 'replace')
    name = payload[5 + hero_len:].decode('utf-8', 'replace')
    class_id = payload[0]
    spec_id = (payload[1] << 8) | payload[2]
    class_key = CLASS_ID_TO_KEY.get(class_id, '')
    mapped = SPEC_ID_TO_KEY.get(spec_id)
    return {
        'class_id': class_id,
        'class': class_key,
        'spec_id': spec_id,
        'spec': mapped[1] if mapped and mapped[0] == class_key else '',
        'starter_spec': spec_id in STARTER_SPEC_IDS or spec_id == 0,
        'level': payload[3],
        'hero': hero,
        'name': name,
    }


def read_cells(vision, cfg, y_offset=0):
    """截一條 1 像素高的橫線，取每格中心。拾取色塊在身分色塊下方 y_offset=10。"""
    x0, y = int(cfg['x']), int(cfg['y']) + y_offset
    row = vision.grab_roi_rgb(x0, y, CELLS * CELL_W, 1)
    if row is None or getattr(row, 'shape', (0, 0))[1] < CELLS * CELL_W:
        return [None] * CELLS
    tol = cfg['tolerance']
    out = []
    for i in range(CELLS):
        px = row[0][i * CELL_W + CELL_W // 2]
        out.append(quantize((int(px[0]), int(px[1]), int(px[2])), tol))
    return out


def compare(identity: dict, expected_class: str, expected_spec: str):
    """回傳 (是否一致, 原因)。"""
    exp_cls = str(expected_class or '').lower()
    exp_spec = str(expected_spec or '').lower()
    if identity.get('class') != exp_cls:
        return False, 'class'
    if identity.get('starter_spec') or not identity.get('spec') or not exp_spec:
        return True, 'class_only'
    if identity.get('spec') != exp_spec:
        return False, 'spec'
    return True, 'ok'


def describe(identity: dict | None) -> str:
    if not identity:
        return '未知'
    import class_registry
    cls = identity.get('class', '')
    cls_zh = CLASS_NAME_ZH.get(cls, cls or '?')
    spec_zh = ''
    if identity.get('spec'):
        try:
            spec_zh = class_registry.spec_definition(cls, identity['spec']).name
        except (KeyError, StopIteration):
            spec_zh = identity['spec']
    elif identity.get('starter_spec'):
        spec_zh = '未選專精'
    parts = [identity.get('name') or '?', cls_zh]
    if spec_zh:
        parts.append(spec_zh)
    if identity.get('hero'):
        parts.append(identity['hero'])
    return '／'.join(parts)


def describe_expected(expected_class: str, expected_spec: str) -> str:
    import class_registry
    cls_zh = CLASS_NAME_ZH.get(expected_class, expected_class or '?')
    try:
        spec_zh = class_registry.spec_definition(expected_class, expected_spec).name
    except (KeyError, StopIteration):
        spec_zh = expected_spec or ''
    return f'{cls_zh}／{spec_zh}' if spec_zh else cls_zh


class IdentityMonitor:
    """每輪偵測呼叫 observe()；依 interval_ms 節流實際截圖。回傳 (block, detail, events)。"""

    def __init__(self, cfg, expected_class: str, expected_spec: str, clock):
        self.cfg = validate(cfg)
        self.enabled = self.cfg['enabled']
        self.expected_class = str(expected_class or '').lower()
        self.expected_spec = str(expected_spec or '').lower()
        self.clock = clock
        self.state = 'unknown'      # unknown / match / mismatch
        self.identity = None
        self.mismatch_streak = 0
        self.last_read = None
        self.reason = ''
        self.unknown_reported = False

    def detail(self):
        return {
            'state': self.state,
            'identity': dict(self.identity) if self.identity else None,
            'reason': self.reason,
            'expected_class': self.expected_class,
            'expected_spec': self.expected_spec,
        }

    def observe(self, vision):
        events = []
        now = self.clock()
        if self.last_read is not None and (now - self.last_read) * 1000 < self.cfg['interval_ms']:
            return self.state == 'mismatch', None, events
        self.last_read = now
        try:
            ident = decode_cells(read_cells(vision, self.cfg))
        except Exception:
            ident = None
        if ident is None:
            # 讀不到不改變已確認的狀態（例如短暫被滑鼠遊標或視窗擋住），也不會因此暫停
            if self.state == 'unknown' and not self.unknown_reported:
                self.unknown_reported = True
                events.append({'event': 'IDENTITY_UNKNOWN'})
            return self.state == 'mismatch', self.detail(), events
        changed = ident != self.identity
        self.identity = ident
        ok, reason = compare(ident, self.expected_class, self.expected_spec)
        if ok:
            self.mismatch_streak = 0
            if self.state != 'match' or changed:
                events.append({'event': 'IDENTITY_OK', 'recovered': self.state == 'mismatch',
                               'identity': dict(ident), 'reason': reason})
            self.state = 'match'
            self.reason = reason
        else:
            self.mismatch_streak += 1
            if self.mismatch_streak >= self.cfg['confirm_reads']:
                if self.state != 'mismatch' or changed:
                    events.append({'event': 'IDENTITY_MISMATCH', 'identity': dict(ident), 'reason': reason,
                                   'expected_class': self.expected_class, 'expected_spec': self.expected_spec})
                self.state = 'mismatch'
                self.reason = reason
        return self.state == 'mismatch', self.detail(), events


def read_loot(vision, cfg=None):
    """讀拾取色塊（插件 v4.3.1）；讀不到回傳 None。"""
    return decode_loot_cells(read_cells(vision, validate(cfg), y_offset=10))


if __name__ == '__main__':
    # 單獨測試：魔獸開著時執行 python identity_guard.py，讀一次身分色塊並印出結果
    from vision import GameVision
    import eab_sync
    cfg = validate(eab_sync.identity_strip_config() or None)
    vis = GameVision()
    cells = read_cells(vis, cfg)
    ident = decode_cells(cells)
    bad = sum(c is None for c in cells)
    if ident:
        print('讀取成功：', describe(ident), ident)
    else:
        print(f'讀不到身分色塊（{bad}/{CELLS} 格顏色不對）。前 4 格：', cells[:4])
        print('請確認插件已更新到 v4.3 並 /reload、魔獸是全螢幕或無邊框視窗、色塊沒被擋住。')
