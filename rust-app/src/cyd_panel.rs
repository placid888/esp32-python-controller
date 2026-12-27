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
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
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
    /// 從副螢幕切換角色設定檔（名稱）
    SetProfile(String),
    /// 手機遙控主控台：指令名稱與參數（`cyd_event = "rc"`，`val = "指令:參數"`）
    Remote { cmd: String, arg: String },
}

/// 手機可遙控的主控台指令白名單
pub const PHONE_REMOTE_CMDS: &[&str] = &[
    "udp_connect",
    "udp_disconnect",
    "out_mode",
    "ping",
    "release_all",
    "combat_mode",
    "fg_guard",
    "aoe_beep",
    "auto_udp",
    "fish_status",
    "fish_sub",
    "fish_reset",
    "fish_trash",
    "fish_cfg",
    "gather",
    "prof_start",
    "prof_stop",
    "log_clear",
    // 釣魚喇叭
    "audio_refresh",
    "audio_esp",
    "audio_restore",
    "fish_boot_audio",
    "fish_game_sound",
    // 戰報分析
    "fight_scan",
    "fight_sel",
    "opt_cat",
    "opt_run",
    "opt_apply",
    "fight_keep",
    "fight_prune",
    "fight_clear",
    "wowlog",
    // 收聽遊戲聲音（主控台手機執行緒直接處理）
    "gstream",
    "gview",
    // 手機抓點與節點按鍵設定
    "pick",
    "node_set",
    // 手機戰術設定、小隊補師、條件式插隊、暫停送鍵
    "tac_set",
    "party_set",
    "boost_set",
    "pause",
    // 離開模式、定時停止、釣魚拾取統計歸零
    "away",
    "timer",
    "loot_clear",
    "char_sync",
    // 設定檔管理：複製、改名、刪除
    "prof_admin",
    // 遠端操作：啟動魔獸、滑鼠點擊、單鍵（主控台手機執行緒直接處理）
    "wowlaunch",
    "wowquit",
    "wowperf",
    "fishstart",
    "mouse",
    "gkey",
    // 虛擬搖桿（全螢幕畫面）
    "pad",
    // 連線速度測試
    "nettest",
    // 任務清單與在 S31 顯示任務（主控台手機執行緒直接處理）
    "quests",
    "quest",
    "qfind",
    "qread",
    // 練專業的資料存到手機（主控台手機執行緒直接處理）
    "book",
    // 手機上的控制台（主控台手機執行緒直接處理）
    "panel",
    // 技能計算
    "calc_scen",
    "calc_stand",
    "calc_real",
    "calc_apply",
    "calc_restore",
];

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
        /// 副螢幕目前色階模式（0~3）
        gamma: Option<u8>,
        /// UDP 配對碼（只會經 USB 回報）
        pair: Option<String>,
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
    /// 手機暫停送鍵中（戰鬥循環照跑）
    pub paused: bool,
    pub apm: u16,
    /// 最近送出的按鍵序列（舊→新，以空白分隔）
    pub key_history: String,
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
            paused: false,
            apm: 0,
            key_history: String::new(),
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
            "pz": self.paused,
            "apm": self.apm,
            "kh": truncate_chars(&self.key_history, 24),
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
    /// 本次累計拾取次數：連續撿到同一種物品時，手機靠它分辨是新的一筆
    pub loot_seq: u32,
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
            "ls": self.loot_seq,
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

/// 副螢幕閒置畫面選項（索引即韌體 `ss` 值）
pub const CYD_IDLE_SCREEN_LABELS: [&str; 3] = ["待機時鐘", "魔獸動畫屏保", "只調暗不換畫面"];

/// 切換 ST7789 色階模式（0~3）
pub fn cmd_cyd_gamma(mode: u8) -> Value {
    json!({ "cmd": "gamma", "mode": mode.min(3) })
}

/// 副螢幕偏好：閒置畫面、長按啟動防誤觸、提示音與音量
pub fn cmd_cyd_cfg(idle_screen: u8, longpress: bool, sound: bool, volume: u8) -> Value {
    json!({
        "cmd": "cfg",
        "ss": idle_screen.min(2),
        "lp": longpress,
        "snd": sound,
        "vol": volume.min(100),
    })
}

/// 依西元年月日計算星期（0=週日）
pub fn weekday_of(y: i64, m: i64, d: i64) -> usize {
    const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let idx = ((m - 1).clamp(0, 11)) as usize;
    ((y + y / 4 - y / 100 + y / 400 + T[idx] + d).rem_euclid(7)) as usize
}

/// 待機時鐘用日期字樣，例如 `12/15 週二`
pub fn cyd_date_label(y: i64, m: i64, d: i64) -> String {
    const W: [&str; 7] = ["週日", "週一", "週二", "週三", "週四", "週五", "週六"];
    format!("{}/{} {}", m, d, W[weekday_of(y, m, d)])
}

/// 校時：一天中的第幾秒＋日期字樣
pub fn cmd_cyd_time(sec_of_day: u32, date: &str) -> Value {
    json!({ "cmd": "time", "sod": sec_of_day % 86400, "date": truncate_chars(date, 12) })
}

