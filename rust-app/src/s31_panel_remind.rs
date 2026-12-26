//! S31 的「角色提醒」頁：升級學了什麼、該放哪一格、裝備快壞、背包快滿、有更好的裝備。
//!
//! 有值得說的事就自己跳出來，按「知道了」或過一會兒自己收掉；戰鬥中、正在看攻略、正在改設定時先不跳。

use super::*;
use crate::game_status::{Kind, Note, Status};

/// 等不到適合的時機，這麼久以後就算了（控制台裡還是看得到）
const GIVE_UP: Duration = Duration::from_secs(600);
/// 請 S31 打開卻沒打開（例如正在當電腦副屏），等這麼久再試
const RETRY: Duration = Duration::from_secs(60);
/// 一頁幾則；最後一列是按鈕
const ROWS: usize = 3;

/// 這一刻的情形
pub(super) struct Now {
    pub at: Instant,
    pub pops: u64,
    /// 控制台在 S31 上打開著
    pub open: bool,
    /// 正在跑的是哪個畫面（戰鬥或釣魚），而且 S31 顯示著它
    pub live: Option<usize>,
    /// 正在打怪
    pub fighting: bool,
    /// 最近沒有在看攻略
    pub quiet: bool,
    /// 自己跳出來的頁面留多久
    pub stay: Duration,
}

/// 什麼時候跳出提醒、什麼時候收掉
#[derive(Default)]
pub(super) struct Pop {
    seen: u64,
    want: Option<Instant>,
    up: Option<Instant>,
    /// 這次真的有打開
    shown: bool,
    retry: Option<Instant>,
    /// 收掉後回到總覽
    home: bool,
}

impl Pop {
    /// 之前的提醒都當作看過了
    pub fn since(pops: u64) -> Self {
        Self { seen: pops, ..Self::default() }
    }

    /// 正在請 S31 顯示提醒
    pub fn up(&self) -> bool {
        self.up.is_some()
    }

    /// 按了「知道了」，或時間到
    pub fn close(&mut self, live: Option<usize>, path: &mut Vec<usize>) {
        self.up = None;
        if let Some(p) = live {
            *path = vec![p];
        } else if self.home {
            *path = vec![HOME];
        }
    }

    /// 回傳 true＝使用者從提醒頁換去看控制台別的頁，不要收掉
    pub fn step(&mut self, now: &Now, path: &mut Vec<usize>) -> bool {
        if self.seen != now.pops {
            self.seen = now.pops;
            self.want = Some(now.at);
        }
        if self.want.is_some_and(|t| now.at.duration_since(t) > GIVE_UP) {
            self.want = None;
        }
        let calm = !now.fighting;
        if let Some(t) = self.up {
            self.shown |= now.open;
            let age = now.at.duration_since(t);
            if self.shown {
                self.want = None;
            }
            if path[0] != REMIND {
                self.up = None;
                return now.open;
            }
            if self.shown && (!now.open || !calm || age > now.stay) {
                self.close(now.live, path);
            } else if !self.shown && age > Duration::from_secs(5) {
                self.close(now.live, path);
                self.retry = Some(now.at + RETRY);
            }
            return false;
        }
        if self.want.is_none() || !calm || self.retry.is_some_and(|t| now.at < t) {
            return false;
        }
        // 戰鬥畫面開著就換一下；沒開控制台就請 S31 打開；正在改設定時不打擾
        let swap = now.open && (*path == [FIGHT] || *path == [FISH] || *path == [HOME]);
        if swap || (path[0] != HOME && !now.open && now.live.is_none() && now.quiet) {
            self.home = *path == [HOME];
            *path = vec![REMIND];
            (self.up, self.shown, self.retry) = (Some(now.at), swap, None);
        }
        false
    }
}

/// S3 → Shift+3、5 → 5
fn slot_key(k: &str) -> String {
    match k.strip_prefix('S') {
        Some(n) if !n.is_empty() => format!("Shift+{n}"),
        _ => k.to_owned(),
    }
}

