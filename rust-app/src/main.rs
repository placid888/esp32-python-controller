//! ESP32 Controller — Rust 原生商業風主控台進入點（Phase 0 骨架）。
//!
//! 目標：
//! - 驗證純 Rust (`eframe/egui`) 在 Windows 上的 GPU 渲染流暢度與繁體中文顯示。
//! - 建立與 Python 版 `dashboard_layout.py` 一致的 7 分頁左側導覽、頂部狀態列與底部狀態列。

mod theme;

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use theme::{apply_dark_visuals, card_frame, install_cjk_fonts, Palette};

/// Rust 版自身版本號（對齊 Python 基準版本 v4.4.0）
const RUST_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const PYTHON_BASELINE: &str = "v4.4.0 (58d4200)";

/// 七個主分頁列舉，與 Python 版側欄順序一致
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    Fishing,
    Profession,
    Skills,
    Settings,
    Reports,
    Versions,
}

impl Page {
    const ALL: [Page; 7] = [
        Page::Dashboard,
        Page::Fishing,
        Page::Profession,
        Page::Skills,
        Page::Settings,
        Page::Reports,
        Page::Versions,
    ];

    fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Page::Dashboard => ("[戰]", "戰鬥主控台", "連線狀態、視覺監控與即時戰鬥決策"),
            Page::Fishing => ("[釣]", "自動釣魚", "釣魚流程、音訊偵測與 UAC 監控"),
            Page::Profession => ("[工]", "生活專業", "採集、製作與專業輔助"),
            Page::Skills => ("[技]", "技能與採色", "職業專精、技能節點與螢幕採色校準"),
            Page::Settings => ("[設]", "硬體與進階", "ESP32 硬體、LCD、Wi-Fi 與備份還原"),
            Page::Reports => ("[報]", "戰鬥報告", "戰鬥紀錄分析與效率報表"),
            Page::Versions => ("[版]", "版本資訊", "Rust 主控台、ESP32 韌體與遊戲 UI 插件版本對照"),
        }
    }
}

/// 連線狀態列舉（Phase 2 將串接實際 UDP 執行緒）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum ConnState {
    Idle,
    Waiting,
    Connected,
}

struct ControllerApp {
    active_page: Page,
    conn_state: ConnState,
    dry_run: bool,
    font_notice: String,
    demo_ip: String,
    demo_auto_log: bool,
    last_frame_ms: f32,
}

