//! 獵人印記原生目標減益圖示偵測（移植 Python `mark_icon.py`）。
//!
//! - 模板圖 `python/assets/hunters_mark_template.png` 由 `tools/export_mark_icon_data.py` 轉成
//!   `data/mark_icon_template.json` 內嵌，執行時不需要 PNG 解碼
//! - 模板縮放照 Pillow `Image.resize(BILINEAR)` 的定點演算法實作，縮放結果與 Python 逐像素相同
//! - 比對流程與 Python 相同：2 倍降採樣積分圖預篩 → 候選多時 8×8 MAE 取前 12 名 → R 通道 NCC＋RGB 色差 →
//!   分數介於 0.48 與門檻之間時以 ±2px 尺度補救

use serde::Deserialize;
use std::sync::OnceLock;

pub const DEFAULT_ICON_ROI: &str = "1095,642,320,80";
pub const DEFAULT_ICON_SIZE: u32 = 32;
pub const DEFAULT_ICON_THRESHOLD: f64 = 0.72;
const MIN_R_NCC: f64 = 0.45;
const TEX_INSET: f64 = 0.05;

/// 解析並驗證 `L,T,W,H` 字串（與 Python `parse_icon_roi` 相同的範圍與訊息）
pub fn parse_icon_roi(raw: &str) -> Result<(i32, i32, i32, i32), String> {
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.len() != 4 || parts.iter().any(|p| p.is_empty()) {
        return Err("目標減益圖示區格式需為 L,T,W,H（例如 1095,642,320,80）".to_owned());
    }
    let mut vals = [0i32; 4];
    for (i, p) in parts.iter().enumerate() {
        vals[i] = p
            .parse::<i32>()
            .map_err(|_| "目標減益圖示區座標與寬高必須為整數".to_owned())?;
    }
    let [left, top, width, height] = vals;
    if !(-100_000..=100_000).contains(&left) || !(-100_000..=100_000).contains(&top) {
        return Err("目標減益圖示區 L/T 超出範圍 (-100000..100000)".to_owned());
    }
    if !(16..=1920).contains(&width) || !(16..=1080).contains(&height) {
        return Err("目標減益圖示區寬度需為 16..1920、高度需為 16..1080".to_owned());
    }
    Ok((left, top, width, height))
}

pub fn format_icon_roi(raw: &str) -> Result<String, String> {
    let (l, t, w, h) = parse_icon_roi(raw)?;
    Ok(format!("{},{},{},{}", l, t, w, h))
}

/// 驗證圖示大小與門檻（Python `MarkIconDetector.__init__` / `mark_settings`）
pub fn validate_icon_params(icon_size: u32, threshold: f64) -> Result<(), String> {
    if !(16..=64).contains(&icon_size) {
        return Err("獵人印記圖示像素大小需為 16..64 的整數".to_owned());
    }
    if !(0.35..=0.98).contains(&threshold) {
        return Err("獵人印記圖示門檻需介於 0.35..0.98".to_owned());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 內嵌模板與 base64
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct TemplateFile {
    width: usize,
    height: usize,
    rgb_b64: String,
}

pub(crate) fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a') as u32 + 26),
            b'0'..=b'9' => Some((c - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut acc = 0u32;
        let mut n = 0;
        for &c in chunk {
            if c == b'=' {
                break;
            }
            acc = (acc << 6) | val(c).ok_or("base64 字元無效")?;
            n += 1;
        }
        match n {
            4 => out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]),
            3 => {
                acc <<= 6;
                out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8]);
            }
            2 => {
                acc <<= 12;
                out.push((acc >> 16) as u8);
            }
            0 => {}
            _ => return Err("base64 長度無效".to_owned()),
        }
    }
    Ok(out)
}

/// 單純的 RGB 影像（列優先，每像素 3 bytes）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbImage {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl RgbImage {
    fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> RgbImage {
        let mut data = Vec::with_capacity((x1 - x0) * (y1 - y0) * 3);
        for y in y0..y1 {
            let row = (y * self.width + x0) * 3;
            data.extend_from_slice(&self.data[row..row + (x1 - x0) * 3]);
        }
        RgbImage { width: x1 - x0, height: y1 - y0, data }
    }
}

