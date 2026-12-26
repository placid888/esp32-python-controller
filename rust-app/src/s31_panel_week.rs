//! 「每週回顧」：最近七天升了幾級、玩多久、賺多少、傷害有沒有變高，旁邊寫前一週的。
//!
//! 一週是往前數七天，不是星期一到星期日，所以每天看都有完整的一週可以比。

use super::progress::{earned, gained, span};
use super::report::big;
use super::*;
use crate::combat_feed::Best;
use crate::fight_book::Day as Fights;
use crate::progress::{date_of, day_no, Day};

#[derive(Debug, Default, PartialEq)]
struct Week {
    days: usize,
    /// 等級 × 100 ＋ 經驗%
    from: i64,
    to: i64,
    secs: f64,
    money: Option<i64>,
    fish: u32,
    fights: u32,
    falls: u32,
    dps: Option<f64>,
    hit: Option<Best>,
}

/// 是第幾週前的；0＝最近七天，未來的日子不算
fn ago(date: &str, today: i64) -> Option<usize> {
    usize::try_from(today - day_no(date)?).ok().map(|n| n / 7)
}

impl Week {
    /// 兩份紀錄都沒有這一週就是 None
    fn of(days: &[Day], fights: &[&Fights], today: i64, n: usize) -> Option<Self> {
        let mut d: Vec<&Day> = days.iter().filter(|d| ago(&d.date, today) == Some(n)).collect();
        let f: Vec<&&Fights> = fights.iter().filter(|d| ago(&d.date, today) == Some(n)).collect();
        if d.is_empty() && f.is_empty() {
            return None;
        }
        d.sort_by(|a, b| a.date.cmp(&b.date));
        let mut dates: Vec<&str> = d.iter().map(|d| d.date.as_str()).chain(f.iter().map(|d| d.date.as_str())).collect();
        dates.sort_unstable();
        dates.dedup();
        let (total, secs) = f.iter().fold((0, 0.0), |a, d| (a.0 + d.total, a.1 + d.secs));
        let (first, last) = (d.iter().find_map(|d| d.money_from), d.iter().rev().find_map(|d| d.money_to));
        Some(Self {
            days: dates.len(),
            from: d.iter().map(|d| d.from).min().unwrap_or(0),
            to: d.iter().map(|d| d.to).max().unwrap_or(0),
            secs: d.iter().map(|d| d.secs).sum(),
            money: last.zip(first).map(|(a, b)| a - b),
            fish: d.iter().map(|d| d.fish).sum(),
            // 兩邊都有在數，取多的
            fights: f.iter().map(|d| d.fights).sum::<u32>().max(d.iter().map(|d| d.fights).sum()),
            falls: f.iter().map(|d| d.falls).sum(),
            dps: (secs > 0.0).then(|| total as f64 / secs),
            hit: f.iter().filter_map(|d| d.hit.as_ref()).max_by_key(|h| h.amount).cloned(),
        })
    }

    fn money_text(&self) -> String {
        self.money.and_then(|m| earned(Some(m))).map_or("－".to_owned(), |m| m.0)
    }

    fn speech(&self, old: Option<&Self>) -> String {
        let mut out = vec![format!("這七天玩了{}天", self.days)];
        if self.secs >= 60.0 {
            out.push(format!("一共{}", span(self.secs)));
        }
        if self.to > self.from {
            out.push(gained(self.from, self.to).replace('+', "多了"));
        }
        if self.fights > 0 {
            out.push(format!("打了{}場", self.fights));
        }
        if self.falls > 0 {
            out.push(format!("倒下{}次", self.falls));
        }
        if self.money.is_some_and(|m| m != 0) {
            out.push(self.money_text());
        }
        if let Some((a, b)) = self.dps.zip(old.and_then(|o| o.dps)).filter(|x| x.1 > 0.0) {
            let p = ((a / b - 1.0) * 100.0).round();
            if p.abs() >= 5.0 {
                out.push(format!("每秒傷害比前一週{}百分之{:.0}", if p > 0.0 { "多" } else { "少" }, p.abs()));
            }
        }
        out.join("，")
    }
}

