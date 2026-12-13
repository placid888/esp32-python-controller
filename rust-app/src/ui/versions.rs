//! 版本資訊頁（由 main.rs 拆出，內容未改）

use crate::*;

impl ControllerApp {
    pub(crate) fn render_versions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let refresh_btn = egui::Button::new(
                RichText::new("重新檢查版本").strong().color(Color32::WHITE),
            )
            .fill(Palette::ACCENT);
            if ui.add(refresh_btn).clicked() {
                self.versions = collect_all_versions();
                self.version_hint = "已重新讀取最新三方版本狀態".to_owned();
            }
            if ui.button("複製版本摘要").clicked() {
                let text = format_version_summary(&self.versions);
                ctx.copy_text(text);
                self.version_hint = "已複製版本摘要至剪貼簿".to_owned();
            }
            if ui
                .add(
                    egui::Button::new("🔄 一鍵同步最新版插件至魔獸目錄")
                        .fill(Palette::GREEN)
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                let Some(src) = find_project_addon_dir() else {
                    self.version_hint = "❌ 找不到專案 wow-addon/ESP32AssistBlocks 目錄。".to_owned();
                    return;
                };
                let Some(dst) = find_installed_addon_dir() else {
                    self.version_hint = "❌ 找不到魔獸 _retail_\\Interface\\AddOns\\ESP32AssistBlocks 目錄。".to_owned();
                    return;
                };
                let Some(bak) = backup_directory() else {
                    self.version_hint = "❌ 找不到備份目錄，為確保安全已中止覆蓋。".to_owned();
                    return;
                };
                match sync_addon_files(&src, &dst, &bak) {
                    Ok(res) => {
                        if res.updated_files.is_empty() {
                            self.version_hint = "✅ 遊戲內插件已是最新版本，無需更新。".to_owned();
                        } else {
                            let reload_tip = if res.needs_game_restart {
                                "（含 .toc 或新檔，請重開魔獸）"
                            } else {
                                "（進遊戲 /reload 或按迷你列「⟳ 重載」即可生效）"
                            };
                            self.version_hint = format!(
                                "✅ 已備份並同步 {} 個檔案：{}{}",
                                res.updated_files.len(),
                                res.updated_files.join(", "),
                                reload_tip
                            );
                        }
                        self.push_log(format!(
                            "[插件同步] {}（目標：{}）",
                            self.version_hint,
                            res.target_dir.display()
                        ));
                        self.versions = collect_all_versions();
                    }
                    Err(err) => {
                        self.version_hint = format!("❌ 同步插件失敗：{}", err);
                        self.push_log(format!("[插件同步錯誤] {}", err));
                    }
                }
            }
            if !self.version_hint.is_empty() {
                ui.label(RichText::new(&self.version_hint).color(Palette::GREEN));
            }
        });
        ui.add_space(10.0);

        let app = &self.versions.app;
        let esp = &self.versions.esp32;
        let addon = &self.versions.addon;

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("Rust 主控台程式版本")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "Rust 主程式版本",
                &format!("v{}", app.rust_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(ui, "對齊 Python 基準", &app.python_baseline, Palette::FG, false);
            let dirty = match app.git_dirty {
                Some(true) => "（工作區有未提交修改）",
                Some(false) => "（工作區乾淨）",
                None => "",
            };
            Self::render_kv_row(
                ui,
                "Git 分支 / Commit",
                &format!("{}  @  {}  {}", app.git_branch, app.git_commit, dirty),
                Palette::FG,
                false,
            );
            Self::render_kv_row(ui, "最近提交時間", &app.git_commit_date, Palette::FG_MUTED, false);
            if let Some(err) = &app.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("ESP32 韌體版本（專案建置資訊）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "韌體版本",
                &esp.firmware_version,
                if esp.built { Palette::GREEN } else { Palette::GOLD },
                true,
            );
            Self::render_kv_row(
                ui,
                "目標晶片 / ESP-IDF",
                &format!("{}  /  {}", esp.target, esp.idf_version),
                Palette::FG,
                false,
            );
            let lcd_str = esp
                .lcd_version
                .map(|v| format!("v{}", v))
                .unwrap_or_else(|| "未偵測".to_owned());
            Self::render_kv_row(ui, "LCD 顯示協定版本", &lcd_str, Palette::FG, false);
            Self::render_kv_row(ui, "韌體編譯時間", &esp.bin_built_at, Palette::FG_MUTED, false);
            if let Some(err) = &esp.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("遊戲 UI 插件版本（{}）", addon.addon_name))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "專案內插件版本",
                &format!("v{}", addon.repo_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(
                ui,
                "支援遊戲介面 (Interface)",
                &addon.repo_interface,
                Palette::FG,
                false,
            );
            let (sync_text, sync_color) = if addon.installed.is_empty() {
                (
                    "未自動偵測到魔獸遊戲目錄中的插件".to_owned(),
                    Palette::FG_MUTED,
                )
            } else if addon.all_synced == Some(true) {
                (
                    format!("全部一致（已偵測 {} 個遊戲目錄）", addon.installed.len()),
                    Palette::GREEN,
                )
            } else {
                (
                    "偵測到遊戲目錄內版本與專案不一致，建議同步".to_owned(),
                    Palette::GOLD,
                )
            };
            Self::render_kv_row(ui, "遊戲目錄安裝比對", &sync_text, sync_color, false);

            for item in &addon.installed {
                let c = if item.matched {
                    Palette::GREEN
                } else {
                    Palette::GOLD
                };
                let state = if item.matched { "一致" } else { "需同步" };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "  • [{}] v{}（{}） — {}",
                            item.flavor, item.version, state, item.path
                        ))
                        .size(11.5)
                        .color(c),
                    )
                    .wrap(),
                );
            }
            if let Some(err) = &addon.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
    }
}
