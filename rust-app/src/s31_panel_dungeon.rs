//! S31 控制台的「副本攻略」：選資料片 → 選副本，首領清單就顯示在 S31 的攻略畫面。
//! 進副本時會自己顯示（quest_guide.rs）；這裡是想先看或補看用的。

use super::*;
use crate::boss_data::Index;

/// 一頁放幾個；最下面一排留給開關、下一頁與返回
const EACH: usize = 9;

/// 第 page 頁有哪些（編號, 內容），以及總共幾頁；頁數超過就從頭
fn slice<T>(all: &[T], page: usize) -> (impl Iterator<Item = (usize, &T)>, usize, usize) {
    let pages = all.len().div_ceil(EACH).max(1);
    let page = page % pages;
    (all.iter().enumerate().skip(page * EACH).take(EACH), page, pages)
}

fn more(id: &'static str, page: usize, pages: usize) -> Option<Cell> {
    (pages > 1).then(|| cell(1, 3, "下一頁", format!("第 {} / {pages} 頁", page + 1), Look::Plain, Act::Next(id)))
}

/// `at`：選資料片看到第幾頁、選了哪個資料片、它的副本看到第幾頁
pub(super) fn fill(index: &Index, at: (usize, usize, usize), auto: bool, pages: &mut [Vec<Cell>; PAGES]) {
    let back = || cell(2, 3, "返回", "", Look::Plain, Act::Back);
    let grid = |i: usize| ((i % EACH) as i32 % 3, (i % EACH) as i32 / 3);
    let (list, page, n) = slice(&index.tiers, at.0);
    let mut out: Vec<Cell> = list
        .map(|(i, t)| {
            let (col, row) = grid(i);
            cell(col, row, t.0.clone(), format!("{} 個副本", t.1.len()), Look::Plain, Act::DungeonTier(i as u8))
        })
        .collect();
    if out.is_empty() {
        out.push(cell(0, 0, "這台電腦沒有副本資料", "要先在電腦上整理好才看得到", Look::Plain, Act::Seen).wide(3).still());
    }
    out.push(switch(0, 3, "進副本自動顯示", auto, Act::BossAuto));
    out.extend(more("tiers", page, n));
    out.push(back());
    pages[DUNGEON] = out;

    let Some((_, all)) = index.tiers.get(at.1) else {
        pages[DUNGEON_IN] = vec![back()];
        return;
    };
    let (list, page, n) = slice(all, at.2);
    let mut out: Vec<Cell> = list
        .filter_map(|(i, id)| {
            let (col, row) = grid(i);
            let d = index.get(*id)?;
            Some(cell(col, row, d.name.clone(), format!("{}　{} 隻首領", d.kind, d.bosses.len()), Look::Plain, Act::DungeonShow(*id as u16)))
        })
        .collect();
    out.extend(more("dungeons", page, n));
    out.push(back());
    pages[DUNGEON_IN] = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(tiers: usize, each: u32) -> Index {
        let mut i = crate::boss_data::tests::sample();
        i.tiers = (0..tiers).map(|t| (format!("資料片{t}"), (0..each).map(|n| n % 3 + 1).collect())).collect();
        i
    }

    fn filled(i: &Index, at: (usize, usize, usize)) -> View {
        let mut v = View::default();
        fill(i, at, true, &mut v.pages);
        v
    }

    #[test]
    fn every_dungeon_can_be_reached() {
        let i = index(13, 28);
        let v = filled(&i, (0, 0, 0));
        assert_eq!(v.pages[DUNGEON].len(), 12);
        assert_eq!(hit(&v, DUNGEON, 100, 200), Some(Act::DungeonTier(0)));
        assert_eq!(hit(&v, DUNGEON, 500, 520), Some(Act::Next("tiers")));
        assert_eq!(hit(&filled(&i, (1, 0, 0)), DUNGEON, 100, 200), Some(Act::DungeonTier(9)));
        assert_eq!(hit(&filled(&i, (2, 0, 0)), DUNGEON, 100, 200), Some(Act::DungeonTier(0)), "最後一頁再按回到第一頁");
        assert_eq!(hit(&v, DUNGEON_IN, 100, 200), Some(Act::DungeonShow(1)));
        assert_eq!(filled(&i, (0, 0, 3)).pages[DUNGEON_IN].len(), 3, "第 28 個、下一頁、返回");
        // 沒有資料、選的資料片不存在
        let none = filled(&Index::default(), (4, 9, 9));
        assert_eq!(hit(&none, DUNGEON, 100, 200), None);
        assert_eq!(hit(&none, DUNGEON_IN, 900, 520), Some(Act::Back));
    }

    #[test]
    fn choosing_a_tier_opens_its_dungeons() {
        let mut p = vec![MENU];
        for a in [Act::Tab(DUNGEON), Act::DungeonTier(3), Act::Next("dungeons"), Act::DungeonShow(5)] {
            go(&mut p, a);
        }
        assert_eq!(p, [MENU, DUNGEON, DUNGEON_IN], "看完首領回到同一頁");
        go(&mut p, Act::Back);
        assert_eq!(p, [MENU, DUNGEON]);
    }
}
