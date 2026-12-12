//! Windows 全域 `F8` 熱鍵採色校準監聽器（Phase 3）。
//!
//! 職責單一：
//! - 在獨立背景執行緒執行 Win32 訊息迴圈並註冊 `F8`（`HOTKEY_ID = 0x7b12`, `MOD_NOREPEAT`）。
//! - 按下 `F8` 時即時讀取滑鼠游標座標與 1×1 螢幕像素 RGB，透過有界 channel 回報給 UI。
//! - 停止或釋放時以 `WM_QUIT` 喚醒並 `UnregisterHotKey`，絕不殘留系統熱鍵。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

/// F8 全域監聽事件
#[derive(Debug, Clone)]
pub enum F8Event {
    Ready,
    Captured { x: i32, y: i32, rgb: (u8, u8, u8) },
    CaptureError(String),
    Error(String),
    Stopped,
}

/// F8 全域採集控制器
pub struct F8HotkeyListener {
    stop_flag: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    event_rx: Option<mpsc::Receiver<F8Event>>,
    handle: Option<JoinHandle<()>>,
}

impl F8HotkeyListener {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            thread_id: Arc::new(AtomicU32::new(0)),
            event_rx: None,
            handle: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some() && !self.stop_flag.load(Ordering::Relaxed)
    }

    /// 啟動 F8 全域採色監聽
    pub fn start(&mut self) -> Result<(), String> {
        self.stop();

        #[cfg(not(windows))]
        {
            return Err("F8 全域採集目前僅支援 Windows 平台。".to_owned());
        }

        #[cfg(windows)]
        {
            let stop_flag = Arc::new(AtomicBool::new(false));
            let thread_id = Arc::new(AtomicU32::new(0));
            let (tx, rx) = mpsc::sync_channel::<F8Event>(32);

            let worker_stop = Arc::clone(&stop_flag);
            let worker_tid = Arc::clone(&thread_id);
            let handle = thread::Builder::new()
                .name("f8-hotkey-capture".to_owned())
                .spawn(move || {
                    win_impl::run_f8_loop(worker_stop, worker_tid, tx);
                })
                .map_err(|err| format!("無法建立 F8 採集背景執行緒：{}", err))?;

            self.stop_flag = stop_flag;
            self.thread_id = thread_id;
            self.event_rx = Some(rx);
            self.handle = Some(handle);
            Ok(())
        }
    }

    /// 停止 F8 全域監聽並解除系統熱鍵
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            let tid = self.thread_id.load(Ordering::SeqCst);
            if tid != 0 {
                win_impl::post_quit(tid);
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.thread_id.store(0, Ordering::SeqCst);
    }

    /// 拉取最新 F8 事件
    pub fn poll_events(&mut self, max_items: usize) -> Vec<F8Event> {
        let mut out = Vec::new();
        if let Some(rx) = &self.event_rx {
            for _ in 0..max_items {
                match rx.try_recv() {
                    Ok(ev) => out.push(ev),
                    Err(_) => break,
                }
            }
        }
        out
    }
}

impl Drop for F8HotkeyListener {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
mod win_impl {
    use super::F8Event;
    use crate::vision::capture_pixel_rgb;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{mpsc, Arc};
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, VK_F8,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
        WM_QUIT,
    };

    /// 與 Python 版保持一致的熱鍵 ID，避免與 F9/F10 衝突
    const HOTKEY_ID_F8: i32 = 0x7b12;

    pub fn post_quit(tid: u32) {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }

    pub fn run_f8_loop(
        stop_flag: Arc<AtomicBool>,
        thread_id: Arc<AtomicU32>,
        tx: mpsc::SyncSender<F8Event>,
    ) {
        unsafe {
            // 強制初始化本執行緒的 Win32 訊息佇列，確保 stop() 的 PostThreadMessageW 能送達
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let tid = GetCurrentThreadId();
            thread_id.store(tid, Ordering::SeqCst);

            if stop_flag.load(Ordering::Relaxed) {
                let _ = tx.try_send(F8Event::Stopped);
                return;
            }

            if let Err(err) = RegisterHotKey(None, HOTKEY_ID_F8, MOD_NOREPEAT, u32::from(VK_F8.0)) {
                let _ = tx.try_send(F8Event::Error(format!(
                    "無法註冊全域 F8（可能已被 Python 版或其他程式占用）：{}",
                    err
                )));
                thread_id.store(0, Ordering::SeqCst);
                let _ = tx.try_send(F8Event::Stopped);
                return;
            }

            let _ = tx.try_send(F8Event::Ready);

            while !stop_flag.load(Ordering::Relaxed) {
                let res = GetMessageW(&mut msg, None, 0, 0);
                if res.0 <= 0 {
                    // 0 = WM_QUIT，-1 = 系統錯誤，皆應安全結束
                    break;
                }
                if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID_F8 {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut pt = POINT::default();
                    if let Err(err) = GetCursorPos(&mut pt) {
                        let _ = tx.try_send(F8Event::CaptureError(format!(
                            "GetCursorPos 失敗：{}",
                            err
                        )));
                        continue;
                    }
                    match capture_pixel_rgb(pt.x, pt.y) {
                        Ok(rgb) => {
                            let _ = tx.try_send(F8Event::Captured {
                                x: pt.x,
                                y: pt.y,
                                rgb,
                            });
                        }
                        Err(err) => {
                            let _ = tx.try_send(F8Event::CaptureError(err));
                        }
                    }
                }
            }

            let _ = UnregisterHotKey(None, HOTKEY_ID_F8);
            thread_id.store(0, Ordering::SeqCst);
            let _ = tx.try_send(F8Event::Stopped);
        }
    }
}
