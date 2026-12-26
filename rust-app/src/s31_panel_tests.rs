use super::*;
use crate::s31_hits::Hit;
use serde_json::json;

pub(super) fn sample() -> View {
    let p0 = vec![
        cell(0, 0, "開始戰鬥循環", "要按兩次才會開始", Look::Plain, Act::Combat).wide(2),
        cell(2, 0, "群怪", "按一下換成單體", Look::On, Act::Aoe),
        cell(0, 1, "練等單刷", "使用中", Look::On, Act::Scene("solo")),
        cell(1, 1, "五人副本", "", Look::Plain, Act::Scene("dungeon")),
        cell(2, 1, "再按一次開始", "會開始自動送戰鬥按鍵", Look::Ask, Act::Combat),
        cell(0, 2, "已連線", "按一下中斷並全部停止", Look::On, Act::Connect),
        cell(1, 2, "暫停送鍵", "戰鬥循環沒在跑", Look::Off, Act::Pause),
        switch(2, 2, "低血保命", false, Act::Guard("lowhp", true)),
        cell(0, 3, "角色設定檔：測試角色", "共 5 個，按一下選別的", Look::Plain, Act::Tab(PROFILES)).wide(3),
    ];
    let mut pages = blank();
    pages[0] = p0;
    pages[FIGHT] = fight_cells();
    pages[GUARD_MORE] = vec![cell(0, 0, "低血保命：間隔", "1.5 秒", Look::Plain, Act::Step("lowhp_cd", 0))];
    View { line: "測試角色　按鍵已連線".into(), warn: false, pages, fight: fight_top(), report: Default::default(), dummy: Default::default(), home: Default::default(), check: Default::default(), lost: Default::default(), spell: Default::default(), death: Default::default(), spec: Default::default(), talents: String::new(), fish: Default::default(), catch: Default::default(), book: Default::default(), foes: Default::default(), remind: String::new(), keys: vec!["shift+1".into()] }
}

fn fight_cells() -> Vec<Cell> {
    vec![
        cell(0, 2, "停止戰鬥循環", "按一下就停", Look::On, Act::Combat).wide(2),
        cell(2, 2, "暫停送鍵", "循環照跑，先不按", Look::Plain, Act::Pause),
        cell(0, 3, "單體", "按一下換成群怪", Look::Plain, Act::Aoe),
        cell(1, 3, "任務攻略", "看完會回到這裡", Look::Plain, Act::Guide),
        cell(2, 3, "控制台", "其他設定", Look::Plain, Act::Tab(0)),
        cell(2, 1, "打開 6 號技能", "會存進設定檔，馬上生效", Look::Ask, Act::OpenLit),
    ]
}

fn fight_top() -> fight::FightTop {
    let info = vec![("本場時間".into(), "1:23".into()), ("本場按鍵".into(), "45 次".into())];
    fight::FightTop { head: "正在送按鍵".into(), good: true, skill: "邪惡攻擊".into(), hit: Hit::Plain, flash: false, quiet: false, recent: ["邪惡攻擊", "剔骨", "伏擊", "邪惡攻擊"].map(|n| (n.to_owned(), Hit::of(n))).into(), info }
}

#[test]
fn the_fight_page_has_no_tabs() {
    let v = sample();
    assert_eq!(hit(&v, FIGHT, 250, 40), None);
    assert_eq!(hit(&v, FIGHT, 300, 420), Some(Act::Combat));
    assert_eq!(hit(&v, FIGHT, 700, 300), Some(Act::OpenLit));
    assert_eq!(hit(&v, FIGHT, 700, 520), Some(Act::Tab(0)));
    let mut w = v.clone();
    w.fight.skill = "剔骨".into();
    assert!(same_page(&v, &w, 0) && !same_page(&v, &w, FIGHT), "其他頁不用跟著重畫");
}

