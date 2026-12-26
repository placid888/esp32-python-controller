//! 快捷列上每一格技能的說明：名稱、消耗、冷卻、射程、作用。
//!
//! 由插件 `ESP32AssistBlocks_SkillInfo.lua` 借任務攻略的色塊送來（種類 8），一次一格，不在戰鬥中時慢慢送。
//! 文字是遊戲自己的說明，只存在這台電腦的 `python/skill_info.json`。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 1..10 是第一排的 1～0，11..20 是第二排的 S1～S0
pub const SLOTS: u8 = 20;
/// 最多記幾個角色
const KEEP: usize = 30;
const SAVE_EVERY: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub id: u32,
    pub name: String,
    pub cast_ms: u32,
    pub cooldown_ms: u32,
    /// 例如「35 能量」；不用消耗就是空的
    pub cost: String,
    /// 碼；0＝遊戲沒給
    pub range: u32,
    pub text: String,
}

fn secs(ms: u32) -> String {
    match ms {
        m if m >= 60_000 && m % 60_000 == 0 => format!("{} 分鐘", m / 60_000),
        m if m >= 120_000 => format!("{} 分 {} 秒", m / 60_000, m / 1000 % 60),
        m if m % 1000 == 0 => format!("{} 秒", m / 1000),
        m => format!("{:.1} 秒", f64::from(m) / 1000.0),
    }
}

/// 第幾格 → 要按的鍵
pub fn key_of(slot: u8) -> String {
    match slot {
        10 => "0".to_owned(),
        20 => "Shift+0".to_owned(),
        11..=19 => format!("Shift+{}", slot - 10),
        n => n.to_string(),
    }
}

/// 第幾格 → 設定檔裡的名稱（Skill_3、Skill_S1）
pub(crate) fn node_of(slot: u8) -> String {
    format!("Skill_{}", key_of(slot).replace("Shift+", "S"))
}

impl Skill {
    pub fn cooldown(&self) -> Option<String> {
        (self.cooldown_ms > 0).then(|| format!("冷卻 {}", secs(self.cooldown_ms)))
    }

    /// 例如「3 鍵　消耗 35 能量　冷卻 8 秒　馬上放出來」
    pub fn line(&self, slot: u8) -> String {
        let mut out = vec![format!("{} 鍵", key_of(slot))];
        if !self.cost.is_empty() {
            out.push(format!("消耗 {}", self.cost));
        }
        out.extend(self.cooldown());
        out.push(if self.cast_ms > 0 { format!("要念 {}", secs(self.cast_ms)) } else { "馬上放出來".to_owned() });
        if self.range > 0 {
            out.push(format!("射程 {} 碼", self.range));
        }
        out.join("　")
    }
}

type Slots = BTreeMap<u8, Skill>;

#[derive(Default)]
struct Inner {
    path: Option<PathBuf>,
    /// 角色 → 每一格
    all: BTreeMap<String, Slots>,
    /// 最後送來的角色
    who: String,
    version: u64,
    dirty: bool,
    saved: Option<Instant>,
}

/// （角色, 第幾格, 技能）；那一格是空的就是 None。不是這種訊息回 None
fn parse(raw: &str) -> Option<(String, u8, Option<Skill>)> {
    let f: Vec<&str> = raw.strip_prefix("0\u{1f}8\u{1f}")?.split('\u{1f}').collect();
    if f.len() < 9 || f[0].is_empty() {
        return None;
    }
    let slot = f[1].parse().ok().filter(|s| (1..=SLOTS).contains(s))?;
    let id = f[2].parse().unwrap_or(0);
    let n = |i: usize| f[i].parse().unwrap_or(0);
    let skill = (id > 0 && !f[3].is_empty()).then(|| Skill { id, name: f[3].to_owned(), cast_ms: n(4), cooldown_ms: n(5), cost: f[6].to_owned(), range: n(7), text: f[8].trim().to_owned() });
    Some((f[0].to_owned(), slot, skill))
}

impl Inner {
    fn take(&mut self, who: String, slot: u8, skill: Option<Skill>) {
        let s = self.all.entry(who.clone()).or_default();
        let old = s.get(&slot).cloned();
        if old != skill || self.who != who {
            match skill {
                Some(k) => s.insert(slot, k),
                None => s.remove(&slot),
            };
            self.version += 1;
            self.dirty = true;
        }
        self.who = who;
        while self.all.len() > KEEP {
            let Some(k) = self.all.keys().find(|k| **k != self.who).cloned() else { break };
            self.all.remove(&k);
        }
    }

    fn save(&mut self, now: Instant) {
        if !self.dirty || self.saved.is_some_and(|t| now.duration_since(t) < SAVE_EVERY) {
            return;
        }
        (self.saved, self.dirty) = (Some(now), false);
        if let (Some(p), Ok(t)) = (&self.path, serde_json::to_string(&(&self.who, &self.all))) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }
}

