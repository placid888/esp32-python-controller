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
            .with_resizable(true)
            .with_min_inner_size([90.0, 26.0])
            .with_taskbar(false)
            .with_inner_size([width, height]);

        ctx.show_viewport_immediate(vp_id, builder, |hud_ctx, _class| {
            // 依目前視窗大小等比例縮放文字（拖右下角調整大小時跟著變大變小）
            let cur = hud_ctx.input(|i| i.viewport().inner_rect).map(|r| r.size());
            let s = cur.map(|c| (c.x / width).min(c.y / height)).unwrap_or(1.0).clamp(0.6, 2.5);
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
                    // 整個視窗空白處都能按住拖曳移動（按鈕仍可正常點）
                    let bg = ui.interact(ui.max_rect(), egui::Id::new("mini_hud_bg_drag"), egui::Sense::click_and_drag());
                    if bg.drag_started() || bg.is_pointer_button_down_on() && hud_ctx.input(|i| i.pointer.is_decidedly_dragging()) {
                        hud_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.horizontal_wrapped(|ui| {
                        // 左側拖曳把手（按住拖曳移動懸浮列）
                        let grip = ui.add(
                            egui::Label::new(
                                RichText::new("☰").size(13.0 * s).strong().color(Palette::FG_MUTED),
                            )
                            .sense(egui::Sense::drag()),
                        );
                        if grip.drag_started() || grip.is_pointer_button_down_on() {
                            hud_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(mon_text)
                                        .size(11.5 * s)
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
                                            .size(11.0 * s)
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
                                                    .size(10.5 * s)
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
                                            .size(10.5 * s)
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
                                            .size(11.0 * s)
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
                                        RichText::new("×").size(11.0 * s).color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.mini_hud_open = false;
                                self.save_ui_prefs();
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if expanded { "－" } else { "＋" })
                                            .size(12.0 * s)
                                            .color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(if expanded { "收合成小按鈕" } else { "展開完整控制列" })
                                .clicked()
                            {
                                self.mini_hud_expanded = !self.mini_hud_expanded;
                                self.save_ui_prefs();
                                // 切換時回到該模式的預設大小（之後仍可拖右下角調整）
                                let (w, h) = if self.mini_hud_expanded { (575.0, 68.0) } else { (155.0, 38.0) };
                                hud_ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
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
                            "待命中（按住空白處拖曳移動、拖右下角調整大小，點 ▶ 啟動戰鬥循環）".to_owned()
                        };
                        ui.label(RichText::new(status_line).size(10.5 * s).color(Palette::FG_MUTED));
                    }
                });

            // 右下角縮放把手（無邊框視窗沒有系統邊框可拉，自己畫一個）
            egui::Area::new(egui::Id::new("mini_hud_resize_grip"))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-1.0, -1.0))
                .order(egui::Order::Foreground)
                .show(hud_ctx, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::drag());
                    let col = if resp.hovered() { Palette::FG } else { Palette::FG_MUTED };
                    for k in 0..3 {
                        let o = 3.0 + k as f32 * 3.0;
                        ui.painter().line_segment(
                            [egui::pos2(rect.right() - o, rect.bottom() - 1.0), egui::pos2(rect.right() - 1.0, rect.bottom() - o)],
                            Stroke::new(1.0_f32, col),
                        );
                    }
                    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeNwSe).on_hover_text("拖曳調整大小");
                    if resp.drag_started() || resp.is_pointer_button_down_on() {
                        hud_ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(egui::viewport::ResizeDirection::SouthEast));
                    }
                });

            if hud_ctx.input(|i| i.viewport().close_requested()) {
                self.mini_hud_open = false;
                self.save_ui_prefs();
            }
        });
    }
}
