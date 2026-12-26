//! S31 的「招式冷卻」：哪些招好了、哪些還要等多久。
//!
//! 插件回報哪一格放成功（`cast_report.rs`），冷卻時間用遊戲給的基本值（`skill_book.rs`）自己倒數。
//! 急速和天賦會讓它更快好，所以倒數是「最多還要等這麼久」；沒看到放過的就說不知道，不亂猜。

use super::*;
use crate::skill_book::{key_of, node_of, Skill};
use std::collections::{BTreeMap, HashMap};

/// 冷卻比這個短的不用列（毫秒）
const LEAST: u32 = 5_000;
/// 比算好的時間早這麼多就放出來，表示能連放或會提早好
const EARLY: Duration = Duration::from_millis(1500);
/// 一頁幾招；戰鬥畫面那一行最多幾招
const EACH: usize = 9;
const LINE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum State {
    Ready,
    /// 還要幾秒；`true`＝這招提早好過，只是大約
    Wait(u32, bool),
    /// 沒看到放過，也還沒看夠久
    Unknown,
}

/// 一招：第幾格、名稱、冷卻毫秒、現在怎樣
type Row = (u8, String, u32, State);

#[derive(Default)]
pub(super) struct Cool {
    /// （角色, 技能編號）→（最近一次放出來, 提早好過）
    last: HashMap<(String, u32), (Instant, bool)>,
    /// 每一格上次處理到哪一次
    seen: BTreeMap<String, Instant>,
    /// 從什麼時候起一直有收到插件回報
    since: Option<Instant>,
    /// 在等的大招：（技能編號, 名稱, 什麼時候好）
    wait: Vec<(u32, String, Instant)>,
}

impl Cool {
    fn note(&mut self, who: &str, s: &Skill, at: Instant) {
        let cd = Duration::from_millis(s.cooldown_ms.into());
        let old = self.last.get(&(who.to_owned(), s.id));
        let early = old.is_some_and(|(t, e)| *e || *t + cd > at + EARLY);
        self.last.insert((who.to_owned(), s.id), (at, early));
        if s.cooldown_ms >= voice::BIG {
            self.wait.retain(|w| w.0 != s.id);
            self.wait.push((s.id, s.name.clone(), at + cd));
        }
    }

    /// 剛好的大招
    fn done(&mut self, now: Instant) -> Vec<String> {
        let (ok, wait) = std::mem::take(&mut self.wait).into_iter().partition(|w| w.2 <= now);
        self.wait = wait;
        ok.into_iter().map(|w| w.1).collect()
    }

    fn state(&self, who: &str, s: &Skill, now: Instant) -> State {
        let cd = Duration::from_millis(s.cooldown_ms.into());
        let last = self.last.get(&(who.to_owned(), s.id));
        if let Some((at, early)) = last {
            let left = (*at + cd).saturating_duration_since(now);
            if !left.is_zero() {
                return State::Wait(left.as_secs_f64().ceil() as u32, *early);
            }
        }
        // 從放出來到現在一直都有在看，或看得夠久，才敢說好了
        let sure = self.since.is_some_and(|t| last.is_some_and(|l| l.0 >= t) || now.saturating_duration_since(t) >= cd);
        if sure { State::Ready } else { State::Unknown }
    }

    /// 要等冷卻的招；同一招放兩格只列一次
    fn rows(&self, who: &str, all: &BTreeMap<u8, Skill>, now: Instant) -> Vec<Row> {
        let mut ids = Vec::new();
        all.iter()
            .filter(|(_, s)| s.cooldown_ms >= LEAST && !ids.contains(&s.id) && {
                ids.push(s.id);
                true
            })
            .map(|(slot, s)| (*slot, s.name.clone(), s.cooldown_ms, self.state(who, s, now)))
            .collect()
    }
}

/// 83 → 1:23；不到一分鐘就寫秒
fn left(secs: u32) -> String {
    if secs < 60 { format!("{secs} 秒") } else { format!("{}:{:02}", secs / 60, secs % 60) }
}

