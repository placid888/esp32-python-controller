//! 副屏直立：把 S31 立起來看直式影片。
//!
//! Windows 把那個螢幕轉成 600×1024，這裡再把畫面轉回板子的 1024×600 送出去，觸控照著反算。
//! 只暫時改，不寫進登錄檔，登出或重開機就回到橫的。

use crate::side_screen::{H, W};
use crate::vision::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// 立起來時 S31 的右邊朝下；預設左邊朝下
static RIGHT_DOWN: AtomicBool = AtomicBool::new(false);
/// 剛轉完的結果，等畫面迴圈來拿
static DONE: Mutex<Option<Result<bool, String>>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn set_right_down(on: bool) {
    RIGHT_DOWN.store(on, Ordering::Relaxed);
}

pub fn is_upright(r: Rect) -> bool {
    (r.width, r.height) == (H, W)
}

/// 板子上的點 → 直立桌面上的點
fn spot(x: i32, y: i32, right_down: bool) -> (i32, i32) {
    if right_down { (H - 1 - y, x) } else { (y, W - 1 - x) }
}

/// 觸控：板子座標 → 電腦桌面座標。直立時剛好 1:1，沒有黑邊
pub fn to_desktop(x: i32, y: i32, r: Rect) -> (i32, i32) {
    let (px, py) = spot(x.clamp(0, W - 1), y.clamp(0, H - 1), RIGHT_DOWN.load(Ordering::Relaxed));
    (r.left + px, r.top + py)
}

/// 600×1024 的 BGRA 轉成板子的 1024×600
pub fn lay_down(bgra: &[u8]) -> Option<Vec<u8>> {
    turn_pixels(bgra, RIGHT_DOWN.load(Ordering::Relaxed))
}

fn turn_pixels(bgra: &[u8], right_down: bool) -> Option<Vec<u8>> {
    let size = (W * H * 4) as usize;
    if bgra.len() != size {
        return None;
    }
    let mut out = vec![0u8; size];
    for (y, row) in out.chunks_exact_mut(W as usize * 4).enumerate() {
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let (px, py) = spot(x as i32, y as i32, right_down);
            let at = (py * H + px) as usize * 4;
            p.copy_from_slice(&bgra[at..at + 4]);
        }
    }
    Some(out)
}

/// 副屏挑哪個螢幕：有非主螢幕就用它，沒有才用主螢幕
fn pick<T: Copy>(screens: &[(Rect, bool, T)], size: (i32, i32)) -> Option<(Rect, bool, T)> {
    let fits = |s: &&(Rect, bool, T)| (s.0.width, s.0.height) == size;
    screens.iter().filter(fits).find(|s| !s.1).or_else(|| screens.iter().find(fits)).copied()
}

/// 現在是不是直的；Some(true)＝連主螢幕也是它
pub fn standing() -> Option<bool> {
    pick(&platform::screens(), (H, W)).map(|s| s.1)
}

/// 當成延伸螢幕的 S31，橫的直的都算；它是主螢幕或沒接就沒有
pub fn extra() -> Option<Rect> {
    let all = platform::screens();
    [(W, H), (H, W)].into_iter().find_map(|size| pick(&all, size).filter(|s| !s.1)).map(|s| s.0)
}

/// 在背景轉，結果用 `take_done` 拿；已經在轉就不理
pub fn turn(up: bool) {
    if BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let work = move || {
        let r = platform::turn(up).map(|()| up);
        if let Ok(mut d) = DONE.lock() {
            *d = Some(r);
        }
        BUSY.store(false, Ordering::Relaxed);
    };
    if std::thread::Builder::new().name("s31-turn".to_owned()).spawn(work).is_err() {
        BUSY.store(false, Ordering::Relaxed);
    }
}

