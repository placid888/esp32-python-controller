//! 手機離開模式與定時停止：由主控台執行，手機休眠或斷線也照樣生效
//!
//! - 離開模式：收到指定的遊戲警示（例如你死了、收到密語）就停釣魚、停戰鬥並通知手機。
//! - 定時停止：從手機設定 N 分鐘，時間到停止全部操作。

use crate::*;
use crate::fishing::cmd_fish_stop;
use crate::phone_panel::PhoneSendHandle;
use crate::transport::CommandSink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 離開模式預設觸發的警示：收到密語、你死了、失去控制
pub const DEFAULT_AWAY_KINDS: [u8; 3] = [8, 13, 14];
/// 定時停止最長一天
pub const MAX_TIMER_MIN: u32 = 24 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwayState {
    pub enabled: bool,
    pub kinds: Vec<u8>,
    pub deadline: Option<Instant>,
    pub timer_min: u32,
    /// 最近一次自動停止的原因與流水號（隨 ctl 重送，手機看流水號變了才提醒）
    pub last_reason: String,
    pub hit_id: u32,
}

impl Default for AwayState {
    fn default() -> Self {
        Self {
            enabled: false,
            kinds: DEFAULT_AWAY_KINDS.to_vec(),
            deadline: None,
            timer_min: 0,
            last_reason: String::new(),
            hit_id: 0,
        }
    }
}

impl AwayState {
    /// 套用手機送來的離開模式設定：`{"on":true,"k":[8,13,14]}`；k 省略時保留原本的
    pub fn apply(&mut self, arg: &str) -> Result<String, String> {
        let v: Value = serde_json::from_str(arg).map_err(|_| "離開模式設定格式錯誤".to_owned())?;
        let on = v.get("on").and_then(Value::as_bool).ok_or("離開模式缺少開關")?;
        if let Some(arr) = v.get("k").and_then(Value::as_array) {
            let mut kinds: Vec<u8> = arr
                .iter()
                .filter_map(Value::as_u64)
                .filter(|k| (1..=64).contains(k))
                .map(|k| k as u8)
                .collect();
            kinds.sort_unstable();
            kinds.dedup();
            if on && kinds.is_empty() {
                return Err("離開模式至少要選一種觸發警示".to_owned());
            }
            self.kinds = kinds;
        }
        self.enabled = on;
        Ok(if on {
            let names: Vec<&str> = self.kinds.iter().map(|k| crate::game_alerts::kind_label(*k)).collect();
            format!("已開啟離開模式：遇到「{}」會自動停止", names.join("、"))
        } else {
            "已關閉離開模式".to_owned()
        })
    }

    /// 設定定時停止；0 表示取消
    pub fn set_timer(&mut self, now: Instant, minutes: u32) -> Result<String, String> {
        if minutes > MAX_TIMER_MIN {
            return Err(format!("定時停止最多 {} 分鐘", MAX_TIMER_MIN));
        }
        self.timer_min = minutes;
        if minutes == 0 {
            self.deadline = None;
            return Ok("已取消定時停止".to_owned());
        }
        self.deadline = Some(now + Duration::from_secs(u64::from(minutes) * 60));
        Ok(format!("已設定 {} 分鐘後停止全部操作", minutes))
    }

    /// 剩餘秒數；沒有計時回 -1
    pub fn remaining_s(&self, now: Instant) -> i32 {
        match self.deadline {
            Some(d) => d.saturating_duration_since(now).as_secs().min(i32::MAX as u64) as i32,
            None => -1,
        }
    }

    /// 時間到了就清掉計時並回傳 true（只觸發一次）
    pub fn poll_timer(&mut self, now: Instant) -> bool {
        match self.deadline {
            Some(d) if now >= d => {
                self.deadline = None;
                self.timer_min = 0;
                true
            }
            _ => false,
        }
    }

    pub fn triggers_on(&self, kind: u8) -> bool {
        self.enabled && self.kinds.contains(&kind)
    }
}

/// 背景守衛：定時停止與離開模式在背景執行緒觸發，主控台視窗最小化（介面不更新）時也有效
pub struct AwayCore {
    state: Mutex<AwayState>,
    /// 背景已停止、等介面補做完整停止（stop_all、紀錄）
    pending: AtomicBool,
    sink: CommandSink,
    halt: Arc<AtomicBool>,
    ctx: egui::Context,
    phones: Mutex<Option<PhoneSendHandle>>,
}

#[derive(Clone)]
pub struct AwayGuard(Arc<AwayCore>);

/// 手機專屬：通知已自動停止；id 與 ctl 的 `aw[4]` 相同，手機依 id 去重
pub fn cmd_away_hit(id: u32, reason: &str) -> Value {
    json!({ "cmd": "awayhit", "id": id, "t": reason })
}

