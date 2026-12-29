//! 唯讀解析既有的 `python/config.json`（與 Python 版 schema v4 完全相容）。
//!
//! 職責單一：只負責安全尋找、讀取與驗證設定檔，不修改原檔，避免干擾運作中的 Python 主控台。

use crate::combat_tactics::{
    BossPriorityConfig, DispelGuardConfig, HunterMarkConfig, PriorityBoostRule, ReflexGuardConfig,
};
use crate::party_healer::{PartyScannerConfig, PartySupportConfig};
use crate::profession::ProfessionAssistConfig;
use crate::safety_guards::{CastGuardConfig, HeartbeatGuardConfig, IdentityGuardConfig};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
    pub cast_guard: CastGuardConfig,
    #[serde(default)]
    pub lcd_display: LcdDisplayConfig,
    #[serde(default)]
    pub boss_priority: Option<BossPriorityConfig>,
    #[serde(default)]
    pub reflex_guard: Option<ReflexGuardConfig>,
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
    #[serde(default)]
    pub heartbeat_guard: HeartbeatGuardConfig,
    #[serde(default)]
    pub identity_guard: IdentityGuardConfig,
    #[serde(default)]
    pub boss_priority: Option<BossPriorityConfig>,
    #[serde(default)]
    pub reflex_guard: Option<ReflexGuardConfig>,
    #[serde(default)]
    pub party_scanner: PartyScannerConfig,
    #[serde(default)]
    pub profession_assist: ProfessionAssistConfig,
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

/// LCD 電源設定（Python `gui.load_lcd_power_config`：缺欄位時用 開/60 秒、開/300 秒）
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LcdPower {
    pub screensaver_enabled: bool,
    pub screensaver_seconds: u32,
    pub sleep_enabled: bool,
    pub sleep_seconds: u32,
}

impl Default for LcdPower {
    fn default() -> Self {
        Self { screensaver_enabled: true, screensaver_seconds: 60, sleep_enabled: true, sleep_seconds: 300 }
    }
}

impl LcdPower {
    /// 對齊 Python `send_lcd_power_config` 的 `lcd_config` 指令（秒數限制 5～86400）
    pub fn to_udp_command(&self) -> serde_json::Value {
        serde_json::json!({
            "action": "lcd_config",
            "screensaver_enabled": self.screensaver_enabled,
            "screensaver_seconds": self.screensaver_seconds.clamp(5, 86400),
            "sleep_enabled": self.sleep_enabled,
            "sleep_seconds": self.sleep_seconds.clamp(5, 86400),
        })
    }
}

/// ESP32 LCD 完整顯示樣式與戰後戰鬥資訊設定（與 Python `lcd_settings.py` 的 `lcd_display` 欄位完全相容）
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LcdDisplayConfig {
    pub title_text: String,
    pub key_prefix: String,
    pub icon: String,
    pub bg_color: String,
    pub st_header_color: String,
    pub aoe_header_color: String,
    pub pause_header_color: String,
    pub key_color: String,
    pub stat_color: String,
    pub icon_color: String,
    pub header_scale: u8,
    pub key_scale: u8,
    pub show_rate: bool,
    pub show_counts: bool,
    pub show_footer: bool,
    pub key_history: bool,
    pub keep_combat: bool,
    pub key_blink: bool,
    pub show_dps: bool,
    pub dps_slot_1: String,
    pub dps_slot_2: String,
    pub dps_slot_3: String,
    pub dps_slot_4: String,
    pub summary_duration_s: u32,
    pub summary_delay_s: u32,
    pub show_skill_summary: bool,
    pub skill_summary_mode: String,
}

impl Default for LcdDisplayConfig {
    fn default() -> Self {
        Self {
            title_text: String::new(),
            key_prefix: "KEY:".to_owned(),
            icon: "dagger".to_owned(),
            bg_color: "#0A0D14".to_owned(),
            st_header_color: "#1E3A8A".to_owned(),
            aoe_header_color: "#D97706".to_owned(),
            pause_header_color: "#4B5563".to_owned(),
            key_color: "#FACC15".to_owned(),
            stat_color: "#38BDF8".to_owned(),
            icon_color: "#F59E0B".to_owned(),
            header_scale: 2,
            key_scale: 0,
            show_rate: true,
            show_counts: true,
            show_footer: true,
            key_history: true,
            keep_combat: true,
            key_blink: true,
            show_dps: true,
            dps_slot_1: "dps".to_owned(),
            dps_slot_2: "total".to_owned(),
            dps_slot_3: "crit_pct".to_owned(),
            dps_slot_4: "in_dodge".to_owned(),
            summary_duration_s: 6,
            summary_delay_s: 1,
            show_skill_summary: true,
            skill_summary_mode: "count_dmg".to_owned(),
        }
    }
}

fn sanitize_lcd_ascii(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| *c >= ' ' && *c <= '~')
        .collect::<String>()
        .trim()
        .chars()
        .take(max_len)
        .collect()
}

fn sanitize_hex_color(raw: &str, fallback: &str) -> String {
    let s = raw.trim().to_ascii_uppercase();
    let bytes = s.as_bytes();
    if bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
    {
        s
    } else {
        fallback.to_owned()
    }
}

impl LcdDisplayConfig {
    /// 正規化所有欄位至合法範圍，確保不合法字元不會送入 ESP32 或設定檔
    pub fn normalized(&self) -> Self {
        let def = Self::default();
        let norm_slot = |s: &str, fallback: &str| -> String {
            match s.trim() {
                "none" | "dps" | "total" | "crit_pct" | "in_dodge" | "in_parry" | "in_block"
                | "interrupts" | "out_miss" => s.trim().to_owned(),
                _ => fallback.to_owned(),
            }
        };
        let icon = match self.icon.trim() {
            "none" | "dagger" | "swords" | "shield" | "flame" | "skull" | "star" | "fish" => {
                self.icon.trim().to_owned()
            }
            _ => def.icon,
        };
        let key_scale = match self.key_scale {
            0 | 2 | 3 | 4 => self.key_scale,
            _ => 0,
        };
        let mode = match self.skill_summary_mode.trim() {
            "off" | "count_dmg" | "count" | "dmg" => self.skill_summary_mode.trim().to_owned(),
            _ => "count_dmg".to_owned(),
        };
        let show_skill_summary = self.show_skill_summary && mode != "off";
        Self {
            title_text: sanitize_lcd_ascii(&self.title_text, 15),
            key_prefix: sanitize_lcd_ascii(&self.key_prefix, 8),
            icon,
            bg_color: sanitize_hex_color(&self.bg_color, &def.bg_color),
            st_header_color: sanitize_hex_color(&self.st_header_color, &def.st_header_color),
            aoe_header_color: sanitize_hex_color(&self.aoe_header_color, &def.aoe_header_color),
            pause_header_color: sanitize_hex_color(
                &self.pause_header_color,
                &def.pause_header_color,
            ),
            key_color: sanitize_hex_color(&self.key_color, &def.key_color),
            stat_color: sanitize_hex_color(&self.stat_color, &def.stat_color),
            icon_color: sanitize_hex_color(&self.icon_color, &def.icon_color),
            header_scale: self.header_scale.clamp(1, 3),
            key_scale,
            show_rate: self.show_rate,
            show_counts: self.show_counts,
            show_footer: self.show_footer,
            key_history: self.key_history,
            keep_combat: self.keep_combat,
            key_blink: self.key_blink,
            show_dps: self.show_dps,
            dps_slot_1: norm_slot(&self.dps_slot_1, "dps"),
            dps_slot_2: norm_slot(&self.dps_slot_2, "total"),
            dps_slot_3: norm_slot(&self.dps_slot_3, "crit_pct"),
            dps_slot_4: norm_slot(&self.dps_slot_4, "in_dodge"),
            summary_duration_s: self.summary_duration_s.clamp(1, 30),
            summary_delay_s: self.summary_delay_s.clamp(0, 10),
            show_skill_summary,
            skill_summary_mode: mode,
        }
    }

