//! 戰鬥設定補完（移植 Python `profile_ui.py` 中 Rust 還沒有的部分）的純邏輯：
//! 技能順序 1~0 格、AoE 白名單／熱鍵／換目標鍵驗證、隊友鍵解析、RGB 解析、鋒銳射擊節奏預設、
//! 節點表編輯、抓取遊戲人物與小隊 ROI 寫回。介面在 `combat_settings_ui.rs`。

use crate::config::AoeModeConfig;
use crate::decision::SKILL_PRIORITY;
use crate::game_bindings;
use crate::global_hotkeys::parse_hotkey_spec;
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------------------
// 技能順序與 AoE 白名單
// ---------------------------------------------------------------------------

/// Python `re.split(r'[\s,>、;]+', text)`，再相容 '132' 這種緊湊寫法
fn split_tokens(text: &str) -> Vec<String> {
    let tokens: Vec<String> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '>' | '、' | ';'))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.len() == 1 && tokens[0].chars().count() > 1 && tokens[0].chars().all(|c| c.is_ascii_digit()) {
        return tokens[0].chars().map(|c| c.to_string()).collect();
    }
    tokens
}

fn skill_key(name: &str) -> &str {
    name.strip_prefix("Skill_").unwrap_or(name)
}

/// 解析第一排技能順序（Python `normalize_skill_priority`，會補齊 10 格）
pub fn parse_skill_priority(text: &str) -> Result<Vec<String>, String> {
    let mut ordered: Vec<String> = Vec::new();
    for token in split_tokens(text.trim()) {
        let token = token.trim();
        let name = if SKILL_PRIORITY.contains(&token) {
            token.to_owned()
        } else if token.len() == 1 && "1234567890".contains(token) {
            format!("Skill_{}", token)
        } else {
            return Err(format!("無效的技能順位項目：{}（僅允許 1-0 或 Skill_1..Skill_0）", token));
        };
        if ordered.contains(&name) {
            return Err(format!("技能優先順序重複：{}", skill_key(&name)));
        }
        ordered.push(name);
    }
    for slot in SKILL_PRIORITY {
        if !ordered.iter().any(|s| s == slot) {
            ordered.push(slot.to_owned());
        }
    }
    Ok(ordered)
}

pub fn format_skill_priority(list: &[String]) -> String {
    let joined = list.iter().map(|s| skill_key(s)).collect::<Vec<_>>().join(",");
    parse_skill_priority(&joined)
        .unwrap_or_else(|_| SKILL_PRIORITY.iter().map(|s| s.to_string()).collect())
        .iter()
        .map(|s| skill_key(s).to_owned())
        .collect::<Vec<_>>()
        .join(",")
}

/// 1~0 小格子輸入：只留數字、只留最後一個字（Python `_on_priority_slot_edit`）
pub fn sanitize_slot(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).last().map(|c| c.to_string()).unwrap_or_default()
}

/// 10 個小格子 → 技能順序
pub fn priority_from_slots(slots: &[String]) -> Result<Vec<String>, String> {
    let keys: Vec<&str> = slots.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    parse_skill_priority(&keys.join(","))
}

pub fn slots_from_priority(list: &[String]) -> [String; 10] {
    let norm = parse_skill_priority(&list.iter().map(|s| skill_key(s)).collect::<Vec<_>>().join(","))
        .unwrap_or_else(|_| SKILL_PRIORITY.iter().map(|s| s.to_string()).collect());
    std::array::from_fn(|i| norm.get(i).map(|s| skill_key(s).to_owned()).unwrap_or_default())
}

/// AoE 嚴格白名單（Python `normalize_aoe_skill_priority`，不補齊）
pub fn parse_aoe_priority(text: &str) -> Result<Vec<String>, String> {
    let mut ordered: Vec<String> = Vec::new();
    for token in split_tokens(text.trim()) {
        let token = token.trim();
        let b = token.as_bytes();
        let name = if SKILL_PRIORITY.contains(&token) || crate::decision::TACTICAL_SKILL_SLOTS.contains(&token) {
            token.to_owned()
        } else if token.len() == 1 && "1234567890".contains(token) {
            format!("Skill_{}", token)
        } else if b.len() == 2 && (b[0] == b's' || b[0] == b'S') && b[1].is_ascii_digit() {
            format!("Skill_S{}", b[1] as char)
        } else {
            return Err(format!("無效的 AoE 技能順位項目：{}（僅允許 1-0、S1-S0 或 Skill_1..Skill_S0）", token));
        };
        if ordered.contains(&name) {
            return Err(format!("AoE 技能順序重複：{}", skill_key(&name)));
        }
        ordered.push(name);
    }
    Ok(ordered)
}

pub fn format_aoe_priority(list: &[String]) -> String {
    list.iter().map(|s| skill_key(s)).collect::<Vec<_>>().join(",")
}

// ---------------------------------------------------------------------------
// 按鍵與數值
// ---------------------------------------------------------------------------

/// 換目標鍵（Python `aoe_mode.validate_target_key`）
pub fn validate_target_key(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("換目標按鍵不可為空白（建議填 f11 或 tab）".to_owned());
    }
    let text = raw.trim();
    let (mods, base) = if text == "+" {
        (Vec::new(), "+".to_owned())
    } else {
        let mut mods: Vec<&str> = Vec::new();
        let mut rem = text.to_owned();
        loop {
            let lower = rem.to_lowercase();
            let hit = [("ctrl+", "ctrl"), ("ctl+", "ctrl"), ("shift+", "shift"), ("alt+", "alt")]
                .into_iter()
                .find(|(p, _)| lower.starts_with(p));
            let Some((prefix, canon)) = hit else { break };
            if mods.contains(&canon) {
                return Err(format!("換目標按鍵修飾鍵重複：{}", canon));
            }
            mods.push(canon);
            rem = rem[prefix.len()..].to_owned();
        }
        (mods, rem)
    };
    if base.is_empty() || base.chars().any(char::is_whitespace) {
        return Err("換目標按鍵格式錯誤，不可含空白字元".to_owned());
    }
    let lower = base.to_lowercase();
    let ok = if base.chars().count() > 1 {
        game_bindings::NAMED_KEYS.contains(&lower.as_str()) || game_bindings::parse_fkey(&lower)
    } else {
        game_bindings::ASCII_KEYS.contains(lower.as_str())
    };
    let invalid = || {
        format!(
            "無效的換目標按鍵：{}（支援單一英數或美式鍵盤符號、f1–f24、tab 等具名鍵，可搭 ctrl+/alt+/shift+）",
            raw
        )
    };
    if !ok {
        return Err(invalid());
    }
    let mut parts: Vec<&str> = ["ctrl", "alt", "shift"].into_iter().filter(|m| mods.contains(m)).collect();
    parts.push(&lower);
    let result = parts.join("+");
    if !game_bindings::firmware_accepts(&result) {
        return Err(format!("無效的換目標按鍵：{}（韌體無法解析）", raw));
    }
    Ok(result)
}

