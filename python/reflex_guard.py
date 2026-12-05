"""盜賊／全職業緊急反射層（Reflex Guard）：高優先插隊仲裁「自身低血量保命」與「目標可打斷施法斷法」。"""

import copy
import time
from party_healer import validate_hid_key_spec


DEFAULT_REFLEX_GUARD = {
    'lowhp_enabled': False,
    'lowhp_key': '9',          # 預設對應盜賊【鍵 9】猩紅之瓶
    'lowhp_x': 248,            # /eab 第一排 #9 自身低血量（粉紅）
    'lowhp_y': 166,
    'lowhp_r': 255,
    'lowhp_g': 0,
    'lowhp_b': 128,
    'lowhp_tolerance': 35,
    'lowhp_cooldown_ms': 1500,
    'interrupt_enabled': False,
    'interrupt_key': '7',      # 預設對應盜賊【鍵 7】腳踢
    'interrupt_x': 136,        # /eab 第一排 #5 自動斷法（橘色）
    'interrupt_y': 166,
    'interrupt_r': 255,
    'interrupt_g': 128,
    'interrupt_b': 0,
    'interrupt_tolerance': 35,
    'interrupt_cooldown_ms': 1200,
    'sample_mode': '3x3',
    'match_ratio': 0.30,
}


def validate(raw=None) -> dict:
    """驗證並正規化緊急反射層設定，確保所有外部輸入型別與範圍合法。"""
    merged = copy.deepcopy(DEFAULT_REFLEX_GUARD)
    if isinstance(raw, dict):
        for key in DEFAULT_REFLEX_GUARD:
            if key in raw:
                merged[key] = raw[key]
    elif raw is not None:
        raise ValueError('reflex_guard 設定必須是物件')

    for bk in ('lowhp_enabled', 'interrupt_enabled'):
        if type(merged[bk]) is not bool:
            raise ValueError(f'緊急反射層 {bk} 必須是布林值')

    merged['lowhp_key'] = validate_hid_key_spec(merged['lowhp_key'], '緊急保命按鍵')
    merged['interrupt_key'] = validate_hid_key_spec(merged['interrupt_key'], '自動斷法按鍵')

    for prefix in ('lowhp', 'interrupt'):
        for coord in ('x', 'y'):
            k = f'{prefix}_{coord}'
            if type(merged[k]) is not int or not (-100000 <= merged[k] <= 100000):
                raise ValueError(f'緊急反射層座標 {k} 需為整數 (-100000..100000)')
        for ch in ('r', 'g', 'b', 'tolerance'):
            k = f'{prefix}_{ch}'
            if type(merged[k]) is not int or not (0 <= merged[k] <= 255):
                raise ValueError(f'緊急反射層色彩 {k} 需為 0–255 整數')
        cdk = f'{prefix}_cooldown_ms'
        if type(merged[cdk]) is not int or not (200 <= merged[cdk] <= 30000):
            raise ValueError(f'緊急反射層冷卻 {cdk} 需為 200–30000 ms')

    if merged['sample_mode'] not in ('single_pixel', '3x3', '5x5'):
        raise ValueError('緊急反射層 sample_mode 必須為 single_pixel / 3x3 / 5x5')

    ratio = merged['match_ratio']
    if type(ratio) not in (int, float) or not (0 < float(ratio) <= 1.0):
        raise ValueError('緊急反射層 match_ratio 需介於 (0, 1]')
    merged['match_ratio'] = round(float(ratio), 3)
    return merged


