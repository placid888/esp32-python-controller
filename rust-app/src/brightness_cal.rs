//! 亮度門檻自動校正助手（Phase 17，對應 Python `brightness_calibration.py`）。
//!
//! 職責單一：以暗態（冷卻中）與亮態（技能可用）兩組取樣 RGB 計算最佳中點門檻，
//! 並在亮暗對比度不足（< 20）時明確發出警告，避免寫入容易誤判的門檻值。

#[derive(Debug, Clone, PartialEq)]
pub struct BrightnessCalResult {
    pub dark_luma: f32,
    pub bright_luma: f32,
    pub contrast: f32,
    pub recommended_threshold: u16,
    pub warning: Option<String>,
}

/// 計算單一 RGB 像素的平均亮度（與 `decision.rs` / `vision.rs` 亮度模式公式一致）
pub fn rgb_brightness(rgb: (u8, u8, u8)) -> f32 {
    (f32::from(rgb.0) + f32::from(rgb.1) + f32::from(rgb.2)) / 3.0
}

/// 由暗態與亮態 RGB 計算最佳中點亮度門檻
pub fn compute_brightness_threshold(
    dark_rgb: (u8, u8, u8),
    bright_rgb: (u8, u8, u8),
) -> BrightnessCalResult {
    let dark = rgb_brightness(dark_rgb);
    let bright = rgb_brightness(bright_rgb);
    let (lo, hi) = if dark <= bright {
        (dark, bright)
    } else {
        (bright, dark)
    };
    let contrast = hi - lo;
    let mid = ((lo + hi) * 0.5).round().clamp(1.0, 254.0) as u16;
    let warning = if contrast < 20.0 {
        Some(format!(
            "亮暗對比度偏低（僅 {:.1}），建議改採色塊更明顯的位置或改用 color 模式。",
            contrast
        ))
    } else if dark > bright {
        Some("偵測到暗態亮度反而高於亮態，請確認兩次取樣順序是否相反。".to_owned())
    } else {
        None
    };

    BrightnessCalResult {
        dark_luma: dark,
        bright_luma: bright,
        contrast,
        recommended_threshold: mid,
        warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_midpoint_and_warns_on_low_contrast() {
        let good = compute_brightness_threshold((30, 30, 30), (210, 210, 210));
        assert_eq!(good.recommended_threshold, 120);
        assert!(good.warning.is_none());

        let low = compute_brightness_threshold((100, 100, 100), (112, 112, 112));
        assert!(low.warning.is_some());
    }
}
