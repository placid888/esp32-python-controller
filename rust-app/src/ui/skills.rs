//! 技能與採色頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_skills(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let snap = self.vision.snapshot();
        let active_nodes = self.effective_active_nodes();

        if (self.f8_selected_node.is_empty()
            || !active_nodes.iter().any(|(n, _)| n == &self.f8_selected_node))
            && !active_nodes.is_empty()
        {
            self.f8_selected_node = active_nodes[0].0.clone();
        }

        // Phase 19：職業循環一鍵套用（取代 Phase 16 的靜態速查文字）
        if self.active_profile_summary().is_some() {
            self.render_class_logic_card(ui);
            ui.add_space(8.0);
        }

        // Phase 17：亮度門檻自動校正小工具（由 F8 最新取樣直接計算暗態／亮態最佳中點門檻）
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("🔆 亮度門檻自動校正助手（先用 F8 抓暗態與亮態）：")
                        .size(12.5)
                        .strong()
                        .color(Palette::GOLD),
                );
                let has_f8 = self.f8_last_sample.is_some();
                if ui
                    .add_enabled(has_f8, egui::Button::new("記為暗態(冷卻)"))
                    .clicked()
                {
                    if let Some((_, _, rgb)) = self.f8_last_sample {
                        self.cal_dark_rgb = Some(rgb);
                        if let Some(b) = self.cal_bright_rgb {
                            self.cal_result = Some(compute_brightness_threshold(rgb, b));
                        }
                    }
                }
                if ui
                    .add_enabled(has_f8, egui::Button::new("記為亮態(可用)"))
                    .clicked()
                {
                    if let Some((_, _, rgb)) = self.f8_last_sample {
                        self.cal_bright_rgb = Some(rgb);
                        if let Some(d) = self.cal_dark_rgb {
                            self.cal_result = Some(compute_brightness_threshold(d, rgb));
                        }
                    }
                }
                if let Some(res) = &self.cal_result {
                    ui.label(
                        RichText::new(format!(
                            "建議門檻：{}（暗 {:.0} / 亮 {:.0}，對比 {:.0}）",
                            res.recommended_threshold, res.dark_luma, res.bright_luma, res.contrast
                        ))
                        .size(12.0)
                        .strong()
                        .color(if res.warning.is_some() { Palette::GOLD } else { Palette::GREEN }),
                    );
                }
            });
            if let Some(warn) = self.cal_result.as_ref().and_then(|r| r.warning.as_ref()) {
                ui.label(RichText::new(format!("⚠ {}", warn)).size(11.5).color(Palette::GOLD));
            }
        });
        ui.add_space(8.0);

        // 卡片 1：DXGI 高速截圖與即時效能監控
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("DXGI 高速截圖與即時效能監控（僅讀取螢幕、不送出按鍵）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.vision.is_running() {
                        let stop_btn = egui::Button::new(
                            RichText::new("停止視覺監控").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::RED);
                        if ui.add(stop_btn).clicked() {
                            self.stop_vision_monitor();
                        }
                    } else {
                        let start_btn = egui::Button::new(
                            RichText::new("啟動即時視覺監控").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::ACCENT);
                        if ui.add_enabled(!active_nodes.is_empty(), start_btn).clicked() {
                            self.start_vision_monitor();
                        }
                    }
                });
            });
            ui.add_space(8.0);

            let backend_color = if snap.backend_label.starts_with("DXGI") {
                Palette::GREEN
            } else if snap.running {
                Palette::GOLD
            } else {
                Palette::FG_MUTED
            };
            Self::render_kv_row(ui, "目前擷取後端", &snap.backend_label, backend_color, false);

            let rect_text = match snap.frame_rect {
                Some(r) => format!(
                    "({}, {})  {} × {} px（共 {} px）",
                    r.left,
                    r.top,
                    r.width,
                    r.height,
                    i64::from(r.width) * i64::from(r.height)
                ),
                None => "尚未計算".to_owned(),
            };
            Self::render_kv_row(ui, "最小外接擷取區", &rect_text, Palette::FG, false);

            let perf_color = if !snap.running {
                Palette::FG_MUTED
            } else if snap.avg_grab_ms <= 5.0 {
                Palette::GREEN
            } else if snap.avg_grab_ms <= 12.0 {
                Palette::GOLD
            } else {
                Palette::RED
            };
            Self::render_kv_row(
                ui,
                "擷取耗時 avg / max",
                &format!(
                    "{:.2} ms  /  {:.2} ms  （節點比對 {:.2} ms · {:.1} Hz · 累計 {} 輪）",
                    snap.avg_grab_ms,
                    snap.max_grab_ms,
                    snap.avg_scan_ms,
                    snap.scan_hz,
                    snap.total_scans
                ),
                perf_color,
                true,
            );

            if let Some(err) = &snap.last_error {
                Self::render_kv_row(ui, "最近錯誤", err, Palette::RED, false);
            }
        });

        ui.add_space(10.0);

        // 卡片 2：F8 全域採色校準
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("F8 全域座標與顏色採集校準")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("🔬 離線 WA 測試")
                        .on_hover_text("在指定螢幕座標顯示置頂純色方塊，不開魔獸也能測採色與送鍵")
                        .clicked()
                    {
                        self.wa_sim_open();
                    }
                    let running_f8 = self.f8_listener.is_running();
                    let label = if running_f8 {
                        "停止 F8 採集"
                    } else {
                        "啟用 F8 全域採集"
                    };
                    let fill = if running_f8 {
                        Palette::RED
                    } else {
                        Palette::ACCENT
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                                .fill(fill),
                        )
                        .clicked()
                    {
                        self.toggle_f8_capture();
                    }
                });
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("校準目標節點：").color(Palette::FG_MUTED));
                let f8_label = crate::zh::node(&self.f8_selected_node);
                egui::ComboBox::from_id_salt("f8_node_selector")
                    .selected_text(if self.f8_selected_node.is_empty() {
                        "（無啟用節點）"
                    } else {
                        &f8_label
                    })
                    .show_ui(ui, |ui| {
                        for (name, _) in &active_nodes {
                            ui.selectable_value(&mut self.f8_selected_node, name.clone(), crate::zh::node(name));
                        }
                    });

                let state_color = if self.f8_ready {
                    Palette::CYAN
                } else {
                    Palette::FG_MUTED
                };
                ui.label(RichText::new(&self.f8_status_hint).size(12.0).color(state_color));
            });

            if let Some((sx, sy, (sr, sg, sb))) = self.f8_last_sample {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let swatch = Color32::from_rgb(sr, sg, sb);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(22.0, 22.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(4), swatch);
                    ui.label(
                        RichText::new(format!(
                            "最近 F8 抓點：X={}  Y={}  RGB=({}, {}, {})",
                            sx, sy, sr, sg, sb
                        ))
                        .strong()
                        .color(Palette::FG),
                    );

                    if let Some((_, target_node)) =
                        active_nodes.iter().find(|(n, _)| n == &self.f8_selected_node)
                    {
                        let dr = i32::from(sr) - i32::from(target_node.r);
                        let dg = i32::from(sg) - i32::from(target_node.g);
                        let db = i32::from(sb) - i32::from(target_node.b);
                        ui.label(
                            RichText::new(format!("（與目標色差 ΔR:{:+} ΔG:{:+} ΔB:{:+}）", dr, dg, db))
                                .size(11.5)
                                .color(Palette::FG_MUTED),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.f8_selected_node.is_empty(),
                            egui::Button::new("套用至本次試測（不寫入 config.json）"),
                        )
                        .clicked()
                    {
                        if let Some((_, base_node)) =
                            active_nodes.iter().find(|(n, _)| n == &self.f8_selected_node)
                        {
                            let mut updated = base_node.clone();
                            updated.x = sx;
                            updated.y = sy;
                            updated.r = sr;
                            updated.g = sg;
                            updated.b = sb;
                            self.session_node_overrides
                                .insert(self.f8_selected_node.clone(), updated);
                            self.push_log(format!(
                                "[F8 試測] 已將「{}」暫時覆寫為 ({}, {}) RGB({}, {}, {})（未修改 config.json）。",
                                self.f8_selected_node, sx, sy, sr, sg, sb
                            ));
                            if self.vision.is_running() {
                                self.start_vision_monitor();
                            }
                        }
                    }

                    if ui.button("複製座標與 RGB").clicked() {
                        ctx.copy_text(format!("x={}, y={}, r={}, g={}, b={}", sx, sy, sr, sg, sb));
                        self.f8_status_hint = "已複製座標與 RGB 至剪貼簿。".to_owned();
                    }

                    let save_btn = egui::Button::new(
                        RichText::new("寫入儲存至 config.json（自動備份）")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Palette::GREEN);
                    if ui
                        .add_enabled(!self.f8_selected_node.is_empty(), save_btn)
                        .clicked()
                    {
                        if let (Some(cfg_path), Some(bdir)) =
                            (self.loaded_config.source_path.clone(), backup_directory())
                        {
                            let mut patches: Vec<NodePatch> = self
                                .session_node_overrides
                                .iter()
                                .map(|(n, node)| NodePatch {
                                    name: n.clone(),
                                    x: node.x,
                                    y: node.y,
                                    rgb: Some((node.r, node.g, node.b)),
                                    enabled: None,
                                })
                                .collect();
                            if !patches.iter().any(|p| p.name == self.f8_selected_node) {
                                patches.push(NodePatch {
                                    name: self.f8_selected_node.clone(),
                                    x: sx,
                                    y: sy,
                                    rgb: Some((sr, sg, sb)),
                                    enabled: None,
                                });
                            }
                            match save_node_patches_safely(
                                &cfg_path,
                                &bdir,
                                &self.selected_profile,
                                &patches,
                            ) {
                                Ok((bak, cnt)) => {
                                    self.session_node_overrides.clear();
                                    self.reload_config();
                                    self.backup_files = list_backups();
                                    self.f8_status_hint = format!(
                                        "已安全寫入 {} 個節點！（自動備份：{}）",
                                        cnt,
                                        bak.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("backup")
                                    );
                                    self.push_log(format!(
                                        "[設定存檔] 已無損更新 {} 個節點；自動備份於 {}",
                                        cnt,
                                        bak.display()
                                    ));
                                    if self.vision.is_running() && !self.vision.is_combat_running() {
                                        self.start_vision_monitor();
                                    }
                                }
                                Err(e) => {
                                    self.f8_status_hint = format!("存檔失敗：{}", e);
                                    self.push_log(format!("[設定存檔失敗] {}", e));
                                }
                            }
                        } else {
                            self.f8_status_hint = "找不到 python/config.json 無法存檔。".to_owned();
                        }
                    }

                    if !self.session_node_overrides.is_empty()
                        && ui.button("還原全部試測覆寫").clicked()
                    {
                        self.session_node_overrides.clear();
                        self.push_log("[F8 試測] 已還原為 config.json 原始節點設定。");
                        if self.vision.is_running() {
                            self.start_vision_monitor();
                        }
                    }
                });
            }
        });

        ui.add_space(10.0);

        // 卡片 3：已啟用節點即時比對監控表
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("啟用節點即時採色比對表")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            if active_nodes.is_empty() {
                ui.label(
                    RichText::new("目前設定檔沒有已啟用的採色節點。")
                        .color(Palette::FG_MUTED),
                );
                return;
            }

            egui::Grid::new("skills_live_nodes_grid")
                .num_columns(6)
                .spacing([14.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in [
                        "節點名稱",
                        "座標 / 取樣",
                        "目標色 / 容差",
                        "即時實測色 RGB",
                        "命中率",
                        "狀態",
                    ] {
                        ui.label(RichText::new(h).strong().color(Palette::FG_MUTED));
                    }
                    ui.end_row();

                    if snap.running && !snap.node_states.is_empty() {
                        for st in &snap.node_states {
                            let is_overridden = self.session_node_overrides.contains_key(&st.name);
                            let name_label = if is_overridden {
                                format!("{} [試測]", crate::zh::node(&st.name))
                            } else {
                                crate::zh::node(&st.name)
                            };
                            ui.label(RichText::new(name_label).color(Palette::FG)).on_hover_text(&st.name);
                            ui.label(format!("({}, {}) · {}", st.target_x, st.target_y, crate::zh::sample_mode(&st.sample_mode)));

                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(st.target_rgb.0, st.target_rgb.1, st.target_rgb.2);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!(
                                    "({}, {}, {}) ±{}",
                                    st.target_rgb.0, st.target_rgb.1, st.target_rgb.2, st.tolerance
                                ));
                            });

                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(st.actual_rgb.0, st.actual_rgb.1, st.actual_rgb.2);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!(
                                    "({}, {}, {})",
                                    st.actual_rgb.0, st.actual_rgb.1, st.actual_rgb.2
                                ));
                            });

                            ui.label(format!(
                                "{}/{} ({:.0}%)",
                                st.matching_pixels,
                                st.total_pixels,
                                st.ratio * 100.0
                            ));

                            if !st.note.is_empty() {
                                ui.label(RichText::new(&st.note).color(Palette::GOLD));
                            } else if st.matched {
                                ui.label(RichText::new("● 命中").strong().color(Palette::GREEN));
                            } else {
                                ui.label(RichText::new("○ 未命中").color(Palette::FG_MUTED));
                            }
                            ui.end_row();
                        }
                    } else {
                        for (name, node) in &active_nodes {
                            ui.label(RichText::new(crate::zh::node(name)).color(Palette::FG)).on_hover_text(name);
                            ui.label(format!("({}, {}) · {}", node.x, node.y, crate::zh::sample_mode(&node.sample_mode)));
                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(node.r, node.g, node.b);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!("({}, {}, {}) ±{}", node.r, node.g, node.b, node.tolerance));
                            });
                            ui.label(RichText::new("（尚未啟動）").color(Palette::FG_DISABLED));
                            ui.label("—");
                            ui.label(RichText::new("待命").color(Palette::FG_MUTED));
                            ui.end_row();
                        }
                    }
                });
        });

        ui.add_space(10.0);

        // 卡片 4：魔獸 /eab SavedVariables 唯讀同步摘要（Phase 4）
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("魔獸 /eab SavedVariables 唯讀讀取（ESP32AssistBlocks.lua）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新掃描 /eab 存檔").clicked() {
                        self.refresh_eab_summary();
                        self.push_log("[/eab 同步] 已重新掃描本機魔獸 SavedVariables。");
                    }
                    let sync_btn = egui::Button::new(
                        RichText::new("一鍵同步 /eab 座標至 config.json（自動備份）")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Palette::ACCENT);
                    if ui
                        .add_enabled(
                            self.eab_summary.error.is_none() && !self.eab_summary.nodes.is_empty(),
                            sync_btn,
                        )
                        .clicked()
                    {
                        if let (Some(cfg_path), Some(bdir)) =
                            (self.loaded_config.source_path.clone(), backup_directory())
                        {
                            let patches: Vec<NodePatch> = self
                                .eab_summary
                                .nodes
                                .iter()
                                .map(|n| NodePatch {
                                    name: n.name.clone(),
                                    x: n.x,
                                    y: n.y,
                                    rgb: None,
                                    enabled: Some(n.enabled),
                                })
                                .collect();
                            match save_node_patches_safely(
                                &cfg_path,
                                &bdir,
                                &self.selected_profile,
                                &patches,
                            ) {
                                Ok((bak, cnt)) => {
                                    self.session_node_overrides.clear();
                                    self.reload_config();
                                    self.backup_files = list_backups();
                                    self.push_log(format!(
                                        "[/eab 同步完成] 已無損更新 {} 個節點座標；自動備份於 {}",
                                        cnt,
                                        bak.display()
                                    ));
                                    if self.vision.is_running() && !self.vision.is_combat_running() {
                                        self.start_vision_monitor();
                                    }
                                }
                                Err(e) => {
                                    self.push_log(format!("[/eab 同步失敗] {}", e));
                                }
                            }
                        }
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(path) = &self.eab_summary.source_path {
                Self::render_kv_row(
                    ui,
                    "偵測存檔路徑",
                    &path.display().to_string(),
                    Palette::CYAN,
                    false,
                );
            }
            Self::render_kv_row(ui, "對應魔獸職業", &crate::zh::wow_class(&self.eab_summary.wow_class), Palette::FG, false);
            if let Some(err) = &self.eab_summary.error {
                Self::render_kv_row(ui, "讀取狀態", err, Palette::GOLD, false);
            } else {
                let (sx, sy, step) = self.eab_summary.bar_origin;
                Self::render_kv_row(
                    ui,
                    "已存職業清單",
                    &if self.eab_summary.available_classes.is_empty() {
                        "（無）".to_owned()
                    } else {
                        crate::zh::wow_class_list(&self.eab_summary.available_classes.join(","))
                    },
                    Palette::FG,
                    false,
                );
                Self::render_kv_row(
                    ui,
                    "快捷欄綠燈條",
                    &format!(
                        "起點 ({}, {}) · 間距 {} px · 第二排戰術格：{} · 解析節點 {} 個",
                        sx,
                        sy,
                        step,
                        if self.eab_summary.row2_enabled { "已啟用" } else { "未啟用" },
                        self.eab_summary.nodes.len()
                    ),
                    Palette::GREEN,
                    false,
                );
            }
        });
    }
}
