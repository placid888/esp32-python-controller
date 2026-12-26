//! 把電腦畫面送到 S31 開機板的 7 吋螢幕（esp32-s31-waker，1024×600），當成副屏。
//!
//! - 來源：有 1024×600 的延伸螢幕（虛擬螢幕）就用它，1:1 最清楚；沒有就把主螢幕等比例縮小鏡像
//! - 傳輸：USB（side_usb.rs）或 TCP 8893，預設有 USB 就用 USB。JPEG，格式見板子的 pc_screen.h；只在畫面有變時送，最多兩格在路上，慢了就自動降格數
//! - 電腦 5 分鐘沒人操作時通知板子可以進螢幕保護，避免固定畫面殘影

use crate::side_turn;
use crate::vision::Rect;
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const W: i32 = 1024;
pub const H: i32 = 600;
const PORT: u16 = 8893;
const SOUND_PORT: u16 = 8894;
const IDLE_MS: u32 = 5 * 60 * 1000;
/// 抓得比板子能顯示的（面板每秒更新約 40 次）快一點，板子一空下來就有新畫面；實際速度由回覆控制
const FRAME_GAP: Duration = Duration::from_millis(20);
const IN_FLIGHT: u32 = 2;
/// 文字副屏要清楚：品質高一點，區域網路負擔得起
const STD: Tune = Tune { quality: 85, full: false };
/// USB 高畫質：彩色細字清楚很多，USB 上速度不變；Wi-Fi 會慢三成所以不用
const HIGH: Tune = Tune { quality: 90, full: true };
/// 雜訊般的畫面用高畫質會超過板子一格的上限，改用這個
const LOW: Tune = Tune { quality: 60, full: false };
/// 板子一格最多收這麼多（韌體 pc_screen.c 的 MAX_JPEG）
const MAX_FRAME: usize = 768 * 1024;

/// 壓縮設定
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tune {
    quality: u8,
    /// 每個像素都留自己的顏色（4:4:4），不然左右兩個像素共用（4:2:2）
    full: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub connected: bool,
    pub text: String,
}

/// 副屏走哪一條；數字與韌體 pc_link_t 相同
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum LinkPref {
    /// 有 USB 就用，沒有才用 Wi-Fi
    #[default]
    Auto = 1,
    Usb = 2,
    Wifi = 3,
}

impl LinkPref {
    pub fn from_id(s: &str) -> Self {
        match s {
            "usb" => Self::Usb,
            "wifi" => Self::Wifi,
            _ => Self::Auto,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Usb => "usb",
            Self::Wifi => "wifi",
        }
    }

    fn from_code(v: u8) -> Option<Self> {
        [Self::Auto, Self::Usb, Self::Wifi].into_iter().find(|l| *l as u8 == v)
    }
}

/// 連線中可以隨時改的選項
struct Opts {
    /// LinkPref；在 S31 上點選時也會改這裡
    link: AtomicU8,
    /// 上次 USB 連不上的時間
    usb_bad: Mutex<Option<std::time::Instant>>,
    /// 速度優先：板子不做抖色
    fast: AtomicBool,
    /// 走 USB 且畫質優先時，用高畫質壓縮
    high: AtomicBool,
    /// 點 S31 螢幕等於在電腦上觸控
    touch: AtomicBool,
    /// 電腦聲音從 S31 播出的音量 0~100；-1＝不送
    sound: AtomicI16,
}

impl Opts {
    fn link(&self) -> LinkPref {
        LinkPref::from_code(self.link.load(Ordering::Relaxed)).unwrap_or_default()
    }

    /// 板子上點選的（0＝沒有）
    fn take_wish(&self, code: u8) {
        if let Some(l) = LinkPref::from_code(code) {
            self.link.store(l as u8, Ordering::Relaxed);
        }
    }

    fn note_usb(&self, bad: Option<std::time::Instant>) {
        if let Ok(mut l) = self.usb_bad.lock() {
            *l = bad;
        }
    }

    /// （速度優先, 壓縮設定）；走 Wi-Fi 時沒有高畫質
    fn tune(&self, usb: bool) -> (bool, Tune) {
        let fast = self.fast.load(Ordering::Relaxed);
        (fast, if usb && !fast && self.high.load(Ordering::Relaxed) { HIGH } else { STD })
    }

    /// 這個連線還該不該用下去
    fn fits(&self, usb: bool) -> bool {
        self.link() != if usb { LinkPref::Wifi } else { LinkPref::Usb }
    }
}

/// 開著就持續找板子、連線、送畫面；丟掉時執行緒自己結束
pub struct SideScreen {
    stop: Arc<AtomicBool>,
    opts: Arc<Opts>,
    status: Arc<Mutex<Status>>,
}

impl SideScreen {
    pub fn start(fast: bool, high: bool, touch: bool, sound: Option<u8>, link: LinkPref) -> Self {
        let opts = Arc::new(Opts { link: AtomicU8::new(link as u8), usb_bad: Mutex::new(None), fast: AtomicBool::new(fast), high: AtomicBool::new(high), touch: AtomicBool::new(touch), sound: AtomicI16::new(sound_code(sound)) });
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status { connected: false, text: "尋找 S31…".to_owned() }));
        #[cfg(windows)]
        {
            let (st, s, o) = (stop.clone(), status.clone(), opts.clone());
            let _ = std::thread::Builder::new().name("side-screen".to_owned()).spawn(move || worker::run(&st, &s, &o));
        }
        Self { stop, opts, status }
    }

    /// 連線中也可以切換，下一格就生效
    pub fn set_fast(&self, fast: bool) {
        self.opts.fast.store(fast, Ordering::Relaxed);
    }

    /// USB 高畫質，下一格就生效
    pub fn set_high(&self, high: bool) {
        self.opts.high.store(high, Ordering::Relaxed);
    }

    pub fn set_touch(&self, touch: bool) {
        self.opts.touch.store(touch, Ordering::Relaxed);
    }

    /// 電腦聲音從 S31 播出的音量；None＝不送
    pub fn set_sound(&self, sound: Option<u8>) {
        self.opts.sound.store(sound_code(sound), Ordering::Relaxed);
    }

    /// 換傳輸方式，連線中會馬上改接
    pub fn set_link(&self, link: LinkPref) {
        self.opts.link.store(link as u8, Ordering::Relaxed);
    }

    /// 目前的設定；和自己存的不同，代表使用者在 S31 上點選了
    pub fn link(&self) -> LinkPref {
        self.opts.link()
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
fn frame_head(len: u32, seq: u32, idle: bool, fast: bool, touch: bool, link: u8) -> [u8; 16] {
    let mut h = [0u8; 16];
    h[..4].copy_from_slice(b"S31F");
    h[4..8].copy_from_slice(&len.to_le_bytes());
    h[8..12].copy_from_slice(&seq.to_le_bytes());
    h[12] = idle as u8 | (!fast as u8) << 2 | (touch as u8) << 3 | link << 4;
    h
}

fn sound_code(v: Option<u8>) -> i16 {
    v.map_or(-1, |v| v.min(100) as i16)
}

/// 一包聲音（格式見韌體 pc_audio.h），最多 960 個取樣
fn sound_packet(mono: &[i16], volume: u8) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + mono.len() * 2);
    p.extend_from_slice(b"S31P");
    p.extend_from_slice(&(mono.len() as u16).to_le_bytes());
    p.extend_from_slice(&(volume.min(100) as u16).to_le_bytes());
    p.extend(mono.iter().flat_map(|v| v.to_le_bytes()));
    p
}

