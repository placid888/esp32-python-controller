//! S31 的「釣魚畫面」與「釣到的清單」。
//!
//! 開始釣魚就自己換成釣魚畫面：剛釣到什麼、之前釣到什麼、甩了幾竿；收竿後再留一會兒讓人看結果。
//! 物品名稱來自插件的拾取色塊，釣到後一秒內就有；次數來自板子。

use super::*;
use crate::loot_tracker::quality_word;

/// 一頁幾種
const ROWS: usize = 5;

/// 釣魚畫面上面那一塊
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct FishTop {
    pub head: String,
    pub good: bool,
    pub line: String,
    pub warn: bool,
    /// 剛釣到的：名稱、品質、什麼時候
    pub item: Option<(String, Option<u8>, String)>,
    pub recent: Vec<(String, Option<u8>)>,
    pub info: Vec<(String, String)>,
}

impl FishTop {
    /// 大字上面那一行
    pub fn label(&self) -> String {
        match &self.item {
            Some((_, q, at)) => format!("剛釣到　{at}　{}", q.map_or("", quality_word)).trim_end().to_owned(),
            None => "剛釣到".to_owned(),
        }
    }
}

/// 釣到的清單
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct CatchTop {
    pub head: String,
    pub line: String,
    /// （名稱, 長條千分之幾, 後面的字, 品質）
    pub rows: Vec<(String, i32, String, Option<u8>)>,
    pub tip: String,
}

/// 名稱、幾個、百分之幾、品質
type Kind = (String, u32, f64, Option<u8>);

fn list(kinds: &[Kind], at: usize) -> CatchTop {
    let total: u32 = kinds.iter().map(|k| k.1).sum();
    let most = kinds.first().map_or(1, |k| k.1.max(1));
    let rows = kinds
        .chunks(ROWS)
        .nth(at)
        .unwrap_or_default()
        .iter()
        .map(|(name, n, pct, q)| {
            // 普通的不用說；其他的寫出來，不只靠顏色
            let word = q.filter(|q| *q != 1).map_or(String::new(), |q| format!("　{}", quality_word(q)));
            (name.clone(), (n * 1000 / most) as i32, format!("{n} 個　{pct:.0}%{word}"), *q)
        })
        .collect();
    let tip = if kinds.iter().any(|k| k.3 == Some(0)) { "「粗糙」的東西沒有用處，可以賣給商人換錢" } else { "" };
    CatchTop {
        head: if total == 0 { "還沒有釣到東西".to_owned() } else { format!("釣到 {total} 個") },
        line: if total == 0 { "開始釣魚後，釣到什麼會列在這裡".to_owned() } else { format!("{} 種，多的在前面", kinds.len()) },
        rows,
        tip: tip.to_owned(),
    }
}

/// 連續釣到一樣的合成一格：「黑口魚 ×8」
fn runs<'a>(got: impl Iterator<Item = &'a crate::loot_ui::Caught>) -> Vec<(String, Option<u8>)> {
    let mut out: Vec<(&str, u32, Option<u8>)> = Vec::new();
    for c in got {
        match out.last_mut() {
            Some(l) if l.0 == c.name => l.1 += c.qty,
            _ => out.push((&c.name, c.qty, c.quality)),
        }
    }
    out.truncate(6);
    out.into_iter().map(|(n, k, q)| (if k > 1 { format!("{n} ×{k}") } else { n.to_owned() }, q)).collect()
}

pub(super) struct Pages {
    pub fish: (FishTop, Vec<Cell>),
    pub list: (CatchTop, Vec<Cell>),
    /// 「釣魚」分頁上，進釣魚畫面的那一格
    pub entry: Cell,
}

