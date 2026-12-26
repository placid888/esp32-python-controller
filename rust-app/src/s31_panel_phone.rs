//! 手機上的「控制台」：和 S31 同一份頁面，手機用自己的元件畫，按了也走同一套動作。
//! 以後在 S31 加一頁或一個設定，手機不用改就會出現。
//!
//! 手機送 `rc` 事件的 `panel:{json}`：`h` 是它手上那一頁的代號，另外可以帶
//! `tab`（換到哪一頁）、`back`（回上一頁）、`o`＋`l`（按了第幾格、那一格當時的名稱）、`s`（數字的 -1／1）。
//! 內容和 `h` 不同才回一包 `{"cmd":"panel",…}`。每支手機各自記住看到哪一頁，和 S31 互不影響。

use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::net::IpAddr;

/// 手機這麼久沒來問就當作關掉了
const GONE: Duration = Duration::from_secs(4);
/// 這麼久沒來才忘記它看到哪一頁
const FORGET: Duration = Duration::from_secs(600);

struct Seat {
    path: Vec<usize>,
    at: Instant,
}

#[derive(Default)]
struct Inner {
    view: Option<View>,
    seats: HashMap<IpAddr, Seat>,
    woke: Option<Instant>,
}

/// 手機連線的背景執行緒拿來問的
#[derive(Clone)]
pub struct PhonePanel {
    inner: Arc<Mutex<Inner>>,
    shared: Arc<Mutex<Shared>>,
    acts: Sender<Act>,
    ctx: egui::Context,
    title: String,
}

impl PhonePanel {
    pub(super) fn new(shared: Arc<Mutex<Shared>>, acts: Sender<Act>, ctx: egui::Context, title: String) -> Self {
        Self { inner: Arc::default(), shared, acts, ctx, title }
    }

    /// 有手機正在看嗎；正在看一鍵檢查嗎
    pub(super) fn watching(&self) -> (bool, bool) {
        let Ok(mut i) = self.inner.lock() else { return (false, false) };
        i.seats.retain(|_, s| s.at.elapsed() < FORGET);
        let mut here = i.seats.values().filter(|s| s.at.elapsed() < GONE).peekable();
        let on = (here.peek().is_some(), here.any(|s| s.path.last() == Some(&CHECK)));
        if !on.0 {
            i.view = None;
        }
        on
    }

    pub(super) fn show(&self, v: &View) {
        if let Ok(mut i) = self.inner.lock() {
            i.view = Some(v.clone());
        }
    }

    /// 處理手機的一次詢問；有東西要回就回一包 JSON
    pub fn handle(&self, from: IpAddr, arg: &str) -> Option<String> {
        let ask: Value = serde_json::from_str(arg).ok()?;
        let (old, lost) = self.shared.lock().map(|s| (s.at.is_none_or(|t| t.elapsed() > STALE), s.lost)).ok()?;
        let mut i = self.inner.lock().ok()?;
        let Inner { view, seats, woke } = &mut *i;
        let seat = seats.entry(from).or_insert_with(|| Seat { path: vec![HOME], at: Instant::now() });
        seat.at = Instant::now();
        if old || view.is_none() {
            self.ctx.request_repaint();
        }
        // 視窗縮到最小時畫面迴圈會停
        if old && woke.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            *woke = Some(Instant::now());
            unminimize(&self.title);
        }
        let v = view.as_ref()?;
        if let Some(act) = step(v, &mut seat.path, &ask) {
            let _ = self.acts.send(act);
            self.ctx.request_repaint();
        }
        let page = page_json(v, &seat.path, lost);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        page.to_string().hash(&mut h);
        let h = format!("{:x}", h.finish());
        if ask["h"].as_str() == Some(&h) {
            return None;
        }
        let mut page = page;
        page["h"] = h.into();
        Some(page.to_string())
    }
}

