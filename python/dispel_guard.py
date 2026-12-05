"""敵對目標增益優先驅散模組：獨立偵測目標可驅散魔法／激怒色塊，高於一般輸出優先送出驅散鍵。"""

import copy
import time
from party_healer import validate_hid_key_spec


DEFAULT_DISPEL_GUARD = {
    'enabled': False,
    'key': '8',
    'x': 360,
    'y': 166,
    'r': 0,
    'g': 0,
    'b': 255,
    'tolerance': 30,
    'sample_mode': '3x3',
    'match_ratio': 0.30,
    'cooldown_ms': 1500,
}

# 全 13 職業敵對目標驅散／安撫技能對照表（供介面提示與一鍵參考）
CLASS_DISPEL_HINTS = {
    'priest': {'can_dispel': True, 'skill': '驅散魔法', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'mage': {'can_dispel': True, 'skill': '法術竊取', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'shaman': {'can_dispel': True, 'skill': '淨化術', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'hunter': {'can_dispel': True, 'skill': '寧神射擊', 'kind': '魔法與激怒 (/eab 選「目標可驅散魔法」或「目標激怒」)'},
    'druid': {'can_dispel': True, 'skill': '安撫', 'kind': '激怒增益 (/eab 選「目標激怒狀態」)'},
    'demon_hunter': {'can_dispel': True, 'skill': '吞噬魔法', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'demonhunter': {'can_dispel': True, 'skill': '吞噬魔法', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'warlock': {'can_dispel': True, 'skill': '吞噬魔法 (惡魔犬)', 'kind': '魔法增益 (/eab 選「目標可驅散魔法」)'},
    'rogue': {'can_dispel': True, 'skill': '毒刃 (麻痺/鎮靜)', 'kind': '激怒增益 (/eab 選「目標激怒狀態」)'},
    'evoker': {'can_dispel': True, 'skill': '鎮壓 / 壓迫怒吼', 'kind': '激怒增益 (/eab 選「目標激怒狀態」)'},
    'warrior': {'can_dispel': False, 'skill': '無一般驅散', 'kind': '僅碎甲投擲破無敵（平時建議關閉）'},
    'paladin': {'can_dispel': False, 'skill': '無敵對驅散', 'kind': '僅友方淨化（平時建議關閉）'},
    'death_knight': {'can_dispel': False, 'skill': '無敵對驅散', 'kind': '本職業無敵對驅散（建議關閉）'},
    'monk': {'can_dispel': False, 'skill': '無敵對驅散', 'kind': '僅友方驅毒／解病（建議關閉）'},
}


def class_dispel_hint(class_id: str) -> str:
    info = CLASS_DISPEL_HINTS.get(str(class_id or '').lower())
    if not info:
        return '提示：請依職業搭配 /eab 的「目標可驅散魔法」或「目標激怒狀態」。'
    prefix = '✅ 建議技能：' if info['can_dispel'] else 'ℹ️ '
    return f"{prefix}{info['skill']} — {info['kind']}"


def validate(raw=None) -> dict:
    """驗證並正規化目標增益優先驅散設定。"""
    merged = copy.deepcopy(DEFAULT_DISPEL_GUARD)
    if isinstance(raw, dict):
        for key in DEFAULT_DISPEL_GUARD:
            if key in raw:
                merged[key] = raw[key]
    elif raw is not None:
        raise ValueError('dispel_guard 設定必須是物件')

    if type(merged['enabled']) is not bool:
        raise ValueError('優先驅散 enabled 必須是布林值')

    merged['key'] = validate_hid_key_spec(merged['key'], '優先驅散按鍵')

    for k in ('x', 'y'):
        if type(merged[k]) is not int or not (-100000 <= merged[k] <= 100000):
            raise ValueError(f'優先驅散座標 {k} 需為整數 (-100000..100000)')

    for k in ('r', 'g', 'b', 'tolerance'):
        if type(merged[k]) is not int or not (0 <= merged[k] <= 255):
            raise ValueError(f'優先驅散 {k} 需為 0–255 整數')

    if merged['sample_mode'] not in ('single_pixel', '3x3', '5x5'):
        raise ValueError('優先驅散 sample_mode 必須為 single_pixel / 3x3 / 5x5')

    ratio = merged['match_ratio']
    if type(ratio) not in (int, float) or not (0 < float(ratio) <= 1.0):
        raise ValueError('優先驅散 match_ratio 需介於 (0, 1]')
    merged['match_ratio'] = round(float(ratio), 3)

    cd = merged['cooldown_ms']
    if type(cd) is not int or not (300 <= cd <= 15000):
        raise ValueError('優先驅散冷卻保護 cooldown_ms 需為 300–15000 ms')

    return merged


def pixel_matches(rgb, cfg: dict) -> bool:
    r, g, b = rgb
    tol = cfg['tolerance']
    return (
        abs(r - cfg['r']) <= tol
        and abs(g - cfg['g']) <= tol
        and abs(b - cfg['b']) <= tol
    )


def sample_dispel_guard(vision, cfg: dict):
    """取樣目標增益驅散色塊並回傳 (matched, detail)。"""
    size = {'single_pixel': 1, '3x3': 3, '5x5': 5}[cfg.get('sample_mode', '3x3')]
    pixels = vision.get_region_rgb(cfg['x'], cfg['y'], size)
    hits = sum(pixel_matches(rgb, cfg) for rgb in pixels)
    ratio = hits / max(len(pixels), 1)
    center = pixels[len(pixels) // 2]
    matched = ratio >= cfg.get('match_ratio', 0.30)
    return matched, {
        'actual_rgb': [int(center[0]), int(center[1]), int(center[2])],
        'matching_pixels': hits,
        'total_pixels': len(pixels),
        'ratio': round(ratio, 3),
    }


class DispelGuardEngine:
    """控制優先驅散的冷卻節流，避免對同一個 Buff 連續空按浪費 GCD。"""

    def __init__(self, cfg: dict | None = None, clock=time.monotonic):
        self.cfg = validate(cfg)
        self.clock = clock
        self._next_allowed_at = 0.0

    def reset(self):
        self._next_allowed_at = 0.0

    def decide(self, matched: bool, has_target: bool, is_casting: bool = False, now: float | None = None) -> dict | None:
        if not self.cfg['enabled'] or not matched or not has_target or is_casting:
            return None
        ts = self.clock() if now is None else float(now)
        if ts < self._next_allowed_at:
            return None
        self._next_allowed_at = ts + self.cfg['cooldown_ms'] / 1000.0
        return {
            'command': {'action': 'tap', 'key': self.cfg['key']},
            'source_node': 'Dispel_Guard',
            'key': self.cfg['key'],
            'reason': 'target_buff_dispel',
        }
