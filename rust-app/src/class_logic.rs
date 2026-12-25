//! 職業循環一鍵套用（Phase 19 批次 3，1:1 移植 Python `class_logic_presets.py` 與 `wow_spellbook.get_spells`）。
//!
//! - 靜態資料（專精邏輯、技能書、天賦熱鍵、施法資料…）由 `tools/export_class_logic_data.py` 匯出成
//!   `data/class_logic_data.json` 內嵌進程式，執行時不需要 Python。
//! - 技能格、規則與巨集都用 `serde_json::Map` 表示，欄位名稱與 Python dict 完全相同，
//!   `data/class_logic_golden.json` 的 240 組 Python 輸出直接拿來比對。
//! - 會讀寫檔案的部分（自訂技能書、/eab 巨集庫、Pending.lua、設定檔）集中在檔案後段。

use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub type Item = Map<String, Value>;

const KEY_ORDER: &str = "1234567890";
const AOE_ZONE_KEYS: [&str; 3] = ["S1", "S2", "S3"];
const EXT_ZONE_KEYS: [&str; 2] = ["S4", "S5"];
const DISPEL_ZONE_KEY: &str = "S6";
const CC_ZONE_KEY: &str = "S7";
const MOBILITY_ZONE_KEY: &str = "S8";
const MACRO_ZONE_KEYS: [&str; 2] = ["S9", "S0"];

// ------------------------------------------------------------------ 內嵌資料

#[derive(Debug, Clone, Deserialize)]
pub struct Knob {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub default: Value,
    pub min_val: i64,
    pub max_val: i64,
    pub unit: String,
    pub hint: String,
    pub choices: Vec<(String, String)>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecLogic {
    pub summary: String,
    pub knobs: Vec<Knob>,
    pub slot_templates: Vec<(String, Item)>,
    pub utility_keys: Vec<String>,
    pub show_hunter_barbed: bool,
    pub show_hunter_mark: bool,
    pub default_combat_mode: Option<String>,
    pub heal_keys: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecDef {
    pub id: String,
    pub name: String,
    pub role: String,
    /// class_registry：建議的小隊支援策略（None 時依定位決定）
    #[serde(default)]
    pub default_party_strategy: Option<String>,
    /// class_registry：小隊支援設定提示
    #[serde(default)]
    pub party_support_hint: String,
    /// class_registry：預設分組（例如 `hunter_barbed` 顯示鋒銳射擊節奏）
    #[serde(default)]
    #[allow(dead_code)]
    pub preset_group: Option<String>,
}

/// 小隊支援策略中文名稱（Python profile_ui `HEALER_STRATEGY_LABELS`）
pub const HEALER_STRATEGY_LABELS: [(&str, &str); 5] = [
    ("holy", "神聖直補"),
    ("discipline", "戒律救贖"),
    ("direct_heal", "通用直覺補血"),
    ("preventive_heal", "通用預鋪HoT/盾"),
    ("ally_utility", "隊友支援(誤導/保命)"),
];

pub fn healer_strategy_label(id: &str) -> &str {
    HEALER_STRATEGY_LABELS.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or(id)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClassDef {
    pub id: String,
    pub name: String,
    pub classic_available: bool,
    pub specs: Vec<SpecDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameVersion {
    #[allow(dead_code)]
    pub name: String,
    pub max_level: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct TalentSpec {
    hotkeys: Vec<Item>,
}

#[derive(Debug, Clone, Deserialize)]
struct Talents {
    spec_ids: HashMap<String, Value>,
    draft: Value,
    specs: HashMap<String, TalentSpec>,
}

/// 還沒選專精時（未滿 10 級）的循環
#[derive(Debug, Deserialize)]
struct Starter {
    logic: SpecLogic,
    slots: Vec<Item>,
}

#[derive(Debug, Deserialize)]
pub struct ClassLogicData {
    /// 職業 → 新手期循環；沒列到的職業用專精循環扣掉還沒解鎖的技能
    #[serde(skip)]
    starters: HashMap<String, Starter>,
    pub class_icons: HashMap<String, String>,
    pub classes: Vec<ClassDef>,
    spec_logic: HashMap<String, SpecLogic>,
    #[allow(dead_code)]
    pub tactical_target_mode_labels: Map<String, Value>,
    warlock_multi_cc_choices: Vec<(String, String)>,
    warlock_seduce_macros: HashMap<String, (String, String, String)>,
    tactical_row2_presets: HashMap<String, Vec<Item>>,
    rotation_ext_presets: HashMap<String, Vec<Item>>,
    aoe_only_spells: HashMap<String, Vec<String>>,
    dispel_spells: Vec<String>,
    game_versions: HashMap<String, GameVersion>,
    spellbook: Value,
    aoe_priority_presets: Value,
    spec_rotation_guides: HashMap<String, HashMap<String, String>>,
    healer_key_guides: HashMap<String, Vec<(String, String, String)>>,
    talents: HashMap<String, Talents>,
    spell_info: HashMap<String, Item>,
    spell_reference_ids: HashMap<String, HashMap<String, String>>,
    /// 技能 ID → (冷卻秒數, 充能層數)
    pub(crate) spell_cooldowns: HashMap<String, (f64, i64)>,
}

pub fn data() -> &'static ClassLogicData {
    static DATA: OnceLock<ClassLogicData> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut d: ClassLogicData = serde_json::from_str(include_str!("../data/class_logic_data.json"))
            .expect("內嵌 class_logic_data.json 格式錯誤");
        // 職業圖示：去掉字型沒有的變體選擇符（U+FE0F 會畫成方框），並替換字型缺字的圖示
        for icon in d.class_icons.values_mut() {
            *icon = icon.replace('\u{FE0F}', "").replace('🏹', "🎯").replace('🥋', "☯");
        }
        d.starters = serde_json::from_str(include_str!("../data/starter_logic.json")).expect("內嵌 starter_logic.json 格式錯誤");
        d
    })
}

impl ClassLogicData {
    pub fn class_def(&self, class_id: &str) -> Option<&ClassDef> {
        self.classes.iter().find(|c| c.id == class_id)
    }

    pub fn spec_def(&self, class_id: &str, spec_id: &str) -> Option<&SpecDef> {
        self.class_def(class_id)?.specs.iter().find(|s| s.id == spec_id)
    }

    /// 建議的小隊支援策略（Python `class_registry.recommended_party_strategy`）
    pub fn recommended_party_strategy(&self, class_id: &str, spec_id: &str) -> &str {
        match self.spec_def(class_id, spec_id) {
            Some(s) => match &s.default_party_strategy {
                Some(st) if !st.is_empty() => st,
                _ if s.role == "healer" => "direct_heal",
                _ => "ally_utility",
            },
            None => "ally_utility",
        }
    }

    /// 小隊支援提示文字（Python profile_ui `party_healer_hint_var`）
    pub fn party_support_hint(&self, class_id: &str, spec_id: &str) -> String {
        let Some(s) = self.spec_def(class_id, spec_id) else {
            return String::new();
        };
        let hint = if s.party_support_hint.is_empty() {
            format!("建議策略：{}", healer_strategy_label(self.recommended_party_strategy(class_id, spec_id)))
        } else {
            s.party_support_hint.clone()
        };
        format!("[{}] {}", s.name, hint)
    }

    pub fn max_level_for(&self, version: &str) -> i64 {
        self.game_versions
            .get(version)
            .or_else(|| self.game_versions.get("retail"))
            .map(|v| v.max_level)
            .unwrap_or(90)
    }

    pub fn rotation_guide(&self, class_id: &str, spec_id: &str) -> Option<&HashMap<String, String>> {
        self.spec_rotation_guides.get(&format!("{class_id}.{spec_id}"))
    }

    pub fn healer_keys(&self, class_id: &str, spec_id: &str) -> &[(String, String, String)] {
        self.healer_key_guides
            .get(&format!("{class_id}.{spec_id}"))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

// ------------------------------------------------------------------ Python 值語意小工具

/// Python `str(v)`
pub fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let f = n.as_f64().unwrap_or(0.0);
                if f.fract() == 0.0 && f.abs() < 1e16 {
                    format!("{f:.1}")
                } else {
                    f.to_string()
                }
            }
        }
        other => other.to_string(),
    }
}

/// Python 真值判斷
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Python `int(v)`（失敗回傳 None）
pub fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn get_str(item: &Item, key: &str) -> String {
    item.get(key).map(py_str).unwrap_or_default()
}

/// Python `int(item.get(key) or default)`
fn get_int_or(item: &Item, key: &str, default: i64) -> i64 {
    if truthy(item.get(key)) {
        item.get(key).and_then(py_int).unwrap_or(default)
    } else {
        default
    }
}

/// `item.get('id') or item.get('spell_id')`
fn first_truthy<'a>(item: &'a Item, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().filter_map(|k| item.get(*k)).find(|v| truthy(Some(v)))
}

fn is_row_key(k: &str, set: &str) -> bool {
    !k.is_empty() && set.contains(k)
}

pub fn base_name(name: &str) -> String {
    let cut = match name.find(['/', '／']) {
        Some(i) => name[..i].trim_end(),
        None => name,
    };
    cut.split('（').next().unwrap_or("").trim().to_owned()
}

pub fn zone_slot_number(key: &str) -> Option<i64> {
    if key.to_ascii_uppercase().starts_with('S') {
        let d = &key[1..];
        if d == "0" {
            return Some(20);
        }
        return d.parse::<i64>().ok().map(|n| 10 + n);
    }
    if key == "0" {
        return Some(10);
    }
    key.parse::<i64>().ok()
}

fn with_key(item: &Item, key: &str, zone: &str) -> Item {
    let mut out = item.clone();
    out.insert("key".into(), json!(key));
    out.insert("slot".into(), zone_slot_number(key).map(Value::from).unwrap_or(Value::Null));
    out.insert("zone".into(), json!(zone));
    out
}

// ------------------------------------------------------------------ 技能書（wow_spellbook.get_spells）

#[derive(Debug, Clone, PartialEq)]
pub struct SpellEntry {
    pub unlock_level: i64,
    pub key: String,
    pub name: String,
    pub role: String,
    pub priority: i64,
}

/// `level`／`upcoming`／`recommended_priority`／`is_custom` 留給技能書頁（spec_ui 移植）使用
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct Spells {
    pub level: i64,
    pub unlocked: Vec<SpellEntry>,
    pub upcoming: Vec<SpellEntry>,
    pub all_levels: Vec<SpellEntry>,
    pub recommended_priority: String,
    pub recommended_aoe_priority: String,
    pub is_custom: bool,
}

fn key_index(k: &str) -> usize {
    if k.is_empty() {
        return 0;
    }
    KEY_ORDER.find(k).unwrap_or(99)
}

fn validate_custom_entry(item: &Value, max_lv: i64) -> Option<SpellEntry> {
    let o = item.as_object()?;
    let unlock = py_int(o.get("unlock_level")?)?;
    let key = py_str(o.get("key")?);
    let name = py_str(o.get("name")?);
    let role = o.get("role").map(py_str).unwrap_or_default();
    let priority = py_int(o.get("priority")?)?;
    if !(1..=max_lv).contains(&unlock) {
        return None;
    }
    if key.chars().count() != 1 || !KEY_ORDER.contains(key.as_str()) {
        return None;
    }
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 40 {
        return None;
    }
    if !(0..=99).contains(&priority) {
        return None;
    }
    let role: String = role.trim().chars().take(60).collect();
    Some(SpellEntry { unlock_level: unlock, key, name, role, priority })
}

fn parse_entries(v: &Value) -> Vec<SpellEntry> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(SpellEntry {
                        unlock_level: e.get("unlock_level")?.as_i64()?,
                        key: e.get("key")?.as_str()?.to_owned(),
                        name: e.get("name")?.as_str()?.to_owned(),
                        role: e.get("role")?.as_str()?.to_owned(),
                        priority: e.get("priority")?.as_i64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Python `class_book.get(spec) or class_book.get('_default') or next(iter(values), [])`
fn pick_book<'a>(book: &'a Value, spec_id: &str) -> Option<&'a Value> {
    let o = book.as_object()?;
    for k in [spec_id, "_default"] {
        if let Some(v) = o.get(k) {
            if truthy(Some(v)) {
                return Some(v);
            }
        }
    }
    o.values().next()
}

pub fn get_raw_entries(ctx: &Ctx, version: &str, class_id: &str, spec_id: &str) -> (Vec<SpellEntry>, bool) {
    let d = ctx.data;
    let v = if d.spellbook.get(version).is_some() { version } else { "retail" };
    if let Some(saved) = ctx.custom_spellbook.get(v).and_then(|x| x.get(class_id)).and_then(|x| x.get(spec_id)) {
        if let Some(arr) = saved.as_array() {
            let max_lv = d.max_level_for(v);
            let parsed: Vec<SpellEntry> = arr.iter().filter_map(|i| validate_custom_entry(i, max_lv)).collect();
            if !parsed.is_empty() {
                return (parsed, true);
            }
        }
    }
    let class_book = d
        .spellbook
        .get(v)
        .and_then(|x| x.get(class_id))
        .filter(|b| truthy(Some(b)))
        .or_else(|| d.spellbook.get("retail").and_then(|x| x.get(class_id)));
    let entries = class_book.and_then(|b| pick_book(b, spec_id)).map(parse_entries).unwrap_or_default();
    (entries, false)
}

fn resolve_aoe_priority(d: &ClassLogicData, version: &str, class_id: &str, spec_id: &str, keys: &[String]) -> String {
    let v = if d.aoe_priority_presets.get(version).is_some() { version } else { "retail" };
    let class_presets = d
        .aoe_priority_presets
        .get(v)
        .and_then(|x| x.get(class_id))
        .filter(|b| truthy(Some(b)))
        .or_else(|| d.aoe_priority_presets.get("retail").and_then(|x| x.get(class_id)));
    let raw_order: Vec<String> = class_presets
        .and_then(|o| o.as_object())
        .and_then(|o| {
            [spec_id, "_default"]
                .iter()
                .filter_map(|k| o.get(*k))
                .find(|v| truthy(Some(v)))
        })
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let unlocked: HashSet<&String> = keys.iter().collect();
    let mut filtered: Vec<String> = Vec::new();
    for k in raw_order {
        if unlocked.contains(&k) && !filtered.contains(&k) {
            filtered.push(k);
        }
    }
    if !filtered.is_empty() {
        return filtered.join(",");
    }
    if keys.is_empty() {
        "1,2,3".into()
    } else {
        keys.join(",")
    }
}