def _sample_color_block(vision, x: int, y: int, r: int, g: int, b: int, tol: int, sample_mode: str, match_ratio: float):
    size = {'single_pixel': 1, '3x3': 3, '5x5': 5}[sample_mode]
    pixels = vision.get_region_rgb(x, y, size)
    hits = sum(
        abs(pr - r) <= tol and abs(pg - g) <= tol and abs(pb - b) <= tol
        for pr, pg, pb in pixels
    )
    ratio = hits / max(len(pixels), 1)
    center = pixels[len(pixels) // 2]
    return ratio >= match_ratio, {
        'actual_rgb': [int(center[0]), int(center[1]), int(center[2])],
        'matching_pixels': hits,
        'total_pixels': len(pixels),
        'ratio': round(ratio, 3),
    }


def sample_reflex_lowhp(vision, cfg: dict):
    """取樣自身低血量保命色塊。"""
    return _sample_color_block(
        vision,
        cfg['lowhp_x'], cfg['lowhp_y'],
        cfg['lowhp_r'], cfg['lowhp_g'], cfg['lowhp_b'],
        cfg['lowhp_tolerance'], cfg['sample_mode'], cfg['match_ratio'],
    )


def sample_reflex_interrupt(vision, cfg: dict):
    """取樣目標可打斷施法色塊。"""
    return _sample_color_block(
        vision,
        cfg['interrupt_x'], cfg['interrupt_y'],
        cfg['interrupt_r'], cfg['interrupt_g'], cfg['interrupt_b'],
        cfg['interrupt_tolerance'], cfg['sample_mode'], cfg['match_ratio'],
    )


class ReflexGuardEngine:
    """高優先緊急反射仲裁引擎：自身保命 (LowHP) > 自動斷法 (Interrupt)，內建防連發冷卻保護。"""

    def __init__(self, cfg: dict | None = None, clock=time.monotonic):
        self.cfg = validate(cfg)
        self.clock = clock
        self._lowhp_next_at = 0.0
        self._interrupt_next_at = 0.0
        self.last_reason = 'idle'

    def reset(self):
        self._lowhp_next_at = 0.0
        self._interrupt_next_at = 0.0
        self.last_reason = 'idle'

    def decide(self, *, lowhp_matched: bool, interrupt_matched: bool, has_target: bool, is_casting: bool, now: float | None = None):
        """回傳緊急反射動作 dict 或 None；優先序：自身保命 > 自動斷法。"""
        t = self.clock() if now is None else float(now)

        # 1. 最高緊急優先：自身低血量保命（即使暫無敵對目標也立即喝瓶／開減傷）
        if self.cfg['lowhp_enabled'] and lowhp_matched:
            if t >= self._lowhp_next_at:
                self._lowhp_next_at = t + self.cfg['lowhp_cooldown_ms'] / 1000.0
                self.last_reason = 'reflex_preempted_by=LowHP'
                return {
                    'kind': 'lowhp',
                    'source_node': 'Reflex_LowHP',
                    'key': self.cfg['lowhp_key'],
                    'command': {'action': 'tap', 'key': self.cfg['lowhp_key']},
                    'reason': self.last_reason,
                }
            rem_ms = int((self._lowhp_next_at - t) * 1000)
            self.last_reason = f'lowhp_cooldown_remaining_ms={rem_ms}'

        # 2. 次高緊急優先：目標讀條自動斷法（需有目標且自身未在讀條）
        if self.cfg['interrupt_enabled'] and interrupt_matched:
            if not has_target:
                self.last_reason = 'interrupt_blocked_no_target'
                return None
            if is_casting:
                self.last_reason = 'interrupt_blocked_self_casting'
                return None
            if t >= self._interrupt_next_at:
                self._interrupt_next_at = t + self.cfg['interrupt_cooldown_ms'] / 1000.0
                self.last_reason = 'reflex_preempted_by=Interrupt'
                return {
                    'kind': 'interrupt',
                    'source_node': 'Reflex_Interrupt',
                    'key': self.cfg['interrupt_key'],
                    'command': {'action': 'tap', 'key': self.cfg['interrupt_key']},
                    'reason': self.last_reason,
                }
            rem_ms = int((self._interrupt_next_at - t) * 1000)
            self.last_reason = f'interrupt_cooldown_remaining_ms={rem_ms}'
            return None

        if not (self.cfg['lowhp_enabled'] and lowhp_matched):
            self.last_reason = 'idle'
        return None