/// 角色設定檔清單（最多 8 個，名稱截為 10 字）
pub fn cmd_cyd_profiles(names: &[String], current: &str) -> Value {
    let list: Vec<String> = names.iter().take(8).map(|n| truncate_chars(n, 10)).collect();
    json!({ "cmd": "profiles", "l": list, "cur": truncate_chars(current, 10) })
}

/// 單一技能冷卻監看項目
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CydCooldown {
    pub label: String,
    pub ready: bool,
    /// 進入冷卻後經過時間（0.1 秒）
    pub elapsed_ds: u16,
    /// 學習到的冷卻總長（0.1 秒，0 代表尚未學到）
    pub est_ds: u16,
}

pub fn cmd_cyd_cd(items: &[CydCooldown]) -> Value {
    let l: Vec<Value> = items
        .iter()
        .take(8)
        .map(|c| json!([truncate_chars(&c.label, 8), c.ready, c.elapsed_ds, c.est_ds]))
        .collect();
    json!({ "cmd": "cd", "l": l })
}

/// 把團補模組的摘要字串（`P1:100%  P2:空位  P3:超距`）轉成 5 格 (血量%, 狀態)；狀態 0=正常 1=空位 2=死亡 3=超距
pub fn parse_party_status_line(line: &str) -> Vec<(u8, u8)> {
    let mut out = vec![(0u8, 1u8); 5];
    for part in line.split_whitespace() {
        let Some(rest) = part.strip_prefix('P') else {
            continue;
        };
        let Some((idx, val)) = rest.split_once(':') else {
            continue;
        };
        let Ok(i) = idx.parse::<usize>() else {
            continue;
        };
        if !(1..=5).contains(&i) {
            continue;
        }
        out[i - 1] = if let Some(num) = val.strip_suffix('%') {
            (num.parse::<u8>().unwrap_or(0).min(100), 0)
        } else if val.contains("死亡") {
            (0, 2)
        } else if val.contains("超距") {
            (0, 3)
        } else {
            (0, 1)
        };
    }
    out
}

pub fn cmd_cyd_party(enabled: bool, slots: &[(u8, u8)]) -> Value {
    let p: Vec<Value> = slots.iter().take(5).map(|(hp, st)| json!([hp, st])).collect();
    json!({ "cmd": "party", "en": enabled, "p": p })
}

/// 即時節奏曲線（最近 60 秒、每 2 秒一點）
pub fn cmd_cyd_curve(values: &[u16], unit: &str) -> Value {
    let v: Vec<u16> = values.iter().rev().take(30).rev().copied().collect();
    json!({ "cmd": "curve", "v": v, "unit": truncate_chars(unit, 6) })
}

/// 視覺節點名稱轉成副螢幕短標籤：`Skill_3` → `鍵 3`、`Skill_S2` → `S+2`
pub fn cyd_skill_label(node_name: &str) -> String {
    if let Some(d) = node_name.strip_prefix("Skill_S") {
        return format!("S+{}", d);
    }
    if let Some(d) = node_name.strip_prefix("Skill_") {
        return format!("鍵 {}", d);
    }
    truncate_chars(node_name, 8)
}

/// 按鍵字串縮寫（送鍵歷史用）：`shift+2` → `S2`
pub fn cyd_short_key(key: &str) -> String {
    let k = key.trim().to_ascii_lowercase();
    let k = k
        .replace("shift+", "S")
        .replace("ctrl+", "C")
        .replace("alt+", "A");
    truncate_chars(&k.to_ascii_uppercase(), 4)
}

/// 技能冷卻學習追蹤：記錄每個技能「不可用 → 可用」花了多久，平滑後當作冷卻長度估計
#[derive(Debug, Default)]
pub struct CydCooldownTracker {
    items: Vec<(String, bool, Instant, Option<u32>)>,
}

impl CydCooldownTracker {
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// `nodes`：(標籤, 是否就緒)；回傳最多 8 筆給副螢幕
    pub fn update(&mut self, nodes: &[(String, bool)], now: Instant) -> Vec<CydCooldown> {
        let mut out = Vec::new();
        for (label, ready) in nodes.iter().take(8) {
            let idx = match self.items.iter().position(|it| it.0 == *label) {
                Some(i) => i,
                None => {
                    self.items.push((label.clone(), *ready, now, None));
                    self.items.len() - 1
                }
            };
            let entry = &mut self.items[idx];
            if entry.1 != *ready {
                if *ready {
                    let ms = now.duration_since(entry.2).as_millis().min(u32::MAX as u128) as u32;
                    if (800..=600_000).contains(&ms) {
                        entry.3 = Some(match entry.3 {
                            Some(prev) => (prev * 2 + ms) / 3,
                            None => ms,
                        });
                    }
                }
                entry.1 = *ready;
                entry.2 = now;
            }
            let elapsed_ds = if entry.1 {
                0
            } else {
                (now.duration_since(entry.2).as_millis() / 100).min(65_535) as u16
            };
            out.push(CydCooldown {
                label: label.clone(),
                ready: entry.1,
                elapsed_ds,
                est_ds: entry.3.map(|ms| (ms / 100).min(65_535) as u16).unwrap_or(0),
            });
        }
        out
    }
}

