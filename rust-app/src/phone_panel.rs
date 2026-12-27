//! 多機顯示：把送往 CYD 的同一套 JSON 指令同步推送到 Android 手機副屏（Wi-Fi UDP）。
//!
//! - 每支手機各有 6 位數配對碼，封包開頭帶 `"k":"配對碼"`，手機才會接受
//! - 手機回傳的觸控事件（`cyd_event`）與 CYD 相同；帶 `seq` 的關鍵事件立即回 ack 並去重
//! - 每 3 秒送一次 `ping`，依 `pong` 判斷手機是否在線

use crate::cyd_panel::{
    cmd_cyd_event_ack, cmd_cyd_keepalive, cmd_cyd_ping, cyd_event_seq, inject_pair_key,
    parse_cyd_inbound_line, CydEvent, CydSeqDedupe, CydTouchAction,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 設定檔中的一支手機副屏
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneTarget {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub pair: String,
    pub enabled: bool,
}

impl Default for PhoneTarget {
    fn default() -> Self {
        Self {
            name: "手機".to_owned(),
            host: String::new(),
            port: crate::cyd_panel::DEFAULT_CYD_UDP_PORT,
            pair: String::new(),
            enabled: true,
        }
    }
}

impl PhoneTarget {
    pub fn normalized(&self) -> Self {
        let mut name: String = self.name.trim().chars().take(16).collect();
        if name.is_empty() {
            name = "手機".to_owned();
        }
        let pair = if self.pair.len() == 6 && self.pair.chars().all(|c| c.is_ascii_digit()) {
            self.pair.clone()
        } else {
            String::new()
        };
        Self {
            name,
            host: self.host.trim().to_owned(),
            port: if self.port == 0 { crate::cyd_panel::DEFAULT_CYD_UDP_PORT } else { self.port },
            pair,
            enabled: self.enabled,
        }
    }

    fn addr(&self) -> Option<SocketAddr> {
        let ip: IpAddr = self.host.trim().parse().ok()?;
        Some(SocketAddr::new(ip, self.port))
    }
}

/// 每支手機的連線狀態（UI 顯示用）
#[derive(Debug, Clone)]
pub struct PhoneStatus {
    pub name: String,
    pub host: String,
    pub last_pong: Option<Instant>,
    pub version: String,
}

impl PhoneStatus {
    pub fn online(&self) -> bool {
        self.last_pong.is_some_and(|t| t.elapsed() < Duration::from_secs(8))
    }
}

enum PhoneMsg {
    Send(String),
    Shutdown,
}

/// 不經 UI 立即執行的急停動作（主控台視窗最小化時畫面不會更新，急停不能等）
pub type FastStop = Arc<dyn Fn() + Send + Sync>;

/// 手機收聽遊戲聲音的串流埠
pub const GAME_AUDIO_PORT: u16 = 8890;

/// 一支手機要求收聽遊戲聲音（手機每幾秒重送一次，過期就停）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioWant {
    pub addr: SocketAddr,
    pub at: Instant,
    /// 1 標準（24 kHz 單聲道）2 高（48 kHz 立體聲）
    pub quality: u8,
}

pub type AudioWants = Arc<Mutex<Vec<AudioWant>>>;

/// 背景執行緒用的手機發送管道：手機名單重設後自動改用新的連線
#[derive(Clone, Default)]
pub struct PhoneSendHandle {
    tx: Arc<Mutex<Option<SyncSender<PhoneMsg>>>>,
}

impl PhoneSendHandle {
    pub fn send(&self, raw: String) -> bool {
        self.tx
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|tx| tx.try_send(PhoneMsg::Send(raw)).is_ok()))
            .unwrap_or(false)
    }
}

