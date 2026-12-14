//! CYD 2.8 吋雙模觸控戰術副螢幕（`ESP32-2432S028` Guition 2USB）雙向通訊模組。
//!
//! 職責單一：
//! - 同時支援 **方式 2：USB 有線序列埠（`COMx @ 115200 8N1`）** 與 **方式 1：Wi-Fi UDP 無線（預設 `:8889`）**，以及自動雙棲切換（`Auto`）。
//! - 開啟 Windows CH340 序列埠時強制關閉 `DTR` / `RTS` 硬體握手，避免開埠瞬間誤觸 ESP32 自動重置電路。
//! - 將即時戰鬥狀態、4 格戰後結算＋前 4 招技能傷害長條圖、自動釣魚水花／拾取遙測節流推送至 CYD（原生抗鋸齒繁體中文渲染）。
//! - 接收 CYD 電阻觸控回傳的操作指令（`cyd_event`：啟停戰鬥、切 AoE、急停、切單刷／副本／木樁、遠端停釣／上餌／開箱）並交由主控台執行。
//!
//! 安全紅線：
//! - 嚴禁硬編碼任何 Wi-Fi 密碼；透過 USB 一鍵配網時，密碼僅封裝於直連封包送往 CYD，日誌全程遮罩為 `***`。
//! - 所有外部序列埠／UDP 輸入均嚴格驗證長度、型別與白名單值，忽略 ESP-IDF 啟動除錯雜訊，絕不靜默吞錯。

use crate::config::LcdDisplayConfig;
use crate::lcd_sync::LcdCombatMetrics;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// CYD 預設獨立 UDP 連接埠（與按鍵器 ESP32-S3 的 `8888` 錯開，雙機並行零衝突）
pub const DEFAULT_CYD_UDP_PORT: u16 = 8889;

/// CYD 連線模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CydLinkMode {
    /// 停用副螢幕連線
    Off,
    /// 方式 2：USB 有線序列埠直連（115200 8N1）
    UsbSerial,
    /// 方式 1：Wi-Fi UDP 無線直連（Port 8889）
    WifiUdp,
    /// 自動雙棲：優先走已開啟的 USB 有線，未接線時自動走 Wi-Fi UDP
    Auto,
}

impl Default for CydLinkMode {
    fn default() -> Self {
        Self::Auto
    }
}

impl CydLinkMode {
    pub fn as_id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::UsbSerial => "usb",
            Self::WifiUdp => "udp",
            Self::Auto => "auto",
        }
    }

    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" | "none" => Self::Off,
            "usb" | "serial" | "com" => Self::UsbSerial,
            "udp" | "wifi" => Self::WifiUdp,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "停用",
            Self::UsbSerial => "USB 有線 (COM)",
            Self::WifiUdp => "Wi-Fi 無線 (UDP)",
            Self::Auto => "雙模自動 (USB優先+Wi-Fi)",
        }
    }
}

/// 驗證並正規化 Windows COM 埠名稱（僅允許 `COM1`..`COM256`）
pub fn normalize_com_port(raw: &str) -> Result<String, String> {
    let up = raw.trim().to_ascii_uppercase();
    let Some(num_str) = up.strip_prefix("COM") else {
        return Err("序列埠格式須為 COM 加數字（例如 COM4）".to_owned());
    };
    let n: u16 = num_str
        .parse()
        .map_err(|_| format!("無效的序列埠編號：{}", raw.trim()))?;
    if !(1..=256).contains(&n) {
        return Err("序列埠編號須介於 COM1 ～ COM256".to_owned());
    }
    Ok(format!("COM{}", n))
}

/// 從 Windows 登錄檔 `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` 安全列舉目前已連線的 COM 埠
/// （純唯讀查詢登錄檔，不會開啟或干擾正在運作的 ESP32 序列埠）
#[cfg(windows)]
pub fn list_serial_ports() -> Vec<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

    let subkey: Vec<u16> = r"HARDWARE\DEVICEMAP\SERIALCOMM"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut hkey = HKEY::default();
    // SAFETY: 唯讀開啟系統標準序列埠映射機碼，失敗時直接回傳空清單
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if rc != ERROR_SUCCESS {
        return Vec::new();
    }

    let mut ports: Vec<String> = Vec::new();
    let mut idx: u32 = 0;
    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let mut data_buf = [0u16; 128];
        let mut data_bytes = (data_buf.len() * 2) as u32;
        let mut val_type = 0u32;

        // SAFETY: 名稱與資料緩衝區長度均正確傳入，每次迭代重設長度上限
        let st = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                windows::core::PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut val_type),
                Some(data_buf.as_mut_ptr().cast()),
                Some(&mut data_bytes),
            )
        };
        if st != ERROR_SUCCESS {
            break;
        }
        idx += 1;
        let u16_count = (data_bytes as usize / 2).min(data_buf.len());
        let val = String::from_utf16_lossy(&data_buf[..u16_count])
            .trim_end_matches('\0')
            .trim()
            .to_owned();
        if let Ok(norm) = normalize_com_port(&val) {
            if !ports.contains(&norm) {
                ports.push(norm);
            }
        }
    }

    // SAFETY: 關閉先前成功開啟的登錄檔控制代碼
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    ports.sort_by_key(|p| {
        p.strip_prefix("COM")
            .and_then(|n| n.parse::<u16>().ok())
            .unwrap_or(999)
    });
    ports
}

