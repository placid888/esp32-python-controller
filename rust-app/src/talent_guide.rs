//! 職業天賦頁（1:1 移植 Python `rogue_talent_guide.py` 的邏輯）：三區天賦樹點數模擬、10~90 級流派引導、
//! 1~0 配鍵建議、/eab 連動檢查、套用流派配鍵（寫回 config.json＋遊戲快捷列 Pending.lua）。
//!
//! 資料檔 `python/data/<職業>_talents.json`（13 個職業，約 2.6 MB）執行時直接讀取，不內嵌。

use crate::class_logic::{base_name, py_str, truthy};
use crate::eab_sync::{self, LuaValue};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const SKILL_PRIORITY: [&str; 10] =
    ["Skill_1", "Skill_2", "Skill_3", "Skill_4", "Skill_5", "Skill_6", "Skill_7", "Skill_8", "Skill_9", "Skill_0"];

pub const NODE_TYPE_LABELS: [(&str, &str); 3] =
    [("active", "主動技能（方框）"), ("passive", "被動強化（圓角）"), ("choice", "選擇節點（雙框）")];

const BLOCK_FRIENDLY_NAMES: [(&str, &str); 4] = [
    ("interrupt", "自動斷法 (#5橘)"),
    ("lowhp", "自身低血量 (#9粉)"),
    ("proc1", "核心觸發 1 (#4黃)"),
    ("target_enrage", "目標激怒狀態（可在 /eab 任一格設為「目標激怒狀態」）"),
];

pub fn node_type_label(t: &str) -> &'static str {
    NODE_TYPE_LABELS.iter().find(|x| x.0 == t).map(|x| x.1).unwrap_or("天賦")
}

// ------------------------------------------------------------------ 資料檔

pub fn data_dir(python_dir: &Path) -> PathBuf {
    python_dir.join("data")
}

pub fn class_data_path(python_dir: &Path, class_id: &str) -> PathBuf {
    data_dir(python_dir).join(format!("{class_id}_talents.json"))
}

/// 讀取職業天賦資料；沒有這個職業的資料時退回盜賊示範資料（與 Python 相同）
pub fn load_class_data(python_dir: &Path, class_id: &str) -> Result<(String, Value), String> {
    let mut cid = class_id.to_owned();
    let mut path = class_data_path(python_dir, class_id);
    if !path.is_file() {
        cid = "rogue".into();
        path = class_data_path(python_dir, "rogue");
    }
    let text = std::fs::read_to_string(&path).map_err(|_| format!("找不到天賦資料檔：{}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("天賦資料檔格式錯誤：{e}"))?;
    Ok((cid, v))
}

fn as_i64(v: Option<&Value>, default: i64) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        Some(Value::Bool(b)) => i64::from(*b),
        _ => default,
    }
}

pub fn spec_ids_of(data: &Value) -> HashMap<String, i64> {
    match data.get("spec_ids").and_then(Value::as_object).filter(|m| !m.is_empty()) {
        Some(m) => m.iter().map(|(k, v)| (k.clone(), as_i64(Some(v), 0))).collect(),
        None => [("assassination", 259), ("outlaw", 260), ("subtlety", 261)].iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
    }
}

pub fn starter_ids_of(data: &Value) -> HashSet<i64> {
    match data.get("starter_spec_ids").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        Some(a) => a.iter().map(|v| as_i64(Some(v), 0)).collect(),
        None => [1453].into_iter().collect(),
    }
}

pub fn class_name_of(data: &Value) -> String {
    data.get("class_name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("盜賊").to_owned()
}

pub fn hero_unlock_level(data: &Value) -> i64 {
    as_i64(data.get("hero_unlock_level"), 71)
}

pub fn max_level(data: &Value) -> i64 {
    as_i64(data.get("max_level"), 90)
}

pub fn specs(data: &Value) -> Vec<(String, &Value)> {
    data["specs"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v)).collect()).unwrap_or_default()
}

pub fn builds(spec: &Value) -> Vec<(String, &Value)> {
    spec["builds"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v)).collect()).unwrap_or_default()
}

pub fn hero_tree<'a>(data: &'a Value, build: &Value) -> Option<&'a Value> {
    let id = build.get("hero_tree").and_then(Value::as_str)?;
    data.get("hero_trees").and_then(|h| h.get(id))
}

// ------------------------------------------------------------------ 文字處理

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FFFF | 0x2600..=0x2604 | 0x2607..=0x26FF | 0x2B00..=0x2BFF | 0xFE0F | 0x200D)
}

/// 移除 emoji（保留 ✔ ★ 等一般符號）
pub fn strip_emoji(text: &str) -> String {
    text.chars().filter(|c| !is_emoji(*c)).collect::<String>().trim().to_owned()
}

