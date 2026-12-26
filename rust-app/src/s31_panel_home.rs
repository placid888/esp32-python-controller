//! S31 的「總覽」：開著魔獸、沒在戰鬥時，停在主頁一會兒就換成這一頁。
//! 時間、等級與經驗、耐久、背包、金錢、追蹤中的任務（點一下看攻略）和提醒。
//!
//! 不用更新韌體：借戰鬥畫面「自己打開控制台」的方法，並用 `screen` 指令問 S31 現在是哪個畫面，
//! 只有停在遊戲主頁才換，不會蓋掉攻略、副屏或手機畫面。

use super::*;

/// 使用者按「離開」回主頁後，這段時間不再換
const REST: Duration = Duration::from_secs(180);
/// 請 S31 打開卻沒打開，等這麼久再試
const RETRY: Duration = Duration::from_secs(60);
/// 放幾個任務
const QUESTS: usize = 4;

/// S31 現在是哪個畫面；用另一個連線問，不會和控制台的回答混在一起
pub(super) fn screen_now(host: &str) -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((host, 8888)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    s.send(br#"{"action":"screen"}"#).ok()?;
    let mut buf = [0u8; 512];
    let n = s.recv(&mut buf).ok()?;
    let v: Value = serde_json::from_slice(&buf[..n]).ok()?;
    v["screen"].as_str().map(str::to_owned)
}

pub(super) struct Now<'a> {
    pub at: Instant,
    /// 開關打開、魔獸開著、沒在釣魚
    pub on: bool,
    pub open: bool,
    pub live: bool,
    /// 正在跳提醒
    pub pop: bool,
    /// 停在主頁這麼久才換
    pub wait: Duration,
    pub screen: Option<&'a str>,
}

/// 什麼時候換成總覽、什麼時候收掉
#[derive(Default)]
pub(super) struct Home {
    up: bool,
    asked: Option<Instant>,
    shown: bool,
    /// 從什麼時候起停在主頁
    since: Option<Instant>,
    rest: Option<Instant>,
}

impl Home {
    pub fn up(&self) -> bool {
        self.up
    }

    /// 現在需不需要問 S31 是哪個畫面
    pub fn curious(&self, open: bool, live: bool) -> bool {
        !open && !live
    }

    fn down(&mut self, rest: Option<Instant>) {
        *self = Self { rest, ..Self::default() };
    }

    /// 回傳 true＝使用者換去看控制台別的頁，不要收掉
    pub fn step(&mut self, now: &Now, path: &mut Vec<usize>) -> bool {
        if self.up {
            self.shown |= now.open;
            if path[0] != HOME && !now.pop {
                self.down(None);
                return now.open;
            }
            if !now.on || now.live {
                self.down(None);
            } else if self.shown && !now.open {
                // 看攻略、螢幕保護時還算開著，看完會回來；真的回到主頁才是按了離開
                match now.screen {
                    Some("game") => self.down(Some(now.at + REST)),
                    Some("pc" | "status") => self.down(None),
                    _ => {}
                }
            } else if !self.shown && self.asked.is_some_and(|t| now.at.duration_since(t) > Duration::from_secs(5)) {
                self.down(Some(now.at + RETRY));
            }
            return false;
        }
        if !now.on || now.live || now.open || now.pop || now.screen != Some("game") {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now.at);
        if now.at.duration_since(since) >= now.wait && self.rest.is_none_or(|t| now.at >= t) {
            *path = vec![HOME];
            (self.up, self.asked, self.shown) = (true, Some(now.at), false);
        }
        false
    }
}

/// 銅幣 → 「12 金 34 銀」
pub(super) fn money(c: u64) -> String {
    match (c / 10_000, c / 100 % 100, c % 100) {
        (0, 0, c) => format!("{c} 銅"),
        (0, s, _) => format!("{s} 銀"),
        (g, s, _) if g < 1000 => format!("{g} 金 {s} 銀"),
        (g, ..) => format!("{} 金", fight::comma(g)),
    }
}

