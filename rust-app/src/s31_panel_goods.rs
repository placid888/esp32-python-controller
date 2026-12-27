//! 「所有人物材料」：每個角色的背包、銀行，加上戰隊銀行，一共有幾個、在誰那裡。

use super::*;
use crate::goods::{Data, Row};

/// 一頁幾種
const EACH: usize = 9;
/// 單一材料頁一次列幾個地方、名單一頁幾個人
const PLACES: usize = 9;
const PEOPLE: usize = 7;
/// 名單上代表戰隊銀行的
const WAR: &str = "戰隊銀行";

#[derive(Default)]
pub(super) struct Shelf {
    version: Option<u64>,
    rows: Vec<Row>,
    /// 只看誰的（名單上的名稱）；None＝全部加起來
    who: Option<String>,
    /// 正在看哪一種
    pick: String,
    at: usize,
    places_at: usize,
    people_at: usize,
}

impl Shelf {
    pub(super) fn look_at(&mut self, name: &str) {
        name.clone_into(&mut self.pick);
        self.places_at = 0;
    }
}

/// 這個人（或戰隊銀行）有幾個；沒指定就是全部
fn have(r: &Row, who: Option<&str>) -> u32 {
    match who {
        None => r.total,
        Some(WAR) => r.war,
        Some(w) => r.by.iter().find(|b| b.0 == w).map_or(0, |b| b.1 + b.2),
    }
}

/// 只看某個人的時候，照他有幾個排
fn picked<'a>(rows: &'a [Row], who: Option<&str>) -> Vec<(&'a Row, u32)> {
    let mut l: Vec<_> = rows.iter().map(|r| (r, have(r, who))).filter(|x| x.1 > 0).collect();
    l.sort_by_key(|x| std::cmp::Reverse(x.1));
    l
}

