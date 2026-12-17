//! 遊戲畫面的 H.264 影片串流（`gview:4`）：每支手機一個編碼器，連續擷取魔獸視窗、縮到寬 960，
//! 用 OpenH264 壓成影片格送出。比 JPEG 一張張送流量少、張數多（每秒 5~30 格）。
//!
//! - 每 2 秒一個關鍵格；手機掉包時送 `gview:5`，下一格立刻補關鍵格
//! - 魔獸視窗大小改變時重建編碼器（新的關鍵格帶新的 SPS）
//! - 封包格式與 JPEG 相同，種類 3，見 [`crate::game_view`]；旗標 bit0 關鍵格、bit1 內顯編碼、bit2 DXGI 截圖
//! - 優先用 [`crate::hw_video`]（DXGI＋內顯 Quick Sync，全程在顯示卡上）；建不起來（例如筆電上蓋闔上、
//!   螢幕關閉時 DXGI 會被拒）就用這裡的擷取執行緒＋OpenH264，每 10 秒再試一次內顯

use crate::game_view::{downscale, meta, packets};
use crate::vision::{Rect, ScreenCapturer};
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, RateControlMode, UsageType,
};
use openh264::formats::{BgraSliceU8, RgbSliceU8, YUVBuffer};
use openh264::OpenH264API;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_W: i32 = 960;
const KIND_VIDEO: u8 = 3;

/// 擷取執行緒抓好、已縮小的一格
struct Captured {
    src: Rect,
    w: i32,
    h: i32,
    /// 像素：bgra 為 true 時是 BGRA（GDI），否則 RGB
    pix: Vec<u8>,
    bgra: bool,
}

/// 串流執行緒與擷取執行緒共用
struct Shared {
    src: Mutex<Option<Rect>>,
    latest: Mutex<Option<Captured>>,
    interval_ms: AtomicU32,
    stop: AtomicBool,
    backend: Mutex<String>,
}

/// 一支手機的影片串流：擷取在自己的執行緒上連續進行，編碼在串流執行緒上，兩邊不互等
pub struct VideoSession {
    pub addr: SocketAddr,
    enc: Option<(Encoder, i32, i32, u8, u16)>,
    shared: Arc<Shared>,
    seq: u32,
    want_key: bool,
    #[cfg(windows)]
    hw: Option<crate::hw_video::HwEncoder>,
    hw_retry_at: Instant,
    hw_next_due: Instant,
    /// 目前內顯路徑是視窗擷取（否則 DXGI）
    hw_wgc: bool,
    /// 內顯路徑的輸出寬度（手機「高畫質」用 1280）
    pub max_w: i32,
    /// DXGI 不能用時：GDI 截圖上傳給內顯編碼
    #[cfg(windows)]
    hw_up: Option<crate::hw_video::HwEncoder>,
    hw_up_retry_at: Instant,
}

const FLAG_KEY: u8 = 1;
const FLAG_HW: u8 = 2;
const FLAG_DXGI: u8 = 4;
/// 視窗擷取（舊版 App 只看 FLAG_DXGI，會顯示成 DXGI）
const FLAG_WGC: u8 = 8;

impl Drop for VideoSession {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        crate::hw_video::keep_display_on(false);
    }
}

impl VideoSession {
    pub fn new(addr: SocketAddr) -> Self {
        let shared = Arc::new(Shared {
            src: Mutex::new(None),
            latest: Mutex::new(None),
            interval_ms: AtomicU32::new(50),
            stop: AtomicBool::new(false),
            backend: Mutex::new(String::new()),
        });
        let sh = shared.clone();
        let _ = thread::Builder::new().name("game-video-cap".to_owned()).spawn(move || capture_loop(sh));
        let now = Instant::now();
        Self {
            addr,
            enc: None,
            shared,
            seq: 0,
            want_key: true,
            #[cfg(windows)]
            hw: None,
            hw_retry_at: now,
            hw_next_due: now,
            hw_wgc: false,
            max_w: MAX_W,
            #[cfg(windows)]
            hw_up: None,
            hw_up_retry_at: now,
        }
    }