/// 換頁在這裡做完；其他動作交給主控台的畫面迴圈
fn step(v: &View, path: &mut Vec<usize>, ask: &Value) -> Option<Act> {
    if ask["back"] == true {
        if path.len() > 1 {
            path.pop();
        }
        return None;
    }
    if let Some(t) = ask["tab"].as_u64() {
        let t = t as usize;
        if matches!(t, HOME | FIGHT) || TABS.iter().any(|x| x.1 == t) {
            *path = vec![t];
        } else if t == LOST && path.last() != Some(&LOST) {
            path.push(LOST);
        }
        return None;
    }
    let at = |i: usize| ask["o"][i].as_i64();
    let (cols, col, row) = (at(0)?, at(1)?, at(2)?);
    let cells = cells(v, *path.last()?);
    // 名稱不同表示頁面剛變了，按的不是現在這一格
    let c = cells.iter().find(|c| (i64::from(c.cols), i64::from(c.col), i64::from(c.row)) == (cols, col, row) && c.look != Look::Off && ask["l"] == c.label.as_str())?;
    match c.act? {
        Act::Step(id, _) => match ask["s"].as_i64() {
            Some(s @ (-1 | 1)) => Some(Act::Step(id, s as i8)),
            _ => None,
        },
        // 看任務由手機自己打開它的任務頁
        Act::Guide | Act::ShowQuest(_) => None,
        Act::Seen => {
            if path.len() > 1 {
                path.pop();
            } else {
                *path = vec![HOME];
            }
            None
        }
        a @ (Act::Tab(_) | Act::Back) => {
            go(path, a);
            None
        }
        a => {
            go(path, a);
            Some(a)
        }
    }
}

fn cell_json(b: &Cell) -> Value {
    let kind = match b.act {
        None => "still",
        _ if b.look == Look::Off => "off",
        Some(Act::Step(..)) => "step",
        Some(Act::ShowQuest(_)) => "quest",
        Some(Act::Guide) => "guide",
        Some(Act::Tab(_) | Act::DungeonTier(_) | Act::Spell(_)) => "open",
        Some(Act::Back) => "back",
        Some(Act::Seen) => "back",
        Some(_) => "do",
    };
    let look = match b.look {
        Look::Plain => "",
        Look::On => "on",
        Look::Ask => "ask",
        Look::Off => "off",
    };
    let mut c = json!({ "o": [b.cols, b.col, b.row], "w": b.span, "l": b.label, "v": b.value, "k": look, "a": kind });
    if let Some(on) = b.toggle.filter(|_| matches!(b.look, Look::Plain | Look::On)) {
        c["t"] = on.into();
    }
    if let Some((g, tone)) = b.icon.or_else(|| paint::icon_of(b).map(|g| (g, Tone::Calm))) {
        c["i"] = (g as u32).into();
        c["z"] = match tone {
            Tone::Calm => "",
            Tone::Good => "good",
            Tone::Warn => "warn",
        }
        .into();
    }
    if let Some(p) = b.bar {
        c["b"] = p.into();
    }
    if let Some(Act::ShowQuest(id)) = b.act {
        c["q"] = id.into();
    }
    c
}

fn page_json(v: &View, path: &[usize], lost: bool) -> Value {
    let tab = path[path.len() - 1];
    let (line, warn) = paint::line_of(v, tab);
    let mut cells = cells(v, tab);
    cells.sort_by_key(|c| (c.row, c.col));
    let tabs: Vec<_> = [("總覽", HOME)].iter().chain(&TABS).map(|t| json!([t.0, t.1])).collect();
    let mut p = json!({
        "cmd": "panel", "tabs": tabs, "root": path[0], "page": tab, "deep": path.len() > 1,
        "line": line, "warn": warn, "lost": if lost && tab != LOST { LOST } else { 0 },
        "c": cells.iter().map(cell_json).collect::<Vec<_>>(),
    });
    match tab {
        HOME => {
            p["head"] = v.home.head.clone().into();
            p["xp"] = json!(v.home.xp);
            p["stats"] = v.home.stats.iter().map(|(g, s, w)| json!([*g as u32, s, w])).collect::<Vec<_>>().into();
        }
        FIGHT => {
            p["head"] = v.fight.head.clone().into();
            p["good"] = v.fight.good.into();
            p["skill"] = v.fight.skill.clone().into();
            p["recent"] = json!(v.fight.recent.iter().map(|r| &r.0).collect::<Vec<_>>());
            p["info"] = json!(v.fight.info);
        }
        SPELL => {
            p["head"] = v.spell.head.clone().into();
            p["text"] = v.spell.tips.join("\n").into();
        }
        REPORT | DUMMY => {
            let r = if tab == DUMMY { &v.dummy } else { &v.report };
            p["head"] = r.head.clone().into();
            p["rows"] = json!(r.rows);
            p["tips"] = json!(r.tips);
        }
        LOST => {
            p["head"] = "抓不到遊戲色塊".into();
            p["tips"] = json!([v.lost.what, v.lost.how, v.lost.more]);
        }
        _ => {}
    }
    p
}

