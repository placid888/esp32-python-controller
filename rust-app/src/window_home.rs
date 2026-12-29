//! S31 在遊戲模式時，把留在副屏上的視窗搬回主螢幕。
//!
//! 副屏那時不顯示電腦畫面，但 Windows 還是當它接著，視窗留在那裡就看不到也拖不回來；
//! 之後才開、又跑到那邊的也一樣處理。縮到最小的不動，打開後才搬。

use crate::board::S31State;
use crate::remote_input::platform::wow_window;
use crate::side_turn;
use crate::vision::Rect;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, IsHungAppWindow, IsIconic, IsWindowVisible, IsZoomed, SetWindowPos, ShowWindow,
    SystemParametersInfoW, GWL_EXSTYLE, GWL_STYLE, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_THICKFRAME,
};

const EVERY: Duration = Duration::from_millis(700);
/// 搬了又自己跑回去的，試這麼多次就不再管它，等下次切進遊戲模式再說
const TRIES: u8 = 3;
/// 一次搬好幾個時，每個錯開一點，標題列才都看得到
const STEP: i32 = 36;

static ON: AtomicBool = AtomicBool::new(true);
/// 搬了幾個，等畫面迴圈來拿去寫記錄
static MOVED: Mutex<usize> = Mutex::new(0);

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn take_moved() -> usize {
    MOVED.lock().map(|mut n| std::mem::take(&mut *n)).unwrap_or_default()
}

/// 放主螢幕中間，第 n 個往右下錯開；放不下就縮小：（左, 上, 寬, 高）
fn place(w: i32, h: i32, work: RECT, n: i32) -> (i32, i32, i32, i32) {
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = (w.clamp(1, ww.max(1)), h.clamp(1, wh.max(1)));
    let at = |room: i32| (room / 2 + n % 6 * STEP).min(room);
    (work.left + at(ww - w), work.top + at(wh - h), w, h)
}

/// 是不是一般程式的視窗；桌面、工作列、提示框、選單、點不到的覆蓋層都不算
fn is_program(style: u32, ex: u32, class: &str) -> bool {
    const SHELL: [&str; 5] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow"];
    let framed = style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0;
    let helper = ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0;
    !SHELL.contains(&class) && ex & WS_EX_TRANSPARENT.0 == 0 && (framed || !helper)
}

/// 大部分在哪個螢幕上
fn screen_of(h: HWND) -> Option<Rect> {
    let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let r = unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONULL);
        if m.is_invalid() || !GetMonitorInfoW(m, &mut i).as_bool() {
            return None;
        }
        i.rcMonitor
    };
    Some(Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
}

fn wants_moving(h: HWND, side: Rect) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || screen_of(h) != Some(side) {
            return false;
        }
        // 看得見卻沒畫出來的：別的虛擬桌面、暫停中的市集程式
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast::<c_void>(), 4);
        let mut name = [0u16; 64];
        let n = GetClassNameW(h, &mut name).max(0) as usize;
        cloaked == 0
            && is_program(GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32, &String::from_utf16_lossy(&name[..n]))
            && !IsHungAppWindow(h).as_bool() // 當掉的會把我們也卡住
    }
}

/// 副屏上要搬的視窗，由上層到下層
fn left_there(side: Rect) -> Vec<HWND> {
    unsafe extern "system" fn add(h: HWND, out: LPARAM) -> BOOL {
        (*(out.0 as *mut Vec<HWND>)).push(h);
        TRUE
    }
    let mut v: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut v as *mut _ as isize));
    }
    v.retain(|h| wants_moving(*h, side));
    v
}

/// 搬一個到主螢幕，不搶焦點；under 有給就排在那個視窗底下
fn bring(h: HWND, n: i32, under: Option<HWND>) -> bool {
    unsafe {
        let mut work = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut work as *mut RECT).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_err() {
            return false;
        }
        if IsZoomed(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        // 永遠在最上層的（子母畫面）保持原本的層級
        let under = under.filter(|_| GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0);
        let how = if under.is_some() { SWP_NOACTIVATE } else { SWP_NOACTIVATE | SWP_NOZORDER };
        // 換到縮放比例不同的螢幕時大小會被改，所以到了那邊再放一次
        for _ in 0..2 {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_err() {
                return false;
            }
            let (x, y, w, t) = place(r.right - r.left, r.bottom - r.top, work, n);
            // 用系統管理員身分開的程式，Windows 不讓我們搬
            if SetWindowPos(h, under.unwrap_or_default(), x, y, w, t, how).is_err() {
                return false;
            }
        }
        true
    }
}

