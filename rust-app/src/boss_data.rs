//! 本機的副本首領攻略，以及「現在在哪個副本、正在打哪一隻」。
//!
//! 資料在使用者自己的電腦，不在專案裡；由 `tools/boss_guides.py` 產生。
//! 插件（`ESP32AssistBlocks_Boss.lua`）進出副本、開打與結束時各送一筆，借用任務攻略的色塊。

use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// 離開副本這麼久再進去，就當作重新開始
const NEW_RUN: Duration = Duration::from_secs(30 * 60);

#[derive(Deserialize, Default, Debug)]
pub struct Index {
    /// 資料片：名稱、有哪些副本
    pub tiers: Vec<(String, Vec<u32>)>,
    inst: HashMap<u32, Instance>,
    /// 遊戲的戰鬥編號 → 哪幾隻首領；有些戰鬥分成好幾隻寫
    enc: HashMap<u32, Vec<u32>>,
}

#[derive(Deserialize, Debug)]
pub struct Instance {
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "t")]
    pub kind: String,
    /// 0＝野外，不自動顯示
    map: u32,
    #[serde(rename = "b")]
    pub bosses: Vec<(u32, String)>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct Boss {
    pub id: u32,
    #[serde(rename = "n")]
    pub name: String,
    /// 一句話重點
    pub tip: String,
    /// 整場怎麼打
    #[serde(rename = "o")]
    pub overview: String,
    pub tank: Vec<String>,
    pub heal: Vec<String>,
    pub dps: Vec<String>,
    pub all: Vec<String>,
    /// 名稱、標籤、說明
    pub skills: Vec<(String, Vec<String>, String)>,
    /// 沒有人寫的重點，只是照技能標籤列出來
    pub auto: bool,
    pub from: Vec<String>,
}

/// 清單頁：一個副本；同一張地圖分成好幾區的合在一起
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub bosses: Vec<(u32, String)>,
}

fn dir() -> PathBuf {
    crate::quest_data::dir().join("boss")
}

fn read<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// 沒有資料就是空的
pub fn index() -> &'static Index {
    static EMPTY: OnceLock<Index> = OnceLock::new();
    static INDEX: OnceLock<Index> = OnceLock::new();
    if let Some(i) = INDEX.get() {
        return i;
    }
    match read(&dir().join("index.json")) {
        Some(i) => INDEX.get_or_init(|| i),
        None => EMPTY.get_or_init(Index::default),
    }
}

impl Index {
    pub fn get(&self, inst: u32) -> Option<&Instance> {
        self.inst.get(&inst)
    }

    pub fn place(&self, inst: u32) -> Option<Place> {
        self.get(inst).map(|i| Place { name: i.name.clone(), bosses: i.bosses.clone() })
    }

    fn at(&self, map: u32) -> Option<Place> {
        let mut all: Vec<_> = self.inst.iter().filter(|i| map != 0 && i.1.map == map).collect();
        all.sort_by_key(|i| *i.0);
        let first = all.first()?.1;
        // 「厄運之槌 - 中心花園」等三區 → 「厄運之槌」
        let name = if all.len() > 1 { first.name.split(" - ").next().unwrap_or_default().to_owned() } else { first.name.clone() };
        Some(Place { name, bosses: all.iter().flat_map(|i| i.1.bosses.iter().cloned()).collect() })
    }

    fn load(&self, dir: &Path, boss: u32) -> Option<(Boss, &Instance)> {
        let (id, inst) = self.inst.iter().find(|i| i.1.bosses.iter().any(|b| b.0 == boss))?;
        let all: Vec<Boss> = read(&dir.join(format!("{id}.json")))?;
        Some((all.into_iter().find(|b| b.id == boss)?, inst))
    }
}

/// 這隻首領的攻略和它在哪個副本
pub fn load(boss: u32) -> Option<(Boss, &'static Instance)> {
    index().load(&dir(), boss)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Tank,
    Heal,
    Dps,
}

/// 插件送來的一筆；遊戲沒給的是 None
#[derive(Debug, PartialEq)]
pub struct Event {
    what: String,
    map: Option<u32>,
    difficulty: Option<u32>,
    enc: Option<u32>,
    role: Option<Role>,
}

impl Event {
    /// 0、7、什麼事、地圖、難度、戰鬥編號、職責；不是副本的就回 None
    pub fn parse(raw: &str) -> Option<Self> {
        let f: Vec<&str> = raw.strip_prefix("0\u{1f}7\u{1f}")?.split('\u{1f}').collect();
        let n = |i: usize| f.get(i).and_then(|v| v.parse().ok());
        Some(Self {
            what: f[0].to_owned(),
            map: n(1),
            difficulty: n(2),
            enc: n(3),
            role: match f.get(4) {
                Some(&"TANK") => Some(Role::Tank),
                Some(&"HEALER") => Some(Role::Heal),
                Some(&"DAMAGER") => Some(Role::Dps),
                _ => None,
            },
        })
    }
}

