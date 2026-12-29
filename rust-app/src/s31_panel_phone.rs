//! 手機上的「控制台」：和 S31 同一份頁面，手機用自己的元件畫，按了也走同一套動作。
//! 以後在 S31 加一頁或一個設定，手機不用改就會出現。
//!
//! 手機送 `rc` 事件的 `panel:{json}`：`h` 是它手上那一頁的代號，另外可以帶
//! `tab`（換到哪一頁）、`back`（回上一頁）、`o`＋`l`（按了第幾格、那一格當時的名稱）、`s`（數字的 -1／1）。
//! 帶著 `f` 的手機會和 S31 一樣自己換頁：開打、開釣、打完的報告、角色提醒，用的是同一組「自動顯示」開關。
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
    follow: Follow,
}

/// 主控台這一刻的情形
#[derive(Clone, Copy, Default)]
struct Scene {
    /// 正在跑戰鬥循環或釣魚：該看哪個畫面
    main: Option<usize>,
    fighting: bool,
    worth: u64,
    pops: u64,
    set: crate::s31_auto::Auto,
}

impl Scene {
    fn of(s: &Shared) -> Self {
        Self { main: main_page(s.live, s.fishing), fighting: s.fighting, worth: s.worth, pops: s.pops, set: s.auto }
    }
}

/// 自己換頁；規則和 S31 的一樣
struct Follow {
    main: usize,
    show: FightShow,
    report: report::AutoReport,
    pop: remind::Pop,
}

impl Follow {
    /// 手機打開之前的報告與提醒不再跳出來
    fn new(s: &Scene) -> Self {
        Self { main: FIGHT, show: FightShow::default(), report: report::AutoReport::since(s.worth), pop: remind::Pop::since(s.pops) }
    }

    fn step(&mut self, s: &Scene, now: Instant, path: &mut Vec<usize>) {
        if s.main.is_some_and(|m| m != self.main) {
            (self.main, self.show) = (s.main.unwrap_or(FIGHT), FightShow::default());
        }
        let (want, _) = wants(self.main, &s.set);
        // 從木樁測試開始的就留在那一頁
        if self.show.step(s.main.is_some(), BLIP, now) && want && !matches!(path.last(), Some(&(DUMMY | DRILL))) {
            *path = vec![self.main];
        }
        // 打完回總覽；釣完留著，看得到釣了什麼
        if !self.show.on && *path == [FIGHT] {
            *path = vec![HOME];
        }
        let live = self.show.on.then_some(self.main);
        self.pop.step(&remind::Now { at: now, pops: s.pops, open: true, live, fighting: s.fighting, quiet: true, stay: s.set.note_stay() }, path);
        self.report.step(s.worth, true, s.fighting, now, s.set.report_stay(), path);
    }