/// 逗號分隔的按鍵；相容舊式單字元緊湊寫法（Python `_parse_healer_keys`）
pub fn parse_healer_keys(raw: &str, expected: usize, hint: &str) -> Result<Vec<String>, String> {
    let parts: Vec<String> = raw.split(',').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect();
    if parts.len() == expected {
        return Ok(parts);
    }
    let compact = raw.trim();
    if compact.chars().count() == expected && !compact.contains(' ') {
        return Ok(compact.chars().map(|c| c.to_string()).collect());
    }
    Err(format!("需填入剛好 {} 個按鍵，以逗號分隔（例如 {}）", expected, hint))
}

/// 隊友鍵顯示（含逗號鍵時用無逗號緊湊格式，Python `_format_healer_keys`）
pub fn format_healer_keys(keys: &[String]) -> String {
    if keys.iter().any(|k| k == ",") {
        keys.concat()
    } else {
        keys.join(",")
    }
}

pub fn parse_rgb(raw: &str, example: &str) -> Result<(u8, u8, u8), String> {
    let parts: Vec<&str> = raw.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 {
        return Err(format!("RGB 格式需為 R,G,B（例如 {}）", example));
    }
    let mut v = [0u8; 3];
    for (i, p) in parts.iter().enumerate() {
        v[i] = p.parse::<u8>().map_err(|_| format!("RGB 每個數字需為 0–255 整數（例如 {}）", example))?;
    }
    Ok((v[0], v[1], v[2]))
}

/// AoE 設定驗證與正規化（Python `aoe_mode.validate`）
pub fn validate_aoe(cfg: &mut AoeModeConfig) -> Result<(), String> {
    let bounds: [(&str, i64, i64, i64); 9] = [
        ("死亡後換目標緩衝 (ms)", cfg.tab_delay_ms as i64, 50, 5000),
        ("換目標重試間隔 (ms)", cfg.tab_retry_ms as i64, 100, 5000),
        ("連續換目標上限次數", cfg.tab_max_attempts as i64, 1, 10),
        ("脫戰自動回單體延遲 (ms)", cfg.ooc_exit_delay_ms as i64, 200, 60000),
        ("浮層 X 座標", cfg.overlay_x as i64, -100000, 100000),
        ("浮層 Y 座標", cfg.overlay_y as i64, -100000, 100000),
        ("自動群怪敵人隻數", cfg.auto_min_enemies as i64, 2, 10),
        ("自動群怪進入延遲 (ms)", cfg.auto_enter_ms as i64, 0, 10000),
        ("自動群怪退出延遲 (ms)", cfg.auto_exit_ms as i64, 200, 60000),
    ];
    for (label, v, lo, hi) in bounds {
        if !(lo..=hi).contains(&v) {
            return Err(format!("{} 範圍需為 {}–{}", label, lo, hi));
        }
    }
    if cfg.auto_tolerance > 255 {
        return Err("群怪色塊容差 範圍需為 0–255".to_owned());
    }
    cfg.hotkey = parse_hotkey_spec(&cfg.hotkey)?.label;
    cfg.tab_key = validate_target_key(&cfg.tab_key)?;
    cfg.skill_priority = parse_aoe_priority(&format_aoe_priority(&cfg.skill_priority))?;
    Ok(())
}

/// 寫回 `spec.aoe_mode` 時保留檔案中的其他欄位
pub fn write_aoe(obj: &mut Map<String, Value>, a: &AoeModeConfig) {
    let pairs: [(&str, Value); 19] = [
        ("enabled", json!(a.enabled)),
        ("hotkey", json!(a.hotkey)),
        ("skill_priority", json!(a.skill_priority)),
        ("auto_tab", json!(a.auto_tab)),
        ("tab_key", json!(a.tab_key)),
        ("tab_delay_ms", json!(a.tab_delay_ms)),
        ("tab_retry_ms", json!(a.tab_retry_ms)),
        ("tab_max_attempts", json!(a.tab_max_attempts)),
        ("auto_exit_on_ooc", json!(a.auto_exit_on_ooc)),
        ("ooc_exit_delay_ms", json!(a.ooc_exit_delay_ms)),
        ("overlay_enabled", json!(a.overlay_enabled)),
        ("overlay_x", json!(a.overlay_x)),
        ("overlay_y", json!(a.overlay_y)),
        ("sound_enabled", json!(a.sound_enabled)),
        ("auto_detect", json!(a.auto_detect)),
        ("auto_min_enemies", json!(a.auto_min_enemies)),
        ("auto_enter_ms", json!(a.auto_enter_ms)),
        ("auto_exit_ms", json!(a.auto_exit_ms)),
        ("auto_tolerance", json!(a.auto_tolerance)),
    ];
    for (k, v) in pairs {
        obj.insert(k.to_owned(), v);
    }
}

// ---------------------------------------------------------------------------
// 鋒銳射擊節奏（skill_model.BARBED_SHOT_PRESETS）
// ---------------------------------------------------------------------------

pub const BARBED_MODES: [(&str, &str); 5] = [
    ("full_2_charges", "滿 2 層才放（防溢層，看青色方塊）"),
    ("one_charge_yellow", "1 層時放（看黃色方塊）"),
    ("any_charge_icon", "有充能就放（看快捷欄 3 號綠燈）"),
    ("dual_priority", "雙優先：滿 2 層插隊到最前，1 層照原順位"),
    ("custom", "自訂（保留表格手動數值）"),
];

pub fn barbed_label(mode: &str) -> &str {
    BARBED_MODES.iter().find(|(k, _)| *k == mode).map(|(_, v)| *v).unwrap_or(mode)
}

/// (節點修補, 插隊規則)
pub fn barbed_preset(mode: &str) -> Option<(Option<Value>, Option<Value>)> {
    let icon = json!({"x": 80, "y": 194, "mode": "color", "threshold": 175, "r": 0, "g": 255, "b": 0, "tolerance": 25, "sample_mode": "3x3"});
    Some(match mode {
        "full_2_charges" => (Some(json!({"x": 164, "y": 166, "mode": "color", "r": 0, "g": 255, "b": 255, "tolerance": 25, "sample_mode": "3x3"})), None),
        "one_charge_yellow" => (Some(json!({"x": 108, "y": 166, "mode": "color", "r": 255, "g": 255, "b": 0, "tolerance": 25, "sample_mode": "3x3"})), None),
        "any_charge_icon" => (Some(icon), None),
        "dual_priority" => (
            Some(icon),
            Some(json!({"x": 164, "y": 166, "r": 0, "g": 255, "b": 255, "tolerance": 25, "sample_mode": "3x3",
                        "match_ratio": 0.6, "require_base": true, "before": "", "label": "鋒銳射擊滿 2 層"})),
        ),
        "custom" => (None, None),
        _ => return None,
    })
}

