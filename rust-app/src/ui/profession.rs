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
                    self.trigger_gather();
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
                            self.start_prof_runner();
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
        ui.add_space(10.0);
        self.render_trades(ui);
        ui.add_space(10.0);
        self.render_goods(ui);
    }

    /// 練專業：幾級到幾級做什麼、要多少材料；S31 與手機上是「練專業」頁
    fn render_trades(&mut self, ui: &mut egui::Ui) {
        use crate::s31_panel::trades::{note, place};
        use crate::trade_intro::{intro, Tip};
        let (data, skill, line, rank, plan) = self.trade_now();
        let plan = plan.clone();
        let mut pick = (skill, line);
        card_frame().show(ui, |ui| {
            ui.label(RichText::new("練專業").size(14.0).strong().color(Palette::FG));
            let Some((s, l)) = data.skills.get(skill).and_then(|s| Some((s, s.lines.get(line)?))) else {
                ui.label("電腦上沒有升級路線資料（攻略資料夾裡少了 trades.json）。");
                return;
            };
            ui.label(RichText::new("幾級到幾級做什麼最省材料、大約做幾個。升級要靠運氣，數字都是大約；每個資料片分開練。").size(12.0).color(Palette::FG_MUTED));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("專業：");
                egui::ComboBox::from_id_salt("trade_skill").width(120.0).selected_text(&s.name).show_ui(ui, |ui| {
                    for (i, x) in data.skills.iter().enumerate() {
                        ui.selectable_value(&mut pick.0, i, &x.name);
                    }
                });
                ui.label("資料片：");
                egui::ComboBox::from_id_salt("trade_line").width(150.0).selected_text(place(s, l)).show_ui(ui, |ui| {
                    for (i, x) in s.lines.iter().enumerate() {
                        ui.selectable_value(&mut pick.1, i, place(s, x));
                    }
                });
                let at = rank.map_or("這個角色還沒學，或還沒登入過：從 1 級算".to_owned(), |r| format!("現在 {r} / {} 級", l.max));
                ui.label(RichText::new(at).color(Palette::CYAN));
            });
            let tips = |ui: &mut egui::Ui, l: &[Tip]| {
                for (a, b) in l {
                    ui.label(RichText::new(a).strong().color(Palette::FG));
                    ui.label(RichText::new(b).color(Palette::FG_MUTED));
                    ui.add_space(4.0);
                }
            };
            ui.add_space(4.0);
            egui::CollapsingHeader::new("新手先看：怎麼選、去哪裡學").id_salt("trade_start").show(ui, |ui| tips(ui, &intro().start));
            let about = intro().about(s.id);
            if !about.is_empty() {
                egui::CollapsingHeader::new(format!("{}：做什麼用、適合配什麼", s.name)).id_salt("trade_about").default_open(true).show(ui, |ui| tips(ui, &about));
            }
            ui.add_space(6.0);
            let head = |ui: &mut egui::Ui, names: &[&str]| {
                for h in names {
                    ui.label(RichText::new(*h).size(12.0).color(Palette::FG_MUTED));
                }
                ui.end_row();
            };
            if s.gathers() {
                tips(ui, &intro().how(s.id, place(s, l)));
                return;
            }
            let now = plan.crafts.iter().position(|n| *n > 0);
            egui::ScrollArea::vertical().id_salt("trade_steps").max_height(300.0).min_scrolled_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("trade_steps_grid").num_columns(3).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                    head(ui, &["等級", "大約做幾個", "做什麼（下面是做一個要的材料）"]);
                    for (i, st) in l.steps.iter().enumerate() {
                        let k = plan.crafts.get(i).copied().unwrap_or(0);
                        let ink = if k == 0 { Palette::FG_MUTED } else { Palette::FG };
                        ui.label(RichText::new(format!("{}–{}", st.from, st.to)).color(ink));
                        ui.label(RichText::new(if k == 0 { "練過了".to_owned() } else { k.to_string() }).color(ink));
                        let mats: Vec<String> = st.mats.iter().map(|(id, n)| format!("{} {n}", data.item(*id))).collect();
                        ui.vertical(|ui| {
                            let name = RichText::new(if now == Some(i) { format!("{}（現在做這個）", st.name) } else { st.name.clone() }).color(ink);
                            ui.label(if now == Some(i) { name.strong() } else { name });
                            ui.label(RichText::new(mats.join("、")).size(12.0).color(Palette::FG_MUTED));
                            if let Some(t) = note(st).filter(|_| k > 0) {
                                ui.label(RichText::new(t).size(12.0).color(Palette::CYAN));
                            }
                        });
                        ui.end_row();
                    }
                });
            });
            if let Some(end) = l.steps.last().map(|s| s.to).filter(|e| *e < l.max) {
                ui.label(RichText::new(format!("{end} 級以後沒有省材料的做法，要做難一點的配方。")).size(12.0).color(Palette::FG_MUTED));
            }
            ui.add_space(8.0);
            ui.label(RichText::new("從現在練到最後，一共要準備的材料").strong().color(Palette::FG));
            ui.label(RichText::new("「還差」已扣掉這個角色和戰隊銀行有的；別的角色有的，放進戰隊銀行就能用。要自己先做的，材料也算在表裡了。").size(12.0).color(Palette::FG_MUTED));
            if plan.needs.is_empty() {
                ui.label("不用再準備。");
                return;
            }
            egui::ScrollArea::vertical().id_salt("trade_needs").max_height(260.0).min_scrolled_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("trade_needs_grid").num_columns(4).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                    head(ui, &["材料", "一共要", "還差", "說明"]);
                    for n in &plan.needs {
                        ui.label(RichText::new(&n.name).color(Palette::FG));
                        ui.label(n.need.to_string());
                        ui.label(if n.short > 0 { RichText::new(n.short.to_string()).strong().color(Palette::FG) } else { RichText::new("夠了").color(Palette::GREEN) });
                        let mut say = Vec::new();
                        if n.make > 0 {
                            say.push(format!("自己先做 {} 個{}", n.make, if n.slow { "（每天只能做一次）" } else { "" }));
                        }
                        if n.others > 0 {
                            say.push(format!("別的角色有 {} 個", n.others));
                        }
                        ui.label(RichText::new(say.join("；")).color(Palette::FG_MUTED));
                        ui.end_row();
                    }
                });
            });
        });
        if pick != (skill, line) {
            self.trade_pick(pick.0, (pick.0 == skill).then_some(pick.1));
        }
    }

    /// 所有人物材料；S31 與手機上是「所有人物材料」頁
    fn render_goods(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.label(RichText::new("所有人物材料").size(14.0).strong().color(Palette::FG));
            ui.label(
                RichText::new("每個角色的背包、銀行，加上大家共用的戰隊銀行。每個角色要登入一次、打開一次銀行才會記到；其他角色的要登出或 /reload 後才更新。")
                    .size(12.0)
                    .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("找材料：");
                ui.add(egui::TextEdit::singleline(&mut self.goods_find).desired_width(180.0).hint_text("打名稱的一部分"));
            });
            let find = self.goods_find.trim().to_owned();
            let rows: Vec<_> = self.goods_rows().iter().filter(|r| r.name.contains(&find)).collect();
            ui.add_space(6.0);
            if rows.is_empty() {
                ui.label(if find.is_empty() { "還沒有資料。" } else { "沒有這種材料。" });
                return;
            }
            egui::ScrollArea::vertical().id_salt("goods_scroll").max_height(320.0).min_scrolled_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("goods_grid").num_columns(3).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                    for h in ["材料", "一共", "在哪裡"] {
                        ui.label(RichText::new(h).size(12.0).color(Palette::FG_MUTED));
                    }
                    ui.end_row();
                    for r in rows {
                        ui.label(RichText::new(&r.name).color(Palette::FG));
                        ui.label(RichText::new(r.total.to_string()).strong().color(Palette::FG));
                        let mut at: Vec<String> = (r.war > 0).then(|| format!("戰隊銀行 {}", r.war)).into_iter().collect();
                        at.extend(r.by.iter().map(|(who, bag, bank)| if *bank > 0 { format!("{who} {}（銀行 {bank}）", bag + bank) } else { format!("{who} {bag}") }));
                        ui.label(RichText::new(at.join("、")).color(Palette::FG_MUTED));
                        ui.end_row();
                    }
                });
            });
        });
    }
}