fn template() -> &'static RgbImage {
    static TPL: OnceLock<RgbImage> = OnceLock::new();
    TPL.get_or_init(|| {
        let f: TemplateFile = serde_json::from_str(include_str!("../data/mark_icon_template.json"))
            .expect("內嵌 mark_icon_template.json 格式錯誤");
        let data = b64_decode(&f.rgb_b64).expect("內嵌獵人印記模板 base64 錯誤");
        assert_eq!(data.len(), f.width * f.height * 3, "獵人印記模板尺寸不符");
        RgbImage { width: f.width, height: f.height, data }
    })
}

/// Python `round()`（四捨六入五成雙）
fn py_round(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        (r - x.signum()) as i64
    } else {
        r as i64
    }
}

fn cropped_template() -> RgbImage {
    let t = template();
    let pad_x = py_round(t.width as f64 * TEX_INSET) as usize;
    let pad_y = py_round(t.height as f64 * TEX_INSET) as usize;
    t.crop(pad_x, pad_y, t.width - pad_x, t.height - pad_y)
}

// ---------------------------------------------------------------------------
// Pillow BILINEAR 縮放（libImaging/Resample.c，8 bpc 定點版）
// ---------------------------------------------------------------------------

const PRECISION_BITS: u32 = 32 - 8 - 2;

fn bilinear_filter(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        1.0 - x
    } else {
        0.0
    }
}

/// 回傳每個輸出位置的 (xmin, 係數)
fn precompute_coeffs(in_size: usize, out_size: usize) -> Vec<(usize, Vec<i64>)> {
    let scale = in_size as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = 1.0 * filterscale;
    let ss = 1.0 / filterscale;
    (0..out_size)
        .map(|xx| {
            let center = (xx as f64 + 0.5) * scale;
            let xmin = ((center - support + 0.5) as i64).max(0) as usize;
            let xmax = ((center + support + 0.5) as i64).min(in_size as i64) as usize - xmin;
            let mut k: Vec<f64> = (0..xmax)
                .map(|x| bilinear_filter((x as f64 + xmin as f64 - center + 0.5) * ss))
                .collect();
            let ww: f64 = k.iter().sum();
            if ww != 0.0 {
                for v in &mut k {
                    *v /= ww;
                }
            }
            let fixed = k
                .iter()
                .map(|&v| {
                    let scaled = v * (1u64 << PRECISION_BITS) as f64;
                    if v < 0.0 {
                        (-0.5 + scaled) as i64
                    } else {
                        (0.5 + scaled) as i64
                    }
                })
                .collect();
            (xmin, fixed)
        })
        .collect()
}

fn clip8(v: i64) -> u8 {
    if v >= (1i64 << PRECISION_BITS) << 8 {
        255
    } else if v <= 0 {
        0
    } else {
        (v >> PRECISION_BITS) as u8
    }
}

/// 與 Pillow `Image.resize((w, h), BILINEAR)` 逐像素相同（先水平、後垂直）
pub fn pil_resize_bilinear(src: &RgbImage, out_w: usize, out_h: usize) -> RgbImage {
    let mut cur = src.clone();
    if out_w != cur.width {
        let coeffs = precompute_coeffs(cur.width, out_w);
        let mut data = vec![0u8; out_w * cur.height * 3];
        for y in 0..cur.height {
            for (xx, (xmin, k)) in coeffs.iter().enumerate() {
                for c in 0..3 {
                    let mut ss: i64 = 1 << (PRECISION_BITS - 1);
                    for (x, &kv) in k.iter().enumerate() {
                        ss += cur.data[(y * cur.width + xmin + x) * 3 + c] as i64 * kv;
                    }
                    data[(y * out_w + xx) * 3 + c] = clip8(ss);
                }
            }
        }
        cur = RgbImage { width: out_w, height: cur.height, data };
    }
    if out_h != cur.height {
        let coeffs = precompute_coeffs(cur.height, out_h);
        let mut data = vec![0u8; cur.width * out_h * 3];
        for (yy, (ymin, k)) in coeffs.iter().enumerate() {
            for x in 0..cur.width {
                for c in 0..3 {
                    let mut ss: i64 = 1 << (PRECISION_BITS - 1);
                    for (y, &kv) in k.iter().enumerate() {
                        ss += cur.data[((ymin + y) * cur.width + x) * 3 + c] as i64 * kv;
                    }
                    data[(yy * cur.width + x) * 3 + c] = clip8(ss);
                }
            }
        }
        cur = RgbImage { width: cur.width, height: out_h, data };
    }
    cur
}

