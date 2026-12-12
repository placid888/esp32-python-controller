//! 技能計算（1:1 移植 Python `skill_calc.py`）：不需要真實傷害，依遊戲資料（施法類型／讀條／冷卻／DB2 傷害係數）
//! 估每個鍵的價值，算出站樁、高機動、練等快殺、精英長戰四種情境的建議順序，並可一鍵套用／還原上一套。

use crate::class_logic::{self, base_name, get_spec_logic, py_str, truthy, Ctx, Item};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const SCENARIOS: [(&str, &str, &str); 4] = [
    ("stationary", "站樁打王／木樁", "讀條都放得完，維持目前攻略順序"),
    ("mobile", "高機動（類 PvP、一直移動）", "站著先讀條、移動改放瞬發；太長的讀條排最後"),
    ("quick", "練等快殺（一兩招就死）", "持續傷害來不及跳完：DoT 往後排"),
    ("elite", "精英／王長戰", "維持攻略順序，持續傷害與大招照常"),
];
pub const NORMAL_CHOICES: [&str; 3] = ["stationary", "mobile", "quick"];
pub const DEFAULT_STAND_S: f64 = 2.0;
const MOBILE_DROP_FACTOR: f64 = 0.3;
const WEIGHT_CLAMP: (f64, f64) = (0.25, 4.0);
const DOT_NAMES: [&str; 14] = [
    "痛苦", "腐蝕術", "獻祭", "月火術", "日炎術", "烈焰震擊", "掃擊", "撕扯", "疫病爆發", "吸血之觸", "暗言術：痛", "割裂", "絞喉",
    "蝕魂術",
];

pub fn scenario_label(id: &str) -> String {
    SCENARIOS.iter().find(|s| s.0 == id).map(|s| s.1.to_owned()).unwrap_or_else(|| id.to_owned())
}

pub fn scenario_desc(id: &str) -> &'static str {
    SCENARIOS.iter().find(|s| s.0 == id).map(|s| s.2).unwrap_or("")
}

/// Python `round(x, 2)`
fn round2(x: f64) -> f64 {
    format!("{x:.2}").parse().unwrap_or(x)
}

/// 平均站 `stand_s` 秒就要移動時，這個技能平均能打出幾成
pub fn completion_factor(kind: &str, cast_s: f64, channel_s: f64, stand_s: f64) -> f64 {
    if stand_s <= 0.0 {
        return 1.0;
    }
    if kind == "cast" && cast_s > 0.0 {
        return (-cast_s / stand_s).exp();
    }
    if kind == "channel" && channel_s > 0.0 {
        return (stand_s / channel_s * (1.0 - (-channel_s / stand_s).exp())).min(1.0);
    }
    1.0
}

#[derive(Debug, Clone)]
pub struct KeyRow {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub cast: f64,
    pub channel: f64,
    pub coef: f64,
    pub coef_src: String,
    pub cd: f64,
    pub charges: i64,
    pub proc_instant: bool,
    pub dot: bool,
    pub utility: bool,
    pub weight: f64,
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

/// 各鍵資料（目前鍵位 1~0）；`avg_dmg` 有實測每次施放平均傷害時優先取代 DB2 係數
pub fn key_table(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str, avg_dmg: Option<&BTreeMap<String, f64>>) -> Vec<KeyRow> {
    let d = ctx.data;
    let kinds = class_logic::cast_kinds(ctx, class_id, spec_id, level, version);
    let ids = class_logic::talent_spell_ids(d, class_id, spec_id);
    let defn = get_spec_logic(ctx, class_id, spec_id, level);
    let knobs = class_logic::validate_knobs_with(&defn, None);
    let rules = class_logic::build_slot_rules(ctx, class_id, spec_id, level, Some(&knobs), version);
    let mut utility: HashSet<String> = defn
        .utility_keys
        .iter()
        .filter(|n| !(!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())))
        .map(|n| base_name(n))
        .collect();
    utility.extend(defn.heal_keys.iter().map(|n| base_name(n)));
    for h in class_logic::utility_hotkeys(d, class_id, spec_id) {
        if truthy(h.get("utility")) {
            utility.insert(py_str(&h["name"]));
        }
    }

