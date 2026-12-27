//! 把練專業的資料整份送到手機存起來，電腦沒開也能查。
//!
//! 兩份：`routes`（攻略資料夾的 `trades.json`）和 `goods`（角色的專業等級與材料）。
//! 手機先問現在是哪一版，不一樣才一段一段要，掉了哪一段就再要那一段；全部到齊後用版本號核對內容。

use crate::goods::{Data, Goods, Place};
use crate::profile_admin::sha256_hex;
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
    goods_at: Option<(u64, String)>,
    goods: Doc,
}

#[derive(Clone)]
pub struct PhoneBook {
    file: PathBuf,
    goods: Goods,
    inner: Arc<Mutex<Inner>>,
}

impl PhoneBook {
    pub fn new(goods: Goods) -> Self {
        Self::at(crate::quest_data::dir().join("trades.json"), goods)
    }

    fn at(file: PathBuf, goods: Goods) -> Self {
        Self { file, goods, inner: Default::default() }
    }

    /// 手機的 `book`：空的＝現在是哪一版；`名稱,版本,第幾段,幾段`＝要內容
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
        let l: Vec<_> = docs.iter().filter_map(|(n, d)| d.filter(|d| !d.parts.is_empty()).map(|d| json!([n, d.hash, d.parts.len()]))).collect();
        vec![json!({ "cmd": "book", "l": l }).to_string()]
    }

    fn refresh(&self, i: &mut Inner) {
        let at = std::fs::metadata(&self.file).and_then(|m| m.modified()).ok();
        if at != i.file_at || i.routes.is_none() {
            i.routes = std::fs::read_to_string(&self.file).ok().map(|t| Doc::new(t.trim_start_matches('\u{feff}')));
            i.file_at = at;
        }
        let now = Some((self.goods.version(), self.goods.who()));
        if i.goods_at != now {
            i.goods = Doc::new(&goods_text(&self.goods.data(), &self.goods.who()));
            i.goods_at = now;
        }
    }

    /// 截圖模式：內容是編的
    pub fn sample(goods: Goods, routes: &str) -> Self {
        let b = Self::at(PathBuf::new(), goods);
        if let Ok(mut i) = b.inner.lock() {
            i.routes = Some(Doc::new(routes));
        }
        b
    }
}

/// 角色的等級和材料；材料用名稱，同名不同品質的加在一起
fn goods_text(d: &Data, who: &str) -> String {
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
    json!({ "who": if who.is_empty() { "" } else { d.short(who) }, "people": people, "war": list(&d.war) }).to_string()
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
        // 沒有路線資料，還是能送角色的材料
        let b = PhoneBook::at(PathBuf::from("沒有這個檔案"), Goods::default());
        assert_eq!(one(&b.answer("")[0])["l"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn goods_use_short_names() {
        let g = Goods::default();
        g.sample();
        let v = one(&goods_text(&g.data(), &g.who()));
        assert_eq!((v["who"].as_str(), v["people"][1]["n"].as_str().is_some()), (Some("測試角色"), true));
        let me = v["people"].as_array().unwrap().iter().find(|p| p["n"] == "測試角色").unwrap();
        assert_eq!((me["prof"]["2540"].as_u64(), me["bag"]["測試亞麻布"].as_u64(), me["bank"]["測試亞麻布"].as_u64(), v["war"]["測試亞麻布"].as_u64()), (Some(45), Some(25), Some(100), Some(200)));
    }
}
