//! 按鍵、釣魚、手把用哪一塊板子：主按鍵器（S3，IP 照設定檔）或 S31 七吋板（自動在區網找）。
//! 選 S31 時，可以看魔獸有沒有開著，自動切換它的遊戲模式與副屏模式。

use crate::{audio_switcher, ControllerApp};
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// discover 回覆裡 S31 的 firmware 名稱
pub const S31_FIRMWARE: &str = "s31";

/// 魔獸開或關的那一刻才回報；平常不干涉，使用者在板子上手動切的模式不會被改回來
#[derive(Default)]
pub struct WowWatch {
    open: bool,
    checked: Option<Instant>,
}

impl WowWatch {
    fn due(&mut self, now: Instant) -> bool {
        let due = self.checked.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1));
        if due {
            self.checked = Some(now);
        }
        due
    }

    /// Some(true)＝剛開、Some(false)＝剛關
    fn observe(&mut self, open: bool) -> Option<bool> {
        (self.open != open).then(|| {
            self.open = open;
            open
        })
    }

    /// 重新開始看：魔獸若已經開著，下一次就會回報
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// S31 自己回報的現況
#[derive(Clone, Default)]
pub struct S31State {
    /// 最近一次有回應的時間
    pub at: Option<Instant>,
    pub game: bool,
    pub usb: bool,
    pub fish: bool,
    pub fw: String,
    /// 在 S31 上按了幾次「換喇叭」；舊韌體沒有
    pub taps: Option<i64>,
    /// Windows 現在的預設喇叭是不是 S31
    pub speaker: bool,
}

impl S31State {
    pub fn alive(&self) -> bool {
        self.at.is_some_and(|t| t.elapsed() < Duration::from_secs(4))
    }

    fn read(&mut self, v: &Value) {
        if v["action"] != "pong" || v["dev"] != "s31-waker" {
            return;
        }
        self.at = Some(Instant::now());
        self.game = v["mode"] == "game";
        self.usb = v["usb"] == true;
        self.fish = v["fish"] == true;
        self.fw = v["fw"].as_str().unwrap_or_default().to_owned();
        self.taps = v["spk_n"].as_i64();
    }
}

/// 背景每半秒問一次 S31 的現況；不送按鍵，沒按「初始化 UDP」也會問
pub struct S31Probe {
    host: Arc<Mutex<String>>,
    state: Arc<Mutex<S31State>>,
}

impl S31Probe {
    pub fn start() -> Self {
        let me = Self { host: Default::default(), state: Default::default() };
        // 截圖模式不碰板子，免得干擾正在用的主控台
        if crate::ui_snapshot::snapshot_dir().is_some() {
            if let Ok(mut s) = me.state.lock() {
                *s = S31State { at: Some(Instant::now() + Duration::from_secs(3600)), game: true, usb: true, fw: "5.2".to_owned(), ..Default::default() };
            }
            return me;
        }
        let (host, state) = (me.host.clone(), me.state.clone());
        let _ = std::thread::Builder::new().name("s31-probe".to_owned()).spawn(move || {
            let mut link: Option<(String, UdpSocket)> = None;
            let mut default: Option<(String, bool)> = None;
            let mut buf = [0u8; 1024];
            loop {
                std::thread::sleep(Duration::from_millis(500));
                // 預設喇叭換了才重新查名稱
                let id = audio_switcher::get_default_playback_id().unwrap_or_default();
                if default.as_ref().is_none_or(|d| d.0 != id) {
                    let s31 = audio_switcher::find_esp32_speaker(&audio_switcher::list_active_playback_devices(), true).is_some_and(|d| d.id.eq_ignore_ascii_case(&id));
                    default = Some((id, s31));
                }
                let speaker = default.as_ref().is_some_and(|d| d.1);
                let h = host.lock().map(|h| h.clone()).unwrap_or_default();
                if link.as_ref().map(|l| &l.0) != Some(&h) {
                    link = UdpSocket::bind("0.0.0.0:0")
                        .and_then(|s| s.connect((h.as_str(), 8888)).and(s.set_read_timeout(Some(Duration::from_millis(400)))).map(|()| (h.clone(), s)))
                        .ok()
                        .filter(|_| !h.is_empty());
                    if let Ok(mut s) = state.lock() {
                        *s = S31State::default();
                    }
                }
                let mut got = None;
                if let Some((_, sock)) = &link {
                    let _ = sock.send(json!({"action": "ping", "spk": 1 + speaker as u8}).to_string().as_bytes());
                    got = sock.recv(&mut buf).ok().and_then(|n| serde_json::from_slice::<Value>(&buf[..n]).ok());
                }
                if let Ok(mut s) = state.lock() {
                    s.speaker = speaker;
                    if let Some(v) = got {
                        s.read(&v);
                    }
                }
            }
        });
        me
    }