#[cfg(not(windows))]
pub fn list_serial_ports() -> Vec<String> {
    Vec::new()
}

/// CYD 觸控螢幕回傳給 PC 主控台的操作事件
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CydTouchAction {
    /// 啟動／停止戰鬥循環
    ToggleCombat,
    /// 切換單體 ST ／ 群怪 AoE
    ToggleAoe,
    /// 全域緊急停止（停止戰鬥、釣魚與生活專業）
    EmergencyStop,
    /// 切換一鍵場景（`"solo"` | `"dungeon"` | `"dummy"`）
    SetScene(String),
    /// 遠端停止自動釣魚
    FishStop,
    /// 遠端測試／補上釣餌
    FishLure,
    /// 遠端測試／開啟釣魚箱囊
    FishOpen,
}

/// 背景執行緒回報給 UI 主執行緒的事件
#[derive(Debug, Clone)]
pub enum CydEvent {
    Connected {
        transport: String,
        detail: String,
    },
    Ack {
        source: String,
        kind: String,
        ip: String,
        usb_left: Option<bool>,
        bright: Option<u8>,
        message: String,
    },
    Touch {
        source: String,
        action: CydTouchAction,
    },
    Error(String),
    Disconnected,
}

/// 即時實戰狀態快照（對應韌體 `cmd = "state"`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CydLiveState {
    pub role: String,
    pub spec: String,
    pub key: String,
    pub skill: String,
    pub scene: String,
    pub running: bool,
    pub dry_run: bool,
    pub aoe: bool,
    /// 心跳狀態：0=未啟用, 1=正常, 3=超時失聯
    pub hb_state: u8,
    /// 身分驗證：0=未啟用, 1=吻合, 2=職業不符
    pub id_state: u8,
    /// 前景守衛：0=關閉, 1=魔獸前景中, 2=非魔獸已暫停送鍵
    pub fg_state: u8,
    pub apm: u16,
}

impl Default for CydLiveState {
    fn default() -> Self {
        Self {
            role: "待命角色".to_owned(),
            spec: "尚未選擇".to_owned(),
            key: "—".to_owned(),
            skill: "等待啟動".to_owned(),
            scene: String::new(),
            running: false,
            dry_run: true,
            aoe: false,
            hb_state: 0,
            id_state: 0,
            fg_state: 0,
            apm: 0,
        }
    }
}

impl CydLiveState {
    /// 轉為 CYD `state` JSON 封包（截斷字串長度，避免超過韌體 1024B 行緩衝區）
    pub fn to_json(&self) -> Value {
        json!({
            "cmd": "state",
            "role": truncate_chars(&self.role, 14),
            "spec": truncate_chars(&self.spec, 14),
            "key": truncate_chars(if self.key.is_empty() { "—" } else { &self.key }, 10),
            "skill": truncate_chars(&self.skill, 14),
            "scene": truncate_chars(&self.scene, 12),
            "run": self.running,
            "dry": self.dry_run,
            "aoe": self.aoe,
            "hb": self.hb_state.min(3),
            "id_ok": self.id_state.min(2),
            "fg_ok": self.fg_state.min(2),
            "apm": self.apm,
        })
    }
}

/// 自動釣魚狀態快照（對應韌體 `cmd = "fish"`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CydFishState {
    pub armed: bool,
    pub state: String,
    pub level: u32,
    pub peak: u32,
    pub threshold: u32,
    pub casts: u32,
    pub catches: u32,
    pub rate: String,
    pub loot: String,
}