impl ControllerApp {
    /// 升級那一則：新技能放哪個鍵、要不要重新套用循環
    fn level_cell(&self, s: &Status, n: &Note, row: i32) -> Cell {
        let plain = |tip: String| cell(0, row, n.head.clone(), tip, Look::Plain, Act::Seen).wide(3).still().icon(paint::STAR, Tone::Good);
        if s.name != self.selected_profile {
            return plain(format!("控制台現在用的是「{}」的設定檔，換成這個角色才能幫你放技能", self.selected_profile));
        }
        let keys: Vec<String> = s.learned.iter().filter_map(|l| self.cl_key_of(l).map(|k| format!("「{l}」放 {} 鍵", slot_key(&k)))).collect();
        let keys = keys.join("、");
        if self.cl_need().is_some() || (!keys.is_empty() && self.cl_behind()) {
            let tip = if keys.is_empty() { "按這裡放進循環（要按兩次）".to_owned() } else { format!("{keys}；按這裡放進循環（要按兩次）") };
            return if self.s31_panel.asked(Act::Reapply) {
                let tip = if self.vision.is_combat_running() { "會停一下戰鬥循環，放好新技能再自動開" } else { "會先自動備份，再讓遊戲重新載入一次" };
                cell(0, row, "再按一次套用", tip, Look::Ask, Act::Reapply).wide(3)
            } else {
                cell(0, row, n.head.clone(), tip, Look::Plain, Act::Reapply).wide(3)
            };
        }
        plain(match (keys.is_empty(), s.learned.is_empty()) {
            (false, _) => keys,
            (true, true) => n.tip.clone(),
            (true, false) => "自動循環不會用到，想用可以自己放到快捷列".to_owned(),
        })
    }

    /// 上面那一行，和下面的方格
    pub(super) fn remind_page(&self) -> (String, Vec<Cell>) {
        let status = self.quest_guide.reminders.status();
        let info = |row, a: &str, b: &str, look| cell(0, row, a, b, look, Act::Seen).wide(3).still();
        let mut out = vec![
            cell(0, 3, "知道了", "", Look::Plain, Act::Seen),
            self.progress_entry(2, 3),
        ];
        let toggle = switch(1, 3, "自動跳出提醒", self.s31_remind, Act::Remind);
        let Some(s) = status else {
            out.push(toggle);
            out.push(info(0, "還沒收到角色狀態", "請開著魔獸、站著不要戰鬥，等幾秒", Look::Plain));
            out.push(info(1, "一直沒有的話", "在電腦主控台同步最新插件，再完全關掉魔獸重新打開", Look::Plain));
            return ("升級、裝備快壞、背包快滿時會提醒你".to_owned(), out);
        };
        let notes = s.notes(&self.s31_auto);
        let pages = notes.len().div_ceil(ROWS).max(1);
        let at = self.s31_panel.remind_at % pages;
        for (i, n) in notes.iter().skip(at * ROWS).take(ROWS).enumerate() {
            let row = i as i32;
            out.push(match n.kind {
                Kind::LevelUp => self.level_cell(&s, n, row),
                Kind::Spec => cell(0, row, n.head.clone(), "看看各專精差在哪、新手選哪個", Look::Plain, Act::Tab(SPECS)).wide(3).icon(paint::STAR, Tone::Good),
                Kind::Talent => cell(0, row, n.head.clone(), "按這裡看先點哪些；在遊戲裡按 N 打開天賦視窗", Look::Plain, Act::Tab(if s.no_spec { SPECS } else { TALENTS })).wide(3).icon(paint::STAR, Tone::Calm),
                k => {
                    let (icon, tone) = match k {
                        Kind::Wear => (paint::WRENCH, Tone::Warn),
                        Kind::Bag => (paint::BAG, Tone::Warn),
                        Kind::Better => (paint::UP, Tone::Good),
                        _ => (paint::STAR, Tone::Calm),
                    };
                    info(row, &n.head, &n.tip, Look::Plain).icon(icon, tone)
                }
            });
        }
        if notes.is_empty() {
            out.push(info(0, "現在沒有要注意的", "升級、裝備快壞、背包快滿、有更好的裝備時會說", Look::Plain));
        }
        // 提醒太多時換成翻頁；開關在「自動顯示」頁也有
        if pages < 2 {
            out.push(toggle);
        } else {
            out.push(cell(1, 3, "看其他的", format!("共 {} 則，第 {} / {pages} 頁", notes.len(), at + 1), Look::Plain, Act::Next("remind")));
        }
        (s.line(), out)
    }

