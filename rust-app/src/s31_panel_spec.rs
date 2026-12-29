//! S31 的「專精與天賦」：各專精差在哪、哪個好上手，和選好之後天賦先點哪些。
//!
//! 天賦建議用主控台「天賦指引」同一份資料；已經學會的照遊戲上次重新載入時存的為準。

use super::report::ReportTop;
use super::*;
use crate::spec_help::{of, Ease};
use crate::talent_guide as tg;

/// 天賦一頁列幾個
const EACH: usize = 9;
/// 幾級開放
const OPEN: i64 = 10;

#[derive(Clone, Debug, PartialEq)]
struct Talent {
    name: String,
    /// 幾級點得到、點幾點
    level: i64,
    rank: i64,
    side: &'static str,
    active: bool,
    learned: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Spec {
    id: String,
    name: String,
    best: bool,
    /// 一句話打法
    how: String,
    /// （幾級起, 說明）
    stages: Vec<(i64, String)>,
    talents: Vec<Talent>,
}

/// 一個職業的說明，換職業才重讀
#[derive(Default)]
pub(super) struct Guide {
    class: String,
    specs: Vec<Spec>,
    read: Option<Instant>,
    /// 選了第幾個；None＝正在用的，沒有就是新手推薦的
    pub at: Option<usize>,
    /// 天賦看到第幾頁；None＝從還沒學的開始
    pub page: Option<usize>,
}

fn text(v: &Value) -> String {
    tg::strip_emoji(v.as_str().unwrap_or_default())
}

fn read(data: &Value, id: String, v: &Value, eab: Option<&tg::EabState>) -> Spec {
    let builds = tg::builds(v);
    let build = builds.iter().find(|b| b.0.starts_with("leveling")).or(builds.first()).map_or(&Value::Null, |b| b.1);
    // 遊戲裡是別的專精時，就不說哪些學會了
    let snap = eab.and_then(|e| e.snapshot.as_ref()).filter(|s| tg::describe_snapshot(Some(s), &id, data).usable);
    let hero = tg::hero_tree(data, build).map_or(&Value::Null, |h| &h["nodes"]);
    let mut talents = Vec::new();
    for (key, side, nodes, first) in [("class_points", "左邊", &data["class_tree"]["nodes"], OPEN), ("spec_points", "右邊", &v["nodes"], OPEN), ("hero_points", "中間", hero, tg::hero_unlock_level(data))] {
        for p in build[key].as_array().into_iter().flatten() {
            let Some(n) = nodes.as_array().into_iter().flatten().find(|n| n["id"] == p["id"]) else { continue };
            talents.push(Talent {
                name: text(&n["name"]),
                level: p["at_level"].as_i64().unwrap_or(first),
                rank: p["rank"].as_i64().unwrap_or(1),
                side,
                active: n["type"] == "active",
                learned: tg::is_node_learned(n, snap),
            });
        }
    }
    talents.sort_by_key(|t| t.level);
    let stages = build["stage_guides"].as_array().into_iter().flatten().map(|s| (s["min_level"].as_i64().unwrap_or(0), crate::lessons::no_keys(&text(&s["text"])))).collect();
    Spec { name: tg::short_title(v["short_name"].as_str().or(v["name"].as_str()).unwrap_or(&id)), best: v["recommended"] == true, how: text(&build["one_liner"]), id, stages, talents }
}

impl Guide {
    fn load(&mut self, dir: &std::path::Path, class: &str) {
        // 已學會的會變，過一陣子重看一次
        if self.class == class && self.read.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        if self.class != class {
            (self.at, self.page) = (None, None);
        }
        (self.class, self.read) = (class.to_owned(), Some(Instant::now()));
        self.specs = match tg::load_class_data(dir, class) {
            Ok((cid, data)) if cid == class => {
                let eab = if crate::ui_snapshot::snapshot_dir().is_none() { tg::load_eab_state(class, None).ok() } else { None };
                tg::specs(&data).into_iter().map(|(id, v)| read(&data, id, v, eab.as_ref())).collect()
            }
            _ => Vec::new(),
        };
        // 新手推薦的放最前面
        self.specs.sort_by_key(|s| !s.best);
    }

