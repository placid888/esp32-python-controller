//! S31 的「戰後報告」：每打完一場記一筆，列出哪個技能打了多少、按了幾次，和一兩句看得懂的提醒。
//!
//! 只記在記憶體，主控台關掉就沒有；每天的合計留在「戰鬥日記」。傷害來自遊戲脫戰後的結算，讀不到就只列按了幾次。

use super::*;
use crate::combat_feed::{self, Best, Death, Feed};
use crate::damage_strip::DamageSummary;
use crate::fight_book::{Book, Entry, Mark, Now};
use crate::s31_hits::Hit;
use std::collections::VecDeque;

/// 留幾場
const KEEP: usize = 20;
/// 比這個短、又沒做什麼的不記
const SHORT: Duration = Duration::from_secs(3);
/// 戰鬥中這麼久沒按技能算一次停頓
const PAUSE: f64 = 3.0;
const ROWS: usize = 4;
/// 遊戲約三分鐘寫一次戰鬥紀錄；打完這麼久還沒有，就不再說「等一下」
const WAIT: f64 = 420.0;
/// 倒下的紀錄可能比離開戰鬥晚一點
const LATE: f64 = 6.0;
/// 普通攻擊的技能編號
const MELEE: u32 = 6603;

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Hurt {
    pub total: u64,
    pub secs: f64,
    /// （技能名稱, 傷害），大的在前；認不出來的都算在「其他」
    pub spells: Vec<(String, u64)>,
    /// 普通攻擊以外的傷害
    pub skill: u64,
}

impl Hurt {
    fn read(d: &DamageSummary, class: &str) -> Self {
        let names = crate::class_logic::spell_names(class);
        let mut out = Self { total: d.total, secs: d.duration_s, ..Self::default() };
        for s in &d.spells {
            let name = if s.id == MELEE { "普通攻擊" } else { names.get(&i64::from(s.id)).map_or("其他", String::as_str) };
            out.put(name, s.amount);
            if s.id != MELEE {
                out.skill += s.amount;
            }
        }
        out.sort();
        out
    }

    fn put(&mut self, name: &str, amount: u64) {
        match self.spells.iter_mut().find(|s| s.0 == name) {
            Some(s) => s.1 += amount,
            None => self.spells.push((name.to_owned(), amount)),
        }
    }

    fn sort(&mut self) {
        self.spells.sort_by_key(|s| std::cmp::Reverse(s.1));
    }

    fn add(&mut self, o: Self) {
        self.total += o.total;
        self.secs += o.secs;
        self.skill += o.skill;
        for (n, a) in &o.spells {
            self.put(n, *a);
        }
        self.sort();
    }

    fn dps(&self) -> f64 {
        if self.secs > 0.0 { self.total as f64 / self.secs } else { 0.0 }
    }
}

/// 一場
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Fight {
    pub time: Duration,
    /// （技能名稱, 按了幾次），多的在前
    pub presses: Vec<(String, u32)>,
    /// 停頓：幾次、最長幾秒
    pub idle: (u32, f64),
    pub hurt: Option<Hurt>,
    pub died: bool,
    /// 遊戲裡亮了、設定檔卻沒開的技能格：（節點, 名稱）
    pub lit: Vec<(String, String)>,
    /// 沒放出來：（原因代碼, 次數）
    pub bad: Vec<(u8, u32)>,
    /// 按了很多次、一次都沒放出來的技能
    pub mute: Vec<String>,
    /// 從什麼時候打到什麼時候，和戰鬥紀錄同一種時間
    pub span: (f64, f64),
    /// 以下來自遊戲的戰鬥紀錄，會晚幾分鐘才有
    pub best: Option<Best>,
    pub fate: Option<Death>,
    /// 紀錄已經讀到這一場之後，不會再有新的
    pub known: bool,
    /// 日記裡記了哪些
    pub mark: Mark,
}

impl Fight {
    /// 遊戲還沒把這一場寫進紀錄
    pub fn waiting(&self, feed: &Feed) -> bool {
        !self.known && feed.alive() && combat_feed::now() - self.span.1 < WAIT
    }
}

