//! 任務攻略：在遊戲裡點任務，S31 就顯示那個任務要做什麼、去哪裡。
//!
//! 插件（`ESP32AssistBlocks_Quest.lua`）把內容切段寫成身分色塊下方第 5 排（y + 40）的色塊；
//! 這裡收齊後排成 1024×600 的頁面，用 HTTP 送到 S31 的 `/guide/live`（格式見韌體 main/guide.h）。
//! 看過的任務存在 `python/quest_history.json`，主控台可以再叫出來看。

use crate::safety_guards::{decode_frame_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quest {
    pub id: u32,
    /// 1 使用者點的、0 進度更新、2 已交任務、3 切換 S31 模式（不是任務）
    pub kind: u8,
    pub title: String,
    tags: String,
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
}

impl Quest {
    pub fn parse(s: &str) -> Option<Self> {
        let f: Vec<&str> = s.split('\u{1f}').collect();
        let id = f.first()?.parse().ok()?;
        let kind = f.get(1)?.parse().ok()?;
        if kind == 2 || kind == 3 {
            return Some(Self { id, kind, ..Default::default() });
        }
        let get = |i: usize| f.get(i).copied().unwrap_or("").to_owned();
        let pair = |i: usize| Some((f.get(i)?.parse().ok()?, f.get(i + 1)?.parse().ok()?));
        let q = Self {
            id,
            kind,
            title: get(2),
            tags: get(3),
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
    let row = crate::vision::capture_row_rgb(x, y + Y_OFFSET, IDENTITY_CELLS as i32 * IDENTITY_CELL_W).ok()?;
    let w = IDENTITY_CELL_W as usize;
    let cells: Vec<_> = (0..IDENTITY_CELLS).map(|i| row.get(i * w + w / 2).and_then(|px| quantize_rgb(*px, tolerance))).collect();
    decode_frame_cells(&cells, MAGIC)
}

// ---------- 送到 S31 ----------

/// 錯誤訊息可以直接給人看
fn post_live(host: &str, code: &str, pages: &[Vec<u8>], show: bool) -> Result<(), String> {
    let r = send_pages(host, code, pages, show);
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

fn send_pages(host: &str, code: &str, pages: &[Vec<u8>], show: bool) -> Result<(), String> {
    if host.is_empty() {
        return Err("還沒找到 S31，請先在上面選 S31 七吋板".to_owned());
    }
    let addr: SocketAddr = (host, 80).to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or("S31 的位址不對")?;
    let body: Vec<u8> = pages.iter().flat_map(|p| (p.len() as u32).to_le_bytes().into_iter().chain(p.iter().copied())).collect();
    let io = |e: std::io::Error| format!("連不到 S31（{host}）：{e}");
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(io)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(8)));
    let head = format!(
        "POST /guide/live{} HTTP/1.1\r\nHost: {host}\r\nX-Code: {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        if show { "?show=1" } else { "" },
        body.len()
    );
    // 寫到一半失敗，也先看板子有沒有說原因
    let wrote = s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body));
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

// ---------- 看過的任務 ----------

fn history_path() -> Option<PathBuf> {
    crate::config::rust_ui_prefs_path().map(|p| p.with_file_name("quest_history.json"))
}

/// 新的放最前面，同一個任務只留最新的
fn remember(list: &mut Vec<String>, raw: String, id: u32) {
    list.retain(|r| Quest::parse(r).is_some_and(|q| q.id != id));
    list.insert(0, raw);
    list.truncate(HISTORY_MAX);
}

// ---------- 背景執行緒 ----------

#[derive(Default, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub code: String,
    /// 色塊位置與容差；None＝停用
    pub pos: Option<(i32, i32, u16)>,
}

#[derive(Default)]
struct Shared {
    set: Settings,
    history: Vec<String>,
    status: Option<Result<String, String>>,
}

/// 主控台視窗最小化時畫面迴圈會停，所以用背景執行緒讀色塊
pub struct QuestGuide {
    shared: Arc<Mutex<Shared>>,
    again: Sender<u32>,
}

