//! 跨場戰鬥紀錄分析與最佳化（對應 `python/combat_optimizer.py`）。
//!
//! 1. 彙整多場 `fight_*.jsonl`（依職業／專精與分類過濾，踢除 < 2.5 秒的誤觸）。
//! 2. 從掃描幀的移動旗標擬合平均站立秒數與移動佔比。
//! 3. 找出送出次數遠大於有效施放的按鍵，建議拉高防連發冷卻，並可一鍵寫入目前專精。
//! 4. 「歸零戰鬥紀錄」：刪除資料夾內所有 `fight_*.jsonl`。

use crate::combat_report::{analyze_fight_file, CombatReportSummary};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const KEY_CHARS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];

#[derive(Debug, Clone, PartialEq)]
pub struct SpamTuning {
    pub key: String,
    pub name: String,
    pub casts: u32,
    pub sent: u32,
    pub spam: u32,
    pub suggested_cooldown_ms: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HistorySummary {
    pub total_scanned: usize,
    pub matched_fights: usize,
    pub short_fights: usize,
    pub long_fights: usize,
    pub short_ratio: f64,
    pub avg_duration_s: f64,
    pub avg_utilization_pct: f64,
    pub stand_s: f64,
    pub move_pct: f64,
    pub fights_with_damage: usize,
    /// 實測每次施放平均傷害（只含對到鍵位的技能）
    pub avg_dmg_by_key: BTreeMap<String, f64>,
    pub spam_tuning: BTreeMap<String, SpamTuning>,
    pub category_counts: BTreeMap<String, usize>,
}

fn round_to(v: f64, places: i32) -> f64 {
    let m = 10f64.powi(places);
    (v * m).round() / m
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// 從多場戰鬥的移動旗標算出「平均站立秒數」與「移動佔比 (%)」（對齊 Python `estimate_stand_seconds`）
pub fn estimate_stand_seconds(fights: &[&CombatReportSummary], default: f64) -> (f64, f64) {
    let mut stands: Vec<f64> = Vec::new();
    let mut total_active = 0.0_f64;
    let mut total_move = 0.0_f64;
    for fight in fights {
        let frames = &fight.motion_frames;
        if frames.len() < 2 {
            continue;
        }
        let end_t = fight.duration_s.max(frames.last().map(|f| f.0).unwrap_or(0.0));
        let mut stand_start: Option<f64> = None;
        let close = |start: &mut Option<f64>, at: f64, out: &mut Vec<f64>| {
            if let Some(s0) = start.take() {
                if at - s0 >= 0.3 {
                    out.push(at - s0);
                }
            }
        };
        for (i, &(t0, active, moving)) in frames.iter().enumerate() {
            let t1 = frames.get(i + 1).map(|f| f.0).unwrap_or(end_t);
            let dt = (t1 - t0).max(0.0);
            if !active {
                close(&mut stand_start, t0, &mut stands);
                continue;
            }
            total_active += dt;
            if moving {
                total_move += dt;
                close(&mut stand_start, t0, &mut stands);
            } else if stand_start.is_none() {
                stand_start = Some(t0);
            }
        }
        if let Some(s0) = stand_start {
            if end_t - s0 >= 0.3 {
                stands.push(end_t - s0);
            }
        }
    }
    let move_pct = if total_active > 0.0 {
        total_move / total_active * 100.0
    } else {
        0.0
    };
    if stands.is_empty() || move_pct < 1.0 {
        return (round_to(default, 2), round_to(move_pct, 1));
    }
    let est = median(&mut stands).clamp(0.6, 15.0);
    (round_to(est, 2), round_to(move_pct, 1))
}

/// 彙整已分析好的多場戰報（純計算，方便測試）
pub fn summarize_reports(
    reports: &[CombatReportSummary],
    class_id: Option<&str>,
    spec_id: Option<&str>,
    category: Option<&str>,
    min_duration_s: f64,
) -> HistorySummary {
    let cat_want = category
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty() && c != "all" && c != "全部");
    let mut out = HistorySummary {
        total_scanned: reports.len(),
        ..Default::default()
    };
    for c in ["world", "dungeon", "pvp"] {
        out.category_counts.insert(c.to_owned(), 0);
    }

    let mut matched: Vec<&CombatReportSummary> = Vec::new();
    let mut durations = Vec::new();
    let mut utils = Vec::new();
    let mut casts: BTreeMap<String, u32> = BTreeMap::new();
    let mut sent: BTreeMap<String, u32> = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut dmg_by_key: BTreeMap<String, (f64, u32)> = BTreeMap::new();

    for rep in reports {
        if rep.error.is_some() {
            continue;
        }
        if let Some(c) = class_id {
            if !rep.class_id.is_empty() && rep.class_id != c {
                continue;
            }
        }
        if let Some(sp) = spec_id {
            if !rep.spec_id.is_empty() && rep.spec_id != sp {
                continue;
            }
        }
        let cat = rep
            .combatlog_category
            .clone()
            .unwrap_or_else(|| "world".to_owned());
        if let Some(n) = out.category_counts.get_mut(&cat) {
            *n += 1;
        }
        if cat_want.as_ref().is_some_and(|w| *w != cat) {
            continue;
        }
        if rep.duration_s < min_duration_s {
            continue;
        }
        matched.push(rep);
        durations.push(rep.duration_s);
        if rep.duration_s < 8.0 {
            out.short_fights += 1;
        } else if rep.duration_s >= 12.0 {
            out.long_fights += 1;
        }
        for (k, n) in &rep.skill_names {
            names.entry(k.clone()).or_insert_with(|| n.clone());
        }
        utils.push(rep.utilization_pct);
        for (k, n) in &rep.effective_by_key {
            *casts.entry(k.clone()).or_insert(0) += n;
        }
        for (k, n) in &rep.per_key {
            *sent.entry(k.clone()).or_insert(0) += n;
        }
        let strip_dmg = rep.damage.as_ref().is_some_and(|d| d.readable && d.total > 0.0);
        let log_dmg = rep.combatlog_total_dmg.is_some_and(|v| v > 0.0);
        if strip_dmg || log_dmg {
            out.fights_with_damage += 1;
        }
        for (k, dmg, cnt) in crate::combat_report::damage_by_key(rep) {
            let e = dmg_by_key.entry(k).or_insert((0.0, 0));
            e.0 += dmg;
            e.1 += cnt;
        }
    }

    // 連點冗餘建議：多按 ≥ 3 次且平均每招多按 ≥ 0.8 次
    for k in KEY_CHARS {
        let ca = casts.get(k).copied().unwrap_or(0);
        let se = sent.get(k).copied().unwrap_or(0);
        let sp = se.saturating_sub(ca);
        if sp >= 3 && ca > 0 && f64::from(sp) / f64::from(ca) >= 0.8 {
            let ratio = f64::from(sp) / f64::from(ca);
            out.spam_tuning.insert(
                k.to_owned(),
                SpamTuning {
                    key: k.to_owned(),
                    name: names.get(k).cloned().unwrap_or_else(|| format!("鍵 {}", k)),
                    casts: ca,
                    sent: se,
                    spam: sp,
                    suggested_cooldown_ms: if ratio >= 1.5 { 450 } else { 360 },
                },
            );
        }
    }

    for (k, (tot, cnt)) in dmg_by_key {
        if cnt > 0 {
            out.avg_dmg_by_key.insert(k, round_to(tot / f64::from(cnt), 1));
        }
    }
    let (stand, mv) = estimate_stand_seconds(&matched, 2.0);
    out.stand_s = stand;
    out.move_pct = mv;
    out.matched_fights = matched.len();
    if !matched.is_empty() {
        let n = matched.len() as f64;
        out.avg_duration_s = round_to(durations.iter().sum::<f64>() / n, 1);
        out.short_ratio = round_to(out.short_fights as f64 / n, 2);
    }
    if !utils.is_empty() {
        out.avg_utilization_pct = round_to(utils.iter().sum::<f64>() / utils.len() as f64, 1);
    }
    out
}

/// 掃描戰鬥紀錄檔並彙整（最多 `max_files` 場，新到舊）
pub fn analyze_history(
    paths: &[PathBuf],
    class_id: Option<&str>,
    spec_id: Option<&str>,
    category: Option<&str>,
    max_files: usize,
) -> HistorySummary {
    let reports: Vec<CombatReportSummary> = paths
        .iter()
        .take(max_files.max(1))
        .map(|p| analyze_fight_file(p))
        .collect();
    summarize_reports(&reports, class_id, spec_id, category, 2.5)
}

/// 白話中文建議（對齊 Python `format_optimizer_summary`）
pub fn format_summary(s: &HistorySummary, class_id: &str) -> String {
    if s.matched_fights == 0 {
        return "尚無符合目前專精的有效戰鬥紀錄（至少需 > 2.5 秒）。打幾場怪或木樁後按「重新分析」即可演算。"
            .to_owned();
    }
    let mut lines = vec![
        format!(
            "有效樣本：{} 場（短戰<8s：{} 場｜長戰>=12s：{} 場｜平均時長：{} 秒）",
            s.matched_fights, s.short_fights, s.long_fights, s.avg_duration_s
        ),
        format!(
            "平均技能利用率：{}% ｜ 實測移動佔比：{}%（擬合站立秒數：{} 秒）",
            s.avg_utilization_pct, s.move_pct, s.stand_s
        ),
    ];
    if s.fights_with_damage > 0 {
        lines.push(format!(
            "已取得 {} 場實測傷害結算，可用於校正技能權重。",
            s.fights_with_damage
        ));
        if !s.avg_dmg_by_key.is_empty() {
            let parts: Vec<String> = s.avg_dmg_by_key.iter().map(|(k, v)| format!("鍵{k} {v:.0}")).collect();
            lines.push(format!("每次施放平均傷害：{}（技能計算可勾選用實測傷害校正權重）", parts.join("｜")));
        }
    } else {
        lines.push("實測傷害：尚無 C_DamageMeter 結算（目前使用利用率＋冷卻＋移動分布演算）。".to_owned());
    }
    if s.short_ratio >= 0.6 {
        if class_id == "rogue" {
            lines.push("💡 練功節奏提醒：多數怪物 8 秒內擊殺！建議切到【練功 (Ctrl+Alt+1)】，並可把終結技連擊點降成 2~3 星，避免存滿前怪就死了。".to_owned());
        } else {
            lines.push("💡 練功節奏提醒：多數怪物 8 秒內擊殺！建議切到【練功 (Ctrl+Alt+1)】，優先放瞬發高直傷、慢熱 DoT 往後排。".to_owned());
        }
    }
    if s.spam_tuning.is_empty() {
        lines.push("✔ 各按鍵送出節奏良好，目前沒有明顯連點冗餘。".to_owned());
    } else {
        let items: Vec<String> = s
            .spam_tuning
            .values()
            .map(|v| {
                format!(
                    "鍵{}({}): 送{}次放{}招→建議冷卻{}ms",
                    v.key, v.name, v.sent, v.casts, v.suggested_cooldown_ms
                )
            })
            .collect();
        lines.push(format!("🔧 連點冗餘優化：{}", items.join("；")));
    }
    lines.join("\n")
}

/// 把防連發冷卻建議寫進目前專精的技能節點（只會調高，不會調低）。回傳調整的鍵位
pub fn apply_spam_tuning(
    root: &mut Map<String, Value>,
    profile: &str,
    tuning: &BTreeMap<String, SpamTuning>,
) -> Result<Vec<String>, String> {
    let p = root
        .get_mut("profiles")
        .and_then(|v| v.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("Profile「{}」不存在", profile))?;
    let cls = p
        .get("selected_class")
        .and_then(Value::as_str)
        .ok_or("Profile 缺少 selected_class")?
        .to_owned();
    let spec = p
        .get("selected_spec")
        .and_then(Value::as_str)
        .ok_or("Profile 缺少 selected_spec")?
        .to_owned();
    let nodes = p
        .get_mut("classes")
        .and_then(|c| c.get_mut(&cls))
        .and_then(|c| c.get_mut("specs"))
        .and_then(|s| s.get_mut(&spec))
        .and_then(|s| s.get_mut("nodes"))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("找不到 {} / {} 的技能節點", cls, spec))?;
    let mut changed = Vec::new();
    for (k, item) in tuning {
        let Some(node) = nodes
            .get_mut(&format!("Skill_{}", k))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let cur = node
            .get("post_dispatch_cooldown_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if u64::from(item.suggested_cooldown_ms) > cur {
            node.insert(
                "post_dispatch_cooldown_ms".to_owned(),
                json!(item.suggested_cooldown_ms),
            );
            changed.push(k.clone());
        }
    }
    Ok(changed)
}