pub fn take_done() -> Option<Result<bool, String>> {
    DONE.lock().ok()?.take()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, CDS_TEST, CDS_TYPE, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        DMDO_90, DMDO_DEFAULT, DM_DISPLAYORIENTATION, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
    };

    type Name = [u16; 32];

    pub fn screens() -> Vec<(Rect, bool, Name)> {
        unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
            let v = &mut *(out.0 as *mut Vec<(Rect, bool, Name)>);
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut i.monitorInfo).as_bool() {
                let r = i.monitorInfo.rcMonitor;
                let rect = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
                // 主螢幕的左上角一定是 (0, 0)
                v.push((rect, (r.left, r.top) == (0, 0), i.szDevice));
            }
            TRUE
        }
        let mut v = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut v as *mut _ as isize));
        }
        v
    }

    pub fn turn(up: bool) -> Result<(), String> {
        let (from, to) = if up { ((W, H), (H, W)) } else { ((H, W), (W, H)) };
        let all = screens();
        let Some((_, _, name)) = pick(&all, from) else {
            return if pick(&all, to).is_some() { Ok(()) } else { Err("找不到 1024×600 的副屏".to_owned()) };
        };
        let dev = PCWSTR(name.as_ptr());
        let mut m = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        unsafe {
            if !EnumDisplaySettingsW(dev, ENUM_CURRENT_SETTINGS, &mut m).as_bool() {
                return Err("讀不到螢幕設定".to_owned());
            }
            m.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYORIENTATION;
            (m.dmPelsWidth, m.dmPelsHeight) = (to.0 as u32, to.1 as u32);
            m.Anonymous1.Anonymous2.dmDisplayOrientation = if up { DMDO_90 } else { DMDO_DEFAULT };
            // 先問行不行，再真的改
            for how in [CDS_TEST, CDS_TYPE(0)] {
                let r = ChangeDisplaySettingsExW(dev, Some(&m), HWND::default(), how, None);
                if r != DISP_CHANGE_SUCCESSFUL {
                    return Err(format!("Windows 不讓這個螢幕旋轉（代碼 {}）", r.0));
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn screens() -> Vec<(Rect, bool, ())> {
        Vec::new()
    }

    pub fn turn(_up: bool) -> Result<(), String> {
        Err("只支援 Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每個像素記住自己在直立桌面上的位置
    fn desk() -> Vec<u8> {
        (0..W).flat_map(|y| (0..H).flat_map(move |x| [(x & 255) as u8, (x >> 8) as u8, (y & 255) as u8, (y >> 8) as u8])).collect()
    }

    #[test]
    fn picture_and_touch_agree() {
        for right_down in [false, true] {
            let out = turn_pixels(&desk(), right_down).unwrap();
            for (x, y) in [(0, 0), (1023, 0), (0, 599), (1023, 599), (300, 200)] {
                let p = &out[((y * W + x) * 4) as usize..][..4];
                let seen = (i32::from(p[0]) | i32::from(p[1]) << 8, i32::from(p[2]) | i32::from(p[3]) << 8);
                assert_eq!(seen, spot(x, y, right_down));
            }
        }
        assert!(turn_pixels(&[0; 8], false).is_none());
    }

    #[test]
    fn the_right_edge_ends_up_on_top() {
        // 左邊朝下：板子的右上角是看的人的左上角；右邊朝下：板子的左下角才是
        assert_eq!((spot(1023, 0, false), spot(0, 599, true)), ((0, 0), (0, 0)));
        assert_eq!((spot(0, 599, false), spot(1023, 0, true)), ((599, 1023), (599, 1023)));
        let r = Rect { left: 1920, top: 10, width: H, height: W };
        assert!(is_upright(r) && !is_upright(Rect { left: 0, top: 0, width: W, height: H }));
    }

    #[test]
    fn prefers_the_extra_screen() {
        let r = |left, width, height| Rect { left, top: 0, width, height };
        let all = [(r(0, H, W), true, 1), (r(600, H, W), false, 2)];
        assert_eq!(pick(&all, (H, W)).map(|s| s.2), Some(2));
        assert_eq!(pick(&all[..1], (H, W)).map(|s| s.2), Some(1));
        assert!(pick(&all, (W, H)).is_none());
    }
}
