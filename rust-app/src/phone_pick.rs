//! 手機抓點與節點按鍵設定：手機在串流畫面上點位置、改節點的按鍵／開關／容差，主控台存回設定檔（自動備份）。
//!
//! - 手機資料 `ncfg`：目前角色的全部節點與設定頁可抓點的項目
//! - 遙控 `pick:目標,x,y`：目標是 `node:節點名`，或 heartbeat / identity / cast / boss / dispel / party_tl / party_br
//! - 遙控 `node_set:{"n":節點名,"en":true,"key":"shift+2","tol":25}`：只改有給的欄位

use crate::*;
use serde_json::{json, Map, Value};

/// 設定頁可以從手機抓點的項目
const SETTING_TARGETS: [(&str, SettingsPickTarget); 7] = [
    ("heartbeat", SettingsPickTarget::Heartbeat),
    ("identity", SettingsPickTarget::Identity),
    ("cast", SettingsPickTarget::CastGuard),
    ("boss", SettingsPickTarget::BossPriority),
    ("dispel", SettingsPickTarget::DispelGuard),
    ("party_tl", SettingsPickTarget::PartyRoiTopLeft),
    ("party_br", SettingsPickTarget::PartyRoiBottomRight),
];

/// `目標,x,y`（節點名稱可能含逗號，所以從右邊切）
pub(crate) fn parse_pick(arg: &str) -> Option<(String, i32, i32)> {
    let mut it = arg.rsplitn(3, ',');
    let y = it.next()?.trim().parse().ok()?;
    let x = it.next()?.trim().parse().ok()?;
    let target = it.next()?.trim().to_owned();
    (!target.is_empty()).then_some((target, x, y))
}

/// 按鍵寫法驗證：回傳標準寫法，或給使用者看的錯誤
pub(crate) fn check_key(raw: &str) -> Result<String, String> {
    let key = crate::game_bindings::normalize_key_spec(raw).ok_or_else(|| format!("看不懂的按鍵「{raw}」"))?;
    if !crate::game_bindings::firmware_accepts(&key) {
        return Err(format!("ESP32 送不出「{key}」這個按鍵"));
    }
    Ok(key)
}

