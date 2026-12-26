//! S31 控制台的「自動顯示」與「提醒細部」：哪些東西會自己跳出來、什麼時候跳、留多久。

use super::*;
use crate::s31_auto::{span, Auto};

/// 開關與它的細部放在一起；上面的開關關著時，細部變灰不能按
fn detail(col: i32, row: i32, label: &str, value: String, on: bool, id: &'static str) -> Cell {
    cell(col, row, label, value, if on { Look::Plain } else { Look::Off }, Act::Auto(id))
}

/// 最上面五個開關：任務攻略、首領、報告、總覽、提醒
fn build(a: &Auto, [quest, boss, report, home, note]: [bool; 5]) -> (Vec<Cell>, Vec<Cell>) {
    let back = || cell(2, 3, "返回", "", Look::Plain, Act::Back);
    let mut next = switch(1, 0, "交任務列出接下來", a.next, Act::Auto("next"));
    if !quest {
        (next.look, next.toggle, next.value) = (Look::Off, None, "要先開左邊的任務攻略".to_owned());
    }
    let mut rep = switch(0, 1, "打完顯示報告", report, Act::Report);
    if report && !a.fight {
        rep.value = "開，但戰鬥畫面關著".to_owned();
    }
    let show = vec![
        switch(0, 0, "點任務顯示攻略", quest, Act::Quest),
        next,
        switch(2, 0, "進副本顯示首領", boss, Act::BossAuto),
        rep,
        detail(1, 1, "多長的戰鬥才顯示", format!("超過 {}", span(a.report_min)), report, "report_min"),
        detail(2, 1, "報告留多久", span(a.report_stay), report, "report_stay"),
        switch(0, 2, "沒事顯示總覽", home, Act::Home),
        detail(1, 2, "多久換成總覽", format!("停在主頁 {}", span(a.home_wait)), home, "home_wait"),
        switch(2, 2, "開打顯示戰鬥畫面", a.fight, Act::Auto("fight")),
        switch(0, 3, "自動跳出提醒", note, Act::Remind),
        cell(1, 3, "提醒細部", if note { "哪些事、留多久" } else { "提醒關著" }, Look::Plain, Act::Tab(AUTO_NOTE)),
        back(),
    ];
    let notes = vec![
        switch(0, 0, "升級與天賦", a.level, Act::Auto("level")),
        switch(1, 0, "更好的裝備", a.better, Act::Auto("better")),
        detail(2, 0, "提醒留多久", span(a.note_stay), true, "note_stay"),
        switch(0, 1, "裝備快壞", a.wear, Act::Auto("wear")),
        detail(1, 1, "耐久剩多少才提醒", format!("{}%", a.wear_at), a.wear, "wear_at"),
        voice::entry(a, 2, 1),
        switch(0, 2, "背包快滿", a.bag, Act::Auto("bag")),
        detail(1, 2, "背包剩多少才提醒", a.bag_text(), a.bag, "bag_at"),
        cell(0, 3, "現在的提醒", if note { "看有沒有要注意的" } else { "自動跳出提醒關著，這裡還是看得到" }, Look::Plain, Act::Tab(REMIND)).wide(2),
        back(),
    ];
    (show, notes)
}

impl ControllerApp {
    pub(super) fn auto_pages(&self) -> (Vec<Cell>, Vec<Cell>) {
        build(&self.s31_auto, [self.quest_guide_on, self.s31_boss, self.s31_report, self.s31_home, self.s31_remind])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_follow_their_switch() {
        let find = |p: &[Cell], id| p.iter().find(|c| c.act == Some(Act::Auto(id))).unwrap().look;
        let (show, notes) = build(&Auto::default(), [true; 5]);
        assert_eq!((show.len(), find(&show, "home_wait"), find(&notes, "wear_at")), (12, Look::Plain, Look::Plain));
        let (show, notes) = build(&Auto { wear: false, fight: false, ..Auto::default() }, [false, true, true, false, true]);
        for id in ["next", "home_wait"] {
            assert_eq!(find(&show, id), Look::Off, "{id}");
        }
        assert_eq!((find(&notes, "wear_at"), find(&notes, "bag_at")), (Look::Off, Look::Plain));
        assert!(show[3].value.contains("戰鬥畫面關著"));
        // 每個都按得到，沒有兩個疊在一起
        for page in [&show, &notes] {
            let mut at: Vec<_> = page.iter().map(|c| (c.col, c.row)).collect();
            at.sort_unstable();
            at.dedup();
            assert_eq!(at.len(), page.len());
        }
    }
}