    /// 正在看哪一個
    fn now(&self, mine: &str) -> Option<(usize, &Spec)> {
        let at = self.at.or_else(|| self.specs.iter().position(|s| s.id == mine)).unwrap_or(0).min(self.specs.len().saturating_sub(1));
        Some((at, self.specs.get(at)?))
    }
}

/// `level`：現在幾級；`mine`：正在用的專精
fn list(g: &Guide, level: i64, mine: &str) -> Vec<Cell> {
    let still = |row, a: &str, b: &str| cell(2, row, a, b, Look::Plain, Act::Seen).still();
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    if g.specs.is_empty() {
        out.push(cell(0, 0, "沒有這個職業的資料", "在電腦主控台選好角色設定檔再看", Look::Plain, Act::Seen).wide(3).still());
        return out;
    }
    for (i, s) in g.specs.iter().take(4).enumerate() {
        let on = s.id == mine;
        let head = format!("{}{}", s.name, if on { "　使用中" } else if s.best { "　新手推薦" } else { "" });
        let tip = of(&g.class, &s.id).map_or(String::new(), |h| format!("{}　{}　{}", h.role, h.ease.word(), h.tag));
        let c = cell(0, i as i32, head, tip, if on { Look::On } else { Look::Plain }, Act::Spec(i as u8)).wide(2);
        out.push(if s.best { c.icon(paint::STAR, Tone::Good) } else { c });
    }
    out.push(match level {
        0 => still(0, "還不知道幾級", "開著魔獸就會送來"),
        l if l < OPEN => still(0, &format!("現在 {l} 級"), &format!("再 {} 級就能選", OPEN - l)),
        l => still(0, &format!("現在 {l} 級"), "可以選了"),
    });
    out.push(still(1, "在遊戲裡怎麼選", "按 N 打開天賦視窗"));
    out.push(still(2, "選錯沒關係", "不打怪時隨時能換"));
    out
}

fn one(g: &Guide, level: i64, mine: &str) -> (ReportTop, Vec<Cell>) {
    let mut cells = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    let Some((at, s)) = g.now(mine) else { return (ReportTop { head: "沒有資料".into(), ..Default::default() }, cells) };
    let mut line = Vec::new();
    let mut tips = Vec::new();
    if let Some(h) = of(&g.class, &s.id) {
        line.extend([h.role, h.ease.word()]);
        tips.push(h.text.to_owned());
        if h.ease == Ease::Hard {
            line.push("建議玩熟了再試");
        }
    }
    if s.best {
        line.push("新手推薦");
    }
    if s.id == mine {
        line.push("使用中");
    }
    if !s.how.is_empty() {
        tips.push(format!("打法：{}", s.how));
    }
    // 還沒 10 級就先看選好那一刻要做什麼
    let now = level.max(OPEN);
    if let Some((l, t)) = s.stages.iter().rev().find(|x| x.0 <= now).filter(|x| !x.1.is_empty()) {
        tips.push(format!("{}：{t}", if level < OPEN { "剛選好時".to_owned() } else { format!("{l} 級起") }));
    }
    let next = s.talents.iter().find(|t| !t.learned).map_or("都點好了".to_owned(), |t| format!("先點：{}", t.name));
    cells.push(cell(0, 3, "天賦先點哪些", next, Look::Plain, Act::Tab(TALENTS)));
    if g.specs.len() > 1 {
        let n = (at + 1) % g.specs.len();
        cells.push(cell(1, 3, format!("看{}", g.specs[n].name), format!("現在第 {} 個，共 {} 個", at + 1, g.specs.len()), Look::Plain, Act::Spec(n as u8)));
    }
    (ReportTop { head: s.name.clone(), line: line.join("　"), tips, ..Default::default() }, cells)
}

/// 天賦清單：上面那一行、方格
fn talents(g: &Guide, level: i64, mine: &str) -> (String, Vec<Cell>) {
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    let Some((_, s)) = g.now(mine) else { return ("沒有資料".into(), out) };
    let pages = s.talents.len().div_ceil(EACH).max(1);
    let first = s.talents.iter().position(|t| !t.learned).unwrap_or(0) / EACH;
    let page = g.page.unwrap_or(first) % pages;
    for (i, t) in s.talents.iter().skip(page * EACH).take(EACH).enumerate() {
        let more = if t.rank > 1 { format!("　{} 點", t.rank) } else { String::new() };
        let kind = if t.active { "要按的" } else { "自動生效" };
        let value = if t.learned { format!("{}　已經學會", t.side) } else { format!("{} 級　{}　{kind}{more}", t.level, t.side) };
        let c = cell(i as i32 % 3, i as i32 / 3, t.name.clone(), value, Look::Plain, Act::Seen).still();
        out.push(match (t.learned, t.level <= level) {
            (true, _) => c.icon(paint::DONE, Tone::Good),
            // 現在就點得到的
            (_, true) => c.icon(paint::STAR, Tone::Warn),
            _ => c,
        });
    }
    if pages > 1 {
        out.push(cell(0, 3, "上一頁", "", if page == 0 { Look::Off } else { Look::Plain }, Act::Talents(page.saturating_sub(1) as u8)));
        out.push(cell(1, 3, "下一頁", format!("第 {} / {pages} 頁", page + 1), if page + 1 == pages { Look::Off } else { Look::Plain }, Act::Talents((page + 1) as u8)));
    }
    (format!("{}　照順序點；點不下去的，先點它上面連著的", s.name), out)
}

/// 三頁一起算好
pub(super) struct Pages {
    pub list: Vec<Cell>,
    pub one: (ReportTop, Vec<Cell>),
    pub talents: (String, Vec<Cell>),
}

impl ControllerApp {
    /// 有人在看控制台時才讀資料
    pub(super) fn tick_spec(&mut self) {
        let Some(class) = self.active_profile_summary().map(|s| s.selected_class) else { return };
        if let Some(dir) = self.cl_python_dir() {
            self.s31_panel.spec.load(&dir, &class);
        }
    }

