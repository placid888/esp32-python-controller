//! 自動釣魚與 ESP32-S3 UAC 音訊監控模組（對齊 Python `uac_fishing_monitor.py`）。
//!
//! 職責單一：
//! - 讀寫與 Python 共用的 `python/fishing_debug/uac_fishing_ui_config.json`（保留未知欄位）。
//! - 建構與 ESP32-S3 UAC 釣魚韌體 1:1 相容的 UDP JSON 指令（`fish_status` / `fish_stop` / `fish_reset_stats` / `fish_action` / `fish_config`）。
//! - 解析 ESP32 回傳的即時遙測欄位（音量 `level` / 峰值 `peak` / 門檻 / 成功率 / 效率 / 歷史波形 / 事件表）與狀態邊緣轉換。
//! - 提供魔獸常用釣魚與音效切換巨集範本。

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_AUDIO_HISTORY: usize = 80;
const MAX_EVENT_LOG: usize = 40;

/// UAC 釣魚完整參數設定（與 Python `uac_fishing_monitor.py` 的 `uac_fishing_ui_config.json` 完全相容）
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FishingConfig {
    pub threshold: u32,
    pub cast_key: String,
    pub interact_key: String,
    pub lure_key: String,
    pub lure_interval_s: u32,
    pub open_key: String,
    pub open_every: u32,
    pub trash_key: String,
    pub trash_every: u32,
    pub max_casts: u32,
    pub max_catches: u32,
    pub boot_auto_audio: bool,
    pub sync_game_sound: bool,
    pub game_sound_hotkey: String,
}

impl Default for FishingConfig {
    fn default() -> Self {
        Self {
            threshold: 60,
            cast_key: "-".to_owned(),
            interact_key: "f".to_owned(),
            lure_key: "8".to_owned(),
            lure_interval_s: 600,
            open_key: "9".to_owned(),
            open_every: 15,
            trash_key: "0".to_owned(),
            trash_every: 20,
            max_casts: 0,
            max_catches: 0,
            boot_auto_audio: true,
            sync_game_sound: false,
            game_sound_hotkey: "ctrl+shift+f10".to_owned(),
        }
    }
}

impl FishingConfig {
    /// 正規化所有按鍵與數值欄位至合法範圍
    pub fn normalized(&self) -> Self {
        let norm_key = |raw: &str, fallback: &str| -> String {
            let s: String = raw.trim().chars().take(15).collect();
            if s.is_empty() {
                fallback.to_owned()
            } else {
                s
            }
        };
        let mut hotkey = norm_key(&self.game_sound_hotkey, "ctrl+shift+f10");
        if matches!(hotkey.to_ascii_lowercase().as_str(), "f10" | "ctrl+f10") {
            hotkey = "ctrl+shift+f10".to_owned();
        }
        Self {
            threshold: self.threshold.clamp(1, 32767),
            cast_key: norm_key(&self.cast_key, "-"),
            interact_key: norm_key(&self.interact_key, "f"),
            lure_key: norm_key(&self.lure_key, "8"),
            lure_interval_s: self.lure_interval_s.min(86400),
            open_key: norm_key(&self.open_key, "9"),
            open_every: self.open_every.min(9999),
            trash_key: norm_key(&self.trash_key, "0"),
            trash_every: self.trash_every.min(9999),
            max_casts: self.max_casts.min(9999),
            max_catches: self.max_catches.min(9999),
            boot_auto_audio: self.boot_auto_audio,
            sync_game_sound: self.sync_game_sound,
            game_sound_hotkey: hotkey,
        }
    }
}

/// 推算與 Python 共用的 `python/fishing_debug/uac_fishing_ui_config.json` 路徑
pub fn fishing_ui_config_path() -> Option<PathBuf> {
    for root in crate::config::candidate_repo_roots() {
        let py_dir = root.join("python");
        if py_dir.is_dir() {
            return Some(py_dir.join("fishing_debug").join("uac_fishing_ui_config.json"));
        }
    }
    None
}

