//! 遊戲安全重新載入排程器（Phase 15，1:1 移植自 Python `game_reload.py`）。
//!
//! 職責單一：
//! - 等待「ESP32 實機已連線 ＋ 魔獸在前景視窗 ＋ 目前非戰鬥中」三項條件全成立（最長等待 120 秒）。
//! - 條件滿足瞬間產出 `ctrl+shift+f11` 按鍵指令，請 `/eab` 插件跳出「立即重新載入」確認視窗。

use std::time::{Duration, Instant};

pub const RELOAD_PROMPT_KEY: &str = "ctrl+shift+f11";
const RETRY_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadTickResult {
    Idle,
    Waiting(String),
    DispatchKey { reason: String, key: &'static str },
    TimedOut(String),
    AbortedDisconnected(String),
}

pub struct ReloadPrompter {
    pending_reason: Option<String>,
    deadline: Option<Instant>,
    waiting_logged: bool,
}

impl ReloadPrompter {
    pub fn new() -> Self {
        Self {
            pending_reason: None,
            deadline: None,
            waiting_logged: false,
        }
    }

    pub fn is_pending(&self) -> bool {
        self.pending_reason.is_some()
    }

    pub fn cancel(&mut self) {
        self.pending_reason = None;
        self.deadline = None;
        self.waiting_logged = false;
    }

    /// 提出遊戲重新載入要求；若 ESP32 尚未實機連線立即回傳提示而不排程
    pub fn request(&mut self, reason: &str, esp32_ready: bool, now: Instant) -> Result<(), String> {
        if !esp32_ready {
            self.cancel();
            return Err(format!(
                "{}：目前未實機連線 ESP32（或處於 Dry Run），請在遊戲內手動輸入 /reload。",
                reason
            ));
        }
        self.pending_reason = Some(reason.to_owned());
        self.deadline = Some(now + RETRY_TIMEOUT);
        self.waiting_logged = false;
        Ok(())
    }

    /// 每幀／每秒推進狀態機，僅在安全（實機連線＋魔獸前景＋脫戰）時回傳送鍵指令
    pub fn tick(
        &mut self,
        esp32_ready: bool,
        wow_foreground: bool,
        in_combat: bool,
        now: Instant,
    ) -> ReloadTickResult {
        let Some(reason) = self.pending_reason.clone() else {
            return ReloadTickResult::Idle;
        };
        if !esp32_ready {
            self.cancel();
            return ReloadTickResult::AbortedDisconnected(format!(
                "{}：ESP32 連線中斷，請改在遊戲輸入 /reload。",
                reason
            ));
        }
        if self.deadline.map(|d| now > d).unwrap_or(false) {
            self.cancel();
            return ReloadTickResult::TimedOut(format!(
                "{}：等待超過 120 秒未切回魔獸，請改在遊戲輸入 /reload。",
                reason
            ));
        }
        if !wow_foreground || in_combat {
            if !self.waiting_logged {
                self.waiting_logged = true;
                return ReloadTickResult::Waiting(format!(
                    "{}：等待切回魔獸視窗（且非戰鬥中）將自動跳出重新載入確認…",
                    reason
                ));
            }
            return ReloadTickResult::Idle;
        }
        self.cancel();
        ReloadTickResult::DispatchKey {
            reason,
            key: RELOAD_PROMPT_KEY,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_prompter_waits_for_foreground_ooc_and_dispatches_once() {
        let mut rp = ReloadPrompter::new();
        let t0 = Instant::now();

        // 未實機連線拒絕排程
        assert!(rp.request("測試", false, t0).is_err());
        // 實機連線排程成功
        rp.request("同步設定", true, t0).expect("應成功排程");
        assert!(rp.is_pending());

        // 不在前景或戰鬥中：進入等待且不送鍵
        assert!(matches!(
            rp.tick(true, false, false, t0 + Duration::from_secs(1)),
            ReloadTickResult::Waiting(_)
        ));
        assert_eq!(
            rp.tick(true, true, true, t0 + Duration::from_secs(2)),
            ReloadTickResult::Idle
        );

        // 切回魔獸且脫戰：立刻送出 ctrl+shift+f11 並清空排程
        assert_eq!(
            rp.tick(true, true, false, t0 + Duration::from_secs(3)),
            ReloadTickResult::DispatchKey {
                reason: "同步設定".to_owned(),
                key: "ctrl+shift+f11",
            }
        );
        assert!(!rp.is_pending());
    }
}
