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
const MIN_GCD_S: f64 = 0.75;

/// 依職業與專精推算公共冷卻 GCD（與 Python `combat_efficiency.py::gcd_for` 一致）
pub fn gcd_for_class_spec(class_id: &str, spec_id: &str) -> f64 {
    let cls = class_id.trim().to_ascii_lowercase();
    let spec = spec_id.trim().to_ascii_lowercase();
    if cls == "rogue"
        || (cls == "druid" && spec == "feral")
        || (cls == "monk" && matches!(spec.as_str(), "windwalker" | "brewmaster"))
    {
        1.0
    } else {
        1.3
    }
}

/// 單場戰鬥分析報告（含 Phase 13 深度效率指標與白話優化建議）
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
    // Phase 13：深度效率指標（對齊 combat_efficiency.py）
    pub gcd_s: f64,
    pub effective_casts: u64,
    pub casts_per_min: f64,
    pub utilization_pct: f64,
    pub spam_keys: Vec<(String, u32)>,
    pub combatlog_dps: Option<f64>,
    pub combatlog_total_dmg: Option<f64>,
    pub combatlog_crit_pct: Option<f64>,
    pub combatlog_interrupts: Option<u32>,
    /// /combatlog 各技能傷害 (名稱, 傷害, 命中次數)
    pub combatlog_spells: Vec<(String, f64, u32)>,
    pub suggestions: Vec<String>,
    pub error: Option<String>,
    /// 原始職業／專精 id（跨場分析依此分組）
    pub class_id: String,
    pub spec_id: String,
    /// 紀錄 meta 裡的鍵位 → 技能名稱（Python 紀錄才有）
    pub skill_names: BTreeMap<String, String>,

    /// 各鍵估算有效施放次數
    pub effective_by_key: BTreeMap<String, u32>,
    /// 掃描幀的 (時間, 可輸出, 移動中)；只有紀錄裡有這兩個欄位時才有資料
    pub motion_frames: Vec<(f64, bool, bool)>,
    /// 插件脫戰後的 C_DamageMeter 傷害結算
    pub damage: Option<DamageRecord>,
    /// /combatlog 分類（world / dungeon / pvp），沒有就是 None
    pub combatlog_category: Option<String>,
}

impl CombatReportSummary {
    /// 畫面顯示用的中文職業／專精（沒有原始 id 時用 `class_spec`）
    pub fn class_spec_zh(&self) -> String {
        if self.class_id.is_empty() {
            self.class_spec.clone()
        } else {
            crate::zh::class_spec(&self.class_id, &self.spec_id)
        }
    }
}