fn more(at: usize, pages: usize, act: &'static str) -> Option<Cell> {
    (pages > 1).then(|| cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", at % pages + 1), Look::Plain, Act::Next(act)))
}

/// 一格放得下的名稱；太長的在單一材料頁看全名
fn brief(s: &str) -> String {
    if s.chars().count() > 8 { s.chars().take(7).chain(['…']).collect() } else { s.to_owned() }
}

fn list(rows: &[Row], who: Option<&str>, at: usize) -> Vec<Cell> {
    let l = picked(rows, who);
    let pages = l.len().div_ceil(EACH).max(1);
    let mut out: Vec<Cell> = l
        .iter()
        .enumerate()
        .skip(at % pages * EACH)
        .take(EACH)
        .enumerate()
        .map(|(n, (i, (r, k)))| {
            let spots = r.by.len() + usize::from(r.war > 0);
            let v = if who.is_none() && spots > 1 { format!("{k} 個，在 {spots} 個地方") } else { format!("{k} 個") };
            cell(n as i32 % 3, n as i32 / 3, brief(&r.name), v, Look::Plain, Act::Good(i as u16))
        })
        .collect();
    if l.is_empty() {
        let (a, b) = if rows.is_empty() { ("還沒有資料", "更新遊戲插件後，每個角色登入一次、打開一次銀行就會記下來") } else { ("這裡沒有材料", "按「看誰的」換一個") };
        out.push(cell(0, 0, a, b, Look::Plain, Act::Seen).wide(3).still());
    }
    out.push(cell(0, 3, "看誰的", who.unwrap_or("全部人物"), Look::Plain, Act::Tab(OWNERS)));
    out.extend(more(at, pages, "goods"));
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

fn one(r: Option<&Row>, at: usize) -> Vec<Cell> {
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    let Some(r) = r else {
        out.push(cell(0, 0, "已經沒有這種材料了", "按返回看其他的", Look::Plain, Act::Seen).wide(3).still());
        return out;
    };
    let mut spots: Vec<(String, String)> = Vec::new();
    if r.war > 0 {
        spots.push((format!("{WAR} {} 個", r.war), "每個角色都能用".to_owned()));
    }
    for (who, bag, bank) in &r.by {
        let v = match (bag, bank) {
            (_, 0) => "都在背包".to_owned(),
            (0, _) => "都在他的銀行".to_owned(),
            _ => format!("背包 {bag}、銀行 {bank}"),
        };
        spots.push((format!("{} {} 個", brief(who), bag + bank), v));
    }
    let pages = spots.len().div_ceil(PLACES).max(1);
    for (n, (a, b)) in spots.into_iter().skip(at % pages * PLACES).take(PLACES).enumerate() {
        out.push(cell(n as i32 % 3, n as i32 / 3, a, b, Look::Plain, Act::Seen).still());
    }
    out.extend(more(at, pages, "good"));
    out
}

fn people(d: &Data, rows: &[Row], who: Option<&str>, at: usize) -> Vec<Cell> {
    let mark = |c: Cell, on: bool| if on { c.icon(paint::DONE, Tone::Good) } else { c };
    let mut out = vec![mark(cell(0, 0, "全部人物", format!("{} 種材料", rows.len()), Look::Plain, Act::Owner(0)), who.is_none())];
    let war = if d.war.at == 0 { "還沒看過，要打開一次".to_owned() } else { format!("{} 種，大家共用", picked(rows, Some(WAR)).len()) };
    out.push(mark(cell(1, 0, WAR, war, Look::Plain, Act::Owner(1)), who == Some(WAR)));
    let pages = d.people.len().div_ceil(PEOPLE).max(1);
    for (n, (i, (k, p))) in d.people.iter().enumerate().skip(at % pages * PEOPLE).take(PEOPLE).enumerate() {
        let name = d.short(k);
        let v = match (p.bag.at, p.bank.at) {
            (0, _) => "背包還沒記到".to_owned(),
            (_, 0) => format!("{} 種，銀行還沒看", p.bag.items.len()),
            _ => format!("{} 種，含銀行", picked(rows, Some(name)).len()),
        };
        out.push(mark(cell((n as i32 + 2) % 3, (n as i32 + 2) / 3, brief(name), v, Look::Plain, Act::Owner(i as u16 + 2)), who == Some(name)));
    }
    out.extend(more(at, pages, "owners"));
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

impl ControllerApp {
    /// 材料有變才重新加總
    pub(super) fn tick_goods(&mut self) {
        let (g, s) = (&self.quest_guide.goods, &mut self.s31_panel.shelf);
        let v = g.version();
        if s.version != Some(v) {
            (s.version, s.rows) = (Some(v), g.data().rows());
        }
    }

    /// 全部人物的材料，多的在前
    pub(crate) fn goods_rows(&self) -> &[Row] {
        &self.s31_panel.shelf.rows
    }

    pub(super) fn goods_do(&mut self, act: Act) {
        let d = self.quest_guide.goods.data();
        let s = &mut self.s31_panel.shelf;
        match act {
            Act::Good(i) => {
                if let Some(x) = picked(&s.rows, s.who.as_deref()).get(usize::from(i)) {
                    (s.pick, s.places_at) = (x.0.name.clone(), 0);
                }
            }
            Act::Owner(i) => {
                s.who = match i {
                    0 => None,
                    1 => Some(WAR.to_owned()),
                    n => d.people.keys().nth(usize::from(n) - 2).map(|k| d.short(k).to_owned()),
                };
                s.at = 0;
            }
            Act::Next("goods") => s.at += 1,
            Act::Next("good") => s.places_at += 1,
            Act::Next("owners") => s.people_at += 1,
            _ => {}
        }
    }

    /// 材料清單、單一材料、名單
    pub(super) fn goods_pages(&self) -> [Vec<Cell>; 3] {
        let s = &self.s31_panel.shelf;
        let who = s.who.as_deref();
        [list(&s.rows, who, s.at), one(s.rows.iter().find(|r| r.name == s.pick), s.places_at), people(&self.quest_guide.goods.data(), &s.rows, who, s.people_at)]
    }

    /// 材料頁、單一材料頁上面那一行
    pub(super) fn goods_lines(&self) -> (String, String) {
        let s = &self.s31_panel.shelf;
        let d = self.quest_guide.goods.data();
        let dark = d.people.values().filter(|p| p.bank.at == 0).count();
        let a = match (&s.who, dark) {
            _ if d.is_empty() => "把每個角色的背包、銀行和戰隊銀行加在一起".to_owned(),
            (None, 0) => "背包、銀行和戰隊銀行加在一起；按一下看在誰那裡".to_owned(),
            (None, n) => format!("有 {n} 個角色還沒打開過銀行，那裡的沒算到"),
            (Some(w), _) => format!("只看「{w}」的"),
        };
        let b = s.rows.iter().find(|r| r.name == s.pick).map_or(String::new(), |r| format!("{}，一共 {} 個", r.name, r.total));
        (a, b)
    }

    pub(super) fn snapshot_goods(&mut self) {
        self.quest_guide.goods.sample();
        self.tick_goods();
        "測試亞麻布".clone_into(&mut self.s31_panel.shelf.pick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Arc<Data> {
        let g = crate::goods::Goods::default();
        g.sample();
        g.data()
    }

    #[test]
    fn adds_everyone_up() {
        let d = data();
        let rows = d.rows();
        let p = list(&rows, None, 0);
        assert_eq!((p[0].label.as_str(), p[0].value.as_str()), ("測試羊毛布", "347 個，在 2 個地方"));
        assert_eq!((p[1].label.as_str(), p[1].value.as_str()), ("測試亞麻布", "325 個，在 2 個地方"));
        assert!(p.iter().any(|c| c.act == Some(Act::Next("goods"))));
        assert_eq!(list(&rows, None, 1).iter().filter(|c| c.row < 3).count(), rows.len() - EACH);
        let o = one(rows.iter().find(|r| r.name == "測試亞麻布"), 0);
        assert_eq!((o[1].label.as_str(), o[2].label.as_str(), o[2].value.as_str()), ("戰隊銀行 200 個", "測試角色 125 個", "背包 25、銀行 100"));
        assert_eq!(list(&rows, Some("測試分身"), 0)[0].value, "340 個");
        assert_eq!(list(&rows, Some(WAR), 0)[0].value, "200 個");
    }

    #[test]
    fn says_who_has_not_opened_the_bank() {
        let d = data();
        let p = people(&d, &d.rows(), Some("測試角色"), 0);
        assert_eq!((p[2].label.as_str(), p[2].value.as_str()), ("測試分身", "3 種，銀行還沒看"));
        assert_eq!((p[3].label.as_str(), p[3].icon.is_some(), p[0].icon.is_some()), ("測試角色", true, false));
        assert!(list(&[], None, 0)[0].value.contains("登入一次"));
        assert_eq!(one(None, 0).len(), 2);
        assert_eq!(brief("名字特別長的一種材料").chars().count(), 8);
    }
}
