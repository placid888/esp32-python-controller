//! 戰報頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_reports(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.render_reports_single(ctx, ui);
        ui.add_space(10.0);
        self.render_damage_card(ui);
        ui.add_space(10.0);
        self.render_optimizer_card(ui);
    }

    /// 本場傷害結算（插件 C_DamageMeter 色條）
    pub(crate) fn render_damage_card(&mut self, ui: &mut egui::Ui) {
        let Some(rep) = &self.current_report else {
            return;
        };
        let lines = combat_report::format_damage_lines(rep);
        if lines.is_empty() {
            return;
        }
        card_frame().show(ui, |ui| {
            for (i, line) in lines.iter().enumerate() {
                let text = RichText::new(line);
                ui.label(if i == 0 { text.strong().size(14.0) } else { text.color(Palette::FG_MUTED) });
            }
        });
    }

    /// 跨場分析：彙整多場紀錄、連點冗餘建議、一鍵套用防連發冷卻、歸零戰鬥紀錄
    pub(crate) fn render_optimizer_card(&mut self, ui: &mut egui::Ui) {
        let sum = self.active_profile_summary();
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("跨場分析與最佳化（目前職業／專精）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("分類：").color(Palette::FG_MUTED));
                for (id, label) in [("all", "全部"), ("world", "野外"), ("dungeon", "副本"), ("pvp", "PvP")] {
                    if pill_choice(ui, self.opt_category == id, label).clicked() {
                        self.opt_category = id.to_owned();
                    }
                }
                if ui.button("🔄 重新分析").clicked() {
                    let files = list_fight_files();
                    let (cls, spec) = sum
                        .as_ref()
                        .map(|s| (s.selected_class.clone(), s.selected_spec.clone()))
                        .unwrap_or_default();
                    let summary = combat_optimizer::analyze_history(
                        &files,
                        Some(cls.as_str()).filter(|c| !c.is_empty()),
                        Some(spec.as_str()).filter(|c| !c.is_empty()),
                        Some(self.opt_category.as_str()),
                        500,
                    );
                    self.opt_text = combat_optimizer::format_summary(&summary, &cls);
                    self.opt_summary = Some(summary);
                }
            });
            if !self.opt_text.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(&self.opt_text).color(Palette::FG));
            }
            let tuning = self
                .opt_summary
                .as_ref()
                .map(|s| s.spam_tuning.clone())
                .unwrap_or_default();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if !tuning.is_empty()
                    && ui
                        .button("🔧 套用防連發建議到目前專精")
                        .on_hover_text("只會把冷卻調高，不會調低；寫入前自動備份")
                        .clicked()
                {
                    let profile = self.selected_profile.clone();
                    let mut changed_keys = Vec::new();
                    let ok = self.run_profile_admin(|root| {
                        let changed = combat_optimizer::apply_spam_tuning(root, &profile, &tuning)?;
                        if changed.is_empty() {
                            return Err("目前冷卻已經不低於建議值，不需要調整".to_owned());
                        }
                        changed_keys = changed.clone();
                        Ok(format!("已調高鍵 {} 的防連發冷卻", changed.join("、")))
                    });
                    if ok {
                        self.opt_text = format!("{}\n✅ 已套用：鍵 {}", self.opt_text, changed_keys.join("、"));
                    } else {
                        self.opt_text = format!("{}\n{}", self.opt_text, self.profile_admin_hint);
                    }
                }
                ui.separator();
                ui.label(RichText::new("自動保留上限(0=不限):").size(12.0).color(Palette::FG_MUTED));
                if ui
                    .add(
                        egui::DragValue::new(&mut self.combat_log_keep_files)
                            .range(0..=500)
                            .suffix(" 筆"),
                    )
                    .changed()
                {
                    self.save_ui_prefs();
                }
                if ui
                    .button("🧹 立即清理舊紀錄")
                    .on_hover_text("依保留上限刪除最舊的 fight_*.jsonl，保留最新 N 筆")
                    .clicked()
                {
                    if self.combat_log_keep_files == 0 {
                        self.opt_text = "目前保留上限為 0（不限），不會刪除舊紀錄。".to_owned();
                    } else if let Some(dir) = combat_recorder::combat_logs_directory() {
                        let removed = combat_recorder::prune_old_fight_logs(
                            &dir,
                            self.combat_log_keep_files,
                            None,
                        );
                        self.fight_files = list_fight_files();
                        self.selected_fight_idx = 0;
                        self.current_report =
                            self.fight_files.first().map(|p| analyze_fight_file(p));
                        self.opt_text = format!(
                            "已清理 {} 筆過舊戰鬥紀錄（目前保留最新 {} 筆）。",
                            removed,
                            self.fight_files.len()
                        );
                        self.push_log(format!("[戰鬥紀錄] {}", self.opt_text));
                    }
                }
                let clear_label = if self.opt_clear_armed {
                    RichText::new("確定刪除全部戰鬥紀錄？再按一次（無法復原）").color(Palette::GOLD)
                } else {
                    RichText::new("🗑 歸零戰鬥紀錄")
                };
                if ui
                    .button(clear_label)
                    .on_hover_text("刪除 combat_logs 內所有 fight_*.jsonl，方便進副本／戰場前重新記錄")
                    .clicked()
                {
                    if !self.opt_clear_armed {
                        self.opt_clear_armed = true;
                    } else {
                        self.opt_clear_armed = false;
                        if self.recorder.is_recording() {
                            self.opt_text = "戰鬥紀錄中，請先停止戰鬥循環再歸零。".to_owned();
                        } else if let Some(dir) = combat_recorder::combat_logs_directory() {
                            let n = combat_optimizer::clear_combat_logs(&dir);
                            self.fight_files = list_fight_files();
                            self.selected_fight_idx = 0;
                            self.current_report = None;
                            self.opt_summary = None;
                            self.opt_text = format!("已刪除 {} 筆戰鬥紀錄。", n);
                            self.push_log(format!("[戰鬥紀錄] 已歸零，刪除 {} 筆。", n));
                        }
                    }
                }
            });
        });
    }

    pub(crate) fn render_reports_single(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let refresh_btn = egui::Button::new(
                RichText::new("重新掃描戰鬥紀錄").strong().color(Color32::WHITE),
            )
            .fill(Palette::ACCENT);
            if ui.add(refresh_btn).clicked() {
                self.fight_files = list_fight_files();
                self.selected_fight_idx = 0;
                self.current_report = self.fight_files.first().map(|p| analyze_fight_file(p));
                self.report_hint = format!("已掃描到 {} 筆戰鬥紀錄。", self.fight_files.len());
            }
            if ui
                .button("📂 開啟戰報目錄")
                .on_hover_text("使用 Windows 檔案總管打開 python/combat_logs 目錄")
                .clicked()
            {
                if let Some(dir) = combat_recorder::combat_logs_directory() {
                    self.open_folder_in_explorer(&dir, "戰鬥紀錄目錄");
                }
            }

            if !self.fight_files.is_empty() {
                let prev = self.selected_fight_idx;
                let cur_name = self.fight_files[self.selected_fight_idx]
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("fight");
                egui::ComboBox::from_id_salt("fight_report_selector")
                    .width(210.0)
                    .truncate()
                    .selected_text(cur_name)
                    .show_ui(ui, |ui| {
                        for (idx, p) in self.fight_files.iter().enumerate() {
                            let label = p.file_name().and_then(|n| n.to_str()).unwrap_or("fight");
                            ui.selectable_value(&mut self.selected_fight_idx, idx, label);
                        }
                    });
                if self.selected_fight_idx != prev {
                    self.current_report = Some(analyze_fight_file(&self.fight_files[self.selected_fight_idx]));
                }
            }

            let mut want_push_lcd = false;
            if let Some(rep) = &self.current_report {
                if ui.button("複製戰報摘要").clicked() {
                    ctx.copy_text(format_report_text(rep));
                    self.report_hint = "已複製戰鬥報告摘要至剪貼簿。".to_owned();
                }
                let can_send =
                    self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                if ui
                    .add_enabled(
                        can_send && rep.error.is_none(),
                        egui::Button::new("📺 推播結算至 ESP32 LCD")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    want_push_lcd = true;
                }
            }
            ui.checkbox(&mut self.auto_push_summary_lcd, "戰後自動推播 LCD");
            if want_push_lcd {
                if let Some(rep) = self.current_report.clone() {
                    self.push_report_to_lcd(&rep);
                }
            }
            if !self.report_hint.is_empty() {
                ui.label(RichText::new(&self.report_hint).color(Palette::GREEN));
            }
        });

        ui.add_space(10.0);

        // Phase 16：直接解析魔獸 `_retail_\Logs\WoWCombatLog-*.txt` 最新一場真實傷害戰報
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("⚔ 魔獸 WoWCombatLog 最新一場真實傷害分析（唯讀尾端 4MB）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                if ui
                    .add(
                        egui::Button::new("讀取最新 WoWCombatLog")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(path) = find_latest_combatlog_file() {
                        let parsed = analyze_combatlog_file(&path);
                        self.report_hint = format!("已解析魔獸戰報：{}", parsed.file_name);
                        self.wow_combatlog_report = Some(parsed);
                    } else {
                        self.report_hint = "找不到魔獸 _retail_\\Logs\\WoWCombatLog-*.txt（請確認遊戲內已執行 /combatlog）。".to_owned();
                    }
                }
                let can_send = self.cyd_client.is_open()
                    || self.transport.is_open()
                    || self.transport.output_mode() == OutputMode::DryRun;
                let mut push_cl = false;
                if let Some(cl) = &self.wow_combatlog_report {
                    if ui
                        .add_enabled(
                            can_send && cl.error.is_none(),
                            egui::Button::new("📺 推播真實 DPS 至螢幕 (LCD / CYD)")
                                .fill(Palette::BG_BTN)
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        push_cl = true;
                    }
                }
                if push_cl {
                    if let Some(cl) = self.wow_combatlog_report.clone() {
                        let m = LcdCombatMetrics {
                            dps: cl.dps,
                            total: cl.total_damage,
                            crit_pct: cl.crit_pct,
                            in_dodge: cl.in_dodge,
                            in_parry: cl.in_parry,
                            in_block: cl.in_block,
                            interrupts: cl.interrupts_done,
                            out_miss: cl.out_miss,
                            top_spells: cl.top_spells.clone(),
                        };
                        self.push_custom_lcd_summary_now(&m, None);
                        self.report_hint = "已推播 WoWCombatLog 真實傷害結算至螢幕。".to_owned();
                    }
                }
            });
            if let Some(cl) = &self.wow_combatlog_report {
                ui.add_space(6.0);
                if let Some(err) = &cl.error {
                    Self::render_kv_row(ui, "解析提示", err, Palette::GOLD, false);
                } else {
                    Self::render_kv_row(
                        ui,
                        "角色 / 時長 / 真實 DPS",
                        &format!(
                            "{}  ｜  {:.1} 秒  ｜  {:.0} DPS（總傷 {:.0}）",
                            cl.player_name, cl.duration_s, cl.dps, cl.total_damage
                        ),
                        Palette::GREEN,
                        true,
                    );
                    Self::render_kv_row(
                        ui,
                        "爆擊率 / 斷法數",
                        &format!(
                            "{:.1}%（{}/{} 次）  ｜  成功斷法 {} 次",
                            cl.crit_pct, cl.crit_hits, cl.total_hits, cl.interrupts_done
                        ),
                        Palette::CYAN,
                        false,
                    );
                    if !cl.top_spells.is_empty() {
                        let sp_str = cl
                            .top_spells
                            .iter()
                            .map(|(n, d, c)| format!("{} ({:.0} / {}次)", n, d, c))
                            .collect::<Vec<_>>()
                            .join("  ｜  ");
                        Self::render_kv_row(ui, "傷害前 4 名技能", &sp_str, Palette::FG, false);
                    }
                }
            }
        });
        ui.add_space(10.0);

        let Some(rep) = &self.current_report else {
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("尚未在 python/combat_logs/ 偵測到 fight_*.jsonl 戰鬥紀錄檔。")
                        .color(Palette::FG_MUTED),
                );
            });
            return;
        };

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("戰鬥效能總覽 — {}", rep.file_name))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            if let Some(err) = &rep.error {
                Self::render_kv_row(ui, "解析錯誤", err, Palette::RED, false);
                return;
            }
            Self::render_kv_row(ui, "職業 / 專精", &rep.class_spec_zh(), Palette::FG, false);
            Self::render_kv_row(
                ui,
                "時長 / 送鍵 / APM",
                &format!(
                    "{:.1} 秒  ｜  {} 次  ｜  {:.1} APM",
                    rep.duration_s, rep.total_dispatches, rep.apm
                ),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(
                ui,
                "深度效率 (GCD 利用率)",
                &format!(
                    "有效施放 {} 次（{:.1} CPM） ｜ 利用率 {:.1}%（基準 GCD {:.1}s）",
                    rep.effective_casts, rep.casts_per_min, rep.utilization_pct, rep.gcd_s
                ),
                if rep.utilization_pct >= 80.0 {
                    Palette::GREEN
                } else if rep.utilization_pct >= 55.0 {
                    Palette::GOLD
                } else {
                    Palette::RED
                },
                true,
            );
            if let Some(dps) = rep.combatlog_dps {
                let dmg_line = format!(
                    "DPS {:.0}  ｜  總傷 {:.0}  ｜  爆擊 {:.1}%  ｜  斷法 {} 次",
                    dps,
                    rep.combatlog_total_dmg.unwrap_or(0.0),
                    rep.combatlog_crit_pct.unwrap_or(0.0),
                    rep.combatlog_interrupts.unwrap_or(0)
                );
                Self::render_kv_row(ui, "CombatLog 傷害摘要", &dmg_line, Palette::CYAN, true);
            }
            if !rep.spam_keys.is_empty() {
                let spam_str = rep
                    .spam_keys
                    .iter()
                    .map(|(k, n)| format!("[{}] 多按 {} 次", k, n))
                    .collect::<Vec<_>>()
                    .join("、");
                Self::render_kv_row(ui, "重按浪費偵測", &spam_str, Palette::GOLD, false);
            }
            if !rep.suggestions.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("💡 循環優化建議：")
                        .size(12.5)
                        .strong()
                        .color(Palette::CYAN),
                );
                for tip in &rep.suggestions {
                    ui.label(RichText::new(format!("  • {}", tip)).size(12.0).color(Palette::FG));
                }
            }
            Self::render_kv_row(
                ui,
                "ESP32 ACK 統計",
                &format!("成功 {} 次  ／  錯誤 {} 次", rep.ack_ok, rep.ack_err),
                if rep.ack_err == 0 { Palette::GREEN } else { Palette::GOLD },
                false,
            );
            Self::render_kv_row(
                ui,
                "空轉區段 (>1.8s)",
                &format!(
                    "{} 次（最長空轉 {:.2} 秒 · 總掃描幀 {} · 略過壞行 {}）",
                    rep.idle_gaps, rep.max_idle_gap_s, rep.total_frames, rep.skipped_lines
                ),
                if rep.idle_gaps == 0 { Palette::GREEN } else { Palette::GOLD },
                false,
            );
        });

        if !rep.per_key.is_empty() {
            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("各鍵位送出次數與佔比")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.add_space(8.0);
                for (key, cnt) in &rep.per_key {
                    let ratio = if rep.total_dispatches > 0 {
                        (*cnt as f32) / (rep.total_dispatches as f32)
                    } else {
                        0.0
                    };
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [90.0, 18.0],
                            egui::Label::new(RichText::new(format!("鍵 [{}]", key)).strong()),
                        );
                        ui.add(
                            egui::ProgressBar::new(ratio)
                                .desired_width(280.0)
                                .text(format!("{} 次 ({:.1}%)", cnt, ratio * 100.0)),
                        );
                    });
                }
            });
        }
    }
}
