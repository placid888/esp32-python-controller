//! 視覺化 20 格技能條排程（移植 Python `action_bar_designer_ui.py` 的邏輯）與魔獸自建巨集
//! `macros-cache.txt` 解析（`eab_macros_parser.parse_wow_macros_cache` / `load_wow_custom_macros`）。

use crate::class_logic::{self, py_str, truthy, Ctx, Item, LibMacro, Rules};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub type SlotMap = BTreeMap<i64, Item>;

pub const TARGET_MODE_CHOICES: [(&str, &str); 14] = [
    ("any", "一般常駐（所有目標）"),
    ("control", "野外精英 / PvP 控場"),
    ("boss", "限王爆發（副本王/世界王）"),
    ("pvp", "PvP 敵對玩家專用"),
    ("group_ot", "組隊防 OT 消仇恨"),
    ("self_lowhp", "自身低血量緊急自補"),
    ("self_cc", "被控場 / 暈眩解控"),
    ("self_dispel_magic", "驅散自身魔法負面"),
    ("self_dispel_pd", "解除自身中毒 / 疾病"),
    ("self_dispel_pc", "解除自身中毒 / 詛咒"),
    ("self_dispel_curse", "解除自身詛咒"),
    ("self_dispel_disease", "解除自身疾病"),
    ("multi_cc_focus", "多怪專注目標控場 (A)"),
    ("multi_cc_auto", "多怪自動切目標控場 (B/二合一)"),
];

pub const CLASS_LABELS_ZH: [(&str, &str); 15] = [
    ("COMMON", "全職業通用"),
    ("MAGE", "法師"),
    ("HUNTER", "獵人"),
    ("WARRIOR", "戰士"),
    ("PALADIN", "聖騎士"),
    ("ROGUE", "盜賊"),
    ("WARLOCK", "術士"),
    ("DRUID", "德魯伊"),
    ("PRIEST", "牧師"),
    ("SHAMAN", "薩滿"),
    ("DEATHKNIGHT", "死亡騎士"),
    ("MONK", "武僧"),
    ("DEMONHUNTER", "惡魔獵人"),
    ("EVOKER", "喚能師"),
    ("WOW_CUSTOM", "遊戲自建巨集 (/m)"),
];

const AOE_ZONE_KEYS: [&str; 3] = ["S1", "S2", "S3"];
const MACRO_ZONE_KEYS: [&str; 2] = ["S9", "S0"];

pub fn class_label(k: &str) -> String {
    CLASS_LABELS_ZH.iter().find(|x| x.0 == k).map(|x| x.1.to_owned()).unwrap_or_else(|| k.to_owned())
}

pub fn slot_key_label(slot: i64) -> String {
    match slot {
        10 => "0".into(),
        1..=9 => slot.to_string(),
        20 => "S0".into(),
        11..=19 => format!("S{}", slot - 10),
        _ => slot.to_string(),
    }
}

fn int_or(v: Option<&Value>, default: i64) -> i64 {
    match v {
        Some(x) if truthy(Some(x)) => class_logic::py_int(x).unwrap_or(default),
        _ => default,
    }
}

fn first_truthy(item: &Item, keys: &[&str]) -> Value {
    keys.iter().filter_map(|k| item.get(*k)).find(|v| truthy(Some(v))).cloned().unwrap_or(Value::Null)
}

