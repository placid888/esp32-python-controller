//! 手機「工具 → 戰術」：技能順序、王戰順序、AoE 白名單，與保命／斷法／驅散／王戰／安全防護的開關和按鍵。
//!
//! - 手機資料 `tac`：目前角色的戰術設定
//! - 遙控 `tac_set:{...}`，只改有給的欄位：
//!   - `{"sp":"1,3,2"}` 第一排技能順序（沒寫到的格子依序補在後面）
//!   - `{"bsp":"3,1"}` 王戰技能順序
//!   - `{"aoe":"1,3"}` AoE 白名單（空字串＝不限）
//!   - `{"g":"lowhp","en":true,"key":"shift+5"}` 開關與按鍵（g 見 [`GUARDS`]）
//! - 遙控 `party_set:{...}` 小隊補師：`en`、`strategy`、`slot`、`key`+`v`、`pct`+`v`、`pcts`（三條血線一次改）、`min`、`tk`
//! - 遙控 `boost_set:{...}` 條件式插隊：`op` = toggle / del / up / put（色塊位置用 `pick:boost:序號,x,y` 抓）
//! - 遙控 `pause:1|0` 暫停／繼續送鍵（手機執行緒先切換，這裡只回覆）
//!
//! 戰鬥循環執行中存檔後，會用新設定立刻重啟戰鬥執行緒（見 `reload_running_combat`）。
//!
//! 存檔時從設定檔重建一份再改，不會把主控台上還沒存的編輯一起寫進去。

use crate::combat_settings as cs;
use crate::config::RuntimeSettingsPatch;
use crate::phone_pick::check_key;
use crate::*;
use serde_json::{json, Value};

/// 手機可切換的項目：(代號, 名稱, 說明, 是否有按鍵)
pub(crate) const GUARDS: [(&str, &str, &str, bool); 10] = [
    ("hb", "心跳監控", "插件閃爍停住或被遮住時暫停送鍵", false),
    ("id", "角色身分比對", "職業或專精不符時暫停送鍵", false),
    ("cast", "施法防打斷", "讀條或引導中只放行允許的按鍵", false),
    ("lowhp", "低血保命", "自己血量過低時優先按保命鍵", true),
    ("int", "自動斷法", "目標讀條時按打斷鍵", true),
    ("disp", "優先驅散", "敵方有可驅散增益時先驅散", true),
    ("boss", "王戰順序", "王的血量條出現時改用王戰技能順序", false),
    ("aoe", "AoE 模式", "群怪時改用白名單技能", false),
    ("aoe_auto", "自動判斷群怪", "依畫面偵測自動進出 AoE", false),
    ("tab", "自動換目標", "目標死亡或消失時按換目標鍵", true),
];

pub(crate) fn guard_state(p: &RuntimeSettingsPatch, id: &str) -> Option<(bool, String)> {
    let aoe = p.aoe_mode.as_ref();
    Some(match id {
        "hb" => (p.heartbeat_guard.enabled, String::new()),
        "id" => (p.identity_guard.enabled, String::new()),
        "cast" => (p.cast_guard.enabled, String::new()),
        "lowhp" => (p.reflex_guard.lowhp_enabled, p.reflex_guard.lowhp_key.clone()),
        "int" => (p.reflex_guard.interrupt_enabled, p.reflex_guard.interrupt_key.clone()),
        "disp" => (p.dispel_guard.enabled, p.dispel_guard.key.clone()),
        "boss" => (p.boss_priority.enabled, String::new()),
        "aoe" => (aoe?.enabled, String::new()),
        "aoe_auto" => (aoe?.auto_detect, String::new()),
        "tab" => (aoe?.auto_tab, aoe?.tab_key.clone()),
        _ => return None,
    })
}