    pub fn slots(&self) -> [&str; 4] {
        [
            self.dps_slot_1.as_str(),
            self.dps_slot_2.as_str(),
            self.dps_slot_3.as_str(),
            self.dps_slot_4.as_str(),
        ]
    }

    /// 是否啟用戰後 LCD 戰鬥結算（開關開啟且至少有 1 格非「不顯示」）
    pub fn is_summary_enabled(&self) -> bool {
        self.show_dps && self.slots().iter().any(|s| *s != "none")
    }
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
    #[serde(flatten)]
    pub hunter_mark: HunterMarkConfig,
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
fn default_auto_enter_ms() -> u64 {
    500
}
fn default_auto_exit_ms() -> u64 {
    3000
}
fn default_auto_coord() -> i32 {
    -1
}
fn default_auto_b() -> u8 {
    255
}
fn default_auto_tol() -> u16 {
    40
}
fn default_tab_key() -> String {
    "f11".to_owned()
}
fn default_tab_delay_ms() -> u64 {
    220
}
fn default_tab_retry_ms() -> u64 {
    450
}
fn default_tab_max_attempts() -> u32 {
    4
}
fn default_overlay_y() -> i32 {
    90
}
fn default_auto_min_enemies() -> u32 {
    3
}

/// 單一專精的 AoE 群怪模式設定（對齊 `python/aoe_mode.py`，含 Phase 14 自動判別群怪欄位）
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
    #[serde(default)]
    pub auto_detect: bool,
    #[serde(default = "default_auto_enter_ms")]
    pub auto_enter_ms: u64,
    #[serde(default = "default_auto_exit_ms")]
    pub auto_exit_ms: u64,
    #[serde(default = "default_auto_coord")]
    pub auto_x: i32,
    #[serde(default = "default_auto_coord")]
    pub auto_y: i32,
    #[serde(default)]
    pub auto_r: u8,
    #[serde(default)]
    pub auto_g: u8,
    #[serde(default = "default_auto_b")]
    pub auto_b: u8,
    #[serde(default = "default_auto_tol")]
    pub auto_tolerance: u16,
    /// 戰鬥中目標死亡／消失時自動送換目標鍵（Python aoe_mode auto_tab）
    #[serde(default = "default_true")]
    pub auto_tab: bool,
    #[serde(default = "default_tab_key")]
    pub tab_key: String,
    #[serde(default = "default_tab_delay_ms")]
    pub tab_delay_ms: u64,
    #[serde(default = "default_tab_retry_ms")]
    pub tab_retry_ms: u64,
    #[serde(default = "default_tab_max_attempts")]
    pub tab_max_attempts: u32,
    /// 螢幕大字提示浮層（x < 0 表示水平置中）
    #[serde(default = "default_true")]
    pub overlay_enabled: bool,
    #[serde(default = "default_auto_coord")]
    pub overlay_x: i32,
    #[serde(default = "default_overlay_y")]
    pub overlay_y: i32,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_auto_min_enemies")]
    pub auto_min_enemies: u32,
}

impl Default for AoeModeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: default_aoe_hotkey(),
            skill_priority: Vec::new(),
            auto_exit_on_ooc: true,
            ooc_exit_delay_ms: default_ooc_exit_delay_ms(),
            auto_detect: false,
            auto_enter_ms: default_auto_enter_ms(),
            auto_exit_ms: default_auto_exit_ms(),
            auto_x: default_auto_coord(),
            auto_y: default_auto_coord(),
            auto_r: 0,
            auto_g: 0,
            auto_b: default_auto_b(),
            auto_tolerance: default_auto_tol(),
            auto_tab: true,
            tab_key: default_tab_key(),
            tab_delay_ms: default_tab_delay_ms(),
            tab_retry_ms: default_tab_retry_ms(),
            tab_max_attempts: default_tab_max_attempts(),
            overlay_enabled: true,
            overlay_x: default_auto_coord(),
            overlay_y: default_overlay_y(),
            sound_enabled: true,
            auto_min_enemies: default_auto_min_enemies(),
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
    #[serde(default)]
    pub dispel_guard: DispelGuardConfig,
    #[serde(default)]
    pub priority_boosts: Vec<PriorityBoostRule>,
    #[serde(default)]
    pub party_support: PartySupportConfig,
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
    pub heartbeat_guard: HeartbeatGuardConfig,
    pub identity_guard: IdentityGuardConfig,
    pub cast_guard: CastGuardConfig,
    pub reflex_guard: ReflexGuardConfig,
    pub dispel_guard: DispelGuardConfig,
    pub boss_priority: BossPriorityConfig,
    pub priority_boosts: Vec<PriorityBoostRule>,
    pub hunter_mark: HunterMarkConfig,
    pub party_scanner: PartyScannerConfig,
    pub party_support: PartySupportConfig,
    pub profession_assist: ProfessionAssistConfig,
    pub lcd_display: LcdDisplayConfig,
    pub lcd_power: LcdPower,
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

    /// 目前角色、職業、專精的全部節點（含未啟用）：(名稱, 節點, 是否為職業共用節點)
    pub fn all_nodes(&self, requested: &str) -> Vec<(String, ColorNode, bool)> {
        let key = if !requested.is_empty() && self.profiles.contains_key(requested) {
            requested
        } else if self.profiles.contains_key(&self.last_used) {
            self.last_used.as_str()
        } else {
            match self.profiles.keys().next() {
                Some(k) => k.as_str(),
                None => return Vec::new(),
            }
        };
        let Some(prof) = self.profiles.get(key) else { return Vec::new() };
        let Some(cls) = prof.classes.get(&prof.selected_class) else { return Vec::new() };
        let mut out: Vec<(String, ColorNode, bool)> =
            cls.shared.nodes.iter().map(|(n, v)| (n.clone(), v.clone(), true)).collect();
        if let Some(spec) = cls.specs.get(&prof.selected_spec) {
            out.extend(spec.nodes.iter().map(|(n, v)| (n.clone(), v.clone(), false)));
        }
        out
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
        let mut dispel_guard = DispelGuardConfig::default();
        let mut priority_boosts = Vec::new();
        let mut hunter_mark = HunterMarkConfig::default();
        let mut party_support = PartySupportConfig::default();
        let mut active_nodes = Vec::new();

        if let Some(cls) = prof.classes.get(&prof.selected_class) {
            if !cls.shared.combat_mode.is_empty() {
                combat_mode = cls.shared.combat_mode.clone();
            }
            hunter_mark = cls.shared.hunter_mark.clone();
            // 與 Python spec_data.materialize 相同：非獵人一律關閉獵人印記
            if prof.selected_class != "hunter" {
                hunter_mark.hunter_mark_mode = "off".to_owned();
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
                dispel_guard = spec.dispel_guard.clone();
                priority_boosts = spec.priority_boosts.clone();
                party_support = spec.party_support.clone();
                for (name, node) in &spec.nodes {
                    if node.enabled {
                        enabled_skills += 1;
                        active_nodes.push((name.clone(), node.clone()));
                    }
                }
            }
        }

        let boss_priority = prof
            .global
            .boss_priority
            .clone()
            .or_else(|| prof.boss_priority.clone())
            .unwrap_or_default();
        let reflex_guard = prof
            .global
            .reflex_guard
            .clone()
            .or_else(|| prof.reflex_guard.clone())
            .unwrap_or_default();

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
            heartbeat_guard: prof.global.heartbeat_guard.clone(),
            identity_guard: prof.global.identity_guard.clone(),
            cast_guard: prof.cast_guard.clone(),
            reflex_guard,
            dispel_guard,
            boss_priority,
            priority_boosts,
            hunter_mark,
            party_scanner: prof.global.party_scanner.clone(),
            party_support,
            profession_assist: prof.global.profession_assist.clone(),
            lcd_display: prof.lcd_display.normalized(),
            lcd_power: prof.global.lcd_power.clone(),
            active_nodes,
        })
    }
}