/// 手機副屏背景推送器
pub struct PhoneHub {
    tx: Option<SyncSender<PhoneMsg>>,
    rx: Option<Receiver<CydEvent>>,
    worker: Option<JoinHandle<()>>,
    targets: Vec<PhoneTarget>,
    status: Arc<Mutex<Vec<PhoneStatus>>>,
    fast_stop: Option<FastStop>,
    handle: PhoneSendHandle,
    remote_allowed: Arc<AtomicBool>,
    audio_wants: AudioWants,
    view_wants: crate::game_view::ViewWants,
    remote_inputs: Option<crate::remote_input::RemoteInputs>,
    gamepad: Option<crate::gamepad::Gamepad>,
    quests: Option<crate::quest_guide::QuestRemote>,
    panel: Option<crate::s31_panel::PhonePanel>,
    book: Option<crate::phone_book::PhoneBook>,
    /// 手機暫停送鍵：(暫停旗標, 戰鬥執行緒存活旗標)，在背景執行緒直接切換（主控台最小化也有效）
    combat_pause: Option<(Arc<AtomicBool>, Arc<AtomicBool>)>,
}

impl Default for PhoneHub {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneHub {
    pub fn new() -> Self {
        Self {
            tx: None,
            rx: None,
            worker: None,
            targets: Vec::new(),
            status: Arc::new(Mutex::new(Vec::new())),
            fast_stop: None,
            handle: PhoneSendHandle::default(),
            remote_allowed: Arc::new(AtomicBool::new(true)),
            audio_wants: Arc::new(Mutex::new(Vec::new())),
            view_wants: Arc::new(Mutex::new(Vec::new())),
            remote_inputs: None,
            gamepad: None,
            quests: None,
            panel: None,
            book: None,
            combat_pause: None,
        }
    }

    /// 背景執行緒用的發送管道
    pub fn send_handle(&self) -> PhoneSendHandle {
        self.handle.clone()
    }

    /// 主控台是否允許手機遙控（背景執行緒處理的指令也要遵守）
    pub fn set_remote_allowed(&self, on: bool) {
        self.remote_allowed.store(on, Ordering::Relaxed);
    }

    /// 要求收聽遊戲聲音的手機清單（由背景執行緒直接更新，主控台最小化也有效）
    pub fn audio_wants(&self) -> AudioWants {
        Arc::clone(&self.audio_wants)
    }

    /// 要求看遊戲畫面的手機清單
    pub fn view_wants(&self) -> crate::game_view::ViewWants {
        Arc::clone(&self.view_wants)
    }

    /// 設定手機急停時在背景直接執行的動作（下次 configure 起生效）
    pub fn set_combat_pause(&mut self, paused: Arc<AtomicBool>, combat_live: Arc<AtomicBool>) {
        self.combat_pause = Some((paused, combat_live));
    }

    pub fn set_remote_inputs(&mut self, r: crate::remote_input::RemoteInputs) {
        self.remote_inputs = Some(r);
    }

    pub fn set_gamepad(&mut self, g: crate::gamepad::Gamepad) {
        self.gamepad = Some(g);
    }

    pub fn set_quests(&mut self, q: crate::quest_guide::QuestRemote) {
        self.quests = Some(q);
    }

    pub fn set_panel(&mut self, p: crate::s31_panel::PhonePanel) {
        self.panel = Some(p);
    }

    pub fn set_book(&mut self, b: crate::phone_book::PhoneBook) {
        self.book = Some(b);
    }

    pub fn set_fast_stop(&mut self, f: FastStop) {
        self.fast_stop = Some(f);
    }

    pub fn active(&self) -> bool {
        self.tx.is_some()
    }

