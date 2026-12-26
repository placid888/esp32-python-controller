//! S31 控制台的「技能說明」：快捷列上每一格是什麼技能，點一下看作用、消耗與冷卻。

use super::*;
use crate::skill_book::{key_of, Skill};
use std::collections::BTreeMap;

/// 一頁放幾個；最下面一排留給下一頁與返回
const EACH: usize = 9;

/// 要翻頁時少放一個，留一格給「招式冷卻」
fn each(n: usize) -> usize {
    if n > EACH { EACH - 1 } else { EACH }
}

/// 名單頁、單一技能頁上面那一塊、單一技能頁的按鈕。`at`：（名單看到第幾頁, 選了第幾格）
fn pages(all: &BTreeMap<u8, Skill>, at: (usize, u8)) -> (Vec<Cell>, report::ReportTop, Vec<Cell>) {
    let back = || cell(2, 3, "返回", "", Look::Plain, Act::Back);
    let info = |row, a: &str, b: &str| cell(0, row, a, b, Look::Plain, Act::Seen).wide(3).still();
    if all.is_empty() {
        let list = vec![
            info(0, "還沒收到技能說明", "請開著魔獸、站著不要戰鬥，一兩分鐘內會慢慢送來"),
            info(1, "一直沒有的話", "在電腦主控台同步最新插件，再完全關掉魔獸重新打開"),
            back(),
        ];
        return (list, report::ReportTop { head: "還沒有說明".into(), ..Default::default() }, vec![back()]);
    }
    let each = each(all.len());
    let n = all.len().div_ceil(each);
    let page = at.0 % n;
    let mut list: Vec<Cell> = all
        .iter()
        .skip(page * each)
        .take(each)
        .enumerate()
        .map(|(i, (slot, s))| {
            let more = s.cooldown().or_else(|| (!s.cost.is_empty()).then(|| s.cost.clone())).map_or(String::new(), |c| format!("　{c}"));
            cell(i as i32 % 3, i as i32 / 3, s.name.clone(), format!("{}{}{more}", key_of(*slot), if *slot > 10 { "" } else { " 鍵" }), Look::Plain, Act::Spell(*slot))
        })
        .collect();
    if n > 1 {
        list.push(cell(1, 3, "下一頁", format!("第 {} / {n} 頁", page + 1), Look::Plain, Act::Next("spells")));
    }
    list.push(back());

    let Some((slot, s)) = all.get_key_value(&at.1).or_else(|| all.iter().next()) else { return (list, Default::default(), vec![back()]) };
    let text = if s.text.is_empty() { "遊戲沒有給這個技能的說明".to_owned() } else { s.text.clone() };
    let top = report::ReportTop { head: s.name.clone(), line: s.line(*slot), tips: vec![text], ..Default::default() };
    let mut one = vec![back()];
    // 往後找，到底就從頭；往前也是
    let turn = |col, label: &str, to: Option<(&u8, &Skill)>| to.map(|(n, s)| cell(col, 3, format!("{label}：{}", s.name), format!("{} 鍵", key_of(*n)), Look::Plain, Act::Spell(*n)));
    if all.len() > 1 {
        one.extend(turn(0, "上一個", all.range(..slot).next_back().or_else(|| all.iter().next_back())));
        one.extend(turn(1, "下一個", all.range(slot + 1..).next().or_else(|| all.iter().next())));
    }
    (list, top, one)
}

impl ControllerApp {
    /// 技能說明用誰的：現在的設定檔有就用它，不然用遊戲裡最後送來的
    pub(super) fn spells_of(&self) -> (String, BTreeMap<u8, Skill>) {
        let b = &self.quest_guide.skills;
        let s = b.of(&self.selected_profile);
        if s.is_empty() {
            let who = b.who();
            let s = b.of(&who);
            (who, s)
        } else {
            (self.selected_profile.clone(), s)
        }
    }

