//! 自動釣魚頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_fishing(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let can_send = self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;

        // 卡片 0（Phase 15）：Windows 釣魚音訊裝置一鍵切換（ESP32 Fishing Speaker ↔ 原喇叭）
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("🔊 Windows 釣魚音訊輸出切換（ESP32 UAC 喇叭）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新整理裝置").clicked() {
                        self.audio_devices = list_active_playback_devices();
                        self.audio_current_default_id = get_default_playback_id();
                        self.fishing_hint = format!("已偵測到 {} 個啟用中的播放裝置。", self.audio_devices.len());
                    }
                });
            });
            ui.add_space(4.0);
            let cur_label = self
                .audio_current_default_id
                .as_deref()
                .map(|id| label_for_id(&self.audio_devices, id))
                .unwrap_or("未知裝置");
            let esp_dev = find_esp32_speaker(&self.audio_devices).cloned();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("目前預設播放：{}", cur_label))
                        .size(12.0)
                        .color(Palette::CYAN),
                );
                ui.separator();
                let esp_txt = esp_dev
                    .as_ref()
                    .map(|d| format!("✅ 已偵測：{}", d.label))
                    .unwrap_or_else(|| "⚠ 未偵測到 ESP32 Fishing Speaker".to_owned());
                ui.label(
                    RichText::new(esp_txt)
                        .size(12.0)
                        .color(if esp_dev.is_some() { Palette::GREEN } else { Palette::GOLD }),
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        esp_dev.is_some(),
                        egui::Button::new("🔊 一鍵切至 ESP32 釣魚喇叭")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(target) = &esp_dev {
                        if self.audio_prev_default_id.is_none() {
                            if let Some(cur_id) = get_default_playback_id() {
                                if !cur_id.eq_ignore_ascii_case(&target.id) {
                                    self.audio_prev_default_id = Some(cur_id);
                                }
                            }
                        }
                        match set_default_playback_id(&target.id) {
                            Ok(()) => {
                                self.audio_current_default_id = Some(target.id.clone());
                                self.fishing_hint = format!("✅ 已切換 Windows 預設音訊至：{}", target.label);
                                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                            }
                            Err(err) => {
                                self.fishing_hint = format!("❌ 切換音訊失敗：{}", err);
                                self.push_log(format!("[音訊錯誤] {}", err));
                            }
                        }
                    }
                }
                if ui
                    .add_enabled(
                        self.audio_prev_default_id.is_some(),
                        egui::Button::new("↩ 還原原本喇叭")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(prev_id) = self.audio_prev_default_id.clone() {
                        match set_default_playback_id(&prev_id) {
                            Ok(()) => {
                                self.audio_current_default_id = Some(prev_id.clone());
                                let lbl = label_for_id(&self.audio_devices, &prev_id).to_owned();
                                self.fishing_hint = format!("✅ 已還原 Windows 預設音訊至：{}", lbl);
                                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                            }
                            Err(err) => {
                                self.fishing_hint = format!("❌ 還原音訊失敗：{}", err);
                                self.push_log(format!("[音訊錯誤] {}", err));
                            }
                        }
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 卡片 1：ESP32-S3 UAC 釣魚即時狀態與遠端控制
        let tel = self.fishing_telemetry.clone();
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ESP32-S3 UAC 音訊釣魚監控與遠端控制")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge_col = if tel.armed { Palette::GREEN } else { Palette::FG_MUTED };
                    ui.label(
                        RichText::new(if tel.armed { "● 釣魚啟動中" } else { "○ 待命中" })
                            .strong()
                            .color(badge_col),
                    );
                });
            });
            ui.add_space(8.0);

            Self::render_kv_row(ui, "目前狀態", &tel.state, Palette::CYAN, true);
            Self::render_kv_row(
                ui,
                "統計進度",
                &format!(
                    "拋竿 {} 次 ｜ 上鉤 {} 次 ｜ 漏竿 {} 次 ｜ 目標 {} 次",
                    tel.casts, tel.catches, tel.misses, tel.goal
                ),
                Palette::FG,
                false,
            );
            Self::render_kv_row(
                ui,
                "水花音訊峰值 / 閾值",
                &format!(
                    "{} / {}（最近事件：{}）",
                    tel.peak,
                    tel.threshold,
                    if tel.last_event.is_empty() { "—" } else { &tel.last_event }
                ),
                Palette::FG_MUTED,
                false,
            );

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(can_send, egui::Button::new("刷新釣魚狀態")).clicked() {
                    let _ = self.transport.send_command(&cmd_fish_status(), "Fishing.status");
                }
                let stop_btn = egui::Button::new(
                    RichText::new("■ 遠端急停 (fish_stop)").strong().color(Color32::WHITE),
                )
                .fill(Palette::RED);
                if ui.add_enabled(can_send, stop_btn).clicked() {
                    let _ = self.transport.send_command(&cmd_fish_stop(), "Fishing.stop");
                }
                if ui.add_enabled(can_send, egui::Button::new("歸零統計")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_reset_stats(), "Fishing.reset");
                    self.clear_loot();
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：上釣餌")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("lure"), "Fishing.lure");
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：開物品")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("open"), "Fishing.open");
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：清廢物")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("trash"), "Fishing.trash");
                }
            });
        });

        ui.add_space(10.0);

        // 卡片 2：推送 UAC 釣魚參數（fish_config）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("釣魚參數推送（fish_config）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("拋竿鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.cast_key).desired_width(48.0));
                ui.label("水花閾值：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.threshold).range(100..=32767));
                ui.label("目標上鉤（0=不限）：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.goal_catches).range(0..=9999));
                ui.label("上餌間隔(秒)：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.lure_interval_sec).range(0..=3600));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let push_btn = egui::Button::new(
                    RichText::new("推送設定至 ESP32").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                if ui.add_enabled(can_send, push_btn).clicked() {
                    match cmd_fish_config(&self.fishing_cfg) {
                        Ok(cmd) => match self.transport.send_command(&cmd, "Fishing.config") {
                            Ok(_) => self.fishing_hint = "已排入 fish_config 指令。".to_owned(),
                            Err(e) => self.fishing_hint = format!("送出失敗：{}", e),
                        },
                        Err(e) => self.fishing_hint = format!("參數錯誤：{}", e),
                    }
                }
                if !self.fishing_hint.is_empty() {
                    ui.label(RichText::new(&self.fishing_hint).color(Palette::GREEN));
                }
            });
        });

        ui.add_space(10.0);

        self.render_loot_card(ui);
        ui.add_space(10.0);

        // 卡片 3：魔獸釣魚與音效巨集範本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("魔獸釣魚與音效切換巨集（一鍵複製）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            for (title, body) in FISHING_MACROS {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong().color(Palette::CYAN));
                    if ui.button("複製巨集").clicked() {
                        ctx.copy_text(body.to_owned());
                        self.fishing_hint = format!("已複製「{}」至剪貼簿。", title);
                    }
                });
                ui.label(RichText::new(body).size(11.5).monospace().color(Palette::FG_MUTED));
                ui.add_space(4.0);
            }
        });
    }
}