    /// 手機掉包：下一格送關鍵格
    pub fn request_key(&mut self) {
        self.want_key = true;
    }

    /// 目前用的擷取方式（診斷用）
    pub fn backend(&self) -> String {
        self.shared.backend.lock().map(|b| b.clone()).unwrap_or_default()
    }

    /// 編碼擷取執行緒最新抓到的一格；回傳要送出的封包（還沒有新畫面或編碼器略過這格時是空的）
    pub fn frame(&mut self, src: Rect, fps: u8, kbps: u16) -> Vec<Vec<u8>> {
        #[cfg(windows)]
        if let Some(p) = self.frame_hw(src, fps, kbps) {
            return p;
        }
        if let Ok(mut s) = self.shared.src.lock() {
            *s = Some(src);
        }
        self.shared.interval_ms.store(1000 / fps.max(1) as u32, Ordering::Relaxed);
        let Some(c) = self.shared.latest.lock().ok().and_then(|mut l| l.take()) else { return Vec::new() };
        let (w, h) = (c.w, c.h);
        if w < 16 || h < 16 {
            return Vec::new();
        }
        #[cfg(windows)]
        if c.bgra {
            if let Some(p) = self.frame_upload(&c, fps, kbps) {
                return p;
            }
        }
        let need_new = !matches!(&self.enc, Some((_, ew, eh, ef, ek)) if *ew == w && *eh == h && *ef == fps && *ek == kbps);
        if need_new {
            match new_encoder(fps, kbps) {
                Ok(e) => self.enc = Some((e, w, h, fps, kbps)),
                Err(_) => {
                    self.enc = None;
                    return Vec::new();
                }
            }
            self.want_key = true;
        }
        let Some((enc, ..)) = self.enc.as_mut() else { return Vec::new() };
        if self.want_key {
            enc.force_intra_frame();
            self.want_key = false;
        }
        let dims = (w as usize, h as usize);
        let yuv = if c.bgra {
            YUVBuffer::from_rgb8_source(BgraSliceU8::new(&c.pix, dims))
        } else {
            YUVBuffer::from_rgb8_source(RgbSliceU8::new(&c.pix, dims))
        };
        let Ok(bs) = enc.encode(&yuv) else {
            self.want_key = true;
            return Vec::new();
        };
        let key = matches!(bs.frame_type(), FrameType::IDR | FrameType::I);
        let data = bs.to_vec();
        if data.is_empty() || matches!(bs.frame_type(), FrameType::Skip | FrameType::Invalid) {
            return Vec::new();
        }
        let dxgi = self.backend().starts_with("DXGI");
        self.pack(c.src, w, h, &data, if key { FLAG_KEY } else { 0 } | if dxgi { FLAG_DXGI } else { 0 })
    }

    fn pack(&mut self, src: Rect, w: i32, h: i32, data: &[u8], flags: u8) -> Vec<Vec<u8>> {
        self.seq = self.seq.wrapping_add(1);
        let mut head = meta(src, w, h);
        head.push(flags);
        packets(KIND_VIDEO, self.seq, &head, data)
    }