    /// 按了東西之後：報告留著讓他自己離開；提醒按了「知道了」就回到原本的畫面
    fn tapped(&mut self, tab: bool, path: &mut Vec<usize>) {
        self.report.stay();
        if self.pop.up() && !tab && *path == [HOME] {
            self.pop.close(self.show.on.then_some(self.main), path);
        }
    }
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
        let (old, lost, scene) = self.shared.lock().map(|s| (s.at.is_none_or(|t| t.elapsed() > STALE), s.lost, Scene::of(&s))).ok()?;
        let mut i = self.inner.lock().ok()?;
        let Inner { view, seats, woke } = &mut *i;
        let seat = seats.entry(from).or_insert_with(|| Seat { path: vec![HOME], at: Instant::now(), follow: Follow::new(&scene) });
        // 剛回來看：離開時發生的事不補跳，正在跑的畫面還是要換過去
        if seat.at.elapsed() > GONE {
            seat.follow = Follow::new(&scene);
        }
        seat.at = Instant::now();
        let follow = ask["f"] == true;
        if follow {
            seat.follow.step(&scene, Instant::now(), &mut seat.path);
        }
        if old || view.is_none() {
            self.ctx.request_repaint();
        }
        // 視窗縮到最小時畫面迴圈會停
        if old && woke.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            *woke = Some(Instant::now());
            unminimize(&self.title);
        }
        let v = view.as_ref()?;
        let act = step(v, &mut seat.path, &ask);
        if follow && (ask["tab"].is_u64() || ask["back"] == true || ask["o"].is_array()) {
            seat.follow.tapped(ask["tab"].is_u64(), &mut seat.path);
        }
        if let Some(act) = act {
            let _ = self.acts.send(act);
            self.ctx.request_repaint();
        }
        let page = page_json(v, &seat.path, lost);
        if let (Ok(mut s), Some(t)) = (self.shared.lock(), seat.path.last()) {
            s.shown.insert(*t);
        }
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
        if matches!(t, HOME | FIGHT | FISH) || TABS.iter().any(|x| x.1 == t) {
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
        Some(Act::Tab(_) | Act::DungeonTier(_) | Act::Spell(_) | Act::Spec(_) | Act::Lesson(_) | Act::Good(_) | Act::Trade(_) | Act::TradeLine(_) | Act::TradeStep(_) | Act::TradeNeed(_) | Act::TradeAbout(_) | Act::WayPart(_) | Act::Rota(_) | Act::RotaStage(_)) => "open",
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

fn quality(q: Option<u8>) -> i32 {
    q.map_or(-1, i32::from)
}

fn page_json(v: &View, path: &[usize], lost: bool) -> Value {
    let tab = path[path.len() - 1];
    let (line, warn) = paint::line_of(v, tab);
    let mut cells = cells(v, tab);
    cells.sort_by_key(|c| (c.row, c.col));
    let tabs: Vec<_> = [("總覽", HOME)].iter().chain(&TABS).map(|t| json!([t.0, t.1])).collect();
    // 沒有分頁列的畫面，手機上還是亮著它屬於哪一類
    let root = match path[0] {
        FIGHT => 0,
        FISH => FISHING,
        REMIND => HOME,
        t => t,
    };
    let mut p = json!({
        "cmd": "panel", "tabs": tabs, "root": root, "page": tab, "deep": path.len() > 1,
        "line": line, "warn": warn, "lost": if lost && tab != LOST { LOST } else { 0 },
        "c": cells.iter().map(cell_json).collect::<Vec<_>>(),
    });
    match tab {
        HOME => {
            p["head"] = v.home.head.clone().into();
            p["xp"] = json!(v.home.xp);
            p["stats"] = v.home.stats.iter().map(|(g, s, w)| json!([*g as u32, s, w])).collect::<Vec<_>>().into();
        }
        FIGHT | DRILL => {
            let f = if tab == DRILL { &v.drill } else { &v.fight };
            p["head"] = f.head.clone().into();
            p["good"] = f.good.into();
            p["lab"] = f.label.clone().into();
            p["skill"] = f.skill.clone().into();
            p["recent"] = json!(f.recent.iter().map(|r| &r.0).collect::<Vec<_>>());
            // 種類另外放，舊的手機 App 看不懂就不理它
            p["hit"] = f.hit.code().into();
            p["hits"] = json!(f.recent.iter().map(|r| r.1.code()).collect::<Vec<_>>());
            p["info"] = json!(f.info);
        }
        FISH => {
            let f = &v.fish;
            p["head"] = f.head.clone().into();
            p["good"] = f.good.into();
            p["lab"] = f.label().into();
            p["skill"] = f.item.as_ref().map_or("還沒有釣到", |i| i.0.as_str()).into();
            // 品質；-1＝不知道
            p["qs"] = json!([quality(f.item.as_ref().and_then(|i| i.1))]);
            p["recent"] = json!(f.recent.iter().map(|r| &r.0).collect::<Vec<_>>());
            p["qr"] = json!(f.recent.iter().map(|r| quality(r.1)).collect::<Vec<_>>());
            p["info"] = json!(f.info);
        }
        CATCH => {
            let l = &v.catch;
            p["head"] = l.head.clone().into();
            p["rows"] = json!(l.rows.iter().map(|r| json!([r.0, r.1, r.2])).collect::<Vec<_>>());
            p["qr"] = json!(l.rows.iter().map(|r| quality(r.3)).collect::<Vec<_>>());
            p["tips"] = json!([l.tip]);
        }
        SPELL | SPEC | LEARN | ROTA => {
            let r = match tab {
                SPEC => &v.spec,
                LEARN => &v.learn,
                ROTA => &v.rota,
                _ => &v.spell,
            };
            p["head"] = r.head.clone().into();
            p["text"] = r.tips.join("\n").into();
        }
        REPORT | DUMMY | DEATH | BOOK | FOES => {
            let r = match tab {
                DUMMY => &v.dummy,
                DEATH => &v.death,
                BOOK => &v.book,
                FOES => &v.foes,
                _ => &v.report,
            };
            p["hits"] = json!(r.hits.iter().map(|h| h.code()).collect::<Vec<_>>());
            if let Some((s, h)) = &r.best {
                p["best"] = s.clone().into();
                p["hit"] = h.code().into();
            }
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

/// 截圖模式：設 `PHONE_DEMO=ip,配對碼,秒數,第幾秒開始釣魚` 就把算好的每一頁給手機看；只能換頁，按了不會執行
pub(super) fn demo(v: &View, loot: &Value) {
    let Ok(set) = std::env::var("PHONE_DEMO") else { return };
    let mut set = set.split(',').map(str::to_owned);
    let (Some(host), Some(pair), Some(secs)) = (set.next(), set.next(), set.next().and_then(|s| s.parse().ok())) else { return };
    let fish = set.next().and_then(|s| s.parse().ok()).map_or(Duration::MAX, Duration::from_secs);
    let shared = Arc::new(Mutex::new(Shared { at: Some(Instant::now()), ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let panel = PhonePanel::new(shared.clone(), tx, egui::Context::default(), String::new());
    panel.show(v);
    let mut hub = crate::phone_panel::PhoneHub::new();
    let send = hub.send_handle();
    hub.set_panel(panel.clone());
    let goods = crate::goods::Goods::default();
    goods.sample();
    hub.set_book(crate::phone_book::PhoneBook::sample(goods, &serde_json::to_string(&crate::trades::Trades::sample()).unwrap_or_default()));
    if hub.configure(true, &[crate::phone_panel::PhoneTarget { host, pair, ..Default::default() }]).is_err() {
        return;
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if let Ok(mut s) = shared.lock() {
            s.at = Some(Instant::now());
            s.fishing = t.elapsed() >= fish;
        }
        panel.show(v);
        let _ = send.send(loot.to_string());
        let _ = send.send(json!({ "cmd": "ctl", "on": true }).to_string());
        let _ = send.send(json!({ "cmd": "state", "role": "測試角色", "spec": "盜賊", "skill": "剔骨", "key": "3", "run": true, "apm": 42, "scene": "solo", "hb": 1, "id_ok": 1, "fg_ok": 1, "kh": "6 6 3" }).to_string());
        let _ = send.send(json!({ "cmd": "names", "now": "剔骨", "nh": 2, "hh": [1, 0, 0, 2], "h": ["伏擊", "邪惡攻擊", "邪惡攻擊", "剔骨"], "m": { "3": "剔骨", "6": "邪惡攻擊" } }).to_string());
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
    fn follows_the_game_like_the_s31() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut s = Scene { worth: 3, pops: 2, ..Default::default() };
        let mut f = Follow::new(&s);
        let mut p = vec![SKILLS];
        f.step(&s, at(0), &mut p);
        assert_eq!(p, [SKILLS], "打開之前的報告與提醒不跳");
        s.main = Some(FISH);
        f.step(&s, at(1), &mut p);
        assert_eq!(p, [FISH]);
        s.pops = 3;
        f.step(&s, at(2), &mut p);
        assert_eq!(p, [REMIND], "背包快滿");
        f.step(&s, at(3), &mut p);
        p = vec![HOME];
        f.tapped(false, &mut p);
        assert_eq!(p, [FISH], "知道了，回到釣魚");
        s.main = None;
        f.step(&s, at(3), &mut p);
        f.step(&s, at(60), &mut p);
        assert_eq!(p, [FISH], "釣完留著");
        s.main = Some(FIGHT);
        f.step(&s, at(61), &mut p);
        assert_eq!(p, [FIGHT]);
        s.worth = 4;
        f.step(&s, at(62), &mut p);
        assert_eq!(p, [FIGHT, REPORT]);
        f.step(&s, at(90), &mut p);
        assert_eq!(p, [FIGHT]);
        s.main = None;
        f.step(&s, at(91), &mut p);
        f.step(&s, at(93), &mut p);
        assert_eq!(p, [HOME]);
        // 關掉開關就不換
        s.set.fish = false;
        s.main = Some(FISH);
        p = vec![GUARDS];
        f.step(&s, at(94), &mut p);
        assert_eq!(p, [GUARDS]);
    }

    #[test]
    fn old_apps_stay_where_they_are() {
        let shared = Arc::new(Mutex::new(Shared { at: Some(Instant::now()), fishing: true, ..Default::default() }));
        let p = PhonePanel::new(shared, mpsc::channel().0, egui::Context::default(), "沒有這個視窗".into());
        p.show(&sample());
        let page = |ip: &str, ask: &str| serde_json::from_str::<Value>(&p.handle(ip.parse().unwrap(), ask).unwrap()).unwrap();
        assert_eq!(page("192.0.2.31", "{}")["page"], HOME);
        let new = page("192.0.2.32", r#"{"f":true}"#);
        assert_eq!((&new["page"], &new["root"]), (&json!(FISH), &json!(FISHING)));
        assert_eq!(new["skill"], "還沒有釣到");
    }

    #[test]
    fn every_page_fits_one_packet() {
        let v = sample();
        for t in (0..PAGES).chain([PICK]) {
            assert!(page_json(&v, &[0, t], true).to_string().len() < 9000, "{t}");
        }
    }
}
