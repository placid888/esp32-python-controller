//! 遊戲畫面串流到手機：手機看得到魔獸畫面，也能在畫面上直接抓點。
//!
//! 手機每幾秒送一次 `gview` 續約（由手機執行緒直接寫入 [`ViewWants`]，主控台最小化也有效）：
//! - `gview:1`：整個魔獸視窗（找不到魔獸就截主螢幕），縮到寬 960，約每秒 2 張
//! - `gview:2,x,y,size`：以桌面座標 (x, y) 為中心、size×size 的原始像素放大圖，約每秒 4 張（抓點用）
//! - `gview:0`：停止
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

    fn interval(self) -> Duration {
        match self {
            Self::Full => Duration::from_millis(480),
            Self::Zoom { .. } => Duration::from_millis(250),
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
        w.retain(|x| x.addr != addr);
        if let (Some(req), true) = (ViewReq::parse(arg), allowed) {
            w.push(ViewWant { addr, at: Instant::now(), req });
        }
    }
}

pub fn start(wants: ViewWants) {
    let _ = thread::Builder::new().name("game-view".to_owned()).spawn(move || run(wants));
}

fn run(wants: ViewWants) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return };
    let mut frame: u32 = 0;
    let mut next_at: Vec<(SocketAddr, Instant)> = Vec::new();
    loop {
        thread::sleep(Duration::from_millis(40));
        let list: Vec<ViewWant> = match wants.lock() {
            Ok(mut w) => {
                w.retain(|x| x.at.elapsed() < WANT_TTL);
                w.clone()
            }
            Err(_) => continue,
        };
        next_at.retain(|(a, _)| list.iter().any(|w| w.addr == *a));
        for w in list {
            let now = Instant::now();
            if next_at.iter().any(|(a, t)| *a == w.addr && *t > now) {
                continue;
            }
            next_at.retain(|(a, _)| *a != w.addr);
            next_at.push((w.addr, now + w.req.interval()));
            let Some(src) = source_rect(w.req) else { continue };
            let Ok(bgra) = capture_rect_bgra(src.left, src.top, src.width, src.height) else { continue };
            let (img_w, img_h, rgb) = match w.req {
                ViewReq::Full => downscale(&bgra, src.width, src.height, FULL_MAX_W),
                ViewReq::Zoom { .. } => (src.width, src.height, to_rgb(&bgra)),
            };
            let quality = if matches!(w.req, ViewReq::Full) { 55 } else { 92 };
            let Some(jpeg) = encode_jpeg(&rgb, img_w, img_h, quality) else { continue };
            frame = frame.wrapping_add(1);
            for p in packets(w.req.kind(), frame, &meta(src, img_w, img_h), &jpeg) {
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