/// 12/21～12/27
fn range(today: i64, n: usize) -> String {
    let d = |no: i64| {
        let s = date_of(no);
        let mut p = s.split('-').skip(1).map(|v| v.trim_start_matches('0').to_owned());
        format!("{}/{}", p.next().unwrap_or_default(), p.next().unwrap_or_default())
    };
    let end = today - n as i64 * 7;
    format!("{}～{}", d(end - 6), d(end))
}

/// `all`：由近到遠的每一週；中間沒玩的是 None
fn page(all: &[Option<Week>], today: i64, at: usize) -> Vec<Cell> {
    let info = |col, row, a: String, b: String| cell(col, row, a, b, Look::Plain, Act::Seen).still();
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    let pages = all.len().max(1);
    let at = at % pages;
    if pages > 1 {
        out.push(cell(1, 3, if at + 1 == pages { "回到最近七天" } else { "再往前一週" }, format!("第 {} / {pages} 週", at + 1), Look::Plain, Act::Next("week")));
    } else {
        out.push(book::entry(1, 3));
    }
    let Some(w) = all.get(at).and_then(Option::as_ref) else {
        let (a, b) = if all.is_empty() { ("還沒有紀錄".to_owned(), "開著主控台和魔獸玩，就會自動記下來") } else { (format!("{} 沒有玩", range(today, at)), "這一週沒有紀錄") };
        out.push(info(0, 0, a, b.into()).wide(3));
        return out;
    };
    let old = all.get(at + 1).and_then(Option::as_ref);
    // 下面那一行：前一週是多少；沒有就說這是什麼
    let was = |f: &dyn Fn(&Week) -> String, name: &str| old.map_or(name.to_owned(), |o| format!("前一週 {}", f(o)));
    let dps = |w: &Week| w.dps.map_or("－".to_owned(), |v| big(v.round() as u64));
    out.push(cell(0, 3, "說給我聽", "用說的唸一遍", Look::Plain, Act::Next("week_say")));
    out.push(info(0, 0, gained(w.from, w.to), was(&|o| gained(o.from, o.to).trim_start_matches("升了 ").to_owned(), "等級")).icon(paint::STAR, Tone::Good));
    out.push(info(1, 0, format!("玩了 {}", span(w.secs)), was(&|o| span(o.secs), "一共玩了多久")));
    out.push(info(2, 0, w.money_text(), was(&Week::money_text, "金錢")).icon(paint::COIN, Tone::Calm));
    out.push(info(0, 1, format!("打了 {} 場", w.fights), was(&|o| format!("{} 場", o.fights), "打怪")));
    // 比前一週高就標出來
    let better = w.dps.zip(old.and_then(|o| o.dps)).is_some_and(|(a, b)| a > b * 1.05);
    let c = info(1, 1, format!("每秒傷害 {}", dps(w)), was(&dps, "平均"));
    out.push(if better { c.icon(paint::UP, Tone::Good) } else { c });
    out.push(match &w.hit {
        Some(h) => info(2, 1, format!("{} {}", h.spell, big(h.amount)), "最痛的一下".into()),
        None => info(2, 1, "－".into(), "最痛的一下".into()),
    });
    out.push(match w.falls {
        0 => info(0, 2, "沒有倒下".into(), was(&|o| format!("{} 次", o.falls), "這一週")).icon(paint::DONE, Tone::Good),
        n => info(0, 2, format!("倒下 {n} 次"), was(&|o| format!("{} 次", o.falls), "這一週")),
    });
    out.push(info(1, 2, format!("釣到 {} 個", w.fish), was(&|o| format!("{} 個", o.fish), "釣魚")));
    out.push(info(2, 2, format!("玩了 {} 天", w.days), range(today, at)));
    out
}

