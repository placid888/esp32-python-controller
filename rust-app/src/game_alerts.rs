//! 遊戲警示轉發：讀插件畫在身分色塊下方第 4 排（y + 30）的警示色塊，有新的一筆就送給手機。
//!
//! 背景執行緒輪詢（主控台視窗最小化時 UI 不更新，不能靠畫面迴圈）。
//! 格式見插件 `ESP32AssistBlocks_Alerts.lua`：[0x41][版本][長度][序號][種類][文字 UTF-8][CRC-8]

use crate::phone_panel::PhoneSendHandle;
use crate::safety_guards::{decode_frame_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const ALERT_MAGIC: u8 = 0x41;
pub const ALERT_Y_OFFSET: i32 = 30;
const POLL: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, PartialEq)]
pub struct GameAlert {
    pub seq: u8,
    pub kind: u8,
    pub text: String,
}

/// 種類代碼 → 中文名稱（與插件 KIND、手機 GameAlertKind 同步）
pub fn kind_label(kind: u8) -> &'static str {
    match kind {
        1 => "準備確認",
        2 => "團隊警告",
        3 => "首領動作",
        4 => "首領點名你",
        5 => "首領模組警報",
        6 => "佇列找到隊伍",
        7 => "戰場可進入",
        8 => "收到密語",
        9 => "組隊邀請",
        10 => "決鬥請求",
        11 => "召喚確認",
        12 => "復活請求",
        13 => "你死了",
        14 => "失去控制",
        15 => "交易請求",
        16 => "職責確認",
        17 => "遊戲警告音",
        18 => "背包滿了",
        19 => "首領戰開始",
        20 => "首領擊殺",
        21 => "首領戰滅團",
        22 => "血量過低",
        _ => "遊戲警示",
    }
}

pub fn decode_alert_cells(cells: &[Option<(u8, u8, u8)>]) -> Option<GameAlert> {
    let p = decode_frame_cells(cells, ALERT_MAGIC)?;
    if p.len() < 2 {
        return None;
    }
    Some(GameAlert { seq: p[0], kind: p[1], text: String::from_utf8_lossy(&p[2..]).into_owned() })
}

fn read_strip(x: i32, y: i32, tolerance: u16) -> Option<GameAlert> {
    let width = IDENTITY_CELLS as i32 * IDENTITY_CELL_W;
    let row = crate::vision::capture_row_rgb(x, y + ALERT_Y_OFFSET, width).ok()?;
    let cells: Vec<Option<(u8, u8, u8)>> = (0..IDENTITY_CELLS)
        .map(|i| {
            row.get(i * IDENTITY_CELL_W as usize + IDENTITY_CELL_W as usize / 2)
                .and_then(|px| quantize_rgb(*px, tolerance))
        })
        .collect();
    decode_alert_cells(&cells)
}

/// 送給手機的指令
pub fn cmd_game_alert(a: &GameAlert, id: u32) -> Value {
    json!({ "cmd": "galert", "id": id, "kind": a.kind, "label": kind_label(a.kind), "t": a.text })
}

/// 讀取位置：身分色塊的 (x, y, 容差)；None 表示停用
pub type AlertPos = Arc<Mutex<Option<(i32, i32, u16)>>>;

/// 背景輪詢警示色塊，新的一筆轉給手機，並回報給主控台紀錄
pub struct AlertWatcher {
    pub pos: AlertPos,
    log_rx: Receiver<GameAlert>,
}

impl AlertWatcher {
    /// `on_alert`：每筆新警示的種類（離開模式在這個背景執行緒裡直接判斷，視窗最小化也有效）
    pub fn start(phones: PhoneSendHandle, on_alert: OnAlert) -> Self {
        let pos: AlertPos = Arc::new(Mutex::new(None));
        let (log_tx, log_rx) = mpsc::sync_channel::<GameAlert>(32);
        let p = Arc::clone(&pos);
        let _ = thread::Builder::new()
            .name("game-alerts".to_owned())
            .spawn(move || watch(p, phones, log_tx, on_alert));
        Self { pos, log_rx }
    }

    pub fn drain(&self) -> Vec<GameAlert> {
        self.log_rx.try_iter().collect()
    }
}

pub type OnAlert = std::sync::Arc<dyn Fn(u8) + Send + Sync>;

fn watch(pos: AlertPos, phones: PhoneSendHandle, log: SyncSender<GameAlert>, on_alert: OnAlert) {
    let mut last_seq: Option<u8> = None;
    // 每次啟動從不同的 id 起算，手機才不會把新警示當成重複
    let mut id: u32 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    loop {
        thread::sleep(POLL);
        let Some((x, y, tol)) = pos.lock().ok().and_then(|g| *g) else {
            last_seq = None;
            continue;
        };
        let Some(a) = read_strip(x, y, tol) else { continue };
        match last_seq {
            // 剛開始讀到的是之前留在畫面上的舊警示，不轉發
            None => {
                last_seq = Some(a.seq);
                continue;
            }
            Some(s) if s == a.seq => continue,
            _ => last_seq = Some(a.seq),
        }
        id = id.wrapping_add(1);
        on_alert(a.kind);
        let raw = cmd_game_alert(&a, id).to_string();
        // UDP 可能掉包：同一筆送兩次，手機依 id 去重
        phones.send(raw.clone());
        let p2 = phones.clone();
        let _ = thread::Builder::new().name("game-alert-resend".to_owned()).spawn(move || {
            thread::sleep(Duration::from_millis(150));
            p2.send(raw);
        });
        let _ = log.try_send(a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_guards::frame_to_cells as frame;

    #[test]
    fn alert_strip_roundtrip() {
        let mut payload = vec![7u8, 2];
        payload.extend("小心火焰".as_bytes());
        let cells = frame(ALERT_MAGIC, &payload);
        let a = decode_alert_cells(&cells).unwrap();
        assert_eq!(a, GameAlert { seq: 7, kind: 2, text: "小心火焰".to_owned() });
        assert_eq!(kind_label(a.kind), "團隊警告");
        // 其他色塊的 magic 不會被誤認
        assert!(decode_alert_cells(&frame(0x4C, &payload)).is_none());
        let v = cmd_game_alert(&a, 9);
        assert_eq!(v["cmd"], "galert");
        assert_eq!(v["kind"], 2);
        assert_eq!(v["t"], "小心火焰");
    }
}
