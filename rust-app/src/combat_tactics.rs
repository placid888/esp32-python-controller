//! 進階職業與戰鬥輔助邏輯（Phase 8，1:1 移植自 Python `reflex_guard.py`、`dispel_guard.py`、
//! `boss_priority.py`、`priority_boost.py`、`mark_opener.py`）。
//!
//! 職責單一：純邏輯與狀態機仲裁，不直接碰觸視窗、網路或截圖 API。
//! 實戰優先順序（位於三大安全防護閘門之後）：
//! 1. Reflex Guard（緊急反射：自身低血量保命 LowHP > 目標讀條自動斷法 Interrupt）
//! 2. Dispel Guard（敵對目標增益優先驅散，高於一般輸出）
//! 3. Hunter Mark Opener（獵人印記開場重試計時器，`Node_Mark` 為唯一成功訊號）
//! 4. Boss Priority（高血量／王戰自動切換技能順位）
//! 5. Priority Boost（條件式觸發技插隊，最多 5 條，嚴守 `require_base` 與 AoE 白名單）

use crate::decision::CombatDispatch;
use crate::safety_guards::sample_mode_size;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

// ============================================================================
// 共用色彩比對與按鍵驗證
// ============================================================================

fn rgb_near(rgb: (u8, u8, u8), target: (u8, u8, u8), tol: u16) -> bool {
    let dr = (rgb.0 as i32 - target.0 as i32).unsigned_abs() as u16;
    let dg = (rgb.1 as i32 - target.1 as i32).unsigned_abs() as u16;
    let db = (rgb.2 as i32 - target.2 as i32).unsigned_abs() as u16;
    dr <= tol && dg <= tol && db <= tol
}

/// 評估色塊區域是否達標（供反射／驅散／王血／插隊共用）
pub fn match_color_region(
    pixels: &[(u8, u8, u8)],
    target: (u8, u8, u8),
    tol: u16,
    match_ratio: f32,
) -> bool {
    if pixels.is_empty() {
        return false;
    }
    let hits = pixels
        .iter()
        .filter(|&&p| rgb_near(p, target, tol))
        .count();
    (hits as f32 / pixels.len() as f32) >= match_ratio
}

/// 驗證單一按鍵字串（允許單一可見 ASCII 或標準 HID 複合鍵如 `shift+1`、`f1`..`f12`）
fn validate_key_spec(raw: &str, label: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 24 {
        return Err(format!("{} 格式無效（不可為空且長度 <= 24）", label));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_graphic() && !c.is_ascii_control())
    {
        return Err(format!("{} 僅允許 ASCII 可見字元", label));
    }
    Ok(())
}

// ============================================================================
// 1. Reflex Guard（緊急反射層：LowHP > Interrupt）
// ============================================================================