pub(crate) fn active_spec_mut<'a>(root: &'a mut Map<String, Value>, profile: &str) -> Result<&'a mut Map<String, Value>, String> {
    let p = root
        .get_mut("profiles")
        .and_then(|v| v.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("Profile「{}」不存在", profile))?;
    let cls = p.get("selected_class").and_then(Value::as_str).unwrap_or_default().to_owned();
    let spec = p.get("selected_spec").and_then(Value::as_str).unwrap_or_default().to_owned();
    p.get_mut("classes")
        .and_then(|c| c.get_mut(&cls))
        .and_then(|c| c.get_mut("specs"))
        .and_then(|s| s.get_mut(&spec))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("設定檔裡沒有 {} / {} 的專精資料", cls, spec))
}

/// 套用鋒銳射擊節奏（Python `apply_barbed_preset` ＋ 存檔）：寫 barbed_shot_mode／skill、
/// 修補該技能節點並啟用；雙優先模式在插隊規則最前面加一條，其他模式移除這個技能的插隊規則
pub fn apply_barbed_preset(root: &mut Map<String, Value>, profile: &str, mode: &str, skill: &str) -> Result<String, String> {
    let (patch, boost) = barbed_preset(mode).ok_or_else(|| format!("未知的鋒銳射擊模式：{}", mode))?;
    if !SKILL_PRIORITY.contains(&skill) {
        return Err(format!("未知的鋒銳射擊對應節點：{}", skill));
    }
    let spec = active_spec_mut(root, profile)?;
    spec.insert("barbed_shot_mode".into(), json!(mode));
    spec.insert("barbed_shot_skill".into(), json!(skill));
    let Some(patch) = patch else {
        return Ok("鋒銳射擊改為「自訂」模式，維持節點表的手動數值。".to_owned());
    };
    let mut boosts: Vec<Value> = spec
        .get("priority_boosts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.get("skill").and_then(Value::as_str) != Some(skill))
        .collect();
    if let Some(Value::Object(b)) = boost {
        let mut rule = Map::new();
        rule.insert("enabled".into(), json!(true));
        rule.insert("skill".into(), json!(skill));
        for (k, v) in b {
            rule.insert(k, v);
        }
        boosts.insert(0, Value::Object(rule));
    }
    if boosts.len() > crate::combat_tactics::MAX_PRIORITY_BOOST_RULES {
        return Err(format!("條件式插隊最多 {} 條", crate::combat_tactics::MAX_PRIORITY_BOOST_RULES));
    }
    spec.insert("priority_boosts".into(), Value::Array(boosts));
    let nodes = spec.entry("nodes").or_insert_with(|| json!({})).as_object_mut().ok_or("nodes 格式錯誤")?;
    let node = nodes.entry(skill.to_owned()).or_insert_with(|| json!({})).as_object_mut().ok_or("節點格式錯誤")?;
    if let Value::Object(p) = patch {
        for (k, v) in p {
            node.insert(k, v);
        }
    }
    node.insert("enabled".into(), json!(true));
    Ok(format!("已將「{}」套用到 {}。", barbed_label(mode), skill))
}

/// 條件式插隊狀態文字（Python `_refresh_boost_status`）
pub fn boost_status(boosts: &[crate::combat_tactics::PriorityBoostRule]) -> String {
    let parts: Vec<String> = boosts
        .iter()
        .filter(|r| r.enabled)
        .map(|r| {
            let lbl = if r.label.is_empty() { &r.skill } else { &r.label };
            let wh = if r.before.is_empty() { "最前面".to_owned() } else { format!("{} 前面", r.before) };
            format!("{}：色塊 ({},{}) 亮起時 {} 排到{}", lbl, r.x, r.y, r.skill, wh)
        })
        .collect();
    if parts.is_empty() {
        "條件式插隊：未使用".to_owned()
    } else {
        format!("條件式插隊：{}", parts.join("；"))
    }
}

// ---------------------------------------------------------------------------
// 節點表（Python create_node_table / edit_node）
// ---------------------------------------------------------------------------

/// 一列節點的編輯值（數字欄位用文字，與 Python 表格相同可以打到一半）
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRow {
    pub name: String,
    pub enabled: bool,
    pub x: String,
    pub y: String,
    pub threshold: String,
    pub min_delay: String,
    pub max_delay: String,
    pub mode: String,
    pub r: String,
    pub g: String,
    pub b: String,
    pub tolerance: String,
    pub sample_mode: String,
    pub match_ratio: String,
    pub wow_client: bool,
    pub exists: bool,
}

/// 表格列順序：Node_Target、1~0、S1~S0、Node_Combat、Node_Mark
pub fn table_node_names() -> Vec<&'static str> {
    let mut v = vec!["Node_Target"];
    v.extend(SKILL_PRIORITY);
    v.extend(crate::decision::TACTICAL_SKILL_SLOTS);
    v.extend(["Node_Combat", "Node_Mark"]);
    v
}

fn is_gate(name: &str) -> bool {
    matches!(name, "Node_Target" | "Node_Combat" | "Node_Mark")
}

fn num_str(v: Option<&Value>, default: &str) -> String {
    match v {
        Some(Value::Number(n)) => n.to_string(),
        _ => default.to_owned(),
    }
}