    pub fn state(&self) -> S31State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// 給別的執行緒看同一份現況
    pub fn shared(&self) -> Arc<Mutex<S31State>> {
        self.state.clone()
    }

    fn set_host(&self, host: &str) {
        if let Ok(mut h) = self.host.lock() {
            if *h != host {
                *h = host.to_owned();
            }
        }
    }
}

/// 釣魚開始或停止：on 是已經處理過的狀態，兩條路都看得到時不會做兩次
fn fish_edge(on: Option<bool>, s: &S31State) -> Option<bool> {
    // 斷線一陣子才當作停了，Wi-Fi 閃一下不要把喇叭切來切去
    let gone = s.at.is_none_or(|t| t.elapsed() > Duration::from_secs(10));
    let now = if s.alive() { s.fish } else if gone { false } else { return None };
    (now != (on == Some(true))).then_some(now)
}

/// 換到另一個模式，回傳現在是不是遊戲模式
pub fn toggle_mode(host: &str) -> Result<bool, String> {
    if host.is_empty() {
        return Err("還不知道 S31 的位址".to_owned());
    }
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.connect((host, 8888)).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700))).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1024];
    for _ in 0..3 {
        let _ = sock.send(br#"{"action":"ping"}"#);
        let Ok(n) = sock.recv(&mut buf) else { continue };
        let v: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
        if let Some(m) = v["mode"].as_str() {
            let game = m != "game";
            return send_mode(host, 8888, game).map(|()| game);
        }
    }
    Err("S31 沒有回應".to_owned())
}

/// 切模式並等板子確認；UDP 可能掉，最多送三次
pub(crate) fn send_mode(host: &str, port: u16, game: bool) -> Result<(), String> {
    let name = if game { "game" } else { "screen" };
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.connect((host, port)).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700))).map_err(|e| e.to_string())?;
    let cmd = json!({"action": "mode", "set": name}).to_string();
    let mut buf = [0u8; 1024];
    for _ in 0..3 {
        let _ = sock.send(cmd.as_bytes());
        if let Ok(n) = sock.recv(&mut buf) {
            let v: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
            if v["action"] == "mode" && v["mode"] == name {
                return Ok(());
            }
        }
    }
    Err("沒有回應".to_owned())
}

impl ControllerApp {
    /// 換板子；連線中不能換。S31 會馬上在區網找一次
    pub(crate) fn choose_board(&mut self, s31: bool) {
        if self.transport.is_open() || s31 == self.board_s31 {
            return;
        }
        self.board_s31 = s31;
        self.wow_watch.reset();
        if s31 {
            self.udp_host = self.s31_host.clone();
            self.scan_boards();
        } else {
            self.udp_host.clear();
            self.sync_endpoint_from_profile();
        }
        // 釣魚喇叭跟著板子換
        self.audio_refresh();
        self.save_ui_prefs();
    }

    pub(crate) fn scan_boards(&mut self) {
        let port = self.udp_port_str.trim().parse().unwrap_or(8888);
        self.lan_discoverer.start_scan(port);
    }