/// 單一節點的局部無損修補規格（僅更新指定欄位，保留 Python 專屬欄位）
#[derive(Debug, Clone)]
pub struct NodePatch {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub rgb: Option<(u8, u8, u8)>,
    pub enabled: Option<bool>,
}

/// 原子替換目標檔案（Windows 採用 `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)`）
pub(crate) fn atomic_replace_file(src_tmp: &Path, dst: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let mut src_w: Vec<u16> = src_tmp.as_os_str().encode_wide().collect();
        src_w.push(0);
        let mut dst_w: Vec<u16> = dst.as_os_str().encode_wide().collect();
        dst_w.push(0);
        unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
            .map_err(|e| format!("原子替換檔案失敗：{}", e))
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(src_tmp, dst).map_err(|e| format!("原子替換檔案失敗：{}", e))
    }
}

/// 無損修補並安全儲存 `python/config.json`：
/// 1. 讀取完整 JSON DOM（100% 保留所有未知／Python 專屬欄位）
/// 2. 強制先建立備份至 `backup_dir`（備份失敗立即中止）
/// 3. 精準更新指定 Profile 對應節點的座標／RGB／啟用狀態
/// 4. 寫入暫存檔並 `sync_all()` 後原子替換
pub fn save_node_patches_safely(
    config_path: &Path,
    backup_dir: &Path,
    profile_name: &str,
    patches: &[NodePatch],
) -> Result<(PathBuf, usize), String> {
    let fields: Vec<(String, serde_json::Map<String, Value>)> = patches
        .iter()
        .map(|p| {
            let mut m = serde_json::Map::new();
            m.insert("x".to_owned(), json!(p.x));
            m.insert("y".to_owned(), json!(p.y));
            if let Some((r, g, b)) = p.rgb {
                m.insert("r".to_owned(), json!(r));
                m.insert("g".to_owned(), json!(g));
                m.insert("b".to_owned(), json!(b));
            }
            if let Some(en) = p.enabled {
                m.insert("enabled".to_owned(), json!(en));
            }
            (p.name.clone(), m)
        })
        .collect();
    save_node_fields_safely(config_path, backup_dir, profile_name, &fields)
}

/// 無損修改指定節點的任意欄位（座標、顏色、開關、按鍵 command、容差…），寫入前自動備份
pub fn save_node_fields_safely(
    config_path: &Path,
    backup_dir: &Path,
    profile_name: &str,
    patches: &[(String, serde_json::Map<String, Value>)],
) -> Result<(PathBuf, usize), String> {
    if patches.is_empty() {
        return Err("沒有任何需要寫入的節點變更".to_owned());
    }
    let raw = std::fs::read_to_string(config_path)
        .map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let mut root: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析設定檔 JSON 失敗：{}", e))?;

    if root.get("schema_version").and_then(|v| v.as_u64()) != Some(4) {
        return Err("僅支援安全寫入 schema_version = 4 的設定檔".to_owned());
    }

    // 寫入前強制先建立備份；若備份失敗絕不修改原檔
    let backup_path = crate::hardware::create_safe_config_backup(config_path, backup_dir)?;

    let prof_obj = root
        .get_mut("profiles")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(profile_name))
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| format!("設定檔中找不到角色「{}」", profile_name))?;

    let selected_class = prof_obj
        .get("selected_class")
        .and_then(|v| v.as_str())
        .ok_or("角色設定缺少 selected_class")?
        .to_owned();
    let selected_spec = prof_obj
        .get("selected_spec")
        .and_then(|v| v.as_str())
        .ok_or("角色設定缺少 selected_spec")?
        .to_owned();

    let cls_obj = prof_obj
        .get_mut("classes")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(&selected_class))
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| format!("找不到職業設定「{}」", selected_class))?;

    let mut updated = 0usize;
    for (name, fields) in patches {
        // 名稱在職業共用節點裡就改共用的，否則改專精節點
        let is_shared = cls_obj
            .get("shared")
            .and_then(|v| v.get("nodes"))
            .and_then(|v| v.get(name))
            .is_some()
            || matches!(name.as_str(), "Node_Target" | "Node_Combat" | "Node_Mark");
        let target_nodes = if is_shared {
            cls_obj
                .get_mut("shared")
                .and_then(|v| v.as_object_mut())
                .and_then(|m| m.get_mut("nodes"))
                .and_then(|v| v.as_object_mut())
        } else {
            cls_obj
                .get_mut("specs")
                .and_then(|v| v.as_object_mut())
                .and_then(|m| m.get_mut(&selected_spec))
                .and_then(|v| v.as_object_mut())
                .and_then(|m| m.get_mut("nodes"))
                .and_then(|v| v.as_object_mut())
        };

        let Some(nodes_map) = target_nodes else {
            continue;
        };

        if let Some(node_val) = nodes_map.get_mut(name).and_then(|v| v.as_object_mut()) {
            for (k, v) in fields {
                node_val.insert(k.clone(), v.clone());
            }
            updated += 1;
        }
    }

    if updated == 0 {
        return Err("目標角色中找不到對應的節點名稱，未修改設定檔".to_owned());
    }

    let formatted = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("序列化更新後 JSON 失敗：{}", e))?;

    let parent = config_path.parent().ok_or("無效的設定檔路徑")?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!("config.rust-save-{}.tmp", ts));

    {
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("建立暫存檔失敗：{}", e))?;
        f.write_all(formatted.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("寫入暫存檔失敗：{}", e))?;
    }

    if let Err(err) = atomic_replace_file(&tmp_path, config_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok((backup_path, updated))
}

/// 實戰安全防護、進階戰術與小隊補師的無損局部修補規格（Phase 11 + Phase 12 場景／專業輔助）
#[derive(Debug, Clone)]
pub struct RuntimeSettingsPatch {
    pub combat_mode: Option<String>,
    pub aoe_ooc_exit_delay_ms: Option<u64>,
    /// 第一排技能順序（None = 不改）
    pub skill_priority: Option<Vec<String>>,
    /// 完整 AoE 設定（None = 不改；有 aoe_ooc_exit_delay_ms 時以它覆寫脫戰延遲）
    pub aoe_mode: Option<AoeModeConfig>,
    pub heartbeat_guard: HeartbeatGuardConfig,
    pub identity_guard: IdentityGuardConfig,
    pub cast_guard: CastGuardConfig,
    pub reflex_guard: ReflexGuardConfig,
    pub dispel_guard: DispelGuardConfig,
    pub boss_priority: BossPriorityConfig,
    pub hunter_mark: HunterMarkConfig,
    pub party_scanner: PartyScannerConfig,
    pub party_support: PartySupportConfig,
    pub profession_assist: ProfessionAssistConfig,
}

impl RuntimeSettingsPatch {
    /// 儲存前一次驗證全部參數（包含按鍵衝突、範圍、ROI 格式），任一不合法即中止寫入
    pub fn validate(&self) -> Result<(), String> {
        if let Some(cm) = &self.combat_mode {
            if !matches!(cm.as_str(), "auto" | "manual_first_hit") {
                return Err(format!("無效的開戰模式：「{}」", cm));
            }
        }
        self.heartbeat_guard.validate()?;
        self.identity_guard.validate()?;
        self.cast_guard.validate()?;
        self.reflex_guard.validate()?;
        self.dispel_guard.validate()?;
        self.boss_priority.validate()?;
        self.hunter_mark.validate()?;
        let _ = self.party_scanner.validate()?;
        self.party_support.validate(&self.party_scanner)?;
        self.profession_assist.validate()?;
        if let Some(sp) = &self.skill_priority {
            crate::combat_settings::parse_skill_priority(&crate::combat_settings::format_aoe_priority(sp))?;
        }
        if let Some(a) = &self.aoe_mode {
            crate::combat_settings::validate_aoe(&mut a.clone())?;
        }
        Ok(())
    }
}

/// 確保父物件內存在指定名稱的 JSON Object 並回傳可變參照
fn ensure_object_mut<'a>(
    parent: &'a mut serde_json::Map<String, Value>,
    key: &str,
) -> &'a mut serde_json::Map<String, Value> {
    let entry = parent
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(serde_json::Map::new());
    }
    entry.as_object_mut().expect("已確保為 JSON Object")
}

