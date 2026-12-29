//! 技能怎麼按：每個專精從 1 級到滿級，幾級學到什麼、先按哪一個、為什麼。
//!
//! 順序和主控台實際排的鍵同一個來源（`class_logic::zone_plan`），所以教的和自動按的一樣。

use crate::class_logic::{self as cl, Ctx};
use crate::talent_guide as tg;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

pub const CLASSES: [&str; 13] = ["warrior", "paladin", "hunter", "rogue", "priest", "death_knight", "shaman", "mage", "warlock", "monk", "druid", "demon_hunter", "evoker"];

/// 一招：標準鍵位的哪一鍵、名稱、什麼時候按、是不是這一級才學會
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Move {
    #[serde(rename = "k")]
    pub key: String,
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "w")]
    pub why: String,
    #[serde(rename = "f")]
    pub fresh: bool,
}

/// 從 `from` 級到 `to` 級都一樣；三份清單都是前面的先按
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stage {
    pub from: i64,
    pub to: i64,
    /// 打怪（一隻）；補師是「沒人掉血時」
    pub one: Vec<Move>,
    /// 補血；只有補師有
    pub heal: Vec<Move>,
    /// 怪很多才用
    pub many: Vec<Move>,
    /// 打斷、保命、控場、趕路
    pub safe: Vec<Move>,
    /// 這幾級要注意的
    pub tip: String,
}

impl Stage {
    pub fn all(&self) -> impl Iterator<Item = &Move> {
        self.one.iter().chain(&self.heal).chain(&self.many).chain(&self.safe)
    }

