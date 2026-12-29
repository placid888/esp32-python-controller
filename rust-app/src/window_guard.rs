//! 主視窗縮到看不見時自動拉回主螢幕。
//!
//! 視窗最小化時如果螢幕縮放比例變了（S31 副屏接上或拔掉），winit 會拿當時的 0×0 去換算，
//! 還原後只剩一條 16×39 的標題列，看起來就像程式打不開。

use std::time::Duration;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONULL};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, IsIconic, IsWindowVisible, SetWindowPos, SystemParametersInfoW, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

const EVERY: Duration = Duration::from_secs(2);
/// 比這個小就當作看不見；正常最小是 720×480
const TINY: (i32, i32) = (300, 200);
/// 拉回來時多大（100% 縮放時）
const SIZE: (i32, i32) = (1040, 720);

fn tiny(w: i32, h: i32) -> bool {
    w < TINY.0 || h < TINY.1
}

/// 放在主螢幕可用範圍的中間，不會比它大：（左, 上, 寬, 高）
fn place(work: RECT, dpi: u32) -> (i32, i32, i32, i32) {
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let scale = |n: i32| n * dpi.max(96) as i32 / 96;
    let (w, h) = (scale(SIZE.0).min(ww), scale(SIZE.1).min(wh));
    (work.left + (ww - w) / 2, work.top + (wh - h) / 2, w, h)
}

/// 縮到看不見、或不在任何螢幕上就拉回來；最小化是使用者自己縮的，不動
pub fn rescue(h: HWND) -> bool {
    unsafe {
        let mut c = RECT::default();
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetClientRect(h, &mut c).is_err() {
            return false;
        }
        if !tiny(c.right, c.bottom) && !MonitorFromWindow(h, MONITOR_DEFAULTTONULL).is_invalid() {
            return false;
        }
        let mut work = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut work as *mut RECT).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_err() {
            return false;
        }
        // 換到縮放比例不同的螢幕時大小又會被改，所以到了那邊再設一次
        for _ in 0..2 {
            let (x, y, w, t) = place(work, GetDpiForWindow(h));
            let _ = SetWindowPos(h, HWND::default(), x, y, w, t, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    true
}

pub fn watch(title: String) {
    let _ = std::thread::Builder::new().name("window-guard".to_owned()).spawn(move || loop {
        std::thread::sleep(EVERY);
        if let Ok(h) = unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(title.as_str())) } {
            rescue(h);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_a_lost_window_in_the_middle_of_the_main_screen() {
        assert!(tiny(0, 0) && tiny(1024, 0) && !tiny(720, 480));
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(place(work, 96), (440, 156, 1040, 720));
        // 150% 時放不下就縮到剛好
        assert_eq!(place(work, 144), (180, 0, 1560, 1032));
        let small = RECT { left: -1024, top: 130, right: 0, bottom: 730 };
        assert_eq!(place(small, 96), (-1024, 130, 1024, 600));
    }

    /// 真的開一個縮成一條的視窗，看會不會拉回來
    #[test]
    #[ignore = "會在螢幕上閃一下視窗"]
    fn rescues_a_real_window() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SWP_NOSENDCHANGING, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_VISIBLE};
        unsafe {
            let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), w!("window-guard-test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 16, 39, None, None, None, None).unwrap();
            let size = || {
                let mut c = RECT::default();
                GetClientRect(h, &mut c).unwrap();
                (c.right, c.bottom)
            };
            // 跟真的那次一樣大，也試試完全不在螢幕上的
            for (x, y, w, t) in [(100, 100, 16, 39), (-30000, -30000, 800, 600)] {
                SetWindowPos(h, HWND::default(), x, y, w, t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING).unwrap();
                let bad = size();
                assert!(rescue(h), "{bad:?}");
                let now = size();
                println!("{bad:?} → {now:?}");
                assert!(!tiny(now.0, now.1) && !MonitorFromWindow(h, MONITOR_DEFAULTTONULL).is_invalid());
                assert!(!rescue(h), "正常的不要動");
            }
            DestroyWindow(h).unwrap();
        }
    }
}