impl CydFishState {
    pub fn to_json(&self) -> Value {
        json!({
            "cmd": "fish",
            "armed": self.armed,
            "st": truncate_chars(&self.state, 12),
            "lvl": self.level.min(65535),
            "pk": self.peak.min(65535),
            "thr": self.threshold.clamp(1, 65535),
            "casts": self.casts,
            "catches": self.catches,
            "rate": truncate_chars(&self.rate, 12),
            "loot": truncate_chars(&self.loot, 20),
        })
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

fn format_compact_num(n: f64) -> String {
    let v = n.max(0.0);
    if v >= 1_000_000.0 {
        format!("{:.2}M", v / 1_000_000.0)
    } else if v >= 1_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else {
        format!("{:.0}", v)
    }
}

fn format_cyd_metric_slot(slot: &str, m: &LcdCombatMetrics) -> String {
    match slot.trim() {
        "dps" => format!("秒傷 {}", format_compact_num(m.dps)),
        "total" => format!("總傷 {}", format_compact_num(m.total)),
        "crit_pct" => format!("致命 {:.0}%", m.crit_pct.clamp(0.0, 100.0)),
        "in_dodge" => format!("閃避 {} 次", m.in_dodge),
        "in_parry" => format!("招架 {} 次", m.in_parry),
        "in_block" => format!("格擋 {} 次", m.in_block),
        "interrupts" => format!("斷法 {} 次", m.interrupts),
        "out_miss" => format!("未中 {} 次", m.out_miss),
        _ => "—".to_owned(),
    }
}

/// 建構 CYD 專屬全中文戰後結算＋前 4 招技能傷害比例條 JSON（`cmd = "report"`）
pub fn build_cyd_report_json(
    cfg: &LcdDisplayConfig,
    metrics: &LcdCombatMetrics,
    pop: bool,
) -> Value {
    let norm = cfg.normalized();
    let m1 = format_cyd_metric_slot(&norm.dps_slot_1, metrics);
    let m2 = format_cyd_metric_slot(&norm.dps_slot_2, metrics);
    let m3 = format_cyd_metric_slot(&norm.dps_slot_3, metrics);
    let m4 = format_cyd_metric_slot(&norm.dps_slot_4, metrics);

    let max_dmg = metrics
        .top_spells
        .iter()
        .take(4)
        .map(|(_, d, _)| *d)
        .fold(0.0_f64, f64::max);

    let mut s = [String::new(), String::new(), String::new(), String::new()];
    let mut d = [String::new(), String::new(), String::new(), String::new()];
    let mut p = [0u8; 4];

    for (idx, (name, dmg, casts)) in metrics.top_spells.iter().take(4).enumerate() {
        s[idx] = truncate_chars(name, 8);
        d[idx] = match norm.skill_summary_mode.as_str() {
            "count" => format!("{}次", casts),
            "dmg" => format_compact_num(*dmg),
            _ => {
                if *casts > 0 {
                    format!("{}·{}次", format_compact_num(*dmg), casts)
                } else {
                    format_compact_num(*dmg)
                }
            }
        };
        p[idx] = if max_dmg > 0.0 {
            (((*dmg / max_dmg) * 100.0).round() as i32).clamp(0, 100) as u8
        } else if *casts > 0 {
            100
        } else {
            0
        };
    }

    json!({
        "cmd": "report",
        "m1": m1,
        "m2": m2,
        "m3": m3,
        "m4": m4,
        "s1": s[0], "d1": d[0], "p1": p[0],
        "s2": s[1], "d2": d[1], "p2": p[1],
        "s3": s[2], "d3": d[2], "p3": p[2],
        "s4": s[3], "d4": d[3], "p4": p[3],
        "pop": pop,
        "dur_s": norm.summary_duration_s.clamp(2, 30),
    })
}

pub fn cmd_cyd_ping() -> Value {
    json!({ "cmd": "ping" })
}

pub fn cmd_cyd_orient(usb_left: bool) -> Value {
    json!({ "cmd": "orient", "usb_left": usb_left })
}

pub fn cmd_cyd_bright(pct: u8) -> Value {
    json!({ "cmd": "bright", "pct": pct.clamp(5, 100) })
}

pub fn cmd_cyd_power(dim_s: u32, sleep_s: u32) -> Value {
    json!({
        "cmd": "power",
        "dim_s": dim_s.min(86400),
        "sleep_s": sleep_s.min(86400),
    })
}

pub fn cmd_cyd_touch_cal() -> Value {
    json!({ "cmd": "touch_cal" })
}

pub fn cmd_cyd_screensaver() -> Value {
    json!({ "cmd": "screensaver" })
}

/// 建立安全的 Wi-Fi 配網指令（驗證 SSID 與 WPA2 密碼長度；嚴禁將回傳內容原樣寫入日誌）
pub fn build_cyd_wifi_set_command(ssid: &str, password: &str) -> Result<Value, String> {
    let s = ssid.trim();
    if s.is_empty() || s.len() > 32 {
        return Err("Wi-Fi 名稱 (SSID) 長度須為 1 ～ 32 位元組".to_owned());
    }
    if !password.is_empty() && (password.len() < 8 || password.len() > 63) {
        return Err("Wi-Fi 密碼須為空（開放網路）或 8 ～ 63 字元（WPA2）".to_owned());
    }
    Ok(json!({
        "cmd": "wifi_set",
        "ssid": s,
        "pass": password,
    }))
}

/// 遮罩任何可能含有 Wi-Fi 密碼的 JSON 字串，確保日誌零機密外洩
pub fn redact_cyd_json_for_log(raw: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(raw) else {
        return "<non-json>".to_owned();
    };
    if let Some(obj) = v.as_object_mut() {
        for secret_key in ["pass", "password", "wifi_password", "token", "secret"] {
            if obj.contains_key(secret_key) {
                obj.insert(secret_key.to_owned(), json!("***"));
            }
        }
    }
    v.to_string()
}

/// 解析 CYD 傳回的單行 JSON（忽略非 JSON 的 ESP-IDF 啟動日誌行）
pub fn parse_cyd_inbound_line(line: &str, source: &str) -> Option<CydEvent> {
    let trimmed = line.trim();
    let start = trimmed.find('{')?;
    let json_slice = &trimmed[start..];
    let v: Value = serde_json::from_str(json_slice).ok()?;
    let obj = v.as_object()?;

    if let Some(ev) = obj.get("cyd_event").and_then(|x| x.as_str()) {
        let val = obj
            .get("val")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim();
        let action = match ev {
            "toggle_combat" => CydTouchAction::ToggleCombat,
            "toggle_aoe" => CydTouchAction::ToggleAoe,
            "emergency_stop" => CydTouchAction::EmergencyStop,
            "set_scene" => {
                if matches!(val, "solo" | "dungeon" | "dummy") {
                    CydTouchAction::SetScene(val.to_owned())
                } else {
                    return Some(CydEvent::Error(format!(
                        "忽略 CYD 未知場景代碼：{}",
                        val
                    )));
                }
            }
            "fish_stop" => CydTouchAction::FishStop,
            "fish_lure" => CydTouchAction::FishLure,
            "fish_open" => CydTouchAction::FishOpen,
            other => {
                return Some(CydEvent::Error(format!(
                    "忽略未定義的 CYD 觸控事件：{}",
                    other
                )));
            }
        };
        return Some(CydEvent::Touch {
            source: source.to_owned(),
            action,
        });
    }

    if let Some(kind) = obj.get("cyd_ack").and_then(|x| x.as_str()) {
        let ip = obj
            .get("ip")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_owned();
        let usb_left = obj.get("usb_left").and_then(|x| x.as_bool());
        let bright = obj
            .get("bright")
            .and_then(|x| x.as_u64())
            .map(|b| b.clamp(0, 100) as u8);
        let msg = obj
            .get("msg")
            .and_then(|x| x.as_str())
            .or_else(|| obj.get("ssid").and_then(|x| x.as_str()))
            .unwrap_or("")
            .to_owned();
        return Some(CydEvent::Ack {
            source: source.to_owned(),
            kind: kind.to_owned(),
            ip,
            usb_left,
            bright,
            message: msg,
        });
    }

    None
}

/// 區網探索到的 CYD 副螢幕裝置資訊
#[derive(Debug, Clone)]
pub struct DiscoveredCyd {
    pub ip: String,
    pub port: u16,
    pub version: String,
    pub usb_left: bool,
    pub bright: u8,
}

/// 非阻塞區網 CYD 副螢幕探索器（廣播 `{"cmd":"discover_cyd"}` 至 UDP Port 8889）
pub struct CydLanScanner {
    rx: Option<Receiver<Result<Vec<DiscoveredCyd>, String>>>,
    pub scanning: bool,
    pub devices: Vec<DiscoveredCyd>,
    pub status: String,
}

impl CydLanScanner {
    pub fn new() -> Self {
        Self {
            rx: None,
            scanning: false,
            devices: Vec::new(),
            status: "可插 USB 直接連線，或點「掃描區網 CYD」自動尋找 Wi-Fi 副螢幕。".to_owned(),
        }
    }

    pub fn start_scan(&mut self, port: u16) {
        if self.scanning {
            return;
        }
        let target_port = if port == 0 { DEFAULT_CYD_UDP_PORT } else { port };
        let (tx, rx) = mpsc::sync_channel(1);
        self.rx = Some(rx);
        self.scanning = true;
        self.devices.clear();
        self.status = format!("正在掃描區網 CYD 副螢幕 (UDP :{})…", target_port);

        let _ = thread::Builder::new()
            .name("cyd-lan-discover".to_owned())
            .spawn(move || {
                let res = run_cyd_discover(target_port, Duration::from_millis(1400));
                let _ = tx.try_send(res);
            });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(list)) => {
                self.scanning = false;
                self.rx = None;
                self.status = if list.is_empty() {
                    "未於區網找到 CYD（若尚未配網，請先插 USB 線一鍵寫入家裡 Wi-Fi）。".to_owned()
                } else {
                    format!("找到 {} 台 CYD 戰術副螢幕！", list.len())
                };
                self.devices = list;
                true
            }
            Ok(Err(e)) => {
                self.scanning = false;
                self.rx = None;
                self.status = format!("CYD 區網掃描失敗：{}", e);
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scanning = false;
                self.rx = None;
                true
            }
        }
    }
}

