//! Python 送鍵需要遊戲端配合的按鍵綁定與 /eab 色塊（1:1 移植 `game_bindings.py`、`hid_keys.py` 與
//! `eab_sync.choose_enemy_count_block`）。結果寫進 `ESP32AssistBlocks_Pending.lua` 由插件套用。

use crate::class_logic::{truthy, Binding, EabBlock};
use crate::eab_sync::{self, LuaValue};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

// ------------------------------------------------------------------ hid_keys

const MAX_SPEC_LEN: usize = 23;
pub(crate) const NAMED_KEYS: [&str; 22] = [
    "tab", "enter", "return", "space", "esc", "escape", "backspace", "bs", "delete", "del", "insert", "ins", "home",
    "end", "pageup", "pgup", "pagedown", "pgdn", "up", "down", "left", "right",
];
const MOD_PREFIXES: [&str; 7] = ["ctrl+", "ctl+", "shift+", "alt+", "c+", "s+", "a+"];
pub(crate) const ASCII_KEYS: &str = "abcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*()_+-=[];'`,./\\\":<>?{|}~ \t";

pub(crate) fn parse_fkey(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 2 || b[0] != b'f' {
        return false;
    }
    let mut num = 0u32;
    for &c in &b[1..] {
        if !c.is_ascii_digit() {
            return false;
        }
        num = num * 10 + (c - b'0') as u32;
        if num > 24 {
            return false;
        }
    }
    (1..=24).contains(&num)
}

/// 韌體 `usb_hid_parse_key_spec(spec)` 是否會成功
pub fn firmware_accepts(spec: &str) -> bool {
    if spec.is_empty() {
        return false;
    }
    if spec == "\t" || spec == " " {
        return true;
    }
    let compact: String = spec.chars().filter(|c| *c != ' ' && *c != '\t').collect();
    if compact.chars().count() > MAX_SPEC_LEN || !compact.is_ascii() {
        return false;
    }
    let mut p = compact.to_ascii_lowercase();
    if p.is_empty() {
        return false;
    }
    let mut has_mod = false;
    while let Some(pre) = MOD_PREFIXES.iter().find(|m| p.starts_with(**m)) {
        has_mod = true;
        p = p[pre.len()..].to_owned();
    }
    if !has_mod && p.len() == 2 && !p.starts_with('f') && "csa".contains(&p[..1]) {
        p = p[1..].to_owned();
    }
    if parse_fkey(&p) || NAMED_KEYS.contains(&p.as_str()) {
        return true;
    }
    p.len() == 1 && ASCII_KEYS.contains(p.as_str())
}

/// `hid_keys.validate_hid_key_spec`：回傳去空白、轉小寫的標準寫法
pub fn normalize_key_spec(raw: &str) -> Option<String> {
    let compact: String = raw.chars().filter(|c| *c != ' ' && *c != '\t').collect::<String>().to_lowercase();
    if compact.is_empty() || !firmware_accepts(&compact) {
        return None;
    }
    Some(compact)
}

fn named_to_wow(p: &str) -> Option<&'static str> {
    Some(match p {
        "tab" => "TAB",
        "enter" | "return" => "ENTER",
        "space" => "SPACE",
        "backspace" | "bs" => "BACKSPACE",
        "delete" | "del" => "DELETE",
        "insert" | "ins" => "INSERT",
        "home" => "HOME",
        "end" => "END",
        "pageup" | "pgup" => "PAGEUP",
        "pagedown" | "pgdn" => "PAGEDOWN",
        "up" => "UP",
        "down" => "DOWN",
        "left" => "LEFT",
        "right" => "RIGHT",
        _ => return None,
    })
}