fn default_lowhp_key() -> String {
    "9".to_owned()
}
fn default_lowhp_x() -> i32 {
    248
}
fn default_lowhp_y() -> i32 {
    166
}
fn default_lowhp_r() -> u8 {
    255
}
fn default_lowhp_g() -> u8 {
    0
}
fn default_lowhp_b() -> u8 {
    128
}
fn default_reflex_tol() -> u16 {
    35
}
fn default_lowhp_cd() -> u64 {
    1500
}
fn default_int_key() -> String {
    "7".to_owned()
}
fn default_int_x() -> i32 {
    136
}
fn default_int_y() -> i32 {
    166
}
fn default_int_r() -> u8 {
    255
}
fn default_int_g() -> u8 {
    128
}
fn default_int_b() -> u8 {
    0
}
fn default_int_cd() -> u64 {
    1200
}
fn default_sample_3x3() -> String {
    "3x3".to_owned()
}
fn default_ratio_030() -> f32 {
    0.30
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReflexGuardConfig {
    #[serde(default)]
    pub lowhp_enabled: bool,
    #[serde(default = "default_lowhp_key")]
    pub lowhp_key: String,
    #[serde(default = "default_lowhp_x")]
    pub lowhp_x: i32,
    #[serde(default = "default_lowhp_y")]
    pub lowhp_y: i32,
    #[serde(default = "default_lowhp_r")]
    pub lowhp_r: u8,
    #[serde(default = "default_lowhp_g")]
    pub lowhp_g: u8,
    #[serde(default = "default_lowhp_b")]
    pub lowhp_b: u8,
    #[serde(default = "default_reflex_tol")]
    pub lowhp_tolerance: u16,
    #[serde(default = "default_lowhp_cd")]
    pub lowhp_cooldown_ms: u64,
    #[serde(default)]
    pub interrupt_enabled: bool,
    #[serde(default = "default_int_key")]
    pub interrupt_key: String,
    #[serde(default = "default_int_x")]
    pub interrupt_x: i32,
    #[serde(default = "default_int_y")]
    pub interrupt_y: i32,
    #[serde(default = "default_int_r")]
    pub interrupt_r: u8,
    #[serde(default = "default_int_g")]
    pub interrupt_g: u8,
    #[serde(default = "default_int_b")]
    pub interrupt_b: u8,
    #[serde(default = "default_reflex_tol")]
    pub interrupt_tolerance: u16,
    #[serde(default = "default_int_cd")]
    pub interrupt_cooldown_ms: u64,
    #[serde(default = "default_sample_3x3")]
    pub sample_mode: String,
    #[serde(default = "default_ratio_030")]
    pub match_ratio: f32,
}

impl Default for ReflexGuardConfig {
    fn default() -> Self {
        Self {
            lowhp_enabled: false,
            lowhp_key: default_lowhp_key(),
            lowhp_x: default_lowhp_x(),
            lowhp_y: default_lowhp_y(),
            lowhp_r: default_lowhp_r(),
            lowhp_g: default_lowhp_g(),
            lowhp_b: default_lowhp_b(),
            lowhp_tolerance: default_reflex_tol(),
            lowhp_cooldown_ms: default_lowhp_cd(),
            interrupt_enabled: false,
            interrupt_key: default_int_key(),
            interrupt_x: default_int_x(),
            interrupt_y: default_int_y(),
            interrupt_r: default_int_r(),
            interrupt_g: default_int_g(),
            interrupt_b: default_int_b(),
            interrupt_tolerance: default_reflex_tol(),
            interrupt_cooldown_ms: default_int_cd(),
            sample_mode: default_sample_3x3(),
            match_ratio: default_ratio_030(),
        }
    }
}

impl ReflexGuardConfig {
    pub fn validate(&self) -> Result<(), String> {
        validate_key_spec(&self.lowhp_key, "緊急保命按鍵")?;
        validate_key_spec(&self.interrupt_key, "自動斷法按鍵")?;
        for (x, y) in [(self.lowhp_x, self.lowhp_y), (self.interrupt_x, self.interrupt_y)] {
            if !(-100_000..=100_000).contains(&x) || !(-100_000..=100_000).contains(&y) {
                return Err("緊急反射層座標超出範圍 (-100000..=100000)".to_owned());
            }
        }
        if self.lowhp_tolerance > 255 || self.interrupt_tolerance > 255 {
            return Err("緊急反射層容差需為 0–255".to_owned());
        }
        if !(200..=30_000).contains(&self.lowhp_cooldown_ms)
            || !(200..=30_000).contains(&self.interrupt_cooldown_ms)
        {
            return Err("緊急反射層冷卻需為 200–30000 ms".to_owned());
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        if !(self.match_ratio > 0.0 && self.match_ratio <= 1.0) {
            return Err("緊急反射層 match_ratio 需介於 (0, 1]".to_owned());
        }
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(3)
    }
}

/// 緊急反射仲裁引擎（自身保命優先於自動斷法，各自獨立冷卻保護）
pub struct ReflexGuardEngine {
    cfg: ReflexGuardConfig,
    lowhp_next_at: Option<Instant>,
    interrupt_next_at: Option<Instant>,
    pub last_reason: String,
}

impl ReflexGuardEngine {
    pub fn new(cfg: ReflexGuardConfig) -> Self {
        Self {
            cfg,
            lowhp_next_at: None,
            interrupt_next_at: None,
            last_reason: "idle".to_owned(),
        }
    }

    #[allow(dead_code)]
    pub fn config(&self) -> &ReflexGuardConfig {
        &self.cfg
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.lowhp_next_at = None;
        self.interrupt_next_at = None;
        self.last_reason = "idle".to_owned();
    }

    pub fn decide(
        &mut self,
        lowhp_matched: bool,
        interrupt_matched: bool,
        has_target: bool,
        is_casting: bool,
        now: Instant,
    ) -> Option<CombatDispatch> {
        // 1. 最高緊急優先：自身低血量保命（即使暫無目標也立即出手）
        if self.cfg.lowhp_enabled && lowhp_matched {
            if self.lowhp_next_at.map(|t| now >= t).unwrap_or(true) {
                self.lowhp_next_at = Some(now + Duration::from_millis(self.cfg.lowhp_cooldown_ms));
                self.last_reason = "reflex_preempted_by=LowHP".to_owned();
                return Some(CombatDispatch {
                    node_name: "Reflex_LowHP".to_owned(),
                    action: "tap".to_owned(),
                    key: self.cfg.lowhp_key.clone(),
                    delay_ms: 0,
                });
            }
            self.last_reason = "lowhp_cooldown".to_owned();
        }

        // 2. 次高緊急優先：目標讀條自動斷法（需有目標且自身未在讀條）
        if self.cfg.interrupt_enabled && interrupt_matched {
            if !has_target {
                self.last_reason = "interrupt_blocked_no_target".to_owned();
                return None;
            }
            if is_casting {
                self.last_reason = "interrupt_blocked_self_casting".to_owned();
                return None;
            }
            if self.interrupt_next_at.map(|t| now >= t).unwrap_or(true) {
                self.interrupt_next_at =
                    Some(now + Duration::from_millis(self.cfg.interrupt_cooldown_ms));
                self.last_reason = "reflex_preempted_by=Interrupt".to_owned();
                return Some(CombatDispatch {
                    node_name: "Reflex_Interrupt".to_owned(),
                    action: "tap".to_owned(),
                    key: self.cfg.interrupt_key.clone(),
                    delay_ms: 0,
                });
            }
            self.last_reason = "interrupt_cooldown".to_owned();
            return None;
        }

        if !(self.cfg.lowhp_enabled && lowhp_matched) {
            self.last_reason = "idle".to_owned();
        }
        None
    }
}

// ============================================================================
// 2. Dispel Guard（敵對目標增益優先驅散）
// ============================================================================

fn default_dispel_key() -> String {
    "8".to_owned()
}
fn default_dispel_x() -> i32 {
    360
}
fn default_dispel_y() -> i32 {
    166
}
fn default_dispel_b() -> u8 {
    255
}
fn default_dispel_tol() -> u16 {
    30
}
fn default_dispel_cd() -> u64 {
    1500
}

#[derive(Debug, Clone, Deserialize)]
pub struct DispelGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_dispel_key")]
    pub key: String,
    #[serde(default = "default_dispel_x")]
    pub x: i32,
    #[serde(default = "default_dispel_y")]
    pub y: i32,
    #[serde(default)]
    pub r: u8,
    #[serde(default)]
    pub g: u8,
    #[serde(default = "default_dispel_b")]
    pub b: u8,
    #[serde(default = "default_dispel_tol")]
    pub tolerance: u16,
    #[serde(default = "default_sample_3x3")]
    pub sample_mode: String,
    #[serde(default = "default_ratio_030")]
    pub match_ratio: f32,
    #[serde(default = "default_dispel_cd")]
    pub cooldown_ms: u64,
}

impl Default for DispelGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            key: default_dispel_key(),
            x: default_dispel_x(),
            y: default_dispel_y(),
            r: 0,
            g: 0,
            b: default_dispel_b(),
            tolerance: default_dispel_tol(),
            sample_mode: default_sample_3x3(),
            match_ratio: default_ratio_030(),
            cooldown_ms: default_dispel_cd(),
        }
    }
}

