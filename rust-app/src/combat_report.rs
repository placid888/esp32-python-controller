//! 戰鬥報告分析引擎（對齊 `python/combat_report.py`）。
//!
//! 職責單一：
//! - 掃描 `python/combat_logs/` 下的 `fight_*.jsonl` 紀錄檔。
//! - 純計算解析：戰鬥時長、總送鍵數、APM、各鍵位佔比、ACK 成功／錯誤數與空轉區段（> 1.8 秒）。
//! - 壞行自動略過，絕不崩潰、不修改原始紀錄檔。

use crate::config::candidate_repo_roots;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const IDLE_THRESHOLD_S: f64 = 1.8;

/// 單場戰鬥分析報告
#[derive(Debug, Clone, Default)]
pub struct CombatReportSummary {
    pub file_name: String,
    pub class_spec: String,
    pub duration_s: f64,
    pub total_frames: u64,
    pub total_dispatches: u64,
    pub apm: f64,
    pub ack_ok: u64,
    pub ack_err: u64,
    pub idle_gaps: u32,
    pub max_idle_gap_s: f64,
    pub per_key: Vec<(String, u32)>,
    pub skipped_lines: u32,
    pub error: Option<String>,
}

/// 掃描專案中所有 `fight_*.jsonl` 檔案（依修改時間由新到舊排序）
pub fn list_fight_files() -> Vec<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    for root in candidate_repo_roots() {
        let dir = root.join("python").join("combat_logs");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let is_fight = p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("fight_") && n.ends_with(".jsonl"))
                    .unwrap_or(false);
            if !is_fight {
                continue;
            }
            if found.iter().any(|(_, existing)| existing == &p) {
                continue;
            }
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            found.push((mtime, p));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

/// 解析單一 `fight_*.jsonl` 檔案並產出統計報告
pub fn analyze_fight_file(path: &Path) -> CombatReportSummary {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_owned();

    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return CombatReportSummary {
                file_name,
                error: Some(format!("讀取戰鬥紀錄失敗：{}", e)),
                ..Default::default()
            };
        }
    };

    let mut summary = analyze_jsonl_text(&raw);
    summary.file_name = file_name;
    summary
}

/// 純文字 JSONL 解析（便於單元測試與主程式共用）
pub fn analyze_jsonl_text(text: &str) -> CombatReportSummary {
    let mut class_name = String::new();
    let mut spec_name = String::new();
    let mut max_t = 0.0_f64;
    let mut total_frames = 0u64;
    let mut dispatch_times: Vec<f64> = Vec::new();
    let mut per_key_map: BTreeMap<String, u32> = BTreeMap::new();
    let mut ack_ok = 0u64;
    let mut ack_err = 0u64;
    let mut skipped_lines = 0u32;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Value>(trimmed) else {
            skipped_lines += 1;
            continue;
        };
        if let Some(t) = rec.get("t").and_then(|v| v.as_f64()) {
            if t > max_t {
                max_t = t;
            }
        }
        match rec.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "meta" => {
                if let Some(c) = rec.get("class").and_then(|v| v.as_str()) {
                    class_name = c.to_owned();
                }
                if let Some(s) = rec.get("spec").and_then(|v| v.as_str()) {
                    spec_name = s.to_owned();
                }
            }
            "frame" => {
                total_frames += 1;
            }
            "dispatch" => {
                let queued = rec.get("queued").and_then(|v| v.as_bool()).unwrap_or(true);
                if queued {
                    if let Some(t) = rec.get("t").and_then(|v| v.as_f64()) {
                        dispatch_times.push(t);
                    }
                    let key_label = rec
                        .get("key")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| rec.get("source").and_then(|v| v.as_str()))
                        .unwrap_or("unknown")
                        .to_owned();
                    *per_key_map.entry(key_label).or_insert(0) += 1;
                }
            }
            "ack" => {
                let is_ok = rec
                    .get("ok")
                    .and_then(|v| v.as_bool())
                    .unwrap_or_else(|| rec.get("error").is_none());
                if is_ok {
                    ack_ok += 1;
                } else {
                    ack_err += 1;
                }
            }
            _ => {}
        }
    }

    dispatch_times.sort_by(|a, b| a.total_cmp(b));
    let mut idle_gaps = 0u32;
    let mut max_idle_gap_s = 0.0_f64;
    for pair in dispatch_times.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > IDLE_THRESHOLD_S {
            idle_gaps += 1;
        }
        if gap > max_idle_gap_s {
            max_idle_gap_s = gap;
        }
    }

    let total_dispatches = dispatch_times.len() as u64;
    let apm = if max_t > 0.5 {
        (total_dispatches as f64) * 60.0 / max_t
    } else {
        0.0
    };

    let mut per_key: Vec<(String, u32)> = per_key_map.into_iter().collect();
    per_key.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let class_spec = match (class_name.is_empty(), spec_name.is_empty()) {
        (false, false) => format!("{} / {}", class_name, spec_name),
        (false, true) => class_name,
        _ => "未標記".to_owned(),
    };

    CombatReportSummary {
        file_name: String::new(),
        class_spec,
        duration_s: max_t,
        total_frames,
        total_dispatches,
        apm,
        ack_ok,
        ack_err,
        idle_gaps,
        max_idle_gap_s,
        per_key,
        skipped_lines,
        error: None,
    }
}

/// 產生可一鍵複製的繁體中文戰鬥報告文字摘要
pub fn format_report_text(r: &CombatReportSummary) -> String {
    let mut lines = vec![
        format!("=== 戰鬥報告：{} ===", r.file_name),
        format!("職業／專精：{}", r.class_spec),
        format!(
            "時長：{:.1} 秒｜總送鍵：{} 次｜APM：{:.1}",
            r.duration_s, r.total_dispatches, r.apm
        ),
        format!(
            "ESP32 ACK：成功 {} / 錯誤 {}｜空轉區段 (>1.8s)：{} 次（最長 {:.2}s）",
            r.ack_ok, r.ack_err, r.idle_gaps, r.max_idle_gap_s
        ),
    ];
    if !r.per_key.is_empty() {
        lines.push("各鍵位送出統計：".to_owned());
        for (k, cnt) in &r.per_key {
            let pct = if r.total_dispatches > 0 {
                (*cnt as f64) * 100.0 / (r.total_dispatches as f64)
            } else {
                0.0
            };
            lines.push(format!("  - 鍵 [{}]：{} 次 ({:.1}%)", k, cnt, pct));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyze_jsonl_computes_apm_idle_gaps_and_skips_corrupt_lines() {
        let sample = r#"
{"type":"meta","class":"hunter","spec":"beast_mastery","t":0.0}
{ broken json line
{"type":"frame","t":0.5}
{"type":"dispatch","t":1.0,"key":"1","queued":true}
{"type":"dispatch","t":2.0,"key":"2","queued":true}
{"type":"dispatch","t":5.0,"key":"1","queued":true}
{"type":"ack","t":5.02,"ok":true}
{"type":"ack","t":5.05,"ok":false,"error":"busy"}
{"type":"end","t":10.0}
"#;
        let rep = analyze_jsonl_text(sample);
        assert_eq!(rep.class_spec, "hunter / beast_mastery");
        assert_eq!(rep.total_dispatches, 3);
        assert_eq!(rep.ack_ok, 1);
        assert_eq!(rep.ack_err, 1);
        assert_eq!(rep.idle_gaps, 1);
        assert!((rep.max_idle_gap_s - 3.0).abs() < 0.01);
        assert_eq!(rep.skipped_lines, 1);
        assert_eq!(rep.per_key[0], ("1".to_owned(), 2));
    }
}