/// 從指定路徑載入釣魚設定（檔案不存在或損毀時安全退回預設值）
pub fn load_fishing_ui_config_from(path: &Path) -> FishingConfig {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return FishingConfig::default();
    };
    serde_json::from_str::<FishingConfig>(&raw)
        .map(|c| c.normalized())
        .unwrap_or_default()
}

/// 載入預設位置的釣魚設定檔
pub fn load_fishing_ui_config() -> FishingConfig {
    fishing_ui_config_path()
        .map(|p| load_fishing_ui_config_from(&p))
        .unwrap_or_default()
}

/// 無損局部更新並儲存釣魚設定至指定 JSON 路徑（保留 `host` / `port` / `saved_audio_id` 等既有欄位）
pub fn save_fishing_ui_config_to(path: &Path, cfg: &FishingConfig) -> Result<PathBuf, String> {
    let norm = cfg.normalized();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("建立 fishing_debug 目錄失敗：{}", e))?;
    }
    let mut root: Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}));

    let obj = root
        .as_object_mut()
        .ok_or_else(|| "釣魚設定檔根節點必須是 JSON Object".to_owned())?;
    obj.insert("threshold".to_owned(), json!(norm.threshold));
    obj.insert("cast_key".to_owned(), json!(norm.cast_key));
    obj.insert("interact_key".to_owned(), json!(norm.interact_key));
    obj.insert("lure_key".to_owned(), json!(norm.lure_key));
    obj.insert("lure_interval_s".to_owned(), json!(norm.lure_interval_s));
    obj.insert("open_key".to_owned(), json!(norm.open_key));
    obj.insert("open_every".to_owned(), json!(norm.open_every));
    obj.insert("trash_key".to_owned(), json!(norm.trash_key));
    obj.insert("trash_every".to_owned(), json!(norm.trash_every));
    obj.insert("max_casts".to_owned(), json!(norm.max_casts));
    obj.insert("max_catches".to_owned(), json!(norm.max_catches));
    obj.insert("boot_auto_audio".to_owned(), json!(norm.boot_auto_audio));
    obj.insert("sync_game_sound".to_owned(), json!(norm.sync_game_sound));
    obj.insert("game_sound_hotkey".to_owned(), json!(norm.game_sound_hotkey));

    let formatted = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("序列化釣魚設定失敗：{}", e))?;
    std::fs::write(path, formatted).map_err(|e| format!("寫入釣魚設定檔失敗：{}", e))?;
    Ok(path.to_path_buf())
}

/// 儲存釣魚設定至預設共享路徑
pub fn save_fishing_ui_config(cfg: &FishingConfig) -> Result<PathBuf, String> {
    let path = fishing_ui_config_path()
        .ok_or_else(|| "找不到 python/ 目錄，無法儲存釣魚設定".to_owned())?;
    save_fishing_ui_config_to(&path, cfg)
}

/// 釣魚啟動／停止邊緣轉換事件（供 `boot_auto_audio` 與 `sync_game_sound` 自動切換）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingTransition {
    Start,
    Stop,
}

/// 判斷 ESP32 釣魚狀態轉換（與 Python `classify_armed_transition` 1:1 一致，防止重複觸發）
pub fn classify_armed_transition(
    prev_armed: Option<bool>,
    new_armed: bool,
    event: &str,
) -> Option<FishingTransition> {
    let ev = event.trim().to_ascii_lowercase();
    if ev == "goal_reached" || (ev == "disarmed" && prev_armed != Some(false)) {
        return Some(FishingTransition::Stop);
    }
    if ev == "armed" && prev_armed != Some(true) {
        return Some(FishingTransition::Start);
    }
    if prev_armed == Some(false) && new_armed {
        return Some(FishingTransition::Start);
    }
    if prev_armed == Some(true) && !new_armed {
        return Some(FishingTransition::Stop);
    }
    None
}

/// 單點音訊波形取樣（供即時水花曲線圖繪製）
#[derive(Debug, Clone, Copy, Default)]
pub struct AudioSample {
    pub level: u32,
    pub peak: u32,
}

