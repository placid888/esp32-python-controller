//! 「今日目標」：自己訂今天要升幾級、打幾場、玩多久、釣幾個、賺多少，做到時用說的通知。
//!
//! 進度和「今天的成果」用同一份紀錄；目標每天一樣，隔天從頭算。

use super::*;
use crate::s31_more::{Goals, KINDS};

/// 多久看一次有沒有做到
const LOOK: Duration = Duration::from_secs(2);
const NAMES: [(&str, &str, &str); KINDS] = [("g_level", "升級", "級"), ("g_fights", "打怪", "場"), ("g_minutes", "玩多久", "分"), ("g_fish", "釣魚", "個"), ("g_gold", "賺錢", "金")];

/// 哪一天、哪個角色，已經做到（說過）的有哪些
#[derive(Default)]
pub(super) struct Told {
    looked: Option<Instant>,
    who: (String, String),
    done: [bool; KINDS],
}

impl Told {
    /// 回傳剛做到的。換了一天、換了角色、剛打開主控台時，已經做到的不再說一次
    fn step(&mut self, who: (String, String), goal: [u16; KINDS], now: [u32; KINDS]) -> Vec<usize> {
        let fresh = self.who != who;
        self.who = who;
        let mut out = Vec::new();
        for i in 0..KINDS {
            let ok = goal[i] > 0 && now[i] >= u32::from(goal[i]);
            if ok && !fresh && !self.done[i] {
                out.push(i);
            }
            self.done[i] = ok;
        }
        out
    }
}

fn page(g: &Goals, now: [u32; KINDS]) -> Vec<Cell> {
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back), cell(1, 3, "今天的成果", "全部的紀錄", Look::Plain, Act::Tab(TODAY))];
    if g.none() {
        out.push(cell(0, 0, "今天還沒有訂目標", "訂幾個小目標，做到時會告訴你", Look::Plain, Act::Seen).wide(3).still());
        out.push(cell(0, 1, "幫我訂", "照你平常玩的量", Look::Plain, Act::Next("goal_auto")).wide(2));
        out.push(cell(0, 3, "自己訂", "升級、打怪、釣魚…", Look::Plain, Act::Tab(GOAL_SET)));
        return out;
    }
    out.push(cell(0, 3, "改目標", "加減或拿掉", Look::Plain, Act::Tab(GOAL_SET)));
    for (n, (i, goal)) in g.all().into_iter().enumerate().filter(|x| x.1 > 0).enumerate() {
        let (_, name, unit) = NAMES[i];
        let part = (u64::from(now[i]) * 1000 / u64::from(goal)).min(1000) as i32;
        let done = part >= 1000;
        let value = if done { format!("做到了，現在 {} {unit}", now[i]) } else { format!("還差 {} {unit}", u32::from(goal) - now[i]) };
        let c = cell(n as i32 % 3, n as i32 / 3, format!("{name} {} / {goal}", now[i].min(9999)), value, Look::Plain, Act::Seen).still();
        out.push(Cell { bar: Some(part), ..if done { c.icon(paint::DONE, Tone::Good) } else { c.icon(paint::FLAG, Tone::Calm) } });
    }
    out
}

