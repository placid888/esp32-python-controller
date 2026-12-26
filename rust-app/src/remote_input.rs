//! 手機遠端操作：啟動魔獸、遠端滑鼠點擊、送單鍵（選角色、確認對話框用）
//!
//! - 全部在背景執行緒處理，主控台視窗最小化時也有效
//! - ESP32 只會相對移動（每次 ±127），所以用 `GetCursorPos` 讀游標、分段推到目標再點擊
//! - 結果直接用 `rcmsg` 回給手機（不經 UI）

use crate::phone_panel::PhoneSendHandle;
use crate::transport::CommandSink;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// 手機可用的單鍵（韌體認得的名稱）
pub const REMOTE_KEYS: &[&str] = &["enter", "esc", "up", "down", "left", "right", "tab", "space"];

#[derive(Debug, Clone, PartialEq)]
pub enum RemoteInput {
    /// 移到桌面座標後點擊：btn = left / right / double
    Click { x: i32, y: i32, btn: ClickBtn },
    Key(String),
    LaunchWow,
    /// 關閉魔獸
    QuitWow,
    /// 開始自動釣魚（手機已按兩次確認）
    FishStart,
    /// 改魔獸效能設定（會關閉→改檔→重開）
    WowPerf(crate::wow_perf::PerfMode),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClickBtn {
    Left,
    Right,
    Double,
}

impl RemoteInput {
    /// 解析手機指令：`mouse:x,y,left|right|double`、`gkey:enter`、`wowlaunch:`
    pub fn parse(cmd: &str, arg: &str) -> Result<Self, String> {
        match cmd {
            "mouse" => {
                let parts: Vec<&str> = arg.split(',').map(str::trim).collect();
                if parts.len() < 2 {
                    return Err("點擊座標格式錯誤".to_owned());
                }
                let x = parts[0].parse::<i32>().map_err(|_| "點擊座標格式錯誤".to_owned())?;
                let y = parts[1].parse::<i32>().map_err(|_| "點擊座標格式錯誤".to_owned())?;
                let btn = match parts.get(2).copied().unwrap_or("left") {
                    "left" => ClickBtn::Left,
                    "right" => ClickBtn::Right,
                    "double" => ClickBtn::Double,
                    other => return Err(format!("不認得的滑鼠鍵：{}", other)),
                };
                Ok(Self::Click { x, y, btn })
            }
            "gkey" => {
                let k = arg.trim().to_ascii_lowercase();
                if REMOTE_KEYS.contains(&k.as_str()) {
                    Ok(Self::Key(k))
                } else {
                    Err(format!("不開放遠端送這個鍵：{}", arg))
                }
            }
            "wowlaunch" => Ok(Self::LaunchWow),
            "wowquit" => Ok(Self::QuitWow),
            "fishstart" => Ok(Self::FishStart),
            "wowperf" => crate::wow_perf::PerfMode::parse(arg).map(Self::WowPerf).ok_or_else(|| "效能設定格式錯誤".to_owned()),
            _ => Err(format!("未知的遠端操作：{}", cmd)),
        }
    }
}

/// 手機遠端操作的背景執行緒入口
#[derive(Clone)]
pub struct RemoteInputs {
    tx: SyncSender<RemoteInput>,
    reply: PhoneSendHandle,
}

impl RemoteInputs {
    pub fn start(sink: CommandSink, combat_live: Arc<AtomicBool>, reply: PhoneSendHandle) -> Self {
        let (tx, rx) = mpsc::sync_channel::<RemoteInput>(8);
        let out = reply.clone();
        let _ = thread::Builder::new().name("phone-remote-input".to_owned()).spawn(move || {
            let mut launching: Option<Instant> = None;
            loop {
                let next = if launching.is_some() {
                    rx.recv_timeout(Duration::from_millis(500)).ok()
                } else {
                    match rx.recv() {
                        Ok(v) => Some(v),
                        Err(_) => break,
                    }
                };
                // 啟動魔獸後等視窗出現再回報（最多 3 分鐘）
                if let Some(at) = launching {
                    if platform::wow_window().is_some() {
                        send_msg(&out, "魔獸已開啟");
                        launching = None;
                    } else if at.elapsed() > Duration::from_secs(180) {
                        send_msg(&out, "等了 3 分鐘還沒看到魔獸視窗，請確認 Battle.net 已登入");
                        launching = None;
                    }
                }
                let Some(req) = next else { continue };
                let msg = match req {
                    RemoteInput::LaunchWow => match launch_wow() {
                        Ok(LaunchResult::Focused) => "魔獸已經開著，已切到最前面".to_owned(),
                        Ok(LaunchResult::FocusRefused) => {
                            "魔獸已經開著，但 Windows 不讓它切到最前面；可在畫面上點一下魔獸視窗".to_owned()
                        }
                        Ok(LaunchResult::Launching) => {
                            launching = Some(Instant::now());
                            "已請 Battle.net 啟動魔獸，視窗出現後會通知".to_owned()
                        }
                        Err(e) => e,
                    },
                    RemoteInput::QuitWow => {
                        if combat_live.load(Ordering::Relaxed) {
                            "戰鬥循環執行中，先停止再關閉魔獸".to_owned()
                        } else if platform::wow_window().is_none() {
                            "魔獸沒有開著".to_owned()
                        } else {
                            let o = out.clone();
                            let _ = thread::Builder::new().name("wow-quit".to_owned()).spawn(move || {
                                send_msg(&o, &match close_wow() {
                                    Ok(()) => "魔獸已關閉".to_owned(),
                                    Err(e) => e,
                                });
                            });
                            "正在關閉魔獸…".to_owned()
                        }
                    }
                    RemoteInput::FishStart => {
                        start_fishing(&sink, combat_live.load(Ordering::Relaxed), "手機開始釣魚")
                    }
                    RemoteInput::WowPerf(mode) => {
                        if combat_live.load(Ordering::Relaxed) {
                            "戰鬥循環執行中，先停止再改設定".to_owned()
                        } else if PERF_BUSY.swap(true, Ordering::AcqRel) {
                            "上一次的設定還在處理中".to_owned()
                        } else {
                            let o = out.clone();
                            let _ = thread::Builder::new().name("wow-perf".to_owned()).spawn(move || {
                                send_msg(&o, &match change_perf(mode, &o) {
                                    Ok(m) => m,
                                    Err(e) => e,
                                });
                                PERF_BUSY.store(false, Ordering::Release);
                            });
                            String::new()
                        }
                    }
                    RemoteInput::Key(k) => {
                        if combat_live.load(Ordering::Relaxed) {
                            "戰鬥中不開放遠端按鍵".to_owned()
                        } else if sink.is_dry_run() {
                            "主控台是模擬模式，請先切到實機".to_owned()
                        } else {
                            match sink.send(&json!({"action": "tap", "key": k}), "手機遠端按鍵") {
                                Ok(_) => String::new(),
                                Err(e) => format!("送鍵失敗：{}", e),
                            }
                        }
                    }
                    RemoteInput::Click { x, y, btn } => {
                        if combat_live.load(Ordering::Relaxed) {
                            "戰鬥中不開放遠端滑鼠".to_owned()
                        } else if sink.is_dry_run() {
                            "主控台是模擬模式，請先切到實機".to_owned()
                        } else {
                            match click_at(&sink, x, y, btn) {
                                Ok(()) => String::new(),
                                Err(e) => e,
                            }
                        }
                    }
                };
                if !msg.is_empty() {
                    send_msg(&out, &msg);
                }
            }
        });
        Self { tx, reply }
    }