/// 在 UDP 封包 JSON 物件開頭加上配對碼 `"k"`（USB 有線不需要）
pub fn inject_pair_key(raw: &str, key: &str) -> String {
    if key.is_empty() || !raw.starts_with('{') {
        return raw.to_owned();
    }
    let body = &raw[1..];
    let sep = if body.trim_start().starts_with('}') { "" } else { "," };
    format!("{{\"k\":\"{}\"{}{}", key, sep, body)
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

/// CYD 實戰頁「自訂資訊格」可選項目：(代碼, 設定頁名稱, 副螢幕短標籤, 說明)
pub const CYD_TILE_CATALOG: &[(&str, &str, &str, &str)] = &[
    ("mon", "監控按鈕", "監控", "戰鬥循環（自動施放技能）狀態；點此格可啟動／停止，同主程式「▶ 監控」鈕"),
    ("hb", "心跳偵測", "心跳", "遊戲插件心跳：正常／失聯／待命"),
    ("id", "身分比對", "身分", "角色身分比對：吻合／不符／未開"),
    ("fg", "前景守衛", "前景", "魔獸在前景／已暫停送鍵／關閉"),
    ("ctime", "戰鬥時間", "時間", "本場戰鬥已進行時間（脫戰後保留上一場）"),
    ("keys", "本場送鍵", "送鍵", "本場戰鬥已送出的按鍵次數"),
    ("apm", "APM", "APM", "近 15 秒換算的每分鐘送鍵數"),
    ("next", "下一招", "下招", "決策引擎排隊中的下一個技能"),
    ("gate", "等待原因", "等待", "技能閘門目前擋下送鍵的原因"),
    ("boost", "爆發增益", "爆發", "目前啟用中的爆發／增益"),
    ("boss", "首領模式", "首領", "首領戰術模式：啟動／待命／關閉"),
    ("reflex", "反射次數", "反射", "本次啟動以來反射技能觸發次數"),
    ("dispel", "驅散次數", "驅散", "本次啟動以來驅散次數"),
    ("heal", "團隊治療", "團補", "隊伍治療輔助狀態"),
    ("mode", "輸出模式", "輸出", "實際送鍵或模擬（不送鍵）"),
    ("scene", "目前場景", "場景", "單刷／副本／木樁"),
    ("fps", "視覺掃描", "視覺", "畫面掃描頻率（Hz）"),
    ("last", "上場結算", "上場", "上一場戰後結算第 1 格指標"),
    ("fish", "自動釣魚", "釣魚", "釣魚狀態與上鉤次數"),
    ("clock", "目前時間", "時鐘", "電腦目前時間 HH:MM"),
];

/// 預設資訊格（8 格，雙欄排列）
pub const CYD_DEFAULT_TILES: &[&str] = &["hb", "id", "fg", "ctime", "keys", "next", "boost", "mode"];

/// 副螢幕最多顯示的資訊格數（隱藏場景鈕時 5 列 × 2 欄）
pub const CYD_MAX_TILES: usize = 10;

/// 查詢資訊格代碼對應的 (設定頁名稱, 短標籤, 說明)
pub fn cyd_tile_meta(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    CYD_TILE_CATALOG
        .iter()
        .find(|(k, ..)| *k == id)
        .map(|(_, name, short, desc)| (*name, *short, *desc))
}

/// 清理使用者選擇的資訊格：移除未知代碼與重複項目，最多 10 格
pub fn normalize_cyd_tile_ids(ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if cyd_tile_meta(id).is_some() && !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
        if out.len() >= CYD_MAX_TILES {
            break;
        }
    }
    out
}

pub fn default_cyd_tile_ids() -> Vec<String> {
    CYD_DEFAULT_TILES.iter().map(|s| (*s).to_owned()).collect()
}

/// 已計算好的一格資訊：標籤、數值與顏色代碼（g 綠 / r 紅 / y 金 / o 橘 / c 青 / p 粉 / m 灰 / w 白）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CydTile {
    pub label: String,
    pub value: String,
    pub color: char,
}

impl CydTile {
    pub fn new(label: &str, value: impl Into<String>, color: char) -> Self {
        Self {
            label: label.chars().take(5).collect(),
            value: value.into().chars().take(12).collect(),
            color,
        }
    }
}

/// 建立 `{"cmd":"tiles"}` 指令：`t` 為 [標籤, 數值, 顏色] 陣列，`sb` 控制是否顯示場景切換鈕
pub fn cmd_cyd_tiles(tiles: &[CydTile], scene_buttons: bool) -> Value {
    let t: Vec<Value> = tiles
        .iter()
        .take(CYD_MAX_TILES)
        .map(|x| json!([x.label, x.value, x.color.to_string()]))
        .collect();
    json!({ "cmd": "tiles", "t": t, "sb": scene_buttons })
}