/// 無損局部修補並安全儲存「安全防護／進階戰術／小隊補師」參數至 `python/config.json`：
/// 1. 嚴格驗證全部欄位與按鍵衝突
/// 2. 檢查 schema_version = 4 並強制先於 `backup_dir` 建立備份（失敗立即中止）
/// 3. 僅局部修補對應 JSON DOM 欄位（100% 保留所有 Python 專屬欄位）
/// 4. 寫入暫存檔並 `sync_all()` 後以 Windows `MoveFileExW` 原子替換
pub fn save_runtime_settings_safely(
    config_path: &Path,
    backup_dir: &Path,
    profile_name: &str,
    patch: &RuntimeSettingsPatch,
) -> Result<PathBuf, String> {
    patch.validate()?;
    // AoE 驗證會把熱鍵／換目標鍵／白名單轉成標準寫法，存檔用正規化後的版本
    let aoe_norm = match &patch.aoe_mode {
        Some(a) => {
            let mut a = a.clone();
            crate::combat_settings::validate_aoe(&mut a)?;
            Some(a)
        }
        None => None,
    };
    let skill_norm = match &patch.skill_priority {
        Some(sp) => Some(crate::combat_settings::parse_skill_priority(
            &crate::combat_settings::format_aoe_priority(sp),
        )?),
        None => None,
    };

    let raw = std::fs::read_to_string(config_path)
        .map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let mut root: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析設定檔 JSON 失敗：{}", e))?;

    if root.get("schema_version").and_then(|v| v.as_u64()) != Some(4) {
        return Err("僅支援安全寫入 schema_version = 4 的設定檔".to_owned());
    }

    // 寫入前強制先建立時間戳記備份；備份失敗絕不修改原檔
    let backup_path = crate::hardware::create_safe_config_backup(config_path, backup_dir)?;

    let prof_obj = root
        .get_mut("profiles")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(profile_name))
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| format!("設定檔中找不到角色「{}」", profile_name))?;

    let selected_class = prof_obj
        .get("selected_class")
        .and_then(|v| v.as_str())
        .ok_or("角色設定缺少 selected_class")?
        .to_owned();
    let selected_spec = prof_obj
        .get("selected_spec")
        .and_then(|v| v.as_str())
        .ok_or("角色設定缺少 selected_spec")?
        .to_owned();

    // 1. profile 層：cast_guard
    {
        let cg = ensure_object_mut(prof_obj, "cast_guard");
        cg.insert("enabled".to_owned(), json!(patch.cast_guard.enabled));
        cg.insert("x".to_owned(), json!(patch.cast_guard.x));
        cg.insert("y".to_owned(), json!(patch.cast_guard.y));
        cg.insert("mode".to_owned(), json!(patch.cast_guard.mode));
        cg.insert("threshold".to_owned(), json!(patch.cast_guard.threshold));
        cg.insert("r".to_owned(), json!(patch.cast_guard.r));
        cg.insert("g".to_owned(), json!(patch.cast_guard.g));
        cg.insert("b".to_owned(), json!(patch.cast_guard.b));
        cg.insert("tolerance".to_owned(), json!(patch.cast_guard.tolerance));
        cg.insert("allow_keys".to_owned(), json!(patch.cast_guard.allow_keys));
    }

    // 2. global 層：heartbeat_guard / identity_guard / boss_priority / reflex_guard / party_scanner
    {
        let global_obj = ensure_object_mut(prof_obj, "global");

        let hb = ensure_object_mut(global_obj, "heartbeat_guard");
        hb.insert("enabled".to_owned(), json!(patch.heartbeat_guard.enabled));
        hb.insert("x".to_owned(), json!(patch.heartbeat_guard.x));
        hb.insert("y".to_owned(), json!(patch.heartbeat_guard.y));
        hb.insert("tolerance".to_owned(), json!(patch.heartbeat_guard.tolerance));
        hb.insert("timeout_ms".to_owned(), json!(patch.heartbeat_guard.timeout_ms));

        let id = ensure_object_mut(global_obj, "identity_guard");
        id.insert("enabled".to_owned(), json!(patch.identity_guard.enabled));
        id.insert("x".to_owned(), json!(patch.identity_guard.x));
        id.insert("y".to_owned(), json!(patch.identity_guard.y));
        id.insert("tolerance".to_owned(), json!(patch.identity_guard.tolerance));
        id.insert("interval_ms".to_owned(), json!(patch.identity_guard.interval_ms));
        id.insert(
            "confirm_reads".to_owned(),
            json!(patch.identity_guard.confirm_reads),
        );

        let bp = ensure_object_mut(global_obj, "boss_priority");
        bp.insert("enabled".to_owned(), json!(patch.boss_priority.enabled));
        bp.insert("x".to_owned(), json!(patch.boss_priority.x));
        bp.insert("y".to_owned(), json!(patch.boss_priority.y));
        bp.insert("tolerance".to_owned(), json!(patch.boss_priority.tolerance));
        bp.insert("r".to_owned(), json!(patch.boss_priority.r));
        bp.insert("g".to_owned(), json!(patch.boss_priority.g));
        bp.insert("b".to_owned(), json!(patch.boss_priority.b));
        bp.insert("skill_priority".to_owned(), json!(patch.boss_priority.skill_priority));

        let rg = ensure_object_mut(global_obj, "reflex_guard");
        rg.insert(
            "lowhp_enabled".to_owned(),
            json!(patch.reflex_guard.lowhp_enabled),
        );
        rg.insert("lowhp_key".to_owned(), json!(patch.reflex_guard.lowhp_key));
        rg.insert(
            "lowhp_cooldown_ms".to_owned(),
            json!(patch.reflex_guard.lowhp_cooldown_ms),
        );
        rg.insert(
            "interrupt_enabled".to_owned(),
            json!(patch.reflex_guard.interrupt_enabled),
        );
        rg.insert(
            "interrupt_key".to_owned(),
            json!(patch.reflex_guard.interrupt_key),
        );
        rg.insert(
            "interrupt_cooldown_ms".to_owned(),
            json!(patch.reflex_guard.interrupt_cooldown_ms),
        );

        let ps = ensure_object_mut(global_obj, "party_scanner");
        ps.insert("roi".to_owned(), json!(patch.party_scanner.roi));
        ps.insert("header_px".to_owned(), json!(patch.party_scanner.header_px));
        ps.insert("target_keys".to_owned(), json!(patch.party_scanner.target_keys));
        ps.insert("roi_calibrated".to_owned(), json!(patch.party_scanner.roi_calibrated));

        let pa = ensure_object_mut(global_obj, "profession_assist");
        pa.insert("auto_loot".to_owned(), json!(patch.profession_assist.auto_loot));
        pa.insert("auto_skin".to_owned(), json!(patch.profession_assist.auto_skin));
        pa.insert(
            "interact_key".to_owned(),
            json!(patch.profession_assist.interact_key),
        );
        pa.insert("skin_key".to_owned(), json!(patch.profession_assist.skin_key));
        pa.insert(
            "loot_delay_ms".to_owned(),
            json!(patch.profession_assist.loot_delay_ms),
        );
        pa.insert(
            "skin_delay_ms".to_owned(),
            json!(patch.profession_assist.skin_delay_ms),
        );
        pa.insert(
            "skin_attempts".to_owned(),
            json!(patch.profession_assist.skin_attempts),
        );
    }

    // 3. classes[selected_class] 層：shared（開戰模式／獵人印記）與 specs[selected_spec]（優先驅散／小隊支援／AoE 脫戰延遲）
    {
        let cls_obj = prof_obj
            .get_mut("classes")
            .and_then(|v| v.as_object_mut())
            .and_then(|m| m.get_mut(&selected_class))
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| format!("找不到職業設定「{}」", selected_class))?;

        let shared_obj = ensure_object_mut(cls_obj, "shared");
        if let Some(cm) = &patch.combat_mode {
            shared_obj.insert("combat_mode".to_owned(), json!(cm));
        }
        shared_obj.insert(
            "hunter_mark_mode".to_owned(),
            json!(patch.hunter_mark.hunter_mark_mode),
        );
        shared_obj.insert(
            "hunter_mark_key".to_owned(),
            json!(patch.hunter_mark.hunter_mark_key),
        );
        shared_obj.insert(
            "hunter_mark_retry_ms".to_owned(),
            json!(patch.hunter_mark.hunter_mark_retry_ms),
        );
        shared_obj.insert(
            "hunter_mark_max_attempts".to_owned(),
            json!(patch.hunter_mark.hunter_mark_max_attempts),
        );
        shared_obj.insert(
            "hunter_mark_detect_mode".to_owned(),
            json!(patch.hunter_mark.hunter_mark_detect_mode),
        );
        shared_obj.insert(
            "hunter_mark_icon_roi".to_owned(),
            json!(patch.hunter_mark.hunter_mark_icon_roi),
        );
        shared_obj.insert(
            "hunter_mark_icon_size".to_owned(),
            json!(patch.hunter_mark.hunter_mark_icon_size),
        );
        shared_obj.insert(
            "hunter_mark_icon_threshold".to_owned(),
            json!(patch.hunter_mark.hunter_mark_icon_threshold),
        );

        let spec_obj = cls_obj
            .get_mut("specs")
            .and_then(|v| v.as_object_mut())
            .and_then(|m| m.get_mut(&selected_spec))
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| format!("找不到專精設定「{}」", selected_spec))?;

        let dg = ensure_object_mut(spec_obj, "dispel_guard");
        dg.insert("enabled".to_owned(), json!(patch.dispel_guard.enabled));
        dg.insert("key".to_owned(), json!(patch.dispel_guard.key));
        dg.insert(
            "cooldown_ms".to_owned(),
            json!(patch.dispel_guard.cooldown_ms),
        );
        dg.insert("x".to_owned(), json!(patch.dispel_guard.x));
        dg.insert("y".to_owned(), json!(patch.dispel_guard.y));
        dg.insert("r".to_owned(), json!(patch.dispel_guard.r));
        dg.insert("g".to_owned(), json!(patch.dispel_guard.g));
        dg.insert("b".to_owned(), json!(patch.dispel_guard.b));

        let sup = ensure_object_mut(spec_obj, "party_support");
        sup.insert("enabled".to_owned(), json!(patch.party_support.enabled));
        sup.insert("strategy".to_owned(), json!(patch.party_support.strategy));
        sup.insert(
            "support_slot".to_owned(),
            json!(patch.party_support.support_slot),
        );
        sup.insert(
            "emergency_key".to_owned(),
            json!(patch.party_support.emergency_key),
        );
        sup.insert("heal_key".to_owned(), json!(patch.party_support.heal_key));
        sup.insert("aoe_key".to_owned(), json!(patch.party_support.aoe_key));
        sup.insert(
            "shield_key".to_owned(),
            json!(patch.party_support.shield_key),
        );
        sup.insert(
            "assist_key".to_owned(),
            json!(patch.party_support.assist_key),
        );
        sup.insert(
            "emergency_pct".to_owned(),
            json!(patch.party_support.emergency_pct),
        );
        sup.insert("heal_pct".to_owned(), json!(patch.party_support.heal_pct));
        sup.insert("aoe_pct".to_owned(), json!(patch.party_support.aoe_pct));
        sup.insert(
            "aoe_min_count".to_owned(),
            json!(patch.party_support.aoe_min_count),
        );

        if let Some(sp) = &skill_norm {
            spec_obj.insert("skill_priority".to_owned(), json!(sp));
        }
        if let Some(a) = &aoe_norm {
            crate::combat_settings::write_aoe(ensure_object_mut(spec_obj, "aoe_mode"), a);
        }
        if let Some(ooc_ms) = patch.aoe_ooc_exit_delay_ms {
            let aoe = ensure_object_mut(spec_obj, "aoe_mode");
            aoe.insert("ooc_exit_delay_ms".to_owned(), json!(ooc_ms));
        }
    }

    let formatted = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("序列化更新後 JSON 失敗：{}", e))?;

    let parent = config_path.parent().ok_or("無效的設定檔路徑")?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!("config.rust-settings-{}.tmp", ts));

    {
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("建立暫存檔失敗：{}", e))?;
        f.write_all(formatted.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("寫入暫存檔失敗：{}", e))?;
    }

    if let Err(err) = atomic_replace_file(&tmp_path, config_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(backup_path)
}