impl DispelGuardConfig {
    pub fn validate(&self) -> Result<(), String> {
        validate_key_spec(&self.key, "優先驅散按鍵")?;
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("優先驅散座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.tolerance > 255 {
            return Err("優先驅散 tolerance 需為 0–255".to_owned());
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        if !(self.match_ratio > 0.0 && self.match_ratio <= 1.0) {
            return Err("優先驅散 match_ratio 需介於 (0, 1]".to_owned());
        }
        if !(300..=15_000).contains(&self.cooldown_ms) {
            return Err("優先驅散冷卻保護 cooldown_ms 需為 300–15000 ms".to_owned());
        }
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(3)
    }
}

/// 優先驅散冷卻節流引擎
pub struct DispelGuardEngine {
    cfg: DispelGuardConfig,
    next_allowed_at: Option<Instant>,
}

impl DispelGuardEngine {
    pub fn new(cfg: DispelGuardConfig) -> Self {
        Self {
            cfg,
            next_allowed_at: None,
        }
    }

    #[allow(dead_code)]
    pub fn config(&self) -> &DispelGuardConfig {
        &self.cfg
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.next_allowed_at = None;
    }

    pub fn decide(
        &mut self,
        matched: bool,
        has_target: bool,
        is_casting: bool,
        now: Instant,
    ) -> Option<CombatDispatch> {
        if !self.cfg.enabled || !matched || !has_target || is_casting {
            return None;
        }
        if self.next_allowed_at.map(|t| now < t).unwrap_or(false) {
            return None;
        }
        self.next_allowed_at = Some(now + Duration::from_millis(self.cfg.cooldown_ms));
        Some(CombatDispatch {
            node_name: "Dispel_Guard".to_owned(),
            action: "tap".to_owned(),
            key: self.cfg.key.clone(),
            delay_ms: 0,
        })
    }
}

// ============================================================================
// 3. Boss Priority（高血量／菁英／首領目標動態切換技能順位）
// ============================================================================

fn default_boss_x() -> i32 {
    192
}
fn default_boss_y() -> i32 {
    166
}
fn default_boss_r() -> u8 {
    255
}
fn default_boss_b() -> u8 {
    255
}
fn default_boss_tol() -> u16 {
    25
}
fn default_boss_priority_list() -> Vec<String> {
    [
        "Skill_3", "Skill_1", "Skill_2", "Skill_4", "Skill_5", "Skill_6", "Skill_7", "Skill_8",
        "Skill_9", "Skill_0",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct BossPriorityConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_boss_x")]
    pub x: i32,
    #[serde(default = "default_boss_y")]
    pub y: i32,
    #[serde(default = "default_boss_r")]
    pub r: u8,
    #[serde(default)]
    pub g: u8,
    #[serde(default = "default_boss_b")]
    pub b: u8,
    #[serde(default = "default_boss_tol")]
    pub tolerance: u16,
    #[serde(default = "default_sample_3x3")]
    pub sample_mode: String,
    #[serde(default = "default_ratio_030")]
    pub match_ratio: f32,
    #[serde(default = "default_boss_priority_list")]
    pub skill_priority: Vec<String>,
}

impl Default for BossPriorityConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            x: default_boss_x(),
            y: default_boss_y(),
            r: default_boss_r(),
            g: 0,
            b: default_boss_b(),
            tolerance: default_boss_tol(),
            sample_mode: default_sample_3x3(),
            match_ratio: default_ratio_030(),
            skill_priority: default_boss_priority_list(),
        }
    }
}

