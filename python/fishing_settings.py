"""Load and save per-profile auto-fishing settings via profile_store."""
import hid_keys
import profile_store as store

DEFAULTS = {
    'cast_key': '-',
    'cast_pos': '',
    'interact_key': '',
    'max_casts': 50,
    'sensitivity': 2.8,
    'wait_start': 4.0,
    'min_bobber_score': 8.0,
    'lure_key': '',
    'lure_interval_min': 10.0,
    'water_roi': '',
}


def validate(raw):
    cfg = dict(DEFAULTS)
    if isinstance(raw, dict):
        cfg.update(raw)
    cast_key = str(cfg.get('cast_key', '')).strip()
    cast_pos = str(cfg.get('cast_pos', '')).strip()
    interact_key = str(cfg.get('interact_key', '')).strip()
    lure_key = str(cfg.get('lure_key', '')).strip()
    water_roi = str(cfg.get('water_roi', '')).strip()

    # 按鍵會原樣送給韌體解析，先用與韌體相同的規則檢查（空白代表不使用）
    if cast_key:
        cast_key = hid_keys.validate_hid_key_spec(cast_key, '甩竿按鍵')
    if interact_key:
        interact_key = hid_keys.validate_hid_key_spec(interact_key, '互動按鍵')
    if lure_key:
        lure_key = hid_keys.validate_hid_key_spec(lure_key, '魚餌按鍵')

    if cast_pos:
        parts = [p.strip() for p in cast_pos.split(',')]
        if len(parts) != 2:
            raise ValueError('圖示座標格式應為 X,Y（例：1280,960）')
        int(parts[0])
        int(parts[1])
    if water_roi:
        parts = [p.strip() for p in water_roi.split(',')]
        if len(parts) != 4:
            raise ValueError('自訂水面區格式應為 left,top,width,height（例：690,150,730,370）')
        l, t, w, h = (int(p) for p in parts)
        if w < 60 or h < 60:
            raise ValueError('自訂水面區寬高至少需 60 像素')

    raw_casts = str(cfg.get('max_casts', 50)).strip()
    if raw_casts in ('無限', '無限次', '∞', 'inf', 'unlimited'):
        max_casts = 0
    else:
        max_casts = int(raw_casts)
    if not 0 <= max_casts <= 9999:
        raise ValueError('釣魚次數需在 1–9999 之間，或設為 0 代表無限次')
    sensitivity = float(cfg.get('sensitivity', 2.8))
    if not 1.0 <= sensitivity <= 10.0:
        raise ValueError('水花靈敏度需在 1.0–10.0 之間')
    wait_start = float(cfg.get('wait_start', 4.0))
    if not 0.0 <= wait_start <= 60.0:
        raise ValueError('啟動倒數需在 0–60 秒之間')
    min_bobber_score = float(cfg.get('min_bobber_score', 8.0))
    if not 0.0 <= min_bobber_score <= 200.0:
        raise ValueError('最低浮標分數需在 0–200 之間')
    lure_interval_min = float(cfg.get('lure_interval_min', 10.0))
    if not 0.5 <= lure_interval_min <= 120.0:
        raise ValueError('魚餌間隔需在 0.5–120 分鐘之間')

    return {
        'cast_key': cast_key,
        'cast_pos': cast_pos,
        'interact_key': interact_key,
        'max_casts': max_casts,
        'sensitivity': round(sensitivity, 2),
        'wait_start': round(wait_start, 1),
        'min_bobber_score': round(min_bobber_score, 1),
        'lure_key': lure_key,
        'lure_interval_min': round(lure_interval_min, 1),
        'water_roi': water_roi,
    }


def load(config_path):
    try:
        profile = store.active(config_path)
        return validate(profile.get('fishing_settings', {}))
    except Exception:
        return dict(DEFAULTS)


def save(config_path, settings):
    clean = validate(settings)
    store.update_active(config_path, {'fishing_settings': clean})
    return clean
