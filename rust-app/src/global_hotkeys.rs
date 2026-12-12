//! Windows 常駐全域戰鬥熱鍵監聽器（Phase 4）。
//!
//! 職責單一：
//! - 註冊 `Delete`（`VK_DELETE = 0x2E`）：一鍵啟動／停止戰鬥循環。
//! - 註冊 AoE 切換鍵（預設 `F7`，可由 Profile `aoe_mode.hotkey` 指定；避開保留鍵 `F8/F9/F10/F12`）。
//! - 各自獨立註冊與回報錯誤，關閉或重啟時確實以 `WM_QUIT` 結束執行緒並 `UnregisterHotKey`。

use crate::transport::CommandSink;
use eframe::egui;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

pub const MOD_ALT_BIT: u32 = 0x0001;
pub const MOD_CTRL_BIT: u32 = 0x0002;
pub const MOD_SHIFT_BIT: u32 = 0x0004;

/// 解析後的熱鍵規格
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub label: String,
    pub modifiers: u32,
    pub vk: u32,
}

/// 全域戰鬥熱鍵事件（含 Phase 16 急停、迷你列、場景熱切換）
#[derive(Debug, Clone)]
pub enum GlobalHotkeyEvent {
    /// 沒有戰鬥在跑：請 UI 依目前設定啟動戰鬥
    ToggleCombat,
    /// 熱鍵執行緒已直接停止戰鬥送鍵，UI 只需收尾（停執行緒、存戰鬥紀錄）
    CombatHalted,
    /// 未設定直接處理時的後備：請 UI 切換 AoE
    ToggleAoe,
    /// 熱鍵執行緒已直接切換 AoE，帶切換後狀態（UI 只負責提示音與日誌）
    AoeToggled(bool),
    /// 熱鍵執行緒已直接急停並送出 release_all，UI 再做完整安全停止
    EmergencyStop,
    ToggleMiniHud,
    SwitchScene(&'static str),
    Status(String),
    Warning(String),
}

/// 讓熱鍵執行緒不經 UI 直接處理的共用狀態
///
/// UI 卡頓或視窗最小化時，Delete 停止、AoE 切換與 F12 急停仍會立刻生效。
#[derive(Clone)]
pub struct HotkeyHooks {
    pub sink: CommandSink,
    pub halt: Arc<AtomicBool>,
    pub combat_live: Arc<AtomicBool>,
    pub aoe: Arc<AtomicBool>,
    pub repaint: Option<egui::Context>,
}

/// 熱鍵種類（與 Windows 註冊細節分開，方便測試）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Delete,
    Aoe,
    EmergencyStop,
    MiniHud,
    Scene(&'static str),
}

/// 處理一次熱鍵：能直接做的先做，再回傳要通知 UI 的事件
pub fn handle_hotkey_action(action: HotkeyAction, hooks: Option<&HotkeyHooks>) -> GlobalHotkeyEvent {
    match (action, hooks) {
        (HotkeyAction::Delete, Some(h)) if h.combat_live.load(Ordering::SeqCst) => {
            h.halt.store(true, Ordering::SeqCst);
            GlobalHotkeyEvent::CombatHalted
        }
        (HotkeyAction::Delete, _) => GlobalHotkeyEvent::ToggleCombat,
        (HotkeyAction::Aoe, Some(h)) => {
            let now_active = !h.aoe.fetch_xor(true, Ordering::SeqCst);
            GlobalHotkeyEvent::AoeToggled(now_active)
        }
        (HotkeyAction::Aoe, None) => GlobalHotkeyEvent::ToggleAoe,
        (HotkeyAction::EmergencyStop, hooks) => {
            if let Some(h) = hooks {
                h.halt.store(true, Ordering::SeqCst);
                let _ = h
                    .sink
                    .send(&json!({"action": "release_all"}), "Hotkey_F12_急停");
            }
            GlobalHotkeyEvent::EmergencyStop
        }
        (HotkeyAction::MiniHud, _) => GlobalHotkeyEvent::ToggleMiniHud,
        (HotkeyAction::Scene(id), _) => GlobalHotkeyEvent::SwitchScene(id),
    }
}

/// 在獨立背景執行緒播放短促 AoE 提示音（進 AoE 高音 980Hz、回單體低音 520Hz），絕不阻塞主迴圈
pub fn play_aoe_beep(active: bool) {
    #[cfg(windows)]
    {
        let freq = if active { 980 } else { 520 };
        let _ = thread::Builder::new()
            .name("aoe-beep".to_owned())
            .spawn(move || unsafe {
                let _ = windows::Win32::System::Diagnostics::Debug::Beep(freq, 85);
            });
    }
    #[cfg(not(windows))]
    {
        let _ = active;
    }
}

/// 解析 AoE 熱鍵字串（對齊 `python/aoe_mode.py::parse_hotkey`）
pub fn parse_hotkey_spec(spec: &str) -> Result<ParsedHotkey, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("AoE 切換熱鍵不可為空白".to_owned());
    }
    let parts: Vec<&str> = trimmed.split('+').map(|s| s.trim()).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err(format!("熱鍵格式不正確：{}", spec));
    }

    let mut mods = 0u32;
    let mut mod_labels: Vec<&'static str> = Vec::new();
    for &m in &parts[..parts.len() - 1] {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "ctl" | "control" => {
                if (mods & MOD_CTRL_BIT) != 0 {
                    return Err("熱鍵修飾鍵重複：Ctrl".to_owned());
                }
                mods |= MOD_CTRL_BIT;
                mod_labels.push("Ctrl");
            }
            "alt" => {
                if (mods & MOD_ALT_BIT) != 0 {
                    return Err("熱鍵修飾鍵重複：Alt".to_owned());
                }
                mods |= MOD_ALT_BIT;
                mod_labels.push("Alt");
            }
            "shift" => {
                if (mods & MOD_SHIFT_BIT) != 0 {
                    return Err("熱鍵修飾鍵重複：Shift".to_owned());
                }
                mods |= MOD_SHIFT_BIT;
                mod_labels.push("Shift");
            }
            other => {
                return Err(format!("不認識的修飾鍵：{}（僅支援 Ctrl、Alt、Shift）", other));
            }
        }
    }

    // 標準寫法固定 Ctrl+Alt+Shift 順序（與 Python parse_hotkey 相同）
    mod_labels.sort_by_key(|m| ["Ctrl", "Alt", "Shift"].iter().position(|x| x == m));

    let main_tok = parts[parts.len() - 1];
    let lower = main_tok.to_ascii_lowercase();
    let has_mod = mods != 0;

    let (main_label, vk) = if let Some(num_str) = lower.strip_prefix('f') {
        if let Ok(num) = num_str.parse::<u32>() {
            if (1..=24).contains(&num) {
                let canon = format!("F{}", num);
                if !has_mod && matches!(num, 8 | 9 | 10 | 12) {
                    return Err(format!(
                        "{} 為系統保留鍵（採色／校正／急停），請改用其他按鍵或加上修飾鍵",
                        canon
                    ));
                }
                (canon, 0x70 + (num - 1))
            } else {
                return Err(format!("不支援的功能鍵：{}", main_tok));
            }
        } else {
            return Err(format!("不支援的熱鍵：{}", main_tok));
        }
    } else {
        match lower.as_str() {
            "pause" => ("Pause".to_owned(), 0x13),
            "scrolllock" | "scroll_lock" | "scroll" => ("ScrollLock".to_owned(), 0x91),
            "insert" | "ins" => ("Insert".to_owned(), 0x2D),
            "home" => ("Home".to_owned(), 0x24),
            "end" => ("End".to_owned(), 0x23),
            "pageup" | "pgup" => ("PageUp".to_owned(), 0x21),
            "pagedown" | "pgdn" => ("PageDown".to_owned(), 0x22),
            "`" => ("`".to_owned(), 0xC0),
            "[" => ("[".to_owned(), 0xDB),
            "]" => ("]".to_owned(), 0xDD),
            ";" => (";".to_owned(), 0xBA),
            "'" => ("'".to_owned(), 0xDE),
            "-" => ("-".to_owned(), 0xBD),
            "=" => ("=".to_owned(), 0xBB),
            "\\" => ("\\".to_owned(), 0xDC),
            "," => (",".to_owned(), 0xBC),
            "." => (".".to_owned(), 0xBE),
            "/" => ("/".to_owned(), 0xBF),
            _ if main_tok.len() == 1
                && main_tok
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric()) =>
            {
                if !has_mod {
                    return Err("不可使用純字母或純數字作為全域熱鍵，請加上修飾鍵或改用功能鍵".to_owned());
                }
                let ch = main_tok.chars().next().unwrap().to_ascii_uppercase();
                (ch.to_string(), ch as u32)
            }
            _ => return Err(format!("不支援的熱鍵：{}", main_tok)),
        }
    };

    let label = if mod_labels.is_empty() {
        main_label
    } else {
        format!("{}+{}", mod_labels.join("+"), main_label)
    };

    Ok(ParsedHotkey {
        label,
        modifiers: mods,
        vk,
    })
}

