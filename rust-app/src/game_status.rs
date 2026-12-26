//! 角色狀態與提醒：升級學了什麼、裝備快壞、背包快滿、背包裡有更好的裝備。
//!
//! 資料由插件 `ESP32AssistBlocks_Status.lua` 借任務攻略的色塊送來（`quest_guide.rs` 收到後先交給這裡），
//! 顯示在 S31 控制台的「角色提醒」頁。欄位空白＝遊戲沒給，就不提醒。

use crate::s31_auto::Auto;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 同一件事提醒過後，這段時間內不再自己跳出來（背包在滿與不滿之間來回時才不會一直跳）
const AGAIN: Duration = Duration::from_secs(600);
/// 剛在看攻略就先不要蓋掉
const READING: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Better {
    pub name: String,
    pub slot: String,
    pub level: u32,
    /// 身上那件的裝等；0＝那一格沒穿
    pub old: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub name: String,
    pub level: i64,
    pub xp: Option<u32>,
    /// 最低的耐久百分比，和那是哪個欄位
    pub wear: Option<u32>,
    pub wear_slot: String,
    pub free: Option<u32>,
    pub junk: u32,
    pub points: u32,
    pub no_spec: bool,
    /// 這次登入後升到幾級；沒升過是 0
    pub up_to: i64,
    pub learned: Vec<String>,
    pub better: Vec<Better>,
    /// 銅幣；5.1 以前的插件沒有
    pub money: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    LevelUp,
    Spec,
    Wear,
    Bag,
    Better,
    Talent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub kind: Kind,
    pub head: String,
    pub tip: String,
    /// 值得自己跳出來的事；空的＝只列在頁面上
    pop: Vec<String>,
}

impl Status {
    /// 不是角色狀態就回 None
    pub fn parse(raw: &str) -> Option<Self> {
        let f: Vec<&str> = raw.strip_prefix("0\u{1f}6\u{1f}")?.split('\u{1f}').collect();
        if f.len() < 13 {
            return None;
        }
        let list = |i: usize| f[i].split('\u{1e}').filter(|v| !v.is_empty()).map(str::to_owned).collect::<Vec<_>>();
        let better = f[12].split('\u{1e}').collect::<Vec<_>>();
        Some(Self {
            name: f[0].to_owned(),
            level: f[1].parse().ok()?,
            xp: f[2].parse().ok(),
            wear: f[3].parse().ok(),
            wear_slot: f[4].to_owned(),
            free: f[5].parse().ok(),
            junk: f[7].parse().unwrap_or(0),
            points: f[8].parse().unwrap_or(0),
            no_spec: f[9] == "1",
            up_to: f[10].parse().unwrap_or(0),
            learned: list(11),
            money: f.get(13).and_then(|v| v.parse().ok()),
            better: better
                .chunks_exact(4)
                .filter_map(|c| Some(Better { name: c[0].to_owned(), slot: c[1].to_owned(), level: c[2].parse().ok()?, old: c[3].parse().ok()? }))
                .collect(),
        })
    }

    /// 例如「6 級　經驗 45%　耐久 80%　背包剩 12 格」
    pub fn line(&self) -> String {
        let mut out = vec![self.name.clone(), format!("{} 級", self.level)];
        out.extend(self.xp.map(|v| format!("經驗 {v}%")));
        out.extend(self.wear.map(|v| format!("耐久 {v}%")));
        out.extend(self.free.map(|v| format!("背包剩 {v} 格")));
        out.join("　")
    }

