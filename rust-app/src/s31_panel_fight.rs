//! S31 的「戰鬥畫面」：剛按的技能、這一場打了多久、按了幾次；沒在送按鍵時直接寫原因。
//!
//! 遊戲只在脫戰後才給傷害數字，所以傷害只有上一場的。

use super::{cell, Act, Cell, Look, CHECK, COOL, REPORT};
use crate::cast_report::{reason_text, CastView};
use crate::config::ColorNode;
use crate::s31_hits::Hit;
use crate::safety_guards::{HeartbeatState, IdentityState};
use crate::transport::OutputMode;
use crate::vision::{self, VisionSnapshot};
use crate::{ConnState, ControllerApp};
use eframe::egui::{self, Color32, RichText};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant, SystemTime};

/// 目標死掉到找到下一隻，中間隔這麼久以內算同一場
const GAP: Duration = Duration::from_secs(5);
/// 這麼久沒送按鍵就開始說明原因
const QUIET: Duration = Duration::from_millis(2500);
/// 燈連續亮這麼多次（每秒看一次）才算真的亮著
const LIT: u8 = 3;
/// 按了這麼多次、插件一次都沒看到放出來，多半是鍵位和遊戲裡不一樣
const MUTE: u32 = 15;
/// 沒放出來的原因留在畫面上多久
const SAY_BAD: Duration = Duration::from_millis(2500);
/// 按下終結技後整塊亮多久；畫面最快 0.45 秒換一張，太短會看不到
const FLASH: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub struct FightWatch {
    start: Option<Instant>,
    /// 最近一次還在打的時間
    last: Option<Instant>,
    keys: u32,
    /// 最近送出的按鍵：（技能格或動作, 按鍵, 時間）
    sent: VecDeque<(String, String, Instant)>,
    /// 上一場傷害：（總量, 每秒, 秒數）；None＝遊戲沒給
    damage: Option<Option<(u64, f64, f64)>>,
    polled: Option<Instant>,
    loaded: Option<(String, Option<SystemTime>)>,
    names: HashMap<String, String>,
    /// 遊戲快捷列上的技能名稱，設定檔沒寫時用
    pub(super) game: HashMap<String, String>,
    /// 設定檔裡關掉的第一排技能格
    off: Vec<(String, ColorNode)>,
    lit: HashMap<String, u8>,
    told: bool,
    /// 上次看到的沒放出來次數
    bad: [u32; crate::cast_report::REASONS + 1],
    /// 這次循環各技能格按了幾次
    tried: HashMap<String, u32>,
    pub(super) log: super::report::FightLog,
    class: String,
}

impl FightWatch {
    /// 戰鬥循環重新開始
    pub(crate) fn begin(&mut self) {
        self.finish();
        let (damage, log, game) = (self.damage.take(), std::mem::take(&mut self.log), std::mem::take(&mut self.game));
        *self = Self { damage, log, game, ..Self::default() };
    }

    /// 戰鬥循環停了：打到一半的也記下來
    pub(crate) fn finish(&mut self) {
        self.log.close(self.last);
    }

    pub(crate) fn died(&mut self) {
        self.log.died();
    }

    /// 剛按的技能：（名稱, 種類, 要不要亮起來）
    fn latest(&self, now: Instant) -> Option<(String, Hit, bool)> {
        let k = self.sent.back()?;
        let name = self.label(&k.0);
        let hit = Hit::of(&name);
        Some((name, hit, hit == Hit::Finish && now.saturating_duration_since(k.2) < FLASH))
    }

    fn touch(&mut self, at: Instant) {
        if self.last.is_none_or(|t| at.saturating_duration_since(t) > GAP) {
            self.log.close(self.last);
            self.log.begin(at);
            (self.start, self.keys) = (Some(at), 0);
        }
        self.last = self.last.max(Some(at));
    }

    pub(crate) fn combat(&mut self, on: bool, now: Instant) {
        if on {
            self.touch(now);
        } else if self.last.is_some_and(|t| now.saturating_duration_since(t) > GAP) {
            self.log.close(self.last);
        }
        self.log.combat(on);
    }