/// 改開關或按鍵
fn set_guard(p: &mut RuntimeSettingsPatch, id: &str, en: Option<bool>, key: Option<&str>) -> Result<(), String> {
    let has_key = GUARDS.iter().any(|g| g.0 == id && g.3);
    if key.is_some() && !has_key {
        return Err("這個項目沒有按鍵可以改".to_owned());
    }
    let no_aoe = || "目前角色沒有 AoE 設定".to_owned();
    match id {
        "hb" | "id" | "cast" | "boss" => {
            if let Some(v) = en {
                match id {
                    "hb" => p.heartbeat_guard.enabled = v,
                    "id" => p.identity_guard.enabled = v,
                    "cast" => p.cast_guard.enabled = v,
                    _ => p.boss_priority.enabled = v,
                }
            }
        }
        "lowhp" | "int" => {
            let r = &mut p.reflex_guard;
            let (flag, slot) = if id == "lowhp" {
                (&mut r.lowhp_enabled, &mut r.lowhp_key)
            } else {
                (&mut r.interrupt_enabled, &mut r.interrupt_key)
            };
            if let Some(k) = key {
                *slot = k.to_owned();
            }
            if let Some(v) = en {
                *flag = v;
            }
        }
        "disp" => {
            if let Some(k) = key {
                p.dispel_guard.key = k.to_owned();
            }
            if let Some(v) = en {
                p.dispel_guard.enabled = v;
            }
        }
        "aoe" | "aoe_auto" | "tab" => {
            let a = p.aoe_mode.as_mut().ok_or_else(no_aoe)?;
            if let Some(k) = key {
                a.tab_key = k.to_owned();
            }
            if let Some(v) = en {
                match id {
                    "aoe" => a.enabled = v,
                    "aoe_auto" => a.auto_detect = v,
                    _ => a.auto_tab = v,
                }
            }
        }
        _ => return Err(format!("不認得的項目「{id}」")),
    }
    Ok(())
}

/// Skill_3 → "3"
fn slot_short(name: &str) -> String {
    name.strip_prefix("Skill_").unwrap_or(name).to_owned()
}

/// 套用手機送來的修改；回傳變更說明
pub(crate) fn apply_tac(p: &mut RuntimeSettingsPatch, v: &Value) -> Result<String, String> {
    let mut parts = Vec::new();
    if let Some(sp) = v.get("sp").and_then(Value::as_str) {
        let list = cs::parse_skill_priority(sp)?;
        parts.push(format!("技能順序 {}", list.iter().map(|s| slot_short(s)).collect::<Vec<_>>().join(" > ")));
        p.skill_priority = Some(list);
    }
    if let Some(sp) = v.get("bsp").and_then(Value::as_str) {
        let list = cs::parse_skill_priority(sp)?;
        parts.push(format!("王戰順序 {}", list.iter().map(|s| slot_short(s)).collect::<Vec<_>>().join(" > ")));
        p.boss_priority.skill_priority = list;
    }
    if let Some(raw) = v.get("aoe").and_then(Value::as_str) {
        let list = if raw.trim().is_empty() { Vec::new() } else { cs::parse_aoe_priority(raw)? };
        let a = p.aoe_mode.as_mut().ok_or_else(|| "目前角色沒有 AoE 設定".to_owned())?;
        parts.push(if list.is_empty() {
            "AoE 白名單清空（不限技能）".to_owned()
        } else {
            format!("AoE 白名單 {}", list.iter().map(|s| slot_short(s)).collect::<Vec<_>>().join("、"))
        });
        a.skill_priority = list;
    }
    if let Some(id) = v.get("g").and_then(Value::as_str) {
        let label = GUARDS.iter().find(|g| g.0 == id).map(|g| g.1).ok_or_else(|| format!("不認得的項目「{id}」"))?;
        let en = v.get("en").and_then(Value::as_bool);
        let key = match v.get("key").and_then(Value::as_str) {
            Some(raw) => Some(check_key(raw)?),
            None => None,
        };
        set_guard(p, id, en, key.as_deref())?;
        if let Some(e) = en {
            parts.push(format!("{label}{}", if e { "開啟" } else { "關閉" }));
        }
        if let Some(k) = key {
            parts.push(format!("{label}按鍵 {k}"));
        }
    }
    if parts.is_empty() {
        return Err("沒有要改的欄位".to_owned());
    }
    p.validate()?;
    Ok(parts.join("、"))
}

/// 小隊補師可改的按鍵：(代號, 名稱)
pub(crate) const PARTY_KEYS: [(&str, &str); 5] = [
    ("emergency", "緊急大補"),
    ("heal", "常規單補"),
    ("aoe", "群補"),
    ("shield", "護盾／HoT"),
    ("assist", "協助主坦目標"),
];

pub(crate) const PARTY_STRATEGIES: [&str; 5] = ["holy", "direct_heal", "discipline", "preventive_heal", "ally_utility"];