    /// 這一級才學會的
    pub fn fresh(&self) -> Vec<&Move> {
        self.all().filter(|m| m.fresh).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Lesson {
    pub class: String,
    pub spec: String,
    /// 「狂怒」；職業的名稱是 `job`
    pub name: String,
    pub job: String,
    /// 一句話打法
    pub how: String,
    pub stages: Vec<Stage>,
    /// 滿級的打法：（小標題, 內容）
    pub top: Vec<(String, String)>,
}

impl Lesson {
    /// 這個等級在第幾段
    pub fn at(&self, level: i64) -> usize {
        self.stages.iter().rposition(|s| s.from <= level).unwrap_or(0)
    }
}

/// 為什麼這樣按：（重點, 說明）
pub const WHY: [(&str, &str); 10] = [
    ("左邊的先按", "清單從上到下就是順序：最上面的好了就先按它，還在冷卻才往下按。主控台也是照這個順序。"),
    ("先攢再花", "很多職業有怒氣、連擊點、聖能這類點數。有些招會給點數，有些招花掉點數打很痛；點數快滿就趕快花，滿了再攢就浪費了。"),
    ("冷卻好就用", "要等很久才好的招通常最痛。好了不用，等於少打一次；不確定要不要留，就直接用。"),
    ("亮起來先按", "圖示發亮，代表這一招現在免費或加倍。它會過期，所以先按亮的。"),
    ("讓怪一直扣血", "有些招會讓怪持續扣血。先掛上去，快結束才補；一直重掛是浪費時間。"),
    ("爆發一起開", "加攻擊的大招一起開，然後在那十幾秒內把最痛的招打完。留給精英怪和首領，小怪不用。"),
    ("怪多換招", "三隻以上才用打一整圈的招；只有一兩隻時，單體的招比較痛。"),
    ("看到讀條就打斷", "怪頭上出現讀條，按打斷的招讓牠放不出來。這比多打一下重要。"),
    ("一半血就保命", "不要等快死才按。血剩一半、怪還很多，就先開減傷或回血。"),
    ("常看到的詞", "群怪＝很多隻怪。順劈＝一刀砍到旁邊的怪。瞬發＝不用站著唸就放得出來。讀條＝要站著唸。填充＝別的都不能按時墊一下。亮燈＝圖示發亮。"),
];

/// 新手期的資料只有英文代號
fn starter_why(role: &str) -> Option<&'static str> {
    Some(match role {
        "builder" => "主要的攻擊，好了就按",
        "spender" => "點數夠了就用它花掉",
        "filler" => "別的都不能按時用它",
        "dot" => "先掛上去，讓怪一直扣血",
        "finisher" => "點數攢滿再用，最痛",
        "stealth_opener" => "潛行時用它開打",
        "interrupt" => "怪讀條時打斷",
        "lowhp" => "血少時按",
        "defensive" => "被很多怪打時按，比較不痛",
        "gap_closer" => "離怪遠時用它衝過去",
        "aoe" => "怪很多時用",
        _ => return None,
    })
}

/// 去掉括號裡講版本、鍵號的附註，換成好懂的說法
fn plain(role: &str) -> String {
    let mut out = String::new();
    for part in tg::strip_emoji(role).split_inclusive('）') {
        match part.split_once('（') {
            Some((a, b)) if ["12.", "鍵", "舊稱", "/eab", "→8"].iter().any(|x| b.contains(x)) => out += a,
            _ => out += part,
        }
    }
    for (a, b) in [("CD 到就", "冷卻好就"), ("CD到就", "冷卻好就"), ("CD到／", "冷卻好／"), ("GCD", "公共冷卻"), ("CD", "冷卻"), ("12.1 ", ""), ("DoT", "持續傷害"), ("HoT", "持續補血"), ("AoE", "範圍"), ("斷法", "打斷施法")] {
        out = out.replace(a, b);
    }
    // 英文前後的空格換成中文以後就不要了
    let c: Vec<char> = out.trim().chars().collect();
    let wide = |i: usize| c.get(i).is_some_and(|c| *c > '\u{2E7F}');
    c.iter().enumerate().filter(|(i, x)| **x != ' ' || *i == 0 || !wide(i - 1) || !wide(i + 1)).map(|x| x.1).collect()
}

/// 階段說明裡的鍵號和主控台排的不一樣，只留技能名稱
pub fn no_keys(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("【鍵 ") {
        out += &rest[..i];
        let after = &rest[i + "【鍵 ".len()..];
        let Some(end) = after.find('】') else {
            rest = &rest[i..];
            break;
        };
        out += "「";
        out += after[..end].split_once(' ').map_or("", |x| x.1);
        out += "」";
        rest = &after[end + '】'.len_utf8()..];
    }
    out += rest;
    // 「聖言術：寧（鍵 8）」
    while let Some(i) = out.find("（鍵 ") {
        let Some(n) = out[i..].find('）') else { break };
        out.replace_range(i..i + n + '）'.len_utf8(), "");
    }
    out.replace("「」", "")
}

fn s(v: &cl::Item, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn stage(ctx: &Ctx, class: &str, spec: &str, level: i64) -> Stage {
    let mut out = Stage { from: level, to: level, ..Default::default() };
    for x in cl::zone_plan(ctx, class, spec, level, "retail", None) {
        if x.get("unlock_level").and_then(Value::as_i64).unwrap_or(1) > level {
            continue;
        }
        let (zone, role) = (s(&x, "zone"), s(&x, "role"));
        let list = match (zone.as_str(), role.as_str()) {
            ("macro", _) => continue,
            (_, "defensive" | "gap_closer") => &mut out.safe,
            ("aoe", _) | (_, "aoe") => &mut out.many,
            ("heal", _) => &mut out.heal,
            ("utility", r) if r.contains("爆發") => &mut out.one,
            ("utility" | "tactical", _) => &mut out.safe,
            _ => &mut out.one,
        };
        let why = starter_why(&role).map_or_else(|| plain(&role), str::to_owned);
        let why = match why.as_str() {
            "" => plain(&s(&x, "note")),
            "額外爆發／短冷卻" => "冷卻好就用的大招".to_owned(),
            _ => why,
        };
        list.push(Move { key: s(&x, "key"), name: tg::strip_emoji(&s(&x, "name")), why, fresh: false });
    }
    out
}

/// 全部職業的天賦資料；一個職業只讀一次
pub fn read_class(dir: &Path, class: &str) -> Value {
    tg::load_class_data(dir, class).ok().filter(|(c, _)| c == class).map_or(Value::Null, |x| x.1)
}

pub fn specs(class: &str) -> Vec<(String, String)> {
    cl::data().class_def(class).map_or(Vec::new(), |c| c.specs.iter().map(|s| (s.id.clone(), tg::short_title(&s.name))).collect())
}

pub fn lesson(info: &Value, class: &str, spec: &str) -> Lesson {
    let d = cl::data();
    let ctx = Ctx { data: d, custom_spellbook: json!({}), library: Default::default(), known: HashMap::new() };
    let max = d.max_level_for("retail");
    let first = if cl::is_starter(class, 1) { 1 } else { 10 };
    let mut stages: Vec<Stage> = Vec::new();
    for level in first..=max {
        let mut now = stage(&ctx, class, spec, level);
        if let Some(old) = stages.last_mut() {
            // 剛選專精、鍵上還沒有攻擊技能的那幾級，新手期學的照用
            if now.one.is_empty() {
                now.one = old.one.iter().map(|m| Move { fresh: false, ..m.clone() }).collect();
            }
            let same = |a: &[Move], b: &[Move]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name);
            if same(&old.one, &now.one) && same(&old.heal, &now.heal) && same(&old.many, &now.many) && same(&old.safe, &now.safe) {
                old.to = level;
                continue;
            }
            let known: Vec<_> = old.all().map(|m| m.name.clone()).collect();
            for m in now.one.iter_mut().chain(&mut now.heal).chain(&mut now.many).chain(&mut now.safe) {
                m.fresh = !known.contains(&m.name);
            }
        } else {
            now.one.iter_mut().for_each(|m| m.fresh = true);
        }
        stages.push(now);
    }
    let v = &info["specs"][spec];
    let builds = tg::builds(v);
    let build = builds.iter().find(|b| b.0.starts_with("leveling")).or(builds.first()).map_or(&Value::Null, |b| b.1);
    // 「幾級解鎖什麼」已經算在上面，只留另外寫的提醒
    for g in build["stage_guides"].as_array().into_iter().flatten() {
        let (lv, text) = (g["min_level"].as_i64().unwrap_or(0), g["text"].as_str().unwrap_or_default());
        if lv < 10 || text.contains("可以開始用") {
            continue;
        }
        if let Some(st) = stages.iter_mut().find(|s| s.from <= lv && lv <= s.to) {
            if !st.tip.is_empty() {
                st.tip.push('\n');
            }
            let when = if lv > st.from { format!("{lv} 級起：") } else { String::new() };
            st.tip += &(when + &plain(&no_keys(text)));
        }
    }
    let mut top = Vec::new();
    if let Some(g) = d.rotation_guide(class, spec) {
        for (k, name) in [("rotation", "打一隻"), ("aoe", "打一群"), ("talents", "天賦怎麼點")] {
            if let Some(t) = g.get(k).map(|t| plain(t)).filter(|t| !t.is_empty()) {
                let t = t.trim_start_matches("單體：").trim_start_matches("群怪：").to_owned();
                top.push((name.to_owned(), t));
            }
        }
    }
    let name = d.spec_def(class, spec).map_or(spec.to_owned(), |x| tg::short_title(&x.name));
    let job = d.class_def(class).map_or(class.to_owned(), |x| tg::short_title(&x.name));
    Lesson { class: class.into(), spec: spec.into(), name, job, how: plain(&no_keys(build["one_liner"].as_str().unwrap_or_default())), stages, top }
}

/// 全部職業打包給手機
pub fn pack(dir: &Path) -> Value {
    let all: Vec<Lesson> = CLASSES
        .iter()
        .flat_map(|c| {
            let info = read_class(dir, c);
            specs(c).into_iter().map(move |(id, _)| lesson(&info, c, &id)).collect::<Vec<_>>()
        })
        .collect();
    json!({ "v": 1, "why": WHY, "all": all })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../python")
    }

