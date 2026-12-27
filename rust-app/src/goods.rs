//! 每個角色有哪些製作材料、專業練到幾級。
//!
//! 由插件 `ESP32AssistBlocks_Goods.lua` 記錄：現在這個角色的借任務攻略的色塊送來（種類 9），
//! 其他角色的從插件存檔（登出或 /reload 後才有）讀。同一個地方兩邊都有時，用比較晚記的那一份。
//! 含角色名稱，只存在這台電腦的 `python/goods.json`。

use crate::eab_sync::LuaValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAVE_EVERY: Duration = Duration::from_secs(20);
/// 多久看一次插件存檔有沒有更新
const LOOK: Duration = Duration::from_secs(10);

/// 一個地方的材料；`at` 是什麼時候記的（1970 年起的秒數），0＝還沒記過
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub at: i64,
    pub items: BTreeMap<u32, u32>,
}

/// 一個專業，或某個資料片的那一段
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub rank: u32,
    pub max: u32,
    /// 屬於哪個專業；0＝自己就是專業
    pub parent: u32,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub class: String,
    pub level: u32,
    pub bag: Place,
    pub bank: Place,
    pub prof_at: i64,
    pub prof: BTreeMap<u32, Skill>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    /// 名字-伺服器 → 有什麼
    pub people: BTreeMap<String, Person>,
    /// 戰隊銀行，全部角色共用
    pub war: Place,
    pub names: BTreeMap<u32, String>,
}

/// 一種材料：全部有幾個、在哪裡
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub total: u32,
    pub war: u32,
    /// 角色, 背包, 銀行
    pub by: Vec<(String, u32, u32)>,
}

impl Data {
    /// 角色名稱；有同名的才加上伺服器
    pub fn short<'a>(&self, who: &'a str) -> &'a str {
        let name = |w: &'a str| w.split_once('-').map_or(w, |x| x.0);
        let mine = name(who);
        if self.people.keys().filter(|k| k.split('-').next() == Some(mine)).count() > 1 { who } else { mine }
    }

    pub fn is_empty(&self) -> bool {
        self.war.at == 0 && self.people.values().all(|p| p.bag.at == 0 && p.bank.at == 0)
    }

    pub fn name(&self, id: u32) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| format!("物品 {id}"))
    }

    /// 全部的材料，多的在前；同名不同品質的算在一起
    pub fn rows(&self) -> Vec<Row> {
        let mut all: BTreeMap<String, Row> = BTreeMap::new();
        let mut add = |id: u32, n: u32, who: Option<(&String, bool)>| {
            if n == 0 {
                return;
            }
            let name = self.name(id);
            let r = all.entry(name.clone()).or_insert_with(|| Row { name, ..Default::default() });
            r.total = r.total.saturating_add(n);
            let Some((who, bank)) = who else {
                r.war = r.war.saturating_add(n);
                return;
            };
            let who = self.short(who);
            let i = r.by.iter().position(|b| b.0 == who).unwrap_or_else(|| {
                r.by.push((who.to_owned(), 0, 0));
                r.by.len() - 1
            });
            let spot = if bank { &mut r.by[i].2 } else { &mut r.by[i].1 };
            *spot = spot.saturating_add(n);
        };
        for (id, n) in &self.war.items {
            add(*id, *n, None);
        }
        for (who, p) in &self.people {
            for (place, bank) in [(&p.bag, false), (&p.bank, true)] {
                for (id, n) in &place.items {
                    add(*id, *n, Some((who, bank)));
                }
            }
        }
        let mut out: Vec<Row> = all.into_values().collect();
        for r in &mut out {
            r.by.sort_by_key(|b| std::cmp::Reverse(b.1 + b.2));
        }
        out.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// 比較晚記的才換上；有變就回傳 true
    fn merge(&mut self, new: Data) -> bool {
        let old = self.clone();
        let newer = |a: &mut Place, b: Place| {
            if b.at > a.at {
                *a = b;
            }
        };
        newer(&mut self.war, new.war);
        for (who, n) in new.people {
            let p = self.people.entry(who).or_default();
            newer(&mut p.bag, n.bag);
            newer(&mut p.bank, n.bank);
            if n.prof_at > p.prof_at {
                (p.prof, p.prof_at) = (n.prof, n.prof_at);
            }
            if n.level >= p.level && !n.class.is_empty() {
                (p.level, p.class) = (n.level, n.class);
            }
        }
        self.names.extend(new.names);
        *self != old
    }
}