impl BossPriorityConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("高血量切換座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.tolerance > 255 {
            return Err("高血量切換 tolerance 需為 0–255".to_owned());
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        if !(self.match_ratio > 0.0 && self.match_ratio <= 1.0) {
            return Err("高血量切換 match_ratio 需介於 (0, 1]".to_owned());
        }
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(3)
    }
}

// ============================================================================
// 4. Priority Boost（條件式觸發技插隊，最多 5 條）
// ============================================================================

pub const MAX_PRIORITY_BOOST_RULES: usize = 5;

fn default_true() -> bool {
    true
}
fn default_boost_skill() -> String {
    "Skill_3".to_owned()
}
fn default_boost_x() -> i32 {
    164
}
fn default_boost_y() -> i32 {
    166
}
fn default_boost_g() -> u8 {
    255
}
fn default_boost_b() -> u8 {
    255
}
fn default_boost_ratio() -> f32 {
    0.60
}

#[derive(Debug, Clone, Deserialize)]
pub struct PriorityBoostRule {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_boost_skill")]
    pub skill: String,
    #[serde(default = "default_boost_x")]
    pub x: i32,
    #[serde(default = "default_boost_y")]
    pub y: i32,
    #[serde(default)]
    pub r: u8,
    #[serde(default = "default_boost_g")]
    pub g: u8,
    #[serde(default = "default_boost_b")]
    pub b: u8,
    #[serde(default = "default_boss_tol")]
    pub tolerance: u16,
    #[serde(default = "default_sample_3x3")]
    pub sample_mode: String,
    #[serde(default = "default_boost_ratio")]
    pub match_ratio: f32,
    #[serde(default = "default_true")]
    pub require_base: bool,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub label: String,
}

