//! 手機 ↔ 主控台連線速度測試（`nettest`）。量的是手機到這台電腦的整段路（含 Tailscale），
//! 比一般測速 App 更貼近實際串流畫面的情況。
//!
//! - `nettest:p,編號,手機時間`：回一個小封包並帶回手機時間，手機算來回延遲
//! - `nettest:b,編號`：依序用 [`STEPS_MBPS`] 各送 [`STEP_MS`] 毫秒的資料，最後送 3 次「結束」附上每段實際送出數
//!
//! 封包（UDP [`NET_TEST_PORT`]，小端序）：`'N' 'T' 版本 種類 編號(u32) 段(u8) 序號(u32) 回傳時間(u64)` + 填充；
//! 種類 1 延遲回覆、2 資料、3 結束（填充改為各段送出數 u32 ×段數）。一次測試約 3 MB。

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub const NET_TEST_PORT: u16 = 8892;
pub const STEPS_MBPS: [u32; 5] = [1, 3, 6, 12, 25];
pub const STEP_MS: u64 = 500;
const PACKET: usize = 1200;
const HEAD: usize = 24;

static BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetTestReq {
    Ping { id: u32, t: u64 },
    Burst { id: u32 },
}

impl NetTestReq {
    pub fn parse(arg: &str) -> Option<Self> {
        let p: Vec<&str> = arg.split(',').map(str::trim).collect();
        match p.as_slice() {
            ["p", id, t, ..] => Some(Self::Ping { id: id.parse().ok()?, t: t.parse().ok()? }),
            ["b", id, ..] => Some(Self::Burst { id: id.parse().ok()? }),
            _ => None,
        }
    }
}

pub fn header(kind: u8, id: u32, step: u8, seq: u32, echo: u64) -> [u8; HEAD] {
    let mut h = [0u8; HEAD];
    h[0] = b'N';
    h[1] = b'T';
    h[2] = 1;
    h[3] = kind;
    h[4..8].copy_from_slice(&id.to_le_bytes());
    h[8] = step;
    h[9..13].copy_from_slice(&seq.to_le_bytes());
    h[13..21].copy_from_slice(&echo.to_le_bytes());
    h
}

/// 每段要送幾個封包
pub fn packets_for(mbps: u32) -> u32 {
    (mbps as u64 * 1_000_000 / 8 * STEP_MS / 1000 / PACKET as u64) as u32
}

/// 手機執行緒收到 `nettest` 時呼叫
pub fn handle(phone: IpAddr, arg: &str) {
    let Some(req) = NetTestReq::parse(arg) else { return };
    let to = SocketAddr::new(phone, NET_TEST_PORT);
    match req {
        NetTestReq::Ping { id, t } => {
            if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
                let _ = s.send_to(&header(1, id, 0, 0, t), to);
            }
        }
        NetTestReq::Burst { id } => {
            if BUSY.swap(true, Ordering::AcqRel) {
                return;
            }
            let _ = thread::Builder::new().name("net-test".to_owned()).spawn(move || {
                burst(to, id);
                BUSY.store(false, Ordering::Release);
            });
        }
    }
}

fn burst(to: SocketAddr, id: u32) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return };
    let mut sent = [0u32; STEPS_MBPS.len()];
    let mut buf = vec![0u8; PACKET];
    let mut seq = 0u32;
    for (i, &mbps) in STEPS_MBPS.iter().enumerate() {
        let total = packets_for(mbps);
        let start = Instant::now();
        let span = Duration::from_millis(STEP_MS);
        while sent[i] < total {
            // 依時間均勻送出：到目前為止應送多少就補到多少
            let due = ((start.elapsed().as_secs_f64() / span.as_secs_f64()) * total as f64).ceil() as u32;
            while sent[i] < due.min(total) {
                seq += 1;
                buf[..HEAD].copy_from_slice(&header(2, id, i as u8, seq, 0));
                if sock.send_to(&buf, to).is_err() {
                    break;
                }
                sent[i] += 1;
            }
            if start.elapsed() > span + Duration::from_millis(200) {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        // 讓這一段的尾巴到達，再開始下一段
        thread::sleep(Duration::from_millis(60));
    }
    let mut done = header(3, id, 0, seq, 0).to_vec();
    for n in sent {
        done.extend_from_slice(&n.to_le_bytes());
    }
    for _ in 0..3 {
        let _ = sock.send_to(&done, to);
        thread::sleep(Duration::from_millis(40));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requests_and_builds_header() {
        assert_eq!(NetTestReq::parse("p,7,123456"), Some(NetTestReq::Ping { id: 7, t: 123456 }));
        assert_eq!(NetTestReq::parse("b,9"), Some(NetTestReq::Burst { id: 9 }));
        assert_eq!(NetTestReq::parse("x,1"), None);
        let h = header(2, 0x01020304, 3, 5, 99);
        assert_eq!(&h[..4], &[b'N', b'T', 1, 2]);
        assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 0x01020304);
        assert_eq!(h[8], 3);
        assert_eq!(u32::from_le_bytes(h[9..13].try_into().unwrap()), 5);
        assert_eq!(u64::from_le_bytes(h[13..21].try_into().unwrap()), 99);
        // 25 Mbps × 0.5 秒 ÷ 1200 位元組 ≈ 1302 包
        assert_eq!(packets_for(25), 1302);
        // 總流量約 3 MB
        let bytes: u64 = STEPS_MBPS.iter().map(|&m| packets_for(m) as u64 * PACKET as u64).sum();
        assert!(bytes < 3_200_000, "{bytes}");
    }
}