/// 依職業／專精／等級與專精參數建立預設 20 格與規則
pub fn build_default_bar_state(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, knobs: Option<&Item>, version: &str) -> (SlotMap, Rules) {
    let lv = level.clamp(1, 90);
    let validated = class_logic::validate_knob_values(ctx, class_id, spec_id, knobs, lv);
    let starter = class_logic::is_rogue_starter(class_id, lv);
    let include_utility = validated.get("include_utility_bar").map(|v| truthy(Some(v))).unwrap_or(true) && !starter;
    let mut base = class_logic::build_spec_slots(ctx, class_id, spec_id, lv, version, include_utility, Some(&validated));
    let mut row2 = if starter { Vec::new() } else { class_logic::row2_zone_slots(ctx, class_id, spec_id, lv, version, Some(&validated)) };
    if validated.get("use_eab_macros").map(|v| truthy(Some(v))).unwrap_or(true) {
        base = class_logic::attach_library_macros(&ctx.library, class_id, &base);
        row2 = class_logic::attach_library_macros(&ctx.library, class_id, &row2);
    }
    let mut rule_knobs = validated.clone();
    rule_knobs.insert("tactical_row2_enable".into(), json!(!row2.is_empty()));
    let rules = class_logic::build_slot_rules(ctx, class_id, spec_id, lv, Some(&rule_knobs), version);

    let mut map = SlotMap::new();
    for item in &base {
        let k = py_str(&item["key"]);
        let num = if k == "0" { 10 } else { k.parse().unwrap_or(0) };
        let macro_name = truthy(item.get("macroName"));
        let mut e = Map::new();
        e.insert("key".into(), json!(k));
        e.insert("slot".into(), json!(num));
        e.insert("name".into(), json!(item.get("name").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default()));
        e.insert("id".into(), first_truthy(item, &["id", "spell_id"]));
        e.insert("unlock_level".into(), json!(int_or(item.get("unlock_level"), 1)));
        e.insert("kind".into(), json!(if macro_name { "macro" } else { "spell" }));
        e.insert("zone".into(), json!(item.get("zone").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default()));
        if macro_name && truthy(item.get("macroBody")) {
            e.insert("macroName".into(), json!(py_str(&item["macroName"])));
            e.insert("macroBody".into(), json!(py_str(&item["macroBody"])));
        }
        map.insert(num, e);
    }
    for item in &row2 {
        let num = class_logic::py_int(&item["slot"]).unwrap_or(0);
        let macro_name = truthy(item.get("macroName"));
        let mut e = Map::new();
        e.insert("key".into(), json!(py_str(&item["key"])));
        e.insert("slot".into(), json!(num));
        e.insert("name".into(), json!(item.get("name").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default()));
        e.insert("id".into(), item.get("id").cloned().unwrap_or(Value::Null));
        e.insert("unlock_level".into(), json!(int_or(item.get("unlock_level"), 10)));
        e.insert("kind".into(), json!(if macro_name { "macro" } else { "spell" }));
        e.insert("note".into(), json!(item.get("note").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default()));
        e.insert("zone".into(), json!(item.get("zone").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default()));
        if truthy(item.get("clearIfMissing")) {
            e.insert("clearIfMissing".into(), json!(true));
        }
        if macro_name && truthy(item.get("macroBody")) {
            e.insert("macroName".into(), json!(py_str(&item["macroName"])));
            e.insert("macroBody".into(), json!(py_str(&item["macroBody"])));
        }
        map.insert(num, e);
    }
    (map, rules)
}

/// 交換兩格（技能／巨集與規則一起換）
pub fn swap_slots(map: &mut SlotMap, rules: &mut Rules, a: i64, b: i64) {
    let (ai, bi) = (map.remove(&a), map.remove(&b));
    let (ar, br) = (rules.remove(&a), rules.remove(&b));
    for (slot, item) in [(a, bi), (b, ai)] {
        if let Some(mut it) = item {
            it.insert("slot".into(), json!(slot));
            it.insert("key".into(), json!(slot_key_label(slot)));
            map.insert(slot, it);
        }
    }
    if let Some(r) = br {
        rules.insert(a, r);
    }
    if let Some(r) = ar {
        rules.insert(b, r);
    }
}

