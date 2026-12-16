//! 遊戲畫面串流到手機：手機看得到魔獸畫面，也能在畫面上直接抓點。
//!
//! 手機每幾秒送一次 `gview` 續約（由手機執行緒直接寫入 [`ViewWants`]，主控台最小化也有效）：
//! - `gview:1`：整個魔獸視窗（找不到魔獸就截主螢幕），縮到寬 960，約每秒 2 張；同時開放大圖時降為每秒 1 張
//! - `gview:2,x,y,size`：以桌面座標 (x, y) 為中心、size×size 的原始像素放大圖，約每秒 4 張（抓點用）
//! - `gview:3`：只停放大圖
//! - `gview:0`：全部停止
//!
//! 全畫面與放大圖各自續約、可同時進行（App 2.4 起）；舊版 App 只續約其中一種，另一種 8 秒後自然過期。
//!
//! 每張畫面組成：`來源左(i32) 來源上(i32) 來源寬(i32) 來源高(i32) 圖寬(u16) 圖高(u16)` + JPEG，
//! 切成小封包經 UDP 8891 送出：`'G' 'V' 版本 種類 畫面序號(u32) 第幾片(u16) 共幾片(u16)` + 資料（小端序）。

use crate::vision::{capture_rect_bgra, Rect};
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const GAME_VIEW_PORT: u16 = 8891;
const WANT_TTL: Duration = Duration::from_secs(8);
const CHUNK: usize = 1200;
const FULL_MAX_W: i32 = 960;
const ZOOM_MAX: i32 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewReq {
    Full,
    Zoom { x: i32, y: i32, size: i32 },
}

impl ViewReq {
    /// 解析 `gview` 的參數；`0` 或格式錯誤回傳 None（停止）
    pub fn parse(arg: &str) -> Option<Self> {
        let parts: Vec<i32> = arg.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        match parts.as_slice() {
            [1, ..] => Some(Self::Full),
            [2, x, y, size, ..] => Some(Self::Zoom { x: *x, y: *y, size: (*size).clamp(16, ZOOM_MAX) }),
            _ => None,
        }
    }

    fn kind(self) -> u8 {
        match self {
            Self::Full => 1,
            Self::Zoom { .. } => 2,
        }
    }

    /// 送圖間隔；同一支手機同時開放大圖時，全畫面放慢，把頻寬留給抓點
    fn interval(self, with_zoom: bool) -> Duration {
        match self {
            Self::Full if with_zoom => Duration::from_millis(1000),
            Self::Full => Duration::from_millis(480),
            Self::Zoom { .. } => Duration::from_millis(250),
        }
    }
}

/// `gview` 指令
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewCmd {
    Want(ViewReq),
    StopZoom,
    StopAll,
}

impl ViewCmd {
    pub fn parse(arg: &str) -> Self {
        if arg.trim() == "3" {
            return Self::StopZoom;
        }
        ViewReq::parse(arg).map_or(Self::StopAll, Self::Want)
    }
}