pub fn get_spells(ctx: &Ctx, version: &str, class_id: &str, spec_id: &str, level: i64) -> Spells {
    let d = ctx.data;
    let v = if d.spellbook.get(version).is_some() { version } else { "retail" };
    let (mut entries, is_custom) = get_raw_entries(ctx, v, class_id, spec_id);
    let lv = level.clamp(1, d.max_level_for(v));

    // old_to_new 保持插入順序（Python dict）
    let mut old_to_new: Vec<(String, String)> = Vec::new();
    if !is_custom {
        let mut ranked = entries.clone();
        ranked.sort_by_key(|s| (s.priority, key_index(&s.key), s.unlock_level));
        let mut remapped = Vec::new();
        for (idx, s) in ranked.iter().enumerate() {
            let new_key = if idx < KEY_ORDER.len() { KEY_ORDER[idx..idx + 1].to_owned() } else { s.key.clone() };
            if !old_to_new.iter().any(|(o, _)| *o == s.key) {
                old_to_new.push((s.key.clone(), new_key.clone()));
            }
            remapped.push(SpellEntry { key: new_key, priority: idx as i64, ..s.clone() });
        }
        entries = remapped;
    } else {
        old_to_new = KEY_ORDER.chars().map(|c| (c.to_string(), c.to_string())).collect();
    }

    let unlocked: Vec<SpellEntry> = entries.iter().filter(|s| s.unlock_level <= lv && s.key != "-").cloned().collect();
    let mut upcoming: Vec<SpellEntry> = entries.iter().filter(|s| s.unlock_level > lv && s.key != "-").cloned().collect();
    upcoming.sort_by_key(|s| (s.unlock_level, key_index(&s.key)));
    let mut unlocked_by_key = unlocked;
    unlocked_by_key.sort_by_key(|s| key_index(&s.key));
    let mut all_levels = entries.clone();
    all_levels.sort_by_key(|s| (s.unlock_level, key_index(&s.key)));
    let seen_keys: Vec<String> =
        unlocked_by_key.iter().filter(|s| is_row_key(&s.key, KEY_ORDER)).map(|s| s.key.clone()).collect();

    let olds: Vec<String> = old_to_new.iter().map(|(o, _)| o.clone()).collect();
    let raw_aoe = resolve_aoe_priority(d, v, class_id, spec_id, &olds);
    let mut aoe_mapped: Vec<String> = Vec::new();
    for k in raw_aoe.split(',') {
        let nk = old_to_new.iter().find(|(o, _)| o == k).map(|(_, n)| n.clone()).unwrap_or_else(|| k.to_owned());
        if seen_keys.contains(&nk) && !aoe_mapped.contains(&nk) {
            aoe_mapped.push(nk);
        }
    }
    let fallback = if seen_keys.is_empty() { "1,2,3".to_owned() } else { seen_keys.join(",") };
    upcoming.truncate(3);
    Spells {
        level: lv,
        unlocked: unlocked_by_key,
        upcoming,
        all_levels,
        recommended_priority: fallback.clone(),
        recommended_aoe_priority: if aoe_mapped.is_empty() { fallback } else { aoe_mapped.join(",") },
        is_custom,
    }
}

// ------------------------------------------------------------------ /eab 巨集庫

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LibMacro {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub desc: String,
    pub body: String,
    pub spell_id: Option<i64>,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub category: String,
}

pub type MacroLibrary = HashMap<String, Vec<LibMacro>>;

/// 執行環境：內嵌資料＋使用者自訂技能書＋目前的 /eab 巨集庫
pub struct Ctx<'a> {
    pub data: &'a ClassLogicData,
    pub custom_spellbook: Value,
    pub library: MacroLibrary,
    /// 遊戲內已學會的技能（`playerSnapshot[職業].knownSpells`），鍵為本程式的職業 ID
    pub known: HashMap<String, KnownSpells>,
}

/// 某職業在遊戲法術書裡已學會的主動技能（ID 與名稱）
#[derive(Debug, Clone, Default)]
pub struct KnownSpells {
    pub ids: HashSet<i64>,
    pub names: HashSet<String>,
    /// 記錄當時的角色等級；每個職業只存一份，可能是另一個高等級角色的
    pub level: i64,
}

const ALL_CLASS_IDS: [&str; 13] = [
    "warrior", "paladin", "hunter", "rogue", "priest", "death_knight", "shaman", "mage", "warlock", "monk", "druid",
    "demon_hunter", "evoker",
];

/// 讀 /eab 存檔裡各職業的已學技能（找不到存檔就回傳空表，等同沿用資料表的解鎖等級）
pub fn load_known_spells() -> HashMap<String, KnownSpells> {
    let Some(path) = crate::eab_sync::find_saved_variables() else { return HashMap::new() };
    let Ok(bytes) = std::fs::read(&path) else { return HashMap::new() };
    let Ok(db) = crate::eab_sync::parse_saved_variables_lua(&String::from_utf8_lossy(&bytes)) else { return HashMap::new() };
    let db = Value::Object(db.iter().map(|(k, v)| (k.clone(), crate::talent_guide::lua_to_json(v))).collect());
    known_spells_from_db(&db)
}

pub fn known_spells_from_db(db: &Value) -> HashMap<String, KnownSpells> {
    let mut out = HashMap::new();
    for cid in ALL_CLASS_IDS {
        let snap = &db["playerSnapshot"][crate::eab_sync::class_id_to_wow(cid)];
        let Some(m) = snap["knownSpells"].as_object() else { continue };
        let mut k = KnownSpells { level: snap["level"].as_i64().unwrap_or(0), ..Default::default() };
        for (id, name) in m {
            if let Ok(i) = id.trim().parse::<i64>() {
                k.ids.insert(i);
            }
            if let Some(n) = name.as_str() {
                k.names.insert(n.to_owned());
            }
        }
        out.insert(cid.to_owned(), k);
    }
    out
}

impl Ctx<'_> {
    /// 遊戲法術書顯示已學會（依 ID 或名稱）
    pub fn knows(&self, class_id: &str, item: &Item) -> bool {
        let Some(k) = self.known.get(class_id) else { return false };
        let id = item.get("id").or_else(|| item.get("spell_id")).and_then(Value::as_i64).unwrap_or(0);
        (id > 0 && k.ids.contains(&id)) || k.names.contains(&get_str(item, "name"))
    }
}

impl Ctx<'static> {
    /// 讀取 `python/custom_spellbook.json` 與最新的 `ESP32AssistBlocks_MacrosData.lua`
    pub fn load(python_dir: Option<&Path>) -> Self {
        let custom_spellbook = python_dir
            .map(|p| p.join("custom_spellbook.json"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .filter(|v| v.is_object())
            .unwrap_or_else(|| json!({}));
        let library = locate_latest_macros_lua()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| parse_builtin_macros_lua(&t).ok())
            .unwrap_or_default();
        Ctx { data: data(), custom_spellbook, library, known: load_known_spells() }
    }
}

/// 解析 `NS.BUILTIN_MACROS`（對齊 Python `eab_macros_parser.parse_builtin_macros_lua`）
pub fn parse_builtin_macros_lua(text: &str) -> Result<MacroLibrary, String> {
    let root = crate::eab_sync::parse_lua_table_after(text, "NS.BUILTIN_MACROS")?;
    let mut out = MacroLibrary::new();
    for (cls, entries) in root.iter() {
        let Some(tbl) = entries.as_table() else { continue };
        let mut cleaned = Vec::new();
        for (_, e) in crate::eab_sync::lua_array_values(tbl) {
            let Some(e) = e.as_table() else { continue };
            let s = |k: &str| match e.get(k) {
                Some(crate::eab_sync::LuaValue::Str(s)) => s.trim().to_owned(),
                Some(crate::eab_sync::LuaValue::Num(n)) => n.to_string(),
                _ => String::new(),
            };
            let name = s("name");
            let body = s("body");
            if name.is_empty() || body.is_empty() {
                continue;
            }
            let title = if s("title").is_empty() { name.clone() } else { s("title") };
            let spell_id = match e.get("spellId") {
                Some(crate::eab_sync::LuaValue::Num(n)) => Some(n.trunc() as i64),
                _ => None,
            };
            let icon = if s("icon").is_empty() { "INV_MISC_QUESTIONMARK".to_owned() } else { s("icon") };
            cleaned.push(LibMacro { name, title, desc: s("desc"), body, spell_id, icon, category: cls.clone() });
        }
        if !cleaned.is_empty() {
            out.insert(cls.clone(), cleaned);
        }
    }
    Ok(out)
}

fn locate_latest_macros_lua() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(dir) = crate::addon_sync::find_project_addon_dir() {
        cands.push(dir.join("ESP32AssistBlocks_MacrosData.lua"));
    }
    if let Some(dir) = game_addon_dir() {
        cands.push(dir.join("ESP32AssistBlocks_MacrosData.lua"));
    }
    cands
        .into_iter()
        .filter(|p| p.is_file())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// 從 SavedVariables 位置推回遊戲插件資料夾（`<flavor>/Interface/AddOns/ESP32AssistBlocks`）
pub fn game_addon_dir() -> Option<PathBuf> {
    let sv = crate::eab_sync::find_saved_variables()?;
    let flavor = sv.ancestors().nth(5)?;
    Some(flavor.join("Interface").join("AddOns").join("ESP32AssistBlocks"))
}

/// `#showtooltip[ \t]+([^\n]+)`，找不到再用 `/cast[ \t]+(?:\[[^\]]*\][ \t]*)*([^\n;\[]+)`
pub fn macro_primary_spell(body: &str) -> String {
    if let Some(s) = match_tooltip(body) {
        return s.trim().to_owned();
    }
    match_cast(body).map(|s| s.trim().to_owned()).unwrap_or_default()
}

