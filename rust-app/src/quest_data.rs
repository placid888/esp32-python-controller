//! 本機的任務攻略（步驟與注意事項），依任務編號查。
//!
//! 資料在使用者自己的電腦，不在專案裡；由 `tools/quest_guides.py build` 產生。
//! 英文原文在 `en/<編號÷1000>.json`，翻好的句子在 `zh/` 同名檔案，每次都重讀，翻譯一收下就看得到。

use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq)]
pub struct Guide {
    pub steps: Vec<Step>,
    pub tips: Vec<String>,
    /// 還有句子沒翻成中文
    pub english: bool,
    /// 只找得到舊版本遊戲的攻略
    pub old: bool,
    pub source: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub text: String,
    /// 例如「銀月城　座標 45.6, 67.6」
    pub place: String,
    pub more: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    s: Vec<RawStep>,
    n: Vec<String>,
    from: String,
    old: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawStep {
    k: String,
    who: String,
    name: String,
    at: String,
    z: String,
    t: Vec<String>,
}

pub fn dir() -> PathBuf {
    std::env::var_os("WOW_QUEST_GUIDES").map_or_else(|| PathBuf::from(r"D:\WoW-Quest-Guides"), PathBuf::from).join("s31")
}

pub fn ready() -> bool {
    dir().join("en").is_dir()
}

/// 沒有資料、檔案壞了都當作沒有攻略，照樣顯示遊戲給的內容
pub fn load(dir: &Path, id: u32) -> Option<Guide> {
    let file = format!("{}.json", id / 1000);
    let en: HashMap<String, serde_json::Value> = serde_json::from_slice(&std::fs::read(dir.join("en").join(&file)).ok()?).ok()?;
    let raw = Raw::deserialize(en.get(&id.to_string())?).ok()?;
    let zh: HashMap<String, String> = std::fs::read(dir.join("zh").join(&file)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let g = build(raw, &zh);
    (!g.steps.is_empty() || !g.tips.is_empty()).then_some(g)
}

fn build(raw: Raw, zh: &HashMap<String, String>) -> Guide {
    let mut english = false;
    let mut say = |s: String| match zh.get(&s) {
        Some(z) => z.clone(),
        None => {
            english = true;
            s
        }
    };
    let mut steps = Vec::new();
    // 任務已經接了才會來看，不用再講去哪裡接
    for s in raw.s.into_iter().filter(|s| s.k != "A") {
        let mut more: Vec<String> = s.t.into_iter().map(&mut say).collect();
        let named = |verb: &str| if s.name.is_empty() { verb.to_owned() } else { format!("{verb}：{}", s.name) };
        let text = match s.k.as_str() {
            "T" if s.who.is_empty() => "交任務".to_owned(),
            "T" => format!("交任務：{}", s.who),
            "K" => named("擊殺"),
            "l" => named("拾取"),
            "R" => named("前往"),
            "F" => named("飛往"),
            "P" => named("走傳送門"),
            "b" => named("搭船或飛艇"),
            "B" => named("購買"),
            _ if more.is_empty() => continue,
            _ => more.remove(0),
        };
        let at = if s.at.is_empty() { String::new() } else { format!("座標 {}", s.at) };
        let place = [s.z, at].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("　");
        steps.push(Step { text, place, more });
    }
    let tips = raw.n.into_iter().map(&mut say).collect();
    Guide { steps, tips, english, old: raw.old, source: raw.from }
}

/// 記下使用者看過、還有英文的任務，翻譯時優先處理
pub fn want(dir: &Path, id: u32) {
    let path = dir.join("wanted.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if !old.lines().any(|l| l.trim() == id.to_string()) {
        let _ = std::fs::write(path, format!("{old}{id}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steps_and_prefers_chinese() {
        let dir = std::env::temp_dir().join(format!("quest-data-{}", std::process::id()));
        for d in ["en", "zh"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let en = r#"{"78713":{"en":"The War Within","from":"WoW-Pro","s":[
            {"k":"A","who":"索爾","t":["Ignored."]},
            {"k":"C","at":"60.9, 44.7","z":"達拉然","t":["Use the scroll.","NOTE: Slow."]},
            {"k":"C","at":"1.0, 2.0"},
            {"k":"K","name":"Big Boar"},
            {"k":"T","who":"索爾","at":"41.9, 45.1"}],"n":["Bring a friend."]},"78714":{"s":[]},"78715":{"s":7}}"#;
        std::fs::write(dir.join("en/78.json"), en).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert!(g.english);
        assert_eq!(g.steps[0], Step { text: "Use the scroll.".into(), place: "達拉然　座標 60.9, 44.7".into(), more: vec!["NOTE: Slow.".into()] });
        assert_eq!((g.steps[1].text.as_str(), g.steps[2].text.as_str(), g.steps.len()), ("擊殺：Big Boar", "交任務：索爾", 3));

        std::fs::write(dir.join("zh/78.json"), r#"{"Use the scroll.":"使用卷軸。","NOTE: Slow.":"注意：很慢。"}"#).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert_eq!((g.steps[0].text.as_str(), g.english), ("使用卷軸。", true), "翻一半就混著顯示");
        std::fs::write(dir.join("zh/78.json"), r#"{"Use the scroll.":"使用卷軸。","NOTE: Slow.":"注意：很慢。","Bring a friend.":"找人一起。"}"#).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert_eq!((g.tips[0].as_str(), g.english), ("找人一起。", false));
        // 沒有內容、格式不對、沒有這個任務、沒有這個檔
        for id in [78714, 78715, 78716, 5] {
            assert_eq!(load(&dir, id), None);
        }
        for id in [5, 6, 5] {
            want(&dir, id);
        }
        assert_eq!(std::fs::read_to_string(dir.join("wanted.txt")).unwrap(), "5\n6\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 真的資料：每個檔都要讀得進來
    #[test]
    #[ignore = "需要本機的攻略資料"]
    fn quest_data_all() {
        let (mut n, mut slow) = (0, std::time::Duration::ZERO);
        for id in 1..99_999 {
            if id % 7 == 0 {
                let t = std::time::Instant::now();
                n += load(&dir(), id).is_some() as u32;
                slow = slow.max(t.elapsed());
            }
        }
        println!("{n} 個有攻略，最慢 {slow:?}");
        assert!(n > 3000);
    }
}