    #[test]
    fn every_spec_has_a_lesson_for_every_level() {
        let mut n = 0;
        for c in CLASSES {
            let info = read_class(&dir(), c);
            for (id, _) in specs(c) {
                let l = lesson(&info, c, &id);
                assert!(l.stages.len() > 3 && l.stages[0].from == 1 && l.stages.last().unwrap().to == 90, "{c} {id}");
                assert!(l.stages.windows(2).all(|w| w[0].to + 1 == w[1].from) && l.top.len() == 3 && !l.how.is_empty(), "{c} {id}");
                for s in &l.stages {
                    assert!(!s.one.is_empty(), "{c} {id} {} 級沒有招", s.from);
                    for m in s.all() {
                        assert!(!m.why.is_empty() && !m.name.is_empty() && !m.why.contains("鍵 "), "{c} {id} {m:?}");
                        assert!(m.why.chars().count() <= 34, "{} {}", m.name, m.why);
                    }
                }
                for t in l.stages.iter().map(|s| &s.tip).chain(l.top.iter().map(|t| &t.1)).chain([&l.how]) {
                    assert!(!["鍵 ", "CD", "DoT", "/eab", "12.1"].iter().any(|x| t.contains(x)), "{c} {id} {t}");
                }
                n += 1;
            }
        }
        assert_eq!(n, 40);
    }

    #[test]
    fn marks_what_is_new_and_finds_my_level() {
        let l = lesson(&read_class(&dir(), "warrior"), "warrior", "arms");
        let s = &l.stages[l.at(22)];
        assert_eq!((s.from, s.fresh()[0].name.as_str(), s.one[0].name.as_str()), (22, "千鈞潰擊", "斬殺"));
        assert_eq!((l.at(1), l.at(90), l.job.as_str(), l.name.as_str()), (0, l.stages.len() - 1, "戰士", "武器"));
        assert!(l.stages[l.at(15)].many.iter().any(|m| m.name == "旋風斬"));
    }

    #[test]
    fn keeps_only_the_names() {
        assert_eq!(no_keys("先記住【鍵 9 快速治療】單補；聖言術：寧（鍵 8）很快。按【鍵 0】群補"), "先記住「快速治療」單補；聖言術：寧很快。按群補");
        assert_eq!(plain("激流 CD 到就放（12.1 已無）"), "激流冷卻好就放");
    }

    #[test]
    #[ignore = "印出來看"]
    fn show() {
        for c in CLASSES {
            let info = read_class(&dir(), c);
            for (id, _) in specs(c) {
                let l = lesson(&info, c, &id);
                println!("\n=== {} {}（{}）{} 段", l.job, l.name, l.how, l.stages.len());
                for s in &l.stages {
                    let f = |v: &[Move]| v.iter().map(|m| format!("{}{}{}[{}]", m.key, m.name, if m.fresh { "*" } else { "" }, m.why)).collect::<Vec<_>>().join(" > ");
                    println!("{}-{}\n  一隻 {}\n  補血 {}\n  一群 {}\n  保命 {}\n  提醒 {}", s.from, s.to, f(&s.one), f(&s.heal), f(&s.many), f(&s.safe), s.tip);
                }
                println!("{:?}", l.top);
            }
        }
    }
}