/// 從設定檔讀出目前 Profile 職業專精的節點表
pub fn load_node_rows(root: &Value, profile: &str) -> Vec<NodeRow> {
    let p = root.get("profiles").and_then(|v| v.get(profile));
    let cls_id = p.and_then(|p| p.get("selected_class")).and_then(Value::as_str).unwrap_or_default();
    let spec_id = p.and_then(|p| p.get("selected_spec")).and_then(Value::as_str).unwrap_or_default();
    let cls = p.and_then(|p| p.get("classes")).and_then(|c| c.get(cls_id));
    let shared = cls.and_then(|c| c.get("shared")).and_then(|s| s.get("nodes"));
    let spec = cls.and_then(|c| c.get("specs")).and_then(|s| s.get(spec_id));
    let spec_nodes = spec.and_then(|s| s.get("nodes"));
    let overrides = spec.and_then(|s| s.get("node_overrides"));
    let skill1 = spec_nodes.and_then(|n| n.get("Skill_1"));
    let base_x = skill1.and_then(|n| n.get("x")).and_then(Value::as_i64).unwrap_or(24);
    let base_y = skill1.and_then(|n| n.get("y")).and_then(Value::as_i64).unwrap_or(194);
    table_node_names()
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let mut node = if is_gate(name) {
                shared.and_then(|n| n.get(name)).cloned()
            } else {
                spec_nodes.and_then(|n| n.get(name)).cloned()
            };
            // 專精層的閘門覆寫（Python spec_data.gate_override）
            if let (true, Some(Value::Object(ov)), Some(Value::Object(n))) =
                (is_gate(name), overrides.and_then(|o| o.get(name)), node.as_mut())
            {
                for (k, v) in ov {
                    n.insert(k.clone(), v.clone());
                }
            }
            let exists = node.is_some();
            let tactical = crate::decision::TACTICAL_SKILL_SLOTS.contains(&name);
            // 第二排沒有資料時，與 Python load_config_into_entries 一樣以 Skill_1 下方 26px 起算
            let ti = (i as i64).saturating_sub(11);
            let n = node.unwrap_or_else(|| {
                if tactical {
                    json!({"x": base_x + ti * 28, "y": base_y + 26, "enabled": false, "mode": "color", "r": 0, "g": 255, "b": 0,
                           "tolerance": 25, "threshold": 175, "sample_mode": "3x3", "min_delay": 25, "max_delay": 60})
                } else {
                    json!({})
                }
            });
            let g = |k: &str, d: &str| num_str(n.get(k), d);
            NodeRow {
                name: name.to_owned(),
                enabled: n.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                x: g("x", "0"),
                y: g("y", "0"),
                threshold: g("threshold", if tactical { "175" } else { "200" }),
                min_delay: g("min_delay", "25"),
                max_delay: g("max_delay", "60"),
                mode: n.get("mode").and_then(Value::as_str).unwrap_or("color").to_owned(),
                r: g("r", "0"),
                g: g("g", "0"),
                b: g("b", "0"),
                tolerance: g("tolerance", "25"),
                sample_mode: n.get("sample_mode").and_then(Value::as_str).unwrap_or("single_pixel").to_owned(),
                match_ratio: g("match_ratio", "0.3"),
                wow_client: n.get("coordinate_mode").and_then(Value::as_str) == Some("wow_client"),
                exists,
            }
        })
        .collect()
}

fn parse_int(raw: &str, label: &str, lo: i64, hi: i64) -> Result<i64, String> {
    let v = raw.trim().parse::<i64>().map_err(|_| format!("{} 必須是整數", label))?;
    if !(lo..=hi).contains(&v) {
        return Err(format!("{} 需介於 {}..{}", label, lo, hi));
    }
    Ok(v)
}

/// 驗證一列（Python `profile_store.validate_node` 的欄位範圍）並轉成要寫入的欄位
pub fn node_row_fields(row: &NodeRow) -> Result<Map<String, Value>, String> {
    let n = &row.name;
    if !matches!(row.mode.as_str(), "brightness" | "red" | "color") {
        return Err(format!("{}：模式需為 brightness／red／color", n));
    }
    if !matches!(row.sample_mode.as_str(), "single_pixel" | "3x3" | "5x5") {
        return Err(format!("{}：Sample Mode 需為 single_pixel／3x3／5x5", n));
    }
    let x = parse_int(&row.x, &format!("{} X", n), -100_000, 100_000)?;
    let y = parse_int(&row.y, &format!("{} Y", n), -100_000, 100_000)?;
    let th = parse_int(&row.threshold, &format!("{} 門檻", n), 0, 255)?;
    let lo = parse_int(&row.min_delay, &format!("{} Min", n), 1, 5000)?;
    let hi = parse_int(&row.max_delay, &format!("{} Max", n), 1, 5000)?;
    if lo > hi {
        return Err(format!("{}：Min 不可大於 Max", n));
    }
    let r = parse_int(&row.r, &format!("{} R", n), 0, 255)?;
    let g = parse_int(&row.g, &format!("{} G", n), 0, 255)?;
    let b = parse_int(&row.b, &format!("{} B", n), 0, 255)?;
    let tol = parse_int(&row.tolerance, &format!("{} Tolerance", n), 0, 255)?;
    let ratio: f64 = row.match_ratio.trim().parse().map_err(|_| format!("{}：Match ratio 必須是數字", n))?;
    if !(ratio > 0.0 && ratio <= 1.0) {
        return Err(format!("{}：Match ratio 需介於 (0, 1]", n));
    }
    let mut m = Map::new();
    m.insert("enabled".into(), json!(row.enabled));
    m.insert("x".into(), json!(x));
    m.insert("y".into(), json!(y));
    m.insert("threshold".into(), json!(th));
    m.insert("min_delay".into(), json!(lo));
    m.insert("max_delay".into(), json!(hi));
    m.insert("mode".into(), json!(row.mode));
    m.insert("r".into(), json!(r));
    m.insert("g".into(), json!(g));
    m.insert("b".into(), json!(b));
    m.insert("tolerance".into(), json!(tol));
    m.insert("sample_mode".into(), json!(row.sample_mode));
    m.insert("match_ratio".into(), json!((ratio * 1000.0).round() / 1000.0));
    Ok(m)
}

