//! 自動釣魚頁的「釣起物品清單」：聊天紀錄拾取統計、CSV 紀錄，與插件拾取色塊即時推到 ESP32 釣魚畫面。

use crate::loot_tracker::{self as lt, ChatLogTailer, LootTally};
use crate::theme::{card_frame, Palette};
use crate::{ControllerApp, Page};
use eframe::egui::{self, RichText};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct LootState {
    tailer: Option<ChatLogTailer>,
    path_text: String,
    tally: LootTally,
    strip_counts: BTreeMap<String, u32>,
    strip_seen: bool,
    strip_seq: Option<u8>,
    /// 看得到身分色塊、但還沒有拾取色塊：代表接下來出現的第一筆就是新的
    strip_blank: bool,
    /// 累計拾取次數
    pub picked: u32,
    last_log_poll: Option<Instant>,
    last_strip_poll: Option<Instant>,
    pub latest_item: String,
    pub status: String,
}

fn due(last: &mut Option<Instant>, every: Duration) -> bool {
    let now = Instant::now();
    if last.is_some_and(|t| now.duration_since(t) < every) {
        return false;
    }
    *last = Some(now);
    true
}

fn loot_timestamp() -> String {
    let (y, mo, d, h, mi, s) = crate::class_logic::local_now();
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}")
}

/// 顯示用統計：有聊天紀錄用聊天紀錄，否則用插件色塊累計
fn shown_rows(tally: &LootTally, strip: &BTreeMap<String, u32>) -> Vec<(String, u32, f64)> {
    if tally.total > 0 {
        return tally.sorted();
    }
    let mut t = LootTally::default();
    for (n, c) in strip {
        t.add(n, *c);
    }
    t.sorted()
}

impl ControllerApp {
    fn loot_csv_path(&self) -> PathBuf {
        let base = self.loaded_config.source_path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
        base.join("fishing_debug").join("uac_fishing_loot.csv")
    }

    fn loot_tailer(&mut self) -> &mut ChatLogTailer {
        if self.loot.tailer.is_none() {
            let p = lt::guess_chatlog_path();
            self.loot.path_text = p.display().to_string();
            self.loot.tailer = Some(ChatLogTailer::new(p));
        }
        self.loot.tailer.as_mut().expect("剛建立")
    }

    fn send_lcd_quiet(&mut self, cmd: &serde_json::Value) {
        if self.transport.is_open() {
            let _ = self.transport.send_command(cmd, "LCD 釣魚拾取");
        }
    }

    /// 在自動釣魚頁或 ESP32 釣魚啟動時輪詢（色塊 0.3 秒、聊天紀錄 0.8 秒，與 Python 相同）
    pub(crate) fn poll_loot(&mut self) {
        if self.active_page != Page::Fishing && !self.fishing_telemetry.armed {
            return;
        }
        if due(&mut self.loot.last_strip_poll, Duration::from_millis(300)) {
            self.poll_loot_strip();
        }
        if due(&mut self.loot.last_log_poll, Duration::from_millis(800)) {
            self.poll_loot_log();
        }
    }

    fn poll_loot_strip(&mut self) {
        let Some(sum) = self.active_profile_summary() else { return };
        let g = sum.identity_guard;
        let Some(loot) = lt::read_strip_loot(g.x, g.y, g.tolerance) else {
            if self.loot.strip_seq.is_none() && !self.loot.strip_blank {
                self.loot.strip_blank = self.read_live_character().is_some();
            }
            return;
        };
        self.loot.strip_seen = true;
        match self.loot.strip_seq {
            None if !self.loot.strip_blank => {
                // 開啟時畫面上的是舊拾取，不重複顯示
                self.loot.strip_seq = Some(loot.seq);
                return;
            }
            Some(s) if s == loot.seq => return,
            _ => self.loot.strip_seq = Some(loot.seq),
        }
        let qty = loot.qty.max(1);
        let total = {
            let c = self.loot.strip_counts.entry(loot.name.clone()).or_insert(0);
            *c += qty;
            *c
        };
        self.loot.latest_item = format!("{} x{qty}", loot.name);
        self.loot.picked = self.loot.picked.wrapping_add(1);
        // 有聊天紀錄時由聊天紀錄寫 CSV，避免同一件記兩次
        if self.loot.tally.total == 0 {
            let all: u32 = self.loot.strip_counts.values().sum();
            let row = (loot_timestamp(), loot.name.clone(), qty, total, all);
            if let Err(e) = lt::append_loot_csv(&self.loot_csv_path(), &[row]) {
                self.loot.status = format!("拾取 CSV 寫入失敗：{e}");
            }
        }
        self.send_lcd_quiet(&lt::loot_command(&loot.name, qty, Some(loot.quality), total));
        self.send_lcd_quiet(&lt::loot_big_command(&loot.name, qty, Some(loot.quality)));
        self.push_log(format!("🎣 即時拾取：{} x{qty}", loot.name));
    }