    /// 掃描完：選了 S31 就記住它現在的 IP（路由器可能會換）
    pub(crate) fn on_boards_scanned(&mut self) {
        if !self.board_s31 {
            // 按鍵用 S3、但任務攻略還是要送到 S31：只記住位址，不動連線設定
            if let Some(d) = self.lan_discoverer.devices.iter().find(|d| d.firmware == S31_FIRMWARE && d.ip != self.s31_host) {
                self.s31_host = d.ip.clone();
                self.save_ui_prefs();
            }
            return;
        }
        let Some(ip) = self.lan_discoverer.devices.iter().find(|d| d.firmware == S31_FIRMWARE).map(|d| d.ip.clone()) else {
            self.push_log("[S31] 區網內找不到 S31，請確認它有電、已連上 Wi-Fi。");
            return;
        };
        if ip == self.udp_host && ip == self.s31_host {
            return;
        }
        self.s31_host = ip.clone();
        if self.transport.is_open() {
            self.push_log(format!("[S31] IP 已經變成 {ip}，請中斷後重新連線。"));
        } else {
            self.push_log(format!("[S31] 找到 S31：{ip}"));
            self.udp_host = ip;
        }
        self.save_ui_prefs();
    }

    /// 跟著 S31 的現況換喇叭：開始釣魚切到 S31 Speaker，停了切回；S31 上按「切喇叭」也在這裡處理
    pub(crate) fn tick_s31(&mut self) {
        self.s31_probe.set_host(&self.s31_host);
        let moved = crate::window_home::take_moved();
        if moved > 0 {
            self.push_log(format!("[S31] 遊戲模式看不到副屏，已把那邊的 {moved} 個視窗搬回主螢幕。"));
        }
        let s = self.s31_probe.state();
        if s.alive() {
            let old = std::mem::replace(&mut self.s31_taps, s.taps);
            // 板子重開機會從 0 算起
            if let (Some(a), Some(b)) = (old, s.taps) {
                if a != b && b != 0 {
                    if s.speaker { self.audio_restore() } else { self.audio_switch(true) }
                }
            }
        }
        // 已經用 S31 連線時，釣魚狀態走原本的即時推播
        if self.transport.is_open() && self.board_s31 {
            return;
        }
        if let Some(start) = fish_edge(self.fish_on, &s) {
            let tr = if start { crate::FishingTransition::Start } else { crate::FishingTransition::Stop };
            self.handle_fishing_transition(tr, true);
        }
    }

    /// 每秒把目前的位址、配對碼、色塊位置交給任務攻略的背景執行緒
    pub(crate) fn tick_quest_guide(&mut self) {
        let now = Instant::now();
        // 截圖模式不碰板子
        if now < self.quest_set_at || crate::ui_snapshot::snapshot_dir().is_some() {
            return;
        }
        self.quest_set_at = now + Duration::from_secs(1);
        self.mouse_bridge.set(&self.s31_host, self.mouse_edge);
        self.quest_guide.reminders.set_on(self.s31_remind, self.s31_auto);
        let on = (self.quest_guide_on || self.s31_remind || self.s31_boss) && self.s31_code.len() == 6;
        let pos = if on { self.active_profile_summary().map(|s| s.identity_guard).map(|g| (g.x, g.y, g.tolerance)) } else { None };
        self.quest_guide.set(crate::quest_guide::Settings { host: self.s31_host.clone(), code: self.s31_code.clone(), pos, quests: self.quest_guide_on, next: self.s31_auto.next, boss: self.s31_boss });
    }

