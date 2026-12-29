//! 把練專業的資料整份送到手機存起來，電腦沒開也能查。
//!
//! 兩份：`routes`（攻略資料夾的 `trades.json`）和 `goods`（角色的專業等級與材料）。
//! 任務攻略很大，手機說要（`quests`）才準備，見 `quest_book`。
//! 手機先問現在是哪一版，不一樣才一段一段要，掉了哪一段就再要那一段；全部到齊後用版本號核對內容。

use crate::goods::{Data, Goods, Place};
use crate::profile_admin::sha256_hex;
use crate::quest_book::{QuestBook, LIST};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// 一段最多幾個位元組；一包 UDP 太大容易掉
const PIECE: usize = 3000;
/// 手機一次最多要幾段
const MOST: usize = 8;

#[derive(Default)]
struct Doc {
    hash: String,
    parts: Vec<String>,
}

impl Doc {
    fn new(text: &str) -> Self {
        let mut parts = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let mut n = PIECE.min(rest.len());
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            parts.push(rest[..n].to_owned());
            rest = &rest[n..];
        }
        Self { hash: sha256_hex(text.as_bytes())[..16].to_owned(), parts }
    }
}

#[derive(Default)]
struct Inner {
    /// 檔案什麼時候改的；沒變就不重讀
    file_at: Option<SystemTime>,
    routes: Option<Doc>,
    goods_at: Option<(u64, u64, String)>,
    goods: Doc,
}

#[derive(Clone)]
pub struct PhoneBook {
    file: PathBuf,
    goods: Goods,
    quests: QuestBook,
    inner: Arc<Mutex<Inner>>,
}

impl PhoneBook {
    pub fn new(goods: Goods) -> Self {
        Self::at(crate::quest_data::dir().join("trades.json"), goods)
    }

    fn at(file: PathBuf, goods: Goods) -> Self {
        let quests = QuestBook::new(file.parent().unwrap_or(&file).to_owned());
        Self { file, goods, quests, inner: Default::default() }
    }

    /// 手機的 `book`：空的＝現在是哪一版；`quests`＝連任務攻略一起問；`名稱,版本,第幾段,幾段`＝要內容
    pub fn answer(&self, arg: &str) -> Vec<String> {
        let Ok(mut i) = self.inner.lock() else { return Vec::new() };
        self.refresh(&mut i);
        let docs = [("routes", i.routes.as_ref()), ("goods", Some(&i.goods))];
        let mut ask = arg.split(',');
        if let (Some(name), Some(hash), Some(Ok(from)), Some(Ok(n))) = (ask.next(), ask.next(), ask.next().map(str::parse::<usize>), ask.next().map(str::parse::<usize>)) {
            if let Some(d) = docs.iter().find(|d| d.0 == name).and_then(|d| d.1).filter(|d| d.hash == hash) {
                let part = |(k, p)| json!({ "cmd": "book", "b": name, "h": hash, "i": k, "d": p }).to_string();
                return d.parts.iter().enumerate().skip(from).take(n.min(MOST)).map(part).collect();
            }
        }
        if let [name, hash, from, n] = arg.split(',').collect::<Vec<_>>()[..] {
            if let Some(l) = self.quests.pieces(name, hash, from.parse().unwrap_or(0), n.parse().unwrap_or(0)) {
                return l.into_iter().map(|(k, p)| json!({ "cmd": "book", "b": name, "h": hash, "i": k, "d": p }).to_string()).collect();
            }
        }
        let mut l: Vec<_> = docs.iter().filter_map(|(n, d)| d.filter(|d| !d.parts.is_empty()).map(|d| json!([n, d.hash, d.parts.len()]))).collect();
        if arg.starts_with('q') {
            // 第四個是全部的大小，手機先給人看要佔多少空間
            l.extend(self.quests.head().map(|(hash, n, size)| json!([LIST, hash, n, size])));
        }
        vec![json!({ "cmd": "book", "l": l }).to_string()]
    }

    fn refresh(&self, i: &mut Inner) {
        let at = std::fs::metadata(&self.file).and_then(|m| m.modified()).ok();
        if at != i.file_at || i.routes.is_none() {
            i.routes = std::fs::read_to_string(&self.file).ok().map(|t| Doc::new(t.trim_start_matches('\u{feff}')));
            i.file_at = at;
        }
        let way = crate::quest_routes::shared();
        let now = Some((self.goods.version(), way.version(), self.goods.who()));
        if i.goods_at != now {
            i.goods = Doc::new(&goods_text(&self.goods.data(), &self.goods.who(), way.now_json()));
            i.goods_at = now;
        }
    }

