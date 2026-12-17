//! 遊戲聲音串流到手機：WASAPI 只錄魔獸程式的聲音（Windows 10 2004 以上的程序 loopback），
//! 找不到魔獸或系統不支援時改錄預設喇叭的全部聲音，切成小封包經 UDP 送到要求收聽的手機。
//!
//! 封包（UDP 8890，小端序）：`'G' 'A' 版本(1) 聲道數(1) 取樣率(u32) 序號(u32)` + i16 PCM
//! - 品質 1：24 kHz 單聲道（約 384 kbps）
//! - 品質 2：48 kHz 立體聲（約 1.5 Mbps）
//!
//! 手機每幾秒送一次 `gstream` 表示還在聽（由手機執行緒直接寫入 [`AudioWants`]），10 秒沒更新就停止錄音。

use crate::phone_panel::{AudioWant, AudioWants};
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const SRC_RATE: u32 = 48_000;
const WANT_TTL: Duration = Duration::from_secs(10);
const MAX_PAYLOAD: usize = 1200;

/// 串流狀態（手機與主控台設定頁顯示）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StreamStatus {
    /// 0 沒有手機在聽 1 串流魔獸聲音 2 串流系統全部聲音 3 錯誤
    pub state: u8,
    pub text: String,
    pub listeners: usize,
}

pub struct GameAudio {
    pub status: Arc<Mutex<StreamStatus>>,
}

impl GameAudio {
    pub fn start(wants: AudioWants) -> Self {
        let status = Arc::new(Mutex::new(StreamStatus { state: 0, text: "沒有手機在聽".into(), listeners: 0 }));
        let st = Arc::clone(&status);
        let _ = thread::Builder::new().name("game-audio".to_owned()).spawn(move || run(wants, st));
        Self { status }
    }