    /// 排入一個手機操作（佇列滿時直接回覆手機）
    pub fn submit(&self, cmd: &str, arg: &str, allowed: bool) {
        if !allowed {
            send_msg(&self.reply, "主控台未開放手機遙控（設定 → 多機顯示）");
            return;
        }
        match RemoteInput::parse(cmd, arg) {
            Ok(req) => {
                if self.tx.try_send(req).is_err() {
                    send_msg(&self.reply, "上一個操作還在進行，請稍候");
                }
            }
            Err(e) => send_msg(&self.reply, &e),
        }
    }
}

fn send_msg(out: &PhoneSendHandle, text: &str) {
    out.send(json!({"cmd": "rcmsg", "t": text}).to_string());
}

/// 每一步要推多少：遠的時候大步，近的時候逐像素（滑鼠加速會讓實際移動不等於送出量）
fn step_toward(d: i32, stalled: u32) -> i32 {
    if d == 0 {
        return 0;
    }
    let mag = d.abs();
    let base = if mag > 40 { (mag * 7 / 10).min(120) } else { (mag / 2).max(1) };
    // 小步被「提高指標精確度」吃掉時逐次加大
    (base + stalled as i32).min(120) * d.signum()
}

/// 把游標推到 (x, y)，誤差 1 像素內才點擊
fn click_at(sink: &CommandSink, x: i32, y: i32, btn: ClickBtn) -> Result<(), String> {
    let desk = platform::virtual_desktop();
    if x < desk.0 || y < desk.1 || x >= desk.0 + desk.2 || y >= desk.1 + desk.3 {
        return Err("點擊位置超出螢幕".to_owned());
    }
    // 主控台就在這台電腦上：先直接把游標放到目標（不受「提高指標精確度」與縮放影響），
    // 放不到（例如被其他程式限制游標範圍）才改用 ESP32 相對移動逐步逼近
    let mut ok = platform::place_cursor(x, y);
    let mut stalled = 0u32;
    let mut moved_once = false;
    for _ in 0..if ok { 0 } else { 80 } {
        let (cx, cy) = platform::cursor().ok_or("讀不到游標位置")?;
        let (dx, dy) = (x - cx, y - cy);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            ok = true;
            break;
        }
        let (sx, sy) = (step_toward(dx, stalled), step_toward(dy, stalled));
        sink.send(&json!({"action": "move", "x": sx, "y": sy}), "手機遠端滑鼠")
            .map_err(|e| format!("送出滑鼠移動失敗：{}", e))?;
        // 等游標真的動了再量下一步，避免重複送出造成過衝
        let t0 = Instant::now();
        let mut changed = false;
        while t0.elapsed() < Duration::from_millis(150) {
            thread::sleep(Duration::from_millis(5));
            if platform::cursor().is_some_and(|p| p != (cx, cy)) {
                changed = true;
                break;
            }
        }
        if changed {
            moved_once = true;
            stalled = 0;
            thread::sleep(Duration::from_millis(8));
        } else {
            stalled += 1;
            if !moved_once && stalled >= 4 {
                return Err("游標沒有移動：請確認 ESP32 已連線、主控台在實機模式".to_owned());
            }
        }
    }
    if !ok {
        return Err("游標沒辦法對準目標（滑鼠被其他東西移動？）".to_owned());
    }
    let click = |b: &str| sink.send(&json!({"action": "click", "btn": b}), "手機遠端點擊");
    let r = match btn {
        ClickBtn::Left => click("left"),
        ClickBtn::Right => click("right"),
        ClickBtn::Double => click("left").and_then(|_| {
            thread::sleep(Duration::from_millis(110));
            click("left")
        }),
    };
    r.map(|_| ()).map_err(|e| format!("送出點擊失敗：{}", e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchResult {
    /// 已開著，且確認切到最前面
    Focused,
    /// 已開著，但 Windows 前景鎖定擋下（實際仍在後面）
    FocusRefused,
    /// 已請 Battle.net 啟動
    Launching,
}

static PERF_BUSY: AtomicBool = AtomicBool::new(false);

/// 請魔獸關閉（等同按視窗的關閉鈕），等視窗消失後再多等幾秒讓它寫完設定檔
fn close_wow() -> Result<(), String> {
    if !platform::close_wow_window() {
        return Ok(());
    }
    let start = Instant::now();
    while platform::wow_window().is_some() {
        if start.elapsed() > Duration::from_secs(60) {
            return Err("等了 1 分鐘魔獸還沒關閉，可能有確認視窗，請看一下畫面".to_owned());
        }
        thread::sleep(Duration::from_millis(500));
    }
    thread::sleep(Duration::from_secs(5));
    Ok(())
}

/// 關閉魔獸 → 改 Config.wtf → 原本開著就重新啟動
fn change_perf(mode: crate::wow_perf::PerfMode, out: &PhoneSendHandle) -> Result<String, String> {
    use crate::wow_perf::{config_path, read_cfg, write_mode, PerfMode};
    let cfg = config_path().ok_or("找不到魔獸的 Config.wtf")?;
    // 先確認讀得到設定檔，免得白關一次遊戲
    read_cfg(&cfg).map_err(|e| format!("讀不到 Config.wtf：{e}"))?;
    let was_open = platform::wow_window().is_some();
    if was_open {
        send_msg(out, "正在關閉魔獸以套用設定…");
        close_wow()?;
    }
    write_mode(&cfg, mode)?;
    let what = match mode {
        PerfMode::Phone(pct) => format!("已改成配合手機：每秒 30 幀、3D 解析度 {:.2}", pct as f32 / 100.0),
        PerfMode::Full => "已還原原本的畫面設定".to_owned(),
    };
    if was_open {
        launch_wow()?;
        Ok(format!("{what}，正在重新啟動魔獸（需要重新選角色）"))
    } else {
        Ok(format!("{what}，下次開魔獸生效"))
    }
}

/// 啟動魔獸：已開著就切到最前面，否則請 Battle.net 啟動
fn launch_wow() -> Result<LaunchResult, String> {
    if platform::wow_window().is_some() {
        return Ok(if platform::bring_wow_front() { LaunchResult::Focused } else { LaunchResult::FocusRefused });
    }
    let exe = battle_net_exe().ok_or("找不到 Battle.net（預設安裝路徑與登錄檔都沒有）")?;
    let mut cmd = std::process::Command::new(&exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg("--exec=\"launch WoW\"");
    }
    cmd.spawn().map_err(|e| format!("啟動 Battle.net 失敗：{}", e))?;
    Ok(LaunchResult::Launching)
}

fn battle_net_exe() -> Option<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(p) = std::env::var(var) {
            dirs.push(std::path::Path::new(&p).join("Battle.net"));
        }
    }
    dirs.push(r"C:\Program Files (x86)\Battle.net".into());
    dirs.extend(platform::battle_net_registry_dir().map(std::path::PathBuf::from));
    dirs.into_iter().map(|d| d.join("Battle.net.exe")).find(|p| p.is_file())
}

/// 開始釣魚（手機與 S31 控制台共用），回傳要給人看的結果；要等魔獸切到最前面，不能在畫面迴圈呼叫
pub(crate) fn start_fishing(sink: &crate::transport::CommandSink, fighting: bool, source: &str) -> String {
    if fighting {
        "戰鬥循環執行中，先停止再開始釣魚".to_owned()
    } else if sink.is_dry_run() {
        "主控台是模擬模式，請先切到實機".to_owned()
    } else if platform::wow_window().is_none() {
        "魔獸沒有開著，無法開始釣魚".to_owned()
    } else if !platform::bring_wow_front() {
        // 釣魚會一直送按鍵，魔獸不在最前面就會打進別的視窗
        "魔獸沒辦法切到最前面，先不開始；請在畫面上點一下魔獸視窗再試".to_owned()
    } else {
        match sink.send(&crate::fishing::cmd_fish_start_confirmed(), source) {
            Ok(_) => "已送出開始釣魚".to_owned(),
            Err(e) => format!("送出失敗：{}", e),
        }
    }
}

/// 魔獸視窗在不在（縮到最小也算）
pub fn wow_running() -> bool {
    platform::wow_window().is_some()
}

/// 魔獸是什麼時候開的
pub fn wow_since() -> Option<std::time::SystemTime> {
    platform::wow_since()
}

#[cfg(windows)]
pub(crate) mod platform {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetCursorPos, GetSystemMetrics, IsIconic, SetForegroundWindow, ShowWindow, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE,
    };