/// 取出 CYD 關鍵觸控事件（急停／停釣）附帶的序號 `seq`；沒有序號的事件回傳 `None`
pub fn cyd_event_seq(line: &str) -> Option<u32> {
    let trimmed = line.trim();
    let start = trimmed.find('{')?;
    let v: Value = serde_json::from_str(&trimmed[start..]).ok()?;
    let obj = v.as_object()?;
    obj.get("cyd_event")?.as_str()?;
    let seq = obj.get("seq")?.as_u64()?;
    u32::try_from(seq).ok().filter(|s| *s > 0)
}

/// 手機專屬：全部資訊格 `[代碼, 標籤, 數值, 顏色]`
pub fn cmd_phone_tiles_all(ids: &[String], tiles: &[CydTile]) -> Value {
    let t: Vec<Value> = ids
        .iter()
        .zip(tiles.iter())
        .map(|(id, x)| json!([id, x.label, x.value, x.color.to_string()]))
        .collect();
    json!({ "cmd": "tiles_all", "t": t })
}

/// 手機專屬：全部視覺節點命中狀態與掃描效能
pub fn cmd_phone_nodes(nodes: &[(String, bool)], scan_hz: f32, grab_ms: f32) -> Value {
    let l: Vec<Value> = nodes.iter().map(|(n, m)| json!([truncate_chars(n, 24), m])).collect();
    json!({
        "cmd": "nodes",
        "l": l,
        "hz": (scan_hz * 10.0).round() / 10.0,
        "grab": (grab_ms * 10.0).round() / 10.0,
    })
}

/// 手機遙控頁需要的主控台狀態快照
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhoneCtlStatus {
    /// 主控台是否允許手機遙控
    pub allowed: bool,
    pub udp_open: bool,
    /// 0=未連線 1=等待回覆 2=已連線
    pub conn: u8,
    pub host: String,
    pub dry_run: bool,
    pub auto_udp: bool,
    /// 最近一次 ESP32 回覆距今秒數（無則 -1）
    pub ack_s: i32,
    pub combat_mode: String,
    pub fg_guard: bool,
    pub aoe_beep: bool,
    pub vision: bool,
    /// 水花門檻、目標竿數、目標上鉤、上餌間隔秒、每幾竿開物、每幾竿清廢
    pub fish: [u32; 6],
    /// 釣魚按鍵：甩竿、互動、魚餌、開物、清廢
    pub fish_keys: [String; 5],
    /// 離開模式：開關、觸發警示種類、定時剩餘秒數（-1 沒計時）、定時分鐘、最近自動停止原因
    pub away_on: bool,
    pub away_kinds: Vec<u8>,
    pub away_left: i32,
    pub away_min: u32,
    pub away_reason: String,
    pub away_hit: u32,
    pub prof_running: bool,
    pub prof_key: String,
    pub prof_count: u32,
    pub prof_ms: u32,
    pub prof_done: u32,
    pub prof_total: u32,
    pub gather_pending: bool,
    pub gather_mount: String,
    pub gather_ms: u32,
    /// 目前預設喇叭、是否找到 ESP32 喇叭、目前是否就是 ESP32 喇叭、能否還原、開釣自動切喇叭、開釣切遊戲音效
    pub audio_cur: String,
    pub audio_esp: bool,
    pub audio_is_esp: bool,
    pub audio_can_restore: bool,
    pub boot_auto_audio: bool,
    pub sync_game_sound: bool,
    /// 遊戲聲音串流：0 沒人聽 1 魔獸 2 系統全部 3 錯誤、說明、收聽手機數
    pub gs_state: u8,
    pub gs_text: String,
    pub gs_n: usize,
    /// 魔獸設定檔裡的 3D 解析度百分比（0 讀不到）
    pub wow_scale: u32,
    pub msg: String,
    pub msg_id: u32,
}

/// 手機專屬：主控台遙控狀態
pub fn cmd_phone_ctl(s: &PhoneCtlStatus) -> Value {
    json!({
        "cmd": "ctl",
        "on": s.allowed,
        "udp": s.udp_open,
        "conn": s.conn,
        "host": truncate_chars(&s.host, 40),
        "dry": s.dry_run,
        "auto": s.auto_udp,
        "ack": s.ack_s,
        "cm": s.combat_mode,
        "fg": s.fg_guard,
        "beep": s.aoe_beep,
        "vis": s.vision,
        "fc": s.fish,
        "fk": s.fish_keys.iter().map(|k| truncate_chars(k, 15)).collect::<Vec<_>>(),
        "aw": [s.away_on, s.away_left, s.away_min, truncate_chars(&s.away_reason, 40), s.away_hit],
        "awk": s.away_kinds,
        "pr": [s.prof_running, truncate_chars(&s.prof_key, 16), s.prof_count, s.prof_ms, s.prof_done, s.prof_total],
        "ga": [s.gather_pending, truncate_chars(&s.gather_mount, 16), s.gather_ms],
        "gs": [s.gs_state, truncate_chars(&s.gs_text, 40), s.gs_n],
        "au": [truncate_chars(&s.audio_cur, 40), s.audio_esp, s.audio_is_esp, s.audio_can_restore, s.boot_auto_audio, s.sync_game_sound],
        "ws": s.wow_scale,
        "msg": truncate_chars(&s.msg, 120),
        "mid": s.msg_id,
    })
}