impl QuestGuide {
    pub fn start() -> Self {
        let history = history_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let shared = Arc::new(Mutex::new(Shared { history, ..Default::default() }));
        let (again, rx) = mpsc::channel();
        let s = Arc::clone(&shared);
        let _ = thread::Builder::new().name("quest-guide".to_owned()).spawn(move || watch(&s, &rx));
        Self { shared, again }
    }

    pub fn set(&self, set: Settings) {
        if let Ok(mut s) = self.shared.lock() {
            s.set = set;
        }
    }

    /// 把看過的任務再送到 S31
    pub fn show_again(&self, id: u32) {
        let _ = self.again.send(id);
    }

    /// 最近看過的任務（編號, 名稱）
    pub fn recent(&self, n: usize) -> Vec<(u32, String)> {
        self.shared.lock().map(|s| s.history.iter().filter_map(|r| Quest::parse(r)).take(n).map(|q| (q.id, q.title)).collect()).unwrap_or_default()
    }

    pub fn status(&self) -> Option<Result<String, String>> {
        self.shared.lock().ok().and_then(|s| s.status.clone())
    }
}

fn watch(shared: &Mutex<Shared>, again: &Receiver<u32>) {
    let mut asm = Assembler::default();
    let mut busy: Option<Instant> = None;
    loop {
        thread::sleep(if busy.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) { POLL_BUSY } else { POLL_IDLE });
        let Ok(set) = shared.lock().map(|s| s.set.clone()) else { return };
        let mut raw = match again.try_recv() {
            Ok(id) => shared.lock().ok().and_then(|s| s.history.iter().find(|r| Quest::parse(r).is_some_and(|q| q.id == id)).cloned()),
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => None,
        };
        let from_list = raw.is_some();
        if let (None, Some((x, y, tol))) = (&raw, set.pos) {
            if let Some(p) = read_strip(x, y, tol) {
                busy = Some(Instant::now());
                raw = asm.feed(&p);
            }
        }
        let Some((raw, q)) = raw.and_then(|r| Quest::parse(&r).map(|q| (r, q))) else { continue };
        if q.kind == 3 {
            let done = crate::board::toggle_mode(&set.host);
            let Ok(mut s) = shared.lock() else { return };
            s.status = Some(done.map(|game| format!("S31 已切到{}模式", if game { "遊戲" } else { "副屏" })).map_err(|e| format!("切換模式失敗：{e}")));
            continue;
        }
        let pages = if q.kind == 2 { Vec::new() } else { render::pages(&q) };
        let sent = post_live(&set.host, &set.code, &pages, from_list || q.kind == 1);
        let Ok(mut s) = shared.lock() else { return };
        s.status = Some(match sent {
            Ok(()) if q.kind == 2 => Ok("任務已交，S31 收掉那一頁".to_owned()),
            Ok(()) => Ok(format!("已顯示：{}", q.title)),
            Err(e) => Err(e),
        });
        if q.kind != 2 {
            remember(&mut s.history, raw, q.id);
            if let (Some(p), Ok(j)) = (history_path(), serde_json::to_vec(&s.history)) {
                let _ = std::fs::write(p, j);
            }
        }
    }
}

// ---------- 排版 ----------

