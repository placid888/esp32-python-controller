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
            let rate_txt = tel
                .success_rate_pct()
                .map(|r| format!("{:.1}% ({}/{})", r, tel.catches, tel.catches + tel.misses))
                .unwrap_or_else(|| "—".to_owned());
            let goal_txt = match (tel.max_casts > 0, tel.max_catches > 0) {
                (true, true) => format!("本輪 {}/{}竿 ｜ 上鉤 {}/{}", tel.run_casts, tel.max_casts, tel.run_catches, tel.max_catches),
                (true, false) => format!("本輪 {}/{}竿", tel.run_casts, tel.max_casts),
                (false, true) => format!("上鉤 {}/{}", tel.run_catches, tel.max_catches),
                (false, false) => "不限".to_owned(),
            };
            Self::render_kv_row(
                ui,
                "統計進度",
                &format!(
                    "甩竿 {} ｜ 上鉤 {} ｜ 逾時 {} ｜ 成功率 {} ｜ 目標：{}",
                    tel.casts, tel.catches, tel.misses, rate_txt, goal_txt
                ),
                Palette::FG,
                false,
            );
            let avg_pk_txt = tel
                .avg_bite_peak()
                .map(|v| format!(" ｜ 平均水花 {:.0}", v))
                .unwrap_or_default();
            Self::render_kv_row(
                ui,
                "維護與效率",
                &format!(
                    "釣餌 {} ｜ 開物 {} ｜ 清廢 {} ｜ {:.0} 竿/時 ｜ {:.0} 魚/時",
                    tel.lures,
                    tel.opens,
                    tel.trashes,
                    tel.casts_per_hour(),
                    tel.fish_per_hour()
                ),
                Palette::FG_MUTED,
                false,
            );
            Self::render_kv_row(
                ui,
                "水花音訊 (即時 / 峰值 / 門檻)",
                &format!(
                    "L:{} / P:{} / 門檻:{}{}（最近事件：{}）",
                    tel.level,
                    tel.peak,
                    tel.threshold,
                    avg_pk_txt,
                    if tel.last_event.is_empty() { "—" } else { &tel.last_event }
                ),
                Palette::FG_MUTED,
                false,
            );

            // 即時音訊音量／水花峰值歷史波形圖（含門檻紅線）
            ui.add_space(6.0);
            let chart_h = 84.0_f32;
            let chart_w = ui.available_width().max(260.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(chart_w, chart_h), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(13, 18, 28));
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, Palette::BORDER),
                egui::StrokeKind::Inside,
            );
            let max_sample = tel
                .audio_history
                .iter()
                .map(|s| s.peak.max(s.level))
                .max()
                .unwrap_or(0);
            let y_max = (tel.threshold.max(self.fishing_cfg.threshold).max(max_sample) as f32 * 1.25).max(100.0);
            let y_for = |val: f32| -> f32 {
                let norm = (val / y_max).clamp(0.0, 1.0);
                rect.max.y - 6.0 - norm * (rect.height() - 12.0)
            };
            // 門檻線
            let thr_val = if tel.threshold > 0 { tel.threshold } else { self.fishing_cfg.threshold } as f32;
            let thr_y = y_for(thr_val);
            painter.line_segment(
                [egui::pos2(rect.min.x + 4.0, thr_y), egui::pos2(rect.max.x - 4.0, thr_y)],
                Stroke::new(1.2_f32, Palette::RED),
            );
            painter.text(
                egui::pos2(rect.max.x - 8.0, (thr_y - 8.0).max(rect.min.y + 8.0)),
                egui::Align2::RIGHT_CENTER,
                format!("門檻 {}", thr_val as u32),
                egui::FontId::monospace(10.0),
                Palette::RED,
            );
            if tel.audio_history.is_empty() {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "等待 ESP32 UAC 音訊遙測波形（連線後點擊「刷新釣魚狀態」或啟動釣魚）",
                    egui::FontId::proportional(11.5),
                    Palette::FG_MUTED,
                );
            } else {
                let n = tel.audio_history.len();
                let step = (rect.width() - 12.0) / (n.max(2) - 1) as f32;
                let mut lvl_pts = Vec::with_capacity(n);
                let mut pk_pts = Vec::with_capacity(n);
                for (i, s) in tel.audio_history.iter().enumerate() {
                    let x = rect.min.x + 6.0 + i as f32 * step;
                    lvl_pts.push(egui::pos2(x, y_for(s.level as f32)));
                    pk_pts.push(egui::pos2(x, y_for(s.peak as f32)));
                }
                if lvl_pts.len() >= 2 {
                    painter.add(egui::Shape::line(lvl_pts, Stroke::new(1.5_f32, Palette::CYAN)));
                    painter.add(egui::Shape::line(pk_pts, Stroke::new(1.8_f32, Palette::GOLD)));
                }
                painter.text(
                    egui::pos2(rect.min.x + 8.0, rect.min.y + 10.0),
                    egui::Align2::LEFT_CENTER,
                    "青線=即時音量  金線=水花峰值",
                    egui::FontId::proportional(10.0),
                    Palette::FG_MUTED,
                );
            }

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(can_send, egui::Button::new("📡 訂閱即時遙測"))
                    .on_hover_text("送出 fish_subscribe，讓 ESP32 主動持續推播即時音量波形與 BOOT 開關事件")
                    .clicked()
                {
                    self.subscribe_fishing_telemetry(false);
                }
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
                    self.fishing_telemetry.reset_local_stats();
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
                if ui
                    .button("📂 開啟釣魚紀錄目錄")
                    .on_hover_text("打開 python/fishing_debug 目錄（內含 uac_fishing_log.csv 與設定檔）")
                    .clicked()
                {
                    if let Some(cfg_p) = fishing::fishing_ui_config_path() {
                        if let Some(dir) = cfg_p.parent() {
                            let target = dir.to_path_buf();
                            self.open_folder_in_explorer(&target, "釣魚紀錄目錄");
                        }
                    }
                }
            });

            // 最近釣魚事件紀錄表（最多 40 筆）
            if !tel.event_log.is_empty() {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(
                    RichText::new(format!("📋 最近釣魚事件紀錄（{} 筆）", tel.event_log.len()))
                        .size(12.0)
                        .strong()
                        .color(Palette::CYAN),
                )
                .default_open(false)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                        for ev in &tel.event_log {
                            let line = format!(
                                "[{}] {:12} ｜ 狀態:{:12} ｜ 峰值:{:4}/{:<4} ｜ 耗時:{:5}ms ｜ {}/{}",
                                ev.time_label,
                                ev.event,
                                ev.state,
                                ev.peak,
                                ev.threshold,
                                ev.elapsed_ms,
                                ev.catches,
                                ev.casts
                            );
                            let col = match ev.event.as_str() {
                                "catch" | "bite" => Palette::GREEN,
                                "timeout" | "miss" => Palette::GOLD,
                                "goal_reached" => Palette::CYAN,
                                _ => Palette::FG_MUTED,
                            };
                            ui.label(RichText::new(line).size(11.0).monospace().color(col));
                        }
                    });
                });
            }
        });

        ui.add_space(10.0);

        // 卡片 2：完整 UAC 釣魚參數設定與持久化（對齊 Python uac_fishing_ui_config.json）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("釣魚參數設定與推送（fish_config，自動記憶於 uac_fishing_ui_config.json）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("水花門檻：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.threshold).range(1..=32767));
                ui.label("甩竿鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.cast_key).desired_width(48.0));
                Self::render_hotkey_capture_btn(
                    ui,
                    &mut self.hotkey_capture_slot,
                    &mut self.hotkey_capture_hint,
                    "fish_cast_key",
                    &mut self.fishing_cfg.cast_key,
                );
                ui.label("互動鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.interact_key).desired_width(48.0));
                Self::render_hotkey_capture_btn(
                    ui,
                    &mut self.hotkey_capture_slot,
                    &mut self.hotkey_capture_hint,
                    "fish_interact_key",
                    &mut self.fishing_cfg.interact_key,
                );
                ui.label("目標竿數(0=不限)：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.max_casts).range(0..=9999));
                ui.label("目標上鉤(0=不限)：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.max_catches).range(0..=9999));
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("釣餌鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.lure_key).desired_width(42.0));
                ui.label("上餌間隔(秒)：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.lure_interval_s).range(0..=86400));
                ui.label("開物鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.open_key).desired_width(42.0));
                ui.label("每幾竿開物：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.open_every).range(0..=9999));
                ui.label("清廢鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.trash_key).desired_width(42.0));
                ui.label("每幾竿清廢：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.trash_every).range(0..=9999));
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.fishing_cfg.boot_auto_audio,
                    "按 ESP32 BOOT 鍵開釣時自動切至釣魚喇叭、收竿自動還原",
                );
                ui.checkbox(
                    &mut self.fishing_cfg.sync_game_sound,
                    "開釣／收竿自動切換遊戲音效熱鍵：",
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.fishing_cfg.game_sound_hotkey)
                        .desired_width(110.0),
                );
                Self::render_hotkey_capture_btn(
                    ui,
                    &mut self.hotkey_capture_slot,
                    &mut self.hotkey_capture_hint,
                    "fish_game_sound_hotkey",
                    &mut self.fishing_cfg.game_sound_hotkey,
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let push_btn = egui::Button::new(
                    RichText::new("💾 儲存並推送設定至 ESP32").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                if ui.add_enabled(can_send, push_btn).clicked() {
                    self.save_and_push_fishing_config(true);
                }
                if ui.button("💾 僅儲存設定").clicked() {
                    self.save_and_push_fishing_config(false);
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
