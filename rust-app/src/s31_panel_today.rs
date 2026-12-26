//! 「今天的成果」：今天升多少、玩多久、打幾場、賺多少，一頁看完，也可以用說的。
//!
//! 資料來自練等進度（`progress.rs`）、戰鬥日記（`fight_book.rs`）和這次釣到的東西。

use super::progress::{earned, gained, span};
use super::report::big;
use super::*;
use crate::fight_book::Day as Fights;
use crate::progress::Day;

/// 今天的資料；沒有的就是 None
#[derive(Default)]
struct Today<'a> {
    day: Option<Day>,
    fights: Option<&'a Fights>,
    /// 上一個有傷害數字的日子，平均每秒傷害
    before: Option<f64>,
    /// 這次開主控台後釣到（幾個, 幾種）
    fish: (u32, usize),
}

impl Today<'_> {
    fn count(&self) -> u32 {
        self.fights.map_or(0, |f| f.fights).max(self.day.as_ref().map_or(0, |d| d.fights))
    }

    /// 今天釣到幾個；還沒收到今天的狀態時，先用這次開主控台後的
    fn fished(&self) -> u32 {
        self.day.as_ref().map(|d| d.fish).filter(|n| *n > 0).unwrap_or(self.fish.0)
    }

    fn empty(&self) -> bool {
        self.day.is_none() && self.fights.is_none() && self.fish.0 == 0
    }

    /// 唸出來的那一段
    fn speech(&self) -> String {
        if self.empty() {
            return "今天還沒有紀錄".to_owned();
        }
        let mut out = Vec::new();
        if let Some(d) = &self.day {
            out.push(format!("今天玩了{}", span(d.secs)));
            if d.to > d.from {
                out.push(gained(d.from, d.to).replace("+", "多了"));
            }
        }
        if self.count() > 0 {
            out.push(format!("打了{}場", self.count()));
        }
        if let Some(n) = self.fights.map(|f| f.falls).filter(|n| *n > 0) {
            out.push(format!("倒下{n}次"));
        }
        if let Some((m, _)) = self.day.as_ref().and_then(|d| d.money().filter(|m| *m != 0)).and_then(|m| earned(Some(m))) {
            out.push(m);
        }
        if self.fished() > 0 {
            out.push(format!("釣到{}個東西", self.fished()));
        }
        out.join("，")
    }

    fn page(&self) -> Vec<Cell> {
        let info = |col, row, a: String, b: &str| cell(col, row, a, b, Look::Plain, Act::Seen).still();
        let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back), book::entry(1, 3)];
        if self.empty() {
            out.push(info(0, 0, "今天還沒有紀錄".into(), "開著主控台和魔獸玩，就會自動記下來").wide(3));
            return out;
        }
        out.push(cell(0, 3, "說給我聽", "用說的唸一遍", Look::Plain, Act::Next("today")));
        match &self.day {
            Some(d) => {
                out.push(info(0, 0, gained(d.from, d.to), "今天的進展").icon(paint::STAR, Tone::Good));
                out.push(info(1, 0, span(d.secs), "今天玩了多久"));
                let (a, b) = earned(d.money()).unwrap_or(("－".into(), "金錢：讀不到".into()));
                out.push(info(2, 0, a, &b).icon(paint::COIN, Tone::Calm));
            }
            None => out.push(info(0, 0, "還沒收到今天的角色狀態".into(), "開著魔獸、站著不要戰鬥，等一兩分鐘").wide(3)),
        }
        out.push(info(0, 1, format!("{} 場", self.count()), "今天打了幾場"));
        let dps = self.fights.and_then(Fights::dps);
        out.push(match (dps, self.before.filter(|b| *b > 0.0)) {
            (Some(d), before) => {
                let p = before.map(|b| ((d / b - 1.0) * 100.0).round());
                let note = match p {
                    Some(p) if p >= 5.0 => format!("比上一次多 {p:.0}%"),
                    Some(p) if p <= -5.0 => format!("比上一次少 {:.0}%", -p),
                    Some(_) => "和上一次差不多".to_owned(),
                    None => "平均每秒傷害".to_owned(),
                };
                info(1, 1, format!("每秒 {}", big(d.round() as u64)), &note)
            }
            (None, _) => info(1, 1, "－".into(), "還沒有傷害數字"),
        });
        out.push(match self.fights.and_then(|f| f.hit.as_ref()) {
            Some(h) => info(2, 1, format!("{} {}", h.spell, big(h.amount)), if h.crit { "最痛的一下，暴擊" } else { "最痛的一下" }),
            None => info(2, 1, "－".into(), "最痛的一下"),
        });
        out.push(match self.fights.map_or(0, |f| f.falls) {
            0 => info(0, 2, "沒有倒下".into(), "今天").icon(paint::DONE, Tone::Good),
            n => cell(0, 2, format!("倒下 {n} 次"), "看要小心哪些怪", Look::Plain, Act::Tab(FOES)),
        });
        out.push(match self.fish {
            (0, _) if self.fished() > 0 => info(1, 2, format!("釣到 {} 個", self.fished()), "今天"),
            (0, _) => info(1, 2, "還沒釣到東西".into(), "這次開主控台後"),
            (n, _) if self.fished() != n => cell(1, 2, format!("釣到 {} 個", self.fished()), format!("今天的；這次 {n} 個"), Look::Plain, Act::Tab(CATCH)),
            (n, k) => cell(1, 2, format!("釣到 {n} 個"), format!("這次的，共 {k} 種"), Look::Plain, Act::Tab(CATCH)),
        });
        out
    }
}