fn run_cyd_discover(port: u16, timeout: Duration) -> Result<Vec<DiscoveredCyd>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("建立 UDP Socket 失敗：{}", e))?;
    sock.set_broadcast(true)
        .map_err(|e| format!("啟用 UDP Broadcast 失敗：{}", e))?;
    sock.set_read_timeout(Some(Duration::from_millis(120)))
        .map_err(|e| format!("設定超時失敗：{}", e))?;

    let payload = br#"{"cmd":"discover_cyd"}"#;
    let bcast: SocketAddr = format!("255.255.255.255:{}", port)
        .parse()
        .map_err(|e| format!("無效廣播位址：{}", e))?;
    sock.send_to(payload, bcast)
        .map_err(|e| format!("送出廣播失敗：{}", e))?;

    let start = Instant::now();
    let mut found = Vec::new();
    let mut buf = [0u8; 2048];
    while start.elapsed() < timeout {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let ip = src.ip().to_string();
                if found.iter().any(|d: &DiscoveredCyd| d.ip == ip) {
                    continue;
                }
                let text = String::from_utf8_lossy(&buf[..n]);
                let Ok(v) = serde_json::from_str::<Value>(text.trim()) else {
                    continue;
                };
                if v.get("cyd_ack").and_then(|x| x.as_str()) != Some("pong") {
                    continue;
                }
                found.push(DiscoveredCyd {
                    ip,
                    port: src.port(),
                    version: v
                        .get("ver")
                        .and_then(|x| x.as_str())
                        .unwrap_or("1.0")
                        .to_owned(),
                    usb_left: v
                        .get("usb_left")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(true),
                    bright: v
                        .get("bright")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(85)
                        .clamp(5, 100) as u8,
                });
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(e) => return Err(format!("接收 CYD 廣播回覆失敗：{}", e)),
        }
    }
    Ok(found)
}

#[cfg(windows)]
mod win_serial {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Devices::Communication::{
        BuildCommDCBW, EscapeCommFunction, GetCommState, PurgeComm, SetCommState, SetCommTimeouts,
        CLRDTR, CLRRTS, COMMTIMEOUTS, DCB, PURGE_RXCLEAR, PURGE_TXCLEAR,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
    };

    pub struct Win32SerialPort {
        handle: HANDLE,
        rx_buf: Vec<u8>,
    }

    // SAFETY: HANDLE 僅由單一背景通訊執行緒獨佔讀寫與關閉
    unsafe impl Send for Win32SerialPort {}