/// 戰鬥畫面上那一行；放不下時留冷卻最長的，順序照快捷列
fn line(rows: &[Row]) -> String {
    let mut known: Vec<&Row> = rows.iter().filter(|r| r.3 != State::Unknown).collect();
    known.sort_by_key(|r| std::cmp::Reverse(r.2));
    known.truncate(LINE);
    known.sort_by_key(|r| r.0);
    let say = |r: &&Row| match r.3 {
        State::Wait(n, early) => format!("{} {}{}", r.1, if early { "約 " } else { "" }, left(n)),
        _ => format!("{} 好了", r.1),
    };
    known.iter().map(say).collect::<Vec<_>>().join("　")
}

fn page(rows: &[Row], at: usize) -> Vec<Cell> {
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back), cell(0, 3, "技能說明", "作用、消耗", Look::Plain, Act::Tab(SPELLS))];
    if rows.is_empty() {
        out.push(cell(0, 0, "還沒有要等冷卻的招", "學到冷卻 5 秒以上的技能、放上快捷列後，會列在這裡", Look::Plain, Act::Seen).wide(3).still());
        return out;
    }
    let pages = rows.len().div_ceil(EACH);
    let at = at % pages;
    for (i, (slot, name, cd, state)) in rows.iter().skip(at * EACH).take(EACH).enumerate() {
        let key = format!("{}{}", key_of(*slot), if *slot > 10 { "" } else { " 鍵" });
        let c = |value| cell(i as i32 % 3, i as i32 / 3, name.clone(), value, Look::Plain, Act::Seen).still();
        out.push(match state {
            State::Ready => c(format!("{key}　好了")).icon(paint::DONE, Tone::Good),
            State::Wait(n, early) => {
                let gone = 1000 - (i64::from(*n) * 1_000_000 / i64::from(*cd)).clamp(0, 1000);
                Cell { bar: Some(gone as i32), ..c(format!("{key}　{}還要 {}", if *early { "約" } else { "" }, left(*n))) }
            }
            State::Unknown => c(format!("{key}　放過才會倒數")),
        });
    }
    if pages > 1 {
        out.push(cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", at + 1), Look::Plain, Act::Next("cool")));
    }
    out
}

impl ControllerApp {
    /// 記下剛放出來的招
    pub(super) fn tick_cool(&mut self) {
        let cast = if self.vision.is_combat_running() { self.vision.snapshot().cast } else { Default::default() };
        let done = self.s31_panel.cool.done(Instant::now());
        // 沒在打就不用說
        if cast.live && !done.is_empty() {
            self.say(voice::Say::Cool, &format!("{}好了", done.join("、")));
        }
        if !cast.live {
            self.s31_panel.cool.since = None;
            return;
        }
        self.s31_panel.cool.since.get_or_insert_with(Instant::now);
        if self.s31_panel.cool.seen == cast.done {
            return;
        }
        let (who, all) = self.spells_of();
        let cool = &mut self.s31_panel.cool;
        for (slot, s) in &all {
            let node = node_of(*slot);
            if let Some(at) = cast.done.get(&node).filter(|t| cool.seen.get(&node) != Some(*t)) {
                cool.note(&who, s, *at);
            }
        }
        cool.seen = cast.done;
    }

    /// （戰鬥畫面那一行, 幾招好了；沒有要等冷卻的招就是 None）
    pub(super) fn cool_now(&self) -> (String, Option<usize>) {
        let (who, all) = self.spells_of();
        let rows = self.s31_panel.cool.rows(&who, &all, Instant::now());
        (line(&rows), (!rows.is_empty()).then(|| rows.iter().filter(|r| r.3 == State::Ready).count()))
    }

    pub(super) fn cool_page(&self) -> Vec<Cell> {
        let (who, all) = self.spells_of();
        page(&self.s31_panel.cool.rows(&who, &all, Instant::now()), self.s31_panel.cool_at)
    }