/// 套用手機送來的小隊補師修改
pub(crate) fn apply_party(p: &mut RuntimeSettingsPatch, v: &Value) -> Result<String, String> {
    let ps = &mut p.party_support;
    let mut parts = Vec::new();
    if let Some(en) = v.get("en").and_then(Value::as_bool) {
        ps.enabled = en;
        parts.push(if en { "小隊補師開啟".to_owned() } else { "小隊補師關閉".to_owned() });
    }
    if let Some(st) = v.get("strategy").and_then(Value::as_str) {
        if !PARTY_STRATEGIES.contains(&st) {
            return Err(format!("不認得的補師策略「{st}」"));
        }
        ps.strategy = st.to_owned();
        parts.push(format!("策略 {}", crate::zh::party_strategy(st)));
    }
    if let Some(slot) = v.get("slot").and_then(Value::as_u64) {
        ps.support_slot = slot.min(5) as usize;
        parts.push(if slot == 0 { "支援對象：自動選最低血量".to_owned() } else { format!("支援對象：第 {slot} 格") });
    }
    if let Some(which) = v.get("key").and_then(Value::as_str) {
        let label = PARTY_KEYS.iter().find(|k| k.0 == which).map(|k| k.1).ok_or_else(|| format!("不認得的按鍵項目「{which}」"))?;
        let raw = v.get("v").and_then(Value::as_str).unwrap_or_default();
        let key = if which == "assist" && raw.trim().is_empty() { String::new() } else { check_key(raw)? };
        match which {
            "emergency" => ps.emergency_key = key.clone(),
            "heal" => ps.heal_key = key.clone(),
            "aoe" => ps.aoe_key = key.clone(),
            "shield" => ps.shield_key = key.clone(),
            _ => ps.assist_key = key.clone(),
        }
        parts.push(format!("{label}鍵 {}", if key.is_empty() { "不用" } else { &key }));
    }
    if let Some(which) = v.get("pct").and_then(Value::as_str) {
        let n = v.get("v").and_then(Value::as_u64).ok_or("血線要填數字")?.min(100) as u8;
        let label = match which {
            "emergency" => {
                ps.emergency_pct = n;
                "緊急血線"
            }
            "heal" => {
                ps.heal_pct = n;
                "常規血線"
            }
            "aoe" => {
                ps.aoe_pct = n;
                "群補血線"
            }
            _ => return Err(format!("不認得的血線項目「{which}」")),
        };
        parts.push(format!("{label} {n}%"));
    }
    if let Some(arr) = v.get("pcts").and_then(Value::as_array) {
        let n: Vec<u8> = arr.iter().filter_map(Value::as_u64).map(|x| x.min(100) as u8).collect();
        if n.len() != 3 {
            return Err("血線要 3 個數字".to_owned());
        }
        (ps.emergency_pct, ps.heal_pct, ps.aoe_pct) = (n[0], n[1], n[2]);
        parts.push(format!("血線 緊急 {}%／常規 {}%／群補 {}%", n[0], n[1], n[2]));
    }
    if let Some(n) = v.get("min").and_then(Value::as_u64) {
        ps.aoe_min_count = n as usize;
        parts.push(format!("群補人數 {n}"));
    }
    if let Some(raw) = v.get("tk").and_then(Value::as_str) {
        let keys = raw.split(',').map(check_key).collect::<Result<Vec<_>, _>>()?;
        if keys.len() != 5 {
            return Err("選隊友按鍵要剛好 5 個".to_owned());
        }
        parts.push(format!("選隊友鍵 {}", keys.join(" ")));
        p.party_scanner.target_keys = keys;
    }
    if parts.is_empty() {
        return Err("沒有要改的欄位".to_owned());
    }
    p.validate()?;
    Ok(parts.join("、"))
}

/// "3" → "Skill_3"；空字串保持空
fn slot_long(short: &str) -> Result<String, String> {
    let t = short.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    let name = if t.starts_with("Skill_") { t.to_owned() } else { format!("Skill_{t}") };
    if !crate::decision::SKILL_PRIORITY.contains(&name.as_str()) {
        return Err(format!("沒有「{t}」這個技能格"));
    }
    Ok(name)
}