/// 打過的每一場，新的在前
#[derive(Default)]
pub(super) struct FightLog {
    now: Option<Fight>,
    started: Option<Instant>,
    last_key: Option<Instant>,
    in_combat: bool,
    pub list: VecDeque<Fight>,
    /// 開主控台到現在共幾場
    pub count: u32,
    /// 有幾場值得自己跳出報告
    pub worth: u64,
    /// 打這麼久才值得自己跳出報告
    pub long: Duration,
    /// 上次補資料時：（紀錄的版本, 打了幾場）
    filled: (u64, u32),
}

impl FightLog {
    pub fn begin(&mut self, at: Instant) {
        let from = combat_feed::now() - at.elapsed().as_secs_f64();
        self.now = Some(Fight { span: (from, from), ..Fight::default() });
        (self.started, self.last_key) = (Some(at), None);
    }

    pub fn combat(&mut self, on: bool) {
        self.in_combat = on;
        if !on {
            self.last_key = None; // 沒在打的時間不算停頓
        }
    }

    pub fn key(&mut self, name: String, at: Instant) {
        let Some(f) = &mut self.now else { return };
        let gap = self.last_key.replace(at).map_or(0.0, |t| at.saturating_duration_since(t).as_secs_f64());
        if gap > PAUSE {
            f.idle = (f.idle.0 + 1, f.idle.1.max(gap));
        }
        match f.presses.iter_mut().find(|p| p.0 == name) {
            Some(p) => p.1 += 1,
            None => f.presses.push((name, 1)),
        }
    }

    pub fn lit(&mut self, slots: Vec<(String, String)>) {
        let Some(f) = &mut self.now else { return };
        for s in slots {
            if !f.lit.contains(&s) {
                f.lit.push(s);
            }
        }
    }

    pub fn bad(&mut self, reason: u8, n: u32) {
        let Some(f) = &mut self.now else { return };
        match f.bad.iter_mut().find(|b| b.0 == reason) {
            Some(b) => b.1 += n,
            None => f.bad.push((reason, n)),
        }
    }

    pub fn mute(&mut self, names: Vec<String>) {
        if let Some(f) = &mut self.now {
            f.mute = names;
        }
    }

    pub fn died(&mut self) {
        if let Some(f) = self.now.as_mut().or(self.list.front_mut()) {
            f.died = true;
        }
    }

    pub fn damage(&mut self, d: &DamageSummary, class: &str) {
        if !d.readable || d.total == 0 {
            return;
        }
        // 結算晚到、下一場已經開打：是上一場的
        let f = if self.in_combat { None } else { self.now.as_mut() };
        let late = f.is_none();
        let Some(f) = f.or(self.list.front_mut()) else { return };
        let new = Hurt::read(d, class);
        match &mut f.hurt {
            Some(_) if late => {}
            Some(h) => h.add(new),
            None => f.hurt = Some(new),
        }
    }

    /// 這一場結束了；`last` 是最後還在打的時間
    pub fn close(&mut self, last: Option<Instant>) {
        let (Some(mut f), Some(a), Some(b)) = (self.now.take(), self.started, last) else { return };
        f.time = b.saturating_duration_since(a);
        f.span.1 = (combat_feed::now() - b.elapsed().as_secs_f64()).max(f.span.0);
        if f.time < SHORT && f.hurt.is_none() || f.presses.is_empty() && f.hurt.is_none() {
            return;
        }
        f.presses.sort_by_key(|p| std::cmp::Reverse(p.1));
        self.count += 1;
        self.worth += u64::from(f.time >= self.long || f.died);
        self.list.push_front(f);
        self.list.truncate(KEEP);
    }

    /// 遊戲寫出新的戰鬥紀錄了，或剛打完一場：補上最痛的一下和倒下的原因
    pub fn fill(&mut self, feed: &Feed) {
        let now = (feed.rev(), self.count);
        if std::mem::replace(&mut self.filled, now) == now {
            return;
        }
        for f in self.list.iter_mut().filter(|f| !f.known) {
            let (from, to) = (f.span.0 - 2.0, f.span.1);
            f.best = feed.best(from, to + 2.0).or(f.best.take());
            f.fate = feed.death(from, to + LATE).or(f.fate.take());
            f.died |= f.fate.is_some();
            f.known = feed.covers(to + LATE);
        }
    }