/// 單筆釣魚事件紀錄（供事件表顯示）
#[derive(Debug, Clone)]
pub struct FishingEventEntry {
    pub time_label: String,
    pub event: String,
    pub state: String,
    pub peak: u32,
    pub threshold: u32,
    pub elapsed_ms: u32,
    pub casts: u32,
    pub catches: u32,
}

fn local_hms_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 簡易 UTC+8 顯示（與台灣時區一致，純 UI 顯示用）
    let local = (secs + 8 * 3600) % 86400;
    let h = local / 3600;
    let m = (local % 3600) / 60;
    let s = local % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

/// ESP32 UAC 釣魚即時遙測狀態
#[derive(Debug, Clone)]
pub struct FishingTelemetry {
    pub armed: bool,
    pub prev_armed: Option<bool>,
    pub state: String,
    pub casts: u32,
    pub catches: u32,
    pub misses: u32,
    pub run_casts: u32,
    pub run_catches: u32,
    pub max_casts: u32,
    pub max_catches: u32,
    pub lures: u32,
    pub opens: u32,
    pub trashes: u32,
    pub level: u32,
    pub peak: u32,
    pub threshold: u32,
    pub elapsed_ms: u32,
    pub last_event: String,
    pub session_start: Instant,
    pub bite_peaks: Vec<u32>,
    pub audio_history: VecDeque<AudioSample>,
    pub event_log: VecDeque<FishingEventEntry>,
}

impl Default for FishingTelemetry {
    fn default() -> Self {
        Self {
            armed: false,
            prev_armed: None,
            state: "未連線／待命".to_owned(),
            casts: 0,
            catches: 0,
            misses: 0,
            run_casts: 0,
            run_catches: 0,
            max_casts: 0,
            max_catches: 0,
            lures: 0,
            opens: 0,
            trashes: 0,
            level: 0,
            peak: 0,
            threshold: 60,
            elapsed_ms: 0,
            last_event: String::new(),
            session_start: Instant::now(),
            bite_peaks: Vec::new(),
            audio_history: VecDeque::with_capacity(MAX_AUDIO_HISTORY),
            event_log: VecDeque::with_capacity(MAX_EVENT_LOG),
        }
    }
}

impl FishingTelemetry {
    /// 歸零本地波形、平均水花與事件紀錄
    pub fn reset_local_stats(&mut self) {
        self.casts = 0;
        self.catches = 0;
        self.misses = 0;
        self.run_casts = 0;
        self.run_catches = 0;
        self.lures = 0;
        self.opens = 0;
        self.trashes = 0;
        self.session_start = Instant::now();
        self.bite_peaks.clear();
        self.audio_history.clear();
        self.event_log.clear();
    }

    pub fn success_rate_pct(&self) -> Option<f64> {
        let done = self.catches + self.misses;
        if done == 0 {
            None
        } else {
            Some((self.catches as f64) * 100.0 / (done as f64))
        }
    }

    pub fn avg_bite_peak(&self) -> Option<f64> {
        if self.bite_peaks.is_empty() {
            None
        } else {
            let sum: u64 = self.bite_peaks.iter().map(|v| *v as u64).sum();
            Some(sum as f64 / self.bite_peaks.len() as f64)
        }
    }

    pub fn casts_per_hour(&self) -> f64 {
        let hrs = (self.session_start.elapsed().as_secs_f64() / 3600.0).max(1e-4);
        if self.casts == 0 { 0.0 } else { self.casts as f64 / hrs }
    }

    pub fn fish_per_hour(&self) -> f64 {
        let hrs = (self.session_start.elapsed().as_secs_f64() / 3600.0).max(1e-4);
        if self.catches == 0 { 0.0 } else { self.catches as f64 / hrs }
    }