fn is_sp_tab(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn match_tooltip(body: &str) -> Option<String> {
    let mut from = 0;
    while let Some(rel) = body[from..].find("#showtooltip") {
        let start = from + rel + "#showtooltip".len();
        let rest = &body[start..];
        let ws: usize = rest.chars().take_while(|c| is_sp_tab(*c)).map(|c| c.len_utf8()).sum();
        if ws > 0 {
            let line: String = rest[ws..].chars().take_while(|c| *c != '\n').collect();
            if !line.is_empty() {
                return Some(line);
            }
            if ws >= 2 {
                return Some(" ".into());
            }
        }
        from = start;
    }
    None
}

fn match_cast(body: &str) -> Option<String> {
    let mut from = 0;
    while let Some(rel) = body[from..].find("/cast") {
        let start = from + rel + "/cast".len();
        let rest = &body[start..];
        let ws: usize = rest.chars().take_while(|c| is_sp_tab(*c)).map(|c| c.len_utf8()).sum();
        if ws > 0 {
            let mut pos = ws;
            let mut trailing_ws = ws;
            // 條件群組 [..] 後面可接空白
            while rest[pos..].starts_with('[') {
                let Some(close) = rest[pos + 1..].find(']') else { break };
                pos = pos + 1 + close + 1;
                let w: usize = rest[pos..].chars().take_while(|c| is_sp_tab(*c)).map(|c| c.len_utf8()).sum();
                pos += w;
                trailing_ws = w;
            }
            let cap: String = rest[pos..].chars().take_while(|c| !matches!(c, '\n' | ';' | '[')).collect();
            if !cap.is_empty() {
                return Some(cap);
            }
            if trailing_ws > 0 {
                return Some(" ".into());
            }
        }
        from = start;
    }
    None
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `\[([^\]]*)\]` 的 findall
fn cond_groups(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = body[from..].find('[') {
        let open = from + rel;
        match body[open + 1..].find(']') {
            Some(c) => {
                out.push(&body[open + 1..open + 1 + c]);
                from = open + 1 + c + 1;
            }
            None => break,
        }
    }
    out
}

/// `(?:@|\btarget=)([a-z0-9]+)`（不分大小寫）的 findall
fn units_in(group: &str) -> Vec<String> {
    let chars: Vec<char> = group.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut start = None;
        if chars[i] == '@' {
            start = Some(i + 1);
        } else if (i == 0 || !is_word_char(chars[i - 1]))
            && chars.len() >= i + 7
            && chars[i..i + 7].iter().collect::<String>().eq_ignore_ascii_case("target=")
        {
            start = Some(i + 7);
        }
        if let Some(s) = start {
            let mut e = s;
            while e < chars.len() && chars[e].is_ascii_alphanumeric() {
                e += 1;
            }
            if e > s {
                out.push(chars[s..e].iter().collect::<String>().to_ascii_lowercase());
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub fn macro_retarget_kind(body: &str) -> Option<&'static str> {
    let mut kind = None;
    for group in cond_groups(body) {
        let units = units_in(group);
        if units.is_empty() || units.iter().all(|u| u == "player" || u == "target") {
            continue;
        }
        let conds: HashSet<String> = group.split(',').map(|c| c.trim().to_lowercase()).collect();
        if conds.contains("help") {
            kind = kind.or(Some("help"));
        } else {
            return Some("harm");
        }
    }
    kind
}

pub fn macro_safe_for_auto_press(body: &str) -> bool {
    let main = base_name(&macro_primary_spell(body));
    let mut cast_seen = false;
    for ln in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let low = ln.to_lowercase();
        if low.starts_with("/cancelaura") && !main.is_empty() {
            let arg = if ln.contains(' ') {
                ln.split_once(char::is_whitespace).map(|(_, r)| r.trim_start()).unwrap_or("")
            } else {
                ""
            };
            if base_name(arg) == main {
                return false;
            }
        }
        if low.starts_with("/cast") || low.starts_with("/use") || low.starts_with("/castsequence") {
            cast_seen = true;
        } else if cast_seen
            && (low.starts_with("/stopcasting") || low.starts_with("/cqs") || low.starts_with("/cancelqueuedspell"))
        {
            return false;
        }
    }
    true
}

pub fn macro_fits_slot(body: &str, item: &Item) -> bool {
    if !macro_safe_for_auto_press(body) {
        return false;
    }
    match macro_retarget_kind(body) {
        None => true,
        Some(k) => k == "help" && get_str(item, "key").to_ascii_uppercase().starts_with('S'),
    }
}

fn wow_class_of(class_id: &str) -> String {
    let lower = class_id.to_lowercase();
    let known = [
        "warrior", "paladin", "hunter", "rogue", "priest", "death_knight", "shaman", "mage", "warlock", "monk",
        "druid", "demon_hunter", "evoker",
    ];
    if known.contains(&lower.as_str()) {
        crate::eab_sync::class_id_to_wow(&lower).to_owned()
    } else {
        class_id.to_uppercase()
    }
}

pub fn find_library_macro<'l>(
    library: &'l MacroLibrary,
    class_id: &str,
    name: &str,
    spell_id: Option<&Value>,
    slot: Option<&Item>,
) -> Option<&'l LibMacro> {
    let wow_cls = wow_class_of(class_id);
    let base = base_name(name);
    let sid = spell_id.filter(|v| truthy(Some(v))).and_then(py_int);
    let mut best: Option<((usize, u8), &LibMacro)> = None;
    for (rank, cat) in [wow_cls.as_str(), "COMMON"].iter().enumerate() {
        for m in library.get(*cat).map(|v| v.as_slice()).unwrap_or(&[]) {
            if m.body.is_empty() || m.name.is_empty() {
                continue;
            }
            if let Some(s) = slot {
                if !macro_fits_slot(&m.body, s) {
                    continue;
                }
            }
            let score = if sid.is_some() && m.spell_id == sid {
                (rank, 0)
            } else if !base.is_empty() && base_name(&macro_primary_spell(&m.body)) == base {
                (rank, 1)
            } else {
                continue;
            };
            if best.map(|(b, _)| score < b).unwrap_or(true) {
                best = Some((score, m));
            }
        }
    }
    best.map(|(_, m)| m)
}

pub fn attach_library_macros(library: &MacroLibrary, class_id: &str, slots: &[Item]) -> Vec<Item> {
    slots
        .iter()
        .map(|item| {
            let mut entry = item.clone();
            if !truthy(entry.get("macroName")) {
                let sid = first_truthy(item, &["id", "spell_id"]).cloned();
                if let Some(m) = find_library_macro(library, class_id, &get_str(item, "name"), sid.as_ref(), Some(item)) {
                    entry.insert("macroName".into(), json!(m.name));
                    entry.insert("macroBody".into(), json!(m.body));
                    let title = if m.title.is_empty() { m.name.clone() } else { m.title.clone() };
                    entry.insert("macroTitle".into(), json!(title));
                }
            }
            entry
        })
        .collect()
}

// ------------------------------------------------------------------ 專精邏輯、天賦資料

/// 用新手期循環：未滿 10 級，而且這個職業有新手期資料
pub fn is_starter(class_id: &str, level: i64) -> bool {
    level < 10 && has_starter(class_id)
}

pub fn has_starter(class_id: &str) -> bool {
    data().starters.contains_key(class_id)
}

/// 新手期依等級挑選的配鍵：只留已解鎖的技能，同一個鍵取排在後面（比較晚學到）的那一個
/// （例如盜賊鍵 2 潛行起手：Lv.6 以前偷襲、Lv.7 起伏擊，依遊戲法術書）
fn starter_slots_for(d: &ClassLogicData, class_id: &str, level: i64, known: Option<&KnownSpells>) -> Vec<Item> {
    let lv = if level == 0 { 1 } else { level };
    // 高等級角色留下的紀錄不能拿來當低等級角色已學會
    let known = known.filter(|k| k.level <= lv);
    let mut out: Vec<Item> = Vec::new();
    for s in d.starters.get(class_id).map(|s| s.slots.as_slice()).unwrap_or(&[]) {
        let learned = known.is_some_and(|k| {
            s.get("id").and_then(Value::as_i64).is_some_and(|i| k.ids.contains(&i)) || k.names.contains(&get_str(s, "name"))
        });
        let mut s = s.clone();
        if learned {
            s.insert("unlock_level".into(), json!(1));
        }
        let s = &s;
        let unlock = s.get("unlock_level").and_then(Value::as_i64).unwrap_or(1);
        if unlock > lv {
            continue;
        }
        let key = get_str(s, "key");
        if let Some(pos) = out.iter().position(|x| get_str(x, "key") == key) {
            out[pos] = s.clone();
        } else {
            out.push(s.clone());
        }
    }
    out
}

fn talent_spec<'d>(d: &'d ClassLogicData, class_id: &str, spec_id: &str) -> Option<&'d TalentSpec> {
    d.talents.get(class_id)?.specs.get(spec_id)
}

fn is_healer(d: &ClassLogicData, class_id: &str, spec_id: &str) -> bool {
    d.spec_def(class_id, spec_id).map(|s| s.role == "healer").unwrap_or(false)
}

/// 天賦頁資料的鍵 7~0
pub fn utility_hotkeys(d: &ClassLogicData, class_id: &str, spec_id: &str) -> Vec<Item> {
    let healer = is_healer(d, class_id, spec_id);
    let mut out = Vec::new();
    for hk in talent_spec(d, class_id, spec_id).map(|t| t.hotkeys.as_slice()).unwrap_or(&[]) {
        let key = get_str(hk, "key");
        if !["7", "8", "9", "0"].contains(&key.as_str()) {
            continue;
        }
        let block = if truthy(hk.get("required_block")) { get_str(hk, "required_block") } else { String::new() };
        let skill = get_str(hk, "skill");
        let utility = healer || ["interrupt", "lowhp", "target_enrage"].contains(&block.as_str());
        let mut m = Item::new();
        m.insert("key".into(), json!(key));
        m.insert("skill".into(), json!(skill));
        m.insert("name".into(), json!(base_name(&skill)));
        m.insert("spell_id".into(), hk.get("spell_id").cloned().unwrap_or(Value::Null));
        m.insert("unlock_level".into(), json!(get_int_or(hk, "unlock_level", 10)));
        m.insert("category".into(), json!(get_str(hk, "category")));
        m.insert("required_block".into(), json!(block));
        m.insert("utility".into(), json!(utility));
        out.push(m);
    }
    out
}

/// 技能名稱 → spell ID（天賦熱鍵優先，其次 12.1 技能參考表、同名取最小 ID）
pub fn talent_spell_ids(d: &ClassLogicData, class_id: &str, spec_id: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for hk in talent_spec(d, class_id, spec_id).map(|t| t.hotkeys.as_slice()).unwrap_or(&[]) {
        if let Some(sid) = hk.get("spell_id").and_then(|v| v.as_i64()) {
            if sid > 0 {
                out.entry(base_name(&get_str(hk, "skill"))).or_insert(json!(sid));
            }
        }
    }
    if let Some(refs) = d.spell_reference_ids.get(class_id) {
        let mut pairs: Vec<(i64, &String)> =
            refs.iter().filter_map(|(k, n)| k.parse::<i64>().ok().map(|i| (i, n))).collect();
        pairs.sort_by_key(|p| p.0);
        for (id, name) in pairs {
            out.entry(name.clone()).or_insert(json!(id));
        }
    }
    out
}

/// 技能 ID → 台服名稱（12.1 技能參考表＋天賦熱鍵；對齊 Python `combat_efficiency._spell_names`）
pub fn spell_names(class_id: &str) -> HashMap<i64, String> {
    let d = data();
    let mut out: HashMap<i64, String> = HashMap::new();
    if let Some(refs) = d.spell_reference_ids.get(class_id) {
        for (k, n) in refs {
            if let Ok(id) = k.parse::<i64>() {
                out.insert(id, n.clone());
            }
        }
    }
    if let Some(t) = d.talents.get(class_id) {
        for spec in t.specs.values() {
            for hk in &spec.hotkeys {
                if let Some(id) = hk.get("spell_id").and_then(Value::as_i64) {
                    out.entry(id).or_insert_with(|| base_name(&get_str(hk, "skill")));
                }
            }
        }
    }
    out
}

pub fn spec_wow_id(d: &ClassLogicData, class_id: &str, spec_id: &str) -> i64 {
    d.talents.get(class_id).and_then(|t| t.spec_ids.get(spec_id)).and_then(py_int).unwrap_or(0)
}

fn bool_knob(key: &str, label: String, default: bool, hint: &str) -> Knob {
    Knob {
        key: key.into(),
        label,
        kind: "bool".into(),
        default: json!(default),
        min_val: 0,
        max_val: 100,
        unit: String::new(),
        hint: hint.into(),
        choices: Vec::new(),
    }
}

pub fn get_spec_logic(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64) -> SpecLogic {
    let d = ctx.data;
    if let Some(s) = d.starters.get(class_id).filter(|_| is_starter(class_id, level)) {
        return s.logic.clone();
    }
    let mut found = d.spec_logic.get(&format!("{class_id}.{spec_id}")).cloned().unwrap_or_else(|| SpecLogic {
        summary: "此專精使用基礎 1~0 優先順序與遊戲 /eab 同步即可。".into(),
        knobs: Vec::new(),
        slot_templates: Vec::new(),
        utility_keys: Vec::new(),
        show_hunter_barbed: false,
        show_hunter_mark: false,
        default_combat_mode: None,
        heal_keys: Vec::new(),
    });
    let mut extra = Vec::new();
    if !found.heal_keys.is_empty() {
        extra.push(bool_knob(
            "exclude_heal_keys",
            format!("治療技能（{}）不參與單刷輸出", found.heal_keys.join("、")),
            true,
            "亮燈就按會在滿血時浪費在自己身上；副本補隊友交給「AoE 與小隊補血」頁的 7~0",
        ));
    }
    if !utility_hotkeys(d, class_id, spec_id).is_empty() {
        extra.push(bool_knob(
            "include_utility_bar",
            "鍵 7~0 一起放上快捷列並設定（斷法／爆發／保命，補師為補血鍵）".into(),
            true,
            "斷法與保命交給反射守護、補師補血鍵交給小隊補血，都不參與一般輸出燈",
        ));
    }
    let casters: Vec<String> = cast_kinds(ctx, class_id, spec_id, 90, "retail")
        .into_iter()
        .filter(|(_, info)| matches!(get_str(info, "kind").as_str(), "cast" | "channel"))
        .map(|(n, _)| n)
        .collect();
    if !casters.is_empty() {
        let shown = casters.iter().take(4).cloned().collect::<Vec<_>>().join("、");
        let more = if casters.len() > 4 { "…" } else { "" };
        extra.push(bool_knob(
            "no_cast_while_moving",
            format!("移動中不放讀條／引導技（{shown}{more}；觸發瞬發時照放）"),
            true,
            "移動時讀條會被打斷，按了也是白按；觸發成瞬發（發光）時移動也會放",
        ));
    }
    let row2 = tactical_row2_slots(ctx, class_id, spec_id, level);
    if !row2.is_empty() {
        let preview = row2
            .iter()
            .take(4)
            .map(|r| format!("{} {}", get_str(r, "key"), get_str(r, "name")))
            .collect::<Vec<_>>()
            .join("、");
        extra.push(bool_knob(
            "tactical_row2_enable",
            format!("自動按驅散／控場／機動（第二排 S6~S8：{preview}）"),
            false,
            "依目標情境自動按：野外精英／敵對玩家優先控場、自身低血量保命、組隊 OT 消仇恨。統一分區：S1~S3 群怪區、S4~S5 核心擴充、S6 驅散、S7 控場、S8 機動、S9~S0 巨集（手動用）",
        ));
    }
    let ext = rotation_ext_slots(ctx, class_id, spec_id, level);
    if !ext.is_empty() {
        let preview = ext
            .iter()
            .map(|r| format!("{} {}", get_str(r, "key"), get_str(r, "name")))
            .collect::<Vec<_>>()
            .join("、");
        extra.push(bool_knob(
            "rotation_ext_enable",
            format!("核心擴充技能（{preview}）：先補 1~6 空格，其餘放第二排 S4~S5"),
            true,
            "CD 好了亮燈就優先放；天賦沒點的技能那格會清空、不會亂按。第二排需要動作條綁 Shift+1~0",
        ));
    }
    if class_id.to_lowercase() == "warlock" {
        extra.push(Knob {
            key: "multi_cc_mode".into(),
            label: "多怪副目標控場（S2 自動建魅魔「EAB_魅惑」巨集並拖上快捷列）".into(),
            kind: "choice".into(),
            default: json!("off"),
            min_val: 0,
            max_val: 100,
            unit: String::new(),
            hint: "1 隻怪魅魔幫忙打，2 隻以上自動魅惑另一隻人型怪；切換後按同步，遊戲會自動更新巨集並放到 S2".into(),
            choices: d.warlock_multi_cc_choices.clone(),
        });
    }
    extra.push(bool_knob(
        "use_eab_macros",
        "技能推薦優先使用 /eab 內建巨集版本（滑鼠指向／專注／飾品連動等）".into(),
        true,
        "巨集裡施放的是同一個技能，亮燈與冷卻照常判斷；同步後遊戲會自動建立巨集並放上快捷列，沒有對應巨集的格子維持原技能",
    ));
    found.knobs.extend(extra);
    found
}

pub fn validate_knobs_with(defn: &SpecLogic, raw: Option<&Item>) -> Item {
    let empty = Item::new();
    let src = raw.unwrap_or(&empty);
    let mut out = Item::new();
    for k in &defn.knobs {
        let val = src.get(&k.key).unwrap_or(&k.default);
        let v = match k.kind.as_str() {
            "bool" => json!(truthy(Some(val))),
            "choice" => {
                let s = if val.is_null() { py_str(&k.default) } else { py_str(val) };
                if k.choices.iter().any(|(c, _)| *c == s) {
                    json!(s)
                } else {
                    json!(py_str(&k.default))
                }
            }
            _ => {
                let iv = py_int(val).or_else(|| py_int(&k.default)).unwrap_or(0);
                json!(iv.clamp(k.min_val, k.max_val.max(k.min_val)))
            }
        };
        out.insert(k.key.clone(), v);
    }
    out
}

pub fn validate_knob_values(ctx: &Ctx, class_id: &str, spec_id: &str, raw: Option<&Item>, level: i64) -> Item {
    validate_knobs_with(&get_spec_logic(ctx, class_id, spec_id, level), raw)
}