    /// 魔獸一開就切遊戲模式，關掉切回副屏模式。切模式不送任何按鍵，所以 Dry Run 也作用
    pub(crate) fn tick_auto_mode(&mut self) {
        if let Some(rx) = &self.auto_mode_rx {
            match rx.try_recv() {
                Ok(msg) => {
                    self.push_log(msg);
                    self.auto_mode_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.auto_mode_rx = None,
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        let on = self.board_s31
            && self.s31_auto_mode
            && crate::ui_snapshot::snapshot_dir().is_none()
            && !self.s31_host.is_empty();
        if !on || !self.wow_watch.due(Instant::now()) {
            return;
        }
        let Some(game) = self.wow_watch.observe(crate::remote_input::wow_running()) else { return };
        let (tx, rx) = mpsc::channel();
        let (host, port) = (self.s31_host.clone(), self.udp_port_str.trim().parse().unwrap_or(8888));
        let _ = std::thread::Builder::new().name("s31-mode".to_owned()).spawn(move || {
            let what = if game { "魔獸開著，切到遊戲模式" } else { "魔獸已關閉，切回副屏模式" };
            let _ = tx.send(match send_mode(&host, port, game) {
                Ok(()) => format!("[S31] {what}。"),
                Err(e) => format!("[S31 錯誤] {what}失敗：{e}"),
            });
        });
        self.auto_mode_rx = Some(rx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_when_the_game_opens_or_closes() {
        let mut w = WowWatch::default();
        assert_eq!(w.observe(false), None, "主控台剛開、魔獸沒開：不動板子");
        assert_eq!(w.observe(true), Some(true));
        assert_eq!(w.observe(true), None, "玩的時候手動切模式不會被改回來");
        assert_eq!(w.observe(false), Some(false));
        w.observe(true);
        w.reset();
        assert_eq!(w.observe(true), Some(true));
    }

    #[test]
    fn follows_fishing_without_flapping() {
        let mut s = S31State::default();
        assert_eq!(fish_edge(None, &s), None, "還沒連上");
        s.read(&json!({"action": "pong", "dev": "s31-waker", "fish": true, "mode": "game", "usb": true, "fw": "5.2", "spk_n": 3}));
        assert!(s.alive() && s.game && s.usb && s.taps == Some(3));
        assert_eq!(fish_edge(None, &s), Some(true));
        assert_eq!(fish_edge(Some(true), &s), None, "已經切過了");
        s.at = Instant::now().checked_sub(Duration::from_secs(6));
        assert_eq!(fish_edge(Some(true), &s), None, "剛斷線先等一下");
        s.at = Instant::now().checked_sub(Duration::from_secs(11));
        assert_eq!(fish_edge(Some(true), &s), Some(false), "板子不見了就切回來");
        s.read(&json!({"action": "pong", "dev": "s31-waker", "fish": false}));
        assert_eq!(fish_edge(Some(true), &s), Some(false));
        assert_eq!(fish_edge(Some(false), &s), None);
        assert_eq!(s.taps, None, "舊韌體");
    }

    /// 對真的 S31 讀現況，不改任何設定。S31_IP=位址
    #[test]
    #[ignore = "需要 S31"]
    fn reads_real_board() {
        let p = S31Probe::start();
        p.set_host(&std::env::var("S31_IP").unwrap());
        std::thread::sleep(Duration::from_millis(2500));
        let s = p.state();
        println!("alive={} game={} usb={} fish={} fw={} taps={:?} speaker={}", s.alive(), s.game, s.usb, s.fish, s.fw, s.taps, s.speaker);
        assert!(s.alive() && !s.fw.is_empty());
    }

    #[test]
    fn checks_once_a_second() {
        let (mut w, t) = (WowWatch::default(), Instant::now());
        assert!(w.due(t));
        assert!(!w.due(t + Duration::from_millis(500)));
        assert!(w.due(t + Duration::from_millis(1100)));
    }

    #[test]
    fn mode_needs_confirmation() {
        let board = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = board.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let mut b = [0u8; 256];
            let _ = board.recv_from(&mut b).unwrap(); // 第一包當作掉了
            let (n, from) = board.recv_from(&mut b).unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&b[..n]).unwrap()["set"], "game");
            board.send_to(br#"{"status":"ok","action":"mode","mode":"game"}"#, from).unwrap();
        });
        assert!(send_mode("127.0.0.1", port, true).is_ok());
        h.join().unwrap();
    }

    /// 需要真的板子：S31_IP=... cargo test board_live -- --ignored
    #[test]
    #[ignore]
    fn board_live_mode() {
        let ip = std::env::var("S31_IP").unwrap();
        send_mode(&ip, 8888, true).unwrap();
        send_mode(&ip, 8888, false).unwrap();
    }
}