/// 立體聲 → 單聲道（板子只有一個喇叭）
fn to_mono(stereo: &[i16]) -> Vec<i16> {
    stereo.as_chunks::<2>().0.iter().map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect()
}

/// 板子回傳的觸控：(X, Y, 按著)
fn parse_touch(v: u32) -> (i32, i32, bool) {
    ((v & 0xFFF) as i32, (v >> 12 & 0xFFF) as i32, v >> 31 != 0)
}

/// 板子座標 → 電腦桌面座標，是 fit_rgb 的反向。第二項：是否點在畫面內（鏡像時旁邊有黑邊）
fn to_desktop(x: i32, y: i32, r: Rect) -> ((i32, i32), bool) {
    let (w, h) = (r.width.max(1) as i64, r.height.max(1) as i64);
    let nw = (W as i64).min(H as i64 * w / h).max(1);
    let nh = (h * nw / w).clamp(1, H as i64);
    let (px, py) = (x as i64 - (W as i64 - nw) / 2, y as i64 - (H as i64 - nh) / 2);
    let inside = (0..nw).contains(&px) && (0..nh).contains(&py);
    let (px, py) = (px.clamp(0, nw - 1), py.clamp(0, nh - 1));
    ((r.left + (px * w / nw) as i32, r.top + (py * h / nh) as i32), inside)
}

/// 選來源螢幕：非主螢幕且剛好 1024×600 → (它, 延伸)；否則主螢幕鏡像
fn pick_source(monitors: &[(Rect, bool)]) -> Option<(Rect, bool)> {
    // 延伸螢幕轉成直立時也是它
    if let Some(m) = monitors.iter().find(|m| !m.1 && side_turn::is_upright(m.0)) {
        return Some((m.0, true));
    }
    pick_flat(monitors)
}

