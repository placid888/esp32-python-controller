"""Player cast-bar visual guard to avoid interrupting casts/channels."""
import copy
import profile_store as store

CAST_GUARD_MODES = ('dark', 'brightness', 'color')
DEFAULT_CAST_GUARD = {
    'enabled': False,
    'x': 680,
    'y': 738,
    'mode': 'dark',
    'threshold': 85,
    'r': 255,
    'g': 180,
    'b': 0,
    'tolerance': 30,
    'sample_mode': '5x5',
    'match_ratio': 0.50,
    'allow_keys': '',
}


def _normalize_allow_keys(raw) -> str:
    if raw is None:
        return ''
    if not isinstance(raw, str):
        raise ValueError('容許穿插鍵必須為字串（例如 2 或 2,5，留空代表全部暫停）')
    cleaned = []
    for ch in raw.replace(',', '').replace(' ', ''):
        if ch not in '1234567890':
            raise ValueError('容許穿插鍵僅接受數字鍵 1–0（可用逗號分隔）')
        if ch not in cleaned:
            cleaned.append(ch)
    return ','.join(cleaned)


def allow_key_set(cfg: dict) -> set[str]:
    if not isinstance(cfg, dict):
        return set()
    raw = cfg.get('allow_keys', '')
    if not raw:
        return set()
    return {k for k in str(raw).split(',') if k}


def validate(raw=None) -> dict:
    """Validate and normalize cast_guard settings."""
    merged = copy.deepcopy(DEFAULT_CAST_GUARD)
    if isinstance(raw, dict):
        merged.update(raw)
    elif raw is not None:
        raise ValueError('cast_guard 必須是物件')

    if type(merged['enabled']) is not bool:
        raise ValueError('施法防打斷 enabled 必須是布林值')
    for k in ('x', 'y', 'threshold', 'r', 'g', 'b', 'tolerance'):
        if type(merged[k]) is not int:
            raise ValueError(f'施法防打斷 {k} 必須是整數')
    if not -100000 <= merged['x'] <= 100000 or not -100000 <= merged['y'] <= 100000:
        raise ValueError('施法防打斷座標超出範圍 (-100000..100000)')
    for k in ('threshold', 'r', 'g', 'b', 'tolerance'):
        if not 0 <= merged[k] <= 255:
            raise ValueError(f'施法防打斷 {k} 範圍需為 0–255')
    if merged['mode'] not in CAST_GUARD_MODES:
        raise ValueError('未知的施法防打斷模式')
    if merged['sample_mode'] not in ('single_pixel', '3x3', '5x5'):
        raise ValueError('施法防打斷 sample_mode 必須為 single_pixel / 3x3 / 5x5')
    ratio = merged['match_ratio']
    if type(ratio) not in (int, float) or not 0 < float(ratio) <= 1:
        raise ValueError('施法防打斷 match_ratio 需介於 (0, 1]')
    merged['match_ratio'] = round(float(ratio), 3)
    merged['allow_keys'] = _normalize_allow_keys(merged['allow_keys'])
    return merged


def load(config_path) -> dict:
    try:
        active = store.active(config_path)
        return validate(active.get('cast_guard'))
    except Exception:
        return copy.deepcopy(DEFAULT_CAST_GUARD)


def save(config_path, cfg: dict) -> dict:
    clean = validate(cfg)
    store.update_active(config_path, {'cast_guard': clean})
    return clean


def pixel_matches(rgb, cfg: dict) -> bool:
    r, g, b = rgb
    mode = cfg['mode']
    if mode == 'dark':
        return (r + g + b) / 3.0 < cfg['threshold']
    if mode == 'brightness':
        return (r + g + b) / 3.0 > cfg['threshold']
    if mode == 'color':
        tol = cfg['tolerance']
        return (
            abs(r - cfg['r']) <= tol
            and abs(g - cfg['g']) <= tol
            and abs(b - cfg['b']) <= tol
        )
    raise ValueError('未知的施法防打斷模式')


def sample_cast_guard(vision, cfg: dict):
    """Sample player cast-bar point and return (is_casting, detail)."""
    size = {'single_pixel': 1, '3x3': 3, '5x5': 5}[cfg.get('sample_mode', '5x5')]
    pixels = vision.get_region_rgb(cfg['x'], cfg['y'], size)
    hits = sum(pixel_matches(rgb, cfg) for rgb in pixels)
    ratio = hits / max(len(pixels), 1)
    center = pixels[len(pixels) // 2]
    matched = ratio >= cfg.get('match_ratio', 0.50)
    return matched, {
        'actual_rgb': [int(center[0]), int(center[1]), int(center[2])],
        'brightness': round(sum(center) / 3.0, 1),
        'matching_pixels': hits,
        'total_pixels': len(pixels),
        'ratio': round(ratio, 3),
        'mode': cfg['mode'],
        'threshold': cfg['threshold'],
    }