/// 寫回節點表：閘門節點寫 `shared.nodes`（專精若有覆寫則一併寫覆寫），技能節點寫 `spec.nodes`；
/// 指令固定（技能 tap 對應鍵、閘門 null），座標系不變
pub fn save_node_rows(root: &mut Map<String, Value>, profile: &str, rows: &[NodeRow]) -> Result<String, String> {
    let fields: Vec<(String, Map<String, Value>)> =
        rows.iter().map(|r| node_row_fields(r).map(|f| (r.name.clone(), f))).collect::<Result<_, _>>()?;
    let p = root
        .get_mut("profiles")
        .and_then(|v| v.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("Profile「{}」不存在", profile))?;
    let cls_id = p.get("selected_class").and_then(Value::as_str).unwrap_or_default().to_owned();
    let spec_id = p.get("selected_spec").and_then(Value::as_str).unwrap_or_default().to_owned();
    let cls = p
        .get_mut("classes")
        .and_then(|c| c.get_mut(&cls_id))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("找不到職業設定「{}」", cls_id))?;
    let mut count = 0;
    for (name, f) in fields {
        let row = rows.iter().find(|r| r.name == name).expect("列存在");
        if is_gate(&name) {
            let has_override = cls
                .get("specs")
                .and_then(|s| s.get(&spec_id))
                .and_then(|s| s.get("node_overrides"))
                .and_then(|o| o.get(&name))
                .is_some();
            let shared = cls.entry("shared").or_insert_with(|| json!({})).as_object_mut().ok_or("shared 格式錯誤")?;
            let nodes = shared.entry("nodes").or_insert_with(|| json!({})).as_object_mut().ok_or("nodes 格式錯誤")?;
            let n = nodes.entry(name.clone()).or_insert_with(|| json!({})).as_object_mut().ok_or("節點格式錯誤")?;
            for (k, v) in &f {
                n.insert(k.clone(), v.clone());
            }
            n.insert("command".into(), Value::Null);
            if has_override {
                let ov = cls["specs"][&spec_id]["node_overrides"][&name].as_object_mut().ok_or("覆寫格式錯誤")?;
                for (k, v) in &f {
                    ov.insert(k.clone(), v.clone());
                }
            }
        } else {
            // 第二排沒有資料又沒啟用：不建立（與 Python 一樣只在有用到時存在）
            if !row.exists && !row.enabled {
                continue;
            }
            let spec = cls
                .get_mut("specs")
                .and_then(|s| s.get_mut(&spec_id))
                .and_then(Value::as_object_mut)
                .ok_or_else(|| format!("設定檔裡沒有 {} / {} 的專精資料", cls_id, spec_id))?;
            let nodes = spec.entry("nodes").or_insert_with(|| json!({})).as_object_mut().ok_or("nodes 格式錯誤")?;
            let n = nodes.entry(name.clone()).or_insert_with(|| json!({})).as_object_mut().ok_or("節點格式錯誤")?;
            for (k, v) in &f {
                n.insert(k.clone(), v.clone());
            }
            n.entry("post_dispatch_cooldown_ms").or_insert(json!(400));
            n.entry("coordinate_mode").or_insert(json!("desktop_absolute"));
            n.insert("command".into(), json!({"action": "tap", "key": skill_key(&name).replace('S', "s")}));
        }
        count += 1;
    }
    Ok(format!("已儲存 {} 個節點", count))
}

// ---------------------------------------------------------------------------
// 抓取遊戲人物、小隊 ROI
// ---------------------------------------------------------------------------

/// 從遊戲讀到的角色（即時身分色條或 SavedVariables）
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterSnapshot {
    pub source: &'static str,
    pub player_name: String,
    pub class_id: String,
    pub spec_id: Option<String>,
    pub spec_name: String,
    pub level: i64,
}

impl CharacterSnapshot {
    /// 選循環用的等級：滿 10 級但遊戲說還沒選專精時，照新手期算
    pub fn logic_level(&self) -> i64 {
        if self.source == "live_strip" && self.spec_id.is_none() && crate::class_logic::has_starter(&self.class_id) { self.level.min(9) } else { self.level }
    }
}

/// 從 SavedVariables 取出各角色的等級（`playerSnapshot` 每職業一筆 + `lastPlayer`），以角色名稱為鍵；
/// 同名多筆時取 updatedAt 最新者。用於 Profile 下拉選單顯示等級。
pub fn character_levels(db: &std::collections::BTreeMap<String, crate::eab_sync::LuaValue>) -> std::collections::HashMap<String, i64> {
    use crate::eab_sync::LuaValue;
    let mut out: std::collections::HashMap<String, (i64, i64)> = std::collections::HashMap::new();
    // 舊版插件寫的快照沒有 playerName：改用「#職業代號」為鍵（每職業只存一筆，可依 Profile 職業對應）
    let mut add = |t: &std::collections::BTreeMap<String, LuaValue>, class_key: &str| {
        let name = match t.get("playerName") {
            Some(LuaValue::Str(v)) if !v.trim().is_empty() => v.trim().to_owned(),
            _ if !class_key.is_empty() => format!("#{}", class_key.to_uppercase()),
            _ => return,
        };
        let Some(level) = t.get("level").and_then(LuaValue::as_i32) else { return };
        if name.is_empty() || level <= 0 {
            return;
        }
        let ts = t.get("updatedAt").and_then(LuaValue::as_i32).unwrap_or(0) as i64;
        let e = out.entry(name).or_insert((ts, level as i64));
        if ts >= e.0 {
            *e = (ts, level as i64);
        }
    };
    if let Some(snaps) = db.get("playerSnapshot").and_then(LuaValue::as_table) {
        for (k, v) in snaps {
            if let Some(t) = v.as_table() {
                add(t, k);
            }
        }
    }
    if let Some(t) = db.get("lastPlayer").and_then(LuaValue::as_table) {
        add(t, "");
    }
    out.into_iter().map(|(k, (_, l))| (k, l)).collect()
}

/// 讀取遊戲 SavedVariables 的角色等級表（找不到或解析失敗回傳空表）
pub fn load_character_levels() -> std::collections::HashMap<String, i64> {
    let Some(path) = crate::eab_sync::find_saved_variables() else { return Default::default() };
    let Ok(text) = std::fs::read_to_string(path) else { return Default::default() };
    let Ok(db) = crate::eab_sync::parse_saved_variables_lua(&text) else { return Default::default() };
    character_levels(&db)
}

/// SavedVariables 的 `lastPlayer`（沒有時取 `playerSnapshot` 中 updatedAt 最大者），Python `load_latest_character_snapshot`
pub fn snapshot_from_saved_vars(db: &std::collections::BTreeMap<String, crate::eab_sync::LuaValue>) -> Option<CharacterSnapshot> {
    use crate::eab_sync::LuaValue;
    let cand = match db.get("lastPlayer").and_then(LuaValue::as_table) {
        Some(t) => t.clone(),
        None => {
            let snaps = db.get("playerSnapshot").and_then(LuaValue::as_table)?;
            let mut best: Option<(i64, &std::collections::BTreeMap<String, LuaValue>)> = None;
            for v in snaps.values() {
                if let Some(t) = v.as_table() {
                    let ts = t.get("updatedAt").and_then(LuaValue::as_i32).unwrap_or(0) as i64;
                    if best.map(|(b, _)| ts >= b).unwrap_or(true) {
                        best = Some((ts, t));
                    }
                }
            }
            best?.1.clone()
        }
    };
    let s = |k: &str| match cand.get(k) {
        Some(LuaValue::Str(v)) => v.trim().to_owned(),
        _ => String::new(),
    };
    let wow_cls = s("classFile").to_uppercase();
    let class_id = crate::class_logic::data()
        .classes
        .iter()
        .find(|c| crate::eab_sync::class_id_to_wow(&c.id) == wow_cls)?
        .id
        .clone();
    let level = cand.get("level").and_then(LuaValue::as_i32).unwrap_or(1).clamp(1, 90) as i64;
    let spec_name = s("specName");
    let spec_id = crate::class_logic::data().class_def(&class_id).and_then(|c| {
        if spec_name.is_empty() {
            return None;
        }
        c.specs
            .iter()
            .find(|sp| sp.name == spec_name || sp.name.contains(&spec_name) || sp.name.split(" / ").next() == Some(&spec_name))
            .map(|sp| sp.id.clone())
    });
    Some(CharacterSnapshot { source: "saved_vars", player_name: s("playerName"), class_id, spec_id, spec_name, level })
}