/// 「暴徒專精樹（Outlaw Spec Tree）」→「暴徒專精樹」
pub fn short_title(text: &str) -> String {
    let clean = strip_emoji(text);
    let s = clean.split('（').next().unwrap_or("").split('(').next().unwrap_or("").trim().to_owned();
    if s.is_empty() {
        clean
    } else {
        s
    }
}

fn chunks(chars: &[char], per: usize) -> Vec<String> {
    chars.chunks(per).map(|c| c.iter().collect()).collect()
}

/// 天賦名稱切成最多 `max_lines` 行（中文逐字斷行）
pub fn wrap_node_name(name: &str, chars_per_line: usize, max_lines: usize) -> String {
    let b = name.split('（').next().unwrap_or("").split('(').next().unwrap_or("").trim();
    let base: Vec<char> = if b.is_empty() { name.chars().collect() } else { b.chars().collect() };
    let per = chars_per_line.max(2);
    if let Some(pos) = base.iter().position(|c| *c == '：') {
        if base.len() > per * max_lines {
            let tail = &base[pos + 1..];
            let room = (per * max_lines) as i64 - tail.len() as i64 - 1;
            if room >= 1 {
                let mut short: Vec<char> = base[..pos].iter().take(room as usize).copied().collect();
                short.push('：');
                short.extend_from_slice(tail);
                return chunks(&short, per).join("\n");
            }
        }
    }
    let mut lines = chunks(&base, per);
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let mut cs: Vec<char> = last.chars().collect();
            cs.pop();
            *last = cs.into_iter().collect::<String>() + "…";
        }
    }
    lines.join("\n")
}

// ------------------------------------------------------------------ 點數與快捷鍵

pub type Points = Vec<(String, i64)>;

fn collect_points(list: Option<&Value>, lv: i64, default_at: i64) -> Points {
    let mut out: Points = Vec::new();
    for p in list.and_then(Value::as_array).into_iter().flatten() {
        if as_i64(p.get("at_level"), default_at) > lv {
            continue;
        }
        let id = py_str(&p["id"]);
        let rank = as_i64(p.get("rank"), 1);
        match out.iter_mut().find(|(k, _)| *k == id) {
            Some(e) => e.1 = rank,
            None => out.push((id, rank)),
        }
    }
    out
}

/// 依等級算通用樹、英雄樹（解鎖後）與專精樹各自建議點的節點與點數
pub fn resolve_build_points(build: &Value, level: i64, hero_unlock: i64) -> (Points, Points, Points) {
    let cls = collect_points(build.get("class_points"), level, 10);
    let hero = if level >= hero_unlock { collect_points(build.get("hero_points"), level, hero_unlock) } else { Vec::new() };
    let spec = collect_points(build.get("spec_points"), level, 10);
    (cls, hero, spec)
}

pub fn points_get(p: &Points, id: &str) -> i64 {
    p.iter().find(|(k, _)| k == id).map(|e| e.1).unwrap_or(0)
}

fn points_has(p: &Points, id: &str) -> bool {
    p.iter().any(|(k, _)| k == id)
}

/// 合併專精預設 1~0 快捷鍵與流派微調（hotkey_overrides）
pub fn resolve_build_hotkeys(spec: &Value, build: &Value) -> Vec<Map<String, Value>> {
    let ov = build.get("hotkey_overrides").and_then(Value::as_object);
    spec["hotkeys"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .map(|hk| {
            let mut item = hk.clone();
            let key = py_str(&item["key"]);
            if let Some(o) = ov.and_then(|o| o.get(&key)).and_then(Value::as_object) {
                for (k, v) in o {
                    item.insert(k.clone(), v.clone());
                }
            }
            item
        })
        .collect()
}

fn hk_str(hk: &Map<String, Value>, k: &str) -> String {
    hk.get(k).map(py_str).unwrap_or_default()
}

fn slot_of(key: &str) -> i64 {
    if key == "0" {
        10
    } else {
        key.parse().unwrap_or(0)
    }
}

// ------------------------------------------------------------------ /eab 狀態

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub level: i64,
    pub spec_id: i64,
    pub spec_name: String,
    pub known_spells: HashMap<i64, String>,
    pub known_passives: HashMap<i64, String>,
}

impl Snapshot {
    fn knows_name(&self, name: &str) -> bool {
        self.known_spells.values().any(|v| v == name) || self.known_passives.values().any(|v| v == name)
    }
}

#[derive(Debug, Clone, Default)]
pub struct EabState {
    pub action_bar_enabled: bool,
    pub slot_rules: BTreeMap<i64, Map<String, Value>>,
    pub blocks: Map<String, Value>,
    pub snapshot: Option<Snapshot>,
}

fn id_map(v: Option<&Value>) -> HashMap<i64, String> {
    v.and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.trim().parse::<i64>().ok()?, py_str(v)))).collect())
        .unwrap_or_default()
}

