//! 練等進度：由插件送來的角色狀態（等級、經驗%、金錢）算出每小時拿多少經驗、大約多久升級，
//! 並按「角色＋日期」記錄升了幾級、玩多久、賺多少、打了幾場。
//!
//! 狀態大約每兩分鐘來一次（戰鬥中不送）；隔太久沒收到就當作沒在玩，那段時間不算。
//! 每一級要的經驗不一樣，所以都是「約」。記錄存在 `python/progress.json`，只留在這台電腦。

use crate::game_status::Status;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 兩次狀態隔超過這麼久，中間不算在玩
const GAP: Duration = Duration::from_secs(300);
/// 只看最近玩的這段時間（秒），換地方練很快就反映出來
const WINDOW: f64 = 45.0 * 60.0;
/// 至少玩這麼久（秒）、拿到這麼多經驗（%）才估，不然不準
const LEAST: (f64, i64) = (300.0, 2);
/// 最多留幾筆
const KEEP: usize = 400;
const SAVE_EVERY: Duration = Duration::from_secs(60);

/// 一個角色一天的記錄
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    /// 例如 2026-12-26
    pub date: String,
    pub name: String,
    /// 等級 × 100 ＋ 經驗%
    pub from: i64,
    pub to: i64,
    pub secs: f64,
    pub money_from: Option<i64>,
    pub money_to: Option<i64>,
    pub fights: u32,
    /// 釣到幾個
    pub fish: u32,
}

impl Day {
    pub fn money(&self) -> Option<i64> {
        Some(self.money_to? - self.money_from?)
    }
}

/// 現在的練等速度
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// 每小時拿幾 % 經驗
    pub per_hour: f64,
    /// 大約幾分鐘後升級
    pub minutes: u64,
}

#[derive(Default)]
struct Inner {
    path: Option<PathBuf>,
    days: Vec<Day>,
    name: String,
    last: Option<Instant>,
    xp: Option<u32>,
    /// （實際玩了幾秒, 等級×100＋經驗%）
    run: VecDeque<(f64, i64)>,
    played: f64,
    saved: Option<Instant>,
    /// 還不知道是誰的時候釣到的
    fish: u32,
}

impl Inner {
    fn take(&mut self, s: &Status, now: Instant, date: &str) {
        if s.name.is_empty() {
            return;
        }
        // 滿級或讀不到經驗時只看等級
        let points = s.level * 100 + i64::from(s.xp.unwrap_or(0));
        if self.name != s.name {
            (self.name, self.last) = (s.name.clone(), None);
            self.run.clear();
        }
        let gone = self.last.replace(now).map(|t| now.duration_since(t)).filter(|d| *d <= GAP).map_or(0.0, |d| d.as_secs_f64());
        self.played += gone;
        // 經驗倒退表示讀錯過，重新算
        if self.run.back().is_some_and(|r| r.1 > points) {
            self.run.clear();
        }
        self.xp = s.xp;
        self.run.push_back((self.played, points));
        while self.run.len() > 2 && self.played - self.run[1].0 >= WINDOW {
            self.run.pop_front();
        }

        let money = s.money.and_then(|m| i64::try_from(m).ok());
        let d = match self.days.iter().position(|d| d.date == date && d.name == s.name) {
            Some(i) => &mut self.days[i],
            None => {
                self.days.push(Day { date: date.to_owned(), name: s.name.clone(), from: points, money_from: money, ..Day::default() });
                let extra = self.days.len().saturating_sub(KEEP);
                self.days.drain(..extra);
                let Some(d) = self.days.last_mut() else { return };
                d
            }
        };
        d.secs += gone;
        d.fish += std::mem::take(&mut self.fish);
        d.to = points;
        if money.is_some() {
            d.money_from = d.money_from.or(money);
            d.money_to = money;
        }
    }

    fn pace(&self) -> Option<Pace> {
        let xp = self.xp?;
        let (a, b) = (self.run.front()?, self.run.back()?);
        let (secs, got) = (b.0 - a.0, b.1 - a.1);
        if secs < LEAST.0 || got < LEAST.1 {
            return None;
        }
        let per_hour = got as f64 * 3600.0 / secs;
        let left = 100 - i64::from(xp.min(100));
        Some(Pace { per_hour, minutes: (left as f64 * 60.0 / per_hour).ceil().max(1.0) as u64 })
    }