    /// GDI 截圖＋內顯編碼；回傳 None 表示這次改走軟體編碼
    #[cfg(windows)]
    fn frame_upload(&mut self, c: &Captured, fps: u8, kbps: u16) -> Option<Vec<Vec<u8>>> {
        use crate::hw_video::HwEncoder;
        let now = Instant::now();
        if matches!(&self.hw_up, Some(e) if e.w != c.w || e.h != c.h || e.fps != fps || e.kbps != kbps) {
            self.hw_up = None;
        }
        if self.hw_up.is_none() {
            if now < self.hw_up_retry_at {
                return None;
            }
            match HwEncoder::uploader(c.w, c.h, fps, kbps) {
                Ok(e) => {
                    self.hw_up = Some(e);
                    self.want_key = true;
                }
                Err(_) => {
                    self.hw_up_retry_at = now + Duration::from_secs(30);
                    return None;
                }
            }
        }
        let key = std::mem::take(&mut self.want_key);
        let enc = self.hw_up.as_mut()?;
        match enc.encode_bgra(c.pix.clone(), key) {
            Ok(frames) => {
                let mut out = Vec::new();
                for f in frames {
                    let flags = FLAG_HW | if f.key { FLAG_KEY } else { 0 };
                    out.extend(self.pack(c.src, c.w, c.h, &f.data, flags));
                }
                Some(out)
            }
            Err(_) => {
                self.hw_up = None;
                self.want_key = true;
                self.hw_up_retry_at = now + Duration::from_secs(10);
                None
            }
        }
    }

    /// 內顯路徑；回傳 None 表示這次改走軟體編碼
    #[cfg(windows)]
    fn frame_hw(&mut self, src: Rect, fps: u8, kbps: u16) -> Option<Vec<Vec<u8>>> {
        use crate::hw_video::{keep_display_on, HwEncoder};
        let now = Instant::now();
        keep_display_on(true);
        let (w, h) = scaled_size_to(src, self.max_w);
        if matches!(&self.hw, Some(e) if e.src != src || e.fps != fps || e.kbps != kbps || e.w != w || e.h != h) {
            self.hw = None;
        }
        if self.hw.is_none() {
            if now < self.hw_retry_at {
                return None;
            }
            // 先試直接擷取魔獸視窗（上蓋闔上也行），再試 DXGI 桌面截圖
            let made = crate::wgc::wow_hwnd()
                .ok_or_else(|| "魔獸沒開".to_owned())
                .and_then(|wnd| HwEncoder::window(wnd, src, w, h, fps, kbps))
                .map(|e| (e, true))
                .or_else(|_| HwEncoder::new(src, w, h, fps, kbps).map(|e| (e, false)));
            match made {
                Ok((e, wgc)) => {
                    self.hw_wgc = wgc;
                    if let Ok(mut b) = self.shared.backend.lock() {
                        *b = format!("{}＋{}", if wgc { "視窗擷取" } else { "DXGI" }, e.name);
                    }
                    self.hw = Some(e);
                    self.hw_up = None;
                    self.want_key = true;
                    self.hw_next_due = now;
                    // 擷取執行緒暫停，免得兩邊都在截圖
                    if let Ok(mut s) = self.shared.src.lock() {
                        *s = None;
                    }
                }
                Err(msg) => {
                    if let Ok(mut b) = self.shared.backend.lock() {
                        if !b.starts_with("GDI") && !b.starts_with("DXGI") {
                            *b = format!("內顯無法使用：{msg}");
                        }
                    }
                    self.hw_retry_at = now + Duration::from_secs(10);
                    return None;
                }
            }
        }
        if now < self.hw_next_due {
            return Some(Vec::new());
        }
        let interval = Duration::from_millis(1000 / fps.max(1) as u64);
        // 落後太多就從現在重新起算，不要連發補格
        self.hw_next_due = (self.hw_next_due + interval).max(now);
        let key = std::mem::take(&mut self.want_key);
        let enc = self.hw.as_mut()?;
        match enc.encode(key) {
            Ok(frames) => {
                let mut out = Vec::new();
                for f in frames {
                    let flags = FLAG_HW | FLAG_DXGI | if self.hw_wgc { FLAG_WGC } else { 0 } | if f.key { FLAG_KEY } else { 0 };
                    out.extend(self.pack(src, w, h, &f.data, flags));
                }
                Some(out)
            }
            Err(_) => {
                // 例如上蓋闔上、螢幕關掉：退回軟體編碼，3 秒後再試
                self.hw = None;
                self.want_key = true;
                self.hw_retry_at = now + Duration::from_secs(3);
                None
            }
        }
    }
}

