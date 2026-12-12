//! 自動釣魚與 ESP32-S3 UAC 音訊監控模組（Phase 5）。
//!
//! 職責單一：
//! - 建構與 ESP32-S3 UAC 釣魚韌體相容的 UDP JSON 指令（`fish_status` / `fish_stop` / `fish_reset_stats` / `fish_action` / `fish_config`）。
//! - 解析 ESP32 回傳的 ACK JSON 遙測欄位，更新即時狀態。
//! - 提供魔獸常用釣魚與音效切換巨集範本。

use serde_json::{json, Value};

/// UAC 釣魚參數設定（供推送 `fish_config`）
#[derive(Debug, Clone)]
pub struct FishingConfig {
    pub cast_key: String,
    pub threshold: u32,
    pub goal_catches: u32,
    pub lure_interval_sec: u32,
    pub open_every_casts: u32,
    pub trash_every_casts: u32,
}

impl Default for FishingConfig {
    fn default() -> Self {
        Self {
            cast_key: "1".to_owned(),
            threshold: 1800,
            goal_catches: 0,
            lure_interval_sec: 600,
            open_every_casts: 15,
            trash_every_casts: 20,
        }
    }
}

/// ESP32 UAC 釣魚即時遙測狀態
#[derive(Debug, Clone)]
pub struct FishingTelemetry {
    pub armed: bool,
    pub state: String,
    pub casts: u32,
    pub catches: u32,
    pub misses: u32,
    pub peak: u32,
    pub threshold: u32,
    pub goal: u32,
    pub last_event: String,
}

impl Default for FishingTelemetry {
    fn default() -> Self {
        Self {
            armed: false,
            state: "未連線／待命".to_owned(),
            casts: 0,
            catches: 0,
            misses: 0,
            peak: 0,
            threshold: 0,
            goal: 0,
            last_event: String::new(),
        }
    }
}

impl FishingTelemetry {
    /// 從 ESP32 回覆的 JSON 更新釣魚遙測欄位（若非釣魚回覆則回傳 false）
    pub fn observe_reply(&mut self, reply: &Value) -> bool {
        let Some(obj) = reply.as_object() else {
            return false;
        };
        let is_fish_reply = obj.contains_key("armed")
            || obj.contains_key("casts")
            || obj.contains_key("catches")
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
                        "armed" | "disarmed" | "bite" | "cast" | "catch" | "miss" | "goal_reached"
                    )
                })
                .unwrap_or(false);

        if !is_fish_reply {
            return false;
        }

        if let Some(v) = obj.get("armed").and_then(|v| v.as_bool()) {
            self.armed = v;
        }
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
        if let Some(v) = obj.get("misses").and_then(|v| v.as_u64()) {
            self.misses = v as u32;
        }
        if let Some(v) = obj.get("peak").and_then(|v| v.as_u64()) {
            self.peak = v as u32;
        }
        if let Some(v) = obj.get("threshold").and_then(|v| v.as_u64()) {
            self.threshold = v as u32;
        }
        if let Some(v) = obj.get("goal").and_then(|v| v.as_u64()) {
            self.goal = v as u32;
        }
        if let Some(ev) = obj.get("event").and_then(|v| v.as_str()) {
            self.last_event = ev.to_owned();
        }
        true
    }
}

/// 建構 UAC 釣魚各類 UDP JSON 指令
pub fn cmd_fish_status() -> Value {
    json!({ "action": "fish_status" })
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

pub fn cmd_fish_config(cfg: &FishingConfig) -> Result<Value, String> {
    let key = cfg.cast_key.trim();
    if key.is_empty() || key.len() > 16 {
        return Err("拋竿按鍵不可為空且長度不可超過 16 字元".to_owned());
    }
    if cfg.threshold == 0 || cfg.threshold > 32767 {
        return Err("水花靈敏度閾值必須介於 1 到 32767".to_owned());
    }
    Ok(json!({
        "action": "fish_config",
        "cast_key": key,
        "threshold": cfg.threshold,
        "goal": cfg.goal_catches,
        "lure_interval": cfg.lure_interval_sec,
        "open_every": cfg.open_every_casts,
        "trash_every": cfg.trash_every_casts,
    }))
}

/// 魔獸釣魚常用巨集清單（標題, 巨集內容）
pub const FISHING_MACROS: [(&str, &str); 4] = [
    (
        "1. 自動上釣餌巨集（建議綁 8）",
        "/use 亮閃閃的小珠\n/use 夜蟲\n/use 水下誘魚器\n/use 16",
    ),
    (
        "2. 自動開貝殼／箱子巨集（建議綁 9）",
        "/use 巨型蚌殼\n/use 厚殼蚌\n/use 密封的箱子\n/use 沉重的箱子\n/use 浸水的箱子",
    ),
    (
        "3. 釣魚專用音效（關音樂／環境音，拉高水花）",
        "/run SetCVar(\"Sound_EnableMusic\",0);SetCVar(\"Sound_EnableAmbience\",0);SetCVar(\"Sound_EnableDialog\",0);SetCVar(\"Sound_SFXVolume\",1);SetCVar(\"Sound_MasterVolume\",1)",
    ),
    (
        "4. 回復正常遊戲音效",
        "/run SetCVar(\"Sound_EnableMusic\",1);SetCVar(\"Sound_EnableAmbience\",1);SetCVar(\"Sound_EnableDialog\",1);SetCVar(\"Sound_MasterVolume\",0.5)",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_parses_fish_reply_and_ignores_unrelated() {
        let mut tel = FishingTelemetry::default();
        assert!(!tel.observe_reply(&json!({ "ok": true, "pong": 1 })));

        let fish_ack = json!({
            "armed": true,
            "state": "waiting_bite",
            "casts": 12,
            "catches": 10,
            "misses": 2,
            "peak": 2450,
            "threshold": 1800,
            "goal": 50,
            "event": "catch"
        });
        assert!(tel.observe_reply(&fish_ack));
        assert!(tel.armed);
        assert_eq!(tel.casts, 12);
        assert_eq!(tel.catches, 10);
        assert_eq!(tel.peak, 2450);
        assert_eq!(tel.last_event, "catch");
    }

    #[test]
    fn fish_config_validates_threshold_and_key() {
        let bad = FishingConfig {
            threshold: 0,
            ..Default::default()
        };
        assert!(cmd_fish_config(&bad).is_err());

        let ok = FishingConfig::default();
        let val = cmd_fish_config(&ok).expect("預設設定應合法");
        assert_eq!(val["action"], "fish_config");
        assert_eq!(val["threshold"], 1800);
    }
}