fn resolve_template_value(val: &Value, knobs: &Item) -> Value {
    let Some(s) = val.as_str() else { return val.clone() };
    let Some(token) = s.strip_prefix('@') else { return val.clone() };
    if token.starts_with("dot_lock_") {
        if !knobs.get("dot_lock_enable").map(|v| truthy(Some(v))).unwrap_or(true) {
            return json!(0);
        }
        return json!(token.rsplit('_').next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0));
    }
    knobs.get(token).cloned().unwrap_or(Value::Null)
}

fn warlock_multi_cc_slot(d: &ClassLogicData, mode: Option<&Value>) -> Option<Item> {
    let m = if truthy(mode) { py_str(mode.unwrap()) } else { "off".into() };
    let (tmode, body, note) = d.warlock_seduce_macros.get(&m)?;
    let v = json!({
        "key": "S7", "slot": 17, "name": "魅惑(自動巨集)", "id": 6358, "unlock_level": 10,
        "macroName": "EAB_魅惑", "macroBody": body,
        "rule": {"targetMode": tmode, "dotLockSec": 20, "checkRange": false},
        "note": note,
    });
    v.as_object().cloned()
}

fn raw_spec_slots(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str, include_utility: bool) -> Vec<Item> {
    let d = ctx.data;
    if is_starter(class_id, level) {
        return starter_slots_for(d, class_id, level, ctx.known.get(class_id));
    }
    let guide = get_spells(ctx, version, class_id, spec_id, if level == 0 { 90 } else { level });
    let ids = talent_spell_ids(d, class_id, spec_id);
    let mut seen: HashSet<String> = HashSet::new();
    let mut slots = Vec::new();
    for e in guide.unlocked.iter().chain(guide.all_levels.iter()) {
        let k = e.key.trim().to_owned();
        if !is_row_key(&k, KEY_ORDER) || seen.contains(&k) {
            continue;
        }
        seen.insert(k.clone());
        let bn = base_name(&e.name);
        let mut item = Item::new();
        item.insert("key".into(), json!(k));
        item.insert("name".into(), json!(bn));
        item.insert("full_name".into(), json!(e.name));
        item.insert("unlock_level".into(), json!(e.unlock_level));
        item.insert("role".into(), json!(e.role));
        if let Some(id) = ids.get(&bn).filter(|v| truthy(Some(v))) {
            item.insert("id".into(), id.clone());
        }
        slots.push(item);
    }
    if include_utility {
        for hk in utility_hotkeys(d, class_id, spec_id) {
            let k = get_str(&hk, "key");
            if seen.contains(&k) {
                continue;
            }
            seen.insert(k.clone());
            let name = get_str(&hk, "name");
            let mut item = Item::new();
            item.insert("key".into(), json!(k));
            item.insert("name".into(), json!(name));
            item.insert("full_name".into(), hk["skill"].clone());
            // 斷法／保命技能：遊戲法術書已學會就視為解鎖（資料表多半只寫 Lv.10）
            let learned = matches!(get_str(&hk, "required_block").as_str(), "interrupt" | "lowhp") && ctx.knows(class_id, &hk);
            item.insert("unlock_level".into(), if learned { json!(1) } else { hk["unlock_level"].clone() });
            item.insert("role".into(), hk["category"].clone());
            item.insert("utility".into(), hk["utility"].clone());
            let sid = match hk.get("spell_id") {
                Some(Value::Number(n)) if n.is_i64() => Some(Value::Number(n.clone())),
                _ => ids.get(&name).cloned(),
            };
            if let Some(s) = sid.filter(|v| truthy(Some(v))) {
                item.insert("id".into(), s);
            }
            slots.push(item);
        }
    }
    slots.sort_by_key(|s| zone_slot_number(&get_str(s, "key")).unwrap_or(99));
    slots
}

/// 統一分區：排出 1~0 與 S1~S0 的技能／巨集（見 Python `zone_plan` 說明）
pub fn zone_plan(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str, knobs: Option<&Item>) -> Vec<Item> {
    let d = ctx.data;
    let raw = raw_spec_slots(ctx, class_id, spec_id, level, version, true);
    if is_starter(class_id, level) {
        return raw
            .iter()
            .map(|x| {
                let zone = if matches!(get_str(x, "role").as_str(), "interrupt" | "lowhp") { "utility" } else { "single" };
                with_key(x, &get_str(x, "key"), zone)
            })
            .collect();
    }
    let empty = Item::new();
    let knobs = knobs.unwrap_or(&empty);
    let cid = class_id.to_lowercase();
    let sid = spec_id.to_owned();
    let healer = is_healer(d, &cid, &sid);
    let rot: Vec<&Item> = raw.iter().filter(|x| is_row_key(&get_str(x, "key"), "123456")).collect();
    let util: Vec<&Item> = raw.iter().filter(|x| is_row_key(&get_str(x, "key"), "7890")).collect();
    let mut plan: Vec<Item> =
        util.iter().map(|x| with_key(x, &get_str(x, "key"), if healer { "heal" } else { "utility" })).collect();

    let aoe_names = d.aoe_only_spells.get(&format!("{cid}.{sid}")).cloned().unwrap_or_default();
    let aoe_items: Vec<&Item> =
        rot.iter().copied().filter(|x| aoe_names.contains(&get_str(x, "name"))).take(AOE_ZONE_KEYS.len()).collect();
    let rest: Vec<&Item> = rot.iter().copied().filter(|x| !aoe_items.iter().any(|a| a == x)).collect();
    let overflow: Vec<Item>;
    let used_row1;
    if healer {
        let defn = d.spec_logic.get(&format!("{cid}.{sid}"));
        let mut heal_names: HashSet<String> = defn.map(|x| x.heal_keys.iter().cloned().collect()).unwrap_or_default();
        let util_names: HashSet<String> = util.iter().map(|x| get_str(x, "name")).collect();
        heal_names.extend(util_names.iter().cloned());
        let dps: Vec<&Item> = rest.iter().copied().filter(|x| !heal_names.contains(&get_str(x, "name"))).collect();
        let mut heals: Vec<&Item> = rest
            .iter()
            .copied()
            .filter(|x| heal_names.contains(&get_str(x, "name")) && !util_names.contains(&get_str(x, "name")))
            .collect();
        let mut first: Vec<&Item> = dps.iter().take(4).copied().collect();
        overflow = dps.iter().skip(4).map(|x| (*x).clone()).collect();
        while first.len() < 4 && !heals.is_empty() {
            first.push(heals.remove(0));
        }
        for (i, x) in first.iter().enumerate() {
            plan.push(with_key(x, &(i + 1).to_string(), "dps"));
        }
        let h2: Vec<&Item> = heals.iter().take(2).copied().collect();
        for (i, x) in h2.iter().enumerate() {
            plan.push(with_key(x, &(first.len() + i + 1).to_string(), "heal"));
        }
        used_row1 = first.len() + h2.len();
    } else {
        for (i, x) in rest.iter().take(6).enumerate() {
            plan.push(with_key(x, &(i + 1).to_string(), "single"));
        }
        overflow = rest.iter().skip(6).map(|x| (*x).clone()).collect();
        used_row1 = rest.len().min(6);
    }
    for (x, k) in aoe_items.iter().zip(AOE_ZONE_KEYS) {
        plan.push(with_key(x, k, "aoe"));
    }

    // 核心擴充：先補 1~6 的空格，再放 S4~S5
    let on_bar: HashSet<String> = plan.iter().map(|x| get_str(x, "name")).collect();
    let mut ext_pool: Vec<Item> = Vec::new();
    if knobs.get("rotation_ext_enable").map(|v| truthy(Some(v))).unwrap_or(true) {
        for item in d.rotation_ext_presets.get(&format!("{cid}.{sid}")).map(|v| v.as_slice()).unwrap_or(&[]) {
            let name = get_str(item, "name");
            if on_bar.contains(&base_name(&name)) {
                continue;
            }
            let note = item.get("note").cloned().unwrap_or(json!(""));
            let mut e = Item::new();
            e.insert("name".into(), json!(name));
            e.insert("full_name".into(), json!(name));
            e.insert("id".into(), item.get("id").cloned().unwrap_or(Value::Null));
            e.insert("unlock_level".into(), json!(item.get("unlock_level").and_then(py_int).unwrap_or(0)));
            e.insert("role".into(), note.clone());
            e.insert("rule".into(), item.get("rule").filter(|v| truthy(Some(v))).cloned().unwrap_or(json!({})));
            e.insert("note".into(), note);
            e.insert("rotation_ext".into(), json!(true));
            e.insert("clearIfMissing".into(), json!(true));
            ext_pool.push(e);
        }
    }
    let mut ext_pool: Vec<Item> = overflow.into_iter().chain(ext_pool).collect();
    if !healer {
        let mut free_row1: Vec<String> = ((used_row1 + 1)..7).map(|i| i.to_string()).collect();
        while !free_row1.is_empty() && !ext_pool.is_empty() {
            let item = ext_pool.remove(0);
            let k = free_row1.remove(0);
            plan.push(with_key(&item, &k, "ext"));
        }
    }
    for (x, k) in ext_pool.iter().zip(EXT_ZONE_KEYS) {
        plan.push(with_key(x, k, "ext"));
    }

    // 驅散／控場／機動
    let on_bar: HashSet<String> = plan.iter().map(|x| get_str(x, "name")).collect();
    let tactical: Vec<&Item> = d
        .tactical_row2_presets
        .get(&cid)
        .map(|v| v.iter().filter(|x| !on_bar.contains(&get_str(x, "name"))).collect())
        .unwrap_or_default();
    let mut picked: HashSet<String> = HashSet::new();
    let mut take = |pred: &dyn Fn(&Item) -> bool| -> Option<Item> {
        for x in &tactical {
            let n = get_str(x, "name");
            if !picked.contains(&n) && pred(x) {
                picked.insert(n);
                return Some((*x).clone());
            }
        }
        None
    };
    let dispel_set: HashSet<&String> = d.dispel_spells.iter().collect();
    let dispel = take(&|x| dispel_set.contains(&get_str(x, "name")));
    let mcc = if cid == "warlock" { warlock_multi_cc_slot(d, knobs.get("multi_cc_mode")) } else { None };
    let cc = if mcc.is_some() { None } else { take(&|x| get_str(x, "key") == "S1") };
    let mobility = take(&|x| matches!(get_str(x, "key").as_str(), "S7" | "S6")).or_else(|| take(&|_| true));
    for (item, key) in [(dispel, DISPEL_ZONE_KEY), (mcc.or(cc), CC_ZONE_KEY), (mobility, MOBILITY_ZONE_KEY)] {
        if let Some(mut it) = item {
            // 驅散／控場／機動：遊戲法術書已學會就不等 Lv.10
            if ctx.knows(&cid, &it) {
                it.insert("unlock_level".into(), json!(1));
            }
            plan.push(with_key(&it, key, "tactical"));
        }
    }

    // 巨集區（手動用）：S9 戰鬥換怪、S0 本職業斷法巨集
    let mut macros: Vec<Item> = vec![json!({
        "name": "戰鬥換怪", "full_name": "戰鬥換怪", "unlock_level": 1,
        "macroName": "戰鬥換怪", "macroBody": "/targetenemy [combat,noexists][combat,dead][combat,help]",
    })
    .as_object()
    .cloned()
    .unwrap_or_default()];
    if let Some(kick) = util.iter().find(|x| get_str(x, "key") == "7") {
        if !healer {
            if let Some(m) = find_library_macro(&ctx.library, &cid, &get_str(kick, "name"), kick.get("id"), None) {
                let mut e = Item::new();
                e.insert("name".into(), kick["name"].clone());
                e.insert("full_name".into(), json!(m.name));
                e.insert("unlock_level".into(), json!(get_int_or(kick, "unlock_level", 1)));
                e.insert("id".into(), kick.get("id").cloned().unwrap_or(Value::Null));
                e.insert("macroName".into(), json!(m.name));
                e.insert("macroBody".into(), json!(m.body));
                macros.push(e);
            }
        }
    }
    for (x, k) in macros.iter().zip(MACRO_ZONE_KEYS) {
        plan.push(with_key(x, k, "macro"));
    }
    plan.sort_by_key(|x| x.get("slot").and_then(|v| v.as_i64()).unwrap_or(99));
    plan
}

pub fn build_spec_slots(ctx: &Ctx, c: &str, s: &str, lv: i64, ver: &str, include_utility: bool, knobs: Option<&Item>) -> Vec<Item> {
    // 新手期一律帶上 7~0 的斷法與保命（例如盜賊的腳踢、赤紅藥瓶），讓斷法與保命有技能可按
    let keys = if include_utility || is_starter(c, lv) { "1234567890" } else { "123456" };
    zone_plan(ctx, c, s, lv, ver, knobs).into_iter().filter(|x| is_row_key(&get_str(x, "key"), keys)).collect()
}

pub fn row2_zone_slots(ctx: &Ctx, c: &str, s: &str, lv: i64, ver: &str, knobs: Option<&Item>) -> Vec<Item> {
    zone_plan(ctx, c, s, lv, ver, knobs).into_iter().filter(|x| get_str(x, "key").starts_with('S')).collect()
}

pub fn tactical_row2_slots(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64) -> Vec<Item> {
    if is_starter(class_id, level) {
        return Vec::new();
    }
    let spec = if spec_id.is_empty() {
        ctx.data
            .class_def(&class_id.to_lowercase())
            .and_then(|c| c.specs.first())
            .map(|s| s.id.clone())
            .unwrap_or_default()
    } else {
        spec_id.to_owned()
    };
    row2_zone_slots(ctx, class_id, &spec, level, "retail", None)
        .into_iter()
        .filter(|x| get_str(x, "zone") == "tactical")
        .collect()
}

pub fn rotation_ext_slots(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64) -> Vec<Item> {
    if is_starter(class_id, level) {
        return Vec::new();
    }
    zone_plan(ctx, class_id, spec_id, level, "retail", None)
        .into_iter()
        .filter(|x| truthy(x.get("rotation_ext")))
        .collect()
}