/// 套用一筆指令到某支手機的需求清單（同種類只留最新一筆）
pub fn apply_cmd(list: &mut Vec<ViewWant>, addr: SocketAddr, cmd: ViewCmd, allowed: bool, now: Instant) {
    match cmd {
        ViewCmd::StopAll => list.retain(|x| x.addr != addr),
        ViewCmd::StopZoom => list.retain(|x| !(x.addr == addr && x.req.kind() == 2)),
        ViewCmd::Want(req) => {
            list.retain(|x| !(x.addr == addr && x.req.kind() == req.kind()));
            if allowed {
                list.push(ViewWant { addr, at: now, req });
            } else {
                list.retain(|x| x.addr != addr);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewWant {
    pub addr: SocketAddr,
    pub at: Instant,
    pub req: ViewReq,
}

pub type ViewWants = Arc<Mutex<Vec<ViewWant>>>;

/// 手機執行緒收到 `gview` 時呼叫
pub fn update_wants(wants: &ViewWants, phone_ip: std::net::IpAddr, arg: &str, allowed: bool) {
    let addr = SocketAddr::new(phone_ip, GAME_VIEW_PORT);
    if let Ok(mut w) = wants.lock() {
        apply_cmd(&mut w, addr, ViewCmd::parse(arg), allowed, Instant::now());
    }
}

pub fn start(wants: ViewWants) {
    let _ = thread::Builder::new().name("game-view".to_owned()).spawn(move || run(wants));
}

fn run(wants: ViewWants) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return };
    let mut frame: u32 = 0;
    let mut next_at: Vec<(SocketAddr, u8, Instant)> = Vec::new();
    loop {
        thread::sleep(Duration::from_millis(40));
        let list: Vec<ViewWant> = match wants.lock() {
            Ok(mut w) => {
                w.retain(|x| x.at.elapsed() < WANT_TTL);
                w.clone()
            }
            Err(_) => continue,
        };
        next_at.retain(|(a, k, _)| list.iter().any(|w| w.addr == *a && w.req.kind() == *k));
        for w in &list {
            let now = Instant::now();
            let kind = w.req.kind();
            if next_at.iter().any(|(a, k, t)| *a == w.addr && *k == kind && *t > now) {
                continue;
            }
            let with_zoom = list.iter().any(|x| x.addr == w.addr && x.req.kind() == 2);
            next_at.retain(|(a, k, _)| !(*a == w.addr && *k == kind));
            next_at.push((w.addr, kind, now + w.req.interval(with_zoom)));
            let Some(src) = source_rect(w.req) else { continue };
            let Ok(bgra) = capture_rect_bgra(src.left, src.top, src.width, src.height) else { continue };
            let (img_w, img_h, rgb) = match w.req {
                ViewReq::Full => downscale(&bgra, src.width, src.height, FULL_MAX_W),
                ViewReq::Zoom { .. } => (src.width, src.height, to_rgb(&bgra)),
            };
            let quality = if matches!(w.req, ViewReq::Full) { 55 } else { 92 };
            let Some(jpeg) = encode_jpeg(&rgb, img_w, img_h, quality) else { continue };
            frame = frame.wrapping_add(1);
            for p in packets(kind, frame, &meta(src, img_w, img_h), &jpeg) {
                let _ = sock.send_to(&p, w.addr);
            }
        }
    }
}

/// 要截的桌面範圍
fn source_rect(req: ViewReq) -> Option<Rect> {
    let desk = platform::virtual_desktop();
    match req {
        ViewReq::Full => platform::wow_client_rect().or_else(platform::primary_screen),
        ViewReq::Zoom { x, y, size } => {
            let size = size.min(desk.width).min(desk.height);
            let left = (x - size / 2).clamp(desk.left, desk.left + desk.width - size);
            let top = (y - size / 2).clamp(desk.top, desk.top + desk.height - size);
            Some(Rect { left, top, width: size, height: size })
        }
    }
}

fn meta(src: Rect, w: i32, h: i32) -> Vec<u8> {
    let mut m = Vec::with_capacity(20);
    for v in [src.left, src.top, src.width, src.height] {
        m.extend_from_slice(&v.to_le_bytes());
    }
    m.extend_from_slice(&(w as u16).to_le_bytes());
    m.extend_from_slice(&(h as u16).to_le_bytes());
    m
}

pub fn packets(kind: u8, frame: u32, meta: &[u8], jpeg: &[u8]) -> Vec<Vec<u8>> {
    let mut data = Vec::with_capacity(meta.len() + jpeg.len());
    data.extend_from_slice(meta);
    data.extend_from_slice(jpeg);
    let count = data.len().div_ceil(CHUNK);
    data.chunks(CHUNK)
        .enumerate()
        .map(|(i, c)| {
            let mut p = Vec::with_capacity(12 + c.len());
            p.extend_from_slice(b"GV");
            p.push(1);
            p.push(kind);
            p.extend_from_slice(&frame.to_le_bytes());
            p.extend_from_slice(&(i as u16).to_le_bytes());
            p.extend_from_slice(&(count as u16).to_le_bytes());
            p.extend_from_slice(c);
            p
        })
        .collect()
}

fn to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bgra.len() / 4 * 3);
    for px in bgra.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    out
}