impl AwayGuard {
    pub fn start(sink: CommandSink, halt: Arc<AtomicBool>, ctx: egui::Context) -> Self {
        let core = Arc::new(AwayCore {
            state: Mutex::new(AwayState::default()),
            pending: AtomicBool::new(false),
            sink,
            halt,
            ctx,
            phones: Mutex::new(None),
        });
        let weak = Arc::downgrade(&core);
        let _ = std::thread::Builder::new().name("away-guard".to_owned()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(core) = weak.upgrade() else { break };
            let due = core.state.lock().map(|mut s| s.poll_timer(Instant::now())).unwrap_or(false);
            if due {
                AwayGuard(core).fire("定時停止時間到".to_owned());
            }
        });
        Self(core)
    }

    pub fn set_phones(&self, h: PhoneSendHandle) {
        if let Ok(mut p) = self.0.phones.lock() {
            *p = Some(h);
        }
    }

    /// 讀寫目前設定
    pub fn with<R>(&self, f: impl FnOnce(&mut AwayState) -> R) -> R {
        let mut g = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }

    /// 給遊戲警示執行緒呼叫：符合離開模式就立刻停止
    pub fn on_alert(&self, kind: u8) {
        if self.with(|s| s.triggers_on(kind)) {
            self.fire(format!("離開模式：{}", crate::game_alerts::kind_label(kind)));
        }
    }

    /// 背景直接停：停送鍵、停釣、放開全部按鍵、通知手機，再請介面補做完整停止
    fn fire(&self, reason: String) {
        let id = self.with(|s| {
            s.hit_id = s.hit_id.wrapping_add(1).max(1);
            s.last_reason = reason.clone();
            s.hit_id
        });
        let c = &self.0;
        c.halt.store(true, Ordering::SeqCst);
        let _ = c.sink.send(&cmd_fish_stop(), "離開模式停釣");
        let _ = c.sink.send(&json!({"action": "release_all"}), "離開模式");
        if let Some(p) = c.phones.lock().ok().and_then(|g| g.clone()) {
            let raw = cmd_away_hit(id, &reason).to_string();
            p.send(raw.clone());
            p.send(raw);
        }
        c.pending.store(true, Ordering::SeqCst);
        c.ctx.request_repaint();
    }

    fn take_pending(&self) -> bool {
        self.0.pending.swap(false, Ordering::SeqCst)
    }
}

impl ControllerApp {
    /// 介面補做完整停止（背景已經停送鍵、停釣）
    pub(crate) fn poll_away(&mut self) {
        if !self.away.take_pending() {
            return;
        }
        let reason = self.away.with(|s| s.last_reason.clone());
        self.stop_all();
        self.push_log(format!("[離開模式] {}，已停止全部操作。", reason));
        self.say(crate::s31_panel::Say::Trouble, &format!("{reason}，已經自動停止"));
        self.toast_msg = Some((format!("📱 {}，已自動停止", reason), Palette::RED, Instant::now()));
        self.phone_slow_at = Instant::now();
    }

    /// 手機設定離開模式
    pub(crate) fn phone_away_set(&mut self, arg: &str) -> String {
        match self.away.with(|s| s.apply(arg)) {
            Ok(m) => m,
            Err(e) => e,
        }
    }

    /// 手機設定定時停止（分鐘）
    pub(crate) fn phone_timer_set(&mut self, arg: &str) -> String {
        match arg.trim().parse::<u32>() {
            Ok(m) => match self.away.with(|s| s.set_timer(Instant::now(), m)) {
                Ok(msg) => msg,
                Err(e) => e,
            },
            Err(_) => "定時分鐘數格式錯誤".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_parses_kinds_and_toggle() {
        let mut a = AwayState::default();
        assert!(!a.triggers_on(13));
        let msg = a.apply(r#"{"on":true,"k":[13,8,8,99,0]}"#).unwrap();
        assert!(msg.contains("你死了"));
        assert_eq!(a.kinds, vec![8, 13]);
        assert!(a.triggers_on(13));
        assert!(!a.triggers_on(14));
        // k 省略保留原本選擇
        a.apply(r#"{"on":false}"#).unwrap();
        assert_eq!(a.kinds, vec![8, 13]);
        assert!(!a.triggers_on(13));
    }

    #[test]
    fn apply_rejects_bad_input() {
        let mut a = AwayState::default();
        assert!(a.apply("nope").is_err());
        assert!(a.apply(r#"{"k":[8]}"#).is_err());
        assert!(a.apply(r#"{"on":true,"k":[]}"#).is_err());
        assert!(!a.enabled);
        // 關閉時清空清單可以接受
        assert!(a.apply(r#"{"on":false,"k":[]}"#).is_ok());
    }

    #[test]
    fn timer_counts_down_and_fires_once() {
        let mut a = AwayState::default();
        let t0 = Instant::now();
        assert_eq!(a.remaining_s(t0), -1);
        a.set_timer(t0, 2).unwrap();
        assert_eq!(a.remaining_s(t0), 120);
        assert_eq!(a.remaining_s(t0 + Duration::from_secs(30)), 90);
        assert!(!a.poll_timer(t0 + Duration::from_secs(119)));
        assert!(a.poll_timer(t0 + Duration::from_secs(120)));
        assert!(!a.poll_timer(t0 + Duration::from_secs(121)));
        assert_eq!(a.remaining_s(t0), -1);
        assert_eq!(a.timer_min, 0);
    }

    #[test]
    fn away_hit_payload() {
        let v = cmd_away_hit(3, "收到密語");
        assert_eq!(v["cmd"], "awayhit");
        assert_eq!(v["id"], 3);
        assert_eq!(v["t"], "收到密語");
    }

    #[test]
    fn timer_cancel_and_limit() {
        let mut a = AwayState::default();
        let t0 = Instant::now();
        a.set_timer(t0, 10).unwrap();
        a.set_timer(t0, 0).unwrap();
        assert_eq!(a.deadline, None);
        assert!(a.set_timer(t0, MAX_TIMER_MIN + 1).is_err());
        assert!(a.set_timer(t0, MAX_TIMER_MIN).is_ok());
    }
}