/// 無損局部修補並安全儲存「LCD 戰後戰鬥資訊設定 (`lcd_display`)」至 `python/config.json`：
/// 保留原本 `lcd_display` 中的主題配色與其他欄位，僅更新戰鬥結算相關設定。
pub fn save_lcd_display_safely(
    config_path: &Path,
    backup_dir: &Path,
    profile_name: &str,
    cfg: &LcdDisplayConfig,
) -> Result<PathBuf, String> {
    let norm = cfg.normalized();
    let raw = std::fs::read_to_string(config_path)
        .map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let mut root: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析設定檔 JSON 失敗：{}", e))?;

    if root.get("schema_version").and_then(|v| v.as_u64()) != Some(4) {
        return Err("僅支援安全寫入 schema_version = 4 的設定檔".to_owned());
    }

    let backup_path = crate::hardware::create_safe_config_backup(config_path, backup_dir)?;

    let prof_obj = root
        .get_mut("profiles")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(profile_name))
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| format!("設定檔中找不到角色「{}」", profile_name))?;

    let ld = ensure_object_mut(prof_obj, "lcd_display");
    ld.insert("title_text".to_owned(), json!(norm.title_text));
    ld.insert("key_prefix".to_owned(), json!(norm.key_prefix));
    ld.insert("icon".to_owned(), json!(norm.icon));
    ld.insert("bg_color".to_owned(), json!(norm.bg_color));
    ld.insert("st_header_color".to_owned(), json!(norm.st_header_color));
    ld.insert("aoe_header_color".to_owned(), json!(norm.aoe_header_color));
    ld.insert("pause_header_color".to_owned(), json!(norm.pause_header_color));
    ld.insert("key_color".to_owned(), json!(norm.key_color));
    ld.insert("stat_color".to_owned(), json!(norm.stat_color));
    ld.insert("icon_color".to_owned(), json!(norm.icon_color));
    ld.insert("header_scale".to_owned(), json!(norm.header_scale));
    ld.insert("key_scale".to_owned(), json!(norm.key_scale));
    ld.insert("show_rate".to_owned(), json!(norm.show_rate));
    ld.insert("show_counts".to_owned(), json!(norm.show_counts));
    ld.insert("show_footer".to_owned(), json!(norm.show_footer));
    ld.insert("key_history".to_owned(), json!(norm.key_history));
    ld.insert("keep_combat".to_owned(), json!(norm.keep_combat));
    ld.insert("key_blink".to_owned(), json!(norm.key_blink));
    ld.insert("show_dps".to_owned(), json!(norm.show_dps));
    ld.insert("dps_slot_1".to_owned(), json!(norm.dps_slot_1));
    ld.insert("dps_slot_2".to_owned(), json!(norm.dps_slot_2));
    ld.insert("dps_slot_3".to_owned(), json!(norm.dps_slot_3));
    ld.insert("dps_slot_4".to_owned(), json!(norm.dps_slot_4));
    ld.insert("summary_duration_s".to_owned(), json!(norm.summary_duration_s));
    ld.insert("summary_delay_s".to_owned(), json!(norm.summary_delay_s));
    ld.insert(
        "show_skill_summary".to_owned(),
        json!(norm.show_skill_summary),
    );
    ld.insert(
        "skill_summary_mode".to_owned(),
        json!(norm.skill_summary_mode),
    );

    let formatted = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("序列化更新後 JSON 失敗：{}", e))?;

    let parent = config_path.parent().ok_or("無效的設定檔路徑")?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!("config.rust-lcd-{}.tmp", ts));

    {
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("建立暫存檔失敗：{}", e))?;
        f.write_all(formatted.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("寫入暫存檔失敗：{}", e))?;
    }

    if let Err(err) = atomic_replace_file(&tmp_path, config_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(backup_path)
}