    /// 從 ESP32 回覆的 JSON 更新釣魚遙測欄位，若觸發開釣／收竿邊緣轉換則回傳 `Some(transition)`
    pub fn observe_reply(&mut self, reply: &Value) -> Option<FishingTransition> {
        let obj = reply.as_object()?;
        let is_fish_reply = obj.contains_key("armed")
            || obj.contains_key("casts")
            || obj.contains_key("catches")
            || obj.contains_key("level")
            || obj
                .get("action")
                .and_then(|v| v.as_str())
                .map(|s| s.starts_with("fish_"))
                .unwrap_or(false)
            || obj
                .get("event")
                .and_then(|v| v.as_str())
                .map(|s| {
                    matches!(
                        s,
                        "armed"
                            | "disarmed"
                            | "bite"
                            | "cast"
                            | "catch"
                            | "miss"
                            | "timeout"
                            | "heartbeat"
                            | "goal_reached"
                    )
                })
                .unwrap_or(false);

        if !is_fish_reply {
            return None;
        }

        let new_armed = obj
            .get("armed")
            .and_then(|v| v.as_bool())
            .unwrap_or(self.armed);
        let ev_str = obj
            .get("event")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let transition = classify_armed_transition(self.prev_armed, new_armed, &ev_str);
        self.armed = new_armed;
        self.prev_armed = Some(new_armed);

        if let Some(v) = obj.get("state").and_then(|v| v.as_str()) {
            self.state = v.to_owned();
        } else if self.armed {
            self.state = "自動釣魚中".to_owned();
        } else {
            self.state = "已待命".to_owned();
        }
        if let Some(v) = obj.get("casts").and_then(|v| v.as_u64()) {
            self.casts = v as u32;
        }
        if let Some(v) = obj.get("catches").and_then(|v| v.as_u64()) {
            self.catches = v as u32;
        }
        if let Some(v) = obj
            .get("timeouts")
            .or_else(|| obj.get("misses"))
            .and_then(|v| v.as_u64())
        {
            self.misses = v as u32;
        }
        if let Some(v) = obj.get("run_casts").and_then(|v| v.as_u64()) {
            self.run_casts = v as u32;
        }
        if let Some(v) = obj.get("run_catches").and_then(|v| v.as_u64()) {
            self.run_catches = v as u32;
        }
        if let Some(v) = obj.get("max_casts").and_then(|v| v.as_u64()) {
            self.max_casts = v as u32;
        }
        if let Some(v) = obj
            .get("max_catches")
            .or_else(|| obj.get("goal"))
            .and_then(|v| v.as_u64())
        {
            self.max_catches = v as u32;
        }
        if let Some(v) = obj.get("lures").and_then(|v| v.as_u64()) {
            self.lures = v as u32;
        }
        if let Some(v) = obj.get("opens").and_then(|v| v.as_u64()) {
            self.opens = v as u32;
        }
        if let Some(v) = obj.get("trashes").and_then(|v| v.as_u64()) {
            self.trashes = v as u32;
        }
        let has_audio = obj.contains_key("level") || obj.contains_key("peak");
        if let Some(v) = obj.get("level").and_then(|v| v.as_u64()) {
            self.level = v as u32;
        }
        if let Some(v) = obj.get("peak").and_then(|v| v.as_u64()) {
            self.peak = v as u32;
        }
        if let Some(v) = obj.get("threshold").and_then(|v| v.as_u64()) {
            self.threshold = v as u32;
        }
        if let Some(v) = obj.get("elapsed_ms").and_then(|v| v.as_u64()) {
            self.elapsed_ms = v as u32;
        }
        if has_audio {
            if self.audio_history.len() >= MAX_AUDIO_HISTORY {
                self.audio_history.pop_front();
            }
            self.audio_history.push_back(AudioSample {
                level: self.level,
                peak: self.peak,
            });
        }
        if !ev_str.is_empty() {
            self.last_event = ev_str.clone();
            if ev_str == "bite" && self.peak > 0 {
                self.bite_peaks.push(self.peak);
                if self.bite_peaks.len() > 200 {
                    self.bite_peaks.remove(0);
                }
            }
            if ev_str != "heartbeat" {
                if self.event_log.len() >= MAX_EVENT_LOG {
                    self.event_log.pop_back();
                }
                self.event_log.push_front(FishingEventEntry {
                    time_label: local_hms_now(),
                    event: ev_str,
                    state: self.state.clone(),
                    peak: self.peak,
                    threshold: self.threshold,
                    elapsed_ms: self.elapsed_ms,
                    casts: self.casts,
                    catches: self.catches,
                });
            }
        }
        transition
    }
}