/// 從技能／巨集庫放入一格
pub fn place_item(map: &mut SlotMap, rules: &mut Rules, slot: i64, lib: &LibraryItem) {
    let k = slot_key_label(slot);
    let mut e = Map::new();
    e.insert("key".into(), json!(k));
    e.insert("slot".into(), json!(slot));
    e.insert("name".into(), json!(lib.name));
    e.insert("id".into(), lib.id.map(|v| json!(v)).unwrap_or(Value::Null));
    match &lib.body {
        Some(body) => {
            e.insert("kind".into(), json!("macro"));
            e.insert("macroName".into(), json!(lib.name));
            e.insert("macroBody".into(), json!(body));
            e.insert("note".into(), json!(lib.desc));
            rules.entry(slot).or_insert_with(|| json!({"checkRange": false}).as_object().cloned().unwrap_or_default());
        }
        None => {
            e.insert("kind".into(), json!("spell"));
            e.insert("unlock_level".into(), json!(lib.unlock_level.max(1)));
        }
    }
    map.insert(slot, e);
}

/// 選中格的規則設定（情境、免射程、參與亮燈）
pub fn set_slot_rule(rules: &mut Rules, slot: i64, target_mode: &str, no_range: bool, enabled: bool) {
    let mut r = rules.get(&slot).cloned().unwrap_or_default();
    if target_mode == "any" {
        r.remove("targetMode");
    } else {
        r.insert("targetMode".into(), json!(target_mode));
    }
    if no_range {
        r.insert("checkRange".into(), json!(false));
    } else {
        r.remove("checkRange");
    }
    if enabled {
        r.remove("enabled");
    } else {
        r.insert("enabled".into(), json!(false));
    }
    if r.is_empty() {
        rules.remove(&slot);
    } else {
        rules.insert(slot, r);
    }
}

pub fn rule_badge(ctx: &Ctx, map: &SlotMap, rules: &Rules, slot: i64) -> String {
    let Some(item) = map.get(&slot) else { return String::new() };
    let rule = rules.get(&slot);
    let mut parts: Vec<String> = Vec::new();
    if truthy(item.get("macroName")) {
        parts.push("巨集".into());
    }
    if rule.and_then(|r| r.get("enabled")) == Some(&json!(false)) {
        parts.push("不亮燈".into());
    } else if let Some(tm) = rule.and_then(|r| r.get("targetMode")).filter(|v| truthy(Some(v))).map(py_str) {
        if tm != "any" {
            parts.push(ctx.data.tactical_target_mode_labels.get(&tm).map(py_str).unwrap_or(tm));
        }
    }
    parts.join("·")
}

/// 技能／巨集庫的一項（巨集有 body）
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryItem {
    pub name: String,
    pub title: String,
    pub desc: String,
    pub body: Option<String>,
    pub id: Option<i64>,
    pub unlock_level: i64,
}

impl LibraryItem {
    pub fn from_macro(m: &LibMacro, prefix: Option<&str>) -> Self {
        Self {
            name: m.name.clone(),
            title: match prefix {
                Some(p) => format!("[{p}] {}", m.title),
                None => m.title.clone(),
            },
            desc: m.desc.clone(),
            body: Some(m.body.clone()),
            id: m.spell_id,
            unlock_level: 1,
        }
    }
}

// ------------------------------------------------------------------ macros-cache.txt

/// 解析魔獸 macros-cache.txt（`VER 3 <id> "名稱" "圖示"` … `END`），空內容的巨集略過
pub fn parse_wow_macros_cache(text: &str, scope: &str) -> Vec<LibMacro> {
    let mut out = Vec::new();
    let mut cur: Option<(String, String)> = None;
    let mut body: Vec<&str> = Vec::new();
    for line in text.lines() {
        match &cur {
            None => {
                if let Some(h) = parse_ver_line(line.trim()) {
                    cur = Some(h);
                    body.clear();
                }
            }
            Some((name, icon)) => {
                if line.trim() == "END" {
                    let b = body.join("\n").trim().to_owned();
                    if !name.is_empty() && !b.is_empty() {
                        out.push(LibMacro {
                            name: name.clone(),
                            title: format!("{name}（{scope}）"),
                            desc: format!("來自遊戲內 /m 巨集（{scope}）"),
                            body: b,
                            spell_id: None,
                            icon: icon.clone(),
                            category: "WOW_CUSTOM".into(),
                        });
                    }
                    cur = None;
                    body.clear();
                } else {
                    body.push(line);
                }
            }
        }
    }
    out
}

