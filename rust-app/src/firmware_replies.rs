//! ESP32 韌體回覆的錯誤說明與「連續致命錯誤自動停止」判斷。
//! 1:1 移植自 `python/firmware_replies.py`，確保保護門檻與中文錯誤說明一致。

use serde_json::Value;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// 判斷該 action 是否為操作鍵盤滑鼠的 HID 指令
fn is_hid_action(action: &str) -> bool {
    matches!(
        action,
        "tap" | "press" | "release" | "click" | "move" | "scroll"
    )
}

/// 判斷是否為高頻連招偶發碰撞的暫時性錯誤（僅提示，不計入自動停止）
fn is_transient_error(code: &str) -> bool {
    matches!(code, "busy" | "hid_busy")
}

/// 將韌體錯誤代碼對應為中文說明
pub fn error_text(code: &str) -> &str {
    match code {
        "unknown_action" => "韌體不認得這個指令（韌體版本可能太舊）",
        "boot_button_required" => "這版 ESP32 韌體只能按板子上的 BOOT 鍵開始釣魚（更新韌體後才能從手機開始）",
        "busy" | "hid_busy" => "按鍵通道忙碌中（另一個按鍵動作進行中）",
        "usb_not_ready" => "USB 尚未就緒（請確認 ESP32 已接上電腦）",
        "release_pending" => "上一個按鍵還沒放開，已暫停新的按鍵",
        "not_game_mode" => "S31 在副屏模式，按鍵不會送出；請在 S31 上點「遊戲模式」",
        "xpad_not_ready" => "手把還沒就緒（請確認板子的 USB 已接上電腦）",
        "invalid_key" => "按鍵格式不支援",
        "missing_key" => "指令缺少按鍵",
        "hid_failed" => "按鍵送出失敗",
        "JSON parse failed" => "封包格式錯誤",
        "" => "未知錯誤",
        other => other,
    }
}

/// 將一筆錯誤回覆 JSON 轉成易讀中文
pub fn describe(reply: &Value) -> String {
    let code = reply.get("msg").and_then(Value::as_str).unwrap_or("");
    let text = error_text(code);
    match reply.get("action").and_then(Value::as_str) {
        Some(action) if !action.is_empty() => format!("{}：{}", action, text),
        _ => text.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserveResult {
    pub is_error: bool,
    pub counts: bool,
    pub text: String,
    pub stop: bool,
}

/// 統計最近 `window` 內連續致命按鍵失敗次數，達 `max_errors` 時要求自動停止；收到 `ok` 立即歸零。
pub struct ReplyWatch {
    window: Duration,
    max_errors: usize,
    errors: VecDeque<Instant>,
    pub stop_requested: bool,
    pub total_errors: usize,
}

impl ReplyWatch {
    pub fn new(window_secs: f64, max_errors: usize) -> Self {
        Self {
            window: Duration::from_secs_f64(window_secs.max(0.1)),
            max_errors: max_errors.max(1),
            errors: VecDeque::new(),
            stop_requested: false,
            total_errors: 0,
        }
    }

    pub fn reset(&mut self) {
        self.errors.clear();
        self.stop_requested = false;
        self.total_errors = 0;
    }

    pub fn observe(&mut self, reply: &Value, now: Instant) -> ObserveResult {
        let mut res = ObserveResult {
            is_error: false,
            counts: false,
            text: String::new(),
            stop: false,
        };
        let Some(status) = reply.get("status").and_then(Value::as_str) else {
            return res;
        };
        if status == "ok" {
            self.errors.clear();
            return res;
        }
        if status != "error" {
            return res;
        }

        res.is_error = true;
        res.text = describe(reply);
        let action = reply.get("action").and_then(Value::as_str).unwrap_or("");
        let code = reply.get("msg").and_then(Value::as_str).unwrap_or("");
        if is_transient_error(code) {
            return res;
        }

        let counts = is_hid_action(action) || action.is_empty();
        res.counts = counts;
        if !counts {
            return res;
        }

        self.total_errors += 1;
        self.errors.push_back(now);
        while let Some(&front) = self.errors.front() {
            if now.saturating_duration_since(front) > self.window {
                self.errors.pop_front();
            } else {
                break;
            }
        }
        if self.errors.len() >= self.max_errors && !self.stop_requested {
            self.stop_requested = true;
            res.stop = true;
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn transient_busy_does_not_trigger_stop() {
        let mut watch = ReplyWatch::new(15.0, 3);
        let t0 = Instant::now();
        for i in 0..5 {
            let r = watch.observe(
                &json!({"status": "error", "action": "tap", "msg": "busy"}),
                t0 + Duration::from_millis(i * 100),
            );
            assert!(r.is_error);
            assert!(!r.counts);
            assert!(!r.stop);
        }
    }

    #[test]
    fn consecutive_fatal_errors_trigger_stop_once_and_ok_resets() {
        let mut watch = ReplyWatch::new(15.0, 2);
        let t0 = Instant::now();
        let err = json!({"status": "error", "action": "tap", "msg": "usb_not_ready"});
        assert!(!watch.observe(&err, t0).stop);
        // 收到 ok 後應重置計數
        watch.observe(&json!({"status": "ok"}), t0 + Duration::from_secs(1));
        assert!(!watch.observe(&err, t0 + Duration::from_secs(2)).stop);
        let hit = watch.observe(&err, t0 + Duration::from_secs(3));
        assert!(hit.stop);
        assert!(hit.text.contains("USB 尚未就緒"));
    }
}