    pub(crate) fn key(&mut self, name: &str, key: &str, at: Instant) {
        self.touch(at);
        self.keys += 1;
        self.log.key(self.label(name), at);
        *self.tried.entry(name.to_owned()).or_insert(0) += 1;
        self.sent.push_back((name.to_owned(), key.to_owned(), at));
        if self.sent.len() > 6 {
            self.sent.pop_front();
        }
    }

    /// 插件回報的結果：沒放出來的原因記進這一場
    pub(super) fn cast(&mut self, v: &CastView) {
        for (r, (n, old)) in v.bad.iter().zip(&mut self.bad).enumerate() {
            // 循環重新開始時會從 0 算起
            let new = if n >= old { n - *old } else { *n };
            *old = *n;
            if new > 0 {
                self.log.bad(r as u8, new);
            }
        }
        if v.live && v.good >= 5 {
            let mute: Vec<_> = self.tried.iter().filter(|(k, n)| k.starts_with("Skill_") && **n >= MUTE && !v.slots.contains(*k)).map(|(k, _)| self.label(k)).collect();
            self.log.mute(mute);
        }
    }

    pub(crate) fn damage(&mut self, d: &crate::damage_strip::DamageSummary) {
        self.log.damage(d, &self.class);
        self.damage = Some(d.readable.then(|| (d.total, d.dps.unwrap_or(0.0), d.duration_s)));
    }

    fn quiet(&self) -> bool {
        self.sent.back().is_none_or(|k| k.2.elapsed() > QUIET)
    }

    fn see(&mut self, name: &str, on: bool) {
        let n = self.lit.entry(name.to_owned()).or_insert(0);
        *n = if on { n.saturating_add(1) } else { 0 };
    }

    /// 遊戲裡亮著、設定檔卻沒開的技能格
    fn lit_off(&self) -> Vec<String> {
        self.off.iter().filter(|(n, _)| self.lit.get(n).is_some_and(|c| *c >= LIT)).map(|(n, _)| n.clone()).collect()
    }

    /// 這一格在設定檔裡是關著的
    pub(super) fn is_off(&self, name: &str) -> bool {
        self.off.iter().any(|(n, _)| n == name)
    }

    pub(crate) fn label(&self, name: &str) -> String {
        let own = self.names.get(name).map(|n| crate::class_logic::base_name(n)).filter(|n| !n.is_empty());
        own.or_else(|| self.game.get(name).cloned()).unwrap_or_else(|| match name.strip_prefix("Skill_") {
            Some(k) => format!("{} 號技能", k.replace('S', "Shift+")),
            None => super::plain(name),
        })
    }
}

/// 戰鬥畫面上面那一塊
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct FightTop {
    pub head: String,
    /// 正在送按鍵
    pub good: bool,
    /// 大字上面那一行，例如「剛按的技能」
    pub label: String,
    pub skill: String,
    /// 剛按的是哪一種技能
    pub hit: Hit,
    /// 終結技剛按下去，整塊亮起來
    pub flash: bool,
    /// 還沒按過
    pub quiet: bool,
    /// 之前按的技能名稱，新的在前
    pub recent: Vec<(String, Hit)>,
    /// （說明, 數值）
    pub info: Vec<(String, String)>,
}

/// 沒送按鍵的原因：（大字, 說明, 要不要用黃字）
pub(super) struct State<'a> {
    pub dry: bool,
    pub conn: ConnState,
    /// S31 在副屏模式，不會送按鍵
    pub side_mode: bool,
    pub paused: bool,
    pub quiet: bool,
    pub lit_off: &'a [String],
    /// 放不出來、先跳過的技能名稱
    pub skipped: &'a [String],
    pub snap: &'a VisionSnapshot,
}

