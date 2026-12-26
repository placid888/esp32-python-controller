//! 戰鬥日記：每個角色每天打了幾場、平均每秒傷害、最痛的一下、倒下幾次，和哪些怪打倒過你。
//!
//! 一場的資料分幾次才到齊（傷害在脫戰後，最痛的一下與倒下原因要等遊戲寫出戰鬥紀錄），
//! 所以每一場帶著一張 `Mark` 記住哪些已經算過，晚到的只補那一部分。
//! 存在 `python/fight_book.json`，只留在這台電腦。

use crate::combat_feed::Best;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 最多留幾天、幾種怪
const DAYS: usize = 200;
const FOES: usize = 200;
/// 比這個短的，每秒傷害不準，不算紀錄
const LEAST: f64 = 10.0;
/// 有這麼多場可以比，才說是新紀錄
const ENOUGH: u32 = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    /// 例如 2026-12-26
    pub date: String,
    pub name: String,
    pub level: i64,
    pub fights: u32,
    /// 有傷害數字的那幾場加起來
    pub total: u64,
    pub secs: f64,
    /// 夠長、可以比的有幾場，最高的每秒傷害
    pub fair: u32,
    pub top: f64,
    pub hit: Option<Best>,
    pub falls: u32,
}

impl Day {
    /// 平均每秒傷害；那天都沒有傷害數字就是 None
    pub fn dps(&self) -> Option<f64> {
        (self.secs > 0.0).then(|| self.total as f64 / self.secs)
    }
}

/// 打倒過這個角色的怪；摔死、溺水的 `who` 是空的
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Foe {
    pub name: String,
    pub who: String,
    /// 最近一次是哪一招
    pub spell: String,
    pub times: u32,
    pub date: String,
    /// 下次怎麼避開
    pub tip: String,
}

/// 一場目前知道的
#[derive(Clone, Debug, Default)]
pub struct Entry<'a> {
    /// （總傷害, 秒數）
    pub hurt: Option<(u64, f64)>,
    pub best: Option<&'a Best>,
    pub fell: bool,
    /// （誰, 哪一招, 怎麼避開）
    pub fate: Option<(&'a str, &'a str, String)>,
}

/// 這一場哪些已經記進去了
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    /// 記在哪一天、哪個角色
    day: Option<(String, String)>,
    hurt: bool,
    best: u64,
    fell: bool,
    fate: bool,
    /// 打木樁，不算
    pub skip: bool,
    /// 每秒傷害是最高的一次
    pub record: bool,
    /// 第幾次被這隻怪打倒
    pub times: u32,
}

/// 現在是誰、幾級、哪一天
#[derive(Clone, Copy, Debug)]
pub struct Now<'a> {
    pub name: &'a str,
    pub level: i64,
    pub date: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Pages {
    days: Vec<Day>,
    foes: Vec<Foe>,
}

#[derive(Default)]
pub struct Book {
    path: Option<PathBuf>,
    loaded: bool,
    all: Pages,
}

