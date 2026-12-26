//! S31 上的「控制台」：把主控台常用的設定畫成大按鈕送到 S31，不用切出遊戲就能改。
//!
//! 背景執行緒每 0.25 秒用 UDP `panel` 問 S31 有沒有打開控制台（打開時加快），有變動才重畫一張 1024×608 的圖，
//! 用 HTTP 送到 `/guide/panel`（格式見韌體 main/guide.h）。換分頁在背景直接做；其他按鈕交給主控台的畫面迴圈執行，
//! 走的是和電腦上同一套函式，所以兩邊看到的設定永遠一樣。
//!
//! 需要打字或抓座標的設定不放這裡。開始戰鬥循環與開始釣魚要按兩次，停止按一次就停。
//!
//! 戰鬥循環在跑時，問的時候帶上 `fight`，S31 就會自己換成「戰鬥畫面」，停止後回主頁。角色提醒也是這樣跳出來的。

use crate::game_status::Reminders;
use crate::quest_guide::{post_to, render::Canvas};
use crate::transport::OutputMode;
use crate::{ConnState, ControllerApp};
use eframe::egui;
use serde_json::Value;
use std::net::UdpSocket;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 分頁：名稱、頁碼
const TABS: [(&str, usize); 7] = [("快捷", QUICK), ("戰鬥", 0), ("技能", SKILLS), ("防護", GUARDS), ("群怪", CROWD), ("釣魚", FISHING), ("其他", MENU)];
const SKILLS: usize = 1;
const GUARDS: usize = 2;
const CROWD: usize = 3;
const FISHING: usize = 4;
const MENU: usize = 5;
// 細部頁：從上面那幾頁進去，按「返回」回來
const PROFILES: usize = 6;
/// 戰鬥畫面：沒有分頁列，戰鬥循環在跑才有
const FIGHT: usize = 7;
const ORDER: usize = 8;
const BOSS_ORDER: usize = 9;
const AOE_LIST: usize = 10;
const GUARD_MORE: usize = 11;
const KEY_LIST: usize = 12;
const FISH_MORE: usize = 13;
const SCREEN: usize = 14;
const LIFE: usize = 15;
const PARTY: usize = 16;
const AWAY: usize = 17;
/// 角色提醒
const REMIND: usize = 18;
/// 戰後報告；和戰鬥畫面一樣沒有分頁列
const REPORT: usize = 19;
/// 總覽：沒在戰鬥時
const HOME: usize = 20;
/// 自己挑的常用設定；挑選項目的頁，後面接著每一類各一頁
const QUICK: usize = 21;
const QUICK_EDIT: usize = 22;
const QUICK_SET: usize = 23;
/// 副本攻略：選資料片、選副本
const DUNGEON: usize = QUICK_SET + quick::GROUPS.len();
const DUNGEON_IN: usize = DUNGEON + 1;
/// 木樁測試；上面和戰後報告長得一樣
const DUMMY: usize = DUNGEON_IN + 1;
/// 一鍵檢查
const CHECK: usize = DUMMY + 1;
/// 抓不到色塊的警告
const LOST: usize = CHECK + 1;
/// 遊戲介面：重新抓座標、標準介面
const LAYOUT: usize = LOST + 1;
const PAGES: usize = LAYOUT + 1;

fn bare(page: usize) -> bool {
    matches!(page, FIGHT | REPORT | HOME | DUMMY | LOST)
}