/// 縮小後的偶數寬高（H.264 4:2:0 需要）
fn scaled_size(src: Rect) -> (i32, i32) {
    scaled_size_to(src, MAX_W)
}

fn scaled_size_to(src: Rect, max_w: i32) -> (i32, i32) {
    let w = max_w.min(src.width).max(2);
    let h = ((src.height as i64 * w as i64) / src.width.max(1) as i64) as i32;
    (w & !1, h.max(2) & !1)
}

/// 擷取方式：DXGI（快，截全尺寸再縮）或 GDI 截圖時順便縮小（DXGI 不能用時）
enum Grabber {
    Dxgi(ScreenCapturer),
    #[cfg(windows)]
    Gdi(scaled::ScaledGrabber),
}

impl Grabber {
    fn open(src: Rect, backend: &Mutex<String>) -> Option<Self> {
        let set = |s: String| {
            if let Ok(mut b) = backend.lock() {
                *b = s;
            }
        };
        if let Ok(c) = ScreenCapturer::new(src) {
            if c.backend_label().starts_with("DXGI") {
                set(c.backend_label().to_owned());
                return Some(Self::Dxgi(c));
            }
            set(c.backend_label().to_owned());
        }
        #[cfg(windows)]
        {
            let (w, h) = scaled_size(src);
            if let Some(g) = scaled::ScaledGrabber::new(src, w, h, false) {
                set(format!("GDI StretchBlt {w}×{h}"));
                return Some(Self::Gdi(g));
            }
        }
        None
    }

    fn grab(&mut self, src: Rect) -> Option<Captured> {
        match self {
            Self::Dxgi(c) => {
                let f = c.grab().ok()?;
                if f.bgra.len() < (src.width * src.height * 4) as usize {
                    return None;
                }
                let (w, h, rgb) = downscale(&f.bgra, src.width, src.height, MAX_W);
                let (w, h, rgb) = crop_even(w, h, rgb);
                Some(Captured { src, w, h, pix: rgb, bgra: false })
            }
            #[cfg(windows)]
            Self::Gdi(g) => {
                let pix = g.grab()?;
                Some(Captured { src, w: g.w, h: g.h, pix, bgra: true })
            }
        }
    }
}

fn capture_loop(sh: Arc<Shared>) {
    let mut grabber: Option<(Grabber, Rect)> = None;
    let mut fails = 0u32;
    while !sh.stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let src = sh.src.lock().ok().and_then(|s| *s);
        if let Some(src) = src {
            if !matches!(&grabber, Some((_, r)) if *r == src) {
                grabber = Grabber::open(src, &sh.backend).map(|g| (g, src));
            }
            match grabber.as_mut().and_then(|(g, _)| g.grab(src)) {
                Some(c) => {
                    fails = 0;
                    if let Ok(mut l) = sh.latest.lock() {
                        *l = Some(c);
                    }
                }
                None => {
                    fails += 1;
                    if fails > 3 {
                        grabber = None;
                        fails = 0;
                    }
                }
            }
        }
        let interval = Duration::from_millis(sh.interval_ms.load(Ordering::Relaxed).max(10) as u64);
        if let Some(rest) = interval.checked_sub(started.elapsed()) {
            thread::sleep(rest);
        }
    }
}

fn new_encoder(fps: u8, kbps: u16) -> Result<Encoder, openh264::Error> {
    let cfg = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(kbps as u32 * 1000))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .intra_frame_period(IntraFramePeriod::from_num_frames(fps as u32 * 2))
        .complexity(Complexity::Low)
        .skip_frames(true)
        .num_threads(2);
    Encoder::with_api_config(OpenH264API::from_source(), cfg)
}