    fn poll_loot_log(&mut self) {
        let items = self.loot_tailer().poll_new_loot();
        if items.is_empty() {
            return;
        }
        let ts = loot_timestamp();
        let mut rows = Vec::new();
        let mut logs = Vec::new();
        for (name, qty) in &items {
            let c = self.loot.tally.add(name, *qty);
            rows.push((ts.clone(), name.clone(), *qty, c, self.loot.tally.total));
            logs.push(format!("🎣 拾取：{name} x{qty} (累計 {c})"));
        }
        if let Err(e) = lt::append_loot_csv(&self.loot_csv_path(), &rows) {
            self.loot.status = format!("拾取 CSV 寫入失敗：{e}");
        }
        for l in logs {
            self.push_log(l);
        }
        // 有插件即時色塊時以色塊為準（聊天紀錄寫入較慢，避免蓋掉新資料）
        if !self.loot.strip_seen {
            if let Some((name, qty)) = items.last() {
                self.loot.latest_item = format!("{name} x{qty}");
                self.loot.picked = self.loot.picked.wrapping_add(1);
                let total = self.loot.tally.counts.get(name).copied().unwrap_or(0);
                self.send_lcd_quiet(&lt::loot_command(name, *qty, None, total));
                self.send_lcd_quiet(&lt::loot_big_command(name, *qty, None));
            }
        }
    }

    /// 手機專屬：拾取統計（有聊天紀錄用聊天紀錄，否則用插件色塊累計）
    pub(crate) fn loot_phone_payload(&self) -> serde_json::Value {
        let src = if self.loot.tally.total > 0 { "chat" } else { "strip" };
        let rows: Vec<(String, u32)> =
            shown_rows(&self.loot.tally, &self.loot.strip_counts).into_iter().map(|(n, c, _)| (n, c)).collect();
        lt::cmd_phone_loot(src, &rows, &self.loot.latest_item)
    }

    pub(crate) fn clear_loot(&mut self) {
        self.loot.tally.clear();
        self.loot.strip_counts.clear();
        self.loot.latest_item.clear();
        self.send_lcd_quiet(&lt::loot_command("", 1, None, 0));
    }

    pub(crate) fn render_loot_card(&mut self, ui: &mut egui::Ui) {
        self.loot_tailer();
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("🎣 釣起物品清單（需遊戲內輸入 /chatlog）").size(14.0).strong().color(Palette::FG));
                let exists = self.loot.tailer.as_ref().is_some_and(ChatLogTailer::exists);
                let st = if exists { format!("監聽中｜共 {} 件", self.loot.tally.total) } else { "待遊戲輸入 /chatlog".to_owned() };
                ui.label(RichText::new(st).color(Palette::CYAN));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("WoWChatLog.txt：");
                let r = ui.add(egui::TextEdit::singleline(&mut self.loot.path_text).desired_width(360.0));
                if r.lost_focus() && !self.loot.path_text.trim().is_empty() {
                    let p = PathBuf::from(self.loot.path_text.trim());
                    if self.loot.tailer.as_ref().map(|t| &t.path) != Some(&p) {
                        self.loot_tailer().set_path(p.clone());
                        self.push_log(format!("已指定戰利品日誌：{}", p.display()));
                    }
                }
                if ui.button("自動尋找").clicked() {
                    let p = lt::guess_chatlog_path();
                    self.loot.path_text = p.display().to_string();
                    self.loot_tailer().set_path(p);
                }
                if ui.button("載入歷史").clicked() {
                    let items = self.loot_tailer().read_all_loot();
                    self.loot.tally.clear();
                    for (n, q) in &items {
                        self.loot.tally.add(n, *q);
                    }
                    let msg = format!("已從 Log 載入歷史拾取：共 {} 件（{} 種）", self.loot.tally.total, self.loot.tally.counts.len());
                    self.push_log(msg.clone());
                    self.loot.status = msg;
                }
                if ui.button("清空清單").clicked() {
                    self.clear_loot();
                    self.loot.status = "已清空拾取清單（ESP32 釣魚畫面的拾取行也一併清掉）。".into();
                }
            });
            ui.add_space(4.0);
            let rows = shown_rows(&self.loot.tally, &self.loot.strip_counts);
            if rows.is_empty() {
                ui.label(RichText::new("尚無拾取紀錄。插件拾取色塊（v4.3.1）會即時推到 ESP32 釣魚畫面；聊天紀錄則用來統計。").size(11.5).color(Palette::FG_MUTED));
            } else {
                egui::ScrollArea::vertical().id_salt("loot_rows").max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("loot_grid").striped(true).num_columns(3).min_col_width(60.0).show(ui, |ui| {
                        ui.label(RichText::new("物品名稱").strong());
                        ui.label(RichText::new("數量").strong());
                        ui.label(RichText::new("佔比").strong());
                        ui.end_row();
                        for (name, cnt, pct) in rows {
                            ui.label(name);
                            ui.label(cnt.to_string());
                            ui.label(format!("{pct:.1}%"));
                            ui.end_row();
                        }
                    });
                });
            }
            if !self.loot.status.is_empty() {
                ui.label(RichText::new(&self.loot.status).size(11.5).color(Palette::FG_MUTED));
            }
        });
    }
}