    /// 「其他」頁上的入口
    pub(super) fn remind_entry(&self) -> Cell {
        let value = match self.quest_guide.reminders.status().map(|s| s.notes(&self.s31_auto).len()) {
            None => "還沒收到角色狀態".to_owned(),
            Some(0) => "現在沒有要注意的".to_owned(),
            Some(n) => format!("有 {n} 則"),
        };
        cell(0, 3, "角色提醒", value, Look::Plain, Act::Tab(REMIND))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Run {
        t: Instant,
        pop: Pop,
        path: Vec<usize>,
        now: Now,
    }

    impl Run {
        fn new() -> Self {
            let t = Instant::now();
            Run { t, pop: Pop::default(), path: vec![0], now: Now { at: t, pops: 0, open: false, live: None, fighting: false, quiet: true, stay: Duration::from_secs(45) } }
        }

        fn at(&mut self, secs: u64, change: impl FnOnce(&mut Now)) -> (bool, Vec<usize>) {
            self.now.at = self.t + Duration::from_secs(secs);
            change(&mut self.now);
            self.pop.step(&self.now, &mut self.path);
            (self.pop.up(), self.path.clone())
        }
    }

    #[test]
    fn opens_by_itself_and_goes_away() {
        let mut r = Run::new();
        assert!(!r.at(0, |_| {}).0);
        assert_eq!(r.at(1, |n| n.pops = 1), (true, vec![REMIND]));
        assert!(r.at(2, |n| n.open = true).0);
        assert!(r.at(40, |_| {}).0);
        assert!(!r.at(47, |_| {}).0, "時間到自己收");
        r.at(48, |n| n.open = false);
        assert!(!r.at(100, |_| {}).0, "同一件事不再跳");
        assert!(r.at(101, |n| n.pops = 2).0);
        r.at(102, |n| n.open = true);
        assert!(!r.at(103, |n| n.open = false).0, "按了離開");
        assert!(!r.at(200, |_| {}).0);
    }

    #[test]
    fn waits_for_a_good_moment() {
        let mut r = Run::new();
        // 打怪中不跳，打完換一下戰鬥畫面，再開打就換回去
        r.path = vec![FIGHT];
        assert!(!r.at(1, |n| (n.pops, n.open, n.live, n.fighting) = (1, true, Some(FIGHT), true)).0);
        assert_eq!(r.at(9, |n| n.fighting = false), (true, vec![REMIND]));
        assert_eq!(r.at(12, |n| n.fighting = true), (false, vec![FIGHT]));
        // 正在改設定、正在看攻略都不打擾
        let mut r = Run::new();
        assert!(!r.at(1, |n| (n.pops, n.open) = (1, true)).0);
        assert!(!r.at(2, |n| (n.open, n.quiet) = (false, false)).0);
        assert!(r.at(90, |n| n.quiet = true).0);
        let mut r = Run::new();
        r.at(1, |n| (n.pops, n.quiet) = (1, false));
        assert!(!r.at(700, |n| n.quiet = true).0, "太久以前的就算了");
    }

    #[test]
    fn without_the_fight_page_it_still_waits_for_the_fight_to_end() {
        let mut r = Run::new();
        assert!(!r.at(1, |n| (n.pops, n.fighting) = (1, true)).0);
        assert_eq!(r.at(9, |n| n.fighting = false), (true, vec![REMIND]));
        r.at(10, |n| (n.open, n.stay) = (true, Duration::from_secs(20)));
        assert!(!r.at(31, |_| {}).0, "照設定的時間收");
    }

    #[test]
    fn goes_back_to_the_overview() {
        let mut r = Run::new();
        r.path = vec![HOME];
        assert!(!r.at(1, |n| n.pops = 1).0, "總覽被攻略蓋住，等看完");
        assert_eq!(r.at(2, |n| n.open = true), (true, vec![REMIND]));
        assert_eq!(r.at(60, |_| {}), (false, vec![HOME]));
    }

    #[test]
    fn tries_again_when_the_board_is_busy() {
        let mut r = Run::new();
        assert!(r.at(1, |n| n.pops = 1).0);
        assert!(!r.at(7, |_| {}).0, "沒有打開");
        assert!(!r.at(30, |_| {}).0);
        assert!(r.at(68, |_| {}).0);
    }

    #[test]
    fn looking_at_other_pages_keeps_the_panel() {
        let mut r = Run::new();
        r.at(1, |n| n.pops = 1);
        r.at(2, |n| n.open = true);
        r.path = vec![MENU];
        r.now.at += Duration::from_secs(1);
        assert!(r.pop.step(&r.now, &mut r.path));
        assert!(!r.pop.up() && r.path == [MENU]);
    }

    #[test]
    fn key_names_are_readable() {
        assert_eq!((slot_key("S3"), slot_key("5")), ("Shift+3".into(), "5".into()));
    }
}
