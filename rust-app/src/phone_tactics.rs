//! 手機「工具 → 戰術」：技能順序、王戰順序、AoE 白名單，與保命／斷法／驅散／王戰／安全防護的開關和按鍵。
//!
//! - 手機資料 `tac`：目前角色的戰術設定
//! - 遙控 `tac_set:{...}`，只改有給的欄位：
//!   - `{"sp":"1,3,2"}` 第一排技能順序（沒寫到的格子依序補在後面）
//!   - `{"bsp":"3,1"}` 王戰技能順序
//!   - `{"aoe":"1,3"}` AoE 白名單（空字串＝不限）
//!   - `{"g":"lowhp","en":true,"key":"shift+5"}` 開關與按鍵（g 見 [`GUARDS`]）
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

fn guard_state(p: &RuntimeSettingsPatch, id: &str) -> Option<(bool, String)> {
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

impl ControllerApp {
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
        json!({
            "cmd": "tac",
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
        self.backup_files = list_backups();
        self.reload_config();
        let mut msg = format!("{what}（已存檔並備份）");
        if self.vision.is_combat_running() {
            msg.push_str("；戰鬥循環執行中，停止後重新啟動才會生效");
        }
        msg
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
}