    /// 正在打木樁，這一場不進日記
    pub fn practice(&mut self) {
        if let Some(f) = &mut self.now {
            f.mark.skip = true;
        }
    }

    /// 打完的和晚到的資料記進日記；有變就回傳 true
    pub fn write(&mut self, book: &mut Book, now: Now) -> bool {
        let mut new = false;
        // 舊的先記，紀錄才不會算反
        for f in self.list.iter_mut().rev() {
            let e = Entry {
                hurt: f.hurt.as_ref().map(|h| (h.total, h.secs)),
                best: f.best.as_ref(),
                fell: f.died,
                fate: f.fate.as_ref().map(|d| (d.who.as_str(), d.spell.as_str(), death::advice(d).into_iter().next().unwrap_or_default())),
            };
            new |= book.note(&mut f.mark, &e, now);
        }
        new
    }

    /// 除了第 `i` 場，其他場合起來的每秒傷害；場數太少就不比
    fn usual(&self, i: usize) -> Option<f64> {
        let h: Vec<&Hurt> = self.list.iter().enumerate().filter(|(n, _)| *n != i).filter_map(|(_, f)| f.hurt.as_ref()).collect();
        let secs: f64 = h.iter().map(|h| h.secs).sum();
        (h.len() >= 3 && secs > 0.0).then(|| h.iter().map(|h| h.total as f64).sum::<f64>() / secs)
    }
}

/// 一兩句提醒，要緊的在前。`usual` 是平常的每秒傷害，`save` 是低血保命有沒有開
fn tips(f: &Fight, usual: Option<f64>, save: bool) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(d) = &f.fate {
        let again = if f.mark.times > 1 { format!("，第 {} 次了", f.mark.times) } else { String::new() };
        out.push(format!("這一場倒下了：{}{again}", death::how(d)));
        out.extend(death::advice(d).into_iter().next());
    } else if f.died {
        out.push(if save { "這一場倒下了：少拉一點怪，血太低先跑開".to_owned() } else { "這一場倒下了：「防護」頁的「低血保命」沒有開".to_owned() });
    }
    if f.mark.record {
        out.push("新紀錄：這是你打過最高的每秒傷害".to_owned());
    }
    if !f.lit.is_empty() {
        let n: Vec<_> = f.lit.iter().map(|l| l.1.as_str()).collect();
        out.push(format!("「{}」亮了卻沒按，因為設定檔沒開", n.join("」「")));
    }
    if let Some(n) = f.mute.first() {
        out.push(format!("「{n}」按了很多次都沒放出來，鍵位可能和遊戲裡不一樣"));
    }
    // 能量不夠很平常；次數少的不提
    let all: u32 = f.bad.iter().filter(|b| b.0 != 6).map(|b| b.1).sum();
    if let Some((r, _)) = f.bad.iter().filter(|b| !matches!(b.0, 0 | 6)).max_by_key(|b| b.1).filter(|_| all >= 5) {
        out.push(format!("有 {all} 次沒放出來，多半是{}", crate::cast_report::reason_text(*r).0));
    }
    let hurt = f.hurt.as_ref();
    if hurt.is_some_and(|h| h.skill == 0 && h.secs >= 8.0) {
        out.push("傷害全是普通攻擊，技能沒打中：可能離怪太遠，或鍵位和遊戲裡不一樣".to_owned());
    } else if f.presses.is_empty() {
        out.push("這一場沒有送出任何按鍵".to_owned());
    } else if f.idle.0 >= 2 || f.idle.1 >= 5.0 {
        out.push(format!("有 {} 次停了 3 秒以上沒按技能（最長 {:.0} 秒），多半在等能量或離怪太遠", f.idle.0, f.idle.1));
    }
    if let (Some(d), Some(u)) = (hurt.map(Hurt::dps), usual.filter(|u| *u > 0.0 && !f.mark.record)) {
        let p = (d / u - 1.0) * 100.0;
        if p.abs() >= 20.0 {
            out.push(format!("每秒傷害比平常{} {:.0}%", if p > 0.0 { "多" } else { "少" }, p.abs()));
        }
    }
    if out.is_empty() {
        out.push("打得很順，沒有要改的地方".to_owned());
    }
    out.truncate(2);
    out
}

