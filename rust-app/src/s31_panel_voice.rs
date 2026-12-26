//! 「語音提醒」：背包快滿、大招好了、循環出狀況時用說的，打怪時不用一直看螢幕。
//!
//! 預設關著。釣魚時不說話：聽上鉤的聲音時，電腦自己出聲會被當成上鉤。

use super::*;
use crate::s31_auto::Auto;

/// 冷卻這麼久以上的才說「好了」（毫秒），不然會一直講
pub(super) const BIG: u32 = 60_000;
/// 打怪時按鍵斷線這麼久才說，閃一下不算
const CUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Say {
    Note,
    Cool,
    Trouble,
    Record,
    /// 目標達成、學會一招
    Goal,
}

fn allowed(a: &Auto, what: Say, fishing: bool) -> bool {
    let on = match what {
        Say::Note => a.say_note,
        Say::Cool => a.say_cool,
        Say::Trouble => a.say_trouble,
        Say::Record => a.say_record,
        Say::Goal => a.say_goal,
    };
    // 出狀況時釣魚已經停了，或正要停
    a.voice && on && (!fishing || what == Say::Trouble)
}

#[derive(Default)]
pub(super) struct Voice {
    out: crate::speech::Speech,
    /// 抓不到色塊、按鍵斷線：說過了
    lost: bool,
    cut: Option<Instant>,
    cut_said: bool,
    /// 說過新紀錄的是第幾場
    record: u32,
}

impl Voice {
    /// 按鍵斷線剛好滿一段時間，只說一次
    fn cut(&mut self, off: bool, now: Instant) -> bool {
        if !off {
            (self.cut, self.cut_said) = (None, false);
            return false;
        }
        let since = *self.cut.get_or_insert(now);
        now.saturating_duration_since(since) >= CUT && !std::mem::replace(&mut self.cut_said, true)
    }
}

fn page(a: &Auto) -> Vec<Cell> {
    let kind = |col, row, label: &str, on, id| {
        let c = switch(col, row, label, on, Act::Auto(id));
        if a.voice { c } else { Cell { look: Look::Off, toggle: None, value: "要先打開語音提醒".to_owned(), ..c } }
    };
    vec![
        switch(0, 0, "語音提醒", a.voice, Act::Auto("voice")),
        cell(1, 0, "說話音量", format!("{}%", a.voice_vol), Look::Plain, Act::Auto("voice_vol")),
        cell(2, 0, "試聽", "說一句聽聽看", Look::Plain, Act::Next("voice")),
        kind(0, 1, "角色提醒", a.say_note, "say_note"),
        kind(1, 1, "大招好了", a.say_cool, "say_cool"),
        kind(2, 1, "出狀況", a.say_trouble, "say_trouble"),
        kind(0, 2, "打出新紀錄", a.say_record, "say_record"),
        kind(1, 2, "目標達成", a.say_goal, "say_goal"),
        cell(2, 2, "釣魚時不會說話", "免得被當成上鉤", Look::Plain, Act::Seen).still(),
        cell(0, 3, "提醒細部", "哪些事要提醒", Look::Plain, Act::Tab(AUTO_NOTE)),
        cell(2, 3, "返回", "", Look::Plain, Act::Back),
    ]
}

impl ControllerApp {
    pub(crate) fn say(&mut self, what: Say, text: &str) {
        if allowed(&self.s31_auto, what, self.panel_fishing()) {
            self.s31_panel.voice.out.say(text, self.s31_auto.voice_vol);
        }
    }

    /// 試聽：關著也會說，但釣魚時一樣不出聲
    pub(super) fn voice_test(&mut self) -> String {
        self.read_out("語音提醒會像這樣說話")
    }

    /// 使用者自己按的，唸一整段
    pub(super) fn read_out(&mut self, text: &str) -> String {
        if self.panel_fishing() {
            return "正在釣魚，不能出聲，免得被當成上鉤".to_owned();
        }
        self.s31_panel.voice.out.read(text, self.s31_auto.voice_vol);
        "正在說話；聽不到就看電腦的喇叭和音量".to_owned()
    }

    pub(super) fn tick_voice(&mut self) {
        for t in self.quest_guide.reminders.take_said() {
            self.say(Say::Note, &t);
        }
        let lost = self.locate.alarm().is_some();
        if lost && !std::mem::replace(&mut self.s31_panel.voice.lost, lost) {
            self.say(Say::Trouble, "抓不到遊戲畫面的色塊，已經停止送按鍵");
        }
        self.s31_panel.voice.lost = lost;
        let dry = self.transport.output_mode() == OutputMode::DryRun;
        let off = self.vision.is_combat_running() && !dry && (!self.transport.is_open() || self.conn_state != ConnState::Connected);
        if self.s31_panel.voice.cut(off, Instant::now()) {
            self.say(Say::Trouble, "按鍵斷線了，戰鬥循環沒有在按");
        }
        let n = self.fight.log.count;
        if self.fight.log.list.front().is_some_and(|f| f.mark.record) && std::mem::replace(&mut self.s31_panel.voice.record, n) != n {
            self.say(Say::Record, "新紀錄，這是你打過最高的每秒傷害");
        }
    }

    pub(super) fn voice_page(&self) -> Vec<Cell> {
        page(&self.s31_auto)
    }
}

/// 「提醒細部」頁上的入口
pub(super) fn entry(a: &Auto, col: i32, row: i32) -> Cell {
    cell(col, row, "語音提醒", if a.voice { "開著" } else { "關著；用說的提醒你" }, Look::Plain, Act::Tab(VOICE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_quiet_unless_asked() {
        let d = Auto::default();
        assert!(!allowed(&d, Say::Trouble, false), "預設關著");
        let on = Auto { voice: true, ..d };
        assert!([Say::Note, Say::Cool, Say::Trouble, Say::Record, Say::Goal].iter().all(|s| allowed(&on, *s, false)));
        assert!(!allowed(&on, Say::Note, true) && !allowed(&on, Say::Cool, true), "釣魚時不出聲");
        assert!(allowed(&on, Say::Trouble, true), "停下來的原因還是要說");
        assert!(!allowed(&Auto { say_cool: false, ..on }, Say::Cool, false));
    }

    #[test]
    fn a_short_break_is_not_worth_saying() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut v = Voice::default();
        assert!(!v.cut(true, t) && !v.cut(false, at(2)) && !v.cut(true, at(5)));
        assert!(v.cut(true, at(9)) && !v.cut(true, at(60)), "只說一次");
        v.cut(false, at(61));
        v.cut(true, at(62));
        assert!(v.cut(true, at(70)));
    }

    #[test]
    fn details_need_the_main_switch() {
        let off = page(&Auto::default());
        assert_eq!(off.iter().filter(|c| c.look == Look::Off).count(), 5);
        assert!(page(&Auto { voice: true, ..Auto::default() }).iter().all(|c| c.look != Look::Off));
    }
}