    impl Win32SerialPort {
        pub fn open(com_port: &str) -> Result<Self, String> {
            let dev_path = format!(r"\\.\{}", com_port);
            let wide: Vec<u16> = dev_path.encode_utf16().chain(Some(0)).collect();

            // SAFETY: 開啟獨佔同步序列埠控制代碼並立即檢查無效代碼
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            }
            .map_err(|e| format!("無法開啟序列埠 {}（可能被佔用或未插入）：{}", com_port, e))?;

            let mut dcb = DCB {
                DCBlength: std::mem::size_of::<DCB>() as u32,
                ..Default::default()
            };

            let init_res = (|| -> Result<(), String> {
                // SAFETY: 讀取並設定 115200 8N1 且強制關閉 DTR/RTS，避免 CH340 自動重置 ESP32
                unsafe {
                    GetCommState(handle, &mut dcb)
                        .map_err(|e| format!("GetCommState 失敗：{}", e))?;
                    BuildCommDCBW(
                        w!("baud=115200 parity=N data=8 stop=1 dtr=off rts=off"),
                        &mut dcb,
                    )
                    .map_err(|e| format!("BuildCommDCBW 失敗：{}", e))?;
                    dcb.BaudRate = 115200;
                    dcb.ByteSize = 8;
                    SetCommState(handle, &dcb).map_err(|e| format!("SetCommState 失敗：{}", e))?;
                    let _ = EscapeCommFunction(handle, CLRDTR);
                    let _ = EscapeCommFunction(handle, CLRRTS);

                    let timeouts = COMMTIMEOUTS {
                        ReadIntervalTimeout: 10,
                        ReadTotalTimeoutMultiplier: 0,
                        ReadTotalTimeoutConstant: 15,
                        WriteTotalTimeoutMultiplier: 0,
                        WriteTotalTimeoutConstant: 80,
                    };
                    SetCommTimeouts(handle, &timeouts)
                        .map_err(|e| format!("SetCommTimeouts 失敗：{}", e))?;
                    let _ = PurgeComm(handle, PURGE_RXCLEAR | PURGE_TXCLEAR);
                }
                Ok(())
            })();

            if let Err(err) = init_res {
                // SAFETY: 初始化失敗時立即釋放控制代碼
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return Err(err);
            }

            Ok(Self {
                handle,
                rx_buf: Vec::with_capacity(1024),
            })
        }

        pub fn write_json_line(&mut self, line: &str) -> Result<(), String> {
            let mut payload = Vec::with_capacity(line.len() + 1);
            payload.extend_from_slice(line.as_bytes());
            if !payload.ends_with(b"\n") {
                payload.push(b'\n');
            }
            let mut written = 0u32;
            // SAFETY: 同步寫入完整緩衝區並檢查實際寫入長度
            unsafe {
                WriteFile(self.handle, Some(&payload), Some(&mut written), None)
                    .map_err(|e| format!("USB 序列埠寫入失敗：{}", e))?;
            }
            if (written as usize) < payload.len() {
                return Err("USB 序列埠寫入超時（裝置可能已拔除）".to_owned());
            }
            Ok(())
        }