    /// 要提醒的事，重要的在前。`a` 決定哪些會自己跳出來；關掉的還是列在頁面上
    pub fn notes(&self, a: &Auto) -> Vec<Note> {
        let mut out = Vec::new();
        let mut add = |kind, mut pop: Vec<String>, head: String, tip: String| {
            let on = match kind {
                Kind::LevelUp | Kind::Spec | Kind::Talent => a.level,
                Kind::Wear => a.wear,
                Kind::Bag => a.bag,
                Kind::Better => a.better,
            };
            if !on {
                pop.clear();
            }
            out.push(Note { kind, head, tip, pop });
        };
        let (wear_at, bag_at) = (u32::from(a.wear_at), u32::from(a.bag_at));
        let worn = |v| if v <= wear_at { vec!["wear".to_owned()] } else { vec![] };
        if self.up_to > 0 && self.up_to == self.level {
            if self.learned.is_empty() {
                add(Kind::LevelUp, vec![], format!("升到 {} 級了", self.level), "這一級沒有新的技能要放".into());
            } else {
                add(Kind::LevelUp, vec![format!("up{}", self.level)], format!("升到 {} 級，學會「{}」", self.level, self.learned.join("」「")), String::new());
            }
        }
        if self.no_spec {
            add(Kind::Spec, vec!["spec".into()], "可以選專精了".into(), "按 N（遊戲預設）打開天賦視窗選一個，選好再重新套用循環".into());
        }
        match self.wear {
            Some(0) => add(Kind::Wear, vec!["wear0".into()], format!("裝備壞了：{}", self.wear_slot), "壞掉的裝備沒有作用，找會修理的商人，按「全部修理」".into()),
            Some(v @ 1..=20) => add(Kind::Wear, worn(v), format!("裝備快壞了：{}只剩 {v}%", self.wear_slot), "找會修理的商人，按「全部修理」".into()),
            Some(v) if v <= wear_at.max(40) => add(Kind::Wear, worn(v), format!("裝備耐久剩 {v}%：{}", self.wear_slot), "還不急，回城時順便修理".into()),
            _ => {}
        }
        if let Some(n) = self.free.filter(|n| *n <= bag_at.max(5)) {
            let tip = match (self.junk, n) {
                (0, 0) => "撿不到新東西了，找商人賣掉用不到的".into(),
                (0, _) => "找商人賣掉用不到的".into(),
                (j, _) => format!("有 {j} 件灰色物品沒有用處，可以直接賣給商人"),
            };
            let pop = match n {
                0 => vec!["bag0".into()],
                n if n <= bag_at => vec!["bag".into()],
                _ => vec![],
            };
            add(Kind::Bag, pop, if n == 0 { "背包滿了".into() } else { format!("背包只剩 {n} 格") }, tip);
        }
        let from = |b: &Better| if b.old == 0 { format!("{}現在沒穿，這件裝等 {}", b.slot, b.level) } else { format!("{}裝等 {} 換成 {}", b.slot, b.old, b.level) };
        let ids = self.better.iter().map(|b| format!("item{}{}", b.name, b.level)).collect();
        match self.better.as_slice() {
            [] => {}
            [b] => add(Kind::Better, ids, format!("背包有更好的裝備：{}", b.name), format!("{}；打開背包，在上面按右鍵就會換上", from(b))),
            all => add(
                Kind::Better,
                ids,
                format!("背包有 {} 件更好的裝備", all.len()),
                format!("{}：在背包裡按右鍵換上", all.iter().map(|b| format!("{}「{}」", b.slot, b.name)).collect::<Vec<_>>().join("、")),
            ),
        }
        if self.points > 0 {
            add(Kind::Talent, vec!["talent".into()], format!("有 {} 點天賦還沒用", self.points), "按 N（遊戲預設）打開天賦視窗，點完按「套用變更」".into());
        }
        out
    }
}

#[derive(Default)]
struct Inner {
    /// 要不要自己跳出來
    on: bool,
    auto: Auto,
    status: Option<Status>,
    /// 上一份狀態裡正在提醒的事
    active: HashSet<String>,
    told: HashMap<String, Instant>,
    pops: u64,
    /// 還沒說出來的提醒
    said: Vec<String>,
    guide: Option<Instant>,
}

impl Inner {
    fn take(&mut self, s: Status, now: Instant) {
        let notes = s.notes(&self.auto);
        let ids: HashSet<String> = notes.iter().flat_map(|n| n.pop.iter().cloned()).collect();
        // 主控台剛開或換了角色：升級是之前的事，不用再跳
        if self.status.as_ref().is_none_or(|o| o.name != s.name) {
            self.active = ids.iter().filter(|i| i.starts_with("up")).cloned().collect();
            self.told.clear();
        }
        let fresh: Vec<&String> = ids.difference(&self.active).filter(|i| self.told.get(*i).is_none_or(|t| now.duration_since(*t) >= AGAIN)).collect();
        if !fresh.is_empty() {
            // 沒有要跳出來也可能要用說的
            self.said.extend(notes.iter().filter(|n| n.pop.iter().any(|p| fresh.contains(&p))).map(|n| n.head.clone()));
            let extra = self.said.len().saturating_sub(5);
            self.said.drain(..extra);
            for i in fresh {
                self.told.insert(i.clone(), now);
            }
            self.pops += u64::from(self.on);
        }
        self.active = ids;
        self.status = Some(s);
    }
}