/// 無損局部修補並安全儲存「LCD 螢幕保護與自動休眠 (`global.lcd_power`)」至 `python/config.json`
pub fn save_lcd_power_safely(
    config_path: &Path,
    backup_dir: &Path,
    profile_name: &str,
    power: &LcdPower,
) -> Result<PathBuf, String> {
    let raw = std::fs::read_to_string(config_path)
        .map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let mut root: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析設定檔 JSON 失敗：{}", e))?;

    if root.get("schema_version").and_then(|v| v.as_u64()) != Some(4) {
        return Err("僅支援安全寫入 schema_version = 4 的設定檔".to_owned());
    }

    let backup_path = crate::hardware::create_safe_config_backup(config_path, backup_dir)?;

    let prof_obj = root
        .get_mut("profiles")
        .and_then(|v| v.as_object_mut())
        .and_then(|m| m.get_mut(profile_name))
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| format!("設定檔中找不到角色「{}」", profile_name))?;

    let global_obj = ensure_object_mut(prof_obj, "global");
    let lp = ensure_object_mut(global_obj, "lcd_power");
    lp.insert("screensaver_enabled".to_owned(), json!(power.screensaver_enabled));
    lp.insert(
        "screensaver_seconds".to_owned(),
        json!(power.screensaver_seconds.clamp(5, 86400)),
    );
    lp.insert("sleep_enabled".to_owned(), json!(power.sleep_enabled));
    lp.insert(
        "sleep_seconds".to_owned(),
        json!(power.sleep_seconds.clamp(5, 86400)),
    );

    let formatted = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("序列化更新後 JSON 失敗：{}", e))?;

    let parent = config_path.parent().ok_or("無效的設定檔路徑")?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!("config.rust-lcdpwr-{}.tmp", ts));

    {
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("建立暫存檔失敗：{}", e))?;
        f.write_all(formatted.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("寫入暫存檔失敗：{}", e))?;
    }

    if let Err(err) = atomic_replace_file(&tmp_path, config_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(backup_path)
}

/// Rust 主控台專屬個人介面偏好設定（獨立存於 `python/rust_ui_prefs.json`，絕不污染 `config.json`）
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct RustUiPrefs {
    pub require_wow_foreground: bool,
    pub combat_log_keep_files: usize,
    pub active_scene_id: String,
    pub mini_hud_open: bool,
    pub mini_hud_expanded: bool,
    pub cyd_mode: String,
    pub cyd_com_port: String,
    pub cyd_udp_host: String,
    pub cyd_udp_port: u16,
    pub cyd_usb_left: bool,
    pub cyd_brightness: u8,
    pub cyd_only_display: bool,
    /// CYD 實戰頁自訂資訊格（代碼清單，順序即顯示順序）
    pub cyd_tiles: Vec<String>,
    /// CYD 實戰頁是否顯示「單刷／副本／木樁」場景切換鈕（隱藏可多出一列資訊格）
    pub cyd_scene_buttons: bool,
    /// CYD 色階模式 0~3（以副螢幕回報為準）
    pub cyd_gamma: u8,
    /// CYD 閒置畫面：0=待機時鐘 1=動畫屏保 2=只調暗
    pub cyd_idle_screen: u8,
    /// 未戰鬥時「啟動」需長按 0.5 秒（防誤觸）
    pub cyd_longpress: bool,
    /// CYD 喇叭提示音（需接 P4 喇叭座）
    pub cyd_sound: bool,
    pub cyd_volume: u8,
    /// Wi-Fi UDP 配對碼（6 位數，USB 連線時自動取得）
    pub cyd_pair: String,
    /// 多機顯示：CYD 之外同時推送到 Android 手機副屏
    pub cyd_multi: bool,
    pub cyd_phones: Vec<crate::phone_panel::PhoneTarget>,
    /// 允許已配對手機遙控主控台（連線、輸出模式、釣魚與生活專業等）
    pub cyd_phone_control: bool,
    /// 啟動主控台時自動初始化 ESP32 UDP（實機模式）
    pub auto_udp: bool,
    /// 把電腦畫面送到 S31 的 7 吋螢幕
    pub side_screen: bool,
    /// S31 副屏速度優先（不做抖色）
    pub side_screen_fast: bool,
    /// 走 USB 時用高畫質壓縮
    pub side_screen_high: bool,
    /// 點 S31 螢幕等於在電腦上觸控
    pub side_screen_touch: bool,
    /// 電腦聲音從 S31 喇叭播出
    pub side_screen_sound: bool,
    pub side_screen_volume: u8,
    /// S31 副屏傳輸：auto（USB 優先）、usb、wifi
    pub side_screen_link: String,
    /// 副屏直立時 S31 的右邊朝下（false＝左邊朝下）
    pub side_screen_right_down: bool,
    /// S31 切進遊戲模式時，把副屏上的視窗搬回主螢幕
    pub side_bring_back: bool,
    /// 按鍵、釣魚用 S31 七吋板（false＝主按鍵器 S3，IP 照設定檔）
    pub board_s31: bool,
    /// 上次找到的 S31 位址
    pub s31_host: String,
    /// 魔獸開著時 S31 自動切遊戲模式，關掉切回副屏
    pub s31_auto_mode: bool,
    /// 遊戲裡點任務時，在 S31 顯示任務攻略
    pub quest_guide: bool,
    /// 升級、裝備快壞、背包快滿時 S31 自己跳出提醒
    pub s31_remind: bool,
    /// 打完一場時，S31 的戰鬥畫面換成戰後報告
    pub s31_report: bool,
    /// 魔獸開著、沒在戰鬥時，S31 顯示總覽
    pub s31_home: bool,
    /// 進副本時 S31 自己顯示首領攻略
    pub s31_boss: bool,
    /// 自動顯示的細部：多久、留多久、哪些事
    pub s31_auto: crate::s31_auto::Auto,
    /// S31 控制台「快捷」頁上的項目，照順序
    pub s31_quick: Vec<String>,
    /// 功能目錄裡看過的項目
    pub s31_seen: Vec<String>,
    /// 今日目標、畫面風格、新手教學學到哪裡
    pub s31_more: crate::s31_more::More,
    /// S31 主頁上的 6 位數配對碼
    pub s31_code: String,
    /// 滑鼠從螢幕哪一邊移到 S31：off／left／right／top／bottom
    pub s31_mouse: String,
}

impl Default for RustUiPrefs {
    fn default() -> Self {
        Self {
            require_wow_foreground: false,
            combat_log_keep_files: 50,
            active_scene_id: String::new(),
            mini_hud_open: false,
            mini_hud_expanded: true,
            cyd_mode: "off".to_owned(),
            cyd_com_port: String::new(),
            cyd_udp_host: String::new(),
            cyd_udp_port: 8889,
            cyd_usb_left: true,
            cyd_brightness: 85,
            cyd_only_display: false,
            cyd_tiles: crate::cyd_panel::default_cyd_tile_ids(),
            cyd_scene_buttons: true,
            cyd_gamma: 0,
            cyd_idle_screen: 0,
            cyd_longpress: true,
            cyd_sound: true,
            cyd_volume: 50,
            cyd_pair: String::new(),
            cyd_multi: false,
            cyd_phones: Vec::new(),
            cyd_phone_control: true,
            auto_udp: false,
            side_screen: false,
            side_screen_fast: false,
            side_screen_high: true,
            side_screen_touch: true,
            side_screen_sound: false,
            side_screen_volume: 30,
            side_screen_link: "auto".to_owned(),
            side_screen_right_down: false,
            side_bring_back: true,
            board_s31: false,
            s31_host: String::new(),
            s31_auto_mode: true,
            quest_guide: true,
            s31_remind: true,
            s31_report: true,
            s31_home: true,
            s31_boss: true,
            s31_auto: Default::default(),
            s31_quick: crate::s31_panel::quick::default_ids(),
            s31_seen: Vec::new(),
            s31_more: Default::default(),
            s31_code: String::new(),
            s31_mouse: "right".to_owned(),
        }
    }
}