impl EabState {
    /// 測試資料（Python 對照答案）的 JSON 形式
    #[cfg(test)]
    pub fn from_golden(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let snapshot = o.get("player_snapshot").filter(|s| s.is_object()).map(|s| Snapshot {
            level: as_i64(s.get("level"), 0),
            spec_id: as_i64(s.get("spec_id"), 0),
            spec_name: s.get("spec_name").map(py_str).unwrap_or_default(),
            known_spells: id_map(s.get("known_spells")),
            known_passives: id_map(s.get("known_passives")),
        });
        Some(Self {
            action_bar_enabled: o.get("action_bar").and_then(|a| a.get("enabled")).map(|e| truthy(Some(e))).unwrap_or(true),
            slot_rules: o
                .get("slot_rules")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.parse::<i64>().ok()?, v.as_object()?.clone())))
                        .collect()
                })
                .unwrap_or_default(),
            blocks: o.get("blocks").and_then(Value::as_object).cloned().unwrap_or_default(),
            snapshot,
        })
    }
}

/// Lua 值轉 JSON（整數保持整數）
pub fn lua_to_json(v: &LuaValue) -> Value {
    match v {
        LuaValue::Table(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), lua_to_json(v))).collect()),
        LuaValue::Str(s) => json!(s),
        LuaValue::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => json!(*n as i64),
        LuaValue::Num(n) => json!(n),
        LuaValue::Bool(b) => json!(b),
        LuaValue::Nil => Value::Null,
    }
}

/// 讀取 /eab 存檔（對齊 Python `eab_sync.load_eab_sync` 中天賦頁用到的欄位）
pub fn load_eab_state(class_id: &str, saved_vars: Option<&Path>) -> Result<EabState, String> {
    let path = match saved_vars {
        Some(p) => p.to_path_buf(),
        None => eab_sync::find_saved_variables().ok_or("找不到魔獸 /eab 設定檔，請先在遊戲內輸入 /reload 存檔一次。")?,
    };
    let text = String::from_utf8_lossy(&std::fs::read(&path).map_err(|e| format!("讀取 /eab 設定檔失敗：{e}"))?).into_owned();
    let db = Value::Object(eab_sync::parse_saved_variables_lua(&text)?.iter().map(|(k, v)| (k.clone(), lua_to_json(v))).collect());
    let wow = eab_sync::class_id_to_wow(class_id);
    let blocks = db["classes"][wow]["blocks"].as_object().cloned().unwrap_or_default();
    let ab = db["actionBar"].as_object().cloned().unwrap_or_default();
    let snapshot = db["playerSnapshot"][wow].as_object().map(|s| Snapshot {
        level: Some(as_i64(s.get("level"), 1)).filter(|v| *v != 0).unwrap_or(1),
        spec_id: as_i64(s.get("specID"), 0),
        spec_name: s.get("specName").map(py_str).unwrap_or_default(),
        known_spells: id_map(s.get("knownSpells")),
        known_passives: id_map(s.get("knownPassives")),
    });
    let spec_id = snapshot.as_ref().map(|s| s.spec_id).unwrap_or(0);
    let by_spec = ab.get("specRules").and_then(|r| r.get(spec_id.to_string()));
    let legacy = ab.get("slotRules");
    let mut slot_rules = BTreeMap::new();
    for slot in 1..=20i64 {
        let k = slot.to_string();
        let mut rule = by_spec.filter(|b| b.is_object()).and_then(|b| b.get(&k));
        if rule == Some(&Value::Bool(false)) {
            continue;
        }
        if !rule.is_some_and(Value::is_object) {
            rule = legacy.and_then(|l| l.get(&k));
        }
        if let Some(r) = rule.and_then(Value::as_object) {
            slot_rules.insert(slot, r.clone());
        }
    }
    Ok(EabState {
        action_bar_enabled: ab.get("enabled").map(|e| truthy(Some(e))).unwrap_or(true),
        slot_rules,
        blocks,
        snapshot,
    })
}