    let mut rows: Vec<KeyRow> = Vec::new();
    for slot in class_logic::build_spec_slots(ctx, class_id, spec_id, level, version, true, None) {
        let name = py_str(&slot["name"]);
        let k = py_str(&slot["key"]);
        let empty = Item::new();
        let info = kinds.iter().find(|(n, _)| *n == name).map(|(_, i)| i).unwrap_or(&empty);
        let sid = ids.get(&name).filter(|v| truthy(Some(v)));
        let cd = sid.and_then(|s| d.spell_cooldowns.get(&py_str(s)));
        let slot_no = if k == "0" { 10 } else { k.parse::<i64>().unwrap_or(0) };
        let rule = rules.get(&slot_no);
        let tpl = defn.slot_templates.iter().find(|(kk, _)| base_name(kk) == name).map(|(_, v)| v);
        let mut coef = num(info.get("coef"));
        if tpl.is_some_and(|t| t.values().any(|v| v.as_str() == Some("@finisher_cp"))) {
            coef *= knobs.get("finisher_cp").and_then(Value::as_f64).unwrap_or(5.0);
        }
        let disabled = rule.and_then(|r| r.get("enabled")) == Some(&json!(false));
        rows.push(KeyRow {
            key: k.clone(),
            name: name.clone(),
            kind: info.get("kind").and_then(Value::as_str).unwrap_or("instant").to_owned(),
            cast: num(info.get("cast")),
            channel: num(info.get("channel")),
            coef,
            coef_src: info.get("src").and_then(Value::as_str).unwrap_or("none").to_owned(),
            cd: cd.map(|c| c.0).unwrap_or(0.0),
            charges: cd.map(|c| c.1).unwrap_or(1),
            proc_instant: rule.is_some_and(|r| truthy(r.get("requireGlow"))),
            dot: DOT_NAMES.contains(&name.as_str()),
            utility: utility.contains(&name) || (disabled && "7890".contains(k.as_str()) && !k.is_empty()),
            weight: 0.0,
        });
    }
    if let Some(avg) = avg_dmg {
        for r in rows.iter_mut() {
            if let Some(v) = avg.get(&r.key).filter(|v| **v > 0.0) {
                if !r.utility {
                    r.coef = *v;
                    r.coef_src = "real_dmg".into();
                }
            }
        }
    }
    let mut vals: Vec<f64> = rows.iter().filter(|r| r.coef > 0.0 && !r.utility).map(|r| r.coef).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let med = match vals.len() {
        0 => 0.0,
        n if n % 2 == 1 => vals[n / 2],
        n => (vals[n / 2 - 1] + vals[n / 2]) / 2.0,
    };
    for r in rows.iter_mut() {
        r.weight = if r.utility {
            0.0
        } else if r.coef > 0.0 && med > 0.0 {
            round2((r.coef / med).clamp(WEIGHT_CLAMP.0, WEIGHT_CLAMP.1))
        } else {
            1.0
        };
    }
    rows
}

#[derive(Debug, Clone)]
pub struct Recommendation {
    pub scenario: String,
    pub order: Vec<String>,
    pub changes: Vec<String>,
    pub rows: Vec<KeyRow>,
    pub factors: BTreeMap<String, f64>,
    #[allow(dead_code)]
    pub stand_s: f64,
}

impl Recommendation {
    pub fn row(&self, k: &str) -> Option<&KeyRow> {
        self.rows.iter().find(|r| r.key == k)
    }

