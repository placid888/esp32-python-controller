//! S31 的「戰鬥日記」與「要小心的怪」：每天有沒有變強、哪些怪打倒過你。
//!
//! 兩頁都和戰後報告長得一樣；資料見 `fight_book.rs`。

use super::report::{big, ReportTop};
use super::*;
use crate::fight_book::{Day, Foe, Now};
use crate::s31_hits::Hit;

/// 一頁幾天、幾種怪
const ROWS: usize = 4;

/// 「比 1 月 5 日多 12%」；差不多就說差不多
fn compare(days: &[&Day]) -> Option<String> {
    let mut with = days.iter().filter_map(|d| Some((d, d.dps()?)));
    let ((a, x), (b, y)) = (with.next()?, with.next()?);
    if y <= 0.0 {
        return None;
    }
    let p = ((x / y - 1.0) * 100.0).round();
    let (a, b) = (progress::date(&a.date), progress::date(&b.date));
    Some(match p {
        p if p >= 5.0 => format!("{a}的每秒傷害比 {b}多 {p:.0}%"),
        p if p <= -5.0 => format!("{a}的每秒傷害比 {b}少 {:.0}%", -p),
        _ => format!("{a}的每秒傷害和 {b}差不多"),
    })
}

fn foe_name(f: &Foe) -> &str {
    if f.who.is_empty() { &f.spell } else { &f.who }
}

fn pages(n: usize) -> usize {
    n.div_ceil(ROWS).max(1)
}

fn days_top(days: &[&Day], foes: &[&Foe], at: usize) -> ReportTop {
    if days.is_empty() {
        let tips = ["開著戰鬥循環打怪，打完就會自動記下來，只存在這台電腦", "一直沒有的話，先看「其他」頁的「角色提醒」有沒有收到角色狀態"];
        return ReportTop { head: "戰鬥日記".into(), line: "還沒有記錄".into(), tips: tips.map(str::to_owned).to_vec(), ..Default::default() };
    }
    let max = days.iter().filter_map(|d| d.dps()).fold(0.0, f64::max);
    let rows = days.iter().skip(at * ROWS).take(ROWS).map(|d| {
        let part = d.dps().filter(|_| max > 0.0).map_or(0, |v| (v * 1000.0 / max) as i32);
        let dps = d.dps().map_or("沒有傷害數字".to_owned(), |v| format!("每秒 {}", big(v.round() as u64)));
        (progress::date(&d.date), part, format!("{dps}　{} 場", d.fights))
    });
    let (fights, falls) = days.iter().fold((0, 0), |a, d| (a.0 + d.fights, a.1 + d.falls));
    let mut tips = vec![if falls == 0 { format!("這 {} 天打了 {fights} 場，一次都沒有倒下", days.len()) } else { format!("這 {} 天打了 {fights} 場，倒下 {falls} 次", days.len()) }];
    if let Some(f) = foes.first() {
        tips.push(format!("最要小心「{}」，打倒過你 {} 次", foe_name(f), f.times));
    }
    let best = days.iter().filter_map(|d| d.hit.as_ref()).max_by_key(|h| h.amount);
    ReportTop {
        head: "戰鬥日記".into(),
        line: compare(days).unwrap_or("長條是平均每秒傷害，越長越強".to_owned()),
        rows: rows.collect(),
        hits: Vec::new(),
        tips,
        best: best.map(|h| (format!("{}{} {}", if h.pet { "寵物 " } else { "" }, h.spell, big(h.amount)), Hit::of(&h.spell))),
    }
}

fn foes_top(foes: &[&Foe], at: usize) -> ReportTop {
    let Some(first) = foes.get(at * ROWS) else {
        let tips = vec!["倒下之後，過幾分鐘這裡會記下是誰打的，和下次怎麼避開".to_owned()];
        return ReportTop { head: "要小心的怪".into(), line: "還沒有被打倒過".into(), tips, ..Default::default() };
    };
    let max = foes[0].times.max(1);
    let row = |f: &&Foe| {
        let how = if f.who.is_empty() { String::new() } else { format!("　{}", f.spell) };
        (foe_name(f).to_owned(), (f.times * 1000 / max) as i32, format!("{} 次{how}", f.times))
    };
    let mut tips = vec![format!("遇到「{}」：", foe_name(first))];
    if first.tip.is_empty() {
        tips = vec!["血剩一半就先喝藥水或跑開，不要撐到快沒血".to_owned()];
    } else {
        tips.push(first.tip.clone());
    }
    ReportTop {
        head: "要小心的怪".into(),
        line: format!("{} 種打倒過你，次數多的在前面；右邊是最近一次的招式", foes.len()),
        rows: foes.iter().skip(at * ROWS).take(ROWS).map(row).collect(),
        tips,
        ..Default::default()
    }
}