impl ControllerApp {
    /// `start`：「釣魚」分頁的開始鈕，搬過來用同一個。`said`：剛做的事
    pub(super) fn catch_pages(&self, start: &Cell, fishing: bool, said: Option<(String, bool)>) -> Pages {
        let t = &self.fishing_telemetry;
        let kinds = self.loot.kinds();
        let total: u32 = kinds.iter().map(|k| k.1).sum();
        let count = |n: u32| if self.transport.is_open() { format!("{n} 次") } else { "－".to_owned() };
        // 有上鉤卻一件都沒看到，多半是色塊被擋住
        let blind = fishing && self.loot.picked == 0 && t.catches >= 2;
        let (line, warn) = match said {
            Some(s) => s,
            None if blind => ("有上鉤但看不到物品名稱，遊戲左上角的色塊可能被擋住了".to_owned(), true),
            None if total > 0 => (format!("這次釣到 {total} 個，{} 種", kinds.len()), false),
            None => ("釣到什麼會馬上顯示在這裡".to_owned(), false),
        };
        let mut got = self.loot.recent.iter();
        let top = FishTop {
            head: if fishing { "正在釣魚" } else { "沒有在釣魚" }.to_owned(),
            good: fishing,
            line,
            warn,
            item: got.next().map(|c| (c.text(), c.quality, c.at.clone())),
            recent: runs(got),
            info: vec![("甩竿".into(), count(t.casts)), ("上鉤".into(), count(t.catches))],
        };
        let s31 = self.s31_probe.state().speaker;
        let page = vec![
            cell(2, 1, "釣到的清單", if kinds.is_empty() { "還沒有".to_owned() } else { format!("{} 種，看各有幾個", kinds.len()) }, Look::Plain, Act::Tab(CATCH)),
            Cell { row: 2, ..start.clone() }.wide(2),
            cell(2, 2, if s31 { "聲音：S31" } else { "聲音：電腦喇叭" }, if s31 { "按一下切回電腦喇叭" } else { "按一下切到 S31" }, if s31 { Look::On } else { Look::Plain }, Act::Speaker),
            self.fish_reset_cell(0, 3),
            cell(1, 3, "釣魚細部", "門檻、魚餌、按鍵…", Look::Plain, Act::Tab(FISH_MORE)),
            cell(2, 3, "控制台", "其他設定", Look::Plain, Act::Tab(FISHING)),
        ];

        let pages = kinds.len().div_ceil(ROWS).max(1);
        let at = self.s31_panel.catch_at % pages;
        let clear = match self.s31_panel.asked(Act::CatchClear) {
            _ if kinds.is_empty() => cell(0, 3, "清空清單", "還沒有東西", Look::Off, Act::CatchClear),
            true => cell(0, 3, "再按一次清空", "只清這張清單，東西還在背包", Look::Ask, Act::CatchClear),
            false => cell(0, 3, "清空清單", "重新算起，要按兩次", Look::Plain, Act::CatchClear),
        };
        let mut cells = vec![clear, cell(2, 3, "返回", "", Look::Plain, Act::Back)];
        if pages > 1 {
            cells.push(cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", at + 1), Look::Plain, Act::CatchMore));
        }

        let entry = match self.loot.recent.front() {
            Some(c) => cell(0, 1, format!("剛釣到：{}", c.text()), format!("共 {total} 個、{} 種，按這裡看", kinds.len()), Look::Plain, Act::Tab(FISH)),
            None => cell(0, 1, "釣到的東西", "還沒有釣到，按這裡看釣魚畫面", Look::Plain, Act::Tab(FISH)),
        };
        Pages { fish: (top, page), list: (list(&kinds, at), cells), entry: entry.wide(2) }
    }

    pub(super) fn fish_reset_cell(&self, col: i32, row: i32) -> Cell {
        let t = &self.fishing_telemetry;
        let open = self.transport.is_open();
        let rate = t.success_rate_pct().map_or(String::new(), |r| format!("　成功 {r:.0}%"));
        cell(col, row, "次數歸零", if open { format!("{} 竿{rate}", t.casts) } else { "連線後才有".to_owned() }, if open { Look::Plain } else { Look::Off }, Act::FishReset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_is_junk() {
        let k = |n: &str, c, q| (n.to_owned(), c, 10.0, q);
        let l = list(&[k("鮭魚", 8, Some(1)), k("破靴子", 2, Some(0)), k("寶箱", 1, None)], 0);
        assert_eq!((l.head.as_str(), l.line.as_str()), ("釣到 11 個", "3 種，多的在前面"));
        assert_eq!((l.rows[0].1, l.rows[1].1), (1000, 250));
        assert_eq!((l.rows[0].2.as_str(), l.rows[1].2.as_str(), l.rows[2].2.as_str()), ("8 個　10%", "2 個　10%　粗糙", "1 個　10%"));
        assert!(l.tip.contains("商人"));
        let many: Vec<_> = (0..7).map(|i| k(&format!("魚{i}"), 9 - i, Some(1))).collect();
        assert_eq!((list(&many, 0).rows.len(), list(&many, 1).rows.len(), list(&many, 0).tip.as_str()), (5, 2, ""));
        assert_eq!(list(&[], 0).head, "還沒有釣到東西");
    }

    #[test]
    fn the_same_fish_in_a_row_is_one_chip() {
        let c = |name: &str, qty| crate::loot_ui::Caught { name: name.into(), qty, quality: Some(1), at: "20:42".into() };
        let got = [c("黑口魚", 1), c("黑口魚", 2), c("鯛魚", 1), c("黑口魚", 1)];
        assert_eq!(runs(got.iter()).iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["黑口魚 ×3", "鯛魚", "黑口魚"]);
    }

    #[test]
    fn the_label_names_the_quality() {
        let mut f = FishTop { item: Some(("珍珠".into(), Some(2), "20:42".into())), ..Default::default() };
        assert_eq!(f.label(), "剛釣到　20:42　優秀");
        f.item = Some(("珍珠".into(), None, "20:42".into()));
        assert_eq!(f.label(), "剛釣到　20:42");
    }
}