// ---------------------------------------------------------------------------
// 偵測器
// ---------------------------------------------------------------------------

struct ScaleEntry {
    size: usize,
    tpl: Vec<f64>,
    tr_hat: Vec<f64>,
    sub_idx: [usize; 8],
    t_sub: Vec<f64>,
}

fn linspace_idx(size: usize) -> [usize; 8] {
    // numpy.linspace(0, size-1, 8, dtype=intp)：arange * step，最後一個等於終點，再截斷成整數
    let step = (size as f64 - 1.0) / 7.0;
    let mut out = [0usize; 8];
    for (i, v) in out.iter_mut().enumerate() {
        let f = if i == 7 { size as f64 - 1.0 } else { i as f64 * step };
        *v = f as usize;
    }
    out
}

fn prepare_scale(cropped: &RgbImage, size: usize) -> ScaleEntry {
    let resized = pil_resize_bilinear(cropped, size, size);
    let tpl: Vec<f64> = resized.data.iter().map(|&v| v as f64).collect();
    let tr: Vec<f64> = tpl.iter().step_by(3).copied().collect();
    let mean = tr.iter().sum::<f64>() / tr.len() as f64;
    let tr0: Vec<f64> = tr.iter().map(|v| v - mean).collect();
    let norm = tr0.iter().map(|v| v * v).sum::<f64>().sqrt();
    let tr_hat = tr0.iter().map(|v| v / norm.max(1e-6)).collect();
    let sub_idx = linspace_idx(size);
    let mut t_sub = Vec::with_capacity(8 * 8 * 3);
    for &yy in &sub_idx {
        for &xx in &sub_idx {
            let o = (yy * size + xx) * 3;
            t_sub.extend_from_slice(&tpl[o..o + 3]);
        }
    }
    ScaleEntry { size, tpl, tr_hat, sub_idx, t_sub }
}

/// 單一視窗的混合相似度：(score, r_ncc, color_sim, mae)
fn score_patch(roi: &[u8], roi_w: usize, x0: usize, y0: usize, e: &ScaleEntry) -> (f64, f64, f64, f64) {
    let s = e.size;
    let n = (s * s) as f64;
    let mut r_sum = 0.0;
    for y in 0..s {
        for x in 0..s {
            r_sum += roi[((y0 + y) * roi_w + x0 + x) * 3] as f64;
        }
    }
    let r_mean = r_sum / n;
    let (mut dot, mut sq, mut abs_sum) = (0.0, 0.0, 0.0);
    for y in 0..s {
        for x in 0..s {
            let o = ((y0 + y) * roi_w + x0 + x) * 3;
            let t = (y * s + x) * 3;
            let pr0 = roi[o] as f64 - r_mean;
            dot += pr0 * e.tr_hat[y * s + x];
            sq += pr0 * pr0;
            for c in 0..3 {
                abs_sum += (roi[o + c] as f64 - e.tpl[t + c]).abs();
            }
        }
    }
    let pr_norm = sq.sqrt();
    let r_ncc = if pr_norm > 1e-3 { dot / pr_norm } else { 0.0 };
    let mae = abs_sum / (n * 3.0);
    let color_sim = (1.0 - mae / 110.0).max(0.0);
    let score = 0.55 * r_ncc.max(0.0) + 0.45 * color_sim;
    (score, r_ncc, color_sim, mae)
}

/// 2D 滑動視窗總和（float64 積分圖，與 Python `box_sum` 相同）
fn box_sum(img: &[f64], w: usize, h: usize, th: usize, tw: usize) -> (Vec<f64>, usize, usize) {
    let mut cs = vec![0.0f64; (h + 1) * (w + 1)];
    for y in 0..h {
        for x in 0..w {
            cs[(y + 1) * (w + 1) + x + 1] = img[y * w + x] + cs[y * (w + 1) + x + 1];
        }
    }
    for y in 1..=h {
        for x in 1..=w {
            cs[y * (w + 1) + x] += cs[y * (w + 1) + x - 1];
        }
    }
    let (oh, ow) = (h + 1 - th, w + 1 - tw);
    let at = |y: usize, x: usize| cs[y * (w + 1) + x];
    let mut out = Vec::with_capacity(oh * ow);
    for y in 0..oh {
        for x in 0..ow {
            out.push(at(y + th, x + tw) - at(y, x + tw) - at(y + th, x) + at(y, x));
        }
    }
    (out, oh, ow)
}