/// 建構 UAC 釣魚各類 UDP JSON 指令
pub fn cmd_fish_status() -> Value {
    json!({ "action": "fish_status" })
}

/// 訂閱 ESP32-S3 UAC 釣魚即時遙測推播（對齊 Python `uac_fishing_monitor.py`）
pub fn cmd_fish_subscribe(local_port: u16) -> Value {
    json!({ "action": "fish_subscribe", "port": local_port })
}

/// 推算與 Python 共用的 `python/fishing_debug/uac_fishing_log.csv` 路徑
pub fn fishing_log_csv_path() -> Option<PathBuf> {
    for root in crate::config::candidate_repo_roots() {
        let py_dir = root.join("python");
        if py_dir.is_dir() {
            return Some(py_dir.join("fishing_debug").join("uac_fishing_log.csv"));
        }
    }
    None
}

/// 將單筆非心跳釣魚事件附加寫入 CSV（UTF-8 BOM 表頭，與 Python `uac_fishing_log.csv` 欄位 1:1 一致）
pub fn append_fishing_csv_to(
    path: &Path,
    tel: &FishingTelemetry,
    event: &str,
) -> Result<(), String> {
    use std::io::Write;
    let ev = event.trim();
    if ev.is_empty() || ev == "heartbeat" {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("建立 fishing_debug 目錄失敗：{}", e))?;
    }
    let need_header = !path.exists()
        || std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("開啟釣魚 CSV 失敗：{}", e))?;
    if need_header {
        f.write_all(
            "\u{feff}timestamp,event,state,casts,catches,timeouts,success_rate_pct,level,peak,threshold,elapsed_ms,lures,opens,trashes\n"
                .as_bytes(),
        )
        .map_err(|e| format!("寫入釣魚 CSV 表頭失敗：{}", e))?;
    }
    let rate = tel.success_rate_pct().unwrap_or(0.0);
    let state_clean = tel.state.replace(',', " ");
    let line = format!(
        "{},{},{},{},{},{},{:.1},{},{},{},{},{},{},{}\n",
        local_hms_now(),
        ev,
        state_clean,
        tel.casts,
        tel.catches,
        tel.misses,
        rate,
        tel.level,
        tel.peak,
        tel.threshold,
        tel.elapsed_ms,
        tel.lures,
        tel.opens,
        tel.trashes
    );
    f.write_all(line.as_bytes())
        .map_err(|e| format!("寫入釣魚 CSV 失敗：{}", e))?;
    Ok(())
}

/// 附加寫入預設共享位置的 `uac_fishing_log.csv`
pub fn append_fishing_csv(tel: &FishingTelemetry, event: &str) -> Result<(), String> {
    let Some(path) = fishing_log_csv_path() else {
        return Ok(());
    };
    append_fishing_csv_to(&path, tel, event)
}

/// 開釣／停釣時要送的遊戲音效快捷鍵：(送出前等待毫秒, 按鍵)。
///
/// 魔獸只在啟動時或重啟音效系統時才認喇叭，所以要靠插件快捷鍵切換。預設鍵是一組：F10 開、F12 還原；
/// 插件記得自己「已開啟」時會忽略 F10，因此開釣先送一次 F12 再送 F10。自訂鍵視為單一切換鍵。
/// 開釣先等一下，避開韌體剛開始時的拋竿鍵。
pub fn game_sound_keys(start: bool, hotkey: &str) -> Vec<(u64, String)> {
    const ON: &str = "ctrl+shift+f10";
    const OFF: &str = "ctrl+shift+f12";
    match (start, hotkey == ON) {
        (true, true) => vec![(1200, OFF.to_owned()), (600, ON.to_owned())],
        (true, false) => vec![(1200, hotkey.to_owned())],
        (false, true) => vec![(300, OFF.to_owned())],
        (false, false) => vec![(300, hotkey.to_owned())],
    }
}