    pub fn cursor() -> Option<(i32, i32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p).ok().map(|_| (p.x, p.y)) }
    }

    /// 直接把游標放到 (x, y)，確認誤差在 1 像素內
    pub fn place_cursor(x: i32, y: i32) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
        if unsafe { SetCursorPos(x, y) }.is_err() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
        cursor().is_some_and(|(cx, cy)| (cx - x).abs() <= 1 && (cy - y).abs() <= 1)
    }

    /// (left, top, width, height)
    pub fn virtual_desktop() -> (i32, i32, i32, i32) {
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            )
        }
    }

    pub fn wow_window() -> Option<HWND> {
        for title in ["魔獸世界\0", "World of Warcraft\0", "魔兽世界\0"] {
            let wide: Vec<u16> = title.encode_utf16().collect();
            if let Ok(h) = unsafe { FindWindowW(None, PCWSTR(wide.as_ptr())) } {
                if !h.0.is_null() {
                    return Some(h);
                }
            }
        }
        None
    }

    pub fn wow_since() -> Option<std::time::SystemTime> {
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        /// 1601 到 1970 年，以 100 奈秒計
        const EPOCH: u64 = 116_444_736_000_000_000;
        let h = wow_window()?;
        let mut t = [FILETIME::default(); 4];
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let [a, b, c, d] = &mut t;
            let ok = GetProcessTimes(p, a, b, c, d);
            let _ = CloseHandle(p);
            ok.ok()?;
        }
        let n = (u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime)).checked_sub(EPOCH)?;
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(n * 100))
    }

    /// 把魔獸切到最前面，回傳是否真的成為前景視窗。
    /// 背景程式直接 SetForegroundWindow 會被 Windows 前景鎖定擋下（只閃工作列），
    /// 所以先暫時接上目前前景視窗的輸入佇列再切換，最後再確認一次。
    pub fn bring_wow_front() -> bool {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId};
        let Some(h) = wow_window() else { return false };
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let fg = GetForegroundWindow();
            let fg_tid = GetWindowThreadProcessId(fg, None);
            let me = GetCurrentThreadId();
            let attached = fg_tid != 0 && fg_tid != me && AttachThreadInput(me, fg_tid, true).as_bool();
            let _ = SetForegroundWindow(h);
            let _ = BringWindowToTop(h);
            if attached {
                let _ = AttachThreadInput(me, fg_tid, false);
            }
            GetForegroundWindow() == h
        }
    }

    /// 對魔獸視窗送關閉訊息；沒有視窗回傳 false
    pub fn close_wow_window() -> bool {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let Some(h) = wow_window() else { return false };
        unsafe { PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
    }

    pub fn battle_net_registry_dir() -> Option<String> {
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let value = wide("InstallLocation");
        for key in [
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Battle.net",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Battle.net",
        ] {
            let k = wide(key);
            let mut buf = vec![0u16; 1024];
            let mut len = (buf.len() * 2) as u32;
            // SAFETY: 緩衝區大小以位元組傳入，API 只寫入不超過 len 的資料
            let rc = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    PCWSTR(k.as_ptr()),
                    PCWSTR(value.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut len),
                )
            };
            if rc.is_ok() {
                let n = (len as usize / 2).min(buf.len());
                let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

#[cfg(not(windows))]
pub(crate) mod platform {
    pub fn cursor() -> Option<(i32, i32)> {
        None
    }
    pub fn virtual_desktop() -> (i32, i32, i32, i32) {
        (0, 0, 1920, 1080)
    }
    pub fn wow_since() -> Option<std::time::SystemTime> {
        None
    }
    pub fn wow_window() -> Option<()> {
        None
    }
    pub fn bring_wow_front() -> bool {
        false
    }
    pub fn place_cursor(_x: i32, _y: i32) -> bool {
        false
    }
    pub fn battle_net_registry_dir() -> Option<String> {
        None
    }
    pub fn close_wow_window() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_inputs() {
        assert_eq!(
            RemoteInput::parse("mouse", "100,200,right"),
            Ok(RemoteInput::Click { x: 100, y: 200, btn: ClickBtn::Right })
        );
        assert_eq!(
            RemoteInput::parse("mouse", "-5, 7"),
            Ok(RemoteInput::Click { x: -5, y: 7, btn: ClickBtn::Left })
        );
        assert!(RemoteInput::parse("mouse", "1").is_err());
        assert!(RemoteInput::parse("mouse", "1,2,middle").is_err());
        assert_eq!(RemoteInput::parse("gkey", "Enter"), Ok(RemoteInput::Key("enter".into())));
        assert!(RemoteInput::parse("gkey", "f1").is_err());
        assert_eq!(RemoteInput::parse("wowlaunch", ""), Ok(RemoteInput::LaunchWow));
        assert_eq!(RemoteInput::parse("fishstart", ""), Ok(RemoteInput::FishStart));
        assert!(crate::cyd_panel::PHONE_REMOTE_CMDS.contains(&"fishstart"));
        // 韌體只認這個確認標記
        assert_eq!(crate::fishing::cmd_fish_start_confirmed()["confirm"], "phone");
    }

    #[test]
    fn steps_shrink_near_target() {
        assert_eq!(step_toward(0, 0), 0);
        assert_eq!(step_toward(500, 0), 120);
        assert_eq!(step_toward(-500, 0), -120);
        assert_eq!(step_toward(10, 0), 5);
        assert_eq!(step_toward(2, 0), 1);
        assert_eq!(step_toward(-2, 3), -4);
    }
}
