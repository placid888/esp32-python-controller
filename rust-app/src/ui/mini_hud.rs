//! 實戰懸浮小視窗（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    /// 繪製實戰置頂懸浮小視窗（Mini HUD，原生無邊框置頂 Immediate Viewport）
    pub(crate) fn render_mini_hud_viewport(&mut self, ctx: &egui::Context) {
        if !self.mini_hud_open {
            return;
        }
        let expanded = self.mini_hud_expanded;
        let width = if expanded { 575.0 } else { 155.0 };
        let height = if expanded { 68.0 } else { 38.0 };

        let vp_id = egui::ViewportId::from_hash_of("esp32_rust_mini_hud");
        let builder = egui::ViewportBuilder::default()
            .with_title("ESP32 迷你控制列")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_inner_size([width, height]);

        ctx.show_viewport_immediate(vp_id, builder, |hud_ctx, _class| {
            let running = self.vision.is_combat_running();
            let is_dry = self.transport.output_mode() == OutputMode::DryRun;
            let aoe_on = self.vision.is_aoe_active();
            let vsnap = self.vision.snapshot();

            let (mon_text, mon_bg, border_col) = if running {
                if is_dry {
                    ("● DRY", Color32::from_rgb(0x7f, 0x1d, 0x1d), Palette::RED)
                } else if aoe_on {
                    ("🔥 AoE", Color32::from_rgb(0xc2, 0x41, 0x0c), Palette::GOLD)
                } else {
                    ("● 監控中", Color32::from_rgb(0x15, 0x80, 0x3d), Palette::GREEN)
                }
            } else {
                ("▶ 監控", Palette::BG_BTN, Palette::BORDER)
            };

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x16, 0x1b, 0x26))
                        .stroke(Stroke::new(2.0_f32, border_col))
                        .inner_margin(egui::Margin::symmetric(6, 5)),
                )
                .show(hud_ctx, |ui| {
                    ui.horizontal(|ui| {
                        // 左側拖曳把手（按住拖曳移動懸浮列）
                        let grip = ui.add(
                            egui::Label::new(
                                RichText::new("☰").size(13.0).strong().color(Palette::FG_MUTED),
                            )
                            .sense(egui::Sense::drag()),
                        );
                        if grip.drag_started() {
                            hud_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(mon_text)
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(mon_bg)
                                .corner_radius(CornerRadius::same(4)),
                            )
                            .clicked()
                        {
                            self.toggle_combat_loop();
                        }

                        if expanded {
                            let aoe_btn_txt = if aoe_on { "🔥 AoE" } else { "🎯 單體" };
                            let aoe_btn_bg = if aoe_on {
                                Color32::from_rgb(0xc2, 0x41, 0x0c)
                            } else {
                                Palette::BG_BTN
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(aoe_btn_txt)
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(aoe_btn_bg)
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                let next = self.vision.toggle_aoe();
                                self.push_log(format!(
                                    "[迷你列] 已切換為：{}",
                                    if next { "群怪 AoE" } else { "單體模式" }
                                ));
                            }

                            // 迷你列一鍵場景快選（單刷／副本／木樁）
                            for sc_id in ["solo", "dungeon", "dummy"] {
                                if let Some(sc) = find_scene(sc_id) {
                                    let is_cur = self.active_scene_id == sc.id;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(sc.short_label)
                                                    .size(10.5)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(if is_cur {
                                                Palette::ACCENT
                                            } else {
                                                Palette::BG_BTN
                                            })
                                            .corner_radius(CornerRadius::same(4)),
                                        )
                                        .clicked()
                                    {
                                        self.apply_scene_mode(sc.id);
                                    }
                                }
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⟳ 重載")
                                            .size(10.5)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(if self.reload_prompter.is_pending() {
                                        Palette::GOLD
                                    } else {
                                        Palette::BG_BTN
                                    })
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .on_hover_text("安全切回魔獸且脫戰時送出 Ctrl+Shift+F11 觸發重新載入確認")
                                .clicked()
                            {
                                let esp_ready = self.transport.is_open()
                                    && self.transport.output_mode() == OutputMode::Normal;
                                match self.reload_prompter.request(
                                    "迷你列：遊戲重新載入",
                                    esp_ready,
                                    Instant::now(),
                                ) {
                                    Ok(()) => self.push_log("[遊戲重載] 已排程，切回魔獸且脫戰將自動跳出重新載入確認。"),
                                    Err(msg) => self.push_log(format!("[遊戲重載] {}", msg)),
                                }
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⛔ 急停")
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Palette::RED)
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                self.stop_all();
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×").size(11.0).color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.mini_hud_open = false;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if expanded { "◂" } else { "▸" })
                                            .size(12.0)
                                            .color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.mini_hud_expanded = !self.mini_hud_expanded;
                            }
                        });
                    });

                    if expanded {
                        ui.add_space(2.0);
                        let status_line = if running {
                            let boss_tag = if vsnap.tactics.boss_mode_active {
                                "｜王戰"
                            } else {
                                ""
                            };
                            format!(
                                "心跳:{} ｜ 身分:{} {} ｜ Grab:{:.1}ms",
                                vsnap.safety.heartbeat_state.label(),
                                vsnap.safety.identity_state.label(),
                                boss_tag,
                                vsnap.avg_grab_ms
                            )
                        } else {
                            "待命中（拖曳 ☰ 移動，點 ▶ 立即啟動戰鬥循環）".to_owned()
                        };
                        ui.label(RichText::new(status_line).size(10.5).color(Palette::FG_MUTED));
                    }
                });

            if hud_ctx.input(|i| i.viewport().close_requested()) {
                self.mini_hud_open = false;
            }
        });
    }
}
