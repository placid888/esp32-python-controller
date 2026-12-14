//! 側邊欄、狀態列與頁首（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_sidebar(&mut self, ctx: &egui::Context) {
        let narrow = ctx.screen_rect().width() < 860.0;
        let sb_width = if narrow { 148.0 } else { 182.0 };
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(sb_width)
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(egui::Margin::symmetric(if narrow { 8 } else { 10 }, 14)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(if narrow { "ESP32 Rust" } else { "ESP32 Controller" })
                        .size(if narrow { 14.5 } else { 15.5 })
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
                        RichText::new(format!("  {}  {}", tag, label))
                            .size(13.0)
                            .strong()
                            .color(text_color),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(ui.available_width(), 36.0));

                    let resp = ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if selected {
                        // 左側商業級亮藍高亮指示條（Accent Bar）
                        let r = resp.rect;
                        let bar = egui::Rect::from_min_size(
                            egui::pos2(r.left() + 2.5, r.top() + 7.0),
                            Vec2::new(3.5, r.height() - 14.0),
                        );
                        ui.painter()
                            .rect_filled(bar, CornerRadius::same(2), Palette::CYAN);
                    }
                    if resp.clicked() {
                        self.active_page = page;
                    }
                    ui.add_space(2.0);
                }

                // 底部區域：快捷切換輸出模式（連線中鎖定）
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                    let mode_btn = egui::Button::new(
                        RichText::new(if is_dry {
                            "模式：Dry Run 安全鎖"
                        } else {
                            "模式：UDP 實機輸出"
                        })
                        .size(12.0)
                        .color(if is_dry { Palette::GOLD } else { Palette::CYAN }),
                    )
                    .fill(Palette::BG_BTN)
                    .min_size(Vec2::new(ui.available_width(), 32.0));
                    if ui
                        .add_enabled(!self.transport.is_open(), mode_btn)
                        .clicked()
                    {
                        let next = if is_dry {
                            OutputMode::Normal
                        } else {
                            OutputMode::DryRun
                        };
                        match self.transport.set_output_mode(next) {
                            Ok(()) => self.push_log(format!("已切換輸出模式為：{:?}", next)),
                            Err(err) => self.push_log(format!("[模式切換失敗] {}", err)),
                        }
                    }
                });
            });
    }

    pub(crate) fn render_statusbar(&self, ctx: &egui::Context) {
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
                    let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                    let (mode_text, mode_color) = if is_dry {
                        ("● Dry Run 模擬模式", Palette::GOLD)
                    } else {
                        ("● UDP 實機輸出", Palette::CYAN)
                    };
                    ui.label(RichText::new(mode_text).size(11.5).strong().color(mode_color));
                    ui.separator();
                    let (conn_text, conn_color) = self.conn_badge_info();
                    ui.label(RichText::new(conn_text).size(11.5).color(conn_color));
                    if self.cyd_client.is_open() {
                        ui.separator();
                        ui.label(
                            RichText::new(format!("📱 CYD ({})", self.cyd_client.active_mode().label()))
                                .size(11.5)
                                .color(Palette::GREEN),
                        );
                    }

                    let vsnap = self.vision.snapshot();
                    if vsnap.running {
                        ui.separator();
                        if vsnap.combat_active {
                            let (c_text, c_col) = if self.vision.is_aoe_active() {
                                ("● 戰鬥循環中 [群怪 AoE]", Palette::GOLD)
                            } else {
                                ("● 戰鬥循環中 [單體]", Palette::GREEN)
                            };
                            ui.label(RichText::new(c_text).size(11.5).strong().color(c_col));
                            ui.separator();
                        }
                        let grab_color = if vsnap.avg_grab_ms <= 5.0 {
                            Palette::GREEN
                        } else if vsnap.avg_grab_ms <= 12.0 {
                            Palette::GOLD
                        } else {
                            Palette::RED
                        };
                        ui.label(
                            RichText::new(format!(
                                "● Grab {:.2} / {:.2} ms ({:.0} Hz)",
                                vsnap.avg_grab_ms, vsnap.max_grab_ms, vsnap.scan_hz
                            ))
                            .size(11.5)
                            .strong()
                            .color(grab_color),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ver_txt = if ctx.screen_rect().width() < 860.0 {
                            format!("v{} · {:.0}ms", RUST_APP_VERSION, self.last_frame_ms)
                        } else {
                            format!(
                                "v{} · Baseline {} · {:.1} ms/frame",
                                RUST_APP_VERSION, PYTHON_BASELINE, self.last_frame_ms
                            )
                        };
                        ui.label(
                            RichText::new(ver_txt)
                                .size(11.0)
                                .color(Palette::FG_MUTED),
                        );
                    });
                });
            });
    }

    pub(crate) fn render_header(&mut self, ui: &mut egui::Ui) {
        let (_, title, subtitle) = self.active_page.meta();
        let compact = ui.available_width() < 680.0;

        let render_actions = |app: &mut Self, ui: &mut egui::Ui| {
            let (badge_text, badge_color) = app.conn_badge_info();
            egui::Frame::new()
                .fill(Palette::BG_CARD)
                .stroke(Stroke::new(1.0_f32, badge_color))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(badge_text).size(12.0).strong().color(badge_color));
                });

            let guide_btn = egui::Button::new(RichText::new("❓ 導覽").size(12.0).color(Palette::FG))
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(66.0, 30.0));
            if ui.add(guide_btn).clicked() {
                app.show_guide_modal = !app.show_guide_modal;
            }

            let mut hud_btn = egui::Button::new(
                RichText::new(if app.mini_hud_open {
                    "📌 關閉迷你列"
                } else {
                    "📌 迷你列"
                })
                .size(12.0)
                .strong()
                .color(Color32::WHITE),
            )
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(92.0, 30.0));
            if app.mini_hud_open {
                hud_btn = hud_btn.fill(Palette::ACCENT);
            }
            if ui.add(hud_btn).clicked() {
                app.mini_hud_open = !app.mini_hud_open;
                app.save_ui_prefs();
            }

            let stop_btn = egui::Button::new(
                RichText::new("■ 停止全部")
                    .size(12.5)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(Palette::RED)
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(92.0, 30.0));
            if ui.add(stop_btn).clicked() {
                app.stop_all();
            }
        };

        if compact {
            ui.label(RichText::new(title).size(19.0).strong().color(Palette::FG));
            ui.add(egui::Label::new(RichText::new(subtitle).size(12.0).color(Palette::FG_MUTED)).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| render_actions(self, ui));
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(20.0).strong().color(Palette::FG));
                    ui.label(RichText::new(subtitle).size(12.0).color(Palette::FG_MUTED));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let stop_btn = egui::Button::new(
                        RichText::new("■ 停止全部")
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Palette::RED)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(94.0, 32.0));
                    if ui.add(stop_btn).clicked() {
                        self.stop_all();
                    }

                    ui.add_space(6.0);
                    let mut hud_btn = egui::Button::new(
                        RichText::new(if self.mini_hud_open {
                            "📌 關閉迷你列"
                        } else {
                            "📌 迷你列"
                        })
                        .size(12.0)
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(92.0, 32.0));
                    if self.mini_hud_open {
                        hud_btn = hud_btn.fill(Palette::ACCENT);
                    }
                    if ui.add(hud_btn).clicked() {
                        self.mini_hud_open = !self.mini_hud_open;
                        self.save_ui_prefs();
                    }

                    ui.add_space(6.0);
                    let guide_btn = egui::Button::new(
                        RichText::new("❓ 導覽")
                            .size(12.0)
                            .color(Palette::FG),
                    )
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(66.0, 32.0));
                    if ui.add(guide_btn).clicked() {
                        self.show_guide_modal = !self.show_guide_modal;
                    }

                    ui.add_space(6.0);
                    let (badge_text, badge_color) = self.conn_badge_info();
                    egui::Frame::new()
                        .fill(Palette::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, badge_color))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(badge_text).size(12.0).strong().color(badge_color));
                        });
                });
            });
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
    }

    pub(crate) fn render_kv_row(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, large: bool) {
        let narrow = ui.available_width() < 520.0;
        let mut rt = RichText::new(value).color(color);
        if large {
            rt = rt.size(14.5).strong();
        }
        if narrow {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{}：", label)).color(Palette::FG_MUTED));
                ui.add(egui::Label::new(rt).wrap());
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [155.0, 20.0],
                    egui::Label::new(RichText::new(format!("{}：", label)).color(Palette::FG_MUTED)),
                );
                ui.add(egui::Label::new(rt).wrap());
            });
        }
    }
}