/// `^VER\s+\d+\s+\S+\s+"([^"]*)"\s+"([^"]*)"\s*$`
fn parse_ver_line(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("VER")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if digits == 0 || !rest[digits..].starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest[digits..].trim_start();
    let tok = rest.find(char::is_whitespace)?;
    let rest = rest[tok..].trim_start();
    let quoted = |s: &str| -> Option<(String, usize)> {
        let s2 = s.strip_prefix('"')?;
        let end = s2.find('"')?;
        Some((s2[..end].to_owned(), end + 2))
    };
    let (name, n1) = quoted(rest)?;
    let after = &rest[n1..];
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    let (icon, n2) = quoted(after.trim_start())?;
    if !after.trim_start()[n2..].trim().is_empty() {
        return None;
    }
    let icon = if icon.trim().is_empty() { "INV_MISC_QUESTIONMARK".to_owned() } else { icon.trim().to_owned() };
    Some((name.trim().to_owned(), icon))
}

fn collect_cache_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_cache_files(&p, out);
        } else if p.file_name().is_some_and(|n| n == "macros-cache.txt") {
            out.push(p);
        }
    }
}

/// 從 WTF 帳號與角色目錄讀遊戲內自建的巨集（同名同內容只留一份）
pub fn load_wow_custom_macros() -> Vec<LibMacro> {
    let Some(sv) = crate::eab_sync::find_saved_variables() else { return Vec::new() };
    let Some(account) = sv.ancestors().nth(2).map(Path::to_path_buf).filter(|p| p.is_dir()) else { return Vec::new() };
    let mut files = Vec::new();
    collect_cache_files(&account, &mut files);
    files.sort();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut found = Vec::new();
    for p in files {
        let Ok(rel) = p.strip_prefix(&account) else { continue };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let scope = if parts.len() == 1 { "帳號共用".to_owned() } else { format!("角色:{}", parts[parts.len() - 2]) };
        let Ok(bytes) = std::fs::read(&p) else { continue };
        for m in parse_wow_macros_cache(&String::from_utf8_lossy(&bytes), &scope) {
            if seen.insert((m.name.clone(), m.body.clone())) {
                found.push(m);
            }
        }
    }
    found
}

// ------------------------------------------------------------------ 同步

pub fn store_key(class_id: &str, spec_id: &str, level: i64) -> String {
    if class_logic::is_rogue_starter(class_id, level) {
        format!("{class_id}.starter")
    } else {
        format!("{class_id}.{spec_id}")
    }
}

/// 讀已存的自訂排法（`global.class_logic._custom_bars[class.spec]`）
pub fn saved_bar(profile: &Value, key: &str) -> Option<(SlotMap, Rules)> {
    let bar = profile["global"]["class_logic"]["_custom_bars"][key].as_object()?;
    let slots = bar.get("slots")?.as_object()?;
    let parse = |m: Option<&Map<String, Value>>| -> BTreeMap<i64, Item> {
        m.map(|m| m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_object()?.clone()))).collect()).unwrap_or_default()
    };
    Some((parse(Some(slots)), parse(bar.get("rules").and_then(Value::as_object))))
}

#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub ordered: Vec<Item>,
    pub enabled_keys: Vec<String>,
    pub row2_enabled: bool,
    pub title: String,
    pub spec_wow_id: i64,
}