/// 開始釣魚：`confirm` 代表手機已按兩次確認，韌體沒看到它會拒絕（防誤觸）
pub fn cmd_fish_start_confirmed() -> Value {
    json!({ "action": "fish_start", "confirm": "phone" })
}

pub fn cmd_fish_stop() -> Value {
    json!({ "action": "fish_stop" })
}

pub fn cmd_fish_reset_stats() -> Value {
    json!({ "action": "fish_reset_stats" })
}

pub fn cmd_fish_action(what: &str) -> Value {
    json!({ "action": "fish_action", "what": what })
}

/// 建構與 ESP32-S3 UAC 釣魚韌體完全相容的 `fish_config` UDP 指令（對齊 `uac_fishing_monitor.py`）
pub fn cmd_fish_config(cfg: &FishingConfig) -> Result<Value, String> {
    let cast_key = cfg.cast_key.trim();
    if cast_key.is_empty() || cast_key.len() > 15 {
        return Err("甩竿按鍵不可為空且長度不可超過 15 字元".to_owned());
    }
    let interact_key = cfg.interact_key.trim();
    if interact_key.is_empty() || interact_key.len() > 15 {
        return Err("互動按鍵不可為空且長度不可超過 15 字元".to_owned());
    }
    if cfg.threshold == 0 || cfg.threshold > 32767 {
        return Err("水花門檻必須介於 1 到 32767".to_owned());
    }
    let norm = cfg.normalized();
    Ok(json!({
        "action": "fish_config",
        "threshold": norm.threshold,
        "cast_key": norm.cast_key,
        "interact_key": norm.interact_key,
        "lure_key": norm.lure_key,
        "lure_interval_s": norm.lure_interval_s,
        "open_key": norm.open_key,
        "open_every": norm.open_every,
        "trash_key": norm.trash_key,
        "trash_every": norm.trash_every,
        "max_casts": norm.max_casts,
        "max_catches": norm.max_catches,
    }))
}

