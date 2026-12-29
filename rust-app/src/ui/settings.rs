//! 設定頁（Profile 管理、進階參數、備份還原）（由 main.rs 拆出，內容未改）

use crate::*;

/// 任務搜尋框：打的字與上次找到的
#[derive(Default)]
pub(crate) struct QuestFind {
    pub(crate) text: String,
    done: String,
    total: usize,
    hits: Vec<crate::quest_data::Entry>,
    loading: bool,
}

/// 設定頁的分頁
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum SettingsTab {
    #[default]
    Board,
    S3Screen,
    Quest,
    SideScreen,
    Phones,
    Combat,
    Backup,
}

impl SettingsTab {
    /// 選 S31 時不出現 S3 專用的分頁
    pub(crate) fn list(s31: bool) -> &'static [Self] {
        use SettingsTab::*;
        if s31 {
            &[Board, Quest, SideScreen, Phones, Combat, Backup]
        } else {
            &[Board, S3Screen, Quest, SideScreen, Phones, Combat, Backup]
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Board => "板子與連線",
            Self::S3Screen => "S3 小螢幕",
            Self::Quest => "任務攻略",
            Self::SideScreen => "S31 副屏",
            Self::Phones => "手機與小螢幕",
            Self::Combat => "戰鬥參數",
            Self::Backup => "備份",
        }
    }
}

/// 撐滿寬度的卡片，加上標題
fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).size(15.0).strong().color(Palette::FG));
        ui.add_space(8.0);
        add(ui);
    });
}