impl Book {
    /// 第一次用到時讀回以前的記錄
    pub fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(path) = crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("fight_book.json")) else { return };
        if let Ok(text) = std::fs::read_to_string(&path) {
            match serde_json::from_str(&text) {
                Ok(all) => self.all = all,
                // 讀不懂就先搬到旁邊，不要被新的蓋掉
                Err(_) => drop(std::fs::rename(&path, path.with_file_name("fight_book.old.json"))),
            }
        }
        self.path = Some(path);
    }

    pub fn save(&self) {
        if let (Some(p), Ok(t)) = (&self.path, serde_json::to_string(&self.all)) {
            // 先寫旁邊再換過去，寫到一半斷電也不會弄壞舊的
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }

    /// 把一場還沒記過的部分記進去；有變就回傳 true
    pub fn note(&mut self, m: &mut Mark, e: &Entry, now: Now) -> bool {
        if m.skip || m.day.is_none() && now.name.is_empty() {
            return false;
        }
        let first = m.day.is_none();
        let (date, name) = m.day.get_or_insert_with(|| (now.date.to_owned(), now.name.to_owned())).clone();
        let hurt = e.hurt.filter(|h| !m.hurt && h.1 > 0.0);
        let best = e.best.filter(|b| b.amount > m.best);
        let fell = e.fell && !m.fell;
        let fate = e.fate.as_ref().filter(|_| !m.fate);
        if !first && hurt.is_none() && best.is_none() && !fell && fate.is_none() {
            return false;
        }
        // 比的是這一場之前的
        let (fair, top) = self.all.days.iter().filter(|d| d.name == name).fold((0, 0.0_f64), |a, d| (a.0 + d.fair, a.1.max(d.top)));
        let i = self.all.days.iter().position(|d| d.date == date && d.name == name).unwrap_or_else(|| {
            let extra = (self.all.days.len() + 1).saturating_sub(DAYS);
            self.all.days.drain(..extra);
            self.all.days.push(Day { date: date.clone(), name: name.clone(), ..Day::default() });
            self.all.days.len() - 1
        });
        let d = &mut self.all.days[i];
        if first {
            d.fights += 1;
            d.level = d.level.max(now.level);
        }
        if let Some((total, secs)) = hurt {
            (d.total, d.secs, m.hurt) = (d.total + total, d.secs + secs, true);
            if secs >= LEAST {
                let dps = total as f64 / secs;
                m.record = fair >= ENOUGH && dps > top;
                (d.fair, d.top) = (d.fair + 1, d.top.max(dps));
            }
        }
        if let Some(b) = best {
            m.best = b.amount;
            if d.hit.as_ref().is_none_or(|h| b.amount > h.amount) {
                d.hit = Some(b.clone());
            }
        }
        if fell {
            (d.falls, m.fell) = (d.falls + 1, true);
        }
        if let Some((who, spell, tip)) = fate {
            m.fate = true;
            m.times = self.beaten(&name, &date, who, spell, tip);
        }
        true
    }

    /// 回傳第幾次被牠打倒
    fn beaten(&mut self, name: &str, date: &str, who: &str, spell: &str, tip: &str) -> u32 {
        let who = if who == "nil" { "" } else { who };
        // 摔死和溺水分開算，怪只看是誰
        let foes = &mut self.all.foes;
        let i = foes.iter().position(|f| f.name == name && f.who == who && (!who.is_empty() || f.spell == spell)).unwrap_or_else(|| {
            if foes.len() >= FOES {
                let old = foes.iter().enumerate().min_by(|a, b| (a.1.times, &a.1.date).cmp(&(b.1.times, &b.1.date))).map(|f| f.0);
                old.map(|i| foes.remove(i));
            }
            foes.push(Foe { name: name.to_owned(), who: who.to_owned(), ..Foe::default() });
            foes.len() - 1
        });
        let f = &mut foes[i];
        f.times += 1;
        (f.spell, f.date, f.tip) = (spell.to_owned(), date.to_owned(), tip.to_owned());
        f.times
    }

    /// 這個角色的每一天，新的在前
    pub fn days(&self, name: &str) -> Vec<&Day> {
        let mut v: Vec<_> = self.all.days.iter().filter(|d| d.name == name).collect();
        v.sort_by(|a, b| b.date.cmp(&a.date));
        v
    }

    /// 最近一次有紀錄的角色；還沒有就是空的
    pub fn latest(&self) -> String {
        // 同一天有好幾個角色時，後來才加進來的在後面
        self.all.days.iter().max_by(|a, b| a.date.cmp(&b.date)).map(|d| d.name.clone()).unwrap_or_default()
    }

    /// 打倒過這個角色的，次數多的、最近的在前
    pub fn foes(&self, name: &str) -> Vec<&Foe> {
        let mut v: Vec<_> = self.all.foes.iter().filter(|f| f.name == name).collect();
        v.sort_by(|a, b| (b.times, &b.date).cmp(&(a.times, &a.date)));
        v
    }

    /// 截圖用：把日期往後搬，最後一天是今天
    pub fn until(&mut self, today: &str) {
        use crate::progress::{date_of, day_no};
        let last = self.all.days.iter().filter_map(|d| day_no(&d.date)).max();
        let Some(by) = day_no(today).zip(last).map(|(a, b)| a - b) else { return };
        for d in &mut self.all.days {
            d.date = day_no(&d.date).map_or(String::new(), |n| date_of(n + by));
        }
    }

    /// 截圖用：自己編的
    pub fn sample(&mut self, name: &str) {
        let day = |date: &str, level, fights, dps: u64, falls, hit: u64| {
            let hit = Some(Best { spell: "剔骨".into(), amount: hit, crit: true, pet: false });
            Day { date: date.into(), name: name.to_owned(), level, fights, total: dps * 100, secs: 100.0, fair: fights, top: dps as f64 * 1.4, hit, falls }
        };
        self.loaded = true;
        self.all.days = vec![day("2026-01-02", 3, 41, 9, 2, 31), day("2026-01-03", 6, 96, 14, 3, 48), day("2026-01-04", 7, 31, 13, 0, 44), day("2026-01-05", 8, 58, 19, 1, 66), day("2026-01-06", 9, 72, 22, 2, 83)];
        let foe = |who: &str, spell: &str, times, tip: &str| Foe { name: name.to_owned(), who: who.into(), spell: spell.into(), times, date: "2026-01-05".into(), tip: tip.into() };
        self.all.foes = vec![
            foe("測試野狼", "撕咬", 4, "同時有 3 隻在打你：從最旁邊那隻開始，一次拉一隻"),
            foe("測試薩滿", "閃電箭", 2, "「閃電箭」要唸完才會放：看到牠在唸，就打斷或走開"),
            foe("", "從高處摔下來", 1, "從高處下來先找坡道或樓梯；真的要跳，先跳到中間的平台"),
            foe("測試豺狼人", "普通攻擊", 1, "血剩一半就先喝藥水或跑開，不要撐到快沒血"),
            foe("測試蜘蛛", "毒液噴吐", 1, "血剩一半就先喝藥水或跑開，不要撐到快沒血"),
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Now = Now { name: "測試角色", level: 9, date: "2026-01-02" };

    fn hit(amount: u64) -> Best {
        Best { spell: "剔骨".into(), amount, crit: false, pet: false }
    }

    #[test]
    fn late_parts_are_added_once() {
        let mut b = Book::default();
        let mut m = Mark::default();
        assert!(!b.note(&mut m, &Entry::default(), Now { name: "", ..NOW }), "還不知道是誰，先等");
        assert!(b.note(&mut m, &Entry::default(), NOW));
        assert!(!b.note(&mut m, &Entry::default(), NOW));
        let e = Entry { hurt: Some((200, 10.0)), ..Entry::default() };
        assert!(b.note(&mut m, &e, NOW) && !b.note(&mut m, &e, NOW));
        // 過了午夜、換了角色才讀到的，還是記在原本那一天
        let best = hit(59);
        let e = Entry { best: Some(&best), fell: true, fate: Some(("測試狼", "撕咬", "提醒".into())), ..e };
        let late = Now { name: "別人", date: "2026-01-03", level: 1 };
        assert!(b.note(&mut m, &e, late) && !b.note(&mut m, &e, late));
        assert_eq!(b.all.days.len(), 1);
        let d = b.days("測試角色")[0];
        assert_eq!((d.fights, d.total, d.dps(), d.falls, d.level), (1, 200, Some(20.0), 1, 9));
        assert_eq!(d.hit, Some(hit(59)));
        assert_eq!((m.times, b.foes("測試角色")[0].who.as_str()), (1, "測試狼"));
        assert!(b.days("別人").is_empty());
        assert_eq!((b.latest().as_str(), Book::default().latest().as_str()), ("測試角色", ""));
    }

    #[test]
    fn a_record_needs_something_to_beat() {
        let mut b = Book::default();
        let mut go = |total, secs| {
            let mut m = Mark::default();
            b.note(&mut m, &Entry { hurt: Some((total, secs)), ..Entry::default() }, NOW);
            m.record
        };
        assert!((0..5).all(|i| !go(100 + i, 10.0)), "場數太少不說");
        assert!(!go(90, 3.0), "太短的不算");
        assert!(go(150, 10.0));
        assert!(!go(150, 10.0), "一樣高不算");
        assert!(!go(120, 10.0));
    }

    #[test]
    fn practice_does_not_count() {
        let mut b = Book::default();
        let mut m = Mark { skip: true, ..Mark::default() };
        assert!(!b.note(&mut m, &Entry { hurt: Some((9, 9.0)), ..Entry::default() }, NOW));
        assert_eq!(b.all, Pages::default());
    }

    #[test]
    fn the_worst_comes_first() {
        let mut b = Book::default();
        let mut fall = |who: &str, spell: &str, date: &str| {
            let mut m = Mark::default();
            b.note(&mut m, &Entry { fell: true, fate: Some((who, spell, String::new())), ..Entry::default() }, Now { date, ..NOW });
            m.times
        };
        assert_eq!(fall("甲", "撕咬", "2026-01-01"), 1);
        assert_eq!(fall("乙", "撕咬", "2026-01-02"), 1);
        assert_eq!(fall("nil", "溺水", "2026-01-02"), 1);
        assert_eq!(fall("", "從高處摔下來", "2026-01-03"), 1);
        assert_eq!(fall("甲", "普通攻擊", "2026-01-04"), 2, "同一隻怪，換一招也算");
        let f = b.foes("測試角色");
        assert_eq!(f.iter().map(|f| (f.who.as_str(), f.spell.as_str(), f.times)).collect::<Vec<_>>(), [("甲", "普通攻擊", 2), ("", "從高處摔下來", 1), ("乙", "撕咬", 1), ("", "溺水", 1)]);
    }

    #[test]
    fn keeps_a_limited_amount_and_reads_it_back() {
        let mut b = Book::default();
        for i in 0..DAYS + 20 {
            let date = format!("{}-01-01", 3000 + i);
            let who = format!("怪{i}");
            b.note(&mut Mark::default(), &Entry { fate: Some((&who, "撕咬", String::new())), ..Entry::default() }, Now { date: &date, ..NOW });
        }
        assert_eq!((b.all.days.len(), b.all.foes.len()), (DAYS, FOES));
        assert_eq!(b.all.days[0].date, "3020-01-01", "先丟舊的");
        assert_eq!(b.all.foes[0].who, "怪20");
        let text = serde_json::to_string(&b.all).unwrap();
        assert_eq!(serde_json::from_str::<Pages>(&text).unwrap(), b.all);
    }
}
