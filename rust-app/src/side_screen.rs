//! 把電腦畫面送到 S31 開機板的 7 吋螢幕（esp32-s31-waker，1024×600），當成副屏。
//!
//! - 來源：有 1024×600 的延伸螢幕（虛擬螢幕）就用它，1:1 最清楚；沒有就把主螢幕等比例縮小鏡像
//! - 傳輸：TCP 8893，JPEG，格式見板子的 pc_screen.h；只在畫面有變時送，最多兩格在路上，慢了就自動降格數
//! - 電腦 5 分鐘沒人操作時通知板子可以進螢幕保護，避免固定畫面殘影

use crate::vision::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const W: i32 = 1024;
pub const H: i32 = 600;
const PORT: u16 = 8893;
const IDLE_MS: u32 = 5 * 60 * 1000;
/// 抓得比板子能顯示的（面板每秒更新約 40 次）快一點，板子一空下來就有新畫面；實際速度由回覆控制
const FRAME_GAP: Duration = Duration::from_millis(20);
const IN_FLIGHT: u32 = 2;
/// 文字副屏要清楚：品質高一點，區域網路負擔得起
const QUALITY: u8 = 85;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub connected: bool,
    pub text: String,
}

/// 開著就持續找板子、連線、送畫面；丟掉時執行緒自己結束
pub struct SideScreen {
    stop: Arc<AtomicBool>,
    fast: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl SideScreen {
    /// fast：速度優先，板子不做抖色
    pub fn start(fast: bool) -> Self {
        let fast = Arc::new(AtomicBool::new(fast));
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status { connected: false, text: "尋找 S31…".to_owned() }));
        #[cfg(windows)]
        {
            let (st, s, f) = (stop.clone(), status.clone(), fast.clone());
            let _ = std::thread::Builder::new().name("side-screen".to_owned()).spawn(move || worker::run(&st, &s, &f));
        }
        Self { stop, fast, status }
    }

    /// 連線中也可以切換，下一格就生效
    pub fn set_fast(&self, fast: bool) {
        self.fast.store(fast, Ordering::Relaxed);
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for SideScreen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 一格的 16 位元組開頭；len 0 是保持連線。不是速度優先就是分條格式
fn frame_head(len: u32, seq: u32, idle: bool, fast: bool) -> [u8; 16] {
    let mut h = [0u8; 16];
    h[..4].copy_from_slice(b"S31F");
    h[4..8].copy_from_slice(&len.to_le_bytes());
    h[8..12].copy_from_slice(&seq.to_le_bytes());
    h[12] = idle as u8 | (!fast as u8) << 2;
    h
}

/// 選來源螢幕：非主螢幕且剛好 1024×600 → (它, 延伸)；否則主螢幕鏡像
fn pick_source(monitors: &[(Rect, bool)]) -> Option<(Rect, bool)> {
    monitors
        .iter()
        .find(|(r, primary)| !primary && r.width == W && r.height == H)
        .map(|(r, _)| (*r, true))
        .or_else(|| monitors.iter().find(|(_, p)| *p).map(|(r, _)| (*r, false)))
}

/// 縮放置中成 1024×600 的 RGB，四周補黑
fn fit_rgb(bgra: &[u8], w: i32, h: i32) -> Vec<u8> {
    let max_w = W.min((H as i64 * w as i64 / h.max(1) as i64) as i32).max(1);
    let (nw, nh, rgb) = crate::game_view::downscale(bgra, w, h, max_w);
    let (cw, ch) = (nw.min(W) as usize, nh.min(H) as usize);
    let (ox, oy) = ((W as usize - cw) / 2, (H as usize - ch) / 2);
    let mut out = vec![0u8; (W * H * 3) as usize];
    for y in 0..ch {
        let s = y * nw as usize * 3;
        let d = ((y + oy) * W as usize + ox) * 3;
        out[d..d + cw * 3].copy_from_slice(&rgb[s..s + cw * 3]);
    }
    out
}

/// 每條的高度：10 列 MCU（4:2:2 每個 MCU 16×8）
const STRIP_H: usize = 80;

/// 畫質優先用：每 24 行一張獨立的 JPEG，板子才能一條一條解進內部記憶體抖色。格式見 pc_screen.h
const SLICE_H: usize = 24;

fn encode_frame(pix: &[u8], color: jpeg_encoder::ColorType, fast: bool) -> Option<Vec<u8>> {
    if fast {
        return encode(pix, color);
    }
    let row = W as usize * if matches!(color, jpeg_encoder::ColorType::Rgb) { 3 } else { 4 };
    let pix = pix.get(..row * H as usize)?;
    let parts: Vec<Option<Vec<u8>>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = pix
            .chunks(row * SLICE_H * 4)
            .map(|c| {
                sc.spawn(move || {
                    let mut out = Vec::with_capacity(64 * 1024);
                    for s in c.chunks(row * SLICE_H) {
                        let j = encode_strip(s, (s.len() / row) as u16, color, false)?;
                        out.extend_from_slice(&(j.len() as u32).to_le_bytes());
                        out.extend_from_slice(&[0; 12]);
                        out.extend_from_slice(&j);
                        out.resize(out.len().next_multiple_of(16), 0);
                    }
                    Some(out)
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
    });
    Some(parts.into_iter().collect::<Option<Vec<_>>>()?.concat())
}

/// 橫切成幾條同時壓縮，再用重新起始標記（RST）接成一張標準 JPEG
fn encode(pix: &[u8], color: jpeg_encoder::ColorType) -> Option<Vec<u8>> {
    let row = W as usize * if matches!(color, jpeg_encoder::ColorType::Rgb) { 3 } else { 4 };
    let pix = pix.get(..row * H as usize)?;
    let strips: Vec<Option<Vec<u8>>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = pix.chunks(row * STRIP_H).map(|c| sc.spawn(move || encode_strip(c, (c.len() / row) as u16, color, true))).collect();
        jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
    });
    let mut out = Vec::with_capacity(200 * 1024);
    for (i, s) in strips.iter().enumerate() {
        let s = s.as_ref()?;
        let (sof, scan) = scan_start(s)?;
        if i == 0 {
            out.extend_from_slice(&s[..scan]);
            // 開頭沿用第一條，把高度改成整張
            out[sof + 5..sof + 7].copy_from_slice(&(H as u16).to_be_bytes());
        } else {
            out.extend_from_slice(&[0xFF, 0xD0 + ((i - 1) % 8) as u8]);
        }
        out.extend_from_slice(s.get(scan..s.len() - 2)?);
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    Some(out)
}

/// 板子的解碼器固定把 JPEG 當成 16~235 範圍還原。照一般 JPEG 的 0~255 送，
/// 暗部會全黑、亮部會全白，所以自己轉成 BT.601 縮限範圍的 YCbCr
fn to_ycc(pix: &[u8], rgb: bool) -> Vec<u8> {
    let one = |r: u8, g: u8, b: u8| {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        [
            ((1_048_576 + 16_829 * r + 33_039 * g + 6_416 * b + 32_768) >> 16) as u8,
            ((8_388_608 - 9_714 * r - 19_070 * g + 28_784 * b + 32_768) >> 16) as u8,
            ((8_388_608 + 28_784 * r - 24_103 * g - 4_681 * b + 32_768) >> 16) as u8,
        ]
    };
    let mut out = vec![0u8; pix.len() / if rgb { 3 } else { 4 } * 3];
    if rgb {
        out.chunks_exact_mut(3).zip(pix.chunks_exact(3)).for_each(|(o, p)| o.copy_from_slice(&one(p[0], p[1], p[2])));
    } else {
        out.chunks_exact_mut(3).zip(pix.chunks_exact(4)).for_each(|(o, p)| o.copy_from_slice(&one(p[2], p[1], p[0])));
    }
    out
}

fn encode_strip(pix: &[u8], h: u16, color: jpeg_encoder::ColorType, join: bool) -> Option<Vec<u8>> {
    let ycc = to_ycc(pix, matches!(color, jpeg_encoder::ColorType::Rgb));
    let mut out = Vec::with_capacity(32 * 1024);
    let mut e = jpeg_encoder::Encoder::new(&mut out, QUALITY);
    // 板子的硬體解碼器以 16×8 為單位，高度 600 剛好整除；顏色也比 4:2:0 清楚
    e.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_1);
    if join {
        e.set_restart_interval((W as usize / 16 * STRIP_H / 8) as u16);
    }
    e.encode(&ycc, W as u16, h, jpeg_encoder::ColorType::Ycbcr).ok()?;
    Some(out)
}

/// 走過各標記，回傳（SOF0 的位置, 壓縮資料開始的位置）
fn scan_start(j: &[u8]) -> Option<(usize, usize)> {
    let (mut i, mut sof) = (2usize, None);
    loop {
        let m = j.get(i..i + 4)?;
        if m[0] != 0xFF {
            return None;
        }
        let next = i + 2 + u16::from_be_bytes([m[2], m[3]]) as usize;
        match m[1] {
            0xC0 => sof = Some(i),
            0xDA => return Some((sof?, next)),
            _ => {}
        }
        i = next;
    }
}

#[cfg(windows)]
mod worker {
    use super::*;
    use crate::vision::ScreenCapturer;
    use std::io::{Read, Write};
    use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
    use std::sync::atomic::AtomicU8;
    use std::sync::Condvar;
    use std::time::Instant;
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetMonitorInfoW,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
    };

    const MONITORINFOF_PRIMARY: u32 = 1;

    pub fn run(stop: &AtomicBool, status: &Mutex<Status>, fast: &AtomicBool) {
        let set = |connected: bool, text: String| {
            if let Ok(mut s) = status.lock() {
                *s = Status { connected, text };
            }
        };
        while !stop.load(Ordering::Relaxed) {
            match find_board() {
                Some(ip) => match TcpStream::connect_timeout(&SocketAddr::new(ip, PORT), Duration::from_secs(3)) {
                    Ok(s) => {
                        if let Err(e) = stream(s, stop, fast, &set) {
                            set(false, format!("已中斷（{e}），重新連線中…"));
                        }
                    }
                    Err(e) => set(false, format!("找到 S31，但連不上副屏：{e}")),
                },
                None => set(false, "找不到 S31，確認它有電、和電腦在同一個 Wi-Fi".to_owned()),
            }
            for _ in 0..20 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// 這台電腦各張網卡的 IPv4。255.255.255.255 只會從其中一張送出，有虛擬網卡時常常送錯張
    fn local_ips() -> Vec<IpAddr> {
        let name = std::env::var("COMPUTERNAME").unwrap_or_default();
        let mut v: Vec<IpAddr> = (name.as_str(), 0u16)
            .to_socket_addrs()
            .map(|it| it.map(|a| a.ip()).filter(|ip| ip.is_ipv4() && !ip.is_loopback()).collect())
            .unwrap_or_default();
        if v.is_empty() {
            v.push(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        }
        v
    }

    /// 每張網卡都廣播 ping，只認 S31（主按鍵器也會回 pong）
    pub fn find_board() -> Option<IpAddr> {
        let socks: Vec<UdpSocket> = local_ips()
            .into_iter()
            .filter_map(|ip| {
                let s = UdpSocket::bind((ip, 0)).ok()?;
                s.set_broadcast(true).ok()?;
                s.set_read_timeout(Some(Duration::from_millis(30))).ok()?;
                Some(s)
            })
            .collect();
        let mut buf = [0u8; 1024];
        for _ in 0..4 {
            for s in &socks {
                let _ = s.send_to(br#"{"action":"ping"}"#, "255.255.255.255:8888");
            }
            let t = Instant::now();
            while !socks.is_empty() && t.elapsed() < Duration::from_millis(500) {
                for s in &socks {
                    let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
                    let v: Option<serde_json::Value> = serde_json::from_slice(&buf[..n]).ok();
                    if v.is_some_and(|v| v["dev"] == "s31-waker") {
                        return Some(from.ip());
                    }
                }
            }
        }
        None
    }

    pub fn monitors() -> Vec<(Rect, bool)> {
        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
            let list = &mut *(p.0 as *mut Vec<(Rect, bool)>);
            let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut i).as_bool() {
                let r = i.rcMonitor;
                let rect = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
                list.push((rect, i.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
            true.into()
        }
        let mut v: Vec<(Rect, bool)> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
        }
        v
    }

    fn pc_idle() -> bool {
        let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe { GetLastInputInfo(&mut i).as_bool() && GetTickCount().wrapping_sub(i.dwTime) > IDLE_MS }
    }

    /// 截圖不含滑鼠指標，自己畫上去
    struct CursorPainter {
        dc: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
    }

    const CUR: i32 = 128;

    impl CursorPainter {
        fn new() -> Option<Self> {
            unsafe {
                let dc = CreateCompatibleDC(None);
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: CUR,
                    biHeight: -CUR,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let Ok(bmp) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                    let _ = DeleteDC(dc);
                    return None;
                };
                let old = SelectObject(dc, bmp);
                Some(Self { dc, bmp, old, bits: bits.cast() })
            }
        }

        fn paint(&self, frame: &mut [u8], src: Rect) {
            unsafe {
                let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
                if GetCursorInfo(&mut ci).is_err() || ci.flags != CURSOR_SHOWING {
                    return;
                }
                let mut ii = ICONINFO::default();
                if GetIconInfo(ci.hCursor, &mut ii).is_err() {
                    return;
                }
                let _ = DeleteObject(ii.hbmMask);
                let _ = DeleteObject(ii.hbmColor);
                let x = ci.ptScreenPos.x - ii.xHotspot as i32 - src.left;
                let y = ci.ptScreenPos.y - ii.yHotspot as i32 - src.top;
                if x >= src.width || y >= src.height || x <= -CUR || y <= -CUR {
                    return;
                }
                let dib = std::slice::from_raw_parts_mut(self.bits, (CUR * CUR * 4) as usize);
                // 取出指標底下的畫面 → 疊上指標 → 放回去；超出螢幕的部分略過
                let (x0, x1) = (x.max(0), (x + CUR).min(src.width));
                let n = ((x1 - x0) * 4) as usize;
                let rows = || y.max(0)..(y + CUR).min(src.height);
                let at = |yy: i32| {
                    (((yy * src.width + x0) * 4) as usize, (((yy - y) * CUR + (x0 - x)) * 4) as usize)
                };
                for yy in rows() {
                    let (f, d) = at(yy);
                    dib[d..d + n].copy_from_slice(&frame[f..f + n]);
                }
                if DrawIconEx(self.dc, 0, 0, ci.hCursor, 0, 0, 0, None, DI_NORMAL).is_ok() {
                    let _ = GdiFlush();
                    for yy in rows() {
                        let (f, d) = at(yy);
                        frame[f..f + n].copy_from_slice(&dib[d..d + n]);
                    }
                }
            }
        }
    }

    impl Drop for CursorPainter {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp);
                let _ = DeleteDC(self.dc);
            }
        }
    }

    /// 擷取執行緒放最新一格（含指標），送出執行緒取走；沒取走就被更新的蓋掉
    #[derive(Default)]
    struct Slot {
        frame: Mutex<Option<(Vec<u8>, Rect)>>,
        ready: Condvar,
        /// 0 沒有螢幕、1 鏡像、2 延伸
        source: AtomicU8,
        done: AtomicBool,
    }

    /// 離開時通知擷取執行緒結束
    struct Finish<'a>(&'a Slot);
    impl Drop for Finish<'_> {
        fn drop(&mut self) {
            self.0.done.store(true, Ordering::Relaxed);
        }
    }

    fn capture(slot: &Slot, fast: &AtomicBool) {
        let cursor = CursorPainter::new();
        let mut cap: Option<(ScreenCapturer, Rect, bool)> = None;
        let mut next_pick = Instant::now();
        let mut prev: Vec<u8> = Vec::new();
        let mut mode = fast.load(Ordering::Relaxed);
        while !slot.done.load(Ordering::Relaxed) {
            let began = Instant::now();
            // 切換模式時就算畫面沒變也要重送一格
            if mode != fast.load(Ordering::Relaxed) {
                mode = !mode;
                prev.clear();
            }
            // 螢幕配置可能改變（裝了虛擬螢幕、換解析度）
            if began >= next_pick {
                next_pick = began + Duration::from_secs(2);
                let want = pick_source(&monitors());
                if want != cap.as_ref().map(|(_, r, e)| (*r, *e)) {
                    cap = want.and_then(|(r, e)| Some((ScreenCapturer::new(r).ok()?, r, e)));
                    prev.clear();
                }
                let kind = cap.as_ref().map_or(0, |(_, _, ext)| 1 + *ext as u8);
                slot.source.store(kind, Ordering::Relaxed);
            }
            if let Some((c, r, _)) = cap.as_mut() {
                if let Ok(f) = c.grab() {
                    if f.bgra.len() >= (r.width * r.height * 4) as usize {
                        let mut pix = f.bgra.clone();
                        if let Some(p) = &cursor {
                            p.paint(&mut pix, *r);
                        }
                        if pix != prev {
                            prev.clone_from(&pix);
                            if let Ok(mut l) = slot.frame.lock() {
                                *l = Some((pix, *r));
                            }
                            slot.ready.notify_one();
                        }
                    }
                }
            }
            if let Some(rest) = FRAME_GAP.checked_sub(began.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    }

    fn stream(sock: TcpStream, stop: &AtomicBool, fast: &AtomicBool, set: &dyn Fn(bool, String)) -> Result<(), String> {
        let slot = Slot::default();
        std::thread::scope(|sc| {
            sc.spawn(|| capture(&slot, fast));
            let _end = Finish(&slot);
            send_frames(sock, stop, fast, &slot, set)
        })
    }

    fn send_frames(mut sock: TcpStream, stop: &AtomicBool, fast: &AtomicBool, slot: &Slot, set: &dyn Fn(bool, String)) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        sock.set_nodelay(true).map_err(io)?;
        sock.set_write_timeout(Some(Duration::from_secs(4))).map_err(io)?;
        sock.set_read_timeout(Some(Duration::from_secs(4))).map_err(io)?;
        let mut b = [0u8; 8];
        let (mut seq, mut acked) = (0u32, 0u32);
        let mut last_send = Instant::now();
        let (mut win, mut frames, mut bytes) = (Instant::now(), 0u32, 0usize);
        while !stop.load(Ordering::Relaxed) {
            // 先確定板子收得下，再取最新的畫面，送出去的才不會是舊的
            while seq - acked >= IN_FLIGHT {
                sock.read_exact(&mut b).map_err(|_| "S31 沒有回應".to_owned())?;
                if &b[..4] != b"S31A" {
                    return Err("S31 回覆格式不對".to_owned());
                }
                acked = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            }
            let next = {
                let l = slot.frame.lock().map_err(|e| e.to_string())?;
                let wait = Duration::from_millis(250);
                let (mut l, _) = slot.ready.wait_timeout_while(l, wait, |f| f.is_none()).map_err(|e| e.to_string())?;
                l.take()
            };
            if let Some((pix, r)) = next {
                let quick = fast.load(Ordering::Relaxed);
                let jpg = if (r.width, r.height) == (W, H) {
                    encode_frame(&pix, jpeg_encoder::ColorType::Bgra, quick)
                } else {
                    encode_frame(&fit_rgb(&pix, r.width, r.height), jpeg_encoder::ColorType::Rgb, quick)
                }
                .ok_or("JPEG 壓縮失敗")?;
                seq += 1;
                sock.write_all(&frame_head(jpg.len() as u32, seq, pc_idle(), quick)).map_err(io)?;
                sock.write_all(&jpg).map_err(io)?;
                frames += 1;
                bytes += jpg.len();
                last_send = Instant::now();
            } else if last_send.elapsed() >= Duration::from_secs(1) {
                sock.write_all(&frame_head(0, seq, pc_idle(), fast.load(Ordering::Relaxed))).map_err(io)?;
                last_send = Instant::now();
            }
            if win.elapsed() >= Duration::from_secs(1) {
                let s = win.elapsed().as_secs_f32();
                let src = ["沒有可用的螢幕", "鏡像主螢幕", "延伸螢幕"][slot.source.load(Ordering::Relaxed).min(2) as usize];
                set(true, format!("已連線 · {src} · 每秒 {:.0} 格 · {:.1} Mbps", frames as f32 / s, bytes as f32 * 8.0 / s / 1e6));
                (win, frames, bytes) = (Instant::now(), 0, 0);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod live {
        use super::*;

        /// 傳實際畫面 N 秒並印出速度：`SIDE_SECS=10 cargo test --release side_live -- --ignored --nocapture`
        #[test]
        #[ignore = "需要 S31 開著"]
        fn side_live() {
            let secs: u64 = std::env::var("SIDE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
            println!("板子 {}　螢幕 {:?}", if find_board().is_some() { "找到" } else { "找不到" }, monitors());
            let s = SideScreen::start(false);
            for _ in 0..secs {
                std::thread::sleep(Duration::from_secs(1));
                println!("{}", s.status().text);
            }
            assert!(s.status().connected);
        }

        /// 畫面靜止時切換模式也要馬上換：比對板子目前畫面（主控台要先關掉）
        #[test]
        #[ignore = "需要 S31 開著"]
        fn side_toggle() {
            let ip = find_board().expect("找不到 S31");
            let shot = || {
                let mut h = TcpStream::connect((ip, 80)).unwrap();
                h.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
                h.write_all(b"GET /screen.bmp HTTP/1.0\r\n\r\n").unwrap();
                let (mut all, mut part) = (Vec::new(), [0u8; 8192]);
                while let Ok(k) = h.read(&mut part) {
                    all.extend_from_slice(&part[..k]);
                    if k == 0 || all.ends_with(b"0\r\n\r\n") {
                        break;
                    }
                }
                all
            };
            let s = SideScreen::start(false);
            let t = Instant::now();
            while !s.status().connected && t.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(100));
            }
            let settle = || std::thread::sleep(Duration::from_millis(1200));
            settle();
            let a = shot();
            s.set_fast(true);
            settle();
            let b = shot();
            s.set_fast(false);
            settle();
            let c = shot();
            let diff = |x: &[u8], y: &[u8]| x.iter().zip(y).filter(|(p, q)| p != q).count() * 100 / x.len().max(1);
            println!("截圖 {} bytes；畫質→速度 差 {}%，速度→畫質 差 {}%，兩次畫質 差 {}%", a.len(), diff(&a, &b), diff(&b, &c), diff(&a, &c));
            assert!(diff(&a, &b) > diff(&a, &c) && diff(&b, &c) > diff(&a, &c));
        }

        /// 電腦端各步驟耗時（不需要板子）
        #[test]
        #[ignore = "需要桌面"]
        fn side_stages() {
            let (r, _) = pick_source(&monitors()).unwrap();
            let mut c = ScreenCapturer::new(r).unwrap();
            let cur = CursorPainter::new().unwrap();
            let mut t = [Duration::ZERO; 5];
            let (mut prev, mut changed, n) = (Vec::new(), 0u32, 60u32);
            for _ in 0..n {
                let a = Instant::now();
                let mut pix = c.grab().unwrap().bgra.clone();
                let b = Instant::now();
                cur.paint(&mut pix, r);
                let d = Instant::now();
                let diff = pix != prev;
                let e = Instant::now();
                let rgb = fit_rgb(&pix, r.width, r.height);
                let f = Instant::now();
                encode_frame(&rgb, jpeg_encoder::ColorType::Rgb, false).unwrap();
                for (s, v) in t.iter_mut().zip([b - a, d - b, e - d, f - e, f.elapsed()]) {
                    *s += v;
                }
                changed += diff as u32;
                prev = pix;
            }
            let ms = t.map(|d| (d.as_secs_f64() * 1e4 / n as f64).round() / 10.0);
            println!("{}：擷取/指標/比對/縮放/壓縮 {ms:?} ms，{changed}/{n} 格有變", c.backend_label());
        }

        /// 連續送每格都不同的圖，量整條路的上限；最後留一張色塊圖給截圖比對
        #[test]
        #[ignore = "需要 S31 開著"]
        fn side_bench() {
            let ip = find_board().expect("找不到 S31");
            let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip, PORT), Duration::from_secs(3)).unwrap();
            s.set_nodelay(true).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut shot = crate::vision::capture_rect_bgra(0, 0, W, H).unwrap();
            let t = Instant::now();
            let n = 620u32;
            let (mut enc, mut bytes) = (Duration::ZERO, 0usize);
            let mut b = [0u8; 8];
            for i in 1..=n {
                let x = (i as usize * 13) % (W as usize - 80);
                for y in 200..280usize {
                    let o = (y * W as usize + x) * 4;
                    shot[o..o + 320].iter_mut().for_each(|v| *v ^= 0xFF);
                }
                let e = Instant::now();
                let j = encode_frame(&shot, jpeg_encoder::ColorType::Bgra, false).unwrap();
                enc += e.elapsed();
                bytes += j.len();
                s.write_all(&frame_head(j.len() as u32, i, false, false)).unwrap();
                s.write_all(&j).unwrap();
                if i > IN_FLIGHT {
                    s.read_exact(&mut b).unwrap();
                }
            }
            for _ in 0..IN_FLIGHT {
                s.read_exact(&mut b).unwrap();
            }
            let d = t.elapsed().as_secs_f64();
            println!("{:.1} 格/秒 {:.1} Mbps 每格 {} KB 壓縮 {:.1} ms", n as f64 / d, bytes as f64 * 8.0 / d / 1e6, bytes / n as usize / 1024, enc.as_secs_f64() * 1000.0 / n as f64);
            // 左到右：紅 綠 藍 白 黑 黃 青 紫
            let c = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255], [0, 0, 0], [0, 255, 255], [255, 255, 0], [255, 0, 255]];
            let bars: Vec<u8> = (0..W * H).flat_map(|i| { let p = c[(i % W / 128) as usize]; [p[0], p[1], p[2], 255] }).collect();
            let j = encode_frame(&bars, jpeg_encoder::ColorType::Bgra, false).unwrap();
            s.write_all(&frame_head(j.len() as u32, n + 1, false, false)).unwrap();
            s.write_all(&j).unwrap();
            s.read_exact(&mut b).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            if let Ok(p) = std::env::var("SIDE_SHOT") {
                let mut h = TcpStream::connect((ip, 80)).unwrap();
                h.write_all(b"GET /screen.bmp HTTP/1.0\r\n\r\n").unwrap();
                h.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut all = Vec::new();
                let mut part = [0u8; 8192];
                // 讀截圖時要繼續保持連線，不然板子會切回狀態頁
                while let Ok(k) = h.read(&mut part) {
                    if k == 0 { break; }
                    all.extend_from_slice(&part[..k]);
                    let _ = s.write_all(&frame_head(0, n + 1, false, false));
                }
                std::fs::write(p, all).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_extended_then_mirrors_primary() {
        let r = |left, width, height| Rect { left, top: 0, width, height };
        let main = (r(0, 1920, 1080), true);
        assert_eq!(pick_source(&[main]), Some((main.0, false)));
        assert_eq!(pick_source(&[main, (r(1920, 1280, 720), false)]), Some((main.0, false)));
        assert_eq!(pick_source(&[main, (r(1920, W, H), false)]), Some((r(1920, W, H), true)));
        assert_eq!(pick_source(&[]), None);
    }

    #[test]
    fn fits_with_black_bars() {
        // 1920×1080 → 1024×576，上下各 12 行黑
        let out = fit_rgb(&vec![200u8; 1920 * 1080 * 4], 1920, 1080);
        let px = |x: usize, y: usize| out[(y * W as usize + x) * 3];
        assert_eq!((px(512, 11), px(512, 12), px(512, 587), px(512, 588)), (0, 200, 200, 0));
        // 直向螢幕：左右補黑
        let out = fit_rgb(&vec![200u8; 600 * 1200 * 4], 600, 1200);
        assert_eq!(out.len(), (W * H * 3) as usize);
        assert_eq!(out[0], 0);
    }

    #[test]
    fn ycc_uses_limited_range() {
        // BGRA：黑、白、紅
        assert_eq!(to_ycc(&[0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 255, 255], false), [16, 128, 128, 235, 128, 128, 81, 90, 240]);
        assert_eq!(to_ycc(&[255, 0, 0], true), [81, 90, 240]);
    }

    #[test]
    fn strips_join_into_one_jpeg() {
        let pix: Vec<u8> = (0..W * H).flat_map(|i| [(i % 251) as u8, (i / W % 256) as u8, 90, 255]).collect();
        let j = encode(&pix, jpeg_encoder::ColorType::Bgra).unwrap();
        let (sof, scan) = scan_start(&j).unwrap();
        assert_eq!(u16::from_be_bytes([j[sof + 5], j[sof + 6]]), H as u16);
        let marks: Vec<u8> = j[scan..].windows(2).filter(|w| w[0] == 0xFF && w[1] != 0).map(|w| w[1]).collect();
        assert_eq!(marks, [0xD0, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD9]);
        if let Ok(p) = std::env::var("SIDE_JPG") {
            std::fs::write(p, &j).unwrap();
        }
        assert!(encode(&pix[4..], jpeg_encoder::ColorType::Bgra).is_none());
    }

    #[test]
    fn slices_cover_the_frame() {
        let pix: Vec<u8> = (0..W * H).flat_map(|i| [(i % 251) as u8, (i / W % 256) as u8, 90, 255]).collect();
        let f = encode_frame(&pix, jpeg_encoder::ColorType::Bgra, false).unwrap();
        let (mut at, mut rows) = (0, Vec::new());
        while at < f.len() {
            let n = u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
            let j = &f[at + 16..at + 16 + n];
            assert!(j.starts_with(&[0xFF, 0xD8]) && j.ends_with(&[0xFF, 0xD9]));
            let (sof, _) = scan_start(j).unwrap();
            rows.push(u16::from_be_bytes([j[sof + 5], j[sof + 6]]));
            at += (16 + n).next_multiple_of(16);
        }
        assert_eq!((at, rows.len(), rows[0], rows[24]), (f.len(), 25, 24, 24));
        assert_eq!(rows.iter().sum::<u16>(), H as u16);
    }

    #[test]
    fn head_layout() {
        let h = frame_head(0x0102, 7, true, false);
        assert_eq!(&h[..4], b"S31F");
        assert_eq!((h[4], h[5], h[8], h[12]), (2, 1, 7, 5));
        assert_eq!(frame_head(0, 0, false, true)[12], 0);
    }
}