pub fn is_node_learned(node: &Value, snap: Option<&Snapshot>) -> bool {
    let Some(s) = snap else { return false };
    for sid in node["spell_ids"].as_array().into_iter().flatten() {
        if let Some(id) = sid.as_i64() {
            if s.known_spells.contains_key(&id) || s.known_passives.contains_key(&id) {
                return true;
            }
        }
    }
    let name = node.get("name").map(py_str).unwrap_or_default();
    !name.is_empty() && s.knows_name(&name)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotInfo {
    pub usable: bool,
    pub label: String,
    pub warning: Option<String>,
}

/// 判斷 /eab 快照能不能拿來標示「已點／待點」（專精不同或還是初始專精時不能）
pub fn describe_snapshot(snap: Option<&Snapshot>, spec_id: &str, data: &Value) -> SnapshotInfo {
    let Some(s) = snap else {
        return SnapshotInfo { usable: false, label: "遊戲快照：未讀取".into(), warning: None };
    };
    let lv_txt = if s.level != 0 { format!("Lv.{}", s.level) } else { "Lv.?".into() };
    let spec = &data["specs"][spec_id];
    let viewing = spec
        .get("short_name")
        .filter(|v| truthy(Some(v)))
        .or_else(|| spec.get("name"))
        .map(py_str)
        .unwrap_or_else(|| spec_id.to_owned());
    let name = s.spec_name.trim();
    if starter_ids_of(data).contains(&s.spec_id) {
        return SnapshotInfo {
            usable: false,
            label: format!("遊戲快照：{lv_txt}・初始專精"),
            warning: Some(format!("遊戲角色目前 {lv_txt}，還沒選專精（10 級前的初始專精），所以天賦格先不顯示「已點／待點」。選好專精後 /reload 再重新讀取。")),
        };
    }
    let want = spec_ids_of(data).get(spec_id).copied().unwrap_or(0);
    if want != 0 && s.spec_id != 0 && s.spec_id != want {
        let shown = if name.is_empty() { format!("專精 ID {}", s.spec_id) } else { name.to_owned() };
        return SnapshotInfo {
            usable: false,
            label: format!("遊戲快照：{lv_txt}・{shown}"),
            warning: Some(format!("遊戲角色目前是「{shown}」，和正在查看的「{viewing}」不同，天賦格先不顯示「已點／待點」。在遊戲切換專精後 /reload 再重新讀取。")),
        };
    }
    let shown = if name.is_empty() { viewing } else { name.to_owned() };
    SnapshotInfo { usable: true, label: format!("遊戲快照：{lv_txt}・{shown}"), warning: None }
}

fn node_index<'a>(data: &'a Value, spec: &'a Value, build: &Value) -> HashMap<String, &'a Value> {
    let mut all: HashMap<String, &Value> = HashMap::new();
    let mut add = |list: &'a Value| {
        for n in list.as_array().into_iter().flatten() {
            all.insert(py_str(&n["id"]), n);
        }
    };
    add(&data["class_tree"]["nodes"]);
    add(&spec["nodes"]);
    if let Some(h) = hero_tree(data, build) {
        add(&h["nodes"]);
    }
    all
}

