//! S31 控制台的「快捷」分頁：最常用的設定自己挑，集中在一頁。
//!
//! 快捷頁上的按鈕是從原本那一頁整格複製過來的，所以狀態、要按兩次的確認、－／＋ 都一樣。
//! 在 S31 上按「挑選項目」就能改，順序照挑的先後。

use super::*;

/// 最多幾格；最後一格留給「挑選項目」
pub(crate) const MAX: usize = 11;
pub(super) const GROUPS: [&str; 10] = ["戰鬥", "技能", "防護", "群怪", "釣魚", "畫面", "攻略與顯示", "其他", "角色", "教學與材料"];

struct Item {
    /// 存在偏好裡的代號，不要改
    id: &'static str,
    group: usize,
    name: &'static str,
    act: Act,
}

const fn it(group: usize, id: &'static str, name: &'static str, act: Act) -> Item {
    Item { id, group, name, act }
}

/// 每一類最多 11 個，才放得進一頁
const ITEMS: [Item; 106] = [
    it(0, "fight", "戰鬥循環", Act::Combat),
    it(0, "aoe", "單體／群怪", Act::Aoe),
    it(0, "pause", "暫停送鍵", Act::Pause),
    it(0, "connect", "連線", Act::Connect),
    it(0, "mode", "開戰方式", Act::CombatMode),
    it(0, "solo", "練等單刷", Act::Scene("solo")),
    it(0, "dungeon", "五人副本", Act::Scene("dungeon")),
    it(0, "dummy", "打木樁", Act::Scene("dummy")),
    it(0, "profile", "選角色設定檔", Act::Tab(PROFILES)),
    it(0, "report", "戰後報告", Act::Tab(REPORT)),
    it(0, "reapply", "等級同步", Act::Reapply),
    it(1, "s1", "1 號技能", Act::Slot(0)),
    it(1, "s2", "2 號技能", Act::Slot(1)),
    it(1, "s3", "3 號技能", Act::Slot(2)),
    it(1, "s4", "4 號技能", Act::Slot(3)),
    it(1, "s5", "5 號技能", Act::Slot(4)),
    it(1, "s6", "6 號技能", Act::Slot(5)),
    it(1, "s7", "7 號技能", Act::Slot(6)),
    it(1, "s8", "8 號技能", Act::Slot(7)),
    it(1, "s9", "9 號技能", Act::Slot(8)),
    it(1, "s0", "0 號技能", Act::Slot(9)),
    it(1, "order", "施放順序", Act::Tab(ORDER)),
    it(2, "front", "只在魔獸最前面", Act::Foreground),
    it(2, "lowhp", "低血保命", Act::Guard("lowhp", true)),
    it(2, "int", "自動斷法", Act::Guard("int", true)),
    it(2, "disp", "優先驅散", Act::Guard("disp", true)),
    it(2, "cast", "施法防打斷", Act::Guard("cast", true)),
    it(2, "boss", "王戰順序", Act::Guard("boss", true)),
    it(2, "hb", "心跳監控", Act::Guard("hb", true)),
    it(2, "id", "角色身分比對", Act::Guard("id", true)),
    it(2, "lowhp_cd", "低血保命：間隔", Act::Step("lowhp_cd", 0)),
    it(2, "int_cd", "自動斷法：間隔", Act::Step("int_cd", 0)),
    it(2, "keys", "改按鍵", Act::Tab(KEY_LIST)),
    it(3, "aoe_on", "群怪模式", Act::Guard("aoe", true)),
    it(3, "aoe_auto", "自動判斷群怪", Act::Guard("aoe_auto", true)),
    it(3, "tab", "自動換目標", Act::Flag("tab")),
    it(3, "aoe_ooc", "脫戰自動回單體", Act::Flag("aoe_ooc")),
    it(3, "aoe_sound", "換群怪提示音", Act::Flag("aoe_sound")),
    it(3, "aoe_text", "遊戲上顯示大字", Act::Flag("aoe_text")),
    it(3, "aoe_min", "幾隻算群怪", Act::Step("aoe_min", 0)),
    it(3, "aoe_in", "多久換成群怪", Act::Step("aoe_in", 0)),
    it(3, "aoe_out", "多久換回單體", Act::Step("aoe_out", 0)),
    it(3, "aoe_list", "群怪名單", Act::Tab(AOE_LIST)),
    it(4, "fish", "釣魚", Act::Fish),
    it(4, "caught", "釣到的東西", Act::Tab(FISH)),
    it(4, "speaker", "電腦聲音從哪播", Act::Speaker),
    it(4, "fish_audio", "釣魚自動切喇叭", Act::FishAudio),
    it(4, "fish_sound", "釣魚自動切音效", Act::FishGameSound),
    it(4, "fish_reset", "次數歸零", Act::FishReset),
    it(4, "f_thr", "水花門檻", Act::Step("f_thr", 0)),
    it(4, "f_casts", "甩幾竿就停", Act::Step("f_casts", 0)),
    it(4, "f_lure", "多久上一次魚餌", Act::Step("f_lure", 0)),
    it(4, "f_open", "每幾竿開箱子", Act::Step("f_open", 0)),
    it(4, "f_trash", "每幾竿清廢物", Act::Step("f_trash", 0)),
    it(5, "side", "電腦副屏", Act::Side),
    it(5, "quality", "副屏畫質", Act::Quality),
    it(5, "link", "副屏傳輸", Act::Link),
    it(5, "touch", "點副屏操作電腦", Act::Touch),
    it(5, "sound", "S31 播電腦聲音", Act::Sound),
    it(5, "vol", "S31 播放音量", Act::Step("vol", 0)),
    it(5, "edge", "滑鼠移到 S31", Act::Next("edge")),
    it(5, "automode", "隨魔獸換模式", Act::AutoMode),
    it(5, "locate", "重新抓座標", Act::Locate),
    it(5, "layout", "遊戲介面", Act::Tab(LAYOUT)),
    it(5, "reload", "重新載入介面", Act::Layout(crate::layout_std::What::Reload)),
    it(6, "guide", "任務攻略", Act::Guide),
    it(8, "remind", "角色提醒", Act::Tab(REMIND)),
    it(6, "quest_on", "點任務顯示攻略", Act::Quest),
    it(8, "remind_on", "自動跳出提醒", Act::Remind),
    it(6, "report_on", "打完顯示報告", Act::Report),
    it(6, "home_on", "沒事顯示總覽", Act::Home),
    it(6, "fight_on", "開打顯示戰鬥畫面", Act::Auto("fight")),
    it(6, "bosses", "副本攻略", Act::Tab(DUNGEON)),
    it(6, "way", "升級路線", Act::Tab(WAY)),
    it(6, "boss_on", "進副本自動顯示", Act::BossAuto),
    it(8, "progress", "練等進度", Act::Tab(PROGRESS)),
    it(8, "spells", "技能說明", Act::Tab(SPELLS)),
    it(8, "specs", "專精與天賦", Act::Tab(SPECS)),
    it(8, "death", "倒下原因", Act::Tab(DEATH)),
    it(8, "book", "戰鬥日記", Act::Tab(BOOK)),
    it(8, "cool", "招式冷卻", Act::Tab(COOL)),
    it(8, "index", "功能目錄", Act::Tab(INDEX)),
    it(8, "voice", "語音提醒", Act::Auto("voice")),
    it(8, "foes", "要小心的怪", Act::Tab(FOES)),
    it(9, "learn", "新手教學", Act::Tab(LEARN)),
    it(9, "rota", "技能怎麼按", Act::Tab(ROTA_HOME)),
    it(9, "drill", "自己按按看", Act::Tab(DRILL)),
    it(9, "goals", "今日目標", Act::Tab(GOALS)),
    it(9, "week", "每週回顧", Act::Tab(WEEK)),
    it(9, "backup", "設定備份", Act::Tab(BACKUP)),
    it(9, "backup_now", "馬上備份", Act::Next("backup")),
    it(9, "style", "畫面風格", Act::Tab(STYLE)),
    it(9, "night", "晚上自動調暗", Act::Look("night")),
    it(7, "check", "一鍵檢查", Act::Tab(CHECK)),
    it(7, "dummy_test", "木樁測試", Act::Tab(DUMMY)),
    it(9, "trade", "練專業", Act::Tab(TRADES)),
    it(9, "goods", "所有人物材料", Act::Tab(GOODS)),
    it(7, "loot", "戰後自動拾取", Act::Flag("loot")),
    it(7, "skin", "戰後自動剝皮", Act::Flag("skin")),
    it(7, "prof", "批量加工", Act::Prof),
    it(7, "party", "小隊補師", Act::Flag("party")),
    it(7, "p_heal", "常規單補血線", Act::Step("p_heal", 0)),
    it(7, "p_emergency", "緊急大補血線", Act::Step("p_emergency", 0)),
    it(7, "timer", "過多久全部停止", Act::Step("timer", 0)),
    it(7, "away", "遇到狀況就停", Act::Away),
    it(7, "stop", "全部停止", Act::StopAll),
];