/// 手機專屬：完整戰後結算（全部技能，不限 4 筆）
pub fn cmd_phone_report_full(m: &LcdCombatMetrics) -> Value {
    let spells: Vec<Value> = m
        .top_spells
        .iter()
        .take(24)
        .map(|(n, d, c)| json!([truncate_chars(n, 16), d.round(), c]))
        .collect();
    json!({
        "cmd": "report_full",
        "dps": m.dps.round(),
        "total": m.total.round(),
        "crit": (m.crit_pct * 10.0).round() / 10.0,
        "dodge": m.in_dodge,
        "parry": m.in_parry,
        "block": m.in_block,
        "intr": m.interrupts,
        "miss": m.out_miss,
        "spells": spells,
    })
}

/// 回覆 CYD 關鍵事件已收到的確認封包
pub fn cmd_cyd_event_ack(seq: u32) -> Value {
    json!({ "cmd": "ack", "seq": seq })
}

/// CYD 背景保活封包：讓副螢幕的失聯看門狗知道主控台仍在線（即使視窗最小化不重繪）
pub fn cmd_cyd_keepalive() -> Value {
    json!({ "cmd": "ka" })
}

/// 關鍵事件序號去重：CYD 收不到 ack 會重送同一序號，10 秒內重複的序號只回 ack 不重複執行
#[derive(Debug, Default)]
pub struct CydSeqDedupe {
    seen: Vec<(u32, Instant)>,
}

impl CydSeqDedupe {
    const WINDOW: Duration = Duration::from_secs(10);
    const CAPACITY: usize = 32;

    /// 第一次看到此序號回傳 `true`（應執行）；重複回傳 `false`
    pub fn first_time(&mut self, seq: u32, now: Instant) -> bool {
        self.seen
            .retain(|(_, t)| now.duration_since(*t) < Self::WINDOW);
        if self.seen.iter().any(|(s, _)| *s == seq) {
            return false;
        }
        if self.seen.len() >= Self::CAPACITY {
            self.seen.remove(0);
        }
        self.seen.push((seq, now));
        true
    }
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
            "rc" => {
                let (cmd, arg) = val.split_once(':').unwrap_or((val, ""));
                if !PHONE_REMOTE_CMDS.contains(&cmd) || arg.chars().count() > 512 {
                    return Some(CydEvent::Error(format!("忽略未定義的手機遙控指令：{}", cmd)));
                }
                CydTouchAction::Remote {
                    cmd: cmd.to_owned(),
                    arg: arg.to_owned(),
                }
            }
            "set_profile" => {
                if val.is_empty() || val.chars().count() > 64 {
                    return Some(CydEvent::Error("忽略 CYD 無效的設定檔名稱".to_owned()));
                }
                CydTouchAction::SetProfile(val.to_owned())
            }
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
        let gamma = obj
            .get("gamma")
            .and_then(|x| x.as_u64())
            .filter(|g| *g <= 3)
            .map(|g| g as u8);
        let pair = obj
            .get("pair")
            .and_then(|x| x.as_str())
            .filter(|p| p.len() == 6 && p.chars().all(|c| c.is_ascii_digit()))
            .map(|p| p.to_owned());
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
            gamma,
            pair,
            message: msg,
        });
    }

    None
}