/// 把 20 格排程寫進設定（對齊 Python `sync_designer_bar_to_game` 的設定部分）
#[allow(clippy::too_many_arguments)]
pub fn sync_to_profile(ctx: &Ctx, root: &mut Map<String, Value>, profile: &str, class_id: &str, spec_id: &str, level: i64, map: &SlotMap, rules: &Rules) -> Result<SyncOutcome, String> {
    let lv = level.clamp(1, 90);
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
    if !spec.get("nodes").is_some_and(Value::is_object) {
        spec.insert("nodes".into(), json!({}));
    }
    let nodes = spec["nodes"].as_object_mut().ok_or("nodes 格式錯誤")?;
    let mut ordered: Vec<Item> = Vec::new();
    let mut enabled: Vec<String> = Vec::new();
    let row2_any = (11..=20).any(|n| map.contains_key(&n));
    let off = |r: Option<&Item>| r.and_then(|r| r.get("enabled")) == Some(&json!(false));

    for (i, ch) in "1234567890".chars().enumerate() {
        let slot = i as i64 + 1;
        let key = ch.to_string();
        let item = map.get(&slot);
        let rule = rules.get(&slot);
        if let Some(it) = item {
            let mut e = it.clone();
            e.insert("slot".into(), json!(slot));
            e.insert("key".into(), json!(key));
            ordered.push(e);
        }
        if let Some(node) = nodes.get_mut(&format!("Skill_{key}")).and_then(Value::as_object_mut) {
            match item {
                Some(it) if !off(rule) => {
                    node.insert("enabled".into(), json!(true));
                    let dot = rule.is_some_and(|r| truthy(r.get("dotLockSec")));
                    node.insert("post_dispatch_cooldown_ms".into(), json!(if dot { 1200 } else { 220 }));
                    node.insert("draft_skill_name".into(), it.get("name").cloned().unwrap_or(json!("")));
                    enabled.push(key.clone());
                }
                _ => {
                    node.insert("enabled".into(), json!(false));
                }
            }
        }
    }
    let xy = |n: Option<&Value>, k: &str, d: i64| n.and_then(|n| n.get(k)).and_then(class_logic::py_int).unwrap_or(d);
    let s1 = nodes.get("Skill_1").cloned();
    let s2 = nodes.get("Skill_2").cloned();
    let (row1_x, row1_y) = (xy(s1.as_ref(), "x", 24), xy(s1.as_ref(), "y", 194));
    let mut step_x = if s2.is_some() { xy(s2.as_ref(), "x", row1_x + 28) - row1_x } else { 28 };
    if step_x <= 0 {
        step_x = 28;
    }
    for (idx, ch) in "1234567890".chars().enumerate() {
        let slot = 11 + idx as i64;
        let label = format!("S{ch}");
        let node_name = format!("Skill_{label}");
        let item = map.get(&slot);
        let rule = rules.get(&slot);
        let Some(it) = item else {
            if let Some(n) = nodes.get_mut(&node_name).and_then(Value::as_object_mut) {
                n.insert("enabled".into(), json!(false));
            }
            continue;
        };
        let mut e = it.clone();
        e.insert("slot".into(), json!(slot));
        e.insert("key".into(), json!(label));
        ordered.push(e);
        if !off(rule) && !MACRO_ZONE_KEYS.contains(&label.as_str()) {
            let mut n = nodes.get(&node_name).and_then(Value::as_object).cloned().unwrap_or_default();
            for (k, v) in [
                ("mode", json!("color")),
                ("r", json!(0)),
                ("g", json!(255)),
                ("b", json!(0)),
                ("tolerance", json!(25)),
                ("sample_mode", json!("3x3")),
                ("threshold", json!(175)),
                ("min_delay", json!(25)),
                ("max_delay", json!(60)),
            ] {
                n.entry(k).or_insert(v);
            }
            n.insert("x".into(), json!(row1_x + idx as i64 * step_x));
            n.insert("y".into(), json!(row1_y + 26));
            n.insert("enabled".into(), json!(true));
            n.insert("post_dispatch_cooldown_ms".into(), json!(400));
            n.insert("draft_skill_name".into(), it.get("name").cloned().unwrap_or(json!("")));
            n.insert("command".into(), class_logic::skill_command(&label));
            nodes.insert(node_name, Value::Object(n));
            enabled.push(label);
        } else if let Some(n) = nodes.get_mut(&node_name).and_then(Value::as_object_mut) {
            n.insert("enabled".into(), json!(false));
        }
    }

    // 群怪白名單：AoE 區 S1~S3，再接專精推薦的第一排群怪技能（依名稱找新鍵位）
    let mut aoe_head: Vec<String> = AOE_ZONE_KEYS.iter().filter(|k| enabled.iter().any(|e| e == *k)).map(|k| format!("Skill_{k}")).collect();
    let mut by_name: BTreeMap<String, String> = BTreeMap::new();
    for v in map.values() {
        let k = v.get("key").map(py_str).unwrap_or_default();
        if "1234567890".contains(k.as_str()) {
            by_name.insert(v.get("name").filter(|x| truthy(Some(x))).map(py_str).unwrap_or_default(), k);
        }
    }
    let plan = class_logic::zone_plan(ctx, class_id, spec_id, lv, "retail", None);
    for name in class_logic::aoe_zone_priority(ctx, class_id, spec_id, lv, "retail", None, None) {
        let key = name.strip_prefix("Skill_").unwrap_or(&name).to_owned();
        if key.len() == 1 && "1234567890".contains(key.as_str()) {
            let plan_name = plan.iter().find(|x| py_str(&x["key"]) == key).map(|x| py_str(&x["name"])).unwrap_or_default();
            if let Some(nk) = by_name.get(&plan_name) {
                let full = format!("Skill_{nk}");
                if enabled.contains(nk) && !aoe_head.contains(&full) {
                    aoe_head.push(full);
                }
            }
        }
    }
    spec.insert("skill_priority".into(), json!(crate::talent_guide::SKILL_PRIORITY));
    if !spec.get("aoe_mode").is_some_and(Value::is_object) {
        spec.insert("aoe_mode".into(), json!({}));
    }
    spec["aoe_mode"].as_object_mut().ok_or("aoe_mode 格式錯誤")?.insert("skill_priority".into(), json!(aoe_head));

    if !prof.get("global").is_some_and(Value::is_object) {
        prof.insert("global".into(), json!({}));
    }
    let g = prof["global"].as_object_mut().ok_or("global 格式錯誤")?;
    if !g.get("class_logic").is_some_and(Value::is_object) {
        g.insert("class_logic".into(), json!({}));
    }
    let logic = g["class_logic"].as_object_mut().ok_or("class_logic 格式錯誤")?;
    if !logic.get("_custom_bars").is_some_and(Value::is_object) {
        logic.insert("_custom_bars".into(), json!({}));
    }
    let to_obj = |m: &BTreeMap<i64, Item>| -> Value { Value::Object(m.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect()) };
    logic["_custom_bars"]
        .as_object_mut()
        .ok_or("_custom_bars 格式錯誤")?
        .insert(store_key(class_id, spec_id, lv), json!({"slots": to_obj(map), "rules": to_obj(rules)}));

    let d = ctx.data;
    let starter = class_logic::is_rogue_starter(class_id, lv);
    let cname = d.class_def(class_id).map(|c| c.name.clone()).unwrap_or_else(|| class_id.to_owned());
    let sname = if starter { "新手期".to_owned() } else { d.spec_def(class_id, spec_id).map(|s| s.name.clone()).unwrap_or_else(|| spec_id.to_owned()) };
    Ok(SyncOutcome {
        ordered,
        enabled_keys: enabled,
        row2_enabled: row2_any,
        title: format!("{cname}・{sname}（Lv.{lv}｜視覺技能條）"),
        spec_wow_id: if starter { 0 } else { class_logic::spec_wow_id(d, class_id, spec_id) },
    })
}