pub(crate) fn default_ids() -> Vec<String> {
    ["fight", "aoe", "pause", "lowhp", "int", "loot", "fish", "speaker", "guide", "report", "stop"].map(str::to_owned).to_vec()
}

/// 去掉不認得的、重複的和放不下的
pub(crate) fn clean(ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if ITEMS.iter().any(|i| i.id == id) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    out.truncate(MAX);
    out
}

/// 同一個按鈕：開關會帶「按了變成什麼」，數字會帶方向，都不算
fn same(a: Act, b: Act) -> bool {
    match (a, b) {
        (Act::Guard(x, _), Act::Guard(y, _)) | (Act::Step(x, _), Act::Step(y, _)) => x == y,
        _ => a == b,
    }
}

/// 原本那一格；有好幾個就用最窄的，字才放得下
fn find(pages: &[Vec<Cell>; PAGES], act: Act) -> Option<&Cell> {
    pages.iter().flatten().filter(|c| c.act.is_some_and(|a| same(a, act))).min_by_key(|c| c.span)
}

fn at(n: usize) -> (i32, i32) {
    (n as i32 % 3, n as i32 / 3)
}

/// 其他頁都排好之後才呼叫
pub(super) fn fill(ids: &[String], reset: bool, pages: &mut [Vec<Cell>; PAGES]) {
    let mut quick = Vec::new();
    for (n, item) in ids.iter().filter_map(|id| ITEMS.iter().find(|i| i.id == id)).take(MAX).enumerate() {
        let (col, row) = at(n);
        let other = index::cell_of(item.act);
        quick.push(match find(pages, item.act).or(other.as_ref()) {
            // 原本那一格比較寬，喇叭名稱在後面，縮短前面才看得到
            Some(c) => Cell { cols: 3, col, row, span: 1, label: c.label.replace("電腦聲音：", "聲音："), ..c.clone() },
            None => cell(col, row, item.name, "現在用不到", Look::Off, item.act).still(),
        });
    }
    let back = || cell(2, 3, "返回", "", Look::Plain, Act::Back);
    let mut edit = Vec::new();
    for (g, name) in GROUPS.iter().enumerate() {
        let (col, row) = at(g);
        let n = ITEMS.iter().filter(|i| i.group == g && ids.iter().any(|x| x == i.id)).count();
        edit.push(cell(col, row, *name, if n == 0 { "沒有選".to_owned() } else { format!("選了 {n} 個") }, Look::Plain, Act::Tab(QUICK_SET + g)));

        let mut list: Vec<Cell> = Vec::new();
        for (i, item) in ITEMS.iter().enumerate().filter(|(_, i)| i.group == g) {
            let (col, row) = at(list.len());
            // 技能格寫出現在是哪個技能
            let label = match item.act {
                Act::Slot(_) => find(pages, item.act).filter(|c| c.label != item.name).map(|c| format!("{} {}", item.id.trim_start_matches('s'), c.label)),
                _ => None,
            };
            let used = ids.iter().position(|x| x == item.id);
            let value = used.map_or("按一下加入".to_owned(), |n| format!("在第 {} 格，按一下拿掉", n + 1));
            list.push(cell(col, row, label.unwrap_or(item.name.to_owned()), value, if used.is_some() { Look::On } else { Look::Plain }, Act::QuickPick(i as u8)));
        }
        list.push(back());
        pages[QUICK_SET + g] = list;
    }
    edit.push(if reset {
        cell(1, 3, "再按一次恢復", "會換掉你挑的項目", Look::Ask, Act::QuickReset)
    } else {
        cell(1, 3, "恢復預設", format!("已選 {} / {MAX} 個", ids.len()), Look::Plain, Act::QuickReset)
    });
    edit.push(back());
    pages[QUICK_EDIT] = edit;
    quick.push(cell(2, 3, "挑選項目", format!("已選 {} / {MAX}", ids.len()), Look::Plain, Act::Tab(QUICK_EDIT)));
    pages[QUICK] = quick;
}

