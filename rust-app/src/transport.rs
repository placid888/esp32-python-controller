//! 有界非同步 UDP JSON 傳輸層（1:1 對應 `python/transport.py`）。
//!
//! 安全邊界與工程規範：
//! - 嚴格驗證單一 IPv4 位址（不進行 DNS 查詢，禁止廣播／多播／0.0.0.0）與 Port 範圍 (1..=65535)。
//! - `OutputMode::DryRun` 模式下禁止開啟 Socket 與發送任何封包，僅回報攔截紀錄。
//! - 所有網路 I/O 皆在獨立背景執行緒非阻塞進行，絕不阻塞 UI 主執行緒。
//! - `disconnect()` 不會阻塞 GUI，背景執行緒結束前會盡力送出一次 `{"action":"release_all"}`。

use serde_json::{json, Value};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_PAYLOAD_BYTES: usize = 1024;
const TX_QUEUE_CAPACITY: usize = 64;
const EVENT_QUEUE_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Normal,
    DryRun,
}

#[derive(Debug, Clone)]
pub enum TransportEvent {
    TxSent {
        source: String,
        payload: String,
        bytes: usize,
    },
    DryBlocked {
        source: String,
        payload: String,
    },
    Ack {
        reply: Value,
        received_at: Instant,
    },
    /// ESP32 主動推播（釣魚遙測 `"type":"fish_event"`），不是指令回覆
    Push {
        reply: Value,
        received_at: Instant,
    },
    Error {
        message: String,
    },
    Closed,
}

/// 收到的 JSON 是指令回覆、主動推播，還是看不懂的格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    Ack,
    Push,
    Unknown,
}

pub fn classify_reply(reply: &Value) -> ReplyKind {
    if matches!(reply.get("status").and_then(Value::as_str), Some("ok") | Some("error")) {
        ReplyKind::Ack
    } else if reply.get("type").and_then(Value::as_str) == Some("fish_event") {
        ReplyKind::Push
    } else {
        ReplyKind::Unknown
    }
}

struct TxPacket {
    source: String,
    payload: String,
}

struct ActiveSession {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    local_port: u16,
}

#[derive(Default)]
struct SinkState {
    tx: Option<SyncSender<TxPacket>>,
    stop: Option<Arc<AtomicBool>>,
    dry_run: bool,
}

/// 可跨執行緒共用的指令送出口。
///
/// 戰鬥背景執行緒與全域熱鍵執行緒直接用它把指令排進 UDP 佇列，
/// 不必等 UI 下一格畫面（UI 卡頓或視窗最小化時送鍵與急停仍然即時）。
/// Dry Run、未連線、佇列滿等規則與 `UdpTransport::send_command` 完全相同。
#[derive(Clone)]
pub struct CommandSink {
    state: Arc<Mutex<SinkState>>,
    event_tx: SyncSender<TransportEvent>,
}

impl CommandSink {
    fn new(event_tx: SyncSender<TransportEvent>, dry_run: bool) -> Self {
        Self {
            state: Arc::new(Mutex::new(SinkState {
                dry_run,
                ..Default::default()
            })),
            event_tx,
        }
    }

    fn with_state(&self, f: impl FnOnce(&mut SinkState)) {
        if let Ok(mut st) = self.state.lock() {
            f(&mut st);
        }
    }

    /// 排入一筆 JSON 指令（非阻塞，絕不等待網路 I/O）。
    pub fn is_dry_run(&self) -> bool {
        self.state.lock().map(|s| s.dry_run).unwrap_or(true)
    }

    pub fn send(&self, command: &Value, source: &str) -> Result<usize, String> {
        if !command.is_object() {
            return Err("指令必須是 JSON 物件".to_owned());
        }
        let payload = serde_json::to_string(command)
            .map_err(|e| format!("序列化 JSON 指令失敗：{}", e))?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(format!("指令超過 {} UTF-8 bytes 上限", MAX_PAYLOAD_BYTES));
        }

        let st = self
            .state
            .lock()
            .map_err(|_| "UDP 送出通道狀態異常".to_owned())?;
        if st.dry_run {
            let _ = self.event_tx.try_send(TransportEvent::DryBlocked {
                source: source.to_owned(),
                payload: payload.clone(),
            });
            return Ok(payload.len());
        }
        let Some(tx) = &st.tx else {
            return Err("UDP 尚未初始化".to_owned());
        };
        if st
            .stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Acquire))
        {
            return Err("UDP 已停止，指令未排入".to_owned());
        }

        let bytes = payload.len();
        tx.try_send(TxPacket {
            source: source.to_owned(),
            payload,
        })
        .map_err(|err| {
            let msg = match err {
                TrySendError::Full(_) => "UDP 發送佇列已滿".to_owned(),
                TrySendError::Disconnected(_) => "UDP 背景執行緒已結束".to_owned(),
            };
            let _ = self.event_tx.try_send(TransportEvent::Error {
                message: msg.clone(),
            });
            msg
        })?;
        Ok(bytes)
    }
}