/// /eab 連動白話檢查清單：(嚴重度 ok/info/warn/error, 訊息)
pub fn evaluate_eab_checks(data: &Value, spec_id: &str, build_id: &str, level: i64, eab: Option<&EabState>) -> Vec<(String, String)> {
    let mut checks: Vec<(String, String)> = Vec::new();
    let spec = &data["specs"][spec_id];
    let build = &spec["builds"][build_id];
    let hero_unlock = hero_unlock_level(data);
    let (cls_pts, hero_pts, spec_pts) = resolve_build_points(build, level, hero_unlock);
    let recommended: HashSet<&str> = cls_pts.iter().chain(&hero_pts).chain(&spec_pts).map(|(k, _)| k.as_str()).collect();
    let all_nodes = node_index(data, spec, build);
    let Some(eab) = eab else {
        checks.push(("warn".into(), format!("尚未讀取到{}的 /eab 存檔（SavedVariables/ESP32AssistBlocks.lua）。請在遊戲內輸入 /reload 後按「重新讀取 /eab 狀態」。", class_name_of(data))));
        return checks;
    };
    let info = describe_snapshot(eab.snapshot.as_ref(), spec_id, data);
    let snap = if info.usable { eab.snapshot.as_ref() } else { None };
    if let Some(w) = info.warning {
        checks.push(("warn".into(), w));
    }
    if !eab.action_bar_enabled {
        checks.push(("error".into(), "目前 /eab 第三頁「啟用快捷欄 1~0 綠燈條」為關閉狀態，請先開啟並 /reload。".into()));
    }
    let mut checked: HashSet<String> = HashSet::new();
    for hk in resolve_build_hotkeys(spec, build) {
        let key = hk_str(&hk, "key");
        let skill = hk_str(&hk, "skill");
        let unlock = as_i64(hk.get("unlock_level"), 1);
        let req_tid = hk.get("required_talent").filter(|v| truthy(Some(v))).map(py_str);
        let slot = slot_of(&key);
        if level < unlock {
            checks.push(("info".into(), format!("[未解鎖] 鍵 {key}「{skill}」要到 Lv.{unlock} 才解鎖，目前 Lv.{level} 建議先保持停用。")));
            continue;
        }
        if let Some(t) = &req_tid {
            if !recommended.contains(t.as_str()) {
                let tname = all_nodes.get(t).and_then(|n| n.get("name")).map(py_str).unwrap_or_else(|| t.clone());
                checks.push(("info".into(), format!("[前置天賦] 鍵 {key}「{skill}」需要的天賦「{tname}」在 Lv.{level} 的流派中還沒點出，請先停用此鍵或升級後再啟用。")));
                continue;
            }
            if snap.is_some() {
                if let Some(node) = all_nodes.get(t) {
                    if !is_node_learned(node, snap) {
                        checks.push(("warn".into(), format!("[天賦前置] 建議使用鍵 {key}「{skill}」，但遊戲快照還沒偵測到天賦「{}」，請在遊戲中補點後 /reload，或先停用鍵 {key}。", py_str(&node["name"]))));
                    }
                }
            }
        }
        let rule = eab.slot_rules.get(&slot);
        if rule.is_some_and(|r| r.get("enabled") == Some(&Value::Bool(false))) {
            checks.push(("error".into(), format!("[快捷欄] 建議將「{skill}」放在遊戲快捷鍵 {key}，但 /eab 第三頁第 {slot} 格目前停用，請開啟後 /reload。")));
        }
        if let Some(want_dot) = hk.get("dot_lock_sec").filter(|v| truthy(Some(v))) {
            let cur = rule.map(|r| r.get("dotLockSec").cloned().unwrap_or(json!(-1))).unwrap_or(json!(-1));
            let ok = match &cur {
                Value::Number(n) => n.as_f64().unwrap_or(0.0) > 0.0,
                Value::Bool(b) => *b,
                _ => false,
            };
            if !ok {
                checks.push(("warn".into(), format!("[防連發] 鍵 {key}「{skill}」屬維持型／DoT 技能，建議在 /eab 第三頁點【鍵 {key}】把防連發鎖定設為 {} 秒，避免連打浪費能量。", py_str(want_dot))));
            }
        }
        if truthy(hk.get("proc_highlight")) {
            checks.push(("info".into(), format!("[觸發搶按] 鍵 {key}「{skill}」只在觸發／暗舞高亮時搶按，請確認 /eab 對應的高亮觸發條件會正常亮燈。")));
        }
        if let Some(req) = hk.get("required_block").filter(|v| truthy(Some(v))).map(py_str) {
            if checked.insert(req.clone()) {
                if req == "target_enrage" {
                    let has = eab.blocks.values().any(|b| {
                        b.is_object() && truthy(b.get("enabled")) && b.get("logicKey").and_then(Value::as_str) == Some("target_enrage")
                    });
                    if !has {
                        checks.push(("warn".into(), format!("[狀態燈] 鍵 {key}「{skill}」用來驅散激怒，但 /eab 第一頁還沒有任何色塊設為「目標激怒狀態」，請點任一格（如 #13）設定並啟用。")));
                    }
                } else {
                    let on = eab.blocks.get(&req).is_some_and(|b| b.is_object() && truthy(b.get("enabled")));
                    if !on {
                        let bname = BLOCK_FRIENDLY_NAMES.iter().find(|x| x.0 == req).map(|x| x.1.to_owned()).unwrap_or(req.clone());
                        checks.push(("warn".into(), format!("[狀態燈] 鍵 {key}「{skill}」建議搭配 /eab 第一頁的「{bname}」，目前該色塊未啟用。")));
                    }
                }
            }
        }
    }
    if level >= hero_unlock && snap.is_some() {
        if let Some(h) = hero_tree(data, build) {
            if let Some(ks) = h["nodes"].as_array().and_then(|a| a.first()) {
                if points_has(&hero_pts, &py_str(&ks["id"])) && !is_node_learned(ks, snap) {
                    checks.push(("warn".into(), format!("[英雄天賦] Lv.{level} 已解鎖【{}】，但遊戲快照還沒偵測到起點天賦「{}」，請在遊戲中的英雄天賦欄選取並點出後 /reload。", py_str(&h["name"]), py_str(&ks["name"]))));
                }
            }
        }
    }
    if !checks.iter().any(|(s, _)| s == "error" || s == "warn") {
        checks.insert(0, ("ok".into(), "✔ 目前 /eab 快捷欄綠燈與第一頁狀態燈設定都和本流派建議一致。".into()));
    }
    checks
}

// ------------------------------------------------------------------ 套用

pub fn is_utility_hotkey(hk: &Map<String, Value>) -> bool {
    let req = hk.get("required_block").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default();
    if ["interrupt", "lowhp", "target_enrage"].contains(&req.as_str()) {
        return true;
    }
    let cat = hk.get("category").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default();
    ["斷法", "打斷", "保命", "自補", "減傷", "驅散"].iter().any(|t| cat.contains(t))
}

