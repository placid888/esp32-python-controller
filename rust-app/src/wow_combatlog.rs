//! 魔獸世界 `Logs\WoWCombatLog-*.txt` 原生高速解析器（Phase 16）。
//!
//! 設計原則：
//! - 唯讀讀取檔案尾端最多 4MB，即使數百 MB 的長副本紀錄檔也能毫秒級解析，絕不卡 UI。
//! - 自動依時間空窗（> 15 秒）切分並萃取「最後一場有效戰鬥」的真實總傷害、DPS、爆擊率、斷法次數與前 4 名技能。
//! - 壞行自動略過，絕不崩潰、不修改原始紀錄檔。

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_TAIL_BYTES: u64 = 4 * 1024 * 1024; // 最多讀取檔案尾端 4MB
const FIGHT_GAP_SECONDS: f64 = 15.0;

#[derive(Debug, Clone, Default)]
pub struct WowCombatLogSummary {
    pub file_name: String,
    pub player_name: String,
    pub duration_s: f64,
    pub total_damage: f64,
    pub dps: f64,
    pub total_hits: u64,
    pub crit_hits: u64,
    pub crit_pct: f64,
    pub interrupts_done: u32,
    pub in_dodge: u32,
    pub in_parry: u32,
    pub in_block: u32,
    pub out_miss: u32,
    pub top_spells: Vec<(String, f64, u32)>, // (技能名稱, 總傷害, 命中次數)
    pub error: Option<String>,
}

