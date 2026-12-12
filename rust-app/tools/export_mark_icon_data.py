"""匯出獵人印記圖示偵測（mark_icon.py）的模板與 Python 對照答案。

- data/mark_icon_template.json：原始模板 RGB（執行時內嵌，Rust 不需要 PNG 解碼）
- data/mark_icon_golden.json：PIL 縮放後模板、合成 ROI 的 match_rgb 結果（只給測試用）
用法：python rust-app/tools/export_mark_icon_data.py
"""
import base64
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
PY = ROOT / 'python'
sys.path.insert(0, str(PY))

import mark_icon as M  # noqa: E402

DATA = Path(__file__).resolve().parents[1] / 'data'
SIZES = (14, 16, 30, 32, 34, 47, 49, 50, 64, 66)


def b64(arr):
    return base64.b64encode(np.ascontiguousarray(arr, dtype=np.uint8).tobytes()).decode('ascii')


def paste_icon(bg, size, x, y, noise_rng, noise=0):
    """把縮放後的模板貼到背景上，可加少量雜訊（模擬遊戲畫面）。"""
    with Image.open(M.DEFAULT_TEMPLATE_PATH) as im:
        icon = np.asarray(im.convert('RGB').resize((size, size), Image.Resampling.BILINEAR), dtype=np.int16)
    if noise:
        icon = icon + noise_rng.integers(-noise, noise + 1, icon.shape)
    bg[y:y + size, x:x + size] = np.clip(icon, 0, 255)
    return bg


def main():
    with Image.open(M.DEFAULT_TEMPLATE_PATH) as im:
        rgb = im.convert('RGB')
        w, h = rgb.size
        raw = np.asarray(rgb, dtype=np.uint8)
    (DATA / 'mark_icon_template.json').write_text(
        json.dumps({'width': w, 'height': h, 'rgb_b64': b64(raw)}), encoding='utf-8')

    det = M.MarkIconDetector()
    with Image.open(M.DEFAULT_TEMPLATE_PATH) as im:
        rgb_im = im.convert('RGB')
        pad_x = int(round(w * 0.05))
        pad_y = int(round(h * 0.05))
        cropped = rgb_im.crop((pad_x, pad_y, w - pad_x, h - pad_y))
    templates = []
    for s in SIZES:
        arr = np.asarray(cropped.resize((s, s), Image.Resampling.BILINEAR), dtype=np.uint8)
        templates.append({'size': s, 'rgb_b64': b64(arr)})

    rng = np.random.default_rng(20261212)
    cases = []

    def add(name, roi_rgb, icon_size=32, threshold=0.72):
        d = M.MarkIconDetector(icon_size=icon_size, threshold=threshold)
        matched, detail = d.match_rgb(roi_rgb)
        cases.append({
            'name': name, 'width': int(roi_rgb.shape[1]), 'height': int(roi_rgb.shape[0]),
            'icon_size': icon_size, 'threshold': threshold, 'rgb_b64': b64(roi_rgb),
            'matched': bool(matched), 'score': detail['icon_score'], 'r_ncc': detail['icon_r_ncc'],
            'color_sim': detail['icon_color_sim'], 'mae': detail['icon_mae'], 'pos': detail['icon_pos'],
            'size': detail['icon_size'], 'candidates': detail['icon_candidates'],
        })

    # 1. 深色背景＋32px 圖示（正常命中）
    bg = rng.integers(10, 40, (80, 200, 3)).astype(np.int16)
    add('dark_bg_icon32', paste_icon(bg, 32, 57, 21, rng, 6).astype(np.uint8))
    # 2. 圖示實際是 34px（測 ±2px 尺度補救）
    bg = rng.integers(10, 40, (80, 200, 3)).astype(np.int16)
    add('icon34_scale_fallback', paste_icon(bg, 34, 120, 30, rng, 10).astype(np.uint8))
    # 3. 紅色雜訊（大量候選，走 8x8 預篩挑前 12 名），沒有圖示
    bg = np.zeros((80, 200, 3), dtype=np.int16)
    bg[:, :, 0] = rng.integers(40, 200, (80, 200))
    bg[:, :, 1] = rng.integers(0, 40, (80, 200))
    bg[:, :, 2] = rng.integers(0, 60, (80, 200))
    add('red_noise_no_icon', bg.astype(np.uint8))
    # 4. 紅色雜訊中有圖示
    add('red_noise_with_icon', paste_icon(bg.copy(), 32, 10, 40, rng, 4).astype(np.uint8))
    # 5. 全黑（沒有候選）
    add('all_black', np.zeros((60, 120, 3), dtype=np.uint8))
    # 6. ROI 比圖示小
    add('too_small', rng.integers(0, 255, (20, 20, 3)).astype(np.uint8))
    # 7. 其他尺寸與門檻
    bg = rng.integers(10, 50, (70, 160, 3)).astype(np.int16)
    add('icon24_size24', paste_icon(bg, 24, 33, 12, rng, 5).astype(np.uint8), icon_size=24, threshold=0.6)
    bg = rng.integers(20, 60, (90, 180, 3)).astype(np.int16)
    add('icon48_high_threshold', paste_icon(bg, 48, 90, 20, rng, 30).astype(np.uint8), icon_size=48, threshold=0.95)

    (DATA / 'mark_icon_golden.json').write_text(json.dumps({
        'crop': [pad_x, pad_y, w - pad_x, h - pad_y],
        'templates': templates, 'cases': cases,
        'roi_cases': [[r, M.format_icon_roi(r) if ok else None] for r, ok in (
            ('1095,642,320,80', True), (' 1,2,16,16 ', True), ('1,2,3', False), ('a,b,c,d', False),
            ('0,0,15,40', False), ('0,0,1921,40', False), ('-100001,0,40,40', False), ('0,0,1920,1080', True))],
    }, ensure_ascii=False), encoding='utf-8')
    print('templates', len(templates), 'cases', [(c['name'], c['matched'], c['score'], c['pos'], c['size'], c['candidates']) for c in cases])


if __name__ == '__main__':
    main()
