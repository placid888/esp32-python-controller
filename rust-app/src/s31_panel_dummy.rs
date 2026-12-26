//! S31 的「木樁測試」：同一個木樁，每種技能順序輪流打幾輪，比每秒傷害。
//!
//! 遊戲只在脫戰後才給傷害，所以每一輪都要離開戰鬥一次；取消目標與選木樁由玩家自己來，這裡只提示。
//! 測試用的順序只放在記憶體（`ControllerApp::dummy_config`），按「套用」才寫進設定檔，中途停掉不會留下什麼。

use super::report::{big, ReportTop};
use super::*;
use crate::damage_strip::DamageSummary;
use crate::decision::{normalize_skill_priority, AOE_ZONE_SLOTS};
use crate::vision::CombatConfig;
use std::collections::VecDeque;

/// 一輪打多久
const ROUND: Duration = Duration::from_secs(60);
/// 比這個短的不算，重打
const SHORT: Duration = Duration::from_secs(40);
/// 戰鬥狀態閃一下，不當成脫戰
const BLINK: Duration = Duration::from_millis(1200);
/// 取消目標後過這麼久還沒有結算：提醒走遠一點；再久就放棄
const SLOW: Duration = Duration::from_secs(8);
const LOST: Duration = Duration::from_secs(90);
/// 最多比幾種順序
const ORDERS: usize = 3;
/// 至少多這麼多才算比較好；再小就分不出是順序還是運氣
const GAIN: f64 = 0.03;
/// 各打這麼多輪才敢說確定。模擬過：兩種其實一樣時，只打兩輪約有兩成會看走眼，四輪約 3%
const SURE: usize = 4;

#[derive(Default, Clone, Debug)]
struct Order {
    name: String,
    /// 給戰鬥循環用的完整順序
    list: Vec<String>,
    /// 「邪惡攻擊 → 剔骨」
    text: String,
    /// 每一輪的每秒傷害
    runs: Vec<f64>,
}

impl Order {
    fn avg(&self) -> Option<f64> {
        (!self.runs.is_empty()).then(|| self.runs.iter().sum::<f64>() / self.runs.len() as f64)
    }
}

#[derive(Clone, Debug)]
struct Round {
    start: Instant,
    /// 最後一次還選著木樁或送出按鍵
    last: Option<Instant>,
    /// （技能格, 按了幾次）
    keys: Vec<(String, u32)>,
}

impl Round {
    fn new(start: Instant) -> Self {
        Self { start, last: None, keys: Vec::new() }
    }