    pub fn status(&self) -> Vec<PhoneStatus> {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// 套用設定：關閉或沒有可用手機時停止背景執行緒；名單變動時重新啟動
    pub fn configure(&mut self, enabled: bool, targets: &[PhoneTarget]) -> Result<(), String> {
        let list: Vec<PhoneTarget> = if enabled {
            targets
                .iter()
                .map(|t| t.normalized())
                .filter(|t| t.enabled && t.addr().is_some())
                .collect()
        } else {
            Vec::new()
        };
        if list == self.targets && (self.active() == !list.is_empty()) {
            return Ok(());
        }
        self.stop();
        self.targets = list.clone();
        if list.is_empty() {
            return Ok(());
        }

        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("手機副屏 UDP 建立失敗：{}", e))?;
        sock.set_read_timeout(Some(Duration::from_millis(10)))
            .map_err(|e| format!("手機副屏 UDP 設定失敗：{}", e))?;

        let peers: Vec<(SocketAddr, String, String)> = list
            .iter()
            .filter_map(|t| t.addr().map(|a| (a, t.pair.clone(), t.name.clone())))
            .collect();
        if let Ok(mut st) = self.status.lock() {
            *st = list
                .iter()
                .map(|t| PhoneStatus {
                    name: t.name.clone(),
                    host: t.host.clone(),
                    last_pong: None,
                    version: String::new(),
                })
                .collect();
        }
        let status = Arc::clone(&self.status);
        let fast_stop = self.fast_stop.clone();
        let remote_allowed = Arc::clone(&self.remote_allowed);
        let audio_wants = Arc::clone(&self.audio_wants);
        let view_wants = Arc::clone(&self.view_wants);
        let remote_inputs = self.remote_inputs.clone();
        let gamepad = self.gamepad.clone();
        let quests = self.quests.clone();
        let panel = self.panel.clone();
        let book = self.book.clone();
        let combat_pause = self.combat_pause.clone();
        let (msg_tx, msg_rx) = mpsc::sync_channel::<PhoneMsg>(128);
        let (ev_tx, ev_rx) = mpsc::sync_channel::<CydEvent>(64);

        let handle = thread::Builder::new()
            .name("phone-panel-hub".to_owned())
            .spawn(move || {
                let mut buf = [0u8; 2048];
                let mut dedupe = CydSeqDedupe::default();
                let mut last_tx = Instant::now() - Duration::from_secs(5);
                let mut last_ping = Instant::now() - Duration::from_secs(5);
                let send_all = |raw: &str| {
                    for (addr, pair, _) in &peers {
                        let _ = sock.send_to(inject_pair_key(raw, pair).as_bytes(), addr);
                    }
                };
                loop {
                    if last_ping.elapsed() >= Duration::from_secs(3) {
                        send_all(&cmd_cyd_ping().to_string());
                        last_ping = Instant::now();
                        last_tx = Instant::now();
                    } else if last_tx.elapsed() >= Duration::from_millis(1000) {
                        send_all(&cmd_cyd_keepalive().to_string());
                        last_tx = Instant::now();
                    }

                    let mut quit = false;
                    while let Ok(msg) = msg_rx.try_recv() {
                        match msg {
                            PhoneMsg::Shutdown => {
                                quit = true;
                                break;
                            }
                            PhoneMsg::Send(raw) => {
                                send_all(&raw);
                                last_tx = Instant::now();
                            }
                        }
                    }
                    if quit {
                        break;
                    }

                    match sock.recv_from(&mut buf) {
                        Ok((n, src)) => {
                            let Some(idx) = peers.iter().position(|(a, _, _)| a.ip() == src.ip()) else {
                                continue;
                            };
                            let (_, pair, name) = &peers[idx];
                            let text = String::from_utf8_lossy(&buf[..n]);
                            for line in text.lines() {
                                if let Some(seq) = cyd_event_seq(line) {
                                    let ack = inject_pair_key(&cmd_cyd_event_ack(seq).to_string(), pair);
                                    let _ = sock.send_to(ack.as_bytes(), src);
                                    if !dedupe.first_time(seq, Instant::now()) {
                                        continue;
                                    }
                                }
                                match parse_cyd_inbound_line(line, &format!("手機 {}", name)) {
                                    Some(CydEvent::Ack { kind, .. }) if kind == "pong" => {
                                        let ver = serde_json::from_str::<Value>(line.trim())
                                            .ok()
                                            .and_then(|v| v.get("ver").and_then(|x| x.as_str()).map(str::to_owned))
                                            .unwrap_or_default();
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                                s.version = ver;
                                            }
                                        }
                                    }
                                    // 手機的其他回報不影響 CYD 的色階／配對碼等設定，只轉交觸控事件
                                    // 遙控指令權限較大：必須帶這支手機的配對碼，不能只靠來源 IP
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { .. }, .. })
                                        if !line_has_pair(line, pair) => {}
                                    // 看遊戲畫面：同樣在這裡直接處理
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "gview" =>
                                    {
                                        crate::game_view::update_wants(
                                            &view_wants,
                                            src.ip(),
                                            &arg,
                                            remote_allowed.load(Ordering::Relaxed),
                                        );
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 虛擬搖桿：每 33 ms 一筆狀態，交給搖桿執行緒（含斷線自動放開）
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "pad" =>
                                    {
                                        if let Some(g) = &gamepad {
                                            g.submit(&arg, remote_allowed.load(Ordering::Relaxed));
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 連線速度測試：不操作電腦，配對過就能用
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "nettest" =>
                                    {
                                        crate::net_test::handle(src.ip(), &arg);
                                    }
                                    // 任務清單：只在 S31 上顯示文字，不操作電腦，配對過就能用
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if matches!(cmd.as_str(), "quests" | "quest" | "qfind" | "qread") =>
                                    {
                                        if let Some(q) = &quests {
                                            q.submit(&cmd, &arg);
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 練專業的資料：只給文字，不操作電腦，配對過就能用
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "book" =>
                                    {
                                        for raw in book.as_ref().map(|b| b.answer(&arg)).unwrap_or_default() {
                                            let _ = sock.send_to(inject_pair_key(&raw, pair).as_bytes(), src);
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 手機上的控制台：換頁在這裡直接做，頁面有變才回
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "panel" =>
                                    {
                                        let say = panel.as_ref().filter(|_| remote_allowed.load(Ordering::Relaxed)).and_then(|p| p.handle(src.ip(), &arg));
                                        if let Some(raw) = say {
                                            let _ = sock.send_to(inject_pair_key(&raw, pair).as_bytes(), src);
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 啟動魔獸、遠端滑鼠與單鍵：交給背景執行緒（最小化時也有效）
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if matches!(cmd.as_str(), "wowlaunch" | "wowquit" | "wowperf" | "fishstart" | "mouse" | "gkey") =>
                                    {
                                        if let Some(ri) = &remote_inputs {
                                            ri.submit(&cmd, &arg, remote_allowed.load(Ordering::Relaxed));
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    // 收聽遊戲聲音：在這裡直接處理，不經 UI（主控台最小化時也要能開始／停止）
                                    Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. })
                                        if cmd == "gstream" =>
                                    {
                                        let addr = SocketAddr::new(src.ip(), GAME_AUDIO_PORT);
                                        let quality = arg.parse::<u8>().unwrap_or(0);
                                        if let Ok(mut w) = audio_wants.lock() {
                                            w.retain(|x| x.addr != addr);
                                            if quality > 0 && remote_allowed.load(Ordering::Relaxed) {
                                                w.push(AudioWant { addr, at: Instant::now(), quality: quality.min(2) });
                                            }
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                    }
                                    Some(ev @ CydEvent::Touch { .. }) => {
                                        if let CydEvent::Touch { action: CydTouchAction::EmergencyStop, .. } = &ev {
                                            if let Some(f) = &fast_stop {
                                                f();
                                            }
                                        }
                                        // 暫停／繼續送鍵：這裡先切換，UI 之後只負責回覆
                                        if let CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. } = &ev {
                                            if cmd == "pause" && remote_allowed.load(Ordering::Relaxed) {
                                                if let Some((p, live)) = &combat_pause {
                                                    if live.load(Ordering::SeqCst) {
                                                        p.store(arg == "1", Ordering::SeqCst);
                                                    }
                                                }
                                            }
                                        }
                                        if let Ok(mut st) = status.lock() {
                                            if let Some(s) = st.get_mut(idx) {
                                                s.last_pong = Some(Instant::now());
                                            }
                                        }
                                        let _ = ev_tx.try_send(ev);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                        Err(_) => thread::sleep(Duration::from_millis(10)),
                    }
                }
            })
            .map_err(|e| format!("啟動手機副屏執行緒失敗：{}", e))?;

        if let Ok(mut h) = self.handle.tx.lock() {
            *h = Some(msg_tx.clone());
        }
        self.tx = Some(msg_tx);
        self.rx = Some(ev_rx);
        self.worker = Some(handle);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Ok(mut h) = self.handle.tx.lock() {
            *h = None;
        }
        if let Ok(mut w) = self.audio_wants.lock() {
            w.clear();
        }
        if let Ok(mut w) = self.view_wants.lock() {
            w.clear();
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.try_send(PhoneMsg::Shutdown);
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
        self.rx = None;
        self.targets.clear();
        if let Ok(mut st) = self.status.lock() {
            st.clear();
        }
    }

    pub fn send_raw(&self, raw: String) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("手機副屏未啟用".to_owned());
        };
        match tx.try_send(PhoneMsg::Send(raw)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("手機副屏傳送佇列滿載".to_owned()),
            Err(TrySendError::Disconnected(_)) => Err("手機副屏執行緒已中斷".to_owned()),
        }
    }

    pub fn poll_events(&mut self, max_items: usize) -> Vec<CydEvent> {
        let mut out = Vec::new();
        if let Some(rx) = &self.rx {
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

impl Drop for PhoneHub {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 檢查手機封包的 `k` 是否等於配對碼（配對碼未設定時一律不通過）
fn line_has_pair(line: &str, pair: &str) -> bool {
    if pair.is_empty() {
        return false;
    }
    serde_json::from_str::<Value>(line.trim())
        .ok()
        .and_then(|v| v.get("k").and_then(|k| k.as_str()).map(|k| k == pair))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_target_normalizes_pair_and_addr() {
        let t = PhoneTarget {
            name: "  ".to_owned(),
            host: " 192.168.1.20 ".to_owned(),
            port: 0,
            pair: "12ab56".to_owned(),
            enabled: true,
        }
        .normalized();
        assert_eq!(t.name, "手機");
        assert_eq!(t.port, crate::cyd_panel::DEFAULT_CYD_UDP_PORT);
        assert!(t.pair.is_empty());
        assert!(t.addr().is_some());
        let bad = PhoneTarget { host: "abc".to_owned(), ..Default::default() };
        assert!(bad.addr().is_none());
    }

    #[test]
    fn hub_disabled_stays_inactive() {
        let mut hub = PhoneHub::new();
        hub.configure(false, &[PhoneTarget { host: "127.0.0.1".to_owned(), ..Default::default() }])
            .unwrap();
        assert!(!hub.active());
        assert!(hub.send_raw("{}".to_owned()).is_err());
    }

    #[test]
    fn phone_emergency_stop_runs_fast_stop_and_forwards_remote() {
        use std::sync::atomic::{AtomicU32, Ordering};
        // 假手機：收到主控台的 ping 後回傳急停與遙控事件
        let phone = UdpSocket::bind("127.0.0.1:0").unwrap();
        phone.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let port = phone.local_addr().unwrap().port();

        let hits = Arc::new(AtomicU32::new(0));
        let mut hub = PhoneHub::new();
        let h = Arc::clone(&hits);
        hub.set_fast_stop(Arc::new(move || {
            h.fetch_add(1, Ordering::SeqCst);
        }));
        hub.configure(
            true,
            &[PhoneTarget {
                name: "測試".to_owned(),
                host: "127.0.0.1".to_owned(),
                port,
                pair: "123456".to_owned(),
                enabled: true,
            }],
        )
        .unwrap();

        let mut buf = [0u8; 2048];
        let deadline = Instant::now() + Duration::from_secs(5);
        let hub_addr = loop {
            assert!(Instant::now() < deadline, "沒收到主控台 ping");
            if let Ok((_, from)) = phone.recv_from(&mut buf) {
                break from;
            }
        };
        // 同一序號重送兩次：急停只能執行一次
        let stop = r#"{"cyd_event":"emergency_stop","seq":77}"#;
        phone.send_to(stop.as_bytes(), hub_addr).unwrap();
        phone.send_to(stop.as_bytes(), hub_addr).unwrap();
        // 沒帶配對碼的遙控指令要被丟掉
        let forged = r#"{"cyd_event":"rc","val":"udp_disconnect","seq":79}"#;
        phone.send_to(forged.as_bytes(), hub_addr).unwrap();
        let rc = r#"{"k":"123456","cyd_event":"rc","val":"udp_connect","seq":78}"#;
        phone.send_to(rc.as_bytes(), hub_addr).unwrap();

        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && got.len() < 2 {
            got.extend(hub.poll_events(8));
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(matches!(got[0], CydEvent::Touch { action: CydTouchAction::EmergencyStop, .. }));
        assert!(matches!(
            &got[1],
            CydEvent::Touch { action: CydTouchAction::Remote { cmd, .. }, .. } if cmd == "udp_connect"
        ));
        hub.stop();
    }
}