#[derive(Default)]
struct Mover {
    /// 上一次看到 S31 時是不是遊戲模式
    game: bool,
    tried: HashMap<isize, u8>,
}

impl Mover {
    /// 剛切進遊戲模式就回 true；S31 一時沒回應不算離開
    fn enters(&mut self, alive: bool, game: bool) -> bool {
        if !alive {
            return false;
        }
        let new = game && !self.game;
        self.game = game;
        if new || !game {
            self.tried.clear();
        }
        new
    }

    fn may_try(&mut self, h: isize) -> bool {
        let n = self.tried.entry(h).or_default();
        *n += 1;
        *n <= TRIES
    }

    fn sweep(&mut self, side: Rect, entering: bool) -> usize {
        let wow = wow_window();
        // 剛切進來時墊在魔獸底下，不要蓋住遊戲；之後才開的是使用者正要用的，照原本的層級
        let mut under = wow.filter(|w| entering && unsafe { !IsIconic(*w).as_bool() });
        let mut moved = 0;
        for h in left_there(side) {
            // 魔獸自己不搬，會改到色塊位置
            if Some(h) == wow || !self.may_try(h.0 as isize) || !bring(h, moved as i32, under) {
                continue;
            }
            moved += 1;
            if under.is_some() {
                under = Some(h);
            }
        }
        moved
    }
}