/// 收色塊的執行緒與畫面迴圈共用
#[derive(Clone, Default)]
pub struct SkillBook(Arc<Mutex<Inner>>);

impl SkillBook {
    /// 讀回上次的；沒叫這個就只記在記憶體裡（測試與截圖用）
    pub fn load(&self) {
        let Some(path) = crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("skill_info.json")) else { return };
        let old: Option<(String, BTreeMap<String, Slots>)> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
        if let Ok(mut i) = self.0.lock() {
            i.path = Some(path);
            if let Some((who, all)) = old {
                (i.who, i.all) = (who, all);
                i.version += 1;
            }
        }
    }

    /// 收到一筆色塊；是技能說明就收下並回傳 true
    pub fn feed(&self, raw: &str) -> bool {
        if let (Some((who, slot, skill)), Ok(mut i)) = (parse(raw), self.0.lock()) {
            i.take(who, slot, skill);
        }
        // 每一筆色塊都會來這裡，剛好用來把還沒存的存起來
        if let Ok(mut i) = self.0.lock() {
            i.save(Instant::now());
        }
        raw.starts_with("0\u{1f}8\u{1f}")
    }

    /// 內容換過就不一樣
    pub fn version(&self) -> u64 {
        self.0.lock().map_or(0, |i| i.version)
    }

    /// 這個角色的每一格
    pub fn of(&self, who: &str) -> Slots {
        self.0.lock().ok().and_then(|i| i.all.get(who).cloned()).unwrap_or_default()
    }

    /// 最後送來說明的角色
    pub fn who(&self) -> String {
        self.0.lock().map(|i| i.who.clone()).unwrap_or_default()
    }

    /// 設定檔的格子名稱 → 技能名稱
    pub fn names(&self, who: &str) -> BTreeMap<String, String> {
        self.of(who).into_iter().map(|(n, s)| (node_of(n), s.name)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(f: [&str; 9]) -> String {
        format!("0\u{1f}8\u{1f}{}", f.join("\u{1f}"))
    }

    const STAB: [&str; 9] = ["測試角色", "3", "101", "測試一擊", "0", "8000", "35 能量", "5", "對目標造成傷害。\n要站在背後。"];

    #[test]
    fn keeps_each_slot_and_drops_empty_ones() {
        let b = SkillBook::default();
        assert!(b.feed(&raw(STAB)));
        assert!(b.feed(&raw(["測試角色", "11", "102", "測試法術", "1500", "0", "", "40", "放火。"])));
        let s = b.of("測試角色");
        assert_eq!(s[&3].line(3), "3 鍵　消耗 35 能量　冷卻 8 秒　馬上放出來　射程 5 碼");
        assert_eq!(s[&11].line(11), "Shift+1 鍵　要念 1.5 秒　射程 40 碼");
        assert!(s[&3].text.contains('\n'));
        assert_eq!(b.names("測試角色").get("Skill_S1").map(String::as_str), Some("測試法術"));
        let v = b.version();
        b.feed(&raw(STAB));
        assert_eq!(b.version(), v, "一樣的不算有變");
        assert!(b.feed(&raw(["測試角色", "3", "0", "", "", "", "", "", ""])));
        assert_eq!((b.of("測試角色").len(), b.who().as_str()), (1, "測試角色"));
        assert!(b.of("別人").is_empty());
    }

    #[test]
    fn ignores_what_is_not_for_it() {
        let b = SkillBook::default();
        assert!(!b.feed("123\u{1f}1\u{1f}任務"));
        assert!(!b.feed("0\u{1f}6\u{1f}測試"));
        // 壞掉的也算是給它的，但不收
        assert!(b.feed("0\u{1f}8\u{1f}測試") && b.feed(&raw(["測試角色", "21", "1", "甲", "", "", "", "", ""])));
        assert_eq!(b.version(), 0);
    }

    #[test]
    fn times_are_readable() {
        assert_eq!([secs(500), secs(8000), secs(120_000), secs(150_000), secs(90_000)], ["0.5 秒", "8 秒", "2 分鐘", "2 分 30 秒", "90 秒"]);
        assert_eq!([key_of(1), key_of(10), key_of(12), key_of(20)], ["1", "0", "Shift+2", "Shift+0"]);
        assert_eq!([node_of(10), node_of(20)], ["Skill_0", "Skill_S0"]);
    }

    #[test]
    fn forgets_old_characters() {
        let b = SkillBook::default();
        for i in 0..40 {
            let who = format!("角色{i:02}");
            b.feed(&raw([&who, "1", "1", "甲", "", "", "", "", ""]));
        }
        assert_eq!(b.0.lock().unwrap().all.len(), KEEP);
        assert_eq!(b.of("角色39").len(), 1);
    }
}