/// 收色塊的執行緒、S31 控制台的執行緒與介面共用
#[derive(Clone, Default)]
pub struct Reminders {
    inner: Arc<Mutex<Inner>>,
    /// 同一份狀態也拿來算練等進度
    pub progress: crate::progress::Progress,
}

impl Reminders {
    fn with<T: Default>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        self.inner.lock().map(|mut s| f(&mut s)).unwrap_or_default()
    }

    pub fn set_on(&self, on: bool, auto: Auto) {
        self.with(|s| (s.on, s.auto) = (on, auto));
    }

    /// 收到一筆色塊；是角色狀態就收下並回傳 true
    pub fn feed(&self, raw: &str) -> bool {
        let Some(s) = Status::parse(raw) else { return raw.starts_with("0\u{1f}6\u{1f}") };
        self.progress.take(&s);
        self.with(|i| i.take(s, Instant::now()));
        true
    }

    pub fn status(&self) -> Option<Status> {
        self.with(|s| s.status.clone())
    }

    /// 到現在有過幾次值得跳出來的事
    pub fn pops(&self) -> u64 {
        self.with(|s| s.pops)
    }

    /// 上次拿過之後，新發生的提醒
    pub fn take_said(&self) -> Vec<String> {
        self.with(|s| std::mem::take(&mut s.said))
    }

    /// 使用者剛在 S31 上打開或翻看攻略
    pub fn reading_guide(&self) {
        self.with(|s| s.guide = Some(Instant::now()));
    }

    pub fn guide_quiet(&self) -> bool {
        self.with(|s| s.guide.is_none_or(|t| t.elapsed() >= READING))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 名字、等級、經驗、耐久、欄位、空格、總格、灰色、天賦、沒專精、升到、學會、裝備
    fn raw(f: [&str; 13]) -> String {
        format!("0\u{1f}6\u{1f}{}", f.join("\u{1f}"))
    }

    const CALM: [&str; 13] = ["測試", "5", "40", "90", "腳", "20", "36", "0", "0", "0", "0", "", ""];

    fn with(change: &[(usize, &'static str)]) -> String {
        let mut f = CALM;
        for (i, v) in change {
            f[*i] = v;
        }
        raw(f)
    }

    #[test]
    fn reads_what_the_addon_sends() {
        let s = Status::parse(&with(&[(10, "5"), (11, "腳踢\u{1e}影襲"), (12, "新皮帽\u{1e}頭部\u{1e}9\u{1e}0\u{1e}好匕首\u{1e}主手\u{1e}12\u{1e}5")])).unwrap();
        assert_eq!((s.level, s.xp, s.wear, s.free), (5, Some(40), Some(90), Some(20)));
        assert_eq!(s.learned, ["腳踢", "影襲"]);
        assert_eq!(s.better[1], Better { name: "好匕首".into(), slot: "主手".into(), level: 12, old: 5 });
        assert_eq!(s.line(), "測試　5 級　經驗 40%　耐久 90%　背包剩 20 格");
        let heads: Vec<_> = s.notes(&Auto::default()).into_iter().map(|n| n.head).collect();
        assert_eq!(heads, ["升到 5 級，學會「腳踢」「影襲」", "背包有 2 件更好的裝備"]);
        assert!(Status::parse("0\u{1f}5\u{1f}1").is_none(), "任務清單");
        assert!(Status::parse("123\u{1f}1\u{1f}任務").is_none());
    }

    #[test]
    fn blanks_are_never_a_warning() {
        let s = Status::parse(&with(&[(2, ""), (3, ""), (4, ""), (5, ""), (6, ""), (7, "")])).unwrap();
        assert!(s.notes(&Auto::default()).is_empty());
        assert_eq!(s.line(), "測試　5 級");
        assert_eq!(s.money, None);
        assert_eq!(Status::parse(&(with(&[]) + "\u{1f}12345")).unwrap().money, Some(12345));
    }

    #[test]
    fn says_what_to_do() {
        let head = |c: &[(usize, &'static str)]| Status::parse(&with(c)).unwrap().notes(&Auto::default()).first().map(|n| (n.head.clone(), n.tip.clone(), !n.pop.is_empty()));
        assert_eq!(head(&[]), None);
        assert_eq!(head(&[(3, "15")]).unwrap().0, "裝備快壞了：腳只剩 15%");
        assert!(!head(&[(3, "35")]).unwrap().2, "還早，不用跳出來");
        let (h, tip, pop) = head(&[(5, "0"), (7, "4")]).unwrap();
        assert!(h == "背包滿了" && tip.contains("4 件灰色") && pop);
        assert_eq!(head(&[(9, "1")]).unwrap().0, "可以選專精了");
        assert!(head(&[(12, "新皮帽\u{1e}頭部\u{1e}9\u{1e}0")]).unwrap().1.contains("沒穿"));
        assert!(!head(&[(10, "5")]).unwrap().2, "沒有新技能就不跳");
    }

    #[test]
    fn only_what_was_asked_for_pops() {
        let pops = |c: &[(usize, &'static str)], a: Auto| Status::parse(&with(c)).unwrap().notes(&a).iter().filter(|n| !n.pop.is_empty()).count();
        let d = Auto::default();
        assert_eq!((pops(&[(3, "45")], d), pops(&[(3, "45")], Auto { wear_at: 50, ..d })), (0, 1));
        assert_eq!((pops(&[(3, "15")], d), pops(&[(3, "15")], Auto { wear_at: 10, ..d })), (1, 0));
        assert_eq!((pops(&[(5, "8")], d), pops(&[(5, "8")], Auto { bag_at: 10, ..d })), (0, 1));
        assert_eq!((pops(&[(5, "1")], Auto { bag_at: 0, ..d }), pops(&[(5, "0")], Auto { bag_at: 0, ..d })), (0, 1));
        let all: &[(usize, &'static str)] = &[(3, "0"), (5, "0"), (8, "1"), (12, "甲\u{1e}頭部\u{1e}9\u{1e}0")];
        assert_eq!(pops(all, d), 4);
        let off = Auto { level: false, better: false, wear: false, bag: false, ..d };
        assert_eq!(pops(all, off), 0);
        assert_eq!(Status::parse(&with(all)).unwrap().notes(&off).len(), 4, "頁面上還是列得到");
    }

    #[test]
    fn each_thing_pops_once() {
        let t = Instant::now();
        let mut s = Inner { on: true, ..Default::default() };
        let mut see = |c: &[(usize, &'static str)], secs: u64| {
            let before = s.pops;
            s.take(Status::parse(&with(c)).unwrap(), t + Duration::from_secs(secs));
            s.pops > before
        };
        assert!(!see(&[(10, "5"), (11, "腳踢")], 0), "主控台打開前升的級");
        assert!(see(&[(1, "6"), (10, "6"), (11, "影襲")], 1));
        assert!(!see(&[(1, "6"), (10, "6"), (11, "影襲\u{1e}腳踢")], 2), "晚一點補上的技能");
        assert!(see(&[(5, "0")], 3));
        assert!(!see(&[], 4));
        assert!(!see(&[(5, "0")], 5), "剛說過");
        assert!(!see(&[], 6));
        assert!(see(&[(5, "0")], 700));
        assert!(see(&[(5, "0"), (12, "甲\u{1e}頭部\u{1e}9\u{1e}0")], 701));
        assert!(!see(&[(5, "0"), (12, "甲\u{1e}頭部\u{1e}9\u{1e}0")], 702));
        assert!(see(&[(0, "別人"), (3, "0")], 703), "換了角色，裝備壞了要說");
        assert_eq!(s.said, ["升到 6 級，學會「影襲」", "背包滿了", "背包滿了", "背包有更好的裝備：甲", "裝備壞了：腳"], "舊的不重複");
        s.said.clear();
        s.on = false;
        let n = s.pops;
        s.take(Status::parse(&with(&[(0, "別人"), (5, "0")])).unwrap(), t + Duration::from_secs(704));
        assert_eq!(s.pops, n);
        assert_eq!(s.said, ["背包滿了"], "不跳出來還是可以說");
    }
}
