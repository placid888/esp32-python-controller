//! ESP32-S3 LCD 中文點陣圖與主題樣式同步模組（Phase 9，1:1 移植自 Python `lcd_identity.py` 與 `lcd_settings.py`）。
//!
//! 職責單一：
//! - 透過 Windows 原生 GDI（微軟正黑體，零額外外部 crate）將中文渲染為 1-bit packed bitmap（MSB-first）。
//! - 打包為與 ESP32 韌體 `lcd_ui_set_bitmap` 100% 相容的 `lcd_bitmap` UDP JSON 指令（單筆嚴格 <= 1024 bytes）。
//! - 提供 4 套與 Python 一致的 `lcd_style` 主題預設指令產生器。

use serde_json::{json, Value};

/// ESP32 韌體各 LCD 欄位最大尺寸（與 `lcd_identity.py` 一致，確保封包維持在 1024 bytes 內）
pub fn slot_limit(slot: &str) -> Option<(u32, u32)> {
    match slot {
        "title" => Some((200, 16)),
        "name" => Some((200, 24)),
        "info" => Some((240, 16)),
        "loot" => Some((224, 16)),
        "loot_big" => Some((116, 32)),
        "sum_hdr" => Some((160, 16)),
        "sum_0" | "sum_1" | "sum_2" | "sum_3" => Some((220, 24)),
        _ => None,
    }
}

pub fn default_slot_color(slot: &str) -> &'static str {
    match slot {
        "title" | "loot" | "loot_big" | "sum_hdr" => "#FFFFFF",
        "name" | "sum_2" => "#FACC15",
        "info" | "sum_1" => "#38BDF8",
        "sum_0" => "#22C55E",
        "sum_3" => "#F472B6",
        _ => "#FFFFFF",
    }
}

/// 標準 Base64 編碼器（零外部 crate 依賴）
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 渲染中文／英數文字為 1-bit packed bitmap（回傳 `(w, h, packed_bytes)`）。
/// 若超寬會自動縮小字級，仍超寬則截斷並補上 `…`。
pub fn render_bitmap(text: &str, height: u32, max_width: u32) -> (u32, u32, Vec<u8>) {
    let trimmed = text.trim();
    if trimmed.is_empty() || height == 0 || max_width == 0 {
        return (0, 0, Vec::new());
    }
    platform::render_text_bitmap(trimmed, height, max_width)
}

/// 產生單筆 `lcd_bitmap` UDP JSON 指令（保證符合 ESP32 1024-byte 上限）
pub fn bitmap_command(slot: &str, text: &str, color_override: Option<&str>) -> Value {
    let Some((max_w, h)) = slot_limit(slot) else {
        return json!({ "action": "lcd_bitmap", "slot": slot, "w": 0, "h": 0 });
    };
    let (w, h2, data) = render_bitmap(text, h, max_w);
    if w == 0 || data.is_empty() {
        return json!({ "action": "lcd_bitmap", "slot": slot, "w": 0, "h": 0 });
    }
    let col = color_override.unwrap_or_else(|| default_slot_color(slot));
    let cmd = json!({
        "action": "lcd_bitmap",
        "slot": slot,
        "w": w,
        "h": h2,
        "data": base64_encode(&data),
        "color": col,
    });
    // 防呆保護：極端情況若序列化後超過 1024 bytes，縮窄寬度重算確保韌體可完整接收
    if cmd.to_string().len() <= 1020 {
        return cmd;
    }
    let narrowed_w = (max_w * 3 / 4).max(32);
    let (w_n, h_n, data_n) = render_bitmap(text, h, narrowed_w);
    if w_n == 0 || data_n.is_empty() {
        return json!({ "action": "lcd_bitmap", "slot": slot, "w": 0, "h": 0 });
    }
    json!({
        "action": "lcd_bitmap",
        "slot": slot,
        "w": w_n,
        "h": h_n,
        "data": base64_encode(&data_n),
        "color": col,
    })
}

/// 角色身分一致時：標題「名稱·專精」、身分大字名稱、下行「職業／專精／英雄天賦」
pub fn identity_commands(name: &str, class_zh: &str, spec_zh: &str, hero: &str) -> Vec<Value> {
    let title = if !name.is_empty() && !spec_zh.is_empty() {
        format!("{}·{}", name, spec_zh)
    } else if !name.is_empty() {
        name.to_owned()
    } else {
        class_zh.to_owned()
    };
    let info_parts: Vec<&str> = [class_zh, spec_zh, hero]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let info = info_parts.join("／");
    let big_name = if name.is_empty() { class_zh } else { name };
    vec![
        bitmap_command("title", &title, None),
        bitmap_command("name", big_name, None),
        bitmap_command("info", &info, None),
    ]
}