/// 等比例縮到寬度不超過 max_w（每個目標點取來源區塊平均，畫面文字比較不會糊成雜訊）
pub fn downscale(bgra: &[u8], w: i32, h: i32, max_w: i32) -> (i32, i32, Vec<u8>) {
    if w <= max_w {
        return (w, h, to_rgb(bgra));
    }
    let nw = max_w;
    let nh = ((h as i64 * nw as i64) / w as i64).max(1) as i32;
    let mut out = Vec::with_capacity((nw * nh * 3) as usize);
    for oy in 0..nh {
        let y0 = (oy as i64 * h as i64 / nh as i64) as i32;
        let y1 = (((oy + 1) as i64 * h as i64 / nh as i64) as i32).max(y0 + 1).min(h);
        for ox in 0..nw {
            let x0 = (ox as i64 * w as i64 / nw as i64) as i32;
            let x1 = (((ox + 1) as i64 * w as i64 / nw as i64) as i32).max(x0 + 1).min(w);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for y in y0..y1 {
                let row = (y * w) as usize * 4;
                for x in x0..x1 {
                    let i = row + x as usize * 4;
                    b += bgra[i] as u32;
                    g += bgra[i + 1] as u32;
                    r += bgra[i + 2] as u32;
                    n += 1;
                }
            }
            out.extend_from_slice(&[(r / n) as u8, (g / n) as u8, (b / n) as u8]);
        }
    }
    (nw, nh, out)
}

fn encode_jpeg(rgb: &[u8], w: i32, h: i32, quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(out)
}

#[cfg(windows)]
mod platform {
    use crate::vision::Rect;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetClientRect, GetSystemMetrics, IsIconic, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    /// 魔獸視窗的客戶區（桌面座標）；最小化或找不到時回傳 None
    pub fn wow_client_rect() -> Option<Rect> {
        let titles = ["魔獸世界\0", "World of Warcraft\0", "魔兽世界\0"];
        unsafe {
            for title in titles {
                let wide: Vec<u16> = title.encode_utf16().collect();
                let Ok(hwnd) = FindWindowW(None, PCWSTR(wide.as_ptr())) else { continue };
                if hwnd.0.is_null() || IsIconic(hwnd).as_bool() {
                    continue;
                }
                let mut rc = RECT::default();
                if GetClientRect(hwnd, &mut rc).is_err() {
                    continue;
                }
                let mut pt = POINT { x: 0, y: 0 };
                if !ClientToScreen(hwnd, &mut pt).as_bool() {
                    continue;
                }
                let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                if w > 32 && h > 32 {
                    return Some(Rect { left: pt.x, top: pt.y, width: w, height: h });
                }
            }
        }
        None
    }

    pub fn primary_screen() -> Option<Rect> {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        (w > 0 && h > 0).then_some(Rect { left: 0, top: 0, width: w, height: h })
    }