/// 收到之後 S31 該做什麼
#[derive(Debug, PartialEq)]
pub enum Do {
    Nothing,
    List,
    /// 開打了，但對不出是哪一隻：沒在看別的首領才顯示清單
    Pick,
    Boss(u32),
    /// 打贏了這幾隻
    Won(Vec<u32>),
    Leave,
}

/// 目前這一趟
#[derive(Default)]
pub struct Run {
    /// 在裡面才有
    pub place: Option<Place>,
    pub killed: HashSet<u32>,
    pub role: Option<Role>,
    difficulty: Option<u32>,
    map: u32,
    left: Option<Instant>,
    /// 上次滅團的那一隻，跑回來直接看它
    again: Option<u32>,
}

impl Run {
    pub fn step(&mut self, e: &Event, index: &Index, now: Instant) -> Do {
        self.role = e.role.or(self.role);
        if e.what == "out" {
            self.left = Some(now);
            return if self.place.take().is_some() { Do::Leave } else { Do::Nothing };
        }
        if let Some(map) = e.map {
            let finished = self.place_done(index);
            if map != self.map || (self.place.is_none() && (finished || self.left.is_some_and(|t| now.duration_since(t) > NEW_RUN))) {
                self.killed.clear();
                self.again = None;
            }
            self.map = map;
            self.place = index.at(map);
        }
        self.difficulty = e.difficulty.or(self.difficulty);
        let Some(place) = &self.place else { return Do::Nothing };
        let mut who: Vec<u32> = e.enc.and_then(|n| index.enc.get(&n)).cloned().unwrap_or_default();
        who.retain(|id| place.bosses.iter().any(|b| b.0 == *id));
        match e.what.as_str() {
            "in" => self.again.map_or(Do::List, Do::Boss),
            "pull" => {
                self.killed.retain(|k| !who.contains(k));
                // 一場打好幾隻的沒辦法只挑一隻，讓人從清單點
                match who[..] {
                    [one] => Do::Boss(one),
                    _ => Do::Pick,
                }
            }
            "wipe" => {
                self.again = if let [one] = who[..] { Some(one) } else { None };
                Do::Nothing
            }
            "win" => {
                self.again = None;
                self.killed.extend(&who);
                Do::Won(who)
            }
            _ => Do::Nothing,
        }
    }

    /// 最後一隻已經打過：再進去就是新的一趟
    fn place_done(&self, index: &Index) -> bool {
        index.at(self.map).and_then(|p| p.bosses.iter().rfind(|b| !b.1.ends_with("（舊版）")).map(|b| self.killed.contains(&b.0))).unwrap_or(false)
    }

    /// 這隻在目前的副本裡時，現在的難度：0 一般、1 英雄、2 傳奇
    pub fn level(&self, boss: u32) -> Option<u8> {
        self.place.as_ref().filter(|p| p.bosses.iter().any(|b| b.0 == boss))?;
        match self.difficulty? {
            1 | 3 | 4 | 7 | 9 | 14 | 17 => Some(0),
            2 | 5 | 6 | 15 => Some(1),
            8 | 16 | 23 => Some(2),
            _ => None,
        }
    }
}