/// 魔獸釣魚常用巨集清單（標題, 巨集內容，對齊 Python `WOW_MACROS_TEXT` 全部 5 組）
pub const FISHING_MACROS: [(&str, &str); 5] = [
    (
        "1. 自動上釣餌巨集（建議綁 8，每 600 秒）",
        "/use 亮閃閃的小珠\n/use 夜蟲\n/use 水下誘魚器\n/use 16",
    ),
    (
        "2. 自動開貝殼／箱子巨集（建議綁 9，每 15 竿）",
        "/use 巨型蚌殼\n/use 厚殼蚌\n/use 密封的箱子\n/use 沉重的箱子\n/use 浸水的箱子",
    ),
    (
        "3. 自動清灰色廢物巨集（建議綁 0，每 20 竿）",
        "/run for b=0,4 do for s=1,C_Container.GetContainerNumSlots(b) do local i=C_Container.GetContainerItemInfo(b,s) if i and i.quality==0 then C_Container.PickupContainerItem(b,s) DeleteCursorItem() end end end",
    ),
    (
        "4. 釣魚專用音效（關音樂／環境音，拉高水花）",
        "/run SetCVar(\"Sound_EnableMusic\",0);SetCVar(\"Sound_EnableAmbience\",0);SetCVar(\"Sound_EnableDialog\",0);SetCVar(\"Sound_SFXVolume\",1);SetCVar(\"Sound_MasterVolume\",1)",
    ),
    (
        "5. 回復正常遊戲音效",
        "/run SetCVar(\"Sound_EnableMusic\",1);SetCVar(\"Sound_EnableAmbience\",1);SetCVar(\"Sound_EnableDialog\",1);SetCVar(\"Sound_MasterVolume\",0.5)",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_sound_stop_restores_and_start_recovers() {
        let keys = |s, k| game_sound_keys(s, k).into_iter().map(|(_, k)| k).collect::<Vec<_>>();
        // 停釣要送還原鍵，不是再送一次開啟鍵
        assert_eq!(keys(false, "ctrl+shift+f10"), ["ctrl+shift+f12"]);
        assert_eq!(keys(true, "ctrl+shift+f10"), ["ctrl+shift+f12", "ctrl+shift+f10"]);
        // 自訂的單一切換鍵：開與關都只按一次
        assert_eq!(keys(true, "alt+f9"), ["alt+f9"]);
        assert_eq!(keys(false, "alt+f9"), ["alt+f9"]);
    }

    #[test]
    fn telemetry_parses_fish_reply_tracks_waveform_and_detects_transitions() {
        let mut tel = FishingTelemetry::default();
        assert!(tel.observe_reply(&json!({ "ok": true, "pong": 1 })).is_none());

        let tr_start = tel.observe_reply(&json!({
            "armed": true,
            "state": "waiting_bite",
            "casts": 12,
            "catches": 10,
            "timeouts": 2,
            "lures": 1,
            "opens": 1,
            "trashes": 0,
            "level": 18,
            "peak": 92,
            "threshold": 60,
            "max_catches": 50,
            "event": "armed"
        }));
        assert_eq!(tr_start, Some(FishingTransition::Start));
        assert!(tel.armed);
        assert_eq!(tel.casts, 12);
        assert_eq!(tel.catches, 10);
        assert_eq!(tel.misses, 2);
        assert_eq!(tel.level, 18);
        assert_eq!(tel.peak, 92);
        assert_eq!(tel.audio_history.len(), 1);
        assert_eq!(tel.event_log.len(), 1);
        assert!((tel.success_rate_pct().unwrap() - 83.33).abs() < 0.1);

        let tr_stop = tel.observe_reply(&json!({
            "armed": false,
            "state": "idle",
            "event": "goal_reached"
        }));
        assert_eq!(tr_stop, Some(FishingTransition::Stop));
    }

    #[test]
    fn fish_config_validates_and_matches_firmware_protocol() {
        let bad = FishingConfig {
            threshold: 0,
            ..Default::default()
        };
        assert!(cmd_fish_config(&bad).is_err());

        let ok = FishingConfig::default();
        let val = cmd_fish_config(&ok).expect("預設設定應合法");
        assert_eq!(val["action"], "fish_config");
        assert_eq!(val["threshold"], 60);
        assert_eq!(val["cast_key"], "-");
        assert_eq!(val["interact_key"], "f");
        assert_eq!(val["lure_interval_s"], 600);
        assert_eq!(val["max_catches"], 0);
    }

    #[test]
    fn fishing_ui_config_save_and_load_preserves_unknown_keys() {
        let dir = std::env::temp_dir().join("esp32_rust_fish_cfg_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("uac_fishing_ui_config.json");
        std::fs::write(&path, r#"{"host":"192.168.1.99","port":8888,"saved_audio_id":"dev-1"}"#)
            .unwrap();

        let cfg = FishingConfig {
            threshold: 75,
            cast_key: "2".to_owned(),
            max_catches: 30,
            boot_auto_audio: false,
            ..Default::default()
        };
        save_fishing_ui_config_to(&path, &cfg).unwrap();
        let loaded = load_fishing_ui_config_from(&path);
        assert_eq!(loaded.threshold, 75);
        assert_eq!(loaded.cast_key, "2");
        assert_eq!(loaded.max_catches, 30);
        assert!(!loaded.boot_auto_audio);

        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["host"], "192.168.1.99");
        assert_eq!(raw["saved_audio_id"], "dev-1");

        let sub = cmd_fish_subscribe(54321);
        assert_eq!(sub["action"], "fish_subscribe");
        assert_eq!(sub["port"], 54321);

        let csv_path = dir.join("uac_fishing_log.csv");
        let mut tel = FishingTelemetry::default();
        tel.casts = 5;
        tel.catches = 4;
        tel.misses = 1;
        tel.peak = 88;
        append_fishing_csv_to(&csv_path, &tel, "heartbeat").unwrap();
        assert!(!csv_path.exists());
        append_fishing_csv_to(&csv_path, &tel, "catch").unwrap();
        let csv_txt = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv_txt.contains("success_rate_pct"));
        assert!(csv_txt.contains(",catch,"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