/// H.264 的 4:2:0 需要偶數寬高：多出的一行／一列直接裁掉
pub fn crop_even(w: i32, h: i32, rgb: Vec<u8>) -> (i32, i32, Vec<u8>) {
    let (nw, nh) = (w & !1, h & !1);
    if nw == w && nh == h {
        return (w, h, rgb);
    }
    let mut out = Vec::with_capacity((nw * nh * 3) as usize);
    for y in 0..nh {
        let row = (y * w * 3) as usize;
        out.extend_from_slice(&rgb[row..row + (nw * 3) as usize]);
    }
    (nw, nh, out)
}

/// 截圖同時縮小（GDI StretchBlt）：一步拿到寬 ≤ 960 的 RGB，比先截全尺寸再縮快很多
#[cfg(windows)]
pub mod scaled {
    use crate::vision::Rect;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
        SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, COLORONCOLOR,
        DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC, HGDIOBJ, SRCCOPY, STRETCH_BLT_MODE,
    };

    pub struct ScaledGrabber {
        pub src: Rect,
        pub w: i32,
        pub h: i32,
        screen: HDC,
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bgra: Vec<u8>,
        mode: STRETCH_BLT_MODE,
    }

    // GDI 物件只在擁有它的串流執行緒上使用
    unsafe impl Send for ScaledGrabber {}

    impl ScaledGrabber {
        pub fn new(src: Rect, w: i32, h: i32, smooth: bool) -> Option<Self> {
            unsafe {
                let screen = GetDC(None);
                if screen.is_invalid() {
                    return None;
                }
                let mem = CreateCompatibleDC(screen);
                let bmp = CreateCompatibleBitmap(screen, w, h);
                if mem.is_invalid() || bmp.is_invalid() {
                    let _ = DeleteDC(mem);
                    let _ = ReleaseDC(None, screen);
                    return None;
                }
                let old = SelectObject(mem, bmp);
                let mode = if smooth { HALFTONE } else { COLORONCOLOR };
                SetStretchBltMode(mem, mode);
                Some(Self { src, w, h, screen, mem, bmp, old, bgra: vec![0; (w * h * 4) as usize], mode })
            }
        }

        /// 回傳縮好的 BGRA（w×h×4）
        pub fn grab(&mut self) -> Option<Vec<u8>> {
            unsafe {
                SetStretchBltMode(self.mem, self.mode);
                let s = self.src;
                StretchBlt(self.mem, 0, 0, self.w, self.h, self.screen, s.left, s.top, s.width, s.height, SRCCOPY)
                    .ok()
                    .ok()?;
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let lines = GetDIBits(
                    self.mem,
                    self.bmp,
                    0,
                    self.h as u32,
                    Some(self.bgra.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                if lines <= 0 {
                    return None;
                }
            }
            Some(self.bgra.clone())
        }
    }

    impl Drop for ScaledGrabber {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem, self.old);
                let _ = DeleteObject(self.bmp);
                let _ = DeleteDC(self.mem);
                let _ = ReleaseDC(None, self.screen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_even_drops_odd_edges() {
        let rgb: Vec<u8> = (0..(3 * 3 * 3)).map(|i| i as u8).collect();
        let (w, h, out) = crop_even(3, 3, rgb);
        assert_eq!((w, h), (2, 2));
        assert_eq!(out, vec![0, 1, 2, 3, 4, 5, 9, 10, 11, 12, 13, 14]);
    }

    /// 實機測試：連續截主螢幕 60 格量速度與流量（cargo test --release video_smoke -- --ignored --nocapture）
    #[test]
    #[ignore]
    fn video_smoke() {
        // 主控台（winit）有開高 DPI 感知，測試也要開，座標才會是實體像素
        let (sw, sh) = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SetProcessDPIAware, SM_CXSCREEN, SM_CYSCREEN};
            let _ = SetProcessDPIAware();
            (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
        };
        let src = Rect { left: 0, top: 0, width: sw, height: sh };
        let mut v = VideoSession::new("127.0.0.1:9".parse().unwrap());
        let t = std::time::Instant::now();
        let (mut bytes, mut frames, mut hw_frames, mut wgc_frames) = (0usize, 0usize, 0usize, 0usize);
        // 照串流執行緒的節奏：每 33 ms 問一次（每秒 30 格）
        while t.elapsed() < Duration::from_secs(3) {
            let ps = v.frame(src, 30, 2500);
            if !ps.is_empty() {
                frames += 1;
                if ps[0][12 + 20] & FLAG_HW != 0 {
                    hw_frames += 1;
                }
                if ps[0][12 + 20] & FLAG_WGC != 0 {
                    wgc_frames += 1;
                }
            }
            bytes += ps.iter().map(|p| p.len()).sum::<usize>();
            thread::sleep(Duration::from_millis(33));
        }
        let el = t.elapsed();
        println!("3 秒 → {frames} 格（每秒 {:.1} 格，其中內顯編碼 {hw_frames} 格、視窗擷取 {wgc_frames} 格），{} KB，擷取：{}", frames as f64 / el.as_secs_f64(), bytes / 1024, v.backend());
        assert!(frames > 0);
        // 分段計時
        let mut cap = ScreenCapturer::new(src).unwrap();
        let mut enc = new_encoder(20, 1500).unwrap();
        let (mut t1, mut t2, mut t3, mut t4) = (0f64, 0f64, 0f64, 0f64);
        for _ in 0..20 {
            let a = std::time::Instant::now();
            let bgra = cap.grab().unwrap().bgra.clone();
            let b = std::time::Instant::now();
            let (w, h, rgb) = downscale(&bgra, src.width, src.height, MAX_W);
            let (w, h, rgb) = crop_even(w, h, rgb);
            let c = std::time::Instant::now();
            let yuv = YUVBuffer::from_rgb8_source(RgbSliceU8::new(&rgb, (w as usize, h as usize)));
            let d = std::time::Instant::now();
            let _ = enc.encode(&yuv).unwrap().to_vec();
            let e = std::time::Instant::now();
            t1 += (b - a).as_secs_f64();
            t2 += (c - b).as_secs_f64();
            t3 += (d - c).as_secs_f64();
            t4 += (e - d).as_secs_f64();
        }
        for smooth in [false, true] {
            let nw = MAX_W.min(src.width) & !1;
            let nh = (src.height * nw / src.width) & !1;
            let mut g = scaled::ScaledGrabber::new(src, nw, nh, smooth).unwrap();
            let a = std::time::Instant::now();
            for _ in 0..20 {
                g.grab().unwrap();
            }
            println!("StretchBlt {} 截圖＋縮圖每格 {:.1} ms（{}×{} → {nw}×{nh}）",
                if smooth { "HALFTONE" } else { "COLORONCOLOR" }, a.elapsed().as_secs_f64() * 50.0, src.width, src.height);
        }
        println!("每格平均 截圖 {:.1} ms · 縮圖 {:.1} ms · 轉 YUV {:.1} ms · 編碼 {:.1} ms · 後端 {}",
            t1 * 50.0, t2 * 50.0, t3 * 50.0, t4 * 50.0, cap.backend_label());
    }

    #[test]
    fn encodes_keyframe_with_sps() {
        let (w, h) = (320usize, 176usize);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i % 251) as u8).collect();
        let mut enc = new_encoder(20, 1000).expect("encoder");
        let yuv = YUVBuffer::from_rgb8_source(RgbSliceU8::new(&rgb, (w, h)));
        let bs = enc.encode(&yuv).expect("encode");
        assert!(matches!(bs.frame_type(), FrameType::IDR | FrameType::I));
        let data = bs.to_vec();
        // Annex-B 起始碼，第一個 NAL 是 SPS（類型 7）
        assert_eq!(&data[..4], &[0, 0, 0, 1]);
        assert_eq!(data[4] & 0x1F, 7);
    }
}
