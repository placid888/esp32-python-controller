"""傷害結算色塊（插件脫戰後畫在身分色塊下方第 3 排，y + 20）：解碼、收齊分頁、附到戰鬥紀錄。

格式（magic 'D' = 0x44，同身分／拾取色塊的 [magic][版本][長度][資料][CRC-8]）：
  序號(1) 頁碼(1：高 4 位第幾頁、低 4 位共幾頁) 旗標(1：bit0 讀得到) 總傷害(5) 戰鬥時間 0.1 秒(2)
  ＋ 最多 3 個技能：技能ID(3) 傷害(5)
插件每 0.4 秒換一頁；Python 收齊同一個序號的所有頁就得到一場的結算。
"""
import time

import identity_guard as ig

DAMAGE_MAGIC = 0x44
Y_OFFSET = 20
PER_PAGE = 3


def _be(data: bytes) -> int:
    v = 0
    for b in data:
        v = (v << 8) | b
    return v


def encode_cells(seq, page, pages, readable, total, duration_s, spells):
    """與插件 NS.DamageBuildCells 相同（給測試用）。spells：[(技能ID, 傷害)]，只放這一頁的部分。"""
    payload = bytes([seq & 0xFF, ((page - 1) << 4) | pages, 1 if readable else 0])
    payload += int(total).to_bytes(5, 'big')
    payload += min(65535, int(duration_s * 10)).to_bytes(2, 'big')
    for sid, amount in spells:
        payload += int(sid).to_bytes(3, 'big') + int(amount).to_bytes(5, 'big')
    return ig.frame_to_cells(DAMAGE_MAGIC, payload)


def decode_cells(cells):
    p = ig.decode_frame(cells, DAMAGE_MAGIC)
    if p is None or len(p) < 10:
        return None
    spells = []
    for i in range(10, len(p) - 7, 8):
        spells.append({'id': _be(p[i:i + 3]), 'amount': _be(p[i + 3:i + 8])})
    pages = p[1] & 0x0F
    return {
        'seq': p[0], 'page': (p[1] >> 4) + 1, 'pages': max(1, pages), 'readable': bool(p[2] & 1),
        'total': _be(p[3:8]), 'duration': _be(p[8:10]) / 10.0, 'spells': spells,
    }


def read(vision, cfg=None):
    return decode_cells(ig.read_cells(vision, ig.validate(cfg), y_offset=Y_OFFSET))


class Collector:
    """收齊同一序號的各頁；開始監控時畫面上的舊結算（第一個看到的序號）不算。"""

    def __init__(self, clock=time.monotonic):
        self.clock = clock
        self.ignored_seq = None
        self.started = False
        self.done_seq = None
        self.pages = {}
        self.cur_seq = None

    def feed(self, decoded):
        """餵一筆解碼結果；收齊一場時回傳 {'readable','total','duration','spells','dps'}，否則 None。"""
        if not decoded:
            return None
        seq = decoded['seq']
        if not self.started:
            self.started = True
            self.ignored_seq = seq
            return None
        if seq == self.ignored_seq or seq == self.done_seq:
            return None
        if seq != self.cur_seq:
            self.cur_seq = seq
            self.pages = {}
        self.pages[decoded['page']] = decoded
        if len(self.pages) < decoded['pages']:
            return None
        self.done_seq = seq
        spells = []
        for i in sorted(self.pages):
            spells.extend(self.pages[i]['spells'])
        first = self.pages[min(self.pages)]
        dur = first['duration']
        return {
            'readable': first['readable'], 'total': first['total'], 'duration': dur,
            'dps': round(first['total'] / dur, 1) if first['readable'] and dur > 0 else None,
            'spells': spells,
        }
