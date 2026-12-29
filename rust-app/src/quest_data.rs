//! 本機的任務攻略（步驟與注意事項），依任務編號查。
//!
//! 資料在使用者自己的電腦，不在專案裡；由 `tools/quest_guides.py build` 產生。
//! 英文原文在 `en/<編號÷1000>.json`，翻好的句子在 `zh/` 同名檔案，每次都重讀，翻譯一收下就看得到。

use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Default, PartialEq)]
pub struct Guide {
    /// 去哪裡接；只有搜尋來看的任務才用得到
    pub start: Option<Step>,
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
    en: String,
    zh: String,
    zone: String,
    /// 有這個欄位（1）就是任務線的任務
    main: u8,
}

impl Raw {
    fn title(&self) -> &str {
        if self.zh.is_empty() { &self.en } else { &self.zh }
    }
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
    let raw = raw(dir, id)?;
    let file = format!("{}.json", id / 1000);
    let zh: HashMap<String, String> = std::fs::read(dir.join("zh").join(&file)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let g = build(raw, &zh);
    (g.start.is_some() || !g.steps.is_empty() || !g.tips.is_empty()).then_some(g)
}

fn raw(dir: &Path, id: u32) -> Option<Raw> {
    let en: HashMap<String, serde_json::Value> = serde_json::from_slice(&std::fs::read(dir.join("en").join(format!("{}.json", id / 1000))).ok()?).ok()?;
    Raw::deserialize(en.get(&id.to_string())?).ok()
}

/// 任務的名稱與地區
pub fn name_of(dir: &Path, id: u32) -> Option<(String, String)> {
    let r = raw(dir, id)?;
    (!r.title().is_empty()).then(|| (r.title().to_owned(), r.zone))
}

/// 交完這個任務接下來可以做的（編號, 只有哪個陣營能接），最可能的在前面；`tools/quest_guides.py after` 產生
pub fn after(dir: &Path, id: u32) -> Vec<(u32, String)> {
    let all: Option<HashMap<String, Vec<(u32, String)>>> = std::fs::read(dir.join("after.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    all.and_then(|mut a| a.remove(&id.to_string())).unwrap_or_default()
}

/// 全部任務的下一個，見 [`after`]
pub fn after_all(dir: &Path) -> HashMap<u32, Vec<(u32, String)>> {
    std::fs::read(dir.join("after.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// 一個任務的全部資料，給手機打包用
pub struct Whole {
    pub id: u32,
    pub title: String,
    pub en: String,
    pub zone: String,
    pub main: bool,
    pub guide: Guide,
}

/// 全部任務，照編號排；要讀好幾百個檔，只在背景用
pub fn everything(dir: &Path) -> Vec<Whole> {
    let mut all = Vec::new();
    for f in std::fs::read_dir(dir.join("en")).into_iter().flatten().flatten() {
        let file: HashMap<u32, serde_json::Value> = std::fs::read(f.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let zh: HashMap<String, String> = std::fs::read(dir.join("zh").join(f.file_name())).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for (id, v) in file {
            if let Some(r) = Raw::deserialize(v).ok().filter(|r| !r.title().is_empty()) {
                all.push(Whole { id, title: r.title().to_owned(), en: r.en.clone(), zone: r.zone.clone(), main: r.main > 0, guide: build(r, &zh) });
            }
        }
    }
    all.sort_unstable_by_key(|q| q.id);
    all
}

// ---------- 用名稱找任務 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub title: String,
    pub zone: String,
    /// 比對用：去掉標點與空白、英文轉小寫的中文名、英文名
    keys: [String; 2],
    main: bool,
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// 全部任務的名稱，只讀一次；第一次要花一點時間，不要在畫面執行緒呼叫
pub fn index() -> &'static [Entry] {
    INDEX.get_or_init(|| read_index(&dir()))
}

/// 讀好了才有；給畫面執行緒用
pub fn index_if_ready() -> Option<&'static [Entry]> {
    INDEX.get().map(Vec::as_slice)
}

static INDEX: OnceLock<Vec<Entry>> = OnceLock::new();

fn read_index(dir: &Path) -> Vec<Entry> {
    let mut all = Vec::new();
    for f in std::fs::read_dir(dir.join("en")).into_iter().flatten().flatten() {
        let file: HashMap<u32, serde_json::Value> = std::fs::read(f.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for (id, v) in file {
            if let Some(r) = Raw::deserialize(v).ok().filter(|r| !r.title().is_empty()) {
                all.push(Entry { id, title: r.title().to_owned(), keys: [plain(&r.zh), plain(&r.en)], zone: r.zone, main: r.main > 0 });
            }
        }
    }
    all
}

/// 找名稱（中文或英文）或編號；可以再加地區，用空白隔開。回傳總數與最相近的幾個
pub fn find<'a>(all: &'a [Entry], text: &str, max: usize) -> (usize, Vec<&'a Entry>) {
    let words: Vec<String> = text.split_whitespace().map(plain).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return (0, Vec::new());
    }
    let (whole, id) = (words.concat(), words.concat().parse::<u32>().ok());
    // 越小越相近
    let score = |e: &Entry| {
        if id == Some(e.id) {
            return Some(0);
        }
        let of = |k: &String| if *k == whole { 1 } else if k.starts_with(&whole) { 2 } else if k.contains(&whole) { 3 } else { 4 };
        let best = e.keys.iter().map(of).min()?;
        let zone = plain(&e.zone);
        (best < 4 || words.iter().all(|w| zone.contains(w) || e.keys.iter().any(|k| k.contains(w)))).then_some(best)
    };
    let mut hits: Vec<_> = all.iter().filter_map(|e| Some((score(e)?, !e.main, std::cmp::Reverse(e.id), e))).collect();
    hits.sort_unstable_by_key(|h| (h.0, h.1, h.2));
    (hits.len(), hits.into_iter().take(max).map(|h| h.3).collect())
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
    let place_of = |z: &str, at: &str| {
        let at = if at.is_empty() { String::new() } else { format!("座標 {at}") };
        [z.to_owned(), at].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("　")
    };
    let start = raw.s.iter().find(|s| s.k == "A" && !(s.who.is_empty() && s.at.is_empty())).map(|s| {
        let text = if s.who.is_empty() { "接任務的地方".to_owned() } else { format!("接任務：{}", s.who) };
        Step { text, place: place_of(if s.z.is_empty() { &raw.zone } else { &s.z }, &s.at), more: Vec::new() }
    });
    let mut steps = Vec::new();
    // 任務多半已經接了才會來看，去哪裡接另外放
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
        steps.push(Step { text, place: place_of(&s.z, &s.at), more });
    }
    let tips = raw.n.into_iter().map(&mut say).collect();
    Guide { start, steps, tips, english, old: raw.old, source: raw.from }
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
            {"k":"A","who":"索爾","at":"1.5, 2.5","t":["Ignored."]},
            {"k":"C","at":"60.9, 44.7","z":"達拉然","t":["Use the scroll.","NOTE: Slow."]},
            {"k":"C","at":"1.0, 2.0"},
            {"k":"K","name":"Big Boar"},
            {"k":"T","who":"索爾","at":"41.9, 45.1"}],"n":["Bring a friend."],"zh":"地心之戰","zone":"達拉然","main":1},"78714":{"s":[]},"78715":{"s":7}}"#;
        std::fs::write(dir.join("en/78.json"), en).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert!(g.english);
        assert_eq!(g.start, Some(Step { text: "接任務：索爾".into(), place: "達拉然　座標 1.5, 2.5".into(), more: vec![] }), "沒寫地圖就用任務的地區");
        assert_eq!(name_of(&dir, 78713), Some(("地心之戰".into(), "達拉然".into())));
        assert_eq!(name_of(&dir, 78714), None, "沒有名稱的不能看");
        assert_eq!(g.steps[0], Step { text: "Use the scroll.".into(), place: "達拉然　座標 60.9, 44.7".into(), more: vec!["NOTE: Slow.".into()] });
        assert_eq!((g.steps[1].text.as_str(), g.steps[2].text.as_str(), g.steps.len()), ("擊殺：Big Boar", "交任務：索爾", 3));

