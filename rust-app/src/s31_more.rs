//! 今日目標、畫面風格、新手教學學到哪裡：S31 與手機上改，和其他偏好存在一起。

use serde::{Deserialize, Serialize};

/// 學過的最多記幾個
const LEARNED: usize = 600;

/// 今日目標；0＝沒有訂
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Goals {
    pub level: u16,
    pub fights: u16,
    pub minutes: u16,
    pub fish: u16,
    pub gold: u16,
}

pub const KINDS: usize = 5;
const LEVEL: &[u16] = &[0, 1, 2, 3, 4, 5, 8, 10];
const FIGHTS: &[u16] = &[0, 10, 20, 30, 50, 80, 100, 150, 200, 300];
const MINUTES: &[u16] = &[0, 30, 60, 90, 120, 180, 240];
const FISH: &[u16] = &[0, 10, 20, 30, 50, 80, 100, 150, 200, 300];
const GOLD: &[u16] = &[0, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 5000, 10000];

/// 往上或往下找清單裡的下一格；到底就不動
fn step(list: &[u16], v: u16, up: bool) -> u16 {
    let next = if up { list.iter().find(|x| **x > v) } else { list.iter().rev().find(|x| **x < v) };
    next.copied().unwrap_or(v)
}

/// 最接近又不超過的一格，至少是第一個不是 0 的
fn fit(list: &[u16], v: u32) -> u16 {
    list.iter().rev().find(|x| u32::from(**x) <= v && **x > 0).copied().unwrap_or(list[1])
}

impl Goals {
    /// 順序：升級、打怪、時間、釣魚、賺錢
    pub fn all(&self) -> [u16; KINDS] {
        [self.level, self.fights, self.minutes, self.fish, self.gold]
    }

    pub fn none(&self) -> bool {
        *self == Self::default()
    }

    fn slot(&mut self, id: &str) -> Option<(&mut u16, &'static [u16])> {
        Some(match id {
            "g_level" => (&mut self.level, LEVEL),
            "g_fights" => (&mut self.fights, FIGHTS),
            "g_minutes" => (&mut self.minutes, MINUTES),
            "g_fish" => (&mut self.fish, FISH),
            "g_gold" => (&mut self.gold, GOLD),
            _ => return None,
        })
    }

    pub fn step(&mut self, id: &str, up: bool) -> bool {
        let Some((v, list)) = self.slot(id) else { return false };
        *v = step(list, *v, up);
        true
    }

    /// 照平常一天打幾場、玩幾分鐘來訂；沒有紀錄就給一組簡單的
    pub fn suggest(usual: Option<(u32, u32)>, max_level: bool) -> Self {
        let (fights, minutes) = usual.unwrap_or((30, 60));
        Self { level: u16::from(!max_level), fights: fit(FIGHTS, fights), minutes: fit(MINUTES, minutes), ..Self::default() }
    }
}

/// S31 控制台的顏色
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Contrast,
    Warm,
    Light,
}

impl Theme {
    pub const ALL: [Self; 4] = [Self::Dark, Self::Contrast, Self::Warm, Self::Light];

    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "深色",
            Self::Contrast => "黑底亮字",
            Self::Warm => "暖色",
            Self::Light => "淺色",
        }
    }
}