/// 角色身分不符時：大字「職業不符」，下行寫遊戲中實際角色與目前設定
pub fn mismatch_commands(game_desc: &str, expected_desc: &str) -> Vec<Value> {
    vec![
        bitmap_command("title", "", None),
        bitmap_command("name", "職業不符", Some("#F87171")),
        bitmap_command(
            "info",
            &format!("遊戲：{}　設定：{}", game_desc, expected_desc),
            Some("#FFC837"),
        ),
    ]
}

/// 產生 ESP32 LCD 全螢幕 4 格中文戰鬥結算 UDP 指令清單（對齊 `lcd_identity.py` + `lcd_settings.py`）
pub fn combat_summary_commands(
    zh_items: &[(String, &str)],
    ascii_lines: &[String],
    title_zh: &str,
    duration_ms: u32,
) -> Vec<Value> {
    let mut cmds = Vec::with_capacity(6);
    cmds.push(bitmap_command("sum_hdr", title_zh, Some("#FFFFFF")));
    let cnt = zh_items.len().min(4);
    for idx in 0..4 {
        let slot = format!("sum_{}", idx);
        if idx < cnt {
            let (txt, col) = &zh_items[idx];
            cmds.push(bitmap_command(&slot, txt, Some(col)));
        } else {
            cmds.push(json!({ "action": "lcd_bitmap", "slot": slot, "w": 0, "h": 0 }));
        }
    }
    let short_text: String = ascii_lines
        .iter()
        .take(2)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(27)
        .collect();
    cmds.push(json!({
        "action": "combat_summary",
        "text": short_text,
        "lines": ascii_lines.iter().take(4).cloned().collect::<Vec<_>>(),
        "fullscreen": true,
        "duration_ms": duration_ms.clamp(2000, 30_000),
    }));
    cmds
}

/// 將 `#RRGGBB` 轉換為 RGB 三元組（供 egui ST7789 預覽畫布使用）
pub fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return (255, 255, 255);
    }
    let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
    let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(255);
    let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(255);
    (r, g, b)
}

/// 16×16 像素圖案點陣（與 ESP32-S3 `lcd_ui.c` 與 Python `lcd_settings.py` 一致）
pub fn icon_bitmap(icon: &str) -> Option<&'static [&'static str; 16]> {
    static DAGGER: [&str; 16] = [
        ".............##.",
        "............###.",
        "...........###..",
        "..........###...",
        ".........###....",
        "........###.....",
        ".......###......",
        "......###.......",
        ".....###........",
        "..#####.........",
        "...###..........",
        "..###.#.........",
        ".###............",
        "###.............",
        "##..............",
        "................",
    ];
    static SWORDS: [&str; 16] = [
        ".##..........##.",
        ".###........###.",
        "..###......###..",
        "...###....###...",
        "....###..###....",
        ".....######.....",
        "......####......",
        ".....######.....",
        "....###..###....",
        "..####....####..",
        "...##......##...",
        "..###......###..",
        ".###........###.",
        ".##..........##.",
        "................",
        "................",
    ];
    match icon {
        "dagger" => Some(&DAGGER),
        "swords" => Some(&SWORDS),
        _ => None,
    }
}

/// 內建 4 套與 Python `lcd_settings.py` 一致的 ESP32 ST7789 LCD 主題
#[derive(Debug, Clone, Copy)]
pub struct LcdThemePreset {
    pub label: &'static str,
    pub icon: &'static str,
    pub title_text: &'static str,
    pub key_prefix: &'static str,
    pub bg_color: &'static str,
    pub st_header_color: &'static str,
    pub aoe_header_color: &'static str,
    pub pause_header_color: &'static str,
    pub key_color: &'static str,
    pub stat_color: &'static str,
    pub icon_color: &'static str,
    pub header_scale: u8,
    pub key_scale: u8,
}

