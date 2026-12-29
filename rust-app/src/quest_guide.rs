//! 任務攻略：在遊戲裡點任務，S31 就顯示那個任務要做什麼、去哪裡。
//!
//! 插件（`ESP32AssistBlocks_Quest.lua`）把內容切段寫成身分色塊下方第 5 排（y + 40）的色塊；
//! 這裡收齊後排成 1024×600 的頁面，用 HTTP 送到 S31 的 `/guide/live`（格式見韌體 main/guide.h）。
//! 插件平常也在背景送任務日誌，所以 S31 上按「任務清單」就能直接挑任務來看（點了哪裡用 UDP `guide` 問）。
//! 手機 App 的「任務」頁也能挑：手機定時要清單（`quests`）、點了送 `quest:編號`，都在這裡處理，主控台縮小也有效。
//! 本機有下載的攻略時（quest_data.rs），步驟與注意事項也一起顯示；還沒接的任務可以用名稱搜尋（手機送 `qfind:文字`）。
//! 手機也能直接看整份攻略（`qread:編號`），不用經過 S31。
//! 交掉任務後改顯示「接下來」：下一個任務是什麼、去哪裡接，點一下就看它的攻略。
//! 副本首領攻略（boss_data.rs）也用同一組頁面：進副本列出首領、開打時換成那一隻、打贏後標記並收掉。
//! 看過的任務存在 `python/quest_history.json`，主控台可以再叫出來看。