    pub(super) fn spec_pages(&self) -> Pages {
        let g = &self.s31_panel.spec;
        let s = self.quest_guide.reminders.status();
        let level = s.as_ref().map_or(0, |s| s.level);
        let mine = if level < OPEN || s.is_some_and(|s| s.no_spec) { String::new() } else { self.active_profile_summary().map_or(String::new(), |s| s.selected_spec) };
        Pages { list: list(g, level, &mine), one: one(g, level, &mine), talents: talents(g, level, &mine) }
    }

    /// 別頁上的入口
    pub(super) fn spec_entry(&self, col: i32, row: i32) -> Cell {
        let value = match self.quest_guide.reminders.status() {
            Some(s) if s.level < OPEN => format!("{OPEN} 級能選，先看看"),
            Some(s) if s.points > 0 => format!("有 {} 點天賦還沒用", s.points),
            _ => "差在哪、天賦怎麼點".to_owned(),
        };
        cell(col, row, "專精與天賦", value, Look::Plain, Act::Tab(SPECS))
    }

    pub(super) fn spec_pick(&mut self, i: u8) {
        (self.s31_panel.spec.at, self.s31_panel.spec.page) = (Some(usize::from(i)), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn guide() -> Guide {
        let nodes = |p: &str, n: usize| (0..n).map(|i| json!({ "id": format!("{p}{i}"), "name": format!("{p}天賦{i}"), "type": if i == 0 { "active" } else { "passive" }, "spell_ids": [if p == "左" { i + 1 } else { i + 100 }] })).collect::<Vec<_>>();
        let points = |p: &str, n: usize| (0..n).map(|i| json!({ "id": format!("{p}{i}"), "rank": 1 + i / 6, "at_level": 10 + 2 * i })).collect::<Vec<_>>();
        let spec = |name: &str, best: bool| json!({ "short_name": name, "recommended": best, "nodes": nodes("右", 8), "builds": { "raid": {}, "leveling_safe": {
            "one_liner": "🔥 亮了就按", "class_points": points("左", 5), "spec_points": points("右", 8),
            "stage_guides": [{ "min_level": 10, "text": "先按 6 鍵" }, { "min_level": 20, "text": "再按 1 鍵" }] } } });
        let data = json!({ "class_tree": { "nodes": nodes("左", 5) }, "specs": { "assassination": spec("刺殺", false), "outlaw": spec("暴徒", true) }, "spec_ids": { "outlaw": 260, "assassination": 259 }, "starter_spec_ids": [1453] });
        let eab = tg::EabState { snapshot: Some(tg::Snapshot { level: 12, spec_id: 260, known_spells: [(1, "左天賦0".to_owned())].into(), ..Default::default() }), ..Default::default() };
        let mut specs: Vec<_> = tg::specs(&data).into_iter().map(|(id, v)| read(&data, id, v, Some(&eab))).collect();
        specs.sort_by_key(|s| !s.best);
        Guide { class: "rogue".into(), specs, ..Default::default() }
    }

    #[test]
    fn the_easy_one_comes_first() {
        let g = guide();
        let p = list(&g, 7, "");
        let c = |l: &str| p.iter().find(|c| c.label.starts_with(l)).unwrap();
        assert_eq!((c("暴徒").row, c("暴徒").act), (0, Some(Act::Spec(0))));
        assert!(c("暴徒").label.contains("新手推薦") && c("暴徒").value.contains("好上手"));
        assert_eq!(c("現在 7 級").value, "再 3 級就能選");
        assert_eq!(list(&g, 12, "assassination").iter().find(|c| c.label.starts_with("刺殺")).unwrap().look, Look::On);
        assert!(list(&Guide::default(), 7, "")[1].label.contains("沒有這個職業"));
    }

    #[test]
    fn explains_one_in_plain_words() {
        let mut g = guide();
        let (top, cells) = one(&g, 7, "");
        assert_eq!((top.head.as_str(), top.line.as_str()), ("暴徒", "近戰輸出　好上手　新手推薦"));
        assert_eq!(top.tips[1..], ["打法：亮了就按", "剛選好時：先按 6 鍵"]);
        assert!(cells.iter().any(|c| c.act == Some(Act::Spec(1))));
        assert_eq!(one(&g, 25, "assassination").0.head, "刺殺", "沒選過就先看自己的");
        g.at = Some(1);
        assert!(one(&g, 25, "").0.tips[2].starts_with("20 級起：再按"));
        g.at = Some(99);
        assert_eq!(one(&g, 7, "").0.head, "刺殺", "超過就停在最後一個");
    }

    #[test]
    fn talents_go_by_level() {
        let mut g = guide();
        let (line, p) = talents(&g, 10, "");
        assert!(line.starts_with("暴徒"));
        assert_eq!(p.iter().filter(|c| c.act.is_none()).count(), 9);
        let c = |p: &[Cell], l: &str| p.iter().find(|c| c.label == l).unwrap().clone();
        assert_eq!(c(&p, "左天賦0").value, "左邊　已經學會");
        assert_eq!(c(&p, "右天賦1").value, "12 級　右邊　自動生效");
        g.page = Some(1);
        let (_, p) = talents(&g, 10, "");
        assert_eq!(c(&p, "右天賦7").value, "24 級　右邊　自動生效　2 點");
        assert_eq!(c(&p, "下一頁").look, Look::Off);
        // 別的專精不說學會了
        (g.at, g.page) = (Some(1), None);
        assert_eq!(c(&talents(&g, 10, "").1, "左天賦0").value, "10 級　左邊　要按的");
    }

    #[test]
    fn picking_does_not_pile_up_pages() {
        let mut p = vec![MENU, PROGRESS, SPECS];
        for a in [Act::Spec(0), Act::Spec(1), Act::Tab(TALENTS), Act::Talents(1), Act::Back] {
            go(&mut p, a);
        }
        assert_eq!(p, [MENU, PROGRESS, SPECS, SPEC]);
    }
}
