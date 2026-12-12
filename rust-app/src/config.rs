//! 唯讀解析既有的 `python/config.json`（與 Python 版 schema v4 完全相容）。
//!
//! 職責單一：只負責安全尋找、讀取與驗證設定檔，不修改原檔，避免干擾運作中的 Python 主控台。

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `config.json` 頂層結構
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct AppConfigDoc {
    #[serde(default)]
    pub last_used: String,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileEntry>,
}

/// 單一角色／設定檔結構
#[derive(Debug, Clone, Deserialize)]
pub struct ProfileEntry {
    #[serde(default)]
    pub selected_class: String,
    #[serde(default)]
    pub selected_spec: String,
    #[serde(default)]
    pub global: GlobalSettings,
    #[serde(default)]
    pub classes: BTreeMap<String, ClassConfig>,
}

/// 全域設定（UDP 端點、LCD 電源等）
#[derive(Debug, Clone, Default, Deserialize)]
#[allow(dead_code)]
pub struct GlobalSettings {
    #[serde(default)]
    pub udp_endpoint: UdpEndpoint,
    #[serde(default)]
    pub lcd_power: LcdPower,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UdpEndpoint {
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_udp_port")]
    pub port: u16,
}

impl Default for UdpEndpoint {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: default_udp_port(),
        }
    }
}

fn default_udp_port() -> u16 {
    8888
}