pub const LCD_THEME_PRESETS: &[LcdThemePreset] = &[
    LcdThemePreset {
        label: "盜賊暗影金",
        icon: "dagger",
        title_text: "ROGUE",
        key_prefix: "KEY:",
        bg_color: "#0A0D14",
        st_header_color: "#1E3A8A",
        aoe_header_color: "#D97706",
        pause_header_color: "#4B5563",
        key_color: "#FACC15",
        stat_color: "#38BDF8",
        icon_color: "#F59E0B",
        header_scale: 2,
        key_scale: 0,
    },
    LcdThemePreset {
        label: "海盜藍橘",
        icon: "swords",
        title_text: "OUTLAW",
        key_prefix: "ATK:",
        bg_color: "#0B1220",
        st_header_color: "#0284C7",
        aoe_header_color: "#EA580C",
        pause_header_color: "#475569",
        key_color: "#FDE047",
        stat_color: "#34D399",
        icon_color: "#FB923C",
        header_scale: 2,
        key_scale: 4,
    },
    LcdThemePreset {
        label: "極簡高對比",
        icon: "none",
        title_text: "",
        key_prefix: "",
        bg_color: "#000000",
        st_header_color: "#15803D",
        aoe_header_color: "#B91C1C",
        pause_header_color: "#374151",
        key_color: "#FFFFFF",
        stat_color: "#A3E635",
        icon_color: "#FFFFFF",
        header_scale: 2,
        key_scale: 4,
    },
    LcdThemePreset {
        label: "經典預設",
        icon: "none",
        title_text: "",
        key_prefix: "KEY:",
        bg_color: "#000000",
        st_header_color: "#0040C0",
        aoe_header_color: "#D97706",
        pause_header_color: "#4B5563",
        key_color: "#FFFF00",
        stat_color: "#00FFFF",
        icon_color: "#FFFFFF",
        header_scale: 2,
        key_scale: 0,
    },
];

/// 將 LCD 主題轉換為 ESP32 韌體 `lcd_style` UDP JSON 指令（寫入 NVS 斷電記憶）
pub fn theme_to_udp_command(theme: &LcdThemePreset) -> Value {
    json!({
        "action": "lcd_style",
        "title": theme.title_text,
        "key_prefix": theme.key_prefix,
        "icon": theme.icon,
        "bg": theme.bg_color,
        "hdr_st": theme.st_header_color,
        "hdr_aoe": theme.aoe_header_color,
        "hdr_pause": theme.pause_header_color,
        "key_col": theme.key_color,
        "stat_col": theme.stat_color,
        "icon_col": theme.icon_color,
        "hdr_scale": theme.header_scale,
        "key_scale": theme.key_scale,
        "show_rate": true,
        "show_counts": true,
        "show_footer": true,
        "key_history": true,
        "keep_combat": true,
        "key_blink": true,
        "show_dps": true,
        "summary_duration_s": 6,
    })
}