/// ESP32 按鍵規格（f11、ctrl+4、s1）→ 魔獸綁定字串（F11、CTRL-4、SHIFT-1）
pub fn to_wow_binding_key(spec: &str) -> Option<String> {
    if !firmware_accepts(spec) {
        return None;
    }
    let mut p: String = spec.chars().filter(|c| *c != ' ' && *c != '\t').collect::<String>().to_lowercase();
    let mut mods: HashSet<&str> = HashSet::new();
    let prefixes = [
        ("ctrl+", "CTRL"),
        ("ctl+", "CTRL"),
        ("shift+", "SHIFT"),
        ("alt+", "ALT"),
        ("c+", "CTRL"),
        ("s+", "SHIFT"),
        ("a+", "ALT"),
    ];
    while let Some((pre, m)) = prefixes.iter().find(|(pre, _)| p.starts_with(pre)) {
        mods.insert(m);
        p = p[pre.len()..].to_owned();
    }
    if mods.is_empty() && p.len() == 2 && "csa".contains(&p[..1]) && !p.starts_with('f') {
        mods.insert(match &p[..1] {
            "c" => "CTRL",
            "s" => "SHIFT",
            _ => "ALT",
        });
        p = p[1..].to_owned();
    }
    let base = if parse_fkey(&p) {
        p.to_uppercase()
    } else if let Some(n) = named_to_wow(&p) {
        n.to_owned()
    } else if p.len() == 1 && p.chars().all(|c| c.is_ascii_alphanumeric()) {
        p.to_uppercase()
    } else {
        return None;
    };
    if ["ESCAPE", "ENTER", "SPACE", "UP", "DOWN", "LEFT", "RIGHT"].contains(&base.as_str()) {
        return None;
    }
    let mut parts: Vec<String> = ["ALT", "CTRL", "SHIFT"].iter().filter(|m| mods.contains(**m)).map(|m| m.to_string()).collect();
    parts.push(base);
    Some(parts.join("-"))
}

// ------------------------------------------------------------------ 綁定

pub const SAFE_TARGET_MACRO_NAME: &str = "戰鬥換怪";
pub const SAFE_TARGET_MACRO: &str = "/targetenemy [combat,noexists][combat,dead][combat,help]";
pub const ASSIST_MACRO_NAME: &str = "補師打怪";
pub const ASSIST_MACRO: &str = "/assist [@focus,help,nodead]\n/targetenemy [combat,noharm][combat,dead]";
const PARTY_TARGET_COMMANDS: [&str; 5] =
    ["TARGETSELF", "TARGETPARTYMEMBER1", "TARGETPARTYMEMBER2", "TARGETPARTYMEMBER3", "TARGETPARTYMEMBER4"];

/// 快捷列 1~0 與第二排 Shift+1~0 已由動作條綁定，絕不覆蓋
fn skill_bar_keys() -> HashSet<String> {
    "1234567890"
        .chars()
        .flat_map(|k| [k.to_string(), format!("shift+{k}")])
        .filter_map(|s| to_wow_binding_key(&s))
        .collect()
}

/// 綁定需要的 Profile 欄位（取自目前職業專精的 aoe_mode / party_support 與全域 party_scanner）
#[derive(Debug, Clone, Default)]
pub struct BindingInputs {
    pub aoe: Value,
    pub party_enabled: bool,
    pub party_target_keys: Vec<String>,
    pub assist_key: String,
}

impl BindingInputs {
    pub fn from_profile(profile: &Value, class_id: &str, spec_id: &str) -> Self {
        let spec = &profile["classes"][class_id]["specs"][spec_id];
        let support = &spec["party_support"];
        let keys: Vec<String> = profile["global"]["party_scanner"]["target_keys"]
            .as_array()
            .map(|a| a.iter().map(crate::class_logic::py_str).collect())
            .unwrap_or_else(|| ["f1", "f2", "f3", "f4", "f5"].iter().map(|s| s.to_string()).collect());
        BindingInputs {
            aoe: spec["aoe_mode"].clone(),
            party_enabled: support["enabled"].as_bool().unwrap_or(false),
            party_target_keys: keys,
            assist_key: support["assist_key"].as_str().unwrap_or("").to_owned(),
        }
    }
}