        pub fn poll_lines(&mut self) -> Result<Vec<String>, String> {
            let mut tmp = [0u8; 512];
            let mut read_n = 0u32;
            // SAFETY: 依 COMMTIMEOUTS 短超時讀取序列埠資料
            unsafe {
                ReadFile(self.handle, Some(&mut tmp), Some(&mut read_n), None)
                    .map_err(|e| format!("USB 序列埠讀取失敗：{}", e))?;
            }
            let mut lines = Vec::new();
            if read_n > 0 {
                for &b in &tmp[..read_n as usize] {
                    if b == b'\r' {
                        continue;
                    }
                    if b == b'\n' {
                        if !self.rx_buf.is_empty() {
                            let s = String::from_utf8_lossy(&self.rx_buf).into_owned();
                            self.rx_buf.clear();
                            lines.push(s);
                        }
                    } else if self.rx_buf.len() < 1536 {
                        self.rx_buf.push(b);
                    } else {
                        self.rx_buf.clear();
                    }
                }
            }
            Ok(lines)
        }
    }

    impl Drop for Win32SerialPort {
        fn drop(&mut self) {
            // SAFETY: 物件銷毀時關閉獨佔控制代碼
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

enum WorkerMsg {
    SendJson(String),
    Shutdown,
}

/// CYD 雙模背景連線管理器（不阻塞 egui 與 50Hz 戰鬥迴圈）
pub struct CydPanelClient {
    tx: Option<SyncSender<WorkerMsg>>,
    rx: Option<Receiver<CydEvent>>,
    worker: Option<JoinHandle<()>>,
    active_mode: CydLinkMode,
    usb_ready: bool,
    udp_ready: bool,
    last_sent_state: Option<CydLiveState>,
    last_state_at: Option<Instant>,
    last_sent_fish: Option<CydFishState>,
    last_fish_at: Option<Instant>,
    pub last_seen_at: Option<Instant>,
    pub remote_usb_left: bool,
    pub remote_bright: u8,
    pub remote_ip: String,
    pub status_line: String,
}

impl CydPanelClient {
    pub fn new() -> Self {
        Self {
            tx: None,
            rx: None,
            worker: None,
            active_mode: CydLinkMode::Off,
            usb_ready: false,
            udp_ready: false,
            last_sent_state: None,
            last_state_at: None,
            last_sent_fish: None,
            last_fish_at: None,
            last_seen_at: None,
            remote_usb_left: true,
            remote_bright: 85,
            remote_ip: String::new(),
            status_line: "CYD 副螢幕未啟用".to_owned(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.tx.is_some() && self.active_mode != CydLinkMode::Off && (self.usb_ready || self.udp_ready)
    }

    pub fn active_mode(&self) -> CydLinkMode {
        self.active_mode
    }

    /// 啟動或重新連線 CYD 背景通訊執行緒
    pub fn connect(
        &mut self,
        mode: CydLinkMode,
        com_port: &str,
        udp_host: &str,
        udp_port: u16,
    ) -> Result<String, String> {
        self.disconnect();
        if mode == CydLinkMode::Off {
            self.status_line = "CYD 副螢幕已停用".to_owned();
            return Ok(self.status_line.clone());
        }

        let want_usb = matches!(mode, CydLinkMode::UsbSerial | CydLinkMode::Auto);
        let want_udp = matches!(mode, CydLinkMode::WifiUdp | CydLinkMode::Auto);

        #[cfg(windows)]
        let mut serial_opt: Option<win_serial::Win32SerialPort> = None;
        #[cfg(not(windows))]
        let serial_opt: Option<()> = None;

        let mut usb_err = String::new();
        #[cfg(windows)]
        if want_usb && !com_port.trim().is_empty() {
            match normalize_com_port(com_port).and_then(|p| win_serial::Win32SerialPort::open(&p)) {
                Ok(s) => serial_opt = Some(s),
                Err(e) => usb_err = e,
            }
        } else if mode == CydLinkMode::UsbSerial {
            usb_err = "請先選擇 USB COM 連接埠（如 COM4）".to_owned();
        }

        let mut udp_opt: Option<(UdpSocket, SocketAddr)> = None;
        let mut udp_err = String::new();
        if want_udp && !udp_host.trim().is_empty() {
            let port = if udp_port == 0 {
                DEFAULT_CYD_UDP_PORT
            } else {
                udp_port
            };
            match format!("{}:{}", udp_host.trim(), port).parse::<SocketAddr>() {
                Ok(target) => match UdpSocket::bind("0.0.0.0:0") {
                    Ok(sock) => {
                        let _ = sock.set_read_timeout(Some(Duration::from_millis(15)));
                        udp_opt = Some((sock, target));
                    }
                    Err(e) => udp_err = format!("建立 CYD UDP Socket 失敗：{}", e),
                },
                Err(_) => udp_err = format!("無效的 CYD IP 位址：{}", udp_host.trim()),
            }
        } else if mode == CydLinkMode::WifiUdp {
            udp_err = "請輸入 CYD 的 Wi-Fi IP 位址或按「掃描區網 CYD」".to_owned();
        }

        let has_usb = serial_opt.is_some();
        let has_udp = udp_opt.is_some();

        if mode == CydLinkMode::UsbSerial && !has_usb {
            return Err(usb_err);
        }
        if mode == CydLinkMode::WifiUdp && !has_udp {
            return Err(udp_err);
        }
        if !has_usb && !has_udp {
            let detail = match (!usb_err.is_empty(), !udp_err.is_empty()) {
                (true, true) => format!("USB：{}；Wi-Fi：{}", usb_err, udp_err),
                (true, false) => format!("{}（亦未設定 Wi-Fi IP 備援）", usb_err),
                (false, true) => udp_err,
                (false, false) => "請選擇 USB COM 埠或填入 CYD Wi-Fi IP".to_owned(),
            };
            return Err(detail);
        }

        let summary = match (has_usb, has_udp) {
            (true, true) => format!(
                "雙模就緒（USB {} ＋ Wi-Fi {}:{}）",
                com_port.trim().to_ascii_uppercase(),
                udp_host.trim(),
                udp_port
            ),
            (true, false) => format!("USB 有線已開啟（{} @ 115200）", com_port.trim().to_ascii_uppercase()),
            (false, true) => format!("Wi-Fi UDP 已就緒（{}:{}）", udp_host.trim(), udp_port),
            (false, false) => unreachable!(),
        };

        let (msg_tx, msg_rx) = mpsc::sync_channel::<WorkerMsg>(96);
        let (ev_tx, ev_rx) = mpsc::sync_channel::<CydEvent>(96);
        let summary_clone = summary.clone();
        let mode_label = mode.label().to_owned();

        let handle = thread::Builder::new()
            .name("cyd-panel-worker".to_owned())
            .spawn(move || {
                let _ = ev_tx.try_send(CydEvent::Connected {
                    transport: mode_label,
                    detail: summary_clone,
                });

                #[cfg(windows)]
                let mut serial = serial_opt;
                #[cfg(not(windows))]
                let _ = serial_opt;

                let udp = udp_opt;
                let mut udp_buf = [0u8; 2048];

                loop {
                    // 1. 排空待送出的 JSON 指令佇列
                    let mut quit = false;
                    while let Ok(msg) = msg_rx.try_recv() {
                        match msg {
                            WorkerMsg::Shutdown => {
                                quit = true;
                                break;
                            }
                            WorkerMsg::SendJson(raw) => {
                                let mut sent_usb = false;
                                #[cfg(windows)]
                                if let Some(sp) = serial.as_mut() {
                                    match sp.write_json_line(&raw) {
                                        Ok(()) => sent_usb = true,
                                        Err(err) => {
                                            let _ = ev_tx.try_send(CydEvent::Error(err));
                                            serial = None;
                                        }
                                    }
                                }
                                // 若為 Wi-Fi 模式，或 Auto 模式下 USB 不可用，則透過 UDP 送出
                                if !sent_usb {
                                    if let Some((sock, addr)) = &udp {
                                        if let Err(e) = sock.send_to(raw.as_bytes(), addr) {
                                            let _ = ev_tx.try_send(CydEvent::Error(format!(
                                                "CYD UDP 發送失敗：{}",
                                                e
                                            )));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if quit {
                        break;
                    }

                    // 2. 非阻塞輪詢 USB 序列埠回傳事件／ACK
                    #[cfg(windows)]
                    if let Some(sp) = serial.as_mut() {
                        match sp.poll_lines() {
                            Ok(lines) => {
                                for line in lines {
                                    if let Some(ev) = parse_cyd_inbound_line(&line, "USB") {
                                        let _ = ev_tx.try_send(ev);
                                    }
                                }
                            }
                            Err(err) => {
                                let _ = ev_tx.try_send(CydEvent::Error(err));
                                serial = None;
                            }
                        }
                    }

                    // 3. 非阻塞輪詢 Wi-Fi UDP 回傳事件／ACK
                    if let Some((sock, _)) = &udp {
                        match sock.recv_from(&mut udp_buf) {
                            Ok((n, _src)) => {
                                let text = String::from_utf8_lossy(&udp_buf[..n]);
                                for line in text.lines() {
                                    if let Some(ev) = parse_cyd_inbound_line(line, "Wi-Fi") {
                                        let _ = ev_tx.try_send(ev);
                                    }
                                }
                            }
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    ErrorKind::WouldBlock | ErrorKind::TimedOut
                                ) => {}
                            Err(_) => {}
                        }
                    } else {
                        thread::sleep(Duration::from_millis(12));
                    }

                    #[cfg(windows)]
                    if serial.is_none() && udp.is_none() {
                        break;
                    }
                }
                let _ = ev_tx.try_send(CydEvent::Disconnected);
            })
            .map_err(|e| format!("啟動 CYD 背景執行緒失敗：{}", e))?;

        self.tx = Some(msg_tx);
        self.rx = Some(ev_rx);
        self.worker = Some(handle);
        self.active_mode = mode;
        self.usb_ready = has_usb;
        self.udp_ready = has_udp;
        self.last_sent_state = None;
        self.last_state_at = None;
        self.last_sent_fish = None;
        self.last_fish_at = None;
        self.status_line = summary.clone();

        // 連線後立即送出一筆 ping 取得 CYD 目前 IP、螢幕方向與亮度
        let _ = self.send_raw(&cmd_cyd_ping());
        Ok(summary)
    }

    pub fn disconnect(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.try_send(WorkerMsg::Shutdown);
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
        self.rx = None;
        self.active_mode = CydLinkMode::Off;
        self.usb_ready = false;
        self.udp_ready = false;
        self.last_sent_state = None;
        self.last_sent_fish = None;
    }

    /// 立即排入一筆 JSON 指令送往 CYD
    pub fn send_raw(&self, payload: &Value) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("CYD 副螢幕尚未連線".to_owned());
        };
        let raw = payload.to_string();
        match tx.try_send(WorkerMsg::SendJson(raw)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("CYD 傳送佇列暫時滿載".to_owned()),
            Err(TrySendError::Disconnected(_)) => Err("CYD 背景連線已中斷".to_owned()),
        }
    }

    /// 智慧節流推送即時實戰狀態：
    /// - 關鍵欄位（送鍵、AoE、啟停、場景、安全燈號）變化時立即推送（最短間隔 80ms）
    /// - 狀態未變時每 1.2 秒補送一次保活心跳，讓 CYD 連線綠燈維持亮起
    pub fn sync_live_state(&mut self, state: &CydLiveState) {
        if !self.is_open() {
            return;
        }
        let now = Instant::now();
        let changed = self.last_sent_state.as_ref() != Some(state);
        let elapsed = self
            .last_state_at
            .map(|t| now.duration_since(t))
            .unwrap_or(Duration::from_secs(10));

        let critical_changed = self.last_sent_state.as_ref().is_none_or(|prev| {
            prev.key != state.key
                || prev.aoe != state.aoe
                || prev.running != state.running
                || prev.dry_run != state.dry_run
                || prev.scene != state.scene
                || prev.hb_state != state.hb_state
                || prev.id_state != state.id_state
                || prev.fg_state != state.fg_state
        });

        let should_send = (critical_changed && elapsed >= Duration::from_millis(60))
            || (changed && elapsed >= Duration::from_millis(180))
            || elapsed >= Duration::from_millis(1200);

        if should_send && self.send_raw(&state.to_json()).is_ok() {
            self.last_sent_state = Some(state.clone());
            self.last_state_at = Some(now);
        }
    }

    /// 智慧節流推送自動釣魚水花與拾取狀態（釣魚啟動時最快每 220ms 更新一次水花條）
    pub fn sync_fish_state(&mut self, fish: &CydFishState) {
        if !self.is_open() {
            return;
        }
        let now = Instant::now();
        let changed = self.last_sent_fish.as_ref() != Some(fish);
        if !changed {
            return;
        }
        let elapsed = self
            .last_fish_at
            .map(|t| now.duration_since(t))
            .unwrap_or(Duration::from_secs(10));
        let catch_changed = self.last_sent_fish.as_ref().is_none_or(|prev| {
            prev.armed != fish.armed
                || prev.catches != fish.catches
                || prev.casts != fish.casts
                || prev.loot != fish.loot
        });

        if (catch_changed || elapsed >= Duration::from_millis(220))
            && self.send_raw(&fish.to_json()).is_ok()
        {
            self.last_sent_fish = Some(fish.clone());
            self.last_fish_at = Some(now);
        }
    }

    /// 輪詢 CYD 回傳的事件並同步內部遠端狀態（IP / 螢幕方向 / 亮度）
    pub fn poll_events(&mut self, max_items: usize) -> Vec<CydEvent> {
        let mut out = Vec::new();
        let mut closed = false;
        if let Some(rx) = &self.rx {
            for _ in 0..max_items {
                match rx.try_recv() {
                    Ok(ev) => {
                        match &ev {
                            CydEvent::Ack {
                                ip,
                                usb_left,
                                bright,
                                ..
                            } => {
                                self.last_seen_at = Some(Instant::now());
                                if !ip.is_empty() && ip != "0.0.0.0" {
                                    self.remote_ip = ip.clone();
                                }
                                if let Some(ul) = usb_left {
                                    self.remote_usb_left = *ul;
                                }
                                if let Some(b) = bright {
                                    self.remote_bright = *b;
                                }
                            }
                            CydEvent::Touch { .. } => {
                                self.last_seen_at = Some(Instant::now());
                            }
                            CydEvent::Disconnected => {
                                closed = true;
                            }
                            _ => {}
                        }
                        out.push(ev);
                    }
                    Err(_) => break,
                }
            }
        }
        if closed {
            self.disconnect();
            self.status_line = "CYD 連線已關閉".to_owned();
        }
        out
    }
}

impl Drop for CydPanelClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_port_normalization_accepts_valid_and_rejects_injection() {
        assert_eq!(normalize_com_port("com4").unwrap(), "COM4");
        assert_eq!(normalize_com_port(" COM12 ").unwrap(), "COM12");
        assert!(normalize_com_port("COM0").is_err());
        assert!(normalize_com_port("COM999").is_err());
        assert!(normalize_com_port("../COM4").is_err());
        assert!(normalize_com_port("").is_err());
    }

    #[test]
    fn wifi_command_validates_bounds_and_redacts_secrets() {
        assert!(build_cyd_wifi_set_command("", "12345678").is_err());
        assert!(build_cyd_wifi_set_command("HomeWiFi", "short").is_err());
        let cmd = build_cyd_wifi_set_command("HomeWiFi", "MySecretPass123").unwrap();
        let raw = cmd.to_string();
        let redacted = redact_cyd_json_for_log(&raw);
        assert!(redacted.contains("HomeWiFi"));
        assert!(!redacted.contains("MySecretPass123"));
        assert!(redacted.contains("***"));
    }

    #[test]
    fn parse_inbound_touch_and_ack_ignores_boot_noise() {
        assert!(parse_cyd_inbound_line("I (325) CYD_MAIN: boot ok", "USB").is_none());

        let ev = parse_cyd_inbound_line(r#"{"cyd_event":"set_scene","val":"dungeon"}"#, "USB")
            .expect("應解析出切場景事件");
        match ev {
            CydEvent::Touch { source, action } => {
                assert_eq!(source, "USB");
                assert_eq!(action, CydTouchAction::SetScene("dungeon".to_owned()));
            }
            _ => panic!("型別錯誤"),
        }

        let bad = parse_cyd_inbound_line(r#"{"cyd_event":"set_scene","val":"hack"}"#, "Wi-Fi")
            .expect("非法場景應轉為錯誤提示而非執行");
        assert!(matches!(bad, CydEvent::Error(_)));

        let ack = parse_cyd_inbound_line(
            r#"{"cyd_ack":"pong","ip":"192.168.1.88","usb_left":false,"bright":70}"#,
            "Wi-Fi",
        )
        .expect("應解析出 pong ACK");
        match ack {
            CydEvent::Ack {
                ip,
                usb_left,
                bright,
                ..
            } => {
                assert_eq!(ip, "192.168.1.88");
                assert_eq!(usb_left, Some(false));
                assert_eq!(bright, Some(70));
            }
            _ => panic!("應為 Ack"),
        }
    }

    #[test]
    fn build_cyd_report_formats_traditional_chinese_slots_and_percentages() {
        let cfg = LcdDisplayConfig::default();
        let metrics = LcdCombatMetrics {
            dps: 125_400.0,
            total: 1_520_000.0,
            crit_pct: 38.4,
            in_dodge: 3,
            top_spells: vec![
                ("邪惡攻擊".to_owned(), 600_000.0, 20),
                ("剔骨".to_owned(), 300_000.0, 6),
            ],
            ..Default::default()
        };
        let j = build_cyd_report_json(&cfg, &metrics, true);
        assert_eq!(j["cmd"], "report");
        assert_eq!(j["m1"], "秒傷 125.4K");
        assert_eq!(j["m2"], "總傷 1.52M");
        assert_eq!(j["m3"], "致命 38%");
        assert_eq!(j["m4"], "閃避 3 次");
        assert_eq!(j["s1"], "邪惡攻擊");
        assert_eq!(j["p1"], 100);
        assert_eq!(j["s2"], "剔骨");
        assert_eq!(j["p2"], 50);
        assert_eq!(j["pop"], true);
    }
}