/// 技能名稱 → 目前鍵位（插入順序）
pub fn slot_key_map(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str, knobs: Option<&Item>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let set = |out: &mut Vec<(String, String)>, k: String, v: String| {
        if !out.iter().any(|(a, _)| *a == k) {
            out.push((k, v));
        }
    };
    if is_starter(class_id, level) {
        for s in &starter_slots_for(ctx.data, class_id, level, ctx.known.get(class_id)) {
            set(&mut out, get_str(s, "name"), get_str(s, "key"));
        }
        return out;
    }
    for item in zone_plan(ctx, class_id, spec_id, level, version, knobs) {
        if get_str(&item, "zone") == "macro" {
            continue;
        }
        for field in ["full_name", "name"] {
            if truthy(item.get(field)) {
                let n = get_str(&item, field);
                let key = get_str(&item, "key");
                set(&mut out, n.clone(), key.clone());
                set(&mut out, base_name(&n), key);
            }
        }
    }
    let guide = get_spells(ctx, version, class_id, spec_id, if level == 0 { 90 } else { level });
    for e in &guide.all_levels {
        let k = e.key.trim().to_owned();
        if is_row_key(&k, KEY_ORDER) {
            set(&mut out, e.name.clone(), k.clone());
            set(&mut out, base_name(&e.name), k);
        }
    }
    out
}

fn lookup<'a>(map: &'a [(String, String)], k: &str) -> Option<&'a String> {
    map.iter().find(|(a, _)| a == k).map(|(_, v)| v)
}

pub fn resolve_slot(token: &str, keymap: &[(String, String)]) -> Option<i64> {
    let key = if token.chars().count() == 1 && KEY_ORDER.contains(token) {
        token.to_owned()
    } else {
        lookup(keymap, token)
            .filter(|s| !s.is_empty())
            .or_else(|| lookup(keymap, &base_name(token)))
            .cloned()
            .filter(|s| !s.is_empty())?
    };
    zone_slot_number(&key)
}