/// 套用手機送來的插隊規則修改（直接改設定檔 JSON 的 priority_boosts）
pub(crate) fn apply_boost(rules: &mut Vec<Value>, v: &Value) -> Result<String, String> {
    use crate::combat_tactics::{validate_priority_boosts, PriorityBoostRule, MAX_PRIORITY_BOOST_RULES};
    let op = v.get("op").and_then(Value::as_str).unwrap_or_default();
    let idx = v.get("i").and_then(Value::as_i64).unwrap_or(-1);
    let at = |n: usize| -> Result<usize, String> {
        usize::try_from(idx).ok().filter(|i| *i < n).ok_or_else(|| "沒有這條插隊規則".to_owned())
    };
    let msg = match op {
        "toggle" => {
            let i = at(rules.len())?;
            let en = v.get("en").and_then(Value::as_bool).unwrap_or(true);
            rules[i]["enabled"] = json!(en);
            format!("第 {} 條插隊{}", i + 1, if en { "開啟" } else { "關閉" })
        }
        "del" => {
            let i = at(rules.len())?;
            rules.remove(i);
            format!("已刪除第 {} 條插隊", i + 1)
        }
        "up" => {
            let i = at(rules.len())?;
            if i == 0 {
                return Err("已經是第一條".to_owned());
            }
            rules.swap(i, i - 1);
            format!("第 {} 條插隊往前移", i + 1)
        }
        "put" => {
            let skill = slot_long(v.get("skill").and_then(Value::as_str).unwrap_or_default())?;
            if skill.is_empty() {
                return Err("要選插隊的技能".to_owned());
            }
            let before = slot_long(v.get("before").and_then(Value::as_str).unwrap_or_default())?;
            let label: String = v.get("label").and_then(Value::as_str).unwrap_or_default().trim().chars().take(16).collect();
            let i = if idx < 0 {
                if rules.len() >= MAX_PRIORITY_BOOST_RULES {
                    return Err(format!("插隊規則最多 {MAX_PRIORITY_BOOST_RULES} 條"));
                }
                // 新規則從預設值開始；色塊位置之後用手機畫面抓
                let d = PriorityBoostRule::default();
                rules.push(json!({
                    "enabled": true, "x": d.x, "y": d.y, "r": d.r, "g": d.g, "b": d.b,
                    "tolerance": d.tolerance, "sample_mode": d.sample_mode, "match_ratio": d.match_ratio,
                }));
                rules.len() - 1
            } else {
                at(rules.len())?
            };
            let r = rules[i].as_object_mut().ok_or("插隊規則格式錯誤")?;
            r.insert("skill".into(), json!(skill));
            r.insert("before".into(), json!(before));
            r.insert("label".into(), json!(label));
            if let Some(t) = v.get("tol").and_then(Value::as_u64) {
                r.insert("tolerance".into(), json!(t.min(255)));
            }
            if let Some(b) = v.get("base").and_then(Value::as_bool) {
                r.insert("require_base".into(), json!(b));
            }
            let wh = if before.is_empty() { "最前面".to_owned() } else { format!("{} 前面", slot_short(&before)) };
            format!("第 {} 條插隊：{} 排到{}", i + 1, slot_short(&skill), wh)
        }
        _ => return Err(format!("不認得的插隊操作「{op}」")),
    };
    let parsed: Vec<PriorityBoostRule> =
        serde_json::from_value(Value::Array(rules.clone())).map_err(|e| format!("插隊規則格式錯誤：{e}"))?;
    validate_priority_boosts(&parsed)?;
    Ok(msg)
}

impl ControllerApp {
    /// 存檔成功後的共同收尾：重載設定、戰鬥中立即套用
    pub(crate) fn after_tactics_save(&mut self, what: String) -> String {
        self.backup_files = list_backups();
        self.reload_config();
        match self.reload_running_combat() {
            Some(note) => format!("{what}（已存檔並備份；{note}）"),
            None => format!("{what}（已存檔並備份）"),
        }
    }

    /// 手機暫停／繼續送鍵（旗標已由手機執行緒切換，這裡補做並回覆）
    pub(crate) fn phone_pause(&mut self, arg: &str) -> String {
        if !self.vision.is_combat_running() {
            self.vision.set_paused(false);
            return "戰鬥循環沒在跑，不需要暫停".to_owned();
        }
        let pause = arg == "1";
        self.vision.set_paused(pause);
        if pause {
            let _ = self.transport.send_release_all();
            "已暫停送鍵（戰鬥循環照跑，按「繼續」恢復）".to_owned()
        } else {
            "已繼續送鍵".to_owned()
        }
    }