fn pick_flat(monitors: &[(Rect, bool)]) -> Option<(Rect, bool)> {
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

/// 照設定壓縮；超過板子上限就降品質
fn encode_fit(pix: &[u8], color: jpeg_encoder::ColorType, (fast, tune): (bool, Tune)) -> Option<Vec<u8>> {
    [tune, STD, LOW].into_iter().map(|t| encode_frame(pix, color, fast, t)).find(|j| j.as_ref().is_none_or(|j| j.len() <= MAX_FRAME)).flatten()
}

fn encode_frame(pix: &[u8], color: jpeg_encoder::ColorType, fast: bool, tune: Tune) -> Option<Vec<u8>> {
    if fast {
        return encode(pix, color, tune);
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
                        let j = encode_strip(s, (s.len() / row) as u16, color, false, tune)?;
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
fn encode(pix: &[u8], color: jpeg_encoder::ColorType, tune: Tune) -> Option<Vec<u8>> {
    let row = W as usize * if matches!(color, jpeg_encoder::ColorType::Rgb) { 3 } else { 4 };
    let pix = pix.get(..row * H as usize)?;
    let strips: Vec<Option<Vec<u8>>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = pix.chunks(row * STRIP_H).map(|c| sc.spawn(move || encode_strip(c, (c.len() / row) as u16, color, true, tune))).collect();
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

/// 靜態圖（任務攻略頁），BGRA，寬 1024
pub fn encode_still(pix: &[u8], h: u16) -> Option<Vec<u8>> {
    // 一頁上限約 250 KB、六頁合計 1 MB
    let one = |t| encode_strip(pix, h, jpeg_encoder::ColorType::Bgra, false, t);
    one(HIGH).filter(|j| j.len() < 160 * 1024).or_else(|| one(STD))
}

fn encode_strip(pix: &[u8], h: u16, color: jpeg_encoder::ColorType, join: bool, tune: Tune) -> Option<Vec<u8>> {
    let ycc = to_ycc(pix, matches!(color, jpeg_encoder::ColorType::Rgb));
    let mut out = Vec::with_capacity(32 * 1024);
    let mut e = jpeg_encoder::Encoder::new(&mut out, tune.quality);
    // 板子的硬體解碼器以 16×8 為單位，高度 600 剛好整除；顏色也比 4:2:0 清楚
    e.set_sampling_factor(if tune.full { jpeg_encoder::SamplingFactor::F_1_1 } else { jpeg_encoder::SamplingFactor::F_2_1 });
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
    use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
    use crate::side_usb::{self, UsbPipe};
    use std::sync::Condvar;
    use std::time::Instant;
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetMonitorInfoW,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::Input::Pointer::{
        InitializeTouchInjection, InjectTouchInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
        POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_TOUCH_INFO, TOUCH_FEEDBACK_DEFAULT,
    };
    use windows::Win32::UI::WindowsAndMessaging::PT_TOUCH;
    use windows::Win32::UI::WindowsAndMessaging::{
        DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
    };

    const MONITORINFOF_PRIMARY: u32 = 1;

    pub fn run(stop: &AtomicBool, status: &Mutex<Status>, opts: &Opts) {
        let set = |connected: bool, text: String| {
            if let Ok(mut s) = status.lock() {
                *s = Status { connected, text };
            }
        };
        while !stop.load(Ordering::Relaxed) {
            let was = opts.link();
            match connect(opts) {
                Ok(link) => {
                    let usb = matches!(link, Link::Usb(..));
                    match stream(link, stop, opts, &set) {
                        Ok(()) => {
                            set(false, "切換傳輸方式…".to_owned());
                            continue;
                        }
                        Err(e) => set(false, format!("已中斷（{e}），重新連線中…")),
                    }
                    // USB 斷了：自動模式馬上改走 Wi-Fi
                    if usb && opts.link() == LinkPref::Auto && !side_usb::present() {
                        continue;
                    }
                }
                Err(e) => set(false, e),
            }
            for _ in 0..20 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                // 在主控台或板子上換了傳輸方式就不等
                if opts.link() != was {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// 一條連線。USB 附帶開通道時已經收到的資料
    enum Link {
        Tcp(TcpStream),
        Usb(UsbPipe, Vec<u8>),
    }

    impl Link {
        fn setup(&self) -> std::io::Result<()> {
            if let Self::Tcp(s) = self {
                s.set_nodelay(true)?;
                s.set_write_timeout(Some(Duration::from_secs(4)))?;
                s.set_read_timeout(Some(Duration::from_millis(40)))?;
            }
            Ok(())
        }

        /// 最多等 40 ms
        fn read(&self, b: &mut [u8; side_usb::READ_SIZE]) -> std::io::Result<usize> {
            match self {
                Self::Tcp(s) => (&mut &*s).read(b),
                Self::Usb(p, _) => p.read(b),
            }
        }

        fn send(&self, head: &[u8; 16], body: &[u8]) -> std::io::Result<()> {
            match self {
                Self::Tcp(s) => {
                    let mut s = s;
                    s.write_all(head)?;
                    s.write_all(body)
                }
                Self::Usb(p, _) => p.write_all(&[head.as_slice(), body].concat()),
            }
        }
    }

    /// USB 開不起來時，自動模式隔這麼久才再試，免得一直打斷 Wi-Fi
    const USB_RETRY: Duration = Duration::from_secs(30);

    /// 遊戲模式或手機正在用時不收畫面；空出來後會自動接上
    const GAME_TEXT: &str = "S31 在遊戲模式或正在顯示手機畫面，副屏暫停中";

    fn usb_ready(opts: &Opts) -> bool {
        opts.usb_bad.lock().is_ok_and(|b| b.is_none_or(|t| t.elapsed() > USB_RETRY)) && side_usb::present()
    }

    /// 開 USB 通道；板子在遊戲模式時回 GAME_TEXT
    fn open_usb(opts: &Opts) -> Result<Link, String> {
        let (p, rest) = UsbPipe::open().map_err(|e| format!("S31 的 USB 連不上：{e}"))?;
        if let Some(m) = rest.as_chunks::<8>().0.iter().find(|m| m.starts_with(b"S31I")) {
            opts.take_wish(m[4] >> 4 & 3);
            if m[4] & 1 != 0 {
                return Err(GAME_TEXT.to_owned());
            }
        }
        Ok(Link::Usb(p, rest))
    }

    /// 依設定選 USB 或 Wi-Fi。找不到時也順便問板子有沒有點選別的傳輸方式
    fn connect(opts: &Opts) -> Result<Link, String> {
        let pref = opts.link();
        if pref == LinkPref::Usb || pref == LinkPref::Auto && usb_ready(opts) {
            match open_usb(opts) {
                Ok(l) => {
                    opts.note_usb(None);
                    return Ok(l);
                }
                Err(e) if e == GAME_TEXT => return Err(e),
                Err(e) if pref == LinkPref::Usb => {
                    find_board_mode(opts);
                    return Err(if side_usb::present() { e } else { "沒接上 S31 的 USB，請接它的 High-Speed 孔，或改用 Wi-Fi".to_owned() });
                }
                Err(_) => opts.note_usb(Some(Instant::now())),
            }
        }
        match find_board_mode(opts) {
            Some((_, true)) => Err(GAME_TEXT.to_owned()),
            Some((ip, false)) => TcpStream::connect_timeout(&SocketAddr::new(ip, PORT), Duration::from_secs(3))
                .map(Link::Tcp)
                .map_err(|e| format!("找到 S31，但連不上副屏：{e}")),
            None => {
                if pref == LinkPref::Wifi && side_usb::present() {
                    let _ = open_usb(opts);
                }
                Err("找不到 S31，確認它有電、和電腦在同一個 Wi-Fi".to_owned())
            }
        }
    }

    /// 每張網卡都廣播 ping，只認 S31（主按鍵器也會回 pong）
    #[cfg(test)]
    pub fn find_board() -> Option<IpAddr> {
        find_board_mode(&test_opts(LinkPref::Auto)).map(|(ip, _)| ip)
    }

    #[cfg(test)]
    fn test_opts(link: LinkPref) -> Opts {
        Opts { link: (link as u8).into(), usb_bad: Mutex::new(None), fast: false.into(), high: false.into(), touch: false.into(), sound: 0.into() }
    }

    /// 板子位址，以及是不是暫停收畫面（遊戲模式或手機正在用；舊韌體沒有這欄，當作不是）
    fn find_board_mode(opts: &Opts) -> Option<(IpAddr, bool)> {
        let socks: Vec<UdpSocket> = crate::hardware::local_ips()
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
                let _ = s.send_to(ping(opts).as_bytes(), "255.255.255.255:8888");
            }
            let t = Instant::now();
            while !socks.is_empty() && t.elapsed() < Duration::from_millis(500) {
                for s in &socks {
                    let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
                    let v: Option<serde_json::Value> = serde_json::from_slice(&buf[..n]).ok();
                    if let Some(v) = v.filter(|v| v["dev"] == "s31-waker") {
                        if let Some(w) = v["pc_link"].as_u64().filter(|w| *w > 0) {
                            opts.take_wish(w as u8);
                            // 告訴板子已經照做，它才不會一直要求
                            let _ = s.send_to(ping(opts).as_bytes(), from);
                        }
                        return Some((from.ip(), v["mode"] == "game" || v["phone"] == true));
                    }
                }
            }
        }
        None
    }

    fn ping(opts: &Opts) -> String {
        format!(r#"{{"action":"ping","pc_link":{}}}"#, opts.link() as u8)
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
    struct Acks {
        seq: u32,
        broken: Option<String>,
    }

    #[derive(Default)]
    struct Slot {
        frame: Mutex<Option<(Vec<u8>, Rect)>>,
        ready: Condvar,
        /// 0 沒有螢幕、1 鏡像、2 延伸
        source: AtomicU8,
        done: AtomicBool,
        /// 目前送出去的螢幕，觸控要對回這裡
        rect: Mutex<Option<Rect>>,
        /// 抓不到畫面或觸控送不進去的原因，顯示在狀態列
        grab_err: Mutex<String>,
        touch_err: Mutex<String>,
        sound_err: Mutex<String>,
        /// 板子確認收到的序號；None＝連線斷了
        acked: Mutex<Acks>,
        reply: Condvar,
        /// 聲音要連的位址；走 USB 時由板子告知
        ip: Mutex<Option<IpAddr>>,
    }

    /// 離開時通知擷取執行緒結束
    struct Finish<'a>(&'a Slot);
    impl Drop for Finish<'_> {
        fn drop(&mut self) {
            self.0.done.store(true, Ordering::Relaxed);
        }
    }

    fn capture(slot: &Slot, opts: &Opts) {
        let cursor = CursorPainter::new();
        let mut cap: Option<(ScreenCapturer, Rect, bool)> = None;
        let mut next_pick = Instant::now();
        let mut prev: Vec<u8> = Vec::new();
        let mut bad_since: Option<Instant> = None;
        let note = |e: &str| {
            if let Ok(mut l) = slot.grab_err.lock() {
                if *l != e {
                    *l = e.to_owned();
                }
            }
        };
        let now = || (opts.fast.load(Ordering::Relaxed), opts.high.load(Ordering::Relaxed));
        let mut mode = now();
        while !slot.done.load(Ordering::Relaxed) {
            let began = Instant::now();
            // 切換模式時就算畫面沒變也要重送一格
            if mode != now() {
                mode = now();
                prev.clear();
            }
            // 螢幕配置可能改變（裝了虛擬螢幕、換解析度）
            if began >= next_pick {
                next_pick = began + Duration::from_secs(2);
                let want = pick_source(&monitors());
                if want != cap.as_ref().map(|(_, r, e)| (*r, *e)) {
                    cap = want.and_then(|(r, e)| match ScreenCapturer::new(r) {
                        Ok(c) => Some((c, r, e)),
                        Err(m) => {
                            note(&m);
                            None
                        }
                    });
                    if let Ok(mut l) = slot.rect.lock() {
                        *l = cap.as_ref().map(|(_, r, _)| *r);
                    }
                    prev.clear();
                }
                let kind = cap.as_ref().map_or(0, |(_, _, ext)| 1 + *ext as u8);
                slot.source.store(kind, Ordering::Relaxed);
            }
            if let Some((c, r, _)) = cap.as_mut() {
                match c.grab() {
                    Ok(f) => {
                    bad_since = None;
                    note("");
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
                    // 持續抓不到就整個重建（上面每 2 秒重選一次螢幕時）
                    Err(m) => {
                        note(&m);
                        if bad_since.get_or_insert(began).elapsed() > Duration::from_secs(1) {
                            bad_since = None;
                            cap = None;
                        }
                    }
                }
            }
            if let Some(rest) = FRAME_GAP.checked_sub(began.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    }

    /// Ok＝傳輸方式要換了，或副屏關掉
    fn stream(link: Link, stop: &AtomicBool, opts: &Opts, set: &dyn Fn(bool, String)) -> Result<(), String> {
        let slot = Slot::default();
        std::thread::scope(|sc| {
            sc.spawn(|| capture(&slot, opts));
            let _end = Finish(&slot);
            link.setup().map_err(|e| e.to_string())?;
            if let (Link::Tcp(s), Ok(mut ip)) = (&link, slot.ip.lock()) {
                *ip = s.peer_addr().ok().map(|a| a.ip());
            }
            sc.spawn(|| receive(&link, &slot, opts));
            sc.spawn(|| sound(&slot, opts));
            send_frames(&link, stop, opts, &slot, set)
        })
    }

    /// 聲音走自己的連線，不和畫面互等；出錯每 2 秒重試
    fn sound(slot: &Slot, opts: &Opts) {
        let note = |e: String| {
            if let Ok(mut l) = slot.sound_err.lock() {
                *l = e;
            }
        };
        let live = || !slot.done.load(Ordering::Relaxed) && opts.sound.load(Ordering::Relaxed) >= 0;
        while !slot.done.load(Ordering::Relaxed) {
            if live() {
                let ip = slot.ip.lock().ok().and_then(|l| *l);
                let res = match ip {
                    Some(ip) => send_sound(ip, &live, &note, opts),
                    None => Err("聲音要走 Wi-Fi，S31 還沒連上".to_owned()),
                };
                note(res.err().unwrap_or_default());
            }
            for _ in 0..if live() { 10 } else { 1 } {
                if !slot.done.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    }

    fn send_sound(ip: IpAddr, live: &dyn Fn() -> bool, note: &dyn Fn(String), opts: &Opts) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        let mut sock = TcpStream::connect_timeout(&SocketAddr::new(ip, SOUND_PORT), Duration::from_secs(2)).map_err(io)?;
        sock.set_nodelay(true).map_err(io)?;
        sock.set_write_timeout(Some(Duration::from_secs(2))).map_err(io)?;
        let mut cap = crate::game_audio::platform::Capture::open_all()?;
        note(String::new());
        let (mut heard, mut sent) = (None::<Instant>, Instant::now());
        while live() {
            let mono = to_mono(&cap.read()?);
            let vol = opts.sound.load(Ordering::Relaxed).clamp(0, 100) as u8;
            if mono.iter().any(|v| v.unsigned_abs() > 2) {
                heard = Some(Instant::now());
            }
            // 安靜 2 秒後就不送取樣，把 Wi-Fi 留給畫面
            if heard.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                for c in mono.chunks(480) {
                    sock.write_all(&sound_packet(c, vol)).map_err(io)?;
                    sent = Instant::now();
                }
            }
            if sent.elapsed() > Duration::from_millis(500) {
                sock.write_all(&sound_packet(&[], vol)).map_err(io)?;
                sent = Instant::now();
            }
        }
        Ok(())
    }

    /// 用 Windows 的觸控輸入：可以滑動捲頁，也不會拉走滑鼠游標。丟掉時一定放開
    #[derive(Default)]
    struct Finger {
        ready: bool,
        at: Option<(i32, i32)>,
    }

    impl Finger {
        fn inject(&self, (x, y): (i32, i32), flags: POINTER_FLAGS) -> Result<(), String> {
            let c = POINTER_TOUCH_INFO {
                pointerInfo: POINTER_INFO {
                    pointerType: PT_TOUCH,
                    pointerFlags: flags,
                    ptPixelLocation: POINT { x, y },
                    ..Default::default()
                },
                touchMask: 1, // TOUCH_MASK_CONTACTAREA
                rcContact: RECT { left: x - 2, top: y - 2, right: x + 2, bottom: y + 2 },
                ..Default::default()
            };
            unsafe { InjectTouchInput(&[c]) }.map_err(|e| e.message())
        }

        fn down(&mut self, p: (i32, i32)) -> Result<(), String> {
            if !self.ready {
                unsafe { InitializeTouchInjection(1, TOUCH_FEEDBACK_DEFAULT) }.map_err(|e| e.message())?;
                self.ready = true;
            }
            self.inject(p, POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)?;
            self.at = Some(p);
            Ok(())
        }

        /// 手指停著不動時 Windows 也要一直收到更新，不然會自己取消
        fn hold(&mut self, p: Option<(i32, i32)>) -> Result<(), String> {
            let Some(p) = p.or(self.at).filter(|_| self.at.is_some()) else { return Ok(()) };
            self.at = Some(p);
            self.inject(p, POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT).inspect_err(|_| self.at = None)
        }

        fn up(&mut self) -> Result<(), String> {
            self.at.take().map_or(Ok(()), |p| self.inject(p, POINTER_FLAG_UP))
        }
    }

    impl Drop for Finger {
        fn drop(&mut self) {
            let _ = self.up();
        }
    }

    /// Windows 最後一次收到任何輸入，是不是在 tick 之後（GetTickCount 約 16 ms 一跳，留一點餘裕）
    fn input_since(tick: u32) -> bool {
        let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
        let ok = unsafe { GetLastInputInfo(&mut i) }.as_bool();
        !ok || i.dwTime.wrapping_sub(tick.wrapping_sub(50)) as i32 >= 0
    }

    /// 收板子的回覆與觸控；獨立一條執行緒，觸控不用等畫面
    fn receive(link: &Link, slot: &Slot, opts: &Opts) {
        let mut finger = Finger::default();
        let mut part = [0u8; side_usb::READ_SIZE];
        let mut buf = if let Link::Usb(_, rest) = link { rest.clone() } else { Vec::new() };
        let mut broken = None;
        let mut pressed = 0u32;
        while broken.is_none() && !slot.done.load(Ordering::Relaxed) {
            match link.read(&mut part) {
                // USB 會有長度 0 的封包，不是斷線
                Ok(0) if matches!(link, Link::Usb(..)) => {}
                Ok(0) => broken = Some("S31 中斷連線".to_owned()),
                Ok(k) => buf.extend_from_slice(&part[..k]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    let _ = finger.hold(None);
                }
                Err(e) => broken = Some(e.to_string()),
            }
            let whole = buf.len() / 8 * 8;
            for b in buf.drain(..whole).collect::<Vec<u8>>().chunks_exact(8) {
            let v = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            match &b[..4] {
                b"S31A" => {
                    if let Ok(mut l) = slot.acked.lock() {
                        l.seq = v;
                    }
                    slot.reply.notify_all();
                }
                b"S31T" => {
                    let (x, y, down) = parse_touch(v);
                    let rect = slot.rect.lock().ok().and_then(|r| *r);
                    let spot = rect.map(|r| if side_turn::is_upright(r) { (side_turn::to_desktop(x, y, r), true) } else { to_desktop(x, y, r) });
                    let held = finger.at.is_some();
                    if down && !held {
                        pressed = unsafe { GetTickCount() };
                    }
                    let res = match (spot, down, held) {
                        (Some((p, _)), true, true) => finger.hold(Some(p)),
                        (Some((p, true)), true, false) => finger.down(p),
                        (_, false, _) | (None, ..) => finger.up(),
                        _ => Ok(()),
                    };
                    if let Ok(mut l) = slot.touch_err.lock() {
                        match res {
                            Err(e) => *l = e,
                            // 前景是系統管理員程式時，Windows 會丟掉觸控卻照樣回報成功，所以放開時再確認有沒有真的收到
                            Ok(()) if held && !down => {
                                *l = if input_since(pressed) {
                                    String::new()
                                } else {
                                    "Windows 擋下了，目前在最前面的可能是系統管理員程式，例如工作管理員；先點一下別的視窗".to_owned()
                                }
                            }
                            Ok(()) => {}
                        }
                    }
                }
                b"S31I" => {
                    opts.take_wish((v >> 4 & 3) as u8);
                    if v & 1 != 0 {
                        broken = Some(GAME_TEXT.to_owned());
                    }
                }
                b"S31W" => {
                    if let Ok(mut l) = slot.ip.lock() {
                        *l = Some(IpAddr::from([b[4], b[5], b[6], b[7]]));
                    }
                }
                _ => broken = Some("S31 回覆格式不對".to_owned()),
            }
            }
        }
        if let (Some(e), Ok(mut l)) = (broken, slot.acked.lock()) {
            l.broken = Some(e);
        }
        // 板子不收了，別讓送出的一方卡到逾時
        if let Link::Usb(p, _) = link {
            p.abort_write();
        }
        slot.reply.notify_all();
    }

    fn send_frames(link: &Link, stop: &AtomicBool, opts: &Opts, slot: &Slot, set: &dyn Fn(bool, String)) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        let usb = matches!(link, Link::Usb(..));
        let head = |len: usize, seq: u32, fast: bool| {
            frame_head(len as u32, seq, pc_idle(), fast, opts.touch.load(Ordering::Relaxed), opts.link() as u8)
        };
        // 先打招呼：板子會回報它的位址與點選的傳輸方式
        link.send(&head(0, 0, true), &[]).map_err(io)?;
        let mut seq = 0u32;
        let mut look = Instant::now();
        let mut last_hello = Instant::now();
        let (mut win, mut frames, mut bytes) = (Instant::now(), 0u32, 0usize);
        while !stop.load(Ordering::Relaxed) {
            // 換了設定，或自動模式中途插上 USB：讓板子知道後改接
            let plugged = !usb && opts.link() == LinkPref::Auto && look.elapsed() > Duration::from_secs(2) && {
                look = Instant::now();
                usb_ready(opts)
            };
            if plugged || !opts.fits(usb) {
                let _ = link.send(&head(0, seq, true), &[]);
                return Ok(());
            }
            // 先確定板子收得下，再取最新的畫面，送出去的才不會是舊的
            {
                let l = slot.acked.lock().map_err(|e| e.to_string())?;
                let full = |l: &mut Acks| l.broken.is_none() && seq.wrapping_sub(l.seq) >= IN_FLIGHT;
                let (l, t) = slot.reply.wait_timeout_while(l, Duration::from_secs(4), full).map_err(|e| e.to_string())?;
                if let Some(e) = &l.broken {
                    return Err(e.clone());
                }
                if t.timed_out() {
                    return Err("S31 沒有回應".to_owned());
                }
            }
            let next = {
                let l = slot.frame.lock().map_err(|e| e.to_string())?;
                let wait = Duration::from_millis(250);
                let (mut l, _) = slot.ready.wait_timeout_while(l, wait, |f| f.is_none()).map_err(|e| e.to_string())?;
                l.take()
            };
            if let Some((pix, r)) = next {
                let tune = opts.tune(usb);
                let jpg = if (r.width, r.height) == (W, H) {
                    encode_fit(&pix, jpeg_encoder::ColorType::Bgra, tune)
                } else if side_turn::is_upright(r) {
                    side_turn::lay_down(&pix).and_then(|p| encode_fit(&p, jpeg_encoder::ColorType::Bgra, tune))
                } else {
                    encode_fit(&fit_rgb(&pix, r.width, r.height), jpeg_encoder::ColorType::Rgb, tune)
                }
                .ok_or("JPEG 壓縮失敗")?;
                seq += 1;
                link.send(&head(jpg.len(), seq, tune.0), &jpg).map_err(io)?;
                frames += 1;
                bytes += jpg.len();
            }
            // 畫面一直在動也要送，板子才會回報位址與狀態
            if last_hello.elapsed() >= Duration::from_secs(1) {
                link.send(&head(0, seq, opts.fast.load(Ordering::Relaxed)), &[]).map_err(io)?;
                last_hello = Instant::now();
            }
            if win.elapsed() >= Duration::from_secs(1) {
                let s = win.elapsed().as_secs_f32();
                let src = ["沒有可用的螢幕", "鏡像主螢幕", "延伸螢幕"][slot.source.load(Ordering::Relaxed).min(2) as usize];
                let err = |m: &Mutex<String>| m.lock().map(|e| e.clone()).unwrap_or_default();
                let (grab, touch, snd) = (err(&slot.grab_err), err(&slot.touch_err), err(&slot.sound_err));
                let tail = if !grab.is_empty() {
                    format!(" · 抓不到電腦畫面，自動重試中（{grab}）")
                } else if !touch.is_empty() {
                    format!(" · 觸控沒有送進去（{touch}）")
                } else if !snd.is_empty() {
                    format!(" · 聲音沒有送出去，自動重試中（{snd}）")
                } else {
                    String::new()
                };
                set(true, format!("已連線 · {} · {src} · 每秒 {:.0} 格 · {:.1} Mbps{tail}", if usb { "USB" } else { "Wi-Fi" }, frames as f32 / s, bytes as f32 * 8.0 / s / 1e6));
                (win, frames, bytes) = (Instant::now(), 0, 0);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod live {
        use super::*;

        /// SIDE_LINK=usb 或 wifi 指定走哪一條
        fn test_link() -> LinkPref {
            LinkPref::from_id(&std::env::var("SIDE_LINK").unwrap_or_default())
        }

        /// 截圖要帶板子狀態頁上的配對碼：S31_CODE
        fn shot_request() -> String {
            format!("GET /screen.bmp HTTP/1.0\r\nX-Code: {}\r\n\r\n", std::env::var("S31_CODE").expect("要設定 S31_CODE"))
        }

        /// 傳實際畫面 N 秒並印出速度：`SIDE_SECS=10 cargo test --release side_live -- --ignored --nocapture`
        #[test]
        #[ignore = "需要 S31 開著"]
        fn side_live() {
            let secs: u64 = std::env::var("SIDE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
            println!("板子 {}　螢幕 {:?}", if find_board().is_some() { "找到" } else { "找不到" }, monitors());
            // SIDE_SOUND=1：聲音也一起送，音量 0
            let sound = std::env::var("SIDE_SOUND").is_ok().then_some(0);
            // SIDE_HIGH=1：USB 高畫質
            let s = SideScreen::start(false, std::env::var("SIDE_HIGH").is_ok(), false, sound, test_link());
            for _ in 0..secs {
                std::thread::sleep(Duration::from_secs(1));
                println!("{}", s.status().text);
            }
            assert!(s.status().connected);
        }

        /// 自動要先走 USB；改設定、進出遊戲模式都要自己換過去（USB 和 Wi-Fi 都要通，主控台要先關掉）
        #[test]
        #[ignore = "需要 S31 開著並接上 USB"]
        fn side_switch() {
            let ip = find_board().expect("找不到 S31");
            let mode = |m: &str| {
                let u = UdpSocket::bind("0.0.0.0:0").unwrap();
                u.send_to(format!(r#"{{"action":"mode","set":"{m}"}}"#).as_bytes(), (ip, 8888)).unwrap();
            };
            let s = SideScreen::start(false, false, false, None, LinkPref::Auto);
            let until = |want: &str| {
                let t = Instant::now();
                while !s.status().text.contains(want) {
                    assert!(t.elapsed() < Duration::from_secs(12), "等不到「{want}」，目前「{}」", s.status().text);
                    std::thread::sleep(Duration::from_millis(50));
                }
                println!("{:>5} ms → {}", t.elapsed().as_millis(), s.status().text);
            };
            until("· USB ·");
            for _ in 0..3 {
                s.set_link(LinkPref::Wifi);
                until("· Wi-Fi ·");
                s.set_link(LinkPref::Auto);
                until("· USB ·");
            }
            mode("game");
            until("遊戲模式");
            mode("screen");
            until("· USB ·");
            s.set_link(LinkPref::Wifi);
            until("· Wi-Fi ·");
            mode("game");
            until("遊戲模式");
            mode("screen");
            until("· Wi-Fi ·");
        }

        /// 畫面靜止時切換模式也要馬上換：比對板子目前畫面（主控台要先關掉）
        #[test]
        #[ignore = "需要 S31 開著"]
        fn side_toggle() {
            let ip = find_board().expect("找不到 S31");
            let shot = || {
                let mut h = TcpStream::connect((ip, 80)).unwrap();
                h.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
                h.write_all(shot_request().as_bytes()).unwrap();
                let (mut all, mut part) = (Vec::new(), [0u8; 8192]);
                while let Ok(k) = h.read(&mut part) {
                    all.extend_from_slice(&part[..k]);
                    if k == 0 || all.ends_with(b"0\r\n\r\n") {
                        break;
                    }
                }
                all
            };
            let s = SideScreen::start(false, false, false, None, test_link());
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

        /// 模擬板子送觸控，點一下、拖曳、按住 1 秒。要先開標題為 S31TouchTest 的 1024×600 視窗，只點它露出來的地方
        #[test]
        #[ignore = "需要桌面與測試視窗"]
        fn side_tap() {
            use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetAncestor, GetWindowRect, GetWindowTextW, WindowFromPoint, GA_ROOT};
            #[link(name = "user32")]
            extern "system" {
                fn SetProcessDpiAwarenessContext(v: isize) -> i32;
            }
            // 和主控台一樣：每個螢幕各自的縮放（V2）
            unsafe { SetProcessDpiAwarenessContext(-4) };
            let idle = || {
                let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
                let _ = unsafe { GetLastInputInfo(&mut i) };
                unsafe { GetTickCount() }.wrapping_sub(i.dwTime) / 1000
            };
            println!("點之前閒置 {} 秒", idle());
            let name: Vec<u16> = "S31TouchTest\0".encode_utf16().collect();
            let win = unsafe { FindWindowW(None, windows::core::PCWSTR(name.as_ptr())) }.expect("沒有測試視窗");
            let mut q = RECT::default();
            unsafe { GetWindowRect(win, &mut q) }.unwrap();
            let r = Rect { left: q.left, top: q.top, width: q.right - q.left, height: q.bottom - q.top };
            assert_eq!((r.width, r.height), (W, H));
            let ours = |x: i32, y: i32| {
                let ((x, y), _) = to_desktop(x, y, r);
                unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == win }
            };
            // 找一塊 140×80、完全沒被別的視窗蓋住的地方；離邊緣遠一點，從邊緣滑會叫出 Windows 的小工具
            let free = |x: i32, y: i32| (0..=7).all(|i| (0..=4).all(|j| ours(x + i * 20, y + j * 20)));
            let (ax, ay) = (0..22).flat_map(|j| (0..37).map(move |i| (i * 20 + 90, j * 18 + 60))).find(|&(x, y)| free(x, y)).expect("測試視窗都被蓋住，不點");
            let (ax, ay) = (ax as u32, ay as u32);
            println!("測試點 {ax},{ay}，視窗在 {},{}", r.left, r.top);
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut board = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            let rx = Link::Tcp(l.accept().unwrap().0);
            rx.setup().unwrap();
            let opts = test_opts(LinkPref::Auto);
            let slot = Slot::default();
            *slot.rect.lock().unwrap() = Some(r);
            std::thread::scope(|sc| {
                sc.spawn(|| receive(&rx, &slot, &opts));
                let mut was = false;
                let mut send = |x: u32, y: u32, down: bool, ms: u64| {
                    if down && !was && !ours(x as i32, y as i32) {
                        let ((px, py), _) = to_desktop(x as i32, y as i32, r);
                        let mut t = [0u16; 64];
                        let n = unsafe { GetWindowTextW(GetAncestor(WindowFromPoint(POINT { x: px, y: py }), GA_ROOT), &mut t) };
                        slot.done.store(true, Ordering::Relaxed);
                        panic!("{x},{y} 現在是「{}」，停", String::from_utf16_lossy(&t[..n as usize]));
                    }
                    was = down;
                    let v = x | y << 12 | (down as u32) << 31;
                    board.write_all(&[b"S31T".as_slice(), &v.to_le_bytes()].concat()).unwrap();
                    std::thread::sleep(Duration::from_millis(ms));
                    let e = slot.touch_err.lock().unwrap().clone();
                    if !e.is_empty() && !down {
                        println!("送不進去：{e}");
                    }
                };
                send(ax, ay, true, 60);
                send(ax, ay, false, 600);
                send(ax, ay, true, 30);
                for i in 1..=20 {
                    send(ax + i * 7, ay + i * 4, true, 15);
                }
                send(ax + 140, ay + 80, false, 600);
                send(ax + 20, ay + 20, true, 1000);
                send(ax + 20, ay + 20, false, 300);
                // 按著時斷線也要放開
                send(ax + 40, ay + 40, true, 100);
                drop(board);
            });
            std::thread::sleep(Duration::from_millis(300));
            println!("點之後閒置 {} 秒", idle());
            println!("觸控錯誤：{:?}；斷線：{:?}", slot.touch_err.lock().unwrap(), slot.acked.lock().unwrap().broken);
            assert!(slot.touch_err.lock().unwrap().is_empty());
        }

        /// 把電腦聲音送到板子 30 秒，音量 0（功放不開，完全無聲），由板子紀錄檢查
        #[test]
        #[ignore = "需要 S31"]
        fn side_sound() {
            let ip = find_board().expect("找不到 S31");
            let slot = Slot { ip: Mutex::new(Some(ip)), ..Default::default() };
            let opts = test_opts(LinkPref::Auto);
            std::thread::scope(|sc| {
                sc.spawn(|| sound(&slot, &opts));
                std::thread::sleep(Duration::from_secs(30));
                let e = slot.sound_err.lock().unwrap().clone();
                slot.done.store(true, Ordering::Relaxed);
                assert!(e.is_empty(), "{e}");
            });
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
                encode_frame(&rgb, jpeg_encoder::ColorType::Rgb, false, STD).unwrap();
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
            let s = connect(&test_opts(test_link())).unwrap();
            s.setup().unwrap();
            println!("走 {}", if matches!(s, Link::Usb(..)) { "USB" } else { "Wi-Fi" });
            // 等下一個收到的回覆（連結設定給 0，板子只會回 S31A）
            let mut got = Vec::new();
            let mut ack = |s: &Link| {
                let t = Instant::now();
                while got.len() < 8 {
                    assert!(t.elapsed() < Duration::from_secs(5), "S31 沒有回應");
                    let mut p = [0u8; side_usb::READ_SIZE];
                    match s.read(&mut p) {
                        Ok(k) => got.extend_from_slice(&p[..k]),
                        Err(e) => assert!(matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "{e}"),
                    }
                }
                let m: Vec<u8> = got.drain(..8).collect();
                assert_eq!(&m[..4], b"S31A");
            };
            // SIDE_Q=品質、SIDE_444=1；SIDE_IMG=1024×600 的 BGRA 原始檔，最後那張也用它
            let env = |k: &str| std::env::var(k).ok();
            let tune = Tune { quality: env("SIDE_Q").map_or(STD.quality, |v| v.parse().unwrap()), full: env("SIDE_444").is_some() };
            let img = env("SIDE_IMG").map(|p| std::fs::read(p).unwrap());
            let mut shot = img.clone().unwrap_or_else(|| crate::vision::capture_rect_bgra(0, 0, W, H).unwrap());
            let t = Instant::now();
            let n = 620u32;
            let (mut enc, mut bytes) = (Duration::ZERO, 0usize);
            for i in 1..=n {
                let x = (i as usize * 13) % (W as usize - 80);
                for y in 200..280usize {
                    let o = (y * W as usize + x) * 4;
                    shot[o..o + 320].iter_mut().for_each(|v| *v ^= 0xFF);
                }
                let e = Instant::now();
                let j = encode_frame(&shot, jpeg_encoder::ColorType::Bgra, false, tune).unwrap();
                enc += e.elapsed();
                bytes += j.len();
                s.send(&frame_head(j.len() as u32, i, false, false, false, 0), &j).unwrap();
                if i > IN_FLIGHT {
                    ack(&s);
                }
            }
            for _ in 0..IN_FLIGHT {
                ack(&s);
            }
            let d = t.elapsed().as_secs_f64();
            println!("{:.1} 格/秒 {:.1} Mbps 每格 {} KB 壓縮 {:.1} ms", n as f64 / d, bytes as f64 * 8.0 / d / 1e6, bytes / n as usize / 1024, enc.as_secs_f64() * 1000.0 / n as f64);
            // 左到右：紅 綠 藍 白 黑 黃 青 紫
            let c = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255], [0, 0, 0], [0, 255, 255], [255, 255, 0], [255, 0, 255]];
            let bars: Vec<u8> = if let Some(i) = img { i } else { (0..W * H).flat_map(|i| { let p = c[(i % W / 128) as usize]; [p[0], p[1], p[2], 255] }).collect() };
            let j = encode_frame(&bars, jpeg_encoder::ColorType::Bgra, false, tune).unwrap();
            s.send(&frame_head(j.len() as u32, n + 1, false, false, false, 0), &j).unwrap();
            ack(&s);
            std::thread::sleep(Duration::from_millis(300));
            if let Ok(p) = std::env::var("SIDE_SHOT") {
                let mut h = TcpStream::connect((ip, 80)).unwrap();
                h.write_all(shot_request().as_bytes()).unwrap();
                h.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut all = Vec::new();
                let mut part = [0u8; 8192];
                // 讀截圖時要繼續保持連線，不然板子會切回狀態頁
                while let Ok(k) = h.read(&mut part) {
                    if k == 0 { break; }
                    all.extend_from_slice(&part[..k]);
                    let _ = s.send(&frame_head(0, n + 1, false, false, false, 0), &[]);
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
        // 延伸螢幕轉直
        assert_eq!(pick_source(&[main, (r(1920, H, W), false)]), Some((r(1920, H, W), true)));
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
        let j = encode(&pix, jpeg_encoder::ColorType::Bgra, STD).unwrap();
        let (sof, scan) = scan_start(&j).unwrap();
        assert_eq!(u16::from_be_bytes([j[sof + 5], j[sof + 6]]), H as u16);
        let marks: Vec<u8> = j[scan..].windows(2).filter(|w| w[0] == 0xFF && w[1] != 0).map(|w| w[1]).collect();
        assert_eq!(marks, [0xD0, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD9]);
        if let Ok(p) = std::env::var("SIDE_JPG") {
            std::fs::write(p, &j).unwrap();
        }
        assert!(encode(&pix[4..], jpeg_encoder::ColorType::Bgra, STD).is_none());
    }

    #[test]
    fn slices_cover_the_frame() {
        let pix: Vec<u8> = (0..W * H).flat_map(|i| [(i % 251) as u8, (i / W % 256) as u8, 90, 255]).collect();
        let f = encode_frame(&pix, jpeg_encoder::ColorType::Bgra, false, STD).unwrap();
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
    fn noisy_frames_stay_under_the_board_limit() {
        let mut v = 1u32;
        let pix: Vec<u8> = (0..W * H * 4).map(|_| { v = v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (v >> 24) as u8 }).collect();
        assert!(encode_frame(&pix, jpeg_encoder::ColorType::Bgra, false, HIGH).unwrap().len() > MAX_FRAME);
        for fast in [false, true] {
            assert!(encode_fit(&pix, jpeg_encoder::ColorType::Bgra, (fast, HIGH)).unwrap().len() <= MAX_FRAME);
        }
    }

    #[test]
    fn touch_maps_back_to_the_desktop() {
        assert_eq!(parse_touch(1023 | 599 << 12 | 1 << 31), (1023, 599, true));
        assert_eq!(parse_touch(5 | 7 << 12), (5, 7, false));
        // 延伸螢幕在主螢幕左邊：1:1
        let side = Rect { left: -1024, top: 130, width: W, height: H };
        assert_eq!(to_desktop(0, 0, side), ((-1024, 130), true));
        assert_eq!(to_desktop(1023, 599, side), ((-1, 729), true));
        // 鏡像 1920×1080：上下各 12 行黑邊，點黑邊不算
        let main = Rect { left: 0, top: 0, width: 1920, height: 1080 };
        assert_eq!(to_desktop(512, 300, main), ((960, 540), true));
        assert_eq!(to_desktop(512, 11, main), ((960, 0), false));
        assert!(to_desktop(512, 588, main).0 .1 < 1080 && !to_desktop(512, 588, main).1);
    }

    #[test]
    fn sound_packet_layout() {
        assert_eq!(sound_packet(&[1, -2], 40), [b'S', b'3', b'1', b'P', 2, 0, 40, 0, 1, 0, 0xFE, 0xFF]);
        assert_eq!(sound_packet(&[], 255), [b'S', b'3', b'1', b'P', 0, 0, 100, 0]);
        assert_eq!(to_mono(&[i16::MAX, i16::MAX, 100, -100, i16::MIN, i16::MIN]), [i16::MAX, 0, i16::MIN]);
        assert_eq!((sound_code(None), sound_code(Some(0)), sound_code(Some(200))), (-1, 0, 100));
    }

    #[test]
    fn head_layout() {
        let h = frame_head(0x0102, 7, true, false, false, 0);
        assert_eq!(&h[..4], b"S31F");
        assert_eq!((h[4], h[5], h[8], h[12]), (2, 1, 7, 5));
        assert_eq!(frame_head(0, 0, false, true, false, 0)[12], 0);
        assert_eq!(frame_head(0, 0, false, true, true, 0)[12], 8);
        assert_eq!(frame_head(0, 0, false, true, false, LinkPref::Wifi as u8)[12], 0x30);
    }

    #[test]
    fn link_choice() {
        for l in [LinkPref::Auto, LinkPref::Usb, LinkPref::Wifi] {
            assert_eq!((LinkPref::from_id(l.id()), LinkPref::from_code(l as u8)), (l, Some(l)));
        }
        assert_eq!((LinkPref::from_id("??"), LinkPref::from_code(0)), (LinkPref::Auto, None));
        let o = Opts { link: 1.into(), usb_bad: Mutex::new(None), fast: false.into(), high: true.into(), touch: false.into(), sound: 0.into() };
        assert_eq!((o.tune(true), o.tune(false)), ((false, HIGH), (false, STD)));
        o.fast.store(true, Ordering::Relaxed);
        assert_eq!(o.tune(true), (true, STD));
        assert!(o.fits(true) && o.fits(false));
        o.take_wish(0);
        assert_eq!(o.link(), LinkPref::Auto);
        o.take_wish(3);
        assert!(!o.fits(true) && o.fits(false));
        o.take_wish(2);
        assert!(o.fits(true) && !o.fits(false));
    }
}