impl ControllerApp {
    fn weeks(&self) -> (Vec<Option<Week>>, i64) {
        let who = self.record_name();
        let today = day_no(&crate::progress::today()).unwrap_or(0);
        let (now, mut days) = self.quest_guide.reminders.progress.days(&who);
        days.extend(now);
        let fights = self.s31_panel.book.days(&who);
        let last = days.iter().map(|d| &d.date).chain(fights.iter().map(|d| &d.date)).filter_map(|d| ago(d, today)).max();
        (last.map_or(Vec::new(), |n| (0..=n).map(|i| Week::of(&days, &fights, today, i)).collect()), today)
    }

    pub(super) fn week_page(&self) -> Vec<Cell> {
        let (all, today) = self.weeks();
        page(&all, today, self.s31_panel.week_at)
    }

    pub(super) fn week_say(&mut self) -> String {
        let (all, _) = self.weeks();
        let at = self.s31_panel.week_at % all.len().max(1);
        let text = all.get(at).and_then(Option::as_ref).map_or("這一週沒有紀錄".to_owned(), |w| w.speech(all.get(at + 1).and_then(Option::as_ref)));
        self.read_out(&text)
    }
}

/// 「練等進度」頁上的入口
pub(super) fn entry(col: i32, row: i32) -> Cell {
    cell(col, row, "每週回顧", "這週有沒有進步", Look::Plain, Act::Tab(WEEK))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str, from: i64, to: i64, money: (i64, i64)) -> Day {
        Day { date: date.into(), from, to, secs: 3600.0, money_from: Some(money.0), money_to: Some(money.1), fights: 10, fish: 3, ..Default::default() }
    }

    fn fights(date: &str, total: u64, falls: u32) -> Fights {
        Fights { date: date.into(), fights: 12, total, secs: 100.0, falls, hit: Some(Best { spell: "剔骨".into(), amount: total / 20, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn compares_seven_days_with_the_seven_before() {
        let today = day_no("2026-01-15").unwrap();
        let d = [day("2026-01-15", 950, 1010, (500, 700)), day("2026-01-09", 800, 950, (100, 500)), day("2026-01-08", 700, 800, (0, 100)), day("2026-01-16", 0, 9900, (0, 0))];
        let f = [fights("2026-01-14", 2200, 1), fights("2026-01-08", 1900, 0)];
        let f: Vec<&Fights> = f.iter().collect();
        let all: Vec<_> = (0..2).map(|n| Week::of(&d, &f, today, n)).collect();
        let w = all[0].as_ref().unwrap();
        assert_eq!((w.days, w.from, w.to, w.secs, w.money, w.fish, w.fights, w.falls), (3, 800, 1010, 7200.0, Some(600), 6, 20, 1), "未來的日子不算");
        assert_eq!(all[1].as_ref().unwrap().days, 1);
        let p = page(&all, today, 0);
        let has = |a: &str, b: &str| assert!(p.iter().any(|c| c.label == a && c.value == b), "{a} {b} {p:?}");
        has("升了 2 級", "前一週 1 級");
        has("每秒傷害 22", "前一週 19");
        has("玩了 3 天", "1/9～1/15");
        has("再往前一週", "第 1 / 2 週");
        assert!(w.speech(all[1].as_ref()).ends_with("每秒傷害比前一週多百分之16"));
        assert_eq!(p.iter().map(|c| (c.row, c.col)).collect::<std::collections::HashSet<_>>().len(), p.len());
        assert!(page(&all, today, 1).iter().any(|c| c.label == "回到最近七天"));
    }

    #[test]
    fn weeks_without_playing_say_so() {
        let today = day_no("2026-01-15").unwrap();
        assert_eq!(Week::of(&[], &[], today, 0), None);
        assert!(page(&[], today, 0).iter().any(|c| c.label == "還沒有紀錄"));
        let one = [None, Some(Week { days: 1, ..Default::default() })];
        assert!(page(&one, today, 0).iter().any(|c| c.label == "1/9～1/15 沒有玩"));
        // 沒有傷害、金錢的舊資料也不會亂編
        let p = page(&one, today, 1);
        assert!(p.iter().any(|c| c.label == "每秒傷害 －") && p.iter().any(|c| c.label == "－"));
        assert_eq!(one[1].as_ref().unwrap().speech(None), "這七天玩了1天");
    }
}