pub struct SyncReport {
    pub outcome: SyncOutcome,
    pub backup: PathBuf,
    pub pending_ok: bool,
    pub pending_error: Option<String>,
    pub detail: String,
}

/// 寫設定（先備份）＋產生並寫入 Pending.lua（含按鍵綁定與 /eab 色塊需求）
#[allow(clippy::too_many_arguments)]
pub fn sync_designer_bar(ctx: &Ctx, config: &Path, backup_dir: &Path, profile: &str, class_id: &str, spec_id: &str, level: i64, map: &SlotMap, rules: &Rules) -> Result<SyncReport, String> {
    let mut outcome = None;
    let mut after = Value::Null;
    let (backup, _) = crate::profile_admin::modify_config(config, backup_dir, |root| {
        let o = sync_to_profile(ctx, root, profile, class_id, spec_id, level, map, rules)?;
        after = root["profiles"][profile].clone();
        let t = o.title.clone();
        outcome = Some(o);
        Ok(t)
    })?;
    let outcome = outcome.ok_or("同步結果遺失")?;
    let inputs = crate::game_bindings::BindingInputs::from_profile(&after, class_id, spec_id);
    let (bindings, binding_notes) = crate::game_bindings::required_bindings(&inputs);
    let (blocks, block_notes) = crate::game_bindings::required_blocks(&inputs.aoe, class_id, None);
    let token = class_logic::local_token();
    let lua = class_logic::render_pending_bar_lua(&class_logic::PendingLayout {
        class_id,
        slots: &outcome.ordered,
        rules,
        title: &outcome.title,
        token: &token,
        spec_wow_id: outcome.spec_wow_id,
        row2_enabled: outcome.row2_enabled,
        bindings: &bindings,
        eab_blocks: &blocks,
    });
    let (pending_ok, pending_error, detail) = match class_logic::write_pending_lua_file(&lua, backup_dir) {
        Ok((_, sync, err)) => (true, None, crate::game_bindings::describe(sync.as_ref(), err.as_deref(), &block_notes, &bindings, &binding_notes)),
        Err(e) => (false, Some(e), String::new()),
    };
    Ok(SyncReport { outcome, backup, pending_ok, pending_error, detail })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx<'static> {
        let g: Value = serde_json::from_str(include_str!("../data/class_logic_golden.json")).unwrap();
        Ctx { data: class_logic::data(), custom_spellbook: json!({}), library: serde_json::from_value(g["library"].clone()).unwrap(), known: Default::default() }
    }

    #[test]
    fn default_state_matches_python() {
        let g: Value = serde_json::from_str(include_str!("../data/bar_golden.json")).unwrap();
        let c = ctx();
        let mut fails = Vec::new();
        for case in g["cases"].as_array().unwrap() {
            let (cid, sid, lv) = (case["class_id"].as_str().unwrap(), case["spec_id"].as_str().unwrap(), case["level"].as_i64().unwrap());
            let knobs: Option<Item> = (case["variant"] == "plain")
                .then(|| json!({"use_eab_macros": false, "include_utility_bar": false}).as_object().cloned().unwrap());
            // 盜賊新手期鍵 2 已依遊戲法術書調整，刻意與 Python 不同（見 class_logic 測試）
            if crate::class_logic::is_rogue_starter(cid, lv) {
                continue;
            }
            let (slots, rules) = build_default_bar_state(&c, cid, sid, lv, knobs.as_ref(), "retail");
            let sj: Value = Value::Object(slots.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect());
            let rj: Value = Value::Object(rules.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect());
            if sj != case["slots"] {
                fails.push(format!("{cid}.{sid}@{lv}/{}: slots\n{sj}\nvs\n{}", case["variant"], case["slots"]));
            }
            if rj != case["rules"] {
                fails.push(format!("{cid}.{sid}@{lv}/{}: rules", case["variant"]));
            }
        }
        assert!(fails.is_empty(), "{} 個不一致：\n{}", fails.len(), fails.iter().take(2).cloned().collect::<Vec<_>>().join("\n"));
        let parsed = parse_wow_macros_cache(g["cache_sample"].as_str().unwrap(), "角色:測試");
        let want = g["cache_parsed"].as_array().unwrap();
        assert_eq!(parsed.len(), want.len());
        for (a, b) in parsed.iter().zip(want) {
            assert_eq!(json!(a.name), b["name"]);
            assert_eq!(json!(a.title), b["title"]);
            assert_eq!(json!(a.desc), b["desc"]);
            assert_eq!(json!(a.body), b["body"]);
            assert_eq!(json!(a.icon), b["icon"]);
        }
    }

    #[test]
    fn swap_place_and_rules() {
        let c = ctx();
        let (mut m, mut r) = build_default_bar_state(&c, "hunter", "beast_mastery", 90, None, "retail");
        let (a, b) = (m[&1]["name"].clone(), m[&2]["name"].clone());
        swap_slots(&mut m, &mut r, 1, 2);
        assert_eq!(m[&1]["name"], b);
        assert_eq!(m[&2]["name"], a);
        assert_eq!(m[&2]["key"], "2");
        m.remove(&20);
        swap_slots(&mut m, &mut r, 3, 20);
        assert!(!m.contains_key(&3));
        assert_eq!(m[&20]["key"], "S0");
        let lib = LibraryItem { name: "爆發".into(), title: String::new(), desc: "d".into(), body: Some("/cast X".into()), id: None, unlock_level: 1 };
        r.remove(&5);
        place_item(&mut m, &mut r, 5, &lib);
        assert_eq!(m[&5]["macroBody"], "/cast X");
        assert_eq!(r[&5]["checkRange"], false);
        set_slot_rule(&mut r, 5, "any", false, true);
        assert!(!r.contains_key(&5));
        set_slot_rule(&mut r, 5, "boss", true, false);
        assert_eq!(r[&5]["targetMode"], "boss");
        assert_eq!(r[&5]["enabled"], false);
    }

    #[test]
    fn sync_updates_nodes_bars_and_aoe() {
        let c = ctx();
        let (m, r) = build_default_bar_state(&c, "hunter", "beast_mastery", 90, None, "retail");
        let nodes: Map<String, Value> = (1..=10)
            .map(|i| (format!("Skill_{}", slot_key_label(i)), json!({"enabled": false, "x": 24 + (i - 1) * 30, "y": 200})))
            .collect();
        let mut root = json!({"profiles": {"P": {"global": {}, "classes": {"hunter": {"specs": {"beast_mastery": {"nodes": nodes}}}}}}})
            .as_object()
            .cloned()
            .unwrap();
        let o = sync_to_profile(&c, &mut root, "P", "hunter", "beast_mastery", 90, &m, &r).unwrap();
        assert!(o.title.contains("視覺技能條"));
        let sp = &root["profiles"]["P"]["classes"]["hunter"]["specs"]["beast_mastery"];
        assert_eq!(sp["nodes"]["Skill_1"]["enabled"], true);
        if o.enabled_keys.iter().any(|k| k == "S1") {
            assert_eq!(sp["nodes"]["Skill_S1"]["x"], 24);
            assert_eq!(sp["nodes"]["Skill_S1"]["y"], 226);
            assert_eq!(sp["nodes"]["Skill_S2"]["x"], 54);
            assert_eq!(sp["aoe_mode"]["skill_priority"][0], "Skill_S1");
        }
        assert!(root["profiles"]["P"]["global"]["class_logic"]["_custom_bars"]["hunter.beast_mastery"]["slots"]["1"].is_object());
        let saved = saved_bar(&root["profiles"]["P"], "hunter.beast_mastery").unwrap();
        assert_eq!(saved.0, m);
    }
}