pub(super) fn why(s: &State) -> (String, String, bool) {
    let say = |a: &str, b: &str| (a.to_owned(), b.to_owned(), true);
    let g = &s.snap.safety;
    if s.paused {
        return say("已暫停", "按「繼續送鍵」就會繼續");
    }
    if !s.dry && s.conn == ConnState::Idle {
        return say("沒有送按鍵", "按鍵沒有連線，請到「控制台」按「連線」");
    }
    if !s.dry && s.conn == ConnState::Waiting {
        return say("沒有送按鍵", "板子還沒有回覆，請看一下 Wi-Fi 與電源");
    }
    if !s.dry && s.side_mode {
        return say("沒有送按鍵", "S31 在副屏模式，切到遊戲模式才會送按鍵");
    }
    if g.foreground_guard_enabled && !g.foreground_ok {
        return say("沒有送按鍵", "魔獸不在最前面，點一下遊戲視窗就會繼續");
    }
    if matches!(g.heartbeat_state, HeartbeatState::Lost | HeartbeatState::Waiting) {
        return say("沒有送按鍵", "抓不到遊戲裡的插件色塊，正在自動重新找座標");
    }
    if g.identity_state == IdentityState::Mismatch {
        return (("沒有送按鍵").to_owned(), format!("遊戲裡的角色（{}）和設定檔不同，請先停止再換設定檔", g.identity_summary), true);
    }
    // 能量不夠很平常，不用說
    if let Some((r, _)) = s.snap.cast.last_bad.filter(|(r, at)| !matches!(r, 0 | 6) && at.elapsed() < SAY_BAD) {
        return ("放不出來".to_owned(), reason_text(r).1.to_owned(), true);
    }
    if !s.quiet && !s.skipped.is_empty() {
        return ("正在送按鍵".to_owned(), format!("「{}」一直放不出來，先按別的", s.skipped.join("」「")), false);
    }
    if !s.quiet {
        return ("正在送按鍵".to_owned(), if s.dry { "模擬模式，沒有真的按下去".to_owned() } else { String::new() }, false);
    }
    let d = s.snap.decision.as_ref();
    if d.is_none_or(|d| !d.node_target) {
        return ("等待目標".to_owned(), "選一個敵人就會開始".to_owned(), false);
    }
    if d.is_some_and(|d| !d.skill_gate) {
        return ("等你開打".to_owned(), "設定是第一下自己打，進入戰鬥後就會接手".to_owned(), false);
    }
    if !s.lit_off.is_empty() {
        return ("沒有送按鍵".to_owned(), format!("「{}」亮了，但設定檔沒開", s.lit_off.join("」「")), true);
    }
    if g.cast_guard_active {
        return ("施法中".to_owned(), "等施法結束，免得打斷".to_owned(), false);
    }
    ("等技能亮起".to_owned(), "可能在等冷卻、能量，或離目標太遠".to_owned(), false)
}

/// 原因按一下就能解決的，給一個按鈕：（名稱, 說明, 動作）
pub(super) fn remedy(s: &State) -> Option<(&'static str, &'static str, Act)> {
    let g = &s.snap.safety;
    if s.paused || s.dry {
        return None;
    }
    if s.conn == ConnState::Idle {
        return Some(("重新連線", "連上就會繼續送按鍵", Act::Connect));
    }
    if s.conn == ConnState::Connected && s.side_mode {
        return Some(("切到遊戲模式", "切過去就會繼續送按鍵", Act::GameMode));
    }
    if g.foreground_guard_enabled && !g.foreground_ok {
        return Some(("叫出魔獸", "把遊戲切到最前面", Act::Wow));
    }
    if s.conn != ConnState::Waiting && matches!(g.heartbeat_state, HeartbeatState::Lost | HeartbeatState::Waiting) {
        return Some(("重新抓座標", "找到後自動重新載入", Act::Locate));
    }
    let odd = s.conn == ConnState::Waiting || g.identity_state == IdentityState::Mismatch;
    odd.then_some(("一鍵檢查", "看是哪裡有問題", Act::Tab(CHECK)))
}