pub(super) struct Pages {
    pub days: (ReportTop, Vec<Cell>),
    pub foes: (ReportTop, Vec<Cell>),
}

impl ControllerApp {
    /// 把打完的每一場記進日記
    pub(super) fn tick_book(&mut self) {
        let book = &mut self.s31_panel.book;
        book.load();
        if self.s31_panel.dummy.running() {
            self.fight.log.practice();
        }
        let s = self.quest_guide.reminders.status();
        let date = crate::progress::today();
        let now = Now { name: s.as_ref().map_or("", |s| &s.name), level: s.as_ref().map_or(0, |s| s.level), date: &date };
        if self.fight.log.write(book, now) {
            book.save();
        }
    }

    pub(super) fn book_pages(&self) -> Pages {
        let who = self.quest_guide.reminders.status().map(|s| s.name).unwrap_or_default();
        let (days, foes) = (self.s31_panel.book.days(&who), self.s31_panel.book.foes(&who));
        let back = || cell(2, 3, "返回", "", Look::Plain, Act::Back);
        let death = |col| cell(col, 3, "倒下原因", "最近一次是怎麼倒下的", Look::Plain, Act::Tab(DEATH));
        let turn = |n: usize, at: usize, label: &str, id| if pages(n) > 1 { cell(1, 3, label, format!("第 {} / {} 頁", at + 1, pages(n)), Look::Plain, Act::Next(id)) } else { death(1) };

        let at = self.s31_panel.book_at % pages(days.len());
        let count = if foes.is_empty() { "還沒有被打倒過".to_owned() } else { format!("{} 種打倒過你", foes.len()) };
        let cells = vec![cell(0, 3, "要小心的怪", count, Look::Plain, Act::Tab(FOES)), turn(days.len(), at, "更早的日子", "book"), back()];
        let first = (days_top(&days, &foes, at), cells);

        let at = self.s31_panel.foes_at % pages(foes.len());
        let mut cells = vec![turn(foes.len(), at, "看其他的", "foes"), back()];
        if pages(foes.len()) > 1 {
            cells.push(death(0));
        }
        Pages { days: first, foes: (foes_top(&foes, at), cells) }
    }
}

/// 別頁上的入口
pub(super) fn entry(col: i32, row: i32) -> Cell {
    cell(col, row, "戰鬥日記", "每天有沒有變強", Look::Plain, Act::Tab(BOOK))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fight_book::Book;

    #[test]
    fn a_week_at_a_glance() {
        let mut b = Book::default();
        b.sample("測試角色");
        let (days, foes) = (b.days("測試角色"), b.foes("測試角色"));
        let t = days_top(&days, &foes, 0);
        assert_eq!(t.line, "1 月 6 日的每秒傷害比 1 月 5 日多 16%");
        assert_eq!(t.rows.len(), ROWS);
        assert_eq!(t.rows[0], ("1 月 6 日".into(), 1000, "每秒 22　72 場".into()));
        assert_eq!(t.best, Some(("剔骨 83".into(), Hit::Finish)));
        assert_eq!(t.tips, ["這 5 天打了 298 場，倒下 8 次", "最要小心「測試野狼」，打倒過你 4 次"]);
        assert_eq!(days_top(&days, &foes, 1).rows.len(), 1);
        assert_eq!(pages(days.len()), 2);
    }

    #[test]
    fn who_to_look_out_for() {
        let mut b = Book::default();
        b.sample("測試角色");
        let foes = b.foes("測試角色");
        let t = foes_top(&foes, 0);
        assert_eq!(t.rows[0], ("測試野狼".into(), 1000, "4 次　撕咬".into()));
        assert!(t.rows.iter().any(|r| r.0 == "從高處摔下來" && r.2 == "1 次"));
        assert!(t.tips[1].contains("一次拉一隻"));
        assert_eq!(foes_top(&foes, 1).rows.len(), 1);
    }

    #[test]
    fn says_something_before_there_is_any() {
        assert!(days_top(&[], &[], 0).line.contains("還沒有"));
        assert!(foes_top(&[], 0).line.contains("還沒有"));
        let d = Day { date: "2026-01-02".into(), fights: 3, ..Default::default() };
        let t = days_top(&[&d], &[], 0);
        assert_eq!((t.rows[0].1, t.rows[0].2.as_str()), (0, "沒有傷害數字　3 場"));
        assert_eq!(t.tips, ["這 1 天打了 3 場，一次都沒有倒下"]);
        assert_eq!(compare(&[&d, &d]), None);
    }

    #[test]
    fn opens_from_the_report_and_comes_back() {
        let mut p = vec![FIGHT, REPORT];
        for a in [Act::Tab(BOOK), Act::Tab(FOES), Act::Back, Act::Back] {
            go(&mut p, a);
        }
        assert_eq!(p, [FIGHT, REPORT]);
    }
}