fn set_page(g: &Goals) -> Vec<Cell> {
    let mut out: Vec<Cell> = NAMES
        .iter()
        .zip(g.all())
        .enumerate()
        .map(|(i, ((id, name, unit), v))| cell(i as i32 % 3, i as i32 / 3, *name, if v == 0 { "不訂".to_owned() } else { format!("{v} {unit}") }, Look::Plain, Act::Step(id, 0)))
        .collect();
    out.push(cell(0, 3, "幫我訂", "照你平常玩的量", Look::Plain, Act::Next("goal_auto")));
    out.push(if g.none() { cell(1, 3, "全部拿掉", "現在沒有目標", Look::Off, Act::Next("goal_none")) } else { cell(1, 3, "全部拿掉", "今天不訂目標", Look::Plain, Act::Next("goal_none")) });
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

/// 做到幾個、一共幾個
fn count(g: &Goals, now: [u32; KINDS]) -> (usize, usize) {
    let set: Vec<_> = g.all().into_iter().zip(now).filter(|x| x.0 > 0).collect();
    (set.iter().filter(|x| x.1 >= u32::from(x.0)).count(), set.len())
}

impl ControllerApp {
    fn goal_now(&self) -> [u32; KINDS] {
        let who = self.record_name();
        let day = self.quest_guide.reminders.progress.days(&who).0.unwrap_or_default();
        let date = crate::progress::today();
        let fights = self.s31_panel.book.days(&who).iter().find(|d| d.date == date).map_or(0, |d| d.fights);
        let up = |v: i64| u32::try_from(v).unwrap_or(0);
        [up(day.to / 100 - day.from / 100), day.fights.max(fights), (day.secs / 60.0) as u32, day.fish, up(day.money().unwrap_or(0) / 10_000)]
    }

    /// 做到了就說
    pub(super) fn tick_goals(&mut self) {
        let fish = std::mem::take(&mut self.loot.fresh);
        if fish > 0 {
            self.quest_guide.reminders.progress.fished(fish);
        }
        if self.s31_panel.told.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.s31_panel.told.looked = Some(Instant::now());
        let (goal, now) = (self.s31_more.goals.all(), self.goal_now());
        let who = (crate::progress::today(), self.record_name());
        let new = self.s31_panel.told.step(who, goal, now);
        if new.is_empty() {
            return;
        }
        let what: Vec<_> = new.iter().map(|i| format!("{} {} {}", NAMES[*i].1, goal[*i], NAMES[*i].2)).collect();
        let (n, all) = count(&self.s31_more.goals, now);
        let said = if n == all { format!("今天的目標全部做到了：{}", what.join("、")) } else { format!("目標做到了：{}，還剩 {} 個", what.join("、"), all - n) };
        self.push_log(format!("[今日目標] {said}"));
        self.say(Say::Goal, &said);
        self.s31_panel.msg = Some((said, Instant::now()));
    }

    pub(super) fn goal_pages(&self) -> (Vec<Cell>, Vec<Cell>) {
        (page(&self.s31_more.goals, self.goal_now()), set_page(&self.s31_more.goals))
    }

    /// 照平常的量：之前有玩的日子平均
    pub(super) fn goal_auto(&mut self) -> String {
        let r = &self.quest_guide.reminders;
        let before = r.progress.days(&self.record_name()).1;
        let days: Vec<_> = before.iter().take(7).filter(|d| d.secs >= 600.0).collect();
        let n = days.len() as u32;
        let usual = (n >= 2).then(|| (days.iter().map(|d| d.fights).sum::<u32>() / n, (days.iter().map(|d| d.secs).sum::<f64>() / 60.0) as u32 / n));
        self.s31_more.goals = Goals::suggest(usual, r.status().is_some_and(|s| s.xp.is_none()));
        self.save_ui_prefs();
        if usual.is_some() { "照你最近玩的量訂好了" } else { "先給一組簡單的，之後可以改" }.to_owned()
    }

    pub(super) fn goal_none(&mut self) -> String {
        self.s31_more.goals = Goals::default();
        self.save_ui_prefs();
        "今天不訂目標".to_owned()
    }

    /// 別頁上的入口
    pub(super) fn goal_entry(&self, col: i32, row: i32) -> Cell {
        let g = &self.s31_more.goals;
        let c = |v| cell(col, row, "今日目標", v, Look::Plain, Act::Tab(GOALS));
        match count(g, self.goal_now()) {
            (_, 0) => c("還沒有訂".to_owned()),
            (a, b) if a == b => c("全部做到了".to_owned()).icon(paint::DONE, Tone::Good),
            (a, b) => c(format!("做到 {a} / {b} 個")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_it_once() {
        let mut t = Told::default();
        let who = |d: &str| (d.to_owned(), "測試角色".to_owned());
        let goal = [1, 30, 0, 0, 0];
        assert!(t.step(who("1"), goal, [1, 0, 0, 0, 0]).is_empty(), "打開主控台前就做到的");
        assert_eq!(t.step(who("1"), goal, [1, 30, 0, 0, 0]), [1]);
        assert!(t.step(who("1"), goal, [1, 31, 0, 0, 0]).is_empty());
        // 目標加高後再做到一次
        assert!(t.step(who("1"), [1, 50, 0, 0, 0], [1, 31, 0, 0, 0]).is_empty());
        assert_eq!(t.step(who("1"), [1, 50, 0, 0, 0], [1, 50, 0, 0, 0]), [1]);
        assert!(t.step(who("2"), goal, [0; KINDS]).is_empty());
        assert_eq!(t.step(who("2"), goal, [1, 0, 0, 0, 0]), [0], "隔天從頭算");
    }

    #[test]
    fn shows_how_far() {
        let g = Goals { level: 1, fights: 30, fish: 20, ..Default::default() };
        let now = [2, 12, 60, 0, 0];
        let p = page(&g, now);
        let find = |l: &str| p.iter().find(|c| c.label == l).unwrap();
        assert_eq!((find("升級 2 / 1").value.as_str(), find("升級 2 / 1").bar), ("做到了，現在 2 級", Some(1000)));
        assert_eq!((find("打怪 12 / 30").value.as_str(), find("打怪 12 / 30").bar), ("還差 18 場", Some(400)));
        assert_eq!((count(&g, now), p.len()), ((1, 3), 6));
        assert!(page(&Goals::default(), now).iter().any(|c| c.act == Some(Act::Next("goal_auto"))));
        assert_eq!(set_page(&g).iter().filter(|c| matches!(c.act, Some(Act::Step(..)))).count(), KINDS);
    }
}