#[derive(Debug, Clone, Default, Deserialize)]
#[allow(dead_code)]
pub struct LcdPower {
    #[serde(default)]
    pub screensaver_enabled: bool,
    #[serde(default)]
    pub screensaver_seconds: u32,
    #[serde(default)]
    pub sleep_enabled: bool,
    #[serde(default)]
    pub sleep_seconds: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClassConfig {
    #[serde(default)]
    pub shared: SharedClassConfig,
    #[serde(default)]
    pub specs: BTreeMap<String, SpecConfig>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SharedClassConfig {
    #[serde(default)]
    pub combat_mode: String,
    #[serde(default)]
    pub nodes: BTreeMap<String, ColorNode>,
}

fn default_aoe_hotkey() -> String {
    "F7".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_ooc_exit_delay_ms() -> u64 {
    8000
}

/// 單一專精的 AoE 群怪模式設定（對齊 `python/aoe_mode.py`）
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct AoeModeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_aoe_hotkey")]
    pub hotkey: String,
    #[serde(default)]
    pub skill_priority: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_exit_on_ooc: bool,
    #[serde(default = "default_ooc_exit_delay_ms")]
    pub ooc_exit_delay_ms: u64,
}

impl Default for AoeModeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: default_aoe_hotkey(),
            skill_priority: Vec::new(),
            auto_exit_on_ooc: true,
            ooc_exit_delay_ms: default_ooc_exit_delay_ms(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SpecConfig {
    #[serde(default)]
    pub nodes: BTreeMap<String, ColorNode>,
    #[serde(default)]
    pub skill_priority: Vec<String>,
    #[serde(default)]
    pub aoe_mode: AoeModeConfig,
}

fn default_node_mode() -> String {
    "color".to_owned()
}

fn default_node_threshold() -> u16 {
    200
}

fn default_sample_mode() -> String {
    "single_pixel".to_owned()
}

fn default_match_ratio() -> f32 {
    0.30
}

fn default_coordinate_mode() -> String {
    "desktop_absolute".to_owned()
}

fn default_min_delay() -> u32 {
    25
}

fn default_max_delay() -> u32 {
    60
}

fn default_post_dispatch_cooldown_ms() -> u32 {
    400
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ColorNode {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default = "default_node_mode")]
    pub mode: String,
    #[serde(default)]
    pub r: u8,
    #[serde(default)]
    pub g: u8,
    #[serde(default)]
    pub b: u8,
    #[serde(default)]
    pub tolerance: u16,
    #[serde(default = "default_node_threshold")]
    pub threshold: u16,
    #[serde(default = "default_sample_mode")]
    pub sample_mode: String,
    #[serde(default = "default_match_ratio")]
    pub match_ratio: f32,
    #[serde(default = "default_coordinate_mode")]
    pub coordinate_mode: String,
    #[serde(default = "default_min_delay")]
    pub min_delay: u32,
    #[serde(default = "default_max_delay")]
    pub max_delay: u32,
    #[serde(default = "default_post_dispatch_cooldown_ms")]
    pub post_dispatch_cooldown_ms: u32,
    #[serde(default)]
    pub command: Option<NodeCommand>,
}

impl Default for ColorNode {
    fn default() -> Self {
        Self {
            enabled: false,
            x: 0,
            y: 0,
            mode: default_node_mode(),
            r: 0,
            g: 0,
            b: 0,
            tolerance: 25,
            threshold: default_node_threshold(),
            sample_mode: default_sample_mode(),
            match_ratio: default_match_ratio(),
            coordinate_mode: default_coordinate_mode(),
            min_delay: default_min_delay(),
            max_delay: default_max_delay(),
            post_dispatch_cooldown_ms: default_post_dispatch_cooldown_ms(),
            command: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NodeCommand {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub key: String,
}

/// 整理給 UI 顯示的目前設定檔摘要
#[derive(Debug, Clone)]
pub struct ProfileSummary {
    pub profile_name: String,
    pub selected_class: String,
    pub selected_spec: String,
    pub combat_mode: String,
    pub udp_host: String,
    pub udp_port: u16,
    pub enabled_shared_nodes: usize,
    pub enabled_skill_nodes: usize,
    pub skill_priority: Vec<String>,
    pub aoe_mode: AoeModeConfig,
    pub active_nodes: Vec<(String, ColorNode)>,
}

/// 載入結果（保留實際來源路徑與可能的錯誤訊息）
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub source_path: Option<PathBuf>,
    pub doc: Option<AppConfigDoc>,
    pub error: Option<String>,
}

/// 推算目前專案根目錄（`rust-app/` 的上一層），並支援回退至同層 `esp32-python-controller/`。
pub fn candidate_repo_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.is_dir() && !roots.iter().any(|existing| existing == &p) {
            roots.push(p);
        }
    };

    if let Ok(exe) = std::env::current_exe() {
        // target/release/esp32-rust-controller.exe -> 往上三層是 rust-app，四層是 worktree 根目錄
        for ancestor in exe.ancestors().take(6) {
            if ancestor.join("python").is_dir() || ancestor.join("wow-addon").is_dir() {
                push_unique(ancestor.to_path_buf());
                if let Some(parent) = ancestor.parent() {
                    let sibling = parent.join("esp32-python-controller");
                    push_unique(sibling);
                }
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(4) {
            if ancestor.join("python").is_dir() || ancestor.join("wow-addon").is_dir() {
                push_unique(ancestor.to_path_buf());
                if let Some(parent) = ancestor.parent() {
                    let sibling = parent.join("esp32-python-controller");
                    push_unique(sibling);
                }
            }
        }
    }

    // 預設開發路徑保底
    push_unique(PathBuf::from(r"c:\esp\projects\esp32-python-controller"));
    roots
}

/// 尋找實際存在的 `python/config.json`（優先目前工作區，其次同層 `esp32-python-controller`）。
pub fn find_config_path() -> Option<PathBuf> {
    for root in candidate_repo_roots() {
        let candidate = root.join("python").join("config.json");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 從指定路徑唯讀載入並驗證 `config.json`。
pub fn load_from_path(path: &Path) -> Result<AppConfigDoc, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("無法讀取設定檔 {}：{}", path.display(), err))?;
    let doc: AppConfigDoc = serde_json::from_str(&raw)
        .map_err(|err| format!("解析 config.json 格式失敗：{}", err))?;
    if doc.profiles.is_empty() {
        return Err("config.json 內沒有任何 profile 資料".to_owned());
    }
    for (name, prof) in &doc.profiles {
        if prof.global.udp_endpoint.port == 0 {
            return Err(format!("設定檔「{}」的 UDP 埠號不可為 0", name));
        }
    }
    Ok(doc)
}

/// 自動搜尋並載入現有 `python/config.json`。
pub fn load_default_config() -> LoadedConfig {
    let Some(path) = find_config_path() else {
        return LoadedConfig {
            source_path: None,
            doc: None,
            error: Some("找不到 python/config.json（請確認已存在於專案或同層 esp32-python-controller 目錄）".to_owned()),
        };
    };
    match load_from_path(&path) {
        Ok(doc) => LoadedConfig {
            source_path: Some(path),
            doc: Some(doc),
            error: None,
        },
        Err(err) => LoadedConfig {
            source_path: Some(path),
            doc: None,
            error: Some(err),
        },
    }
}

impl AppConfigDoc {
    /// 取得所有角色設定檔名稱清單。
    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }

    /// 取得指定名稱（若為空則用 `last_used`）的設定檔摘要。
    pub fn summarize_profile(&self, requested: &str) -> Option<ProfileSummary> {
        let key = if !requested.is_empty() && self.profiles.contains_key(requested) {
            requested
        } else if self.profiles.contains_key(&self.last_used) {
            self.last_used.as_str()
        } else {
            self.profiles.keys().next()?.as_str()
        };
        let prof = self.profiles.get(key)?;

        let mut combat_mode = String::from("auto");
        let mut enabled_shared = 0usize;
        let mut enabled_skills = 0usize;
        let mut skill_priority = Vec::new();
        let mut aoe_mode = AoeModeConfig::default();
        let mut active_nodes = Vec::new();

        if let Some(cls) = prof.classes.get(&prof.selected_class) {
            if !cls.shared.combat_mode.is_empty() {
                combat_mode = cls.shared.combat_mode.clone();
            }
            for (name, node) in &cls.shared.nodes {
                if node.enabled {
                    enabled_shared += 1;
                    active_nodes.push((name.clone(), node.clone()));
                }
            }
            if let Some(spec) = cls.specs.get(&prof.selected_spec) {
                skill_priority = spec.skill_priority.clone();
                aoe_mode = spec.aoe_mode.clone();
                for (name, node) in &spec.nodes {
                    if node.enabled {
                        enabled_skills += 1;
                        active_nodes.push((name.clone(), node.clone()));
                    }
                }
            }
        }

        Some(ProfileSummary {
            profile_name: key.to_owned(),
            selected_class: prof.selected_class.clone(),
            selected_spec: prof.selected_spec.clone(),
            combat_mode,
            udp_host: prof.global.udp_endpoint.host.clone(),
            udp_port: prof.global.udp_endpoint.port,
            enabled_shared_nodes: enabled_shared,
            enabled_skill_nodes: enabled_skills,
            skill_priority,
            aoe_mode,
            active_nodes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_config_and_summarize() {
        let sample = r#"{
            "last_used": "測試角色",
            "schema_version": 4,
            "profiles": {
                "測試角色": {
                    "selected_class": "hunter",
                    "selected_spec": "beast_mastery",
                    "global": {
                        "udp_endpoint": { "host": "192.168.31.118", "port": 8888 }
                    },
                    "classes": {
                        "hunter": {
                            "shared": {
                                "combat_mode": "manual_first_hit",
                                "nodes": {
                                    "Node_Target": { "enabled": true, "x": 80, "y": 166, "mode": "color", "r": 255, "g": 255, "b": 255, "tolerance": 25 }
                                }
                            },
                            "specs": {
                                "beast_mastery": {
                                    "skill_priority": ["Skill_1", "Skill_2"],
                                    "nodes": {
                                        "Skill_1": { "enabled": true, "x": 24, "y": 194, "mode": "color", "r": 0, "g": 255, "b": 0, "tolerance": 25, "command": { "action": "tap", "key": "1" } },
                                        "Skill_2": { "enabled": false, "x": 52, "y": 194 }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }"#;
        let doc: AppConfigDoc = serde_json::from_str(sample).expect("應可正常解析測試 JSON");
        let summary = doc.summarize_profile("").expect("應可取得預設設定檔摘要");
        assert_eq!(summary.profile_name, "測試角色");
        assert_eq!(summary.udp_host, "192.168.31.118");
        assert_eq!(summary.udp_port, 8888);
        assert_eq!(summary.combat_mode, "manual_first_hit");
        assert_eq!(summary.enabled_shared_nodes, 1);
        assert_eq!(summary.enabled_skill_nodes, 1);
        assert_eq!(summary.active_nodes.len(), 2);
    }

    #[test]
    fn reject_invalid_json_file() {
        let tmp = std::env::temp_dir().join("esp32_rust_test_bad_config.json");
        std::fs::write(&tmp, "{ bad json").expect("寫入暫存檔失敗");
        let res = load_from_path(&tmp);
        let _ = std::fs::remove_file(&tmp);
        assert!(res.is_err());
    }
}
