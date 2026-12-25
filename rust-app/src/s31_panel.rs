//! S31 上的「控制台」：把主控台常用的設定畫成大按鈕送到 S31，不用切出遊戲就能改。
//!
//! 背景執行緒每 0.25 秒用 UDP `panel` 問 S31 有沒有打開控制台（打開時加快），有變動才重畫一張 1024×608 的圖，
//! 用 HTTP 送到 `/guide/panel`（格式見韌體 main/guide.h）。換分頁在背景直接做；其他按鈕交給主控台的畫面迴圈執行，
//! 走的是和電腦上同一套函式，所以兩邊看到的設定永遠一樣。
//!
//! 需要打字或抓座標的設定不放這裡。開始戰鬥循環與開始釣魚要按兩次，停止按一次就停。
//!
//! 戰鬥循環在跑時，問的時候帶上 `fight`，S31 就會自己換成「戰鬥畫面」，停止後回主頁。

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

const TABS: [&str; 4] = ["戰鬥", "釣魚", "安全戰術", "畫面任務"];
/// 選角色設定檔的那一頁，從「戰鬥」頁進去，沒有自己的分頁
const PROFILES: usize = 4;
/// 戰鬥畫面：沒有分頁列，戰鬥循環在跑才有
const FIGHT: usize = 5;
const PAGES: usize = 6;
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
    Beep,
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
    /// 0～2 欄、佔幾欄、0～3 列
    col: i32,
    span: i32,
    row: i32,
    label: String,
    value: String,
    look: Look,
    act: Option<Act>,
}

fn cell(col: i32, row: i32, label: impl Into<String>, value: impl Into<String>, look: Look, act: Act) -> Cell {
    Cell { col, span: 1, row, label: label.into(), value: value.into(), look, act: (look != Look::Off).then_some(act) }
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

    /// (x, y, 寬, 高)
    fn rect(&self) -> (i32, i32, i32, i32) {
        const W: i32 = 306;
        const GAP: i32 = 13;
        (40 + self.col * (W + GAP), 152 + self.row * 110, self.span * W + (self.span - 1) * GAP, 98)
    }
}

/// 分頁按鈕；右上角 (812,16) 是 S31 自己畫的「離開」
fn tab_rect(i: usize) -> (i32, i32, i32, i32) {
    (40 + i as i32 * 191, 16, 182, 68)
}

fn inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    (r.0..r.0 + r.2).contains(&x) && (r.1..r.1 + r.3).contains(&y)
}

fn hit(v: &View, page: usize, x: i32, y: i32) -> Option<Act> {
    let tab = (0..TABS.len()).find(|i| page != FIGHT && inside(tab_rect(*i), x, y)).map(Act::Tab);
    tab.or_else(|| v.pages[page].iter().find(|c| inside(c.rect(), x, y)).and_then(|c| c.act))
}

/// 主控台目前的樣子；每一頁都先算好，換分頁不用等
#[derive(Clone, Default, PartialEq, Debug)]
pub struct View {
    line: String,
    /// 這一行是提醒，用黃字
    warn: bool,
    pages: [Vec<Cell>; PAGES],
    fight: fight::FightTop,
}

/// 這一頁畫出來會不會一樣
fn same_page(a: &View, b: &View, tab: usize) -> bool {
    a.line == b.line && a.warn == b.warn && a.pages[tab] == b.pages[tab] && (tab != FIGHT || a.fight == b.fight)
}

