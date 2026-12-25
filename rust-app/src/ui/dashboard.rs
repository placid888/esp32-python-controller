//! 戰鬥主控台頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        let is_open = self.transport.is_open();
        let is_dry = self.transport.output_mode() == OutputMode::DryRun;

        // 卡片 1：ESP32 UDP 連線與即時控制
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("按鍵連線（{}）", self.board_name()))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("輸出模式：").color(Palette::FG_MUTED));
                let cur_mode = self.transport.output_mode();
                ui.add_enabled_ui(!is_open, |ui| {
                    if pill_choice(ui, cur_mode == OutputMode::DryRun, "Dry Run 模擬").clicked() {
                        let _ = self.transport.set_output_mode(OutputMode::DryRun);
                        self.push_log("已切換為 Dry Run 安全模擬模式（不送出實體封包）。");
                    }
                    if pill_choice(ui, cur_mode == OutputMode::Normal, "UDP 實機輸出").clicked() {
                        let _ = self.transport.set_output_mode(OutputMode::Normal);
                        self.push_log("已切換為 UDP 實機輸出模式。");
                    }
                });

                ui.add_space(8.0);
                ui.label(RichText::new("IP：").color(Palette::FG_MUTED));
                ui.add_enabled(
                    !is_open,
                    egui::TextEdit::singleline(&mut self.udp_host)
                        .hint_text("ESP32 的 IP")
                        .desired_width(126.0),
                );
                ui.label(RichText::new("Port：").color(Palette::FG_MUTED));
                ui.add_enabled(
                    !is_open,
                    egui::TextEdit::singleline(&mut self.udp_port_str).desired_width(54.0),
                );
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let init_btn = egui::Button::new(
                    RichText::new("初始化 UDP").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                if ui.add_enabled(!is_open && !is_dry, init_btn).clicked() {
                    self.connect_udp();
                }

                if ui.add_enabled(is_open || is_dry, egui::Button::new("發送 Ping")).clicked() {
                    match self.transport.send_ping() {
                        Ok(_) => {}
                        Err(err) => self.push_log(format!("[錯誤] Ping 失敗：{}", err)),
                    }
                }

                if ui
                    .add_enabled(is_open || is_dry, egui::Button::new("全部按鍵放開"))
                    .clicked()
                {
                    match self.transport.send_release_all() {
                        Ok(_) => {}
                        Err(err) => self.push_log(format!("[錯誤] release_all 失敗：{}", err)),
                    }
                }

                if ui.add_enabled(is_open, egui::Button::new("中斷連線")).clicked() {
                    self.stop_all();
                }

                if let Some(ack_at) = self.last_ack_at {
                    let ago = ack_at.elapsed().as_secs_f32();
                    ui.label(
                        RichText::new(format!("最近回覆：{:.1} 秒前", ago))
                            .size(11.5)
                            .color(Palette::GREEN),
                    );
                }
            });
        });

        ui.add_space(10.0);

        // 卡片 1.5：戰鬥決策循環與全域熱鍵控制（Phase 4）
        let vsnap = self.vision.snapshot();
        let combat_running = self.vision.is_combat_running();
        let aoe_active = self.vision.is_aoe_active();
        let aoe_key_label = self.hotkeys.active_aoe_label().to_owned();

        self.render_fight_hint(ui);
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("戰鬥決策循環與全域熱鍵控制（每 25 毫秒判斷一次）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.add_space(6.0);
                let combat_btn = egui::Button::new(
                    RichText::new(if combat_running {
                        "■ 停止戰鬥循環 (Delete)"
                    } else {
                        "▶ 啟動戰鬥循環 (Delete)"
                    })
                    .strong()
                    .color(Color32::WHITE),
                )
                .fill(if combat_running {
                    Palette::RED
                } else {
                    Palette::GREEN
                });
                if ui.add(combat_btn).clicked() {
                    self.toggle_combat_loop();
                }

                let mut aoe_btn = egui::Button::new(
                    RichText::new(if aoe_active {
                        format!("● 群怪 AoE 中 ({})", aoe_key_label)
                    } else {
                        format!("單體模式 ({})", aoe_key_label)
                    })
                    .strong()
                    .color(if aoe_active { Color32::BLACK } else { Palette::FG }),
                );
                if aoe_active {
                    aoe_btn = aoe_btn.fill(Palette::GOLD);
                }
                if ui.add(aoe_btn).clicked() {
                    self.toggle_aoe_mode("按鈕");
                }
            });

            // Phase 12：一鍵場景模式快速切換列 ＋ 魔獸前景守衛開關（獨立一列，避免被標題列右側按鈕擠成直排）
            {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("🎯 一鍵場景：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG_MUTED),
                    );
                    for sc in SCENE_MODES {
                        let is_cur = self.active_scene_id == sc.id;
                        let btn = egui::Button::new(
                            RichText::new(sc.label).size(11.5).color(if is_cur {
                                Color32::WHITE
                            } else {
                                Palette::FG
                            }),
                        )
                        .fill(if is_cur {
                            Palette::ACCENT
                        } else {
                            Palette::BG_BTN
                        })
                        .corner_radius(CornerRadius::same(5));
                        if ui.add(btn).on_hover_text(sc.description).clicked() {
                            self.apply_scene_mode(sc.id);
                        }
                    }
                    ui.separator();
                    if ui
                        .checkbox(&mut self.require_wow_foreground, "🖥 僅在魔獸前景時送鍵")
                        .on_hover_text("勾選後若切換視窗離開魔獸世界，將自動暫停送鍵防止誤按聊天框（戰鬥進行中也可即時開關生效）")
                        .changed()
                    {
                        self.vision
                            .set_require_wow_foreground(self.require_wow_foreground);
                        self.save_ui_prefs();
                        self.push_log(format!(
                            "[前景守衛] 僅在魔獸前景時送鍵：{}",
                            if self.require_wow_foreground { "已啟用（即時生效）" } else { "已關閉（即時生效）" }
                        ));
                    }
                    ui.checkbox(&mut self.aoe_beep_enabled, "🔔 AoE 提示音");
                });
            }
            ui.add_space(8.0);

            if let Some(dec) = &vsnap.decision {
                ui.horizontal_wrapped(|ui| {
                    let badge = |ui: &mut egui::Ui, label: &str, ok: bool| {
                        let col = if ok { Palette::GREEN } else { Palette::FG_MUTED };
                        ui.label(
                            RichText::new(format!("{} {}", if ok { "●" } else { "○" }, label))
                                .strong()
                                .color(col),
                        );
                        ui.add_space(10.0);
                    };
                    badge(ui, "敵對目標", dec.node_target);
                    badge(ui, "進戰狀態", dec.node_combat);
                    badge(ui, "輸出閘門 Gate", dec.skill_gate);
                    ui.label(
                        RichText::new(format!(
                            "｜ 選中技能：{}  ｜ 累計送出：{} 次  ｜ Grab：{:.2}/{:.2} ms",
                            dec.chosen_skill.as_deref().unwrap_or("—"),
                            dec.dispatch_count,
                            vsnap.avg_grab_ms,
                            vsnap.max_grab_ms
                        ))
                        .size(12.0)
                        .color(Palette::CYAN),
                    );
                });
                ui.label(
                    RichText::new(format!("閘門狀態：{}", dec.gate_reason))
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                );
                // 實戰三大安全防護狀態（心跳／角色身分／施法防打斷）
                ui.add_space(4.0);
                let sf = &vsnap.safety;
                let hb_color = match sf.heartbeat_state {
                    HeartbeatState::Alive => Palette::GREEN,
                    HeartbeatState::Waiting => Palette::GOLD,
                    HeartbeatState::Lost => Palette::RED,
                    HeartbeatState::Disabled => Palette::FG_MUTED,
                };
                let id_color = match sf.identity_state {
                    IdentityState::Match => Palette::GREEN,
                    IdentityState::Unknown => Palette::GOLD,
                    IdentityState::Mismatch => Palette::RED,
                    IdentityState::Disabled => Palette::FG_MUTED,
                };
                let cast_color = if !sf.cast_guard_enabled {
                    Palette::FG_MUTED
                } else if sf.cast_guard_active {
                    Palette::GOLD
                } else {
                    Palette::GREEN
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("🛡 安全防護：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG),
                    );
                    let hb_ms = sf
                        .heartbeat_ms_since_change
                        .map(|ms| format!(" ({}ms)", ms))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "心跳：{}{}[攔截 {}]",
                            sf.heartbeat_state.label(),
                            hb_ms,
                            sf.heartbeat_hold_count
                        ))
                        .size(11.5)
                        .color(hb_color),
                    );
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let id_desc = if sf.identity_summary.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", sf.identity_summary)
                    };
                    ui.label(
                        RichText::new(format!(
                            "身分：{}{}[攔截 {}]",
                            sf.identity_state.label(),
                            id_desc,
                            sf.identity_hold_count
                        ))
                        .size(11.5)
                        .color(id_color),
                    );
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let cast_label = if !sf.cast_guard_enabled {
                        "已停用"
                    } else if sf.cast_guard_active {
                        "施法攔截中"
                    } else {
                        "就緒"
                    };
                    ui.label(
                        RichText::new(format!(
                            "施法防打斷：{}[攔截 {}]",
                            cast_label, sf.cast_hold_count
                        ))
                        .size(11.5)
                        .color(cast_color),
                    );
                    if sf.foreground_guard_enabled {
                        ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                        let (fg_txt, fg_col) = if sf.foreground_ok {
                            (
                                format!("前景:魔獸[攔截 {}]", sf.foreground_hold_count),
                                Palette::GREEN,
                            )
                        } else {
                            (
                                format!("前景:已暫停[攔截 {}]", sf.foreground_hold_count),
                                Palette::RED,
                            )
                        };
                        ui.label(RichText::new(fg_txt).size(11.5).color(fg_col));
                    }
                });
                // 進階職業與戰鬥輔助狀態（王戰順位／條件插隊／緊急反射／優先驅散／獵人印記）
                ui.add_space(2.0);
                let tc = &vsnap.tactics;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("⚔ 進階戰術：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG),
                    );
                    let (boss_text, boss_col) = if !tc.boss_mode_enabled {
                        ("王戰順位：未啟用", Palette::FG_MUTED)
                    } else if tc.boss_mode_active {
                        ("王戰順位：生效中", Palette::GOLD)
                    } else {
                        ("王戰順位：一般目標", Palette::GREEN)
                    };
                    ui.label(RichText::new(boss_text).size(11.5).color(boss_col));
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let boost_text = if tc.active_boosts.is_empty() {
                        "插隊：無".to_owned()
                    } else {
                        format!("插隊：{}", tc.active_boosts.join(", "))
                    };
                    let boost_col = if tc.active_boosts.is_empty() {
                        Palette::FG_MUTED
                    } else {
                        Palette::CYAN
                    };
                    ui.label(RichText::new(boost_text).size(11.5).color(boost_col));
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    ui.label(
                        RichText::new(format!(
                            "反射：{} 次  ｜ 驅散：{} 次  ｜ 印記：{} 次",
                            tc.reflex_count, tc.dispel_count, tc.mark_count
                        ))
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                    );
                });
                // 5 人小隊補師／隊友支援狀態（僅在啟用時展開 5 格血量）
                let pt = &vsnap.party;
                if pt.enabled {
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("💚 小隊支援 ({})：", pt.strategy))
                                .size(11.5)
                                .strong()
                                .color(Palette::GREEN),
                        );
                        let line = if pt.status_line.is_empty() {
                            "等待小隊掃描…".to_owned()
                        } else {
                            pt.status_line.clone()
                        };
                        ui.label(RichText::new(line).size(11.5).color(Palette::FG));
                        ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                        ui.label(
                            RichText::new(format!(
                                "動作：{} 次（{}）",
                                pt.action_count, pt.last_reason
                            ))
                            .size(11.5)
                            .color(Palette::CYAN),
                        );
                    });
                }
            } else {
                ui.label(
                    RichText::new(format!(
                        "待命中：按「啟動戰鬥循環」或於遊戲內按 Delete 一鍵啟停；按 {} 切換單體／群怪 AoE。（Dry Run 模式下會自動攔截送鍵供安全驗證）",
                        aoe_key_label
                    ))
                    .size(12.0)
                    .color(Palette::FG_MUTED),
                );
            }
        });

        ui.add_space(10.0);

        let profile_names: Vec<String> = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.profile_names())
            .unwrap_or_default();
        let summary = self.active_profile_summary();

        // 卡片 2：既有 config.json 唯讀相容狀態與角色切換
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("既有設定檔相容（唯讀載入 python/config.json）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                if ui.button("重新讀取設定檔").clicked() {
                    self.reload_config();
                }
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
                let prev_profile = self.selected_profile.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [155.0, 20.0],
                        egui::Label::new(RichText::new("角色設定檔：").color(Palette::FG_MUTED)),
                    );
                    let labels: Vec<(String, String)> = profile_names
                        .iter()
                        .map(|n| (n.clone(), self.profile_display_label(n)))
                        .collect();
                    let current = self.profile_display_label(&self.selected_profile.clone());
                    let combo_w = ui.available_width().clamp(180.0, 280.0);
                    egui::ComboBox::from_id_salt("profile_selector")
                        .width(combo_w)
                        .truncate()
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (name, label) in &labels {
                                ui.selectable_value(&mut self.selected_profile, name.clone(), label);
                            }
                        });
                });
                if self.selected_profile != prev_profile {
                    self.profile_delete_armed = false;
                    // 同時寫回 last_used，Python 版下次開啟也會用這個 Profile
                    let chosen = self.selected_profile.clone();
                    if self.config_admin_blocker().is_none() {
                        self.run_profile_admin(|root| profile_admin::select_profile(root, &chosen));
                    } else {
                        self.profile_admin_hint =
                            "已在本視窗切換；戰鬥／連線中不寫回設定檔。".to_owned();
                    }
                    self.sync_endpoint_from_profile();
                    self.refresh_eab_summary();
                    if let Some(next_sum) = self.active_profile_summary() {
                        self.hotkeys.start(&next_sum.aoe_mode.hotkey);
                    }
                }
                self.render_profile_admin(ui);

                ui.add_space(4.0);
                Self::render_kv_row(
                    ui,
                    "職業 / 專精",
                    &crate::zh::class_spec(&sum.selected_class, &sum.selected_spec),
                    Palette::FG,
                    false,
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [155.0, 20.0],
                        egui::Label::new(RichText::new("開戰模式：").color(Palette::FG_MUTED)),
                    );
                    let is_manual = sum.combat_mode == "manual_first_hit";
                    let mut picked: Option<&str> = None;
                    for (m, on, tip) in [
                        ("auto", !is_manual, "偵測到敵對目標就自動開打"),
                        ("manual_first_hit", is_manual, "自己先打第一下（進入戰鬥）後才接手；適合盜賊潛行、防誤拉怪"),
                    ] {
                        if pill_choice(ui, on, crate::zh::combat_mode(m)).on_hover_text(tip).clicked() && !on {
                            picked = Some(m);
                        }
                    }
                    if let Some(m) = picked {
                        self.set_combat_mode(m);
                    }
                });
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
                        &crate::zh::priority(&sum.skill_priority),
                        Palette::FG_MUTED,
                        false,
                    );
                }
            }
        });

        // 卡片 3：已啟用節點與色塊預覽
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
                egui::ScrollArea::horizontal()
                    .id_salt("dash_nodes_hscroll")
                    .show(ui, |ui| {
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
                                    ui.label(RichText::new(crate::zh::node(name)).color(Palette::FG)).on_hover_text(name);
                                    ui.label(format!("({}, {})", node.x, node.y));
                                    ui.horizontal(|ui| {
                                        let swatch = Color32::from_rgb(node.r, node.g, node.b);
                                        let (rect, _) = ui
                                            .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                        ui.painter().rect_filled(rect, CornerRadius::same(3), swatch);
                                        ui.label(format!("({}, {}, {})", node.r, node.g, node.b));
                                    });
                                    ui.label(format!("±{}", node.tolerance));
                                    let cmd_text = match &node.command {
                                        Some(c) if !c.key.is_empty() => crate::zh::command(&c.action, &c.key),
                                        _ => "狀態偵測".to_owned(),
                                    };
                                    ui.label(RichText::new(cmd_text).color(Palette::CYAN));
                                    ui.end_row();
                                }
                            });
                    });
            });
        }

        // 卡片 4：即時通訊與系統紀錄（語意彩色分級＋一鍵複製）
        ui.add_space(10.0);
        card_frame().show(ui, |ui| {
            let mut want_copy_logs = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("即時通訊與系統紀錄（{} 筆）", self.logs.len()))
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                if ui
                    .add_enabled(!self.logs.is_empty(), egui::Button::new("📋 複製紀錄"))
                    .on_hover_text("複製目前所有系統紀錄至剪貼簿")
                    .clicked()
                {
                    want_copy_logs = true;
                }
                if ui
                    .add_enabled(!self.logs.is_empty(), egui::Button::new("🗑 清除紀錄"))
                    .clicked()
                {
                    self.logs.clear();
                }
            });
            if want_copy_logs {
                let text = self.logs.iter().cloned().collect::<Vec<_>>().join("\n");
                ui.ctx().copy_text(text);
                self.push_log("[系統紀錄] 已複製全部通訊與系統紀錄至剪貼簿。");
            }
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(Palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("udp_log_scroll")
                        .max_height(165.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &self.logs {
                                let col = if line.contains("錯誤")
                                    || line.contains("失敗")
                                    || line.contains("阻擋")
                                    || line.contains("❌")
                                {
                                    Palette::RED
                                } else if line.contains("警告")
                                    || line.contains("⚠")
                                    || line.starts_with("[DRY RUN")
                                {
                                    Palette::GOLD
                                } else if line.starts_with("💥")
                                    || line.contains("✅")
                                    || line.starts_with("[戰鬥循環]")
                                {
                                    Palette::GREEN
                                } else if line.starts_with("[LCD")
                                    || line.starts_with("[釣魚")
                                    || line.starts_with("🎯")
                                    || line.starts_with("[UDP]")
                                {
                                    Palette::CYAN
                                } else if line.starts_with("[ACK]") || line.starts_with("[TX ") {
                                    Palette::FG_DISABLED
                                } else {
                                    Palette::FG_MUTED
                                };
                                ui.label(RichText::new(line).size(11.5).monospace().color(col));
                            }
                        });
                });
        });

        ui.add_space(8.0);
        ui.label(RichText::new(&self.font_notice).size(11.0).color(Palette::FG_DISABLED));
    }
}