/// 從單一鍵位描述推導 /eab specRules 色塊規則（欄位依名稱排序）
pub fn derive_hotkey_rule(hk: &Map<String, Value>, class_id: &str) -> Option<BTreeMap<String, Value>> {
    let mut rule = BTreeMap::new();
    if is_utility_hotkey(hk) {
        rule.insert("enabled".to_owned(), json!(false));
        return Some(rule);
    }
    if let Some(n) = hk.get("dot_lock_sec").and_then(Value::as_f64).filter(|v| *v > 0.0) {
        rule.insert("dotLockSec".into(), json!(n as i64));
    }
    if truthy(hk.get("proc_highlight")) {
        rule.insert("requireGlow".into(), json!(true));
    }
    let cat = hk.get("category").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default();
    let skill = hk.get("skill").filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default();
    match class_id {
        "rogue" => {
            if cat.contains("終結")
                || ["抹殺", "正中眉心", "剔骨", "刺骨", "毒化", "毒傷", "割裂", "黑火藥", "幻影秘技"].iter().any(|n| skill.contains(n))
            {
                rule.insert("secMin".into(), json!(4));
            }
            if ["暗影打擊", "伏擊"].iter().any(|n| skill.contains(n)) {
                rule.insert("stealthOnly".into(), json!(true));
            }
        }
        "priest" if skill.contains("噬靈瘟疫") || skill.contains("暗言術：瘋") => {
            rule.insert("pwrMin".into(), json!(50));
        }
        _ => {}
    }
    if rule.is_empty() {
        None
    } else {
        Some(rule)
    }
}

fn lua_str(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))
}

fn lua_rule_table(rule: &BTreeMap<String, Value>) -> String {
    let parts: Vec<String> = rule
        .iter()
        .map(|(k, v)| match v {
            Value::Bool(b) => format!("{k} = {b}"),
            Value::Number(n) => format!("{k} = {}", n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64)),
            other => format!("{k} = {}", lua_str(&py_str(other))),
        })
        .collect();
    format!("{{ {} }}", parts.join(", "))
}

/// 產生 ESP32AssistBlocks_Pending.lua（主快捷列 1~0 技能＋/eab specRules 色塊規則）
pub fn pending_bar_lua(data: &Value, spec_id: &str, build_id: &str, level: i64, token: &str) -> String {
    let spec = &data["specs"][spec_id];
    let build = &spec["builds"][build_id];
    let class_id = data.get("class_id").map(py_str).unwrap_or_else(|| "rogue".into());
    let wow = eab_sync::class_id_to_wow(&class_id);
    let short = spec.get("short_name").map(py_str).unwrap_or_else(|| spec_id.to_owned());
    let title = format!("{}・{short}・{}（Lv.{level}）", class_name_of(data), py_str(&build["name"]));
    let mut lines = vec![
        "-- 由 Python 天賦頁「套用此流派配鍵」自動產生，請勿手動修改。".to_owned(),
        "local _, NS = ...".into(),
        "NS.PendingBarLayout = {".into(),
        format!("    token = {},", lua_str(token)),
        format!("    class = {},", lua_str(wow)),
        format!("    specID = {},", spec_ids_of(data).get(spec_id).copied().unwrap_or(0)),
        format!("    title = {},", lua_str(&title)),
        "    slots = {".into(),
    ];
    let mut rules: BTreeMap<i64, BTreeMap<String, Value>> = BTreeMap::new();
    for hk in resolve_build_hotkeys(spec, build) {
        let slot = slot_of(&hk_str(&hk, "key"));
        let name = base_name(&hk_str(&hk, "skill"));
        let id_part = hk
            .get("spell_id")
            .filter(|v| truthy(Some(v)))
            .map(|v| format!("id = {}, ", as_i64(Some(v), 0)))
            .unwrap_or_default();
        lines.push(format!("        [{slot}] = {{ {id_part}name = {} }},", lua_str(&name)));
        if let Some(r) = derive_hotkey_rule(&hk, &class_id) {
            rules.insert(slot, r);
        }
    }
    lines.push("    },".into());
    if !rules.is_empty() {
        lines.push("    rules = {".into());
        for (slot, r) in &rules {
            lines.push(format!("        [{slot}] = {},", lua_rule_table(r)));
        }
        lines.push("    },".into());
    }
    lines.push("}".into());
    lines.push(String::new());
    lines.join("\n")
}