/// 插件存檔裡的 `goods`
fn from_saved(db: &BTreeMap<String, LuaValue>) -> Option<Data> {
    type Table = BTreeMap<String, LuaValue>;
    let g = db.get("goods")?.as_table()?;
    let n = |t: &Table, k: &str| t.get(k).and_then(LuaValue::as_i32).unwrap_or(0);
    let s = |v: Option<&LuaValue>| match v {
        Some(LuaValue::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let place = |t: &Table, k: &str| {
        let items = t.get(k).and_then(|v| v.as_table()).into_iter().flatten().filter_map(|(id, v)| Some((id.parse().ok()?, u32::try_from(v.as_i32()?).ok()?))).collect();
        Place { at: i64::from(n(t, &format!("{k}At"))), items }
    };
    let people = g.get("chars").and_then(|v| v.as_table()).into_iter().flatten().filter_map(|(who, v)| {
        let t = v.as_table()?;
        let prof = t.get("prof").and_then(|v| v.as_table()).into_iter().flatten().filter_map(|(id, v)| {
            let v = v.as_table()?;
            let u = |k| u32::try_from(n(v, k)).unwrap_or(0);
            Some((id.parse().ok()?, Skill { rank: u("1"), max: u("2"), parent: u("3"), name: s(v.get("4")) }))
        });
        let p = Person { class: s(t.get("class")), level: u32::try_from(n(t, "level")).unwrap_or(0), bag: place(t, "bag"), bank: place(t, "bank"), prof_at: i64::from(n(t, "profAt")), prof: prof.collect() };
        Some((who.clone(), p))
    });
    let names = g.get("names").and_then(|v| v.as_table()).into_iter().flatten().filter_map(|(id, v)| Some((id.parse().ok()?, s(Some(v))))).filter(|x: &(u32, String)| !x.1.is_empty());
    Some(Data { people: people.collect(), war: place(g, "war"), names: names.collect() })
}

/// 色塊送來的一段
struct Part {
    who: String,
    class: String,
    level: u32,
    place: String,
    at: i64,
    no: usize,
    of: usize,
    text: String,
}

fn parse(raw: &str) -> Option<Part> {
    let f: Vec<&str> = raw.strip_prefix("0\u{1f}9\u{1f}")?.split('\u{1f}').collect();
    let &[who, class, level, place, at, no, of, text] = &f[..] else { return None };
    let (no, of) = (no.parse().ok()?, of.parse().ok()?);
    ((1..=of).contains(&no) && of <= 60 && !who.is_empty()).then(|| Part { who: who.to_owned(), class: class.to_owned(), level: level.parse().unwrap_or(0), place: place.to_owned(), at: at.parse().unwrap_or(0), no, of, text: text.to_owned() })
}

/// 收齊的一整份
fn whole(p: &Part, parts: &BTreeMap<usize, String>) -> Data {
    let mut d = Data::default();
    let mut place = Place { at: p.at, ..Default::default() };
    let mut me = Person { class: p.class.clone(), level: p.level, ..Default::default() };
    for item in parts.values().flat_map(|t| t.split('\u{1e}')) {
        let f: Vec<&str> = item.split(':').collect();
        let n = |i: usize| f.get(i).and_then(|v: &&str| v.parse::<u32>().ok());
        let Some(id) = n(0) else { continue };
        if p.place == "prof" {
            if let (Some(rank), Some(max), Some(parent), Some(name)) = (n(1), n(2), n(3), f.get(4)) {
                me.prof.insert(id, Skill { rank, max, parent, name: (*name).to_owned() });
            }
        } else if let Some(k) = n(1) {
            place.items.insert(id, k);
            if let Some(name) = f.get(2).filter(|s| !s.is_empty()) {
                d.names.insert(id, (*name).to_owned());
            }
        }
    }
    match p.place.as_str() {
        "bag" => me.bag = place,
        "bank" => me.bank = place,
        "prof" => me.prof_at = p.at,
        "war" => d.war = place,
        _ => {}
    }
    d.people.insert(p.who.clone(), me);
    d
}

#[derive(Default)]
struct Inner {
    path: Option<PathBuf>,
    data: Arc<Data>,
    /// 最後送來的角色
    who: String,
    /// 還沒收齊的：（角色, 地方, 什麼時候記的）→ 每一段
    half: BTreeMap<(String, String), (i64, BTreeMap<usize, String>)>,
    version: u64,
    dirty: bool,
    saved: Option<Instant>,
}

impl Inner {
    fn merge(&mut self, new: Data) {
        if Arc::make_mut(&mut self.data).merge(new) {
            self.version += 1;
            self.dirty = true;
        }
    }

    fn take(&mut self, p: Part) {
        if self.who != p.who {
            self.who.clone_from(&p.who);
            self.version += 1;
        }
        let key = (p.who.clone(), p.place.clone());
        let h = self.half.entry(key.clone()).or_default();
        if h.0 != p.at {
            *h = (p.at, BTreeMap::new());
        }
        h.1.insert(p.no, p.text.clone());
        if h.1.len() < p.of {
            return;
        }
        let Some((_, parts)) = self.half.remove(&key) else { return };
        self.merge(whole(&p, &parts));
    }

    fn save(&mut self, now: Instant) {
        if !self.dirty || self.saved.is_some_and(|t| now.duration_since(t) < SAVE_EVERY) {
            return;
        }
        (self.saved, self.dirty) = (Some(now), false);
        if let (Some(p), Ok(t)) = (&self.path, serde_json::to_string(&(&self.who, &*self.data))) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }
}

/// 收色塊的執行緒、讀插件存檔的執行緒與畫面迴圈共用
#[derive(Clone, Default)]
pub struct Goods(Arc<Mutex<Inner>>);

impl Goods {
    /// 讀回上次的，並開始看插件存檔；沒叫這個就只記在記憶體裡（測試與截圖用）
    pub fn load(&self) {
        let Some(path) = crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("goods.json")) else { return };
        let old: Option<(String, Data)> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
        if let Ok(mut i) = self.0.lock() {
            i.path = Some(path);
            if let Some((who, data)) = old {
                (i.who, i.data) = (who, Arc::new(data));
                i.version += 1;
            }
        }
        let me = Arc::downgrade(&self.0);
        let _ = std::thread::Builder::new().name("goods".to_owned()).spawn(move || {
            let mut seen = None;
            loop {
                let file = crate::eab_sync::find_saved_variables().and_then(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.modified().ok()?)));
                let new = file.as_ref().filter(|_| seen != file).and_then(|(p, _)| std::fs::read_to_string(p).ok()).and_then(|t| crate::eab_sync::parse_saved_variables_lua(&t).ok());
                let Some(g) = me.upgrade() else { return };
                if let Ok(mut i) = g.lock() {
                    if let Some(db) = new {
                        seen = file;
                        if let Some(d) = from_saved(&db) {
                            i.merge(d);
                        }
                    }
                    i.save(Instant::now());
                }
                drop(g);
                std::thread::sleep(LOOK);
            }
        });
    }

    /// 收到一筆色塊；是材料或專業就收下並回傳 true
    pub fn feed(&self, raw: &str) -> bool {
        if let (Some(p), Ok(mut i)) = (parse(raw), self.0.lock()) {
            i.take(p);
        }
        raw.starts_with("0\u{1f}9\u{1f}")
    }

    /// 現在（最後送來）的角色，名字-伺服器；還沒收過是空的
    pub fn who(&self) -> String {
        self.0.lock().map(|i| i.who.clone()).unwrap_or_default()
    }

    /// 內容換過就不一樣
    pub fn version(&self) -> u64 {
        self.0.lock().map_or(0, |i| i.version)
    }

    pub fn data(&self) -> Arc<Data> {
        self.0.lock().map(|i| i.data.clone()).unwrap_or_default()
    }

    /// 截圖與測試用
    pub fn sample(&self) {
        let items = |l: &[(u32, u32)]| Place { at: 100, items: l.iter().copied().collect() };
        let skill = |id: u32, rank, max, parent, name: &str| (id, Skill { rank, max, parent, name: name.to_owned() });
        let me = Person {
            class: "ROGUE".into(),
            level: 23,
            bag: items(&[(1, 25), (2, 7), (4, 12), (7, 3)]),
            bank: items(&[(1, 100), (5, 60)]),
            prof_at: 100,
            prof: [skill(197, 45, 300, 0, "裁縫"), skill(2540, 45, 300, 197, "經典 裁縫"), skill(333, 12, 300, 0, "附魔"), skill(2494, 12, 300, 333, "經典 附魔"), skill(185, 1, 300, 0, "烹飪")].into(),
        };
        let other = Person { class: "MAGE".into(), level: 60, bag: items(&[(2, 340), (3, 18), (8, 5)]), ..Default::default() };
        let names = ["測試亞麻布", "測試羊毛布", "測試絲綢", "粗線", "輕皮革", "測試銅礦石", "名字特別長的一種測試材料", "測試水晶", "測試草藥", "魔塵"];
        let d = Data {
            people: [("測試角色-測試伺服器".to_owned(), me), ("測試分身-測試伺服器".to_owned(), other)].into(),
            war: items(&[(1, 200), (6, 44), (9, 81), (10, 33)]),
            names: names.iter().enumerate().map(|(i, n)| (i as u32 + 1, (*n).to_owned())).collect(),
        };
        if let Ok(mut i) = self.0.lock() {
            i.merge(d);
            "測試角色-測試伺服器".clone_into(&mut i.who);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(place: &str, at: &str, no: &str, of: &str, text: &str) -> String {
        ["0", "9", "測試角色-測試伺服器", "ROGUE", "23", place, at, no, of, text].join("\u{1f}")
    }

    #[test]
    fn puts_the_parts_together() {
        let g = Goods::default();
        assert!(g.feed(&raw("bag", "50", "2", "2", "2:7:羊毛布")));
        assert!(g.data().people.is_empty(), "還沒收齊");
        assert!(g.feed(&raw("bag", "50", "1", "2", "1:25:亞麻布\u{1e}3:1:")));
        let d = g.data();
        let p = &d.people["測試角色-測試伺服器"];
        assert_eq!((p.level, p.bag.at, p.bag.items.len(), d.name(1).as_str(), d.name(3).as_str()), (23, 50, 3, "亞麻布", "物品 3"));
        // 換了一次內容，舊的半份不能混進來
        g.feed(&raw("bag", "60", "1", "2", "1:5:亞麻布"));
        g.feed(&raw("bag", "70", "2", "2", "2:1:羊毛布"));
        assert_eq!(g.data().people["測試角色-測試伺服器"].bag.at, 50);
        g.feed(&raw("bag", "70", "1", "2", "1:4:亞麻布"));
        assert_eq!(g.data().people["測試角色-測試伺服器"].bag.items[&1], 4);
        // 空的也要收
        let v = g.version();
        g.feed(&raw("bag", "80", "1", "1", ""));
        assert!(g.data().people["測試角色-測試伺服器"].bag.items.is_empty() && g.version() > v);
        g.feed(&raw("prof", "80", "1", "1", "2540:45:300:197:經典 裁縫"));
        assert_eq!(g.data().people["測試角色-測試伺服器"].prof[&2540], Skill { rank: 45, max: 300, parent: 197, name: "經典 裁縫".into() });
        assert!(!g.feed("0\u{1f}8\u{1f}甲") && g.feed("0\u{1f}9\u{1f}壞掉"));
    }

    #[test]
    fn reads_the_other_characters_from_the_game_file() {
        let lua = "ESP32AssistBlocksDB = {\n[\"goods\"] = {\n[\"names\"] = {\n[1] = \"亞麻布\",\n[2] = \"羊毛布\",\n},\n[\"war\"] = {\n[1] = 200,\n},\n[\"warAt\"] = 90,\n[\"chars\"] = {\n[\"測試分身-測試伺服器\"] = {\n[\"class\"] = \"MAGE\",\n[\"level\"] = 60,\n[\"bag\"] = {\n[2] = 340,\n},\n[\"bagAt\"] = 1766800000,\n[\"prof\"] = {\n[2540] = {\n45,\n300,\n197,\n\"經典 裁縫\",\n},\n},\n[\"profAt\"] = 90,\n},\n[\"測試角色-測試伺服器\"] = {\n[\"class\"] = \"ROGUE\",\n[\"level\"] = 22,\n[\"bag\"] = {\n[1] = 9,\n},\n[\"bagAt\"] = 40,\n},\n},\n},\n}\n";
        let d = from_saved(&crate::eab_sync::parse_saved_variables_lua(lua).unwrap()).unwrap();
        assert_eq!((d.people["測試分身-測試伺服器"].bag.at, d.people["測試分身-測試伺服器"].prof[&2540].rank), (1_766_800_000, 45));
        let g = Goods::default();
        g.feed(&raw("bag", "50", "1", "1", "1:25:亞麻布"));
        g.0.lock().unwrap().merge(d);
        let d = g.data();
        assert_eq!(d.people["測試角色-測試伺服器"].bag.items[&1], 25, "色塊送來的比較新");
        assert_eq!(d.people["測試角色-測試伺服器"].level, 23);
        let r = d.rows();
        assert_eq!((r[0].name.as_str(), r[0].total, r[1].name.as_str(), r[1].total, r[1].war), ("羊毛布", 340, "亞麻布", 225, 200));
        assert_eq!(r[1].by, [("測試角色".to_owned(), 25, 0)]);
        assert!(from_saved(&BTreeMap::new()).is_none());
    }

    #[test]
    fn same_name_counts_together() {
        let mut d = Data { names: [(1, "亞麻布".into()), (2, "亞麻布".into())].into(), ..Default::default() };
        assert!(d.is_empty());
        let p = |n| Person { bag: Place { at: 1, items: [(1, n), (2, 1)].into() }, ..Default::default() };
        d.people = [("甲-一".to_owned(), p(3)), ("甲-二".to_owned(), p(5)), ("乙-一".to_owned(), p(0))].into();
        let r = d.rows();
        assert_eq!((r.len(), r[0].total, r[0].by.len()), (1, 11, 3));
        assert_eq!((d.short("甲-一"), d.short("乙-一")), ("甲-一", "乙"));
        assert_eq!(r[0].by[0], ("甲-二".to_owned(), 6, 0));
    }
}
