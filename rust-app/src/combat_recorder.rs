//! 非阻塞戰鬥紀錄寫入器（產出與 Python `combat_report.py` 相容的 `fight_rust_*.jsonl`）。
//!
//! 設計原則：
//! - 獨立背景寫檔執行緒 + 有界 `sync_channel(256)`，絕不阻塞 25ms 戰鬥迴圈或 UI。
//! - 佇列滿或寫檔失敗時寧可略過遙測也不干擾戰鬥送鍵。

use crate::config::{candidate_repo_roots, find_config_path};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const RECORDER_QUEUE_CAPACITY: usize = 256;

/// 取得戰鬥紀錄目錄（優先與 `python/config.json` 同層的 `combat_logs/`）
pub fn combat_logs_directory() -> Option<PathBuf> {
    if let Some(cfg) = find_config_path() {
        if let Some(parent) = cfg.parent() {
            return Some(parent.join("combat_logs"));
        }
    }
    candidate_repo_roots()
        .into_iter()
        .next()
        .map(|r| r.join("python").join("combat_logs"))
}

enum RecorderMsg {
    Line(String),
    Finish,
}

/// 非阻塞戰鬥紀錄器控制器
pub struct CombatRecorder {
    tx: Option<SyncSender<RecorderMsg>>,
    handle: Option<JoinHandle<()>>,
    started_at: Option<Instant>,
    current_path: Option<PathBuf>,
    last_frame_logged_at: Option<Instant>,
    /// 最近一場已結束的紀錄檔（傷害結算在脫戰後才出現，要補寫到這一場）
    last_finished_path: Option<PathBuf>,
}

impl CombatRecorder {
    pub fn new() -> Self {
        Self {
            tx: None,
            handle: None,
            started_at: None,
            current_path: None,
            last_frame_logged_at: None,
            last_finished_path: None,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.tx.is_some()
    }

    /// 開始一場新戰鬥紀錄（於指定目錄建立 `fight_rust_<unix_ms>.jsonl`）
    pub fn start_in_dir(
        &mut self,
        dir: &Path,
        class_name: &str,
        spec_name: &str,
        dry_run: bool,
    ) -> Result<PathBuf, String> {
        self.finish();
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("無法建立戰鬥紀錄目錄 {}：{}", dir.display(), e))?;

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = dir.join(format!("fight_rust_{}.jsonl", ts));
        let file = File::create(&path)
            .map_err(|e| format!("無法建立戰鬥紀錄檔 {}：{}", path.display(), e))?;

        let (tx, rx) = mpsc::sync_channel::<RecorderMsg>(RECORDER_QUEUE_CAPACITY);
        let handle = thread::Builder::new()
            .name("combat-recorder".to_owned())
            .spawn(move || {
                let mut writer = BufWriter::new(file);
                while let Ok(msg) = rx.recv() {
                    match msg {
                        RecorderMsg::Line(line) => {
                            let _ = writeln!(writer, "{}", line);
                        }
                        RecorderMsg::Finish => {
                            let _ = writer.flush();
                            break;
                        }
                    }
                }
                let _ = writer.flush();
            })
            .map_err(|e| format!("無法建立戰鬥紀錄寫檔執行緒：{}", e))?;

        self.tx = Some(tx);
        self.handle = Some(handle);
        self.started_at = Some(Instant::now());
        self.current_path = Some(path.clone());
        self.last_frame_logged_at = None;

        let meta = json!({
            "type": "meta",
            "t": 0.0,
            "class": class_name,
            "spec": spec_name,
            // 與 Python 版紀錄相同的欄位名，Python 戰報與跨場分析也讀得懂
            "class_id": class_name,
            "spec_id": spec_name,
            "engine": "rust",
            "dry_run": dry_run,
        });
        self.push_json(&meta);
        Ok(path)
    }

    /// 於預設 `python/combat_logs/` 開始新場戰鬥紀錄，並依 `keep_files` 自動清理超額舊檔（0=不限）
    pub fn start_default_with_retention(
        &mut self,
        class_name: &str,
        spec_name: &str,
        dry_run: bool,
        keep_files: usize,
    ) -> Result<(PathBuf, usize), String> {
        let dir = combat_logs_directory().ok_or("找不到 python/combat_logs 目錄")?;
        let path = self.start_in_dir(&dir, class_name, spec_name, dry_run)?;
        let pruned = if keep_files > 0 {
            prune_old_fight_logs(&dir, keep_files, Some(&path))
        } else {
            0
        };
        Ok((path, pruned))
    }