mod render {
    use super::{Quest, MAX_PAGES};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush, GetCurrentObject, GetTextExtentPoint32W, SelectObject,
        SetBkMode, SetTextColor, TextOutW, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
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
    const SUB: u32 = 0x0096_A0AE;
    const BLUE: u32 = 0x004F_B3FF;
    const GREEN: u32 = 0x0058_D68D;
    const YELLOW: u32 = 0x00FF_C848;
    const BG: u32 = 0x000B_0D10;
    const LINE: u32 = 0x0028_2E38;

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
    }

    fn para(text: impl Into<String>, px: i32, color: u32, gap: i32) -> Para {
        Para { text: text.into(), px, color, gap, mark: Mark::None, head: false }
    }

    fn head(text: &str) -> Para {
        Para { head: true, ..para(text, 26, BLUE, 18) }
    }

    fn content(q: &Quest) -> Vec<Para> {
        let mut v = vec![para(&q.title, 46, TEXT, 0)];
        if !q.tags.is_empty() {
            v.push(para(&q.tags, 26, SUB, 4));
        }
        if q.ready {
            v.push(para("目標都完成了，回去交任務", 38, GREEN, 18));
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
        let mut place = q.map.clone();
        if let Some((x, y)) = q.at.filter(|_| !place.is_empty()) {
            place += &format!("　座標 {x:.1}, {y:.1}");
        }
        let way = q.way();
        if !place.is_empty() || !way.is_empty() || !q.hint.is_empty() {
            v.push(head("去哪裡"));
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

    struct Canvas {
        dc: HDC,
        dib: HBITMAP,
        old: HGDIOBJ,
        old_font: HGDIOBJ,
        bits: *mut u32,
        fonts: Vec<(i32, HFONT)>,
    }

    impl Canvas {
        fn new() -> Option<Self> {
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
                Some(Self { dc, dib, old, old_font, bits: bits.cast(), fonts: Vec::new() })
            }
        }

        /// 之後的量寬與寫字都用這個字級
        fn font(&mut self, px: i32) {
            let f = match self.fonts.iter().find(|f| f.0 == px) {
                Some(f) => f.1,
                None => {
                    let face: Vec<u16> = "Microsoft JhengHei UI\0".encode_utf16().collect();
                    let f = unsafe {
                        CreateFontW(
                            -px,
                            0,
                            0,
                            0,
                            FW_BOLD.0 as i32,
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
                    self.fonts.push((px, f));
                    f
                }
            };
            unsafe { SelectObject(self.dc, f) };
        }

        fn width(&self, s: &str) -> i32 {
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut z = SIZE::default();
            unsafe {
                let _ = GetTextExtentPoint32W(self.dc, &w, &mut z);
            }
            z.cx
        }

        fn text(&self, x: i32, y: i32, s: &str, c: u32) {
            let w: Vec<u16> = s.encode_utf16().collect();
            // GDI 的顏色順序是 0xBBGGRR
            let bgr = COLORREF((c & 0xFF) << 16 | (c & 0xFF00) | c >> 16);
            unsafe {
                let _ = SetTextColor(self.dc, bgr);
                let _ = TextOutW(self.dc, x, y, &w);
                let _ = GdiFlush();
            }
        }

        fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
            for j in y.max(0)..(y + h).min(JPEG_H as i32) {
                for i in x.max(0)..(x + w).min(W as i32) {
                    // 座標已夾在 W×JPEG_H 之內
                    unsafe { *self.bits.add(j as usize * W + i as usize) = c };
                }
            }
        }

        fn mark(&mut self, m: Mark, x: i32, y: i32) {
            match m {
                Mark::None => {}
                Mark::Todo => {
                    self.fill(x, y, 30, 30, YELLOW);
                    self.fill(x + 3, y + 3, 24, 24, BG);
                }
                Mark::Done => {
                    self.fill(x, y, 30, 30, GREEN);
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

        fn jpeg(&self) -> Option<Vec<u8>> {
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

    /// 中文每個字都能換行，英文與數字整串不拆；標點不放行首
    pub(super) fn wrap(text: &str, max: i32, width: impl Fn(&str) -> i32) -> Vec<String> {
        const NO_START: &str = "，。、；：！？」』）》〉…,.;:!?)";
        let mut out = Vec::new();
        for l in text.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
            let mut words: Vec<String> = Vec::new();
            for c in l.chars() {
                match words.last_mut() {
                    Some(w) if NO_START.contains(c) || (c.is_ascii_graphic() && w.ends_with(|p: char| p.is_ascii_graphic())) => w.push(c),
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
            let x = if p.mark == Mark::None { LEFT } else { LEFT + 50 };
            let h = line_h(p.px);
            // 小標題不要孤單留在頁尾
            let next = all.get(k + 1).filter(|_| p.head).map_or(0, |n| n.gap + line_h(n.px));
            y += p.gap;
            for (i, text) in wrap(&p.text, W as i32 - LEFT - x, |s| c.width(s)).into_iter().enumerate() {
                if y + h + next > FOOT {
                    page += 1;
                    y = TOP;
                }
                lines.push(Line { page, x, y, text, px: p.px, color: p.color, mark: if i == 0 { p.mark } else { Mark::None } });
                y += h;
            }
        }
        lines
    }

    pub fn pages(q: &Quest) -> Vec<Vec<u8>> {
        let Some(mut c) = Canvas::new() else { return Vec::new() };
        let lines = layout(&mut c, &content(q));
        let total = lines.last().map_or(1, |l| l.page + 1).min(MAX_PAGES);
        let mut out = Vec::new();
        for n in 0..total {
            c.fill(0, 0, W as i32, JPEG_H as i32, BG);
            for l in lines.iter().filter(|l| l.page == n) {
                c.font(l.px);
                c.text(l.x, l.y, &l.text, l.color);
                c.mark(l.mark, LEFT, l.y + (line_h(l.px) - 30) / 2);
            }
            c.fill(LEFT, H - 46, 680, 2, LINE);
            c.font(24);
            // 右下角是 S31 自己的切換模式按鈕，不要放字
            let s = if total > 1 { format!("　第 {} / {total} 頁", n + 1) } else { String::new() };
            c.text(LEFT, H - 40, &format!("任務 {}{s}", q.id), SUB);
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
            "戰役 艾澤拉斯的幻象　建議 3 人",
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
        assert_eq!(q.objectives.len(), 3);
        assert_eq!(q.objectives[0], (true, "使用傳送卷軸傳送到希利蘇斯".to_owned()));
        assert_eq!(q.objectives[2].1, "3/8 收集發光的水晶碎片");
        // 內容被截斷或欄位是空的也不能壞
        let q = Quest::parse("5\u{1f}0\u{1f}短\u{1f}\u{1f}\u{1f}\u{1f}").unwrap();
        assert_eq!((q.at, q.way()), (None, String::new()));
        assert_eq!(Quest::parse("5\u{1f}2").unwrap().kind, 2);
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
        assert_eq!(render::wrap("一\n\n二", 6, w), ["一", "二"]);
    }

    #[test]
    fn history_keeps_latest_of_each_quest() {
        let mut h = Vec::new();
        for (id, t) in [(1, "甲"), (2, "乙"), (1, "甲新")] {
            remember(&mut h, format!("{id}\u{1f}1\u{1f}{t}"), id);
        }
        let names: Vec<String> = h.iter().map(|r| Quest::parse(r).unwrap().title).collect();
        assert_eq!(names, ["甲新", "乙"]);
    }

    #[test]
    fn renders_pages_that_fit_the_board() {
        let p = render::pages(&Quest::parse(&sample(1)).unwrap());
        assert!((2..=MAX_PAGES).contains(&p.len()), "{} 頁", p.len());
        assert!(p.iter().all(|j| j.starts_with(&[0xFF, 0xD8]) && j.len() < 250_000));
    }

    /// S31_IP=... S31_CODE=... cargo test quest_live -- --ignored
    #[test]
    #[ignore = "需要 S31 開著"]
    fn quest_live() {
        let (ip, code) = (std::env::var("S31_IP").unwrap(), std::env::var("S31_CODE").unwrap());
        let p = render::pages(&Quest::parse(&sample(1)).unwrap());
        assert_eq!(post_live(&ip, "000000", &p, true).unwrap_err(), BAD_CODE);
        let t = Instant::now();
        post_live(&ip, &code, &p, true).unwrap();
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
        post_live(&std::env::var("S31_IP").unwrap(), &std::env::var("S31_CODE").unwrap(), &render::pages(&q), true).unwrap();
    }
}