/// 掃描常見魔獸世界安裝路徑的 `_retail_\Logs\WoWCombatLog-*.txt`（依修改時間由新到舊）
pub fn find_latest_combatlog_file() -> Option<PathBuf> {
    let candidates = crate::wow_paths::flavor_paths(&["_retail_"], &["Logs"]);
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for dir in &candidates {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let is_log = p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("WoWCombatLog") && n.ends_with(".txt"))
                    .unwrap_or(false);
            if !is_log {
                continue;
            }
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if best.as_ref().map(|(bt, _)| mtime > *bt).unwrap_or(true) {
                best = Some((mtime, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// 讀取指定 `WoWCombatLog` 檔案尾端最多 4MB 並分析最新一場戰鬥
pub fn analyze_combatlog_file(path: &Path) -> WowCombatLogSummary {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("WoWCombatLog.txt")
        .to_owned();

    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(err) => {
            return WowCombatLogSummary {
                file_name,
                error: Some(format!("無法開啟 WoWCombatLog：{}", err)),
                ..Default::default()
            };
        }
    };

    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len > MAX_TAIL_BYTES {
        let _ = file.seek(SeekFrom::Start(len - MAX_TAIL_BYTES));
    }
    let mut buf = Vec::new();
    if let Err(err) = file.read_to_end(&mut buf) {
        return WowCombatLogSummary {
            file_name,
            error: Some(format!("讀取 WoWCombatLog 失敗：{}", err)),
            ..Default::default()
        };
    }

    let text = String::from_utf8_lossy(&buf);
    // 若是從檔案中段切入，略過第一行可能不完整的殘行
    let slice = if len > MAX_TAIL_BYTES {
        text.split_once('\n').map(|(_, rest)| rest).unwrap_or(&text)
    } else {
        &text
    };
    let mut sum = analyze_combatlog_text(slice);
    sum.file_name = file_name;
    sum
}

/// 解析時間戳 `M/D HH:MM:SS.mmm`（或 `M/D/YYYY HH:MM:SS.mmm-offset`）為當天秒數
fn parse_timestamp_sec(prefix: &str) -> Option<f64> {
    let time_part = prefix.split_whitespace().nth(1)?;
    // 移除可能的時區後綴（如 -08:00 或 +08:00）
    let clean = time_part
        .split(['+', '-'])
        .next()
        .unwrap_or(time_part);
    let mut parts = clean.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// 支援雙引號欄位的輕量 CSV 切割器（魔獸技能名與角色名常含逗號與引號）
pub(crate) fn split_csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(cur.trim().to_owned());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() || line.ends_with(',') {
        out.push(cur.trim().to_owned());
    }
    out
}

/// 單筆解析後的玩家事件
struct ParsedEvent {
    ts: f64,
    source_name: String,
    dest_name: String,
    spell_name: String,
    damage: f64,
    is_crit: bool,
    is_interrupt: bool,
    in_dodge: bool,
    in_parry: bool,
    in_block: bool,
    out_miss: bool,
}

/// 純文字解析 `WoWCombatLog` 並萃取最後一場戰鬥摘要（便於單元測試與實機共用）
pub fn analyze_combatlog_text(text: &str) -> WowCombatLogSummary {
    let mut events: Vec<ParsedEvent> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // 魔獸格式：`<timestamp>  <EVENT_NAME>,<fields...>`（時間戳與事件之間有兩個空白）
        let Some((ts_part, rest)) = trimmed.split_once("  ") else {
            continue;
        };
        let Some(ts) = parse_timestamp_sec(ts_part) else {
            continue;
        };
        let fields = split_csv_fields(rest);
        if fields.len() < 12 {
            continue;
        }
        let ev = fields[0].as_str();
        let src_guid = fields[1].as_str();
        let dst_guid = fields.get(5).map(|s| s.as_str()).unwrap_or("");
        let is_src_player = src_guid.starts_with("Player-") || src_guid.starts_with("Pet-");
        let is_dst_player = dst_guid.starts_with("Player-");
        if !is_src_player && !is_dst_player {
            continue;
        }
        let src_name = fields[2].clone();
        let dst_name = fields.get(6).cloned().unwrap_or_default();

        match ev {
            "SPELL_DAMAGE" | "SPELL_PERIODIC_DAMAGE" | "RANGE_DAMAGE" if is_src_player => {
                // 標準格式：spellName 在 index 10；先進日誌含 16 個前綴欄位，傷害數值位在尾端倒數區間
                let spell_name = fields.get(10).cloned().unwrap_or_else(|| "技能".to_owned());
                if let Some((dmg, crit)) = damage_of(&fields, 12) {
                    events.push(ParsedEvent {
                        ts,
                        source_name: src_name,
                        dest_name: dst_name,
                        spell_name,
                        damage: dmg,
                        is_crit: crit,
                        is_interrupt: false,
                        in_dodge: false,
                        in_parry: false,
                        in_block: false,
                        out_miss: false,
                    });
                }
            }
            "SWING_DAMAGE" if is_src_player => {
                if let Some((dmg, crit)) = damage_of(&fields, 9) {
                    events.push(ParsedEvent {
                        ts,
                        source_name: src_name,
                        dest_name: dst_name,
                        spell_name: "普通攻擊".to_owned(),
                        damage: dmg,
                        is_crit: crit,
                        is_interrupt: false,
                        in_dodge: false,
                        in_parry: false,
                        in_block: false,
                        out_miss: false,
                    });
                }
            }
            "SPELL_INTERRUPT" if is_src_player => {
                events.push(ParsedEvent {
                    ts,
                    source_name: src_name,
                    dest_name: dst_name,
                    spell_name: String::new(),
                    damage: 0.0,
                    is_crit: false,
                    is_interrupt: true,
                    in_dodge: false,
                    in_parry: false,
                    in_block: false,
                    out_miss: false,
                });
            }
            "SWING_MISSED" | "SPELL_MISSED" | "RANGE_MISSED" => {
                let min_idx = if ev == "SWING_MISSED" { 9 } else { 12 };
                let miss_type = fields
                    .iter()
                    .skip(min_idx)
                    .find(|f| {
                        matches!(
                            f.as_str(),
                            "DODGE" | "PARRY" | "BLOCK" | "MISS" | "IMMUNE" | "EVADE" | "RESIST"
                        )
                    })
                    .map(|s| s.as_str())
                    .unwrap_or("");
                if is_dst_player && matches!(miss_type, "DODGE" | "PARRY" | "BLOCK") {
                    events.push(ParsedEvent {
                        ts,
                        source_name: src_name,
                        dest_name: dst_name,
                        spell_name: String::new(),
                        damage: 0.0,
                        is_crit: false,
                        is_interrupt: false,
                        in_dodge: miss_type == "DODGE",
                        in_parry: miss_type == "PARRY",
                        in_block: miss_type == "BLOCK",
                        out_miss: false,
                    });
                } else if is_src_player && miss_type == "MISS" {
                    events.push(ParsedEvent {
                        ts,
                        source_name: src_name,
                        dest_name: dst_name,
                        spell_name: String::new(),
                        damage: 0.0,
                        is_crit: false,
                        is_interrupt: false,
                        in_dodge: false,
                        in_parry: false,
                        in_block: false,
                        out_miss: true,
                    });
                }
            }
            _ => {}
        }
    }

    if events.is_empty() {
        return WowCombatLogSummary {
            error: Some("紀錄尾端未找到任何玩家傷害事件（請確認遊戲內已開啟 /combatlog）".to_owned()),
            ..Default::default()
        };
    }

    // 從尾端往前找出最後一場戰鬥的起始位置（超過 15 秒空窗視為上一場）
    let mut start_idx = events.len() - 1;
    while start_idx > 0 {
        let gap = events[start_idx].ts - events[start_idx - 1].ts;
        if gap > FIGHT_GAP_SECONDS || gap < -60.0 {
            break;
        }
        start_idx -= 1;
    }
    let slice = &events[start_idx..];

    // 選出傷害貢獻最多的 Player 名稱作為主玩家（排除他人干擾）
    let mut dmg_by_player: BTreeMap<String, f64> = BTreeMap::new();
    for ev in slice {
        if ev.damage > 0.0 {
            *dmg_by_player.entry(ev.source_name.clone()).or_insert(0.0) += ev.damage;
        }
    }
    let main_player = dmg_by_player
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n)
        .unwrap_or_default();

    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    let mut total_damage = 0.0_f64;
    let mut total_hits = 0u64;
    let mut crit_hits = 0u64;
    let mut interrupts_done = 0u32;
    let mut in_dodge = 0u32;
    let mut in_parry = 0u32;
    let mut in_block = 0u32;
    let mut out_miss = 0u32;
    let mut spells: BTreeMap<String, (f64, u32)> = BTreeMap::new();

    for ev in slice {
        if ev.in_dodge || ev.in_parry || ev.in_block {
            if !main_player.is_empty() && ev.dest_name != main_player {
                continue;
            }
            if ev.in_dodge {
                in_dodge += 1;
            }
            if ev.in_parry {
                in_parry += 1;
            }
            if ev.in_block {
                in_block += 1;
            }
            continue;
        }
        if !main_player.is_empty() && ev.source_name != main_player {
            continue;
        }
        if ev.ts < t_min {
            t_min = ev.ts;
        }
        if ev.ts > t_max {
            t_max = ev.ts;
        }
        if ev.is_interrupt {
            interrupts_done += 1;
            continue;
        }
        if ev.out_miss {
            out_miss += 1;
            continue;
        }
        if ev.damage > 0.0 {
            total_damage += ev.damage;
            total_hits += 1;
            if ev.is_crit {
                crit_hits += 1;
            }
            let entry = spells.entry(ev.spell_name.clone()).or_insert((0.0, 0));
            entry.0 += ev.damage;
            entry.1 += 1;
        }
    }

    let duration_s = (t_max - t_min).max(1.0);
    let dps = total_damage / duration_s;
    let crit_pct = if total_hits > 0 {
        (crit_hits as f64) * 100.0 / (total_hits as f64)
    } else {
        0.0
    };

    let mut top_spells: Vec<(String, f64, u32)> = spells
        .into_iter()
        .map(|(n, (d, c))| (n, d, c))
        .collect();
    top_spells.sort_by(|a, b| b.1.total_cmp(&a.1));
    top_spells.truncate(4);

    WowCombatLogSummary {
        file_name: String::new(),
        player_name: main_player,
        duration_s,
        total_damage,
        dps,
        total_hits,
        crit_hits,
        crit_pct,
        interrupts_done,
        in_dodge,
        in_parry,
        in_block,
        out_miss,
        top_spells,
        error: None,
    }
}

/// 傷害與是不是暴擊。`start` 是傷害欄位開始的地方（普通攻擊 9、技能 12）
///
/// 開了進階紀錄時，那裡會先接 19 欄角色狀態，再來才是 `傷害, 減免前, 溢出, 屬性, 抵抗, 格擋, 吸收, 暴擊, …`；
/// 舊格式沒有「減免前」那一欄。
pub(crate) fn damage_of(fields: &[String], start: usize) -> Option<(f64, bool)> {
    let unit = |s: &String| s.contains('-') && s.parse::<f64>().is_err() || s.len() == 16 && s.bytes().all(|b| b == b'0');
    let more = fields.get(start).is_some_and(unit);
    let at = if more { start + 19 } else { start };
    let amount = fields.get(at)?.parse::<f64>().ok().filter(|v| *v >= 0.0)?;
    let is = |i: usize| fields.get(at + i).is_some_and(|x| x == "1");
    Some((amount, is(7) || !more && is(6)))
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

/// 產出供 ESP32 LCD 全螢幕 4 格推播的中文項目與 ASCII 備援行
#[allow(dead_code)]
pub fn build_lcd_items_from_combatlog(
    sum: &WowCombatLogSummary,
) -> (Vec<(String, &'static str)>, Vec<String>) {
    let dps_s = short_num(sum.dps);
    let tot_s = short_num(sum.total_damage);
    let zh = vec![
        (format!("秒傷 {}", dps_s), "#22C55E"),
        (format!("總傷 {}", tot_s), "#38BDF8"),
        (format!("爆擊 {:.0}%", sum.crit_pct), "#FACC15"),
        (format!("斷法 {}", sum.interrupts_done), "#2DD4BF"),
    ];
    let ascii = vec![
        format!("DPS:{}", dps_s),
        format!("TOT:{}", tot_s),
        format!("CRT:{:.0}%", sum.crit_pct),
        format!("INT:{}", sum.interrupts_done),
    ];
    (zh, ascii)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_latest_fight_damage_crit_and_interrupt() {
        let sample = r#"
12/12 10:00:00.000  SPELL_DAMAGE,Player-1-AAA,"小獵人",0x511,0x0,Creature-0-1,"舊怪",0x10a48,0x0,193455,"眼鏡蛇射擊",0x1,5000,0,1,0,0,0,nil,nil,nil,nil
12/12 10:01:00.000  SPELL_DAMAGE,Player-1-AAA,"小獵人",0x511,0x0,Creature-0-2,"木樁",0x10a48,0x0,34026,"擊殺命令",0x1,40000,0,1,0,0,0,1,nil,nil,nil
12/12 10:01:02.000  SPELL_DAMAGE,Player-1-AAA,"小獵人",0x511,0x0,Creature-0-2,"木樁",0x10a48,0x0,193455,"眼鏡蛇射擊",0x1,20000,0,1,0,0,0,nil,nil,nil,nil
12/12 10:01:04.000  SPELL_INTERRUPT,Player-1-AAA,"小獵人",0x511,0x0,Creature-0-2,"木樁",0x10a48,0x0,147362,"反制射擊",0x1,12345,"火球術",0x4
"#;
        let rep = analyze_combatlog_text(sample);
        assert!(rep.error.is_none());
        assert_eq!(rep.player_name, "小獵人");
        assert!((rep.total_damage - 60000.0).abs() < 1.0);
        assert!((rep.duration_s - 4.0).abs() < 0.01);
        assert!((rep.dps - 15000.0).abs() < 1.0);
        assert!((rep.crit_pct - 50.0).abs() < 0.1);
        assert_eq!(rep.interrupts_done, 1);
        assert_eq!(rep.top_spells[0].0, "擊殺命令");
    }

    #[test]
    fn reads_the_advanced_layout() {
        let info = |g: &str| format!("{g},0000000000000000,50,100,{}", vec!["0"; 15].join(","));
        let who = r#"Player-1-AAA,"測試角色",0x511,0x0,Creature-0-2,"木樁",0x10a48,0x0"#;
        let text = format!(
            "12/25/2026 10:00:00.0000  SPELL_DAMAGE,{who},99,\"剔骨\",0x1,{},59,84,-1,1,0,0,0,1,nil,nil,ST\n12/25/2026 10:00:02.0000  SWING_DAMAGE,{who},{},6,7,-1,1,0,0,0,nil,nil,nil\n",
            info("Creature-0-2"),
            info("Player-1-AAA"),
        );
        let r = analyze_combatlog_text(&text);
        assert_eq!((r.total_damage, r.total_hits, r.crit_hits), (65.0, 2, 1));
    }
}