    /// 於預設 `python/combat_logs/` 開始新場戰鬥紀錄
    #[allow(dead_code)]
    pub fn start_default(
        &mut self,
        class_name: &str,
        spec_name: &str,
        dry_run: bool,
    ) -> Result<PathBuf, String> {
        let dir = combat_logs_directory().ok_or("找不到 python/combat_logs 目錄")?;
        self.start_in_dir(&dir, class_name, spec_name, dry_run)
    }

    fn elapsed_s(&self) -> f64 {
        self.started_at
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0)
    }

    /// 計算指定事件發生時刻（戰鬥／UDP 背景執行緒實際時刻）相對於錄製起點的秒數
    fn elapsed_at(&self, at: Instant) -> f64 {
        self.started_at
            .map(|t| at.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(0.0)
    }

    fn push_json(&self, val: &Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(RecorderMsg::Line(val.to_string()));
        }
    }

    /// 節流記錄掃描幀（每 250ms 最多寫 1 筆，避免檔案暴增）
    pub fn record_frame_throttled(&mut self, active: Option<bool>, moving: bool) {
        if !self.is_recording() {
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.last_frame_logged_at {
            if now.duration_since(prev).as_millis() < 250 {
                return;
            }
        }
        self.last_frame_logged_at = Some(now);
        let mut rec = json!({
            "type": "frame",
            "t": self.elapsed_s(),
            "moving": moving,
        });
        if let Some(a) = active {
            rec["active"] = json!(a);
        }
        self.push_json(&rec);
    }

    /// 記錄一次送鍵（使用當下時間；供單元測試或同步路徑呼叫）
    #[allow(dead_code)]
    pub fn record_dispatch(&self, source: &str, key: &str, queued: bool) {
        self.record_dispatch_at(source, key, queued, Instant::now());
    }

    /// 以戰鬥執行緒實際送出的精確 `Instant` 記錄送鍵，避免背景 UI 幀率影響戰報連發統計
    pub fn record_dispatch_at(&self, source: &str, key: &str, queued: bool, at: Instant) {
        if !self.is_recording() {
            return;
        }
        let rec = json!({
            "type": "dispatch",
            "t": self.elapsed_at(at),
            "source": source,
            "key": key,
            "queued": queued,
        });
        self.push_json(&rec);
    }

    /// 記錄一次 ESP32 ACK 回覆（使用當下時間）
    #[allow(dead_code)]
    pub fn record_ack(&self, ok: bool, error_text: Option<&str>) {
        self.record_ack_at(ok, error_text, Instant::now());
    }

    /// 以 UDP 執行緒實際收到封包的精確 `Instant` 記錄 ACK 回覆
    pub fn record_ack_at(&self, ok: bool, error_text: Option<&str>, at: Instant) {
        if !self.is_recording() {
            return;
        }
        let t = self.elapsed_at(at);
        let rec = if let Some(err) = error_text {
            json!({
                "type": "ack",
                "t": t,
                "ok": ok,
                "error": err,
            })
        } else {
            json!({
                "type": "ack",
                "t": t,
                "ok": ok,
            })
        };
        self.push_json(&rec);
    }

    /// 結束紀錄、寫入 `end` 並安全等待檔案 flush 關閉
    pub fn finish(&mut self) -> Option<PathBuf> {
        if let Some(tx) = self.tx.take() {
            let end_rec = json!({
                "type": "end",
                "t": self.elapsed_s(),
            });
            let _ = tx.try_send(RecorderMsg::Line(end_rec.to_string()));
            let _ = tx.try_send(RecorderMsg::Finish);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.started_at = None;
        self.last_frame_logged_at = None;
        let done = self.current_path.take();
        if done.is_some() {
            self.last_finished_path = done.clone();
        }
        done
    }

    /// 寫入插件脫戰後的傷害結算；紀錄已結束就補寫到剛結束的那一場（對齊 Python `_write_damage`）。
    /// 回傳寫入的檔案路徑。
    pub fn record_damage(&self, summary: &serde_json::Value) -> Option<PathBuf> {
        let mut rec = serde_json::Map::new();
        rec.insert("type".to_owned(), json!("damage"));
        if let Some(obj) = summary.as_object() {
            for (k, v) in obj {
                rec.insert(k.clone(), v.clone());
            }
        }
        let line = serde_json::Value::Object(rec).to_string();
        if self.is_recording() {
            if let Some(tx) = &self.tx {
                let _ = tx.try_send(RecorderMsg::Line(line));
            }
            return self.current_path.clone();
        }
        let path = self.last_finished_path.clone()?;
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).ok()?;
        writeln!(f, "{}", line).ok()?;
        Some(path)
    }
}