impl Default for PriorityBoostRule {
    fn default() -> Self {
        Self {
            enabled: true,
            skill: default_boost_skill(),
            x: default_boost_x(),
            y: default_boost_y(),
            r: 0,
            g: default_boost_g(),
            b: default_boost_b(),
            tolerance: default_boss_tol(),
            sample_mode: default_sample_3x3(),
            match_ratio: default_boost_ratio(),
            require_base: true,
            before: String::new(),
            label: String::new(),
        }
    }
}

impl PriorityBoostRule {
    pub fn validate(&self) -> Result<(), String> {
        if self.skill.trim().is_empty() {
            return Err("插隊規則 skill 不可為空".to_owned());
        }
        if !self.before.is_empty() && self.before == self.skill {
            return Err("插隊規則不能排在自己前面".to_owned());
        }
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("插隊規則座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.tolerance > 255 {
            return Err("插隊規則 tolerance 需為 0–255".to_owned());
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        if !(self.match_ratio > 0.0 && self.match_ratio <= 1.0) {
            return Err("插隊規則 match_ratio 需介於 (0, 1]".to_owned());
        }
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(3)
    }
}

pub fn validate_priority_boosts(rules: &[PriorityBoostRule]) -> Result<(), String> {
    if rules.len() > MAX_PRIORITY_BOOST_RULES {
        return Err(format!("插隊規則最多 {} 條", MAX_PRIORITY_BOOST_RULES));
    }
    for r in rules {
        r.validate()?;
    }
    Ok(())
}

/// 依已取樣的插隊色塊重新排列目前生效的順位（不把 AoE 白名單外技能硬插進來）。
/// 回傳 `(new_priority, new_conditions, applied_skills)`。
pub fn apply_priority_boosts(
    priority: &[String],
    conditions: &BTreeMap<String, bool>,
    rules: &[PriorityBoostRule],
    boost_matches: &[bool],
) -> (Vec<String>, BTreeMap<String, bool>, Vec<(usize, String)>) {
    let mut order = priority.to_vec();
    let mut conds = conditions.clone();
    let mut applied = Vec::new();

    // 由後往前處理，讓清單越前面的規則最後排到越前面（規則順序＝插隊優先順序）
    for idx in (0..rules.len()).rev() {
        let rule = &rules[idx];
        let matched = boost_matches.get(idx).copied().unwrap_or(false);
        if !rule.enabled || !matched {
            continue;
        }
        let Some(cur_pos) = order.iter().position(|s| s == &rule.skill) else {
            continue; // 不在目前生效順位清單（例如 AoE 白名單外），絕不硬加
        };
        if rule.require_base && !conds.get(&rule.skill).copied().unwrap_or(false) {
            continue;
        }
        order.remove(cur_pos);
        let insert_pos = if !rule.before.is_empty() {
            order
                .iter()
                .position(|s| s == &rule.before)
                .unwrap_or(0)
        } else {
            0
        };
        order.insert(insert_pos, rule.skill.clone());
        conds.insert(rule.skill.clone(), true);
        applied.push((idx, rule.skill.clone()));
    }
    applied.reverse();
    (order, conds, applied)
}

// ============================================================================
// 5. Hunter Mark Opener（獵人印記開場重試計時器）
// ============================================================================

fn default_mark_mode() -> String {
    "off".to_owned()
}
fn default_mark_key() -> String {
    "3".to_owned()
}
fn default_mark_retry_ms() -> u64 {
    500
}
fn default_mark_max_attempts() -> u32 {
    2
}
fn default_mark_detect_mode() -> String {
    "both".to_owned()
}
fn default_mark_icon_roi() -> String {
    crate::mark_icon::DEFAULT_ICON_ROI.to_owned()
}
fn default_mark_icon_size() -> u32 {
    crate::mark_icon::DEFAULT_ICON_SIZE
}
fn default_mark_icon_threshold() -> f64 {
    crate::mark_icon::DEFAULT_ICON_THRESHOLD
}

#[derive(Debug, Clone, Deserialize)]
pub struct HunterMarkConfig {
    #[serde(default = "default_mark_mode")]
    pub hunter_mark_mode: String,
    #[serde(default = "default_mark_key")]
    pub hunter_mark_key: String,
    #[serde(default = "default_mark_retry_ms")]
    pub hunter_mark_retry_ms: u64,
    #[serde(default = "default_mark_max_attempts")]
    pub hunter_mark_max_attempts: u32,
    /// 印記偵測方式：`wa_node`（WA 綠方塊）／`debuff_icon`（原生目標減益圖示）／`both`（雙保險，Python 預設）
    #[serde(default = "default_mark_detect_mode")]
    pub hunter_mark_detect_mode: String,
    #[serde(default = "default_mark_icon_roi")]
    pub hunter_mark_icon_roi: String,
    #[serde(default = "default_mark_icon_size")]
    pub hunter_mark_icon_size: u32,
    #[serde(default = "default_mark_icon_threshold")]
    pub hunter_mark_icon_threshold: f64,
}

impl Default for HunterMarkConfig {
    fn default() -> Self {
        Self {
            hunter_mark_mode: default_mark_mode(),
            hunter_mark_key: default_mark_key(),
            hunter_mark_retry_ms: default_mark_retry_ms(),
            hunter_mark_max_attempts: default_mark_max_attempts(),
            hunter_mark_detect_mode: default_mark_detect_mode(),
            hunter_mark_icon_roi: default_mark_icon_roi(),
            hunter_mark_icon_size: default_mark_icon_size(),
            hunter_mark_icon_threshold: default_mark_icon_threshold(),
        }
    }
}

impl HunterMarkConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.hunter_mark_mode.as_str(),
            "off" | "pre_combat" | "post_combat"
        ) {
            return Err(format!("未知的獵人印記模式：「{}」", self.hunter_mark_mode));
        }
        if self.hunter_mark_key.len() != 1
            || !self
                .hunter_mark_key
                .bytes()
                .all(|b| (33..=126).contains(&b))
        {
            return Err("獵人印記按鍵必須是單一可見 ASCII 字元（例如 3）".to_owned());
        }
        if !(1..=60_000).contains(&self.hunter_mark_retry_ms) {
            return Err("獵人印記重試延遲需介於 1..=60000 ms".to_owned());
        }
        if !(1..=10).contains(&self.hunter_mark_max_attempts) {
            return Err("獵人印記最大嘗試次數需介於 1..=10".to_owned());
        }
        if !matches!(self.hunter_mark_detect_mode.as_str(), "wa_node" | "debuff_icon" | "both") {
            return Err(format!("未知的獵人印記偵測方式：「{}」", self.hunter_mark_detect_mode));
        }
        crate::mark_icon::parse_icon_roi(&self.hunter_mark_icon_roi)?;
        crate::mark_icon::validate_icon_params(self.hunter_mark_icon_size, self.hunter_mark_icon_threshold)?;
        Ok(())
    }

    /// 是否需要原生目標減益圖示偵測器
    pub fn uses_icon(&self) -> bool {
        self.hunter_mark_mode != "off" && matches!(self.hunter_mark_detect_mode.as_str(), "debuff_icon" | "both")
    }
}