/// 1234567 → 123.5 萬
pub(super) fn big(n: u64) -> String {
    match n {
        100_000_000.. => format!("{:.1} 億", n as f64 / 1e8),
        100_000.. => format!("{:.1} 萬", n as f64 / 1e4),
        _ => fight::comma(n),
    }
}

/// 報告頁上面那一塊
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct ReportTop {
    pub head: String,
    pub line: String,
    /// （名稱, 長條占最長那條的千分之幾, 右邊的字）
    pub rows: Vec<(String, i32, String)>,
    /// 每一列是哪一種技能；空的＝都不標
    pub hits: Vec<Hit>,
    pub tips: Vec<String>,
    /// 右上角：最痛的一下
    pub best: Option<(String, Hit)>,
}

/// 「剔骨 59　暴擊」；`wait`＝遊戲還沒寫出來
fn hardest(f: &Fight, wait: bool) -> Option<(String, Hit)> {
    match &f.best {
        Some(b) => Some((format!("{}{} {}{}", if b.pet { "寵物 " } else { "" }, b.spell, big(b.amount), if b.crit { "　暴擊" } else { "" }), Hit::of(&b.spell))),
        None => wait.then(|| ("等遊戲寫出紀錄…".to_owned(), Hit::Plain)),
    }
}

fn top(f: &Fight, i: usize, usual: Option<f64>, save: bool, wait: bool) -> ReportTop {
    let s = f.time.as_secs();
    let when = if i == 0 { "上一場".to_owned() } else { format!("前 {} 場", i + 1) };
    let keys: u32 = f.presses.iter().map(|p| p.1).sum();
    let times = |name: &str| f.presses.iter().find(|p| crate::class_logic::base_name(&p.0) == name).map_or(String::new(), |p| format!("　按 {} 次", p.1));
    let part = |v: u64, max: u64| (v * 1000 / max.max(1)) as i32;
    let (line, rows): (_, Vec<(String, i32, String)>) = match &f.hurt {
        Some(h) => {
            let max = h.spells.first().map_or(1, |s| s.1);
            let rows = h.spells.iter().take(ROWS).map(|(n, a)| (n.clone(), part(*a, max), format!("{}　{:.0}%{}", big(*a), *a as f64 * 100.0 / h.total as f64, times(n))));
            (format!("總傷害 {}　每秒 {}　按了 {keys} 次", big(h.total), big(h.dps().round() as u64)), rows.collect())
        }
        None => {
            let max = f.presses.first().map_or(1, |p| u64::from(p.1));
            let rows = f.presses.iter().take(ROWS).map(|(n, c)| (n.clone(), part(u64::from(*c), max), format!("按 {c} 次")));
            (format!("遊戲沒給傷害數字，只列按了幾次；共 {keys} 次"), rows.collect())
        }
    };
    let hits = rows.iter().map(|r| Hit::of(&r.0)).collect();
    ReportTop { head: format!("{when}　{}:{:02}", s / 60, s % 60), line, rows, hits, tips: tips(f, usual, save), best: hardest(f, wait) }
}

/// 打完自己跳出報告，過一會兒或又開打就回戰鬥畫面
#[derive(Default)]
pub(super) struct AutoReport {
    seen: u64,
    up: Option<Instant>,
}

impl AutoReport {
    pub fn since(worth: u64) -> Self {
        Self { seen: worth, up: None }
    }

