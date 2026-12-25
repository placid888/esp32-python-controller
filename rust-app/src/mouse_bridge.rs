//! 把電腦滑鼠移到 S31 的攻略頁：滾輪翻頁、左鍵按 S31 上的按鈕。
//!
//! - S31 是 Windows 延伸螢幕時：游標照常移過去，攻略蓋在副屏上的期間把位置、滾輪、左鍵轉給 S31。
//! - 不是延伸螢幕時：往指定的螢幕邊緣再推一下就過去，推回來或按右鍵就回電腦。
//!
//! 低階滑鼠掛鉤只在 S31 正顯示攻略時才裝上，平常完全不碰滑鼠；S31 沒回應會自動放開。

use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const W: f32 = 1024.0;
const H: f32 = 600.0;
/// 游標已經在邊緣時，還要再推這麼多像素才過去，免得玩遊戲時誤觸
const PUSH: f32 = 120.0;
/// 從 S31 推回電腦要多推的像素
const PULL: f32 = 40.0;
/// 滾輪兩次翻頁的最短間隔
const TURN_GAP: Duration = Duration::from_millis(150);
/// S31 這麼久沒回應就把滑鼠還給電腦
const LOST: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Edge {
    Off,
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn from_id(s: &str) -> Self {
        match s {
            "off" => Self::Off,
            "left" => Self::Left,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            _ => Self::Right,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    /// 往這一邊的分量（往外為正）
    fn outward(self, dx: f32, dy: f32) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Left => -dx,
            Self::Right => dx,
            Self::Top => -dy,
            Self::Bottom => dy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Place {
    #[default]
    Pc,
    /// 游標被留在電腦邊緣，移動量都轉給 S31
    Captured,
    /// 游標真的在延伸螢幕（S31）上
    Extended,
}

#[derive(Clone, Copy, PartialEq)]
enum Event {
    /// Windows 打算移到的位置（還沒夾在螢幕內）與目前位置
    Move { to: (i32, i32), from: (i32, i32) },
    Left(bool),
    Right(bool),
    Other(bool),
    Wheel(i32),
}

/// 只有狀態與計算，不碰 Windows，方便測試
#[derive(Default)]
struct Bridge {
    edge: Edge,
    screens: Vec<Rect>,
    /// 當成延伸螢幕的 S31
    ext: Option<Rect>,
    place: Place,
    x: f32,
    y: f32,
    push: f32,
    /// 在電腦上按著的鍵數；轉視角時不能過去
    held: i32,
    /// 過去之後按下、還沒放開的左鍵
    left: bool,
    wheel_acc: i32,
    turned: Option<Instant>,
    /// 這一輪累計的翻頁與點擊
    turns: i32,
    clicks: u32,
    session: u32,
}

impl Bridge {
    fn enter(&mut self, place: Place) {
        self.place = place;
        self.push = 0.0;
        self.wheel_acc = 0;
        self.turns = 0;
        self.clicks = 0;
        self.left = false;
        self.session = self.session.wrapping_add(1) & 0x3FFF_FFFF;
    }

    fn leave(&mut self) {
        self.place = Place::Pc;
        self.push = 0.0;
    }

    /// 回傳 true＝這個事件不要給電腦
    fn on(&mut self, e: Event, now: Instant) -> bool {
        if let Event::Move { to, from } = e {
            return self.on_move(to, from);
        }
        if self.place == Place::Pc {
            match e {
                Event::Left(d) | Event::Right(d) | Event::Other(d) => self.held = if d { self.held + 1 } else { (self.held - 1).max(0) },
                _ => {}
            }
            return false;
        }
        match e {
            // 在電腦上按下、移過來才放開：放開要還給電腦，不然那個鍵會卡住
            Event::Left(false) if !self.left => {
                self.held = (self.held - 1).max(0);
                return false;
            }
            Event::Left(d) => {
                self.left = d;
                self.clicks += d as u32;
            }
            Event::Right(false) if self.place == Place::Captured => self.leave(),
            Event::Wheel(d) => {
                if self.wheel_acc.signum() != d.signum() {
                    self.wheel_acc = 0;
                }
                self.wheel_acc += d;
                if self.wheel_acc.abs() >= 120 {
                    let next = -self.wheel_acc.signum();
                    self.wheel_acc = 0;
                    if self.turned.is_none_or(|t| now.duration_since(t) >= TURN_GAP) {
                        self.turned = Some(now);
                        self.turns += next;
                    }
                }
            }
            _ => {}
        }
        true
    }

    fn on_move(&mut self, to: (i32, i32), from: (i32, i32)) -> bool {
        let (dx, dy) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
        if self.place == Place::Captured {
            let (nx, ny) = (self.x + dx, self.y + dy);
            (self.x, self.y) = (nx.clamp(0.0, W - 10.0), ny.clamp(0.0, H - 14.0));   // 留一點，游標才不會整個跑出畫面
            // 往電腦那一側超出 S31 多少
            let back = -self.edge.outward(nx - self.x, ny - self.y);
            self.push = if back > 0.0 { self.push + back } else { 0.0 };
            if self.push >= PULL {
                self.leave();
            }
            return true;
        }
        if let Some(r) = self.ext {
            if r.has(to.0, to.1) {
                if self.place != Place::Extended && self.held == 0 {
                    self.enter(Place::Extended);
                }
                self.x = (to.0 - r.x) as f32 * W / r.w as f32;
                self.y = (to.1 - r.y) as f32 * H / r.h as f32;
            } else if self.place == Place::Extended {
                self.leave();
            }
            return false;
        }
        let out = self.edge.outward(dx, dy);
        if self.held > 0 || out <= 0.0 || self.screens.iter().any(|r| r.has(to.0, to.1)) {
            self.push = 0.0;
            return false;
        }
        self.push += out;
        // 只有斜著碰到別的邊不算：目前位置要真的貼在指定的那一邊
        let Some(s) = self.screens.iter().find(|r| r.has(from.0, from.1)).copied() else { return false };
        let (fx, fy) = ((from.0 - s.x) as f32 / s.w as f32, (from.1 - s.y) as f32 / s.h as f32);
        let at = match self.edge {
            Edge::Off => false,
            Edge::Left => from.0 <= s.x + 1,
            Edge::Right => from.0 >= s.x + s.w - 2,
            Edge::Top => from.1 <= s.y + 1,
            Edge::Bottom => from.1 >= s.y + s.h - 2,
        };
        if !at || self.push < PUSH {
            return false;
        }
        self.enter(Place::Captured);
        (self.x, self.y) = match self.edge {
            Edge::Left => (W - 20.0, fy * H),
            Edge::Top => (fx * W, H - 20.0),
            Edge::Bottom => (fx * W, 8.0),
            _ => (8.0, fy * H),
        };
        true
    }

    fn packet(&self) -> String {
        json!({ "action": "pointer", "s": self.session, "on": (self.place != Place::Pc) as u8, "x": self.x as i32, "y": self.y as i32, "w": self.turns, "c": self.clicks }).to_string()
    }
}

static BRIDGE: Mutex<Option<Bridge>> = Mutex::new(None);
static WORKER: Mutex<Option<thread::Thread>> = Mutex::new(None);

fn bridge() -> MutexGuard<'static, Option<Bridge>> {
    BRIDGE.lock().unwrap_or_else(|e| e.into_inner())
}

fn wake() {
    if let Some(t) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        t.unpark();
    }
}

pub struct MouseBridge {
    set: std::sync::Arc<Mutex<(String, Edge)>>,
}

impl MouseBridge {
    pub fn start() -> Self {
        let set = std::sync::Arc::new(Mutex::new((String::new(), Edge::Off)));
        let s = set.clone();
        let _ = thread::Builder::new().name("s31-mouse".to_owned()).spawn(move || run(&s));
        Self { set }
    }

    pub fn set(&self, host: &str, edge: Edge) {
        if let Ok(mut s) = self.set.lock() {
            if s.0 != host || s.1 != edge {
                *s = (host.to_owned(), edge);
                wake();
            }
        }
    }
}

fn run(set: &Mutex<(String, Edge)>) {
    *WORKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(thread::current());
    let mut session = std::process::id();
    let mut link: Option<(String, UdpSocket)> = None;
    let mut hook: Option<win::Hook> = None;
    let (mut heard, mut sent_at, mut sent) = (Instant::now(), Instant::now() - Duration::from_secs(5), String::new());
    let mut screens_at = Instant::now();
    let mut buf = [0u8; 512];
    loop {
        // 平常每秒只問一次 S31 是不是在顯示攻略
        thread::park_timeout(if hook.is_some() { Duration::from_millis(30) } else { Duration::from_millis(1000) });
        let Ok((host, edge)) = set.lock().map(|s| s.clone()) else { return };
        if edge == Edge::Off || host.is_empty() {
            hook = None;
            *bridge() = None;
            link = None;
            continue;
        }
        if link.as_ref().is_none_or(|l| l.0 != host) {
            link = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect((host.as_str(), 8888)).and(s.set_nonblocking(true)).map(|()| (host.clone(), s))).ok();
        }
        let Some((_, sock)) = &link else { continue };

        // 沒裝掛鉤時送出後稍等回覆；裝著時下一圈再收
        let msg = bridge().as_ref().map_or_else(|| json!({ "action": "pointer", "on": 0 }).to_string(), Bridge::packet);
        let every = if hook.is_some() { 100 } else { 900 };
        if msg != sent || sent_at.elapsed() >= Duration::from_millis(every) {
            let _ = sock.send(msg.as_bytes());
            sent = msg;
            sent_at = Instant::now();
        }
        if hook.is_none() {
            thread::sleep(Duration::from_millis(60));
        }
        let mut guide = None;
        while let Ok(n) = sock.recv(&mut buf) {
            let v: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
            if v["action"] == "pointer" {
                guide = Some(v["screen"] == "guide" || v["screen"] == "panel");
                heard = Instant::now();
            }
        }
        if guide == Some(true) && hook.is_none() {
            session = session.wrapping_add(1000) & 0x3FFF_FFFF;
            let (screens, ext) = win::screens();
            *bridge() = Some(Bridge { edge, screens, ext, session, ..Default::default() });
            hook = win::Hook::install();
            screens_at = Instant::now();
        } else if hook.is_some() && (guide == Some(false) || heard.elapsed() > LOST) {
            hook = None;
            session = bridge().take().map_or(session, |b| b.session);
        }
        if hook.is_some() && screens_at.elapsed() > Duration::from_secs(2) {
            screens_at = Instant::now();
            let (screens, ext) = win::screens();
            if let Some(b) = bridge().as_mut() {
                (b.screens, b.ext, b.edge) = (screens, ext, edge);
            }
        }
        // 滑鼠一直動時最多每 12 毫秒送一次
        if hook.is_some() {
            thread::sleep(Duration::from_millis(12));
        }
    }
}

