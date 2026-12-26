//! 自動釣魚頁的「釣起物品清單」：聊天紀錄拾取統計、CSV 紀錄，與插件拾取色塊即時推到 ESP32 釣魚畫面。

use crate::loot_tracker::{self as lt, ChatLogTailer, LootTally};
use crate::theme::{card_frame, Palette};
use crate::{ControllerApp, Page};
use eframe::egui::{self, RichText};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 最近釣到的留幾件
const RECENT: usize = 30;
/// 收竿後再看這麼久，最後一件才不會漏掉
const TAIL: Duration = Duration::from_secs(20);

/// 釣到的一件
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Caught {
    pub name: String,
    pub qty: u32,
    /// 0 粗糙～5 傳說；從聊天紀錄來的不知道
    pub quality: Option<u8>,
    /// 幾點幾分
    pub at: String,
}

impl Caught {
    /// 「黑口魚 ×2」
    pub fn text(&self) -> String {
        if self.qty > 1 { format!("{} ×{}", self.name, self.qty) } else { self.name.clone() }
    }
}

#[derive(Default)]
pub struct LootState {
    /// 新的在前
    pub(crate) recent: VecDeque<Caught>,
    quality: BTreeMap<String, u8>,
    /// 最近一次在看的時間
    looked: Option<Instant>,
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
    /// 還沒算進今天的
    pub fresh: u32,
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

/// 顯示用統計：聊天紀錄晚幾分鐘才寫，色塊可能漏掉同時撿的，哪邊多就用哪邊
fn shown_rows(tally: &LootTally, strip: &BTreeMap<String, u32>) -> Vec<(String, u32, f64)> {
    if tally.total > 0 && tally.total >= strip.values().sum() {
        return tally.sorted();
    }
    let mut t = LootTally::default();
    for (n, c) in strip {
        t.add(n, *c);
    }
    t.sorted()
}

impl LootState {
    /// 隔了一段沒看：中間撿的不是釣到的，從現在重新看起
    fn rejoin(&mut self) {
        (self.strip_seq, self.strip_blank) = (None, false);
        if let Some(t) = &mut self.tailer {
            t.since = Some(lt::stamp_now());
        }
    }

    fn caught(&mut self, name: &str, qty: u32, quality: Option<u8>) {
        if let Some(q) = quality {
            self.quality.insert(name.to_owned(), q);
        }
        let [_, _, h, m, _] = lt::stamp_now();
        self.recent.push_front(Caught { name: name.to_owned(), qty, quality, at: format!("{h:02}:{m:02}") });
        self.recent.truncate(RECENT);
        self.latest_item = format!("{name} x{qty}");
        self.picked = self.picked.wrapping_add(1);
        self.fresh += qty;
    }

    /// 每一種：（名稱, 幾個, 百分之幾, 品質），多的在前
    pub(crate) fn kinds(&self) -> Vec<(String, u32, f64, Option<u8>)> {
        shown_rows(&self.tally, &self.strip_counts)
            .into_iter()
            .map(|(n, c, p)| {
                let q = self.quality.get(&n).copied();
                (n, c, p, q)
            })
            .collect()
    }

    /// 截圖用
    pub(crate) fn snapshot(&mut self) {
        for (name, qty, q, n) in [("測試鮭魚", 1, 1, 9), ("測試破靴子", 1, 0, 3), ("測試珍珠", 1, 2, 2), ("測試寶箱", 1, 3, 1), ("測試鯛魚", 2, 1, 4), ("測試海藻", 1, 1, 2), ("測試鮭魚", 1, 1, 1)] {
            for _ in 0..n {
                *self.strip_counts.entry(name.to_owned()).or_insert(0) += qty;
                self.caught(name, qty, Some(q));
            }
        }
        self.caught("測試珍珠", 1, Some(2));
    }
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

