//! 專業技能頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_profession(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let preset = &PROFESSION_PRESETS[self.prof_preset_idx];
        let running = self.prof_runner.is_running();
        let (sent, total) = self.prof_runner.progress();

        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }

        // 卡片 0（Phase 12）：戰後自動拾取與自動剝皮（非阻塞狀態機，進戰立刻中止）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("🔪 戰後自動拾取與自動剝皮（脫戰觸發、重進戰立刻讓位）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.settings_draft.profession_assist.auto_loot,
                    "戰後自動互動拾取",
                );
                ui.checkbox(
                    &mut self.settings_draft.profession_assist.auto_skin,
                    "拾取後順便自動剝皮",
                );
                ui.label("互動鍵:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.profession_assist.interact_key)
                        .desired_width(42.0),
                );
                ui.label("剝皮鍵(留空同互動):");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.profession_assist.skin_key)
                        .desired_width(42.0),
                );
                ui.label("次數:");
                ui.add(
                    egui::DragValue::new(&mut self.settings_draft.profession_assist.skin_attempts)
                        .range(1..=5),
                );
                if ui
                    .add(
                        egui::Button::new("💾 儲存戰後輔助設定")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let (Some(cfg_path), Some(bdir)) =
                        (self.loaded_config.source_path.clone(), backup_directory())
                    {
                        match save_runtime_settings_safely(
                            &cfg_path,
                            &bdir,
                            &self.settings_draft_profile,
                            &self.settings_draft,
                        ) {
                            Ok(_) => {
                                self.prof_hint = "✅ 已無損儲存戰後自動拾取／剝皮設定（重啟戰鬥循環生效）。".to_owned();
                                self.push_log(format!("[生活專業] {}", self.prof_hint));
                                self.backup_files = list_backups();
                                self.reload_config();
                            }
                            Err(err) => {
                                self.prof_hint = format!("❌ 儲存失敗：{}", err);
                                self.push_log(format!("[生活專業錯誤] {}", err));
                            }
                        }
                    } else {
                        self.prof_hint = "找不到 config.json 或備份目錄，無法存檔。".to_owned();
                    }
                }
            });
            ui.label(
                RichText::new("安全原則：需於遊戲「系統 → 控制」開啟互動鍵與自動拾取；僅在戰鬥持續 ≥ 1.5 秒後脫戰才觸發，中途引到新怪立刻取消。")
                    .size(11.5)
                    .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("⛏ 採礦／採草＋自動上坐騎：")
                        .size(12.0)
                        .strong()
                        .color(Palette::CYAN),
                );
                ui.label("坐騎鍵:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.gather_mount_key)
                        .desired_width(48.0)
                        .hint_text("如 x"),
                );
                ui.label("讀條等待(ms):");
                ui.add(egui::DragValue::new(&mut self.gather_cast_ms).range(800..=6000));
                let can_send =
                    self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                if ui
                    .add_enabled(
                        can_send && !self.gather_runner.is_pending(),
                        egui::Button::new("⛏ 立即採集並上坐騎")
                            .fill(Palette::GREEN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let ik = self.settings_draft.profession_assist.interact_key.clone();
                    match self.gather_runner.trigger(
                        Instant::now(),
                        &ik,
                        &self.gather_mount_key,
                        self.gather_cast_ms,
                    ) {
                        Ok((key, will_mount)) => {
                            let payload = json!({ "action": "tap", "key": key });
                            if let Err(err) = self.transport.send_command(&payload, "採集互動鍵") {
                                self.gather_runner.stop();
                                self.prof_hint = format!("送出採集鍵失敗：{}", err);
                            } else if will_mount {
                                self.prof_hint = format!(
                                    "已送出採集鍵 [{}]，將於 {}ms 後自動上坐騎…",
                                    key, self.gather_cast_ms
                                );
                            } else {
                                self.prof_hint = format!(
                                    "已送出採集鍵 [{}]（坐騎鍵留空，略過自動上坐騎）。",
                                    key
                                );
                            }
                            self.push_log(format!("[採集輔助] {}", self.prof_hint));
                        }
                        Err(err) => {
                            self.prof_hint = format!("❌ {}", err);
                        }
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 卡片 1：批量加工節拍器
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("非阻塞批量加工／分解／開箱節拍器")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running {
                        let stop_btn = egui::Button::new(
                            RichText::new("■ 停止節拍器").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::RED);
                        if ui.add(stop_btn).clicked() {
                            self.prof_runner.stop();
                            self.prof_hint = "已手動停止批量加工節拍器。".to_owned();
                        }
                    } else {
                        let start_btn = egui::Button::new(
                            RichText::new("▶ 開始批量節拍").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::ACCENT);
                        if ui.add(start_btn).clicked() {
                            if self.transport.output_mode() == OutputMode::Normal
                                && !self.transport.is_open()
                            {
                                self.prof_hint =
                                    "實機模式請先至「戰鬥主控台」按「初始化 UDP」再啟動。".to_owned();
                            } else {
                                let cnt = self.prof_count_str.trim().parse::<u32>().unwrap_or(0);
                                let ms = self.prof_interval_str.trim().parse::<u32>().unwrap_or(0);
                                match self.prof_runner.start(Instant::now(), &self.prof_key, cnt, ms) {
                                    Ok(()) => {
                                        self.prof_hint = format!(
                                            "已啟動批量節拍：按鍵 [{}]，共 {} 次，間隔 {} ms。",
                                            self.prof_key, cnt, ms
                                        );
                                        self.push_log(format!("[生活專業] {}", self.prof_hint));
                                    }
                                    Err(e) => self.prof_hint = format!("參數錯誤：{}", e),
                                }
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label("觸發按鍵：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_key).desired_width(56.0),
                );
                ui.label("總次數 (1~500)：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_count_str).desired_width(60.0),
                );
                ui.label("間隔 ms (500~30000)：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_interval_str).desired_width(72.0),
                );
                if running {
                    ui.label(
                        RichText::new(format!("● 執行進度：{}/{}", sent, total))
                            .strong()
                            .color(Palette::GREEN),
                    );
                }
            });
            if !self.prof_hint.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&self.prof_hint).size(12.0).color(Palette::CYAN));
            }
        });

        ui.add_space(10.0);

        // 卡片 2：常用專業巨集範本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("常用生活專業巨集範本")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            let prev_idx = self.prof_preset_idx;
            ui.horizontal_wrapped(|ui| {
                ui.label("選擇專業：");
                egui::ComboBox::from_id_salt("prof_preset_combo")
                    .width(200.0)
                    .truncate()
                    .selected_text(preset.label)
                    .show_ui(ui, |ui| {
                        for (idx, item) in PROFESSION_PRESETS.iter().enumerate() {
                            ui.selectable_value(&mut self.prof_preset_idx, idx, item.label);
                        }
                    });
                if ui.button("複製巨集").clicked() {
                    ctx.copy_text(preset.macro_text.to_owned());
                    self.prof_hint = format!("已複製「{}」巨集至剪貼簿。", preset.label);
                }
            });
            if self.prof_preset_idx != prev_idx && !running {
                self.prof_interval_str =
                    PROFESSION_PRESETS[self.prof_preset_idx].default_interval_ms.to_string();
            }

            let cur = &PROFESSION_PRESETS[self.prof_preset_idx];
            ui.add_space(6.0);
            ui.label(RichText::new(cur.note).size(12.0).color(Palette::FG_MUTED));
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.label(RichText::new(cur.macro_text).monospace().color(Palette::FG));
                });
        });
    }
}