#[test]
fn a_restart_does_not_leave_the_fight_page() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let mut s = FightShow::default();
    assert!(!s.step(false, BLIP, t));
    assert!(s.step(true, BLIP, at(100)));
    assert!(!s.step(false, BLIP, at(200)) && s.on);
    assert!(!s.step(true, BLIP, at(600)) && s.on, "換設定重啟，不算新的一輪");
    s.step(false, BLIP, at(1000));
    s.step(false, BLIP, at(1900));
    assert!(!s.on);
    assert!(s.step(true, BLIP, at(2000)));
    // 釣完多留一會兒
    let stay = Duration::from_secs(20);
    s.step(false, stay, at(3000));
    s.step(false, stay, at(22_000));
    assert!(s.on);
    s.step(false, stay, at(23_100));
    assert!(!s.on);
}

#[test]
fn buttons_fit_and_do_not_overlap() {
    let mut all: Vec<_> = (0..TABS.len()).map(tab_rect).collect();
    all.push((812, 16, 172, 68)); // S31 自己的「離開」
    for row in 0..4 {
        all.extend((0..3).map(|col| cell(col, row, "", "", Look::Plain, Act::Aoe).rect()));
    }
    no_overlap(&all);
    let keys: Vec<_> = cells(&sample(), PICK).iter().map(Cell::rect).collect();
    assert_eq!(keys.len(), 28);
    no_overlap(&keys);
}