pub fn required_bindings(inp: &BindingInputs) -> (Vec<Binding>, Vec<String>) {
    let mut bindings = Vec::new();
    let mut notes = Vec::new();
    let mut used: HashMap<String, String> = HashMap::new();
    let bar = skill_bar_keys();
    let mut add = |raw: &str, label: String, command: Option<&str>, macro_name: &str, macro_body: &str| {
        let Some(wk) = to_wow_binding_key(raw) else {
            notes.push(format!("{label}的按鍵「{raw}」無法自動綁定，請在遊戲按鍵設定手動綁定。"));
            return;
        };
        if bar.contains(&wk) {
            notes.push(format!("{label}的按鍵「{raw}」和快捷列技能鍵相同，不自動綁定，請在 Python 改成其他鍵（例如 F11、F12）。"));
            return;
        }
        if let Some(prev) = used.get(&wk) {
            notes.push(format!("{label}的按鍵「{raw}」已用於{prev}，不重複綁定。"));
            return;
        }
        used.insert(wk.clone(), label.clone());
        bindings.push(Binding {
            key: wk,
            label,
            command: command.map(str::to_owned),
            macro_name: macro_name.to_owned(),
            macro_body: macro_body.to_owned(),
        });
    };
    let aoe = &inp.aoe;
    let auto_tab = aoe.get("auto_tab").map(|v| truthy(Some(v))).unwrap_or(true);
    if truthy(aoe.get("enabled")) && auto_tab {
        let tab_key = aoe.get("tab_key").filter(|v| truthy(Some(v))).map(crate::class_logic::py_str).unwrap_or_default();
        if !tab_key.is_empty() && tab_key.to_lowercase() != "tab" {
            add(&tab_key, "AoE 戰鬥換目標".into(), None, SAFE_TARGET_MACRO_NAME, SAFE_TARGET_MACRO);
        }
    }
    if inp.party_enabled {
        let who = ["自己", "隊友 1", "隊友 2", "隊友 3", "隊友 4"];
        for ((raw, cmd), w) in inp.party_target_keys.iter().zip(PARTY_TARGET_COMMANDS).zip(who) {
            add(raw, format!("小隊補血選{w}"), Some(cmd), "", "");
        }
        if !inp.assist_key.is_empty() {
            add(&inp.assist_key.clone(), "補師協助打怪".into(), None, ASSIST_MACRO_NAME, ASSIST_MACRO);
        } else {
            notes.push("補師「補完血自動回去打怪」未設定協助目標鍵；在 AoE 與小隊補血頁填入（建議 f12）後再同步，就會自動建立巨集並綁定。".into());
        }
    }
    (bindings, notes)
}

// ------------------------------------------------------------------ /eab 色塊（自動群怪）

pub const PYTHON_AOE_BLOCK_NAME: &str = "Python 自動群怪";
const AOE_BLOCK_CANDIDATES: [&str; 6] = ["snare", "cd1", "proc2", "selfbuff", "resource", "execute"];

fn block_default_pos(key: &str) -> (i64, i64) {
    match key {
        "combat" => (24, 166),
        "mark" => (52, 166),
        "target" => (80, 166),
        "proc1" => (108, 166),
        "interrupt" => (136, 166),
        "proc2" => (164, 166),
        "boss" => (192, 166),
        "cd1" => (220, 166),
        "lowhp" => (248, 166),
        "resource" => (276, 166),
        "execute" => (304, 166),
        "selfbuff" => (332, 166),
        _ => (360, 166),
    }
}