#[derive(Debug, Clone, PartialEq)]
pub struct IconMatch {
    pub matched: bool,
    pub score: f64,
    pub r_ncc: f64,
    pub color_sim: f64,
    pub mae: f64,
    /// 相對 ROI 左上角的位置
    pub pos: Option<(usize, usize)>,
    pub size: usize,
    pub candidates: usize,
}

impl IconMatch {
    fn none(size: usize) -> Self {
        Self { matched: false, score: 0.0, r_ncc: 0.0, color_sim: 0.0, mae: 255.0, pos: None, size, candidates: 0 }
    }
}

pub struct MarkIconDetector {
    pub roi: (i32, i32, i32, i32),
    pub icon_size: usize,
    pub threshold: f64,
    primary: ScaleEntry,
    fallbacks: Vec<ScaleEntry>,
}

impl MarkIconDetector {
    pub fn new(roi: &str, icon_size: u32, threshold: f64) -> Result<Self, String> {
        let roi = parse_icon_roi(roi)?;
        validate_icon_params(icon_size, threshold)?;
        let cropped = cropped_template();
        let sz = icon_size as usize;
        let fallbacks = [sz.wrapping_sub(2), sz + 2]
            .into_iter()
            .filter(|s| (14..=64).contains(s))
            .map(|s| prepare_scale(&cropped, s))
            .collect();
        Ok(Self { roi, icon_size: sz, threshold, primary: prepare_scale(&cropped, sz), fallbacks })
    }

    pub fn roi_str(&self) -> String {
        format!("{},{},{},{}", self.roi.0, self.roi.1, self.roi.2, self.roi.3)
    }