impl RustUiPrefs {
    pub fn normalized(&self) -> Self {
        let mode = match self.cyd_mode.trim().to_ascii_lowercase().as_str() {
            "usb" => "usb",
            "udp" => "udp",
            "auto" => "auto",
            _ => "off",
        };
        Self {
            require_wow_foreground: self.require_wow_foreground,
            combat_log_keep_files: self.combat_log_keep_files.min(500),
            active_scene_id: self.active_scene_id.trim().chars().take(32).collect(),
            mini_hud_open: self.mini_hud_open,
            mini_hud_expanded: self.mini_hud_expanded,
            cyd_mode: mode.to_owned(),
            cyd_com_port: self
                .cyd_com_port
                .trim()
                .to_ascii_uppercase()
                .chars()
                .take(10)
                .collect(),
            cyd_udp_host: self.cyd_udp_host.trim().chars().take(64).collect(),
            cyd_udp_port: if self.cyd_udp_port == 0 {
                8889
            } else {
                self.cyd_udp_port
            },
            cyd_usb_left: self.cyd_usb_left,
            cyd_brightness: self.cyd_brightness.clamp(5, 100),
            cyd_only_display: self.cyd_only_display,
            cyd_tiles: crate::cyd_panel::normalize_cyd_tile_ids(&self.cyd_tiles),
            cyd_scene_buttons: self.cyd_scene_buttons,
            cyd_gamma: self.cyd_gamma.min(3),
            cyd_idle_screen: self.cyd_idle_screen.min(2),
            cyd_longpress: self.cyd_longpress,
            cyd_sound: self.cyd_sound,
            cyd_volume: self.cyd_volume.min(100),
            cyd_pair: if self.cyd_pair.len() == 6 && self.cyd_pair.chars().all(|c| c.is_ascii_digit()) {
                self.cyd_pair.clone()
            } else {
                String::new()
            },
            cyd_multi: self.cyd_multi,
            cyd_phones: self.cyd_phones.iter().take(8).map(|p| p.normalized()).collect(),
            cyd_phone_control: self.cyd_phone_control,
            auto_udp: self.auto_udp,
            side_screen: self.side_screen,
            side_screen_fast: self.side_screen_fast,
            side_screen_high: self.side_screen_high,
            side_screen_touch: self.side_screen_touch,
            side_screen_sound: self.side_screen_sound,
            side_screen_volume: self.side_screen_volume.clamp(5, 100),
            side_screen_link: crate::side_screen::LinkPref::from_id(&self.side_screen_link).id().to_owned(),
            side_screen_right_down: self.side_screen_right_down,
            side_bring_back: self.side_bring_back,
            board_s31: self.board_s31,
            s31_host: self.s31_host.trim().chars().take(64).collect(),
            s31_auto_mode: self.s31_auto_mode,
            quest_guide: self.quest_guide,
            s31_remind: self.s31_remind,
            s31_report: self.s31_report,
            s31_home: self.s31_home,
            s31_boss: self.s31_boss,
            s31_auto: self.s31_auto.normalized(),
            s31_quick: crate::s31_panel::quick::clean(&self.s31_quick),
            s31_seen: crate::s31_panel::index::clean(&self.s31_seen),
            s31_more: self.s31_more.normalized(),
            s31_mouse: crate::mouse_bridge::Edge::from_id(&self.s31_mouse).id().to_owned(),
            s31_code: self.s31_code.chars().filter(char::is_ascii_digit).take(6).collect(),
        }
    }
}

/// 推算 `python/rust_ui_prefs.json` 路徑
pub fn rust_ui_prefs_path() -> Option<PathBuf> {
    for root in candidate_repo_roots() {
        let py_dir = root.join("python");
        if py_dir.is_dir() {
            return Some(py_dir.join("rust_ui_prefs.json"));
        }
    }
    None
}

/// 從指定路徑讀取個人偏好設定（不存在或損壞時安全退回預設值）
pub fn load_rust_ui_prefs_from(path: &Path) -> RustUiPrefs {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return RustUiPrefs::default();
    };
    serde_json::from_str::<RustUiPrefs>(&raw)
        .map(|p| p.normalized())
        .unwrap_or_default()
}

pub fn load_rust_ui_prefs() -> RustUiPrefs {
    rust_ui_prefs_path()
        .map(|p| load_rust_ui_prefs_from(&p))
        .unwrap_or_default()
}

/// 安全儲存個人偏好設定至指定路徑
pub fn save_rust_ui_prefs_to(path: &Path, prefs: &RustUiPrefs) -> Result<(), String> {
    let norm = prefs.normalized();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("建立偏好設定目錄失敗：{}", e))?;
    }
    let formatted = serde_json::to_string_pretty(&norm)
        .map_err(|e| format!("序列化偏好設定失敗：{}", e))?;
    std::fs::write(path, formatted).map_err(|e| format!("寫入 rust_ui_prefs.json 失敗：{}", e))?;
    Ok(())
}