impl ControllerApp {
    /// 紀錄要看誰的：遊戲裡現在的角色；還沒收到狀態時先看上次玩的那個，不要讓紀錄看起來不見了
    pub(super) fn record_name(&self) -> String {
        self.quest_guide.reminders.status().map(|s| s.name).filter(|n| !n.is_empty()).unwrap_or_else(|| self.s31_panel.book.latest())
    }

    fn today(&self) -> Today<'_> {
        let who = self.record_name();
        let date = crate::progress::today();
        let days = self.s31_panel.book.days(&who);
        let kinds = self.loot.kinds();
        Today {
            day: self.quest_guide.reminders.progress.days(&who).0,
            fights: days.iter().find(|d| d.date == date).copied(),
            before: days.iter().filter(|d| d.date != date).find_map(|d| d.dps()),
            fish: (kinds.iter().map(|k| k.1).sum(), kinds.len()),
        }
    }

    pub(super) fn today_page(&self) -> Vec<Cell> {
        let mut out = self.today().page();
        out.push(self.goal_entry(2, 2));
        out
    }

    /// 自己按的，語音提醒關著也會說
    pub(super) fn today_say(&mut self) -> String {
        let text = self.today().speech();
        self.read_out(&text)
    }
}

/// 「練等進度」頁上的入口
pub(super) fn entry(col: i32, row: i32, gained: String) -> Cell {
    cell(col, row, "今天的成果", gained, Look::Plain, Act::Tab(TODAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> Day {
        Day { from: 780, to: 945, secs: 4100.0, money_from: Some(0), money_to: Some(18_250), fights: 58, ..Default::default() }
    }

    #[test]
    fn one_page_for_the_whole_day() {
        let f = Fights { fights: 57, total: 2200, secs: 100.0, falls: 2, ..Default::default() };
        let t = Today { day: Some(day()), fights: Some(&f), before: Some(19.0), fish: (22, 6) };
        let p = t.page();
        let has = |a: &str, b: &str| assert!(p.iter().any(|c| c.label == a && c.value == b), "{a} {b}");
        has("升了 2 級", "今天的進展");
        has("58 場", "今天打了幾場");
        has("每秒 22", "比上一次多 16%");
        has("倒下 2 次", "看要小心哪些怪");
        has("釣到 22 個", "這次的，共 6 種");
        assert_eq!(t.speech(), "今天玩了1 小時 8 分，升了 2 級，打了58場，倒下2次，多了 1 金 82 銀，釣到22個東西");
        let mut at: Vec<_> = p.iter().map(|c| (c.row, c.col)).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), p.len(), "沒有兩格疊在一起");
    }

    #[test]
    fn missing_parts_are_not_made_up() {
        let t = Today::default();
        assert_eq!((t.speech().as_str(), t.page().len()), ("今天還沒有紀錄", 3));
        let t = Today { day: Some(Day { to: 780, money_to: None, fights: 0, ..day() }), ..Default::default() };
        assert_eq!(t.speech(), "今天玩了1 小時 8 分");
        assert!(t.page().iter().any(|c| c.label == "－" && c.value == "還沒有傷害數字"));
        let f = Fights { fights: 3, ..Default::default() };
        let t = Today { fights: Some(&f), ..Default::default() };
        assert_eq!(t.speech(), "打了3場");
        assert!(t.page().iter().any(|c| c.label.contains("還沒收到")));
    }
}
