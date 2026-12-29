//! 全部任務攻略打包給手機存起來，電腦沒開也能看。
//!
//! 內容和線上看的一樣（同一個排版函式），照編號每一千個一包，壓縮過；
//! 名稱另外一包給搜尋用。目錄（`quests`）寫每一包的版本，手機只補有變的。
//! 資料只從這台電腦送到配對過的手機，不會放進專案或 App。

use crate::lcd_sync::base64_encode;
use crate::profile_admin::sha256_hex;
use crate::{lessons, quest_data, quest_routes};
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// 一段的大小；要是 3 的倍數，各段的 base64 接起來才等於整份的。
/// 整包不超過 1280 位元組，路上就不用拆開，比較不會掉
const PIECE: usize = 825;
/// 手機一次最多要幾段
const MOST: usize = 24;
/// 多久看一次攻略資料有沒有改
const LOOK: Duration = Duration::from_secs(300);
pub const LIST: &str = "quests";
const NAMES: &str = "qindex";
/// 升級路線、各等級技能教學
const ROUTES: &str = "qroute";
const SKILLS: &str = "qskill";

struct Pack {
    hash: String,
    gz: Vec<u8>,
}

impl Pack {
    fn new(v: &Value) -> Option<Self> {
        let mut e = GzEncoder::new(Vec::new(), Compression::best());
        e.write_all(v.to_string().as_bytes()).ok()?;
        let gz = e.finish().ok()?;
        Some(Self { hash: sha256_hex(base64_encode(&gz).as_bytes())[..16].to_owned(), gz })
    }

    fn count(&self) -> usize {
        self.gz.len().div_ceil(PIECE)
    }
}

type Packs = BTreeMap<String, Pack>;

#[derive(Default)]
struct Inner {
    packs: Packs,
    /// 哪個時候的資料做的
    made: Option<SystemTime>,
    looked: Option<Instant>,
    busy: bool,
}

#[derive(Clone)]
pub struct QuestBook {
    dir: PathBuf,
    /// 天賦資料在哪；技能教學的提醒從那裡來
    talents: Option<PathBuf>,
    inner: Arc<Mutex<Inner>>,
}

impl QuestBook {
    pub fn new(dir: PathBuf) -> Self {
        let talents = crate::config::rust_ui_prefs_path().and_then(|p| p.parent().map(Path::to_owned));
        Self { dir, talents, inner: Default::default() }
    }

    /// 目錄的版本、幾段、全部幾個位元組；還沒做好就在背景做
    pub fn head(&self) -> Option<(String, usize, usize)> {
        self.look();
        let i = self.inner.lock().ok()?;
        let l = i.packs.get(LIST)?;
        Some((l.hash.clone(), l.count(), i.packs.values().map(|p| p.gz.len()).sum()))
    }

    pub fn pieces(&self, name: &str, hash: &str, from: usize, n: usize) -> Option<Vec<(usize, String)>> {
        let i = self.inner.lock().ok()?;
        let p = i.packs.get(name).filter(|p| p.hash == hash)?;
        Some(p.gz.chunks(PIECE).enumerate().skip(from).take(n.min(MOST)).map(|(k, b)| (k, base64_encode(b))).collect())
    }

    fn look(&self) {
        let Ok(mut i) = self.inner.lock() else { return };
        if i.busy || i.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        (i.busy, i.looked) = (true, Some(Instant::now()));
        let made = i.made;
        let me = self.clone();
        let run = move || {
            let now = changed(&me.dir);
            let packs = (now != made).then(|| build(&me.dir, me.talents.as_deref()));
            if let Ok(mut i) = me.inner.lock() {
                if let Some(p) = packs {
                    (i.packs, i.made) = (p, now);
                }
                i.busy = false;
            }
        };
        if std::thread::Builder::new().name("quest-book".to_owned()).spawn(run).is_err() {
            i.busy = false;
        }
    }

