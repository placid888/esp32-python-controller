//! 手機虛擬搖桿（全螢幕畫面上的十字鍵、類比搖桿與自訂按鍵）。
//!
//! 手機約每 33 毫秒送一次 `pad:序號|按住的鍵|右鍵|dx|dy`：
//! - 按住的鍵：單一字元串起來（a~z、0~9，`_` 代表空白鍵），例如 `wq1`
//! - 右鍵：`1` 表示按住滑鼠右鍵（魔獸裡拖曳會連人物一起轉向）
//! - dx、dy：這段時間滑鼠要相對移動多少
//!
//! 主控台比對上一個狀態，只送有變化的按下／放開。安全：超過 [`WATCHDOG`] 沒收到（斷線、App 被切到背景）
//! 或戰鬥循環在跑、主控台關閉遙控時，立刻送 `release_all` 放開全部按鍵與滑鼠鍵。

use crate::phone_panel::PhoneSendHandle;
use crate::transport::CommandSink;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// 多久沒收到手機狀態就全部放開
pub const WATCHDOG: Duration = Duration::from_millis(500);
/// 單次滑鼠移動上限（防止手機送來異常大的值）
const MAX_MOVE: i32 = 600;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PadState {
    pub keys: BTreeSet<char>,
    pub rmb: bool,
    pub dx: i32,
    pub dy: i32,
    /// 手把模式（ESP32 模擬 Xbox 手把）：左右搖桿 lx, ly, rx, ry，各 -100~100，往上為正
    pub xpad: Option<[i32; 4]>,
}

impl PadState {
    /// 解析 `序號|鍵|右鍵|dx|dy[|lx,ly,rx,ry]`；不合法的字元直接丟掉
    pub fn parse(arg: &str) -> Option<Self> {
        let parts: Vec<&str> = arg.split('|').collect();
        if parts.len() < 5 {
            return None;
        }
        let keys = parts[1]
            .chars()
            .filter_map(|c| match c {
                '_' => Some(' '),
                c if c.is_ascii_lowercase() || c.is_ascii_digit() => Some(c),
                _ => None,
            })
            .take(8)
            .collect();
        let num = |s: &str| s.trim().parse::<i32>().ok().map(|v| v.clamp(-MAX_MOVE, MAX_MOVE));
        let xpad = parts.get(5).and_then(|s| {
            let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse::<i32>().ok()).collect();
            (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]].map(|x| x.clamp(-100, 100)))
        });
        Some(Self { keys, rmb: parts[2].trim() == "1", dx: num(parts[3])?, dy: num(parts[4])?, xpad })
    }

    fn idle(&self) -> bool {
        self.keys.is_empty() && !self.rmb && self.xpad.is_none_or(|v| v == [0; 4])
    }
}

/// 手把指令：-100~100 換成 XInput 的 -32767~32767
pub fn xpad_cmd(v: Option<[i32; 4]>) -> serde_json::Value {
    let [lx, ly, rx, ry] = v.unwrap_or([0; 4]).map(|x| x.clamp(-100, 100) * 32767 / 100);
    json!({"action": "xpad", "lx": lx, "ly": ly, "rx": rx, "ry": ry, "b": 0})
}

/// 從舊狀態到新狀態要送的指令（按下、放開、滑鼠移動）
pub fn diff(held: &PadState, next: &PadState) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for k in held.keys.difference(&next.keys) {
        out.push(json!({"action": "release", "key": k.to_string()}));
    }
    for k in next.keys.difference(&held.keys) {
        out.push(json!({"action": "press", "key": k.to_string()}));
    }
    if next.rmb && !held.rmb {
        out.push(json!({"action": "press", "btn": "right"}));
    }
    // 先移動再放開右鍵，最後一段轉向不會被吃掉
    let (mut dx, mut dy) = (next.dx, next.dy);
    while dx != 0 || dy != 0 {
        let sx = dx.clamp(-127, 127);
        let sy = dy.clamp(-127, 127);
        out.push(json!({"action": "move", "x": sx, "y": sy}));
        dx -= sx;
        dy -= sy;
    }
    if !next.rmb && held.rmb {
        out.push(json!({"action": "release", "btn": "right"}));
    }
    out
}

#[derive(Clone)]
pub struct Gamepad {
    tx: SyncSender<(u32, PadState, bool)>,
}

impl Gamepad {
    pub fn start(sink: CommandSink, combat_live: Arc<AtomicBool>, reply: PhoneSendHandle) -> Self {
        let (tx, rx) = mpsc::sync_channel::<(u32, PadState, bool)>(16);
        let _ = thread::Builder::new()
            .name("phone-gamepad".to_owned())
            .spawn(move || run(rx, sink, combat_live, reply));
        Self { tx }
    }

