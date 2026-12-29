//! 升級解任務路線：照種族、職業、陣營排好每一段要去哪裡，每個任務要不要接、為什麼。
//!
//! 路線由 `tools/quest_routes.py` 算好，放在攻略資料夾的 `quest_routes.json`（只留在這台電腦與配對過的手機）。
//! 「一定要接／建議不接」是從任務的前後關係推出來的，不是官方說法，畫面上要寫明。
//! 手機端 `QuestRoute.kt` 是同一套算法，兩邊用 `route_case.json` 核對。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// 多久看一次路線檔有沒有改
const LOOK: Duration = Duration::from_secs(60);
pub const FILE: &str = "quest_routes.json";
/// 開盟友種族那一段
const ALLY: &str = "ALLY";

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Take {
    Skip,
    Along,
    Must,
}

impl Take {
    fn of(n: u8) -> Self {
        match n {
            2 => Self::Must,
            1 => Self::Along,
            _ => Self::Skip,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Must => "一定要接",
            Self::Along => "順路就接",
            Self::Skip => "建議不接",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Only {
    c: Vec<String>,
    r: Vec<String>,
    /// A 或 H；空的＝兩邊都可以
    s: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Race {
    pub id: String,
    pub n: String,
    /// A 聯盟、H 部落、N 兩邊都有
    pub s: String,
    intro: HashMap<String, Vec<String>>,
    /// 從 10 級開始
    pub ten: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Era {
    pub id: String,
    pub n: String,
    pub tip: String,
    #[serde(rename = "A")]
    a: Vec<String>,
    #[serde(rename = "H")]
    h: Vec<String>,
}

/// 一段；`q` 每一筆是（任務, 0 不接 1 順路 2 必接, 第幾個理由, 理由提到的任務, 只有誰能接）
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Guide {
    pub n: String,
    pub lv: Option<(i64, i64)>,
    pub tip: String,
    q: Vec<(u32, u8, usize, u32, usize)>,
    /// 同一個任務的別的版本 → 第一個版本；接到哪個做哪個，只列一次
    alt: HashMap<u32, u32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Routes {
    why: Vec<String>,
    only: Vec<Only>,
    pub races: Vec<Race>,
    start: HashMap<String, Vec<String>>,
    exile: HashMap<String, Vec<String>>,
    pub eras: Vec<Era>,
    halls: HashMap<String, String>,
    tww: Vec<String>,
    mn: Vec<String>,
    later: HashMap<String, Vec<String>>,
    pub guides: HashMap<String, Guide>,
    names: HashMap<u32, String>,
    /// 任務在哪幾段的第幾個
    #[serde(skip)]
    at: HashMap<u32, Vec<(String, usize)>>,
}

/// 哪個角色；沒選過的欄位是空的
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Me {
    pub class: String,
    pub level: i64,
    pub save: Save,
}

/// 每個角色記住的
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Save {
    pub race: String,
    /// A 或 H；空的＝還沒選種族
    pub side: String,
    pub era: String,
    /// 一般種族改走種族自己的新手區；沒勾就是放逐之境
    pub home: bool,
    /// 主控台開著的時候交掉的任務
    pub done: BTreeSet<u32>,
}

/// 路線上的一段屬於哪個階段
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Group {
    Start,
    Era,
    War,
    Midnight,
    Later,
}

impl Group {
    #[cfg(test)]
    const ALL: [Self; 5] = [Self::Start, Self::Era, Self::War, Self::Midnight, Self::Later];

    fn of_level(level: i64) -> Self {
        match level {
            ..10 => Self::Start,
            10..70 => Self::Era,
            70..80 => Self::War,
            80..90 => Self::Midnight,
            _ => Self::Later,
        }
    }

    pub fn levels(self) -> &'static str {
        ["1 到 10 級", "10 到 70 級", "70 到 80 級", "80 到 90 級", "滿級以後"][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub group: Group,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Todo,
    /// 在身上
    Have,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub name: String,
    pub take: Take,
    pub why: String,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub take: Take,
    pub why: String,
}

impl Verdict {
    /// 「一定要接：地區主線」
    pub fn text(&self) -> String {
        if self.why.is_empty() { self.take.text().to_owned() } else { format!("{}：{}", self.take.text(), self.why) }
    }
}

impl Routes {
    pub fn parse(text: &str) -> Option<Self> {
        let mut r: Self = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let mut keys: Vec<_> = r.guides.keys().cloned().collect();
        keys.sort();
        for k in keys {
            for (i, q) in r.guides[&k].q.iter().enumerate() {
                r.at.entry(q.0).or_default().push((k.clone(), i));
            }
        }
        Some(r)
    }

    pub fn is_empty(&self) -> bool {
        self.guides.is_empty()
    }

    pub fn race(&self, id: &str) -> Option<&Race> {
        self.races.iter().find(|r| r.id == id)
    }

    /// 選好的資料片；沒選就是推薦的第一個
    pub fn era(&self, id: &str) -> Option<&Era> {
        self.eras.iter().find(|e| e.id == id).or(self.eras.first())
    }

    fn fits(&self, only: usize, me: &Me) -> bool {
        let Some(o) = only.checked_sub(1).and_then(|i| self.only.get(i)) else { return true };
        // 不知道職業或種族時先當作可以接
        let ok = |l: &[String], mine: &str| l.is_empty() || mine.is_empty() || l.iter().any(|x| x == mine);
        // 還沒選種族時整條路線照聯盟排，這裡也一樣
        let side = if me.save.side == "H" { "H" } else { "A" };
        ok(&o.c, &me.class) && ok(&o.r, &me.save.race) && (o.s.is_empty() || o.s == side)
    }

    /// 從頭到尾要走的每一段
    pub fn path(&self, me: &Me) -> Vec<Part> {
        let side = if me.save.side == "H" { "H" } else { "A" };
        let race = self.race(&me.save.race);
        let intro = race.and_then(|r| r.intro.get(side));
        let first = self.start.get(&me.class).or_else(|| intro.filter(|_| me.save.home || race.is_some_and(|r| r.ten))).or_else(|| self.exile.get(side));
        let mut era: Vec<String> = Vec::new();
        if let Some(e) = self.era(&me.save.era) {
            era.clone_from(if side == "H" { &e.h } else { &e.a });
            if let Some(hall) = self.halls.get(&me.class).filter(|_| e.id == "legion") {
                era.insert(era.len().min(1), hall.clone());
            }
        }
        let ally = [ALLY.to_owned()];
        let all: [(Group, &[String]); 6] = [
            (Group::Start, first.map_or(&[], Vec::as_slice)),
            (Group::Era, &era),
            (Group::War, &self.tww),
            (Group::Midnight, &self.mn),
            (Group::Later, self.later.get(side).map_or(&[], Vec::as_slice)),
            (Group::Later, &ally),
        ];
        all.iter().flat_map(|(g, l)| l.iter().filter(|k| self.guides.contains_key(*k)).map(|k| Part { group: *g, key: k.clone() })).collect()
    }

    fn why(&self, i: usize, about: u32) -> String {
        self.why.get(i).map_or(String::new(), |w| w.replace('%', self.names.get(&about).map_or("後面的任務", String::as_str)))
    }

    /// 一段裡我能接的任務，照順序
    pub fn items(&self, key: &str, me: &Me, have: &[u32]) -> Vec<Item> {
        let Some(g) = self.guides.get(key) else { return Vec::new() };
        let mut out: Vec<Item> = Vec::new();
        // 第一個版本 →（在第幾列, 還有幾個名稱不同的版本）
        let mut at: HashMap<u32, (usize, usize)> = HashMap::new();
        for &(id, take, why, about, _) in g.q.iter().filter(|q| self.fits(q.4, me)) {
            let new = Item {
                id,
                name: self.names.get(&id).cloned().unwrap_or_else(|| format!("任務 {id}")),
                take: Take::of(take),
                why: self.why(why, about),
                state: if have.contains(&id) { State::Have } else if me.save.done.contains(&id) { State::Done } else { State::Todo },
            };
            let first = g.alt.get(&id).copied().unwrap_or(id);
            let Some((i, others)) = at.get_mut(&first) else {
                at.insert(first, (out.len(), 0));
                out.push(new);
                continue;
            };
            let old = &mut out[*i];
            *others += usize::from(new.name != old.name);
            let better = new.take > old.take;
            if new.state != State::Todo && old.state != State::Have {
                (old.id, old.name, old.state) = (new.id, new.name, new.state);
            }
            if better {
                (old.take, old.why) = (new.take, new.why);
            }
        }
        for (i, others) in at.into_values().filter(|x| x.1 > 0) {
            if out[i].state == State::Todo {
                out[i].name += &format!("（或另外 {others} 個的其中一個）");
            }
        }
        out
    }

    /// 接下來先做哪一個：身上的先，再來是做過的後面第一個該接的
    pub fn next(items: &[Item]) -> Option<usize> {
        let want = |i: &Item| i.take > Take::Skip && i.state != State::Done;
        items.iter().position(|i| i.state == State::Have && want(i)).or_else(|| {
            let from = items.iter().rposition(|i| i.state == State::Done).map_or(0, |i| i + 1);
            items.iter().skip(from).position(want).map(|i| i + from)
        })
    }

    /// 現在在第幾段：身上任務最多的那一段；都對不上就看等級，挑還沒做完的
    pub fn now(&self, me: &Me, have: &[u32]) -> usize {
        let path = self.path(me);
        let count = |p: &Part| have.iter().filter(|id| self.at.get(id).is_some_and(|l| l.iter().any(|(k, _)| *k == p.key))).count();
        let best = path.iter().enumerate().map(|(i, p)| (count(p), i)).filter(|x| x.0 > 0).max_by_key(|x| (x.0, std::cmp::Reverse(x.1)));
        if let Some((_, i)) = best {
            return i;
        }
        let group = Group::of_level(me.level);
        let left = |p: &Part| {
            let l = self.items(&p.key, me, &[]);
            let last = l.iter().rposition(|i| i.take == Take::Must).map_or(0, |i| i + 1);
            l.iter().take(last).any(|i| i.take == Take::Must && i.state != State::Done)
        };
        let mine: Vec<usize> = path.iter().enumerate().filter(|(_, p)| p.group == group).map(|x| x.0).collect();
        // 中間沒開主控台就不知道做過哪些，所以從做過的最後面那一段開始找
        let from = mine.iter().rposition(|i| self.items(&path[*i].key, me, &[]).iter().any(|x| x.state == State::Done)).unwrap_or(0);
        mine[from.min(mine.len())..].iter().copied().find(|i| left(&path[*i])).or(mine.first().copied()).unwrap_or(0)
    }

    /// 這個任務要不要接；路線上沒有的是 None。給了角色就先看他自己的路線
    pub fn verdict(&self, id: u32, me: Option<&Me>) -> Option<Verdict> {
        let l = self.at.get(&id)?;
        let path = me.map(|m| self.path(m));
        let rank = |k: &str| path.as_ref().is_some_and(|p| p.iter().any(|x| x.key == *k));
        let mut best: Option<(bool, u8, usize, u32)> = None;
        for (k, i) in l {
            let &(_, take, why, about, _) = &self.guides[k].q[*i];
            let new = (rank(k), take, why, about);
            if best.is_none_or(|b| (new.0, new.1) > (b.0, b.1)) {
                best = Some(new);
            }
        }
        best.map(|(_, take, why, about)| Verdict { take: Take::of(take), why: self.why(why, about) })
    }
}

#[derive(Default)]
struct Inner {
    file: PathBuf,
    file_at: Option<SystemTime>,
    looked: Option<Instant>,
    routes: Arc<Routes>,
    path: Option<PathBuf>,
    people: BTreeMap<String, Save>,
    /// 現在這個角色，攻略頁上的「要不要接」先看他的路線
    now: Option<(Me, String, Vec<u32>)>,
    version: u64,
}

/// 收色塊的執行緒、S31 頁面、手機共用
#[derive(Clone, Default)]
pub struct RouteBook(Arc<Mutex<Inner>>);

impl RouteBook {
    /// 讀回每個角色的選擇；沒叫這個就只記在記憶體裡（測試與截圖用）
    pub fn load(&self) {
        let path = crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("quest_route.json"));
        if let Ok(mut i) = self.0.lock() {
            i.file = crate::quest_data::dir().join(FILE);
            i.people = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            i.path = path;
            i.version += 1;
        }
    }

    pub fn routes(&self) -> Arc<Routes> {
        let Ok(mut i) = self.0.lock() else { return Arc::default() };
        if !i.file.as_os_str().is_empty() && i.looked.is_none_or(|t| t.elapsed() > LOOK) {
            i.looked = Some(Instant::now());
            let at = std::fs::metadata(&i.file).and_then(|m| m.modified()).ok();
            if at != i.file_at {
                // 正在寫的檔案讀不懂時留著舊的，下次再看
                if let Some(r) = std::fs::read_to_string(&i.file).ok().and_then(|t| Routes::parse(&t)) {
                    (i.routes, i.file_at) = (Arc::new(r), at);
                    i.version += 1;
                }
            }
        }
        Arc::clone(&i.routes)
    }

    pub fn version(&self) -> u64 {
        self.0.lock().map_or(0, |i| i.version)
    }

    pub fn save(&self, who: &str) -> Save {
        self.0.lock().ok().and_then(|i| i.people.get(who).cloned()).unwrap_or_default()
    }

    pub fn edit(&self, who: &str, f: impl FnOnce(&mut Save)) {
        let Ok(mut i) = self.0.lock() else { return };
        if who.is_empty() {
            return;
        }
        let s = i.people.entry(who.to_owned()).or_default();
        let old = s.clone();
        f(s);
        if *s == old {
            return;
        }
        i.version += 1;
        if let (Some(p), Ok(t)) = (&i.path, serde_json::to_vec(&i.people)) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }

    /// 專精、身上的任務是要給手機的
    pub fn set_now(&self, me: &Me, spec: &str, have: Vec<u32>) {
        let new = Some((me.clone(), spec.to_owned(), have));
        if let Ok(mut i) = self.0.lock() {
            if i.now != new {
                i.now = new;
                i.version += 1;
            }
        }
    }

    /// 給手機的：這個角色是誰、選了什麼、身上有什麼
    pub fn now_json(&self) -> Value {
        self.0.lock().ok().and_then(|i| i.now.as_ref().map(|(m, s, h)| me_json(m, s, h))).unwrap_or(Value::Null)
    }

    /// 現在這個角色要不要接這個任務
    pub fn say(&self, id: u32) -> Option<Verdict> {
        let r = self.routes();
        let now = self.0.lock().ok().and_then(|i| i.now.as_ref().map(|n| n.0.clone()));
        r.verdict(id, now.as_ref())
    }

    /// 交掉一個任務
    pub fn done(&self, who: &str, id: u32) {
        self.edit(who, |s| {
            s.done.insert(id);
        });
    }

    /// 截圖與測試用，內容是編的
    pub fn sample(&self, who: &str) {
        if let Ok(mut i) = self.0.lock() {
            i.routes = Arc::new(sample());
            i.people.insert(who.to_owned(), Save { race: "human".into(), side: "A".into(), done: [11, 12, 21, 22].into(), ..Default::default() });
            i.version += 1;
        }
    }
}

/// 全部任務攻略頁共用的一份；測試時沒有資料
pub fn shared() -> &'static RouteBook {
    static BOOK: OnceLock<RouteBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        let b = RouteBook::default();
        if !cfg!(test) && crate::ui_snapshot::snapshot_dir().is_none() {
            b.load();
        }
        b
    })
}

fn me_json(me: &Me, spec: &str, have: &[u32]) -> Value {
    json!({ "class": me.class, "spec": spec, "lv": me.level, "race": me.save.race, "side": me.save.side, "era": me.save.era, "home": me.save.home, "done": me.save.done, "have": have })
}

pub fn sample() -> Routes {
    Routes::parse(include_str!("../data/route_sample.json")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me(class: &str, level: i64, race: &str, side: &str, era: &str) -> Me {
        Me { class: class.into(), level, save: Save { race: race.into(), side: side.into(), era: era.into(), ..Default::default() } }
    }

    fn keys(r: &Routes, m: &Me) -> Vec<String> {
        r.path(m).into_iter().map(|p| p.key).collect()
    }

    #[test]
    fn everyone_gets_their_own_way() {
        let r = sample();
        let end = ["TW1", "TW2", "MN1", "MN2", "LAST", "ALLY"];
        let with = |a: &[&str]| a.iter().chain(&end).map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(keys(&r, &me("rogue", 1, "", "", "")), with(&["A/EX", "DF1", "DF2"]));
        assert_eq!(keys(&r, &me("rogue", 1, "human", "A", "legion")), with(&["A/EX", "LE1", "HALL_R", "LE2"]));
        let mut home = me("rogue", 1, "human", "A", "");
        home.save.home = true;
        assert_eq!(keys(&r, &home)[0], "A/HUMAN");
        // 熊貓人兩邊都有、盟友種族和死亡騎士有自己的開頭
        home.save = Save { race: "pandaren".into(), side: "H".into(), home: true, ..Default::default() };
        assert_eq!(keys(&r, &home)[0], "H/ORC");
        assert_eq!(keys(&r, &me("mage", 10, "void_elf", "A", ""))[0], "A/VOID");
        assert_eq!(keys(&r, &me("death_knight", 8, "void_elf", "A", ""))[0], "DK");
    }

    #[test]
    fn knows_where_i_am() {
        let r = sample();
        let mut m = me("rogue", 23, "human", "A", "");
        assert_eq!((r.now(&m, &[]), r.now(&m, &[72, 73, 61]), r.now(&m, &[999])), (1, 2, 1));
        assert_eq!((r.now(&me("rogue", 72, "", "", ""), &[]), r.now(&me("rogue", 90, "", "", ""), &[])), (3, 7));
        // 前面沒記到的不管，從做過的最後一段接著走
        m.save.done = [71, 74].into();
        assert_eq!(r.now(&m, &[]), 2);
        m.save.done = [61, 64, 65, 68, 69, 22].into();
        assert_eq!(r.now(&m, &[]), 2);
        let l = r.items("DF1", &m, &[62]);
        assert_eq!(Routes::next(&l), None);
        let l = r.items("DF2", &m, &[]);
        assert_eq!(Routes::next(&l), Some(0));
        m.save.done = [71].into();
        assert_eq!(Routes::next(&r.items("DF2", &m, &[])), Some(1));
        assert_eq!(Routes::next(&r.items("DF2", &m, &[73, 74])), Some(3));
    }

    #[test]
    fn says_take_it_or_leave_it() {
        let r = sample();
        let m = me("rogue", 23, "a0", "A", "");
        // 只有法師、只有人類和獸人能接的不列
        let l = r.items("DF1", &m, &[]);
        assert!(l.iter().all(|i| i.id != 62 && i.id != 66) && l.len() == 9);
        assert_eq!(r.items("DF1", &me("mage", 23, "human", "A", ""), &[]).len(), 11);
        // 只有部落能接的
        let five = |side| r.items("TW2", &me("rogue", 72, "", side, ""), &[]).iter().any(|i| i.id == 125);
        assert_eq!((five("A"), five("H"), five("")), (false, true, false));
        assert_eq!(l[2], Item { id: 64, name: "海岸任務四".into(), take: Take::Must, why: "做完才能接主線「海岸任務四」".into(), state: State::Todo });
        assert_eq!(r.verdict(63, None).unwrap().text(), "建議不接：支線，後面沒有主線要靠它");
        // 同一個任務在別段是必接；自己的路線有就看自己的
        assert_eq!(r.verdict(22, None).unwrap().take, Take::Must);
        let mut home = me("rogue", 5, "human", "A", "legion");
        home.save.home = true;
        assert_eq!(r.verdict(22, Some(&home)).unwrap().take, Take::Along);
        assert!(r.verdict(999, None).is_none());
    }

    /// 同一個任務有好幾個版本時只列一次，接到哪個就算哪個
    #[test]
    fn versions_of_one_quest_are_one_row() {
        let r = sample();
        let mut m = me("rogue", 90, "", "", "");
        let l = r.items("LAST", &m, &[]);
        assert_eq!(l[4..].iter().map(|i| (i.id, i.name.as_str())).collect::<Vec<_>>(), [(155, "終章任務五"), (157, "終章任務六甲（或另外 2 個的其中一個）")]);
        m.save.done = [156].into();
        let l = r.items("LAST", &m, &[158]);
        assert_eq!(l[4..].iter().map(|i| (i.id, i.name.as_str(), i.state)).collect::<Vec<_>>(), [(156, "終章任務五", State::Done), (158, "終章任務六乙", State::Have)]);
    }

    #[test]
    fn remembers_each_character() {
        let b = RouteBook::default();
        b.sample("甲");
        let v = b.version();
        b.done("乙", 5);
        b.done("乙", 5);
        b.edit("", |s| s.home = true);
        assert_eq!((b.version(), b.save("乙").done.len(), b.save("甲").race.as_str(), b.save("")), (v + 1, 1, "human", Save::default()));
        assert!(!b.routes().is_empty() && Routes::default().path(&Me::default()).is_empty());
    }

    /// 手機的算法要和這裡一樣；改了算法用 UPDATE_ROUTE_CASE=1 重做樣本
    #[test]
    fn the_phone_uses_the_same_numbers() {
        let r = sample();
        let mut cases = Vec::new();
        for (class, level, race, side, era, home, done, have) in [
            ("rogue", 5, "", "", "", false, vec![], vec![]),
            ("rogue", 23, "human", "A", "legion", true, vec![21, 22, 81], vec![]),
            ("mage", 45, "pandaren", "H", "", true, vec![61, 62, 64], vec![72, 999]),
            ("death_knight", 75, "void_elf", "A", "bfa", false, vec![111, 114, 115], vec![]),
            ("evoker", 90, "orc", "H", "nope", false, vec![], vec![163]),
            ("rogue", 90, "", "", "", false, vec![], vec![]),
            ("rogue", 75, "orc", "H", "", false, vec![], vec![121]),
            ("rogue", 75, "human", "A", "", false, vec![], vec![121]),
            ("rogue", 90, "", "", "", false, vec![155], vec![156, 159]),
        ] {
            let m = Me { class: class.into(), level, save: Save { race: race.into(), side: side.into(), era: era.into(), home, done: done.into_iter().collect() } };
            let path = r.path(&m);
            let now = r.now(&m, &have);
            let items = r.items(&path[now].key, &m, &have);
            let rows: Vec<_> = items.iter().map(|i| json!([i.id, i.name, i.take as u8, i.why, i.state as u8])).collect();
            let say: Vec<_> = [22, 62, 63, 104].iter().map(|id| r.verdict(*id, Some(&m)).map(|v| v.text())).collect();
            cases.push(json!({ "me": me_json(&m, "x", &have), "path": path.iter().map(|p| json!([p.group as u8, p.key])).collect::<Vec<_>>(), "now": now, "items": rows, "next": Routes::next(&items), "say": say }));
        }
        let sample: Value = serde_json::from_str(include_str!("../data/route_sample.json")).unwrap();
        let now = json!({ "routes": sample, "cases": cases });
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../android-panel/app/src/test/resources/route_case.json");
        if std::env::var_os("UPDATE_ROUTE_CASE").is_some() {
            std::fs::write(&file, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
        }
        let old: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(old == now, "手機的樣本要更新");
    }

    /// 每個種族、職業、資料片都排得出路，必接任務的理由講得清楚
    #[test]
    #[ignore = "要有 D:\\WoW-Quest-Guides\\s31\\quest_routes.json"]
    fn real_routes_cover_everyone() {
        let r = Routes::parse(&std::fs::read_to_string(crate::quest_data::dir().join(FILE)).unwrap()).unwrap();
        let mut n = 0;
        for race in &r.races {
            for side in ["A", "H"].into_iter().filter(|s| race.s == "N" || race.s == *s) {
                for class in crate::lessons::CLASSES {
                    for era in &r.eras {
                        for home in [false, true] {
                            let m = Me { class: class.into(), level: 1, save: Save { race: race.id.clone(), side: side.into(), era: era.id.clone(), home, ..Default::default() } };
                            let p = r.path(&m);
                            for g in Group::ALL {
                                assert!(p.iter().any(|x| x.group == g), "{} {class} {} {g:?}", race.n, era.n);
                            }
                            for x in p.iter().filter(|x| x.group != Group::Later) {
                                let l = r.items(&x.key, &m, &[]);
                                assert!(!l.is_empty(), "{} {class} {}", race.n, x.key);
                                assert!(l.iter().all(|i| !i.name.is_empty() && !i.why.contains('%') && !i.why.contains("後面的任務")), "{}", x.key);
                            }
                            n += 1;
                        }
                    }
                }
            }
        }
        println!("{n} 種組合都有路");
    }
}