    pub fn step(&mut self, worth: u64, open: bool, fighting: bool, now: Instant, stay: Duration, path: &mut Vec<usize>) {
        if let Some(t) = self.up {
            if *path != [FIGHT, REPORT] {
                self.up = None;
            } else if fighting || now.duration_since(t) > stay {
                self.up = None;
                path.pop();
            }
        }
        if std::mem::replace(&mut self.seen, worth) != worth && open && !fighting && *path == [FIGHT] {
            path.push(REPORT);
            self.up = Some(now);
        }
    }

    /// 使用者在報告上按了東西，就讓他自己離開
    pub fn stay(&mut self) {
        self.up = None;
    }
}

impl ControllerApp {
    /// 截圖用的兩場，看得到報告頁的排版
    pub(super) fn snapshot_fight(&mut self) {
        let hurt = Hurt { total: 35_210, secs: 35.0, skill: 19_000, spells: vec![("普通攻擊".into(), 16_210), ("邪惡攻擊".into(), 13_100), ("剔骨".into(), 5_900)] };
        let f = Fight { time: Duration::from_secs(35), presses: vec![("邪惡攻擊".into(), 14), ("剔骨".into(), 3)], idle: (2, 6.2), hurt: Some(hurt), died: true, bad: vec![(1, 9), (2, 3)], best: Some(Best { spell: "剔骨".into(), amount: 2_950, crit: true, pet: false }), fate: Some(death::sample()), known: true, ..Default::default() };
        self.fight.log.list = [f.clone(), Fight { hurt: None, ..f }].into();
        self.fight.log.count = 2;
    }

