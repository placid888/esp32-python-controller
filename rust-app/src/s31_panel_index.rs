//! 「功能目錄」：散在各處的頁面集中列在一起，點一下就過去；還沒看過的標星星。
//!
//! S31 送出過、手機拿過的頁就算看過，代號存在偏好 `s31_seen`。

use super::*;

/// 一頁幾個
const EACH: usize = 9;

struct Item {
    /// 存在偏好裡的代號，不要改
    id: &'static str,
    page: usize,
    name: &'static str,
    /// 十個字以內才放得下
    tip: &'static str,
}

const fn it(id: &'static str, page: usize, name: &'static str, tip: &'static str) -> Item {
    Item { id, page, name, tip }
}

const ITEMS: [Item; 27] = [
    it("way", WAY, "升級路線", "去哪裡、接哪些"),
    it("rota", ROTA_HOME, "技能怎麼按", "每一級先按哪個"),
    it("learn", LEARN, "新手教學", "一次教你一件事"),
    it("report", REPORT, "戰後報告", "哪招打最多、怎麼改"),
    it("book", BOOK, "戰鬥日記", "每天有沒有變強"),
    it("foes", FOES, "要小心的怪", "哪些怪打倒過你"),
    it("death", DEATH, "倒下原因", "被誰打死、怎麼避開"),
    it("cool", COOL, "招式冷卻", "哪些好了、要等多久"),
    it("dummy", DUMMY, "木樁測試", "找傷害最高的順序"),
    it("spells", SPELLS, "技能說明", "每一招在做什麼"),
    it("specs", SPECS, "專精與天賦", "差在哪、先點哪些"),
    it("today", TODAY, "今天的成果", "升多少、賺多少"),
    it("week", WEEK, "每週回顧", "這週有沒有進步"),
    it("goals", GOALS, "今日目標", "訂目標、看進度"),
    it("progress", PROGRESS, "練等進度", "還要多久升級"),
    it("remind", REMIND, "角色提醒", "裝備、背包、升級"),
    it("dungeon", DUNGEON, "副本攻略", "每隻首領怎麼打"),
    it("catch", CATCH, "釣到的清單", "每種釣到幾個"),
    it("trade", TRADES, "練專業", "幾級做什麼、要什麼"),
    it("goods", GOODS, "人物材料", "每個角色有多少"),
    it("voice", VOICE, "語音提醒", "用說的，不用看螢幕"),
    it("auto", AUTO_SHOW, "自動顯示", "哪些畫面自己跳出來"),
    it("look", STYLE, "畫面風格", "字、顏色、亮度"),
    it("backup", BACKUP, "設定備份", "改壞了救得回來"),
    it("away", AWAY, "掛機自動停", "定時、有狀況就停"),
    it("layout", LAYOUT, "遊戲介面", "重抓座標、標準鍵位"),
    it("check", CHECK, "一鍵檢查", "不能打時按這裡"),
];

pub(super) const LINE: &str = "按一下就過去；綠色星星是還沒看過的";

/// 別頁現在沒有這個入口時用的
pub(super) fn cell_of(act: Act) -> Option<Cell> {
    let i = ITEMS.iter().find(|i| act == Act::Tab(i.page))?;
    Some(cell(0, 0, i.name, i.tip, Look::Plain, act))
}

/// 去掉不認得的和重複的
pub(crate) fn clean(ids: &[String]) -> Vec<String> {
    ITEMS.iter().filter(|i| ids.iter().any(|x| x == i.id)).map(|i| i.id.to_owned()).collect()
}

/// 還有幾個沒看過
fn fresh(seen: &[String]) -> usize {
    ITEMS.iter().filter(|i| !seen.iter().any(|s| s == i.id)).count()
}

fn page(seen: &[String], at: usize) -> Vec<Cell> {
    let pages = ITEMS.len().div_ceil(EACH);
    let at = at % pages;
    let mut out: Vec<Cell> = ITEMS
        .iter()
        .skip(at * EACH)
        .take(EACH)
        .enumerate()
        .map(|(n, i)| {
            let c = cell(n as i32 % 3, n as i32 / 3, i.name, i.tip, Look::Plain, Act::Tab(i.page));
            if seen.iter().any(|s| s == i.id) { c } else { c.icon(paint::STAR, Tone::Good) }
        })
        .collect();
    out.push(cell(0, 3, "放到快捷頁", "挑常用的", Look::Plain, Act::Tab(QUICK_EDIT)));
    out.push(cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", at + 1), Look::Plain, Act::Next("index")));
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

/// 「其他」頁上的入口
pub(super) fn entry(seen: &[String], col: i32, row: i32) -> Cell {
    let n = fresh(seen);
    cell(col, row, "功能目錄", if n == 0 { "找功能按這裡".to_owned() } else { format!("{n} 個還沒看過") }, Look::Plain, Act::Tab(INDEX))
}

impl ControllerApp {
    /// 看過的頁記下來
    pub(super) fn tick_seen(&mut self) {
        let shown = self.s31_panel.shared.lock().map(|mut s| std::mem::take(&mut s.shown)).unwrap_or_default();
        let new: Vec<_> = ITEMS.iter().filter(|i| shown.contains(&i.page) && !self.s31_seen.iter().any(|s| s == i.id)).map(|i| i.id.to_owned()).collect();
        if !new.is_empty() {
            self.s31_seen.extend(new);
            self.save_ui_prefs();
        }
    }

    pub(super) fn index_page(&self) -> Vec<Cell> {
        page(&self.s31_seen, self.s31_panel.index_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_listed_once_and_fits() {
        for (n, i) in ITEMS.iter().enumerate() {
            assert!(i.page < PAGES && i.tip.chars().count() <= 10 && i.name.chars().count() <= 6, "{}", i.id);
            assert!(ITEMS[n + 1..].iter().all(|x| x.id != i.id && x.page != i.page), "{}", i.id);
            // 會把路徑清掉的頁，點了就回不來
            let mut p = vec![MENU, INDEX];
            go(&mut p, Act::Tab(i.page));
            go(&mut p, Act::Back);
            assert_eq!(p, [MENU, INDEX], "{}", i.id);
        }
        let all: usize = (0..3).map(|p| page(&[], p).iter().filter(|c| c.row < 3).count()).sum();
        assert_eq!(all, ITEMS.len());
    }

    #[test]
    fn stars_go_away_after_a_look() {
        let stars = |seen: &[String]| page(seen, 0).iter().filter(|c| c.icon.is_some()).count();
        let seen = clean(&["book", "沒有這個", "book", "voice"].map(str::to_owned));
        assert_eq!(seen, ["book", "voice"]);
        assert_eq!((stars(&[]), stars(&seen), fresh(&seen)), (9, 8, 25));
        assert_eq!(entry(&seen, 0, 0).value, "25 個還沒看過");
        let all: Vec<_> = ITEMS.iter().map(|i| i.id.to_owned()).collect();
        assert_eq!(entry(&all, 0, 0).value, "找功能按這裡");
    }
}