    /// 手機執行緒收到 `pad` 時呼叫；佇列滿就丟掉這筆（下一筆 33 ms 後就到）
    pub fn submit(&self, arg: &str, allowed: bool) {
        let seq = arg.split('|').next().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
        if let Some(s) = PadState::parse(arg) {
            match self.tx.try_send((seq, s, allowed)) {
                Ok(()) | Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
}

/// 序號比上一筆舊（UDP 先後顛倒）就不用；差很多代表手機重新開始計數
pub fn is_stale(seq: u32, last: u32) -> bool {
    seq <= last && last - seq < 1000
}

fn run(rx: Receiver<(u32, PadState, bool)>, sink: CommandSink, combat_live: Arc<AtomicBool>, reply: PhoneSendHandle) {
    let mut held = PadState::default();
    let mut last_rx = Instant::now();
    let mut last_warn: Option<Instant> = None;
    let mut last_seq = 0u32;
    let release_all = |sink: &CommandSink| {
        let _ = sink.send(&json!({"action": "release_all"}), "手機搖桿放開全部");
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((seq, next, allowed)) => {
                last_rx = Instant::now();
                if is_stale(seq, last_seq) {
                    continue;
                }
                last_seq = seq;
                let refuse = if !allowed {
                    Some("主控台未開放手機遙控（設定 → 多機顯示）")
                } else if combat_live.load(Ordering::Relaxed) {
                    Some("戰鬥循環執行中，搖桿暫停")
                } else if sink.is_dry_run() {
                    Some("主控台是模擬模式，請先切到實機")
                } else {
                    None
                };
                if let Some(msg) = refuse {
                    if !held.idle() {
                        release_all(&sink);
                        held = PadState::default();
                    }
                    if !next.idle() && last_warn.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
                        last_warn = Some(Instant::now());
                        reply.send(json!({"cmd": "rcmsg", "t": msg}).to_string());
                    }
                    continue;
                }
                let mut ok = true;
                for cmd in diff(&held, &next) {
                    if sink.send(&cmd, "手機搖桿").is_err() {
                        ok = false;
                        break;
                    }
                }
                // 手把：每筆都送（ESP32 400 ms 沒更新會自動回中）；從有到沒有時送一次回中
                if ok && (next.xpad.is_some() || held.xpad.is_some_and(|v| v != [0; 4])) {
                    ok = sink.send(&xpad_cmd(next.xpad), "手機手把").is_ok();
                }
                held = PadState { dx: 0, dy: 0, ..next };
                if !ok {
                    // 送失敗時狀態不確定：全部放開，下一筆重新按
                    release_all(&sink);
                    held = PadState::default();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !held.idle() && last_rx.elapsed() > WATCHDOG {
            release_all(&sink);
            held = PadState::default();
        }
    }
    if !held.idle() {
        release_all(&sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_filters_keys_and_clamps_moves() {
        let s = PadState::parse("7|wQ1_;|1|9999|-3").unwrap();
        assert_eq!(s.keys, ['w', '1', ' '].into_iter().collect());
        assert!(s.rmb);
        assert_eq!((s.dx, s.dy), (MAX_MOVE, -3));
        assert_eq!(s.xpad, None);
        let p = PadState::parse("8||0|0|0|100,-50,0,250").unwrap();
        assert_eq!(p.xpad, Some([100, -50, 0, 100]));
        assert!(!p.idle());
        assert!(PadState::parse("8||0|0|0|0,0,0,0").unwrap().idle());
        assert_eq!(xpad_cmd(Some([100, -50, 0, 0]))["lx"], 32767);
        assert_eq!(xpad_cmd(Some([100, -50, 0, 0]))["ly"], -16383);
        assert_eq!(xpad_cmd(None)["rx"], 0);
        assert!(PadState::parse("1|w|0").is_none());
        assert!(PadState::parse("1|w|0|x|0").is_none());
    }

    #[test]
    fn stale_sequence_is_skipped() {
        assert!(is_stale(5, 6));
        assert!(is_stale(6, 6));
        assert!(!is_stale(7, 6));
        // 手機重開 App 從 1 開始
        assert!(!is_stale(1, 50_000));
    }

    #[test]
    fn diff_presses_releases_and_splits_moves() {
        let held = PadState::parse("1|wq|1|0|0").unwrap();
        let next = PadState::parse("2|we|0|200|0").unwrap();
        let cmds: Vec<String> = diff(&held, &next).iter().map(|v| v.to_string()).collect();
        assert_eq!(
            cmds,
            vec![
                r#"{"action":"release","key":"q"}"#,
                r#"{"action":"press","key":"e"}"#,
                r#"{"action":"move","x":127,"y":0}"#,
                r#"{"action":"move","x":73,"y":0}"#,
                r#"{"action":"release","btn":"right"}"#,
            ]
        );
        // 狀態沒變就什麼都不送
        assert!(diff(&next, &PadState { dx: 0, dy: 0, ..next.clone() }).is_empty());
    }
}