    /// 在 RGB 陣列（寬 `w`、高 `h`）中搜尋獵人印記圖示（Python `match_rgb`）
    pub fn match_rgb(&self, arr: &[u8], w: usize, h: usize) -> IconMatch {
        let th = self.icon_size;
        if arr.len() < w * h * 3 || h < th || w < th {
            return IconMatch::none(th);
        }
        // 第 1 階段：2 倍降採樣積分圖色彩＋紅色變異數預篩
        let (sh, sw) = (h.div_ceil(2), w.div_ceil(2));
        let (sth, stw) = ((th / 2).max(1), (th / 2).max(1));
        if sh < sth || sw < stw {
            return IconMatch::none(th);
        }
        let mut chans = [vec![0.0f64; sh * sw], vec![0.0f64; sh * sw], vec![0.0f64; sh * sw]];
        for y in 0..sh {
            for x in 0..sw {
                let o = (y * 2 * w + x * 2) * 3;
                for (c, ch) in chans.iter_mut().enumerate() {
                    ch[y * sw + x] = arr[o + c] as f64;
                }
            }
        }
        let area = (sth * stw) as f64;
        let sq: Vec<f64> = chans[0].iter().map(|v| v * v).collect();
        let (rs, oh, ow) = box_sum(&chans[0], sw, sh, sth, stw);
        let (gs, _, _) = box_sum(&chans[1], sw, sh, sth, stw);
        let (bs, _, _) = box_sum(&chans[2], sw, sh, sth, stw);
        let (r2s, _, _) = box_sum(&sq, sw, sh, sth, stw);
        let mut cand: Vec<(usize, usize)> = Vec::new();
        for i in 0..oh * ow {
            let r_m = rs[i] / area;
            let g_m = gs[i] / area;
            let b_m = bs[i] / area;
            let r_var = r2s[i] / area - r_m * r_m;
            if r_m >= 52.0 && g_m <= 58.0 && (r_m - g_m) >= 42.0 && b_m <= 88.0 && r_var >= 500.0 {
                cand.push((i / ow, i % ow));
            }
        }
        let cand_count = cand.len();
        if cand_count == 0 {
            return IconMatch::none(th);
        }
        let (max_y, max_x) = (h - th, w - th);
        let mut pts: Vec<(usize, usize)> =
            cand.iter().map(|&(y, x)| ((y * 2).min(max_y), (x * 2).min(max_x))).collect();

        // 第 2 階段：候選點多時以 8×8 RGB MAE 挑出前 12 名
        if pts.len() > 36 {
            let idx = &self.primary.sub_idx;
            let mut scored: Vec<(f64, usize)> = pts
                .iter()
                .enumerate()
                .map(|(i, &(py, px))| {
                    let mut s = 0.0;
                    let mut t = 0;
                    for &dy in idx {
                        for &dx in idx {
                            let o = ((py + dy) * w + px + dx) * 3;
                            for c in 0..3 {
                                s += (arr[o + c] as f64 - self.primary.t_sub[t]).abs();
                                t += 1;
                            }
                        }
                    }
                    (s, i)
                })
                .collect();
            scored.sort_by(|a, b| a.0.total_cmp(&b.0));
            pts = scored.iter().take(12).map(|&(_, i)| pts[i]).collect();
        }

        let mut coarse: Vec<(f64, usize, usize)> = pts
            .iter()
            .map(|&(yy, xx)| (score_patch(arr, w, xx, yy, &self.primary).0, yy, xx))
            .collect();
        // Python：coarse.sort(reverse=True)，以 (分數, y, x) 由大到小
        coarse.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));

        // (score, r_ncc, color_sim, mae, x, y, size)
        let mut best: Option<(f64, f64, f64, f64, usize, usize, usize)> = None;
        let mut visited = std::collections::HashSet::new();
        for &(_, cy, cx) in coarse.iter().take(2) {
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (yy, xx) = (cy as i64 + dy, cx as i64 + dx);
                    if yy < 0 || xx < 0 || yy > max_y as i64 || xx > max_x as i64 {
                        continue;
                    }
                    let (yy, xx) = (yy as usize, xx as usize);
                    if !visited.insert((yy, xx)) {
                        continue;
                    }
                    let (sc, rn, cs, mae) = score_patch(arr, w, xx, yy, &self.primary);
                    if best.map(|b| sc > b.0).unwrap_or(true) {
                        best = Some((sc, rn, cs, mae, xx, yy, th));
                    }
                }
            }
        }
        let mut best = best.expect("至少有一個候選點");

        // 第 3 階段：0.48 ≤ 分數 < 門檻時以 ±2px 尺度微調
        if best.0 >= 0.48 && best.0 < self.threshold {
            let (bx, by) = (best.4 as i64, best.5 as i64);
            for e in &self.fallbacks {
                let sz = e.size;
                if h < sz || w < sz {
                    continue;
                }
                let off = (th as i64 - sz as i64).div_euclid(2);
                let (cy, cx) = (by + off, bx + off);
                let (m_y, m_x) = ((h - sz) as i64, (w - sz) as i64);
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let yy = (cy + dy).clamp(0, m_y) as usize;
                        let xx = (cx + dx).clamp(0, m_x) as usize;
                        let (sc, rn, cs, mae) = score_patch(arr, w, xx, yy, e);
                        if sc > best.0 {
                            best = (sc, rn, cs, mae, xx, yy, sz);
                        }
                    }
                }
            }
        }
        let (sc, rn, cs, mae, bx, by, m_sz) = best;
        IconMatch {
            matched: sc >= self.threshold && rn >= MIN_R_NCC,
            score: sc,
            r_ncc: rn,
            color_sim: cs,
            mae,
            pos: Some((bx, by)),
            size: m_sz,
            candidates: cand_count,
        }
    }

    /// 從 BGRA 擷取結果（`vision::platform::capture_rect_bgra`）比對
    pub fn match_bgra(&self, bgra: &[u8]) -> IconMatch {
        let (w, h) = (self.roi.2 as usize, self.roi.3 as usize);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for px in bgra.chunks_exact(4).take(w * h) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        self.match_rgb(&rgb, w, h)
    }

    /// 截取螢幕 ROI 後比對，回傳結果與耗時（ms）
    pub fn detect_screen(&self) -> Result<(IconMatch, f64), String> {
        let t0 = std::time::Instant::now();
        let bgra = crate::vision::capture_rect_bgra(self.roi.0, self.roi.1, self.roi.2, self.roi.3)?;
        let m = self.match_bgra(&bgra);
        Ok((m, t0.elapsed().as_secs_f64() * 1000.0))
    }

    /// 測試用的白話摘要（對齊 Python `test_hunter_mark_icon` 的日誌格式）
    pub fn describe(&self, m: &IconMatch, elapsed_ms: f64) -> String {
        let pos = m
            .pos
            .map(|(x, y)| format!("({},{})", self.roi.0 + x as i32, self.roi.1 + y as i32))
            .unwrap_or_else(|| "(--,--)".to_owned());
        format!(
            "{} score={:.4} (r_ncc={:.3}, color={:.3}, mae={:.1}, cand={}, pos={}, size={}px, roi={}, {:.2} ms)",
            if m.matched { "命中" } else { "未命中" },
            m.score,
            m.r_ncc,
            m.color_sim,
            m.mae,
            m.candidates,
            pos,
            m.size,
            self.roi_str(),
            elapsed_ms
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn golden() -> Value {
        serde_json::from_str(include_str!("../data/mark_icon_golden.json")).unwrap()
    }

    #[test]
    fn crop_and_resize_match_pillow_exactly() {
        let g = golden();
        let crop: Vec<usize> = g["crop"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
        let c = cropped_template();
        assert_eq!((c.width, c.height), (crop[2] - crop[0], crop[3] - crop[1]));
        for t in g["templates"].as_array().unwrap() {
            let s = t["size"].as_u64().unwrap() as usize;
            let want = b64_decode(t["rgb_b64"].as_str().unwrap()).unwrap();
            let got = pil_resize_bilinear(&c, s, s);
            assert_eq!(got.data, want, "模板縮放到 {}px 與 Pillow 不同", s);
        }
    }

    #[test]
    fn match_rgb_matches_python_on_synthetic_rois() {
        let g = golden();
        for case in g["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let det = MarkIconDetector::new(
                DEFAULT_ICON_ROI,
                case["icon_size"].as_u64().unwrap() as u32,
                case["threshold"].as_f64().unwrap(),
            )
            .unwrap();
            let arr = b64_decode(case["rgb_b64"].as_str().unwrap()).unwrap();
            let (w, h) = (case["width"].as_u64().unwrap() as usize, case["height"].as_u64().unwrap() as usize);
            let m = det.match_rgb(&arr, w, h);
            assert_eq!(m.matched, case["matched"].as_bool().unwrap(), "{} matched", name);
            assert_eq!(m.candidates as u64, case["candidates"].as_u64().unwrap(), "{} candidates", name);
            assert_eq!(m.size as u64, case["size"].as_u64().unwrap(), "{} size", name);
            let want_pos = case["pos"].as_array().map(|p| (p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as usize));
            assert_eq!(m.pos, want_pos, "{} pos", name);
            for (got, key) in [(m.score, "score"), (m.r_ncc, "r_ncc"), (m.color_sim, "color_sim")] {
                assert!((got - case[key].as_f64().unwrap()).abs() < 1e-3, "{} {}: {} vs {}", name, key, got, case[key]);
            }
            assert!((m.mae - case["mae"].as_f64().unwrap()).abs() < 0.11, "{} mae", name);
        }
    }

    #[test]
    fn roi_parsing_matches_python() {
        for c in golden()["roi_cases"].as_array().unwrap() {
            let raw = c[0].as_str().unwrap();
            match c[1].as_str() {
                Some(want) => assert_eq!(format_icon_roi(raw).unwrap(), want, "{}", raw),
                None => assert!(parse_icon_roi(raw).is_err(), "{} 應該失敗", raw),
            }
        }
        assert!(validate_icon_params(15, 0.7).is_err());
        assert!(validate_icon_params(32, 0.99).is_err());
        assert!(validate_icon_params(64, 0.35).is_ok());
    }

    #[test]
    fn python_round_is_bankers() {
        assert_eq!(py_round(2.75), 3);
        assert_eq!(py_round(2.5), 2);
        assert_eq!(py_round(3.5), 4);
    }
}