/// 技能要先看哪些：階段、致命、要打斷的、重要的、自己職責的，其他照原本順序。
/// 現在這個難度不會出現的不列；不知道難度就放最後
pub fn skills(b: &Boss, role: Option<Role>, level: Option<u8>) -> Vec<&(String, Vec<String>, String)> {
    let mine = match role {
        Some(Role::Tank) => "坦克",
        Some(Role::Heal) => "治療",
        Some(Role::Dps) => "輸出",
        None => "",
    };
    let rank = |s: &(String, Vec<String>, String)| {
        let has = |t: &str| s.1.iter().any(|x| x == t);
        let need = if has("英雄") { 1 } else if has("傳奇") { 2 } else { 0 };
        let order = ["致命", "可中斷", "重要", mine].iter().position(|t| has(t)).map_or(5, |i| i + 1);
        let order = if s.0.starts_with("階段") || s.0.starts_with("第") && s.0.contains("階段") { 0 } else { order };
        (need, order)
    };
    let mut v: Vec<_> = b.skills.iter().filter(|s| level.is_none_or(|l| rank(s).0 <= l)).collect();
    v.sort_by_key(|s| {
        let (need, order) = rank(s);
        (if level.is_none() { need } else { 0 }, order)
    });
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> Index {
        serde_json::from_str(
            r#"{"tiers":[["測試資料片",[1,2,3]]],
            "inst":{"1":{"n":"測試地城","t":"5人地城","map":50,"b":[[10,"甲王"],[11,"乙王"],[12,"丙王"],[13,"丁王（舊版）"]]},
                    "2":{"n":"大城 - 東區","t":"5人地城","map":60,"b":[[20,"丁王"]]},
                    "3":{"n":"大城 - 西區","t":"5人地城","map":60,"b":[[30,"戊王"]]},
                    "4":{"n":"野外","t":"團隊副本","map":0,"b":[[40,"己王"]]}},
            "enc":{"500":[10],"501":[11],"502":[12],"700":[10,11],"600":[30]}}"#,
        )
        .unwrap()
    }

    fn ev(s: &str) -> Event {
        Event::parse(&format!("0\u{1f}7\u{1f}{}", s.replace(',', "\u{1f}"))).unwrap()
    }

    #[test]
    fn follows_a_run() {
        let (i, t) = (sample(), Instant::now());
        let mut r = Run::default();
        let mut go = |s: &str, min: u64| r.step(&ev(s), &i, t + Duration::from_secs(min * 60));
        assert_eq!(go("in,50,1,,TANK", 0), Do::List);
        assert_eq!(go("pull,50,1,500,TANK", 1), Do::Boss(10));
        assert_eq!(go("wipe,50,1,500,TANK", 2), Do::Nothing);
        assert_eq!(go("out,,,,TANK", 3), Do::Leave);
        assert_eq!(go("out,,,,TANK", 3), Do::Nothing);
        assert_eq!(go("in,50,1,,TANK", 4), Do::Boss(10), "滅團跑回來，再看同一隻");
        assert_eq!(go("win,50,1,500,TANK", 5), Do::Won(vec![10]));
        assert_eq!(go("here,50,1,,TANK", 6), Do::Nothing, "定時重送的不打擾");
        assert_eq!(go("pull,50,1,700,TANK", 7), Do::Pick, "共用編號：讓人自己挑");
        assert_eq!(go("pull,50,1,,TANK", 8), Do::Pick, "遊戲沒給編號");
        assert_eq!(go("pull,50,1,600,TANK", 8), Do::Pick, "別的副本的編號");
        r.killed.insert(11);
        assert_eq!((r.role, r.level(10), r.level(30)), (Some(Role::Tank), Some(0), None));
        // 短時間進出還是同一趟
        r.step(&ev("out"), &i, t);
        r.step(&ev("in,50,2,,"), &i, t + Duration::from_secs(60));
        assert!(r.killed.contains(&11) && r.level(10) == Some(1) && r.role == Some(Role::Tank));
        // 打完最後一隻再進去是新的一趟；隔很久也是
        r.step(&ev("win,50,2,502,"), &i, t);
        r.step(&ev("out"), &i, t);
        r.step(&ev("in,50,2,,"), &i, t + Duration::from_secs(60));
        assert!(r.killed.is_empty());
        r.killed.insert(10);
        r.step(&ev("out"), &i, t);
        r.step(&ev("in,50,2,,"), &i, t + NEW_RUN + Duration::from_secs(1));
        assert!(r.killed.is_empty());
    }

    #[test]
    fn unknown_places_stay_quiet_and_wings_join() {
        let i = sample();
        let mut r = Run::default();
        for s in ["in,999,1,,", "pull,999,1,500,", "in,0,1,,", "in,,,,", "win,,,500,"] {
            assert_eq!(r.step(&ev(s), &i, Instant::now()), Do::Nothing, "{s}");
        }
        assert_eq!(r.step(&ev("in,60,1,,"), &i, Instant::now()), Do::List);
        assert_eq!(r.place, Some(Place { name: "大城".into(), bosses: vec![(20, "丁王".into()), (30, "戊王".into())] }));
        assert_eq!(r.step(&ev("pull,60,1,600,"), &i, Instant::now()), Do::Boss(30));
        assert!(Event::parse("0\u{1f}6\u{1f}測試").is_none() && Event::parse("123\u{1f}7\u{1f}任務").is_none());
    }

    #[test]
    fn important_skills_come_first() {
        let s = |n: &str, t: &[&str]| (n.to_owned(), t.iter().map(|t| t.to_string()).collect(), "說明".to_owned());
        let b = Boss { skills: vec![s("普通", &[]), s("傳奇的", &["傳奇", "致命"]), s("坦克的", &["坦克"]), s("斷", &["可中斷"]), s("階段二", &[]), s("死", &["致命", "可中斷"])], ..Default::default() };
        let names = |r, l| skills(&b, r, l).iter().map(|s| s.0.as_str()).collect::<Vec<_>>();
        assert_eq!(names(Some(Role::Tank), None), ["階段二", "死", "斷", "坦克的", "普通", "傳奇的"]);
        assert_eq!(names(None, Some(0)), ["階段二", "死", "斷", "普通", "坦克的"], "一般難度不會有傳奇的");
        assert_eq!(names(None, Some(2))[1], "傳奇的");
    }

    #[test]
    fn reads_the_files() {
        let d = std::env::temp_dir().join(format!("boss-data-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("1.json"), r#"[{"id":10,"n":"甲王","tip":"別站火","dps":["打小怪"],"skills":[["火",["致命"],"會痛"]],"from":["測試"]}]"#).unwrap();
        let i = sample();
        let (b, inst) = i.load(&d, 10).unwrap();
        assert_eq!((b.tip.as_str(), b.skills[0].2.as_str(), inst.name.as_str()), ("別站火", "會痛", "測試地城"));
        assert!(i.load(&d, 11).is_none() && i.load(&d, 30).is_none() && i.load(&d, 77).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