/// 加入或拿掉
fn pick(ids: &mut Vec<String>, i: usize) -> String {
    let Some(item) = ITEMS.get(i) else { return String::new() };
    if ids.iter().any(|x| x == item.id) {
        ids.retain(|x| x != item.id);
        return format!("快捷頁拿掉「{}」", item.name);
    }
    if ids.len() >= MAX {
        return format!("快捷頁滿了，不能再加；先拿掉一個（最多 {MAX} 個）");
    }
    ids.push(item.id.to_owned());
    format!("「{}」放到快捷頁第 {} 格", item.name, ids.len())
}

impl ControllerApp {
    pub(super) fn quick_pick(&mut self, i: u8) -> String {
        let s = pick(&mut self.s31_quick, usize::from(i));
        self.save_ui_prefs();
        s
    }

    pub(super) fn quick_reset(&mut self) -> String {
        self.s31_quick = default_ids();
        self.save_ui_prefs();
        "快捷頁已恢復預設".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(ids: &[String]) -> [Vec<Cell>; PAGES] {
        let mut pages = blank();
        pages[0] = vec![
            cell(0, 0, "再按一次開始", "會開始自動送戰鬥按鍵", Look::Ask, Act::Combat).wide(2),
            cell(1, 2, "暫停送鍵", "戰鬥循環沒在跑", Look::Off, Act::Pause),
        ];
        pages[GUARDS] = vec![switch(1, 1, "低血保命", true, Act::Guard("lowhp", false))];
        pages[SKILLS] = vec![switch(0, 0, "邪惡攻擊", true, Act::Slot(5))];
        pages[SCREEN] = vec![cell(1, 2, "S31 播放音量", "30%", Look::Plain, Act::Step("vol", 0))];
        fill(ids, false, &mut pages);
        pages
    }

    #[test]
    fn the_catalog_fits_and_has_no_twins() {
        for g in 0..GROUPS.len() {
            let n = ITEMS.iter().filter(|i| i.group == g).count();
            assert!((1..=11).contains(&n), "{} {n}", GROUPS[g]);
        }
        for (i, a) in ITEMS.iter().enumerate() {
            assert!(a.group < GROUPS.len());
            assert!(ITEMS[i + 1..].iter().all(|b| a.id != b.id && !same(a.act, b.act)), "{}", a.id);
        }
        assert_eq!(clean(&default_ids()), default_ids());
        assert_eq!(clean(&["aoe", "沒有這個", "aoe", "fight"].map(str::to_owned)), ["aoe", "fight"]);
    }

    #[test]
    fn buttons_act_like_the_originals() {
        let ids = ["fight", "pause", "lowhp", "vol", "prof"].map(str::to_owned);
        let pages = filled(&ids);
        let v = View { pages, ..Default::default() };
        let q = &v.pages[QUICK];
        assert_eq!((q[0].look, q[0].span, q[0].col), (Look::Ask, 1, 0));
        assert_eq!(hit(&v, QUICK, 100, 200), Some(Act::Combat));
        assert_eq!(hit(&v, QUICK, 450, 200), None, "現在不能按的，搬過來也不能按");
        assert_eq!(q[1].value, "戰鬥循環沒在跑");
        assert_eq!(hit(&v, QUICK, 750, 200), Some(Act::Guard("lowhp", false)));
        assert_eq!((hit(&v, QUICK, 60, 300), hit(&v, QUICK, 300, 300)), (Some(Act::Step("vol", -1)), Some(Act::Step("vol", 1))));
        assert_eq!((q[4].look, hit(&v, QUICK, 450, 300)), (Look::Off, None), "這個角色沒有的設定");
        assert_eq!(hit(&v, QUICK, 750, 520), Some(Act::Tab(QUICK_EDIT)));
    }

    #[test]
    fn pages_do_not_overlap_when_full() {
        let pages = filled(&default_ids());
        for p in std::iter::once(QUICK).chain(QUICK_EDIT..QUICK_SET + GROUPS.len()) {
            let mut seen = std::collections::HashSet::new();
            for c in &pages[p] {
                assert!((0..4).contains(&c.row) && c.col + c.span <= 3, "{c:?}");
                for x in c.col..c.col + c.span {
                    assert!(seen.insert((x, c.row)), "{p} {c:?}");
                }
            }
        }
        assert_eq!(pages[QUICK].len(), 12);
        assert_eq!(pages[QUICK_SET + 1][5].label, "6 邪惡攻擊");
    }

    #[test]
    fn picking_adds_removes_and_stops_when_full() {
        let mut ids = vec!["fight".to_owned()];
        assert!(pick(&mut ids, 1).contains("第 2 格"));
        pick(&mut ids, 0);
        assert_eq!(ids, ["aoe"]);
        let mut full = default_ids();
        let spare = ITEMS.iter().position(|i| !full.iter().any(|x| x == i.id)).unwrap();
        assert!(pick(&mut full, spare).contains("滿了"));
        assert_eq!(full, default_ids());
    }

    #[test]
    fn back_goes_up_one_level() {
        let mut p = vec![0];
        for a in [Act::Tab(QUICK), Act::Tab(QUICK_EDIT), Act::Tab(QUICK_SET + 2), Act::QuickPick(3)] {
            go(&mut p, a);
        }
        assert_eq!(p, [QUICK, QUICK_EDIT, QUICK_SET + 2]);
        go(&mut p, Act::Back);
        go(&mut p, Act::Back);
        assert_eq!(p, [QUICK]);
    }
}