    pub(super) fn spell_pages(&self) -> (Vec<Cell>, report::ReportTop, Vec<Cell>) {
        let mut out = pages(&self.spells_of().1, self.s31_panel.spells);
        let (col, row) = if out.0.iter().any(|c| (c.col, c.row) == (1, 3)) { (2, 2) } else { (1, 3) };
        out.0.push(cell(col, row, "招式冷卻", "哪些好了、要等多久", Look::Plain, Act::Tab(COOL)));
        out.0.push(self.spec_entry(0, 3));
        out
    }

    /// 截圖用：自己編的技能
    pub(super) fn snapshot_spells(&mut self) {
        let who = self.selected_profile.clone();
        let long = "從背後攻擊目標，造成大量傷害。\n必須在潛行時使用，而且要站在目標背後。\n使用後會獲得 2 點連擊點數，之後可以用終結技一次打出去；終結技吃到的點數越多，傷害越高，持續時間也越長。\n這段文字特別長，用來看換行與字級縮小以後放不放得下。";
        for (slot, name, cost, cd, text) in [(1, "測試突刺", "35 能量", 0, "攻擊目標，造成傷害。"), (2, "測試背刺", "50 能量", 0, long), (3, "測試疾跑", "", 120_000, "跑得更快，持續 8 秒。"), (11, "測試消失", "", 90_000, "馬上進入潛行。")] {
            let _ = self.quest_guide.skills.feed(&format!("0\u{1f}8\u{1f}{who}\u{1f}{slot}\u{1f}{slot}\u{1f}{name}\u{1f}0\u{1f}{cd}\u{1f}{cost}\u{1f}5\u{1f}{text}"));
        }
        self.s31_panel.spells.1 = 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(slots: impl IntoIterator<Item = u8>) -> BTreeMap<u8, Skill> {
        slots.into_iter().map(|n| (n, Skill { id: 1, name: format!("技能{n}"), cooldown_ms: 8000, ..Default::default() })).collect()
    }

    fn act(c: &[Cell], col: i32) -> Option<Act> {
        c.iter().find(|c| (c.col, c.row) == (col, 3)).and_then(|c| c.act)
    }

    #[test]
    fn lists_every_skill() {
        let b = book(1..=20);
        let seen: usize = (0..3).map(|p| pages(&b, (p, 1)).0.iter().filter(|c| matches!(c.act, Some(Act::Spell(_)))).count()).sum();
        assert_eq!(seen, 20);
        let (list, ..) = pages(&book([3, 11]), (5, 1));
        assert_eq!((list[0].value.as_str(), list[1].value.as_str()), ("3 鍵　冷卻 8 秒", "Shift+1　冷卻 8 秒"));
        assert_eq!(act(&list, 1), None, "只有一頁");
        assert!(pages(&BTreeMap::new(), (0, 1)).0[0].label.contains("還沒收到"));
    }

    #[test]
    fn steps_through_them_in_a_circle() {
        let b = book([1, 3, 11]);
        let (_, top, one) = pages(&b, (0, 3));
        assert_eq!((top.head.as_str(), act(&one, 0), act(&one, 1)), ("技能3", Some(Act::Spell(1)), Some(Act::Spell(11))));
        let (_, _, one) = pages(&b, (0, 11));
        assert_eq!((act(&one, 0), act(&one, 1), act(&one, 2)), (Some(Act::Spell(3)), Some(Act::Spell(1)), Some(Act::Back)));
        assert_eq!(pages(&b, (0, 7)).1.head, "技能1", "那一格沒了就看第一個");
        assert_eq!(pages(&book([5]), (0, 5)).2.len(), 1);
    }

    #[test]
    fn stepping_does_not_pile_up_pages() {
        let mut p = vec![MENU, SPELLS];
        go(&mut p, Act::Spell(3));
        go(&mut p, Act::Spell(4));
        assert_eq!(p, [MENU, SPELLS, SPELL]);
        go(&mut p, Act::Back);
        assert_eq!(p, [MENU, SPELLS]);
    }
}