    /// 截圖模式：內容是編的
    pub fn sample(goods: Goods, routes: &str) -> Self {
        let mut b = Self::at(PathBuf::new(), goods);
        // 量真的那麼多要收多久時才用真資料
        let real = std::env::var_os("PHONE_DEMO_REAL").map(|_| crate::quest_data::dir());
        if let Some(dir) = real.or_else(crate::quest_book::sample_dir) {
            b.quests = QuestBook::new(dir);
            b.quests.wait();
        }
        if let Ok(mut i) = b.inner.lock() {
            i.routes = Some(Doc::new(routes));
        }
        b
    }
}

/// 角色的等級和材料、現在這個角色的升級路線選了什麼；材料用名稱，同名不同品質的加在一起
fn goods_text(d: &Data, who: &str, me: serde_json::Value) -> String {
    let list = |p: &Place| {
        let mut m: BTreeMap<String, u32> = BTreeMap::new();
        for (id, n) in p.items.iter().filter(|x| *x.1 > 0) {
            let s = m.entry(d.name(*id)).or_default();
            *s = s.saturating_add(*n);
        }
        m
    };
    let people: Vec<_> = d
        .people
        .iter()
        .map(|(k, p)| {
            let prof: BTreeMap<_, _> = p.prof.iter().map(|(id, s)| (id.to_string(), s.rank)).collect();
            json!({ "n": d.short(k), "lv": p.level, "prof": prof, "bag": list(&p.bag), "bank": list(&p.bank) })
        })
        .collect();
    json!({ "who": if who.is_empty() { "" } else { d.short(who) }, "people": people, "war": list(&d.war), "me": me }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// 切的位置剛好在字的中間
    fn text() -> String {
        format!("a{}", "測試路線，".repeat(3000))
    }

    fn sample() -> PhoneBook {
        let g = Goods::default();
        g.sample();
        PhoneBook::sample(g, &text())
    }

    fn one(raw: &str) -> Value {
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn a_phone_collects_every_piece() {
        let b = sample();
        let head = one(&b.answer("")[0]);
        assert_eq!((head["l"].as_array().unwrap().len(), head["l"][0][0].as_str()), (2, Some("routes")));
        let (hash, n) = (head["l"][0][1].as_str().unwrap().to_owned(), head["l"][0][2].as_u64().unwrap() as usize);
        assert_eq!(n, 16);
        let mut got_all = String::new();
        for from in (0..n).step_by(MOST) {
            let got = b.answer(&format!("routes,{hash},{from},99"));
            assert_eq!(got.len(), MOST.min(n - from));
            for (k, raw) in got.iter().enumerate() {
                let p = one(raw);
                assert!(p["i"].as_u64() == Some((from + k) as u64) && raw.len() < 8000);
                got_all += p["d"].as_str().unwrap();
            }
        }
        assert_eq!(got_all, text());
        assert_eq!(sha256_hex(got_all.as_bytes())[..16], hash);
    }

    #[test]
    fn an_old_version_gets_the_new_one() {
        let b = sample();
        for ask in ["routes,0000,0,8", "nothing,1,0,8", "routes", "routes,x,y,z"] {
            assert!(one(&b.answer(ask)[0])["l"].is_array(), "{ask}");
        }
        let hash = one(&b.answer("")[0])["l"][0][1].as_str().unwrap().to_owned();
        assert!(b.answer(&format!("routes,{hash},999,8")).is_empty());
        // 任務攻略要說要才有
        let l = one(&b.answer("quests")[0])["l"].clone();
        assert_eq!((l.as_array().unwrap().len(), l[2][0].as_str()), (3, Some("quests")));
        let hash = l[2][1].as_str().unwrap();
        assert_eq!(one(&b.answer(&format!("quests,{hash},0,8"))[0])["b"], "quests");
        // 沒有路線資料，還是能送角色的材料
        let b = PhoneBook::at(PathBuf::from("沒有這個檔案"), Goods::default());
        assert_eq!(one(&b.answer("")[0])["l"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn goods_use_short_names() {
        let g = Goods::default();
        g.sample();
        let v = one(&goods_text(&g.data(), &g.who(), json!({ "lv": 23 })));
        assert_eq!((v["who"].as_str(), v["people"][1]["n"].as_str().is_some()), (Some("測試角色"), true));
        assert_eq!(v["me"]["lv"], 23);
        let me = v["people"].as_array().unwrap().iter().find(|p| p["n"] == "測試角色").unwrap();
        assert_eq!((me["prof"]["2540"].as_u64(), me["bag"]["測試亞麻布"].as_u64(), me["bank"]["測試亞麻布"].as_u64(), v["war"]["測試亞麻布"].as_u64()), (Some(45), Some(25), Some(100), Some(200)));
    }
}
