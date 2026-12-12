//! 診斷與觀測（移植 Python `log_rotate.py`、`movement_probe.py`、`target_diagnostics.py`、`dry_monitor.py` 的紀錄部分）。
//!
//! - 節點診斷：`diagnostics/node_target_runtime.jsonl`，每個節點狀態改變或每 0.75 秒記一筆，送鍵記 DISPATCH_TRACE。
//! - Dry Run 證據：`diagnostics/dry_monitor_runtime.jsonl`，只在 Dry Run 模式寫；狀態改變或每 0.5 秒記 STATE，每次模擬送鍵記 WOULD_SEND。
//! - 檔案超過 5 MB 輪替成 `.1`；寫檔在背景執行緒，佇列滿了就丟棄（不影響戰鬥）。

use crate::decision::{CombatDispatch, DecisionSnapshot};
use crate::vision::NodeLiveState;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// 檔案超過上限就改名成 `<name>.1`（覆蓋更舊的 .1）；回傳是否輪替
pub fn rotate_log_if_needed(path: &Path, max_bytes: u64) -> bool {
    match std::fs::metadata(path) {
        Ok(m) if m.len() >= max_bytes => {
            let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            name.push(".1");
            std::fs::rename(path, path.with_file_name(name)).is_ok()
        }
        _ => false,
    }
}

/// 玩家是否正在移動（只給戰鬥紀錄統計用）：W A S D Q E 方向鍵任一按著，或滑鼠左右鍵同時按住
#[cfg(windows)]
pub fn is_moving() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    const VK_MOVE: [i32; 10] = [0x57, 0x41, 0x53, 0x44, 0x51, 0x45, 0x25, 0x26, 0x27, 0x28];
    let down = |vk: i32| unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    VK_MOVE.iter().any(|vk| down(*vk)) || (down(0x01) && down(0x02))
}

#[cfg(not(windows))]
pub fn is_moving() -> bool {
    false
}

pub fn now_iso() -> String {
    let (y, mo, d, h, mi, s) = crate::class_logic::local_now();
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_millis()).unwrap_or(0);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}")
}

/// 背景寫 JSONL（每行一筆）；路徑可變，寫入前檢查輪替
pub struct JsonlLog {
    tx: mpsc::SyncSender<(PathBuf, String)>,
    pub dropped: u64,
}

impl JsonlLog {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel::<(PathBuf, String)>(8192);
        let _ = std::thread::Builder::new().name("diag-writer".into()).spawn(move || {
            while let Ok((path, line)) = rx.recv() {
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                rotate_log_if_needed(&path, DEFAULT_MAX_LOG_BYTES);
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                    let _ = f.write_all(line.as_bytes());
                    let _ = f.write_all(b"\n");
                }
            }
        });
        Self { tx, dropped: 0 }
    }

    pub fn write(&mut self, path: &Path, record: &Value) {
        if self.tx.try_send((path.to_path_buf(), record.to_string())).is_err() {
            self.dropped += 1;
        }
    }
}

impl Default for JsonlLog {
    fn default() -> Self {
        Self::new()
    }
}

fn rgb(v: (u8, u8, u8)) -> Value {
    json!([v.0, v.1, v.2])
}

/// 一次戰鬥監控的診斷狀態
pub struct Diagnostics {
    log: JsonlLog,
    dir: Option<PathBuf>,
    dry: bool,
    context: Map<String, Value>,
    fingerprints: HashMap<String, String>,
    last_snapshot: Option<Instant>,
    dry_fingerprint: String,
    dry_last: Option<Instant>,
    last_gate: Value,
    pub would_send_count: u64,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            log: JsonlLog::new(),
            dir: None,
            dry: false,
            context: Map::new(),
            fingerprints: HashMap::new(),
            last_snapshot: None,
            dry_fingerprint: String::new(),
            dry_last: None,
            last_gate: Value::Null,
            would_send_count: 0,
        }
    }
}