/// 即時身分色條解碼結果 → 角色（Python `resolve_best_character_snapshot` 的 live_strip 分支）
pub fn snapshot_from_identity(id: &crate::safety_guards::PlayerIdentity) -> Option<CharacterSnapshot> {
    if id.class_key.is_empty() || id.name.trim().is_empty() || crate::class_logic::data().class_def(&id.class_key).is_none() {
        return None;
    }
    Some(CharacterSnapshot {
        source: "live_strip",
        player_name: id.name.trim().to_owned(),
        class_id: id.class_key.clone(),
        spec_id: if id.starter_spec || id.spec_key.is_empty() { None } else { Some(id.spec_key.clone()) },
        spec_name: String::new(),
        level: (id.level as i64).clamp(1, 90),
    })
}

/// 依角色名稱切到（或建立）同名 Profile，再選職業專精（Python `sync_profile_from_game._apply`）
pub fn apply_character(root: &mut Map<String, Value>, snap: &CharacterSnapshot) -> Result<String, String> {
    let exists = root.get("profiles").and_then(|p| p.get(&snap.player_name)).is_some();
    if exists {
        crate::profile_admin::select_profile(root, &snap.player_name)?;
    } else {
        let src = root.get("last_used").and_then(Value::as_str).unwrap_or_default().to_owned();
        crate::profile_admin::create_profile(root, &src, &snap.player_name)?;
    }
    let cdef = crate::class_logic::data().class_def(&snap.class_id).ok_or("未知的職業")?;
    let spec = snap.spec_id.clone().or_else(|| cdef.specs.first().map(|s| s.id.clone())).ok_or("此職業沒有專精資料")?;
    crate::profile_admin::select_character(root, &snap.player_name, &snap.class_id, &spec)?;
    let sname = if !snap.spec_name.is_empty() {
        snap.spec_name.clone()
    } else if snap.spec_id.is_none() && snap.level < 10 {
        "未選專精".to_owned()
    } else {
        crate::class_logic::data().spec_def(&snap.class_id, &spec).map(|s| s.name.clone()).unwrap_or(spec)
    };
    let src = if snap.source == "live_strip" { "即時螢幕色塊(免/reload)" } else { "遊戲存檔(SavedVariables)" };
    Ok(format!("👤 已透過【{}】連動遊戲人物【{}】：{}・{}・Lv.{}", src, snap.player_name, cdef.name, sname, snap.level))
}

/// 兩次 F8 取得的兩個角 → `L,T,W,H`（Python 拖曳框選：寬高小於 20 視為取消）
pub fn roi_from_corners(a: (i32, i32), b: (i32, i32)) -> Result<String, String> {
    let (l, t) = (a.0.min(b.0), a.1.min(b.1));
    let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
    if w < 20 || h < 20 {
        return Err(format!("框選範圍太小（{}×{}），兩個角需相距至少 20 像素", w, h));
    }
    Ok(format!("{},{},{},{}", l, t, w, h))
}

// ---------------------------------------------------------------------------
// 說明文字（Python boss_priority.WEAKAURAS_BOSS_GUIDE、profile_ui.show_aoe_macro_guide、dispel_guard 提示）
// ---------------------------------------------------------------------------

pub const WEAKAURAS_BOSS_GUIDE: &str = "【WeakAuras 高血量 / 菁英目標色塊設定步驟】
1. 打開 WeakAuras (/wa) → 新增 → 材質（Texture）→ 選純色方塊（大小 24x24）。
2. 顏色設為「紫色」：R=255, G=0, B=255（放到第一排安全區對應位置，例如 X=192, Y=166）。
3. 切到「觸發條件 (Trigger)」→ 類型選「自訂 (Custom)」→ 事件類型選「狀態 (Status)」→ 檢查時機選「事件 (Event)」。
4. 事件欄位填：PLAYER_TARGET_CHANGED, UNIT_MAXHEALTH
5. 「自訂觸發 (Custom Trigger)」貼入以下 6 行：

