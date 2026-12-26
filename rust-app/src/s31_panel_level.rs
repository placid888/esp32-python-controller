//! S31 的「等級同步」：升級學到新技能後，把新技能放進循環、讓遊戲重新載入、再把戰鬥循環接著開。
//!
//! 按一下（要按兩次）就做；「升級自動同步」開著時，戰鬥循環在跑、脫離戰鬥幾秒後自己做。
//! 中途按過任何一種停止，就不會再自己開戰鬥循環。

use super::*;
use crate::layout_std::What;

/// 脫離戰鬥這麼久才動手，免得剛要打下一隻就重新載入
const CALM: Duration = Duration::from_secs(6);

/// 做完以後要不要把戰鬥循環開回來
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Resume {
    on: bool,
    paused: bool,
}

#[derive(Default)]
pub(super) struct LevelSync {
    run: Option<Resume>,
    calm: Option<Instant>,
    /// 自動試過的（角色, 等級）；沒成功也不要一直重來
    tried: Option<(String, i64)>,
}

impl LevelSync {
    /// 要不要現在自己做；`quiet`＝循環在跑、沒在戰鬥、也沒在忙別的
    fn due(&mut self, who: &(String, i64), quiet: bool, now: Instant) -> bool {
        if !quiet {
            self.calm = None;
            return false;
        }
        let since = *self.calm.get_or_insert(now);
        if now.saturating_duration_since(since) < CALM || self.tried.as_ref() == Some(who) {
            return false;
        }
        self.tried = Some(who.clone());
        true
    }
}

/// 遊戲裡的插件認得「重新載入並直接套用」這個按鍵；檔案更新了但遊戲還沒重開就不算
fn direct() -> bool {
    let Some(dir) = crate::addon_sync::find_installed_addon_dir() else { return false };
    let time = |n: &str| dir.join(n).metadata().and_then(|m| m.modified()).ok();
    let fresh = time("ESP32AssistBlocks.toc").zip(crate::remote_input::wow_since()).is_some_and(|(a, b)| a <= b);
    fresh && std::fs::read(dir.join("ESP32AssistBlocks_LayoutSync.lua")).is_ok_and(|b| String::from_utf8_lossy(&b).contains("CTRL-SHIFT-F4"))
}

/// 頁面上的按鈕
fn sync_cell(level: i64, need: bool, busy: bool, asked: bool, fight: bool) -> Cell {
    let (label, tip, look) = match (busy, asked, need) {
        (true, ..) => ("正在同步…", "遊戲會重新載入".to_owned(), Look::Off),
        (_, true, _) => ("再按一次同步", if fight { "會停一下循環，好了再開" } else { "遊戲會重新載入一次" }.to_owned(), Look::Ask),
        (.., true) => ("等級同步", "有新技能，要按兩次".to_owned(), Look::Ask),
        _ => ("等級同步", format!("{level} 級，沒有缺技能"), Look::Plain),
    };
    cell(1, 0, label, tip, look, Act::Reapply).icon(paint::UP, Tone::Calm)
}

impl ControllerApp {
    pub(super) fn level_cells(&self) -> [Cell; 2] {
        let busy = matches!(self.layout_std.busy(), Some(What::Level | What::LevelAsk));
        [
            sync_cell(self.cl_level(), self.cl_need().is_some(), busy, self.s31_panel.asked(Act::Reapply), self.vision.is_combat_running()),
            switch(1, 3, "升級自動同步", self.s31_auto.sync, Act::Auto("sync")),
        ]
    }