/// 獨立的獵人印記開場重試計時器（視覺 `Node_Mark` 為唯一成功訊號）
pub struct OpenerMark {
    cfg: HunterMarkConfig,
    pending: Option<Instant>,
    attempts: u32,
    exhausted: bool,
}

impl OpenerMark {
    pub fn new(cfg: HunterMarkConfig) -> Self {
        Self {
            cfg,
            pending: None,
            attempts: 0,
            exhausted: false,
        }
    }

    #[allow(dead_code)]
    pub fn mode(&self) -> &str {
        &self.cfg.hunter_mark_mode
    }

    pub fn reset_target(&mut self) {
        self.pending = None;
        self.attempts = 0;
        self.exhausted = false;
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// 依目前目標／戰鬥／`Node_Mark` 狀態判斷本輪是否該補獵人印記
    pub fn step(
        &mut self,
        has_target: bool,
        in_combat: bool,
        has_mark: bool,
        is_casting: bool,
        now: Instant,
    ) -> Option<CombatDispatch> {
        if self.cfg.hunter_mark_mode == "off" {
            return None;
        }
        if !has_target {
            self.reset_target();
            return None;
        }
        if has_mark {
            self.cancel();
            return None;
        }
        let mode_allows = match self.cfg.hunter_mark_mode.as_str() {
            "pre_combat" => !in_combat,
            "post_combat" => in_combat,
            _ => false,
        };
        if !mode_allows || is_casting || self.exhausted {
            self.cancel();
            return None;
        }
        if self.pending.is_none() {
            // 首次嘗試於本次最新掃描後立即觸發
            self.pending = Some(now);
        }
        if self.pending.map(|due| now >= due).unwrap_or(false) {
            self.attempts = self.attempts.saturating_add(1);
            if self.cfg.hunter_mark_max_attempts > 0
                && self.attempts >= self.cfg.hunter_mark_max_attempts
            {
                self.exhausted = true;
                self.pending = None;
            } else {
                self.pending = Some(now + Duration::from_millis(self.cfg.hunter_mark_retry_ms));
            }
            return Some(CombatDispatch {
                node_name: "Hunter_Mark_Opener".to_owned(),
                action: "tap".to_owned(),
                key: self.cfg.hunter_mark_key.clone(),
                delay_ms: 0,
            });
        }
        None
    }
}

// ============================================================================
// 進階戰術整合快照（回傳給主控台 UI 顯示）
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct CombatTacticsSnapshot {
    pub boss_mode_enabled: bool,
    pub boss_mode_active: bool,
    pub active_boosts: Vec<String>,
    pub reflex_count: u64,
    pub dispel_count: u64,
    pub mark_count: u64,
    pub last_reflex_reason: String,
    /// AoE 自動換目標：已排程等待送鍵（Python snapshot `tab_pending`）
    pub aoe_tab_pending: bool,
    pub aoe_tab_attempts: u32,
    pub aoe_tab_exhausted: bool,
}

// ============================================================================
// 單元測試
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflex_guard_prioritizes_lowhp_over_interrupt_and_respects_casting() {
        let mut cfg = ReflexGuardConfig::default();
        cfg.lowhp_enabled = true;
        cfg.lowhp_key = "9".to_owned();
        cfg.lowhp_cooldown_ms = 1000;
        cfg.interrupt_enabled = true;
        cfg.interrupt_key = "7".to_owned();
        cfg.interrupt_cooldown_ms = 1000;
        cfg.validate().expect("反射設定應合法");

        let mut eng = ReflexGuardEngine::new(cfg);
        let t0 = Instant::now();

        // LowHP 與 Interrupt 同時命中：LowHP 優先出手（甚至無目標也可保命）
        let d1 = eng
            .decide(true, true, false, false, t0)
            .expect("LowHP 應優先觸發");
        assert_eq!(d1.node_name, "Reflex_LowHP");
        assert_eq!(d1.key, "9");

        // LowHP 進入冷卻、自身讀條中：Interrupt 被阻擋
        let d2 = eng.decide(true, true, true, true, t0 + Duration::from_millis(100));
        assert!(d2.is_none());
        assert_eq!(eng.last_reason, "interrupt_blocked_self_casting");

        // 自身沒讀條且有目標：Interrupt 立即插隊
        let d3 = eng
            .decide(false, true, true, false, t0 + Duration::from_millis(200))
            .expect("Interrupt 應觸發");
        assert_eq!(d3.node_name, "Reflex_Interrupt");
        assert_eq!(d3.key, "7");
    }