/// 常駐全域戰鬥熱鍵管理器
pub struct GlobalHotkeyManager {
    stop_flag: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    event_rx: Option<mpsc::Receiver<GlobalHotkeyEvent>>,
    handle: Option<JoinHandle<()>>,
    active_aoe_spec: String,
    hooks: Option<HotkeyHooks>,
}

impl GlobalHotkeyManager {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            thread_id: Arc::new(AtomicU32::new(0)),
            event_rx: None,
            handle: None,
            active_aoe_spec: String::new(),
            hooks: None,
        }
    }

    /// 設定直接處理用的共用狀態；之後呼叫 `start` 才會生效
    pub fn set_hooks(&mut self, hooks: HotkeyHooks) {
        self.hooks = Some(hooks);
    }

    pub fn active_aoe_label(&self) -> &str {
        if self.active_aoe_spec.is_empty() {
            "F7"
        } else {
            &self.active_aoe_spec
        }
    }

    /// 啟動（或重新註冊）Delete 與 AoE 全域熱鍵
    pub fn start(&mut self, aoe_hotkey_spec: &str) {
        self.stop();
        let parsed_aoe = parse_hotkey_spec(aoe_hotkey_spec).ok();
        self.active_aoe_spec = parsed_aoe
            .as_ref()
            .map(|p| p.label.clone())
            .unwrap_or_else(|| "F7".to_owned());

        #[cfg(windows)]
        {
            let stop_flag = Arc::new(AtomicBool::new(false));
            let thread_id = Arc::new(AtomicU32::new(0));
            let (tx, rx) = mpsc::sync_channel::<GlobalHotkeyEvent>(32);

            let worker_stop = Arc::clone(&stop_flag);
            let worker_tid = Arc::clone(&thread_id);
            let aoe_fallback = parsed_aoe.or_else(|| parse_hotkey_spec("F7").ok());
            let hooks = self.hooks.clone();

            if let Ok(handle) = thread::Builder::new()
                .name("combat-global-hotkeys".to_owned())
                .spawn(move || {
                    win_impl::run_hotkey_loop(worker_stop, worker_tid, aoe_fallback, hooks, tx);
                })
            {
                self.stop_flag = stop_flag;
                self.thread_id = thread_id;
                self.event_rx = Some(rx);
                self.handle = Some(handle);
            }
        }
    }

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

    pub fn poll_events(&mut self, max_items: usize) -> Vec<GlobalHotkeyEvent> {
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

impl Drop for GlobalHotkeyManager {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
mod win_impl {
    use super::{handle_hotkey_action, GlobalHotkeyEvent, HotkeyAction, HotkeyHooks, ParsedHotkey};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{mpsc, Arc};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        VK_DELETE, VK_F12,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT,
    };

    const HOTKEY_ID_DELETE: i32 = 0x7b31;
    const HOTKEY_ID_AOE: i32 = 0x7b21;
    const HOTKEY_ID_F12_STOP: i32 = 0x7b32;
    const HOTKEY_ID_MINI_HUD: i32 = 0x7b33;
    const HOTKEY_ID_SCENE_SOLO: i32 = 0x7b34;
    const HOTKEY_ID_SCENE_DUNGEON: i32 = 0x7b35;
    const HOTKEY_ID_SCENE_DUMMY: i32 = 0x7b36;

    pub fn post_quit(tid: u32) {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }

    pub fn run_hotkey_loop(
        stop_flag: Arc<AtomicBool>,
        thread_id: Arc<AtomicU32>,
        aoe_hotkey: Option<ParsedHotkey>,
        hooks: Option<HotkeyHooks>,
        tx: mpsc::SyncSender<GlobalHotkeyEvent>,
    ) {
        unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let tid = GetCurrentThreadId();
            thread_id.store(tid, Ordering::SeqCst);

            if stop_flag.load(Ordering::Relaxed) {
                thread_id.store(0, Ordering::SeqCst);
                return;
            }

            let mut registered_ids: Vec<i32> = Vec::new();
            let mut ready_labels: Vec<String> = Vec::new();

            match RegisterHotKey(None, HOTKEY_ID_DELETE, MOD_NOREPEAT, u32::from(VK_DELETE.0)) {
                Ok(()) => {
                    registered_ids.push(HOTKEY_ID_DELETE);
                    ready_labels.push("[Delete] 啟停戰鬥".to_owned());
                }
                Err(err) => {
                    let _ = tx.try_send(GlobalHotkeyEvent::Warning(format!(
                        "無法註冊全域 Delete 熱鍵（可能已被 Python 版或其他程式占用）：{}",
                        err
                    )));
                }
            }

            if let Some(aoe) = &aoe_hotkey {
                let flags = HOT_KEY_MODIFIERS(aoe.modifiers) | MOD_NOREPEAT;
                match RegisterHotKey(None, HOTKEY_ID_AOE, flags, aoe.vk) {
                    Ok(()) => {
                        registered_ids.push(HOTKEY_ID_AOE);
                        ready_labels.push(format!("[{}] 切換單體/群怪 AoE", aoe.label));
                    }
                    Err(err) => {
                        let _ = tx.try_send(GlobalHotkeyEvent::Warning(format!(
                            "無法註冊全域 AoE 熱鍵 {}（可能已被占用）：{}",
                            aoe.label, err
                        )));
                    }
                }
            }

            // Phase 16 擴充熱鍵：F12 急停、Ctrl+Delete 迷你列、Ctrl+Alt+1/2/3 熱切場景
            let extra_specs = [
                (HOTKEY_ID_F12_STOP, MOD_NOREPEAT, u32::from(VK_F12.0), "[F12] 急停"),
                (
                    HOTKEY_ID_MINI_HUD,
                    MOD_CONTROL | MOD_NOREPEAT,
                    u32::from(VK_DELETE.0),
                    "[Ctrl+Del] 迷你列",
                ),
                (
                    HOTKEY_ID_SCENE_SOLO,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'1' as u32,
                    "[Ctrl+Alt+1] 單刷",
                ),
                (
                    HOTKEY_ID_SCENE_DUNGEON,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'2' as u32,
                    "[Ctrl+Alt+2] 副本",
                ),
                (
                    HOTKEY_ID_SCENE_DUMMY,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'3' as u32,
                    "[Ctrl+Alt+3] 木樁",
                ),
            ];
            for (hid, mods, vk, lbl) in extra_specs {
                if RegisterHotKey(None, hid, mods, vk).is_ok() {
                    registered_ids.push(hid);
                    ready_labels.push(lbl.to_owned());
                }
            }

            if !ready_labels.is_empty() {
                let _ = tx.try_send(GlobalHotkeyEvent::Status(format!(
                    "全域熱鍵就緒：{}",
                    ready_labels.join("、")
                )));
            }

            if !registered_ids.is_empty() {
                while !stop_flag.load(Ordering::Relaxed) {
                    let res = GetMessageW(&mut msg, None, 0, 0);
                    if res.0 <= 0 {
                        break;
                    }
                    if msg.message == WM_HOTKEY {
                        let action = match msg.wParam.0 as i32 {
                            HOTKEY_ID_DELETE => Some(HotkeyAction::Delete),
                            HOTKEY_ID_AOE => Some(HotkeyAction::Aoe),
                            HOTKEY_ID_F12_STOP => Some(HotkeyAction::EmergencyStop),
                            HOTKEY_ID_MINI_HUD => Some(HotkeyAction::MiniHud),
                            HOTKEY_ID_SCENE_SOLO => Some(HotkeyAction::Scene("solo")),
                            HOTKEY_ID_SCENE_DUNGEON => Some(HotkeyAction::Scene("dungeon")),
                            HOTKEY_ID_SCENE_DUMMY => Some(HotkeyAction::Scene("dummy")),
                            _ => None,
                        };
                        if let Some(action) = action {
                            let ev = handle_hotkey_action(action, hooks.as_ref());
                            let _ = tx.try_send(ev);
                            if let Some(ctx) = hooks.as_ref().and_then(|h| h.repaint.as_ref()) {
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }

            for id in registered_ids {
                let _ = UnregisterHotKey(None, id);
            }
            thread_id.store(0, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_and_reserved_hotkeys() {
        let f7 = parse_hotkey_spec("f7").expect("F7 應合法");
        assert_eq!(f7.label, "F7");
        assert_eq!(f7.modifiers, 0);
        assert_eq!(f7.vk, 0x76);

        let combo = parse_hotkey_spec("ctrl+alt+q").expect("Ctrl+Alt+Q 應合法");
        assert_eq!(combo.label, "Ctrl+Alt+Q");
        assert_eq!(combo.modifiers, MOD_CTRL_BIT | MOD_ALT_BIT);
        assert_eq!(combo.vk, 'Q' as u32);

        assert!(parse_hotkey_spec("F8").is_err(), "F8 為保留鍵應拒絕");
        assert!(parse_hotkey_spec("F12").is_err(), "F12 為保留鍵應拒絕");
        assert!(parse_hotkey_spec("1").is_err(), "純數字鍵不可作為全域熱鍵");
    }

    fn test_hooks() -> (HotkeyHooks, crate::transport::UdpTransport) {
        let t = crate::transport::UdpTransport::new(crate::transport::OutputMode::DryRun);
        let hooks = HotkeyHooks {
            sink: t.command_sink(),
            halt: Arc::new(AtomicBool::new(false)),
            combat_live: Arc::new(AtomicBool::new(false)),
            aoe: Arc::new(AtomicBool::new(false)),
            repaint: None,
        };
        (hooks, t)
    }

    #[test]
    fn delete_halts_live_combat_directly_and_starts_otherwise() {
        let (hooks, _t) = test_hooks();
        let ev = handle_hotkey_action(HotkeyAction::Delete, Some(&hooks));
        assert!(matches!(ev, GlobalHotkeyEvent::ToggleCombat));
        assert!(!hooks.halt.load(Ordering::SeqCst), "沒在戰鬥時不可設急停");

        hooks.combat_live.store(true, Ordering::SeqCst);
        let ev = handle_hotkey_action(HotkeyAction::Delete, Some(&hooks));
        assert!(matches!(ev, GlobalHotkeyEvent::CombatHalted));
        assert!(hooks.halt.load(Ordering::SeqCst), "戰鬥中按 Delete 應立刻停止送鍵");
    }

    #[test]
    fn aoe_toggles_shared_flag_without_ui() {
        let (hooks, _t) = test_hooks();
        let ev = handle_hotkey_action(HotkeyAction::Aoe, Some(&hooks));
        assert!(matches!(ev, GlobalHotkeyEvent::AoeToggled(true)));
        assert!(hooks.aoe.load(Ordering::SeqCst));
        let ev = handle_hotkey_action(HotkeyAction::Aoe, Some(&hooks));
        assert!(matches!(ev, GlobalHotkeyEvent::AoeToggled(false)));
        assert!(matches!(
            handle_hotkey_action(HotkeyAction::Aoe, None),
            GlobalHotkeyEvent::ToggleAoe
        ));
    }

    #[test]
    fn f12_sets_halt_and_sends_release_all_immediately() {
        let (hooks, mut t) = test_hooks();
        let ev = handle_hotkey_action(HotkeyAction::EmergencyStop, Some(&hooks));
        assert!(matches!(ev, GlobalHotkeyEvent::EmergencyStop));
        assert!(hooks.halt.load(Ordering::SeqCst));
        let sent_release = t.poll_events(16).iter().any(|e| {
            matches!(e, crate::transport::TransportEvent::DryBlocked { payload, .. }
                if payload.contains("release_all"))
        });
        assert!(sent_release, "F12 應直接送出 release_all");
    }
}