    /// 已經確認過了。回傳要說的話
    pub(super) fn level_begin(&mut self) -> String {
        if self.layout_std.busy().is_some() {
            return "還在處理上一個，請等一下".to_owned();
        }
        let resume = Resume { on: self.vision.is_combat_running(), paused: self.vision.is_paused() };
        if resume.on {
            self.toggle_combat_loop();
        }
        let wrote = self.cl_apply();
        // 按鍵沒連上、遊戲沒開、或還在忙別的：只寫設定，和以前一樣
        if !wrote || !self.ready().ok() || !crate::remote_input::wow_running() || self.layout_refuse(What::Level, self.panel_fishing()).is_some() {
            return plain(self.cl_status());
        }
        self.reload_prompter.cancel();
        self.wow_to_front(false);
        self.s31_panel.level.run = Some(resume);
        self.layout_std.result = None;
        if direct() {
            self.layout_begin(What::Level)
        } else {
            self.layout_begin(What::LevelAsk);
            "新技能放好了：請在遊戲裡按「立即重新載入」，其他會自動完成".to_owned()
        }
    }

    /// 使用者按了停止：不要再自己把循環開回來
    pub(crate) fn level_stay_stopped(&mut self) {
        if let Some(r) = &mut self.s31_panel.level.run {
            r.on = false;
        }
    }

    /// 每一輪畫面迴圈呼叫；回傳有沒有做事
    pub(super) fn tick_level(&mut self) -> bool {
        if let Some(r) = self.s31_panel.level.run {
            if self.layout_std.busy().is_some() {
                return false;
            }
            self.s31_panel.level.run = None;
            match self.layout_std.result.take() {
                Some((true, _)) => {}
                Some((false, why)) if r.on => {
                    self.panel_say(format!("{why}；戰鬥循環先停著"));
                    return true;
                }
                _ => return true,
            }
            if r.on && !self.vision.is_combat_running() && self.ready().ok() && !self.panel_fishing() {
                self.toggle_combat_loop();
                if self.vision.is_combat_running() {
                    self.vision.set_paused(r.paused);
                    self.panel_say("新技能放進循環了，戰鬥循環也重新開始了".to_owned());
                }
            }
            return true;
        }
        if !self.s31_auto.sync || self.cl_need().is_none() || !self.cl_level_is_live() {
            return false;
        }
        let p = &self.s31_panel;
        let busy = p.dummy.running() || p.fixer.on() || p.go.any() || self.locate.searching() || self.locate.alarm().is_some();
        let fighting = self.vision.snapshot().decision.is_none_or(|d| d.node_combat);
        let quiet = !busy
            && !fighting
            && self.vision.is_combat_running()
            && self.ready().ok()
            && self.layout_refuse(What::Reload, self.panel_fishing()).is_none()
            && crate::safety_guards::is_wow_foreground_now();
        let who = (self.selected_profile.clone(), self.cl_level());
        if !self.s31_panel.level.due(&who, quiet, Instant::now()) {
            return false;
        }
        self.push_log(format!("[等級同步] {}，自動同步。", self.cl_need().unwrap_or_default()));
        let say = self.level_begin();
        self.push_log(format!("[等級同步] {say}"));
        self.panel_say(say);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_until_the_fight_is_over_and_tries_once() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut l = LevelSync::default();
        let seven = ("甲".to_owned(), 7);
        assert!(!l.due(&seven, true, t));
        assert!(!l.due(&seven, false, at(5)), "又打起來了");
        assert!(!l.due(&seven, true, at(6)) && !l.due(&seven, true, at(11)), "從頭算");
        assert!(l.due(&seven, true, at(12)));
        assert!(!l.due(&seven, true, at(60)), "沒成功也不會一直重新載入");
        assert!(l.due(&("甲".to_owned(), 8), true, at(61)), "再升一級");
    }

    #[test]
    fn the_button_says_what_happens() {
        let c = |need, busy, asked, fight| sync_cell(7, need, busy, asked, fight);
        assert_eq!((c(false, false, false, false).value, c(false, false, false, false).look), ("7 級，沒有缺技能".into(), Look::Plain));
        assert_eq!(c(true, false, false, true).look, Look::Ask);
        assert!(c(true, false, true, true).value.contains("再開"));
        assert_eq!(c(true, true, false, false).look, Look::Off);
    }
}
