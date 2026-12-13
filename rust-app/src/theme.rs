//! 商業深色主題與繁體中文字型載入模組。
//! 配色與 Python 版 `dashboard_layout.py` 保持一致，確保切換時視覺無落差。

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::path::Path;

/// 全域調色盤（對應 Python 商業深色主題）
pub struct Palette;

impl Palette {
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x12);
    pub const BG_APP: Color32 = Color32::from_rgb(0x0f, 0x11, 0x17);
    pub const BG_CARD: Color32 = Color32::from_rgb(0x16, 0x19, 0x22);
    pub const BG_INPUT: Color32 = Color32::from_rgb(0x0c, 0x0e, 0x14);
    pub const BG_BTN: Color32 = Color32::from_rgb(0x27, 0x2f, 0x42);
    pub const BG_BTN_HOVER: Color32 = Color32::from_rgb(0x34, 0x40, 0x5a);
    pub const BG_BTN_ACTIVE: Color32 = Color32::from_rgb(0x3b, 0x76, 0xe8);
    pub const BORDER: Color32 = Color32::from_rgb(0x25, 0x2a, 0x39);
    pub const BORDER_BTN: Color32 = Color32::from_rgb(0x45, 0x52, 0x70);
    pub const FG: Color32 = Color32::from_rgb(0xe8, 0xec, 0xf4);
    pub const FG_MUTED: Color32 = Color32::from_rgb(0x8b, 0x95, 0xa8);
    pub const FG_DISABLED: Color32 = Color32::from_rgb(0x4b, 0x54, 0x68);
    pub const ACCENT: Color32 = Color32::from_rgb(0x4f, 0x8c, 0xff);
    pub const ACCENT_TINT: Color32 = Color32::from_rgb(0x15, 0x21, 0x3a);
    pub const GOLD: Color32 = Color32::from_rgb(0xf5, 0xb0, 0x41);
    pub const GREEN: Color32 = Color32::from_rgb(0x22, 0xc5, 0x5e);
    pub const RED: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
    pub const CYAN: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
}

/// 依序嘗試載入 Windows 繁體中文字型（微軟正黑體），避免 egui 預設字型缺字顯示方塊。
/// 回傳實際載入成功的字型路徑或錯誤訊息，禁止靜默吞錯。
pub fn install_cjk_fonts(ctx: &egui::Context) -> Result<String, String> {
    let candidates = [
        r"C:\Windows\Fonts\msjh.ttc",
        r"C:\Windows\Fonts\msjhbd.ttc",
        r"C:\Windows\Fonts\mingliu.ttc",
    ];
    let mut last_err = String::from("找不到任何系統繁體中文字型");

    for path_str in candidates {
        let path = Path::new(path_str);
        if !path.is_file() {
            continue;
        }
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut fonts = FontDefinitions::default();
                fonts
                    .font_data
                    .insert("cjk_primary".to_owned(), FontData::from_owned(bytes).into());
                // 將微軟正黑體置於 Proportional 與 Monospace 優先順序最前端
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "cjk_primary".to_owned());
                fonts
                    .families
                    .entry(FontFamily::Monospace)
                    .or_default()
                    .insert(0, "cjk_primary".to_owned());
                ctx.set_fonts(fonts);
                return Ok(path_str.to_owned());
            }
            Err(err) => {
                last_err = format!("讀取字型 {} 失敗：{}", path_str, err);
            }
        }
    }
    Err(last_err)
}

/// 套用全域商業深色樣式（圓角、細框線、聚焦藍框、層次分明的背景色）。
pub fn apply_dark_visuals(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = Palette::BG_APP;
    visuals.window_fill = Palette::BG_CARD;
    visuals.extreme_bg_color = Palette::BG_INPUT;
    visuals.faint_bg_color = Palette::BG_CARD;
    visuals.selection.bg_fill = Palette::ACCENT_TINT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Palette::ACCENT);

    visuals.widgets.noninteractive.bg_fill = Palette::BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = Palette::BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Palette::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Palette::FG);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = Palette::BG_BTN;
    visuals.widgets.inactive.weak_bg_fill = Palette::BG_BTN;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Palette::BORDER_BTN);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Palette::FG);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Palette::BG_BTN_HOVER;
    visuals.widgets.hovered.weak_bg_fill = Palette::BG_BTN_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, Palette::CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.expansion = 0.5;

    visuals.widgets.active.bg_fill = Palette::BG_BTN_ACTIVE;
    visuals.widgets.active.weak_bg_fill = Palette::BG_BTN_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.expansion = -0.5;

    // 下拉式選單展開時（open）的高亮外框與深藍底色，並強化彈出清單邊框與立體陰影
    visuals.widgets.open.bg_fill = Palette::ACCENT_TINT;
    visuals.widgets.open.weak_bg_fill = Palette::ACCENT_TINT;
    visuals.widgets.open.bg_stroke = Stroke::new(1.5_f32, Palette::CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    visuals.window_stroke = Stroke::new(1.5_f32, Palette::BORDER_BTN);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 2,
        color: Color32::from_black_alpha(150),
    };

    visuals.button_frame = true;

    ctx.set_visuals(visuals);
    // 加大按鈕內距、規範下拉選單高度與行高，讓各類元件在窄／寬視窗皆整齊對齊
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.combo_height = 240.0;
        style.spacing.interact_size.y = 26.0;
        style.interaction.selectable_labels = false;
    });
}

/// 高辨識度膠囊切換鈕（取代原本無邊框像純文字的 `selectable_label` / `selectable_value`）
pub fn pill_choice(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let text = if selected {
        egui::RichText::new(format!("● {}", label))
            .size(12.0)
            .strong()
            .color(Color32::WHITE)
    } else {
        egui::RichText::new(label).size(12.0).color(Palette::FG)
    };
    let mut btn = egui::Button::new(text).corner_radius(CornerRadius::same(6));
    if selected {
        btn = btn
            .fill(Palette::ACCENT)
            .stroke(Stroke::new(1.5_f32, Palette::CYAN));
    }
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 統一卡片容器樣式（深色卡片底 + 細框線 + 8px 圓角）。
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Palette::BG_CARD)
        .stroke(Stroke::new(1.0_f32, Palette::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(14))
}