impl Diagnostics {
    fn target_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("node_target_runtime.jsonl"))
    }

    fn dry_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().filter(|_| self.dry).map(|d| d.join("dry_monitor_runtime.jsonl"))
    }

    pub fn emit(&mut self, event: &str, fields: Value) {
        let Some(p) = self.target_path() else { return };
        let mut rec = json!({"time": now_iso(), "event": event});
        if let (Some(r), Value::Object(f)) = (rec.as_object_mut(), fields) {
            r.extend(f);
        }
        self.log.write(&p, &rec);
    }

    fn dry_record(&mut self, event: &str, fields: Value) {
        let Some(p) = self.dry_path() else { return };
        let mut rec = json!({
            "timestamp": now_iso(), "output_mode": "dry_run", "event": event, "node": null,
            "gate_state": "unknown", "target_state": "unknown", "combat_state": "unknown",
            "skill": null, "delay_ms": null, "command": null, "decision": "observe", "reason": event,
            "would_send": false, "blocked_by_dry_run": true,
        });
        if let Some(r) = rec.as_object_mut() {
            r.extend(self.context.clone());
            if let Value::Object(f) = fields {
                r.extend(f);
            }
        }
        self.log.write(&p, &rec);
    }

    /// 監控開始：記下設定來源與職業專精
    #[allow(clippy::too_many_arguments)]
    pub fn begin(&mut self, dir: PathBuf, dry: bool, profile: &str, class_id: &str, spec_id: &str, combat_mode: &str, skill_priority: &[String]) {
        self.dir = Some(dir);
        self.dry = dry;
        self.fingerprints.clear();
        self.last_snapshot = None;
        self.dry_fingerprint.clear();
        self.dry_last = None;
        self.would_send_count = 0;
        self.context = json!({"profile": profile, "class": class_id, "spec": spec_id}).as_object().cloned().unwrap_or_default();
        self.emit("ACTIVE_SPEC", json!({"class": class_id, "spec": spec_id}));
        self.emit("MONITOR_START", json!({"profile": profile, "combat_mode": combat_mode, "target_gate_skills": skill_priority, "dry_run": dry}));
        self.dry_record("MONITOR_START", json!({"reason": "output_blocked_observation"}));
    }

    pub fn end(&mut self, reason: &str) {
        if self.dir.is_none() {
            return;
        }
        let n = self.would_send_count;
        self.emit("MONITOR_STOP", json!({"reason": reason, "dropped_records": self.log.dropped}));
        self.dry_record("MONITOR_STOP", json!({"decision": "stop", "reason": reason, "would_send_count": n}));
        self.dir = None;
    }

    /// 依視覺快照記錄節點狀態（改變或每 0.75 秒）；Dry Run 另記 STATE
    pub fn scan(&mut self, nodes: &[NodeLiveState], decision: Option<&DecisionSnapshot>) {
        if self.dir.is_none() {
            return;
        }
        let now = Instant::now();
        let periodic = self.last_snapshot.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(750));
        let target = decision.is_some_and(|d| d.node_target);
        let gate = decision.is_some_and(|d| d.skill_gate);
        let chosen = decision.and_then(|d| d.chosen_skill.clone());
        let pending = decision.and_then(|d| d.pending_skill.clone());
        let reason = decision.map(|d| d.gate_reason.clone()).unwrap_or_default();
        for n in nodes {
            let fp = format!("{}|{target}|{gate}|{chosen:?}|{}", n.matched, pending.as_deref() == Some(n.name.as_str()));
            if !periodic && self.fingerprints.get(&n.name) == Some(&fp) {
                continue;
            }
            let diff = (
                (n.actual_rgb.0 as i32 - n.target_rgb.0 as i32).abs(),
                (n.actual_rgb.1 as i32 - n.target_rgb.1 as i32).abs(),
                (n.actual_rgb.2 as i32 - n.target_rgb.2 as i32).abs(),
            );
            let event = if n.name.starts_with("Skill_") { "SKILL_TRACE" } else { "NODE_SAMPLE" };
            self.emit(
                event,
                json!({
                    "node": n.name, "x": n.target_x, "y": n.target_y, "actual_rgb": rgb(n.actual_rgb),
                    "target_rgb": rgb(n.target_rgb), "diff": [diff.0, diff.1, diff.2], "brightness": n.brightness,
                    "mode": n.mode, "sample_mode": n.sample_mode, "tolerance": n.tolerance, "ratio": n.ratio,
                    "match": n.matched, "Node_Target": target, "Gate": target && gate && n.matched,
                    "priority_selected": chosen, "pending": pending.as_deref() == Some(n.name.as_str()),
                    "key": n.name.strip_prefix("Skill_"), "reason": reason, "note": n.note,
                }),
            );
            self.fingerprints.insert(n.name.clone(), fp);
        }
        if periodic {
            self.last_snapshot = Some(now);
        }
        if self.dry {
            let combat = decision.map(|d| d.node_combat);
            let fields = json!({
                "target_state": target, "combat_state": combat, "gate_state": gate, "normal_gate_state": gate,
                "reason": reason, "priority_selected": chosen, "pending": pending, "aoe": decision.is_some_and(|d| d.aoe_active),
                "skill_states": nodes.iter().filter(|n| n.name.starts_with("Skill_")).map(|n| (n.name.clone(), json!({"match": n.matched}))).collect::<Map<String, Value>>(),
            });
            self.last_gate = json!({"gate": gate, "target": target, "chosen": chosen});
            let fp = fields.to_string();
            if fp != self.dry_fingerprint || self.dry_last.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(500)) {
                self.dry_record("STATE", fields);
                self.dry_fingerprint = fp;
                self.dry_last = Some(now);
            }
        }
    }

    /// 戰鬥執行緒送出（或被擋下）的一筆按鍵
    pub fn dispatch(&mut self, cmd: &CombatDispatch, result: &Result<usize, String>) {
        if self.dir.is_none() {
            return;
        }
        let command = json!({"action": cmd.action, "key": cmd.key});
        let outcome = if result.is_ok() { "queued" } else { "queue_rejected" };
        self.emit(
            "DISPATCH_TRACE",
            json!({
                "node": cmd.node_name, "command": command, "key": cmd.key, "chosen_delay_ms": cmd.delay_ms,
                "outcome": outcome, "reason": result.as_ref().err(),
                "note": "queued is local queue acceptance, not remote execution confirmation",
            }),
        );
        if self.dry {
            let ok = result.is_ok();
            self.would_send_count += u64::from(ok);
            let gate = self.last_gate.clone();
            self.dry_record(
                if ok { "WOULD_SEND" } else { "OUTPUT_REJECTED" },
                json!({
                    "node": cmd.node_name, "skill": cmd.node_name, "command": command, "delay_ms": cmd.delay_ms,
                    "decision": if ok { "would_send" } else { "reject" }, "reason": if ok { "combat_thread_dispatch" } else { "queue_rejected" },
                    "would_send": ok, "last_state": gate,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_only_when_over_limit() {
        let dir = std::env::temp_dir().join(format!("diag_rot_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.jsonl");
        std::fs::write(&p, b"12345").unwrap();
        assert!(!rotate_log_if_needed(&p, 10));
        assert!(rotate_log_if_needed(&p, 5));
        assert!(!p.exists());
        assert_eq!(std::fs::read(dir.join("a.jsonl.1")).unwrap(), b"12345");
        assert!(!rotate_log_if_needed(&p, 5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_target_and_dry_records() {
        let dir = std::env::temp_dir().join(format!("diag_w_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut d = Diagnostics::default();
        d.begin(dir.clone(), true, "P", "hunter", "beast_mastery", "auto", &["Skill_1".into()]);
        let node = NodeLiveState {
            name: "Skill_1".into(),
            target_x: 1,
            target_y: 2,
            target_rgb: (0, 255, 0),
            tolerance: 25,
            mode: "color".into(),
            sample_mode: "3x3".into(),
            actual_rgb: (0, 250, 0),
            brightness: 83.0,
            matching_pixels: 9,
            total_pixels: 9,
            ratio: 1.0,
            matched: true,
            note: String::new(),
        };
        let snap = DecisionSnapshot { node_target: true, skill_gate: true, chosen_skill: Some("Skill_1".into()), ..Default::default() };
        d.scan(std::slice::from_ref(&node), Some(&snap));
        d.scan(std::slice::from_ref(&node), Some(&snap));
        d.dispatch(&CombatDispatch { node_name: "Skill_1".into(), action: "tap".into(), key: "1".into(), delay_ms: 40 }, &Ok(10));
        d.end("test");
        assert_eq!(d.would_send_count, 1);
        let deadline = Instant::now() + Duration::from_secs(3);
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
        while Instant::now() < deadline && !read("dry_monitor_runtime.jsonl").contains("MONITOR_STOP") {
            std::thread::sleep(Duration::from_millis(20));
        }
        let t = read("node_target_runtime.jsonl");
        assert_eq!(t.matches("SKILL_TRACE").count(), 1, "{t}");
        assert!(t.contains("DISPATCH_TRACE") && t.contains("MONITOR_START"));
        let dr = read("dry_monitor_runtime.jsonl");
        assert!(dr.contains("WOULD_SEND") && dr.contains("\"would_send_count\":1"), "{dr}");
        for line in t.lines().chain(dr.lines()) {
            serde_json::from_str::<Value>(line).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
