"""Pure-NumPy visual detector for native WoW Target Frame Hunter's Mark debuff icon."""
from pathlib import Path
import time
import numpy as np
from PIL import Image

DEFAULT_TEMPLATE_PATH = Path(__file__).resolve().parent / 'assets' / 'hunters_mark_template.png'
DEFAULT_ICON_ROI = '1095,642,320,80'
DEFAULT_ICON_SIZE = 32
DEFAULT_ICON_THRESHOLD = 0.72
MIN_R_NCC = 0.45


def parse_icon_roi(raw):
    """解析並驗證 'L,T,W,H' 字串或 4 元整數序列。"""
    if isinstance(raw, str):
        parts = [p.strip() for p in raw.split(',')]
        if len(parts) != 4 or any(not p for p in parts):
            raise ValueError('目標減益圖示區格式需為 L,T,W,H（例如 1095,642,320,80）')
        try:
            vals = [int(p) for p in parts]
        except ValueError as exc:
            raise ValueError('目標減益圖示區座標與寬高必須為整數') from exc
    elif isinstance(raw, (tuple, list)) and len(raw) == 4:
        if any(type(v) is not int for v in raw):
            raise ValueError('目標減益圖示區座標與寬高必須為整數')
        vals = list(raw)
    else:
        raise ValueError('目標減益圖示區格式需為 L,T,W,H')
    left, top, width, height = vals
    if not -100000 <= left <= 100000 or not -100000 <= top <= 100000:
        raise ValueError('目標減益圖示區 L/T 超出範圍 (-100000..100000)')
    if not 16 <= width <= 1920 or not 16 <= height <= 1080:
        raise ValueError('目標減益圖示區寬度需為 16..1920、高度需為 16..1080')
    return (left, top, width, height)


def format_icon_roi(roi):
    """將 ROI 正規化為 'L,T,W,H' 字串。"""
    left, top, width, height = parse_icon_roi(roi)
    return f'{left},{top},{width},{height}'


def box_sum(img2d, th, tw):
    """使用 float64 2D 積分圖計算 (H-th+1, W-tw+1) 滑動視窗總和。"""
    h, w = img2d.shape
    cs = np.zeros((h + 1, w + 1), dtype=np.float64)
    np.cumsum(img2d, axis=0, out=cs[1:, 1:], dtype=np.float64)
    np.cumsum(cs[1:, 1:], axis=1, out=cs[1:, 1:], dtype=np.float64)
    return cs[th:, tw:] - cs[:-th, tw:] - cs[th:, :-tw] + cs[:-th, :-tw]


def _prepare_scale(cropped_im, size):
    """預建指定像素大小的 float32 模板與零均值單位長度 R 通道向量。"""
    resized = cropped_im.resize((size, size), Image.Resampling.BILINEAR)
    tpl_f = np.asarray(resized, dtype=np.float32)
    tr = tpl_f[:, :, 0]
    tr0 = tr - tr.mean()
    tr_norm = float(np.sqrt(np.sum(tr0 * tr0)))
    tr_hat = tr0 / max(tr_norm, 1e-6)
    sub_idx = np.linspace(0, size - 1, 8, dtype=np.intp)
    t_sub = tpl_f[np.ix_(sub_idx, sub_idx)]
    return {
        'size': size,
        'tpl_f': tpl_f,
        'tr_hat': tr_hat,
        'sub_idx': sub_idx,
        't_sub': t_sub,
    }


def _score_patch(patch_rgb, scale_entry):
    """計算單一視窗與指定尺度模板的混合相似度（R-NCC + RGB MAE 色差）。"""
    p = patch_rgb.astype(np.float32, copy=False)
    pr = p[:, :, 0]
    pr0 = pr - pr.mean()
    pr_norm = float(np.sqrt(np.sum(pr0 * pr0)))
    r_ncc = float(np.sum(pr0 * scale_entry['tr_hat']) / pr_norm) if pr_norm > 1e-3 else 0.0
    mae = float(np.mean(np.abs(p - scale_entry['tpl_f'])))
    color_sim = max(0.0, 1.0 - mae / 110.0)
    score = 0.55 * max(0.0, r_ncc) + 0.45 * color_sim
    return score, r_ncc, color_sim, mae