impl Drop for CombatRecorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// 依保留上限清理 `combat_logs/` 內最舊的 `fight_*.jsonl`（`keep_files == 0` 則不清理；`protect` 為正在寫入的檔案絕不刪除）
pub fn prune_old_fight_logs(dir: &Path, keep_files: usize, protect: Option<&Path>) -> usize {
    if keep_files == 0 {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("fight_") && n.ends_with(".jsonl"))
                    .unwrap_or(false)
        })
        .map(|p| {
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            (mtime, p)
        })
        .collect();
    if files.len() <= keep_files {
        return 0;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut removed = 0usize;
    for (_, p) in files.into_iter().skip(keep_files) {
        if protect.is_some_and(|prot| prot == p.as_path()) {
            continue;
        }
        if std::fs::remove_file(&p).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_report::analyze_fight_file;

    #[test]
    fn recorder_writes_jsonl_readable_by_combat_report() {
        let dir = std::env::temp_dir().join("esp32_rust_recorder_test");
        let _ = std::fs::remove_dir_all(&dir);

        let mut rec = CombatRecorder::new();
        let path = rec
            .start_in_dir(&dir, "hunter", "beast_mastery", true)
            .expect("應成功建立戰鬥紀錄檔");
        rec.record_frame_throttled(Some(true), false);
        rec.record_dispatch("Skill_1", "1", true);
        rec.record_dispatch("Skill_2", "2", true);
        rec.record_ack(true, None);
        let closed = rec.finish().expect("應回傳已關閉的檔案路徑");
        assert_eq!(closed, path);

        let report = analyze_fight_file(&path);
        assert!(report.error.is_none());
        assert_eq!(report.class_spec, "hunter / beast_mastery");
        assert_eq!(report.total_dispatches, 2);
        assert_eq!(report.ack_ok, 1);
        assert_eq!(report.total_frames, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_old_fight_logs_keeps_newest_and_protects_active_file() {
        let dir = std::env::temp_dir().join("esp32_rust_prune_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = Vec::new();
        for i in 1..=5 {
            let p = dir.join(format!("fight_rust_000{}.jsonl", i));
            std::fs::write(&p, "{}\n").unwrap();
            paths.push(p);
        }
        let keep_other = dir.join("notes.txt");
        std::fs::write(&keep_other, "keep").unwrap();

        let removed = prune_old_fight_logs(&dir, 2, Some(&paths[0]));
        assert_eq!(removed, 2);
        assert!(paths[0].exists());
        assert!(keep_other.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_dispatch_at_preserves_exact_combat_thread_intervals() {
        let dir = std::env::temp_dir().join("esp32_rust_recorder_exact_ts_test");
        let _ = std::fs::remove_dir_all(&dir);

        let mut rec = CombatRecorder::new();
        let path = rec
            .start_in_dir(&dir, "rogue", "assassination", true)
            .expect("應成功建立戰鬥紀錄檔");
        let base = rec.started_at.expect("應有錄製起點");
        rec.record_dispatch_at("Skill_2", "2", true, base + std::time::Duration::from_millis(100));
        rec.record_ack_at(true, None, base + std::time::Duration::from_millis(112));
        rec.record_dispatch_at("Skill_6", "6", true, base + std::time::Duration::from_millis(1150));
        let closed = rec.finish().expect("應回傳已關閉的檔案路徑");
        assert_eq!(closed, path);

        let report = analyze_fight_file(&path);
        assert!(report.error.is_none());
        assert_eq!(report.total_dispatches, 2);
        assert_eq!(report.effective_casts, 2, "精確 1.05s 間隔兩次皆應計為有效 GCD");
        assert!(report.spam_keys.is_empty(), "精確 1.05s 間隔不應被誤判為 GCD 內連發");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