    fn save(&mut self, now: Instant) {
        if self.saved.is_some_and(|t| now.duration_since(t) < SAVE_EVERY) {
            return;
        }
        self.saved = Some(now);
        if let (Some(p), Ok(t)) = (&self.path, serde_json::to_string(&self.days)) {
            // 先寫旁邊再換過去，寫到一半斷電也不會弄壞舊的
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }
}

pub fn today() -> String {
    let (y, m, d, ..) = crate::class_logic::local_now();
    format!("{y:04}-{m:02}-{d:02}")
}

/// 2026-01-02 → 從 1970 年起第幾天
pub fn day_no(date: &str) -> Option<i64> {
    let n: Vec<i64> = date.split('-').map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let &[y, m, d] = n.as_slice() else { return None };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // 三月當作一年的開頭，閏日就在最後
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    Some(y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468)
}

/// 第幾天 → 2026-01-02
pub fn date_of(no: i64) -> String {
    let z = no + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{:02}", yoe + era * 400 + i64::from(m <= 2), doy - (153 * mp + 2) / 5 + 1)
}

/// 收色塊的執行緒與畫面迴圈共用
#[derive(Clone, Default)]
pub struct Progress(Arc<Mutex<Inner>>);

impl Progress {
    /// 讀回以前的記錄；沒叫這個就只記在記憶體裡（測試與截圖用）
    pub fn load(&self) {
        let Some(path) = crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("progress.json")) else { return };
        let days = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Ok(mut i) = self.0.lock() {
            (i.path, i.days) = (Some(path), days);
        }
    }

    pub fn take(&self, s: &Status) {
        if let Ok(mut i) = self.0.lock() {
            let now = Instant::now();
            i.take(s, now, &today());
            i.save(now);
        }
    }

    /// 又打了幾場
    pub fn fought(&self, n: u32) {
        if let Ok(mut i) = self.0.lock() {
            let (date, name) = (today(), i.name.clone());
            if let Some(d) = i.days.iter_mut().find(|d| d.date == date && d.name == name) {
                d.fights += n;
            }
        }
    }

    /// 又釣到幾個；還沒收到角色狀態就先留著
    pub fn fished(&self, n: u32) {
        if let Ok(mut i) = self.0.lock() {
            i.fish += n;
            let (date, name) = (today(), i.name.clone());
            let n = i.fish;
            if let Some(d) = i.days.iter_mut().find(|d| d.date == date && d.name == name) {
                d.fish += n;
                i.fish = 0;
            }
        }
    }

    pub fn pace(&self) -> Option<Pace> {
        self.0.lock().ok()?.pace()
    }

    /// 這個角色今天的記錄，和之前的（新的在前）
    pub fn days(&self, name: &str) -> (Option<Day>, Vec<Day>) {
        let date = today();
        let mut all: Vec<Day> = self.0.lock().map(|i| i.days.iter().filter(|d| d.name == name).cloned().collect()).unwrap_or_default();
        all.sort_by(|a, b| b.date.cmp(&a.date));
        let now = all.iter().position(|d| d.date == date).map(|i| all.remove(i));
        (now, all)
    }

    /// 截圖用
    pub fn sample(&self, name: &str) {
        let Ok(mut i) = self.0.lock() else { return };
        let day = |date: String, from, to, secs, money, fights| Day { date, name: name.to_owned(), from, to, secs, money_from: Some(0), money_to: Some(money), fights, fish: 26 };
        let ago = |n| date_of(day_no(&today()).unwrap_or(0) - n);
        i.days = vec![
            day(ago(9), 100, 120, 1500.0, 900, 12),
            day(ago(3), 120, 610, 6200.0, 24_300, 96),
            day(ago(1), 610, 780, 2900.0, -4_100, 31),
            day(today(), 780, 945, 4100.0, 18_250, 58),
        ];
        (i.name, i.xp, i.played) = (name.to_owned(), Some(45), 1800.0);
        i.run = [(0.0, 890), (1800.0, 945)].into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: i64, xp: u32, money: u64) -> Status {
        Status { name: "測試角色".into(), level, xp: Some(xp), money: Some(money), ..Default::default() }
    }