pub fn save_rust_ui_prefs(prefs: &RustUiPrefs) -> Result<(), String> {
    let path = rust_ui_prefs_path().ok_or("找不到 python 目錄，無法儲存偏好設定")?;
    save_rust_ui_prefs_to(&path, prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcd_power_defaults_and_command_match_python() {
        let p: LcdPower = serde_json::from_str("{}").unwrap();
        let c = p.to_udp_command();
        assert_eq!(c["action"], "lcd_config");
        assert_eq!(c["screensaver_enabled"], true);
        assert_eq!(c["screensaver_seconds"], 60);
        assert_eq!(c["sleep_seconds"], 300);
        let p: LcdPower = serde_json::from_str(r#"{"sleep_enabled":false,"sleep_seconds":1}"#).unwrap();
        let c = p.to_udp_command();
        assert_eq!(c["sleep_enabled"], false);
        assert_eq!(c["sleep_seconds"], 5);
    }

    #[test]
    fn rust_ui_prefs_roundtrip_and_clamps_values() {
        let dir = std::env::temp_dir().join("esp32_rust_ui_prefs_test");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("rust_ui_prefs.json");
        let prefs = RustUiPrefs {
            require_wow_foreground: true,
            combat_log_keep_files: 9999,
            active_scene_id: "solo".to_owned(),
            mini_hud_open: true,
            mini_hud_expanded: false,
            cyd_mode: "AUTO".to_owned(),
            cyd_com_port: " com4 ".to_owned(),
            cyd_udp_host: "192.168.1.88".to_owned(),
            cyd_udp_port: 0,
            cyd_usb_left: false,
            cyd_brightness: 250,
            cyd_only_display: true,
            cyd_tiles: vec!["ctime".to_owned(), "nope".to_owned(), "ctime".to_owned(), "hb".to_owned()],
            cyd_scene_buttons: false,
            cyd_gamma: 9,
            cyd_idle_screen: 1,
            cyd_longpress: false,
            cyd_sound: true,
            cyd_volume: 30,
            cyd_pair: "12a456".to_owned(),
            cyd_multi: true,
            cyd_phones: vec![crate::phone_panel::PhoneTarget {
                name: "Pixel".to_owned(),
                host: "192.168.1.30".to_owned(),
                port: 8889,
                pair: "123456".to_owned(),
                enabled: true,
            }],
            cyd_phone_control: false,
            auto_udp: true,
            side_screen: true,
            side_screen_fast: true,
            side_screen_high: false,
            side_screen_touch: false,
            side_screen_sound: true,
            side_screen_volume: 55,
            side_screen_link: "wifi".to_owned(),
            side_screen_right_down: true,
            side_bring_back: false,
            board_s31: true,
            s31_host: "192.0.2.31".to_owned(),
            s31_auto_mode: false,
            quest_guide: false,
            s31_remind: false,
            s31_report: false,
            s31_home: false,
            s31_boss: false,
            s31_auto: crate::s31_auto::Auto { fight: false, home_wait: 60, bag_at: 99, ..Default::default() },
            s31_quick: vec!["fish".to_owned(), "nope".to_owned(), "aoe".to_owned()],
            s31_seen: vec!["voice".to_owned(), "nope".to_owned()],
            s31_more: crate::s31_more::More { learned: vec!["target".to_owned(), "../x".to_owned()], ..Default::default() },
            s31_code: "123456".to_owned(),
            s31_mouse: "top".to_owned(),
        };
        save_rust_ui_prefs_to(&path, &prefs).unwrap();
        let loaded = load_rust_ui_prefs_from(&path);
        assert!(loaded.require_wow_foreground);
        assert_eq!(loaded.combat_log_keep_files, 500);
        assert_eq!(loaded.active_scene_id, "solo");
        assert!(loaded.mini_hud_open);
        assert!(!loaded.mini_hud_expanded);
        assert_eq!(loaded.cyd_mode, "auto");
        assert_eq!(loaded.cyd_com_port, "COM4");
        assert_eq!(loaded.cyd_udp_port, 8889);
        assert!(!loaded.cyd_usb_left);
        assert_eq!(loaded.cyd_brightness, 100);
        assert!(loaded.cyd_only_display);
        assert_eq!(loaded.cyd_tiles, vec!["ctime".to_owned(), "hb".to_owned()]);
        assert!(!loaded.cyd_scene_buttons);
        assert_eq!(loaded.cyd_gamma, 3);
        assert_eq!(loaded.cyd_idle_screen, 1);
        assert!(!loaded.cyd_longpress);
        assert_eq!(loaded.cyd_volume, 30);
        assert!(loaded.cyd_pair.is_empty());
        assert!(loaded.cyd_multi);
        assert!(!loaded.cyd_phone_control);
        assert!(loaded.auto_udp);
        assert!(loaded.side_screen);
        assert!(loaded.side_screen_fast);
        assert!(!loaded.side_screen_high);
        assert!(!loaded.side_screen_touch);
        assert!(loaded.side_screen_sound);
        assert_eq!(loaded.side_screen_volume, 55);
        assert_eq!(loaded.side_screen_link, "wifi");
        assert!(loaded.side_screen_right_down);
        assert!(!loaded.side_bring_back);
        assert!(loaded.board_s31);
        assert_eq!(loaded.s31_host, "192.0.2.31");
        assert!(!loaded.s31_auto_mode);
        assert!(!loaded.quest_guide);
        assert!(!loaded.s31_remind);
        assert!(!loaded.s31_report);
        assert!(!loaded.s31_home);
        assert!(!loaded.s31_boss);
        assert_eq!(loaded.s31_auto, crate::s31_auto::Auto { fight: false, home_wait: 60, ..Default::default() });
        assert_eq!(loaded.s31_quick, ["fish", "aoe"]);
        assert_eq!(loaded.s31_seen, ["voice"]);
        assert_eq!(loaded.s31_more.learned, ["target"]);
        assert_eq!(loaded.s31_code, "123456");
        assert_eq!(loaded.s31_mouse, "top");
        assert_eq!(loaded.cyd_phones.len(), 1);
        assert_eq!(loaded.cyd_phones[0].pair, "123456");
        let _ = std::fs::remove_dir_all(&dir);
    }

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
                        "udp_endpoint": { "host": "192.0.2.10", "port": 8888 }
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
        assert_eq!(summary.udp_host, "192.0.2.10");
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

    #[test]
    fn save_node_patches_preserves_unknown_python_fields_and_creates_backup() {
        let dir = std::env::temp_dir().join("esp32_rust_lossless_save_test");
        let _ = std::fs::remove_dir_all(&dir);
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.json");
        let sample = r#"{
            "schema_version": 4,
            "last_used": "Test",
            "profiles": {
                "Test": {
                    "selected_class": "hunter",
                    "selected_spec": "beast_mastery",
                    "python_only_flag": 12345,
                    "classes": {
                        "hunter": {
                            "shared": {
                                "nodes": {
                                    "Node_Target": { "enabled": true, "x": 10, "y": 20, "r": 255, "g": 255, "b": 255 }
                                }
                            },
                            "specs": {
                                "beast_mastery": {
                                    "metadata": { "focus_advisory_v1": { "keep_me": true } },
                                    "nodes": {
                                        "Skill_1": { "enabled": true, "x": 30, "y": 40, "r": 0, "g": 255, "b": 0, "min_delay": 25 }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }"#;
        std::fs::write(&cfg, sample).unwrap();

        let patches = vec![NodePatch {
            name: "Skill_1".to_owned(),
            x: 88,
            y: 99,
            rgb: Some((10, 200, 30)),
            enabled: None,
        }];
        let (backup_path, count) =
            save_node_patches_safely(&cfg, &backup_dir, "Test", &patches).expect("無損存檔應成功");
        assert_eq!(count, 1);
        assert!(backup_path.is_file());

        let reloaded: Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(reloaded["profiles"]["Test"]["python_only_flag"], 12345);
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["hunter"]["specs"]["beast_mastery"]["metadata"]
                ["focus_advisory_v1"]["keep_me"],
            true
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["hunter"]["specs"]["beast_mastery"]["nodes"]
                ["Skill_1"]["x"],
            88
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["hunter"]["specs"]["beast_mastery"]["nodes"]
                ["Skill_1"]["min_delay"],
            25
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_runtime_settings_preserves_python_fields_and_updates_guards_tactics_party() {
        let dir = std::env::temp_dir().join("esp32_rust_runtime_settings_test");
        let _ = std::fs::remove_dir_all(&dir);
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.json");
        let sample = r#"{
            "schema_version": 4,
            "last_used": "Test",
            "profiles": {
                "Test": {
                    "selected_class": "priest",
                    "selected_spec": "holy",
                    "python_keep": "must_stay",
                    "classes": {
                        "priest": {
                            "shared": { "combat_mode": "auto", "nodes": {} },
                            "specs": {
                                "holy": {
                                    "metadata": { "custom": 99 },
                                    "nodes": {}
                                }
                            }
                        }
                    }
                }
            }
        }"#;
        std::fs::write(&cfg, sample).unwrap();

        let mut patch = RuntimeSettingsPatch {
            combat_mode: Some("manual_first_hit".to_owned()),
            aoe_ooc_exit_delay_ms: Some(10000),
            skill_priority: Some(vec!["Skill_3".to_owned()]),
            aoe_mode: None,
            heartbeat_guard: HeartbeatGuardConfig::default(),
            identity_guard: IdentityGuardConfig::default(),
            cast_guard: CastGuardConfig::default(),
            reflex_guard: ReflexGuardConfig::default(),
            dispel_guard: DispelGuardConfig::default(),
            boss_priority: BossPriorityConfig::default(),
            hunter_mark: HunterMarkConfig::default(),
            party_scanner: PartyScannerConfig::default(),
            party_support: PartySupportConfig::default(),
            profession_assist: ProfessionAssistConfig::default(),
        };
        patch.heartbeat_guard.timeout_ms = 1200;
        patch.reflex_guard.lowhp_enabled = true;
        patch.dispel_guard.enabled = true;
        patch.party_support.enabled = true;
        patch.party_support.strategy = "discipline".to_owned();

        let backup =
            save_runtime_settings_safely(&cfg, &backup_dir, "Test", &patch).expect("應成功存檔");
        assert!(backup.is_file());

        let reloaded: Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(reloaded["profiles"]["Test"]["python_keep"], "must_stay");
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["priest"]["specs"]["holy"]["metadata"]["custom"],
            99
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["global"]["heartbeat_guard"]["timeout_ms"],
            1200
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["global"]["reflex_guard"]["lowhp_enabled"],
            true
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["priest"]["specs"]["holy"]["dispel_guard"]
                ["enabled"],
            true
        );
        assert_eq!(
            reloaded["profiles"]["Test"]["classes"]["priest"]["specs"]["holy"]["party_support"]
                ["strategy"],
            "discipline"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