/// 驗證目標 IPv4 與埠號（禁止 0.0.0.0、多播、廣播與埠號 0）。
pub fn validate_endpoint(host: &str, port: u16) -> Result<SocketAddrV4, String> {
    let trimmed = host.trim();
    let ip: Ipv4Addr = trimmed
        .parse()
        .map_err(|_| format!("無效的 IPv4 位址：「{}」", trimmed))?;
    if ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
        return Err("請指定 ESP32 的單一 IPv4 位址，不可使用 0.0.0.0、廣播或多播".to_owned());
    }
    if port == 0 {
        return Err("Port 必須介於 1 到 65535".to_owned());
    }
    Ok(SocketAddrV4::new(ip, port))
}

pub struct UdpTransport {
    output_mode: OutputMode,
    session: Option<ActiveSession>,
    event_tx: SyncSender<TransportEvent>,
    event_rx: Receiver<TransportEvent>,
    sink: CommandSink,
    pub last_error: String,
}

impl UdpTransport {
    pub fn new(output_mode: OutputMode) -> Self {
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        let sink = CommandSink::new(event_tx.clone(), output_mode == OutputMode::DryRun);
        Self {
            output_mode,
            session: None,
            event_tx,
            event_rx,
            sink,
            last_error: String::new(),
        }
    }

    /// 取得可跨執行緒共用的指令送出口（連線、斷線與 Dry Run 狀態會自動同步）。
    pub fn command_sink(&self) -> CommandSink {
        self.sink.clone()
    }

    pub fn output_mode(&self) -> OutputMode {
        self.output_mode
    }

    pub fn set_output_mode(&mut self, mode: OutputMode) -> Result<(), String> {
        if self.is_open() {
            return Err("UDP 連線中不可切換輸出模式，請先中斷連線".to_owned());
        }
        self.output_mode = mode;
        self.sink
            .with_state(|st| st.dry_run = mode == OutputMode::DryRun);
        Ok(())
    }

    /// 本地 UDP 工作階段是否開啟（僅代表本機 Socket 就緒，不代表遠端 ESP32 已回覆）。
    pub fn is_open(&self) -> bool {
        match &self.session {
            Some(s) => !s.stop.load(Ordering::Acquire),
            None => false,
        }
    }

    /// 取得目前已繫結的本機 UDP 監聽埠號（供 `fish_subscribe` 主動訂閱推播使用）。
    pub fn local_port(&self) -> Option<u16> {
        self.session
            .as_ref()
            .filter(|s| !s.stop.load(Ordering::Acquire) && s.local_port > 0)
            .map(|s| s.local_port)
    }

    /// 初始化本機 UDP Socket 並啟動背景執行緒。
    pub fn connect(&mut self, host: &str, port: u16) -> Result<SocketAddrV4, String> {
        if self.output_mode == OutputMode::DryRun {
            let msg = "DRY RUN 模式已鎖定輸出：禁止初始化實際 UDP 連線".to_owned();
            self.last_error = msg.clone();
            return Err(msg);
        }
        self.reap_finished_worker();
        if self.session.is_some() {
            let msg = "UDP 工作執行緒仍在使用或關閉中，請稍後再試".to_owned();
            self.last_error = msg.clone();
            return Err(msg);
        }

        let endpoint = validate_endpoint(host, port).inspect_err(|e| {
            self.last_error = e.clone();
        })?;

        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| {
            let msg = format!("無法建立本機 UDP Socket：{}", e);
            self.last_error = msg.clone();
            msg
        })?;
        sock.set_nonblocking(true).map_err(|e| {
            let msg = format!("無法設定非阻塞模式：{}", e);
            self.last_error = msg.clone();
            msg
        })?;
        let local_port = sock.local_addr().map(|a| a.port()).unwrap_or(0);

        // 清空殘留事件
        let _ = self.poll_events(EVENT_QUEUE_CAPACITY);

        let (tx, rx) = mpsc::sync_channel::<TxPacket>(TX_QUEUE_CAPACITY);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let event_tx = self.event_tx.clone();
        let target_addr = SocketAddr::V4(endpoint);

        let handle = thread::Builder::new()
            .name("esp32-udp".to_owned())
            .spawn(move || udp_worker(sock, target_addr, rx, stop_worker, event_tx))
            .map_err(|e| {
                let msg = format!("無法啟動 UDP 背景執行緒：{}", e);
                self.last_error = msg.clone();
                msg
            })?;