    #[test]
    fn estimates_when_the_next_level_comes() {
        let t = Instant::now();
        let mut p = Inner::default();
        let mut see = |min: u64, s: Status| {
            p.take(&s, t + Duration::from_secs(min * 60), "2026-01-02");
            p.pace()
        };
        assert_eq!(see(0, at(9, 40, 100)), None);
        assert_eq!(see(2, at(9, 44, 100)), None, "才兩分鐘，還不準");
        see(4, at(9, 48, 100));
        // 6 分鐘 12% → 每小時 120%，剩 48% 約 24 分鐘
        assert_eq!(see(6, at(9, 52, 100)), Some(Pace { per_hour: 120.0, minutes: 24 }));
        // 離開一小時再回來：那段時間不算
        assert_eq!(see(66, at(9, 52, 100)), Some(Pace { per_hour: 120.0, minutes: 24 }));
        // 升級跨過去也接得上
        assert!(see(68, at(10, 2, 100)).is_some_and(|p| p.per_hour > 120.0));
    }

    #[test]
    fn only_the_recent_part_counts() {
        let t = Instant::now();
        let mut p = Inner::default();
        for m in 0..200u64 {
            // 前 100 分鐘每分鐘 1%，之後每分鐘 0.5%
            let got = if m < 100 { m } else { 100 + (m - 100) / 2 };
            p.take(&at(5 + got as i64 / 100, (got % 100) as u32, 0), t + Duration::from_secs(m * 60), "2026-01-02");
        }
        let v = p.pace().unwrap().per_hour;
        assert!((28.0..32.0).contains(&v), "{v}");
        assert!(p.run.len() < 60);
    }

    #[test]
    fn no_guess_at_max_level_or_when_standing_still() {
        let t = Instant::now();
        let mut p = Inner::default();
        for m in 0..20u64 {
            p.take(&at(5, 50, 0), t + Duration::from_secs(m * 60), "2026-01-02");
        }
        assert_eq!(p.pace(), None, "站著不動");
        p.take(&Status { xp: None, ..at(80, 0, 0) }, t + Duration::from_secs(1300), "2026-01-02");
        assert_eq!(p.pace(), None, "滿級");
    }

    #[test]
    fn days_can_be_counted() {
        assert_eq!([day_no("1970-01-01"), day_no("2026-12-27"), day_no("壞的"), day_no("2026-13-01")], [Some(0), Some(20_814), None, None]);
        for n in (-1000..40_000).step_by(37) {
            assert_eq!(day_no(&date_of(n)), Some(n));
        }
        assert_eq!((date_of(day_no("2028-02-28").unwrap() + 1), date_of(day_no("2027-01-01").unwrap() - 1)), ("2028-02-29".into(), "2026-12-31".into()));
    }

    #[test]
    fn fish_wait_for_a_name() {
        let p = Progress::default();
        p.fished(2);
        p.take(&at(9, 40, 0));
        p.fished(3);
        assert_eq!(p.days("測試角色").0.unwrap().fish, 5);
    }

    #[test]
    fn keeps_a_record_per_character_and_day() {
        let t = Instant::now();
        let mut p = Inner::default();
        let secs = |s| t + Duration::from_secs(s);
        p.take(&at(9, 40, 500), secs(0), "2026-01-02");
        p.take(&at(9, 90, 300), secs(120), "2026-01-02");
        p.take(&Status { name: "別人".into(), ..at(3, 0, 0) }, secs(130), "2026-01-02");
        p.take(&at(10, 5, 900), secs(140), "2026-01-02");
        p.take(&at(10, 9, 950), secs(200), "2026-01-03");
        let d = &p.days[0];
        assert_eq!((d.from, d.to, d.secs, d.money()), (940, 1005, 120.0, Some(400)), "換角色那段不算");
        assert_eq!(p.days.len(), 3);
        assert_eq!((p.days[2].from, p.days[2].secs), (1009, 60.0));
        for i in 0..KEEP as u64 + 20 {
            p.take(&at(10, 9, 0), secs(300 + i), &format!("2027-{i}"));
        }
        assert_eq!(p.days.len(), KEEP);
        let text = serde_json::to_string(&p.days).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Day>>(&text).unwrap(), p.days);
    }
}
