//! 生活專業升級路線：幾級到幾級做什麼、大約做幾個、要多少材料、扣掉已經有的還差多少。
//!
//! 路線由 `tools/trade_routes.py` 從遊戲資料算好，放在攻略資料夾的 `trades.json`（只留在這台電腦）。
//! 升級要靠運氣，訓練師幾級教也是估的，所以數字都是「大約」。

use crate::goods::Data;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 做了一定升、可能升、不太會升的機率
const YELLOW: f64 = 0.75;
const GREEN: f64 = 0.32;

type Mats = Vec<(u32, u32)>;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Trades {
    pub skills: Vec<Skill>,
    pub items: HashMap<u32, String>,
}

/// 一個專業；採集類的每一條都沒有 `steps`
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Skill {
    pub id: u32,
    pub name: String,
    pub lines: Vec<Line>,
}

/// 一個資料片的那一段
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Line {
    pub id: u32,
    pub name: String,
    pub max: u32,
    pub steps: Vec<Step>,
    pub make: Vec<Make>,
}

/// 從 `from` 級做到 `to` 級
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Step {
    pub name: String,
    pub from: u32,
    pub to: u32,
    /// 幾級開始不一定升、幾級以後完全不升
    pub low: u32,
    pub high: u32,
    /// 升一次加幾級
    pub ups: u32,
    /// 大約幾級訓練師才教
    pub learn: u32,
    pub mats: Mats,
    pub makes: Option<(u32, u32)>,
    /// 要另外買的圖紙
    pub paper: Option<String>,
}

/// 路線上用得到、自己做得出來的材料（布卷、錠…）
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Make {
    pub name: String,
    pub n: u32,
    /// 每天只能做一次
    pub slow: bool,
    pub mats: Mats,
}

impl Trades {
    pub fn read() -> Option<Self> {
        serde_json::from_slice(&std::fs::read(crate::quest_data::dir().join("trades.json")).ok()?).ok()
    }

    pub fn item(&self, id: u32) -> String {
        self.items.get(&id).cloned().unwrap_or_else(|| format!("物品 {id}"))
    }

    /// 截圖與測試用，內容是編的
    pub fn sample() -> Self {
        let step = |name: &str, from, to, low, high, mats: &[(u32, u32)], makes| Step { name: name.into(), from, to, low, high, ups: 1, learn: from, mats: mats.into(), makes, paper: None };
        let mut steps = vec![
            step("測試亞麻布卷", 1, 40, 25, 60, &[(1, 2)], Some((20, 1))),
            step("測試亞麻披風", 40, 75, 60, 90, &[(20, 1), (4, 1)], None),
            step("測試羊毛布卷", 75, 100, 90, 110, &[(2, 3)], Some((21, 1))),
            step("名字特別長的一種測試用成品披肩", 100, 125, 110, 140, &[(21, 2), (4, 2), (5, 1), (10, 3)], None),
            step("測試絲綢手套", 125, 180, 145, 200, &[(22, 3), (4, 1)], None),
            step("測試魔紋長袍", 180, 300, 260, 310, &[(23, 4)], None),
        ];
        steps[3].paper = Some("圖樣：名字特別長的一種測試用成品披肩".into());
        steps[4].learn = 135;
        let make = vec![Make { name: "測試絲綢卷".into(), n: 1, slow: false, mats: vec![(3, 4)] }, Make { name: "測試魔紋卷".into(), n: 1, slow: true, mats: vec![(24, 4)] }];
        let line = |id, name: &str, steps: &[Step], make: &[Make]| Line { id, name: name.into(), max: if id == 2540 || id == 2556 { 300 } else { 100 }, steps: steps.into(), make: make.into() };
        let names = ["測試亞麻布", "測試羊毛布", "測試絲綢", "粗線", "輕皮革", "測試銅礦石", "名字特別長的一種測試材料", "測試水晶", "測試草藥", "魔塵"];
        let more = [(20, "測試亞麻布卷"), (21, "測試羊毛布卷"), (22, "測試絲綢卷"), (23, "測試魔紋卷"), (24, "測試魔紋布")];
        let rest = [(171, "鍊金術"), (164, "鍛造"), (333, "附魔"), (202, "工程學"), (773, "銘文學"), (755, "珠寶設計"), (165, "製皮"), (185, "烹飪"), (356, "釣魚")];
        let mut skills = vec![
            Skill { id: 197, name: "裁縫".into(), lines: vec![line(2540, "艾澤拉斯裁縫", &steps, &make), line(2539, "外域裁縫", &steps[..1], &[]), line(2918, "庫爾提拉斯裁縫", &steps[..2], &[])] },
            Skill { id: 182, name: "草藥學".into(), lines: vec![line(2556, "艾澤拉斯草藥學", &[], &[])] },
        ];
        skills.extend(rest.map(|(id, n)| Skill { id, name: n.into(), lines: vec![line(id + 9000, &format!("艾澤拉斯{n}"), &[], &[])] }));
        Self { skills, items: names.iter().enumerate().map(|(i, n)| (i as u32 + 1, (*n).to_owned())).chain(more.map(|(i, n)| (i, n.to_owned()))).collect() }
    }
}