    /// 只含輸出技能的順序（畫面顯示用）
    pub fn output_order(&self) -> Vec<String> {
        self.order.iter().filter(|k| self.row(k).is_some_and(|r| !r.utility)).cloned().collect()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn recommend(
    ctx: &Ctx,
    class_id: &str,
    spec_id: &str,
    scenario: &str,
    level: i64,
    version: &str,
    stand_s: f64,
    current: Option<&[String]>,
    avg_dmg: Option<&BTreeMap<String, f64>>,
) -> Recommendation {
    let rows = key_table(ctx, class_id, spec_id, level, version, avg_dmg);
    let has = |k: &str| rows.iter().any(|r| r.key == k);
    let row = |k: &str| rows.iter().find(|r| r.key == k);
    let default_cur: Vec<String> = "1234567890".chars().map(|c| c.to_string()).collect();
    let mut base: Vec<String> = current.unwrap_or(&default_cur).iter().filter(|k| has(k)).cloned().collect();
    for k in default_cur.iter() {
        if has(k) && !base.contains(k) {
            base.push(k.clone());
        }
    }
    let output: Vec<String> = base.iter().filter(|k| row(k).is_some_and(|r| !r.utility)).cloned().collect();
    let tail: Vec<String> = base.iter().filter(|k| row(k).is_some_and(|r| r.utility)).cloned().collect();
    let mut changes: Vec<String> = Vec::new();
    let mut factors: BTreeMap<String, f64> = rows.iter().map(|r| (r.key.clone(), 1.0)).collect();
    let mut order: Vec<String>;
    match scenario {
        "mobile" => {
            for k in &output {
                let r = row(k).expect("output 內的鍵一定在 rows");
                if !r.proc_instant {
                    factors.insert(k.clone(), round2(completion_factor(&r.kind, r.cast, r.channel, stand_s)));
                }
            }
            let late: Vec<String> = output.iter().filter(|k| factors[*k] < MOBILE_DROP_FACTOR).cloned().collect();
            order = output.iter().filter(|k| !late.contains(k)).cloned().collect();
            order.extend(late.iter().cloned());
            let casts: Vec<&String> = output
                .iter()
                .filter(|k| {
                    let r = row(k).expect("output");
                    r.kind != "instant" && !r.proc_instant && !late.contains(k)
                })
                .collect();
            if !casts.is_empty() {
                let list: Vec<String> = casts.iter().map(|k| format!("鍵{k} {}", row(k).map(|r| r.name.as_str()).unwrap_or(""))).collect();
                changes.push(format!(
                    "讀條／引導技（{}）維持順序：站著時先讀條，移動時「移動中不放」會讓它們熄燈、自動改放瞬發技",
                    list.join("、")
                ));
            }
            for k in &late {
                let r = row(k).expect("late");
                let sec = if r.cast != 0.0 { r.cast } else { r.channel };
                let what = if r.kind == "cast" { "讀條" } else { "引導" };
                changes.push(format!(
                    "鍵 {k} {}（{what} {sec:.1} 秒）：平均站 {stand_s:.1} 秒的環境只有約 {:.0}% 打得完 → 排到最後，有空檔才放",
                    r.name,
                    factors[k] * 100.0
                ));
            }
        }
        "quick" => {
            let dots: Vec<String> = output.iter().filter(|k| row(k).is_some_and(|r| r.dot)).cloned().collect();
            let filler: Vec<String> = match output.last() {
                Some(l) if !row(l).is_some_and(|r| r.dot) => vec![l.clone()],
                _ => Vec::new(),
            };
            order = output.iter().filter(|k| !dots.contains(k) && !filler.contains(k)).cloned().collect();
            order.extend(dots.iter().cloned());
            order.extend(filler);
            for k in &dots {
                changes.push(format!(
                    "鍵 {k} {}（持續傷害）：怪一兩招就死、跳不完 → 排到直接傷害技能後面",
                    row(k).map(|r| r.name.as_str()).unwrap_or("")
                ));
                factors.insert(k.clone(), 0.4);
            }
        }
        _ => order = output.clone(),
    }
    order.extend(tail);
    if order.len() >= output.len() && order[..output.len()] == output[..] && changes.is_empty() {
        changes.push("維持目前順序（這個情境不需要調整）".into());
    }
    Recommendation { scenario: scenario.to_owned(), order, changes, rows, factors, stand_s }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueRow {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub cd: String,
    pub weight: f64,
    pub factor: f64,
    pub value: f64,
    pub note: String,
}

pub fn value_table(r: &Recommendation) -> Vec<ValueRow> {
    r.order
        .iter()
        .filter_map(|k| {
            let row = r.row(k)?;
            let f = r.factors.get(k).copied().unwrap_or(1.0);
            let sec = if row.cast != 0.0 { row.cast } else { row.channel };
            let mut kind = match row.kind.as_str() {
                "cast" => format!("讀條 {sec:.1}s"),
                "channel" => format!("引導 {sec:.1}s"),
                _ => "瞬發".to_owned(),
            };
            if row.proc_instant && row.kind != "instant" {
                kind += "（觸發瞬發）";
            }
            let cd = if row.cd >= 1.0 {
                format!("{:.0}s", row.cd) + &if row.charges > 1 { format!("×{}", row.charges) } else { String::new() }
            } else {
                "—".to_owned()
            };
            let note = if row.utility {
                "保命／斷法／補血（不算輸出）"
            } else if row.coef_src == "none" {
                "估算權重"
            } else {
                ""
            };
            Some(ValueRow {
                key: k.clone(),
                name: row.name.clone(),
                kind,
                cd,
                weight: row.weight,
                factor: f,
                value: round2(row.weight * f),
                note: note.to_owned(),
            })
        })
        .collect()
}

pub fn priority_list(order: &[String]) -> Vec<String> {
    let mut out: Vec<String> = order.iter().map(|k| format!("Skill_{k}")).collect();
    for k in "1234567890".chars() {
        if !order.iter().any(|o| *o == k.to_string()) {
            out.push(format!("Skill_{k}"));
        }
    }
    out
}

// ------------------------------------------------------------------ 一鍵套用／還原

fn store_key(class_id: &str, spec_id: &str) -> String {
    format!("{class_id}.{spec_id}")
}

/// 上次套用的計算紀錄（`global.skill_calc["class.spec"]`）
pub fn last_record(profile: &Value, class_id: &str, spec_id: &str) -> Option<Map<String, Value>> {
    profile["global"]["skill_calc"][store_key(class_id, spec_id).as_str()].as_object().cloned()
}

fn default_boss_priority() -> Map<String, Value> {
    json!({
        "enabled": false, "x": 192, "y": 166, "mode": "color", "r": 255, "g": 0, "b": 255,
        "tolerance": 25, "sample_mode": "3x3", "match_ratio": 0.30,
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct CalcApplyReport {
    pub backup: PathBuf,
    pub pending_error: Option<String>,
    pub pending_ok: bool,
    pub boss_enabled: bool,
}

/// 一鍵套用：先跑職業循環套用（讀條技一律加「移動中不放」），再把平常／王戰順序寫回設定
#[allow(clippy::too_many_arguments)]
pub fn apply_plan(
    ctx: &Ctx,
    config: &Path,
    backup_dir: &Path,
    profile: &str,
    class_id: &str,
    spec_id: &str,
    level: i64,
    normal_scenario: &str,
    stand_s: f64,
    version: &str,
) -> Result<CalcApplyReport, String> {
    let raw: Value = std::fs::read(config)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("讀取設定檔失敗")?;
    let prof = raw["profiles"][profile].clone();
    let mut knobs = class_logic::saved_knobs(ctx, &prof, class_id, spec_id, level);
    if knobs.contains_key("no_cast_while_moving") {
        knobs.insert("no_cast_while_moving".into(), json!(true));
    }
    let res = class_logic::apply_and_sync(ctx, config, backup_dir, profile, class_id, spec_id, level, Some(&knobs), version)?;
    let normal = recommend(ctx, class_id, spec_id, normal_scenario, level, version, stand_s, None, None);
    let elite = recommend(ctx, class_id, spec_id, "elite", level, version, stand_s, None, None);
    let mut boss_enabled = false;
    let backup_txt = res.backup.display().to_string();
    crate::profile_admin::modify_config(config, backup_dir, |root| {
        let prof = root
            .get_mut("profiles")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.get_mut(profile))
            .and_then(Value::as_object_mut)
            .ok_or_else(|| format!("找不到 Profile「{profile}」"))?;
        let spec = prof
            .get_mut("classes")
            .and_then(|c| c.get_mut(class_id))
            .and_then(|c| c.get_mut("specs"))
            .and_then(|s| s.get_mut(spec_id))
            .and_then(Value::as_object_mut)
            .ok_or("找不到目前專精設定")?;
        spec.insert("skill_priority".into(), json!(priority_list(&normal.order)));
        if !prof.get("global").is_some_and(Value::is_object) {
            prof.insert("global".into(), json!({}));
        }
        let global = prof.get_mut("global").and_then(Value::as_object_mut).ok_or("global 格式錯誤")?;
        let mut boss = default_boss_priority();
        if let Some(old) = global.get("boss_priority").and_then(Value::as_object) {
            for (k, v) in old {
                boss.insert(k.clone(), v.clone());
            }
        }
        boss.insert("skill_priority".into(), json!(priority_list(&elite.order)));
        boss_enabled = boss.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        global.insert("boss_priority".into(), Value::Object(boss));
        let mut calc = global.get("skill_calc").and_then(Value::as_object).cloned().unwrap_or_default();
        calc.insert(
            store_key(class_id, spec_id),
            json!({
                "level": level, "scenario": normal_scenario, "stand_s": stand_s,
                "time": class_logic::local_time_string(), "backup": backup_txt,
                "order": normal.order, "boss_order": elite.order,
            }),
        );
        global.insert("skill_calc".into(), Value::Object(calc));
        Ok(format!("技能計算：{}", scenario_label(normal_scenario)))
    })?;
    Ok(CalcApplyReport {
        backup: res.backup,
        pending_error: res.pending_error,
        pending_ok: res.pending_path.is_some(),
        boss_enabled,
    })
}

/// 還原上一套：設定檔回到套用前的備份，遊戲端快捷列／色塊條件也改回那時的職業邏輯參數
#[allow(clippy::too_many_arguments)]
pub fn restore_last(ctx: &Ctx, config: &Path, backup_dir: &Path, profile: &str, class_id: &str, spec_id: &str, level: i64, version: &str) -> Result<bool, String> {
    let raw: Value = std::fs::read(config)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("讀取設定檔失敗")?;
    let rec = last_record(&raw["profiles"][profile], class_id, spec_id).ok_or("找不到上次套用前的備份，無法還原。")?;
    let backup = PathBuf::from(rec.get("backup").and_then(Value::as_str).unwrap_or(""));
    if !backup.is_file() {
        return Err("找不到上次套用前的備份，無法還原。".into());
    }
    crate::profile_admin::restore_backup(config, &backup, backup_dir)?;
    // 遊戲端：依還原後的職業邏輯參數重新產生快捷列與色塊條件
    let restored: Value = std::fs::read(config).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let knobs = class_logic::saved_knobs(ctx, &restored["profiles"][profile], class_id, spec_id, level);
    let slots = class_logic::build_spec_slots(ctx, class_id, spec_id, level, version, truthy(knobs.get("include_utility_bar")), None);
    let rules = class_logic::build_slot_rules(ctx, class_id, spec_id, level, Some(&knobs), version);
    let token = class_logic::local_token();
    let lua = class_logic::render_pending_bar_lua(&class_logic::PendingLayout {
        class_id,
        slots: &slots,
        rules: &rules,
        title: "還原上一套設定",
        token: &token,
        spec_wow_id: class_logic::spec_wow_id(ctx.data, class_id, spec_id),
        row2_enabled: false,
        bindings: &[],
        eab_blocks: &[],
    });
    Ok(class_logic::write_pending_lua_file(&lua, backup_dir).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_skill_calc_golden() {
        let g: Value = serde_json::from_str(include_str!("../data/class_logic_golden.json")).unwrap();
        let library = serde_json::from_value(g["library"].clone()).unwrap();
        let ctx = Ctx { data: class_logic::data(), custom_spellbook: json!({}), library, known: Default::default() };
        let cases = g["calc"].as_array().unwrap();
        assert!(cases.len() >= 300);
        let close = |a: f64, b: &Value| (a - b.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9;
        let mut fails = Vec::new();
        for c in cases {
            let (cid, sid, lv) = (c["class_id"].as_str().unwrap(), c["spec_id"].as_str().unwrap(), c["level"].as_i64().unwrap());
            let scen = c["scenario"].as_str().unwrap();
            let stand = c["stand_s"].as_f64().unwrap();
            let tag = format!("{cid}.{sid}@{lv}/{scen}/{stand}");
            let r = recommend(&ctx, cid, sid, scen, lv, "retail", stand, None, None);
            if json!(r.order) != c["order"] {
                fails.push(format!("{tag}: order {:?} vs {}", r.order, c["order"]));
            }
            if json!(r.changes) != c["changes"] {
                fails.push(format!("{tag}: changes {:?} vs {}", r.changes, c["changes"]));
            }
            for (k, v) in c["factors"].as_object().unwrap() {
                if !r.factors.get(k).is_some_and(|f| close(*f, v)) {
                    fails.push(format!("{tag}: factor {k}"));
                }
            }
            let table = value_table(&r);
            let py = c["table"].as_array().unwrap();
            if table.len() != py.len() {
                fails.push(format!("{tag}: table len"));
                continue;
            }
            for (a, b) in table.iter().zip(py) {
                let same = json!(a.key) == b["key"]
                    && json!(a.name) == b["name"]
                    && json!(a.kind) == b["kind"]
                    && json!(a.cd) == b["cd"]
                    && json!(a.note) == b["note"]
                    && close(a.weight, &b["weight"])
                    && close(a.factor, &b["factor"])
                    && close(a.value, &b["value"]);
                if !same {
                    fails.push(format!("{tag}: row {a:?} vs {b}"));
                }
            }
        }
        assert!(fails.is_empty(), "{} 個不一致：\n{}", fails.len(), fails.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn completion_and_priority_helpers() {
        assert!((completion_factor("cast", 2.0, 0.0, 2.0) - (-1.0f64).exp()).abs() < 1e-12);
        assert_eq!(completion_factor("instant", 0.0, 0.0, 2.0), 1.0);
        assert!(completion_factor("channel", 0.0, 4.0, 2.0) < 0.5);
        let p = priority_list(&["3".into(), "1".into()]);
        assert_eq!(&p[..3], &["Skill_3", "Skill_1", "Skill_2"]);
        assert_eq!(p.len(), 10);
    }
}