    pub(super) fn report_page(&self, live: bool, save: bool) -> (ReportTop, Vec<Cell>) {
        let log = &self.fight.log;
        let mut cells = vec![cell(2, 3, "返回", "", Look::Plain, Act::Seen)];
        let n = log.list.len();
        let i = self.s31_panel.report_at % n.max(1);
        let feed = &self.s31_panel.feed;
        // 倒下了：說得出原因、或等一下就有
        let fell = log.list.get(i).filter(|f| f.fate.is_some() || f.died && f.waiting(feed));
        if live {
            cells.push(cell(0, 3, "停止戰鬥循環", "按一下就停", Look::On, Act::Combat));
        } else if let Some(f) = fell {
            cells.push(death::entry(0, f.fate.as_ref()));
        } else {
            cells.push(cell(0, 3, "木樁測試", "找出傷害最高的順序", Look::Plain, Act::Tab(DUMMY)));
        }
        if n == 0 {
            let tips = vec!["戰鬥循環在跑時，打完一隻怪就會記一筆".to_owned()];
            cells.push(book::entry(1, 3));
            return (ReportTop { head: "還沒有打過".to_owned(), tips, ..Default::default() }, cells);
        }
        // 還沒修的才給按鈕；修好了就換回翻頁
        let off: Vec<&(String, String)> = log.list[i].lit.iter().filter(|l| self.fight.is_off(&l.0)).collect();
        if i == 0 && !off.is_empty() {
            cells.push(cell(1, 3, format!("打開{}", off.iter().map(|l| format!("「{}」", l.1)).collect::<String>()), "會存進設定檔，馬上生效", Look::Ask, Act::OpenLit));
        } else if let Some(f) = fell.filter(|_| live && i == 0) {
            cells.push(death::entry(1, f.fate.as_ref()));
        } else if i == 0 && log.list[i].died && fell.is_none() && !save && self.active_profile_summary().is_some_and(|s| !s.reflex_guard.lowhp_key.is_empty()) {
            cells.push(cell(1, 3, "打開低血保命", "血太低時自動按保命技能", Look::Ask, Act::Guard("lowhp", true)));
        } else if n > 1 {
            cells.push(cell(1, 3, if i + 1 < n { "再前一場" } else { "回到最新" }, format!("第 {} 場，這次共 {} 場", log.count as usize - i, log.count), Look::Plain, Act::Next("report")));
        } else {
            cells.push(book::entry(1, 3));
        }
        (top(&log.list[i], i, log.usual(i), save, log.list[i].waiting(feed)), cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage_strip::SpellDamage;

    fn hit(total: u64, secs: f64, spells: &[(u32, u64)]) -> DamageSummary {
        DamageSummary { readable: true, total, duration_s: secs, dps: None, spells: spells.iter().map(|(id, amount)| SpellDamage { id: *id, amount: *amount }).collect() }
    }

    #[test]
    fn a_fight_becomes_a_report() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut g = FightLog::default();
        g.begin(t);
        g.combat(true);
        for s in [1, 2, 9, 10] {
            g.key("邪惡攻擊".into(), at(s));
        }
        g.key("剔骨".into(), at(11));
        g.combat(false);
        g.damage(&hit(352, 35.0, &[(6603, 162), (1752, 161), (196_819, 29)]), "rogue");
        assert!(g.list.is_empty());
        g.close(Some(at(35)));
        assert_eq!((g.count, g.worth, g.list.len()), (1, 1, 1));
        let r = top(&g.list[0], 0, None, true, false);
        assert_eq!(r.head, "上一場　0:35");
        assert_eq!(r.line, "總傷害 352　每秒 10　按了 5 次");
        assert_eq!(r.rows[0], ("普通攻擊".into(), 1000, "162　46%".into()));
        assert_eq!(r.hits, [Hit::Plain, Hit::Plain, Hit::Finish]);
        assert_eq!(r.rows[1], ("邪惡攻擊".into(), 993, "161　46%　按 4 次".into()));
        assert!(r.tips[0].contains("1 次") && r.tips[0].contains("7 秒"), "{:?}", r.tips);
    }

    #[test]
    fn late_damage_goes_to_the_fight_it_belongs_to() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut g = FightLog { long: Duration::from_secs(20), ..Default::default() };
        g.damage(&hit(9, 9.0, &[]), "rogue"); // 主控台打開前的
        g.begin(t);
        g.key("甲".into(), t);
        g.close(Some(at(10)));
        g.begin(at(16));
        g.combat(true);
        g.damage(&hit(100, 10.0, &[(1752, 100)]), "rogue");
        g.damage(&hit(7, 1.0, &[]), "rogue");
        assert_eq!(g.list[0].hurt.as_ref().unwrap().total, 100);
        assert!(g.now.as_ref().unwrap().hurt.is_none());
        assert_eq!(g.worth, 0, "太短不跳");
        // 中間只停一下的兩波怪算一場，傷害加起來
        g.combat(false);
        g.damage(&hit(50, 5.0, &[(1752, 50)]), "rogue");
        g.damage(&hit(70, 5.0, &[(1752, 30), (6603, 40)]), "rogue");
        g.close(Some(at(30)));
        let h = g.list[0].hurt.as_ref().unwrap();
        assert_eq!((h.total, h.spells[0].clone(), h.skill), (120, ("邪惡攻擊".into(), 80), 80));
        // 什麼都沒做的不記
        g.begin(at(40));
        g.close(Some(at(60)));
        assert_eq!(g.count, 2);
    }

    #[test]
    fn tips_are_for_people() {
        let f = |skill, secs| Fight { presses: vec![("甲".into(), 5)], hurt: Some(Hurt { total: 100, secs, skill, ..Default::default() }), ..Default::default() };
        assert!(tips(&f(0, 25.0), None, true)[0].contains("普通攻擊"));
        assert_eq!(tips(&f(60, 10.0), Some(10.0), true), ["打得很順，沒有要改的地方"]);
        assert_eq!(tips(&f(60, 10.0), Some(5.0), true), ["每秒傷害比平常多 100%"]);
        assert_eq!(tips(&f(60, 10.0), Some(20.0), true), ["每秒傷害比平常少 50%"]);
        let mut new = f(60, 10.0);
        new.mark.record = true;
        assert_eq!(tips(&new, Some(5.0), true), ["新紀錄：這是你打過最高的每秒傷害"], "不要再說一次比平常多");
        let dead = Fight { died: true, ..f(60, 10.0) };
        assert!(tips(&dead, None, false)[0].contains("低血保命"));
        assert_eq!((big(352), big(1_234_567)), ("352".into(), "123.5 萬".into()));
    }