    /// 在自動釣魚頁或釣魚啟動時（S31 自己開始的也算）輪詢（色塊 0.3 秒、聊天紀錄 0.8 秒，與 Python 相同）。
    /// 戰鬥循環在跑時撿的是怪身上的，不算
    pub(crate) fn poll_loot(&mut self) {
        let now = Instant::now();
        if self.vision.is_combat_running() {
            self.loot.looked = None;
            return;
        }
        let gone = self.loot.looked.is_none_or(|t| now.duration_since(t) > TAIL);
        if self.active_page == Page::Fishing || self.panel_fishing() {
            if gone {
                self.loot_tailer();
                self.loot.rejoin();
            }
            self.loot.looked = Some(now);
        } else if gone {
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
        self.loot.caught(&loot.name, qty, Some(loot.quality));
        {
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
        // 看得到色塊時由色塊寫 CSV，避免同一件記兩次
        if self.loot.strip_seen {
            return;
        }
        if let Err(e) = lt::append_loot_csv(&self.loot_csv_path(), &rows) {
            self.loot.status = format!("拾取 CSV 寫入失敗：{e}");
        }
        for l in logs {
            self.push_log(l);
        }
        for (name, qty) in &items {
            self.loot.caught(name, *qty, None);
        }
        if let Some((name, qty)) = items.last() {
            let total = self.loot.tally.counts.get(name).copied().unwrap_or(0);
            self.send_lcd_quiet(&lt::loot_command(name, *qty, None, total));
            self.send_lcd_quiet(&lt::loot_big_command(name, *qty, None));
        }
    }

    /// 手機專屬：拾取統計（有聊天紀錄用聊天紀錄，否則用插件色塊累計）
    pub(crate) fn loot_phone_payload(&self) -> serde_json::Value {
        let src = if self.loot.strip_seen { "strip" } else { "chat" };
        let kinds = self.loot.kinds();
        let rows: Vec<(String, u32)> = kinds.iter().map(|k| (k.0.clone(), k.1)).collect();
        let mut v = lt::cmd_phone_loot(src, &rows, &self.loot.latest_item);
        // 品質；-1＝不知道。舊的手機 App 看不懂就不理它
        let code = |q: Option<u8>| q.map_or(-1, i32::from);
        v["q"] = kinds.iter().take(40).map(|k| code(k.3)).collect::<Vec<_>>().into();
        v["r"] = self.loot.recent.iter().map(|c| serde_json::json!([c.text(), code(c.quality), c.at])).collect::<Vec<_>>().into();
        v
    }

    pub(crate) fn clear_loot(&mut self) {
        self.loot.tally.clear();
        self.loot.strip_counts.clear();
        self.loot.latest_item.clear();
        self.loot.recent.clear();
        // 清空前釣到的可能晚點才寫進聊天紀錄
        if let Some(t) = &mut self.loot.tailer {
            t.since = Some(lt::stamp_now());
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_chat_lines_never_shrink_the_list() {
        let mut l = LootState::default();
        for _ in 0..3 {
            *l.strip_counts.entry("黑口魚".into()).or_insert(0) += 1;
            l.caught("黑口魚", 1, Some(1));
        }
        l.tally.add("黑口魚", 1);
        assert_eq!(l.kinds(), [("黑口魚".to_owned(), 3, 100.0, Some(1))], "聊天紀錄才寫到一半");
        l.tally.add("黑口魚", 2);
        l.tally.add("鐵鑰匙", 1);
        assert_eq!(l.kinds().len(), 2, "聊天紀錄追上了，連同時撿的都有");
        assert_eq!((l.recent.len(), l.picked), (3, 3));
        l.caught("鯛魚", 2, None);
        assert_eq!(l.recent[0].text(), "鯛魚 ×2");
    }

    #[test]
    fn things_from_before_are_not_a_catch() {
        let mut l = LootState { strip_seq: Some(4), strip_blank: true, tailer: Some(ChatLogTailer::new("沒有這個檔".into())), ..Default::default() };
        l.rejoin();
        assert_eq!((l.strip_seq, l.strip_blank), (None, false), "畫面上那一件是舊的");
        assert!(l.tailer.unwrap().since.is_some());
    }
}