const BLOCK_KEYS: [&str; 13] = [
    "combat", "mark", "target", "proc1", "interrupt", "proc2", "boss", "cd1", "lowhp", "resource", "execute",
    "selfbuff", "snare",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ChosenBlock {
    pub block: String,
    pub x: i64,
    pub y: i64,
    pub param: Option<i64>,
    pub configured: bool,
}

fn class_blocks(class_id: &str, sv: Option<&Path>) -> Option<BTreeMap<String, LuaValue>> {
    let path = match sv {
        Some(p) => p.to_path_buf(),
        None => eab_sync::find_saved_variables()?,
    };
    let text = std::fs::read_to_string(path).ok()?;
    let db = eab_sync::parse_saved_variables_lua(&text).ok()?;
    let wow = eab_sync::class_id_to_wow(class_id);
    db.get("classes")?.as_table()?.get(wow)?.as_table()?.get("blocks")?.as_table().cloned()
}

fn lua_num(v: Option<&LuaValue>) -> Option<f64> {
    match v {
        Some(LuaValue::Num(n)) => Some(*n),
        Some(LuaValue::Str(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn lua_s(v: Option<&LuaValue>) -> Option<&str> {
    match v {
        Some(LuaValue::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn lua_true(v: Option<&LuaValue>) -> bool {
    match v {
        Some(LuaValue::Bool(b)) => *b,
        Some(LuaValue::Nil) | None => false,
        Some(LuaValue::Num(n)) => *n != 0.0,
        Some(LuaValue::Str(s)) => !s.is_empty(),
        Some(LuaValue::Table(t)) => !t.is_empty(),
    }
}

pub fn choose_enemy_count_block_in(blocks: &BTreeMap<String, LuaValue>) -> ChosenBlock {
    // 已經設成「附近敵人數」並啟用的色塊（logic_block）
    for (key, b) in blocks {
        let Some(t) = b.as_table() else { continue };
        if !(lua_true(t.get("enabled")) && lua_s(t.get("logicKey")) == Some("enemy_count") && BLOCK_KEYS.contains(&key.as_str())) {
            continue;
        }
        let (Some(x), Some(y)) = (lua_num(t.get("x")), lua_num(t.get("y"))) else { continue };
        return ChosenBlock {
            block: key.clone(),
            x: x.round() as i64,
            y: y.round() as i64,
            param: lua_num(t.get("pct")).map(|p| p.trunc() as i64),
            configured: true,
        };
    }
    let mut chosen = AOE_BLOCK_CANDIDATES
        .iter()
        .find(|k| blocks.get(**k).and_then(|b| b.as_table()).and_then(|t| lua_s(t.get("customName"))) == Some(PYTHON_AOE_BLOCK_NAME))
        .copied();
    if chosen.is_none() {
        chosen = AOE_BLOCK_CANDIDATES
            .iter()
            .find(|k| match blocks.get(**k).and_then(|b| b.as_table()) {
                None => true,
                Some(t) => {
                    let lk = lua_s(t.get("logicKey"));
                    !lua_true(t.get("enabled"))
                        && (lk.is_none() || lk == Some("") || lk == Some(**k))
                        && !lua_true(t.get("customName"))
                }
            })
            .copied();
    }
    let key = chosen.unwrap_or(AOE_BLOCK_CANDIDATES[0]);
    let (x, y) = blocks
        .get(key)
        .and_then(|b| b.as_table())
        .and_then(|t| Some((lua_num(t.get("x"))?.round() as i64, lua_num(t.get("y"))?.round() as i64)))
        .unwrap_or_else(|| block_default_pos(key));
    ChosenBlock { block: key.into(), x, y, param: None, configured: false }
}

fn python_aoe_block_in(blocks: &BTreeMap<String, LuaValue>) -> Option<String> {
    AOE_BLOCK_CANDIDATES
        .iter()
        .find(|k| {
            blocks.get(**k).and_then(|b| b.as_table()).is_some_and(|t| {
                lua_s(t.get("customName")) == Some(PYTHON_AOE_BLOCK_NAME) && lua_true(t.get("enabled"))
            })
        })
        .map(|k| k.to_string())
}

/// Python 要插件幫忙設定的 /eab 色塊（目前只有自動群怪的「附近敵人數」）
pub fn required_blocks(aoe: &Value, class_id: &str, sv: Option<&Path>) -> (Vec<EabBlock>, Vec<String>) {
    let blocks = class_blocks(class_id, sv).unwrap_or_default();
    let mut out = Vec::new();
    let mut notes = Vec::new();
    if truthy(aoe.get("enabled")) && truthy(aoe.get("auto_detect")) {
        let blk = choose_enemy_count_block_in(&blocks);
        let n = aoe
            .get("auto_min_enemies")
            .filter(|v| truthy(Some(v)))
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.trunc() as i64)))
            .unwrap_or(3);
        let custom = (!blk.configured || blk.param != Some(n)).then(|| PYTHON_AOE_BLOCK_NAME.to_owned());
        out.push(EabBlock { key: blk.block.clone(), logic_key: "enemy_count".into(), enabled: true, pct: Some(n), custom_name: custom });
        notes.push(format!(
            "自動群怪：/eab 色塊「{}」({}, {}) 設為附近交戰敵人 ≥{n} 隻（需開啟敵方名條）",
            blk.block, blk.x, blk.y
        ));
    } else if let Some(old) = python_aoe_block_in(&blocks) {
        out.push(EabBlock { key: old, logic_key: "enemy_count".into(), enabled: false, pct: None, custom_name: None });
    }
    (out, notes)
}

/// 同步結果整理成一行（插件自動更新、色塊說明、遊戲按鍵綁定與提醒）
pub fn describe(
    sync: Option<&crate::addon_sync::AddonSyncResult>,
    sync_err: Option<&str>,
    block_notes: &[String],
    bindings: &[Binding],
    binding_notes: &[String],
) -> String {
    let mut text = String::new();
    if let Some(e) = sync_err {
        text = e.to_owned();
    } else if let Some(s) = sync.filter(|s| !s.updated_files.is_empty()) {
        text = format!("已自動更新遊戲插件 {} 個檔案（{}）", s.updated_files.len(), s.updated_files.join("、"));
        if s.needs_game_restart {
            text += "；有新檔案或 .toc 變更，請完全關閉魔獸再開一次（/reload 不會載入）";
        }
        text += "。";
    }
    let mut push = |t: &str| {
        if !text.is_empty() {
            text.push('；');
        }
        text.push_str(t);
    };
    for n in block_notes {
        push(n);
    }
    if !bindings.is_empty() {
        let parts: Vec<String> = bindings.iter().map(|b| format!("{}＝{}", b.key, b.label)).collect();
        push(&format!("遊戲自動綁定：{}。", parts.join("、")));
    }
    if !binding_notes.is_empty() {
        push(&binding_notes.join("；"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wow_binding_keys_follow_python_rules() {
        assert_eq!(to_wow_binding_key("f11").as_deref(), Some("F11"));
        assert_eq!(to_wow_binding_key("ctrl+4").as_deref(), Some("CTRL-4"));
        assert_eq!(to_wow_binding_key("s1").as_deref(), Some("SHIFT-1"));
        assert_eq!(to_wow_binding_key("shift+alt+q").as_deref(), Some("ALT-SHIFT-Q"));
        assert_eq!(to_wow_binding_key("space"), None);
        assert_eq!(to_wow_binding_key("f25"), None);
        assert_eq!(to_wow_binding_key("["), None);
        assert!(firmware_accepts("pgdn") && !firmware_accepts("中"));
    }

    #[test]
    fn bindings_skip_bar_keys_and_duplicates() {
        let inp = BindingInputs {
            aoe: json!({"enabled": true, "tab_key": "f11"}),
            party_enabled: true,
            party_target_keys: vec!["f1".into(), "f2".into(), "3".into(), "f2".into(), "f5".into()],
            assist_key: String::new(),
        };
        let (b, notes) = required_bindings(&inp);
        let keys: Vec<&str> = b.iter().map(|x| x.key.as_str()).collect();
        assert_eq!(keys, ["F11", "F1", "F2", "F5"]);
        assert_eq!(b[0].macro_name, SAFE_TARGET_MACRO_NAME);
        assert_eq!(b[1].command.as_deref(), Some("TARGETSELF"));
        assert_eq!(notes.len(), 3, "{notes:?}");
    }

    #[test]
    fn enemy_count_block_prefers_configured_then_free_candidate() {
        let mut blocks = BTreeMap::new();
        let mut snare = BTreeMap::new();
        snare.insert("enabled".into(), LuaValue::Bool(true));
        snare.insert("logicKey".into(), LuaValue::Str("snare".into()));
        blocks.insert("snare".to_owned(), LuaValue::Table(snare));
        let c = choose_enemy_count_block_in(&blocks);
        assert_eq!((c.block.as_str(), c.x, c.configured), ("cd1", 220, false));
        let mut cd1 = BTreeMap::new();
        cd1.insert("enabled".into(), LuaValue::Bool(true));
        cd1.insert("logicKey".into(), LuaValue::Str("enemy_count".into()));
        cd1.insert("x".into(), LuaValue::Num(10.4));
        cd1.insert("y".into(), LuaValue::Num(20.0));
        cd1.insert("pct".into(), LuaValue::Num(4.0));
        blocks.insert("cd1".to_owned(), LuaValue::Table(cd1));
        let c = choose_enemy_count_block_in(&blocks);
        assert_eq!(c, ChosenBlock { block: "cd1".into(), x: 10, y: 20, param: Some(4), configured: true });
    }
}