use crate::boss_data::{self, Do, Event, Place, Run};
use crate::phone_panel::PhoneSendHandle;
use crate::quest_data;
use crate::quest_routes::{self, Verdict};
use crate::game_status::Reminders;
use crate::goods::Goods;
use crate::skill_book::SkillBook;
use crate::safety_guards::{decode_frame_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAGIC: u8 = 0x51;
const Y_OFFSET: i32 = 40;
/// 要比插件每段的顯示時間（0.12 秒）短，第一段才不會漏
const POLL_IDLE: Duration = Duration::from_millis(100);
const POLL_BUSY: Duration = Duration::from_millis(40);
const HISTORY_MAX: usize = 200;
/// 韌體一次最多收幾頁
const MAX_PAGES: usize = 6;
const FOUND: u8 = 9;
/// 手機一次最多收幾個搜尋結果
const FIND_MAX: usize = 30;
const ASK_EVERY: Duration = Duration::from_millis(250);
/// 打贏後清單留這麼久就收掉，回到原本的畫面
const WON_STAY: Duration = Duration::from_secs(20);
// 清單上不是任務也不是首領的列
const TO_BOSSES: u32 = u32::MAX;
const TO_QUESTS: u32 = u32::MAX - 1;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quest {
    pub id: u32,
    /// 1 使用者點的、0 進度更新、2 任務不在了（ready＝交掉的，否則是放棄）、3 切換 S31 模式（不是任務）、4 背景送來先存著的、
    /// FOUND 搜尋來的（不是插件送的）
    pub kind: u8,
    pub title: String,
    tags: String,
    line: Option<Line>,
    map: String,
    at: Option<(f32, f32)>,
    /// 從角色到目標：往東、往南為正
    dir: Option<(f32, f32)>,
    dist: Option<u32>,
    hint: String,
    ready: bool,
    item: String,
    objectives: Vec<(bool, String)>,
    summary: String,
    desc: String,
    /// 交掉的任務才有：遊戲裡查過、這個角色還沒做的下一個；None＝沒裝資料插件
    after: Option<Vec<u32>>,
    /// 升級路線說要不要接
    pub take: Option<Verdict>,
}

/// 這個任務所在的任務線
#[derive(Debug, Clone, PartialEq, Default)]
struct Line {
    name: String,
    done: u32,
    total: u32,
    next: Vec<Next>,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Next {
    /// '>' 還沒接、'=' 已經接了、'~' 接到另一條任務線
    how: char,
    name: String,
    who: String,
    place: String,
    /// 接這個之前還要完成的其他任務
    need: String,
}

impl Line {
    /// 接在標籤後面，用 \u{1e} 隔開；舊版插件沒有
    fn parse(f: &[&str]) -> Option<Self> {
        let next = |s: &&str| {
            let how = s.chars().next().filter(|c| ">=~".contains(*c))?;
            let c: Vec<&str> = s[1..].split('\u{1d}').collect();
            let get = |i: usize| c.get(i).copied().unwrap_or("").to_owned();
            let place = [get(2), get(3)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("　座標 ");
            (!get(0).is_empty()).then(|| Next { how, name: get(0), who: get(1), place, need: get(4) })
        };
        Some(Self {
            name: f.first().filter(|s| !s.is_empty())?.to_string(),
            done: f.get(1)?.parse().ok()?,
            total: f.get(2)?.parse().ok()?,
            next: f[3..].iter().filter_map(next).collect(),
        })
    }
}

impl Quest {
    pub fn parse(s: &str) -> Option<Self> {
        let f: Vec<&str> = s.split('\u{1f}').collect();
        let id = f.first()?.parse().ok()?;
        let kind = f.get(1)?.parse().ok()?;
        if kind == 2 || kind == 3 {
            return Some(Self { id, kind, ready: f.get(2) == Some(&"1"), after: f.get(3).map(|l| l.split(' ').filter_map(|n| n.parse().ok()).collect()), ..Default::default() });
        }
        let get = |i: usize| f.get(i).copied().unwrap_or("").to_owned();
        let pair = |i: usize| Some((f.get(i)?.parse().ok()?, f.get(i + 1)?.parse().ok()?));
        let tags: Vec<&str> = f.get(3).copied().unwrap_or("").split('\u{1e}').collect();
        let q = Self {
            id,
            kind,
            title: get(2),
            tags: tags[0].to_owned(),
            line: Line::parse(&tags[1..]),
            map: get(4),
            at: pair(5),
            dir: pair(7),
            dist: f.get(9).and_then(|v| v.parse().ok()),
            hint: get(10),
            ready: f.get(11) == Some(&"1"),
            item: get(12),
            objectives: f
                .get(13)
                .unwrap_or(&"")
                .split('\u{1e}')
                .filter_map(|o| Some((o.starts_with('1'), o.get(1..).filter(|t| !t.is_empty())?.to_owned())))
                .collect(),
            summary: get(14),
            desc: get(15),
            after: None,
            take: None,
        };
        (!q.title.is_empty()).then_some(q)
    }

    /// 例如「往東北，約 320 碼」
    fn way(&self) -> String {
        let dir = self.dir.filter(|(x, y)| x.hypot(*y) > 0.5).map(|(x, y)| {
            const NAMES: [&str; 8] = ["東", "東南", "南", "西南", "西", "西北", "北", "東北"];
            let i = (y.atan2(x) / std::f32::consts::FRAC_PI_4).round() as i32;
            format!("往{}", NAMES[i.rem_euclid(8) as usize])
        });
        let dist = self.dist.map(|d| if d < 10 { "就在旁邊".to_owned() } else { format!("約 {d} 碼") });
        [dir, dist].into_iter().flatten().collect::<Vec<_>>().join("，")
    }
}

/// 任務清單的一列
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: u32,
    pub title: String,
    pub zone: String,
    pub ready: bool,
    pub done: u32,
    pub total: u32,
}

/// 清單是 kind 5；不是清單就回 None
fn parse_list(s: &str) -> Option<Vec<Row>> {
    let f: Vec<&str> = s.strip_prefix("0\u{1f}5")?.split('\u{1f}').skip(1).collect();
    let row = |c: &[&str]| {
        Some(Row {
            id: c[0].parse().ok()?,
            title: c[1].to_owned(),
            zone: c[2].to_owned(),
            ready: c[3] == "1",
            done: c[4].parse().ok()?,
            total: c[5].parse().ok()?,
        })
    };
    Some(f.chunks_exact(6).filter_map(row).collect())
}

/// 這個任務的網頁攻略（用使用者自己的瀏覽器開，程式不抓內容）
pub fn web_url(id: u32) -> String {
    format!("https://www.wowhead.com/tw/quest={id}")
}

/// 收齊同一批的所有段落；每批只交出一次
#[derive(Default)]
struct Assembler {
    txn: Option<u8>,
    parts: Vec<Option<Vec<u8>>>,
    done: bool,
}

impl Assembler {
    fn feed(&mut self, p: &[u8]) -> Option<String> {
        let (&txn, &i, &n) = (p.first()?, p.get(1)?, p.get(2)?);
        if i == 0 || i > n {
            return None;
        }
        if self.txn != Some(txn) || self.parts.len() != n as usize {
            *self = Self { txn: Some(txn), parts: vec![None; n as usize], done: false };
        }
        self.parts[i as usize - 1] = Some(p[3..].to_vec());
        if self.done || self.parts.iter().any(Option::is_none) {
            return None;
        }
        self.done = true;
        Some(String::from_utf8_lossy(&self.parts.iter().flatten().flatten().copied().collect::<Vec<u8>>()).into_owned())
    }
}

fn read_strip(x: i32, y: i32, tolerance: u16) -> Option<Vec<u8>> {
    #[cfg(test)]
    if let Some(p) = tests::FAKE_STRIP.lock().unwrap().pop_front() {
        return Some(p);
    }
    let row = crate::vision::capture_row_rgb(x, y + Y_OFFSET, IDENTITY_CELLS as i32 * IDENTITY_CELL_W).ok()?;
    let w = IDENTITY_CELL_W as usize;
    let cells: Vec<_> = (0..IDENTITY_CELLS).map(|i| row.get(i * w + w / 2).and_then(|px| quantize_rgb(*px, tolerance))).collect();
    decode_frame_cells(&cells, MAGIC)
}

// ---------- 送到 S31 ----------

#[derive(Clone, Copy, Default)]
struct Post {
    /// 馬上翻到第幾頁（0 起算）；None＝只換內容，不打擾畫面
    show: Option<usize>,
    list: bool,
}

const SHOW: Post = Post { show: Some(0), list: false };

/// 錯誤訊息可以直接給人看
fn post_live(host: &str, code: &str, pages: &[Vec<u8>], how: Post) -> Result<(), String> {
    let body: Vec<u8> = pages.iter().flat_map(|p| (p.len() as u32).to_le_bytes().into_iter().chain(p.iter().copied())).collect();
    let show = how.show.map_or(String::new(), |p| format!("&show={}", p + 1));
    post_to(host, code, &format!("/guide/live?list={}{show}", how.list as u8), &body)
}

/// 把內容送到 S31 的某個網址（控制台也用這個）
pub(crate) fn post_to(host: &str, code: &str, path: &str, body: &[u8]) -> Result<(), String> {
    let r = send_body(host, code, path, body);
    // 配對碼不對時板子不等內容收完就關線，這裡常只看到連線中斷；再問一次確認原因
    if r.is_err() && code_refused(host, code) {
        return Err(BAD_CODE.to_owned());
    }
    r
}

const BAD_CODE: &str = "配對碼不對，請看 S31 主頁上的 6 位數字";

fn code_refused(host: &str, code: &str) -> bool {
    let Some(addr) = (host, 80).to_socket_addrs().ok().and_then(|mut a| a.next()) else { return false };
    let ask = || {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        s.write_all(format!("GET /update HTTP/1.1\r\nHost: {host}\r\nX-Code: {code}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
        let mut buf = [0u8; 64];
        let n = s.read(&mut buf).ok()?;
        Some(String::from_utf8_lossy(&buf[..n]).split(' ').nth(1) == Some("403"))
    };
    ask().unwrap_or(false)
}

fn send_body(host: &str, code: &str, path: &str, body: &[u8]) -> Result<(), String> {
    if host.is_empty() {
        return Err("還沒找到 S31，請先在上面選 S31 七吋板".to_owned());
    }
    let addr: SocketAddr = (host, 80).to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or("S31 的位址不對")?;
    let io = |e: std::io::Error| format!("連不到 S31（{host}）：{e}");
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(io)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(8)));
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nX-Code: {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    // 寫到一半失敗，也先看板子有沒有說原因
    let wrote = s.write_all(head.as_bytes()).and_then(|()| s.write_all(body));
    let mut buf = [0u8; 512];
    let n = match s.read(&mut buf) {
        Ok(n) => n,
        Err(e) => return Err(io(wrote.err().unwrap_or(e))),
    };
    match String::from_utf8_lossy(&buf[..n]).split(' ').nth(1) {
        Some("200") => Ok(()),
        Some("403") => Err(BAD_CODE.to_owned()),
        Some("404" | "405") => Err("S31 的韌體太舊，還不能顯示任務攻略".to_owned()),
        Some(c) => Err(format!("S31 不接受這一頁（{c}）")),
        None => Err("S31 沒有回應".to_owned()),
    }
}

// ---------- S31 上點了什麼 ----------

#[derive(Debug, PartialEq)]
enum Tap {
    /// 要看任務清單
    List,
    Row { page: usize, y: i32 },
}

#[derive(Default)]
struct Board {
    link: Option<(String, UdpSocket)>,
    asked: Option<Instant>,
    /// 上次看到的次數；None＝剛連上，之前點的不算
    seen: Option<i64>,
}

impl Board {
    /// 定時問 S31；有新的點選才回傳
    fn poll(&mut self, host: &str) -> Option<Tap> {
        if host.is_empty() {
            return None;
        }
        if self.link.as_ref().is_none_or(|l| l.0 != host) {
            let s = UdpSocket::bind("0.0.0.0:0").ok()?;
            s.connect((host, 8888)).and(s.set_nonblocking(true)).ok()?;
            *self = Self { link: Some((host.to_owned(), s)), ..Default::default() };
        }
        let sock = &self.link.as_ref()?.1;
        if self.asked.is_none_or(|t| t.elapsed() >= ASK_EVERY) {
            self.asked = Some(Instant::now());
            let _ = sock.send(br#"{"action":"guide"}"#);
        }
        let mut buf = [0u8; 512];
        let mut tap = None;
        while let Ok(n) = sock.recv(&mut buf) {
            let v: serde_json::Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
            tap = tapped(&v, &mut self.seen).or(tap);
        }
        tap
    }
}

fn tapped(v: &serde_json::Value, seen: &mut Option<i64>) -> Option<Tap> {
    let n = v["n"].as_i64().filter(|_| v["action"] == "guide")?;
    let old = seen.replace(n)?;
    // 板子重開機後從 0 算起；太久以前的也不理
    if n == old || n == 0 || v["age"].as_i64()? > 3000 {
        return None;
    }
    Some(match usize::try_from(v["page"].as_i64()?) {
        Ok(page) => Tap::Row { page, y: v["y"].as_i64()? as i32 },
        Err(_) => Tap::List,
    })
}

// ---------- 看過的任務 ----------

fn history_path() -> Option<PathBuf> {
    crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("quest_history.json"))
}

fn id_of(raw: &str) -> Option<u32> {
    raw.split('\u{1f}').next()?.parse().ok()
}

fn with_kind(raw: &str, kind: u8) -> String {
    let mut f: Vec<&str> = raw.split('\u{1f}').collect();
    let k = kind.to_string();
    if let Some(v) = f.get_mut(1) {
        *v = &k;
    }
    f.join("\u{1f}")
}

/// 看過的放最前面；背景送來的只更新內容，不改順序。同一個任務只留最新的，回傳存下來的內容。
/// 重點版沒有劇情，沿用之前收過的；存太多時先丟不在任務日誌（active）裡的
fn remember(list: &mut Vec<String>, raw: &str, active: &[Row]) -> String {
    let (id, background) = (id_of(raw), raw.split('\u{1f}').nth(1) == Some("4"));
    let mut raw = raw.to_owned();
    let at = list.iter().position(|r| id_of(r) == id);
    let old = at.map(|i| list.remove(i));
    if let Some(old) = &old {
        if let (Some(""), Some(desc)) = (raw.split('\u{1f}').nth(15), old.split('\u{1f}').nth(15)) {
            raw += desc;
        }
        if background && old.split('\u{1f}').nth(1) != Some("4") {
            raw = with_kind(&raw, 0);
        }
    }
    list.insert(if background { at.unwrap_or(list.len()) } else { 0 }, raw.clone());
    while list.len() > HISTORY_MAX {
        let drop = list.iter().rposition(|r| id_of(r) != id && !active.iter().any(|a| Some(a.id) == id_of(r)));
        list.remove(drop.unwrap_or(list.len() - 1));
    }
    raw
}

// ---------- 背景執行緒 ----------

#[derive(Default, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub code: String,
    /// 色塊位置與容差；None＝停用
    pub pos: Option<(i32, i32, u16)>,
    /// 要不要處理任務；關掉時只收角色狀態
    pub quests: bool,
    /// 交掉任務後要不要列出接下來做什麼
    pub next: bool,
    /// 要不要自己顯示副本首領攻略
    pub boss: bool,
}

#[derive(Default)]
struct Shared {
    set: Settings,
    history: Vec<String>,
    /// 任務清單的原文；和 history 存在同一個檔，放在最後
    list: Option<String>,
    phones: PhoneSendHandle,
    status: Option<Result<String, String>>,
}

impl Shared {
    fn rows(&self) -> Vec<Row> {
        self.list.as_deref().and_then(parse_list).unwrap_or_default()
    }

    fn save(&self) {
        if cfg!(test) {
            return;
        }
        let all: Vec<&String> = self.history.iter().chain(&self.list).collect();
        if let (Some(p), Ok(j)) = (history_path(), serde_json::to_vec(&all)) {
            let _ = std::fs::write(p, j);
        }
    }
}

/// 要求看某個任務，或手機要清單
enum Ask {
    Show(u32),
    /// 手機點的：結果要回給手機
    Phone(u32),
    List,
    Find(String),
    /// 在手機上看攻略
    Read(u32),
    /// 看某個副本的首領清單
    Bosses(u32),
}

/// 給手機執行緒用的入口
#[derive(Clone)]
pub struct QuestRemote(Sender<Ask>);

impl QuestRemote {
    /// 手機的 `quests`（要清單）、`quest:編號`（顯示到 S31）、`qfind:文字`（用名稱找任務）
    /// 與 `qread:編號`（在手機上看）
    pub fn submit(&self, cmd: &str, arg: &str) {
        let ask = match (cmd, arg.parse()) {
            ("quests", _) => Ask::List,
            ("quest", Ok(id)) => Ask::Phone(id),
            ("qread", Ok(id)) => Ask::Read(id),
            ("qfind", _) => Ask::Find(arg.to_owned()),
            _ => return,
        };
        let _ = self.0.send(ask);
    }
}

/// 送給手機的清單；now 是 S31 正在顯示的任務，why 有字表示現在不能用的原因
fn phone_list(set: &Settings, rows: &[Row], on: On) -> String {
    let why = if set.pos.is_none() || !set.quests {
        "主控台的任務攻略還沒設定好：到「硬體與進階 → 任務攻略」打勾，並填 S31 主頁上的 6 位配對碼。"
    } else if set.host.is_empty() {
        "主控台還沒找到 S31：到「硬體與進階 → 任務攻略」按「找 S31」。"
    } else {
        ""
    };
    let now = if let On::Quest(id) = on { id } else { 0 };
    let l: Vec<_> = rows.iter().map(|r| serde_json::json!([r.id, r.title, r.zone, r.ready, r.done, r.total, quest_routes::shared().say(r.id).map_or(-1, |v| v.take as i32)])).collect();
    serde_json::json!({ "cmd": "quests", "why": why, "now": now, "l": l }).to_string()
}

/// 送給手機的搜尋結果；q 原樣送回，手機才知道是不是現在要的
fn phone_found(all: &[quest_data::Entry], rows: &[Row], q: &str) -> String {
    let (n, l) = quest_data::find(all, q, FIND_MAX);
    let l: Vec<_> = l.iter().map(|e| serde_json::json!([e.id, e.title, e.zone, rows.iter().any(|r| r.id == e.id)])).collect();
    let why = if all.is_empty() { "這台電腦沒有攻略資料，不能搜尋。" } else { "" };
    serde_json::json!({ "cmd": "qfound", "q": q, "why": why, "n": n, "l": l }).to_string()
}

/// 一包最多放多少內容；一包 UDP 太大容易掉
const PAGE_BYTES: usize = 5000;

/// 送給手機看的整份攻略，太長就分成幾包。b 是一段段的 [樣式, 文字]，x 是交完之後可以接著看的任務
fn phone_guide(id: u32, q: Option<Quest>, rows: &[Row], dir: &std::path::Path) -> Vec<String> {
    let Some(q) = q else {
        return vec![serde_json::json!({ "cmd": "qpage", "id": id, "i": 1, "n": 1, "why": "找不到這個任務，可能已經交掉了，也沒有它的攻略資料。" }).to_string()];
    };
    let q = Quest { take: q.take.clone().or_else(|| quest_routes::shared().say(id)), ..q };
    let guide = quest_data::load(dir, id);
    if !cfg!(test) && guide.as_ref().is_some_and(|g| g.english) {
        quest_data::want(dir, id);
    }
    let next: Vec<_> = upcoming(&q, rows, dir).into_iter().filter(|u| u.id > 0).map(|u| serde_json::json!([u.id, u.title, u.note, u.from])).collect();
    let mut parts: Vec<Vec<(&str, String)>> = vec![Vec::new()];
    let mut size = 0;
    for b in render::blocks(&q, guide.as_ref()) {
        size += b.1.len();
        if size > PAGE_BYTES && !parts[parts.len() - 1].is_empty() {
            parts.push(Vec::new());
            size = b.1.len();
        }
        parts.last_mut().unwrap().push(b);
    }
    let n = parts.len();
    let page = |(i, b)| serde_json::json!({ "cmd": "qpage", "id": id, "t": q.title, "i": i + 1, "n": n, "b": b, "x": next, "why": "" }).to_string();
    parts.into_iter().enumerate().map(page).collect()
}

/// 沒接的任務給手機存起來的內容，和線上用名稱找來看的一樣
const NOT_MINE: &str = "這個任務現在不在你的任務清單裡";

pub(crate) fn saved_page(q: &quest_data::Whole, take: Option<Verdict>) -> Vec<(&'static str, String)> {
    let page = Quest { id: q.id, kind: FOUND, title: q.title.clone(), map: q.zone.clone(), take, ..Default::default() };
    // 線上看的時候，什麼都沒有的攻略當作沒有
    let g = Some(&q.guide).filter(|g| g.start.is_some() || !g.steps.is_empty() || !g.tips.is_empty());
    // 沒連線時不知道身上有哪些，這一句不能說
    render::blocks(&page, g).into_iter().filter(|b| b.1 != NOT_MINE).collect()
}

/// 下一個任務的說明、找誰接
pub(crate) fn next_note(side: &str, guide: &quest_data::Guide) -> (String, String) {
    let note = if side.is_empty() { "下一個".to_owned() } else { format!("只有{side}能接") };
    let from = guide.start.iter().flat_map(|s| [s.text.as_str(), s.place.as_str()]).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("　");
    (note, from)
}

/// 主控台視窗最小化時畫面迴圈會停，所以用背景執行緒讀色塊
pub struct QuestGuide {
    shared: Arc<Mutex<Shared>>,
    again: Sender<Ask>,
    /// 同一排色塊送來的角色狀態
    pub reminders: Reminders,
    /// 同一排色塊送來的技能說明
    pub skills: SkillBook,
    /// 同一排色塊送來的材料與專業
    pub goods: Goods,
}

impl QuestGuide {
    pub fn start() -> Self {
        let mut history: Vec<String> = history_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let list = history.pop_if(|r| parse_list(r).is_some());
        let shared = Arc::new(Mutex::new(Shared { history, list, ..Default::default() }));
        let (again, rx) = mpsc::channel();
        let (reminders, skills, goods) = (Reminders::default(), SkillBook::default(), Goods::default());
        if crate::ui_snapshot::snapshot_dir().is_none() {
            reminders.progress.load();
            skills.load();
            goods.load();
        }
        let (s, r, k, g) = (Arc::clone(&shared), reminders.clone(), skills.clone(), goods.clone());
        let _ = thread::Builder::new().name("quest-guide".to_owned()).spawn(move || watch(&s, &rx, &r, &k, &g));
        Self { shared, again, reminders, skills, goods }
    }

    pub fn set(&self, set: Settings) {
        if let Ok(mut s) = self.shared.lock() {
            s.set = set;
        }
    }

    /// 把看過的任務再送到 S31
    pub fn show_again(&self, id: u32) {
        let _ = self.again.send(Ask::Show(id));
    }

    /// 在 S31 上列出這個副本的首領
    pub fn show_bosses(&self, inst: u32) {
        let _ = self.again.send(Ask::Bosses(inst));
    }

    /// 現在這個角色的名字；記路線用
    pub fn who(&self) -> String {
        who(&self.goods, &self.reminders)
    }

    /// 任務日誌裡的前幾個；追蹤中的在前
    pub fn tracked(&self, n: usize) -> Vec<Row> {
        let mut r = self.shared.lock().map(|s| s.rows()).unwrap_or_default();
        r.truncate(n);
        r
    }

    pub fn remote(&self) -> QuestRemote {
        QuestRemote(self.again.clone())
    }

    pub fn set_phones(&self, h: PhoneSendHandle) {
        if let Ok(mut s) = self.shared.lock() {
            s.phones = h;
        }
    }

    /// 最近看過的任務（編號, 名稱）
    pub fn recent(&self, n: usize) -> Vec<(u32, String)> {
        self.shared.lock().map(|s| s.history.iter().filter_map(|r| Quest::parse(r)).filter(|q| q.kind != 4).take(n).map(|q| (q.id, q.title)).collect()).unwrap_or_default()
    }

    pub fn status(&self) -> Option<Result<String, String>> {
        self.shared.lock().ok().and_then(|s| s.status.clone())
    }
}

fn who(goods: &Goods, reminders: &Reminders) -> String {
    let long = Some(goods.who()).filter(|w| !w.is_empty()).or_else(|| reminders.status().map(|s| s.name)).unwrap_or_default();
    // 還沒收過角色的也要能選路線
    long.split('-').next().filter(|w| !w.is_empty()).unwrap_or("我").to_owned()
}

/// S31 的即時頁現在放的是什麼
#[derive(Clone, Copy, PartialEq)]
enum On {
    Unknown,
    Quest(u32),
    List,
    /// 剛交完任務的「接下來」
    After,
    /// 副本的首領清單、某一隻首領
    Bosses,
    Boss(u32),
}

/// 從 S31、手機或主控台挑的任務。存著的方向和距離已經過時，不顯示；還沒收到內容就先說明。
/// 不在任務日誌裡的（搜尋來的）只有本機攻略
fn picked(history: &[String], rows: &[Row], id: u32, dir: &std::path::Path) -> Option<Quest> {
    if let Some(q) = history.iter().find(|r| id_of(r) == Some(id)).and_then(|r| Quest::parse(r)) {
        return Some(Quest { dir: None, dist: None, ..q });
    }
    let Some(r) = rows.iter().find(|r| r.id == id) else {
        let (title, map) = quest_data::name_of(dir, id)?;
        return Some(Quest { id, kind: FOUND, title, map, ..Default::default() });
    };
    Some(Quest {
        id,
        title: r.title.clone(),
        map: r.zone.clone(),
        ready: r.ready,
        summary: "詳細內容還沒從遊戲傳過來，收到後這一頁會自己補上。急著看的話，請在遊戲裡點一下這個任務。".to_owned(),
        ..Default::default()
    })
}

/// 接下來可以做的一個任務
#[derive(Debug, Clone, PartialEq, Default)]
struct Up {
    /// 0＝只知道名稱，點了沒有東西看
    id: u32,
    title: String,
    /// 找誰、在哪裡接
    from: String,
    note: String,
    /// 真的接在後面，不是拿身上的任務來補的
    next: bool,
}

/// 「接下來」一頁放得下幾個
pub(crate) const UP_MAX: usize = 3;

/// 交完任務 q 接下來可以做的。遊戲裡的任務線知道這個角色做過哪些，優先用；沒有才查本機的對照
fn upcoming(q: &Quest, rows: &[Row], dir: &std::path::Path) -> Vec<Up> {
    let after = q.after.as_ref().map_or_else(|| quest_data::after(dir, q.id), |l| l.iter().map(|&id| (id, String::new())).collect());
    let known: Vec<_> = after.into_iter().filter_map(|(id, side)| Some((id, quest_data::name_of(dir, id)?.0, side))).collect();
    let up = |id: u32, title: String, side: &str| {
        let start = quest_data::load(dir, id).and_then(|g| g.start).unwrap_or_default();
        let have = rows.iter().any(|r| r.id == id || r.title == title);
        let note = if have { "已經接了".to_owned() } else if side.is_empty() { "下一個".to_owned() } else { format!("只有{side}能接") };
        let from = if have { String::new() } else { [start.text, start.place].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("　") };
        Up { id, title, from, note, next: true }
    };
    let mut line: Vec<Up> = Vec::new();
    for n in q.line.iter().flat_map(|l| &l.next) {
        if n.how == '~' {
            line.push(Up { title: n.name.clone(), note: "另一條任務線".to_owned(), next: true, ..Default::default() });
            continue;
        }
        let id = rows.iter().find(|r| r.title == n.name).map(|r| r.id).or_else(|| known.iter().find(|k| k.1 == n.name).map(|k| k.0));
        let mut u = up(id.unwrap_or(0), n.name.clone(), "");
        if n.how == '>' && !n.who.is_empty() {
            u.from = [format!("接任務：{}", n.who), n.place.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("　");
        }
        if n.how == '>' && !n.need.is_empty() {
            u.note = "還有前置任務".to_owned();
            u.from = format!("要先完成：{}", n.need);
        }
        line.push(u);
    }
    if line.is_empty() {
        line = known.into_iter().map(|(id, title, side)| up(id, title, &side)).collect();
    }
    line.truncate(UP_MAX);
    line
}

/// 剛交掉任務 q：下一個不滿一頁時，用身上的任務補滿（可以交的、同一區的優先）
fn after_done(q: &Quest, zone: &str, rows: &[Row], dir: &std::path::Path) -> Vec<Up> {
    let mut l = upcoming(q, rows, dir);
    let mut rest: Vec<&Row> = rows.iter().filter(|r| r.id != q.id && !l.iter().any(|u| u.id == r.id || u.title == r.title)).collect();
    rest.sort_by_key(|r| (!r.ready, r.zone != zone));
    l.extend(rest.into_iter().map(|r| Up {
        id: r.id,
        title: r.title.clone(),
        from: r.zone.clone(),
        note: if r.ready { "可以交了".to_owned() } else { "身上的任務".to_owned() },
        next: false,
    }));
    l.truncate(UP_MAX);
    l
}

/// 遊戲給的內容加上本機的攻略，排成頁面
fn draw(q: &Quest, rows: &[Row]) -> Vec<Vec<u8>> {
    let dir = quest_data::dir();
    let guide = quest_data::load(&dir, q.id);
    if !cfg!(test) && guide.as_ref().is_some_and(|g| g.english) {
        quest_data::want(&dir, q.id);
    }
    // 遊戲已經給了任務線，就不用再查
    let ups = if q.line.as_ref().is_some_and(|l| !l.next.is_empty()) { Vec::new() } else { upcoming(q, rows, &dir) };
    let q = &Quest { take: quest_routes::shared().say(q.id), ..q.clone() };
    render::pages(q, guide.as_ref(), &ups)
}

/// 首領清單的頁面，和每一列是哪一隻
fn boss_list(place: &Place, run: &Run, quests: bool) -> (Vec<Vec<u8>>, Vec<u32>) {
    let mut ids: Vec<u32> = place.bosses.iter().map(|b| b.0).collect();
    if quests {
        ids.push(TO_QUESTS);
    }
    (render::boss_list(place, &run.killed, quests), ids)
}

/// 任務清單每一列是哪個任務；在副本裡時第一列是首領攻略
fn quest_list(rows: &[Row], here: Option<&Place>) -> (Vec<Vec<u8>>, Vec<u32>) {
    let mut all = rows.to_vec();
    if let Some(p) = here {
        all.insert(0, Row { id: TO_BOSSES, title: "副本首領攻略".to_owned(), zone: p.name.clone(), ready: false, done: 0, total: 0 });
    }
    (render::list(&all), all.iter().map(|r| r.id).collect())
}

fn watch(shared: &Mutex<Shared>, again: &Receiver<Ask>, reminders: &Reminders, skills: &SkillBook, goods: &Goods) {
    let mut asm = Assembler::default();
    let mut busy: Option<Instant> = None;
    let mut board = Board::default();
    let mut on = On::Unknown;
    // 清單頁上每一列是哪個任務，以及離開清單前在第幾頁
    let (mut listed, mut list_page): (Vec<u32>, usize) = (Vec::new(), 0);
    // 這一趟副本、清單上列的是哪個副本，以及什麼時候自己收掉
    let (mut run, mut place, mut close): (Run, Option<Place>, Option<Instant>) = (Run::default(), None, None);
    loop {
        thread::sleep(if busy.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) { POLL_BUSY } else { POLL_IDLE });
        let Ok(set) = shared.lock().map(|s| s.set.clone()) else { return };
        let say = |r: Result<String, String>| {
            if let Ok(mut s) = shared.lock() {
                s.status = Some(r);
            }
        };

        if close.is_some_and(|t| Instant::now() >= t) {
            close = None;
            if on == On::Bosses && post_live(&set.host, &set.code, &[], Post::default()).is_ok() {
                on = On::Unknown;
            }
        }

        // 在 S31 上挑任務，或在主控台按「顯示」
        let (mut boss, mut open_bosses) = (None, false);
        let mut for_phone = false;
        let mut want = match again.try_recv() {
            Ok(Ask::Show(id)) => Some(id),
            Ok(Ask::Phone(id)) => {
                for_phone = true;
                Some(id)
            }
            Ok(Ask::Find(q)) => {
                let Ok((phones, rows)) = shared.lock().map(|s| (s.phones.clone(), s.rows())) else { return };
                // 第一次要讀全部名稱，不要擋住收色塊
                thread::spawn(move || phones.send(phone_found(quest_data::index(), &rows, &q)));
                continue;
            }
            Ok(Ask::Read(id)) => {
                let Ok((phones, rows, q)) = shared.lock().map(|s| (s.phones.clone(), s.rows(), picked(&s.history, &s.rows(), id, &quest_data::dir()))) else { return };
                thread::spawn(move || {
                    for p in phone_guide(id, q, &rows, &quest_data::dir()) {
                        phones.send(p);
                    }
                });
                continue;
            }
            Ok(Ask::List) => {
                let Ok(s) = shared.lock() else { return };
                s.phones.send(phone_list(&set, &s.rows(), on));
                continue;
            }
            Ok(Ask::Bosses(inst)) => {
                place = boss_data::index().place(inst);
                (open_bosses, list_page) = (place.is_some(), 0);
                None
            }
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => None,
        };
        let mut open_list = false;
        match set.pos.filter(|_| set.quests || set.boss).and_then(|_| board.poll(&set.host)) {
            Some(Tap::List) => match on {
                On::Boss(_) => open_bosses = true,
                On::Unknown | On::Bosses if run.place.is_some() => {
                    place.clone_from(&run.place);
                    (open_bosses, list_page) = (true, 0);
                }
                _ => open_list = true,
            },
            Some(Tap::Row { page, y }) => {
                if matches!(on, On::List | On::Bosses) {
                    list_page = page;
                }
                match render::row_at(page, y).map(|i| listed.get(i).copied()) {
                    Some(Some(0)) if on == On::After => {}
                    Some(Some(TO_BOSSES)) if on == On::List => {
                        place.clone_from(&run.place);
                        (open_bosses, list_page) = (true, 0);
                    }
                    Some(Some(TO_QUESTS)) if on == On::Bosses => (open_list, list_page) = (true, 0),
                    Some(Some(id)) if on == On::Bosses => boss = Some(id),
                    Some(Some(id)) if matches!(on, On::List | On::After) => want = Some(id),
                    _ if on == On::Bosses => open_bosses = true,
                    // 主控台剛重開，不知道 S31 上的清單是哪些：重送一份
                    _ => open_list = true,
                }
            }
            None => {}
        }
        // 遊戲裡的色塊
        let mut raw = None;
        if want.is_none() && boss.is_none() && !open_list && !open_bosses {
            let Some((x, y, tol)) = set.pos else { continue };
            let Some(p) = read_strip(x, y, tol) else { continue };
            busy = Some(Instant::now());
            raw = asm.feed(&p);
            let Some(r) = &raw else { continue };
            if let Some(e) = Event::parse(r) {
                if !set.boss {
                    continue;
                }
                match run.step(&e, boss_data::index(), Instant::now()) {
                    Do::Nothing => {}
                    Do::Boss(id) => {
                        boss = Some(id);
                        place.clone_from(&run.place);
                    }
                    Do::Pick if matches!(on, On::Boss(_) | On::Bosses) => {}
                    Do::List | Do::Pick => {
                        place.clone_from(&run.place);
                        (open_bosses, list_page) = (true, 0);
                    }
                    Do::Won(who) => {
                        // 只換掉剛打的那一隻，正在看別的就不動
                        let mine = matches!(on, On::Boss(id) if who.contains(&id)) || (on == On::Bosses && place == run.place);
                        if let Some(p) = run.place.as_ref().filter(|_| mine) {
                            let (pages, ids) = boss_list(p, &run, set.quests);
                            if post_live(&set.host, &set.code, &pages, Post { show: None, list: true }).is_ok() {
                                (on, listed, place, close) = (On::Bosses, ids, run.place.clone(), Some(Instant::now() + WON_STAY));
                            }
                        }
                    }
                    Do::Leave => {
                        if matches!(on, On::Boss(_) | On::Bosses) && post_live(&set.host, &set.code, &[], Post::default()).is_ok() {
                            (on, close) = (On::Unknown, None);
                        }
                    }
                }
                if boss.is_none() && !open_bosses {
                    continue;
                }
            }
        }
        if want.is_some() || open_list || boss.is_some() || open_bosses {
            reminders.reading_guide();
            close = None;
        }
        if let Some(id) = boss {
            let r = match boss_data::load(id) {
                Some((b, inst)) => post_live(&set.host, &set.code, &render::boss(&b, inst, run.role, run.level(id)), SHOW).map(|()| b.name),
                None => Err("找不到這隻首領的攻略，請重跑一次 boss_guides.py".to_owned()),
            };
            if r.is_ok() {
                on = On::Boss(id);
            }
            say(r.map(|n| format!("已顯示首領攻略：{n}")));
            continue;
        }
        if let Some(p) = place.as_ref().filter(|_| open_bosses) {
            let (pages, ids) = boss_list(p, &run, set.quests);
            list_page = list_page.min(pages.len().saturating_sub(1));
            let r = post_live(&set.host, &set.code, &pages, Post { show: Some(list_page), list: true });
            if r.is_ok() {
                (on, listed) = (On::Bosses, ids);
            }
            say(r.map(|()| format!("S31 正在看首領清單：{}", p.name)));
            continue;
        }
        if let Some(id) = want {
            let Ok((q, rows)) = shared.lock().map(|s| (picked(&s.history, &s.rows(), id, &quest_data::dir()), s.rows())) else { return };
            let title = q.as_ref().map(|q| q.title.clone()).unwrap_or_default();
            let r = match q {
                Some(q) => post_live(&set.host, &set.code, &draw(&q, &rows), SHOW),
                None => Err("找不到這個任務，可能已經交掉了".to_owned()),
            };
            if r.is_ok() {
                on = On::Quest(id);
            }
            if for_phone {
                let Ok(s) = shared.lock() else { return };
                let t = r.as_ref().map_or_else(Clone::clone, |()| format!("S31 正在顯示：{title}"));
                s.phones.send(serde_json::json!({ "cmd": "rcmsg", "t": t }).to_string());
                s.phones.send(phone_list(&set, &s.rows(), on));
            }
            say(r.map(|()| format!("已顯示：{title}")));
            continue;
        }
        if open_list {
            let Ok(rows) = shared.lock().map(|s| s.rows()) else { return };
            let (pages, ids) = quest_list(&rows, run.place.as_ref());
            list_page = list_page.min(pages.len().saturating_sub(1));
            let r = post_live(&set.host, &set.code, &pages, Post { show: Some(list_page), list: true });
            if r.is_ok() {
                (on, listed) = (On::List, ids);
            }
            say(r.map(|()| format!("S31 正在看任務清單（{} 個）", rows.len())));
            continue;
        }

        let Some(raw) = raw else { continue };
        if reminders.feed(&raw) || skills.feed(&raw) || goods.feed(&raw) || !set.quests {
            continue;
        }
        if let Some(rows) = parse_list(&raw) {
            let Ok(mut s) = shared.lock() else { return };
            let old = s.rows();
            if old == rows {
                continue;
            }
            s.list = Some(raw);
            s.save();
            drop(s);
            let gone = |id| old.iter().any(|r| r.id == id) && !rows.iter().any(|r| r.id == id);
            match on {
                On::List => {
                    let (pages, ids) = quest_list(&rows, run.place.as_ref());
                    if post_live(&set.host, &set.code, &pages, Post { show: None, list: true }).is_ok() {
                        listed = ids;
                    }
                }
                // 正在看的任務交掉或放棄了
                On::Quest(id) if gone(id) => {
                    if post_live(&set.host, &set.code, &[], Post::default()).is_ok() {
                        on = On::Unknown;
                    }
                }
                _ => {}
            }
            continue;
        }
        let Some(q) = Quest::parse(&raw) else { continue };
        if q.kind == 3 {
            let done = crate::board::toggle_mode(&set.host);
            say(done.map(|game| format!("S31 已切到{}模式", if game { "遊戲" } else { "副屏" })).map_err(|e| format!("切換模式失敗：{e}")));
            continue;
        }
        // S31 上正在看別的任務或清單時，不要被進度更新換掉
        let mine = on == On::Quest(q.id);
        if q.kind == 2 {
            if q.ready {
                quest_routes::shared().done(&who(goods, reminders), q.id);
            }
            if q.ready && set.next && (mine || matches!(on, On::Unknown | On::After)) {
                let Ok((old, rows)) = shared.lock().map(|s| (picked(&s.history, &s.rows(), q.id, &quest_data::dir()), s.rows())) else { return };
                let old = Quest { after: q.after.clone(), ..old.unwrap_or(q) };
                let zone = rows.iter().find(|r| r.id == old.id).map_or(old.map.clone(), |r| r.zone.clone());
                let ups = after_done(&old, &zone, &rows, &quest_data::dir());
                // 沒在看任務時，查得到下一個才顯示
                if ups.iter().any(|u| u.next || mine) {
                    let r = post_live(&set.host, &set.code, &render::after(&old.title, &ups), Post { show: None, list: true });
                    if r.is_ok() {
                        on = On::After;
                        listed = render::after_rows(&ups);
                    }
                    say(r.map(|()| format!("交掉了：{}，S31 顯示接下來做什麼", old.title)));
                    continue;
                }
            }
            if mine || on == On::Unknown {
                let r = post_live(&set.host, &set.code, &[], Post::default());
                if r.is_ok() {
                    on = On::Unknown;
                }
                say(r.map(|()| "任務已交，S31 收掉那一頁".to_owned()));
            }
            continue;
        }
        let (q, rows) = {
            let Ok(mut s) = shared.lock() else { return };
            let rows = s.rows();
            let raw = remember(&mut s.history, &raw, &rows);
            s.save();
            // 補上之前收過的劇情再顯示
            (Quest { kind: q.kind, ..Quest::parse(&raw).unwrap_or(q) }, rows)
        };
        if q.kind == 1 {
            reminders.reading_guide();
        }
        if q.kind == 1 || mine || (q.kind == 0 && on == On::Unknown) {
            let r = post_live(&set.host, &set.code, &draw(&q, &rows), if q.kind == 1 { SHOW } else { Post::default() });
            if r.is_ok() {
                on = On::Quest(q.id);
            }
            say(r.map(|()| format!("已顯示：{}", q.title)));
        }
    }
}

// ---------- 排版 ----------

pub(crate) mod render {
    use crate::quest_routes::Take;
    use super::{Quest, Row, Up, FOUND, MAX_PAGES, UP_MAX};
    use crate::boss_data::{self, Boss, Instance, Place, Role};
    use crate::quest_data::Guide;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush, GetCurrentObject, GetTextExtentPoint32W, SelectObject,
        SetBkMode, SetTextColor, TextOutW, ANTIALIASED_QUALITY, FW_NORMAL, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
        DIB_RGB_COLORS, FF_DONTCARE, FW_BOLD, HBITMAP, HDC, HFONT, HGDIOBJ, OBJ_FONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };

    const W: usize = 1024;
    /// 顯示高度；JPEG 多 8 行是解碼器要的，不會顯示
    const H: i32 = 600;
    const JPEG_H: usize = 608;
    const LEFT: i32 = 48;
    const TOP: i32 = 28;
    /// 內容到這裡為止；再下面留給 S31 換頁時短暫出現的頁碼提示
    const FOOT: i32 = 516;

    // 0xRRGGBB，和 S31 自己的頁面同一組顏色
    const TEXT: u32 = 0x00EC_F0F5;
    const SUB: u32 = 0x00A3_ADBB;
    const BLUE: u32 = 0x004F_B3FF;
    const GREEN: u32 = 0x0058_D68D;
    const YELLOW: u32 = 0x00FF_C848;
    const BG: u32 = 0x000B_0D10;
    const LINE: u32 = 0x0028_2E38;
    /// 可以點的方塊，和控制台的按鈕同色
    const CARD: u32 = 0x0023_2932;
    const KEY: u32 = 0x0015_191F;
    const DONE: char = '\u{E930}';
    const FLAG: char = '\u{E7C1}';
    const PIN: char = '\u{E707}';
    const STAR: char = '\u{E734}';
    const NO: char = '\u{E711}';
    const NEXT: char = '\u{E76C}';

    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        None,
        Todo,
        Done,
    }

    /// 一段文字：字級、顏色、前面的空白、勾選框、是不是小標題
    struct Para {
        text: String,
        px: i32,
        color: u32,
        gap: i32,
        mark: Mark,
        head: bool,
        icon: Option<char>,
    }

    fn para(text: impl Into<String>, px: i32, color: u32, gap: i32) -> Para {
        Para { text: text.into(), px, color, gap, mark: Mark::None, head: false, icon: None }
    }

    fn head(text: &str) -> Para {
        Para { head: true, icon: head_icon(text), ..para(text, 26, BLUE, 18) }
    }

    /// 地點：前面放一個圖釘
    fn spot(text: impl Into<String>, px: i32, color: u32, gap: i32) -> Para {
        Para { icon: Some(PIN), ..para(text, px, color, gap) }
    }

    /// 小標題配的圖示；沒列到的就只有字
    fn head_icon(text: &str) -> Option<char> {
        Some(match text {
            "要做什麼" => '\u{E73A}',
            "去哪裡" | "去哪裡接" | "地區" => PIN,
            "要用的物品" => '\u{E7B8}',
            "攻略步驟" | "怎麼打" => '\u{E736}',
            "任務線" => '\u{E71B}',
            "交完之後" => '\u{E72A}',
            "注意事項" => '\u{E7BA}',
            "任務說明" | "劇情" => '\u{E8A5}',
            "先記住這個" => '\u{E734}',
            "大家都要注意" => '\u{E716}',
            "技能說明" => '\u{E945}',
            t if t.ends_with("要注意") => '\u{E77B}',
            _ => return None,
        })
    }

    fn content(q: &Quest, guide: Option<&Guide>, ups: &[Up]) -> Vec<Para> {
        let mut v = vec![para(&q.title, 46, TEXT, 0)];
        if !q.tags.is_empty() {
            v.push(para(&q.tags, 26, SUB, 4));
        }
        if let Some(t) = &q.take {
            let (icon, color) = match t.take {
                Take::Must => (Some(STAR), YELLOW),
                Take::Skip => (Some(NO), SUB),
                Take::Along => (None, SUB),
            };
            v.push(Para { icon, ..para(t.text(), 30, color, 8) });
        }
        if q.ready {
            v.push(Para { icon: Some(DONE), ..para("目標都完成了，回去交任務", 38, GREEN, 18) });
        }
        if !q.objectives.is_empty() {
            v.push(head("要做什麼"));
            for (done, t) in &q.objectives {
                v.push(Para { mark: if *done { Mark::Done } else { Mark::Todo }, ..para(t, 36, if *done { SUB } else { TEXT }, 6) });
            }
        } else if !q.summary.is_empty() {
            v.push(head("要做什麼"));
            v.push(para(&q.summary, 36, TEXT, 6));
        }
        let start = guide.and_then(|g| g.start.as_ref()).filter(|_| q.kind == FOUND);
        if q.kind == FOUND {
            v.push(para(super::NOT_MINE, 26, SUB, 4));
            if let Some(s) = start {
                v.push(head("去哪裡接"));
                v.push(para(&s.text, 36, TEXT, 6));
                if !s.place.is_empty() {
                    v.push(spot(&s.place, 32, YELLOW, 4));
                }
            }
        }
        let mut place = if start.is_some_and(|s| !s.place.is_empty()) { String::new() } else { q.map.clone() };
        if let Some((x, y)) = q.at.filter(|_| !place.is_empty()) {
            place += &format!("　座標 {x:.1}, {y:.1}");
        }
        let way = q.way();
        if !place.is_empty() || !way.is_empty() || !q.hint.is_empty() {
            v.push(head(if q.kind == FOUND { "地區" } else { "去哪裡" }));
            for (t, c) in [(place, TEXT), (way, YELLOW), (q.hint.clone(), TEXT)] {
                if !t.is_empty() {
                    v.push(para(t, 36, c, 6));
                }
            }
        }
        if !q.item.is_empty() {
            v.push(head("要用的物品"));
            v.push(para(format!("{}（追蹤列任務旁的圖示，點它使用）", q.item), 36, TEXT, 6));
        }
        if let Some(g) = guide.filter(|g| !g.steps.is_empty()) {
            v.push(head("攻略步驟"));
            if g.old {
                v.push(Para { head: true, ..para("只有舊版遊戲的攻略，位置可能和現在不同", 26, YELLOW, 4) });
            }
            for (i, s) in g.steps.iter().enumerate() {
                // 座標要和步驟在同一頁
                v.push(Para { head: !s.place.is_empty(), ..para(format!("{}. {}", i + 1, s.text), 32, TEXT, 10) });
                if !s.place.is_empty() {
                    v.push(spot(&s.place, 28, YELLOW, 2));
                }
                v.extend(s.more.iter().map(|t| para(t, 28, SUB, 2)));
            }
        }
        if let Some(l) = &q.line {
            v.push(head("任務線"));
            v.push(para(format!("{}（完成 {} / {}）", l.name, l.done, l.total), 32, TEXT, 6));
            for n in &l.next {
                let what = match n.how {
                    '=' => "下一個（已經接了）",
                    '~' => "接著是另一條任務線",
                    _ => "下一個",
                };
                v.push(para(format!("{what}：{}", n.name), 34, YELLOW, 10));
                let from = [&n.who, &n.place].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("　");
                if !from.is_empty() && n.how == '>' {
                    v.push(para(format!("找誰接：{from}"), 30, TEXT, 2));
                }
                if !n.need.is_empty() {
                    v.push(para(format!("還要先完成：{}", n.need), 30, SUB, 2));
                }
            }
            if l.next.is_empty() && l.done + 1 >= l.total {
                v.push(para("這是這條任務線的最後一個任務", 30, SUB, 6));
            }
        }
        if !ups.is_empty() {
            v.push(head("交完之後"));
            for u in ups {
                v.push(para(format!("{}：{}", u.note, u.title), 34, YELLOW, 10));
                if !u.from.is_empty() {
                    v.push(para(&u.from, 30, TEXT, 2));
                }
            }
        }
        if q.kind == FOUND && guide.is_none_or(|g| g.steps.is_empty() && g.tips.is_empty()) {
            v.push(para("這個任務沒有詳細攻略，手機或主控台的「網頁攻略」可以看玩家留言", 30, SUB, 18));
        }
        if let Some(g) = guide.filter(|g| q.kind == FOUND || !g.steps.is_empty() || !g.tips.is_empty()) {
            if !g.tips.is_empty() {
                v.push(head("注意事項"));
                v.extend(g.tips.iter().map(|t| para(t, 30, TEXT, 8)));
            }
            let mut from = vec![g.source.as_str()];
            if !g.tips.is_empty() {
                from.push("Warcraft Wiki");
            }
            from.retain(|s| !s.is_empty());
            from.dedup();
            let english = if g.english { "　英文的部分還沒翻譯" } else { "" };
            v.push(para(format!("攻略資料：{}{english}", from.join("、")), 24, SUB, 12));
        }
        if !q.objectives.is_empty() && !q.summary.is_empty() {
            v.push(head("任務說明"));
            v.push(para(&q.summary, 32, TEXT, 6));
        }
        if !q.desc.is_empty() {
            v.push(head("劇情"));
            v.push(para(&q.desc, 30, SUB, 6));
        }
        v
    }

    /// 同樣的內容給手機排版：h 小標題、o 還沒做、x 做完了、g 可以交了、y 地點、s 次要、t 一般、m 一定要接、n 建議不接
    pub(super) fn blocks(q: &Quest, guide: Option<&Guide>) -> Vec<(&'static str, String)> {
        let kind = |p: &Para| match (p.mark, p.color) {
            _ if p.icon == Some(STAR) => "m",
            _ if p.icon == Some(NO) => "n",
            (Mark::Todo, _) => "o",
            (Mark::Done, _) => "x",
            // 步驟為了和座標同頁也標成 head，看顏色才分得出小標題
            (_, BLUE) => "h",
            (_, GREEN) => "g",
            (_, YELLOW) => "y",
            (_, SUB) => "s",
            _ => "t",
        };
        // 第一段是任務名稱，另外送
        content(q, guide, &[]).into_iter().skip(1).map(|p| (kind(&p), p.text)).collect()
    }

    /// 字（正黑體的細體在小螢幕上太淡，一律粗體）、Windows 內建的線條圖示
    #[derive(Clone, Copy, PartialEq)]
    pub(crate) enum Face {
        Bold,
        Icon,
    }

    /// Windows 11 的圖示字型；沒有就用 Windows 10 的，字碼相同
    fn icon_face() -> &'static str {
        static NEW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let dir = || std::env::var_os("WINDIR").map_or_else(|| "C:/Windows".into(), std::path::PathBuf::from);
        if *NEW.get_or_init(|| dir().join("Fonts/SegoeIcons.ttf").is_file()) { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }
    }

    /// 兩個顏色之間；`t` 是 0～256
    fn blend(a: u32, b: u32, t: u32) -> u32 {
        let ch = |s: u32| ((a >> s & 0xFF) * (256 - t) + (b >> s & 0xFF) * t) >> 8;
        ch(16) << 16 | ch(8) << 8 | ch(0)
    }

    pub(crate) struct Canvas {
        dc: HDC,
        dib: HBITMAP,
        old: HGDIOBJ,
        old_font: HGDIOBJ,
        bits: *mut u32,
        fonts: Vec<((i32, Face), HFONT)>,
        /// 換配色：（原本的顏色, 換成）
        pub(crate) swap: &'static [(u32, u32)],
        /// 字大一點
        pub(crate) big: bool,
    }

    impl Canvas {
        pub(crate) fn new() -> Option<Self> {
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W as i32,
                biHeight: -(JPEG_H as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            unsafe {
                let dc = CreateCompatibleDC(None);
                if dc.is_invalid() {
                    return None;
                }
                let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
                let dib = match CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(d) if !d.is_invalid() && !bits.is_null() => d,
                    _ => {
                        let _ = DeleteDC(dc);
                        return None;
                    }
                };
                let old = SelectObject(dc, dib);
                let old_font = GetCurrentObject(dc, OBJ_FONT);
                let _ = SetBkMode(dc, TRANSPARENT);
                Some(Self { dc, dib, old, old_font, bits: bits.cast(), fonts: Vec::new(), swap: &[], big: false })
            }
        }

        fn tint(&self, c: u32) -> u32 {
            self.swap.iter().find(|s| s.0 == c).map_or(c, |s| s.1)
        }

        /// 之後的量寬與寫字都用這個字級
        pub(crate) fn font(&mut self, px: i32) {
            self.face(px, Face::Bold);
        }

        pub(crate) fn face(&mut self, px: i32, kind: Face) {
            let f = match self.fonts.iter().find(|f| f.0 == (px, kind)) {
                Some(f) => f.1,
                None => {
                    let name = if kind == Face::Icon { icon_face() } else { "Microsoft JhengHei UI" };
                    let face: Vec<u16> = name.encode_utf16().chain([0]).collect();
                    let weight = if kind == Face::Icon { FW_NORMAL } else { FW_BOLD };
                    let f = unsafe {
                        CreateFontW(
                            -px,
                            0,
                            0,
                            0,
                            weight.0 as i32,
                            0,
                            0,
                            0,
                            DEFAULT_CHARSET.0 as u32,
                            OUT_DEFAULT_PRECIS.0 as u32,
                            CLIP_DEFAULT_PRECIS.0 as u32,
                            ANTIALIASED_QUALITY.0 as u32,
                            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                            PCWSTR(face.as_ptr()),
                        )
                    };
                    self.fonts.push(((px, kind), f));
                    f
                }
            };
            unsafe { SelectObject(self.dc, f) };
        }

        pub(crate) fn width(&self, s: &str) -> i32 {
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut z = SIZE::default();
            unsafe {
                let _ = GetTextExtentPoint32W(self.dc, &w, &mut z);
            }
            z.cx
        }

        pub(crate) fn text(&self, x: i32, y: i32, s: &str, c: u32) {
            let w: Vec<u16> = s.encode_utf16().collect();
            let c = self.tint(c);
            // GDI 的顏色順序是 0xBBGGRR
            let bgr = COLORREF((c & 0xFF) << 16 | (c & 0xFF00) | c >> 16);
            unsafe {
                let _ = SetTextColor(self.dc, bgr);
                let _ = TextOutW(self.dc, x, y, &w);
                let _ = GdiFlush();
            }
        }

        pub(crate) fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
            let c = self.tint(c);
            for j in y.max(0)..(y + h).min(JPEG_H as i32) {
                for i in x.max(0)..(x + w).min(W as i32) {
                    // 座標已夾在 W×JPEG_H 之內
                    unsafe { *self.bits.add(j as usize * W + i as usize) = c };
                }
            }
        }

        /// 圓角方塊，邊緣和底下的顏色混在一起；`r` 是高的一半就成了圓形或膠囊
        pub(crate) fn round(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
            let r = r.min(w / 2).min(h / 2).max(0);
            let c = self.tint(c);
            for j in y.max(0)..(y + h).min(JPEG_H as i32) {
                for i in x.max(0)..(x + w).min(W as i32) {
                    // 離圓角中心多遠；座標以像素中心算
                    let far = |p: i32, a: i32, len: i32| (a + r - p).max(p + 1 - (a + len - r)).max(0) as f32 - 0.5;
                    let (dx, dy) = (far(i, x, w), far(j, y, h));
                    let t = if dx > 0.0 && dy > 0.0 { (r as f32 + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0) } else { 1.0 };
                    // 座標已夾在 W×JPEG_H 之內
                    unsafe {
                        let p = self.bits.add(j as usize * W + i as usize);
                        *p = if t >= 1.0 { c } else { blend(*p & 0xFF_FFFF, c, (t * 256.0) as u32) };
                    }
                }
            }
        }

        fn icon(&mut self, x: i32, y: i32, px: i32, g: char, color: u32) {
            self.face(px, Face::Icon);
            self.text(x, y, &g.to_string(), color);
        }

        fn mark(&mut self, m: Mark, x: i32, y: i32) {
            match m {
                Mark::None => {}
                Mark::Todo => {
                    self.round(x, y, 30, 30, 15, YELLOW);
                    self.round(x + 3, y + 3, 24, 24, 12, BG);
                }
                Mark::Done => {
                    self.round(x, y, 30, 30, 15, GREEN);
                    // 打勾：兩段斜線
                    for i in 0..7 {
                        self.fill(x + 6 + i, y + 13 + i, 3, 4, BG);
                    }
                    for i in 0..12 {
                        self.fill(x + 12 + i, y + 19 - i, 3, 4, BG);
                    }
                }
            }
        }

        /// 太長就截短加上…
        pub(crate) fn cut(&self, s: &str, max: i32) -> String {
            cut(self, s, max)
        }

        pub(crate) fn jpeg(&self) -> Option<Vec<u8>> {
            let raw = unsafe { std::slice::from_raw_parts(self.bits.cast::<u8>(), W * JPEG_H * 4) };
            crate::side_screen::encode_still(raw, JPEG_H as u16)
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            unsafe {
                let _ = SelectObject(self.dc, self.old_font);
                for (_, f) in &self.fonts {
                    let _ = DeleteObject(*f);
                }
                let _ = SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.dib);
                let _ = DeleteDC(self.dc);
            }
        }
    }

    /// 中文每個字都能換行，英文與數字整串不拆；標點不放行首，左括號不放行尾
    pub(crate) fn wrap(text: &str, max: i32, width: impl Fn(&str) -> i32) -> Vec<String> {
        const NO_START: &str = "，。、；：！？」』）》〉…,.;:!?)";
        let mut out = Vec::new();
        for l in text.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
            let mut words: Vec<String> = Vec::new();
            for c in l.chars() {
                match words.last_mut() {
                    Some(w) if NO_START.contains(c) || w.ends_with(|p: char| "「『（《〈(".contains(p)) || (c.is_ascii_graphic() && w.ends_with(|p: char| p.is_ascii_graphic())) => w.push(c),
                    _ => words.push(c.to_string()),
                }
            }
            let mut line = String::new();
            for w in words {
                if !line.is_empty() && width(&format!("{line}{w}")) > max {
                    out.push(line.trim_end().to_owned());
                    line.clear();
                }
                if !(line.is_empty() && w == " ") {
                    line += &w;
                }
            }
            if !line.is_empty() {
                out.push(line);
            }
        }
        out
    }

    struct Line {
        page: usize,
        x: i32,
        y: i32,
        text: String,
        px: i32,
        color: u32,
        mark: Mark,
        icon: Option<char>,
    }

    fn line_h(px: i32) -> i32 {
        px * 13 / 10
    }

    /// 先排好每一行在第幾頁的哪裡，才知道總共幾頁
    fn layout(c: &mut Canvas, all: &[Para]) -> Vec<Line> {
        let mut lines = Vec::new();
        let (mut page, mut y) = (0, TOP);
        for (k, p) in all.iter().enumerate() {
            c.font(p.px);
            let x = match (p.mark, p.icon) {
                (Mark::None, None) => LEFT,
                (Mark::None, _) => LEFT + p.px * 14 / 10,
                _ => LEFT + 50,
            };
            let h = line_h(p.px);
            // 小標題不要孤單留在頁尾；後面接的也是標題（步驟＋座標）就一路算到內容
            let more = all[k..].iter().take_while(|p| p.head).count();
            let next: i32 = all[k + 1..].iter().take(more).map(|n| n.gap + line_h(n.px)).sum();
            y += p.gap;
            for (i, text) in wrap(&p.text, W as i32 - LEFT - x, |s| c.width(s)).into_iter().enumerate() {
                if y + h + next > FOOT {
                    page += 1;
                    y = TOP;
                }
                lines.push(Line { page, x, y, text, px: p.px, color: p.color, mark: if i == 0 { p.mark } else { Mark::None }, icon: p.icon.filter(|_| i == 0) });
                y += h;
            }
        }
        lines
    }

    // 清單頁：每頁 6 列，一列 70 點高；最下面是 S31 自己的按鈕
    const ROWS: usize = 6;
    const ROW_Y: i32 = 92;
    const ROW_H: i32 = 70;

    /// 每一頁最後一行是不是標題（測試用）
    #[cfg(test)]
    pub(super) fn ends_with_heading(q: &Quest, guide: Option<&Guide>) -> bool {
        let mut c = Canvas::new().unwrap();
        let all = content(q, guide, &[]);
        let lines = layout(&mut c, &all);
        lines.windows(2).any(|w| w[0].page != w[1].page && all.iter().any(|p| p.head && p.color == BLUE && p.text == w[0].text))
    }

    /// 清單第 page 頁高度 y 是第幾個任務
    pub(super) fn row_at(page: usize, y: i32) -> Option<usize> {
        let i = (y - ROW_Y).div_euclid(ROW_H);
        (0..ROWS as i32).contains(&i).then_some(page * ROWS + i as usize)
    }

    /// 太長就截短加上…
    fn cut(c: &Canvas, s: &str, max: i32) -> String {
        if c.width(s) <= max {
            return s.to_owned();
        }
        let mut t: Vec<char> = s.chars().collect();
        while t.pop().is_some() {
            let u: String = t.iter().chain(&['…']).collect();
            if c.width(&u) <= max {
                return u;
            }
        }
        String::new()
    }

    /// 清單的一列：圖示、名稱、中間的地區、右邊的狀態、進度（千分之幾）
    struct Item {
        icon: (char, u32),
        bar: Option<i32>,
        title: String,
        zone: String,
        state: String,
        color: u32,
    }

    pub(super) fn list(rows: &[Row]) -> Vec<Vec<u8>> {
        let item = |r: &Row| {
            let (state, color) = if r.ready {
                ("可以交了".to_owned(), GREEN)
            } else if r.total > 0 {
                (format!("{} / {}", r.done, r.total), YELLOW)
            } else {
                (String::new(), SUB)
            };
            let icon = match (r.id == super::TO_BOSSES, r.ready) {
                (true, _) => ('\u{E825}', BLUE),
                (_, true) => (DONE, GREEN),
                _ => (FLAG, BLUE),
            };
            let bar = (!r.ready && r.total > 0).then(|| (r.done * 1000 / r.total) as i32);
            Item { icon, bar, title: r.title.clone(), zone: r.zone.clone(), state, color }
        };
        let hint = if rows.is_empty() { String::new() } else { format!("共 {} 個，點一下看要做什麼", rows.iter().filter(|r| r.id != super::TO_BOSSES).count()) };
        draw_list("任務清單", &hint, &rows.iter().map(item).collect::<Vec<_>>())
    }

    pub(super) fn boss_list(place: &Place, killed: &std::collections::HashSet<u32>, quests: bool) -> Vec<Vec<u8>> {
        let item = |title: &str, state: &str| Item { icon: if state == "打過了" { (DONE, GREEN) } else { ('\u{F272}', BLUE) }, bar: None, title: title.to_owned(), zone: String::new(), state: state.to_owned(), color: GREEN };
        let mut rows: Vec<Item> = place.bosses.iter().map(|b| item(&b.1, if killed.contains(&b.0) { "打過了" } else { "" })).collect();
        if quests {
            rows.push(Item { icon: ('\u{E72B}', BLUE), color: SUB, ..item("回任務清單", "任務") });
        }
        draw_list(&place.name, &format!("{} 隻首領，點一下看怎麼打", place.bosses.len()), &rows)
    }

    fn draw_list(title: &str, hint: &str, rows: &[Item]) -> Vec<Vec<u8>> {
        let Some(mut c) = Canvas::new() else { return Vec::new() };
        let total = rows.len().div_ceil(ROWS).clamp(1, MAX_PAGES);
        let mut out = Vec::new();
        for n in 0..total {
            c.fill(0, 0, W as i32, JPEG_H as i32, BG);
            c.font(42);
            let title = cut(&c, title, 520);
            c.text(LEFT, 20, &title, TEXT);
            let x = LEFT + c.width(&title) + 24;
            c.font(26);
            c.text(x, 36, hint, SUB);
            if rows.is_empty() {
                c.font(34);
                for (i, s) in ["還沒有任務資料", "請開著魔獸並登入角色，任務會自己傳過來", "插件要是最新版；戰鬥中會先暫停"].into_iter().enumerate() {
                    c.text(LEFT, 180 + i as i32 * 60, s, if i == 0 { TEXT } else { SUB });
                }
            }
            for (i, r) in rows.iter().skip(n * ROWS).take(ROWS).enumerate() {
                let y = ROW_Y + i as i32 * ROW_H;
                let up = if r.bar.is_some() { 3 } else { 0 };
                c.round(LEFT, y, W as i32 - LEFT * 2, ROW_H - 8, 14, CARD);
                c.icon(LEFT + 18, y + 17 - up, 28, r.icon.0, r.icon.1);
                c.icon(W as i32 - LEFT - 36, y + 21, 20, NEXT, SUB);
                // 右邊：進度靠右對齊，左邊一點是地區
                c.font(26);
                c.text(W as i32 - LEFT - 50 - c.width(&r.state), y + 13 - up, &r.state, r.color);
                let zone = cut(&c, &r.zone, 180);
                c.text(630, y + 13 - up, &zone, SUB);
                c.font(33);
                let x = LEFT + 60;
                let title = cut(&c, &r.title, if r.zone.is_empty() { 800 } else { 630 } - x - 24);
                c.text(x, y + 8 - up, &title, TEXT);
                if let Some(p) = r.bar {
                    let w = W as i32 - LEFT * 2 - 36;
                    c.round(LEFT + 18, y + ROW_H - 17, w, 5, 2, KEY);
                    if p > 0 {
                        c.round(LEFT + 18, y + ROW_H - 17, (w * p.min(1000) / 1000).max(5), 5, 2, BLUE);
                    }
                }
            }
            if total > 1 {
                c.font(26);
                let s = format!("{} / {total}", n + 1);
                c.text(278 - c.width(&s) / 2, 537, &s, SUB);
            }
            out.extend(c.jpeg());
        }
        out
    }

    /// 「接下來」每個任務佔清單的兩列；回傳每一列點了是哪個任務
    pub(super) fn after_rows(ups: &[Up]) -> Vec<u32> {
        ups.iter().flat_map(|u| [u.id, u.id]).collect()
    }

    /// 剛交掉任務：下一個是什麼、去哪裡接。只有一頁，點哪一個就看哪一個
    pub(super) fn after(done: &str, ups: &[Up]) -> Vec<Vec<u8>> {
        let Some(mut c) = Canvas::new() else { return Vec::new() };
        let full = W as i32 - LEFT * 2;
        c.fill(0, 0, W as i32, JPEG_H as i32, BG);
        c.font(42);
        c.text(LEFT, 20, "接下來", TEXT);
        let x = LEFT + c.width("接下來") + 24;
        c.font(26);
        let s = cut(&c, &format!("交掉了：{done}"), W as i32 - LEFT - x);
        c.text(x, 36, &s, GREEN);
        for (i, u) in ups.iter().take(UP_MAX).enumerate() {
            let y = ROW_Y + i as i32 * ROW_H * 2;
            c.round(LEFT, y, full, ROW_H * 2 - 10, 14, CARD);
            if u.id == 0 {
                // 沒有資料，點了不會有反應：只畫外框
                c.round(LEFT + 2, y + 2, full - 4, ROW_H * 2 - 14, 12, BG);
            } else {
                c.icon(W as i32 - LEFT - 36, y + 56, 20, NEXT, SUB);
            }
            // 沒有第二行就放中間
            let y = if u.from.is_empty() { y + 30 } else { y };
            c.font(26);
            let w = c.width(&u.note);
            c.text(W as i32 - LEFT - 52 - w, y + 22, &u.note, if u.next { BLUE } else { SUB });
            c.icon(LEFT + 20, y + 20, 34, FLAG, if u.next { BLUE } else { SUB });
            c.font(38);
            let title = cut(&c, &u.title, full - w - 150);
            c.text(LEFT + 68, y + 11, &title, TEXT);
            let color = if u.next { YELLOW } else { SUB };
            if !u.from.is_empty() {
                c.icon(LEFT + 24, y + 80, 26, if u.from.starts_with("要先完成") { '\u{E71B}' } else { PIN }, color);
            }
            c.font(28);
            let from = cut(&c, &u.from, full - 130);
            c.text(LEFT + 68, y + 74, &from, color);
        }
        c.jpeg().into_iter().collect()
    }

    pub(super) fn pages(q: &Quest, guide: Option<&Guide>, ups: &[Up]) -> Vec<Vec<u8>> {
        draw_pages(&content(q, guide, ups), &format!("任務 {}", q.id))
    }

    fn role_name(r: Role) -> &'static str {
        match r {
            Role::Tank => "坦克",
            Role::Heal => "治療",
            Role::Dps => "輸出",
        }
    }

    /// 首領頁：一句話重點 → 自己的職責 → 大家都要注意的 → 技能 → 其他職責
    fn boss_content(b: &Boss, inst: &Instance, role: Option<Role>, level: Option<u8>) -> Vec<Para> {
        let mut v = vec![para(&b.name, 46, TEXT, 0), para(format!("{}　{}", inst.name, inst.kind), 26, SUB, 4)];
        let mut part = |title: String, list: &[String], px| {
            if !list.is_empty() {
                v.push(head(&title));
                v.extend(list.iter().map(|t| para(format!("・{t}"), px, TEXT, 6)));
            }
        };
        if !b.tip.is_empty() {
            part("先記住這個".to_owned(), std::slice::from_ref(&b.tip), 36);
        }
        let lists = [(Role::Tank, &b.tank), (Role::Heal, &b.heal), (Role::Dps, &b.dps)];
        for (r, l) in lists.iter().filter(|l| role == Some(l.0)) {
            part(format!("你是{}，要注意", role_name(*r)), l, 34);
        }
        part("大家都要注意".to_owned(), &b.all, 34);
        // 不知道職責就三種都列在前面
        for (r, l) in lists.iter().filter(|_| role.is_none()) {
            part(role_name(*r).to_owned(), l, 32);
        }
        if !b.overview.is_empty() {
            part("怎麼打".to_owned(), &b.overview.lines().map(str::to_owned).collect::<Vec<_>>(), 32);
        }
        let skills = boss_data::skills(b, role, level);
        if !skills.is_empty() {
            v.push(head("技能說明"));
            for (name, tags, text) in skills {
                let tags = if tags.is_empty() { String::new() } else { format!("（{}）", tags.join("、")) };
                v.push(Para { head: true, ..para(format!("{name}{tags}"), 32, if tags.contains("致命") || tags.contains("可中斷") { YELLOW } else { TEXT }, 12) });
                v.push(para(text, 28, SUB, 2));
            }
        }
        for (r, l) in lists.iter().filter(|l| role.is_some_and(|r| r != l.0) && !l.1.is_empty()) {
            v.push(head(&format!("{}要注意", role_name(*r))));
            v.extend(l.iter().map(|t| para(format!("・{t}"), 28, SUB, 4)));
        }
        if v.len() == 2 {
            v.push(para("這一隻還沒有攻略", 36, TEXT, 18));
        }
        if !b.from.is_empty() {
            let auto = if b.auto { "（重點是照技能標籤自動列的）" } else { "" };
            v.push(para(format!("資料：{}{auto}", b.from.join("、")), 24, SUB, 18));
        }
        v
    }

    #[cfg(test)]
    pub(super) fn boss_text(b: &Boss, inst: &Instance, role: Option<Role>) -> Vec<String> {
        boss_content(b, inst, role, None).into_iter().map(|p| p.text).collect()
    }

    #[cfg(test)]
    pub(super) fn boss_too_long(b: &Boss, inst: &Instance) -> bool {
        layout(&mut Canvas::new().unwrap(), &boss_content(b, inst, Some(Role::Dps), None)).last().is_some_and(|l| l.page >= MAX_PAGES)
    }

    pub(super) fn boss(b: &Boss, inst: &Instance, role: Option<Role>, level: Option<u8>) -> Vec<Vec<u8>> {
        draw_pages(&boss_content(b, inst, role, level), &b.name)
    }

    /// `foot`：每一頁左下角的字
    fn draw_pages(all: &[Para], foot: &str) -> Vec<Vec<u8>> {
        let Some(mut c) = Canvas::new() else { return Vec::new() };
        let lines = layout(&mut c, all);
        let more = lines.last().is_some_and(|l| l.page >= MAX_PAGES);
        let total = lines.last().map_or(1, |l| l.page + 1).min(MAX_PAGES);
        let mut out = Vec::new();
        for n in 0..total {
            c.fill(0, 0, W as i32, JPEG_H as i32, BG);
            for l in lines.iter().filter(|l| l.page == n) {
                c.font(l.px);
                c.text(l.x, l.y, &l.text, l.color);
                c.mark(l.mark, LEFT, l.y + (line_h(l.px) - 30) / 2);
                if let Some(g) = l.icon {
                    c.icon(LEFT, l.y + (line_h(l.px) - l.px) / 2 + 1, l.px, g, l.color);
                }
            }
            c.fill(LEFT, H - 46, 440, 2, LINE);
            c.font(24);
            // 右半邊是 S31 自己的按鈕（任務清單、切換模式），不要放字
            let s = if more && n + 1 == total { "　太長，後面沒有列出".to_owned() } else if total > 1 { format!("　第 {} / {total} 頁", n + 1) } else { String::new() };
            let foot = cut(&c, foot, 440 - c.width(&s));
            c.text(LEFT, H - 40, &format!("{foot}{s}"), SUB);
            out.extend(c.jpeg());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: u8) -> String {
        let desc = "艾澤拉斯各地的人都看見了幻象，他們稱它為「光輝之歌」。我們相信那是警告，但還不確定它的意思。\n到希利蘇斯來找我，我們必須問問艾澤拉斯的代言者 Magni Bronzebeard 這個幻象代表什麼。".repeat(3);
        let kind = kind.to_string();
        [
            "78713",
            &kind,
            "地心之戰",
            "戰役 艾澤拉斯的幻象　建議 3 人\u{1e}地心之戰序章\u{1e}2\u{1e}7\u{1e}>水晶的警告\u{1d}麥格尼·銅鬚\u{1d}希利蘇斯\u{1d}41.8, 45.0\u{1d}收集碎片、守護營地\u{1e}~多恩島的風暴",
            "希利蘇斯：傷痕",
            "41.8",
            "45.0",
            "120.0",
            "-118.0",
            "323",
            "使用傳送卷軸",
            "0",
            "傳送卷軸",
            "1使用傳送卷軸傳送到希利蘇斯\u{1e}0在希利蘇斯與索爾會面\u{1e}03/8 收集發光的水晶碎片",
            "前往希利蘇斯，和索爾談談在艾澤拉斯各地出現的幻象。",
            &desc,
        ]
        .join("\u{1f}")
    }

    #[test]
    fn parses_fields_and_direction() {
        let q = Quest::parse(&sample(1)).unwrap();
        assert_eq!((q.id, q.kind, q.title.as_str()), (78713, 1, "地心之戰"));
        assert_eq!(q.at, Some((41.8, 45.0)));
        assert_eq!(q.way(), "往東北，約 323 碼");
        assert_eq!(q.tags, "戰役 艾澤拉斯的幻象　建議 3 人");
        let l = q.line.unwrap();
        assert_eq!((l.name.as_str(), l.done, l.total, l.next.len()), ("地心之戰序章", 2, 7, 2));
        assert_eq!(l.next[0], Next { how: '>', name: "水晶的警告".into(), who: "麥格尼·銅鬚".into(), place: "希利蘇斯　座標 41.8, 45.0".into(), need: "收集碎片、守護營地".into() });
        assert_eq!((l.next[1].how, l.next[1].who.as_str()), ('~', ""));
        assert_eq!(q.objectives.len(), 3);
        assert_eq!(q.objectives[0], (true, "使用傳送卷軸傳送到希利蘇斯".to_owned()));
        assert_eq!(q.objectives[2].1, "3/8 收集發光的水晶碎片");
        // 內容被截斷或欄位是空的也不能壞
        let q = Quest::parse("5\u{1f}0\u{1f}短\u{1f}\u{1f}\u{1f}\u{1f}").unwrap();
        assert_eq!((q.at, q.way(), q.line), (None, String::new(), None));
        // 舊版插件只有標籤；任務線被截斷就只留讀得出來的
        assert_eq!(Quest::parse("5\u{1f}0\u{1f}短\u{1f}標籤").unwrap().line, None);
        assert_eq!(Quest::parse("5\u{1f}0\u{1f}短\u{1f}\u{1e}線\u{1e}1").unwrap().line, None);
        assert_eq!(Quest::parse("5\u{1f}0\u{1f}短\u{1f}\u{1e}線\u{1e}1\u{1e}2\u{1e}\u{1e}你壞\u{1e}>").unwrap().line.unwrap().next, []);
        let gone = |s: &str| Quest::parse(s).map(|q| (q.kind, q.ready)).unwrap();
        let after = |s: &str| Quest::parse(s).unwrap().after;
        assert_eq!((after("5\u{1f}2\u{1f}1"), after("5\u{1f}2\u{1f}1\u{1f}"), after("5\u{1f}2\u{1f}1\u{1f}6 71")), (None, Some(vec![]), Some(vec![6, 71])));
        assert_eq!((gone("5\u{1f}2"), gone("5\u{1f}2\u{1f}1")), ((2, false), (2, true)), "放棄、交掉");
        assert_eq!(Quest::parse("0\u{1f}3").unwrap().kind, 3);
        assert!(Quest::parse("x\u{1f}1\u{1f}a").is_none());
    }

    #[test]
    fn assembles_out_of_order_once() {
        let text = sample(1);
        let chunks: Vec<&[u8]> = text.as_bytes().chunks(33).collect();
        let parts: Vec<Vec<u8>> = chunks.iter().enumerate().map(|(i, p)| [&[7, i as u8 + 1, chunks.len() as u8], *p].concat()).collect();
        let mut a = Assembler::default();
        let mut got = Vec::new();
        for p in parts.iter().skip(3).chain(parts.iter()).chain(parts.iter()) {
            got.extend(a.feed(p));
        }
        assert_eq!(got, [text]);
        assert_eq!(a.feed(&[8, 1, 1, b'x']).as_deref(), Some("x"), "新的一批");
        assert!(a.feed(&[8, 2, 1]).is_none());
    }

    #[test]
    fn wraps_without_splitting_words_or_leading_punctuation() {
        let w = |s: &str| s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
        assert_eq!(render::wrap("找到水晶，回去", 8, w), ["找到水", "晶，回去"]);
        assert_eq!(render::wrap("問 Magni 吧", 6, w), ["問", "Magni", "吧"]);
        assert_eq!(render::wrap("避開「火」", 6, w), ["避開", "「火」"]);
        assert_eq!(render::wrap("一\n\n二", 6, w), ["一", "二"]);
    }

    #[test]
    fn history_keeps_latest_of_each_quest() {
        let mut h = Vec::new();
        for (id, t) in [(1, "甲"), (2, "乙"), (1, "甲新")] {
            remember(&mut h, &format!("{id}\u{1f}1\u{1f}{t}"), &[]);
        }
        let names: Vec<String> = h.iter().map(|r| Quest::parse(r).unwrap().title).collect();
        assert_eq!(names, ["甲新", "乙"]);
    }

    #[test]
    fn background_quests_do_not_disturb_history() {
        let q = |id: u32, kind: u8, title: &str, desc: &str| format!("{id}\u{1f}{kind}\u{1f}{title}{}{desc}", "\u{1f}".repeat(13));
        let mut h = Vec::new();
        remember(&mut h, &q(1, 1, "甲", ""), &[]);
        remember(&mut h, &q(1, 0, "甲", "劇情"), &[]);
        remember(&mut h, &q(2, 1, "乙", ""), &[]);
        let raw = remember(&mut h, &q(1, 4, "甲二", ""), &[]);
        let got = Quest::parse(&raw).unwrap();
        assert_eq!((got.title.as_str(), got.desc.as_str(), got.kind), ("甲二", "劇情", 0), "沿用劇情，還是算看過的");
        assert_eq!(h.iter().map(|r| id_of(r).unwrap()).collect::<Vec<_>>(), [2, 1], "順序不變");
        assert_eq!(Quest::parse(&remember(&mut h, &q(3, 4, "丙", ""), &[])).unwrap().kind, 4);
        assert_eq!(id_of(h.last().unwrap()), Some(3));
        // 存滿時留住任務日誌裡的
        let active = parse_list("0\u{1f}5\u{1f}3\u{1f}丙\u{1f}區\u{1f}0\u{1f}0\u{1f}1").unwrap();
        for i in 10..10 + HISTORY_MAX as u32 + 5 {
            remember(&mut h, &q(i, 1, "x", ""), &active);
        }
        assert_eq!(h.len(), HISTORY_MAX);
        assert!(h.iter().any(|r| id_of(r) == Some(3)) && !h.iter().any(|r| id_of(r) == Some(1)));
    }

    fn rows(n: u32) -> Vec<Row> {
        let names = ["地心之戰", "收集發光的水晶碎片並交給在希利蘇斯等你的那位代言者", "A Very Long English Quest Name That Never Ends At All"];
        (0..n)
            .map(|i| Row { id: 100 + i, title: names[i as usize % 3].to_owned(), zone: "多恩島與回響之城附近".to_owned(), ready: i % 4 == 1, done: i % 3, total: i % 5 })
            .collect()
    }

    #[test]
    fn parses_the_list_and_finds_the_tapped_row() {
        let r = parse_list("0\u{1f}5\u{1f}2\u{1f}乙\u{1f}多恩島\u{1f}1\u{1f}2\u{1f}3\u{1f}7\u{1f}被截").unwrap();
        assert_eq!(r, [Row { id: 2, title: "乙".into(), zone: "多恩島".into(), ready: true, done: 2, total: 3 }]);
        assert_eq!(parse_list("0\u{1f}5"), Some(vec![]));
        assert_eq!(parse_list("0\u{1f}3"), None);
        assert_eq!((render::row_at(0, 50), render::row_at(0, 92), render::row_at(1, 511), render::row_at(0, 512)), (None, Some(0), Some(11), None));
        let no = std::path::Path::new("沒有這個資料夾");
        // 點到還沒收到內容的任務，也有東西看
        let q = picked(&[], &rows(2), 101, no).unwrap();
        assert!(q.ready && q.summary.contains("還沒"));
        let q = picked(&[sample(1)], &[], 78713, no).unwrap();
        assert_eq!(q.way(), "", "存著的方向已經過時");
        assert!(picked(&[], &[], 5, no).is_none());
        // 沒接的任務從本機攻略找
        let dir = std::env::temp_dir().join(format!("quest-found-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("en")).unwrap();
        std::fs::write(dir.join("en/0.json"), r#"{"5":{"en":"Wolves","zh":"野狼","zone":"北郡","s":[{"k":"A","who":"馬克","at":"1.0, 2.0"}]}}"#).unwrap();
        let q = picked(&[], &rows(2), 5, &dir).unwrap();
        assert_eq!((q.id, q.kind, q.title.as_str(), q.map.as_str()), (5, FOUND, "野狼", "北郡"));
        assert_eq!(render::pages(&q, quest_data::load(&dir, 5).as_ref(), &[]).len(), 1);
        assert_eq!(render::pages(&q, None, &[]).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn phone_gets_the_list_and_why_it_cannot_show() {
        let v = |set: &Settings, on| serde_json::from_str::<serde_json::Value>(&phone_list(set, &rows(2), on)).unwrap();
        let ok = Settings { host: "192.0.2.31".into(), code: "123456".into(), pos: Some((0, 0, 30)), quests: true, next: true, boss: false };
        let j = v(&ok, On::Quest(101));
        assert_eq!((j["cmd"].as_str(), j["why"].as_str(), j["now"].as_u64()), (Some("quests"), Some(""), Some(101)));
        assert_eq!(j["l"][1], serde_json::json!([101, rows(2)[1].title, rows(2)[1].zone, true, 1, 1, -1]));
        assert_eq!(v(&ok, On::List)["now"], 0);
        assert!(v(&Settings { host: String::new(), ..ok.clone() }, On::List)["why"].as_str().unwrap().contains("找 S31"));
        assert!(v(&Settings::default(), On::List)["why"].as_str().unwrap().contains("配對碼"));
        // 一包 UDP 要裝得下最多的任務
        assert!(phone_list(&ok, &rows(35), On::List).len() < 9000);
        let (tx, rx) = mpsc::channel();
        let r = QuestRemote(tx);
        for (c, a) in [("quests", ""), ("quest", "12"), ("quest", "x"), ("other", "1"), ("qfind", "12"), ("qread", "7"), ("qread", "")] {
            r.submit(c, a);
        }
        assert!(matches!(rx.try_recv(), Ok(Ask::List)) && matches!(rx.try_recv(), Ok(Ask::Phone(12))));
        assert!(matches!(rx.try_recv(), Ok(Ask::Find(q)) if q == "12") && matches!(rx.try_recv(), Ok(Ask::Read(7))) && rx.try_recv().is_err());
        assert!(serde_json::from_str::<serde_json::Value>(&phone_found(&[], &[], "狼")).unwrap()["why"].as_str().unwrap().contains("沒有攻略資料"));
    }

    #[test]
    fn tells_what_to_do_after_a_quest() {
        let dir = std::env::temp_dir().join(format!("quest-after-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("en")).unwrap();
        std::fs::write(
            dir.join("en/0.json"),
            r#"{"5":{"zh":"野狼"},"6":{"zh":"水晶的警告","zone":"北郡","s":[{"k":"A","who":"馬克","at":"1.0, 2.0"}]},"7":{"zh":"部落的路"},"101":{"zh":"身上的"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("after.json"), r#"{"5":[[6,""],[7,"部落"],[101,""],[999,""]]}"#).unwrap();
        let brief = |l: Vec<Up>| l.into_iter().map(|u| (u.id, u.note, u.from)).collect::<Vec<_>>();
        let t = |id: u32, note: &str, from: &str| (id, note.to_owned(), from.to_owned());
        let q = Quest { id: 5, title: "野狼".into(), ..Default::default() };
        assert_eq!(
            brief(upcoming(&q, &rows(2), &dir)),
            [t(6, "下一個", "接任務：馬克　北郡　座標 1.0, 2.0"), t(7, "只有部落能接", ""), t(101, "已經接了", "")],
            "查不到名稱的不列"
        );
        let seen = Quest { after: Some(vec![7]), ..q.clone() };
        assert_eq!(brief(upcoming(&seen, &[], &dir)), [t(7, "下一個", "")], "遊戲查過的只列還沒做的");
        assert_eq!(upcoming(&Quest { after: Some(vec![]), ..q.clone() }, &[], &dir), []);
        // 遊戲給了任務線就照遊戲的；名稱對得上本機資料才點得進去
        let line = Quest { line: Quest::parse(&sample(1)).unwrap().line, ..q };
        assert_eq!(brief(upcoming(&line, &[], &dir)), [t(6, "還有前置任務", "要先完成：收集碎片、守護營地"), t(0, "另一條任務線", "")]);
        // 沒有下一個：拿身上的補，可以交的先
        let last = Quest { id: 100, ..Default::default() };
        let l = after_done(&last, "", &rows(6), &dir);
        assert_eq!(l.iter().map(|u| (u.id, u.next)).collect::<Vec<_>>(), [(101, false), (105, false), (102, false)]);
        assert_eq!(render::after_rows(&l), [101, 101, 105, 105, 102, 102]);
        for l in [l, upcoming(&line, &[], &dir)] {
            let p = render::after("野狼", &l);
            dump(&format!("after{}", l.len()), &p);
            assert!(p.len() == 1 && p[0].starts_with(&[0xFF, 0xD8]) && p[0].len() < 250_000);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn phone_gets_the_whole_guide_in_pieces() {
        let no = std::path::Path::new("沒有這個資料夾");
        let v = |s: &String| serde_json::from_str::<serde_json::Value>(s).unwrap();
        let q = Quest::parse(&sample(1)).unwrap();
        let p = phone_guide(78713, Some(q.clone()), &[], no);
        let j = v(&p[0]);
        assert_eq!((p.len(), j["t"].as_str(), j["b"][1][1].as_str()), (1, Some("地心之戰"), Some("要做什麼")));
        assert_eq!(j["b"][1][0], "h");
        assert_eq!((j["b"][2][0].as_str(), j["b"][3][0].as_str()), (Some("x"), Some("o")));
        assert_eq!(j["x"], serde_json::json!([]), "點了沒東西看的不列");
        // 很長的分幾包，接起來一字不漏
        let long = Quest { objectives: (0..300).map(|i| (false, format!("第 {i} 個很長很長很長很長很長很長的目標"))).collect(), ..q };
        let p = phone_guide(78713, Some(long.clone()), &[], no);
        assert!(p.len() > 2 && p.iter().all(|s| s.len() < 9000));
        let n: usize = p.iter().map(|s| v(s)["b"].as_array().unwrap().len()).sum();
        assert_eq!(n, render::blocks(&long, None).len());
        assert!(p.iter().enumerate().all(|(i, s)| v(s)["i"] == i + 1 && v(s)["n"] == p.len()));
        assert!(v(&phone_guide(5, None, &[], no)[0])["why"].as_str().unwrap().contains("找不到"));
    }

    #[test]
    fn list_pages_fit_the_board() {
        for (n, pages) in [(0, 1), (6, 1), (7, 2), (35, 6), (60, 6)] {
            let p = render::list(&rows(n));
            dump(&format!("list{n}"), &p);
            assert_eq!(p.len(), pages, "{n} 個任務");
            assert!(p.iter().map(|j| j.len() + 4).sum::<usize>() < 1024 * 1024);
        }
    }

    #[test]
    fn counts_each_tap_once() {
        let v = |n: i64, page: i64, age: i64| serde_json::json!({ "action": "guide", "n": n, "page": page, "y": 200, "age": age });
        let mut seen = None;
        assert_eq!(tapped(&v(4, 0, 100), &mut seen), None, "剛連上，之前點的不算");
        assert_eq!(tapped(&v(5, 1, 100), &mut seen), Some(Tap::Row { page: 1, y: 200 }));
        assert_eq!(tapped(&v(5, 1, 400), &mut seen), None);
        assert_eq!(tapped(&v(6, -1, 100), &mut seen), Some(Tap::List));
        assert_eq!(tapped(&v(7, -1, 9000), &mut seen), None, "太久以前");
        assert_eq!(tapped(&v(0, 0, 10), &mut seen), None, "板子重開機");
        assert_eq!(tapped(&v(1, -1, 10), &mut seen), Some(Tap::List));
    }

    /// 真的手機 App（或模擬器）＋S31：PHONE=ip,配對碼 S31_IP、S31_CODE、QUEST_SECS
    #[test]
    #[ignore = "需要手機與 S31"]
    fn quest_phone_live() {
        let env = |k: &str| std::env::var(k).unwrap();
        let (ip, pair) = env("PHONE").split_once(',').map(|(a, b)| (a.to_owned(), b.to_owned())).unwrap();
        let guide = QuestGuide::start();
        {
            let mut s = guide.shared.lock().unwrap();
            let list = rows(14).iter().map(|r| [r.id.to_string(), r.title.clone(), r.zone.clone(), (r.ready as u8).to_string(), r.done.to_string(), r.total.to_string()].join("\u{1f}")).collect::<Vec<_>>().join("\u{1f}");
            s.list = Some(format!("0\u{1f}5\u{1f}{list}"));
            s.history = vec![sample(4).replacen("78713", "102", 1), sample(4)];
        }
        let mut hub = crate::phone_panel::PhoneHub::new();
        guide.set_phones(hub.send_handle());
        hub.set_quests(guide.remote());
        hub.configure(true, &[crate::phone_panel::PhoneTarget { host: ip, pair, ..Default::default() }]).unwrap();
        let (t, secs) = (Instant::now(), env("QUEST_SECS").parse().unwrap());
        let mut last = None;
        while t.elapsed() < Duration::from_secs(secs) {
            // 前幾秒當作還沒設定好
            if t.elapsed() > Duration::from_secs(12) {
                guide.set(Settings { host: env("S31_IP"), code: env("S31_CODE"), pos: Some((0, 0, 0)), quests: true, next: true, boss: false });
            }
            thread::sleep(Duration::from_millis(50));
            if guide.status() != last {
                last = guide.status();
                println!("{:.1}s {last:?}", t.elapsed().as_secs_f32());
            }
        }
    }

    /// 代替畫面上的色塊
    pub(super) static FAKE_STRIP: Mutex<std::collections::VecDeque<Vec<u8>>> = Mutex::new(std::collections::VecDeque::new());

    fn play(txn: u8, text: &str) {
        let n = text.len().div_ceil(33) as u8;
        FAKE_STRIP.lock().unwrap().extend(text.as_bytes().chunks(33).enumerate().map(|(i, p)| [&[txn, i as u8 + 1, n], p].concat()));
    }

    /// 這台電腦上的假 S31，跑一整趟死亡礦坑：進去 → 開打 → 滅團 → 打贏 → 收掉 → 點清單 → 離開
    #[test]
    #[ignore = "需要本機的副本資料；會用 127.0.0.9 的 80 與 8888 埠"]
    fn a_whole_dungeon_run() {
        const IP: &str = "127.0.0.9";
        let posts: Arc<Mutex<Vec<(String, usize)>>> = Arc::default();
        let tap: Arc<Mutex<(i64, i64, i64)>> = Arc::default();
        let (http, udp) = (std::net::TcpListener::bind((IP, 80)).unwrap(), UdpSocket::bind((IP, 8888)).unwrap());
        let p = Arc::clone(&posts);
        thread::spawn(move || {
            for mut s in http.incoming().flatten() {
                let (mut got, mut buf) = (Vec::new(), [0u8; 65536]);
                let (path, body) = loop {
                    let n = s.read(&mut buf).unwrap();
                    got.extend(&buf[..n]);
                    let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&got[..at]).into_owned();
                    let len: usize = head.split("Content-Length: ").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
                    if got.len() >= at + 4 + len {
                        break (head.split(' ').nth(1).unwrap().to_owned(), len);
                    }
                };
                p.lock().unwrap().push((path, body));
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            }
        });
        let t = Arc::clone(&tap);
        thread::spawn(move || {
            let mut buf = [0u8; 256];
            while let Ok((_, from)) = udp.recv_from(&mut buf) {
                let (n, page, y) = *t.lock().unwrap();
                let _ = udp.send_to(serde_json::json!({ "action": "guide", "n": n, "page": page, "y": y, "age": 10 }).to_string().as_bytes(), from);
            }
        });
        let set = Settings { host: IP.into(), code: "123456".into(), pos: Some((0, 0, 0)), quests: true, next: true, boss: true };
        let list = "0\u{1f}5\u{1f}101\u{1f}測試任務\u{1f}暴風城\u{1f}0\u{1f}0\u{1f}1".to_owned();
        let shared = Arc::new(Mutex::new(Shared { set, list: Some(list), ..Default::default() }));
        let (tx, rx) = mpsc::channel();
        let s = Arc::clone(&shared);
        thread::spawn(move || watch(&s, &rx, &Reminders::default(), &SkillBook::default(), &Goods::default()));
        // 每一步：做一件事，等 S31 收到，看網址、有沒有內容，和主控台說了什麼
        let step = |what: &str, path: &str, some: bool, said: &str, wait: u64| {
            let t = Instant::now();
            while posts.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(wait) {
                thread::sleep(Duration::from_millis(20));
            }
            thread::sleep(Duration::from_millis(300));
            let got = std::mem::take(&mut *posts.lock().unwrap());
            assert_eq!(got.len(), 1, "{what} {got:?}");
            assert_eq!((got[0].0.as_str(), got[0].1 > 0), (path, some), "{what}");
            let status = shared.lock().unwrap().status.clone();
            assert!(said.is_empty() || matches!(&status, Some(Ok(m)) if m.contains(said)), "{what} {status:?}");
            println!("{what}：{} 位元組，{:.1} 秒", got[0].1, t.elapsed().as_secs_f32());
        };
        let quiet = |what: &str| {
            thread::sleep(Duration::from_millis(1200));
            assert!(posts.lock().unwrap().is_empty(), "{what}");
        };
        let ev = |n: u8, s: &str| play(n, &format!("0\u{1f}7\u{1f}{}", s.replace(',', "\u{1f}")));
        let touch = |n, page, y| *tap.lock().unwrap() = (n, page, y);
        let (all, show) = ("/guide/live?list=1&show=1", "/guide/live?list=0&show=1");
        quiet("還沒進副本");
        ev(1, "in,36,1,,DAMAGER");
        step("進副本", all, true, "死亡礦坑", 20);
        ev(2, "here,36,1,,DAMAGER");
        quiet("定時重送");
        ev(3, "pull,36,1,2976,DAMAGER");
        step("開打", show, true, "格魯巴托克", 20);
        ev(4, "wipe,36,1,2976,DAMAGER");
        quiet("滅團留在同一頁");
        ev(5, "win,36,1,2976,DAMAGER");
        step("打贏", "/guide/live?list=1", true, "", 20);
        step("自己收掉", "/guide/live?list=0", false, "", 25);
        touch(1, -1, 0);
        step("按任務攻略", all, true, "死亡礦坑", 20);
        touch(2, 0, 92 + 70 + 10);
        step("點第二隻", show, true, "赫利克斯", 20);
        touch(3, -1, 0);
        step("回首領清單", all, true, "死亡礦坑", 20);
        touch(4, 2, 92 + 70 + 10); // 13 隻加「回任務清單」：第 3 頁第 2 列
        step("回任務清單", all, true, "任務清單", 20);
        touch(5, 0, 100);
        step("從任務清單回來", all, true, "死亡礦坑", 20);
        tx.send(Ask::Bosses(187)).unwrap();
        step("看別的副本", all, true, "巨龍之魂", 20);
        touch(6, 0, 100);
        step("看別的首領", show, true, "魔寇", 20);
        ev(6, "win,36,1,2977,DAMAGER");
        quiet("正在看別的，不換掉");
        ev(7, "out,,,,DAMAGER");
        step("離開", "/guide/live?list=0", false, "", 20);
        shared.lock().unwrap().set.boss = false;
        thread::sleep(Duration::from_millis(300));
        ev(8, "in,36,1,,DAMAGER");
        quiet("關掉就不顯示");
    }

    /// 點任務 → 交掉 → S31 顯示接下來 → 在 S31 上點：S31_IP、S31_CODE、QUEST_SECS；用本機真的攻略資料
    #[test]
    #[ignore = "需要 S31 與本機的攻略資料"]
    fn quest_after_live() {
        let env = |k: &str| std::env::var(k).unwrap();
        let shared = Arc::new(Mutex::new(Shared { set: Settings { host: env("S31_IP"), code: env("S31_CODE"), pos: Some((0, 0, 30)), quests: true, next: true, boss: false }, ..Default::default() }));
        let (_tx, rx) = mpsc::channel();
        let s = Arc::clone(&shared);
        thread::spawn(move || watch(&s, &rx, &Reminders::default(), &SkillBook::default(), &Goods::default()));
        play(1, "0\u{1f}5\u{1f}53870\u{1f}葛羅瑪許堡的貴客\u{1f}奧格瑪\u{1f}1\u{1f}1\u{1f}1\u{1f}81673\u{1f}向你致敬\u{1f}聖落之地\u{1f}0\u{1f}0\u{1f}2");
        play(2, "53870\u{1f}1\u{1f}葛羅瑪許堡的貴客\u{1f}\u{1f}奧格瑪");
        let (t, mut last, mut turned) = (Instant::now(), None, false);
        while t.elapsed() < Duration::from_secs(env("QUEST_SECS").parse().unwrap()) {
            thread::sleep(Duration::from_millis(50));
            if !turned && t.elapsed() > Duration::from_secs(5) {
                turned = true;
                play(3, "53870\u{1f}2\u{1f}1");
                play(4, "0\u{1f}5\u{1f}81673\u{1f}向你致敬\u{1f}聖落之地\u{1f}0\u{1f}0\u{1f}2");
            }
            let now = shared.lock().unwrap().status.clone();
            if now != last {
                println!("{:.1}s {now:?}", t.elapsed().as_secs_f32());
                last = now;
            }
        }
    }

    /// 真的跑背景執行緒：QUEST_POS=x,y、S31_IP、S31_CODE；在 S31 上點，秒數用 QUEST_SECS
    #[test]
    #[ignore = "需要 S31 開著"]
    fn quest_pick_live() {
        let env = |k: &str| std::env::var(k).unwrap();
        let pos: Vec<i32> = env("QUEST_POS").split(',').map(|v| v.parse().unwrap()).collect();
        let list = "0\u{1f}5\u{1f}".to_owned()
            + &rows(14).iter().map(|r| [r.id.to_string(), r.title.clone(), r.zone.clone(), (r.ready as u8).to_string(), r.done.to_string(), r.total.to_string()].join("\u{1f}")).collect::<Vec<_>>().join("\u{1f}");
        let shared = Arc::new(Mutex::new(Shared {
            set: Settings { host: env("S31_IP"), code: env("S31_CODE"), pos: Some((pos[0], pos[1], 30)), quests: true, next: true, boss: false },
            history: vec![sample(4).replacen("78713", "102", 1)],
            list: Some(list),
            ..Default::default()
        }));
        let (_tx, rx) = mpsc::channel();
        let s = Arc::clone(&shared);
        thread::spawn(move || watch(&s, &rx, &Reminders::default(), &SkillBook::default(), &Goods::default()));
        let t = Instant::now();
        let mut last = None;
        while t.elapsed() < Duration::from_secs(env("QUEST_SECS").parse().unwrap()) {
            thread::sleep(Duration::from_millis(50));
            let now = shared.lock().unwrap().status.clone();
            if now != last {
                println!("{:.1}s {now:?}", t.elapsed().as_secs_f32());
                last = now;
            }
        }
    }

    /// 任務說明長短不同時，「攻略步驟」都不能單獨留在頁尾
    #[test]
    fn headings_stay_with_their_text() {
        let step = |i: usize| quest_data::Step { text: format!("第 {i} 步要做的事"), place: "暴風城　座標 71.0, 72.4".into(), more: vec![] };
        for old in [false, true] {
            let g = quest_data::Guide { start: None, steps: (0..4).map(step).collect(), tips: vec!["注意".into()], english: false, old, source: "WoW-Pro".into() };
            for n in 0..14 {
                let mut q = Quest::parse(&sample(1)).unwrap();
                q.objectives = vec![(false, "收集東西".to_owned()); n];
                assert!(!render::ends_with_heading(&q, Some(&g)), "{n} 個目標");
            }
        }
    }

    /// 要看圖時設 S31_DUMP=資料夾
    fn dump(name: &str, pages: &[Vec<u8>]) {
        if let Some(d) = std::env::var_os("S31_DUMP") {
            for (i, j) in pages.iter().enumerate() {
                std::fs::write(std::path::Path::new(&d).join(format!("guide_{name}_{i}.jpg")), j).unwrap();
            }
        }
    }

    #[test]
    fn renders_pages_that_fit_the_board() {
        let p = render::pages(&Quest::parse(&sample(1)).unwrap(), None, &[]);
        dump("quest", &p);
        assert!((2..=MAX_PAGES).contains(&p.len()), "{} 頁", p.len());
        assert!(p.iter().all(|j| j.starts_with(&[0xFF, 0xD8]) && j.len() < 250_000));
        // 攻略再長也不能超過板子收得下的頁數
        let step = quest_data::Step { text: "Meet Thrall in Silithus.".into(), place: "希利蘇斯　座標 41.7, 45.0".into(), more: vec!["注意：路上有很多怪。".into()] };
        let g = quest_data::Guide { start: None, steps: vec![step], tips: vec!["很長的注意事項。".repeat(40); 30], english: true, old: true, source: "WoW-Pro".into() };
        let long = render::pages(&Quest::parse(&sample(1)).unwrap(), Some(&g), &[]);
        dump("long", &long);
        assert_eq!(long.len(), MAX_PAGES);
        assert!(long.iter().map(|j| j.len() + 4).sum::<usize>() < 1024 * 1024);
    }

    fn boss_sample(n: usize) -> boss_data::Boss {
        let say = |t: &str| vec![format!("{t}：看到地上的紅圈就走開，不要站在首領前面。"); 2];
        let skill = |i: usize| (format!("技能{i}"), vec!["致命".to_owned()], "對附近的玩家造成傷害，看到就離開。".repeat(3));
        boss_data::Boss { id: 10, name: "甲王".into(), tip: "先殺小怪再打王".into(), overview: "兩個階段。\n第二階段要散開。".into(), tank: say("坦"), heal: say("補"), dps: say("打"), all: say("全"), skills: (0..n).map(skill).collect(), auto: true, from: vec!["測試".into()] }
    }

    #[test]
    fn boss_pages_fit_and_put_my_role_first() {
        let index = boss_data::tests::sample();
        let inst = index.get(1).unwrap();
        dump("boss", &render::boss(&boss_sample(2), inst, Some(boss_data::Role::Dps), None));
        dump("bosses", &render::boss_list(&index.place(1).unwrap(), &[10].into(), true));
        assert!((1..=4).contains(&render::boss(&boss_sample(2), inst, None, None).len()));
        assert_eq!(render::boss(&boss_sample(60), inst, None, None).len(), MAX_PAGES);
        assert_eq!(render::boss(&boss_data::Boss::default(), inst, None, None).len(), 1);
        let heads = |role| render::boss_text(&boss_sample(1), inst, role).into_iter().filter(|t| t.contains("要注意") || t.contains("怎麼打")).collect::<Vec<_>>();
        assert_eq!(heads(Some(boss_data::Role::Heal)), ["你是治療，要注意", "大家都要注意", "怎麼打", "坦克要注意", "輸出要注意"]);
        assert_eq!(heads(None), ["大家都要注意", "怎麼打"]);
    }

    #[test]
    fn boss_and_quest_lists_link_to_each_other() {
        let place = boss_data::tests::sample().place(1).unwrap();
        let mut run = Run::default();
        run.killed.insert(10);
        let (p, ids) = boss_list(&place, &run, true);
        assert_eq!((p.len(), ids), (1, vec![10, 11, 12, 13, TO_QUESTS]));
        assert_eq!(boss_list(&place, &run, false).1, [10, 11, 12, 13]);
        assert_eq!(quest_list(&rows(2), Some(&place)).1, [TO_BOSSES, 100, 101]);
        assert_eq!(quest_list(&rows(2), None).1, [100, 101]);
        let many = Place { name: "很長很長很長很長很長很長很長的副本名稱".into(), bosses: (0..40).map(|i| (i, "首領".to_owned())).collect() };
        assert_eq!(boss_list(&many, &run, true).0.len(), MAX_PAGES);
    }

    /// 用電腦上真的資料每一隻都排一次；BOSS_OUT 設了就把 BOSS_IDS 那幾隻存成圖
    #[test]
    #[ignore = "需要本機的副本資料"]
    fn every_real_boss_fits() {
        let index = boss_data::index();
        let pick: Vec<u32> = std::env::var("BOSS_IDS").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
        let (mut n, mut most, mut long, mut count) = (0, 0, Vec::new(), [0; MAX_PAGES + 1]);
        for id in index.tiers.iter().flat_map(|t| &t.1).collect::<std::collections::BTreeSet<_>>() {
            let place = index.place(*id).unwrap();
            assert!(place.bosses.len() < 36, "{}", place.name);
            for (b, name) in &place.bosses {
                let (boss, inst) = boss_data::load(*b).unwrap_or_else(|| panic!("{name} 讀不到"));
                let p = render::boss(&boss, inst, Some(boss_data::Role::Dps), None);
                let size: usize = p.iter().map(|j| j.len() + 4).sum();
                assert!(!p.is_empty() && size < 1024 * 1024 && p.iter().all(|j| j.len() < 250_000), "{name} {size}");
                (n, most) = (n + 1, most.max(size));
                count[p.len()] += 1;
                if render::boss_too_long(&boss, inst) {
                    long.push(name.clone());
                }
                if let (Ok(d), true) = (std::env::var("BOSS_OUT"), pick.contains(b)) {
                    for (i, j) in p.iter().enumerate() {
                        std::fs::write(format!("{d}/boss_{b}_{}.jpg", i + 1), j).unwrap();
                    }
                    let mut run = Run::default();
                    run.killed.insert(*b);
                    std::fs::write(format!("{d}/list_{id}.jpg"), &boss_list(&place, &run, true).0[0]).unwrap();
                }
            }
        }
        println!("{n} 隻，最大 {most} 位元組，各有幾頁 {count:?}，太長的 {}：{long:?}", long.len());
    }

    /// S31_IP=... S31_CODE=... cargo test quest_live -- --ignored
    #[test]
    #[ignore = "需要 S31 開著"]
    fn quest_live() {
        let (ip, code) = (std::env::var("S31_IP").unwrap(), std::env::var("S31_CODE").unwrap());
        let p = draw(&Quest::parse(&sample(1)).unwrap(), &[]);
        assert_eq!(post_live(&ip, "000000", &p, SHOW).unwrap_err(), BAD_CODE);
        let t = Instant::now();
        post_live(&ip, &code, &p, SHOW).unwrap();
        println!("{} 頁 {:?} 位元組，{:?}", p.len(), p.iter().map(Vec::len).collect::<Vec<_>>(), t.elapsed());
    }

    /// 模擬插件畫出的色塊，走完整流程：S31_IP、S31_CODE、QUEST_POS=x,y
    #[test]
    #[ignore = "需要 S31 與畫面上的色塊"]
    fn quest_strip_live() {
        let pos: Vec<i32> = std::env::var("QUEST_POS").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let (mut a, t) = (Assembler::default(), Instant::now());
        let raw = loop {
            assert!(t.elapsed() < Duration::from_secs(40), "收不齊 {}/{}", a.parts.iter().flatten().count(), a.parts.len());
            thread::sleep(POLL_BUSY);
            if let Some(r) = read_strip(pos[0], pos[1], 30).and_then(|p| a.feed(&p)) {
                break r;
            }
        };
        println!("收齊 {} 段", a.parts.len());
        let q = Quest::parse(&raw).unwrap();
        println!("{q:?}");
        post_live(&std::env::var("S31_IP").unwrap(), &std::env::var("S31_CODE").unwrap(), &draw(&q, &[]), SHOW).unwrap();
    }
}