    /// 等背景做完；測試與截圖用
    pub fn wait(&self) {
        self.look();
        while self.inner.lock().is_ok_and(|i| i.busy) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 資料夾裡最後改的時間；沒有資料是 None
fn changed(dir: &Path) -> Option<SystemTime> {
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let files = |d: &str| std::fs::read_dir(dir.join(d)).into_iter().flatten().flatten().filter_map(|f| time(&f.path()));
    files("en").chain(files("zh")).chain(["after.json", quest_routes::FILE].iter().filter_map(|f| time(&dir.join(f)))).max()
}

fn build(dir: &Path, talents: Option<&Path>) -> Packs {
    let all = quest_data::everything(dir);
    if all.is_empty() {
        return Packs::new();
    }
    let after = quest_data::after_all(dir);
    let raw = std::fs::read_to_string(dir.join(quest_routes::FILE)).ok();
    let routes = raw.as_deref().and_then(quest_routes::Routes::parse).unwrap_or_default();
    let at: HashMap<u32, usize> = all.iter().enumerate().map(|(i, q)| (q.id, i)).collect();
    let mut group: BTreeMap<u32, serde_json::Map<String, Value>> = BTreeMap::new();
    for q in &all {
        let blocks = crate::quest_guide::saved_page(q, routes.verdict(q.id, None));
        let next: Vec<_> = after
            .get(&q.id)
            .into_iter()
            .flatten()
            .filter_map(|(id, side)| {
                let n = &all[*at.get(id)?];
                let (note, from) = crate::quest_guide::next_note(side, &n.guide);
                Some(json!([n.id, n.title, note, from]))
            })
            .take(crate::quest_guide::UP_MAX)
            .collect();
        group.entry(q.id / 1000).or_default().insert(q.id.to_string(), json!({ "b": blocks, "x": next }));
    }
    let names: Vec<_> = all.iter().map(|q| json!([q.id, q.title, q.zone, u8::from(q.main), if q.en == q.title { "" } else { &q.en }])).collect();
    let mut packs = Packs::new();
    let docs = group.into_iter().map(|(k, m)| (format!("q{k}"), Value::Object(m))).chain([(NAMES.to_owned(), Value::Array(names))]);
    let docs = docs.chain(raw.and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).map(|v| (ROUTES.to_owned(), v)));
    let docs = docs.chain(talents.map(|d| (SKILLS.to_owned(), lessons::pack(d))));
    for (name, v) in docs {
        let Some(p) = Pack::new(&v) else { return Packs::new() };
        packs.insert(name, p);
    }
    let list: serde_json::Map<String, Value> = packs.iter().map(|(n, p)| (n.clone(), json!([p.hash, p.count()]))).collect();
    if let Some(p) = Pack::new(&Value::Object(list)) {
        packs.insert(LIST.to_owned(), p);
    }
    packs
}

/// 截圖模式用的假資料夾
pub fn sample_dir() -> Option<PathBuf> {
    let dir = std::env::temp_dir().join(format!("quest-book-{}", std::process::id()));
    for d in ["en", "zh"] {
        std::fs::create_dir_all(dir.join(d)).ok()?;
    }
    let quest = |id: u32, zh: &str, main: u8| {
        json!({ "en": format!("Test Quest {id}"), "zh": zh, "zone": "測試森林", "main": main, "from": "測試資料", "n": ["Watch out."], "s": [
            { "k": "A", "who": "測試村長", "at": "10.5, 20.5" },
            { "k": "C", "at": "33.0, 44.0", "z": "測試森林", "t": ["Collect them.", "They respawn."] },
            { "k": "K", "name": "測試野豬" },
            { "k": "T", "who": "測試村長", "at": "10.5, 20.5" }] })
    };
    let a = json!({ "7": quest(7, "野狼的麻煩", 1), "8": quest(8, "送信給守衛", 1), "9": quest(9, "名字特別長的一個測試用任務名稱要看會不會換行", 0) });
    let b = json!({ "1200": quest(1200, "野狼的首領", 0) });
    let zh = json!({ "Collect them.": "收集五份狼皮。", "They respawn.": "一分鐘左右會重生。", "Watch out.": "附近有精英怪，先清掉小怪再打。" });
    for (f, v) in [("en/0.json", &a), ("en/1.json", &b), ("zh/0.json", &zh), ("zh/1.json", &zh), ("after.json", &json!({ "7": [[8, ""], [1200, "聯盟"]] })), (quest_routes::FILE, &serde_json::from_str(include_str!("../data/route_sample.json")).unwrap_or_default())] {
        std::fs::write(dir.join(f), v.to_string()).ok()?;
    }
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn open(b: &QuestBook, name: &str, hash: &str) -> Value {
        let (mut text, mut from) = (String::new(), 0);
        loop {
            let got = b.pieces(name, hash, from, 8).unwrap();
            if got.is_empty() {
                break;
            }
            from += got.len();
            text.extend(got.into_iter().map(|p| p.1));
        }
        assert_eq!(sha256_hex(text.as_bytes())[..16], *hash);
        let gz = crate::mark_icon::b64_decode(&text).unwrap();
        let mut s = String::new();
        flate2::read::GzDecoder::new(&gz[..]).read_to_string(&mut s).unwrap();
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn packs_every_quest_for_the_phone() {
        let dir = sample_dir().unwrap();
        let b = QuestBook::new(dir.clone());
        b.wait();
        let (hash, _, size) = b.head().unwrap();
        assert!(size > 200);
        let list = open(&b, LIST, &hash);
        assert_eq!(list.as_object().unwrap().keys().collect::<Vec<_>>(), ["q0", "q1", "qindex", "qroute", "qskill"]);
        let skills = open(&b, "qskill", list["qskill"][0].as_str().unwrap());
        assert_eq!((skills["all"].as_array().unwrap().len(), skills["all"][0]["stages"][0]["one"][0]["n"].is_string()), (40, true));
        assert_eq!(open(&b, "qroute", list["qroute"][0].as_str().unwrap())["eras"][0]["id"], "df");
        let q0 = open(&b, "q0", list["q0"][0].as_str().unwrap());
        let text = q0["7"]["b"].to_string();
        assert!(text.contains("收集五份狼皮。") && text.contains("座標 33.0, 44.0") && text.contains("精英怪") && text.contains("接任務：測試村長"), "{text}");
        assert_eq!(q0["7"]["x"], json!([[8, "送信給守衛", "下一個", "接任務：測試村長　測試森林　座標 10.5, 20.5"], [1200, "野狼的首領", "只有聯盟能接", "接任務：測試村長　測試森林　座標 10.5, 20.5"]]));
        let names = open(&b, "qindex", list["qindex"][0].as_str().unwrap());
        assert_eq!((names.as_array().unwrap().len(), &names[0]), (4, &json!([7, "野狼的麻煩", "測試森林", 1, "Test Quest 7"])));
        // 線上看的也是同一份內容
        assert!(b.pieces("q0", "0000", 0, 8).is_none() && b.pieces("q9", &hash, 0, 8).is_none());
        // 同樣的資料每次做出來都一樣，手機才不用重收
        let again = build(&dir, b.talents.as_deref());
        assert_eq!(again[LIST].hash, hash);
        let _ = std::fs::remove_dir_all(dir);
        let none = QuestBook::new(PathBuf::from("沒有這個資料夾"));
        none.wait();
        assert!(none.head().is_none());
    }

    #[test]
    #[ignore = "需要本機的攻略資料"]
    fn real_guides_fit_on_a_phone() {
        let t = Instant::now();
        let p = build(&quest_data::dir(), Some(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../python")));
        let size: usize = p.values().map(|p| p.gz.len()).sum();
        let big = p.iter().max_by_key(|x| x.1.gz.len()).unwrap();
        println!("{} 包，{:.1} MB，最大 {} {} KB，花 {:?}", p.len(), size as f64 / 1e6, big.0, big.1.gz.len() / 1000, t.elapsed());
        assert!(size < 20_000_000 && p.len() > 80);
    }
}