pub fn summary_text(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str) -> String {
    let defn = get_spec_logic(ctx, class_id, spec_id, level);
    let keymap = slot_key_map(ctx, class_id, spec_id, level, version, None);
    let mut cands: Vec<&(String, String)> = keymap.iter().collect();
    cands.sort_by_key(|(k, _)| std::cmp::Reverse(k.chars().count()));
    let stop = |c: char| c.is_whitespace() || "，、→／()（）。：；".contains(c);
    let chars: Vec<char> = defn.summary.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '鍵' {
            // 鍵 ?([0-9]) ?([^\s，、→／()（）。：；]+)
            let mut j = i + 1;
            if j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j < chars.len() && chars[j].is_ascii_digit() {
                let mut k = j + 1;
                if k < chars.len() && chars[k] == ' ' {
                    k += 1;
                }
                let mut e = k;
                while e < chars.len() && !stop(chars[e]) {
                    e += 1;
                }
                // 數字後的空白是選擇性的：名稱為空時退回不吃空白再試
                if e == k && k > j + 1 {
                    k = j + 1;
                    e = k;
                    while e < chars.len() && !stop(chars[e]) {
                        e += 1;
                    }
                }
                if e > k {
                    let name: String = chars[k..e].iter().collect();
                    let whole: String = chars[i..e].iter().collect();
                    let rep = cands
                        .iter()
                        .find(|(c, _)| name.starts_with(c.as_str()))
                        .map(|(_, key)| format!("鍵 {key} {name}"))
                        .unwrap_or(whole);
                    out.push_str(&rep);
                    i = e;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 施法資料：{技能名稱: {kind, cast, channel, coef, spell_id}}（插入順序）
pub fn cast_kinds(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, version: &str) -> Vec<(String, Item)> {
    if is_starter(class_id, level) {
        return Vec::new();
    }
    let d = ctx.data;
    let ids = talent_spell_ids(d, class_id, spec_id);
    let mut names: Vec<String> = slot_key_map(ctx, class_id, spec_id, level, version, None).into_iter().map(|(k, _)| k).collect();
    names.extend(utility_hotkeys(d, class_id, spec_id).iter().map(|h| get_str(h, "name")));
    let mut out: Vec<(String, Item)> = Vec::new();
    for name in names {
        let b = base_name(&name);
        let Some(sid) = ids.get(&b).filter(|v| truthy(Some(v))) else { continue };
        let Some(info) = d.spell_info.get(&py_str(sid)) else { continue };
        if out.iter().any(|(n, _)| *n == b) {
            continue;
        }
        let mut m = info.clone();
        m.insert("spell_id".into(), sid.clone());
        out.push((b, m));
    }
    out
}

pub type Rules = BTreeMap<i64, Item>;

pub fn build_slot_rules(ctx: &Ctx, class_id: &str, spec_id: &str, level: i64, raw_knobs: Option<&Item>, version: &str) -> Rules {
    let d = ctx.data;
    let defn = get_spec_logic(ctx, class_id, spec_id, level);
    let knobs = validate_knobs_with(&defn, raw_knobs);
    let on = |k: &str| truthy(knobs.get(k));
    let mut rules = Rules::new();
    let keymap = slot_key_map(ctx, class_id, spec_id, level, version, Some(&knobs));
    let starter = is_starter(class_id, level);

    for (key_str, tpl) in &defn.slot_templates {
        let Some(slot) = resolve_slot(key_str, &keymap) else { continue };
        let mut resolved = Item::new();
        for (rk, rv) in tpl {
            match resolve_template_value(rv, &knobs) {
                Value::Bool(true) => {
                    resolved.insert(rk.clone(), json!(true));
                }
                Value::Bool(false) | Value::Null => {}
                Value::Number(n) => {
                    let f = n.as_f64().unwrap_or(0.0);
                    if f > 0.0 {
                        resolved.insert(rk.clone(), json!(f.trunc() as i64));
                    }
                }
                other => {
                    resolved.insert(rk.clone(), other);
                }
            }
        }
        if !resolved.is_empty() {
            rules.insert(slot, resolved);
        }
    }
    let disabled = || json!({"enabled": false}).as_object().cloned().unwrap_or_default();
    if on("exclude_utility_keys") {
        for uk in &defn.utility_keys {
            if let Some(slot) = resolve_slot(uk, &keymap) {
                rules.insert(slot, disabled());
            }
        }
    }
    if on("exclude_heal_keys") {
        for name in &defn.heal_keys {
            if let Some(slot) = resolve_slot(name, &keymap) {
                rules.insert(slot, disabled());
            }
        }
    }
    let hk_slot = |k: &str| if k == "0" { 10 } else { k.parse::<i64>().unwrap_or(0) };
    if on("include_utility_bar") && !starter {
        for hk in utility_hotkeys(d, class_id, spec_id) {
            if truthy(hk.get("utility")) {
                rules.insert(hk_slot(&get_str(&hk, "key")), disabled());
            }
        }
    }
    if on("no_cast_while_moving") && !starter {
        let util = utility_hotkeys(d, class_id, spec_id);
        for (name, info) in cast_kinds(ctx, class_id, spec_id, level, version) {
            if !matches!(get_str(&info, "kind").as_str(), "cast" | "channel") {
                continue;
            }
            let slot = resolve_slot(&name, &keymap)
                .or_else(|| util.iter().find(|h| get_str(h, "name") == name).map(|h| hk_slot(&get_str(h, "key"))));
            let Some(slot) = slot else { continue };
            if rules.get(&slot).and_then(|r| r.get("enabled")) == Some(&json!(false)) {
                continue;
            }
            rules.entry(slot).or_default().insert("noMove".into(), json!(true));
        }
    }
    if on("tactical_row2_enable") {
        for item in tactical_row2_slots(ctx, class_id, spec_id, level) {
            let Some(slot) = item.get("slot").and_then(py_int) else { continue };
            if let Some(rule) = item.get("rule").and_then(|r| r.as_object()).filter(|r| !r.is_empty()) {
                rules.insert(slot, rule.clone());
            }
        }
    }
    if on("rotation_ext_enable") {
        for item in zone_plan(ctx, class_id, spec_id, level, version, Some(&knobs)) {
            if !truthy(item.get("rotation_ext")) {
                continue;
            }
            let mut rule = Item::new();
            if let Some(r) = item.get("rule").and_then(|r| r.as_object()) {
                for (k, v) in r {
                    rule.insert(k.clone(), resolve_template_value(v, &knobs));
                }
            }
            if rule.is_empty() {
                rule.insert("targetMode".into(), json!("any"));
            }
            if let Some(slot) = item.get("slot").and_then(py_int) {
                rules.insert(slot, rule);
            }
        }
    }
    if class_id.to_lowercase() == "warlock" {
        if let Some(m) = warlock_multi_cc_slot(d, knobs.get("multi_cc_mode")) {
            if let (Some(slot), Some(rule)) = (m.get("slot").and_then(py_int), m.get("rule").and_then(|r| r.as_object())) {
                rules.insert(slot, rule.clone());
            }
        }
    }
    rules
}

/// 群怪模式白名單：AoE 區 S1~S3 → 專精推薦 AoE 順序裡的第一排技能
pub fn aoe_zone_priority(
    ctx: &Ctx,
    class_id: &str,
    spec_id: &str,
    level: i64,
    version: &str,
    knobs: Option<&Item>,
    enabled_keys: Option<&[String]>,
) -> Vec<String> {
    let plan = zone_plan(ctx, class_id, spec_id, level, version, knobs);
    let mut out: Vec<String> = Vec::new();
    let mut add = |key: &str| {
        let name = format!("Skill_{key}");
        if !out.contains(&name) && enabled_keys.map(|e| e.iter().any(|k| k == key)).unwrap_or(true) {
            out.push(name);
        }
    };
    for item in &plan {
        if get_str(item, "zone") == "aoe" {
            add(&get_str(item, "key"));
        }
    }
    let mut by_name: Vec<(String, String)> = Vec::new();
    for item in &plan {
        let k = get_str(item, "key");
        if is_row_key(&k, KEY_ORDER) {
            let n = get_str(item, "name");
            if !by_name.iter().any(|(a, _)| *a == n) {
                by_name.push((n, k));
            }
        }
    }
    let guide = get_spells(ctx, version, class_id, spec_id, if level == 0 { 90 } else { level });
    let raw_keys: HashMap<String, String> = guide.all_levels.iter().map(|e| (e.key.clone(), base_name(&e.name))).collect();
    for k in guide.recommended_aoe_priority.split(',').filter(|t| !t.is_empty()) {
        let nm = raw_keys.get(k).cloned().unwrap_or_default();
        if let Some(key) = lookup(&by_name, &nm).cloned() {
            add(&key);
        }
    }
    out
}

// ------------------------------------------------------------------ Pending.lua

fn lua_str(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))
}

fn lua_multiline_str(text: &str) -> String {
    let s = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\n");
    format!("\"{s}\"")
}

fn lua_rule_table(rule: &Item) -> String {
    let mut keys: Vec<&String> = rule.keys().collect();
    keys.sort();
    let parts: Vec<String> = keys
        .into_iter()
        .map(|k| match &rule[k] {
            Value::Bool(b) => format!("{k} = {b}"),
            Value::Number(n) => format!("{k} = {}", n.as_f64().map(|f| f.trunc() as i64).unwrap_or(0)),
            other => format!("{k} = {}", lua_str(&py_str(other))),
        })
        .collect();
    format!("{{ {} }}", parts.join(", "))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub key: String,
    pub label: String,
    pub command: Option<String>,
    pub macro_name: String,
    pub macro_body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EabBlock {
    pub key: String,
    pub logic_key: String,
    pub enabled: bool,
    pub pct: Option<i64>,
    pub custom_name: Option<String>,
}

pub struct PendingLayout<'a> {
    pub class_id: &'a str,
    pub slots: &'a [Item],
    pub rules: &'a Rules,
    pub title: &'a str,
    pub token: &'a str,
    pub spec_wow_id: i64,
    pub row2_enabled: bool,
    pub bindings: &'a [Binding],
    pub eab_blocks: &'a [EabBlock],
}

pub fn render_pending_bar_lua(p: &PendingLayout) -> String {
    let mut lines: Vec<String> = vec![
        "-- 由 Python 職業邏輯／天賦頁自動產生，請勿手動修改。".into(),
        "local _, NS = ...".into(),
        "NS.PendingBarLayout = {".into(),
        format!("    token = {},", lua_str(p.token)),
        format!("    class = {},", lua_str(&wow_class_of(p.class_id))),
        format!("    specID = {},", p.spec_wow_id),
        format!("    title = {},", lua_str(p.title)),
        format!("    row2Enabled = {},", p.row2_enabled),
        "    slots = {".into(),
    ];
    for item in p.slots {
        let key_str = get_str(item, "key");
        let slot = item.get("slot").and_then(py_int).or_else(|| zone_slot_number(&key_str)).unwrap_or(0);
        let name = base_name(&get_str(item, "name"));
        let id_part = first_truthy(item, &["id", "spell_id"])
            .and_then(py_int)
            .map(|i| format!("id = {i}, "))
            .unwrap_or_default();
        let mut macro_part = String::new();
        if truthy(item.get("macroName")) && truthy(item.get("macroBody")) {
            macro_part = format!(
                ", macroName = {}, macroBody = {}",
                lua_str(&get_str(item, "macroName")),
                lua_multiline_str(&get_str(item, "macroBody"))
            );
        }
        let clear_part = if truthy(item.get("clearIfMissing")) { ", clearIfMissing = true" } else { "" };
        lines.push(format!("        [{slot}] = {{ {id_part}name = {}{macro_part}{clear_part} }},", lua_str(&name)));
    }
    lines.push("    },".into());
    if !p.rules.is_empty() {
        lines.push("    rules = {".into());
        for (slot, rule) in p.rules {
            lines.push(format!("        [{slot}] = {},", lua_rule_table(rule)));
        }
        lines.push("    },".into());
    }
    if !p.eab_blocks.is_empty() {
        lines.push("    eabBlocks = {".into());
        for b in p.eab_blocks {
            let mut parts = vec![
                format!("key = {}", lua_str(&b.key)),
                format!("logicKey = {}", lua_str(&b.logic_key)),
                format!("enabled = {}", b.enabled),
            ];
            if let Some(pct) = b.pct {
                parts.push(format!("pct = {pct}"));
            }
            if let Some(n) = b.custom_name.as_ref().filter(|s| !s.is_empty()) {
                parts.push(format!("customName = {}", lua_str(n)));
            }
            lines.push(format!("        {{ {} }},", parts.join(", ")));
        }
        lines.push("    },".into());
    }
    if !p.bindings.is_empty() {
        lines.push("    bindings = {".into());
        for b in p.bindings {
            let mut parts = vec![format!("key = {}", lua_str(&b.key)), format!("label = {}", lua_str(&b.label))];
            match &b.command {
                Some(c) if !c.is_empty() => parts.push(format!("command = {}", lua_str(c))),
                _ => {
                    parts.push(format!("macroName = {}", lua_str(&b.macro_name)));
                    parts.push(format!("macroBody = {}", lua_multiline_str(&b.macro_body)));
                }
            }
            lines.push(format!("        {{ {} }},", parts.join(", ")));
        }
        lines.push("    },".into());
    }
    lines.push("}".into());
    lines.push(String::new());
    lines.join("\n")
}

/// 寫入遊戲的 `ESP32AssistBlocks_Pending.lua`（先自動同步專案版插件，保留舊檔的 NS.PendingCombatLog 行）
pub fn write_pending_lua_file(lua_text: &str, backup_root: &Path) -> Result<(PathBuf, Option<crate::addon_sync::AddonSyncResult>, Option<String>), String> {
    let addon = game_addon_dir().ok_or("找不到魔獸的 SavedVariables，無法定位插件資料夾。")?;
    let mut sync_res = None;
    let mut sync_err = None;
    if addon.is_dir() {
        if let Some(src) = crate::addon_sync::find_project_addon_dir() {
            match crate::addon_sync::sync_addon_files(&src, &addon, backup_root) {
                Ok(r) => sync_res = Some(r),
                Err(e) => sync_err = Some(format!("自動更新插件失敗：{e}（可改用 INSTALL_WOW_ADDON.cmd）")),
            }
        }
    }
    if !addon.join("ESP32AssistBlocks_BarApply.lua").is_file() {
        return Err(format!(
            "遊戲裡的插件版本太舊（{} 沒有快捷列套用功能），請先執行 INSTALL_WOW_ADDON.cmd 更新插件。",
            addon.display()
        ));
    }
    let target = addon.join("ESP32AssistBlocks_Pending.lua");
    let mut text = lua_text.to_owned();
    if !text.contains("NS.PendingCombatLog") {
        if let Ok(old) = std::fs::read_to_string(&target) {
            if let Some(ln) = old.lines().find(|l| l.contains("NS.PendingCombatLog")) {
                text = format!("{}\n{}\n", text.trim_end(), ln.trim());
            }
        }
    }
    std::fs::write(&target, text).map_err(|e| format!("寫入 {} 失敗：{e}", target.display()))?;
    Ok((target, sync_res, sync_err))
}

// ------------------------------------------------------------------ 一鍵套用（apply_class_logic_and_sync）

const SKILL_PRIORITY: [&str; 10] =
    ["Skill_1", "Skill_2", "Skill_3", "Skill_4", "Skill_5", "Skill_6", "Skill_7", "Skill_8", "Skill_9", "Skill_0"];

/// `skill_model.skill_command`：第一排直接按數字，第二排 S1~S0 按 Shift+數字
pub(crate) fn skill_command(key_label: &str) -> Value {
    let key = match key_label.strip_prefix('S') {
        Some(d) => format!("shift+{d}"),
        None => key_label.to_owned(),
    };
    json!({"action": "tap", "key": key})
}

/// `wow_spellbook.DEFAULT_ACTION_BAR_SLOTS`（設定檔缺節點時才用）
fn default_skill_node(key: &str) -> Item {
    let idx = KEY_ORDER.find(key).unwrap_or(0) as i64;
    json!({
        "x": 24 + idx * 28, "y": 194, "threshold": 175, "min_delay": 25, "max_delay": 60,
        "mode": "color", "r": 0, "g": 255, "b": 0, "tolerance": 25, "sample_mode": "3x3",
        "match_ratio": 0.30, "enabled": false, "command": skill_command(key),
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct ApplyOutcome {
    pub title: String,
    pub enabled_keys: Vec<String>,
    pub reflex_keys: Vec<(String, String)>,
    pub rules: Rules,
    pub slots: Vec<Item>,
    pub row2_enabled: bool,
    pub spec_wow_id: i64,
}

fn obj_mut<'a>(parent: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    if !parent.get(key).is_some_and(Value::is_object) {
        parent.insert(key.to_owned(), json!({}));
    }
    parent.get_mut(key).and_then(Value::as_object_mut).expect("剛建立的物件")
}

/// 更新 Profile：只啟用已解鎖輸出鍵、第二排依開關建立／停用、保存專精參數、群怪白名單與反射守護鍵
#[allow(clippy::too_many_arguments)]
pub fn apply_class_logic(
    ctx: &Ctx,
    root: &mut Map<String, Value>,
    profile: &str,
    class_id: &str,
    spec_id: &str,
    level: i64,
    raw_knobs: Option<&Item>,
    version: &str,
) -> Result<ApplyOutcome, String> {
    let d = ctx.data;
    let lv = (if level == 0 { 1 } else { level }).clamp(1, 90);
    let starter = is_starter(class_id, lv);
    let defn = get_spec_logic(ctx, class_id, spec_id, lv);
    let knobs = validate_knobs_with(&defn, raw_knobs);
    let include_utility = truthy(knobs.get("include_utility_bar")) && !starter;
    let mut slots = build_spec_slots(ctx, class_id, spec_id, lv, version, include_utility, Some(&knobs));
    let row2_items = if starter { Vec::new() } else { row2_zone_slots(ctx, class_id, spec_id, lv, version, Some(&knobs)) };
    let row2_enabled = !row2_items.is_empty();
    slots.extend(row2_items.iter().cloned());
    if knobs.get("use_eab_macros").map(|v| truthy(Some(v))).unwrap_or(true) {
        slots = attach_library_macros(&ctx.library, class_id, &slots);
    }
    let rules = build_slot_rules(ctx, class_id, spec_id, lv, Some(&knobs), version);
    let rule_disabled = |slot: Option<i64>| {
        slot.and_then(|s| rules.get(&s)).and_then(|r| r.get("enabled")) == Some(&json!(false))
    };

    let cdef = d.class_def(class_id).ok_or_else(|| format!("未知職業：{class_id}"))?;
    let sdef = d.spec_def(class_id, spec_id).ok_or_else(|| format!("未知專精：{class_id}/{spec_id}"))?;
    let prof = root
        .get_mut("profiles")
        .and_then(Value::as_object_mut)
        .and_then(|p| p.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("找不到 Profile「{profile}」"))?;

    // 全域：專精參數（依 class.spec 分開存）與反射守護鍵
    let store_key = if starter { format!("{class_id}.starter") } else { format!("{class_id}.{spec_id}") };
    let mut reflex_keys: Vec<(String, String)> = Vec::new();
    if starter {
        // 新手期：已學會的斷法／保命技能直接交給反射守護
        for it in &slots {
            if lv < get_int_or(it, "unlock_level", 1) {
                continue;
            }
            match get_str(it, "role").as_str() {
                "interrupt" => reflex_keys.push(("interrupt_key".into(), get_str(it, "key"))),
                "lowhp" => reflex_keys.push(("lowhp_key".into(), get_str(it, "key"))),
                _ => {}
            }
        }
    } else if include_utility {
        if let Some(draft) = d.talents.get(class_id).and_then(|t| t.draft.get(spec_id)) {
            for k in ["lowhp_key", "interrupt_key"] {
                if truthy(draft.get(k)) {
                    reflex_keys.push((k.to_owned(), py_str(&draft[k])));
                }
            }
        }
    }
    {
        let global = obj_mut(prof, "global");
        let logic = obj_mut(global, "class_logic");
        logic.insert(store_key.clone(), Value::Object(knobs.clone()));
        if let Some(bars) = logic.get_mut("_custom_bars").and_then(Value::as_object_mut) {
            bars.remove(&store_key);
        }
        if !reflex_keys.is_empty() {
            let rg = obj_mut(global, "reflex_guard");
            for (k, v) in &reflex_keys {
                let norm = crate::game_bindings::normalize_key_spec(v)
                    .ok_or_else(|| format!("天賦資料的反射守護按鍵「{v}」韌體不支援"))?;
                rg.insert(k.clone(), json!(norm));
                // 該鍵的斷法／保命技能已學會（等級到了或遊戲法術書有）就順便開啟自動觸發；不會替使用者關掉
                let learned = slots.iter().any(|it| get_str(it, "key") == *v && lv >= get_int_or(it, "unlock_level", 10));
                if learned {
                    let flag = if k == "interrupt_key" { "interrupt_enabled" } else { "lowhp_enabled" };
                    rg.insert(flag.into(), json!(true));
                }
            }
        }
    }

    let cls = obj_mut(obj_mut(prof, "classes"), class_id);
    {
        let shared = obj_mut(cls, "shared");
        // 開戰模式只在還沒設定時套用職業預設；使用者在主控台選過的「自動開戰／手動第一下」不覆蓋
        let has_mode = shared.get("combat_mode").and_then(Value::as_str).is_some_and(|m| !m.is_empty());
        if let Some(mode) = defn.default_combat_mode.as_ref().filter(|m| !m.is_empty() && !has_mode) {
            shared.insert("combat_mode".into(), json!(mode));
        }
        if !defn.show_hunter_mark {
            shared.insert("hunter_mark_mode".into(), json!("off"));
        }
    }
    let spec = obj_mut(obj_mut(cls, "specs"), spec_id);
    let nodes = obj_mut(spec, "nodes");

    let slot_by_key: HashMap<String, &Item> = slots.iter().map(|s| (get_str(s, "key"), s)).collect();
    let mut enabled_keys: Vec<String> = Vec::new();
    for key in KEY_ORDER.chars().map(|c| c.to_string()) {
        let node_name = format!("Skill_{key}");
        let node = nodes.entry(node_name).or_insert_with(|| Value::Object(default_skill_node(&key)));
        let Some(node) = node.as_object_mut() else { continue };
        let slot_num = zone_slot_number(&key);
        let rule = slot_num.and_then(|s| rules.get(&s));
        match slot_by_key.get(&key) {
            Some(item) if lv >= get_int_or(item, "unlock_level", 1) && !rule_disabled(slot_num) => {
                node.insert("enabled".into(), json!(true));
                let lock = rule.is_some_and(|r| truthy(r.get("dotLockSec")));
                node.insert("post_dispatch_cooldown_ms".into(), json!(if lock { 1200 } else { 220 }));
                node.insert("draft_skill_name".into(), item["name"].clone());
                node.insert("command".into(), skill_command(&key));
                enabled_keys.push(key.clone());
            }
            _ => {
                node.insert("enabled".into(), json!(false));
            }
        }
    }

    // 第二排：AoE 區（群怪模式）、核心擴充（開關）、驅散控場機動（智能目標開關；術士自動魅惑一律）
    let num = |n: Option<&Value>, dflt: i64| n.and_then(py_int).unwrap_or(dflt);
    let row1_x = num(nodes.get("Skill_1").and_then(|n| n.get("x")), 24);
    let row1_y = num(nodes.get("Skill_1").and_then(|n| n.get("y")), 194);
    let mut step_x = nodes.get("Skill_2").map(|n| num(n.get("x"), row1_x + 28) - row1_x).unwrap_or(28);
    if step_x <= 0 {
        step_x = 28;
    }
    let row2_auto = |item: &Item| match get_str(item, "zone").as_str() {
        "aoe" => true,
        "ext" => truthy(knobs.get("rotation_ext_enable")) || !truthy(item.get("rotation_ext")),
        "tactical" => truthy(knobs.get("tactical_row2_enable")) || truthy(item.get("macroName")),
        _ => false,
    };
    let row2_by_key: HashMap<String, &Item> = row2_items.iter().map(|i| (get_str(i, "key"), i)).collect();
    for (idx, k) in KEY_ORDER.chars().enumerate() {
        let key_label = format!("S{k}");
        let node_name = format!("Skill_{key_label}");
        let item = row2_by_key.get(&key_label).copied();
        let on = row2_enabled
            && item.is_some_and(|it| row2_auto(it) && lv >= get_int_or(it, "unlock_level", 10))
            && !rule_disabled(zone_slot_number(&key_label));
        if let (true, Some(item)) = (on, item) {
            let mut n = nodes.get(&node_name).and_then(Value::as_object).cloned().unwrap_or_default();
            for (f, v) in [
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
                n.entry(f).or_insert(v);
            }
            n.insert("x".into(), json!(row1_x + idx as i64 * step_x));
            n.insert("y".into(), json!(row1_y + 26));
            n.insert("enabled".into(), json!(true));
            n.insert("post_dispatch_cooldown_ms".into(), json!(400));
            n.insert("draft_skill_name".into(), item["name"].clone());
            n.insert("command".into(), skill_command(&key_label));
            nodes.insert(node_name, Value::Object(n));
            enabled_keys.push(key_label);
        } else if let Some(n) = nodes.get_mut(&node_name).and_then(Value::as_object_mut) {
            n.insert("enabled".into(), json!(false));
        }
    }

    spec.insert("skill_priority".into(), json!(SKILL_PRIORITY));
    // 新手期沒有群怪專用的排法：清空名單（空的＝全部都用），不然會留著以前專精的名單，群怪時跳過主力技能
    let pri = if starter {
        Vec::new()
    } else {
        aoe_zone_priority(ctx, class_id, spec_id, lv, version, Some(&knobs), Some(&enabled_keys))
    };
    obj_mut(spec, "aoe_mode").insert("skill_priority".into(), json!(pri));

    let spec_label = if starter { "新手期".to_owned() } else { sdef.name.clone() };
    Ok(ApplyOutcome {
        title: format!("{}・{}（Lv.{}）", cdef.name, spec_label, lv),
        enabled_keys,
        reflex_keys,
        rules,
        slots,
        row2_enabled,
        spec_wow_id: if starter { 0 } else { spec_wow_id(d, class_id, spec_id) },
    })
}

/// 本機時間 (年, 月, 日, 時, 分, 秒)；非 Windows 環境退回 UTC
pub fn local_now() -> (i64, i64, i64, i64, i64, i64) {
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime 只寫入回傳的 SYSTEMTIME，沒有其他前置條件
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (t.wYear as i64, t.wMonth as i64, t.wDay as i64, t.wHour as i64, t.wMinute as i64, t.wSecond as i64)
    }
    #[cfg(not(windows))]
    {
        let s = utc_token();
        let p = |a: usize, b: usize| s[a..b].parse::<i64>().unwrap_or(0);
        (p(0, 4), p(4, 6), p(6, 8), p(8, 10), p(10, 12), p(12, 14))
    }
}

/// `time.strftime('%Y%m%d%H%M%S')`：插件用來分辨新的一次套用
pub fn local_token() -> String {
    let (y, mo, d, h, mi, s) = local_now();
    format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}")
}

/// `time.strftime('%Y-%m-%d %H:%M')`
pub fn local_time_string() -> String {
    let (y, mo, d, h, mi, _) = local_now();
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

/// 依 UNIX 時間產生 `YYYYMMDDHHMMSS`（UTC）
#[cfg_attr(windows, allow(dead_code))]
pub fn utc_token() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}{month:02}{day:02}{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[derive(Debug, Clone)]
pub struct ApplyReport {
    pub outcome: ApplyOutcome,
    pub backup: PathBuf,
    pub pending_path: Option<PathBuf>,
    pub pending_error: Option<String>,
    pub detail: String,
}

/// 一鍵聯動：寫回 config.json（先備份），再產生並寫入遊戲 `ESP32AssistBlocks_Pending.lua`
#[allow(clippy::too_many_arguments)]
pub fn apply_and_sync(
    ctx: &Ctx,
    config: &Path,
    backup_dir: &Path,
    profile: &str,
    class_id: &str,
    spec_id: &str,
    level: i64,
    raw_knobs: Option<&Item>,
    version: &str,
) -> Result<ApplyReport, String> {
    let mut outcome: Option<ApplyOutcome> = None;
    let mut profile_after = Value::Null;
    let (backup, _) = crate::profile_admin::modify_config(config, backup_dir, |root| {
        let o = apply_class_logic(ctx, root, profile, class_id, spec_id, level, raw_knobs, version)?;
        note_applied(root, profile, class_id, level);
        profile_after = root["profiles"][profile].clone();
        let msg = o.title.clone();
        outcome = Some(o);
        Ok(msg)
    })?;
    let outcome = outcome.ok_or("套用結果遺失")?;

    let inputs = crate::game_bindings::BindingInputs::from_profile(&profile_after, class_id, spec_id);
    let (bindings, binding_notes) = crate::game_bindings::required_bindings(&inputs);
    let (mut blocks, mut block_notes) = crate::game_bindings::required_blocks(&inputs.aoe, class_id, None);
    // 自動斷法／低血量保命已開啟時，順便打開遊戲插件對應的狀態色塊（低血量色塊插件預設關閉）
    let rg = &profile_after["global"]["reflex_guard"];
    for (flag, key, label) in [("interrupt_enabled", "interrupt", "自動斷法"), ("lowhp_enabled", "lowhp", "自身低血量")] {
        if truthy(rg.get(flag)) {
            blocks.push(EabBlock {
                key: key.into(),
                logic_key: key.into(),
                enabled: true,
                pct: None,
                custom_name: None,
            });
            block_notes.push(format!("{label}色塊已開啟（按鍵 {}）", py_str(&rg[if key == "interrupt" { "interrupt_key" } else { "lowhp_key" }])));
        }
    }
    let token = local_token();
    let lua = render_pending_bar_lua(&PendingLayout {
        class_id,
        slots: &outcome.slots,
        rules: &outcome.rules,
        title: &outcome.title,
        token: &token,
        spec_wow_id: outcome.spec_wow_id,
        row2_enabled: outcome.row2_enabled,
        bindings: &bindings,
        eab_blocks: &blocks,
    });
    let addon_backup = crate::addon_sync::find_project_addon_dir()
        .and_then(|d| d.parent().map(|p| p.join("backups")))
        .unwrap_or_else(|| backup_dir.to_path_buf());
    let (pending_path, pending_error, detail) = match write_pending_lua_file(&lua, &addon_backup) {
        Ok((path, sync, sync_err)) => {
            let detail = crate::game_bindings::describe(sync.as_ref(), sync_err.as_deref(), &block_notes, &bindings, &binding_notes);
            (Some(path), None, detail)
        }
        Err(e) => (None, Some(e), String::new()),
    };
    Ok(ApplyReport { outcome, backup, pending_path, pending_error, detail })
}

/// 記下這個角色上次是用幾級套用的，之後才知道升級或學到專精後該不該重新套用
fn note_applied(root: &mut Item, profile: &str, class_id: &str, level: i64) {
    let logic = root.get_mut("profiles").and_then(|p| p.get_mut(profile)).and_then(|p| p.get_mut("global")).and_then(|g| g.get_mut("class_logic"));
    if let Some(logic) = logic.and_then(Value::as_object_mut) {
        logic.insert("_applied".into(), json!({"class": class_id, "level": level}));
    }
}

/// 上次套用時的等級（換過職業就不算）
pub fn applied_level(profile: &Value, class_id: &str) -> Option<i64> {
    let a = &profile["global"]["class_logic"]["_applied"];
    (a["class"] == class_id).then(|| a["level"].as_i64()).flatten()
}

/// 現在的等級和上次套用時差多少，需要重新套用就回傳原因
pub fn needs_apply(profile: &Value, class_id: &str, level: i64, plan: &[Item]) -> Option<String> {
    let was = applied_level(profile, class_id)?;
    match (is_starter(class_id, was), is_starter(class_id, level)) {
        (true, false) => return Some("已經學會專精，設定還是新手期的".to_owned()),
        (false, true) => return Some(format!("角色才 {level} 級、還沒有專精，設定卻是專精用的")),
        _ => {}
    }
    let new: Vec<String> = plan
        .iter()
        .filter(|x| !matches!(get_str(x, "zone").as_str(), "utility" | "tactical" | "macro"))
        .filter(|x| (was + 1..=level).contains(&get_int_or(x, "unlock_level", 1)))
        .map(|x| get_str(x, "name"))
        .collect();
    (!new.is_empty()).then(|| format!("升到 {level} 級學會「{}」，設定裡還沒有", new.iter().take(2).cloned().collect::<Vec<_>>().join("」「")))
}

/// 打開或關掉幾個第一排的技能格
pub fn enable_slots(root: &mut Item, profile: &str, class_id: &str, spec_id: &str, names: &[String], on: bool) -> Result<String, String> {
    let nodes = root
        .get_mut("profiles")
        .and_then(|p| p.get_mut(profile))
        .and_then(|p| p.get_mut("classes"))
        .and_then(|c| c.get_mut(class_id))
        .and_then(|c| c.get_mut("specs"))
        .and_then(|s| s.get_mut(spec_id))
        .and_then(|s| s.get_mut("nodes"))
        .and_then(Value::as_object_mut)
        .ok_or("設定檔裡找不到這個專精的技能格")?;
    let mut keys = Vec::new();
    for name in names {
        let key = name.strip_prefix("Skill_").filter(|k| k.len() == 1 && KEY_ORDER.contains(k)).ok_or("不是第一排的技能格")?;
        let node = nodes.get_mut(name).and_then(Value::as_object_mut).ok_or_else(|| format!("設定檔裡沒有 {key} 號技能格"))?;
        node.insert("enabled".into(), json!(on));
        node.entry("command").or_insert_with(|| skill_command(key));
        keys.push(key);
    }
    Ok(format!("已{} {} 號技能", if on { "打開" } else { "關掉" }, keys.join("、")))
}

/// 角色等級與遊戲版本（`python/guide_state.json`，與 Python 技能書頁共用）
pub fn load_guide_state(python_dir: &Path) -> (String, i64) {
    let d = data();
    let v: Value = std::fs::read_to_string(python_dir.join("guide_state.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let ver = v["game_version"].as_str().filter(|s| d.game_versions.contains_key(*s)).unwrap_or("retail").to_owned();
    let lv = v["character_level"].as_i64().unwrap_or(20).clamp(1, d.max_level_for(&ver));
    (ver, lv)
}

pub fn save_guide_state(python_dir: &Path, version: &str, level: i64) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!({"game_version": version, "character_level": level}))
        .map_err(|e| e.to_string())?;
    std::fs::write(python_dir.join("guide_state.json"), text).map_err(|e| format!("寫入 guide_state.json 失敗：{e}"))
}

/// 已存的專精參數（`global.class_logic["class.spec"]`，新手期為 `class.starter`）
pub fn saved_knobs(ctx: &Ctx, profile: &Value, class_id: &str, spec_id: &str, level: i64) -> Item {
    let key = if is_starter(class_id, level) { format!("{class_id}.starter") } else { format!("{class_id}.{spec_id}") };
    let raw = profile["global"]["class_logic"][key.as_str()].as_object();
    validate_knob_values(ctx, class_id, spec_id, raw, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden() -> Value {
        serde_json::from_str(include_str!("../data/class_logic_golden.json")).unwrap()
    }

    fn ctx_with(library: MacroLibrary) -> Ctx<'static> {
        Ctx { data: data(), custom_spellbook: json!({}), library, known: HashMap::new() }
    }

    #[test]
    fn tells_when_the_loop_must_be_applied_again() {
        let ctx = ctx_with(MacroLibrary::new());
        let mut root = json!({"profiles": {"P": {"global": {"class_logic": {}}}}}).as_object().unwrap().clone();
        let plan = |lv| zone_plan(&ctx, "rogue", "assassination", lv, "retail", None);
        assert_eq!(needs_apply(&root["profiles"]["P"], "rogue", 6, &plan(6)), None, "沒有紀錄就不亂提醒");
        note_applied(&mut root, "P", "rogue", 6);
        let at = |root: &Item, lv| needs_apply(&root["profiles"]["P"], "rogue", lv, &plan(lv));
        assert_eq!(at(&root, 6), None);
        assert!(at(&root, 7).unwrap().contains("伏擊"));
        assert!(at(&root, 10).unwrap().contains("已經學會專精"));
        note_applied(&mut root, "P", "rogue", 80);
        assert!(at(&root, 6).unwrap().contains("還沒有專精"));
        assert_eq!(needs_apply(&root["profiles"]["P"], "mage", 6, &[]), None, "換過職業");
    }

    #[test]
    fn opens_only_the_first_row() {
        let mut root = json!({"profiles": {"P": {"classes": {"rogue": {"specs": {"outlaw": {"nodes": {
            "Skill_6": {"enabled": false}, "Skill_3": {"enabled": false, "command": {"action": "tap", "key": "f"}}}}}}}}}});
        let root = root.as_object_mut().unwrap();
        let go = |root: &mut Item, n: &str| enable_slots(root, "P", "rogue", "outlaw", &[n.to_owned()], true);
        assert_eq!(go(root, "Skill_6").unwrap(), "已打開 6 號技能");
        go(root, "Skill_3").unwrap();
        let nodes = &root["profiles"]["P"]["classes"]["rogue"]["specs"]["outlaw"]["nodes"];
        assert_eq!(nodes["Skill_6"], json!({"enabled": true, "command": {"action": "tap", "key": "6"}}));
        assert_eq!(nodes["Skill_3"]["command"]["key"], "f", "自己改過的按鍵要留著");
        assert!(go(root, "Skill_S1").is_err() && go(root, "Node_Target").is_err() && go(root, "Skill_9").is_err());
    }

    #[test]
    fn rogue_starter_opener_follows_spellbook_levels() {
        let d = data();
        let pick = |lv| starter_slots_for(d, "rogue", lv, None).iter().map(|x| (get_str(x, "key"), get_str(x, "name"))).collect::<Vec<_>>();
        let lv6 = pick(6);
        assert!(lv6.contains(&("2".into(), "偷襲".into())));
        assert!(!lv6.iter().any(|(_, n)| n == "伏擊"));
        let lv7 = pick(7);
        assert!(lv7.contains(&("2".into(), "伏擊".into())));
        assert!(!lv7.iter().any(|(_, n)| n == "偷襲"));
        assert_eq!(pick(1), [("6".to_owned(), "邪惡攻擊".to_owned())]); // 剔骨 Lv.2、偷襲 Lv.3、腳踢 Lv.6
        assert!(!pick(7).iter().any(|(_, n)| n == "赤紅藥瓶"));
        assert!(pick(8).contains(&("9".into(), "赤紅藥瓶".into())));
        // 遊戲法術書已學會就不看等級
        let mut k = KnownSpells::default();
        k.ids.insert(8676);
        assert!(starter_slots_for(d, "rogue", 5, Some(&k)).iter().any(|x| get_str(x, "name") == "伏擊"));
        k.level = 80;
        assert!(!starter_slots_for(d, "rogue", 5, Some(&k)).iter().any(|x| get_str(x, "name") == "伏擊"), "別的角色學的不算");
    }

    /// 13 個職業、1～9 級逐級套用：只開學得到的技能，每一級都有東西可打，條件都對得到格子
    #[test]
    fn every_class_has_a_starter_loop() {
        let ctx = ctx_with(MacroLibrary::new());
        assert_eq!(data().starters.len(), ALL_CLASS_IDS.len());
        for cid in ALL_CLASS_IDS {
            let spec = data().class_def(cid).unwrap().specs[0].id.clone();
            let first = if ["death_knight", "demon_hunter"].contains(&cid) { 8 } else { 1 };
            for lv in first..10 {
                let mut root = json!({"profiles": {"P": {}}}).as_object().cloned().unwrap();
                let out = apply_class_logic(&ctx, &mut root, "P", cid, &spec, lv, None, "retail").unwrap();
                let tag = format!("{cid} Lv.{lv}");
                assert_eq!(out.spec_wow_id, 0, "{tag}");
                assert!(!out.enabled_keys.is_empty(), "{tag} 沒有技能可用");
                for k in &out.enabled_keys {
                    let s = out.slots.iter().find(|s| get_str(s, "key") == *k).unwrap();
                    assert!(get_int_or(s, "unlock_level", 99) <= lv && get_int_or(s, "id", 0) > 0, "{tag} {k}");
                    assert!(!["interrupt", "lowhp"].contains(&get_str(s, "role").as_str()), "{tag} {k} 應交給防護");
                }
                let p = &root["profiles"]["P"];
                let rg = &p["global"]["reflex_guard"];
                for (role, key, on) in [("interrupt", "interrupt_key", "interrupt_enabled"), ("lowhp", "lowhp_key", "lowhp_enabled")] {
                    match out.slots.iter().find(|s| get_str(s, "role") == role) {
                        Some(s) => assert!(rg[key] == get_str(s, "key") && rg[on] == true, "{tag} {role}"),
                        None => assert!(rg.get(on).is_none(), "{tag} {role}"),
                    }
                }
                assert_eq!(p["classes"][cid]["specs"][spec.as_str()]["aoe_mode"]["skill_priority"], json!([]), "{tag}");
            }
            assert!(!is_starter(cid, 10));
        }
    }

    #[test]
    fn starter_rules_reach_the_addon() {
        let ctx = ctx_with(MacroLibrary::new());
        let rules = |c: &str, s: &str, lv, k: Value| build_slot_rules(&ctx, c, s, lv, k.as_object(), "retail");
        let r = rules("priest", "shadow", 5, json!({}));
        assert_eq!(r[&1], *json!({"targetMode": "self_lowhp", "selfHpBelow": 55}).as_object().unwrap());
        assert_eq!((&r[&2]["dotLockSec"], &r[&3]["noMove"]), (&json!(12), &json!(true)));
        assert_eq!(r[&9]["enabled"], false);
        let r = rules("mage", "frost", 5, json!({"no_cast_while_moving": false}));
        assert!(!r.contains_key(&2), "關掉就不限制");
        let r = rules("rogue", "outlaw", 7, json!({}));
        assert_eq!((&r[&2]["stealthOnly"], &r[&3]["secMin"]), (&json!(true), &json!(4)));
    }

    #[test]
    fn learned_interrupt_and_lowhp_are_placed_and_enabled() {
        // 盜賊新手期 Lv.6：腳踢放鍵 7 並開自動斷法；赤紅藥瓶 Lv.8 前不放
        let ctx = ctx_with(MacroLibrary::new());
        let old = json!({"rogue": {"specs": {"assassination": {"aoe_mode": {"skill_priority": ["Skill_3", "Skill_2"]}}}}});
        let mut root = json!({"profiles": {"P": {"classes": old}}}).as_object().cloned().unwrap();
        let out = apply_class_logic(&ctx, &mut root, "P", "rogue", "assassination", 6, None, "retail").unwrap();
        let aoe = &root["profiles"]["P"]["classes"]["rogue"]["specs"]["assassination"]["aoe_mode"];
        assert_eq!(aoe["skill_priority"], json!([]), "舊專精的群怪名單要清掉");
        assert!(out.slots.iter().any(|x| get_str(x, "key") == "7" && get_str(x, "name") == "腳踢"));
        assert!(!out.slots.iter().any(|x| get_str(x, "key") == "9"));
        assert!(!out.enabled_keys.contains(&"7".to_owned()), "腳踢不參與一般輸出");
        let rg = &root["profiles"]["P"]["global"]["reflex_guard"];
        assert_eq!(rg["interrupt_key"], "7");
        assert_eq!(rg["interrupt_enabled"], true);
        assert!(rg.get("lowhp_enabled").is_none());

        // 戰士 Lv.5：拳擊要 Lv.7，但遊戲法術書已學會就放上鍵 7
        let mut ctx = ctx_with(MacroLibrary::new());
        let mut k = KnownSpells::default();
        k.names.insert("拳擊".into());
        ctx.known.insert("warrior".into(), k);
        let mut root = json!({"profiles": {"P": {}}}).as_object().cloned().unwrap();
        let out = apply_class_logic(&ctx, &mut root, "P", "warrior", "arms", 5, None, "retail").unwrap();
        assert!(out.slots.iter().any(|x| get_str(x, "key") == "7" && get_str(x, "name") == "拳擊" && get_int_or(x, "unlock_level", 10) <= 5));
        assert_eq!(root["profiles"]["P"]["global"]["reflex_guard"]["interrupt_enabled"], true);
    }

    #[test]
    fn matches_python_golden_outputs() {
        let g = golden();
        let library: MacroLibrary = serde_json::from_value(g["library"].clone()).unwrap();
        let ctx = ctx_with(library);
        let cases = g["cases"].as_array().unwrap();
        assert!(cases.len() >= 200);
        let mut fails = Vec::new();
        for c in cases {
            let (cid, sid, lv) = (c["class_id"].as_str().unwrap(), c["spec_id"].as_str().unwrap(), c["level"].as_i64().unwrap());
            let tag = format!("{cid}.{sid}@{lv}/{}", c["variant"]);
            // 新手期改用遊戲資料表排的循環（data/starter_logic.json），刻意與 Python 不同
            if is_starter(cid, lv) {
                continue;
            }
            let raw = c["raw_knobs"].as_object().unwrap();
            let defn = get_spec_logic(&ctx, cid, sid, lv);
            let keys: Vec<Value> = defn.knobs.iter().map(|k| json!(k.key)).collect();
            let labels: Vec<Value> = defn.knobs.iter().map(|k| json!(k.label)).collect();
            if Value::Array(keys) != c["knob_keys"] || Value::Array(labels) != c["knob_labels"] {
                fails.push(format!("{tag}: knobs"));
            }
            let vk = validate_knobs_with(&defn, Some(raw));
            if Value::Object(vk.clone()) != c["knobs"] {
                fails.push(format!("{tag}: validate"));
            }
            let plan = zone_plan(&ctx, cid, sid, lv, "retail", Some(&vk));
            let plan_v = Value::Array(plan.iter().cloned().map(Value::Object).collect());
            if plan_v != c["zone_plan"] {
                fails.push(format!("{tag}: zone_plan\n rust={plan_v}\n py  ={}", c["zone_plan"]));
            }
            let rules = build_slot_rules(&ctx, cid, sid, lv, Some(raw), "retail");
            let rules_v: Map<String, Value> = rules.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect();
            if Value::Object(rules_v.clone()) != c["rules"] {
                fails.push(format!("{tag}: rules\n rust={}\n py  ={}", Value::Object(rules_v), c["rules"]));
            }
            let aoe = aoe_zone_priority(&ctx, cid, sid, lv, "retail", Some(&vk), None);
            if json!(aoe) != c["aoe_priority"] {
                fails.push(format!("{tag}: aoe {aoe:?} vs {}", c["aoe_priority"]));
            }
            let summary = summary_text(&ctx, cid, sid, lv, "retail");
            if json!(summary) != c["summary"] {
                fails.push(format!("{tag}: summary\n rust={summary}\n py  ={}", c["summary"]));
            }
            let att = attach_library_macros(&ctx.library, cid, &plan);
            let att_v = Value::Array(att.into_iter().map(Value::Object).collect());
            if att_v != c["attached"] {
                fails.push(format!("{tag}: attached"));
            }
        }
        assert!(fails.is_empty(), "{} 個不一致：\n{}", fails.len(), fails.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn rust_lua_parser_matches_python_macro_library() {
        let g = golden();
        let py: MacroLibrary = serde_json::from_value(g["library"].clone()).unwrap();
        let lua = crate::addon_sync::find_project_addon_dir()
            .map(|d| d.join("ESP32AssistBlocks_MacrosData.lua"))
            .and_then(|p| std::fs::read_to_string(p).ok());
        let Some(lua) = lua else { return };
        let rs = parse_builtin_macros_lua(&lua).unwrap();
        assert_eq!(rs.len(), py.len());
        for (cls, list) in &py {
            assert_eq!(rs.get(cls), Some(list), "{cls}");
        }
    }

    #[test]
    fn macro_helpers_follow_python_rules() {
        assert_eq!(macro_primary_spell("#showtooltip 魅惑\n/cast 魅惑"), "魅惑");
        assert_eq!(macro_primary_spell("/cast [@focus,harm] [nodead] 腳踢; 腳踢"), "腳踢");
        assert_eq!(macro_retarget_kind("/cast [@focus,exists,harm] 魅惑"), Some("harm"));
        assert_eq!(macro_retarget_kind("/cast [@focus,help] 誤導"), Some("help"));
        assert_eq!(macro_retarget_kind("/cast [@player] 盾"), None);
        assert!(!macro_safe_for_auto_press("/cast 靈龜守護\n/cancelaura 靈龜守護"));
        assert!(!macro_safe_for_auto_press("/cast 火球術\n/stopcasting"));
        assert!(macro_safe_for_auto_press("/stopcasting\n/cast 腳踢"));
        assert_eq!(base_name("暗影打擊 / 背刺（潛行）"), "暗影打擊");
        assert_eq!(zone_slot_number("S0"), Some(20));
        assert_eq!(zone_slot_number("0"), Some(10));
    }

    #[test]
    fn pending_lua_renders_slots_rules_and_bindings() {
        let slots: Vec<Item> = vec![
            json!({"key": "1", "slot": 1, "name": "邪惡攻擊 / x", "id": 1752}).as_object().cloned().unwrap(),
            json!({"key": "S9", "slot": 19, "name": "戰鬥換怪", "macroName": "戰鬥換怪", "macroBody": "a\n\"b\"", "clearIfMissing": true})
                .as_object()
                .cloned()
                .unwrap(),
        ];
        let mut rules = Rules::new();
        rules.insert(3, json!({"secMin": 4, "enabled": false, "targetMode": "any"}).as_object().cloned().unwrap());
        let bindings = vec![Binding {
            key: "F11".into(),
            label: "AoE 戰鬥換目標".into(),
            command: None,
            macro_name: "戰鬥換怪".into(),
            macro_body: "/x".into(),
        }];
        let text = render_pending_bar_lua(&PendingLayout {
            class_id: "rogue",
            slots: &slots,
            rules: &rules,
            title: "盜賊・暴徒",
            token: "20261212",
            spec_wow_id: 260,
            row2_enabled: true,
            bindings: &bindings,
            eab_blocks: &[],
        });
        assert!(text.contains("    class = \"ROGUE\","));
        assert!(text.contains("        [1] = { id = 1752, name = \"邪惡攻擊\" },"));
        assert!(text.contains("macroBody = \"a\\n\\\"b\\\"\", clearIfMissing = true }"));
        assert!(text.contains("        [3] = { enabled = false, secMin = 4, targetMode = \"any\" },"));
        assert!(text.contains("{ key = \"F11\", label = \"AoE 戰鬥換目標\", macroName = \"戰鬥換怪\", macroBody = \"/x\" }"));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn apply_updates_profile_nodes_and_logic_store() {
        let ctx = ctx_with(MacroLibrary::new());
        let mut root = json!({"profiles": {"P": {"global": {}, "classes": {"rogue": {"shared": {}, "specs": {"outlaw": {
            "nodes": {"Skill_1": {"x": 30, "y": 200, "enabled": false}, "Skill_2": {"x": 60, "y": 200}},
            "aoe_mode": {"enabled": false}
        }}}}}}});
        let root = root.as_object_mut().unwrap();
        let mut raw = Item::new();
        raw.insert("tactical_row2_enable".into(), json!(true));
        let o = apply_class_logic(&ctx, root, "P", "rogue", "outlaw", 90, Some(&raw), "retail").unwrap();
        assert_eq!(o.title, "盜賊・暴徒 / 戰鬥（Lv.90）");
        assert_eq!(o.spec_wow_id, 260);
        assert!(o.row2_enabled);
        let spec = &root["profiles"]["P"]["classes"]["rogue"]["specs"]["outlaw"];
        assert_eq!(spec["nodes"]["Skill_1"]["enabled"], json!(true));
        assert_eq!(spec["nodes"]["Skill_1"]["command"], json!({"action": "tap", "key": "1"}));
        assert_eq!(spec["skill_priority"][0], json!("Skill_1"));
        assert!(spec["aoe_mode"]["skill_priority"].as_array().is_some_and(|a| !a.is_empty()));
        // 第二排沿用第一排間距（30 起、每格 30），往下 26
        let s6 = &spec["nodes"]["Skill_S6"];
        if s6.is_object() && s6["enabled"] == json!(true) {
            assert_eq!(s6["x"], json!(30 + 5 * 30));
            assert_eq!(s6["y"], json!(226));
            assert_eq!(s6["command"]["key"], json!("shift+6"));
        }
        let stored = &root["profiles"]["P"]["global"]["class_logic"]["rogue.outlaw"];
        assert_eq!(stored["tactical_row2_enable"], json!(true));
        assert_eq!(root["profiles"]["P"]["classes"]["rogue"]["shared"]["combat_mode"], json!("manual_first_hit"));
        assert!(o.enabled_keys.iter().any(|k| k.starts_with('S')));
    }

    #[test]
    fn tokens_are_fourteen_digits() {
        for t in [utc_token(), local_token()] {
            assert_eq!(t.len(), 14);
            assert!(t.starts_with("20"));
        }
        assert_eq!(local_time_string().len(), 16);
    }
    #[test]
    fn recommended_party_strategy_matches_python_registry() {
        let d = data();
        assert_eq!(d.recommended_party_strategy("priest", "discipline"), "discipline");
        assert_eq!(d.recommended_party_strategy("priest", "holy"), "holy");
        assert_eq!(d.recommended_party_strategy("druid", "restoration"), "preventive_heal");
        assert_eq!(d.recommended_party_strategy("hunter", "beast_mastery"), "ally_utility");
        // 沒有指定：補師→直覺補血，其他→隊友支援
        assert_eq!(d.recommended_party_strategy("mage", "frost"), "ally_utility");
        assert_eq!(d.recommended_party_strategy("nope", "x"), "ally_utility");
        assert!(d.party_support_hint("hunter", "beast_mastery").starts_with("[野獸控制] 可將輔助鍵設為誤導"));
        assert_eq!(d.party_support_hint("mage", "frost"), "[冰霜] 建議策略：隊友支援(誤導/保命)");
        assert_eq!(d.spec_def("hunter", "beast_mastery").unwrap().preset_group.as_deref(), Some("hunter_barbed"));
        assert!(!d.class_def("monk").unwrap().classic_available);
    }
}