    /// 手機改小隊補師
    pub(crate) fn phone_party_set(&mut self, arg: &str) -> String {
        let Ok(v) = serde_json::from_str::<Value>(arg) else {
            return "補師設定格式錯誤".to_owned();
        };
        let Some(sum) = self.active_profile_summary() else {
            return "沒有載入角色設定".to_owned();
        };
        let mut patch = Self::draft_from_summary(&sum);
        let what = match apply_party(&mut patch, &v) {
            Ok(w) => w,
            Err(e) => return format!("沒有存檔：{e}"),
        };
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return "找不到 config.json，無法存檔".to_owned();
        };
        if let Err(e) = save_runtime_settings_safely(&cfg, &bdir, &sum.profile_name, &patch) {
            return format!("存檔失敗：{e}");
        }
        if self.settings_draft_profile == sum.profile_name {
            let _ = apply_party(&mut self.settings_draft, &v);
        }
        self.after_tactics_save(what)
    }

    /// 手機改條件式插隊規則
    pub(crate) fn phone_boost_set(&mut self, arg: &str) -> String {
        let Ok(v) = serde_json::from_str::<Value>(arg) else {
            return "插隊設定格式錯誤".to_owned();
        };
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return "找不到 config.json，無法存檔".to_owned();
        };
        let profile = self.selected_profile.clone();
        let res = crate::profile_admin::modify_config(&cfg, &bdir, |root| {
            let spec = cs::active_spec_mut(root, &profile)?;
            let mut rules = spec.get("priority_boosts").and_then(Value::as_array).cloned().unwrap_or_default();
            let msg = apply_boost(&mut rules, &v)?;
            spec.insert("priority_boosts".into(), Value::Array(rules));
            Ok(msg)
        });
        match res {
            Ok((_, msg)) => self.after_tactics_save(msg),
            Err(e) => format!("沒有存檔：{e}"),
        }
    }

    /// 手機抓插隊色塊：`boost:序號`
    pub(crate) fn phone_pick_boost(&mut self, idx: &str, x: i32, y: i32, rgb: (u8, u8, u8)) -> String {
        let Ok(i) = idx.parse::<usize>() else {
            return "插隊規則序號錯誤".to_owned();
        };
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return "找不到 config.json，無法存檔".to_owned();
        };
        let profile = self.selected_profile.clone();
        let (r, g, b) = rgb;
        let res = crate::profile_admin::modify_config(&cfg, &bdir, |root| {
            let spec = cs::active_spec_mut(root, &profile)?;
            let rules = spec.get_mut("priority_boosts").and_then(Value::as_array_mut).ok_or("沒有插隊規則")?;
            let rule = rules.get_mut(i).and_then(Value::as_object_mut).ok_or("沒有這條插隊規則")?;
            for (k, v) in [("x", json!(x)), ("y", json!(y)), ("r", json!(r)), ("g", json!(g)), ("b", json!(b))] {
                rule.insert(k.to_owned(), v);
            }
            Ok(format!("第 {} 條插隊色塊改到 ({x}, {y}) RGB({r},{g},{b})", i + 1))
        });
        match res {
            Ok((_, msg)) => self.after_tactics_save(msg),
            Err(e) => format!("沒有存檔：{e}"),
        }
    }

    /// 手機戰術頁的資料
    pub(crate) fn tactics_phone_payload(&self) -> Value {
        let Some(sum) = self.active_profile_summary() else {
            return json!({ "cmd": "tac", "ok": false });
        };
        let p = Self::draft_from_summary(&sum);
        // 每一格目前綁的 ESP32 按鍵，讓手機顯示「3（shift+3）」
        let keys: serde_json::Map<String, Value> = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.all_nodes(&self.selected_profile))
            .unwrap_or_default()
            .iter()
            .filter(|(n, _, _)| n.starts_with("Skill_"))
            .filter_map(|(n, node, _)| {
                let k = node.command.as_ref()?.key.clone();
                (!k.is_empty()).then(|| (slot_short(n), json!(k)))
            })
            .collect();
        let shorts = |l: &[String]| l.iter().map(|s| slot_short(s)).collect::<Vec<_>>();
        let guards: Vec<Value> = GUARDS
            .iter()
            .filter_map(|(id, label, desc, has_key)| {
                let (en, key) = guard_state(&p, id)?;
                Some(json!([id, label, en, if *has_key { key } else { String::new() }, desc, has_key]))
            })
            .collect();
        let ps = &sum.party_support;
        let party = json!({
            "en": ps.enabled,
            "strategy": ps.strategy,
            "strategies": PARTY_STRATEGIES.iter().map(|s| json!([s, crate::zh::party_strategy(s)])).collect::<Vec<_>>(),
            "slot": ps.support_slot,
            "keys": PARTY_KEYS.iter().map(|(id, label)| {
                let k = match *id {
                    "emergency" => &ps.emergency_key,
                    "heal" => &ps.heal_key,
                    "aoe" => &ps.aoe_key,
                    "shield" => &ps.shield_key,
                    _ => &ps.assist_key,
                };
                json!([id, label, k])
            }).collect::<Vec<_>>(),
            "pct": [ps.emergency_pct, ps.heal_pct, ps.aoe_pct],
            "min": ps.aoe_min_count,
            "tk": sum.party_scanner.target_keys,
            "roi_ok": sum.party_scanner.roi_calibrated,
        });
        let boosts: Vec<Value> = sum
            .priority_boosts
            .iter()
            .map(|r| json!([r.enabled, slot_short(&r.skill), r.label, r.x, r.y, r.r, r.g, r.b, r.tolerance, slot_short(&r.before), r.require_base]))
            .collect();
        json!({
            "cmd": "tac",
            "party": party,
            "boosts": boosts,
            "paused": self.vision.is_combat_running() && self.vision.is_paused(),
            "ok": true,
            "spec": crate::zh::class_spec(&sum.selected_class, &sum.selected_spec),
            "running": self.vision.is_combat_running(),
            "sp": shorts(&sum.skill_priority),
            "bsp": shorts(&sum.boss_priority.skill_priority),
            "aoe": shorts(&sum.aoe_mode.skill_priority),
            "keys": keys,
            "g": guards,
            "boost": cs::boost_status(&sum.priority_boosts),
        })
    }

    /// 手機改戰術設定
    pub(crate) fn phone_tac_set(&mut self, arg: &str) -> String {
        let Ok(v) = serde_json::from_str::<Value>(arg) else {
            return "戰術設定格式錯誤".to_owned();
        };
        let Some(sum) = self.active_profile_summary() else {
            return "沒有載入角色設定".to_owned();
        };
        let mut patch = Self::draft_from_summary(&sum);
        let what = match apply_tac(&mut patch, &v) {
            Ok(w) => w,
            Err(e) => return format!("沒有存檔：{e}"),
        };
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return "找不到 config.json，無法存檔".to_owned();
        };
        if let Err(e) = save_runtime_settings_safely(&cfg, &bdir, &sum.profile_name, &patch) {
            return format!("存檔失敗：{e}");
        }
        // 主控台編輯中的草稿也套用同一筆修改，畫面才不會顯示舊值
        if self.settings_draft_profile == sum.profile_name {
            let _ = apply_tac(&mut self.settings_draft, &v);
        }
        self.after_tactics_save(what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch() -> RuntimeSettingsPatch {
        RuntimeSettingsPatch {
            skill_priority: Some(Vec::new()),
            aoe_mode: Some(Default::default()),
            ..ControllerApp::default_draft()
        }
    }

    #[test]
    fn order_and_whitelist() {
        let mut p = patch();
        let msg = apply_tac(&mut p, &json!({"sp": "3,1"})).unwrap();
        assert!(msg.contains("3 > 1 > 2"));
        assert_eq!(p.skill_priority.as_ref().unwrap().len(), 10);
        assert_eq!(p.skill_priority.as_ref().unwrap()[0], "Skill_3");
        apply_tac(&mut p, &json!({"aoe": "2,4"})).unwrap();
        assert_eq!(p.aoe_mode.as_ref().unwrap().skill_priority, vec!["Skill_2", "Skill_4"]);
        apply_tac(&mut p, &json!({"aoe": ""})).unwrap();
        assert!(p.aoe_mode.as_ref().unwrap().skill_priority.is_empty());
        assert!(apply_tac(&mut p, &json!({"sp": "1,1"})).is_err());
    }

    #[test]
    fn guards_toggle_and_keys() {
        let mut p = patch();
        let msg = apply_tac(&mut p, &json!({"g": "lowhp", "en": true, "key": "Shift+5"})).unwrap();
        assert!(p.reflex_guard.lowhp_enabled);
        assert_eq!(p.reflex_guard.lowhp_key, "shift+5");
        assert!(msg.contains("低血保命開啟"));
        apply_tac(&mut p, &json!({"g": "hb", "en": false})).unwrap();
        assert!(!p.heartbeat_guard.enabled);
        apply_tac(&mut p, &json!({"g": "tab", "key": "tab"})).unwrap();
        assert_eq!(p.aoe_mode.as_ref().unwrap().tab_key, "tab");
        assert!(apply_tac(&mut p, &json!({"g": "hb", "key": "1"})).is_err());
        assert!(apply_tac(&mut p, &json!({"g": "nope", "en": true})).is_err());
        assert!(apply_tac(&mut p, &json!({"g": "int", "key": "不是鍵"})).is_err());
        assert!(apply_tac(&mut p, &json!({})).is_err());
    }

    #[test]
    fn party_changes_are_validated() {
        let mut p = patch();
        let msg = apply_party(&mut p, &json!({"en": true, "strategy": "holy"})).unwrap();
        assert!(p.party_support.enabled);
        assert!(msg.contains("小隊補師開啟"));
        apply_party(&mut p, &json!({"key": "heal", "v": "Shift+2"})).unwrap();
        assert_eq!(p.party_support.heal_key, "shift+2");
        apply_party(&mut p, &json!({"key": "assist", "v": ""})).unwrap();
        assert!(p.party_support.assist_key.is_empty());
        // 緊急血線不可高於常規血線
        let heal = p.party_support.heal_pct as u64;
        assert!(apply_party(&mut p, &json!({"pct": "emergency", "v": heal + 1})).is_err());
        assert!(apply_party(&mut p, &json!({"strategy": "nope"})).is_err());
        let msg = apply_party(&mut p, &json!({"pcts": [20, 60, 70], "min": 4})).unwrap();
        assert!(msg.contains("群補人數 4"));
        assert_eq!((p.party_support.emergency_pct, p.party_support.heal_pct), (20, 60));
        assert!(apply_party(&mut p, &json!({"pcts": [80, 60, 70]})).is_err());
        assert!(apply_party(&mut p, &json!({"tk": "f1,f2,f3"})).is_err());
        // 選隊友鍵不能跟補血鍵撞
        assert!(apply_party(&mut p, &json!({"tk": "shift+2,f2,f3,f4,f5"})).is_err());
    }

    #[test]
    fn boost_rules_edit() {
        let mut rules: Vec<Value> = Vec::new();
        let msg = apply_boost(&mut rules, &json!({"op": "put", "i": -1, "skill": "3", "before": "1", "label": "爆發"})).unwrap();
        assert!(msg.contains("3 排到1 前面"), "{msg}");
        assert_eq!(rules[0]["skill"], "Skill_3");
        assert_eq!(rules[0]["before"], "Skill_1");
        apply_boost(&mut rules, &json!({"op": "put", "i": -1, "skill": "5"})).unwrap();
        apply_boost(&mut rules, &json!({"op": "up", "i": 1})).unwrap();
        assert_eq!(rules[0]["skill"], "Skill_5");
        apply_boost(&mut rules, &json!({"op": "toggle", "i": 0, "en": false})).unwrap();
        assert_eq!(rules[0]["enabled"], false);
        assert!(apply_boost(&mut rules, &json!({"op": "put", "i": 0, "skill": "4", "before": "4"})).is_err());
        assert!(apply_boost(&mut rules, &json!({"op": "put", "i": -1, "skill": "x"})).is_err());
        apply_boost(&mut rules, &json!({"op": "del", "i": 0})).unwrap();
        assert_eq!(rules.len(), 1);
        for _ in 0..4 {
            apply_boost(&mut rules, &json!({"op": "put", "i": -1, "skill": "2"})).unwrap();
        }
        assert!(apply_boost(&mut rules, &json!({"op": "put", "i": -1, "skill": "2"})).is_err(), "最多 5 條");
    }
}