impl ControllerApp {
    pub(crate) fn render_profile_admin(&mut self, ui: &mut egui::Ui) {
        let current = self.selected_profile.clone();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("名稱：").color(Palette::FG_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut self.profile_name_input)
                    .hint_text("新 Profile 名稱")
                    .desired_width(140.0),
            );
            let name = self.profile_name_input.trim().to_owned();
            if ui
                .button("＋ 複製目前為新 Profile")
                .on_hover_text("把目前 Profile 的全部設定複製一份，並切換過去")
                .clicked()
            {
                let src = current.clone();
                if self.run_profile_admin(|root| profile_admin::create_profile(root, &src, &name)) {
                    self.profile_name_input.clear();
                }
            }
            if ui.button("改名目前 Profile").clicked() {
                let old = current.clone();
                if self.run_profile_admin(|root| profile_admin::rename_profile(root, &old, &name)) {
                    self.profile_name_input.clear();
                }
            }
            let del_label = if self.profile_delete_armed {
                RichText::new(format!("確定刪除「{}」？再按一次", current)).color(Palette::GOLD)
            } else {
                RichText::new("刪除目前 Profile")
            };
            if ui.button(del_label).clicked() {
                if self.profile_delete_armed {
                    self.profile_delete_armed = false;
                    let target = current.clone();
                    self.run_profile_admin(|root| profile_admin::delete_profile(root, &target));
                } else {
                    self.profile_delete_armed = true;
                }
            }
        });

        // 職業／專精切換（只列出設定檔裡已有的）
        let chars = self
            .loaded_config
            .source_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .map(|root| profile_admin::available_characters(&root, &current))
            .unwrap_or_default();
        if !chars.is_empty() {
            if !chars.iter().any(|(c, _)| *c == self.char_class_pick) {
                self.char_class_pick = chars[0].0.clone();
            }
            let specs = chars
                .iter()
                .find(|(c, _)| *c == self.char_class_pick)
                .map(|(_, s)| s.clone())
                .unwrap_or_default();
            if !specs.contains(&self.char_spec_pick) {
                self.char_spec_pick = specs.first().cloned().unwrap_or_default();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("切換職業／專精：").color(Palette::FG_MUTED));
                egui::ComboBox::from_id_salt("char_class_pick")
                    .selected_text(format!(
                        "{} {}",
                        class_presets::class_icon(&self.char_class_pick),
                        crate::zh::class(&self.char_class_pick)
                    ))
                    .show_ui(ui, |ui| {
                        for (c, _) in &chars {
                            ui.selectable_value(
                                &mut self.char_class_pick,
                                c.clone(),
                                format!("{} {}", class_presets::class_icon(c), crate::zh::class(c)),
                            );
                        }
                    });
                let pick_class = self.char_class_pick.clone();
                egui::ComboBox::from_id_salt("char_spec_pick")
                    .selected_text(crate::zh::spec(&pick_class, &self.char_spec_pick))
                    .show_ui(ui, |ui| {
                        for sp in &specs {
                            ui.selectable_value(&mut self.char_spec_pick, sp.clone(), crate::zh::spec(&pick_class, sp));
                        }
                    });
                if ui.button("套用到目前 Profile").clicked() {
                    let (c, sp, prof) = (
                        self.char_class_pick.clone(),
                        self.char_spec_pick.clone(),
                        current.clone(),
                    );
                    self.run_profile_admin(|root| profile_admin::select_character(root, &prof, &c, &sp));
                }
            });
        }
        if !self.profile_admin_hint.is_empty() {
            ui.label(
                RichText::new(&self.profile_admin_hint)
                    .size(12.0)
                    .color(Palette::FG_MUTED),
            );
        }
    }

    /// 卡片：任務攻略
    fn render_quest_guide(&mut self, ui: &mut egui::Ui) {
        section(ui, "任務攻略（顯示在 S31）", |ui| {
            if ui
                .checkbox(&mut self.quest_guide_on, "在遊戲裡點任務，S31 就顯示攻略：要做什麼、去哪裡、怎麼做")
                .on_hover_text("點追蹤列、任務日誌或地圖上的任務都可以，做到一半進度會自己更新。也可以在 S31 主頁按「任務清單」直接挑。要同步最新版插件並重開魔獸")
                .changed()
            {
                self.save_ui_prefs();
            }
            if ui
                .checkbox(&mut self.s31_remind, "升級、裝備快壞、背包快滿或有更好的裝備時，S31 自己跳出提醒")
                .on_hover_text("戰鬥中和正在看攻略時不會跳。關掉後還是可以在 S31 的「控制台 → 其他 → 角色提醒」看。要同步最新版插件，並完全關掉魔獸再打開")
                .changed()
            {
                self.save_ui_prefs();
            }
            if ui
                .checkbox(&mut self.s31_boss, "進副本時，S31 自己列出首領；開打就換成那一隻怎麼打")
                .on_hover_text("打贏後會收掉，回到原本的畫面。關掉後還是可以在 S31 的「控制台 → 其他 → 副本攻略」自己挑。要同步最新版插件，並完全關掉魔獸再打開")
                .changed()
            {
                self.save_ui_prefs();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("S31 配對碼").size(12.0).color(Palette::FG_MUTED));
                let r = ui.add(egui::TextEdit::singleline(&mut self.s31_code).desired_width(70.0).char_limit(6)).on_hover_text("S31 主頁上的 6 位數字");
                if r.changed() {
                    self.s31_code.retain(|c| c.is_ascii_digit());
                }
                if r.lost_focus() {
                    self.save_ui_prefs();
                }
            });
            let before = self.mouse_edge;
            ui.horizontal(|ui| {
                use crate::mouse_bridge::Edge;
                ui.label(RichText::new("滑鼠移到 S31").size(12.0).color(Palette::FG_MUTED));
                for (e, name) in [(Edge::Off, "不用"), (Edge::Left, "從左邊"), (Edge::Right, "從右邊"), (Edge::Top, "從上面"), (Edge::Bottom, "從下面")] {
                    ui.selectable_value(&mut self.mouse_edge, e, name);
                }
            })
            .response
            .on_hover_text("S31 顯示攻略時，把滑鼠往這一邊的螢幕邊緣再推一下就過去：滾輪翻頁、左鍵按按鈕，推回來或按右鍵就回電腦。S31 已經是延伸螢幕時，照 Windows 的排列移過去");
            if self.mouse_edge != before {
                self.save_ui_prefs();
            }
            let mut find = false;
            let (text, col) = if self.s31_code.len() != 6 {
                ("○ 請先填 S31 主頁上的 6 位配對碼".to_owned(), Palette::GOLD)
            } else if self.s31_host.is_empty() {
                find = true;
                ("○ 還不知道 S31 的位址".to_owned(), Palette::GOLD)
            } else {
                match self.quest_guide.status() {
                    Some(Ok(t)) => (format!("● {t}"), Palette::GREEN),
                    Some(Err(e)) => (format!("○ {e}"), Palette::GOLD),
                    None => ("等你在遊戲裡點任務".to_owned(), Palette::FG_MUTED),
                }
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).size(12.0).color(col));
                if find && ui.add_enabled(!self.lan_discoverer.scanning, egui::Button::new("找 S31")).clicked() {
                    self.scan_boards();
                }
            });
            let (text, tip) = if crate::quest_data::ready() {
                ("詳細攻略：已接上本機資料", "步驟與注意事項來自這台電腦上的攻略資料；沒有攻略的任務只顯示遊戲內的說明")
            } else {
                ("詳細攻略：找不到資料，只顯示遊戲內的說明", "資料放在 D:\\WoW-Quest-Guides\\s31，用 tools/quest_guides.py build 產生")
            };
            ui.label(RichText::new(text).size(12.0).color(Palette::FG_MUTED)).on_hover_text(tip);
            if crate::quest_data::ready() {
                self.render_quest_find(ui);
            }
            let recent = self.quest_guide.recent(30);
            if !recent.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("最近看過的任務").size(12.0).color(Palette::FG_MUTED));
                egui::ScrollArea::vertical().id_salt("quest_recent").max_height(180.0).show(ui, |ui| {
                    egui::Grid::new("quest_recent_grid").num_columns(3).striped(true).show(ui, |ui| {
                        for (id, title) in &recent {
                            if ui.button("顯示").on_hover_text("再顯示到 S31").clicked() {
                                self.quest_guide.show_again(*id);
                            }
                            if ui.button("網頁攻略").on_hover_text("用瀏覽器開這個任務的 Wowhead 中文頁，看玩家留言").clicked() {
                                self.open_web_page(&crate::quest_guide::web_url(*id));
                            }
                            ui.label(title);
                            ui.end_row();
                        }
                    });
                });
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        });
    }

    /// 用名稱找任務，還沒接的也能看
    fn render_quest_find(&mut self, ui: &mut egui::Ui) {
        use crate::quest_data;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("搜尋任務").size(12.0).color(Palette::FG_MUTED));
            ui.add(egui::TextEdit::singleline(&mut self.quest_find.text).desired_width(260.0).char_limit(60).hint_text("任務名稱或編號"))
                .on_hover_text("中文、英文都可以，還沒接的任務也找得到。同名的很多時，後面空一格再打地區");
            if !self.quest_find.text.is_empty() && ui.button("清除").clicked() {
                self.quest_find = QuestFind::default();
            }
        });
        let f = &mut self.quest_find;
        if f.text.trim().is_empty() {
            return;
        }
        let Some(all) = quest_data::index_if_ready() else {
            if !std::mem::replace(&mut f.loading, true) {
                std::thread::spawn(quest_data::index);
            }
            ui.label(RichText::new("正在讀任務名稱…").size(12.0).color(Palette::FG_MUTED));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        if f.done != f.text {
            let (n, hits) = quest_data::find(all, &f.text, 30);
            f.total = n;
            f.hits = hits.into_iter().cloned().collect();
            f.done = f.text.clone();
        }
        let note = match f.total {
            0 => "找不到，試試只打名稱的一部分".to_owned(),
            n if n > f.hits.len() => format!("找到 {n} 個，先列最相近的 {} 個；多打幾個字可以縮小範圍", f.hits.len()),
            n => format!("找到 {n} 個"),
        };
        ui.label(RichText::new(note).size(12.0).color(Palette::FG_MUTED));
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("quest_find").max_height(300.0).min_scrolled_height(300.0).show(ui, |ui| {
            egui::Grid::new("quest_find_grid").num_columns(4).striped(true).show(ui, |ui| {
                for e in &f.hits {
                    if ui.button("顯示").on_hover_text("顯示到 S31").clicked() {
                        self.quest_guide.show_again(e.id);
                    }
                    if ui.button("網頁攻略").on_hover_text("用瀏覽器開這個任務的 Wowhead 中文頁，看玩家留言").clicked() {
                        open = Some(e.id);
                    }
                    ui.label(&e.title);
                    ui.label(RichText::new(&e.zone).size(12.0).color(Palette::FG_MUTED));
                    ui.end_row();
                }
            });
        });
        if let Some(id) = open {
            self.open_web_page(&crate::quest_guide::web_url(id));
        }
    }

    pub(crate) fn render_settings(&mut self, ui: &mut egui::Ui) {
        let tabs = SettingsTab::list(self.board_s31);
        if !tabs.contains(&self.settings_tab) {
            self.settings_tab = SettingsTab::Board;
        }
        ui.horizontal_wrapped(|ui| {
            for tab in tabs {
                let on = self.settings_tab == *tab;
                let btn = egui::Button::new(RichText::new(tab.label()).size(13.0).strong().color(if on { Palette::FG } else { Palette::FG_MUTED }))
                    .fill(if on { Palette::ACCENT_TINT } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, if on { Palette::ACCENT } else { Palette::BORDER }))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(0.0, 34.0));
                if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.settings_tab = *tab;
                }
            }
        });
        ui.add_space(12.0);
        match self.settings_tab {
            SettingsTab::Board => self.render_board(ui),
            SettingsTab::S3Screen => self.render_s3_screen(ui),
            SettingsTab::Quest => self.render_quest_guide(ui),
            SettingsTab::SideScreen => self.render_side_screen(ui),
            SettingsTab::Phones => self.render_phones(ui),
            SettingsTab::Combat => self.render_combat_params(ui),
            SettingsTab::Backup => self.render_backup(ui),
        }
    }

    fn can_send(&self) -> bool {
        self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun
    }

    /// 剛做完的動作結果
    fn hardware_note(&self, ui: &mut egui::Ui) {
        if !self.hardware_hint.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(&self.hardware_hint).size(12.0).color(Palette::CYAN));
        }
    }

    /// 分頁：選板子、連線，以及現在通不通
    fn render_board(&mut self, ui: &mut egui::Ui) {
        section(ui, "用哪塊板子", |ui| {
            let open = self.transport.is_open();
            let mut s31 = self.board_s31;
            ui.add_enabled_ui(!open, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut s31, true, "S31 七吋板").on_hover_text("自動在區網找，並記住它的 IP");
                    ui.selectable_value(&mut s31, false, "S3 小板").on_hover_text("IP 照設定檔");
                });
            });
            if s31 != self.board_s31 {
                self.choose_board(s31);
            }
            ui.label(
                RichText::new(if open { "要換板子，請先按「中斷連線」" } else { "按鍵、釣魚和手把都由這塊板子送出，另一塊的設定會收起來" })
                    .size(12.0)
                    .color(Palette::FG_MUTED),
            );
        });
        ui.add_space(10.0);

        section(ui, "連線狀態", |ui| {
            let dry = self.transport.output_mode() == OutputMode::DryRun;
            let open = self.transport.is_open();
            egui::Grid::new("board_state").num_columns(3).spacing([14.0, 10.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, name: &str, text: String, color: Color32| {
                    ui.label(RichText::new(name).color(Palette::FG_MUTED));
                    ui.label(RichText::new(text).color(color));
                };
                if self.board_s31 {
                    let s = self.s31_probe.state();
                    let (text, col) = if s.alive() {
                        (format!("● 有回應　{}　韌體 {}", self.s31_host, s.fw), Palette::GREEN)
                    } else if self.s31_host.is_empty() {
                        ("○ 還沒找到，請確認它有電、已連上 Wi-Fi".to_owned(), Palette::GOLD)
                    } else {
                        (format!("○ 沒有回應　{}", self.s31_host), Palette::GOLD)
                    };
                    row(ui, "S31", text, col);
                    if ui.add_enabled(!self.lan_discoverer.scanning, egui::Button::new(if self.lan_discoverer.scanning { "正在找…" } else { "重新找" })).clicked() {
                        self.scan_boards();
                    }
                    ui.end_row();
                    if s.alive() {
                        let (text, col) = if s.usb { ("● 已接上電腦", Palette::GREEN) } else { ("○ 沒接上，不能送按鍵", Palette::GOLD) };
                        row(ui, "USB", text.to_owned(), col);
                        ui.end_row();
                        let text = if s.game { "遊戲模式，可以送按鍵" } else { "副屏模式，不會送按鍵" };
                        row(ui, "模式", text.to_owned(), Palette::FG);
                        ui.end_row();
                    }
                }
                let (text, col) = match self.conn_state {
                    _ if dry => ("○ 模擬模式，不會真的送按鍵".to_owned(), Palette::GOLD),
                    ConnState::Idle => ("○ 還沒連線".to_owned(), Palette::FG_MUTED),
                    ConnState::Waiting => (format!("○ 等待 {} 回覆", self.connected_host), Palette::GOLD),
                    ConnState::Connected => (format!("● 已連線　{}", self.connected_host), Palette::GREEN),
                };
                row(ui, "按鍵連線", text, col);
                if dry && !open {
                    if ui.button("改成實機輸出").clicked() {
                        match self.transport.set_output_mode(OutputMode::Normal) {
                            Ok(()) => self.push_log("已切換為 UDP 實機輸出模式。"),
                            Err(e) => self.push_log(format!("[模式切換失敗] {e}")),
                        }
                    }
                } else if open {
                    if ui.button("中斷連線").on_hover_text("會先停止戰鬥循環並放開所有按鍵").clicked() {
                        self.stop_all();
                    }
                } else {
                    let btn = egui::Button::new(RichText::new("連線").strong().color(Color32::WHITE)).fill(Palette::ACCENT);
                    if ui.add_enabled(!self.udp_host.trim().is_empty(), btn).on_hover_text("和戰鬥主控台的「初始化 UDP」一樣").clicked() {
                        self.connect_udp();
                    }
                }
                ui.end_row();
            });
            ui.add_space(8.0);
            if self.board_s31 {
                ui.label(RichText::new("任務攻略、副屏畫面不用按連線；要送按鍵（戰鬥、釣魚設定、手把）才要。").size(12.0).color(Palette::FG_MUTED));
                ui.add_space(4.0);
                if ui
                    .checkbox(&mut self.s31_auto_mode, "魔獸開著時自動切到遊戲模式，關掉切回副屏")
                    .on_hover_text("S31 只有在遊戲模式才會送按鍵，這時副屏會暫停。只在魔獸開或關的那一刻切換，之後在 S31 上手動切不會被改回來")
                    .changed()
                {
                    self.wow_watch.reset();
                    self.save_ui_prefs();
                }
            } else {
                self.render_s3_address(ui);
            }
            if ui.checkbox(&mut self.auto_udp, "打開主控台時自動連線").on_hover_text("直接用實機輸出連上，不用每次改模式、按連線；不會自己開始戰鬥循環").changed() {
                self.save_ui_prefs();
            }
            self.hardware_note(ui);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        });
    }

    /// S3 的位址與 Wi-Fi
    fn render_s3_address(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("S3 的 IP：");
            ui.add_enabled(!self.transport.is_open(), egui::TextEdit::singleline(&mut self.udp_host).hint_text("S3 小螢幕上有顯示").desired_width(130.0));
            if ui.add_enabled(!self.lan_discoverer.scanning, egui::Button::new(if self.lan_discoverer.scanning { "正在找…" } else { "在區網找" })).clicked() {
                self.scan_boards();
            }
            ui.label(RichText::new(&self.lan_discoverer.status).size(12.0).color(Palette::FG_MUTED));
        });
        let mut pick = None;
        for dev in self.lan_discoverer.devices.iter().filter(|d| d.firmware != crate::board::S31_FIRMWARE) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("● {}:{} — {}", dev.ip, dev.port, dev.summary)).color(Palette::GREEN));
                if ui.add_enabled(!self.transport.is_open(), egui::Button::new("用這個")).clicked() {
                    pick = Some((dev.ip.clone(), dev.port));
                }
            });
        }
        if let Some((ip, port)) = pick {
            self.hardware_hint = format!("已套用 {ip}:{port}");
            self.udp_host = ip;
            self.udp_port_str = port.to_string();
        }
        let can_send = self.can_send();
        egui::CollapsingHeader::new("換 S3 的 Wi-Fi").default_open(crate::ui_snapshot::expand_all()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Wi-Fi 名稱：");
                    ui.add(egui::TextEdit::singleline(&mut self.wifi_ssid).desired_width(150.0));
                    ui.label("密碼：");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_password)
                            .password(true)
                            .desired_width(150.0),
                    );
                    if ui.add_enabled(can_send, egui::Button::new("寫入 S3")).clicked() {
                        match cmd_wifi_set(&self.wifi_ssid, &self.wifi_password) {
                            Ok(cmd) => match self.transport.send_command(&cmd, "Hardware.wifi_set") {
                                Ok(_) => {
                                    self.wifi_password.clear();
                                    self.hardware_hint =
                                        "已排入 Wi-Fi 設定（密碼已從記憶體清除且未記錄於日誌）。".to_owned();
                                }
                                Err(e) => self.hardware_hint = format!("送出失敗：{}", e),
                            },
                            Err(e) => self.hardware_hint = format!("格式錯誤：{}", e),
                        }
                    }
                });
        });
    }

    /// 分頁：S3 板子上的 240×135 小螢幕（只有選 S3 時才有）
    fn render_s3_screen(&mut self, ui: &mut egui::Ui) {
        let can_send = self.can_send();
        section(ui, "小螢幕樣式", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("主題：").size(12.0).color(Palette::FG_MUTED));
                for (idx, preset) in LCD_THEME_PRESETS.iter().enumerate() {
                    let selected = self.lcd_theme_idx == idx;
                    if pill_choice(ui, selected, preset.label).clicked() {
                        self.lcd_theme_idx = idx;
                        // 套用預設主題到自訂草稿，方便立即預覽與微調
                        self.lcd_display_draft.icon = preset.icon.to_owned();
                        self.lcd_display_draft.title_text = preset.title_text.to_owned();
                        self.lcd_display_draft.key_prefix = preset.key_prefix.to_owned();
                        self.lcd_display_draft.bg_color = preset.bg_color.to_owned();
                        self.lcd_display_draft.st_header_color = preset.st_header_color.to_owned();
                        self.lcd_display_draft.aoe_header_color = preset.aoe_header_color.to_owned();
                        self.lcd_display_draft.pause_header_color =
                            preset.pause_header_color.to_owned();
                        self.lcd_display_draft.key_color = preset.key_color.to_owned();
                        self.lcd_display_draft.stat_color = preset.stat_color.to_owned();
                        self.lcd_display_draft.icon_color = preset.icon_color.to_owned();
                        self.lcd_display_draft.header_scale = preset.header_scale;
                        self.lcd_display_draft.key_scale = preset.key_scale;
                    }
                }
                if ui
                    .add_enabled(
                        can_send,
                        egui::Button::new("套用到 S3")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.push_lcd_style_now();
                }
                if ui
                    .add_enabled(
                        can_send,
                        egui::Button::new("重送角色名稱")
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.push_profile_identity_to_lcd();
                }
            });
            ui.label(
                RichText::new("啟動戰鬥循環時會自動套用樣式和角色名稱。")
                    .size(11.5)
                    .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);

            // 自訂 LCD 樣式、配色、圖示與 6 項螢幕顯示開關
            egui::CollapsingHeader::new(
                RichText::new("自訂文字、配色與顯示項目")
                    .size(12.5)
                    .strong()
                    .color(Palette::FG),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("標題文字 (ASCII≤15)：").size(12.0).color(Palette::FG_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lcd_display_draft.title_text)
                            .desired_width(110.0)
                            .hint_text("如 ROGUE"),
                    );
                    ui.label(RichText::new("按鍵前綴 (≤8)：").size(12.0).color(Palette::FG_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lcd_display_draft.key_prefix)
                            .desired_width(70.0)
                            .hint_text("KEY:"),
                    );
                    ui.label(RichText::new("圖示：").size(12.0).color(Palette::FG_MUTED));
                    egui::ComboBox::from_id_salt("lcd_icon_choice_cb")
                        .selected_text(icon_label(&self.lcd_display_draft.icon))
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            for (k, lbl) in LCD_ICON_CHOICES {
                                ui.selectable_value(
                                    &mut self.lcd_display_draft.icon,
                                    (*k).to_owned(),
                                    *lbl,
                                );
                            }
                        });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("標題縮放：").size(12.0).color(Palette::FG_MUTED));
                    ui.add(
                        egui::DragValue::new(&mut self.lcd_display_draft.header_scale)
                            .range(1..=3),
                    );
                    ui.label(RichText::new("按鍵字體：").size(12.0).color(Palette::FG_MUTED));
                    let ks_label = match self.lcd_display_draft.key_scale {
                        2 => "小 (2x)",
                        3 => "中 (3x)",
                        4 => "大 (4x)",
                        _ => "自動縮放",
                    };
                    egui::ComboBox::from_id_salt("lcd_key_scale_cb")
                        .selected_text(ks_label)
                        .width(96.0)
                        .show_ui(ui, |ui| {
                            for (v, lbl) in [(0u8, "自動縮放"), (2, "小 (2x)"), (3, "中 (3x)"), (4, "大 (4x)")] {
                                ui.selectable_value(&mut self.lcd_display_draft.key_scale, v, lbl);
                            }
                        });
                });
                ui.add_space(4.0);
                // 7 組色盤調色器
                let edit_hex = |ui: &mut egui::Ui, label: &str, hex: &mut String| {
                    let (r, g, b) = parse_hex_rgb(hex);
                    let mut c = Color32::from_rgb(r, g, b);
                    ui.label(RichText::new(label).size(11.5).color(Palette::FG_MUTED));
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        *hex = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    edit_hex(ui, "背景:", &mut self.lcd_display_draft.bg_color);
                    edit_hex(ui, "單體標:", &mut self.lcd_display_draft.st_header_color);
                    edit_hex(ui, "AoE標:", &mut self.lcd_display_draft.aoe_header_color);
                    edit_hex(ui, "暫停標:", &mut self.lcd_display_draft.pause_header_color);
                    edit_hex(ui, "按鍵:", &mut self.lcd_display_draft.key_color);
                    edit_hex(ui, "統計:", &mut self.lcd_display_draft.stat_color);
                    edit_hex(ui, "圖示:", &mut self.lcd_display_draft.icon_color);
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.lcd_display_draft.show_rate, "顯示頻率 (Hz)");
                    ui.checkbox(&mut self.lcd_display_draft.show_counts, "顯示送鍵計數");
                    ui.checkbox(&mut self.lcd_display_draft.show_footer, "顯示底部列");
                    ui.checkbox(&mut self.lcd_display_draft.key_history, "按鍵歷史軌跡");
                    ui.checkbox(&mut self.lcd_display_draft.keep_combat, "保持戰鬥畫面");
                    ui.checkbox(&mut self.lcd_display_draft.key_blink, "送鍵閃爍提示");
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new("儲存並套用到 S3")
                                .fill(Palette::ACCENT)
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.save_lcd_display_config();
                        if can_send {
                            self.push_lcd_style_now();
                        }
                    }
                });
            });
            ui.add_space(6.0);
            // Phase 14：ESP32-S3 ST7789 (240×135) 所見即所得即時預覽畫布
            ui.horizontal(|ui| {
                ui.label(RichText::new("預覽：").size(11.5).color(Palette::FG_MUTED));
                for (mode_val, lbl) in [(0u8, "單體 ST"), (1, "群怪 AoE"), (2, "暫停 PAUSED")] {
                    if pill_choice(ui, self.lcd_preview_mode == mode_val, lbl).clicked() {
                        self.lcd_preview_mode = mode_val;
                    }
                }
            });
            ui.add_space(4.0);
            let cfg_p = &self.lcd_display_draft;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(360.0, 202.0), egui::Sense::hover());
            let painter = ui.painter();
            let to_col = |hex: &str| {
                let (r, g, b) = parse_hex_rgb(hex);
                Color32::from_rgb(r, g, b)
            };
            let bg_c = to_col(&cfg_p.bg_color);
            let hdr_c = match self.lcd_preview_mode {
                1 => to_col(&cfg_p.aoe_header_color),
                2 => to_col(&cfg_p.pause_header_color),
                _ => to_col(&cfg_p.st_header_color),
            };
            let key_c = to_col(&cfg_p.key_color);
            let stat_c = to_col(&cfg_p.stat_color);
            let icon_c = to_col(&cfg_p.icon_color);

            painter.rect_filled(rect, CornerRadius::same(6), bg_c);
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(2.0_f32, Palette::BORDER),
                egui::StrokeKind::Outside,
            );
            let hdr_rect = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 38.0));
            painter.rect_filled(hdr_rect, CornerRadius::same(4), hdr_c);
            let mode_tag = match self.lcd_preview_mode {
                1 => "AOE MODE",
                2 => "PAUSED",
                _ => "ST COMBAT",
            };
            let title_str = if cfg_p.title_text.trim().is_empty() {
                mode_tag.to_owned()
            } else {
                format!("{}  ·  {}", cfg_p.title_text.trim(), mode_tag)
            };
            let hdr_font_sz = match cfg_p.header_scale {
                1 => 11.5,
                3 => 17.0,
                _ => 14.0,
            };
            painter.text(
                egui::pos2(rect.min.x + 12.0, rect.min.y + 19.0),
                egui::Align2::LEFT_CENTER,
                title_str,
                egui::FontId::proportional(hdr_font_sz),
                Color32::WHITE,
            );
            if let Some(bm) = icon_bitmap(&cfg_p.icon) {
                let px_sz = 2.0_f32;
                let ox = rect.max.x - 44.0;
                let oy = rect.min.y + 52.0;
                for (row_i, row) in bm.iter().enumerate() {
                    for (col_i, ch) in row.chars().enumerate() {
                        if ch == '#' {
                            let dot = egui::Rect::from_min_size(
                                egui::pos2(ox + col_i as f32 * px_sz, oy + row_i as f32 * px_sz),
                                Vec2::splat(px_sz),
                            );
                            painter.rect_filled(dot, 0.0, icon_c);
                        }
                    }
                }
            }
            let key_display = format!("{}3", cfg_p.key_prefix);
            let key_font_sz = match cfg_p.key_scale {
                2 => 26.0,
                3 => 32.0,
                4 => 40.0,
                _ => 36.0,
            };
            painter.text(
                egui::pos2(rect.min.x + 18.0, rect.min.y + 98.0),
                egui::Align2::LEFT_CENTER,
                key_display,
                egui::FontId::monospace(key_font_sz),
                key_c,
            );
            let mut stat_parts: Vec<&str> = Vec::new();
            if cfg_p.show_rate {
                stat_parts.push("RATE:40Hz");
            }
            if cfg_p.show_counts {
                stat_parts.push("OK:128");
            }
            if cfg_p.key_history {
                stat_parts.push("HIST:6>3>2");
            }
            if !stat_parts.is_empty() {
                painter.text(
                    egui::pos2(rect.min.x + 18.0, rect.max.y - 36.0),
                    egui::Align2::LEFT_CENTER,
                    stat_parts.join("  "),
                    egui::FontId::monospace(12.0),
                    stat_c,
                );
            }
            if cfg_p.show_footer {
                painter.text(
                    egui::pos2(rect.min.x + 18.0, rect.max.y - 16.0),
                    egui::Align2::LEFT_CENTER,
                    "ESP32-S3 ST7789 240x135 LIVE PREVIEW",
                    egui::FontId::monospace(10.0),
                    Palette::FG_MUTED,
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("測試文字：");
                ui.add(egui::TextEdit::singleline(&mut self.lcd_test_msg).desired_width(220.0));
                if ui.add_enabled(can_send, egui::Button::new("顯示")).clicked() {
                    match cmd_lcd_test(&self.lcd_test_msg) {
                        Ok(cmd) => match self.transport.send_command(&cmd, "Hardware.lcd_test") {
                            Ok(_) => self.hardware_hint = "已發送 LCD 測試訊息。".to_owned(),
                            Err(e) => self.hardware_hint = format!("送出失敗：{}", e),
                        },
                        Err(e) => self.hardware_hint = format!("格式錯誤：{}", e),
                    }
                }
            });
            self.hardware_note(ui);
        });
        ui.add_space(10.0);
        section(ui, "閒置多久變暗、關掉", |ui| self.render_idle_times(ui));
        ui.add_space(10.0);
        self.render_combat_summary(ui);
    }

    /// 小螢幕與 2.8 吋副螢幕共用的閒置時間
    fn render_idle_times(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.lcd_power_draft.screensaver_enabled, "螢幕保護");
            ui.label(RichText::new("閒置：").size(12.0).color(Palette::FG_MUTED));
            ui.add(
                egui::DragValue::new(&mut self.lcd_power_draft.screensaver_seconds)
                    .range(5..=86400)
                    .suffix(" 秒"),
            );
            ui.separator();
            ui.checkbox(&mut self.lcd_power_draft.sleep_enabled, "關掉螢幕");
            ui.label(RichText::new("閒置：").size(12.0).color(Palette::FG_MUTED));
            ui.add(
                egui::DragValue::new(&mut self.lcd_power_draft.sleep_seconds)
                    .range(5..=86400)
                    .suffix(" 秒"),
            );
            if ui
                .add(
                    egui::Button::new("儲存")
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                self.save_and_push_lcd_power();
            }
        });
        if !self.lcd_power_hint.is_empty() {
            ui.label(
                RichText::new(&self.lcd_power_hint)
                    .size(11.5)
                    .color(Palette::GREEN),
            );
        }
    }

    /// 戰鬥結束後的結算：S3 小螢幕、2.8 吋副螢幕共用
    fn render_combat_summary(&mut self, ui: &mut egui::Ui) {
        let can_send = self.can_send();
        section(ui, "戰鬥結束後的結算", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut self.lcd_display_draft.show_dps,
                        "脫離戰鬥後自動顯示結算",
                    )
                    .changed()
                {
                    self.auto_push_summary_lcd = self.lcd_display_draft.show_dps;
                }
                ui.label(RichText::new("顯示秒數：").size(12.0).color(Palette::FG_MUTED));
                ui.add(
                    egui::DragValue::new(&mut self.lcd_display_draft.summary_duration_s)
                        .range(1..=30)
                        .suffix(" 秒"),
                );
                ui.label(RichText::new("脫戰延遲：").size(12.0).color(Palette::FG_MUTED));
                ui.add(
                    egui::DragValue::new(&mut self.lcd_display_draft.summary_delay_s)
                        .range(0..=10)
                        .suffix(" 秒"),
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let mut slots = [
                    self.lcd_display_draft.dps_slot_1.clone(),
                    self.lcd_display_draft.dps_slot_2.clone(),
                    self.lcd_display_draft.dps_slot_3.clone(),
                    self.lcd_display_draft.dps_slot_4.clone(),
                ];
                for (idx, val) in slots.iter_mut().enumerate() {
                    ui.label(
                        RichText::new(format!("第{}格：", idx + 1))
                            .size(12.0)
                            .color(Palette::FG_MUTED),
                    );
                    egui::ComboBox::from_id_salt(format!("lcd_dps_slot_{}", idx + 1))
                        .selected_text(summary_slot_label(val))
                        .width(126.0)
                        .show_ui(ui, |ui| {
                            for (k, lbl) in LCD_SUMMARY_SLOT_CHOICES {
                                ui.selectable_value(val, (*k).to_owned(), *lbl);
                            }
                        });
                }
                self.lcd_display_draft.dps_slot_1 = slots[0].clone();
                self.lcd_display_draft.dps_slot_2 = slots[1].clone();
                self.lcd_display_draft.dps_slot_3 = slots[2].clone();
                self.lcd_display_draft.dps_slot_4 = slots[3].clone();
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("第 2 頁技能統計：")
                        .size(12.0)
                        .color(Palette::FG_MUTED),
                );
                egui::ComboBox::from_id_salt("lcd_skill_summary_mode_cb")
                    .selected_text(skill_summary_mode_label(
                        &self.lcd_display_draft.skill_summary_mode,
                    ))
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for (k, lbl) in LCD_SKILL_SUMMARY_MODES {
                            if ui
                                .selectable_value(
                                    &mut self.lcd_display_draft.skill_summary_mode,
                                    (*k).to_owned(),
                                    *lbl,
                                )
                                .changed()
                            {
                                self.lcd_display_draft.show_skill_summary = *k != "off";
                            }
                        }
                    });
                if ui
                    .add(
                        egui::Button::new("儲存")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.save_lcd_display_config();
                }
                if ui
                    .add_enabled(
                        (can_send || self.cyd_client.is_open()) && self.lcd_display_draft.is_summary_enabled(),
                        egui::Button::new("顯示範例")
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let sample = LcdCombatMetrics {
                        dps: 125_400.0,
                        total: 1_520_000.0,
                        crit_pct: 38.0,
                        in_dodge: 3,
                        in_parry: 1,
                        in_block: 2,
                        interrupts: 2,
                        out_miss: 1,
                        top_spells: vec![
                            ("邪惡攻擊".to_owned(), 620_000.0, 24),
                            ("剔骨".to_owned(), 410_000.0, 8),
                            ("偷襲".to_owned(), 210_000.0, 5),
                            ("毒藥".to_owned(), 180_000.0, 12),
                        ],
                    };
                    self.push_custom_lcd_summary_now(&sample, None);
                }
            });
            if !self.lcd_display_hint.is_empty() {
                ui.label(
                    RichText::new(&self.lcd_display_hint)
                        .size(11.5)
                        .color(Palette::GREEN),
                );
            }
        });
    }

    /// 分頁：S31 當電腦副屏
    fn render_side_screen(&mut self, ui: &mut egui::Ui) {
        section(ui, "把電腦畫面送到 S31", |ui| {
            let mut on = self.side_screen.is_some();
            if ui
                .checkbox(&mut on, "開啟")
                .on_hover_text("有 1024×600 的延伸螢幕就送那一個，沒有就鏡像主螢幕；電腦 5 分鐘沒人操作，S31 會照常進螢幕保護")
                .changed()
            {
                self.set_side_screen(on);
            }
            let before = self.side_screen_link;
            ui.horizontal(|ui| {
                use crate::side_screen::LinkPref;
                ui.label(RichText::new("傳輸").size(12.0).color(Palette::FG_MUTED));
                ui.selectable_value(&mut self.side_screen_link, LinkPref::Auto, "自動")
                    .on_hover_text("有接 USB 就用 USB，沒有才用 Wi-Fi；中途插上或拔掉會自己換");
                ui.selectable_value(&mut self.side_screen_link, LinkPref::Usb, "USB")
                    .on_hover_text("只用 USB，線要接 S31 的 High-Speed 孔");
                ui.selectable_value(&mut self.side_screen_link, LinkPref::Wifi, "Wi-Fi")
                    .on_hover_text("只用 Wi-Fi，就算接了 USB 也不用");
            });
            if self.side_screen_link != before {
                if let Some(s) = &self.side_screen {
                    s.set_link(self.side_screen_link);
                }
                self.save_ui_prefs();
            }
            let before = self.side_screen_fast;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.side_screen_fast, false, "畫質優先")
                    .on_hover_text("漸層和照片比較細緻，畫面一直在動時較慢；適合網頁、文字、看數據");
                ui.selectable_value(&mut self.side_screen_fast, true, "速度優先")
                    .on_hover_text("動作比較順，但漸層會有色帶；適合看影片");
            });
            if self.side_screen_fast != before {
                if let Some(s) = &self.side_screen {
                    s.set_fast(self.side_screen_fast);
                }
                self.save_ui_prefs();
            }
            if ui
                .add_enabled(!self.side_screen_fast, egui::Checkbox::new(&mut self.side_screen_high, "USB 高畫質（彩色小字更清楚）"))
                .on_hover_text("只在走 USB 時作用，速度幾乎不變；走 Wi-Fi 會自動用一般畫質，免得變慢")
                .on_disabled_hover_text("要選「畫質優先」才能用")
                .changed()
            {
                if let Some(s) = &self.side_screen {
                    s.set_high(self.side_screen_high);
                }
                self.save_ui_prefs();
            }
            if ui
                .checkbox(&mut self.side_screen_touch, "點 S31 螢幕操作電腦")
                .on_hover_text("手指點一下等於點滑鼠，滑動可以捲頁，長按等於右鍵；螢幕保護時第一下只會喚醒")
                .changed()
            {
                if let Some(s) = &self.side_screen {
                    s.set_touch(self.side_screen_touch);
                }
                self.save_ui_prefs();
            }
            if ui
                .checkbox(&mut self.side_bring_back, "切到遊戲模式時，把副屏上的視窗搬回主螢幕")
                .on_hover_text("遊戲模式看不到副屏，視窗留在那邊會找不到。會排在魔獸後面，不擋遊戲；遊戲模式中才跑過去的也會搬回來")
                .changed()
            {
                crate::window_home::set_on(self.side_bring_back);
                self.save_ui_prefs();
            }
            let (mut changed, mut save) = (false, false);
            ui.horizontal(|ui| {
                let on = ui
                    .checkbox(&mut self.side_screen_sound, "電腦聲音從 S31 喇叭播出")
                    .on_hover_text("電腦靜音時 S31 還是會有聲音；電腦沒靜音就兩邊一起響。要先接上喇叭，單聲道");
                let vol = ui.add_enabled(
                    self.side_screen_sound,
                    egui::Slider::new(&mut self.side_screen_volume, 5..=100).text("音量"),
                );
                changed = on.changed() || vol.changed();
                save = on.changed() || vol.drag_stopped() || (vol.changed() && !vol.dragged());
            });
            if changed {
                if let Some(s) = &self.side_screen {
                    s.set_sound(self.side_screen_sound.then_some(self.side_screen_volume));
                }
            }
            if save {
                self.save_ui_prefs();
            }
            if let Some(s) = &self.side_screen {
                let st = s.status();
                let (mark, col) = if st.connected { ("●", Palette::GREEN) } else { ("○", Palette::GOLD) };
                ui.label(RichText::new(format!("{mark} {}", st.text)).size(12.0).color(col));
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
        });
    }

    /// 分頁：手機與 2.8 吋副螢幕
    fn render_phones(&mut self, ui: &mut egui::Ui) {
        section(ui, "手機 App（戰術副屏）", |ui| {
            self.render_cyd_phones_editor(ui);
            if self.cyd_mode == CydLinkMode::Off && !self.cyd_scanner.status.is_empty() {
                ui.label(RichText::new(&self.cyd_scanner.status).size(12.0).color(Palette::FG_MUTED));
            }
        });
        ui.add_space(10.0);
        section(ui, "2.8 吋觸控小螢幕（CYD）", |ui| {
            let (mark, col) = if self.cyd_client.active_mode() != CydLinkMode::Off { ("●", Palette::GREEN) } else { ("○", Palette::FG_MUTED) };
            ui.label(RichText::new(format!("{mark} {}", self.cyd_client.status_line)).size(12.0).color(col));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("連線方式：").size(12.0).color(Palette::FG_MUTED));
                for mode in [
                    CydLinkMode::Off,
                    CydLinkMode::UsbSerial,
                    CydLinkMode::WifiUdp,
                    CydLinkMode::Auto,
                ] {
                    if pill_choice(ui, self.cyd_mode == mode, mode.label()).clicked() {
                        self.cyd_mode = mode;
                        self.save_ui_prefs();
                        if mode == CydLinkMode::Off {
                            self.disconnect_cyd_panel();
                        }
                    }
                }
            });
            // 沒在用就只留這一行
            if self.cyd_mode == CydLinkMode::Off {
                return;
            }
            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("USB 埠：").size(12.0).color(Palette::FG_MUTED));
                let com_label = if self.cyd_com_port.is_empty() {
                    "（請選擇 COM）"
                } else {
                    self.cyd_com_port.as_str()
                };
                let mut com_changed = false;
                egui::ComboBox::from_id_salt("cyd_com_port_cb")
                    .selected_text(com_label)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for p in &self.cyd_serial_ports {
                            if ui
                                .selectable_value(&mut self.cyd_com_port, p.clone(), p)
                                .changed()
                            {
                                com_changed = true;
                            }
                        }
                    });
                if com_changed {
                    self.save_ui_prefs();
                }
                if ui.button("重新找").clicked() {
                    self.refresh_cyd_serial_ports();
                }

                ui.separator();
                ui.label(RichText::new("Wi-Fi IP：").size(12.0).color(Palette::FG_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.cyd_udp_host)
                            .desired_width(125.0)
                            .hint_text("如 192.168.1.88"),
                    )
                    .changed()
                {
                    self.save_ui_prefs();
                }
                ui.label(RichText::new("Port：").size(12.0).color(Palette::FG_MUTED));
                if ui
                    .add(egui::DragValue::new(&mut self.cyd_udp_port).range(1024..=65535))
                    .changed()
                {
                    self.save_ui_prefs();
                }
                if ui
                    .add_enabled(!self.cyd_scanner.scanning, egui::Button::new("在區網找"))
                    .clicked()
                {
                    self.cyd_scanner.start_scan(self.cyd_udp_port);
                }
            });

            if !self.cyd_scanner.devices.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("發現副螢幕：").size(11.5).color(Palette::CYAN));
                    let found = self.cyd_scanner.devices.clone();
                    for dev in found {
                        let lbl = format!(
                            "套用 {}:{} (v{} · 亮度{}%)",
                            dev.ip, dev.port, dev.version, dev.bright
                        );
                        if ui.button(lbl).clicked() {
                            self.cyd_udp_host = dev.ip;
                            self.cyd_udp_port = dev.port;
                            self.cyd_usb_left = dev.usb_left;
                            self.cyd_brightness = dev.bright;
                            if self.cyd_mode == CydLinkMode::Off {
                                self.cyd_mode = CydLinkMode::Auto;
                            }
                            self.save_ui_prefs();
                            self.connect_cyd_panel(true);
                        }
                    }
                });
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let connect_lbl = if self.cyd_client.is_open() {
                    "重新連線"
                } else {
                    "連線"
                };
                if ui
                    .add_enabled(
                        self.cyd_mode != CydLinkMode::Off,
                        egui::Button::new(connect_lbl)
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.connect_cyd_panel(true);
                }
                if self.cyd_client.is_open() && ui.button("中斷").clicked() {
                    self.disconnect_cyd_panel();
                }

                let dir_lbl = if self.cyd_usb_left {
                    "翻轉畫面（現在 USB 線朝左）"
                } else {
                    "翻轉畫面（現在 USB 線朝右）"
                };
                if ui.button(dir_lbl).clicked() {
                    self.flip_cyd_orientation();
                }

                ui.label(RichText::new("亮度：").size(12.0).color(Palette::FG_MUTED));
                let sl = ui.add(
                    egui::Slider::new(&mut self.cyd_brightness, 10..=100)
                        .suffix("%")
                        .clamping(egui::SliderClamping::Always),
                );
                if sl.drag_stopped() || sl.lost_focus() || (sl.changed() && !ui.input(|i| i.pointer.any_down())) {
                    self.push_cyd_brightness();
                }

                if ui
                    .add_enabled(
                        self.cyd_client.is_open(),
                        egui::Button::new("顯示範例戰報"),
                    )
                    .clicked()
                {
                    self.push_sample_report_to_cyd();
                }

                if ui
                    .add_enabled(
                        self.cyd_client.is_open(),
                        egui::Button::new("觸控校正"),
                    )
                    .on_hover_text("立即讓 CYD 副螢幕進入 4 步十字準星觸控校正（也可按板子背面 BOOT 鍵或壓住螢幕重開機）")
                    .clicked()
                {
                    self.trigger_cyd_touch_cal();
                }

                if ui
                    .add_enabled(
                        self.cyd_client.is_open(),
                        egui::Button::new("預覽螢幕保護"),
                    )
                    .on_hover_text("立即在 CYD 播放 320×240 聯盟 vs 部落 13 職業競技場對戰螢幕保護動畫")
                    .clicked()
                {
                    self.trigger_cyd_screensaver();
                }
            });

            if !self.board_s31 {
                ui.add_space(4.0);
                if ui
                    .checkbox(
                        &mut self.cyd_only_display,
                        "戰鬥資訊只顯示在這裡，不送到 S3 小螢幕",
                    )
                    .changed()
                {
                    self.save_ui_prefs();
                }
            }

            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                RichText::new("設定它的 Wi-Fi（要先用 USB 連線）")
                    .size(12.0)
                    .color(Palette::FG),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Wi-Fi SSID：").size(12.0).color(Palette::FG_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_ssid)
                            .desired_width(140.0)
                            .hint_text("家裡 2.4G Wi-Fi 名稱"),
                    );
                    ui.label(RichText::new("密碼：").size(12.0).color(Palette::FG_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_password)
                            .password(true)
                            .desired_width(140.0)
                            .hint_text("WPA2 密碼"),
                    );
                    if ui
                        .add_enabled(
                            self.cyd_client.is_open(),
                            egui::Button::new("寫入")
                                .fill(Palette::ACCENT)
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.push_wifi_to_cyd();
                    }
                });
                if !self.cyd_client.remote_ip.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "✅ CYD 目前回報 Wi-Fi IP：{}:{}",
                                self.cyd_client.remote_ip, DEFAULT_CYD_UDP_PORT
                            ))
                            .size(11.5)
                            .color(Palette::GREEN),
                        );
                        if ui.button("填入上方 Wi-Fi IP").clicked() {
                            self.cyd_udp_host = self.cyd_client.remote_ip.clone();
                            self.save_ui_prefs();
                        }
                    });
                }
            });

            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                RichText::new("顯示與聲音偏好、配對碼")
                    .size(12.0)
                    .color(Palette::FG),
            )
            .default_open(false)
            .show(ui, |ui| {
                self.render_cyd_prefs_editor(ui);
            });

            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                RichText::new("實戰頁要顯示哪些資訊")
                    .size(12.0)
                    .color(Palette::FG),
            )
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                self.render_cyd_tiles_editor(ui);
            });

            if !self.cyd_hint.is_empty() {
                ui.add_space(2.0);
                ui.label(RichText::new(&self.cyd_hint).size(11.5).color(Palette::CYAN));
            } else if !self.cyd_scanner.status.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(&self.cyd_scanner.status)
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                );
            }
        });
        // 選 S3 時放在「S3 小螢幕」分頁
        if self.board_s31 && self.cyd_mode != CydLinkMode::Off {
            ui.add_space(10.0);
            self.render_combat_summary(ui);
        }
    }

    /// 分頁：戰鬥參數（存在設定檔裡，跟板子無關）
    fn render_combat_params(&mut self, ui: &mut egui::Ui) {
        // 若使用者切換了角色設定檔，自動把參數編輯草稿同步至新角色
        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }

        section(ui, "戰鬥參數", |ui| {
            ui.label(
                RichText::new(format!(
                    "正在改「{}」的設定。改完要按最下面的「儲存」，會先自動備份。",
                    if self.settings_draft_profile.is_empty() {
                        "—"
                    } else {
                        &self.settings_draft_profile
                    }
                ))
                .size(11.5)
                .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);

            // 分區 1：三大安全防護
            egui::CollapsingHeader::new(
                RichText::new("安全防護（心跳／角色身分／施法防打斷）")
                    .size(12.5)
                    .strong()
                    .color(Palette::FG),
            )
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.heartbeat_guard.enabled, "啟用心跳監控");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.y).range(-100000..=100000));
                    if ui.button("抓點").on_hover_text("點擊後切回遊戲按 F8 抓取心跳色塊座標").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::Heartbeat);
                    }
                    ui.label("容差:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.tolerance).range(0..=100));
                    ui.label("逾時(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.timeout_ms).range(100..=5000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.identity_guard.enabled, "啟用角色身分比對");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.y).range(-100000..=100000));
                    if ui.button("抓點").on_hover_text("點擊後切回遊戲按 F8 抓取角色身分色條起點").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::Identity);
                    }
                    ui.label("容差:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.tolerance).range(0..=42));
                    ui.label("確認次數:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.confirm_reads).range(1..=10));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.cast_guard.enabled, "啟用施法防打斷");
                    egui::ComboBox::from_id_salt("cast_guard_mode_cb")
                        .selected_text(crate::zh::cast_mode(&self.settings_draft.cast_guard.mode))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for m in ["dark", "brightness", "color"] {
                                ui.selectable_value(
                                    &mut self.settings_draft.cast_guard.mode,
                                    m.to_owned(),
                                    crate::zh::cast_mode(m),
                                );
                            }
                        });
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.y).range(-100000..=100000));
                    if ui.button("抓點").on_hover_text("點擊後切回遊戲按 F8 抓取施法防打斷座標與顏色").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::CastGuard);
                    }
                    ui.label("門檻:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.threshold).range(0..=255));
                    ui.label("穿插鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.cast_guard.allow_keys)
                            .desired_width(64.0)
                            .hint_text("如 2,5"),
                    );
                });
            });

            // 分區 2：五大進階戰術
            egui::CollapsingHeader::new(
                RichText::new("進階戰術（緊急反射／優先驅散／王戰順位／獵人印記）")
                    .size(12.5)
                    .strong()
                    .color(Palette::FG),
            )
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.reflex_guard.lowhp_enabled, "低血保命");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.reflex_guard.lowhp_key)
                            .desired_width(48.0),
                    );
                    Self::render_hotkey_capture_btn(
                        ui,
                        &mut self.hotkey_capture_slot,
                        &mut self.hotkey_capture_hint,
                        "settings_lowhp_key",
                        &mut self.settings_draft.reflex_guard.lowhp_key,
                    );
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.reflex_guard.lowhp_cooldown_ms).range(200..=30000));
                    ui.separator();
                    ui.checkbox(&mut self.settings_draft.reflex_guard.interrupt_enabled, "自動斷法");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.reflex_guard.interrupt_key)
                            .desired_width(48.0),
                    );
                    Self::render_hotkey_capture_btn(
                        ui,
                        &mut self.hotkey_capture_slot,
                        &mut self.hotkey_capture_hint,
                        "settings_interrupt_key",
                        &mut self.settings_draft.reflex_guard.interrupt_key,
                    );
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.reflex_guard.interrupt_cooldown_ms).range(200..=30000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.dispel_guard.enabled, "優先驅散");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.dispel_guard.key)
                            .desired_width(48.0),
                    );
                    Self::render_hotkey_capture_btn(
                        ui,
                        &mut self.hotkey_capture_slot,
                        &mut self.hotkey_capture_hint,
                        "settings_dispel_key",
                        &mut self.settings_draft.dispel_guard.key,
                    );
                    if ui.button("抓驅散點").on_hover_text("切回遊戲按 F8 抓取驅散色塊座標與顏色").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::DispelGuard);
                    }
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.dispel_guard.cooldown_ms).range(300..=15000));
                    ui.separator();
                    ui.checkbox(&mut self.settings_draft.boss_priority.enabled, "王戰自動切順位");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.boss_priority.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.boss_priority.y).range(-100000..=100000));
                    if ui.button("抓王戰點").on_hover_text("切回遊戲按 F8 抓取王戰判定色塊座標與顏色").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::BossPriority);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    // 印記模式與偵測方式在下方「🎯 獵人印記與鋒銳射擊節奏」（僅獵人顯示）
                    ui.label("獵人印記鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.hunter_mark.hunter_mark_key)
                            .desired_width(36.0),
                    );
                    Self::render_hotkey_capture_btn(
                        ui,
                        &mut self.hotkey_capture_slot,
                        &mut self.hotkey_capture_hint,
                        "settings_hunter_mark_key",
                        &mut self.settings_draft.hunter_mark.hunter_mark_key,
                    );
                    ui.label("重試(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.hunter_mark.hunter_mark_retry_ms).range(1..=60000));
                    ui.label("上限次數:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.hunter_mark.hunter_mark_max_attempts).range(1..=10));
                });
            });

            // 分區 3：5 人小隊補師與支援
            egui::CollapsingHeader::new(
                RichText::new("小隊補師與隊友支援（策略／血線／按鍵／ROI）")
                    .size(12.5)
                    .strong()
                    .color(Palette::FG),
            )
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.party_support.enabled, "啟用小隊補師／支援");
                    ui.label("策略:");
                    egui::ComboBox::from_id_salt("party_strategy_cb")
                        .selected_text(crate::zh::party_strategy(&self.settings_draft.party_support.strategy))
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            for st in ["holy", "direct_heal", "discipline", "preventive_heal", "ally_utility"] {
                                ui.selectable_value(
                                    &mut self.settings_draft.party_support.strategy,
                                    st.to_owned(),
                                    crate::zh::party_strategy(st),
                                );
                            }
                        });
                    ui.label("急補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.emergency_pct).range(5..=100));
                    ui.label("單補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.heal_pct).range(5..=100));
                    ui.label("群補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.aoe_pct).range(5..=100));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("急補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.emergency_key).desired_width(42.0));
                    ui.label("單補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.heal_key).desired_width(42.0));
                    ui.label("群補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.aoe_key).desired_width(42.0));
                    ui.label("盾/HoT鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.shield_key).desired_width(42.0));
                    ui.label("協助目標鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.party_support.assist_key)
                            .desired_width(48.0)
                            .hint_text("留空停用"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("小隊框架 ROI (left,top,w,h):");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.party_scanner.roi)
                            .desired_width(140.0),
                    );
                    if ui.button("抓左上").on_hover_text("切回遊戲將滑鼠移到小隊框架左上角按 F8").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::PartyRoiTopLeft);
                    }
                    if ui.button("抓右下").on_hover_text("切回遊戲將滑鼠移到小隊框架右下角按 F8 自動計算寬高").clicked() {
                        self.arm_settings_f8_pick(SettingsPickTarget::PartyRoiBottomRight);
                    }
                    ui.label("標題列(px):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_scanner.header_px).range(0..=120));
                    ui.label("指定槽位(0=自動):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.support_slot).range(0..=5));
                });
                if !self.hotkey_capture_hint.is_empty() {
                    ui.label(RichText::new(&self.hotkey_capture_hint).size(11.5).color(Palette::GOLD));
                }
            });

            self.render_combat_settings_extra(ui);

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        egui::Button::new("儲存")
                            .fill(Palette::GREEN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(e) = self.cs_first_error() {
                        self.settings_save_hint = format!("❌ 存檔中止：{}", e);
                        return;
                    }
                    let Some(cfg_path) = self.loaded_config.source_path.clone() else {
                        self.settings_save_hint = "找不到 python/config.json，無法存檔。".to_owned();
                        return;
                    };
                    let Some(bdir) = backup_directory() else {
                        self.settings_save_hint = "找不到 backups 備份目錄，為確保安全已中止存檔。".to_owned();
                        return;
                    };
                    match save_runtime_settings_safely(
                        &cfg_path,
                        &bdir,
                        &self.settings_draft_profile,
                        &self.settings_draft,
                    ) {
                        Ok(backup_path) => {
                            let bname = backup_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("備份完成");
                            let running_note = if self.vision.is_combat_running() {
                                "（戰鬥循環執行中，重啟循環即可套用新參數）"
                            } else {
                                ""
                            };
                            self.settings_save_hint = format!(
                                "✅ 已驗證並無損存檔！自動備份：{}{}",
                                bname, running_note
                            );
                            self.push_log(format!("[安全存檔] {}", self.settings_save_hint));
                            self.backup_files = list_backups();
                            self.reload_config();
                        }
                        Err(err) => {
                            self.settings_save_hint = format!("❌ 存檔中止：{}", err);
                            self.push_log(format!("[安全存檔失敗] {}", err));
                        }
                    }
                }
                if ui
                    .add(
                        egui::Button::new("放棄修改")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.sync_settings_draft_from_active();
                    self.settings_save_hint = "已還原為目前 config.json 內的設定值。".to_owned();
                }
            });
            if !self.settings_save_hint.is_empty() {
                ui.add_space(4.0);
                let col = if self.settings_save_hint.starts_with('❌') {
                    Palette::RED
                } else {
                    Palette::GREEN
                };
                ui.label(RichText::new(&self.settings_save_hint).size(11.5).color(col));
            }
        });
    }

    /// 分頁：備份與還原
    fn render_backup(&mut self, ui: &mut egui::Ui) {
        section(ui, "備份與還原", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("立即備份").clicked() {
                    if let (Some(src), Some(dir)) =
                        (self.loaded_config.source_path.clone(), self.settings_backup_dir())
                    {
                        // 與 Python 版相同的 .wowbackup.json 格式，兩版都能還原
                        match profile_admin::create_envelope_backup(&src, &dir) {
                            Ok(out) => {
                                self.backup_files = list_backups();
                                self.hardware_hint = format!("已建立備份：{}", out.display());
                                self.push_log(format!("[備份] 已建立 {}", out.display()));
                            }
                            Err(e) => self.hardware_hint = format!("備份失敗：{}", e),
                        }
                    } else {
                        self.hardware_hint = "找不到 python/config.json 來源檔案。".to_owned();
                    }
                }
                if ui.button("重新整理").clicked() {
                    self.backup_files = list_backups();
                }
                if ui
                    .button("開啟備份資料夾")
                    .on_hover_text("使用 Windows 檔案總管打開設定備份資料夾")
                    .clicked()
                {
                    if let Some(dir) = self.settings_backup_dir() {
                        self.open_folder_in_explorer(&dir, "設定備份目錄");
                    }
                }
            });
            ui.add_space(6.0);
            if self.backup_files.is_empty() {
                ui.label(RichText::new("目前備份目錄尚無備份檔。").color(Palette::FG_MUTED));
            } else {
                for p in self.backup_files.iter().take(8) {
                    ui.label(
                        RichText::new(format!("  • {}", p.display()))
                            .size(11.5)
                            .monospace()
                            .color(Palette::FG_MUTED),
                    );
                }
            }
            ui.add_space(8.0);
            self.render_restore_controls(ui);
            self.hardware_note(ui);
        });
        self.render_full_backup(ui);
    }

    /// 完整備份：和 S31「設定備份」同一份清單；新電腦還沒連 S31 時從這裡還原
    fn render_full_backup(&mut self, ui: &mut egui::Ui) {
        section(ui, "完整備份（角色、介面、釣魚、自訂技能表）", |ui| {
            ui.label(RichText::new("每天第一次打開主控台會自動存一份。換電腦：把檔案複製到新電腦的同一個資料夾，幾秒後就會出現在下面。").color(Palette::FG_MUTED));
            ui.label(RichText::new("檔案裡有 S31 的配對碼，不要傳給別人。").color(Palette::FG_MUTED));
            let mut said = None;
            ui.horizontal_wrapped(|ui| {
                if ui.button("馬上備份全部設定").clicked() {
                    said = Some(self.backup_now());
                }
                if ui.button("開啟完整備份資料夾").clicked() {
                    if let Some(dir) = self.full_backup_dir() {
                        let _ = std::fs::create_dir_all(&dir);
                        self.open_folder_in_explorer(&dir, "完整備份資料夾");
                    }
                }
            });
            let items: Vec<_> = self.full_backups().iter().take(8).cloned().collect();
            if items.is_empty() {
                ui.label(RichText::new("還沒有完整備份。").color(Palette::FG_MUTED));
            }
            for i in items {
                ui.horizontal(|ui| {
                    let ask = self.restore_asked(i.stamp);
                    let text = if ask { RichText::new("確定還原？再按一次").color(Palette::GOLD) } else { RichText::new("還原") };
                    if ui.button(text).clicked() {
                        said = self.restore_press(i.stamp).or(said.take());
                    }
                    ui.label(format!("{}　{}", i.when(), i.kind.name()));
                });
            }
            if let Some(m) = said {
                self.push_log(format!("[設定備份] {m}"));
                self.full_backup_hint = m;
            }
            if !self.full_backup_hint.is_empty() {
                ui.label(RichText::new(&self.full_backup_hint).color(Palette::GOLD));
            }
        });
    }

    /// 還原備份（Python／Rust 共用格式＋Rust 自動備份），需按兩次確認
    pub(crate) fn render_restore_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("還原設定：會取代全部 Profile、職業與專精設定；目前設定會先自動備份。")
                .color(Palette::FG_MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("找可以還原的備份").clicked() {
                let mut dirs = Vec::new();
                if let Some(d) = self.settings_backup_dir() {
                    dirs.push(d);
                }
                if let Some(d) = backup_directory() {
                    dirs.push(d);
                }
                self.restore_candidates = profile_admin::list_restorable_backups(&dirs);
                self.restore_pick = 0;
                self.restore_armed = false;
                self.hardware_hint = format!("找到 {} 份備份。", self.restore_candidates.len());
            }
            if !self.restore_candidates.is_empty() {
                let label = |p: &PathBuf| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("backup")
                        .to_owned()
                };
                let prev = self.restore_pick;
                egui::ComboBox::from_id_salt("restore_pick")
                    .width(320.0)
                    .selected_text(label(&self.restore_candidates[self.restore_pick]))
                    .show_ui(ui, |ui| {
                        for (i, p) in self.restore_candidates.iter().enumerate() {
                            ui.selectable_value(&mut self.restore_pick, i, label(p));
                        }
                    });
                if prev != self.restore_pick {
                    self.restore_armed = false;
                }
                let btn = if self.restore_armed {
                    RichText::new("確定還原？再按一次").color(Palette::GOLD)
                } else {
                    RichText::new("還原選取的備份")
                };
                if ui.button(btn).clicked() {
                    if let Some(reason) = self.config_admin_blocker() {
                        self.hardware_hint = reason.to_owned();
                    } else if !self.restore_armed {
                        match profile_admin::read_backup(&self.restore_candidates[self.restore_pick]) {
                            Ok(_) => self.restore_armed = true,
                            Err(e) => self.hardware_hint = format!("這份備份不能用：{}", e),
                        }
                    } else {
                        self.restore_armed = false;
                        let backup = self.restore_candidates[self.restore_pick].clone();
                        match (self.loaded_config.source_path.clone(), self.settings_backup_dir()) {
                            (Some(cfg), Some(dir)) => {
                                match profile_admin::restore_backup(&cfg, &backup, &dir) {
                                    Ok(safety) => {
                                        self.selected_profile.clear();
                                        self.reload_config();
                                        self.refresh_eab_summary();
                                        self.hardware_hint = format!(
                                            "已還原；監控與 UDP 維持停止。還原前的安全備份：{}",
                                            safety.display()
                                        );
                                        self.push_log(format!("[還原] {}", self.hardware_hint));
                                    }
                                    Err(e) => self.hardware_hint = format!("還原失敗（原設定未變）：{}", e),
                                }
                            }
                            _ => self.hardware_hint = "找不到 python/config.json。".to_owned(),
                        }
                    }
                }
            }
        });
    }

    /// CYD 實戰頁資訊格編輯器：勾選加入、▲▼ 排序、✕ 移除，變更立即存檔並推送到副螢幕
    pub(crate) fn render_cyd_tiles_editor(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let n = self.cyd_tiles.len();
        let layout_hint = if n == 0 {
            "未選任何項目：CYD 會顯示原本的心跳／身分／前景與結算卡片".to_owned()
        } else {
            let rows_cap = if self.cyd_scene_buttons { 4 } else { 5 };
            if n <= rows_cap {
                format!("已選 {} / {} 格 · 單欄寬格（字數多也放得下）", n, cyd_panel::CYD_MAX_TILES)
            } else {
                format!("已選 {} / {} 格 · 自動改為雙欄（每格約 5～6 個中文字）", n, cyd_panel::CYD_MAX_TILES)
            }
        };
        ui.label(RichText::new(layout_hint).size(11.5).color(Palette::FG_MUTED));
        ui.add_space(4.0);

        // 已選項目（顯示順序 = 副螢幕由左到右、由上到下）
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut remove: Option<usize> = None;
        for (i, id) in self.cyd_tiles.iter().enumerate() {
            let Some((name, short, desc)) = cyd_panel::cyd_tile_meta(id) else {
                continue;
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{:>2}.", i + 1)).size(12.0).color(Palette::FG_MUTED));
                ui.label(RichText::new(name).size(12.5).strong().color(Palette::FG))
                    .on_hover_text(desc);
                ui.label(RichText::new(format!("（螢幕標籤：{}）", short)).size(11.0).color(Palette::FG_MUTED));
                if ui.add_enabled(i > 0, egui::Button::new("▲").small()).clicked() {
                    move_up = Some(i);
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("▼").small()).clicked() {
                    move_down = Some(i);
                }
                if ui.small_button("移除").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = move_up {
            self.cyd_tiles.swap(i, i - 1);
            changed = true;
        }
        if let Some(i) = move_down {
            self.cyd_tiles.swap(i, i + 1);
            changed = true;
        }
        if let Some(i) = remove {
            self.cyd_tiles.remove(i);
            changed = true;
        }

        // 可加入的項目
        ui.add_space(4.0);
        ui.label(RichText::new("點選加入：").size(12.0).color(Palette::FG_MUTED));
        let full = self.cyd_tiles.len() >= cyd_panel::CYD_MAX_TILES;
        ui.horizontal_wrapped(|ui| {
            for (id, name, _short, desc) in cyd_panel::CYD_TILE_CATALOG {
                if self.cyd_tiles.iter().any(|x| x == id) {
                    continue;
                }
                if ui
                    .add_enabled(!full, egui::Button::new(format!("＋ {}", name)).small())
                    .on_hover_text(*desc)
                    .clicked()
                {
                    self.cyd_tiles.push((*id).to_owned());
                    changed = true;
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.cyd_scene_buttons, "顯示「單刷／副本／木樁」場景切換鈕")
                .on_hover_text("關閉後右側資訊格可多出一列（最多 10 格）")
                .changed()
            {
                changed = true;
            }
            if ui.button("恢復預設項目").clicked() {
                self.cyd_tiles = cyd_panel::default_cyd_tile_ids();
                self.cyd_scene_buttons = true;
                changed = true;
            }
            if ui.button("清空（用原本版面）").clicked() {
                self.cyd_tiles.clear();
                changed = true;
            }
        });

        if changed {
            self.cyd_tiles = cyd_panel::normalize_cyd_tile_ids(&self.cyd_tiles);
            self.save_ui_prefs();
        }
    }

    /// CYD 副螢幕偏好：變更立即存檔並推送（未連線時下次連線自動套用）
    pub(crate) fn render_cyd_prefs_editor(&mut self, ui: &mut egui::Ui) {
        let mut cfg_changed = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("色階模式：").size(12.0).color(Palette::FG_MUTED));
            for g in 0..4u8 {
                if pill_choice(ui, self.cyd_gamma == g, &format!("{}", g)).clicked() && self.cyd_gamma != g {
                    self.cyd_gamma = g;
                    self.push_cyd_gamma();
                }
            }
            ui.label(
                RichText::new("（字太淡、洗白時逐一試試；副螢幕「系統」頁也能切換）")
                    .size(11.0)
                    .color(Palette::FG_MUTED),
            );
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("閒置畫面：").size(12.0).color(Palette::FG_MUTED));
            for (i, lbl) in cyd_panel::CYD_IDLE_SCREEN_LABELS.iter().enumerate() {
                let i = i as u8;
                if pill_choice(ui, self.cyd_idle_screen == i, lbl).clicked() && self.cyd_idle_screen != i {
                    self.cyd_idle_screen = i;
                    cfg_changed = true;
                }
            }
        });
        if self.board_s31 {
            self.render_idle_times(ui);
        } else {
            ui.label(RichText::new("閒置時間跟「S3 小螢幕」分頁一樣。").size(12.0).color(Palette::FG_MUTED));
        }

        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.cyd_longpress, "防誤觸：未戰鬥時「啟動」需長按 0.5 秒")
                .on_hover_text("停止戰鬥與緊急停止仍然點一下就生效")
                .changed()
            {
                cfg_changed = true;
            }
        });

        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.cyd_sound, "提示音")
                .on_hover_text("需在 CYD 背面 P4 喇叭座接上小喇叭；失聯、身分不符、急停送達、釣魚上鉤會發出提示音")
                .changed()
            {
                cfg_changed = true;
            }
            ui.add_enabled_ui(self.cyd_sound, |ui| {
                let resp = ui.add(egui::Slider::new(&mut self.cyd_volume, 0..=100).text("音量"));
                if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                    cfg_changed = true;
                }
            });
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Wi-Fi 配對碼：").size(12.0).color(Palette::FG_MUTED));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.cyd_pair)
                    .hint_text("6 位數")
                    .char_limit(6)
                    .desired_width(70.0),
            );
            if resp.changed() {
                self.cyd_pair.retain(|c| c.is_ascii_digit());
                if self.cyd_pair.len() == 6 || self.cyd_pair.is_empty() {
                    self.cyd_client.set_pair_key(&self.cyd_pair);
                    self.save_ui_prefs();
                }
            }
            let (txt, col) = if self.cyd_pair.len() == 6 {
                ("已設定", Palette::GREEN)
            } else {
                ("未設定：Wi-Fi 封包會被副螢幕拒收", Palette::GOLD)
            };
            ui.label(RichText::new(txt).size(11.5).color(col));
        });
        ui.label(
            RichText::new("用 USB 連線時會自動取得；只用 Wi-Fi 時，到副螢幕「系統 → 診斷資訊」查看並填入。")
                .size(11.0)
                .color(Palette::FG_MUTED),
        );

        if cfg_changed {
            self.save_ui_prefs();
            self.push_cyd_cfg();
        }
    }

    /// 多機顯示：手機副屏名單（IP＋配對碼），可掃描區網自動加入
    pub(crate) fn render_cyd_phones_editor(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        if ui
            .checkbox(&mut self.cyd_multi, "把戰鬥資訊送到下面的手機")
            .on_hover_text("關閉時手機不會顯示")
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(&mut self.cyd_phone_control, "允許手機遙控主控台")
            .on_hover_text("開啟後，已配對的手機可以連線／中斷 ESP32、切換輸出模式、調整釣魚設定、啟停生活專業節拍器等；只有配對碼正確的手機才能操作")
            .changed()
        {
            self.save_ui_prefs();
        }
        let status = self.cyd_client.phones.status();
        let mut remove: Option<usize> = None;
        for (i, ph) in self.cyd_phones.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                let st = status.iter().find(|s| s.host == ph.host.trim());
                let (dot, col, tip) = match st {
                    Some(s) if s.online() => ("●", Palette::GREEN, format!("{} 在線（App {}）", s.name, s.version)),
                    Some(_) => ("●", Palette::GOLD, "等待回應：確認 App 已開啟、配對碼正確".to_owned()),
                    None => ("○", Palette::FG_MUTED, "未啟用".to_owned()),
                };
                ui.label(RichText::new(dot).color(col)).on_hover_text(tip);
                if ui.checkbox(&mut ph.enabled, "").changed() {
                    changed = true;
                }
                ui.label(RichText::new(format!("{}  {}:{}", ph.name, ph.host, ph.port)).size(12.0));
                let pair_txt = if ph.pair.len() == 6 { "有配對碼" } else { "缺配對碼" };
                ui.label(RichText::new(pair_txt).size(11.0).color(if ph.pair.len() == 6 {
                    Palette::GREEN
                } else {
                    Palette::GOLD
                }));
                if ui.small_button("移除").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.cyd_phones.remove(i);
            changed = true;
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("新增：").size(12.0).color(Palette::FG_MUTED));
            ui.add(egui::TextEdit::singleline(&mut self.cyd_phone_draft.0).hint_text("名稱").desired_width(70.0));
            ui.add(egui::TextEdit::singleline(&mut self.cyd_phone_draft.1).hint_text("手機 IP").desired_width(110.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.cyd_phone_draft.2)
                    .hint_text("配對碼")
                    .char_limit(6)
                    .desired_width(60.0),
            );
            self.cyd_phone_draft.2.retain(|c| c.is_ascii_digit());
            let ok_ip = self.cyd_phone_draft.1.trim().parse::<std::net::IpAddr>().is_ok();
            if ui.add_enabled(ok_ip && self.cyd_phones.len() < 8, egui::Button::new("加入")).clicked() {
                let t = phone_panel::PhoneTarget {
                    name: self.cyd_phone_draft.0.clone(),
                    host: self.cyd_phone_draft.1.trim().to_owned(),
                    pair: self.cyd_phone_draft.2.clone(),
                    ..Default::default()
                }
                .normalized();
                self.cyd_phones.retain(|p| p.host != t.host);
                self.cyd_phones.push(t);
                self.cyd_phone_draft.1.clear();
                self.cyd_phone_draft.2.clear();
                changed = true;
            }
            if ui
                .add_enabled(!self.cyd_scanner.scanning, egui::Button::new("在區網找手機"))
                .on_hover_text("先在手機 App 按「允許配對」，掃描時就能自動帶入配對碼")
                .clicked()
            {
                self.cyd_scanner.start_scan(self.cyd_udp_port);
            }
        });

        let found: Vec<cyd_panel::DiscoveredCyd> = self
            .cyd_scanner
            .devices
            .iter()
            .filter(|d| d.device.contains("Android"))
            .cloned()
            .collect();
        for d in found {
            ui.horizontal_wrapped(|ui| {
                let pair_txt = match &d.pair {
                    Some(_) => "（已帶配對碼）",
                    None => "（未開允許配對，需手動填配對碼）",
                };
                ui.label(RichText::new(format!("找到 {} @ {} {}", d.device, d.ip, pair_txt)).size(11.5));
                let exists = self.cyd_phones.iter().any(|p| p.host == d.ip && p.pair.len() == 6);
                if !exists && ui.small_button("加入此手機").clicked() {
                    let pair = d.pair.clone().unwrap_or_default();
                    if let Some(p) = self.cyd_phones.iter_mut().find(|p| p.host == d.ip) {
                        if !pair.is_empty() {
                            p.pair = pair;
                        }
                    } else {
                        self.cyd_phones.push(
                            phone_panel::PhoneTarget {
                                name: d.device.replace("Android", "").trim().chars().take(12).collect(),
                                host: d.ip.clone(),
                                port: d.port,
                                pair,
                                enabled: true,
                            }
                            .normalized(),
                        );
                    }
                    self.cyd_multi = true;
                    changed = true;
                }
            });
        }

        ui.label(
            RichText::new("手機和電腦要在同一個 Wi-Fi；手機 App 會顯示自己的 IP 與 6 位數配對碼。")
                .size(11.0)
                .color(Palette::FG_MUTED),
        );

        if changed {
            self.save_ui_prefs();
            self.cyd_phones_dirty = true;
        }
    }
}