mod win {
    use super::{bridge, wake, Event, Rect};
    use std::sync::mpsc;
    use std::time::Instant;
    use windows::Win32::Foundation::{BOOL, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetCursorPos, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
        WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    /// 所有螢幕；第二個是當成延伸螢幕的 S31（和副屏同一套認法：非主螢幕、1024×600）
    pub fn screens() -> (Vec<Rect>, Option<Rect>) {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
            let (r, v) = (&*r, &mut *(out.0 as *mut Vec<Rect>));
            v.push(Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top });
            TRUE
        }
        let mut v: Vec<Rect> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut v as *mut _ as isize));
        }
        // 主螢幕的左上角一定是 (0, 0)
        let ext = v.iter().copied().find(|r| (r.x, r.y) != (0, 0) && (r.w, r.h) == (1024, 600));
        (v, ext)
    }

    unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code >= 0 {
            let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
            // 程式送出的滑鼠（例如在 S31 上點電腦）不攔
            if m.flags & LLMHF_INJECTED == 0 {
                let e = match wp.0 as u32 {
                    WM_MOUSEMOVE => {
                        let mut p = POINT::default();
                        let _ = GetCursorPos(&mut p);
                        Some(Event::Move { to: (m.pt.x, m.pt.y), from: (p.x, p.y) })
                    }
                    WM_LBUTTONDOWN => Some(Event::Left(true)),
                    WM_LBUTTONUP => Some(Event::Left(false)),
                    WM_RBUTTONDOWN => Some(Event::Right(true)),
                    WM_RBUTTONUP => Some(Event::Right(false)),
                    WM_MBUTTONDOWN | WM_XBUTTONDOWN => Some(Event::Other(true)),
                    WM_MBUTTONUP | WM_XBUTTONUP => Some(Event::Other(false)),
                    WM_MOUSEWHEEL => Some(Event::Wheel((m.mouseData >> 16) as i16 as i32)),
                    _ => None,
                };
                let eat = e.is_some_and(|e| {
                    let mut g = bridge();
                    let Some(b) = g.as_mut() else { return false };
                    let was = b.place;
                    let eat = b.on(e, Instant::now());
                    let tell = was != super::Place::Pc || b.place != super::Place::Pc;
                    drop(g);
                    if tell {
                        wake();
                    }
                    eat
                });
                if eat {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }

    /// 掛鉤要活在有訊息迴圈的執行緒；丟掉這個值就拆下
    pub struct Hook(u32);

    impl Hook {
        pub fn install() -> Option<Self> {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("s31-mouse-hook".to_owned())
                .spawn(move || unsafe {
                    let module = GetModuleHandleW(None).unwrap_or_default();
                    let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0) else { return };
                    let mut msg = MSG::default();
                    // 先建立訊息佇列，之後的 WM_QUIT 才收得到
                    let _ = windows::Win32::UI::WindowsAndMessaging::PeekMessageW(&mut msg, None, 0, 0, windows::Win32::UI::WindowsAndMessaging::PM_NOREMOVE);
                    let _ = tx.send(GetCurrentThreadId());
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
                    let _ = UnhookWindowsHookEx(h);
                })
                .ok()?;
            rx.recv().ok().map(Self)
        }
    }

    impl Drop for Hook {
        fn drop(&mut self) {
            unsafe {
                let _ = PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

    fn mv(b: &mut Bridge, from: (i32, i32), d: (i32, i32)) -> bool {
        b.on(Event::Move { to: (from.0 + d.0, from.1 + d.1), from }, Instant::now())
    }

    #[test]
    fn pushes_over_the_edge_and_back() {
        let mut b = Bridge { edge: Edge::Right, screens: vec![PC], ..Default::default() };
        assert!(!mv(&mut b, (1919, 540), (60, 0)), "輕碰邊緣不過去");
        assert!(!mv(&mut b, (1919, 540), (-5, 0)));
        assert!(!mv(&mut b, (1919, 540), (100, 0)), "中途往回就重新算");
        assert!(mv(&mut b, (1919, 540), (30, 0)));
        assert_eq!((b.place, b.x as i32, b.y as i32), (Place::Captured, 8, 300));
        assert!(mv(&mut b, (1919, 540), (200, 50)));
        assert_eq!((b.x as i32, b.y as i32), (208, 350));
        assert!(mv(&mut b, (1919, 540), (-230, 0)));
        assert_eq!(b.place, Place::Captured, "剛回到邊上還沒離開");
        mv(&mut b, (1919, 540), (-30, 0));
        assert_eq!(b.place, Place::Pc);
        assert!(!mv(&mut b, (1919, 540), (-30, 0)), "回電腦後正常移動");
    }

    #[test]
    fn camera_drag_and_other_edges_do_not_cross() {
        let mut b = Bridge { edge: Edge::Right, screens: vec![PC], ..Default::default() };
        assert!(!b.on(Event::Right(true), Instant::now()));
        assert!(!mv(&mut b, (1919, 540), (500, 0)), "按著右鍵轉視角");
        assert!(!b.on(Event::Right(false), Instant::now()));
        assert!(!mv(&mut b, (900, 0), (200, -300)), "貼著上緣斜推");
        assert!(mv(&mut b, (1919, 540), (500, 0)));
        // 右邊還有別的螢幕就不是邊緣
        let mut b = Bridge { edge: Edge::Right, screens: vec![PC, Rect { x: 1920, ..PC }], ..Default::default() };
        assert!(!mv(&mut b, (1919, 540), (500, 0)));
    }

    #[test]
    fn wheel_turns_one_page_at_a_time() {
        let mut b = Bridge { edge: Edge::Right, screens: vec![PC], ..Default::default() };
        let t = Instant::now();
        assert!(!b.on(Event::Wheel(-120), t), "還在電腦上");
        mv(&mut b, (1919, 540), (500, 0));
        assert!(b.on(Event::Wheel(-120), t));
        assert!(b.on(Event::Wheel(-120), t + Duration::from_millis(50)));
        assert_eq!(b.turns, 1, "滾太快只翻一頁");
        b.on(Event::Wheel(-60), t + Duration::from_millis(300));
        b.on(Event::Wheel(-60), t + Duration::from_millis(310));
        assert_eq!(b.turns, 2, "高解析滾輪累計");
        b.on(Event::Wheel(120), t + Duration::from_millis(600));
        assert_eq!(b.turns, 1);
        assert!(b.on(Event::Left(true), t) && b.on(Event::Left(false), t));
        assert_eq!(b.clicks, 1);
        assert!(b.on(Event::Right(true), t) && b.on(Event::Right(false), t));
        assert_eq!((b.place, b.held), (Place::Pc, 0));
    }

    #[test]
    fn follows_the_cursor_on_an_extended_screen() {
        let ext = Rect { x: 1920, y: 100, w: 1024, h: 600 };
        let mut b = Bridge { edge: Edge::Left, screens: vec![PC, ext], ext: Some(ext), ..Default::default() };
        b.on(Event::Left(true), Instant::now());
        assert!(!mv(&mut b, (1919, 300), (100, 0)));
        assert_eq!(b.place, Place::Pc, "拖東西過去時不攔");
        b.on(Event::Left(false), Instant::now());
        assert!(!mv(&mut b, (1919, 300), (100, 0)), "游標照常移動");
        assert_eq!((b.place, b.x as i32, b.y as i32), (Place::Extended, 99, 200));
        assert!(b.on(Event::Wheel(-120), Instant::now()));
        assert!(!mv(&mut b, (1920, 300), (-50, 0)));
        assert_eq!(b.place, Place::Pc);
    }
}