class MarkIconDetector:
    """純 NumPy 獵人印記原生目標減益圖示偵測器。"""

    def __init__(
        self,
        roi=DEFAULT_ICON_ROI,
        icon_size=DEFAULT_ICON_SIZE,
        threshold=DEFAULT_ICON_THRESHOLD,
        template_path=None,
        tex_inset=0.05,
    ):
        self.roi = parse_icon_roi(roi)
        self.roi_str = format_icon_roi(self.roi)
        if type(icon_size) is not int or not 16 <= icon_size <= 64:
            raise ValueError('獵人印記圖示像素大小需為 16..64 的整數')
        if type(threshold) not in (int, float) or not 0.35 <= float(threshold) <= 0.98:
            raise ValueError('獵人印記圖示門檻需介於 0.35..0.98')
        if type(tex_inset) not in (int, float) or not 0.0 <= float(tex_inset) < 0.25:
            raise ValueError('模板內縮比例需介於 0.0..0.24')

        self.icon_size = icon_size
        self.threshold = float(threshold)
        tpl_file = Path(template_path) if template_path is not None else DEFAULT_TEMPLATE_PATH
        if not tpl_file.is_file():
            raise FileNotFoundError(f'找不到獵人印記模板圖檔：{tpl_file}')
        with Image.open(tpl_file) as im:
            rgb_im = im.convert('RGB')
            w, h = rgb_im.size
            if w < 16 or h < 16:
                raise ValueError(f'獵人印記模板尺寸過小：{w}x{h}')
            pad_x = int(round(w * float(tex_inset)))
            pad_y = int(round(h * float(tex_inset)))
            if w - 2 * pad_x < 12 or h - 2 * pad_y < 12:
                raise ValueError('模板內縮後尺寸過小')
            cropped = rgb_im.crop((pad_x, pad_y, w - pad_x, h - pad_y))
            self.template_path = str(tpl_file)
            self.primary = _prepare_scale(cropped, icon_size)
            self.fallbacks = [
                _prepare_scale(cropped, s)
                for s in (icon_size - 2, icon_size + 2)
                if 14 <= s <= 64
            ]

    def match_rgb(self, roi_rgb):
        """在 (H, W, 3) RGB 陣列中搜尋獵人印記圖示。"""
        arr = np.asarray(roi_rgb)
        th = tw = self.icon_size
        if arr.ndim != 3 or arr.shape[2] != 3:
            raise ValueError('roi_rgb 必須為 (H, W, 3) 陣列')
        rh, rw, _ = arr.shape
        if rh < th or rw < tw:
            return False, self._build_detail(
                score=0.0, r_ncc=0.0, color_sim=0.0, mae=255.0,
                pos=None, matched_size=th, candidates=0,
            )

        # 第 1 階段：2x 降採樣積分圖色彩＋紅色變異數預篩，快速排除地形與純色血條
        sub = arr[::2, ::2].astype(np.float64)
        sth, stw = max(1, th // 2), max(1, tw // 2)
        if sub.shape[0] < sth or sub.shape[1] < stw:
            return False, self._build_detail(
                score=0.0, r_ncc=0.0, color_sim=0.0, mae=255.0,
                pos=None, matched_size=th, candidates=0,
            )
        area = float(sth * stw)
        sr = sub[:, :, 0]
        r_m = box_sum(sr, sth, stw) / area
        g_m = box_sum(sub[:, :, 1], sth, stw) / area
        b_m = box_sum(sub[:, :, 2], sth, stw) / area
        r_var = (box_sum(sr * sr, sth, stw) / area) - (r_m * r_m)
        cand = (r_m >= 52.0) & (g_m <= 58.0) & ((r_m - g_m) >= 42.0) & (b_m <= 88.0) & (r_var >= 500.0)
        ys_c, xs_c = np.where(cand)
        cand_count = int(len(ys_c))
        if cand_count == 0:
            return False, self._build_detail(
                score=0.0, r_ncc=0.0, color_sim=0.0, mae=255.0,
                pos=None, matched_size=th, candidates=0,
            )

        max_y, max_x = rh - th, rw - tw
        ys = np.minimum(ys_c * 2, max_y)
        xs = np.minimum(xs_c * 2, max_x)

        # 第 2 階段：候選點多時以 8x8 向量化 RGB MAE 挑出前 12 名
        if len(ys) > 36:
            idx = self.primary['sub_idx']
            t_sub = self.primary['t_sub']
            gy = ys[:, None, None] + idx[None, :, None]
            gx = xs[:, None, None] + idx[None, None, :]
            patches = arr[gy, gx].astype(np.float32)
            mae_coarse = np.mean(np.abs(patches - t_sub[None, :, :, :]), axis=(1, 2, 3))
            top_k = np.argsort(mae_coarse)[:12]
            ys = ys[top_k]
            xs = xs[top_k]

        arr_f = arr.astype(np.float32, copy=False)
        coarse = []
        for yy, xx in zip(ys.tolist(), xs.tolist()):
            sc, _, _, _ = _score_patch(arr_f[yy:yy + th, xx:xx + tw], self.primary)
            coarse.append((sc, yy, xx))
        coarse.sort(reverse=True)

        best = None  # (score, r_ncc, color_sim, mae, x, y, size)
        visited = set()
        for _, cy, cx in coarse[:2]:
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    yy, xx = cy + dy, cx + dx
                    if 0 <= yy <= max_y and 0 <= xx <= max_x and (yy, xx) not in visited:
                        visited.add((yy, xx))
                        sc, rn, cs, mae = _score_patch(arr_f[yy:yy + th, xx:xx + tw], self.primary)
                        if best is None or sc > best[0]:
                            best = (sc, rn, cs, mae, xx, yy, th)

        # 第 3 階段：介於 0.48..threshold 時以 ±2px 尺度微調補救微幅 UI 縮放誤差
        if best is not None and 0.48 <= best[0] < self.threshold:
            bx, by = best[4], best[5]
            for entry in self.fallbacks:
                sz = entry['size']
                if rh < sz or rw < sz:
                    continue
                cy = by + (th - sz) // 2
                cx = bx + (th - sz) // 2
                m_y, m_x = rh - sz, rw - sz
                for dy in (-1, 0, 1):
                    for dx in (-1, 0, 1):
                        yy = max(0, min(m_y, cy + dy))
                        xx = max(0, min(m_x, cx + dx))
                        sc, rn, cs, mae = _score_patch(arr_f[yy:yy + sz, xx:xx + sz], entry)
                        if sc > best[0]:
                            best = (sc, rn, cs, mae, xx, yy, sz)

        sc, rn, cs, mae, bx, by, m_sz = best
        matched = bool(sc >= self.threshold and rn >= MIN_R_NCC)
        return matched, self._build_detail(
            score=sc, r_ncc=rn, color_sim=cs, mae=mae,
            pos=[bx, by], matched_size=m_sz, candidates=cand_count,
        )

    def _build_detail(self, *, score, r_ncc, color_sim, mae, pos, matched_size, candidates):
        return {
            'mode': 'debuff_icon',
            'icon_score': round(float(score), 4),
            'icon_r_ncc': round(float(r_ncc), 4),
            'icon_color_sim': round(float(color_sim), 4),
            'icon_mae': round(float(mae), 1),
            'icon_pos': pos,
            'icon_size': matched_size,
            'icon_threshold': self.threshold,
            'icon_candidates': candidates,
            'icon_roi': self.roi_str,
        }

    def detect(self, vision):
        """從 GameVision 擷取目標減益區並執行印記圖示偵測。"""
        t0 = time.perf_counter()
        rgb = vision.grab_roi_rgb(*self.roi)
        matched, detail = self.match_rgb(rgb)
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        pos = detail.get('icon_pos')
        detail['icon_screen_pos'] = (
            [self.roi[0] + pos[0], self.roi[1] + pos[1]] if pos is not None else None
        )
        detail['icon_elapsed_ms'] = round(elapsed_ms, 2)
        detail['matched_by'] = 'debuff_icon' if matched else 'none'
        return matched, detail