/// 截圖模式：設 `PHONE_DEMO=ip,配對碼,秒數` 就把算好的每一頁給手機看；只能換頁，按了不會執行
pub(super) fn demo(v: &View) {
    let Ok(set) = std::env::var("PHONE_DEMO") else { return };
    let mut set = set.split(',').map(str::to_owned);
    let (Some(host), Some(pair), Some(secs)) = (set.next(), set.next(), set.next().and_then(|s| s.parse().ok())) else { return };
    let shared = Arc::new(Mutex::new(Shared { at: Some(Instant::now()), ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let panel = PhonePanel::new(shared.clone(), tx, egui::Context::default(), String::new());
    panel.show(v);
    let mut hub = crate::phone_panel::PhoneHub::new();
    let send = hub.send_handle();
    hub.set_panel(panel.clone());
    if hub.configure(true, &[crate::phone_panel::PhoneTarget { host, pair, ..Default::default() }]).is_err() {
        return;
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if let Ok(mut s) = shared.lock() {
            s.at = Some(Instant::now());
        }
        panel.show(v);
        let _ = send.send(json!({ "cmd": "ctl", "on": true }).to_string());
        let _ = send.send(json!({ "cmd": "state", "role": "測試角色", "spec": "盜賊", "skill": "剔骨", "key": "3", "run": true, "apm": 42, "scene": "solo", "hb": 1, "id_ok": 1, "fg_ok": 1, "kh": "6 6 3" }).to_string());
        let _ = send.send(json!({ "cmd": "names", "now": "剔骨", "h": ["偷襲", "邪惡攻擊", "邪惡攻擊", "剔骨"], "m": { "3": "剔骨", "6": "邪惡攻擊" } }).to_string());
        while let Ok(a) = rx.try_recv() {
            println!("手機按了 {a:?}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;

    #[test]
    fn a_phone_walks_the_same_pages() {
        let v = sample();
        let mut p = vec![HOME];
        assert_eq!(step(&v, &mut p, &json!({ "tab": 0 })), None);
        assert_eq!(p, [0]);
        let tap = |p: &mut Vec<usize>, o: [i32; 3], l: &str, s: i32| step(&v, p, &json!({ "o": o, "l": l, "s": s }));
        assert_eq!(tap(&mut p, [3, 2, 0], "群怪", 0), Some(Act::Aoe));
        assert_eq!(tap(&mut p, [3, 2, 0], "單體", 0), None, "頁面剛變了");
        assert_eq!(tap(&mut p, [3, 1, 2], "暫停送鍵", 0), None, "現在不能按");
        assert_eq!(tap(&mut p, [3, 0, 3], "角色設定檔：測試角色", 0), None);
        assert_eq!(p, [0, PROFILES]);
        step(&v, &mut p, &json!({ "back": true }));
        step(&v, &mut p, &json!({ "back": true }));
        assert_eq!(p, [0]);
        p = vec![GUARD_MORE];
        assert_eq!(tap(&mut p, [3, 0, 0], "低血保命：間隔", -1), Some(Act::Step("lowhp_cd", -1)));
        assert_eq!(tap(&mut p, [3, 0, 0], "低血保命：間隔", 5), None);
        step(&v, &mut p, &json!({ "tab": 9999 }));
        assert_eq!(p, [GUARD_MORE], "沒有這一頁");
    }

    #[test]
    fn only_answers_when_something_changed() {
        let shared = Arc::new(Mutex::new(Shared { at: Some(Instant::now()), ..Default::default() }));
        let (tx, rx) = mpsc::channel();
        let p = PhonePanel::new(shared, tx, egui::Context::default(), "沒有這個視窗".into());
        let me: IpAddr = "192.0.2.31".parse().unwrap();
        assert!(!p.watching().0);
        assert_eq!(p.handle(me, "{}"), None, "主控台還沒算好");
        assert!(p.watching().0);
        p.show(&sample());
        let a: Value = serde_json::from_str(&p.handle(me, r#"{"tab":0}"#).unwrap()).unwrap();
        assert_eq!((a["cmd"].as_str(), a["page"].as_u64(), a["c"].as_array().unwrap().len()), (Some("panel"), Some(0), 9));
        assert_eq!((&a["c"][7]["l"], &a["c"][7]["t"]), (&json!("低血保命"), &json!(false)));
        let same = json!({ "h": a["h"] }).to_string();
        assert_eq!(p.handle(me, &same), None);
        p.handle(me, r#"{"o":[3,2,0],"l":"群怪"}"#);
        assert_eq!(rx.try_recv(), Ok(Act::Aoe));
        assert_eq!(p.handle(me, "不是 JSON"), None);
    }

    #[test]
    fn every_page_fits_one_packet() {
        let v = sample();
        for t in (0..PAGES).chain([PICK]) {
            assert!(page_json(&v, &[0, t], true).to_string().len() < 9000, "{t}");
        }
    }
}
