//! 生活技能的入門介紹；文字在 `shared/trade_intro.json`，手機 App 讀的是同一份。

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

/// 一行標題、一行說明
pub type Tip = (String, String);

#[derive(Debug, Deserialize)]
pub struct Intro {
    /// 新手先看
    pub start: Vec<Tip>,
    skills: Vec<About>,
    how: HashMap<u32, Vec<Tip>>,
}

#[derive(Debug, Deserialize)]
struct About {
    id: u32,
    what: String,
    mats: String,
    pair: String,
}

pub fn intro() -> &'static Intro {
    static ALL: OnceLock<Intro> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../../shared/trade_intro.json")).expect("shared/trade_intro.json"))
}

impl Intro {
    /// 這個專業做什麼、材料哪裡來、適合配什麼
    pub fn about(&self, skill: u32) -> Vec<Tip> {
        let Some(a) = self.skills.iter().find(|a| a.id == skill) else { return Vec::new() };
        [("做什麼用", &a.what), ("材料哪裡來", &a.mats), ("適合一起學", &a.pair)].map(|(t, s)| (t.to_owned(), s.clone())).into()
    }

    /// 採集類怎麼練；`place` 是資料片的地方
    pub fn how(&self, skill: u32, place: &str) -> Vec<Tip> {
        self.how.get(&skill).into_iter().flatten().map(|(a, b)| (a.replace("{}", place), b.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_skill_has_a_short_intro() {
        let i = intro();
        assert_eq!((i.skills.len(), i.start.len(), i.how.len()), (13, 5, 4));
        for (a, b) in i.skills.iter().flat_map(|s| i.about(s.id)).chain(i.start.clone()).chain(i.how.values().flatten().cloned()) {
            assert!((1..=16).contains(&a.chars().count()) && (4..=26).contains(&b.chars().count()), "{a} {b}");
        }
        for s in &crate::trades::Trades::sample().skills {
            assert_eq!(i.about(s.id).len(), 3, "{}", s.name);
        }
        assert_eq!(i.how(182, "艾澤拉斯")[0].0, "到「艾澤拉斯」的地圖採草");
        assert!(i.how(197, "艾澤拉斯").is_empty() && i.about(1).is_empty());
    }
}
