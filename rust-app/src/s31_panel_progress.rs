//! S31 控制台的「練等進度」：多久升級、今天升多少、玩多久、賺多少，和前幾天的記錄。

use super::*;
use crate::progress::{Day, Pace};

/// 一次列幾天
const DAYS: usize = 3;

pub(super) fn span(secs: f64) -> String {
    match (secs / 60.0).round() as u64 {
        0 => "不到 1 分鐘".to_owned(),
        m if m < 60 => format!("{m} 分鐘"),
        m if m % 60 == 0 => format!("{} 小時", m / 60),
        m => format!("{} 小時 {} 分", m / 60, m % 60),
    }
}

/// 940 → 1005：「升 1 級」；同一級就說拿了多少經驗
pub(super) fn gained(from: i64, to: i64) -> String {
    match (to / 100 - from / 100, to - from) {
        (n @ 1.., _) => format!("升了 {n} 級"),
        (_, n @ 1..) => format!("經驗 +{n}%"),
        _ => "還沒有進展".to_owned(),
    }
}

pub(super) fn earned(m: Option<i64>) -> Option<(String, String)> {
    let m = m?;
    let coins = home::money(m.unsigned_abs());
    Some(match m {
        0 => ("沒有變".into(), "金錢".into()),
        1.. => (format!("多了 {coins}"), "今天的金錢".into()),
        _ => (format!("少了 {coins}"), "今天的金錢（買東西、修裝備）".into()),
    })
}

/// 2026-01-02 → 1 月 2 日
pub(super) fn date(d: &str) -> String {
    let mut n = d.split('-').skip(1).map(|v| v.trim_start_matches('0'));
    match (n.next(), n.next()) {
        (Some(m), Some(d)) => format!("{m} 月 {d} 日"),
        _ => d.to_owned(),
    }
}

/// 總覽和提醒頁上的那一句
fn short(level: i64, xp: Option<u32>, pace: Option<Pace>) -> String {
    match (xp, pace) {
        (None, _) => "已經滿級，或讀不到經驗".to_owned(),
        (_, Some(p)) => format!("約 {}後升到 {} 級", span(p.minutes as f64 * 60.0), level + 1),
        (Some(v), None) => format!("離 {} 級還差 {}%", level + 1, 100 - v.min(100)),
    }
}

/// `who`：（等級, 經驗%）；`at`：前幾天看到第幾頁
fn page(who: Option<(i64, Option<u32>)>, pace: Option<Pace>, today: Option<Day>, before: &[Day], at: usize) -> Vec<Cell> {
    let info = |col, row, a: String, b: String| cell(col, row, a, b, Look::Plain, Act::Seen).still();
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    let Some((level, xp)) = who else {
        out.push(info(0, 0, "還沒收到角色狀態".into(), "請開著魔獸、站著不要戰鬥，等幾秒".into()).wide(3));
        return out;
    };
    let left = match xp {
        Some(v) => format!("現在 {v}%，還差 {}%", 100 - v.min(100)),
        None => "已經滿級，或讀不到經驗".to_owned(),
    };
    let mut now = info(0, 0, format!("{level} 級"), left).wide(2).icon(paint::STAR, Tone::Good);
    now.bar = xp.map(|v| v as i32 * 10);
    out.push(now);
    out.push(match pace {
        Some(p) => info(2, 0, format!("約 {}後升級", span(p.minutes as f64 * 60.0)), format!("每小時約 {:.0}% 經驗", p.per_hour)),
        None if xp.is_none() => info(2, 0, "不用練等了".into(), "可以打副本換裝備".into()),
        None => info(2, 0, "還在估算".into(), "打怪幾分鐘就知道".into()),
    });
    let d = today.unwrap_or_default();
    out.push(today::entry(0, 1, gained(d.from, d.to)));
    out.push(cell(1, 1, "戰鬥日記", if d.fights == 0 { "每天有沒有變強".to_owned() } else { format!("今天打了 {} 場", d.fights) }, Look::Plain, Act::Tab(BOOK)));
    out.push(match earned(d.money()) {
        Some((a, b)) => info(2, 1, a, b).icon(paint::COIN, Tone::Calm),
        None => info(2, 1, "－".into(), "金錢：插件太舊，讀不到".into()),
    });
    let pages = before.len().div_ceil(DAYS).max(1);
    let at = at % pages;
    for (i, d) in before.iter().skip(at * DAYS).take(DAYS).enumerate() {
        out.push(info(i as i32, 2, format!("{}　到 {} 級", date(&d.date), d.to / 100), format!("{}　{}", gained(d.from, d.to), span(d.secs))));
    }
    if before.is_empty() {
        out.push(info(0, 2, "之前的日子還沒有記錄".into(), "開著主控台玩就會自動記下來，只存在這台電腦".into()).wide(3));
    }
    out.push(if pages > 1 {
        cell(1, 3, "更早的日子", format!("第 {} / {pages} 頁", at + 1), Look::Plain, Act::Next("days"))
    } else {
        cell(1, 3, "角色提醒", "裝備、背包、天賦", Look::Plain, Act::Tab(REMIND))
    });
    out
}

impl ControllerApp {
    pub(super) fn progress_page(&self) -> Vec<Cell> {
        let r = &self.quest_guide.reminders;
        let s = r.status();
        let (today, before) = r.progress.days(s.as_ref().map_or("", |s| &s.name));
        let mut out = page(s.map(|s| (s.level, s.xp)), r.progress.pace(), today, &before, self.s31_panel.days_at);
        out.push(self.spec_entry(0, 3));
        out
    }

    /// 別頁上的入口
    pub(super) fn progress_entry(&self, col: i32, row: i32) -> Cell {
        let r = &self.quest_guide.reminders;
        let value = r.status().map_or("還沒收到角色狀態".to_owned(), |s| short(s.level, s.xp, r.progress.pace()));
        cell(col, row, "練等進度", value, Look::Plain, Act::Tab(PROGRESS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_it_in_plain_words() {
        assert_eq!([20.0, 300.0, 3600.0, 5000.0].map(span), ["不到 1 分鐘", "5 分鐘", "1 小時", "1 小時 23 分"]);
        assert_eq!([gained(940, 1005), gained(940, 960), gained(940, 940)], ["升了 1 級", "經驗 +20%", "還沒有進展"]);
        assert_eq!(date("2026-01-02"), "1 月 2 日");
        assert_eq!(earned(Some(-350)).unwrap().0, "少了 3 銀");
        let pace = Some(Pace { per_hour: 60.0, minutes: 25 });
        assert_eq!(short(9, Some(75), pace), "約 25 分鐘後升到 10 級");
        assert_eq!(short(9, Some(75), None), "離 10 級還差 25%");
        assert!(short(80, None, None).contains("滿級"));
    }

    #[test]
    fn every_state_has_a_way_back() {
        let day = |i: i64| Day { date: format!("2026-01-0{i}"), from: 100 * i, to: 100 * i + 50, ..Default::default() };
        let many: Vec<Day> = (1..8).map(day).collect();
        for (who, before, cells) in [(None, &[][..], 2), (Some((9, Some(40))), &[][..], 8), (Some((80, None)), &many[..], 10)] {
            let p = page(who, None, who.map(|_| day(9)), before, 0);
            assert_eq!(p.len(), cells);
            assert!(p.iter().any(|c| c.act == Some(Act::Back)));
        }
        let p = page(Some((9, None)), None, None, &many, 2);
        assert_eq!(p.iter().filter(|c| c.row == 2).count(), 1, "最後一頁剩一天");
    }
}