        let sink_stop = Arc::clone(&stop);
        self.sink.with_state(|st| {
            st.tx = Some(tx);
            st.stop = Some(sink_stop);
        });
        self.session = Some(ActiveSession {
            stop,
            worker: Some(handle),
            local_port,
        });
        self.last_error.clear();
        Ok(endpoint)
    }

    /// 排入一筆 JSON 指令（非阻塞，絕不等待網路 I/O）。
    pub fn send_command(&mut self, command: &Value, source: &str) -> Result<usize, String> {
        self.sink.send(command, source).inspect_err(|e| {
            self.last_error = e.clone();
        })
    }

    /// 發送輕量 Ping 指令測試 ESP32 是否有回應。
    pub fn send_ping(&mut self) -> Result<usize, String> {
        self.send_command(&json!({"action": "ping"}), "UI_Ping")
    }

    /// 發送全部放開（release_all）指令。
    pub fn send_release_all(&mut self) -> Result<usize, String> {
        self.send_command(&json!({"action": "release_all"}), "UI_ReleaseAll")
    }

    /// 非阻塞停止工作階段；背景執行緒會於關閉前盡力送出一次 `release_all`。
    pub fn disconnect(&mut self) {
        if let Some(session) = &self.session {
            session.stop.store(true, Ordering::Release);
        }
        self.reap_finished_worker();
    }

    /// 讀取背景執行緒回報的事件（非阻塞）。
    pub fn poll_events(&mut self, limit: usize) -> Vec<TransportEvent> {
        self.reap_finished_worker();
        let mut out = Vec::new();
        for _ in 0..limit {
            match self.event_rx.try_recv() {
                Ok(ev) => out.push(ev),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        out
    }

    fn reap_finished_worker(&mut self) {
        let finished = self
            .session
            .as_ref()
            .and_then(|s| s.worker.as_ref())
            .map(|h| h.is_finished())
            .unwrap_or(false);
        if finished {
            self.sink.with_state(|st| {
                st.tx = None;
                st.stop = None;
            });
            if let Some(mut s) = self.session.take() {
                if let Some(h) = s.worker.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

impl Drop for UdpTransport {
    fn drop(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.stop.store(true, Ordering::Release);
            if let Some(h) = s.worker.take() {
                let _ = h.join();
            }
        }
    }
}

fn udp_worker(
    sock: UdpSocket,
    endpoint: SocketAddr,
    rx: Receiver<TxPacket>,
    stop: Arc<AtomicBool>,
    event_tx: SyncSender<TransportEvent>,
) {
    let mut recv_buf = [0u8; 2048];
    while !stop.load(Ordering::Acquire) {
        // 每輪最多發送 4 筆指令
        for _ in 0..4 {
            let pkt = match rx.try_recv() {
                Ok(p) => p,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    stop.store(true, Ordering::Release);
                    break;
                }
            };
            if stop.load(Ordering::Acquire) {
                break;
            }
            match sock.send_to(pkt.payload.as_bytes(), endpoint) {
                Ok(sent) => {
                    let _ = event_tx.try_send(TransportEvent::TxSent {
                        source: pkt.source,
                        payload: pkt.payload,
                        bytes: sent,
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    let _ = event_tx.try_send(TransportEvent::Error {
                        message: "UDP 本機發送忙碌，指令未送出".to_owned(),
                    });
                    break;
                }
                Err(err) => {
                    let _ = event_tx.try_send(TransportEvent::Error {
                        message: format!("UDP 發送錯誤：{}", err),
                    });
                    stop.store(true, Ordering::Release);
                    break;
                }
            }
        }

        // 每輪最多讀取 16 筆回覆
        for _ in 0..16 {
            match sock.recv_from(&mut recv_buf) {
                Ok((n, src)) => {
                    if src != endpoint {
                        // 忽略非目標 ESP32 位址的封包
                        continue;
                    }
                    match std::str::from_utf8(&recv_buf[..n])
                        .map_err(|e| format!("UTF-8 解碼失敗：{}", e))
                        .and_then(|s| {
                            serde_json::from_str::<Value>(s)
                                .map_err(|e| format!("JSON 解析失敗：{}", e))
                        }) {
                        Ok(reply) => match classify_reply(&reply) {
                            ReplyKind::Ack => {
                                let _ = event_tx.try_send(TransportEvent::Ack {
                                    reply,
                                    received_at: Instant::now(),
                                });
                            }
                            ReplyKind::Push => {
                                let _ = event_tx.try_send(TransportEvent::Push {
                                    reply,
                                    received_at: Instant::now(),
                                });
                            }
                            ReplyKind::Unknown => {
                                let _ = event_tx.try_send(TransportEvent::Error {
                                    message: "收到非預期格式的 UDP 回覆".to_owned(),
                                });
                            }
                        },
                        Err(err) => {
                            let _ = event_tx.try_send(TransportEvent::Error {
                                message: format!("無效 UDP 回覆：{}", err),
                            });
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) => {
                    let _ = event_tx.try_send(TransportEvent::Error {
                        message: format!("UDP 接收錯誤：{}", err),
                    });
                    break;
                }
            }
        }

        thread::sleep(Duration::from_millis(5));
    }

    // 關閉前盡力送出一次 release_all，防止按鍵卡住
    let _ = sock.send_to(br#"{"action":"release_all"}"#, endpoint);
    let _ = event_tx.try_send(TransportEvent::Closed);
}

#[cfg(test)]
mod tests {

    #[test]
    fn classify_replies_and_pushes() {
        use serde_json::json;
        assert_eq!(classify_reply(&json!({"status":"ok"})), ReplyKind::Ack);
        assert_eq!(classify_reply(&json!({"status":"error","msg":"busy"})), ReplyKind::Ack);
        assert_eq!(classify_reply(&json!({"type":"fish_event","event":"bite","armed":true})), ReplyKind::Push);
        assert_eq!(classify_reply(&json!({"hello":1})), ReplyKind::Unknown);
    }

    use super::*;

    #[test]
    fn validate_endpoint_rejects_broadcast_and_zero_port() {
        assert!(validate_endpoint("192.0.2.10", 8888).is_ok());
        assert!(validate_endpoint("255.255.255.255", 8888).is_err());
        assert!(validate_endpoint("0.0.0.0", 8888).is_err());
        assert!(validate_endpoint("224.0.0.1", 8888).is_err());
        assert!(validate_endpoint("192.0.2.10", 0).is_err());
        assert!(validate_endpoint("not-an-ip", 8888).is_err());
    }

    #[test]
    fn dry_run_blocks_connect_and_intercepts_commands() {
        let mut t = UdpTransport::new(OutputMode::DryRun);
        assert!(t.connect("192.0.2.10", 8888).is_err());
        let bytes = t.send_ping().expect("DryRun 應回傳攔截的位元組數");
        assert!(bytes > 0);
        let events = t.poll_events(16);
        assert!(events
            .iter()
            .any(|e| matches!(e, TransportEvent::DryBlocked { .. })));
    }

    #[test]
    fn command_sink_follows_connect_disconnect_and_mode() {
        // 背景執行緒拿到的送出口必須跟著 Dry Run、連線、斷線狀態走
        let mut t = UdpTransport::new(OutputMode::DryRun);
        let sink = t.command_sink();
        sink.send(&json!({"action": "tap", "key": "1"}), "test").expect("DryRun 應攔截");
        assert!(t
            .poll_events(16)
            .iter()
            .any(|e| matches!(e, TransportEvent::DryBlocked { .. })));

        t.set_output_mode(OutputMode::Normal).unwrap();
        assert!(sink.send(&json!({"action": "ping"}), "test").is_err(), "未連線不可送出");

        let fake_esp = UdpSocket::bind("127.0.0.1:0").expect("bind loopback failed");
        let esp_port = fake_esp.local_addr().unwrap().port();
        fake_esp
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        t.connect("127.0.0.1", esp_port).expect("connect failed");

        // 從另一條執行緒送出（模擬戰鬥執行緒），不經過 UdpTransport 本身
        let worker_sink = sink.clone();
        thread::spawn(move || {
            worker_sink
                .send(&json!({"action": "tap", "key": "2"}), "combat")
                .expect("連線後背景執行緒應可直接送出");
        })
        .join()
        .unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = fake_esp.recv_from(&mut buf).expect("假 ESP32 應收到封包");
        assert_eq!(&buf[..n], br#"{"action":"tap","key":"2"}"#);

        t.disconnect();
        assert!(
            sink.send(&json!({"action": "tap", "key": "3"}), "combat").is_err(),
            "斷線後送出口必須拒絕"
        );
    }

    #[test]
    fn loopback_udp_roundtrip_receives_ack() {
        // 建立本機假 ESP32 UDP 回應端，驗證真實 Socket 收發與 ACK 解析
        let fake_esp = UdpSocket::bind("127.0.0.1:0").expect("bind loopback failed");
        let esp_port = fake_esp.local_addr().unwrap().port();
        fake_esp
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let server = thread::spawn(move || {
            let mut buf = [0u8; 512];
            if let Ok((_n, peer)) = fake_esp.recv_from(&mut buf) {
                let _ = fake_esp.send_to(br#"{"status":"ok","action":"ping"}"#, peer);
            }
        });

        let mut t = UdpTransport::new(OutputMode::Normal);
        t.connect("127.0.0.1", esp_port).expect("connect failed");
        t.send_ping().expect("send_ping failed");

        let mut got_ack = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            for ev in t.poll_events(16) {
                if matches!(ev, TransportEvent::Ack { .. }) {
                    got_ack = true;
                }
            }
            if got_ack {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        t.disconnect();
        let _ = server.join();
        assert!(got_ack, "應收到本機回環 UDP ACK");
    }
}