/// 12345 → 12,345
pub(super) fn comma(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 設定檔裡的技能名稱，和關掉的第一排技能格
fn read_nodes(nodes: &serde_json::Value) -> (HashMap<String, String>, Vec<(String, ColorNode)>) {
    let mut names = HashMap::new();
    let mut off = Vec::new();
    for (k, v) in nodes.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("Skill_")) {
        if let Some(n) = v["draft_skill_name"].as_str().filter(|n| !n.is_empty()) {
            names.insert(k.clone(), n.to_owned());
        }
        if k.len() == 7 && v["enabled"] != true {
            if let Ok(mut n) = ColorNode::deserialize(v) {
                if n.coordinate_mode == "desktop_absolute" && n.mode == "color" {
                    n.enabled = true;
                    off.push((k.clone(), n));
                }
            }
        }
    }
    (names, off)
}

impl ControllerApp {
    /// 給手機的技能名稱：剛按的、之前按的（舊的在前）、每一格叫什麼
    pub(crate) fn skill_names(&self, now: &str) -> serde_json::Value {
        let f = &self.fight;
        let slots: serde_json::Map<_, _> = f.game.keys().chain(f.names.keys()).map(|k| (crate::cyd_panel::cyd_skill_label(k), f.label(k).into())).collect();
        let now = if now.starts_with("Skill_") { f.label(now) } else { super::plain(now) };
        let sent: Vec<String> = f.sent.iter().map(|k| f.label(&k.0)).collect();
        // `nh`、`hh`：各是大招還是終結技；舊的手機 App 看不懂就不理它
        serde_json::json!({ "cmd": "names", "nh": Hit::of(&now).code(), "hh": sent.iter().map(|n| Hit::of(n).code()).collect::<Vec<_>>(), "now": now, "h": sent, "m": slots })
    }

    /// 設定檔改過就重讀技能名稱與關掉的技能格
    pub(super) fn load_slots(&mut self) {
        let Some(sum) = self.active_profile_summary() else { return };
        let time = self.loaded_config.source_path.as_ref().and_then(|p| p.metadata().ok()?.modified().ok());
        let now = Some((self.selected_profile.clone(), time));
        if self.fight.loaded == now {
            return;
        }
        let p = self.cl_profile_json();
        let nodes = &p["classes"][sum.selected_class.as_str()]["specs"][sum.selected_spec.as_str()]["nodes"];
        (self.fight.names, self.fight.off) = read_nodes(nodes);
        // 斷法與保命的按鍵由另外的防護在按，不算漏開
        let r = &sum.reflex_guard;
        let used = [(r.interrupt_enabled, &r.interrupt_key), (r.lowhp_enabled, &r.lowhp_key)];
        self.fight.off.retain(|(n, _)| !used.iter().any(|(on, k)| *on && n.strip_prefix("Skill_") == Some(k.as_str())));
        self.fight.lit.clear();
        self.fight.class = sum.selected_class.clone();
        self.fight.loaded = now;
    }

    /// 每秒看一次：設定檔裡關掉的技能格，遊戲裡是不是亮著
    pub(super) fn tick_fight_watch(&mut self) {
        let running = self.vision.is_combat_running();
        if running {
            self.fight.cast(&self.vision.snapshot().cast);
        }
        if !running || self.fight.polled.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.fight.polled = Some(Instant::now());
        self.load_slots();
        let snap = self.vision.snapshot();
        let ok = snap.decision.as_ref().is_some_and(|d| d.skill_gate);
        for (name, n) in self.fight.off.clone() {
            let n = self.on_screen(n);
            let on = ok && vision::capture_row_rgb(n.x, n.y, 1).is_ok_and(|p| p.first().is_some_and(|c| vision::node_matches_pixel(*c, &n)));
            self.fight.see(&name, on);
        }
        let lit = self.fight.lit_off();
        let bad = self.fight.quiet() && !lit.is_empty();
        if bad {
            let slots = lit.iter().map(|n| (n.clone(), self.fight.label(n))).collect();
            self.fight.log.lit(slots);
        }
        if bad && !self.fight.told {
            let names: Vec<_> = lit.iter().map(|n| self.fight.label(n)).collect();
            self.push_log(format!("[戰鬥循環] 遊戲裡「{}」亮了，但設定檔沒開，所以沒有按。", names.join("」「")));
            self.fight.told = true;
        }
    }