const BRIGHT: &[u16] = &[10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
const DIM: &[u16] = &[5, 10, 15, 20, 30, 40, 50];
/// 晚上幾點開始、早上幾點結束
const FROM: &[u16] = &[18, 19, 20, 21, 22, 23, 24, 25];
const TO: &[u16] = &[5, 6, 7, 8, 9, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// 字大一點
    pub big: bool,
    pub theme: Theme,
    /// S31 平常的亮度；0＝還不知道，會先問 S31
    pub bright: u16,
    /// 晚上自動調暗
    pub night: bool,
    pub dim: u16,
    /// 晚上換成暖色
    pub warm: bool,
    /// 24 以上是隔天凌晨
    pub from: u16,
    pub to: u16,
}

impl Default for Look {
    fn default() -> Self {
        Self { big: false, theme: Theme::Dark, bright: 0, night: false, dim: 20, warm: true, from: 22, to: 7 }
    }
}

/// 22 → 22:00，25 → 01:00；手機上的格子窄，寫長了會被切掉
pub fn hour(h: u16) -> String {
    format!("{:02}:00", h % 24)
}

impl Look {
    /// 現在算不算晚上（有打開自動調暗才算）
    pub fn dark_now(&self, h: u32) -> bool {
        // 從 `from` 到隔天的 `to`；凌晨的鐘點加 24 再比
        let h = h as u16;
        self.night && [h, h + 24].iter().any(|h| (self.from..self.to + 24).contains(h))
    }

    /// 現在該用的亮度；不該由我們管就是 None
    pub fn want(&self, h: u32) -> Option<u16> {
        self.night.then(|| if self.dark_now(h) { self.dim } else { self.bright }).filter(|v| *v > 0)
    }

    pub fn theme_now(&self, h: u32) -> Theme {
        if self.warm && self.dark_now(h) { Theme::Warm } else { self.theme }
    }

    fn slot(&mut self, id: &str) -> Option<(&mut u16, &'static [u16])> {
        Some(match id {
            "k_bright" => (&mut self.bright, BRIGHT),
            "k_dim" => (&mut self.dim, DIM),
            "k_from" => (&mut self.from, FROM),
            "k_to" => (&mut self.to, TO),
            _ => return None,
        })
    }

    pub fn step(&mut self, id: &str, up: bool) -> bool {
        let Some((v, list)) = self.slot(id) else { return false };
        *v = step(list, *v, up);
        true
    }

    /// 按了一格；回傳要說的話
    pub fn press(&mut self, id: &str) -> String {
        let on = |v: bool| if v { "已打開" } else { "已關閉" };
        match id {
            "theme" => {
                let i = Theme::ALL.iter().position(|t| *t == self.theme).unwrap_or(0);
                self.theme = Theme::ALL[(i + 1) % Theme::ALL.len()];
                format!("配色：{}", self.theme.name())
            }
            "big" => {
                self.big ^= true;
                format!("字體：{}", if self.big { "大" } else { "一般" })
            }
            "night" => {
                self.night ^= true;
                format!("晚上自動調暗{}", on(self.night))
            }
            "warm" => {
                self.warm ^= true;
                format!("晚上換暖色{}", on(self.warm))
            }
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct More {
    /// 新手教學學會的：基本功用自己的代號，技能是 s＋技能編號
    pub learned: Vec<String>,
    pub goals: Goals,
    pub look: Look,
}

impl More {
    /// 偏好檔被改成奇怪的東西時回到預設
    pub fn normalized(&self) -> Self {
        let mut out = self.clone();
        let mut seen = std::collections::HashSet::new();
        out.learned.retain(|s| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()) && seen.insert(s.clone()));
        let extra = out.learned.len().saturating_sub(LEARNED);
        out.learned.drain(..extra);
        for id in ["g_level", "g_fights", "g_minutes", "g_fish", "g_gold"] {
            if let Some((v, list)) = out.goals.slot(id) {
                if !list.contains(v) {
                    *v = 0;
                }
            }
        }
        // 亮度是從 S31 讀回來的，不一定剛好在格子上
        out.look.bright = out.look.bright.min(100);
        for id in ["k_dim", "k_from", "k_to"] {
            let old = Look::default().slot(id).map(|s| *s.0);
            if let (Some((v, list)), Some(old)) = (out.look.slot(id), old) {
                if !list.contains(v) {
                    *v = old;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goals_step_and_stop_at_the_ends() {
        let mut g = Goals::default();
        assert!(g.none() && g.step("g_level", true) && !g.step("沒有", true));
        assert_eq!(g.all(), [1, 0, 0, 0, 0]);
        g.step("g_level", false);
        g.step("g_level", false);
        assert!(g.none());
        assert_eq!(Goals::suggest(None, false), Goals { level: 1, fights: 30, minutes: 60, ..Goals::default() });
        assert_eq!(Goals::suggest(Some((66, 95)), true), Goals { fights: 50, minutes: 90, ..Goals::default() });
        assert_eq!(Goals::suggest(Some((3, 9)), true), Goals { fights: 10, minutes: 30, ..Goals::default() });
    }

    #[test]
    fn night_goes_past_midnight() {
        let l = Look { night: true, bright: 70, ..Look::default() };
        assert_eq!([21, 22, 23, 0, 6, 7, 12].map(|h| l.want(h)), [Some(70), Some(20), Some(20), Some(20), Some(20), Some(70), Some(70)]);
        let late = Look { from: 25, ..l };
        assert_eq!([23, 0, 1, 6, 7].map(|h| late.dark_now(h)), [false, false, true, true, false], "半夜 1 點才開始");
        assert_eq!(Look { night: false, ..l }.want(23), None, "沒打開就不管亮度");
        assert_eq!(Look { bright: 0, ..l }.want(12), None, "還不知道原本多亮");
        assert_eq!((l.theme_now(23), l.theme_now(12)), (Theme::Warm, Theme::Dark));
        assert_eq!([22, 24, 25, 7].map(hour), ["22:00", "00:00", "01:00", "07:00"]);
    }

    #[test]
    fn every_look_comes_back_around() {
        for (id, n) in [("theme", 4), ("big", 2), ("night", 2), ("warm", 2)] {
            let mut l = Look::default();
            assert!((0..n).all(|_| !l.press(id).is_empty()));
            assert_eq!(l, Look::default(), "{id}");
        }
    }

    #[test]
    fn odd_files_are_cleaned_up() {
        assert_eq!(serde_json::from_str::<More>("{}").unwrap(), More::default());
        let m = More {
            learned: ["target", "s1752", "target", "../x", ""].map(str::to_owned).to_vec(),
            goals: Goals { level: 7, fish: 30, ..Goals::default() },
            look: Look { dim: 77, bright: 65, ..Look::default() },
        }
        .normalized();
        assert_eq!(m.learned, ["target", "s1752"]);
        assert_eq!((m.goals.level, m.goals.fish, m.look.dim, m.look.bright), (0, 30, 20, 65));
        assert_eq!(serde_json::from_str::<More>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    }
}
