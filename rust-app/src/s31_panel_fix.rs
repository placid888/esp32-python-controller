//! S31 的「全部修好」：把一鍵檢查裡能自動修的一項一項做完，每做完一項重新檢查一次再做下一項。
//! 做的事和自己按那一格一樣；要按兩次才開始，再按一次就停。

use super::*;
use crate::layout_std::What;

/// 先把路打通，再抓座標，最後才動設定
const ORDER: [Act; 8] = [Act::Wow, Act::Connect, Act::GameMode, Act::AddonSync, Act::Locate, Act::CharSync, Act::Reapply, Act::Layout(What::Keys)];
/// 做完一項，等這麼久之後的檢查結果才算數
const SETTLE: Duration = Duration::from_secs(4);
/// 全部加起來最多這麼久
const GIVE_UP: Duration = Duration::from_secs(120);

pub(super) fn can(a: Act) -> bool {
    ORDER.contains(&a)
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Do(Act),
    /// 插件更新了，要重開魔獸才能繼續
    Restart,
    End,
}

/// 正在一項一項修
#[derive(Default)]
pub(super) struct Fixer(Option<Run>);

struct Run {
    began: Instant,
    last: Option<Instant>,
    done: Vec<Act>,
}

impl Run {
    /// `seen`：最近一次檢查是什麼時候開始看的；`idle`：上一項已經做完
    fn step(&mut self, now: Instant, seen: Option<Instant>, fixes: &[Act], idle: bool) -> Step {
        if now.saturating_duration_since(self.began) >= GIVE_UP {
            return Step::End;
        }
        if !idle {
            // 做到一半，從做完之後重新算
            self.last = self.last.map(|_| now);
            return Step::Wait;
        }
        if self.done.last() == Some(&Act::AddonSync) {
            return Step::Restart;
        }
        if seen.is_none_or(|s| self.last.is_some_and(|l| s < l + SETTLE)) {
            return Step::Wait;
        }
        // 做過一次還是不行的不再做
        match ORDER.into_iter().find(|a| fixes.contains(a) && !self.done.contains(a)) {
            Some(a) => {
                self.done.push(a);
                self.last = Some(now);
                Step::Do(a)
            }
            None => Step::End,
        }
    }
}

impl Fixer {
    pub fn on(&self) -> bool {
        self.0.is_some()
    }
}

/// 最後那一句：`left` 是還有問題的項目
fn result(done: usize, left: &[&str]) -> String {
    match (done, left) {
        (_, []) => "都正常了，可以開打".to_owned(),
        (0, l) => format!("這些沒辦法自動修，按一下看說明：{}", l.join("、")),
        (n, l) => format!("處理了 {n} 項，還要你看一下：{}", l.join("、")),
    }
}

/// 檢查頁上的按鈕；沒有能自動修的就沒有
pub(super) fn fix_cell(n: usize, on: bool, asked: bool) -> Option<Cell> {
    let (label, value, look) = match (on, asked, n) {
        (true, ..) => ("正在修…", "按一下停止".to_owned(), Look::Ask),
        (_, _, 0) => return None,
        (_, true, _) => ("再按一次開始修", "先不要動滑鼠鍵盤".to_owned(), Look::Ask),
        _ => ("全部修好", format!("{n} 項，要按兩次"), Look::On),
    };
    Some(cell(0, 3, label, value, look, Act::FixAll))
}

impl ControllerApp {
    pub(super) fn fix_all(&mut self) -> Option<String> {
        if self.s31_panel.fixer.0.take().is_some() {
            return Some("已停止，剩下的沒有修".to_owned());
        }
        if self.vision.is_combat_running() {
            return Some("請先停止戰鬥循環".to_owned());
        }
        if self.panel_fishing() {
            return Some("正在釣魚，請先停止釣魚".to_owned());
        }
        if !self.panel_confirm(Act::FixAll) {
            return None;
        }
        self.s31_panel.fixer.0 = Some(Run { began: Instant::now(), last: None, done: Vec::new() });
        Some("開始一項一項修，先不要動滑鼠鍵盤".to_owned())
    }

    /// 回傳有沒有做事
    pub(super) fn tick_fix(&mut self) -> bool {
        if !self.s31_panel.fixer.on() {
            return false;
        }
        // 中途在電腦上開打了：不要去停它
        if self.vision.is_combat_running() {
            self.s31_panel.fixer.0 = None;
            return false;
        }
        let idle = !self.locate.searching() && self.layout_std.busy().is_none() && !self.s31_panel.go.any();
        let (fixes, left, seen) = self.fixable();
        let Some(run) = &mut self.s31_panel.fixer.0 else { return false };
        let say = match run.step(Instant::now(), seen, &fixes, idle) {
            Step::Wait => return false,
            Step::Do(a) => {
                // 一開始已經按過兩次了
                self.s31_panel.ask = Some((a, Instant::now()));
                self.panel_do(a);
                return true;
            }
            Step::Restart => "插件更新好了：請完全關掉魔獸再開，回來再按一次「全部修好」".to_owned(),
            Step::End => result(run.done.len(), &left),
        };
        self.s31_panel.fixer.0 = None;
        self.push_log(format!("[S31 控制台] {say}"));
        self.panel_say(say);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_thing_at_a_time_and_never_twice() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut r = Run { began: t, last: None, done: vec![] };
        let all = [Act::Layout(What::Keys), Act::Locate, Act::Wow];
        assert_eq!(r.step(at(0), None, &all, true), Step::Wait, "還沒檢查過");
        assert_eq!(r.step(at(1), Some(at(0)), &all, true), Step::Do(Act::Wow));
        assert_eq!(r.step(at(2), Some(at(2)), &all, true), Step::Wait, "剛做完，結果還是舊的");
        assert_eq!(r.step(at(6), Some(at(6)), &all[..2], true), Step::Do(Act::Locate));
        assert_eq!(r.step(at(9), Some(at(9)), &all[..2], false), Step::Wait, "還在找色塊");
        assert_eq!(r.step(at(11), Some(at(11)), &all[..2], true), Step::Wait);
        assert_eq!(r.step(at(14), Some(at(14)), &all[..2], true), Step::Do(Act::Layout(What::Keys)), "沒修好的不再試，換下一項");
        assert_eq!(r.step(at(20), Some(at(20)), &all[..2], true), Step::End);
        assert_eq!(Run { began: t, last: None, done: vec![] }.step(at(121), None, &all, false), Step::End);
    }

    #[test]
    fn a_new_addon_needs_the_game_restarted() {
        let t = Instant::now();
        let mut r = Run { began: t, last: None, done: vec![] };
        let all = [Act::AddonSync, Act::Reapply];
        assert_eq!(r.step(t, Some(t), &all, true), Step::Do(Act::AddonSync));
        assert_eq!(r.step(t, Some(t), &all, true), Step::Restart);
    }

    #[test]
    fn says_what_is_left() {
        assert!(result(3, &[]).contains("可以開打"));
        assert!(result(2, &["S31"]).contains("2 項") && result(0, &["S31"]).contains("說明"));
        assert!(fix_cell(0, false, false).is_none() && fix_cell(0, true, false).is_some());
    }
}