impl ControllerApp {
    /// 手機節點／抓點頁的資料
    pub(crate) fn pick_phone_payload(&self) -> Value {
        let doc = self.loaded_config.doc.as_ref();
        let sum = self.active_profile_summary();
        let nodes: Vec<Value> = doc
            .map(|d| d.all_nodes(&self.selected_profile))
            .unwrap_or_default()
            .into_iter()
            .map(|(name, n, shared)| {
                let key = n.command.as_ref().map(|c| c.key.clone()).unwrap_or_default();
                json!([name, crate::zh::node(&name), shared, n.enabled, n.x, n.y, n.r, n.g, n.b, n.tolerance, key, n.mode])
            })
            .collect();
        let targets: Vec<Value> = match &sum {
            Some(s) => {
                let roi: Vec<i32> =
                    s.party_scanner.roi.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                let at = |i: usize| roi.get(i).copied().unwrap_or(0);
                SETTING_TARGETS
                    .iter()
                    .map(|(id, t)| {
                        let (x, y) = match t {
                            SettingsPickTarget::Heartbeat => (s.heartbeat_guard.x, s.heartbeat_guard.y),
                            SettingsPickTarget::Identity => (s.identity_guard.x, s.identity_guard.y),
                            SettingsPickTarget::CastGuard => (s.cast_guard.x, s.cast_guard.y),
                            SettingsPickTarget::BossPriority => (s.boss_priority.x, s.boss_priority.y),
                            SettingsPickTarget::DispelGuard => (s.dispel_guard.x, s.dispel_guard.y),
                            SettingsPickTarget::PartyRoiTopLeft => (at(0), at(1)),
                            SettingsPickTarget::PartyRoiBottomRight => (at(0) + at(2), at(1) + at(3)),
                        };
                        json!([id, t.label(), x, y])
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        json!({
            "cmd": "ncfg",
            "prof": self.selected_profile,
            "cls": sum.as_ref().map(|s| s.selected_class.clone()).unwrap_or_default(),
            "spec": sum.as_ref().map(|s| s.selected_spec.clone()).unwrap_or_default(),
            "l": nodes,
            "t": targets,
            "combat": self.vision.is_combat_running(),
        })
    }

    fn after_node_save(&mut self, what: String, bak: &std::path::Path) -> String {
        self.session_node_overrides.clear();
        self.reload_config();
        self.backup_files = list_backups();
        let mut msg = format!("{what}（已備份：{}）", bak.file_name().and_then(|n| n.to_str()).unwrap_or("backup"));
        if self.vision.is_combat_running() {
            msg.push_str("；戰鬥循環執行中，停止後重新啟動才會生效");
        } else if self.vision.is_running() {
            self.start_vision_monitor();
        }
        msg
    }

    fn save_node_fields(&mut self, name: &str, fields: Map<String, Value>) -> Result<std::path::PathBuf, String> {
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return Err("找不到 config.json，無法存檔".to_owned());
        };
        crate::config::save_node_fields_safely(&cfg, &bdir, &self.selected_profile, &[(name.to_owned(), fields)])
            .map(|(bak, _)| bak)
    }

    /// 手機在畫面上抓點：主控台取那一點的真實顏色，寫進對應的節點或設定
    pub(crate) fn phone_pick(&mut self, arg: &str) -> String {
        let Some((target, x, y)) = parse_pick(arg) else {
            return "抓點格式錯誤".to_owned();
        };
        let rgb = match crate::vision::capture_pixel_rgb(x, y) {
            Ok(c) => c,
            Err(e) => return format!("讀不到 ({x}, {y}) 的顏色：{e}"),
        };
        self.f8_last_sample = Some((x, y, rgb));
        let (r, g, b) = rgb;

        if let Some(i) = target.strip_prefix("boost:") {
            return self.phone_pick_boost(i, x, y, rgb);
        }
        if let Some(name) = target.strip_prefix("node:") {
            self.f8_selected_node = name.to_owned();
            let mut f = Map::new();
            for (k, v) in [("x", json!(x)), ("y", json!(y)), ("r", json!(r)), ("g", json!(g)), ("b", json!(b))] {
                f.insert(k.to_owned(), v);
            }
            return match self.save_node_fields(name, f) {
                Ok(bak) => self.after_node_save(
                    format!("「{}」已改到 ({x}, {y}) RGB({r},{g},{b})", crate::zh::node(name)),
                    &bak,
                ),
                Err(e) => format!("存檔失敗：{e}"),
            };
        }

        let Some((_, t)) = SETTING_TARGETS.iter().find(|(id, _)| *id == target) else {
            return format!("不認得的抓點目標「{target}」");
        };
        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }
        self.settings_pick_target = Some(*t);
        self.apply_settings_f8_pick(x, y, rgb);
        let (Some(cfg), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) else {
            return format!("「{}」已填入設定草稿，但找不到 config.json 無法存檔", t.label());
        };
        match save_runtime_settings_safely(&cfg, &bdir, &self.settings_draft_profile, &self.settings_draft) {
            Ok(_) => {
                self.backup_files = list_backups();
                self.reload_config();
                format!("「{}」已改到 ({x}, {y}) RGB({r},{g},{b}) 並存檔", t.label())
            }
            Err(e) => format!("「{}」已填入草稿，但存檔失敗：{e}", t.label()),
        }
    }

    /// 手機改節點的開關、按鍵、容差
    pub(crate) fn phone_node_set(&mut self, arg: &str) -> String {
        let Ok(v) = serde_json::from_str::<Value>(arg) else {
            return "節點設定格式錯誤".to_owned();
        };
        let Some(name) = v.get("n").and_then(Value::as_str).map(str::to_owned) else {
            return "沒有指定節點".to_owned();
        };
        let nodes = self.loaded_config.doc.as_ref().map(|d| d.all_nodes(&self.selected_profile)).unwrap_or_default();
        let Some((_, node, _)) = nodes.iter().find(|(n, _, _)| *n == name) else {
            return format!("目前角色沒有節點「{name}」");
        };
        let mut f = Map::new();
        let mut parts = Vec::new();
        if let Some(en) = v.get("en").and_then(Value::as_bool) {
            f.insert("enabled".to_owned(), json!(en));
            parts.push(if en { "啟用".to_owned() } else { "停用".to_owned() });
        }
        if let Some(raw) = v.get("key").and_then(Value::as_str) {
            let key = match check_key(raw) {
                Ok(k) => k,
                Err(e) => return e,
            };
            let action = node.command.as_ref().map(|c| c.action.clone()).filter(|a| !a.is_empty());
            f.insert("command".to_owned(), json!({"action": action.unwrap_or_else(|| "tap".to_owned()), "key": key}));
            parts.push(format!("按鍵 {key}"));
        }
        if let Some(tol) = v.get("tol").and_then(Value::as_u64) {
            let tol = tol.min(255);
            f.insert("tolerance".to_owned(), json!(tol));
            parts.push(format!("容差 {tol}"));
        }
        if f.is_empty() {
            return "沒有要改的欄位".to_owned();
        }
        match self.save_node_fields(&name, f) {
            Ok(bak) => self.after_node_save(format!("「{}」已改為{}", crate::zh::node(&name), parts.join("、")), &bak),
            Err(e) => format!("存檔失敗：{e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_args() {
        assert_eq!(parse_pick("node:Skill_1,100,-20"), Some(("node:Skill_1".into(), 100, -20)));
        assert_eq!(parse_pick("node:a,b,5,6"), Some(("node:a,b".into(), 5, 6)));
        assert_eq!(parse_pick("heartbeat,1"), None);
        assert_eq!(parse_pick(",1,2"), None);
    }

    #[test]
    fn keys_are_checked() {
        assert_eq!(check_key(" Shift+2 ").as_deref(), Ok("shift+2"));
        assert!(check_key("").is_err());
        assert!(check_key("不是按鍵").is_err());
    }
}