#[cfg(windows)]
mod platform {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush,
        GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextColor, TextOutW, ANTIALIASED_QUALITY,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
        DEFAULT_PITCH, DIB_RGB_COLORS, FF_DONTCARE, FW_BOLD, HFONT, OUT_DEFAULT_PRECIS,
        TRANSPARENT,
    };

    fn encode_wide_null(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    fn create_cjk_font(px: i32) -> HFONT {
        let face = encode_wide_null("Microsoft JhengHei UI");
        unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                ANTIALIASED_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(face.as_ptr()),
            )
        }
    }

    fn measure_text(
        dc: windows::Win32::Graphics::Gdi::HDC,
        text: &str,
        font_px: i32,
    ) -> (u32, u32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return (0, 0);
        }
        unsafe {
            let font = create_cjk_font(font_px);
            let old = SelectObject(dc, font);
            let mut sz = SIZE::default();
            let ok = GetTextExtentPoint32W(dc, &wide, &mut sz).as_bool();
            let _ = SelectObject(dc, old);
            let _ = DeleteObject(font);
            if ok {
                (sz.cx.max(1) as u32, sz.cy.max(1) as u32)
            } else {
                (0, 0)
            }
        }
    }

    /// 使用 Windows GDI 離屏繪製繁體中文並打包為 1-bit MSB-first 點陣圖
    pub fn render_text_bitmap(text: &str, height: u32, max_width: u32) -> (u32, u32, Vec<u8>) {
        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() {
                return (0, 0, Vec::new());
            }

            let min_px = (height as i32 - 4).max(9);
            let mut chosen_px = height as i32;
            let mut chosen_text = text.to_owned();
            let mut measured_w = 0u32;
            let mut measured_h = height;

            // 先嘗試逐步縮小字級以容納完整字串
            for px in (min_px..=(height as i32)).rev() {
                let (w, h) = measure_text(mem_dc, &chosen_text, px);
                chosen_px = px;
                measured_w = w;
                measured_h = h;
                if w <= max_width {
                    break;
                }
            }

            // 仍超寬則截斷並加上「…」
            if measured_w > max_width {
                let chars: Vec<char> = text.chars().collect();
                for cut in (1..chars.len()).rev() {
                    let candidate: String = chars[..cut].iter().collect::<String>() + "…";
                    let (w, h) = measure_text(mem_dc, &candidate, min_px);
                    if w <= max_width || cut == 1 {
                        chosen_text = candidate;
                        chosen_px = min_px;
                        measured_w = w.min(max_width);
                        measured_h = h;
                        break;
                    }
                }
            }

            let w = measured_w.clamp(1, max_width);
            let h = height;

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // Top-Down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };

            let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
                Ok(b) if !b.is_invalid() && !bits_ptr.is_null() => b,
                _ => {
                    let _ = DeleteDC(mem_dc);
                    return (0, 0, Vec::new());
                }
            };

            let old_bmp = SelectObject(mem_dc, dib);
            let font = create_cjk_font(chosen_px);
            let old_font = SelectObject(mem_dc, font);
            let _ = SetBkMode(mem_dc, TRANSPARENT);
            let _ = SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));

            let pixel_bytes = (w as usize) * (h as usize) * 4;
            std::ptr::write_bytes(bits_ptr as *mut u8, 0, pixel_bytes);

            let wide: Vec<u16> = chosen_text.encode_utf16().collect();
            let y_offset = ((h as i32) - (measured_h as i32)) / 2;
            let _ = TextOutW(mem_dc, 0, y_offset, &wide);
            let _ = GdiFlush();

            let raw = std::slice::from_raw_parts(bits_ptr as *const u8, pixel_bytes);
            let stride = (w as usize).div_ceil(8);
            let mut packed = vec![0u8; stride * (h as usize)];
            for yy in 0..(h as usize) {
                for xx in 0..(w as usize) {
                    let idx = (yy * (w as usize) + xx) * 4;
                    // BGRA 白字黑底，取 R/G/B 任一亮度 >= 110 即點亮（保留細筆畫）
                    let luma = raw[idx + 2];
                    if luma >= 110 {
                        packed[yy * stride + (xx >> 3)] |= 0x80 >> (xx & 7);
                    }
                }
            }

            let _ = SelectObject(mem_dc, old_font);
            let _ = DeleteObject(font);
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(dib);
            let _ = DeleteDC(mem_dc);
            (w, h, packed)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn render_text_bitmap(_text: &str, _height: u32, _max_width: u32) -> (u32, u32, Vec<u8>) {
        (0, 0, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encodes_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"ESP32"), "RVNQMzI=");
    }

    #[test]
    fn identity_and_mismatch_commands_stay_within_udp_packet_limit() {
        let cmds = identity_commands("小獵人", "獵人", "獸王", "獸群領袖");
        assert_eq!(cmds.len(), 3);
        for cmd in &cmds {
            assert_eq!(cmd["action"], "lcd_bitmap");
            let serialized = cmd.to_string();
            assert!(
                serialized.len() <= 1024,
                "LCD 點陣圖封包不可超過 1024 bytes，實際 {}",
                serialized.len()
            );
        }

        let warn = mismatch_commands("冰法／法師", "獵人／獸王");
        assert_eq!(warn.len(), 3);
        assert_eq!(warn[0]["w"], 0); // 不符時清除 title 讓韌體顯示紅色 WRONG CLASS
        assert_eq!(warn[1]["color"], "#F87171");
    }

    #[test]
    fn theme_preset_generates_valid_lcd_style_udp_command() {
        let cmd = theme_to_udp_command(&LCD_THEME_PRESETS[0]);
        assert_eq!(cmd["action"], "lcd_style");
        assert_eq!(cmd["icon"], "dagger");
        assert_eq!(cmd["bg"], "#0A0D14");
        assert!(cmd.to_string().len() < 512);
    }

    #[test]
    fn combat_summary_commands_generate_header_four_slots_and_fullscreen_trigger() {
        let items = vec![
            ("秒傷 125.4K".to_owned(), "#22C55E"),
            ("爆擊 38%".to_owned(), "#FACC15"),
        ];
        let ascii = vec!["DPS:125.4K".to_owned(), "CRT:38%".to_owned()];
        let cmds = combat_summary_commands(&items, &ascii, "戰鬥結算", 6000);
        assert_eq!(cmds.len(), 6);
        assert_eq!(cmds[0]["slot"], "sum_hdr");
        assert_eq!(cmds[5]["action"], "combat_summary");
        assert_eq!(cmds[5]["fullscreen"], true);
        for c in &cmds {
            assert!(c.to_string().len() <= 1024);
        }
    }
}