    pub fn virtual_desktop() -> Rect {
        unsafe {
            Rect {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use crate::vision::Rect;
    pub fn wow_client_rect() -> Option<Rect> {
        None
    }
    pub fn primary_screen() -> Option<Rect> {
        None
    }
    pub fn virtual_desktop() -> Rect {
        Rect { left: 0, top: 0, width: 1920, height: 1080 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_requests() {
        assert_eq!(ViewReq::parse("1"), Some(ViewReq::Full));
        assert_eq!(ViewReq::parse("2,100,200,64"), Some(ViewReq::Zoom { x: 100, y: 200, size: 64 }));
        assert_eq!(ViewReq::parse("2,1,2,9999"), Some(ViewReq::Zoom { x: 1, y: 2, size: ZOOM_MAX }));
        assert_eq!(ViewReq::parse("0"), None);
        assert_eq!(ViewReq::parse("2,1"), None);
    }

    #[test]
    fn full_and_zoom_coexist_per_phone() {
        let a: SocketAddr = "10.0.0.2:8891".parse().unwrap();
        let b: SocketAddr = "10.0.0.3:8891".parse().unwrap();
        let now = Instant::now();
        let mut l = Vec::new();
        apply_cmd(&mut l, a, ViewCmd::parse("1"), true, now);
        apply_cmd(&mut l, a, ViewCmd::parse("2,5,6,64"), true, now);
        apply_cmd(&mut l, b, ViewCmd::parse("1"), true, now);
        assert_eq!(l.len(), 3);
        // 放大圖換位置：取代舊的，不重複
        apply_cmd(&mut l, a, ViewCmd::parse("2,7,8,64"), true, now);
        assert_eq!(l.iter().filter(|w| w.addr == a).count(), 2);
        assert!(l.contains(&ViewWant { addr: a, at: now, req: ViewReq::Zoom { x: 7, y: 8, size: 64 } }));
        // 只停放大圖
        apply_cmd(&mut l, a, ViewCmd::parse("3"), true, now);
        assert_eq!(l.iter().filter(|w| w.addr == a).map(|w| w.req).collect::<Vec<_>>(), vec![ViewReq::Full]);
        // 全停只影響自己
        apply_cmd(&mut l, a, ViewCmd::parse("0"), true, now);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].addr, b);
        // 遠端關閉時不接受新需求，並清掉這支手機的舊需求
        apply_cmd(&mut l, b, ViewCmd::parse("2,1,1,64"), false, now);
        assert!(l.is_empty());
        assert!(ViewReq::Full.interval(true) > ViewReq::Full.interval(false));
    }

    #[test]
    fn packets_reassemble() {
        let jpeg: Vec<u8> = (0..3000u32).map(|i| i as u8).collect();
        let m = meta(Rect { left: -10, top: 5, width: 1920, height: 1080 }, 960, 540);
        let ps = packets(1, 7, &m, &jpeg);
        assert_eq!(ps.len(), (20 + 3000usize).div_ceil(CHUNK));
        assert!(ps.iter().all(|p| p.len() <= 12 + CHUNK && &p[..4] == b"GV\x01\x01"));
        let data: Vec<u8> = ps.iter().flat_map(|p| p[12..].to_vec()).collect();
        assert_eq!(i32::from_le_bytes(data[0..4].try_into().unwrap()), -10);
        assert_eq!(u16::from_le_bytes(data[16..18].try_into().unwrap()), 960);
        assert_eq!(&data[20..], &jpeg[..]);
    }

    /// 實機測試：截整個螢幕、壓 JPEG（cargo test view_smoke -- --ignored --nocapture）
    #[test]
    #[ignore]
    fn view_smoke() {
        let src = source_rect(ViewReq::Full).expect("rect");
        let t = Instant::now();
        let bgra = capture_rect_bgra(src.left, src.top, src.width, src.height).expect("capture");
        let (w, h, rgb) = downscale(&bgra, src.width, src.height, FULL_MAX_W);
        let jpeg = encode_jpeg(&rgb, w, h, 55).expect("jpeg");
        println!(
            "來源 {:?} → {w}×{h}，JPEG {} KB、{} 包，耗時 {:?}",
            src,
            jpeg.len() / 1024,
            packets(1, 1, &meta(src, w, h), &jpeg).len(),
            t.elapsed()
        );
        let z = source_rect(ViewReq::Zoom { x: 10, y: 10, size: 96 }).unwrap();
        assert_eq!((z.width, z.height), (96, 96));
    }

    #[test]
    fn downscale_averages_blocks() {
        // 4×2 BGRA：左半紅、右半藍 → 縮成 2×1
        let mut bgra = Vec::new();
        for _y in 0..2 {
            for x in 0..4 {
                bgra.extend_from_slice(if x < 2 { &[0, 0, 200, 255] } else { &[100, 0, 0, 255] });
            }
        }
        let (w, h, rgb) = downscale(&bgra, 4, 2, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgb, vec![200, 0, 0, 0, 0, 100]);
        assert!(encode_jpeg(&rgb, w, h, 80).is_some());
    }
}