/// 把流派 1~0 配鍵寫進目前 Profile 選取的職業專精（對齊 Python `apply_rogue_draft_to_profile` 經 `spec_data.apply_changes` 寫回樹狀設定）
pub fn apply_draft(root: &mut Map<String, Value>, profile: &str, data: &Value, spec_id: &str, build_id: &str, level: i64) -> Result<String, String> {
    let spec = &data["specs"][spec_id];
    let build = &spec["builds"][build_id];
    let prof = root
        .get_mut("profiles")
        .and_then(Value::as_object_mut)
        .and_then(|p| p.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("找不到 Profile「{profile}」"))?;
    let cls_id = prof.get("selected_class").map(py_str).unwrap_or_default();
    let sp_id = prof.get("selected_spec").map(py_str).unwrap_or_default();
    let mut draft: Map<String, Value> = json!({"combat_mode": "manual_first_hit", "lowhp_key": "9", "interrupt_key": "7"})
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(d) = data["draft"][spec_id].as_object() {
        for (k, v) in d {
            draft.insert(k.clone(), v.clone());
        }
    }
    let aoe_default: [(&str, [&str; 10]); 3] = [
        ("outlaw", ["Skill_4", "Skill_1", "Skill_2", "Skill_3", "Skill_5", "Skill_6", "Skill_7", "Skill_8", "Skill_9", "Skill_0"]),
        ("assassination", ["Skill_1", "Skill_3", "Skill_2", "Skill_4", "Skill_5", "Skill_6", "Skill_7", "Skill_8", "Skill_9", "Skill_0"]),
        ("subtlety", ["Skill_5", "Skill_3", "Skill_4", "Skill_1", "Skill_2", "Skill_6", "Skill_7", "Skill_8", "Skill_9", "Skill_0"]),
    ];
    let aoe_order: Value = match data.get("aoe_priorities").and_then(Value::as_object).filter(|m| !m.is_empty()) {
        Some(m) => m.get(spec_id).cloned().unwrap_or_else(|| json!(SKILL_PRIORITY)),
        None => aoe_default.iter().find(|x| x.0 == spec_id).map(|x| json!(x.1)).unwrap_or_else(|| json!(SKILL_PRIORITY)),
    };
    let build_label = format!("{} / {} (Lv.{level})", py_str(&spec["name"]), py_str(&build["name"]));
    {
        let cls = prof
            .get_mut("classes")
            .and_then(|c| c.get_mut(&cls_id))
            .and_then(Value::as_object_mut)
            .ok_or("找不到目前職業設定")?;
        if !cls.get("shared").is_some_and(Value::is_object) {
            cls.insert("shared".into(), json!({}));
        }
        let mode = draft.get("combat_mode").filter(|v| truthy(Some(v))).cloned().unwrap_or(json!("manual_first_hit"));
        // 使用者選過的開戰模式不覆蓋，只在還沒設定時寫入流派預設
        let shared = cls["shared"].as_object_mut().ok_or("shared 格式錯誤")?;
        if !shared.get("combat_mode").and_then(Value::as_str).is_some_and(|m| !m.is_empty()) {
            shared.insert("combat_mode".into(), mode);
        }
        let sp = cls
            .get_mut("specs")
            .and_then(|s| s.get_mut(&sp_id))
            .and_then(Value::as_object_mut)
            .ok_or("找不到目前專精設定")?;
        if let Some(nodes) = sp.get_mut("nodes").and_then(Value::as_object_mut) {
            for hk in resolve_build_hotkeys(spec, build) {
                let key = hk_str(&hk, "key");
                let Some(node) = nodes.get_mut(&format!("Skill_{key}")).and_then(Value::as_object_mut) else { continue };
                let unlocked = level >= as_i64(hk.get("unlock_level"), 1);
                let util = is_utility_hotkey(&hk);
                node.insert("enabled".into(), json!(unlocked && !util));
                node.insert("post_dispatch_cooldown_ms".into(), json!(if truthy(hk.get("dot_lock_sec")) { 1200 } else { 220 }));
                node.insert("draft_skill_name".into(), hk.get("skill").cloned().unwrap_or(Value::Null));
                node.insert("draft_category".into(), hk.get("category").cloned().unwrap_or(Value::Null));
                node.insert("draft_resource_hint".into(), hk.get("resource_hint").cloned().unwrap_or(Value::Null));
                node.insert("draft_unlocked".into(), json!(unlocked));
                node.insert("draft_build".into(), json!(build_label));
                node.insert("command".into(), crate::class_logic::skill_command(&key));
            }
        }
        sp.insert("skill_priority".into(), json!(SKILL_PRIORITY));
        if !sp.get("aoe_mode").is_some_and(Value::is_object) {
            sp.insert("aoe_mode".into(), json!({}));
        }
        sp["aoe_mode"].as_object_mut().ok_or("aoe_mode 格式錯誤")?.insert("skill_priority".into(), aoe_order);
    }
    let lowhp = draft.get("lowhp_key").filter(|v| truthy(Some(v))).cloned();
    let intr = draft.get("interrupt_key").filter(|v| truthy(Some(v))).cloned();
    if lowhp.is_some() || intr.is_some() {
        if !prof.get("global").is_some_and(Value::is_object) {
            prof.insert("global".into(), json!({}));
        }
        let g = prof["global"].as_object_mut().ok_or("global 格式錯誤")?;
        if !g.get("reflex_guard").is_some_and(Value::is_object) {
            g.insert("reflex_guard".into(), json!({}));
        }
        let rg = g["reflex_guard"].as_object_mut().ok_or("reflex_guard 格式錯誤")?;
        if let Some(v) = lowhp {
            rg.insert("lowhp_key".into(), v);
        }
        if let Some(v) = intr {
            rg.insert("interrupt_key".into(), v);
        }
    }
    Ok(format!("天賦頁套用 {}【{}】", class_name_of(data), build_label))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn python_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("python")
    }

    fn sha(t: &str) -> String {
        Sha256::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn matches_python_talent_guide_golden() {
        let g: Value = serde_json::from_str(include_str!("../data/talent_golden.json")).unwrap();
        let mut fails: Vec<String> = Vec::new();
        let mut loaded: HashMap<String, Value> = HashMap::new();
        let cases = g["cases"].as_array().unwrap();
        assert!(cases.len() > 200);
        for c in cases {
            let cid = c["class_id"].as_str().unwrap();
            let data = loaded.entry(cid.to_owned()).or_insert_with(|| load_class_data(&python_dir(), cid).unwrap().1);
            let (sid, bid) = (c["spec_id"].as_str().unwrap(), c["build_id"].as_str().unwrap());
            let states: HashMap<String, Option<EabState>> =
                c["states"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), EabState::from_golden(v))).collect();
            for l in c["levels"].as_array().unwrap() {
                let lv = l["level"].as_i64().unwrap();
                let tag = format!("{cid}.{sid}.{bid}@{lv}");
                let build = &data["specs"][sid]["builds"][bid];
                let (a, b, d) = resolve_build_points(build, lv, hero_unlock_level(data));
                for (mine, py) in [a, b, d].iter().zip(l["points"].as_array().unwrap()) {
                    let m: BTreeMap<String, i64> = mine.iter().cloned().collect();
                    let p: BTreeMap<String, i64> = py.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_i64().unwrap())).collect();
                    if m != p {
                        fails.push(format!("{tag}: points"));
                    }
                }
                let lua = pending_bar_lua(data, sid, bid, lv, "T");
                if sha(&lua) != l["lua_sha"].as_str().unwrap() {
                    let full = l["full"]["lua"].as_str().unwrap_or("(無完整內容)");
                    fails.push(format!("{tag}: lua\n{lua}\n--- python ---\n{full}"));
                }
                for (name, want) in l["checks_sha"].as_object().unwrap() {
                    let got = evaluate_eab_checks(data, sid, bid, lv, states[name].as_ref());
                    let text: Vec<String> = got.iter().map(|(s, m)| format!("{s}\t{m}")).collect();
                    if sha(&text.join("\n")) != want.as_str().unwrap() {
                        let full = l["full"]["checks"][name].as_str().unwrap_or("(無完整內容)");
                        fails.push(format!("{tag}/{name}: checks\n{}\n--- python ---\n{full}", text.join("\n")));
                    }
                }
            }
        }
        for w in g["wraps"].as_array().unwrap() {
            let got = wrap_node_name(w[0].as_str().unwrap(), w[1].as_u64().unwrap() as usize, w[2].as_u64().unwrap() as usize);
            if got != w[3].as_str().unwrap() {
                fails.push(format!("wrap {w}: {got:?}"));
            }
        }
        assert!(fails.is_empty(), "{} 個不一致：\n{}", fails.len(), fails.iter().take(3).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn text_helpers() {
        assert_eq!(strip_emoji("🗡 刺殺 ★"), "刺殺 ★");
        assert_eq!(short_title("暴徒專精樹（Outlaw Spec Tree）"), "暴徒專精樹");
        assert_eq!(wrap_node_name("聖言術：寧靜", 2, 2), "聖：\n寧靜");
    }

    #[test]
    fn apply_draft_writes_selected_spec_nodes() {
        let (_, data) = load_class_data(&python_dir(), "rogue").unwrap();
        let (sid, spec) = specs(&data)[0].clone();
        let bid = builds(spec)[0].0.clone();
        let nodes: Map<String, Value> = SKILL_PRIORITY.iter().map(|n| ((*n).to_owned(), json!({"enabled": false}))).collect();
        let mut root = json!({"profiles": {"P": {"selected_class": "rogue", "selected_spec": sid,
            "classes": {"rogue": {"shared": {}, "specs": {sid.clone(): {"nodes": nodes}}}}}}})
        .as_object()
        .cloned()
        .unwrap();
        apply_draft(&mut root, "P", &data, &sid, &bid, 90).unwrap();
        let sp = &root["profiles"]["P"]["classes"]["rogue"]["specs"][sid.as_str()];
        assert_eq!(sp["skill_priority"][0], "Skill_1");
        assert!(sp["aoe_mode"]["skill_priority"].is_array());
        assert!(sp["nodes"]["Skill_1"]["draft_build"].as_str().unwrap().contains("Lv.90"));
        assert_eq!(sp["nodes"]["Skill_1"]["command"]["key"], "1");
        assert_eq!(root["profiles"]["P"]["classes"]["rogue"]["shared"]["combat_mode"], "manual_first_hit");
        assert_eq!(root["profiles"]["P"]["global"]["reflex_guard"]["lowhp_key"], "9");
    }
}