fn no_overlap(all: &[(i32, i32, i32, i32)]) {
    for (i, a) in all.iter().enumerate() {
        assert!(a.0 >= 0 && a.1 >= 0 && a.0 + a.2 <= 984 && a.1 + a.3 <= 600, "{a:?}");
        assert!(a.3 >= 48);
        for b in &all[i + 1..] {
            assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_tap_finds_its_button() {
    let v = sample();
    let at = |x, y| hit(&v, 0, x, y);
    assert_eq!(at(300, 200), Some(Act::Combat));
    assert_eq!(at(700, 200), Some(Act::Aoe));
    assert_eq!((at(60, 40), at(300, 40)), (Some(Act::Tab(QUICK)), Some(Act::Tab(SKILLS))));
    assert_eq!(at(400, 400), None, "現在不能按的按鈕");
    assert_eq!(at(10, 120), None);
    assert_eq!(at(600, 520), Some(Act::Tab(PROFILES)));
    // 數字：左半減、右半加
    assert_eq!(hit(&v, GUARD_MORE, 100, 200), Some(Act::Step("lowhp_cd", -1)));
    assert_eq!(hit(&v, GUARD_MORE, 300, 200), Some(Act::Step("lowhp_cd", 1)));
    assert_eq!(hit(&v, PICK, 100, 200), Some(Act::SetKey(0, "1")));
    assert_eq!(hit(&v, PICK, 950, 520), Some(Act::Back));
}

#[test]
fn back_returns_to_where_it_was_opened() {
    let mut p = vec![0];
    go(&mut p, Act::Tab(MENU));
    go(&mut p, Act::Tab(LIFE));
    go(&mut p, Act::Tab(KEY_LIST));
    go(&mut p, Act::Tab(PICK + 8));
    assert_eq!(p, [MENU, LIFE, KEY_LIST, PICK + 8]);
    go(&mut p, Act::SetKey(8, "f"));
    go(&mut p, Act::Back);
    assert_eq!(p, [MENU, LIFE]);
    go(&mut p, Act::Tab(FIGHT));
    go(&mut p, Act::Back);
    assert_eq!(p, [FIGHT]);
}

#[test]
fn counts_each_tap_once() {
    let a = |n: i64, age: i64| Answer::read(&json!({"action": "panel", "open": true, "have": 3, "n": n, "x": 1, "y": 2, "v": 3, "age": age})).unwrap();
    let mut seen = None;
    assert!(!a(4, 10).tapped(&mut seen), "剛連上，之前點的不算");
    assert!(a(5, 10).tapped(&mut seen));
    assert!(!a(5, 200).tapped(&mut seen));
    assert!(!a(6, 5000).tapped(&mut seen), "太久以前");
    assert!(!a(0, 0).tapped(&mut seen), "板子重開機");
    assert!(a(1, 0).tapped(&mut seen));
    assert!(Answer::read(&json!({"status": "error"})).is_none(), "舊韌體");
}

#[test]
fn messages_lose_their_tags_and_icons() {
    assert_eq!(plain("[戰鬥循環] 已停止。"), "已停止。");
    assert_eq!(plain("🎯 已切換場景：【🗺 練等單刷】"), "已切換場景：【 練等單刷】");
}

#[test]
fn draws_a_page_the_board_accepts() {
    for page in [0, FIGHT, GUARD_MORE, PICK] {
        let j = draw(&sample(), 0, page).unwrap();
        assert!(j.starts_with(&[0xFF, 0xD8]) && j.len() < 200_000, "{}", j.len());
        // 要看圖時設 S31_DUMP=資料夾
        if let Some(d) = std::env::var_os("S31_DUMP") {
            std::fs::write(std::path::Path::new(&d).join(format!("sample_{page}.jpg")), &j).unwrap();
        }
    }
}

/// 開著嗎、收到第幾版、點了幾次、點哪裡、上一次有沒有要它打開
#[derive(Default)]
struct Board {
    open: bool,
    have: i64,
    n: i64,
    at: (i32, i32),
    told: bool,
}

/// 這台電腦上的假 S31
fn fake_board(ip: &str) -> Arc<Mutex<Board>> {
    use std::io::{Read, Write};
    let board: Arc<Mutex<Board>> = Arc::default();
    let (http, udp) = (std::net::TcpListener::bind((ip, 80)).unwrap(), UdpSocket::bind((ip, 8888)).unwrap());
    let b = Arc::clone(&board);
    std::thread::spawn(move || {
        for mut s in http.incoming().flatten() {
            let (mut got, mut buf) = (Vec::new(), [0u8; 65536]);
            let v = loop {
                let n = s.read(&mut buf).unwrap();
                got.extend(&buf[..n]);
                let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&got[..at]).into_owned();
                let len: usize = head.split("Content-Length: ").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
                if got.len() >= at + 4 + len {
                    break head.split("v=").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
                }
            };
            b.lock().unwrap().have = v;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let b = Arc::clone(&board);
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = udp.recv_from(&mut buf) {
            let ask: Value = serde_json::from_slice(&buf[..n]).unwrap();
            let mut b = b.lock().unwrap();
            let want = ask["fight"] == true;
            if want != b.told {
                (b.told, b.open) = (want, want);
            }
            let say = json!({"action": "panel", "open": b.open, "have": b.have, "n": b.n, "x": b.at.0, "y": b.at.1, "v": b.have, "age": 10});
            let _ = udp.send_to(say.to_string().as_bytes(), from);
        }
    });
    board
}

/// 關掉「開打顯示戰鬥畫面」：開打不跳、手動打開留在原頁，抓不到色塊還是要跳
#[test]
#[ignore = "會用 127.0.0.11 的 80 與 8888 埠"]
fn the_fight_page_can_be_turned_off() {
    const IP: &str = "127.0.0.11";
    let board = fake_board(IP);
    let auto = crate::s31_auto::Auto { fight: false, ..Default::default() };
    let shared = Arc::new(Mutex::new(Shared { host: IP.into(), code: "123456".into(), auto, ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let live = Arc::new(AtomicBool::new(false));
    let (s, l) = (Arc::clone(&shared), Arc::clone(&live));
    std::thread::spawn(move || serve(&s, &tx, &|| {}, "沒有這個視窗", &l, &Reminders::default()));
    let s = Arc::clone(&shared);
    let mut view = sample();
    view.pages[LOST] = vec![cell(1, 3, "一鍵檢查", "", Look::Plain, Act::Tab(CHECK))];
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(50));
        let mut s = s.lock().unwrap();
        s.at = Some(Instant::now());
        s.view = s.open.then(|| view.clone());
    });
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let open = || board.lock().unwrap().open;
    let tap = |x, y| {
        let mut b = board.lock().unwrap();
        (b.n, b.at) = (b.n + 1, (x, y));
        drop(b);
        wait(900);
        rx.try_recv().ok()
    };
    wait(800);
    live.store(true, Ordering::SeqCst);
    wait(1500);
    assert!(!open(), "開打不能跳出來");
    board.lock().unwrap().open = true;
    wait(1500);
    assert!(open(), "自己打開的不能被收掉");
    assert_eq!(tap(700, 200), Some(Act::Aoe), "停在一般的戰鬥分頁，不是戰鬥畫面");
    board.lock().unwrap().open = false;
    wait(800);
    shared.lock().unwrap().lost = true;
    wait(1500);
    assert!(open(), "抓不到色塊要跳出來");
    shared.lock().unwrap().lost = false;
    wait(1500);
    assert!(!open(), "恢復後自己收掉");
    // 警告時換去看別頁，恢復後留著
    shared.lock().unwrap().lost = true;
    wait(1500);
    assert_eq!(tap(500, 520), None);
    shared.lock().unwrap().lost = false;
    wait(1500);
    assert!(open(), "正在看一鍵檢查，不能收掉");
}

/// 從木樁測試頁開始戰鬥循環，頁面不能被換走
#[test]
#[ignore = "會用 127.0.0.10 的 80 與 8888 埠"]
fn the_dummy_page_stays_up() {
    const IP: &str = "127.0.0.10";
    let board = fake_board(IP);
    let mut view = sample();
    view.pages[0][8] = cell(0, 3, "木樁測試", "", Look::Plain, Act::Tab(DUMMY)).wide(3);
    let shared = Arc::new(Mutex::new(Shared { host: IP.into(), code: "123456".into(), ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let live = Arc::new(AtomicBool::new(false));
    let (s, l) = (Arc::clone(&shared), Arc::clone(&live));
    std::thread::spawn(move || serve(&s, &tx, &|| {}, "沒有這個視窗", &l, &Reminders::default()));
    let (s, l) = (Arc::clone(&shared), Arc::clone(&live));
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(50));
        let on = l.load(Ordering::SeqCst);
        let mut s = s.lock().unwrap();
        let [run, done] = dummy::samples();
        view.pages[DUMMY] = if on { run.2 } else { done.2 };
        (s.at, s.dummy) = (Some(Instant::now()), on);
        s.view = s.open.then(|| view.clone());
    });
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let tap = |x, y| {
        let mut b = board.lock().unwrap();
        (b.n, b.at) = (b.n + 1, (x, y));
        drop(b);
        wait(1200);
        rx.try_recv().ok()
    };
    let set = |open| board.lock().unwrap().open = open;
    set(true);
    wait(1500);
    assert_eq!(tap(600, 520), None, "換頁不用交給主控台");
    live.store(true, Ordering::SeqCst);
    wait(1500);
    assert_eq!(tap(100, 520), Some(Act::Dummy("stop")), "開始後還在測試頁");
    // 按「離開」再打開：回到測試頁
    set(false);
    wait(800);
    set(true);
    wait(1500);
    assert_eq!(tap(100, 520), Some(Act::Dummy("stop")), "回來還是測試頁");
    // 去戰鬥畫面
    assert_eq!(tap(800, 520), None);
    assert_eq!(tap(100, 520), Some(Act::Aoe), "戰鬥畫面的左下角");
    set(false);
    wait(800);
    set(true);
    wait(1500);
    // 測完：戰鬥循環停了，結果要留著
    live.store(false, Ordering::SeqCst);
    wait(3000);
    assert!(board.lock().unwrap().open, "停止後不能收掉");
    assert_eq!(tap(100, 520), Some(Act::Dummy("apply")), "看得到結果");
}

/// 真的 S31：S31_IP、S31_CODE。打開控制台 → 送圖 → 點按鈕 → 收到動作。只收動作不執行，不會送任何按鍵
#[test]
#[ignore = "需要 S31 開著（韌體 5.3）"]
fn panel_live() {
    let env = |k: &str| std::env::var(k).unwrap();
    let shared = Arc::new(Mutex::new(Shared { host: env("S31_IP"), code: env("S31_CODE"), ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let s = shared.clone();
    let live = Arc::new(AtomicBool::new(false));
    let l = live.clone();
    std::thread::spawn(move || serve(&s, &tx, &|| {}, "沒有這個視窗", &l, &Reminders::default()));
    let sock = UdpSocket::bind("0.0.0.0:0").unwrap();
    sock.connect((env("S31_IP").as_str(), 8888)).unwrap();
    let tap = |x: i32, y: i32| {
        let _ = sock.send(json!({"action": "screen", "tap_x": x, "tap_y": y}).to_string().as_bytes());
    };
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let feed = || {
        let mut s = shared.lock().unwrap();
        s.at = Some(Instant::now());
        s.view = s.open.then(sample);
        s.open
    };
    wait(1000);
    tap(600, 500); // 主頁的「控制台」
    for _ in 0..10 {
        wait(100);
        feed();
    }
    assert!(feed(), "控制台沒有打開");
    wait(800);
    tap(700, 200);
    let t = Instant::now();
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Act::Aoe);
    println!("點選到主控台 {:?}", t.elapsed());
    tap(400, 400);
    assert!(rx.recv_timeout(Duration::from_millis(600)).is_err(), "不能按的按鈕不該有動作");
    tap(900, 40); // 離開
    wait(800);
    assert!(!shared.lock().unwrap().open);

    // 戰鬥循環開始：自己換成戰鬥畫面；停止後自己回主頁
    let run = |ms: u64| {
        for _ in 0..ms / 100 {
            wait(100);
            feed();
        }
    };
    live.store(true, Ordering::SeqCst);
    run(2500);
    assert!(feed(), "戰鬥畫面沒有自己打開");
    if std::env::var("KEEP").is_ok() {
        run(20_000);
    }
    tap(300, 420);
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Act::Combat);
    tap(900, 40);
    run(1500);
    assert!(!feed(), "離開後同一場不該再跳出來");
    live.store(false, Ordering::SeqCst);
    run(1500);
    live.store(true, Ordering::SeqCst);
    run(2000);
    assert!(feed(), "下一次開始要再跳出來");
    live.store(false, Ordering::SeqCst);
    run(2500);
    assert!(!feed(), "停止後要回主頁");
}

/// 開釣自己換成釣魚畫面，收竿後留一會兒再收掉；接著開打要換成戰鬥畫面
#[test]
#[ignore = "會用 127.0.0.23 的 80 與 8888 埠"]
fn fishing_takes_the_screen() {
    const IP: &str = "127.0.0.23";
    let board = fake_board(IP);
    let mut view = sample();
    view.pages[FISH] = vec![cell(0, 3, "次數歸零", "", Look::Plain, Act::FishReset)];
    let auto = crate::s31_auto::Auto { report_stay: 3, ..Default::default() };
    let shared = Arc::new(Mutex::new(Shared { host: IP.into(), code: "123456".into(), auto, ..Default::default() }));
    let (tx, rx) = mpsc::channel();
    let live = Arc::new(AtomicBool::new(false));
    let (s, l) = (Arc::clone(&shared), Arc::clone(&live));
    std::thread::spawn(move || serve(&s, &tx, &|| {}, "沒有這個視窗", &l, &Reminders::default()));
    let s = Arc::clone(&shared);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(50));
        let mut s = s.lock().unwrap();
        s.at = Some(Instant::now());
        s.view = s.open.then(|| view.clone());
    });
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let open = || board.lock().unwrap().open;
    let tap = |x, y| {
        let mut b = board.lock().unwrap();
        (b.n, b.at) = (b.n + 1, (x, y));
        drop(b);
        wait(900);
        rx.try_recv().ok()
    };
    wait(800);
    shared.lock().unwrap().fishing = true;
    wait(1500);
    assert!(open(), "開釣要自己打開");
    assert_eq!(tap(100, 520), Some(Act::FishReset), "在釣魚畫面");
    shared.lock().unwrap().fishing = false;
    wait(1500);
    assert!(open(), "收竿後留一會兒");
    wait(3000);
    assert!(!open(), "之後自己收掉");
    shared.lock().unwrap().fishing = true;
    wait(1500);
    shared.lock().unwrap().fishing = false;
    wait(500);
    live.store(true, Ordering::SeqCst);
    wait(1500);
    assert!(open());
    assert_eq!(tap(300, 420), Some(Act::Combat), "換成戰鬥畫面");
    live.store(false, Ordering::SeqCst);
    wait(2000);
    assert!(!open());
    // 關掉開關就不跳
    shared.lock().unwrap().auto.fish = false;
    shared.lock().unwrap().fishing = true;
    wait(1500);
    assert!(!open());
}
