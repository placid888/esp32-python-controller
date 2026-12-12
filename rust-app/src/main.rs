//! ESP32 Controller — Rust 原生商業風主控台進入點（Phase 1）。
//!
//! 目標：
//! - Phase 0：商業深色主題、繁體中文字型與 7 分頁左側導覽骨架。
//! - Phase 1：唯讀解析既有 `python/config.json`（Profile / UDP / 節點預覽）與完整「版本資訊」分頁。

mod config;
mod theme;
mod version_info;

use config::{load_default_config, LoadedConfig, ProfileSummary};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use theme::{apply_dark_visuals, card_frame, install_cjk_fonts, Palette};
use version_info::{
    collect_all_versions, format_version_summary, VersionSnapshot, PYTHON_BASELINE,
    RUST_APP_VERSION,
};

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
            Page::Dashboard => ("[戰]", "戰鬥主控台", "連線狀態、設定檔預覽與即時戰鬥決策"),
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
    loaded_config: LoadedConfig,
    selected_profile: String,
    versions: VersionSnapshot,
    version_hint: String,
    last_frame_ms: f32,
}

impl ControllerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_visuals(&cc.egui_ctx);
        let font_notice = match install_cjk_fonts(&cc.egui_ctx) {
            Ok(path) => format!("字型已載入：{}", path),
            Err(err) => format!("字型警告：{}", err),
        };
        let loaded_config = load_default_config();
        let selected_profile = loaded_config
            .doc
            .as_ref()
            .and_then(|d| d.summarize_profile(""))
            .map(|s| s.profile_name)
            .unwrap_or_default();
        let versions = collect_all_versions();

        Self {
            active_page: Page::Dashboard,
            conn_state: ConnState::Idle,
            dry_run: true,
            font_notice,
            loaded_config,
            selected_profile,
            versions,
            version_hint: String::new(),
            last_frame_ms: 0.0,
        }
    }

    fn reload_config(&mut self) {
        self.loaded_config = load_default_config();
        if let Some(doc) = &self.loaded_config.doc {
            if let Some(summary) = doc.summarize_profile(&self.selected_profile) {
                self.selected_profile = summary.profile_name;
            }
        }
    }

    fn active_profile_summary(&self) -> Option<ProfileSummary> {
        self.loaded_config
            .doc
            .as_ref()
            .and_then(|doc| doc.summarize_profile(&self.selected_profile))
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

    fn render_kv_row(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, large: bool) {
        ui.horizontal(|ui| {
            ui.add_sized(
                [170.0, 20.0],
                egui::Label::new(RichText::new(format!("{}：", label)).color(Palette::FG_MUTED)),
            );
            let mut rt = RichText::new(value).color(color);
            if large {
                rt = rt.size(15.0).strong();
            }
            ui.label(rt);
        });
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        let profile_names: Vec<String> = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.profile_names())
            .unwrap_or_default();
        let summary = self.active_profile_summary();

        // 卡片 1：既有 config.json 唯讀相容狀態與角色切換
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("既有設定檔相容（唯讀載入 python/config.json）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新讀取設定檔").clicked() {
                        self.reload_config();
                    }
                });
            });
            ui.add_space(8.0);

            if let Some(path) = &self.loaded_config.source_path {
                Self::render_kv_row(
                    ui,
                    "設定檔來源",
                    &path.display().to_string(),
                    Palette::CYAN,
                    false,
                );
            }
            if let Some(err) = &self.loaded_config.error {
                Self::render_kv_row(ui, "讀取錯誤", err, Palette::GOLD, false);
            }

            if let Some(sum) = &summary {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [170.0, 20.0],
                        egui::Label::new(RichText::new("角色設定檔：").color(Palette::FG_MUTED)),
                    );
                    egui::ComboBox::from_id_salt("profile_selector")
                        .selected_text(&self.selected_profile)
                        .show_ui(ui, |ui| {
                            for name in &profile_names {
                                ui.selectable_value(&mut self.selected_profile, name.clone(), name);
                            }
                        });
                });
                ui.add_space(4.0);
                Self::render_kv_row(
                    ui,
                    "職業 / 專精",
                    &format!("{}  /  {}", sum.selected_class, sum.selected_spec),
                    Palette::FG,
                    false,
                );
                Self::render_kv_row(ui, "戰鬥模式", &sum.combat_mode, Palette::FG, false);
                Self::render_kv_row(
                    ui,
                    "ESP32 UDP 端點",
                    &format!("{}:{}", sum.udp_host, sum.udp_port),
                    Palette::GREEN,
                    false,
                );
                Self::render_kv_row(
                    ui,
                    "已啟用節點數",
                    &format!(
                        "共用狀態 {} 個 ＋ 技能 {} 個",
                        sum.enabled_shared_nodes, sum.enabled_skill_nodes
                    ),
                    Palette::ACCENT,
                    false,
                );
                if !sum.skill_priority.is_empty() {
                    Self::render_kv_row(
                        ui,
                        "技能優先序",
                        &sum.skill_priority.join(" → "),
                        Palette::FG_MUTED,
                        false,
                    );
                }
            }
        });

        // 卡片 2：已啟用節點與色塊預覽
        if let Some(sum) = &summary {
            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("目前啟用之採色節點預覽（唯讀）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.add_space(8.0);
                egui::Grid::new("nodes_preview_grid")
                    .num_columns(5)
                    .spacing([16.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for h in ["節點名稱", "座標 (X, Y)", "目標色 RGB", "容差", "觸發按鍵"] {
                            ui.label(RichText::new(h).strong().color(Palette::FG_MUTED));
                        }
                        ui.end_row();

                        for (name, node) in &sum.active_nodes {
                            ui.label(RichText::new(name).color(Palette::FG));
                            ui.label(format!("({}, {})", node.x, node.y));
                            ui.horizontal(|ui| {
                                let swatch = Color32::from_rgb(node.r, node.g, node.b);
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), swatch);
                                ui.label(format!("({}, {}, {})", node.r, node.g, node.b));
                            });
                            ui.label(format!("±{}", node.tolerance));
                            let cmd_text = match &node.command {
                                Some(c) if !c.key.is_empty() => format!("{} [{}]", c.action, c.key),
                                _ => "狀態偵測".to_owned(),
                            };
                            ui.label(RichText::new(cmd_text).color(Palette::CYAN));
                            ui.end_row();
                        }
                    });
            });
        }

        ui.add_space(10.0);
        ui.label(RichText::new(&self.font_notice).size(11.0).color(Palette::FG_DISABLED));
    }

    fn render_versions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // 頂部工具列
        ui.horizontal(|ui| {
            let refresh_btn = egui::Button::new(
                RichText::new("重新檢查版本").strong().color(Color32::WHITE),
            )
            .fill(Palette::ACCENT);
            if ui.add(refresh_btn).clicked() {
                self.versions = collect_all_versions();
                self.version_hint = "已重新讀取最新三方版本狀態".to_owned();
            }
            if ui.button("複製版本摘要").clicked() {
                let text = format_version_summary(&self.versions);
                ctx.copy_text(text);
                self.version_hint = "已複製版本摘要至剪貼簿".to_owned();
            }
            if !self.version_hint.is_empty() {
                ui.label(RichText::new(&self.version_hint).color(Palette::GREEN));
            }
        });
        ui.add_space(10.0);

        let app = &self.versions.app;
        let esp = &self.versions.esp32;
        let addon = &self.versions.addon;

        // 卡片 1：Rust 主控台版本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("Rust 主控台程式版本")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "Rust 主程式版本",
                &format!("v{}", app.rust_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(ui, "對齊 Python 基準", &app.python_baseline, Palette::FG, false);
            let dirty = match app.git_dirty {
                Some(true) => "（工作區有未提交修改）",
                Some(false) => "（工作區乾淨）",
                None => "",
            };
            Self::render_kv_row(
                ui,
                "Git 分支 / Commit",
                &format!("{}  @  {}  {}", app.git_branch, app.git_commit, dirty),
                Palette::FG,
                false,
            );
            Self::render_kv_row(ui, "最近提交時間", &app.git_commit_date, Palette::FG_MUTED, false);
            if let Some(err) = &app.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        // 卡片 2：ESP32 韌體版本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("ESP32 韌體版本（專案建置資訊）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "韌體版本",
                &esp.firmware_version,
                if esp.built { Palette::GREEN } else { Palette::GOLD },
                true,
            );
            Self::render_kv_row(
                ui,
                "目標晶片 / ESP-IDF",
                &format!("{}  /  {}", esp.target, esp.idf_version),
                Palette::FG,
                false,
            );
            let lcd_str = esp
                .lcd_version
                .map(|v| format!("v{}", v))
                .unwrap_or_else(|| "未偵測".to_owned());
            Self::render_kv_row(ui, "LCD 顯示協定版本", &lcd_str, Palette::FG, false);
            Self::render_kv_row(ui, "韌體編譯時間", &esp.bin_built_at, Palette::FG_MUTED, false);
            if let Some(err) = &esp.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        // 卡片 3：遊戲 UI 插件版本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("遊戲 UI 插件版本（{}）", addon.addon_name))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "專案內插件版本",
                &format!("v{}", addon.repo_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(
                ui,
                "支援遊戲介面 (Interface)",
                &addon.repo_interface,
                Palette::FG,
                false,
            );
            let (sync_text, sync_color) = if addon.installed.is_empty() {
                (
                    "未自動偵測到魔獸遊戲目錄中的插件".to_owned(),
                    Palette::FG_MUTED,
                )
            } else if addon.all_synced == Some(true) {
                (
                    format!("全部一致（已偵測 {} 個遊戲目錄）", addon.installed.len()),
                    Palette::GREEN,
                )
            } else {
                (
                    "偵測到遊戲目錄內版本與專案不一致，建議同步".to_owned(),
                    Palette::GOLD,
                )
            };
            Self::render_kv_row(ui, "遊戲目錄安裝比對", &sync_text, sync_color, false);

            for item in &addon.installed {
                let c = if item.matched {
                    Palette::GREEN
                } else {
                    Palette::GOLD
                };
                let state = if item.matched { "一致" } else { "需同步" };
                ui.label(
                    RichText::new(format!(
                        "  • [{}] v{}（{}） — {}",
                        item.flavor, item.version, state, item.path
                    ))
                    .size(11.5)
                    .color(c),
                );
            }
            if let Some(err) = &addon.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
    }

    fn render_page_body(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        match self.active_page {
            Page::Dashboard => self.render_dashboard(ui),
            Page::Versions => self.render_versions(ctx, ui),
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
                    self.render_page_body(ctx, ui);
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ESP32 Controller — Rust 原生主控台 (Phase 1)")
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