        std::fs::write(dir.join("zh/78.json"), r#"{"Use the scroll.":"使用卷軸。","NOTE: Slow.":"注意：很慢。"}"#).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert_eq!((g.steps[0].text.as_str(), g.english), ("使用卷軸。", true), "翻一半就混著顯示");
        std::fs::write(dir.join("zh/78.json"), r#"{"Use the scroll.":"使用卷軸。","NOTE: Slow.":"注意：很慢。","Bring a friend.":"找人一起。"}"#).unwrap();
        let g = load(&dir, 78713).unwrap();
        assert_eq!((g.tips[0].as_str(), g.english), ("找人一起。", false));
        assert_eq!(after(&dir, 78713), [], "還沒產生對照檔");
        std::fs::write(dir.join("after.json"), r#"{"78713":[[78714,""],[5,"部落"]]}"#).unwrap();
        assert_eq!((after(&dir, 78713), after(&dir, 5)), (vec![(78714, String::new()), (5, "部落".to_owned())], vec![]));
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

    #[test]
    fn finds_by_name_number_and_zone() {
        let e = |id, zh: &str, en: &str, zone: &str, main| Entry { id, title: zh.into(), zone: zone.into(), keys: [plain(zh), plain(en)], main };
        let all = [
            e(10, "前往‧地心之戰", "To The War", "多恩島", false),
            e(11, "地心之戰", "The War Within", "希利蘇斯", false),
            e(12, "糖果桶", "Candy Bucket", "暴風城", false),
            e(13, "糖果桶", "Candy Bucket", "多恩島", false),
            e(14, "糖果桶大作戰", "Candy War", "多恩島", true),
        ];
        let ids = |t: &str| find(&all, t, 9).1.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids("地心之戰"), [11, 10], "一模一樣的先");
        assert_eq!(ids("前往地心"), [10], "不用打標點");
        assert_eq!(ids("the WAR"), [11, 10]);
        assert_eq!(ids("糖果桶 多恩島"), [14, 13], "任務線的先");
        assert_eq!((ids("12"), ids("  ·"), ids("沒有這個")), (vec![12], vec![], vec![]));
        let (n, two) = find(&all, "糖果", 2);
        assert_eq!((n, two.len()), (3, 2));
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
        let t = std::time::Instant::now();
        let all = index();
        println!("{} 個名稱，{:?}", all.len(), t.elapsed());
        for w in ["地心之戰", "糖果桶", "war within", "78713", "霍格", "之"] {
            let t = std::time::Instant::now();
            let (n, l) = find(all, w, 4);
            println!("{w}：{n} 個 {:?} {:?}", t.elapsed(), l.iter().map(|e| (e.id, &e.title, &e.zone)).collect::<Vec<_>>());
            assert!(n > 0);
        }
        assert!(n > 3000 && all.len() > 30_000);
    }
}