/// 區網探索到的 CYD 副螢幕裝置資訊
#[derive(Debug, Clone)]
pub struct DiscoveredCyd {
    /// 裝置名稱（CYD 或 Android 手機）
    pub device: String,
    /// 手機在「允許配對」期間會附上配對碼
    pub pair: Option<String>,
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
                    device: v
                        .get("device")
                        .and_then(|x| x.as_str())
                        .unwrap_or("ESP32-CYD")
                        .chars()
                        .take(32)
                        .collect(),
                    pair: v
                        .get("pair")
                        .and_then(|x| x.as_str())
                        .filter(|p| p.len() == 6 && p.chars().all(|c| c.is_ascii_digit()))
                        .map(str::to_owned),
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
    last_sent_tiles: Option<(Vec<CydTile>, bool)>,
    last_tiles_at: Option<Instant>,
    /// 其他低頻資料（冷卻、隊伍、曲線、校時、設定檔清單）的節流紀錄：鍵 → (內容簽章, 上次送出)
    keyed_sent: HashMap<&'static str, (String, Instant)>,
    /// UDP 配對碼（背景執行緒共用，可在連線中更新）
    pair_key: Arc<Mutex<String>>,
    /// 多機顯示：同步推送到 Android 手機副屏
    pub phones: crate::phone_panel::PhoneHub,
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
            last_sent_tiles: None,
            last_tiles_at: None,
            keyed_sent: HashMap::new(),
            pair_key: Arc::new(Mutex::new(String::new())),
            phones: crate::phone_panel::PhoneHub::new(),
            last_seen_at: None,
            remote_usb_left: true,
            remote_bright: 85,
            remote_ip: String::new(),
            status_line: "CYD 副螢幕未啟用".to_owned(),
        }
    }

    /// 任一顯示裝置（CYD 或手機）可推送
    pub fn is_open(&self) -> bool {
        self.primary_open() || self.phones.active()
    }

    /// CYD 本體連線中（USB 或 Wi-Fi）
    pub fn primary_open(&self) -> bool {
        self.tx.is_some() && self.active_mode != CydLinkMode::Off && (self.usb_ready || self.udp_ready)
    }

    /// 只送給手機副屏的延伸資料（CYD 不需要，省頻寬）
    pub fn send_phone_only(&self, payload: &Value) {
        if self.phones.active() {
            let _ = self.phones.send_raw(payload.to_string());
        }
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

        let pair_key = Arc::clone(&self.pair_key);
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
                let mut dedupe = CydSeqDedupe::default();
                let mut last_tx = Instant::now();
                let ack_raw = |seq: u32| cmd_cyd_event_ack(seq).to_string();
                // UDP 封包一律帶上配對碼，CYD 才會接受（USB 有線不需要）
                let udp_wrap = |raw: &str| -> String {
                    let key = pair_key.lock().map(|k| k.clone()).unwrap_or_default();
                    inject_pair_key(raw, &key)
                };

                loop {
                    // 0. 背景保活：超過 1 秒沒送任何封包就補一筆 ka，讓 CYD 失聯看門狗維持在線
                    if last_tx.elapsed() >= Duration::from_millis(1000) {
                        let ka = cmd_cyd_keepalive().to_string();
                        let mut sent_usb = false;
                        #[cfg(windows)]
                        if let Some(sp) = serial.as_mut() {
                            sent_usb = sp.write_json_line(&ka).is_ok();
                        }
                        if !sent_usb {
                            if let Some((sock, addr)) = &udp {
                                let _ = sock.send_to(udp_wrap(&ka).as_bytes(), addr);
                            }
                        }
                        last_tx = Instant::now();
                    }

                    // 1. 排空待送出的 JSON 指令佇列
                    let mut quit = false;
                    while let Ok(msg) = msg_rx.try_recv() {
                        match msg {
                            WorkerMsg::Shutdown => {
                                quit = true;
                                break;
                            }
                            WorkerMsg::SendJson(raw) => {
                                last_tx = Instant::now();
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
                                        if let Err(e) = sock.send_to(udp_wrap(&raw).as_bytes(), addr) {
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
                                    // 急停／停釣：立即沿 USB 回 ack，重送的同序號只回 ack 不重複執行
                                    if let Some(seq) = cyd_event_seq(&line) {
                                        let _ = sp.write_json_line(&ack_raw(seq));
                                        if !dedupe.first_time(seq, Instant::now()) {
                                            continue;
                                        }
                                    }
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
                            Ok((n, src)) => {
                                let text = String::from_utf8_lossy(&udp_buf[..n]);
                                for line in text.lines() {
                                    // 急停／停釣：立即沿 UDP 回 ack 給來源 CYD，重送的同序號只回 ack
                                    if let Some(seq) = cyd_event_seq(line) {
                                        let _ = sock.send_to(udp_wrap(&ack_raw(seq)).as_bytes(), src);
                                        if !dedupe.first_time(seq, Instant::now()) {
                                            continue;
                                        }
                                    }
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
        self.last_sent_tiles = None;
        self.last_tiles_at = None;
        self.keyed_sent.clear();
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
        self.last_sent_tiles = None;
        self.keyed_sent.clear();
    }

    /// 設定 UDP 配對碼（6 位數；空字串代表未設定）
    pub fn set_pair_key(&self, key: &str) {
        if let Ok(mut k) = self.pair_key.lock() {
            *k = key.trim().to_owned();
        }
    }

    /// 通用節流推送：簽章變動時最快每 `min_gap` 送一次；未變動時每 `refresh` 補送
    pub fn sync_keyed(
        &mut self,
        key: &'static str,
        signature: String,
        payload: &Value,
        min_gap: Duration,
        refresh: Duration,
    ) {
        if !self.is_open() {
            return;
        }
        let now = Instant::now();
        let (changed, elapsed) = match self.keyed_sent.get(key) {
            Some((sig, at)) => (*sig != signature, now.duration_since(*at)),
            None => (true, Duration::from_secs(3600)),
        };
        if ((changed && elapsed >= min_gap) || elapsed >= refresh) && self.send_raw(payload).is_ok() {
            self.keyed_sent.insert(key, (signature, now));
        }
    }

    /// 同 `sync_keyed`，但只送手機副屏
    pub fn sync_keyed_phone(
        &mut self,
        key: &'static str,
        signature: String,
        payload: &Value,
        min_gap: Duration,
        refresh: Duration,
    ) {
        if !self.phones.active() {
            return;
        }
        let now = Instant::now();
        let (changed, elapsed) = match self.keyed_sent.get(key) {
            Some((sig, at)) => (*sig != signature, now.duration_since(*at)),
            None => (true, Duration::from_secs(3600)),
        };
        if (changed && elapsed >= min_gap) || elapsed >= refresh {
            self.send_phone_only(payload);
            self.keyed_sent.insert(key, (signature, now));
        }
    }

    /// 清除節流紀錄，下一輪全部資料重新推送（新裝置加入時）
    pub fn reset_throttle(&mut self) {
        self.last_sent_state = None;
        self.last_sent_fish = None;
        self.last_sent_tiles = None;
        self.keyed_sent.clear();
    }

    /// 立即排入一筆 JSON 指令送往 CYD
    pub fn send_raw(&self, payload: &Value) -> Result<(), String> {
        let raw = payload.to_string();
        let phone_ok = self.phones.active() && self.phones.send_raw(raw.clone()).is_ok();
        let Some(tx) = &self.tx else {
            return if phone_ok { Ok(()) } else { Err("CYD 副螢幕尚未連線".to_owned()) };
        };
        match tx.try_send(WorkerMsg::SendJson(raw)) {
            Ok(()) => Ok(()),
            Err(_) if phone_ok => Ok(()),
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
                || prev.paused != state.paused
        });

        let should_send = (critical_changed && elapsed >= Duration::from_millis(60))
            || (changed && elapsed >= Duration::from_millis(180))
            || elapsed >= Duration::from_millis(1200);

        if should_send && self.send_raw(&state.to_json()).is_ok() {
            self.last_sent_state = Some(state.clone());
            self.last_state_at = Some(now);
        }
    }

    /// 推送實戰頁自訂資訊格：內容變動時最快每 250ms 推送；未變動時每 3 秒補送（CYD 重開機後可自動恢復）
    pub fn sync_tiles(&mut self, tiles: &[CydTile], scene_buttons: bool) {
        if !self.is_open() {
            return;
        }
        let now = Instant::now();
        let changed = self
            .last_sent_tiles
            .as_ref()
            .is_none_or(|(t, sb)| t.as_slice() != tiles || *sb != scene_buttons);
        let elapsed = self
            .last_tiles_at
            .map(|t| now.duration_since(t))
            .unwrap_or(Duration::from_secs(10));
        let should_send = (changed && elapsed >= Duration::from_millis(250))
            || elapsed >= Duration::from_secs(3);
        if should_send && self.send_raw(&cmd_cyd_tiles(tiles, scene_buttons)).is_ok() {
            self.last_sent_tiles = Some((tiles.to_vec(), scene_buttons));
            self.last_tiles_at = Some(now);
        }
    }

    /// 上次告訴副螢幕與手機的狀態是「釣魚中」：停止後還要再送一次，畫面才會跟著改
    pub fn fish_shown_armed(&self) -> bool {
        self.last_sent_fish.as_ref().is_some_and(|f| f.armed)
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
                || prev.loot_seq != fish.loot_seq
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
        out.extend(self.phones.poll_events(max_items));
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

    #[test]
    fn cyd_event_seq_extracts_only_sequenced_events() {
        assert_eq!(
            cyd_event_seq(r#"{"cyd_event":"emergency_stop","seq":4242}"#),
            Some(4242)
        );
        assert_eq!(cyd_event_seq(r#"{"cyd_event":"toggle_combat"}"#), None);
        assert_eq!(cyd_event_seq(r#"{"cyd_event":"fish_stop","seq":0}"#), None);
        assert_eq!(cyd_event_seq(r#"{"cyd_ack":"pong","seq":7}"#), None);
        assert_eq!(cyd_event_seq("I (123) CYD_MAIN: boot"), None);
        assert_eq!(cmd_cyd_event_ack(9)["seq"], 9);
        assert_eq!(cmd_cyd_event_ack(9)["cmd"], "ack");
    }

    #[test]
    fn cyd_extra_commands_and_helpers() {
        assert_eq!(cyd_date_label(2026, 12, 15), "12/15 週二");
        assert_eq!(cyd_date_label(2024, 2, 29), "2/29 週四");
        assert_eq!(
            parse_party_status_line("P1:100%  P2:空位  P3:超距  P4:死亡  P5:42%"),
            vec![(100, 0), (0, 1), (0, 3), (0, 2), (42, 0)]
        );
        assert_eq!(parse_party_status_line(""), vec![(0, 1); 5]);
        let j = cmd_cyd_cfg(9, true, false, 250);
        assert_eq!(j["ss"], 2);
        assert_eq!(j["vol"], 100);
        let c = cmd_cyd_curve(&(0..40).collect::<Vec<u16>>(), "APM");
        assert_eq!(c["v"].as_array().unwrap().len(), 30);
        assert_eq!(c["v"][29], 39);
        let raw = cmd_cyd_keepalive().to_string();
        let wrapped = inject_pair_key(&raw, "123456");
        let v: Value = serde_json::from_str(&wrapped).unwrap();
        assert_eq!(v["k"], "123456");
        assert_eq!(v["cmd"], "ka");
        assert_eq!(inject_pair_key("{}", "123456"), "{\"k\":\"123456\"}");
        assert_eq!(inject_pair_key(&raw, ""), raw);
        let rc = parse_cyd_inbound_line(r#"{"cyd_event":"rc","val":"fish_cfg:{\"thr\":80}"}"#, "手機 A");
        match rc {
            Some(CydEvent::Touch { action: CydTouchAction::Remote { cmd, arg }, .. }) => {
                assert_eq!(cmd, "fish_cfg");
                assert_eq!(arg, r#"{"thr":80}"#);
            }
            other => panic!("unexpected {:?}", other),
        }
        assert!(matches!(
            parse_cyd_inbound_line(r#"{"cyd_event":"rc","val":"format_disk:c"}"#, "手機 A"),
            Some(CydEvent::Error(_))
        ));
        let ctl = cmd_phone_ctl(&PhoneCtlStatus { allowed: true, fish: [60, 0, 0, 600, 5, 10], ..Default::default() });
        assert_eq!(ctl["cmd"], "ctl");
        assert_eq!(ctl["fc"][3], 600);
        assert_eq!(ctl["fk"].as_array().map(Vec::len), Some(5));
        assert_eq!(ctl["aw"][1], 0);
        let ev = parse_cyd_inbound_line(r#"{"cyd_event":"rc","val":"timer:30"}"#, "UDP");
        assert!(matches!(ev, Some(CydEvent::Touch { action: CydTouchAction::Remote { ref cmd, ref arg }, .. }) if cmd == "timer" && arg == "30"));
        let ev = parse_cyd_inbound_line("{\"cyd_event\":\"set_profile\",\"val\":\"法師\"}", "USB");
        assert!(matches!(ev, Some(CydEvent::Touch { action: CydTouchAction::SetProfile(ref n), .. }) if n == "法師"));
        let ack = parse_cyd_inbound_line("{\"cyd_ack\":\"pong\",\"gamma\":2,\"pair\":\"012345\"}", "USB");
        assert!(matches!(ack, Some(CydEvent::Ack { gamma: Some(2), pair: Some(ref p), .. }) if p == "012345"));
    }

    #[test]
    fn cyd_cooldown_tracker_learns_duration() {
        let mut t = CydCooldownTracker::default();
        let t0 = Instant::now();
        let n = |r: bool| vec![("鍵 1".to_owned(), r)];
        assert!(t.update(&n(true), t0)[0].ready);
        let c = t.update(&n(false), t0 + Duration::from_millis(100));
        assert!(!c[0].ready);
        assert_eq!(c[0].est_ds, 0);
        let c = t.update(&n(false), t0 + Duration::from_millis(3100));
        assert_eq!(c[0].elapsed_ds, 30);
        let c = t.update(&n(true), t0 + Duration::from_millis(6100));
        assert!(c[0].ready);
        assert_eq!(c[0].est_ds, 60);
        assert_eq!(cyd_skill_label("Skill_S2"), "S+2");
        assert_eq!(cyd_skill_label("Skill_3"), "鍵 3");
        assert_eq!(cyd_short_key("shift+2"), "S2");
    }

    #[test]
    fn cyd_tiles_normalize_and_command_shape() {
        let ids: Vec<String> = ["hb", "bogus", "hb", "ctime", " keys "]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(normalize_cyd_tile_ids(&ids), vec!["hb", "ctime", "keys"]);
        let many: Vec<String> = CYD_TILE_CATALOG.iter().map(|(k, ..)| k.to_string()).collect();
        assert_eq!(normalize_cyd_tile_ids(&many).len(), CYD_MAX_TILES);
        assert!(CYD_DEFAULT_TILES.iter().all(|id| cyd_tile_meta(id).is_some()));

        let j = cmd_cyd_tiles(&[CydTile::new("心跳", "正常", 'g')], false);
        assert_eq!(j["cmd"], "tiles");
        assert_eq!(j["t"][0][0], "心跳");
        assert_eq!(j["t"][0][1], "正常");
        assert_eq!(j["t"][0][2], "g");
        assert_eq!(j["sb"], false);
        assert!(j.to_string().len() < 1000);
    }

    #[test]
    fn cyd_seq_dedupe_executes_retries_once_and_expires() {
        let mut d = CydSeqDedupe::default();
        let t0 = Instant::now();
        assert!(d.first_time(100, t0));
        assert!(!d.first_time(100, t0 + Duration::from_millis(300)));
        assert!(!d.first_time(100, t0 + Duration::from_millis(2700)));
        assert!(d.first_time(101, t0 + Duration::from_millis(3000)));
        // 超過 10 秒視窗後同序號（例如 CYD 重開機撞號）可再次執行
        assert!(d.first_time(100, t0 + Duration::from_secs(11)));
    }
}
