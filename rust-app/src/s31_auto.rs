//! S31 上哪些東西會自己跳出來、什麼時候跳、留多久。S31 與手機的「自動顯示」「提醒細部」兩頁在改。
//!
//! 較早就有的五個開關（攻略、首領、報告、總覽、提醒）仍是各自的偏好；這裡是其餘的細部。

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 按一下換下一個；不在裡面的一律回到預設
const REPORT_MIN: [u16; 4] = [5, 10, 20, 60];
const REPORT_STAY: [u16; 4] = [10, 20, 40, 90];
const HOME_WAIT: [u16; 4] = [10, 20, 60, 180];
const NOTE_STAY: [u16; 4] = [20, 45, 90, 180];
const WEAR_AT: [u16; 4] = [10, 20, 30, 50];
const BAG_AT: [u16; 4] = [0, 2, 5, 10];
const VOICE_VOL: [u16; 4] = [30, 50, 75, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Auto {
    /// 戰鬥循環開始時換成戰鬥畫面
    pub fight: bool,
    /// 開始釣魚時換成釣魚畫面
    pub fish: bool,
    /// 升級學到新技能後自己把它放進循環
    pub sync: bool,
    /// 交任務後列出接下來做什麼
    pub next: bool,
    /// 打超過幾秒才顯示報告；報告留幾秒
    pub report_min: u16,
    pub report_stay: u16,
    /// 停在主頁幾秒換成總覽
    pub home_wait: u16,
    /// 提醒留幾秒
    pub note_stay: u16,
    /// 哪些事會自己跳出來
    pub level: bool,
    pub better: bool,
    pub wear: bool,
    pub bag: bool,
    /// 耐久剩百分之幾、背包剩幾格才跳
    pub wear_at: u16,
    pub bag_at: u16,
    /// 用說的提醒：總開關、音量、哪些事要說
    pub voice: bool,
    pub voice_vol: u16,
    pub say_note: bool,
    pub say_cool: bool,
    pub say_trouble: bool,
    pub say_record: bool,
    pub say_goal: bool,
}

impl Default for Auto {
    fn default() -> Self {
        Self { fight: true, fish: true, sync: true, next: true, report_min: 20, report_stay: 20, home_wait: 20, note_stay: 45, level: true, better: true, wear: true, bag: true, wear_at: 20, bag_at: 2, voice: false, voice_vol: 75, say_note: true, say_cool: true, say_trouble: true, say_record: true, say_goal: true }
    }
}

fn secs(n: u16) -> Duration {
    Duration::from_secs(n.into())
}

/// 60 以上用分鐘說
pub fn span(n: u16) -> String {
    match (n / 60, n % 60) {
        (0, s) => format!("{s} 秒"),
        (m, 0) => format!("{m} 分鐘"),
        (m, s) => format!("{m} 分 {s} 秒"),
    }
}

impl Auto {
    pub fn report_min(&self) -> Duration {
        secs(self.report_min)
    }

    pub fn report_stay(&self) -> Duration {
        secs(self.report_stay)
    }

    pub fn home_wait(&self) -> Duration {
        secs(self.home_wait)
    }

    pub fn note_stay(&self) -> Duration {
        secs(self.note_stay)
    }

    fn number(&mut self, id: &str) -> Option<(&mut u16, &'static [u16])> {
        Some(match id {
            "report_min" => (&mut self.report_min, &REPORT_MIN),
            "report_stay" => (&mut self.report_stay, &REPORT_STAY),
            "home_wait" => (&mut self.home_wait, &HOME_WAIT),
            "note_stay" => (&mut self.note_stay, &NOTE_STAY),
            "wear_at" => (&mut self.wear_at, &WEAR_AT),
            "bag_at" => (&mut self.bag_at, &BAG_AT),
            "voice_vol" => (&mut self.voice_vol, &VOICE_VOL),
            _ => return None,
        })
    }

    fn flag(&mut self, id: &str) -> Option<&mut bool> {
        Some(match id {
            "fight" => &mut self.fight,
            "fish" => &mut self.fish,
            "next" => &mut self.next,
            "sync" => &mut self.sync,
            "level" => &mut self.level,
            "better" => &mut self.better,
            "wear" => &mut self.wear,
            "bag" => &mut self.bag,
            "voice" => &mut self.voice,
            "say_note" => &mut self.say_note,
            "say_cool" => &mut self.say_cool,
            "say_trouble" => &mut self.say_trouble,
            "say_record" => &mut self.say_record,
            "say_goal" => &mut self.say_goal,
            _ => return None,
        })
    }

    /// 偏好檔被改成奇怪的數字時回到預設
    pub fn normalized(mut self) -> Self {
        for id in ["report_min", "report_stay", "home_wait", "note_stay", "wear_at", "bag_at", "voice_vol"] {
            let old = Self::default().number(id).map(|n| *n.0);
            if let (Some((v, all)), Some(old)) = (self.number(id), old) {
                if !all.contains(v) {
                    *v = old;
                }
            }
        }
        self
    }

    /// 按了一格；回傳要說的話
    pub fn press(&mut self, id: &str) -> String {
        if let Some((v, all)) = self.number(id) {
            let at = all.iter().position(|x| x == v).map_or(0, |i| (i + 1) % all.len());
            *v = all[at];
        } else if let Some(v) = self.flag(id) {
            *v ^= true;
        }
        let on = |v: bool| if v { "已打開" } else { "已關閉" };
        match id {
            "fight" => format!("開打顯示戰鬥畫面{}", on(self.fight)),
            "fish" => format!("開釣顯示釣魚畫面{}", on(self.fish)),
            "next" => format!("交任務後列出接下來{}", on(self.next)),
            "sync" => format!("升級自動同步{}", on(self.sync)),
            "level" => format!("升級與天賦提醒{}", on(self.level)),
            "better" => format!("更好的裝備提醒{}", on(self.better)),
            "wear" => format!("裝備快壞提醒{}", on(self.wear)),
            "bag" => format!("背包快滿提醒{}", on(self.bag)),
            "report_min" => format!("打超過 {} 才顯示報告；倒下的那一場一定顯示", span(self.report_min)),
            "report_stay" => format!("報告留 {}", span(self.report_stay)),
            "home_wait" => format!("停在主頁 {} 換成總覽", span(self.home_wait)),
            "note_stay" => format!("提醒留 {}", span(self.note_stay)),
            "wear_at" => format!("耐久剩 {}% 時提醒", self.wear_at),
            "bag_at" => format!("背包{}時提醒", self.bag_text()),
            "voice" => format!("語音提醒{}", on(self.voice)),
            "voice_vol" => format!("說話音量 {}%", self.voice_vol),
            "say_note" => format!("說出角色提醒{}", on(self.say_note)),
            "say_cool" => format!("說出大招好了{}", on(self.say_cool)),
            "say_trouble" => format!("說出狀況{}", on(self.say_trouble)),
            "say_record" => format!("說出新紀錄{}", on(self.say_record)),
            "say_goal" => format!("說出目標達成{}", on(self.say_goal)),
            _ => String::new(),
        }
    }

    pub fn bag_text(&self) -> String {
        if self.bag_at == 0 { "全滿".to_owned() } else { format!("剩 {} 格", self.bag_at) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_press_changes_something_and_comes_back() {
        for id in ["fight", "fish", "sync", "next", "report_min", "report_stay", "home_wait", "note_stay", "level", "better", "wear", "bag", "wear_at", "bag_at", "voice", "voice_vol", "say_note", "say_cool", "say_trouble", "say_record", "say_goal"] {
            let mut a = Auto::default();
            let mut n = 0;
            loop {
                let old = a;
                assert!(!a.press(id).is_empty(), "{id}");
                assert_ne!(a, old, "{id}");
                assert_eq!(a.normalized(), a, "{id}");
                n += 1;
                if a == Auto::default() {
                    break;
                }
                assert!(n < 9, "{id} 繞不回來");
            }
        }
    }

    #[test]
    fn old_or_broken_files_use_the_defaults() {
        assert_eq!(serde_json::from_str::<Auto>("{}").unwrap(), Auto::default());
        let a = Auto { home_wait: 7, wear_at: 30, ..Auto::default() }.normalized();
        assert_eq!((a.home_wait, a.wear_at), (20, 30));
        assert_eq!((span(45), span(90), span(180)), ("45 秒".into(), "1 分 30 秒".into(), "3 分鐘".into()));
    }
}