impl Skill {
    /// 採草、採礦、剝皮、釣魚：到那裡採就會升，沒有東西要做
    pub fn gathers(&self) -> bool {
        self.lines.iter().all(|l| l.steps.is_empty())
    }

    /// 這個角色會不會這個專業
    pub fn known(&self, d: &Data, who: &str) -> bool {
        d.people.get(who).is_some_and(|p| p.prof.iter().any(|(id, s)| *id == self.id || s.parent == self.id))
    }
}

impl Line {
    /// 這個角色練到幾級；還沒學或還沒記到是 None
    pub fn rank(&self, d: &Data, who: &str) -> Option<u32> {
        d.people.get(who)?.prof.get(&self.id).map(|s| s.rank)
    }
}

impl Step {
    /// 從 `rank` 級做到這一段結束，大約要做幾次
    pub fn crafts(&self, rank: u32) -> u32 {
        let n: f64 = (rank.max(self.from)..self.to)
            .map(|r| {
                let p = if r < self.low { 1.0 } else if 2 * r < self.low + self.high { YELLOW } else { GREEN };
                1.0 / (p * f64::from(self.ups.max(1)))
            })
            .sum();
        (n - 1e-6).ceil() as u32
    }
}

/// 一種材料要準備多少
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Need {
    pub name: String,
    /// 一共要用掉幾個
    pub need: u32,
    /// 還要去買或去打的
    pub short: u32,
    /// 手上不夠、要自己先做的；`slow`＝每天只能做一次
    pub make: u32,
    pub slow: bool,
    /// 別的角色有幾個（要先寄過來或放進戰隊銀行）
    pub others: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// 從目前等級算，每一段還要做幾次；0＝已經練過
    pub crafts: Vec<u32>,
    /// 還差的在前，再來是要自己做的、已經夠的
    pub needs: Vec<Need>,
}

/// 材料名稱 →（這個角色拿得到的, 別的角色有的）
pub type Stock = HashMap<String, (u32, u32)>;

/// 這個角色拿得到＝自己的背包、銀行，加上戰隊銀行
pub fn stock(d: &Data, who: &str) -> Stock {
    let mut out = Stock::new();
    let mut add = |id: &u32, n: &u32, mine: bool| {
        let s = out.entry(d.name(*id)).or_default();
        let s = if mine { &mut s.0 } else { &mut s.1 };
        *s = s.saturating_add(*n);
    };
    d.war.items.iter().for_each(|(id, n)| add(id, n, true));
    for (k, p) in &d.people {
        p.bag.items.iter().chain(&p.bank.items).for_each(|(id, n)| add(id, n, k == who));
    }
    out
}

struct Count<'a> {
    t: &'a Trades,
    line: &'a Line,
    left: HashMap<String, u32>,
    needs: Vec<Need>,
}

impl Count<'_> {
    fn want(&mut self, name: &str, n: u32, deep: u8) {
        let i = self.needs.iter().position(|x| x.name == name).unwrap_or_else(|| {
            self.needs.push(Need { name: name.to_owned(), ..Default::default() });
            self.needs.len() - 1
        });
        self.needs[i].need += n;
        let left = self.left.entry(name.to_owned()).or_default();
        let used = n.min(*left);
        *left -= used;
        let miss = n - used;
        if miss == 0 {
            return;
        }
        let line = self.line;
        let Some(m) = line.make.iter().find(|m| m.name == name && deep < 6) else {
            self.needs[i].short += miss;
            return;
        };
        let times = miss.div_ceil(m.n.max(1));
        *self.left.entry(name.to_owned()).or_default() += times * m.n.max(1) - miss;
        self.needs[i].make += miss;
        self.needs[i].slow |= m.slow;
        for (id, k) in &m.mats {
            self.want(&self.t.item(*id), k * times, deep + 1);
        }
    }
}