/// 總覽頁上面那一塊
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct HomeTop {
    pub head: String,
    pub line: String,
    /// （圖示, 字, 要不要用黃字）；空的就寫 `line`
    pub stats: Vec<(char, String, bool)>,
    /// 經驗百分比；滿級或讀不到就沒有
    pub xp: Option<u32>,
}

impl ControllerApp {
    /// `combat`：「戰鬥」分頁上的開始鈕，搬過來用同一個
    pub(super) fn home_page(&self, combat: &Cell) -> (HomeTop, Vec<Cell>) {
        let (_, _, _, h, m, _) = crate::class_logic::local_now();
        let mut top = HomeTop { head: format!("{h:02}:{m:02}"), line: "還沒收到角色狀態".to_owned(), stats: Vec::new(), xp: None };
        let status = self.quest_guide.reminders.status();
        if let Some(s) = &status {
            top.head += &format!("　{}　{} 級", s.name, s.level);
            top.xp = s.xp;
            top.stats.extend(s.xp.map(|v| (paint::STAR, format!("經驗 {v}%"), false)));
            top.stats.extend(s.wear.map(|v| (paint::WRENCH, format!("耐久 {v}%"), v <= 25)));
            top.stats.extend(s.free.map(|v| (paint::BAG, format!("背包剩 {v} 格"), v <= 3)));
            top.stats.extend(s.money.map(|v| (paint::COIN, money(v), false)));
        }
        let half = |col, row, label: String, value: String, act| Cell { cols: 2, ..cell(col, row, label, value, Look::Plain, act) };
        let mut out: Vec<Cell> = self
            .quest_guide
            .tracked(QUESTS)
            .into_iter()
            .enumerate()
            .map(|(i, q)| {
                let how = match (q.ready, q.total) {
                    (true, _) => "完成了，可以去交".to_owned(),
                    (_, 0) => "進行中".to_owned(),
                    (_, n) => format!("目標 {} / {n}", q.done),
                };
                let zone = if q.zone.is_empty() { String::new() } else { format!("　{}", q.zone) };
                let c = half(i as i32 % 2, i as i32 / 2, q.title, how + &zone, Act::ShowQuest(q.id));
                let (icon, tone) = if q.ready { (paint::DONE, Tone::Good) } else { (paint::FLAG, Tone::Calm) };
                Cell { bar: (!q.ready && q.total > 0).then(|| (q.done * 1000 / q.total) as i32), ..c.icon(icon, tone) }
            })
            .collect();
        if out.is_empty() {
            out.push(cell(0, 0, "沒有任務", "接了任務，這裡會列出來，點一下就看攻略", Look::Plain, Act::Seen).wide(3).still());
        }
        let note = status.map(|s| s.notes(&self.s31_auto)).unwrap_or_default();
        out.push(match note.first() {
            Some(n) if note.len() > 1 => cell(0, 2, n.head.clone(), format!("還有 {} 則提醒，按這裡看", note.len() - 1), Look::Plain, Act::Tab(REMIND)).icon(paint::BELL, Tone::Warn),
            Some(n) => cell(0, 2, n.head.clone(), if n.tip.is_empty() { "按這裡看".to_owned() } else { n.tip.clone() }, Look::Plain, Act::Tab(REMIND)).icon(paint::BELL, Tone::Warn),
            // 沒事要提醒時，這一格放今日目標；沒訂就放練等進度
            None if self.s31_more.goals.none() => self.progress_entry(0, 2),
            None => self.goal_entry(0, 2),
        }
        .wide(2));
        let n = self.fight.log.count;
        out.push(cell(2, 2, "戰後報告", if n == 0 { "還沒有打過".to_owned() } else { format!("這次打了 {n} 場") }, Look::Plain, Act::Tab(REPORT)));
        out.push(Cell { span: 1, row: 3, ..combat.clone() });
        out.push(if self.quest_guide_on {
            cell(1, 3, "任務攻略", "看完會回到這裡", Look::Plain, Act::Guide)
        } else {
            cell(1, 3, "任務攻略", "「點任務顯示攻略」沒有開", Look::Off, Act::Guide)
        });
        out.push(cell(2, 3, "控制台", "其他設定", Look::Plain, Act::Tab(0)));
        (top, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Run {
        t: Instant,
        home: Home,
        path: Vec<usize>,
    }

    impl Run {
        fn new() -> Self {
            Run { t: Instant::now(), home: Home::default(), path: vec![0] }
        }

        fn at(&mut self, secs: u64, screen: &str, change: impl FnOnce(&mut Now)) -> bool {
            let mut n = Now { at: self.t + Duration::from_secs(secs), on: true, open: screen == "panel", live: false, pop: false, wait: Duration::from_secs(20), screen: Some(screen) };
            change(&mut n);
            self.home.step(&n, &mut self.path);
            self.home.up()
        }
    }

    #[test]
    fn comes_up_only_on_the_main_page() {
        let mut r = Run::new();
        assert!(!r.at(0, "game", |_| {}));
        assert!(!r.at(15, "guide", |_| {}), "在看攻略");
        assert!(!r.at(25, "game", |_| {}), "重新算");
        assert!(r.at(46, "game", |_| {}));
        assert_eq!(r.path, [HOME]);
        assert!(r.at(47, "panel", |_| {}));
        assert!(r.at(60, "guide", |_| {}), "看完攻略會回來");
        assert!(r.at(90, "panel", |_| {}));
        assert!(!r.at(100, "game", |_| {}), "按了離開");
        assert!(!r.at(200, "game", |_| {}));
        assert!(r.at(290, "game", |_| {}));
        assert!(!r.at(291, "panel", |n| n.live = true), "開始戰鬥就讓給戰鬥畫面");
        let mut r = Run::new();
        r.at(0, "game", |_| {});
        assert!(r.at(20, "game", |_| {}) && r.at(21, "panel", |_| {}));
        assert!(!r.at(30, "panel", |n| n.on = false), "魔獸關了");
        let mut r = Run::new();
        r.at(0, "game", |n| n.on = false);
        assert!(!r.at(60, "game", |n| n.on = false));
    }

    #[test]
    fn other_pages_keep_the_panel() {
        let mut r = Run::new();
        r.at(0, "game", |_| {});
        r.at(21, "game", |_| {});
        r.at(22, "panel", |_| {});
        r.path = vec![HOME, REPORT];
        assert!(r.at(23, "panel", |_| {}));
        r.path = vec![REMIND];
        assert!(r.at(24, "panel", |n| n.pop = true), "提醒蓋在上面");
        r.path = vec![MENU];
        let n = Now { at: r.t + Duration::from_secs(25), on: true, open: true, live: false, pop: false, wait: Duration::from_secs(20), screen: None };
        assert!(r.home.step(&n, &mut r.path) && !r.home.up());
    }

    #[test]
    fn gives_up_when_the_board_does_not_open_it() {
        let mut r = Run::new();
        r.at(0, "game", |_| {});
        assert!(r.at(20, "game", |_| {}));
        assert!(!r.at(26, "game", |_| {}));
        assert!(!r.at(60, "game", |_| {}));
        assert!(r.at(90, "game", |_| {}));
    }

    #[test]
    fn fight_gets_the_screen_back_from_a_guide() {
        let t = Instant::now();
        assert!(regrab(true, false, t).is_some_and(|g| g > t));
        assert_eq!((regrab(true, true, t), regrab(false, false, t)), (None, None));
    }

    #[test]
    fn coins() {
        assert_eq!([money(7), money(350), money(12_3456), money(1234_00_00)], ["7 銅", "3 銀", "12 金 34 銀", "1,234 金"]);
    }
}