/// 從這裡開始是選按鍵的頁：PICK＋第幾個按鍵
const PICK: usize = 50;
/// 戰鬥畫面的字一直在變，送圖不要比這個快
const FIGHT_EVERY: Duration = Duration::from_millis(450);
/// 一頁最多幾個角色；最後一格留給「返回」
const PROFILE_MAX: usize = 11;
const CONFIRM: Duration = Duration::from_secs(5);
/// 主控台的畫面迴圈這麼久沒動，多半是視窗縮到最小了
const STALE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Tab(usize),
    /// 回上一頁
    Back,
    Combat,
    Aoe,
    Scene(&'static str),
    Connect,
    Pause,
    CombatMode,
    Profile(usize),
    Fish,
    FishAudio,
    FishGameSound,
    FishReset,
    Speaker,
    Guard(&'static str, bool),
    Foreground,
    Side,
    Quality,
    Link,
    Touch,
    Sound,
    Quest,
    AutoMode,
    /// 叫 S31 打開任務攻略
    Guide,
    /// 打開遊戲裡亮著、設定檔卻沒開的技能
    OpenLit,
    /// 重新套用職業循環
    Reapply,
    /// 數字的 －（-1）／＋（1）
    Step(&'static str, i8),
    /// 設定檔裡的開關
    Flag(&'static str),
    /// 輪流換下一個選項
    Next(&'static str),
    SetKey(usize, &'static str),
    /// 第一排第幾格技能：開關、往前排、王戰往前排、群怪名單
    Slot(u8),
    Up(u8),
    BossUp(u8),
    AoePick(u8),
    AoeClear,
    CharSync,
    AutoUdp,
    StopAll,
    /// 批量加工開始／停止
    Prof,
    Away,
    Alert(u8),
    /// 看過提醒了
    Seen,
    /// 要不要自己跳出提醒
    Remind,
    /// 打完要不要自己跳出報告
    Report,
    /// 沒在戰鬥時要不要顯示總覽
    Home,
    ShowQuest(u32),
    /// 快捷頁加入或拿掉第幾個項目
    QuickPick(u8),
    QuickReset,
    /// 選第幾個資料片
    DungeonTier(u8),
    /// 在攻略畫面列出這個副本的首領
    DungeonShow(u16),
    /// 進副本要不要自己顯示首領攻略
    BossAuto,
    /// 把魔獸叫到最前面
    Wow,
    /// S31 切到遊戲模式
    GameMode,
    /// 把插件更新到遊戲資料夾
    AddonSync,
    /// 一鍵檢查：說明第幾項
    Tell(u8),
    /// 重新抓色塊座標並重新載入
    Locate,
    /// 遊戲介面：套用、存成標準、還原、重新載入
    Layout(crate::layout_std::What),
    /// 抓不到色塊，先不管
    Hush,
    /// 木樁測試：start、stop、more、apply、close
    Dummy(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Plain,
    /// 開著或選中的
    On,
    /// 等第二次確認
    Ask,
    /// 現在不能按
    Off,
}

#[derive(Clone, Debug, PartialEq)]
struct Cell {
    /// 一列分成幾欄；第幾欄、佔幾欄、第 0～3 列
    cols: i32,
    col: i32,
    span: i32,
    row: i32,
    label: String,
    value: String,
    look: Look,
    act: Option<Act>,
}

fn cell(col: i32, row: i32, label: impl Into<String>, value: impl Into<String>, look: Look, act: Act) -> Cell {
    Cell { cols: 3, col, span: 1, row, label: label.into(), value: value.into(), look, act: Some(act) }
}

/// 開關：字也寫出來，不只靠顏色
fn switch(col: i32, row: i32, label: &str, on: bool, act: Act) -> Cell {
    cell(col, row, label, if on { "開" } else { "關" }, if on { Look::On } else { Look::Plain }, act)
}

impl Cell {
    fn wide(mut self, span: i32) -> Self {
        self.span = span;
        self
    }

    /// 只是顯示，不能按
    fn still(mut self) -> Self {
        self.act = None;
        self
    }

    /// (x, y, 寬, 高)
    fn rect(&self) -> (i32, i32, i32, i32) {
        const GAP: i32 = 13;
        let w = (944 + GAP) / self.cols - GAP;
        (40 + self.col * (w + GAP), 152 + self.row * 110, self.span * w + (self.span - 1) * GAP, 98)
    }
}

/// 分頁按鈕；右上角 (812,16) 是 S31 自己畫的「離開」
fn tab_rect(i: usize) -> (i32, i32, i32, i32) {
    (40 + i as i32 * 109, 16, 102, 68)
}

fn inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    (r.0..r.0 + r.2).contains(&x) && (r.1..r.1 + r.3).contains(&y)
}

fn hit(v: &View, page: usize, x: i32, y: i32) -> Option<Act> {
    let tab = (0..TABS.len()).find(|i| !bare(page) && inside(tab_rect(*i), x, y)).map(|i| Act::Tab(TABS[i].1));
    tab.or_else(|| {
        let cells = cells(v, page);
        let c = cells.iter().find(|c| c.look != Look::Off && inside(c.rect(), x, y))?;
        let r = c.rect();
        Some(match c.act? {
            Act::Step(id, _) => Act::Step(id, if x < r.0 + r.2 / 2 { -1 } else { 1 }),
            a => a,
        })
    })
}

fn cells(v: &View, page: usize) -> Vec<Cell> {
    if page >= PICK { sets::pick_cells(v, page - PICK) } else { v.pages[page].clone() }
}

/// 換頁：上面的分頁與戰鬥畫面從頭開始，其他的疊上去，之後能回來
fn go(path: &mut Vec<usize>, a: Act) {
    match a {
        Act::Tab(t) if t == FIGHT || TABS.iter().any(|x| x.1 == t) => *path = vec![t],
        Act::Tab(t) => path.push(t),
        Act::DungeonTier(_) => path.push(DUNGEON_IN),
        // 選好按鍵或角色就回上一頁
        Act::Back | Act::SetKey(..) | Act::Profile(_) | Act::Dummy("close") if path.len() > 1 => {
            path.pop();
        }
        _ => {}
    }
}

/// 主控台目前的樣子；每一頁都先算好，換分頁不用等
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    line: String,
    /// 這一行是提醒，用黃字
    warn: bool,
    pages: [Vec<Cell>; PAGES],
    fight: fight::FightTop,
    report: report::ReportTop,
    dummy: report::ReportTop,
    home: home::HomeTop,
    /// 檢查頁上面那一行，要不要用黃字
    check: (String, bool),
    lost: lost::LostTop,
    /// 角色提醒頁上面那一行
    remind: String,
    /// 各個可以改的按鍵現在是什麼，順序同 `sets::KEYS`
    keys: Vec<String>,
}

fn blank() -> [Vec<Cell>; PAGES] {
    std::array::from_fn(|_| Vec::new())
}

impl Default for View {
    fn default() -> Self {
        Self { line: String::new(), warn: false, pages: blank(), fight: Default::default(), report: Default::default(), dummy: Default::default(), home: Default::default(), check: Default::default(), lost: Default::default(), remind: String::new(), keys: Vec::new() }
    }
}

/// 這一頁畫出來會不會一樣
fn same_page(a: &View, b: &View, tab: usize) -> bool {
    a.line == b.line && a.warn == b.warn && cells(a, tab) == cells(b, tab) && (tab != FIGHT || a.fight == b.fight) && (tab != REMIND || a.remind == b.remind) && (tab != REPORT || a.report == b.report) && (tab != DUMMY || a.dummy == b.dummy) && (tab != HOME || a.home == b.home) && (tab != CHECK || a.check == b.check) && (tab != LOST || a.lost == b.lost)
}

/// `root`：上面亮哪個分頁
fn draw(v: &View, root: usize, tab: usize) -> Option<Vec<u8>> {
    const BG: u32 = 0x000B_0D10;
    const LINE: u32 = 0x0028_2E38;
    const KEY: u32 = 0x0016_1A20;
    const TEXT: u32 = 0x00EC_F0F5;
    const SUB: u32 = 0x0096_A0AE;
    const DIM: u32 = 0x007C_8696;
    const BLUE: u32 = 0x004F_B3FF;
    const GREEN: u32 = 0x0058_D68D;
    const YELLOW: u32 = 0x00FF_C848;
    let mut c = Canvas::new()?;
    c.fill(0, 0, 1024, 608, BG);
    if tab == FIGHT {
        let f = &v.fight;
        c.font(48);
        let head = c.cut(&f.head, 740);
        c.text(40, 16, &head, if f.good { GREEN } else if v.warn { YELLOW } else { TEXT });
        c.fill(40, 146, 944, 2, LINE);
        c.font(24);
        c.text(40, 156, "剛按的技能", SUB);
        c.text(678, 156, "最近的按鍵", SUB);
        for (i, (label, _)) in f.info.iter().enumerate() {
            let label = c.cut(label, 306);
            c.text(40 + i as i32 * 319, 266, &label, SUB);
        }
        c.font(44);
        let skill = c.cut(&f.skill, 620);
        c.text(40, 188, &skill, TEXT);
        for (i, (_, value)) in f.info.iter().enumerate() {
            let value = c.cut(value, 306);
            c.text(40 + i as i32 * 319, 298, &value, TEXT);
        }
        c.font(34);
        let recent = c.cut(&f.recent, 306);
        c.text(678, 196, &recent, TEXT);
    }
    if tab == LOST {
        const RED: u32 = 0x00B9_1C1C;
        c.fill(0, 0, 1024, 146, RED);
        c.font(56);
        c.text(40, 14, "抓不到遊戲色塊", 0x00FF_FFFF);
        c.font(44);
        let what = c.cut(&v.lost.what, 944);
        c.text(40, 172, &what, TEXT);
        c.font(30);
        let how = c.cut(&v.lost.how, 944);
        c.text(40, 244, &how, TEXT);
        c.font(26);
        let more = c.cut(&v.lost.more, 944);
        c.text(40, 302, &more, YELLOW);
    }
    if tab == HOME {
        c.font(48);
        let head = c.cut(&v.home.head, 740);
        c.text(40, 16, &head, TEXT);
        c.fill(40, 138, 944, 6, LINE);
        if let Some(p) = v.home.xp {
            c.fill(40, 138, 944 * p.min(100) as i32 / 100, 6, BLUE);
        }
    }
    if matches!(tab, REPORT | DUMMY) {
        let r = if tab == DUMMY { &v.dummy } else { &v.report };
        c.font(48);
        let head = c.cut(&r.head, 740);
        c.text(40, 16, &head, TEXT);
        c.fill(40, 146, 944, 2, LINE);
        for (i, (name, part, value)) in r.rows.iter().enumerate() {
            let y = 162 + i as i32 * 56;
            c.font(30);
            let name = c.cut(name, 250);
            c.text(40, y, &name, TEXT);
            if *part > 0 {
                c.fill(306, y + 13, (320 * part / 1000).max(3), 14, BLUE);
            }
            c.font(26);
            let value = c.cut(value, 330);
            c.text(654, y + 3, &value, TEXT);
        }
        c.font(28);
        for (i, t) in r.tips.iter().enumerate() {
            let t = c.cut(t, 944);
            c.text(40, if r.rows.is_empty() { 172 + i as i32 * 54 } else { 392 + i as i32 * 40 }, &t, TEXT);
        }
    }
    for (i, (t, page)) in TABS.iter().enumerate().filter(|_| !bare(tab)) {
        let (x, y, w, h) = tab_rect(i);
        let on = *page == root;
        c.fill(x, y, w, h, if on { BLUE } else { LINE });
        c.font(32);
        c.text(x + (w - c.width(t)) / 2, y + 12, t, if on { BG } else { TEXT });
    }
    c.font(28);
    let line = match tab.checked_sub(PICK).and_then(|i| sets::KEYS.get(i)) {
        Some(k) => format!("「{}」要按哪個鍵？S+ 是 Shift", k.1),
        None if tab == REMIND => v.remind.clone(),
        None if tab == REPORT => v.report.line.clone(),
        None if tab == DUMMY && !v.warn => v.dummy.line.clone(),
        None if tab == HOME => v.home.line.clone(),
        None if tab == CHECK => v.check.0.clone(),
        None if tab == LOST => "已停止送按鍵，免得亂按".to_owned(),
        None => v.line.clone(),
    };
    let line = c.cut(&line, 944);
    let warn = if tab == CHECK { v.check.1 } else { v.warn };
    c.text(40, 98, &line, if tab == LOST { 0x00FF_FFFF } else if warn && !matches!(tab, REPORT | HOME) && (tab != REMIND || v.remind == v.line) { YELLOW } else { SUB });
    for b in &cells(v, tab) {
        let (x, y, w, h) = b.rect();
        let (bg, fg, sub) = match b.look {
            Look::Plain => (LINE, TEXT, SUB),
            Look::On => (GREEN, BG, BG),
            Look::Ask => (YELLOW, BG, BG),
            Look::Off => (KEY, DIM, DIM),
        };
        c.fill(x, y, w, h, bg);
        if let Some(Act::Step(..)) = b.act {
            c.font(24);
            let label = c.cut(&b.label, w - 24);
            c.text(x + (w - c.width(&label)) / 2, y + 6, &label, sub);
            c.font(34);
            c.text(x + (w - c.width(&b.value)) / 2, y + 42, &b.value, fg);
            c.fill(x + 26, y + 62, 28, 5, BLUE);
            c.fill(x + w - 54, y + 62, 28, 5, BLUE);
            c.fill(x + w - 43, y + 51, 5, 28, BLUE);
            continue;
        }
        c.font(32);
        let label = c.cut(&b.label, w - 36);
        let x = if b.cols > 3 { x + (w - 36 - c.width(&label)) / 2 } else { x };
        c.text(x + 18, y + if b.value.is_empty() { 27 } else { 8 }, &label, fg);
        c.font(24);
        let value = c.cut(&b.value, w - 36);
        c.text(x + 18, y + 56, &value, sub);
    }
    c.jpeg()
}

/// S31 對 `panel` 的回答
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Answer {
    open: bool,
    have: i64,
    n: i64,
    x: i32,
    y: i32,
    v: i64,
    age: i64,
}

impl Answer {
    fn read(v: &Value) -> Option<Self> {
        if v["action"] != "panel" {
            return None;
        }
        let i = |k: &str| v[k].as_i64();
        Some(Self { open: v["open"] == true, have: i("have")?, n: i("n")?, x: i("x")? as i32, y: i("y")? as i32, v: i("v")?, age: i("age")? })
    }

    /// 有新的點選；剛連上時之前點的不算，板子重開機會從 0 算起，太久以前的也不理
    fn tapped(&self, seen: &mut Option<i64>) -> bool {
        seen.replace(self.n).is_some_and(|old| old != self.n) && self.n != 0 && self.age < 3000
    }
}

#[derive(Default)]
struct Shared {
    host: String,
    code: String,
    view: Option<View>,
    /// 畫面迴圈最近一次更新的時間
    at: Option<Instant>,
    open: bool,
    /// 正在打怪
    fighting: bool,
    /// 有幾場值得自己跳出報告
    worth: u64,
    /// 可以顯示總覽：開關打開、沒在釣魚
    home: bool,
    /// 木樁測試中
    dummy: bool,
    /// 正在看一鍵檢查那一頁
    checking: bool,
    /// 抓不到色塊，要跳出警告
    lost: bool,
}

pub struct S31Panel {
    shared: Arc<Mutex<Shared>>,
    acts: Receiver<Act>,
    /// 在別的執行緒做完的事要顯示的訊息
    notes: (Sender<String>, Receiver<String>),
    msg: Option<(String, Instant)>,
    ask: Option<(Act, Instant)>,
    built: Option<Instant>,
    /// 按過 －／＋ 還沒存的數字：（角色, 代號, 數字, 最後一次按的時間）
    pend: Option<(String, &'static str, u64, Instant)>,
    /// 提醒太多時看到第幾頁
    remind_at: usize,
    /// 報告看到第幾場，0＝最新
    report_at: usize,
    report_of: u32,
    /// 副本攻略：選資料片看到第幾頁、選了哪個、它的副本看到第幾頁
    dungeon: (usize, usize, usize),
    dummy: dummy::DummyTest,
    go: go::Go,
    check: check::Checker,
}

impl S31Panel {
    /// `live`：戰鬥循環是不是在跑
    pub fn start(ctx: egui::Context, title: String, live: Arc<AtomicBool>, reminders: Reminders) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (tx, acts) = mpsc::channel();
        if crate::ui_snapshot::snapshot_dir().is_none() {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name("s31-panel".to_owned()).spawn(move || serve(&s, &tx, &|| ctx.request_repaint(), &title, &live, &reminders));
        }
        Self { shared, acts, notes: mpsc::channel(), msg: None, ask: None, built: None, pend: None, remind_at: 0, report_at: 0, report_of: 0, dungeon: (0, 0, 0), dummy: Default::default(), go: Default::default(), check: Default::default() }
    }

    fn asked(&self, a: Act) -> bool {
        self.ask.is_some_and(|(b, t)| a == b && t.elapsed() < CONFIRM)
    }
}

/// 視窗縮到最小時畫面迴圈會停，按了沒反應。把視窗放回來，但墊在最底下，不搶走遊戲的焦點
#[cfg(windows)]
fn unminimize(title: &str) -> bool {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetWindowPos, ShowWindow, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE,
    };
    unsafe {
        let Ok(h) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) else { return false };
        if !IsIconic(h).as_bool() {
            return false;
        }
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    true
}

#[cfg(not(windows))]
fn unminimize(_title: &str) -> bool {
    false
}

/// S31 只在「要打開」從沒有變成有時才收掉攻略、點亮螢幕。總覽或提醒已經要它開著、
/// 上面又蓋著攻略或螢幕保護時開打，就先放開一下再要一次
fn regrab(told: bool, open: bool, now: Instant) -> Option<Instant> {
    (told && !open).then(|| now + Duration::from_millis(600))
}

/// 要不要請 S31 顯示戰鬥畫面
#[derive(Default)]
struct FightShow {
    on: bool,
    off_at: Option<Instant>,
}

impl FightShow {
    /// 回傳戰鬥循環是不是剛開始。改設定時會重啟一下，停不到 0.8 秒不算停
    fn step(&mut self, live: bool, now: Instant) -> bool {
        if live {
            self.off_at = None;
            return !std::mem::replace(&mut self.on, true);
        }
        if self.on && now.duration_since(*self.off_at.get_or_insert(now)) > Duration::from_millis(800) {
            self.on = false;
        }
        false
    }
}

fn serve(shared: &Mutex<Shared>, acts: &Sender<Act>, wake: &dyn Fn(), title: &str, live: &AtomicBool, reminders: &Reminders) {
    let mut show = FightShow::default();
    let mut pop = remind::Pop::default();
    let mut auto = report::AutoReport::default();
    let mut lost_pop = lost::Pop::default();
    let mut home = home::Home::default();
    let (mut screen, mut looked, mut wow) = (None::<String>, None::<Instant>, false);
    let mut hold = false;
    // 上一次跟 S31 說要不要打開；開打時要不要先放開一下
    let (mut told, mut gap) = (false, None::<Instant>);
    let mut guide = false;
    let mut posted: Option<Instant> = None;
    let mut link: Option<(String, UdpSocket)> = None;
    let mut seen = None;
    let mut path = vec![0];
    let mut version = 0;
    // 最近送出的幾版：點的是哪一版就照那一版的按鈕算，畫面剛換也不會按錯
    let mut sent: Vec<(i64, Vec<usize>, View)> = Vec::new();
    let mut open = false;
    let (mut retry, mut woke) = (Instant::now(), None::<Instant>);
    let mut buf = [0u8; 512];
    loop {
        std::thread::sleep(Duration::from_millis(if open { 60 } else { 250 }));
        let Ok((host, code, fighting, worth, home_on, dummy, lost)) = shared.lock().map(|s| (s.host.clone(), s.code.clone(), s.fighting, s.worth, s.home, s.dummy, s.lost)) else { return };
        let live_path = || if dummy { vec![FIGHT, DUMMY] } else { vec![FIGHT] };
        if host.is_empty() || code.len() != 6 {
            open = false;
            continue;
        }
        if link.as_ref().is_none_or(|l| l.0 != host) {
            link = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect((host.as_str(), 8888)).and(s.set_read_timeout(Some(Duration::from_millis(300)))).map(|()| (host.clone(), s))).ok();
            (seen, open) = (None, false);
        }
        let Some((_, sock)) = &link else { continue };
        if show.step(live.load(Ordering::SeqCst), Instant::now()) {
            // 從木樁測試開始的就留在那一頁
            if path.last() != Some(&DUMMY) {
                path = live_path();
            }
            gap = regrab(told, open, Instant::now());
        }
        let now = remind::Now { at: Instant::now(), pops: reminders.pops(), open, live: show.on, fighting, quiet: reminders.guide_quiet() };
        hold |= pop.step(&now, &mut path);
        // 停在主頁多久、總覽是被攻略蓋住還是按了離開，都要問 S31
        let every = Duration::from_secs(if home.up() { 1 } else { 5 });
        if !home.curious(open, show.on) {
            screen = None;
        }
        // 總覽開著時也要看魔獸還在不在：關掉遊戲就收起來，不擋住副屏
        if home_on && looked.is_none_or(|t| t.elapsed() >= every) {
            looked = Some(Instant::now());
            wow = crate::remote_input::wow_running();
            screen = if wow && home.curious(open, show.on) { home::screen_now(&host) } else { None };
        }
        let at = home::Now { at: now.at, on: home_on && wow, open, live: show.on, pop: pop.up(), screen: screen.as_deref() };
        hold |= home.step(&at, &mut path);
        auto.step(worth, open, fighting, now.at, &mut path);
        // 最要緊，蓋過其他的；S31 上正蓋著攻略也要讓它跳出來
        if lost_pop.step(lost, &mut path) {
            gap = regrab(told, open, Instant::now()).or(gap);
        }
        let tab = path[path.len() - 1];
        // 停止時如果正在看控制台其他頁，就留著，等人自己離開
        hold = open && (show.on || lost || (hold && tab != FIGHT));
        if !show.on && tab == FIGHT && show.off_at.is_some_and(|t| t.elapsed() > Duration::from_millis(1600)) {
            path = vec![0];
        }
        told = (show.on || hold || pop.up() || home.up()) && gap.is_none_or(|t| Instant::now() >= t);
        let ask = serde_json::json!({ "action": "panel", "fight": told, "guide": std::mem::take(&mut guide) });
        let _ = sock.send(ask.to_string().as_bytes());
        let answer = sock.recv(&mut buf).ok().and_then(|n| serde_json::from_slice(&buf[..n]).ok()).as_ref().and_then(Answer::read);
        let Some(a) = answer else { continue };
        if a.open != open {
            open = a.open;
            if let Ok(mut s) = shared.lock() {
                s.open = open;
                s.view = None;
            }
            if show.on {
                path = live_path();
            } else if path[0] == FIGHT || (path[0] == REMIND && !pop.up()) || (path[0] == HOME && !home.up()) {
                path = vec![0];
            } else {
                path.truncate(1);
            }
            if lost {
                path.push(LOST);
            }
            sent.clear();
            wake();
        }
        if a.tapped(&mut seen) {
            let act = sent.iter().find(|s| s.0 == a.v).and_then(|(_, p, v)| hit(v, p[p.len() - 1], a.x, a.y));
            posted = None;
            auto.stay();
            match act {
                Some(act @ (Act::Tab(_) | Act::Back)) => go(&mut path, act),
                Some(Act::Guide) => {
                    guide = true;
                    reminders.reading_guide();
                }
                Some(Act::Seen) if pop.up() => pop.close(show.on, &mut path),
                Some(Act::Seen) if path.len() < 2 => path = vec![if show.on { FIGHT } else { 0 }],
                Some(Act::Seen) => go(&mut path, Act::Back),
                Some(act) => {
                    if matches!(act, Act::ShowQuest(_) | Act::DungeonShow(_)) {
                        reminders.reading_guide();
                    }
                    go(&mut path, act);
                    let _ = acts.send(act);
                    wake();
                }
                None => {}
            }
        }
        if !open {
            continue;
        }
        let Ok((view, stale)) = shared.lock().map(|s| (s.view.clone(), s.at.is_none_or(|t| t.elapsed() > STALE))) else { return };
        if stale {
            wake();
            if woke.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                woke = Some(Instant::now());
                unminimize(title);
            }
        }
        let Some(view) = view else { continue };
        let tab = path[path.len() - 1];
        if let Ok(mut s) = shared.lock() {
            if std::mem::replace(&mut s.checking, tab == CHECK) != (tab == CHECK) {
                wake();
            }
        }
        let same = sent.last().is_some_and(|(n, p, v)| *n == a.have && *p == path && same_page(v, &view, tab));
        let soon = tab == FIGHT && posted.is_some_and(|t| t.elapsed() < FIGHT_EVERY);
        if same || soon || Instant::now() < retry {
            continue;
        }
        let Some(jpg) = draw(&view, path[0], tab) else { continue };
        version = version % 9999 + 1;
        if post_to(&host, &code, &format!("/guide/panel?v={version}"), &jpg).is_ok() {
            posted = Some(Instant::now());
            sent.push((version, path.clone(), view));
            if sent.len() > 4 {
                sent.remove(0);
            }
        } else {
            retry = Instant::now() + Duration::from_secs(1);
        }
    }
}

/// 紀錄裡的訊息去掉前面的「[分類]」與字型畫不出來的圖示
fn plain(msg: &str) -> String {
    let m = msg.trim();
    let m = m.strip_prefix('[').and_then(|r| r.split_once(']')).map_or(m, |(_, r)| r);
    m.chars().filter(|c| (*c as u32) < 0x1_0000 && !('\u{2600}'..='\u{27BF}').contains(c) && *c != '\u{FE0F}').collect::<String>().trim().to_owned()
}

impl ControllerApp {
    /// 每一輪畫面迴圈呼叫：執行 S31 上按的，再把最新的樣子交給背景
    pub(crate) fn tick_s31_panel(&mut self) {
        // 截圖模式：每一頁各存一張
        if let Some(dir) = crate::ui_snapshot::snapshot_dir() {
            if self.s31_panel.built.is_none() {
                self.s31_panel.built = Some(Instant::now());
                self.cl_refresh(false);
                self.load_slots();
                self.snapshot_status();
                self.snapshot_fight();
                self.snapshot_check();
                self.snapshot_locate(true);
                self.snapshot_layout();
                let v = self.panel_view();
                for i in (0..PAGES).chain([PICK]) {
                    let _ = std::fs::write(dir.join(format!("panel_{i}.jpg")), draw(&v, if (QUICK..DUNGEON).contains(&i) { QUICK } else { i.min(MENU) }, i).unwrap_or_default());
                }
                self.snapshot_locate(false);
                for (name, top, cells) in dummy::samples() {
                    let mut v = View { dummy: top, ..View::default() };
                    v.pages[DUMMY] = cells;
                    let _ = std::fs::write(dir.join(format!("panel_dummy_{name}.jpg")), draw(&v, MENU, DUMMY).unwrap_or_default());
                }
            }
            return;
        }
        self.tick_fight_watch();
        self.tick_dummy();
        let watch = self.s31_panel.shared.lock().is_ok_and(|s| s.open);
        self.tick_layout(watch);
        let mut did = false;
        while let Ok(a) = self.s31_panel.acts.try_recv() {
            self.panel_do(a);
            did = true;
        }
        did |= self.tick_go();
        let checking = self.s31_panel.shared.lock().is_ok_and(|s| s.open && s.checking);
        did |= self.tick_check(checking);
        if let Some(m) = self.panel_settle(false) {
            self.push_log(format!("[S31 控制台] {m}"));
            self.s31_panel.msg = Some((m, Instant::now()));
            did = true;
        }
        while let Ok(m) = self.s31_panel.notes.1.try_recv() {
            self.push_log(format!("[S31 控制台] {m}"));
            self.s31_panel.msg = Some((m, Instant::now()));
            did = true;
        }
        let fighting = self.vision.is_combat_running() && self.vision.snapshot().decision.is_some_and(|d| d.node_combat);
        let home = self.s31_home && !self.panel_fishing();
        // 換了一場就從最新的看起
        let worth = if self.s31_report { self.fight.log.worth } else { 0 };
        if std::mem::replace(&mut self.s31_panel.report_of, self.fight.log.count) != self.fight.log.count {
            self.s31_panel.report_at = 0;
        }
        let open = match self.s31_panel.shared.lock() {
            Ok(mut s) => {
                s.at = Some(Instant::now());
                s.fighting = fighting;
                s.worth = worth;
                s.home = home;
                s.dummy = self.s31_panel.dummy.running();
                s.lost = self.locate.alarm().is_some();
                if s.host != self.s31_host || s.code != self.s31_code {
                    (s.host, s.code) = (self.s31_host.clone(), self.s31_code.clone());
                }
                s.open && (s.view.is_none() || did || self.s31_panel.built.is_none_or(|t| t.elapsed() >= Duration::from_millis(140)))
            }
            Err(_) => false,
        };
        if open {
            self.cl_refresh(false);
            self.load_slots();
            let v = self.panel_view();
            self.s31_panel.built = Some(Instant::now());
            if let Ok(mut s) = self.s31_panel.shared.lock() {
                s.view = Some(v);
            }
        }
    }

    fn panel_fishing(&self) -> bool {
        let s = self.s31_probe.state();
        self.fishing_telemetry.armed || (s.alive() && s.fish)
    }

    fn panel_view(&self) -> View {
        let sum = self.active_profile_summary();
        let dry = self.transport.output_mode() == OutputMode::DryRun;
        let open = self.transport.is_open();
        let fight = self.vision.is_combat_running();
        let fishing = self.panel_fishing();
        let board = self.s31_probe.state();
        let ready = self.ready();

        let (top, why, p5) = self.fight_page();
        let need = self.cl_need();

        // 上面那一行：剛做的事，沒有就說明現在的狀況
        let said = self.s31_panel.msg.as_ref().filter(|m| m.1.elapsed() < Duration::from_secs(6)).map(|m| m.0.clone());
        let (mut remind, page) = self.remind_page();
        if let Some(m) = &said {
            remind = m.clone();
        }
        let told = said.clone();
        let (line, warn) = match said {
            Some(m) => {
                let bad = ["失敗", "錯誤", "無法", "請先", "沒有存檔", "找不到", "不能", "沒辦法", "沒有放"].iter().any(|w| m.contains(w));
                (m, bad)
            }
            None if fight => why,
            None if need.is_some() => (format!("{}，請重新套用循環", need.unwrap_or_default()), true),
            None => {
                let who = if self.selected_profile.is_empty() { "沒有角色設定檔" } else { &self.selected_profile };
                let conn = match self.conn_state {
                    _ if dry && open => "模擬模式，不會真的送按鍵",
                    ConnState::Idle => "按鍵沒有連線",
                    ConnState::Waiting => "正在等板子回覆",
                    ConnState::Connected if self.board_s31 && board.alive() && !board.game => "已連線；S31 要在遊戲模式才會送按鍵",
                    ConnState::Connected => "按鍵已連線",
                };
                (format!("{who}　{conn}"), false)
            }
        };

        let link = |col, row| match (open, self.conn_state) {
            (false, _) => cell(col, row, "連線", "按一下連線", Look::Plain, Act::Connect),
            (true, ConnState::Connected) => cell(col, row, "已連線", "按一下中斷並全部停止", Look::On, Act::Connect),
            (true, _) => cell(col, row, "等待回覆", "按一下中斷", Look::Plain, Act::Connect),
        };

        // 戰鬥
        let aoe = self.vision.is_aoe_active();
        let combat = if fight {
            cell(0, 0, "停止戰鬥循環", "執行中，按一下就停", Look::On, Act::Combat)
        } else if fishing {
            cell(0, 0, "開始戰鬥循環", "正在釣魚，要先停止釣魚", Look::Off, Act::Combat)
        } else if open && dry {
            // 連線了又特地選模擬：照模擬跑
            let ask = self.s31_panel.asked(Act::Combat);
            cell(0, 0, if ask { "再按一次開始" } else { "開始戰鬥循環" }, "模擬，不會真的送按鍵", if ask { Look::Ask } else { Look::Plain }, Act::Combat)
        } else {
            go::start_cell((0, 0), "開始戰鬥循環", "會開始自動送戰鬥按鍵", ready, self.s31_panel.go.waiting(Act::Combat), self.s31_panel.asked(Act::Combat), Act::Combat)
        };
        let scene = |col, id: &'static str, label| {
            let on = self.active_scene_id == id;
            cell(col, 1, label, if on { "使用中" } else { "" }, if on { Look::On } else { Look::Plain }, Act::Scene(id))
        };
        let manual = sum.as_ref().is_some_and(|s| s.combat_mode == "manual_first_hit");
        let names = self.loaded_config.doc.as_ref().map(|d| d.profile_names()).unwrap_or_default();
        let who = format!("角色設定檔：{}", self.selected_profile);
        let p0 = vec![
            combat.clone().wide(2),
            cell(2, 0, if aoe { "群怪" } else { "單體" }, if aoe { "按一下換成單體" } else { "按一下換成群怪" }, if aoe { Look::On } else { Look::Plain }, Act::Aoe),
            scene(0, "solo", "練等單刷"),
            scene(1, "dungeon", "五人副本"),
            scene(2, "dummy", "打木樁"),
            link(0, 2),
            match (fight, self.vision.is_paused()) {
                (false, _) if self.s31_panel.asked(Act::Reapply) => cell(1, 2, "再按一次套用", "會寫進設定檔，先自動備份", Look::Ask, Act::Reapply),
                (false, _) if need.is_some() => cell(1, 2, "重新套用循環", "等級或專精變了，要按兩次", Look::Plain, Act::Reapply),
                (false, _) => cell(1, 2, "重新抓座標", "技能不放、心跳斷掉時按", if self.locate.searching() { Look::Off } else { Look::Plain }, Act::Locate),
                (true, false) => cell(1, 2, "暫停送鍵", "循環照跑，先不按", Look::Plain, Act::Pause),
                (true, true) => cell(1, 2, "繼續送鍵", "暫停中", Look::Ask, Act::Pause),
            },
            cell(2, 2, "開戰方式", if manual { "第一下自己打" } else { "自動開戰" }, Look::Plain, Act::CombatMode),
            if fight {
                cell(0, 3, "回到戰鬥畫面", who, Look::Plain, Act::Tab(FIGHT)).wide(2)
            } else {
                cell(0, 3, who, format!("共 {} 個，按一下選別的", names.len()), Look::Plain, Act::Tab(PROFILES)).wide(2)
            },
            cell(2, 3, "戰後報告", if self.fight.log.count == 0 { "還沒有打過".to_owned() } else { format!("這次打了 {} 場", self.fight.log.count) }, Look::Plain, Act::Tab(REPORT)),
        ];

        // 釣魚
        let t = &self.fishing_telemetry;
        let cfg = &self.fishing_cfg;
        let fish = if fishing {
            cell(0, 0, "停止釣魚", "釣魚中，按一下就停", Look::On, Act::Fish)
        } else if fight {
            cell(0, 0, "開始釣魚", "戰鬥循環執行中，要先停止", Look::Off, Act::Fish)
        } else {
            go::start_cell((0, 0), "開始釣魚", "角色要先站好、面向水面", ready, self.s31_panel.go.waiting(Act::Fish), self.s31_panel.asked(Act::Fish), Act::Fish)
        };
        let info = |col, label: String, value: &str| Cell { cols: 3, col, span: 1, row: 1, label, value: value.to_owned(), look: Look::Plain, act: None };
        let count = |n: u32| if open { n.to_string() } else { "－".to_owned() };
        let rate = t.success_rate_pct().filter(|_| open).map_or("－".to_owned(), |r| format!("{r:.0}%"));
        let p1 = vec![
            fish.wide(2),
            link(2, 0),
            info(0, count(t.casts), "甩竿次數"),
            info(1, count(t.catches), "上鉤次數"),
            info(2, rate, if open { "成功率" } else { "成功率（連線後才有）" }),
            switch(0, 2, "釣魚自動切喇叭", cfg.boot_auto_audio, Act::FishAudio),
            switch(1, 2, "釣魚自動切音效", cfg.sync_game_sound, Act::FishGameSound),
            cell(2, 2, "次數歸零", "", if open { Look::Plain } else { Look::Off }, Act::FishReset),
            if board.speaker {
                cell(0, 3, "電腦聲音：S31", "按一下切回電腦喇叭", Look::On, Act::Speaker).wide(2)
            } else {
                cell(0, 3, "電腦聲音：電腦喇叭", "按一下切到 S31", Look::Plain, Act::Speaker).wide(2)
            },
            cell(2, 3, "釣魚細部", "門檻、魚餌、按鍵…", Look::Plain, Act::Tab(FISH_MORE)),
        ];

        // 安全與戰術
        let mut p2 = vec![switch(2, 0, "只在魔獸最前面", self.require_wow_foreground, Act::Foreground)];
        if let Some(s) = &sum {
            let patch = Self::draft_from_summary(s);
            let all = [
                (0, 0, "hb", "心跳監控"),
                (1, 0, "id", "角色身分比對"),
                (0, 1, "cast", "施法防打斷"),
                (1, 1, "lowhp", "低血保命"),
                (2, 1, "int", "自動斷法"),
                (0, 2, "disp", "優先驅散"),
                (1, 2, "boss", "王戰順序"),
            ];
            for (col, row, id, label) in all {
                if let Some((on, key)) = crate::phone_tactics::guard_state(&patch, id) {
                    let mut c = switch(col, row, label, on, Act::Guard(id, !on));
                    if !key.is_empty() {
                        c.value += &format!("　按鍵 {}", sets::key_name(&key));
                    }
                    p2.push(c);
                }
            }
        }
        p2.push(cell(0, 3, "防護細部", "間隔、靈敏度", Look::Plain, Act::Tab(GUARD_MORE)));
        p2.push(cell(1, 3, "改按鍵", "保命、斷法、驅散…", Look::Plain, Act::Tab(KEY_LIST)).wide(2));

        // 畫面與任務
        use crate::side_screen::LinkPref;
        let quality = match (self.side_screen_fast, self.side_screen_high) {
            (true, _) => "速度優先",
            (false, true) => "高畫質",
            (false, false) => "一般畫質",
        };
        let how = match self.side_screen_link {
            LinkPref::Auto => "自動",
            LinkPref::Usb => "只用 USB",
            LinkPref::Wifi => "只用 Wi-Fi",
        };
        let p3 = vec![
            switch(0, 0, "電腦副屏", self.side_screen.is_some(), Act::Side),
            cell(1, 0, "副屏畫質", quality, Look::Plain, Act::Quality),
            cell(2, 0, "副屏傳輸", how, Look::Plain, Act::Link),
            switch(0, 1, "點副屏操作電腦", self.side_screen_touch, Act::Touch),
            switch(1, 1, "S31 播電腦聲音", self.side_screen_sound, Act::Sound),
            switch(2, 1, "隨魔獸換模式", self.s31_auto_mode, Act::AutoMode),
            switch(0, 2, "點任務顯示攻略", self.quest_guide_on, Act::Quest),
            switch(0, 3, "打完顯示報告", self.s31_report, Act::Report),
            switch(1, 3, "沒事顯示總覽", self.s31_home, Act::Home),
        ];

        let mut p4: Vec<Cell> = names
            .iter()
            .take(PROFILE_MAX)
            .enumerate()
            .map(|(i, n)| {
                let on = *n == self.selected_profile;
                cell(i as i32 % 3, i as i32 / 3, n.clone(), if on { "使用中" } else { "" }, if on { Look::On } else { Look::Plain }, Act::Profile(i))
            })
            .collect();
        p4.push(cell(2, 3, "返回", if names.len() > PROFILE_MAX { "其餘的請在電腦上選" } else { "" }, Look::Plain, Act::Back));
        let mut pages = blank();
        (pages[0], pages[FISHING], pages[GUARDS], pages[SCREEN], pages[PROFILES], pages[FIGHT]) = (p0, p1, p2, p3, p4, p5);
        let keys = self.panel_keys(sum.as_ref());
        self.more_pages(sum.as_ref(), &keys, &mut pages);
        pages[REMIND] = page;
        let save = sum.as_ref().is_some_and(|s| s.reflex_guard.lowhp_enabled);
        let (report, page) = self.report_page(fight, save);
        pages[REPORT] = page;
        let (dummy, page) = self.dummy_page();
        pages[DUMMY] = page;
        let (home, page) = self.home_page(&combat);
        pages[HOME] = page;
        let (mut check, page) = self.check_page(&combat);
        pages[CHECK] = page;
        if let Some(m) = told {
            check = (m, warn);
        }
        let (lost, page) = self.lost_page();
        pages[LOST] = page;
        pages[LAYOUT] = self.layout_info(layout::page);
        dungeon::fill(crate::boss_data::index(), self.s31_panel.dungeon, self.s31_boss, &mut pages);
        quick::fill(&self.s31_quick, self.s31_panel.asked(Act::QuickReset), &mut pages);
        View { line, warn, pages, fight: top, report, dummy, home, check, lost, remind, keys }
    }
}

#[path = "s31_panel_do.rs"]
mod actions;

#[path = "s31_panel_check.rs"]
mod check;

#[path = "s31_panel_lost.rs"]
mod lost;

#[path = "s31_panel_std.rs"]
mod layout;

#[path = "s31_panel_go.rs"]
mod go;

#[path = "s31_panel_sets.rs"]
mod sets;

#[path = "s31_panel_remind.rs"]
mod remind;

#[path = "s31_panel_report.rs"]
mod report;

#[path = "s31_panel_home.rs"]
mod home;

#[path = "s31_panel_dungeon.rs"]
mod dungeon;

#[path = "s31_panel_dummy.rs"]
mod dummy;

#[path = "s31_panel_quick.rs"]
pub(crate) mod quick;

#[path = "s31_panel_fight.rs"]
mod fight;
pub(crate) use fight::FightWatch;

#[cfg(test)]
#[path = "s31_panel_tests.rs"]
mod tests;