    #[test]
    fn dispel_guard_throttles_with_cooldown() {
        let mut cfg = DispelGuardConfig::default();
        cfg.enabled = true;
        cfg.key = "8".to_owned();
        cfg.cooldown_ms = 1500;
        cfg.validate().expect("驅散設定應合法");

        let mut eng = DispelGuardEngine::new(cfg);
        let t0 = Instant::now();

        let d1 = eng
            .decide(true, true, false, t0)
            .expect("首次命中應送出驅散鍵");
        assert_eq!(d1.key, "8");
        // 冷卻內不可連發
        assert!(eng
            .decide(true, true, false, t0 + Duration::from_millis(500))
            .is_none());
        // 冷卻結束後可再次觸發
        assert!(eng
            .decide(true, true, false, t0 + Duration::from_millis(1600))
            .is_some());
    }

    #[test]
    fn priority_boost_reorders_and_respects_require_base_and_aoe_whitelist() {
        let priority: Vec<String> = ["Skill_1", "Skill_2", "Skill_3"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let mut conds = BTreeMap::new();
        conds.insert("Skill_1".to_owned(), true);
        conds.insert("Skill_3".to_owned(), true);

        let mut r1 = PriorityBoostRule::default();
        r1.skill = "Skill_3".to_owned();
        r1.before = String::new(); // 移到最前面
        r1.require_base = true;

        // 不在 AoE 白名單的技能（Skill_9）不應被硬塞進順位
        let mut r2 = PriorityBoostRule::default();
        r2.skill = "Skill_9".to_owned();
        r2.require_base = false;

        let (new_order, _, applied) =
            apply_priority_boosts(&priority, &conds, &[r1, r2], &[true, true]);
        assert_eq!(new_order, vec!["Skill_3", "Skill_1", "Skill_2"]);
        assert_eq!(applied, vec![(0, "Skill_3".to_owned())]);
    }

    #[test]
    fn hunter_mark_opener_retries_up_to_max_attempts_and_resets_on_new_target() {
        let mut cfg = HunterMarkConfig::default();
        cfg.hunter_mark_mode = "pre_combat".to_owned();
        cfg.hunter_mark_key = "3".to_owned();
        cfg.hunter_mark_retry_ms = 500;
        cfg.hunter_mark_max_attempts = 2;
        cfg.validate().expect("印記設定應合法");

        let mut opener = OpenerMark::new(cfg);
        let t0 = Instant::now();

        // 第 1 次立即出手
        let d1 = opener
            .step(true, false, false, false, t0)
            .expect("第 1 次應立即上印記");
        assert_eq!(d1.key, "3");
        // 未滿 retry_ms 不重試
        assert!(opener
            .step(true, false, false, false, t0 + Duration::from_millis(200))
            .is_none());
        // 滿 500ms 第 2 次重試
        assert!(opener
            .step(true, false, false, false, t0 + Duration::from_millis(550))
            .is_some());
        // 已達 max_attempts=2 耗盡，不再無限卡死
        assert!(opener
            .step(true, false, false, false, t0 + Duration::from_millis(1200))
            .is_none());
        // 目標遺失後切換新目標，重設嘗試次數可再次出手
        assert!(opener
            .step(false, false, false, false, t0 + Duration::from_millis(1300))
            .is_none());
        assert!(opener
            .step(true, false, false, false, t0 + Duration::from_millis(1400))
            .is_some());
    }
}