/// 戰鬥紀錄裡的 `damage` 記錄（插件傷害結算色條）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DamageRecord {
    pub readable: bool,
    pub total: f64,
    pub duration_s: f64,
    pub dps: Option<f64>,
    /// (技能 ID, 傷害)
    pub spells: Vec<(u32, f64)>,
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
    let mut dispatch_events: Vec<(f64, String)> = Vec::new();
    let mut per_key_map: BTreeMap<String, u32> = BTreeMap::new();
    let mut ack_ok = 0u64;
    let mut ack_err = 0u64;
    let mut skipped_lines = 0u32;
    let mut combatlog_dps: Option<f64> = None;
    let mut combatlog_total_dmg: Option<f64> = None;
    let mut combatlog_crit_pct: Option<f64> = None;
    let mut combatlog_interrupts: Option<u32> = None;
    let mut combatlog_spells: Vec<(String, f64, u32)> = Vec::new();
    let mut class_id = String::new();
    let mut spec_id = String::new();
    let mut skill_names: BTreeMap<String, String> = BTreeMap::new();
    let mut motion_frames: Vec<(f64, bool, bool)> = Vec::new();
    let mut damage: Option<DamageRecord> = None;
    let mut combatlog_category: Option<String> = None;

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
                if let Some(c) = rec
                    .get("class")
                    .or_else(|| rec.get("class_id"))
                    .and_then(|v| v.as_str())
                {
                    class_name = c.to_owned();
                }
                if let Some(s) = rec
                    .get("spec")
                    .or_else(|| rec.get("spec_id"))
                    .and_then(|v| v.as_str())
                {
                    spec_name = s.to_owned();
                }
                if let Some(c) = rec.get("class_id").and_then(|v| v.as_str()) {
                    class_id = c.to_owned();
                }
                if let Some(s) = rec.get("spec_id").and_then(|v| v.as_str()) {
                    spec_id = s.to_owned();
                }
                if let Some(names) = rec.get("skill_names").and_then(|v| v.as_object()) {
                    for (k, v) in names {
                        if let Some(n) = v.as_str() {
                            skill_names.insert(k.clone(), n.to_owned());
                        }
                    }
                }
            }
            "frame" => {
                total_frames += 1;
                if let (Some(t), Some(active)) = (
                    rec.get("t").and_then(|v| v.as_f64()),
                    rec.get("active").and_then(|v| v.as_bool()),
                ) {
                    let moving = rec.get("moving").and_then(|v| v.as_bool()).unwrap_or(false);
                    motion_frames.push((t, active, moving));
                }
            }
            "damage" => {
                let spells = rec
                    .get("spells")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|sp| {
                                let id = sp.get("id").and_then(|v| v.as_u64())? as u32;
                                let amount = sp.get("amount").and_then(|v| v.as_f64())?;
                                Some((id, amount))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                damage = Some(DamageRecord {
                    readable: rec.get("readable").and_then(|v| v.as_bool()).unwrap_or(false),
                    total: rec.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    duration_s: rec.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    dps: rec.get("dps").and_then(|v| v.as_f64()),
                    spells,
                });
            }
            "dispatch" => {
                let queued = rec.get("queued").and_then(|v| v.as_bool()).unwrap_or(true);
                if queued {
                    let key_label = rec
                        .get("key")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| rec.get("source").and_then(|v| v.as_str()))
                        .unwrap_or("unknown")
                        .to_owned();
                    if let Some(t) = rec.get("t").and_then(|v| v.as_f64()) {
                        dispatch_events.push((t, key_label.clone()));
                    }
                    *per_key_map.entry(key_label).or_insert(0) += 1;
                }
            }
            "combatlog" => {
                if let Some(c) = rec.get("category").and_then(|v| v.as_str()) {
                    combatlog_category = Some(c.to_owned());
                }
                if let Some(v) = rec.get("dps").and_then(|v| v.as_f64()) {
                    combatlog_dps = Some(v);
                }
                if let Some(v) = rec
                    .get("total_done")
                    .or_else(|| rec.get("total_dmg"))
                    .and_then(|v| v.as_f64())
                {
                    combatlog_total_dmg = Some(v);
                }
                if let Some(v) = rec.get("crit_pct").and_then(|v| v.as_f64()) {
                    combatlog_crit_pct = Some(v);
                }
                if let Some(v) = rec.get("interrupts_done").and_then(|v| v.as_u64()) {
                    combatlog_interrupts = Some(v as u32);
                }
                if let Some(arr) = rec.get("spells_done").and_then(|v| v.as_array()) {
                    combatlog_spells = arr
                        .iter()
                        .map(|s| {
                            (
                                s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                                s.get("damage").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                s.get("hits").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                            )
                        })
                        .collect();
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

    dispatch_events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut idle_gaps = 0u32;
    let mut max_idle_gap_s = 0.0_f64;
    for pair in dispatch_events.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        if gap > IDLE_THRESHOLD_S {
            idle_gaps += 1;
        }
        if gap > max_idle_gap_s {
            max_idle_gap_s = gap;
        }
    }

    // Phase 13：估算有效施放（過濾同鍵單個 GCD 內重送與 <0.75s 過快連按）
    let gcd_s = gcd_for_class_spec(&class_name, &spec_name);
    let mut last_by_key: BTreeMap<String, f64> = BTreeMap::new();
    let mut last_any: Option<f64> = None;
    let mut effective_by_key: BTreeMap<String, u32> = BTreeMap::new();
    let mut effective_casts = 0u64;
    for (t, key) in &dispatch_events {
        if let Some(prev) = last_by_key.get(key) {
            if t - prev < gcd_s * 0.9 {
                continue;
            }
        }
        if let Some(prev_any) = last_any {
            if t - prev_any < MIN_GCD_S {
                continue;
            }
        }
        effective_casts += 1;
        *effective_by_key.entry(key.clone()).or_insert(0) += 1;
        last_by_key.insert(key.clone(), *t);
        last_any = Some(*t);
    }

    let mut spam_keys: Vec<(String, u32)> = per_key_map
        .iter()
        .filter_map(|(k, sent)| {
            let eff = effective_by_key.get(k).copied().unwrap_or(0);
            let extra = sent.saturating_sub(eff);
            if extra >= 3 {
                Some((k.clone(), extra))
            } else {
                None
            }
        })
        .collect();
    spam_keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let total_dispatches = dispatch_events.len() as u64;
    let apm = if max_t > 0.5 {
        (total_dispatches as f64) * 60.0 / max_t
    } else {
        0.0
    };
    let casts_per_min = if max_t >= 5.0 {
        (effective_casts as f64) * 60.0 / max_t
    } else {
        0.0
    };
    let utilization_pct = if max_t > 0.5 {
        ((effective_casts as f64) * gcd_s / max_t * 100.0).min(100.0)
    } else {
        0.0
    };

    // 產生白話優化建議
    let mut suggestions = Vec::new();
    for (k, extra) in spam_keys.iter().take(3) {
        suggestions.push(format!(
            "鍵 [{}] 在同一個 GCD 內多按了 {} 次：建議檢查該節點的防連發冷卻或亮燈條件。",
            k, extra
        ));
    }
    if idle_gaps >= 3 || max_idle_gap_s >= 4.0 {
        suggestions.push(format!(
            "偵測到 {} 次空轉停頓（最長 {:.1}s）：可能等資源過久或主資源門檻偏高。",
            idle_gaps, max_idle_gap_s
        ));
    }
    if ack_err > 0 {
        suggestions.push(format!(
            "ESP32 回報 {} 次錯誤（如 busy）：若次數偏高可適度拉高節點最小延遲。",
            ack_err
        ));
    }
    if suggestions.is_empty() && max_t >= 5.0 && utilization_pct >= 80.0 {
        suggestions.push("輸出節奏相當流暢：GCD 利用率高、無明顯重按浪費與卡頓！".to_owned());
    }

    let mut per_key: Vec<(String, u32)> = per_key_map.into_iter().collect();
    per_key.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let class_name_raw = class_name.clone();
    let spec_name_raw = spec_name.clone();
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
        gcd_s,
        effective_casts,
        casts_per_min,
        utilization_pct,
        spam_keys,
        combatlog_dps,
        combatlog_total_dmg,
        combatlog_crit_pct,
        combatlog_interrupts,
        combatlog_spells,
        suggestions,
        error: None,
        class_id: if class_id.is_empty() { class_name_raw } else { class_id },
        spec_id: if spec_id.is_empty() { spec_name_raw } else { spec_id },
        skill_names,
        effective_by_key,
        motion_frames,
        damage,
        combatlog_category,
    }
}