/// 刪除資料夾內所有 `fight_*.jsonl`，回傳刪除筆數
pub fn clear_combat_logs(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("fight_") && n.ends_with(".jsonl"))
        })
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_report::analyze_jsonl_text;

    #[test]
    fn averages_combatlog_damage_per_key() {
        let text = [
            r#"{"type":"meta","t":0,"class_id":"hunter","spec_id":"beast_mastery","skill_names":{"1":"殺戮命令（寵物）","2":"倒刺射擊"}}"#,
            r#"{"type":"frame","t":0.5,"active":true,"moving":false}"#,
            r#"{"type":"combatlog","total_done":3000,"spells_done":[{"name":"殺戮命令","damage":2000,"hits":4},{"name":"倒刺射擊（觸發）","damage":900,"hits":3},{"name":"自動射擊","damage":100,"hits":5}]}"#,
            r#"{"type":"end","t":5.0}"#,
        ]
        .join("
");
        let rep = analyze_jsonl_text(&text);
        let s = summarize_reports(&[rep.clone(), rep], None, None, None, 2.5);
        assert_eq!(s.fights_with_damage, 2);
        assert_eq!(s.avg_dmg_by_key.get("1"), Some(&500.0));
        assert_eq!(s.avg_dmg_by_key.get("2"), Some(&300.0));
        assert_eq!(s.avg_dmg_by_key.len(), 2);
    }

    fn fight(spam: bool, dur: f64, moving_pattern: bool) -> CombatReportSummary {
        let mut lines = vec![
            r#"{"type":"meta","t":0,"class_id":"hunter","spec_id":"beast_mastery","skill_names":{"1":"殺戮命令"}}"#.to_owned(),
        ];
        let mut t = 0.5;
        while t < dur {
            let moving = moving_pattern && ((t as i64) % 4 == 0);
            lines.push(format!(r#"{{"type":"frame","t":{:.2},"active":true,"moving":{}}}"#, t, moving));
            lines.push(format!(r#"{{"type":"dispatch","t":{:.2},"key":"1","queued":true}}"#, t));
            if spam {
                lines.push(format!(r#"{{"type":"dispatch","t":{:.2},"key":"1","queued":true}}"#, t + 0.1));
                lines.push(format!(r#"{{"type":"dispatch","t":{:.2},"key":"1","queued":true}}"#, t + 0.2));
            }
            t += 1.5;
        }
        lines.push(format!(r#"{{"type":"end","t":{:.1}}}"#, dur));
        analyze_jsonl_text(&lines.join("\n"))
    }

    #[test]
    fn summary_filters_short_and_other_specs_and_flags_spam() {
        let mut other = fight(false, 20.0, false);
        other.class_id = "mage".to_owned();
        let reports = vec![fight(true, 20.0, true), fight(true, 6.0, false), fight(false, 1.0, false), other];
        let s = summarize_reports(&reports, Some("hunter"), Some("beast_mastery"), None, 2.5);
        assert_eq!(s.matched_fights, 2, "排除 <2.5 秒與其他職業");
        assert_eq!(s.short_fights, 1);
        assert_eq!(s.long_fights, 1);
        let t = s.spam_tuning.get("1").expect("鍵 1 連點應被抓到");
        assert_eq!(t.name, "殺戮命令");
        assert_eq!(t.suggested_cooldown_ms, 450);
        assert!(s.move_pct > 0.0);
        let text = format_summary(&s, "hunter");
        assert!(text.contains("連點冗餘優化"));
    }

    #[test]
    fn stand_seconds_defaults_without_motion() {
        let rep = fight(false, 20.0, false);
        assert_eq!(estimate_stand_seconds(&[&rep], 2.0), (2.0, 0.0));
    }

    #[test]
    fn apply_tuning_only_raises_cooldown() {
        let mut root: Value = serde_json::from_str(r#"{"profiles":{"P":{"selected_class":"hunter","selected_spec":"bm","classes":{"hunter":{"specs":{"bm":{"nodes":{"Skill_1":{"post_dispatch_cooldown_ms":500},"Skill_2":{}}}}}}}}}"#).unwrap();
        let mut tuning = BTreeMap::new();
        for k in ["1", "2", "3"] {
            tuning.insert(k.to_owned(), SpamTuning {
                key: k.to_owned(), name: String::new(), casts: 1, sent: 5, spam: 4, suggested_cooldown_ms: 450,
            });
        }
        let changed = apply_spam_tuning(root.as_object_mut().unwrap(), "P", &tuning).unwrap();
        assert_eq!(changed, vec!["2".to_owned()]);
        assert_eq!(root["profiles"]["P"]["classes"]["hunter"]["specs"]["bm"]["nodes"]["Skill_2"]["post_dispatch_cooldown_ms"], 450);
    }

    #[test]
    fn clear_logs_only_removes_fight_files() {
        let dir = std::env::temp_dir().join("esp32_optimizer_clear");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fight_1.jsonl"), "").unwrap();
        std::fs::write(dir.join("fight_rust_2.jsonl"), "").unwrap();
        std::fs::write(dir.join("keep.txt"), "").unwrap();
        assert_eq!(clear_combat_logs(&dir), 2);
        assert!(dir.join("keep.txt").exists());
    }
}