    /// 打開遊戲裡亮著、設定檔卻沒開的技能格
    pub(super) fn open_lit_slots(&mut self) -> String {
        let mut lit = self.fight.lit_off();
        if lit.is_empty() {
            // 從戰後報告按的：那一場亮了卻沒開的
            lit = self.fight.log.list.front().map(|f| f.lit.iter().map(|l| l.0.clone()).filter(|n| self.fight.is_off(n)).collect()).unwrap_or_default();
        }
        if lit.is_empty() {
            return "現在沒有亮著卻沒開的技能".to_owned();
        }
        self.fight.told = false;
        self.set_slots(&lit, true)
    }

    /// 打開或關掉第一排的技能格
    pub(super) fn set_slots(&mut self, names: &[String], on: bool) -> String {
        let (Some(sum), Some(cfg), Some(dir)) = (self.active_profile_summary(), self.loaded_config.source_path.clone(), self.settings_backup_dir()) else {
            return "找不到 config.json，無法存檔".to_owned();
        };
        let done = crate::profile_admin::modify_config(&cfg, &dir, |root| {
            crate::class_logic::enable_slots(root, &sum.profile_name, &sum.selected_class, &sum.selected_spec, names, on)
        });
        match done {
            Ok((_, m)) => self.after_tactics_save(m),
            Err(e) => format!("存檔失敗：{e}"),
        }
    }

    /// 主控台首頁也看得到同一個提醒，並能直接打開
    pub(crate) fn render_fight_hint(&mut self, ui: &mut egui::Ui) {
        self.cl_refresh(false);
        let need = self.cl_need().map(|n| format!("{n}，請重新套用職業循環"));
        let lit = if self.vision.is_combat_running() && self.fight.quiet() { self.fight.lit_off() } else { Vec::new() };
        let lost = self.locate.alarm();
        if need.is_none() && lit.is_empty() && lost.is_none() {
            return;
        }
        let gold = |s: String| RichText::new(s).size(13.0).strong().color(crate::theme::Palette::GOLD);
        ui.horizontal_wrapped(|ui| {
            if let Some(m) = lost {
                ui.label(RichText::new(format!("抓不到遊戲色塊，已停止送按鍵：{}", m.text().0)).size(14.0).strong().color(crate::theme::Palette::RED));
                let b = egui::Button::new(RichText::new("重新抓座標").color(Color32::WHITE)).fill(crate::theme::Palette::ACCENT);
                if ui.add_enabled(!self.locate.searching(), b).on_hover_text(m.text().1).clicked() {
                    self.locate_now();
                }
            } else if !lit.is_empty() {
                let names: Vec<_> = lit.iter().map(|n| self.fight.label(n)).collect();
                ui.label(gold(format!("遊戲裡「{}」亮了，但設定檔沒開", names.join("」「"))));
                if ui.button("打開").clicked() {
                    let m = self.open_lit_slots();
                    self.push_log(format!("[戰鬥循環] {m}"));
                }
            } else if let Some(n) = need {
                ui.label(gold(n));
                let ready = !self.vision.is_running();
                let b = egui::Button::new(RichText::new("重新套用").color(Color32::WHITE)).fill(crate::theme::Palette::ACCENT);
                if ui.add_enabled(ready, b).on_disabled_hover_text("請先停止戰鬥循環").clicked() {
                    self.cl_apply();
                }
            }
        });
    }