/// 從 `rank` 級練到頂
pub fn plan(t: &Trades, line: &Line, rank: u32, stock: &Stock) -> Plan {
    let crafts: Vec<u32> = line.steps.iter().map(|s| s.crafts(rank)).collect();
    let mut c = Count { t, line, left: stock.iter().map(|(k, v)| (k.clone(), v.0)).collect(), needs: Vec::new() };
    for (s, n) in line.steps.iter().zip(&crafts).filter(|x| *x.1 > 0) {
        for (id, k) in &s.mats {
            c.want(&t.item(*id), k * n, 0);
        }
        // 練等做出來的，後面用得到
        if let Some((id, k)) = s.makes {
            *c.left.entry(t.item(id)).or_default() += k * n;
        }
    }
    let mut needs = c.needs;
    for n in &mut needs {
        n.others = stock.get(&n.name).map_or(0, |s| s.1);
    }
    needs.sort_by_key(|n| if n.short > 0 { 0 } else if n.make > 0 { 1 } else { 2 });
    Plan { crafts, needs }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn need<'a>(p: &'a Plan, name: &str) -> &'a Need {
        p.needs.iter().find(|n| n.name == name).unwrap()
    }

    #[test]
    fn counts_how_many_to_make() {
        let s = &Trades::sample().skills[0].lines[0].steps[0];
        // 1～24 級一定升；25～39 級四次升三次
        assert_eq!(s.crafts(1), 24 + 20);
        assert_eq!((s.crafts(30), s.crafts(39), s.crafts(40), s.crafts(200)), (14, 2, 0, 0));
        let green = Step { from: 1, to: 11, ups: 2, ..Default::default() };
        assert_eq!(green.crafts(1), 16, "一次加兩級，機會少");
    }

    #[test]
    fn takes_off_what_you_have() {
        let t = Trades::sample();
        let line = &t.skills[0].lines[0];
        let bag = Stock::from([("測試亞麻布".to_owned(), (30, 500)), ("測試絲綢".to_owned(), (9999, 0))]);
        let p = plan(&t, line, 1, &bag);
        assert_eq!(p.crafts[0], 44);
        assert_eq!(*need(&p, "測試亞麻布"), Need { name: "測試亞麻布".into(), need: 88, short: 58, others: 500, ..Default::default() });
        // 前面練等做出來的布卷直接拿來用，不用再準備
        let roll = need(&p, "測試亞麻布卷");
        assert_eq!((roll.short, roll.make), (0, 0));
        // 不夠的布卷自己做，材料跟著算進去；手上的絲綢夠
        let silk = need(&p, "測試絲綢卷");
        assert_eq!((silk.make, silk.short), (silk.need, 0));
        assert_eq!((need(&p, "測試絲綢").need, need(&p, "測試絲綢").short), (silk.need * 4, 0));
        assert!(need(&p, "測試魔紋卷").slow && need(&p, "測試魔紋布").short > 0);
        assert!(p.needs[0].short > 0 && p.needs.last().unwrap().short == 0);
        // 等級高了，前面的不算
        let p = plan(&t, line, 130, &Stock::new());
        assert_eq!(p.crafts[..4], [0; 4]);
        assert!(p.needs.iter().all(|n| n.name != "測試亞麻布"));
        assert!(plan(&t, line, 300, &Stock::new()).needs.is_empty());
    }

    #[test]
    fn only_counts_what_this_character_can_reach() {
        let g = crate::goods::Goods::default();
        g.sample();
        let d = g.data();
        let s = stock(&d, &g.who());
        assert_eq!((s["測試亞麻布"], s["測試羊毛布"]), ((325, 0), (7, 340)));
        let t = Trades::sample();
        assert_eq!((t.skills[0].known(&d, &g.who()), t.skills[1].known(&d, &g.who())), (true, false));
        assert_eq!((t.skills[0].lines[0].rank(&d, &g.who()), t.skills[0].lines[1].rank(&d, &g.who())), (Some(45), None));
        assert!(t.skills[1].gathers() && !t.skills[0].gathers());
    }

    /// 手機 App 也會算，兩邊要一樣；改了算法就設 `UPDATE_TRADE_CASE=1` 重寫樣本
    #[test]
    fn phones_count_the_same() {
        let t = Trades::sample();
        let bag = Stock::from([("測試亞麻布".to_owned(), (30, 500)), ("測試亞麻布卷".to_owned(), (3, 0)), ("測試絲綢".to_owned(), (50, 7))]);
        let cases: Vec<_> = [(1, Stock::new()), (30, bag.clone()), (130, bag), (300, Stock::new())]
            .iter()
            .map(|(rank, stock)| {
                let p = plan(&t, &t.skills[0].lines[0], *rank, stock);
                let needs: Vec<_> = p.needs.iter().map(|n| serde_json::json!([n.name, n.need, n.short, n.make, n.slow, n.others])).collect();
                serde_json::json!({ "rank": rank, "stock": stock, "crafts": p.crafts, "needs": needs })
            })
            .collect();
        let now = serde_json::json!({ "routes": t, "cases": cases });
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../android-panel/app/src/test/resources/trade_case.json");
        if std::env::var_os("UPDATE_TRADE_CASE").is_some() {
            std::fs::write(&file, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
        }
        let old: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(old == now, "手機的樣本要更新");
    }

    /// 真的資料讀得進來、每一條算得完
    #[test]
    #[ignore = "要有 D:\\WoW-Quest-Guides\\s31\\trades.json"]
    fn real_routes_add_up() {
        let t = Trades::read().expect("trades.json");
        assert_eq!(t.skills.len(), 13);
        for l in t.skills.iter().flat_map(|s| &s.lines) {
            let p = plan(&t, l, 1, &Stock::new());
            assert!(p.needs.iter().all(|n| !n.name.starts_with("物品 ")), "{} {:?}", l.name, p.needs);
            let lots: Vec<_> = p.needs.iter().filter(|n| n.short > 2000).map(|n| (&n.name, n.short)).collect();
            if !lots.is_empty() {
                println!("很多：{} {lots:?}", l.name);
            }
            if l.id == 2540 {
                println!("{} {:?}\n{:#?}", l.name, p.crafts, p.needs);
            }
        }
    }
}