pub fn watch(state: Arc<Mutex<S31State>>) {
    // 截圖模式不要動使用者的視窗
    if crate::ui_snapshot::snapshot_dir().is_some() {
        return;
    }
    let _ = std::thread::Builder::new().name("window-home".to_owned()).spawn(move || {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut m = Mover::default();
        let mut entering = false;
        loop {
            std::thread::sleep(EVERY);
            let (alive, game) = state.lock().map(|s| (s.alive(), s.game)).unwrap_or_default();
            entering |= m.enters(alive, game);
            if !alive || !game {
                entering = false;
                continue;
            }
            // 正在拖東西時等放開再說
            let dragging = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
            if dragging || !ON.load(Ordering::Relaxed) {
                continue;
            }
            // 只有 S31 一個螢幕時沒有地方可以搬
            if let Some(side) = side_turn::extra() {
                let n = m.sweep(side, entering);
                if let Ok(mut t) = MOVED.lock() {
                    *t += n;
                }
            }
            entering = false;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lands_inside_the_main_screen() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(place(1000, 600, work, 0), (460, 216, 1000, 600));
        assert_eq!(place(1000, 600, work, 2), (532, 288, 1000, 600));
        for n in 0..20 {
            for (w, h) in [(300, 200), (1900, 1000), (4000, 3000), (0, 0)] {
                let (x, y, w, h) = place(w, h, work, n);
                assert!(x >= 0 && y >= 0 && x + w <= 1920 && y + h <= 1032 && w > 0 && h > 0, "{n}");
            }
        }
    }

    #[test]
    fn only_real_programs() {
        let (cap, tool) = (WS_CAPTION.0 | WS_THICKFRAME.0, WS_EX_TOOLWINDOW.0);
        assert!(is_program(cap, 0, "Chrome_WidgetWin_1"));
        assert!(is_program(0, 0, "Chrome_WidgetWin_1"), "全螢幕影片沒有標題列");
        assert!(is_program(WS_THICKFRAME.0, tool, "x"), "可以拉大小的浮動視窗");
        assert!(!is_program(0, tool, "tooltips_class32"));
        assert!(!is_program(0, WS_EX_NOACTIVATE.0, "x"));
        assert!(!is_program(cap, WS_EX_TRANSPARENT.0, "x"), "點不到的覆蓋層");
        assert!(!is_program(0, 0, "Shell_SecondaryTrayWnd") && !is_program(0, 0, "WorkerW"));
    }

    #[test]
    fn notices_the_switch_and_gives_up_on_stubborn_ones() {
        let mut m = Mover::default();
        assert!(!m.enters(true, false) && m.enters(true, true));
        assert!(!m.enters(true, true));
        assert!(!m.enters(false, false) && !m.enters(true, true), "Wi-Fi 閃一下不算");
        assert_eq!((0..5).filter(|_| m.may_try(7)).count(), 3);
        assert!(m.may_try(8));
        assert!(!m.enters(true, false) && m.enters(true, true) && m.may_try(7), "下次切進來重新算");
    }

    /// 真的開視窗搬搬看：一般、最大化、比螢幕大
    #[test]
    #[ignore = "會在螢幕上閃一下視窗"]
    fn moves_real_windows() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindow, GW_HWNDNEXT, SW_SHOWMAXIMIZED, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE};
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut work = RECT::default();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut work as *mut RECT).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).unwrap();
            let open = |x, y, w, h| CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("window-home-test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x, y, w, h, None, None, None, None).unwrap();
            let (a, b, top) = (open(20, 20, 400, 300), open(-200, 10, 5000, 4000), open(0, 0, 300, 200));
            let _ = ShowWindow(a, SW_SHOWMAXIMIZED);
            assert!(IsZoomed(a).as_bool() && wants_moving(a, screen_of(a).unwrap()));
            let front = GetForegroundWindow();
            for (n, h) in [a, b].into_iter().enumerate() {
                assert!(bring(h, n as i32, Some(top)));
                let mut r = RECT::default();
                GetWindowRect(h, &mut r).unwrap();
                println!("{r:?} 在 {work:?}");
                assert!(!IsZoomed(h).as_bool() && r.left >= work.left && r.top >= work.top && r.right <= work.right && r.bottom <= work.bottom);
                let mut next = GetWindow(top, GW_HWNDNEXT).unwrap();
                while !IsWindowVisible(next).as_bool() {
                    let mut name = [0u16; 64];
                    let n = GetClassNameW(next, &mut name) as usize;
                    println!("中間隔著隱藏的 {}", String::from_utf16_lossy(&name[..n]));
                    next = GetWindow(next, GW_HWNDNEXT).unwrap();
                }
                assert_eq!(next, h, "排在遊戲底下");
            }
            assert_eq!(GetForegroundWindow(), front, "不搶焦點");
            for h in [a, b, top] {
                DestroyWindow(h).unwrap();
            }
        }
    }

    /// 在副屏上開一般和最大化的視窗，搬到縮放比例不同的主螢幕
    #[test]
    #[ignore = "要同時接著主螢幕和 S31 副屏"]
    fn moves_across_screens() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SW_SHOWMAXIMIZED, WS_OVERLAPPEDWINDOW, WS_VISIBLE};
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let side = side_turn::extra().expect("找不到副屏");
            for big in [false, true] {
                let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), w!("window-home-test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, side.left + 60, side.top + 60, 700, 400, None, None, None, None).unwrap();
                if big {
                    let _ = ShowWindow(h, SW_SHOWMAXIMIZED);
                }
                assert!(left_there(side).contains(&h));
                assert!(bring(h, 0, None));
                let (mut r, on) = (RECT::default(), screen_of(h).unwrap());
                GetWindowRect(h, &mut r).unwrap();
                println!("副屏 {side:?} → {r:?} 在 {on:?}");
                assert!((on.left, on.top) == (0, 0) && !left_there(side).contains(&h) && !IsZoomed(h).as_bool());
                assert!(r.left >= 0 && r.top >= 0 && r.right <= on.width && r.bottom <= on.height);
                DestroyWindow(h).unwrap();
            }
        }
    }

    /// 只列出現在會搬幾個，不動它們
    #[test]
    #[ignore = "要接著 S31 副屏"]
    fn lists_what_is_on_the_side_screen() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let side = side_turn::extra();
        println!("副屏 {side:?}，要搬 {:?} 個", side.map(|s| left_there(s).len()));
    }
}