fn short_num(v: f64) -> String {
    if v >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if v >= 1_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else {
        format!("{:.0}", v)
    }
}

/// 產出供 ESP32 LCD 全螢幕 4 格結算推播的中文項目與精簡 ASCII 備援文字
pub fn build_lcd_summary_items(r: &CombatReportSummary) -> (Vec<(String, &'static str)>, Vec<String>) {
    let mut zh: Vec<(String, &'static str)> = Vec::new();
    let mut ascii: Vec<String> = Vec::new();

    // 沒有 /combatlog 時，改用插件傷害結算色條的 DPS 與總傷
    let strip = r.damage.as_ref().filter(|d| d.readable);
    let dps_src = r
        .combatlog_dps
        .filter(|&v| v > 0.0)
        .or_else(|| strip.and_then(|d| d.dps));
    let total_src = r
        .combatlog_total_dmg
        .filter(|&v| v > 0.0)
        .or_else(|| strip.map(|d| d.total).filter(|&v| v > 0.0));
    if let Some(dps) = dps_src.filter(|&v| v > 0.0) {
        let s = short_num(dps);
        zh.push((format!("秒傷 {}", s), "#22C55E"));
        ascii.push(format!("DPS:{}", s));
    }
    if let Some(tot) = total_src {
        let s = short_num(tot);
        zh.push((format!("總傷 {}", s), "#38BDF8"));
        ascii.push(format!("TOT:{}", s));
    }
    if let Some(crit) = r.combatlog_crit_pct {
        zh.push((format!("爆擊 {:.0}%", crit), "#FACC15"));
        ascii.push(format!("CRT:{:.0}%", crit));
    }
    if let Some(intr) = r.combatlog_interrupts {
        zh.push((format!("斷法 {}", intr), "#2DD4BF"));
        ascii.push(format!("INT:{}", intr));
    }

    // 若無 combatlog 傷害段，自動改推深度效率指標（利用率／有效施放／APM／空窗）
    if zh.is_empty() {
        zh.push((format!("利用 {:.0}%", r.utilization_pct), "#22C55E"));
        ascii.push(format!("UTL:{:.0}%", r.utilization_pct));
        zh.push((format!("施放 {}", r.effective_casts), "#38BDF8"));
        ascii.push(format!("CST:{}", r.effective_casts));
        zh.push((format!("APM {:.0}", r.apm), "#FACC15"));
        ascii.push(format!("APM:{:.0}", r.apm));
        zh.push((format!("空窗 {}", r.idle_gaps), "#F472B6"));
        ascii.push(format!("GAP:{}", r.idle_gaps));
    }

    zh.truncate(4);
    ascii.truncate(4);
    (zh, ascii)
}

/// 產生可一鍵複製的繁體中文戰鬥報告文字摘要
/// 傷害結算的白話段落（對齊 Python `combat_efficiency.damage_breakdown` + `format_damage`）：
/// 技能名稱查內嵌的 12.1 資料，對到快捷列鍵位時附上鍵號與每次施放平均傷害；查不到名稱時顯示 ID
/// 這場對到鍵位的傷害：(鍵, 傷害, 施放次數)。
/// 有插件結算用結算（次數取估算有效施放）；沒有就用 /combatlog 的技能傷害（次數取命中數）。
pub fn damage_by_key(r: &CombatReportSummary) -> Vec<(String, f64, u32)> {
    const KEYS: &str = "1234567890";
    let mut key_of: BTreeMap<String, String> = BTreeMap::new();
    for (k, nm) in &r.skill_names {
        key_of.entry(crate::class_logic::base_name(nm)).or_insert_with(|| k.clone());
    }
    let mut out = Vec::new();
    if let Some(d) = r.damage.as_ref().filter(|d| d.readable && d.total > 0.0) {
        let names = crate::class_logic::spell_names(&r.class_id);
        for (id, amount) in &d.spells {
            let Some(name) = names.get(&i64::from(*id)) else { continue };
            if let Some(k) = key_of.get(name).filter(|k| k.len() == 1 && KEYS.contains(k.as_str())) {
                if *amount > 0.0 {
                    out.push((k.clone(), *amount, r.effective_by_key.get(k).copied().unwrap_or(0)));
                }
            }
        }
    } else if r.combatlog_total_dmg.is_some_and(|v| v > 0.0) {
        for (name, dmg, hits) in &r.combatlog_spells {
            let base = name.split('（').next().unwrap_or("").trim();
            if let Some(k) = key_of.get(base).filter(|k| k.len() == 1 && KEYS.contains(k.as_str())) {
                if *dmg > 0.0 {
                    out.push((k.clone(), *dmg, (*hits).max(1)));
                }
            }
        }
    }
    out
}

pub fn format_damage_lines(r: &CombatReportSummary) -> Vec<String> {
    let Some(d) = r.damage.as_ref() else {
        return Vec::new();
    };
    let names = crate::class_logic::spell_names(&r.class_id);
    let mut key_of: BTreeMap<String, String> = BTreeMap::new();
    for (k, nm) in &r.skill_names {
        key_of.entry(crate::class_logic::base_name(nm)).or_insert_with(|| k.clone());
    }
    let mut lines = vec!["【實際傷害】（遊戲內建傷害統計，脫戰後結算）".to_owned()];
    if !d.readable {
        lines.push("  這場結算讀不到（遊戲把數值設成秘密值）；之後改用戰鬥紀錄檔 /combatlog。".to_owned());
        return lines;
    }
    let dps = d
        .dps
        .map(|v| format!("｜DPS {}", short_num(v)))
        .unwrap_or_default();
    lines.push(format!(
        "  總傷害 {}｜戰鬥 {:.1} 秒{}",
        short_num(d.total),
        d.duration_s,
        dps
    ));
    let mut unmatched = false;
    for (i, (id, amount)) in d.spells.iter().enumerate() {
        let name = names.get(&i64::from(*id)).cloned().unwrap_or_else(|| format!("技能 #{id}"));
        let key = key_of.get(&name);
        unmatched |= key.is_none();
        if i >= 8 {
            continue;
        }
        let share = if d.total > 0.0 { amount / d.total * 100.0 } else { 0.0 };
        let key_txt = key.map(|k| format!("鍵{k} ")).unwrap_or_default();
        let per = key
            .and_then(|k| r.effective_by_key.get(k))
            .filter(|c| **c > 0)
            .map(|c| format!("，每次約 {}", short_num(amount / *c as f64)))
            .unwrap_or_default();
        lines.push(format!("   · {key_txt}{name}：{}（{share:.0}%{per}）", short_num(*amount)));
    }
    if unmatched {
        lines.push("  沒有對到鍵位的多半是寵物、觸發效果或被動傷害。".to_owned());
    }
    lines
}

pub fn format_report_text(r: &CombatReportSummary) -> String {
    let mut lines = vec![
        format!("=== 戰鬥報告：{} ===", r.file_name),
        format!("職業／專精：{}", r.class_spec_zh()),
        format!(
            "時長：{:.1} 秒｜總送鍵：{} 次｜有效施放：{} 次｜利用率：{:.1}%｜APM：{:.1}",
            r.duration_s, r.total_dispatches, r.effective_casts, r.utilization_pct, r.apm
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
    lines.extend(format_damage_lines(r));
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
        assert_eq!(rep.effective_casts, 3);
        assert!(rep.utilization_pct > 30.0);
    }

    #[test]
    fn efficiency_detects_gcd_spam_and_builds_lcd_summary() {
        let sample = r#"
{"type":"meta","class":"rogue","spec":"outlaw","t":0.0}
{"type":"dispatch","t":1.0,"key":"1","queued":true}
{"type":"dispatch","t":1.1,"key":"1","queued":true}
{"type":"dispatch","t":1.2,"key":"1","queued":true}
{"type":"dispatch","t":1.3,"key":"1","queued":true}
{"type":"dispatch","t":2.2,"key":"2","queued":true}
{"type":"combatlog","dps":125400.0,"total_done":1254000.0,"crit_pct":38.2,"interrupts_done":2}
{"type":"end","t":10.0}
"#;
        let rep = analyze_jsonl_text(sample);
        assert!((rep.gcd_s - 1.0).abs() < 0.01);
        assert_eq!(rep.effective_casts, 2);
        assert_eq!(rep.spam_keys, vec![("1".to_owned(), 3)]);
        assert!(!rep.suggestions.is_empty());

        let (zh, ascii) = build_lcd_summary_items(&rep);
        assert_eq!(zh.len(), 4);
        assert!(zh[0].0.contains("125.4K"));
        assert_eq!(ascii[0], "DPS:125.4K");
    }
}