    /// 截圖用：終結技剛按下去、亮完、大招三種樣子
    pub(super) fn fight_samples(&self) -> [(&'static str, FightTop); 3] {
        [("flash", "剔骨", true), ("finish", "剔骨", false), ("big", "伏擊", false)].map(|(id, name, flash)| {
            let recent = ["邪惡攻擊", "剔骨", "伏擊", "邪惡攻擊"].map(|n| (n.to_owned(), Hit::of(n))).into();
            (id, FightTop { head: "正在送按鍵".to_owned(), good: true, skill: name.to_owned(), hit: Hit::of(name), flash, recent, quiet: false, ..self.fight_page().0 })
        })
    }

    /// 戰鬥畫面：上面的資料、那一行說明、下面的按鈕
    pub(super) fn fight_page(&self) -> (FightTop, (String, bool), Vec<Cell>) {
        let f = &self.fight;
        let snap = self.vision.snapshot();
        let board = self.s31_probe.state();
        let lit = f.lit_off();
        let lit_names: Vec<_> = lit.iter().map(|n| f.label(n)).collect();
        let paused = self.vision.is_paused();
        let skipped: Vec<_> = snap.cast.benched.iter().map(|n| f.label(n)).collect();
        let state = State {
            dry: self.transport.output_mode() == OutputMode::DryRun,
            conn: if self.transport.is_open() { self.conn_state } else { ConnState::Idle },
            side_mode: self.board_s31 && board.alive() && !board.game,
            paused,
            quiet: f.quiet(),
            lit_off: &lit_names,
            skipped: &skipped,
            snap: &snap,
        };
        let (head, mut line, warn) = why(&state);
        let (cool, ready) = self.cool_now();
        // 一切正常、沒話要說時，那一行拿來寫冷卻
        if line.is_empty() && !warn {
            line = cool;
        }
        let busy = snap.decision.as_ref().is_some_and(|d| d.node_combat);
        let aoe = self.vision.is_aoe_active();
        let secs = f.start.zip(f.last).map_or(0, |(a, b)| b.saturating_duration_since(a).as_secs());
        let info = vec![
            ("本場時間".to_owned(), format!("{}:{:02}", secs / 60, secs % 60)),
            ("本場按鍵".to_owned(), format!("{} 次", f.keys)),
        ];
        let need = self.cl_need().is_some();
        let fix = if let Some((label, tip, act)) = remedy(&state) {
            Some(cell(2, 1, label, tip, Look::Ask, act))
        } else if f.quiet() && !lit.is_empty() {
            let k: Vec<_> = lit.iter().map(|n| f.label(n)).collect();
            Some(cell(2, 1, format!("打開{}", k.join("、")), "會存進設定檔，馬上生效", Look::Ask, Act::OpenLit))
        } else if need && self.s31_panel.asked(Act::Reapply) {
            Some(cell(2, 1, "再按一次同步", "會停一下循環，好了再開", Look::Ask, Act::Reapply))
        } else if need {
            Some(cell(2, 1, "等級同步", "有新技能，要按兩次", Look::Ask, Act::Reapply))
        } else if let Some(n) = ready.filter(|_| busy && !self.s31_panel.dummy.running()) {
            // 打的時候還沒有報告可看，換成冷卻
            Some(cell(2, 1, "招式冷卻", if n > 0 { format!("{n} 招好了") } else { "看還要等多久".to_owned() }, Look::Plain, Act::Tab(COOL)))
        } else {
            let test = self.s31_panel.dummy.running();
            let (label, tip) = match f.damage {
                _ if test => ("木樁測試".to_owned(), "回去看現在第幾輪".to_owned()),
                _ if f.log.list.is_empty() => ("戰後報告".to_owned(), "打完一場就有".to_owned()),
                None | Some(None) => ("戰後報告".to_owned(), "看按了哪些技能".to_owned()),
                Some(Some((total, dps, _))) => (format!("上一場傷害 {}", comma(total)), format!("每秒 {}，按這裡看報告", comma(dps as u64))),
            };
            Some(cell(2, 1, label, tip, Look::Plain, Act::Tab(if test { super::DUMMY } else { REPORT })))
        };
        let mut cells = vec![
            cell(0, 2, "停止戰鬥循環", "按一下就停", Look::On, Act::Combat).wide(2),
            if !self.vision.is_combat_running() {
                cell(2, 2, "暫停送鍵", "戰鬥循環沒在跑", Look::Off, Act::Pause)
            } else if paused {
                cell(2, 2, "繼續送鍵", "暫停中", Look::Ask, Act::Pause)
            } else {
                cell(2, 2, "暫停送鍵", "循環照跑，先不按", Look::Plain, Act::Pause)
            },
            cell(0, 3, if aoe { "群怪" } else { "單體" }, if aoe { "按一下換成單體" } else { "按一下換成群怪" }, if aoe { Look::On } else { Look::Plain }, Act::Aoe),
            if self.quest_guide_on {
                cell(1, 3, "任務攻略", "看完會回到這裡", Look::Plain, Act::Guide)
            } else {
                cell(1, 3, "任務攻略", "「點任務顯示攻略」沒有開", Look::Off, Act::Guide)
            },
            cell(2, 3, "控制台", "其他設定", Look::Plain, Act::Tab(0)),
        ];
        cells.extend(fix);
        let (skill, hit, flash) = f.latest(Instant::now()).unwrap_or(("還沒有按".to_owned(), Hit::Plain, false));
        let top = FightTop {
            good: !warn && !f.quiet(),
            head,
            label: "剛按的技能".to_owned(),
            skill,
            hit,
            flash,
            quiet: f.sent.is_empty(),
            recent: f.sent.iter().rev().skip(1).map(|k| f.label(&k.0)).map(|n| (n.clone(), Hit::of(&n))).collect(),
            info,
        };
        (top, (line, warn), cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fighting() -> VisionSnapshot {
        let decision = crate::decision::DecisionSnapshot { node_target: true, node_combat: true, skill_gate: true, ..Default::default() };
        VisionSnapshot { running: true, decision: Some(decision), ..Default::default() }
    }

    fn say(snap: &VisionSnapshot, quiet: bool, lit: &[String], f: impl FnOnce(&mut State)) -> (String, String, bool) {
        let mut s = State { dry: false, conn: ConnState::Connected, side_mode: false, paused: false, quiet, lit_off: lit, skipped: &[], snap };
        f(&mut s);
        why(&s)
    }

    #[test]
    fn says_why_nothing_is_pressed() {
        let mut snap = fighting();
        assert_eq!(say(&snap, false, &[], |_| {}).0, "正在送按鍵");
        let six = ["邪惡攻擊".to_owned()];
        assert_eq!(say(&snap, true, &six, |_| {}).1, "「邪惡攻擊」亮了，但設定檔沒開");
        assert_eq!(say(&snap, false, &six, |_| {}).0, "正在送按鍵", "別的技能還在按就不打擾");
        assert_eq!(say(&snap, true, &[], |_| {}).0, "等技能亮起");
        assert!(say(&snap, true, &[], |s| s.side_mode = true).1.contains("遊戲模式"));
        assert!(say(&snap, true, &[], |s| s.conn = ConnState::Idle).1.contains("連線"));
        assert_eq!(say(&snap, false, &[], |s| s.paused = true).0, "已暫停");
        snap.safety.foreground_guard_enabled = true;
        snap.safety.foreground_ok = false;
        assert!(say(&snap, true, &six, |_| {}).1.contains("最前面"));
        snap = fighting();
        snap.decision.as_mut().unwrap().node_target = false;
        assert_eq!(say(&snap, true, &six, |_| {}).0, "等待目標");
    }

    #[test]
    fn says_why_a_skill_did_not_go_off() {
        let mut snap = fighting();
        snap.cast.last_bad = Some((2, Instant::now()));
        assert_eq!(say(&snap, false, &[], |_| {}), ("放不出來".into(), "轉過去面向敵人".into(), true));
        snap.cast.last_bad = Some((6, Instant::now()));
        assert_eq!(say(&snap, false, &[], |_| {}).0, "正在送按鍵", "能量不夠不用說");
        let skip = ["剔骨".to_owned()];
        let s = State { dry: false, conn: ConnState::Connected, side_mode: false, paused: false, quiet: false, lit_off: &[], skipped: &skip, snap: &snap };
        assert!(why(&s).1.contains("「剔骨」"));
    }

    #[test]
    fn a_button_for_what_can_be_fixed() {
        let mut snap = fighting();
        let act = |snap: &VisionSnapshot, f: fn(&mut State)| {
            let mut s = State { dry: false, conn: ConnState::Connected, side_mode: false, paused: false, quiet: true, lit_off: &[], skipped: &[], snap };
            f(&mut s);
            remedy(&s).map(|r| r.2)
        };
        assert_eq!(act(&snap, |_| {}), None);
        assert_eq!(act(&snap, |s| s.conn = ConnState::Idle), Some(Act::Connect));
        assert_eq!(act(&snap, |s| s.side_mode = true), Some(Act::GameMode));
        snap.safety.foreground_guard_enabled = true;
        snap.safety.foreground_ok = false;
        assert_eq!(act(&snap, |_| {}), Some(Act::Wow));
        assert_eq!(act(&snap, |s| s.paused = true), None);
        snap = fighting();
        snap.safety.heartbeat_state = HeartbeatState::Lost;
        assert_eq!(act(&snap, |_| {}), Some(Act::Locate));
        assert_eq!(act(&snap, |s| s.conn = ConnState::Waiting), Some(Act::Tab(CHECK)));
    }

    #[test]
    fn results_go_into_the_fight() {
        let t = Instant::now();
        let mut f = FightWatch::default();
        f.combat(true, t);
        for i in 0..20 {
            f.key("Skill_3", "3", t + Duration::from_millis(i * 300));
            f.key("Skill_1", "1", t + Duration::from_millis(i * 300 + 100));
        }
        let mut v = CastView { live: true, good: 9, slots: ["Skill_1".to_owned()].into(), ..Default::default() };
        v.bad[1] = 4;
        f.cast(&v);
        f.cast(&v);
        v.bad[1] = 7;
        f.cast(&v);
        v.bad[1] = 2; // 循環重新開始
        f.cast(&v);
        f.finish();
        assert_eq!((f.log.list[0].bad.clone(), f.log.list[0].mute.clone()), (vec![(1, 9)], vec!["3 號技能".to_owned()]));
    }

    #[test]
    fn a_finisher_lights_up_for_a_moment() {
        let t = Instant::now();
        let mut f = FightWatch::default();
        assert_eq!(f.latest(t), None);
        f.names = [("Skill_3", "剔骨"), ("Skill_6", "邪惡攻擊")].map(|(k, n)| (k.to_owned(), n.to_owned())).into();
        f.key("Skill_6", "6", t);
        assert_eq!(f.latest(t), Some(("邪惡攻擊".into(), Hit::Plain, false)));
        f.key("Skill_3", "3", t);
        assert_eq!(f.latest(t + FLASH / 2), Some(("剔骨".into(), Hit::Finish, true)));
        assert_eq!(f.latest(t + FLASH), Some(("剔骨".into(), Hit::Finish, false)), "亮完退回有顏色的字");
    }

    #[test]
    fn a_short_break_is_the_same_fight() {
        let mut f = FightWatch::default();
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        f.combat(true, t);
        f.key("Skill_6", "6", at(1));
        f.combat(false, at(3));
        f.combat(true, at(5));
        f.key("Skill_3", "3", at(6));
        assert_eq!((f.start, f.keys), (Some(t), 2));
        f.combat(true, at(20));
        assert_eq!((f.start, f.keys), (Some(at(20)), 0));
    }

    #[test]
    fn finds_slots_that_are_lit_but_off() {
        let node = |on: bool| json!({"enabled": on, "x": 1, "y": 2, "mode": "color", "g": 255, "tolerance": 25, "coordinate_mode": "desktop_absolute", "draft_skill_name": "邪惡攻擊"});
        let (names, off) = read_nodes(&json!({"Skill_6": node(false), "Skill_3": node(true), "Skill_S1": node(false), "Node_Target": node(false)}));
        assert_eq!(off.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), ["Skill_6"]);
        let mut f = FightWatch { names, off, ..Default::default() };
        for _ in 0..LIT {
            assert!(f.lit_off().is_empty());
            f.see("Skill_6", true);
        }
        assert_eq!(f.lit_off(), ["Skill_6"]);
        assert_eq!(f.label("Skill_6"), "邪惡攻擊");
        assert_eq!(f.label("Skill_S4"), "Shift+4 號技能");
        f.see("Skill_6", false);
        assert!(f.lit_off().is_empty());
    }

    #[test]
    fn commas() {
        assert_eq!((comma(5), comma(12345), comma(1234567)), ("5".into(), "12,345".into(), "1,234,567".into()));
    }
}