impl ControllerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_visuals(&cc.egui_ctx);
        let font_notice = match install_cjk_fonts(&cc.egui_ctx) {
            Ok(path) => format!("字型已載入：{}", path),
            Err(err) => format!("字型警告：{}", err),
        };
        Self {
            active_page: Page::Dashboard,
            conn_state: ConnState::Idle,
            dry_run: true,
            font_notice,
            demo_ip: "192.168.1.50".to_owned(),
            demo_auto_log: true,
            last_frame_ms: 0.0,
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(216.0)
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 16)),
            )
            .show(ctx, |ui| {
                // 品牌區
                ui.label(
                    RichText::new("ESP32 Controller")
                        .size(16.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.label(
                    RichText::new("WoW HID · Rust Native")
                        .size(11.0)
                        .color(Palette::FG_MUTED),
                );
                ui.add_space(18.0);

                ui.label(
                    RichText::new("功能選單")
                        .size(11.0)
                        .strong()
                        .color(Palette::FG_DISABLED),
                );
                ui.add_space(6.0);

                for page in Page::ALL {
                    let (tag, label, _) = page.meta();
                    let selected = self.active_page == page;
                    let fill = if selected {
                        Palette::ACCENT_TINT
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text_color = if selected {
                        Palette::FG
                    } else {
                        Palette::FG_MUTED
                    };
                    let stroke = if selected {
                        Stroke::new(1.0_f32, Palette::ACCENT)
                    } else {
                        Stroke::NONE
                    };

                    let btn = egui::Button::new(
                        RichText::new(format!("{}  {}", tag, label))
                            .size(13.5)
                            .strong()
                            .color(text_color),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(ui.available_width(), 36.0));

                    if ui.add(btn).clicked() {
                        self.active_page = page;
                    }
                    ui.add_space(2.0);
                }

                // 底部區域：模式切換提示
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let mode_btn = egui::Button::new(
                        RichText::new(if self.dry_run {
                            "目前：Dry Run 安全模式"
                        } else {
                            "目前：UDP 實機模式"
                        })
                        .size(12.0)
                        .color(if self.dry_run {
                            Palette::GOLD
                        } else {
                            Palette::CYAN
                        }),
                    )
                    .fill(Palette::BG_BTN)
                    .min_size(Vec2::new(ui.available_width(), 32.0));
                    if ui.add(mode_btn).clicked() {
                        self.dry_run = !self.dry_run;
                    }
                });
            });
    }

    fn render_statusbar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (mode_text, mode_color) = if self.dry_run {
                        ("● Dry Run 模擬模式", Palette::GOLD)
                    } else {
                        ("● UDP 實機輸出", Palette::CYAN)
                    };
                    ui.label(RichText::new(mode_text).size(11.5).strong().color(mode_color));
                    ui.separator();
                    let (conn_text, conn_color) = self.conn_badge_info();
                    ui.label(RichText::new(conn_text).size(11.5).color(conn_color));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "v{} · Baseline {} · {:.1} ms/frame",
                                RUST_APP_VERSION, PYTHON_BASELINE, self.last_frame_ms
                            ))
                            .size(11.0)
                            .color(Palette::FG_MUTED),
                        );
                    });
                });
            });
    }

    fn conn_badge_info(&self) -> (&'static str, Color32) {
        match self.conn_state {
            ConnState::Idle => ("● UDP 待命", Palette::FG_MUTED),
            ConnState::Waiting => ("● UDP 等待回覆", Palette::GOLD),
            ConnState::Connected => ("● ESP32 已連線", Palette::GREEN),
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        let (_, title, subtitle) = self.active_page.meta();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(22.0).strong().color(Palette::FG));
                ui.label(RichText::new(subtitle).size(12.5).color(Palette::FG_MUTED));
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stop_btn = egui::Button::new(
                    RichText::new("■  停止全部")
                        .size(13.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(Palette::RED)
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(104.0, 34.0));
                if ui.add(stop_btn).clicked() {
                    self.conn_state = ConnState::Idle;
                }

                ui.add_space(8.0);
                let (badge_text, badge_color) = self.conn_badge_info();
                egui::Frame::new()
                    .fill(Palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, badge_color))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.label(RichText::new(badge_text).size(12.5).strong().color(badge_color));
                    });
            });
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(10.0);
    }

    fn render_page_body(&mut self, ui: &mut egui::Ui) {
        match self.active_page {
            Page::Dashboard => {
                card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("ESP32 UDP 連線與輸出模式（Phase 0 介面預覽）")
                            .size(14.0)
                            .strong()
                            .color(Palette::FG),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("ESP32 IP：");
                        ui.add(egui::TextEdit::singleline(&mut self.demo_ip).desired_width(150.0));
                        let init_btn = egui::Button::new(
                            RichText::new("模擬連線").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::ACCENT);
                        if ui.add(init_btn).clicked() {
                            self.conn_state = ConnState::Connected;
                        }
                        if ui.button("中斷連線").clicked() {
                            self.conn_state = ConnState::Idle;
                        }
                    });
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.demo_auto_log, "啟動時自動開啟戰鬥紀錄（預留控制項）");
                });

                ui.add_space(10.0);
                card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("流暢度驗證區（可測試快速捲動與拖拉視窗縮放）")
                            .size(14.0)
                            .strong()
                            .color(Palette::FG),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "本畫面由純 Rust + GPU 硬體加速渲染，不建立大量 Win32 HWND 子視窗。\n\
                             你可以任意拖拉視窗邊框或捲動頁面，觀察右下角每幀耗時（ms/frame）。",
                        )
                        .color(Palette::FG_MUTED),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(&self.font_notice).size(11.5).color(Palette::CYAN));
                });
            }
            Page::Versions => {
                card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Rust 重構版 — 版本與遷移狀態")
                            .size(14.0)
                            .strong()
                            .color(Palette::FG),
                    );
                    ui.add_space(8.0);
                    ui.label(format!("Rust 主控台版本：v{}", RUST_APP_VERSION));
                    ui.label(format!("對齊 Python 基準版本：{}", PYTHON_BASELINE));
                    ui.label("目前階段：Phase 0（商業深色骨架已完成）");
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "下一階段（Phase 1）將直接解析既有 python/config.json、ESP32 韌體建置版本與魔獸插件 .toc 版本。",
                        )
                        .color(Palette::FG_MUTED),
                    );
                });
            }
            other => {
                let (_, title, subtitle) = other.meta();
                card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} — 排程遷移中", title))
                            .size(15.0)
                            .strong()
                            .color(Palette::ACCENT),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(subtitle).color(Palette::FG_MUTED));
                    ui.add_space(6.0);
                    ui.label("詳細進度與各階段驗收條件請見 rust-app/MIGRATION_PLAN.md。");
                });
            }
        }
    }
}

impl eframe::App for ControllerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.last_frame_ms = ctx.input(|i| i.stable_dt * 1000.0);
        self.render_sidebar(ctx);
        self.render_statusbar(ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_APP)
                    .inner_margin(egui::Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| {
                self.render_header(ui);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.render_page_body(ui);
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ESP32 Controller — Rust 原生主控台 (Phase 0)")
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ESP32 Controller (Rust)",
        options,
        Box::new(|cc| Ok(Box::new(ControllerApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seven_pages_have_non_empty_metadata() {
        assert_eq!(Page::ALL.len(), 7);
        for page in Page::ALL {
            let (tag, title, sub) = page.meta();
            assert!(!tag.is_empty());
            assert!(!title.is_empty());
            assert!(!sub.is_empty());
        }
    }
}