    #[test]
    fn the_combat_log_comes_late() {
        let (text, t) = combat_feed::tests::story();
        let f = Fight { span: (t + 1.0, t + 4.0), presses: vec![("剔骨".into(), 1)], ..Default::default() };
        let mut g = FightLog { list: [f.clone(), Fight { span: (t - 90.0, t - 60.0), ..f }].into(), count: 2, ..Default::default() };
        g.fill(&Feed::default());
        assert!(!g.list[0].known);
        assert_eq!(top(&g.list[0], 0, None, true, true).best, Some(("等遊戲寫出紀錄…".into(), Hit::Plain)));
        let feed = Feed::of(&text);
        g.fill(&feed);
        let r = top(&g.list[0], 0, None, true, false);
        assert_eq!(r.best, Some(("剔骨 59　暴擊".into(), Hit::Finish)));
        assert!(r.tips[0].contains("被「測試狼」的「撕咬」打死"), "{:?}", r.tips);
        // 進日記，再倒一次就說第幾次
        let mut book = Book::default();
        let now = Now { name: "測試角色", level: 9, date: "2026-01-02" };
        assert!(g.write(&mut book, now) && !g.write(&mut book, now));
        assert_eq!((book.days("測試角色")[0].fights, book.days("測試角色")[0].falls), (2, 1));
        let mut again = FightLog { list: [Fight { mark: Mark::default(), ..g.list[0].clone() }].into(), ..Default::default() };
        assert!(again.write(&mut book, now));
        assert!(tips(&again.list[0], None, true)[0].ends_with("打死，第 2 次了"));
        assert!(g.list[0].died && !g.list[0].known, "紀錄只到倒下那一刻，後面可能還有");
        assert!(g.list[1].known && g.list[1].best.is_none() && !g.list[1].died, "別場的不要算進來");
        assert_eq!(top(&g.list[1], 1, None, true, false).best, None);
    }

    #[test]
    fn says_why_skills_did_not_go_off() {
        let f = |bad: &[(u8, u32)], mute: &[&str]| Fight { presses: vec![("甲".into(), 30)], bad: bad.to_vec(), mute: mute.iter().map(|m| (*m).to_owned()).collect(), ..Default::default() };
        assert_eq!(tips(&f(&[(6, 40), (1, 9), (2, 3)], &[]), None, true), ["有 12 次沒放出來，多半是離太遠"]);
        assert_eq!(tips(&f(&[(6, 40), (1, 3)], &[]), None, true), ["打得很順，沒有要改的地方"]);
        assert!(tips(&f(&[], &["剔骨"]), None, true)[0].contains("鍵位"));
    }

    #[test]
    fn says_which_skill_was_left_out() {
        let t = Instant::now();
        let mut g = FightLog::default();
        g.begin(t);
        g.key("剔骨".into(), t);
        g.lit(vec![("Skill_6".into(), "邪惡攻擊".into())]);
        g.lit(vec![("Skill_6".into(), "邪惡攻擊".into())]);
        g.close(Some(t + Duration::from_secs(9)));
        assert_eq!(tips(&g.list[0], None, true), ["「邪惡攻擊」亮了卻沒按，因為設定檔沒開"]);
    }

    #[test]
    fn shows_itself_between_fights() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut a = AutoReport::default();
        let mut p = vec![FIGHT];
        let stay = Duration::from_secs(20);
        a.step(1, true, false, t, stay, &mut p);
        assert_eq!(p, [FIGHT, REPORT]);
        a.step(1, true, true, at(3), stay, &mut p);
        assert_eq!(p, [FIGHT], "又開打就回去");
        a.step(2, true, false, at(4), stay, &mut p);
        a.step(2, true, false, at(30), stay, &mut p);
        assert_eq!(p, [FIGHT], "時間到");
        p = vec![MENU];
        a.step(3, true, false, at(31), stay, &mut p);
        assert_eq!(p, [MENU], "正在看別頁不打擾");
        p = vec![FIGHT, REPORT];
        a.step(3, true, true, at(99), stay, &mut p);
        assert_eq!(p, [FIGHT, REPORT], "自己點進來的不收");
    }
}