fn draw(v: &View, tab: usize) -> Option<Vec<u8>> {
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
    for (i, t) in TABS.iter().enumerate().filter(|_| tab != FIGHT) {
        let (x, y, w, h) = tab_rect(i);
        let on = i == tab || (i == 0 && tab == PROFILES);
        c.fill(x, y, w, h, if on { BLUE } else { LINE });
        c.font(32);
        c.text(x + (w - c.width(t)) / 2, y + 12, t, if on { BG } else { TEXT });
    }
    c.font(28);
    let line = c.cut(&v.line, 944);
    c.text(40, 98, &line, if v.warn { YELLOW } else { SUB });
    for b in &v.pages[tab] {
        let (x, y, w, h) = b.rect();
        let (bg, fg, sub) = match b.look {
            Look::Plain => (LINE, TEXT, SUB),
            Look::On => (GREEN, BG, BG),
            Look::Ask => (YELLOW, BG, BG),
            Look::Off => (KEY, DIM, DIM),
        };
        c.fill(x, y, w, h, bg);
        c.font(32);
        let label = c.cut(&b.label, w - 36);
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
}

pub struct S31Panel {
    shared: Arc<Mutex<Shared>>,
    acts: Receiver<Act>,
    /// 在別的執行緒做完的事要顯示的訊息
    notes: (Sender<String>, Receiver<String>),
    msg: Option<(String, Instant)>,
    ask: Option<(Act, Instant)>,
    built: Option<Instant>,
}

impl S31Panel {
    /// `live`：戰鬥循環是不是在跑
    pub fn start(ctx: egui::Context, title: String, live: Arc<AtomicBool>) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (tx, acts) = mpsc::channel();
        if crate::ui_snapshot::snapshot_dir().is_none() {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name("s31-panel".to_owned()).spawn(move || serve(&s, &tx, &|| ctx.request_repaint(), &title, &live));
        }
        Self { shared, acts, notes: mpsc::channel(), msg: None, ask: None, built: None }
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

fn serve(shared: &Mutex<Shared>, acts: &Sender<Act>, wake: &dyn Fn(), title: &str, live: &AtomicBool) {
    let mut show = FightShow::default();
    let mut hold = false;
    let mut guide = false;
    let mut posted: Option<Instant> = None;
    let mut link: Option<(String, UdpSocket)> = None;
    let mut seen = None;
    let mut tab = 0;
    let mut version = 0;
    // 最近送出的幾版：點的是哪一版就照那一版的按鈕算，畫面剛換也不會按錯
    let mut sent: Vec<(i64, usize, View)> = Vec::new();
    let mut open = false;
    let (mut retry, mut woke) = (Instant::now(), None::<Instant>);
    let mut buf = [0u8; 512];
    loop {
        std::thread::sleep(Duration::from_millis(if open { 60 } else { 250 }));
        let Ok((host, code)) = shared.lock().map(|s| (s.host.clone(), s.code.clone())) else { return };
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
            tab = FIGHT;
        }
        // 停止時如果正在看控制台其他頁，就留著，等人自己離開
        hold = open && (show.on || (hold && tab != FIGHT));
        if !show.on && tab == FIGHT && show.off_at.is_some_and(|t| t.elapsed() > Duration::from_millis(1600)) {
            tab = 0;
        }
        let ask = serde_json::json!({ "action": "panel", "fight": show.on || hold, "guide": std::mem::take(&mut guide) });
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
                tab = FIGHT;
            } else if tab >= TABS.len() {
                tab = 0;
            }
            sent.clear();
            wake();
        }
        if a.tapped(&mut seen) {
            let act = sent.iter().find(|s| s.0 == a.v).and_then(|(_, t, v)| hit(v, *t, a.x, a.y));
            posted = None;
            match act {
                Some(Act::Tab(t)) => tab = t,
                Some(Act::Guide) => guide = true,
                Some(act) => {
                    if matches!(act, Act::Profile(_)) {
                        tab = 0;
                    }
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
        let same = sent.last().is_some_and(|(n, t, v)| *n == a.have && *t == tab && same_page(v, &view, tab));
        let soon = tab == FIGHT && posted.is_some_and(|t| t.elapsed() < FIGHT_EVERY);
        if same || soon || Instant::now() < retry {
            continue;
        }
        let Some(jpg) = draw(&view, tab) else { continue };
        version = version % 9999 + 1;
        if post_to(&host, &code, &format!("/guide/panel?v={version}"), &jpg).is_ok() {
            posted = Some(Instant::now());
            sent.push((version, tab, view));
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
                let v = self.panel_view();
                for i in 0..PAGES {
                    let _ = std::fs::write(dir.join(format!("panel_{i}.jpg")), draw(&v, i).unwrap_or_default());
                }
            }
            return;
        }
        self.tick_fight_watch();
        let mut did = false;
        while let Ok(a) = self.s31_panel.acts.try_recv() {
            self.panel_do(a);
            did = true;
        }
        while let Ok(m) = self.s31_panel.notes.1.try_recv() {
            self.push_log(format!("[S31 控制台] {m}"));
            self.s31_panel.msg = Some((m, Instant::now()));
            did = true;
        }
        let open = match self.s31_panel.shared.lock() {
            Ok(mut s) => {
                s.at = Some(Instant::now());
                if s.host != self.s31_host || s.code != self.s31_code {
                    (s.host, s.code) = (self.s31_host.clone(), self.s31_code.clone());
                }
                s.open && (s.view.is_none() || did || self.s31_panel.built.is_none_or(|t| t.elapsed() >= Duration::from_millis(140)))
            }
            Err(_) => false,
        };
        if open {
            self.cl_refresh(false);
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

        let (top, why, p5) = self.fight_page();
        let need = self.cl_need();

        // 上面那一行：剛做的事，沒有就說明現在的狀況
        let said = self.s31_panel.msg.as_ref().filter(|m| m.1.elapsed() < Duration::from_secs(6)).map(|m| m.0.clone());
        let (line, warn) = match said {
            Some(m) => {
                let bad = ["失敗", "錯誤", "無法", "請先", "沒有存檔", "找不到", "不能", "沒辦法"].iter().any(|w| m.contains(w));
                (m, bad)
            }
            None if fight => why,
            None if need.is_some() => (format!("{}，請重新套用循環", need.unwrap_or_default()), true),
            None => {
                let who = if self.selected_profile.is_empty() { "沒有角色設定檔" } else { &self.selected_profile };
                let conn = match self.conn_state {
                    _ if dry => "模擬模式，不會真的送按鍵",
                    ConnState::Idle => "按鍵沒有連線",
                    ConnState::Waiting => "正在等板子回覆",
                    ConnState::Connected if self.board_s31 && board.alive() && !board.game => "已連線；S31 要在遊戲模式才會送按鍵",
                    ConnState::Connected => "按鍵已連線",
                };
                (format!("{who}　{conn}"), false)
            }
        };

        let link = |col, row| match (open, self.conn_state) {
            (false, _) => cell(col, row, "連線", if dry { "按一下改成實際送鍵" } else { "按一下連線" }, Look::Plain, Act::Connect),
            (true, ConnState::Connected) => cell(col, row, "已連線", "按一下中斷並全部停止", Look::On, Act::Connect),
            (true, _) => cell(col, row, "等待回覆", "按一下中斷", Look::Plain, Act::Connect),
        };

        // 戰鬥
        let aoe = self.vision.is_aoe_active();
        let combat = if fight {
            cell(0, 0, "停止戰鬥循環", "執行中，按一下就停", Look::On, Act::Combat)
        } else if fishing {
            cell(0, 0, "開始戰鬥循環", "正在釣魚，要先停止釣魚", Look::Off, Act::Combat)
        } else if !open && !dry {
            cell(0, 0, "開始戰鬥循環", "要先按「連線」", Look::Off, Act::Combat)
        } else if self.s31_panel.asked(Act::Combat) {
            cell(0, 0, "再按一次開始", if dry { "模擬，不會真的送按鍵" } else { "會開始自動送戰鬥按鍵" }, Look::Ask, Act::Combat)
        } else {
            cell(0, 0, "開始戰鬥循環", if dry { "模擬，不會真的送按鍵" } else { "要按兩次才會開始" }, Look::Plain, Act::Combat)
        };
        let scene = |col, id: &'static str, label| {
            let on = self.active_scene_id == id;
            cell(col, 1, label, if on { "使用中" } else { "" }, if on { Look::On } else { Look::Plain }, Act::Scene(id))
        };
        let manual = sum.as_ref().is_some_and(|s| s.combat_mode == "manual_first_hit");
        let names = self.loaded_config.doc.as_ref().map(|d| d.profile_names()).unwrap_or_default();
        let who = format!("角色設定檔：{}", self.selected_profile);
        let p0 = vec![
            combat.wide(2),
            cell(2, 0, if aoe { "群怪" } else { "單體" }, if aoe { "按一下換成單體" } else { "按一下換成群怪" }, if aoe { Look::On } else { Look::Plain }, Act::Aoe),
            scene(0, "solo", "練等單刷"),
            scene(1, "dungeon", "五人副本"),
            scene(2, "dummy", "打木樁"),
            link(0, 2),
            match (fight, self.vision.is_paused()) {
                (false, _) if self.s31_panel.asked(Act::Reapply) => cell(1, 2, "再按一次套用", "會寫進設定檔，先自動備份", Look::Ask, Act::Reapply),
                (false, _) if need.is_some() => cell(1, 2, "重新套用循環", "等級或專精變了，要按兩次", Look::Plain, Act::Reapply),
                (false, _) => cell(1, 2, "暫停送鍵", "戰鬥循環沒在跑", Look::Off, Act::Pause),
                (true, false) => cell(1, 2, "暫停送鍵", "循環照跑，先不按", Look::Plain, Act::Pause),
                (true, true) => cell(1, 2, "繼續送鍵", "暫停中", Look::Ask, Act::Pause),
            },
            cell(2, 2, "開戰方式", if manual { "第一下自己打" } else { "自動開戰" }, Look::Plain, Act::CombatMode),
            if fight {
                cell(0, 3, "回到戰鬥畫面", who, Look::Plain, Act::Tab(FIGHT)).wide(3)
            } else {
                cell(0, 3, who, format!("共 {} 個，按一下選別的", names.len()), Look::Plain, Act::Tab(PROFILES)).wide(3)
            },
        ];

        // 釣魚
        let t = &self.fishing_telemetry;
        let cfg = &self.fishing_cfg;
        let fish = if fishing {
            cell(0, 0, "停止釣魚", "釣魚中，按一下就停", Look::On, Act::Fish)
        } else if fight {
            cell(0, 0, "開始釣魚", "戰鬥循環執行中，要先停止", Look::Off, Act::Fish)
        } else if dry || !open {
            cell(0, 0, "開始釣魚", "要先按「連線」", Look::Off, Act::Fish)
        } else if self.s31_panel.asked(Act::Fish) {
            cell(0, 0, "再按一次開始", "角色要先站好、面向水面", Look::Ask, Act::Fish)
        } else {
            cell(0, 0, "開始釣魚", "要按兩次才會開始", Look::Plain, Act::Fish)
        };
        let info = |col, label: String, value: &str| Cell { col, span: 1, row: 1, label, value: value.to_owned(), look: Look::Plain, act: None };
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
                cell(0, 3, "電腦聲音：S31", "按一下切回電腦喇叭", Look::On, Act::Speaker).wide(3)
            } else {
                cell(0, 3, "電腦聲音：電腦喇叭", "按一下切到 S31", Look::Plain, Act::Speaker).wide(3)
            },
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
                (1, 2, "aoe_auto", "自動判斷群怪"),
                (2, 2, "tab", "自動換目標"),
                (0, 3, "boss", "王戰順序"),
            ];
            for (col, row, id, label) in all {
                if let Some((on, key)) = crate::phone_tactics::guard_state(&patch, id) {
                    let mut c = switch(col, row, label, on, Act::Guard(id, !on));
                    if !key.is_empty() {
                        c.value += &format!("　按鍵 {key}");
                    }
                    p2.push(c);
                }
            }
        }
        p2.push(switch(1, 3, "換群怪提示音", self.aoe_beep_enabled, Act::Beep));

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
            switch(0, 2, "點任務顯示攻略", self.quest_guide_on, Act::Quest).wide(3),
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
        p4.push(cell(2, 3, "返回", if names.len() > PROFILE_MAX { "其餘的請在電腦上選" } else { "" }, Look::Plain, Act::Tab(0)));
        View { line, warn, pages: [p0, p1, p2, p3, p4, p5], fight: top }
    }
}

#[path = "s31_panel_do.rs"]
mod actions;

#[path = "s31_panel_fight.rs"]
mod fight;
pub(crate) use fight::FightWatch;

#[cfg(test)]
#[path = "s31_panel_tests.rs"]
mod tests;