    pub fn status(&self) -> StreamStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

fn fresh_wants(wants: &AudioWants) -> Vec<AudioWant> {
    let Ok(mut w) = wants.lock() else { return Vec::new() };
    w.retain(|x| x.at.elapsed() < WANT_TTL);
    w.clone()
}

fn set_status(st: &Arc<Mutex<StreamStatus>>, state: u8, text: impl Into<String>, listeners: usize) {
    if let Ok(mut s) = st.lock() {
        *s = StreamStatus { state, text: text.into(), listeners };
    }
}

fn run(wants: AudioWants, status: Arc<Mutex<StreamStatus>>) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        set_status(&status, 3, "無法建立串流 UDP", 0);
        return;
    };
    loop {
        if fresh_wants(&wants).is_empty() {
            set_status(&status, 0, "沒有手機在聽", 0);
            thread::sleep(Duration::from_millis(300));
            continue;
        }
        match platform::Capture::open() {
            Ok(mut cap) => {
                let mode = cap.mode;
                // 錄的是哪一個魔獸程序：魔獸重開後 PID 會變，要重新開錄音，否則一直錄到已結束的舊程序（沒聲音）
                let opened_pid = if mode == 1 { platform::wow_pid() } else { None };
                let label = if mode == 1 { "串流魔獸聲音" } else { "串流系統全部聲音（找不到魔獸程式）" };
                let mut pk = Packer::default();
                let mut last_check = Instant::now();
                let mut listeners = fresh_wants(&wants);
                set_status(&status, mode, label, listeners.len());
                loop {
                    let frames = match cap.read() {
                        Ok(f) => f,
                        Err(e) => {
                            set_status(&status, 3, format!("錄音中斷：{e}"), listeners.len());
                            thread::sleep(Duration::from_secs(1));
                            break;
                        }
                    };
                    if !frames.is_empty() {
                        pk.push(&frames, &listeners, &sock);
                    }
                    if last_check.elapsed() >= Duration::from_millis(500) {
                        last_check = Instant::now();
                        listeners = fresh_wants(&wants);
                        if listeners.is_empty() {
                            break;
                        }
                        // 原本錄全部聲音、後來魔獸開了 → 改成只錄魔獸
                        if mode == 2 && platform::wow_pid().is_some() {
                            break;
                        }
                        // 魔獸關掉或重開 → 重新開錄音
                        if mode == 1 && platform::wow_pid() != opened_pid {
                            break;
                        }
                        set_status(&status, mode, label, listeners.len());
                    }
                }
            }
            Err(e) => {
                set_status(&status, 3, format!("無法錄音：{e}"), fresh_wants(&wants).len());
                thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

/// 把 48 kHz 立體聲 i16 轉成各品質的封包並送出
#[derive(Default)]
struct Packer {
    seq: u32,
}

impl Packer {
    fn push(&mut self, stereo48: &[i16], listeners: &[AudioWant], sock: &UdpSocket) {
        let want = |q: u8| listeners.iter().filter(move |w| w.quality == q).map(|w| w.addr);
        let low: Vec<SocketAddr> = want(1).collect();
        let high: Vec<SocketAddr> = want(2).collect();
        self.seq = self.seq.wrapping_add(1);
        if !high.is_empty() {
            for p in packets(stereo48, 2, SRC_RATE, self.seq) {
                for a in &high {
                    let _ = sock.send_to(&p, a);
                }
            }
        }
        if !low.is_empty() {
            let mono = downmix_24k(stereo48);
            for p in packets(&mono, 1, SRC_RATE / 2, self.seq) {
                for a in &low {
                    let _ = sock.send_to(&p, a);
                }
            }
        }
    }
}

/// 48 kHz 立體聲 → 24 kHz 單聲道（每兩個取樣點、左右聲道平均）
pub fn downmix_24k(stereo48: &[i16]) -> Vec<i16> {
    stereo48
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| ((c[0] as i32 + c[1] as i32 + c[2] as i32 + c[3] as i32) / 4) as i16)
        .collect()
}

/// 切成不超過 MAX_PAYLOAD 的封包；序號高位放本批序號、低 8 位放第幾片
pub fn packets(samples: &[i16], channels: u8, rate: u32, seq: u32) -> Vec<Vec<u8>> {
    let per = (MAX_PAYLOAD / 2 / channels as usize) * channels as usize;
    samples
        .chunks(per.max(channels as usize))
        .enumerate()
        .map(|(i, chunk)| {
            let mut p = Vec::with_capacity(12 + chunk.len() * 2);
            p.extend_from_slice(b"GA");
            p.push(1);
            p.push(channels);
            p.extend_from_slice(&rate.to_le_bytes());
            p.extend_from_slice(&(seq.wrapping_shl(8) | (i as u32 & 0xFF)).to_le_bytes());
            for s in chunk {
                p.extend_from_slice(&s.to_le_bytes());
            }
            p
        })
        .collect()
}

#[cfg(windows)]
pub mod platform {
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::{implement, Interface, PCWSTR};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
        IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
        AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
        PROCESS_LOOPBACK_MODE, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
        WAVE_FORMAT_PCM,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IAgileObject, IAgileObject_Impl, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

    /// 魔獸世界的程序 ID（依視窗標題找）
    pub fn wow_pid() -> Option<u32> {
        let titles = ["魔獸世界\0", "World of Warcraft\0", "魔兽世界\0"];
        unsafe {
            for title in titles {
                let wide: Vec<u16> = title.encode_utf16().collect();
                if let Ok(hwnd) = FindWindowW(None, PCWSTR(wide.as_ptr())) {
                    if !hwnd.0.is_null() {
                        let mut pid = 0u32;
                        GetWindowThreadProcessId(hwnd, Some(&mut pid));
                        if pid != 0 {
                            return Some(pid);
                        }
                    }
                }
            }
        }
        None
    }

    fn format() -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: super::SRC_RATE,
            nAvgBytesPerSec: super::SRC_RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        }
    }

    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    struct Done(std::sync::Mutex<Option<mpsc::Sender<()>>>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(
            &self,
            _op: Option<&IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            if let Some(tx) = self.0.lock().ok().and_then(|mut g| g.take()) {
                let _ = tx.send(());
            }
            Ok(())
        }
    }

    impl IAgileObject_Impl for Done_Impl {}

    /// PROPVARIANT 的 VT_BLOB 版本（與系統結構同大小、同排列）
    #[repr(C)]
    struct BlobVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        cb: u32,
        data: *const u8,
    }
    const VT_BLOB: u16 = 65;

    unsafe fn process_client(pid: u32, which: PROCESS_LOOPBACK_MODE) -> windows::core::Result<IAudioClient> {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: which,
                },
            },
        };
        let blob = BlobVariant {
            vt: VT_BLOB,
            r1: 0,
            r2: 0,
            r3: 0,
            cb: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            data: &mut params as *mut _ as *const u8,
        };
        let (tx, rx) = mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Done(std::sync::Mutex::new(Some(tx))).into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&blob as *const BlobVariant as *const windows::core::PROPVARIANT),
            &handler,
        )?;
        rx.recv_timeout(Duration::from_secs(3))
            .map_err(|_| windows::core::Error::new(windows::core::HRESULT(-1), "啟用程序錄音逾時"))?;
        let mut hr = windows::core::HRESULT(0);
        let mut unk = None;
        op.GetActivateResult(&mut hr, &mut unk)?;
        hr.ok()?;
        unk.ok_or_else(|| windows::core::Error::new(windows::core::HRESULT(-1), "沒有取得音訊介面"))?.cast()
    }

    unsafe fn system_client() -> windows::core::Result<IAudioClient> {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        dev.Activate::<IAudioClient>(CLSCTX_ALL, None)
    }

    pub struct Capture {
        _client: IAudioClient,
        capture: IAudioCaptureClient,
        event: Option<HANDLE>,
        /// 1 只錄魔獸 2 系統全部聲音
        pub mode: u8,
    }

    // COM 物件只在建立它的串流執行緒使用
    unsafe impl Send for Capture {}

    impl Capture {
        pub fn open() -> Result<Self, String> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let fmt = format();
                if let Some(pid) = wow_pid() {
                    if let Ok(c) = Self::open_pid(pid) {
                        return Ok(c);
                    }
                }
                let client = system_client().map_err(|e| e.to_string())?;
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK
                            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                        2_000_000,
                        0,
                        &fmt,
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                let capture: IAudioCaptureClient = client.GetService().map_err(|e| e.to_string())?;
                client.Start().map_err(|e| e.to_string())?;
                Ok(Self { _client: client, capture, event: None, mode: 2 })
            }
        }

        /// 錄整台電腦的聲音（主控台自己的除外）；在音量控制之前擷取，電腦靜音也錄得到
        pub fn open_all() -> Result<Self, String> {
            Self::open_process(std::process::id(), PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE)
        }

        /// 只錄指定程序（含子程序）的聲音
        pub fn open_pid(pid: u32) -> Result<Self, String> {
            Self::open_process(pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE)
        }

        fn open_process(pid: u32, which: PROCESS_LOOPBACK_MODE) -> Result<Self, String> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let fmt = format();
                let client = process_client(pid, which).map_err(|e| e.to_string())?;
                let ev = CreateEventW(None, false, false, None).map_err(|e| e.to_string())?;
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        2_000_000,
                        0,
                        &fmt,
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                client.SetEventHandle(ev).map_err(|e| e.to_string())?;
                let capture: IAudioCaptureClient = client.GetService().map_err(|e| e.to_string())?;
                client.Start().map_err(|e| e.to_string())?;
                Ok(Self { _client: client, capture, event: Some(ev), mode: 1 })
            }
        }

        /// 讀目前累積的 48 kHz 立體聲取樣；沒有資料時最多等 20 毫秒
        pub fn read(&mut self) -> Result<Vec<i16>, String> {
            unsafe {
                match self.event {
                    Some(ev) => {
                        let _ = WaitForSingleObject(ev, 20) == WAIT_OBJECT_0;
                    }
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
                let mut out = Vec::new();
                loop {
                    let n = self.capture.GetNextPacketSize().map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                        .map_err(|e| e.to_string())?;
                    let count = frames as usize * 2;
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                        out.resize(out.len() + count, 0);
                    } else {
                        out.extend_from_slice(std::slice::from_raw_parts(data as *const i16, count));
                    }
                    self.capture.ReleaseBuffer(frames).map_err(|e| e.to_string())?;
                }
                Ok(out)
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn wow_pid() -> Option<u32> {
        None
    }
    pub struct Capture {
        pub mode: u8,
    }
    impl Capture {
        pub fn open() -> Result<Self, String> {
            Err("只支援 Windows".into())
        }
        #[allow(dead_code)]
        pub fn open_pid(_pid: u32) -> Result<Self, String> {
            Err("只支援 Windows".into())
        }
        pub fn read(&mut self) -> Result<Vec<i16>, String> {
            Ok(Vec::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_small_and_tagged() {
        let stereo: Vec<i16> = (0..1920).map(|i| i as i16).collect();
        let ps = packets(&stereo, 2, 48_000, 5);
        assert!(ps.iter().all(|p| p.len() <= 12 + MAX_PAYLOAD));
        assert_eq!(ps.iter().map(|p| (p.len() - 12) / 2).sum::<usize>(), stereo.len());
        assert_eq!(&ps[0][..4], &[b'G', b'A', 1, 2]);
        assert_eq!(u32::from_le_bytes(ps[0][4..8].try_into().unwrap()), 48_000);
        assert_eq!(u32::from_le_bytes(ps[1][8..12].try_into().unwrap()), (5 << 8) | 1);
        // 每片都是完整的立體聲取樣對
        assert!(ps.iter().all(|p| ((p.len() - 12) / 2) % 2 == 0));
    }

    /// 實機測試：cargo test capture_smoke -- --ignored --nocapture
    #[test]
    #[ignore]
    fn capture_smoke() {
        let mut cap = platform::Capture::open().expect("open");
        let t = Instant::now();
        let mut n = 0usize;
        while t.elapsed() < Duration::from_secs(2) {
            n += cap.read().expect("read").len();
        }
        let secs = n as f64 / 2.0 / SRC_RATE as f64;
        println!("mode={} 取樣 {} 個 ≈ {:.2} 秒", cap.mode, n, secs);
        // 程序錄音路徑：錄自己這個程序（沒有聲音也應該能啟用、讀到靜音或空資料）
        let mut own = platform::Capture::open_pid(std::process::id()).expect("process loopback");
        let t = Instant::now();
        let mut m = 0usize;
        while t.elapsed() < Duration::from_millis(500) {
            m += own.read().expect("read own").len();
        }
        println!("程序錄音 mode={} 讀到 {} 個取樣", own.mode, m);
    }

    /// 實機診斷：錄魔獸 3 秒，印出最大音量（cargo test wow_level_smoke -- --ignored --nocapture）
    #[test]
    #[ignore]
    fn wow_level_smoke() {
        let mut cap = platform::Capture::open().expect("open");
        let t = Instant::now();
        let (mut n, mut peak) = (0usize, 0i32);
        while t.elapsed() < Duration::from_secs(3) {
            let f = cap.read().expect("read");
            n += f.len();
            peak = peak.max(f.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0));
        }
        println!("mode={} 取樣 {} 個，最大振幅 {} / 32767", cap.mode, n, peak);
    }

    /// 實機測試：串流到本機 UDP，確認收得到封包（cargo test stream_smoke -- --ignored --nocapture）
    #[test]
    #[ignore]
    fn stream_smoke() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let wants: AudioWants = Arc::new(Mutex::new(vec![AudioWant {
            addr: rx.local_addr().unwrap(),
            at: Instant::now(),
            quality: 1,
        }]));
        let ga = GameAudio::start(Arc::clone(&wants));
        let mut buf = [0u8; 2048];
        let t = Instant::now();
        let (mut pk, mut samples, mut peak) = (0usize, 0usize, 0i32);
        while t.elapsed() < Duration::from_secs(2) {
            if let Ok(n) = rx.recv(&mut buf) {
                assert_eq!(&buf[..4], &[b'G', b'A', 1, 1]);
                pk += 1;
                samples += (n - 12) / 2;
                for c in buf[12..n].chunks_exact(2) {
                    peak = peak.max((i16::from_le_bytes([c[0], c[1]]) as i32).abs());
                }
            }
        }
        println!("狀態 {:?}；2 秒收到 {pk} 包、{samples} 個取樣（應約 48000），最大振幅 {peak}", ga.status());
        assert!(pk > 0);
    }

    #[test]
    fn downmix_halves_rate_and_averages() {
        let m = downmix_24k(&[100, 300, 200, 400, -8, -8, -8, -8]);
        assert_eq!(m, vec![250, -8]);
    }
}