    /// 截圖用
    pub(super) fn snapshot_cool(&mut self) {
        let (who, all) = self.spells_of();
        let now = Instant::now();
        let cool = &mut self.s31_panel.cool;
        for s in all.values().filter(|s| s.cooldown_ms == 120_000) {
            cool.last.insert((who.clone(), s.id), (now, false));
        }
        cool.since = now.checked_sub(Duration::from_secs(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(id: u32, name: &str, secs: u32) -> Skill {
        Skill { id, name: name.into(), cooldown_ms: secs * 1000, ..Default::default() }
    }

    #[test]
    fn counts_down_only_what_it_saw() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let run = skill(1, "疾跑", 120);
        let mut c = Cool::default();
        assert_eq!(c.state("甲", &run, t), State::Unknown);
        c.since = Some(t);
        assert_eq!(c.state("甲", &run, at(119)), State::Unknown, "開主控台之前可能放過");
        assert_eq!(c.state("甲", &run, at(120)), State::Ready);
        c.note("甲", &run, at(130));
        assert_eq!(c.state("甲", &run, at(150)), State::Wait(100, false));
        assert!(c.done(at(249)).is_empty());
        assert_eq!((c.done(at(250)), c.done(at(251))), (vec!["疾跑".to_owned()], vec![]), "只說一次");
        assert_eq!(c.state("乙", &run, at(119)), State::Unknown, "別的角色不算");
        assert_eq!(c.state("甲", &run, at(250)), State::Ready);
        // 中間停掉過：那段時間可能又放了
        c.since = Some(at(260));
        assert_eq!(c.state("甲", &run, at(261)), State::Unknown);
        c.since = None;
        assert_eq!(c.state("甲", &run, at(200)), State::Wait(50, false), "停掉循環還是照樣倒數");
    }

    #[test]
    fn early_ones_are_only_about() {
        let t = Instant::now();
        let s = skill(1, "鋒銳射擊", 18);
        let mut c = Cool { since: Some(t), ..Cool::default() };
        c.note("甲", &s, t);
        c.note("甲", &s, t + Duration::from_secs(17));
        assert_eq!(c.state("甲", &s, t + Duration::from_secs(20)), State::Wait(15, false), "差一點點是誤差");
        c.note("甲", &s, t + Duration::from_secs(22));
        assert!(c.wait.is_empty(), "冷卻短的不說");
        assert_eq!(c.state("甲", &s, t + Duration::from_secs(25)), State::Wait(15, true), "可以連放");
    }

    #[test]
    fn lists_each_skill_once() {
        let t = Instant::now();
        let all: BTreeMap<u8, Skill> = [(1, skill(9, "邪惡攻擊", 0)), (2, skill(1, "腳踢", 15)), (3, skill(2, "偷襲", 1)), (7, skill(1, "腳踢", 15)), (11, skill(3, "疾跑", 120))].into();
        let mut c = Cool { since: Some(t), ..Cool::default() };
        c.note("甲", &all[&11], t);
        let now = t + Duration::from_secs(37);
        let rows = c.rows("甲", &all, now);
        assert_eq!(rows.iter().map(|r| (r.0, r.1.as_str())).collect::<Vec<_>>(), [(2, "腳踢"), (11, "疾跑")]);
        assert_eq!(line(&rows), "腳踢 好了　疾跑 1:23");
        let p = page(&rows, 0);
        assert!(p.iter().any(|c| c.value == "2 鍵　好了" && c.bar.is_none()));
        assert!(p.iter().any(|c| c.value == "Shift+1　還要 1:23" && c.bar == Some(309)));
    }

    #[test]
    fn two_pages_that_link_to_each_other_do_not_pile_up() {
        let mut p = vec![FIGHT];
        for _ in 0..3 {
            go(&mut p, Act::Tab(COOL));
            go(&mut p, Act::Tab(SPELLS));
        }
        assert_eq!(p, [FIGHT, COOL, SPELLS]);
    }

    #[test]
    fn many_skills_still_fit() {
        let rows: Vec<Row> = (1..=20).map(|n| (n, format!("招{n}"), 10_000 * u32::from(n), if n == 20 { State::Unknown } else { State::Ready })).collect();
        assert_eq!(line(&rows), "招16 好了　招17 好了　招18 好了　招19 好了");
        let seen: usize = (0..3).map(|p| page(&rows, p).iter().filter(|c| c.act.is_none()).count()).sum();
        assert_eq!(seen, 20);
        assert_eq!((page(&rows, 0).len(), page(&[], 0).len(), line(&[])), (12, 3, String::new()));
    }
}