function()
    if not UnitExists(\"target\") or UnitIsDead(\"target\") or not UnitCanAttack(\"player\", \"target\") then
        return false
    end
    local c = UnitClassification(\"target\")
    return c == \"worldboss\" or c == \"elite\" or c == \"rareelite\" or (UnitHealthMax(\"target\") >= UnitHealthMax(\"player\") * 3)
end

（完成後用 F8 記下這顆紫色方塊的 X, Y 座標填入，勾選「王戰自動切順位」並存檔即可！）
";

pub const SAFE_TARGET_MACRO_TEXT: &str = "/targetenemy [combat,noharm][combat,dead]";

pub fn aoe_macro_guide() -> String {
    format!(
        "【AoE 戰鬥安全換目標巨集（免重燒雙模韌體）】\n\n\
         1. 在遊戲輸入 /eab m 開啟內建巨集庫，於「全職業通用」拖出「戰鬥換怪」，\n   或新增巨集貼入以下指令：\n\n   {}\n\n\
         2. 將此巨集放到不常手按的快捷鍵（建議綁 F11，避開 Pawn 的 ] 與釣魚 F6，並與「換目標鍵」相同）。\n\
         3. 雙重保護機制：\n   - 現有雙模韌體可改綁 f11 搭配安全換目標巨集（新版韌體亦已支援原生 \"tab\"）。\n   \
         - 巨集內的 [combat,...] 可確保脫戰瞬間絕不誤引路人怪，且不搶切你剛手動選中的目標。\n\
         4. 熱鍵可使用滑鼠側鍵映射（如 F13~F24、Alt+Q、`），並搭配螢幕點擊穿透大字提示。\n",
        SAFE_TARGET_MACRO_TEXT
    )
}

/// Python `dispel_guard.class_dispel_hint`
pub fn class_dispel_hint(class_id: &str) -> String {
    let (can, skill, kind) = match class_id.to_lowercase().as_str() {
        "priest" => (true, "驅散魔法", "魔法增益 (/eab 選「目標可驅散魔法」)"),
        "mage" => (true, "法術竊取", "魔法增益 (/eab 選「目標可驅散魔法」)"),
        "shaman" => (true, "淨魔術", "魔法增益 (/eab 選「目標可驅散魔法」)"),
        "hunter" => (true, "寧神射擊", "魔法與激怒 (/eab 選「目標可驅散魔法」或「目標激怒」)"),
        "druid" => (true, "安撫", "激怒增益 (/eab 選「目標激怒狀態」)"),
        "demon_hunter" | "demonhunter" => (true, "吞噬魔法", "魔法增益 (/eab 選「目標可驅散魔法」)"),
        "warlock" => (true, "吞噬魔法 (惡魔犬)", "魔法增益 (/eab 選「目標可驅散魔法」)"),
        "rogue" => (true, "毒襲", "激怒增益 (/eab 選「目標激怒狀態」)"),
        "evoker" => (true, "壓制咆哮（需點驅除激怒的天賦）", "激怒增益 (/eab 選「目標激怒狀態」)"),
        "warrior" => (false, "無一般驅散", "僅碎甲投擲破無敵（平時建議關閉）"),
        "paladin" => (false, "無敵對驅散", "僅友方淨化（平時建議關閉）"),
        "death_knight" => (false, "無敵對驅散", "本職業無敵對驅散（建議關閉）"),
        "monk" => (false, "無敵對驅散", "僅友方化毒袪病（建議關閉）"),
        _ => return "提示：請依職業搭配 /eab 的「目標可驅散魔法」或「目標激怒狀態」。".to_owned(),
    };
    format!("{}{} — {}", if can { "✅ 建議技能：" } else { "ℹ " }, skill, kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden() -> Value {
        serde_json::from_str(include_str!("../data/combat_settings_golden.json")).unwrap()
    }

    fn check<T: std::fmt::Debug>(input: &str, got: Result<T, String>, want: &Value, fmt: impl Fn(&T) -> Value) {
        match (got, want.get("ok")) {
            (Ok(v), Some(w)) => assert_eq!(&fmt(&v), w, "輸入 {:?}", input),
            (Err(e), None) => assert_eq!(Some(e.as_str()), want["err"].as_str(), "輸入 {:?}", input),
            (got, _) => panic!("輸入 {:?}：Rust {:?}，Python {}", input, got, want),
        }
    }

    #[test]
    fn priority_parsers_match_python() {
        let g = golden();
        for c in g["skill_priority"].as_array().unwrap() {
            let t = c[0].as_str().unwrap();
            check(t, parse_skill_priority(t), &c[1], |v| json!(format_aoe_priority(v)));
        }
        for c in g["aoe_priority"].as_array().unwrap() {
            let t = c[0].as_str().unwrap();
            check(t, parse_aoe_priority(t), &c[1], |v| json!(format_aoe_priority(v)));
        }
    }

    #[test]
    fn key_parsers_match_python() {
        let g = golden();
        for c in g["tab_key"].as_array().unwrap() {
            let t = c[0].as_str().unwrap();
            check(t, validate_target_key(t), &c[1], |v| json!(v));
        }
        for c in g["healer_keys"].as_array().unwrap() {
            let t = c[0].as_str().unwrap();
            check(t, parse_healer_keys(t, c[1].as_u64().unwrap() as usize, "x"), &c[2], |v| json!(v));
        }
        // AoE 熱鍵：成功時標準寫法相同，失敗時都要擋下
        for c in g["hotkey"].as_array().unwrap() {
            let t = c[0].as_str().unwrap();
            match (parse_hotkey_spec(t), c[1].get("ok")) {
                (Ok(p), Some(w)) => assert_eq!(json!(p.label), *w, "{}", t),
                (Err(_), None) => {}
                (r, _) => panic!("熱鍵 {:?}：Rust {:?}，Python {}", t, r.map(|p| p.label), c[1]),
            }
        }
    }

    #[test]
    fn aoe_validation_matches_python() {
        for c in golden()["aoe_validate"].as_array().unwrap() {
            let mut cfg: AoeModeConfig = serde_json::from_value(c[0].clone()).unwrap_or_else(|_| {
                // 白名單在 Python 測試案例裡是字串，Rust 讀成清單
                let mut v = c[0].clone();
                let raw = v["skill_priority"].as_str().unwrap_or("").to_owned();
                v["skill_priority"] = json!(raw.split(',').map(|s| s.trim().to_owned()).collect::<Vec<_>>());
                serde_json::from_value(v).unwrap()
            });
            let res = validate_aoe(&mut cfg);
            match (&res, c[1].get("ok")) {
                (Ok(()), Some(w)) => {
                    assert_eq!(json!(cfg.hotkey), w["hotkey"]);
                    assert_eq!(json!(cfg.tab_key), w["tab_key"]);
                    assert_eq!(json!(cfg.skill_priority), w["skill_priority"]);
                    for k in ["auto_tab", "tab_delay_ms", "tab_retry_ms", "tab_max_attempts", "overlay_enabled", "overlay_x",
                              "overlay_y", "sound_enabled", "auto_min_enemies", "auto_enter_ms", "auto_exit_ms", "ooc_exit_delay_ms"] {
                        let mut o = Map::new();
                        write_aoe(&mut o, &cfg);
                        assert_eq!(o[k], w[k], "預設值 {}", k);
                    }
                }
                (Err(e), None) => assert_eq!(Some(e.as_str()), c[1]["err"].as_str(), "{}", c[0]),
                _ => panic!("{} → {:?} vs {}", c[0], res, c[1]),
            }
        }
    }

    #[test]
    fn barbed_presets_match_python() {
        let g = golden();
        for (mode, label) in BARBED_MODES {
            let want = &g["barbed_presets"][mode];
            assert_eq!(want["label"].as_str(), Some(label));
            let (patch, boost) = barbed_preset(mode).unwrap();
            assert_eq!(patch.unwrap_or(Value::Null), want["patch"], "{}", mode);
            assert_eq!(boost.unwrap_or(Value::Null), want.get("boost").cloned().unwrap_or(Value::Null), "{}", mode);
        }
        let mut root = json!({"profiles": {"P": {"selected_class": "hunter", "selected_spec": "beast_mastery",
            "classes": {"hunter": {"specs": {"beast_mastery": {"nodes": {"Skill_3": {"x": 1, "enabled": false}},
            "priority_boosts": [{"skill": "Skill_3", "label": "舊"}, {"skill": "Skill_5"}]}}}}}}});
        let msg = apply_barbed_preset(root.as_object_mut().unwrap(), "P", "dual_priority", "Skill_3").unwrap();
        assert!(msg.contains("Skill_3"));
        let spec = &root["profiles"]["P"]["classes"]["hunter"]["specs"]["beast_mastery"];
        assert_eq!(spec["priority_boosts"][0], g["barbed_boost"]);
        assert_eq!(spec["priority_boosts"].as_array().unwrap().len(), 2);
        assert_eq!(spec["priority_boosts"][1]["skill"], "Skill_5");
        assert_eq!(spec["nodes"]["Skill_3"]["x"], 80);
        assert_eq!(spec["nodes"]["Skill_3"]["enabled"], true);
        apply_barbed_preset(root.as_object_mut().unwrap(), "P", "full_2_charges", "Skill_3").unwrap();
        let spec = &root["profiles"]["P"]["classes"]["hunter"]["specs"]["beast_mastery"];
        assert_eq!(spec["priority_boosts"].as_array().unwrap().len(), 1, "非雙優先要移除這個技能的插隊");
        assert_eq!(spec["barbed_shot_mode"], "full_2_charges");
        assert!(apply_barbed_preset(root.as_object_mut().unwrap(), "P", "nope", "Skill_3").is_err());
        assert!(apply_barbed_preset(root.as_object_mut().unwrap(), "P", "custom", "Skill_S1").is_err());
    }

    #[test]
    fn slots_round_trip() {
        assert_eq!(sanitize_slot("a12"), "2");
        assert_eq!(sanitize_slot(""), "");
        let slots = slots_from_priority(&["Skill_3".into(), "Skill_1".into()]);
        assert_eq!(slots.join(""), "3124567890");
        let mut edit = slots.clone();
        edit[1] = String::new();
        assert_eq!(format_aoe_priority(&priority_from_slots(&edit).unwrap()), "3,2,4,5,6,7,8,9,0,1");
        edit[1] = "3".into();
        assert!(priority_from_slots(&edit).is_err());
        assert_eq!(format_skill_priority(&[]), "1,2,3,4,5,6,7,8,9,0");
    }

    #[test]
    fn node_table_load_and_save() {
        let mut root = json!({"profiles": {"P": {"selected_class": "hunter", "selected_spec": "beast_mastery",
            "classes": {"hunter": {
                "shared": {"nodes": {"Node_Target": {"enabled": true, "x": 5, "y": 6, "mode": "color", "command": null}}},
                "specs": {"beast_mastery": {"nodes": {"Skill_1": {"enabled": true, "x": 30, "y": 200, "threshold": 175,
                    "min_delay": 25, "max_delay": 60, "mode": "brightness", "command": {"action": "tap", "key": "1"}}},
                    "node_overrides": {"Node_Target": {"x": 7}}}}}}}}});
        let rows = load_node_rows(&root, "P");
        assert_eq!(rows.len(), 23);
        assert_eq!(rows[0].x, "7", "專精覆寫優先");
        assert_eq!(rows[1].mode, "brightness");
        // 第二排沒資料：以 Skill_1 下方 26px、每格 28px 起算
        assert_eq!((rows[11].name.as_str(), rows[11].x.as_str(), rows[11].y.as_str()), ("Skill_S1", "30", "226"));
        assert_eq!(rows[12].x, "58");
        let mut rows = rows;
        rows[0].x = "9".into();
        rows[12].enabled = true;
        rows[1].max_delay = "10".into();
        assert!(save_node_rows(root.as_object_mut().unwrap(), "P", &rows).unwrap_err().contains("Min 不可大於 Max"));
        rows[1].max_delay = "70".into();
        let msg = save_node_rows(root.as_object_mut().unwrap(), "P", &rows).unwrap();
        assert!(msg.contains("個節點"));
        let cls = &root["profiles"]["P"]["classes"]["hunter"];
        assert_eq!(cls["shared"]["nodes"]["Node_Target"]["x"], 9);
        assert_eq!(cls["specs"]["beast_mastery"]["node_overrides"]["Node_Target"]["x"], 9);
        assert_eq!(cls["specs"]["beast_mastery"]["nodes"]["Skill_1"]["max_delay"], 70);
        assert_eq!(cls["specs"]["beast_mastery"]["nodes"]["Skill_S2"]["command"]["key"], "s2");
        assert!(cls["specs"]["beast_mastery"]["nodes"].get("Skill_S3").is_none(), "沒用到的第二排不建立");
    }

    #[test]
    fn character_levels_reads_snapshots_and_last_player() {
        let lua = r#"ESP32AssistBlocksDB = { ["playerSnapshot"] = { ["HUNTER"] = { ["playerName"] = "小獵", ["level"] = 15, ["updatedAt"] = 10 }, ["ROGUE"] = { ["playerName"] = "小賊", ["level"] = 5, ["updatedAt"] = 20 }, ["PRIEST"] = { ["level"] = 20 } }, ["lastPlayer"] = { ["playerName"] = "小賊", ["level"] = 6, ["updatedAt"] = 30 } }"#;
        let db = crate::eab_sync::parse_saved_variables_lua(lua).unwrap();
        let m = character_levels(&db);
        assert_eq!(m.get("小獵"), Some(&15));
        assert_eq!(m.get("小賊"), Some(&6));
        assert_eq!(m.get("#PRIEST"), Some(&20));
    }

    #[test]
    fn character_snapshot_and_roi_helpers() {
        let lua = r#"ESP32AssistBlocksDB = { ["lastPlayer"] = { ["playerName"] = "小獵", ["classFile"] = "HUNTER", ["level"] = 95, ["specName"] = "射擊" } }"#;
        let db = crate::eab_sync::parse_saved_variables_lua(lua).unwrap();
        let snap = snapshot_from_saved_vars(&db).unwrap();
        assert_eq!((snap.class_id.as_str(), snap.spec_id.as_deref(), snap.level), ("hunter", Some("marksmanship"), 90));
        let mut root = json!({"last_used": "A", "profiles": {"A": {"selected_class": "mage", "selected_spec": "frost",
            "classes": {"hunter": {"specs": {"marksmanship": {}, "beast_mastery": {}}}}}}});
        let msg = apply_character(root.as_object_mut().unwrap(), &snap).unwrap();
        assert!(msg.contains("小獵") && msg.contains("射擊") && msg.contains("Lv.90"), "{}", msg);
        assert_eq!(root["last_used"], "小獵");
        assert_eq!(root["profiles"]["小獵"]["selected_spec"], "marksmanship");
        assert_eq!(roi_from_corners((100, 50), (20, 10)).unwrap(), "20,10,80,40");
        let roi = roi_from_corners((20, 300), (220, 600)).unwrap();
        assert!(roi_from_corners((0, 0), (10, 100)).is_err());
        assert!(crate::party_healer::parse_roi(&roi).is_ok());
        assert!(crate::mark_icon::format_icon_roi(&roi).is_ok());
        assert!(class_dispel_hint("warrior").starts_with("ℹ 無一般驅散"));
        assert!(class_dispel_hint("xx").starts_with("提示"));
    }
}