    fn press(&mut self, name: &str, n: u32) {
        match self.keys.iter_mut().find(|k| k.0 == name) {
            Some(k) => k.1 += n,
            None => self.keys.push((name.to_owned(), n)),
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Stage {
    #[default]
    Idle,
    Run,
    Done,
}

/// 收到一場傷害之後要做什麼
#[derive(PartialEq, Debug)]
enum Step {
    Nothing,
    /// 換下一輪的順序
    Switch,
    Finish,
}

#[derive(Default)]
pub(super) struct DummyTest {
    stage: Stage,
    /// 哪個角色、哪個專精；換掉就不能接著比
    who: String,
    /// 設定檔裡開著的技能格
    on: Vec<String>,
    /// 第一個是現在的順序
    orders: Vec<Order>,
    /// 接下來每一輪用哪一種，第一個是正在打的
    plan: VecDeque<usize>,
    /// 已經決定好要比哪幾種
    chosen: bool,
    live: Option<Round>,
    /// 打完等結算的那一輪，和離開戰鬥的時間
    closed: Option<(Round, Instant)>,
    beeped: bool,
    note: String,
    /// 結果：（大字, 說明）
    end: (String, Vec<String>),
    best: Option<usize>,
    /// 輪數夠多，不是運氣
    sure: bool,
    /// 比過、沒有比較好的順序，下次不用再比
    tried: Vec<Vec<String>>,
}

/// 只留 `on` 裡的，才知道兩種順序實際上有沒有差別
fn only(list: &[String], on: &[String]) -> Vec<String> {
    list.iter().filter(|s| on.contains(s)).cloned().collect()
}

/// 把第一排的十格換成建議的先後，第二排的格子留在原位
fn merge(now: &[String], want: &[String]) -> Vec<String> {
    let mut next = want.iter().filter(|s| now.contains(s));
    now.iter().map(|s| if want.contains(s) { next.next().unwrap_or(s).clone() } else { s.clone() }).collect()
}

/// 把 b 移到 a 前面
fn ahead(list: &[String], a: &str, b: &str) -> Vec<String> {
    let mut out: Vec<String> = list.iter().filter(|s| *s != b).cloned().collect();
    let at = out.iter().position(|s| s == a).unwrap_or(0);
    out.insert(at, b.to_owned());
    out
}

/// 除了現在的順序，平均最高的那一種
fn second(orders: &[Order]) -> Option<(usize, f64)> {
    orders.iter().enumerate().skip(1).filter_map(|(i, o)| Some((i, o.avg()?))).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// 比現在好的那一種：（第幾種, 多多少, 確不確定）。平均要多 3%；
/// 輪數少時每一輪都要贏過現在順序最好的一輪，輪數夠了就看差距有沒有大過每一輪之間的起伏
fn better(orders: &[Order]) -> Option<(usize, f64, bool)> {
    let base = orders.first()?;
    let (i, best) = second(orders)?;
    let (a, b) = (&base.runs, &orders[i].runs);
    let avg = base.avg()?;
    let sure = a.len().min(b.len()) >= SURE;
    let win = if sure {
        let var = |r: &[f64], m: f64| r.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (r.len() - 1) as f64 / r.len() as f64;
        best - avg > 2.5 * (var(a, avg) + var(b, best)).sqrt()
    } else {
        let top = a.iter().copied().fold(0.0, f64::max);
        b.iter().all(|r| *r > top)
    };
    let gain = best / avg - 1.0;
    (gain > GAIN && win).then_some((i, gain, sure))
}

/// 新手角色每秒只有幾點傷害，要看得到小數
fn rate(v: f64) -> String {
    if v < 100.0 { format!("{v:.1}") } else { big(v.round() as u64) }
}

/// 名稱本身有引號時不要再包一層
fn quoted(name: &str) -> String {
    if name.starts_with('「') { name.to_owned() } else { format!("「{name}」") }
}

impl DummyTest {
    pub fn running(&self) -> bool {
        self.stage == Stage::Run
    }

    /// `advice`：技能計算建議的順序
    fn start(&mut self, who: String, now: &[String], on: Vec<String>, advice: Option<Vec<String>>, label: &dyn Fn(&str) -> String) {
        let tried = if self.who == who { std::mem::take(&mut self.tried) } else { Vec::new() };
        *self = Self { stage: Stage::Run, who, on, tried, ..Self::default() };
        self.on.retain(|s| s.starts_with("Skill_") && !AOE_ZONE_SLOTS.contains(&s.as_str()));
        let now = normalize_skill_priority(now);
        self.add("現在的順序".to_owned(), now.clone(), label);
        if let Some(a) = advice {
            self.add("建議的順序".to_owned(), merge(&now, &a), label);
        }
        self.plan = (0..self.orders.len()).collect();
    }

    /// 加一種順序；實際上和已經有的一樣、或之前比過的不加
    fn add(&mut self, name: String, list: Vec<String>, label: &dyn Fn(&str) -> String) {
        let key = only(&list, &self.on);
        let old = self.orders.iter().any(|o| only(&o.list, &self.on) == key);
        if old || (!self.orders.is_empty() && self.tried.contains(&key)) {
            return;
        }
        let text = key.iter().map(|s| label(s)).collect::<Vec<_>>().join(" → ");
        self.orders.push(Order { name, list, text, runs: Vec::new() });
    }

    /// 第一輪打完才知道哪些技能真的會按：把相鄰的兩個對調，補滿要比的幾種。
    /// 之後倒著再打一次（1 2 3 3 2 1），大招冷卻之類慢慢變的影響才會抵銷
    fn choose(&mut self, r: &Round, label: &dyn Fn(&str) -> String) {
        self.chosen = true;
        let base = self.orders[0].list.clone();
        let used: Vec<String> = only(&base, &self.on).into_iter().filter(|s| r.keys.iter().any(|k| k.0 == *s && k.1 > 1)).collect();
        for w in used.windows(2) {
            if self.orders.len() < ORDERS {
                self.add(format!("「{}」往前", label(&w[1])), ahead(&base, &w[0], &w[1]), label);
            }
        }
        let n = self.orders.len();
        self.plan = if n < 2 { VecDeque::new() } else { (1..n).chain((0..n).rev()).collect() };
    }

    /// 現在的和最高的那種，再各打兩輪
    fn more(&mut self) -> bool {
        let Some((i, _)) = second(&self.orders) else { return false };
        self.plan = [0, i, i, 0].into();
        (self.stage, self.best) = (Stage::Run, None);
        (self.live, self.closed, self.beeped) = (None, None, false);
        self.note.clear();
        true
    }

    /// 正在測試時，這一輪的順序
    fn list(&self) -> Option<&[String]> {
        let i = *self.plan.front().filter(|_| self.running())?;
        self.orders.get(i).map(|o| o.list.as_slice())
    }

    /// 正在打的這一輪；剛剛只是閃了一下就接回去
    fn round(&mut self, at: Instant) -> &mut Round {
        if self.live.is_none() && self.closed.as_ref().is_some_and(|c| at.saturating_duration_since(c.1) < BLINK) {
            self.live = self.closed.take().map(|c| c.0);
        }
        self.live.get_or_insert_with(|| Round::new(at))
    }

    pub fn key(&mut self, name: &str, at: Instant) {
        if self.running() {
            let r = self.round(at);
            r.last = r.last.max(Some(at));
            r.press(name, 1);
        }
    }

    /// `target`：木樁還選著。取消目標前普通攻擊都還在打，所以算到那時候，不是最後一次按鍵
    pub fn combat(&mut self, on: bool, target: bool, now: Instant) {
        if !self.running() {
            return;
        }
        if on {
            let r = self.round(now);
            if target {
                r.last = r.last.max(Some(now));
            }
        } else if let Some(r) = self.live.take() {
            // 還沒結算又打了一下的，算同一輪
            let all = match self.closed.take() {
                Some((mut a, _)) => {
                    a.last = r.last.or(a.last);
                    r.keys.iter().for_each(|(k, n)| a.press(k, *n));
                    a
                }
                None => r,
            };
            self.closed = Some((all, now));
        }
    }

    fn fail(&mut self, why: &str) -> Step {
        self.stage = Stage::Done;
        self.best = None;
        self.end = ("沒有測完".to_owned(), vec![why.to_owned(), "設定檔沒有改，還是原本的順序".to_owned()]);
        Step::Finish
    }

    /// 時間到了要嗶一聲就回傳 true
    fn beep(&mut self, now: Instant) -> bool {
        let due = self.running() && self.live.as_ref().is_some_and(|r| now.saturating_duration_since(r.start) >= ROUND);
        due && !std::mem::replace(&mut self.beeped, true)
    }

    /// 等太久都沒有傷害
    fn lost(&self, now: Instant) -> bool {
        self.running() && self.live.is_none() && self.closed.as_ref().is_some_and(|c| now.saturating_duration_since(c.1) > LOST)
    }

    fn damage(&mut self, d: &DamageSummary, label: &dyn Fn(&str) -> String) -> Step {
        if !self.running() {
            return Step::Nothing;
        }
        // 正常是脫戰後才收到；玩家很快又點回木樁時，live 已經是下一輪的開頭
        let Some(r) = self.closed.take().map(|c| c.0).or_else(|| self.live.take()) else { return Step::Nothing };
        self.beeped = false;
        self.note.clear();
        if !d.readable {
            return self.fail("遊戲沒有給傷害數字，沒辦法比較");
        }
        let time = r.last.map_or(Duration::ZERO, |t| t.saturating_duration_since(r.start));
        if time < SHORT {
            self.note = format!("剛才那一輪只打了 {} 秒，不算；請再打一次", time.as_secs());
            return Step::Nothing;
        }
        // 遊戲算的時間比較短：中間斷過，或是別場的結算
        if d.total == 0 || d.duration_s < time.as_secs_f64() * 0.8 {
            self.note = "剛才那一輪的傷害和時間對不上，不算；請再打一次".to_owned();
            return Step::Nothing;
        }
        let Some(i) = self.plan.pop_front() else { return Step::Nothing };
        self.orders[i].runs.push(d.total as f64 / time.as_secs_f64());
        if !self.chosen {
            self.choose(&r, label);
        }
        if self.plan.is_empty() {
            self.finish();
            return Step::Finish;
        }
        Step::Switch
    }

    fn finish(&mut self) {
        self.stage = Stage::Done;
        let win = better(&self.orders);
        self.best = win.map(|w| w.0);
        self.sure = win.is_some_and(|w| w.2);
        for (i, o) in self.orders.iter().enumerate() {
            let key = only(&o.list, &self.on);
            if Some(i) != self.best && !self.tried.contains(&key) {
                self.tried.push(key);
            }
        }
        self.end = match (win, second(&self.orders)) {
            (Some((i, gain, sure)), _) => {
                let o = &self.orders[i];
                let (head, why) = if sure { ("比較好", "打了很多輪，差距比運氣大") } else { ("可能比較好", "但輪數少，也可能是運氣；再多測兩輪才確定") };
                (format!("{}{head}", o.name), vec![format!("每秒多 {:.0}%，{why}", gain * 100.0), format!("順序：{}", o.text)])
            }
            (None, None) => ("沒有別的順序可以比".to_owned(), vec!["會按到的技能太少，或附近的順序之前都比過了".to_owned()]),
            (None, Some((_, avg))) => {
                let gain = avg / self.orders[0].avg().unwrap_or(avg) - 1.0;
                let why = if gain > GAIN {
                    format!("有一種平均多 {:.0}%，但每一輪高高低低，看不出是不是運氣；可以多測兩輪", gain * 100.0)
                } else {
                    "別的順序沒有比較高，或差不到 3%".to_owned()
                };
                ("現在的順序不用換".to_owned(), vec![why])
            }
        };
    }

    fn top(&self, now: Instant) -> ReportTop {
        if self.stage == Stage::Idle {
            let tips = [
                "1. 站到訓練木樁前面，按「開始測試」，再點木樁當目標",
                "2. 每一輪打 1 分鐘；時間到會嗶一聲，請按 Esc 取消目標",
                "3. 脫離戰鬥後會自動換另一種順序，再點回同一個木樁",
                "4. 大約打 4 到 6 輪；中間不要自己按技能，也不要換裝備",
                "測試時不會改設定檔；有比較好的順序，才問你要不要套用",
            ];
            return ReportTop { head: "木樁測試".to_owned(), line: "輪流用幾種技能順序打木樁，找出傷害最高的".to_owned(), tips: tips.map(str::to_owned).to_vec(), ..Default::default() };
        }
        let max = self.orders.iter().filter_map(Order::avg).fold(1.0, f64::max);
        let rows = self
            .orders
            .iter()
            .map(|o| match o.avg() {
                Some(a) => (o.name.clone(), (a * 1000.0 / max) as i32, format!("每秒 {}　打了 {} 輪", rate(a), o.runs.len())),
                None => (o.name.clone(), 0, "還沒打".to_owned()),
            })
            .collect();
        let done: usize = self.orders.iter().map(|o| o.runs.len()).sum();
        if self.stage == Stage::Done {
            return ReportTop { head: self.end.0.clone(), line: format!("共打了 {done} 輪，戰鬥循環已停止"), rows, tips: self.end.1.clone(), ..Default::default() };
        }
        let nth = done + 1;
        // 第一輪打完才知道一共幾輪
        let left = if self.chosen { format!("，連這一輪還有 {} 輪", self.plan.len()) } else { String::new() };
        let o = &self.orders[self.plan.front().copied().unwrap_or(0)];
        let (head, tip) = match (&self.live, &self.closed) {
            (Some(r), _) => {
                let t = now.saturating_duration_since(r.start);
                if t >= ROUND {
                    ("時間到，按 Esc 取消目標".to_owned(), "會繼續打到取消目標為止，慢一點沒關係".to_owned())
                } else {
                    (format!("第 {nth} 輪　還要 {} 秒", (ROUND - t).as_secs() + 1), "讓它自己打，不要按技能".to_owned())
                }
            }
            (None, Some((_, at))) if now.saturating_duration_since(*at) > SLOW => ("還在戰鬥中".to_owned(), "離木樁遠一點，有寵物就叫回來；脫離戰鬥才有傷害數字".to_owned()),
            (None, Some(_)) => ("等脫離戰鬥".to_owned(), "先不要點木樁，傷害數字馬上就來".to_owned()),
            (None, None) => (format!("點木樁，開始第 {nth} 輪"), if nth == 1 { "點了就會自動開打".to_owned() } else { "點回同一個木樁".to_owned() }),
        };
        let tip = if self.note.is_empty() || self.live.is_some() { tip } else { self.note.clone() };
        ReportTop { head, line: format!("這一輪用{}{left}", quoted(&o.name)), rows, tips: vec![tip, format!("順序：{}", o.text)], ..Default::default() }
    }
}

impl S31Panel {
    pub(crate) fn dummy_combat(&mut self, on: bool, target: bool) {
        self.dummy.combat(on, target, Instant::now());
    }

    pub(crate) fn dummy_key(&mut self, name: &str, at: Instant) {
        self.dummy.key(name, at);
    }
}

fn who(sum: &crate::config::ProfileSummary) -> String {
    format!("{}|{}|{}", sum.profile_name, sum.selected_class, sum.selected_spec)
}

impl ControllerApp {
    /// 測試中：換成這一輪的順序，並關掉會影響結果的防護。只改這一份，不碰設定檔
    pub(crate) fn dummy_config(&self, cfg: &mut CombatConfig) {
        let Some(list) = self.s31_panel.dummy.list() else { return };
        cfg.skill_priority = list.to_vec();
        cfg.combat_mode = "auto".to_owned();
        cfg.aoe_mode.enabled = false;
        cfg.reflex_guard.lowhp_enabled = false;
        cfg.reflex_guard.interrupt_enabled = false;
        cfg.dispel_guard.enabled = false;
        cfg.boss_priority.enabled = false;
        cfg.party_support.enabled = false;
        cfg.profession_assist.auto_loot = false;
        cfg.profession_assist.auto_skin = false;
    }

    pub(super) fn dummy_do(&mut self, what: &'static str) -> Option<String> {
        match what {
            "stop" => {
                self.s31_panel.dummy.fail("測試停掉了");
                self.dummy_halt();
                Some("木樁測試已停止，設定檔沒有改".to_owned())
            }
            "close" => {
                if !self.s31_panel.dummy.running() {
                    self.s31_panel.dummy.stage = Stage::Idle;
                }
                None
            }
            "apply" => Some(self.dummy_apply()),
            _ => self.dummy_start(what),
        }
    }

    /// 把贏的順序存進設定檔
    fn dummy_apply(&mut self) -> String {
        let d = &self.s31_panel.dummy;
        let Some(o) = d.best.and_then(|i| d.orders.get(i)).cloned() else { return "沒有比較好的順序".to_owned() };
        if self.active_profile_summary().map(|s| who(&s)).as_ref() != Some(&d.who) {
            return "角色或專精已經換了，不能套用".to_owned();
        }
        let said = self.save_patch(|p| {
            p.skill_priority = Some(o.list.clone());
            Ok(format!("技能順序換成{}", quoted(&o.name)))
        });
        if said.starts_with("技能順序") {
            self.s31_panel.dummy.stage = Stage::Idle;
        }
        said
    }

    fn dummy_start(&mut self, what: &'static str) -> Option<String> {
        if self.panel_fishing() {
            return Some("正在釣魚，請先停止釣魚".to_owned());
        }
        if let Some(said) = self.go_first(Act::Dummy(what)) {
            return said;
        }
        if !self.panel_confirm(Act::Dummy(what)) {
            return None;
        }
        self.cl_refresh(false);
        self.load_slots();
        let Some(sum) = self.active_profile_summary() else { return Some("沒有載入角色設定".to_owned()) };
        // 已經在跑就先停，讓新的設定從頭開始
        self.dummy_halt();
        let me = who(&sum);
        if what == "more" {
            if self.s31_panel.dummy.who != me || !self.s31_panel.dummy.more() {
                return Some("角色或專精已經換了，請先重新測試".to_owned());
            }
        } else {
            let on = sum.active_nodes.iter().map(|n| n.0.clone()).collect();
            let advice = self.calc_order(&sum.selected_class, &sum.selected_spec);
            let fight = &self.fight;
            self.s31_panel.dummy.start(me, &sum.skill_priority, on, advice, &|s| fight.label(s));
        }
        self.vision.set_aoe_active(false);
        self.toggle_combat_loop();
        if !self.vision.is_combat_running() {
            self.s31_panel.dummy.fail("戰鬥循環沒有開起來");
            return Some(String::new());
        }
        Some("木樁測試開始，請點木樁".to_owned())
    }

    fn dummy_halt(&mut self) {
        if self.vision.is_combat_running() {
            self.toggle_combat_loop();
        }
    }

    /// 收到遊戲的傷害結算
    pub(crate) fn dummy_damage(&mut self, d: &DamageSummary) {
        let fight = &self.fight;
        match self.s31_panel.dummy.damage(d, &|s| fight.label(s)) {
            Step::Nothing => {
                let note = self.s31_panel.dummy.note.clone();
                if self.s31_panel.dummy.running() && !note.is_empty() {
                    self.push_log(format!("[木樁測試] {note}（遊戲給的：總傷害 {}、{:.0} 秒）", d.total, d.duration_s));
                }
            }
            Step::Switch => {
                self.reload_running_combat();
            }
            Step::Finish => {
                self.dummy_halt();
                let t = self.s31_panel.dummy.top(Instant::now());
                let rows: Vec<_> = t.rows.iter().map(|r| format!("{} {}", r.0, r.2)).collect();
                self.push_log(format!("[木樁測試] {}。{}。{}", t.head, t.tips.join("；"), rows.join("；")));
            }
        }
    }

    pub(super) fn tick_dummy(&mut self) {
        if !self.s31_panel.dummy.running() {
            return;
        }
        let now = Instant::now();
        if self.s31_panel.dummy.beep(now) {
            crate::global_hotkeys::play_aoe_beep(true);
        }
        let me = self.active_profile_summary().map(|s| who(&s));
        let why = if !self.vision.is_combat_running() {
            "戰鬥循環停了，測試跟著取消"
        } else if me.as_ref() != Some(&self.s31_panel.dummy.who) {
            "角色或專精換了，測試取消"
        } else if self.s31_panel.dummy.lost(now) {
            "一直收不到遊戲的傷害數字：看一下左上角的插件色塊有沒有被擋住"
        } else {
            return;
        };
        self.s31_panel.dummy.fail(why);
        self.dummy_halt();
        self.push_log(format!("[木樁測試] {why}"));
    }

    pub(super) fn dummy_page(&self) -> (ReportTop, Vec<Cell>) {
        let fishing = self.panel_fishing();
        let ready = self.ready();
        let begin = |col, label: &str, tip: &str, what| {
            let act = Act::Dummy(what);
            if fishing {
                cell(col, 3, label, "要先停止釣魚", Look::Off, act)
            } else if self.s31_panel.go.waiting(act) {
                cell(col, 3, "正在準備…", "好了就會開始，按一下取消", Look::Ask, act)
            } else if self.s31_panel.asked(act) {
                cell(col, 3, "再按一次開始", "會自動打你選的木樁", Look::Ask, act)
            } else {
                cell(col, 3, label, if ready.ok() { tip } else { "會先自動連線，要按兩次" }, Look::Plain, act)
            }
        };
        (self.s31_panel.dummy.top(Instant::now()), buttons(&self.s31_panel.dummy, begin))
    }
}

/// 截圖用：測到一半與測完的樣子
pub(super) fn samples() -> [(&'static str, ReportTop, Vec<Cell>); 2] {
    let begin = |col, label: &str, tip: &str, what| cell(col, 3, label, tip, Look::Plain, Act::Dummy(what));
    let order = |name: &str, text: &str, runs: &[f64]| Order { name: name.into(), text: text.into(), runs: runs.to_vec(), list: Vec::new() };
    let orders = vec![
        order("現在的順序", "邪惡攻擊 → 剔骨 → 切割", &[1010.0]),
        order("建議的順序", "切割 → 剔骨 → 邪惡攻擊", &[1105.0]),
        order("「剔骨」往前", "剔骨 → 邪惡攻擊 → 切割", &[]),
    ];
    let mut d = DummyTest { stage: Stage::Run, orders, plan: [2, 2, 1, 0].into(), chosen: true, live: Some(Round::new(Instant::now())), ..Default::default() };
    let run = ("run", d.top(Instant::now()), buttons(&d, begin));
    for (o, v) in d.orders.iter_mut().zip([990.0, 1090.0, 1021.0]) {
        o.runs.push(v);
    }
    d.finish();
    [run, ("done", d.top(Instant::now()), buttons(&d, begin))]
}

fn buttons(d: &DummyTest, begin: impl Fn(i32, &str, &str, &'static str) -> Cell) -> Vec<Cell> {
    let back = cell(2, 3, "返回", "", Look::Plain, Act::Dummy("close"));
    match d.stage {
        Stage::Run => vec![
            cell(0, 3, "停止測試", "戰鬥循環也會停，設定檔不變", Look::On, Act::Dummy("stop")).wide(2),
            cell(2, 3, "戰鬥畫面", "測試會繼續", Look::Plain, Act::Tab(FIGHT)),
        ],
        Stage::Idle => vec![begin(0, "開始測試", "要按兩次才會開始", "start").wide(2), back],
        Stage::Done => {
            let first = if d.best.is_some() {
                cell(0, 3, "套用這個順序", "存進設定檔，會先備份", if d.sure { Look::Ask } else { Look::Plain }, Act::Dummy("apply"))
            } else {
                begin(0, "重新測試", "比過的順序不會再比", "start")
            };
            let mut out = vec![first, back];
            if second(&d.orders).is_some() && d.chosen {
                let mut c = begin(1, "多測兩輪", "約 5 分鐘，越多輪越準", "more");
                // 還不確定時，先建議這個
                if c.look == Look::Plain && d.best.is_some() && !d.sure {
                    c.look = Look::Ask;
                }
                out.push(c);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(l: &[&str]) -> Vec<String> {
        l.iter().map(|k| format!("Skill_{k}")).collect()
    }

    fn label(s: &str) -> String {
        s.replace("Skill_", "技能")
    }

    fn begin(advice: Option<&[&str]>) -> DummyTest {
        let mut d = DummyTest::default();
        d.start("a".into(), &s(&["1", "2", "3"]), s(&["1", "2", "3"]), advice.map(s), &label);
        d
    }

    fn hurt(total: f64, secs: f64) -> DamageSummary {
        DamageSummary { readable: true, total: total as u64, duration_s: secs, dps: None, spells: vec![] }
    }

    /// 打一輪 `secs` 秒、每秒 `dps`；回傳（下一輪的時間, 要做什麼）
    fn play(d: &mut DummyTest, t: Instant, secs: u64, dps: f64) -> (Instant, Step) {
        let at = |s| t + Duration::from_secs(s);
        d.combat(true, true, t);
        for i in 0..=secs {
            d.key(if i % 2 == 0 { "Skill_1" } else { "Skill_2" }, at(i));
        }
        d.combat(false, false, at(secs + 5));
        let step = d.damage(&hurt(dps * secs as f64, secs as f64 + 5.0), &label);
        (at(secs + 10), step)
    }

    /// 每一輪每秒多少由 `dps` 決定；打到結束，回傳每一輪用的順序
    fn whole(d: &mut DummyTest, dps: impl Fn(&[String], usize) -> f64) -> Vec<Vec<String>> {
        let (mut t, mut used) = (Instant::now(), Vec::new());
        for n in 0..20 {
            let list = d.list().unwrap().to_vec();
            let v = dps(&list, n);
            used.push(only(&list, &d.on));
            let (next, step) = play(d, t, 62, v);
            t = next;
            if step == Step::Finish {
                return used;
            }
            assert_eq!(step, Step::Switch);
        }
        panic!("沒有結束");
    }

    #[test]
    fn compares_each_order_twice_and_mirrored() {
        let mut d = begin(Some(&["3", "1", "2"]));
        let used = whole(&mut d, |l, _| if l[0] == "Skill_2" { 1100.0 } else { 1000.0 });
        let (a, b, c) = (s(&["1", "2", "3"]), s(&["3", "1", "2"]), s(&["2", "1", "3"]));
        assert_eq!(used, [a.clone(), b.clone(), c.clone(), c.clone(), b.clone(), a.clone()]);
        assert_eq!(d.best, Some(2));
        assert!(d.end.0.contains("技能2") && d.end.0.contains("可能") && d.end.1[0].contains("10%"), "{:?}", d.end);
        assert!(d.list().is_none(), "測完就不再蓋掉設定");
        assert_eq!(d.tried, [a, b], "贏的那種留著，其他的下次不用再比");
        assert!(d.more());
        whole(&mut d, |l, n| if l[0] == "Skill_2" { 1100.0 } else { 1000.0 + n as f64 });
        assert!(d.sure && !d.end.0.contains("可能"), "各打四輪才下定論 {:?}", d.end);
    }

    #[test]
    fn does_not_call_luck_a_win() {
        // 差不到 3%
        let mut d = begin(None);
        whole(&mut d, |l, _| if l[0] == "Skill_2" { 1020.0 } else { 1000.0 });
        assert_eq!((d.best, d.end.0.as_str()), (None, "現在的順序不用換"));
        // 平均高很多，但有一輪輸
        let mut d = begin(Some(&["2", "1", "3"]));
        d.on = s(&["1", "2"]);
        whole(&mut d, |_, n| [1000.0, 1400.0, 990.0, 1000.0][n]);
        assert_eq!(d.best, None);
        assert!(d.end.1[0].contains("運氣"), "{:?}", d.end);
        // 多測兩輪：只比現在的和最高的那種
        assert!(d.more());
        assert_eq!(whole(&mut d, |_, _| 1000.0).len(), 4);
        assert_eq!(d.orders[0].runs.len(), 4);
    }

    #[test]
    fn a_bad_round_is_played_again() {
        let mut d = begin(None);
        let (t, step) = play(&mut d, Instant::now(), 20, 1000.0);
        assert_eq!(step, Step::Nothing);
        assert!(d.top(t).tips[0].contains("20 秒"), "{:?}", d.top(t));
        // 別場的結算：時間對不上
        d.combat(true, true, t);
        d.key("Skill_1", t);
        d.key("Skill_1", t + ROUND);
        d.combat(false, false, t + ROUND);
        assert_eq!(d.damage(&hurt(5000.0, 12.0), &label), Step::Nothing);
        assert_eq!((d.plan.len(), d.orders[0].runs.len()), (1, 0));
        // 沒在打的時候來的不算
        assert_eq!(d.damage(&hurt(60_000.0, 60.0), &label), Step::Nothing);
        // 遊戲不給數字就停
        d.combat(true, true, t);
        d.combat(false, false, t);
        assert_eq!(d.damage(&DamageSummary { readable: false, ..hurt(0.0, 0.0) }, &label), Step::Finish);
        assert_eq!(d.end.0, "沒有測完");
    }

    #[test]
    fn a_flicker_does_not_end_the_round() {
        let mut d = begin(None);
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        d.combat(true, true, t);
        d.key("Skill_1", at(100));
        d.combat(false, false, at(5000));
        d.combat(true, true, at(5500));
        assert_eq!(d.live.as_ref().map(|r| r.start), Some(t));
        assert!(!d.beep(at(59_000)) && d.beep(at(60_000)) && !d.beep(at(61_000)), "只嗶一次");
        assert!(d.top(at(61_000)).head.contains("Esc"));
        d.combat(true, true, at(61_000));
        d.combat(true, false, at(62_000));
        assert_eq!(d.live.as_ref().and_then(|r| r.last), Some(at(61_000)), "算到取消目標為止");
        d.combat(false, false, at(65_000));
        assert!(d.top(at(66_000)).head.contains("等脫離戰鬥"));
        assert!(d.top(at(75_000)).tips[0].contains("寵物"));
        assert!(!d.lost(at(75_000)) && d.lost(at(156_000)));
        // 結算還沒來就急著點木樁：下一輪從這裡算起，不會和上一輪混在一起
        d.combat(true, true, at(67_000));
        d.key("Skill_1", at(67_500));
        assert_eq!(d.closed.as_ref().map(|c| c.0.start), Some(t));
        assert_eq!(d.live.as_ref().map(|r| r.start), Some(at(67_000)));
    }

    #[test]
    fn nothing_to_compare_says_so() {
        // 只有一個技能會按，第二排的群怪格不算
        let mut d = DummyTest::default();
        d.start("a".into(), &s(&["1", "2"]), s(&["1", "S1"]), Some(s(&["2", "1"])), &label);
        assert_eq!((d.orders.len(), d.on.len()), (1, 1));
        whole(&mut d, |_, _| 1000.0);
        assert_eq!(d.end.0, "沒有別的順序可以比");
        // 換了角色，之前比過的就不算
        assert!(!d.tried.is_empty());
        d.start("b".into(), &s(&["1"]), s(&["1"]), None, &label);
        assert!(d.tried.is_empty());
    }

    #[test]
    fn the_second_row_keeps_its_place() {
        assert_eq!(merge(&s(&["1", "S4", "2", "3"]), &s(&["3", "2", "1"])), s(&["3", "S4", "2", "1"]));
        assert_eq!(ahead(&s(&["1", "2", "3"]), "Skill_1", "Skill_3"), s(&["3", "1", "2"]));
    }

    #[test]
    fn every_stage_has_a_way_on() {
        let start = |col, l: &str, t: &str, what| cell(col, 3, l, t, Look::Plain, Act::Dummy(what));
        let acts = |d: &DummyTest| buttons(d, start).iter().filter_map(|c| c.act).collect::<Vec<_>>();
        assert_eq!(acts(&DummyTest::default()), [Act::Dummy("start"), Act::Dummy("close")]);
        let mut d = begin(None);
        assert_eq!(acts(&d), [Act::Dummy("stop"), Act::Tab(FIGHT)]);
        whole(&mut d, |l, _| if l[0] == "Skill_2" { 1100.0 } else { 1000.0 });
        assert_eq!(acts(&d), [Act::Dummy("apply"), Act::Dummy("close"), Act::Dummy("more")]);
        let mut p = vec![0, DUMMY];
        go(&mut p, Act::Dummy("start"));
        assert_eq!(p, [0, DUMMY]);
        go(&mut p, Act::Dummy("close"));
        assert_eq!(p, [0]);
    }
}
