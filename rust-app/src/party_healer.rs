//! 5 人副本共用小隊掃描與全職業支援／補師模組（Phase 10，1:1 移植自 Python `party_healer.py`）。
//!
//! 設計原則：
//! 1. 底層共用感知（全域共設 `party_scanner`）：將單張小隊框架截圖切為 5 格，10 段評估血量與狀態
//!    （ok / absent / dead / out_of_range），容許名字文字與職責圖示造成的單格遮擋。
//! 2. 上層可插拔策略（專精獨立 `party_support`）：
//!    - `holy` / `direct_heal`：直覺反應補血（危急大補 → 多人團補 → 單體常規補 → 滿血交回輸出）。
//!    - `discipline` / `preventive_heal`：預鋪護盾／HoT 鎖定（危急硬拉 → 群補鎖定 → 單人護盾鎖定 → 交回打怪）。
//!    - `ally_utility`：隊友支援技能（誤導／保護／犧牲／援護），先救危急隊友，否則定期支援指定槽位。
//! 3. 兩段式安全施法：第一段選隊友（f1..f5）→ 間隔 `target_cast_gap_ms` → 第二段施放治療／輔助鍵；
//!    補完血且戰鬥中若無敵對目標，自動按 `assist_key` 切回主坦目標。

use crate::decision::CombatDispatch;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

const SEGMENTS: usize = 10;

// ============================================================================
// 設定結構與驗證
// ============================================================================

fn default_roi() -> String {
    "32,311,187,440".to_owned()
}
fn default_header_px() -> i32 {
    26
}
fn default_slots() -> usize {
    5
}
fn default_target_keys() -> Vec<String> {
    ["f1", "f2", "f3", "f4", "f5"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}
fn default_bar_top_ratio() -> f32 {
    0.22
}
fn default_bar_bottom_ratio() -> f32 {
    0.68
}
fn default_alive_brightness() -> u16 {
    55
}
fn default_oor_brightness() -> u16 {
    38
}
fn default_min_saturation() -> u16 {
    22
}

/// 全域共用小隊框架掃描設定（`global.party_scanner`）
#[derive(Debug, Clone, Deserialize)]
pub struct PartyScannerConfig {
    #[serde(default = "default_roi")]
    pub roi: String,
    #[serde(default = "default_header_px")]
    pub header_px: i32,
    #[serde(default = "default_slots")]
    pub slots: usize,
    #[serde(default = "default_target_keys")]
    pub target_keys: Vec<String>,
    #[serde(default = "default_bar_top_ratio")]
    pub bar_top_ratio: f32,
    #[serde(default = "default_bar_bottom_ratio")]
    pub bar_bottom_ratio: f32,
    #[serde(default = "default_alive_brightness")]
    pub alive_brightness: u16,
    #[serde(default = "default_oor_brightness")]
    pub oor_brightness: u16,
    #[serde(default = "default_min_saturation")]
    pub min_saturation: u16,
    #[serde(default)]
    #[allow(dead_code)]
    pub roi_calibrated: bool,
}

impl Default for PartyScannerConfig {
    fn default() -> Self {
        Self {
            roi: default_roi(),
            header_px: default_header_px(),
            slots: default_slots(),
            target_keys: default_target_keys(),
            bar_top_ratio: default_bar_top_ratio(),
            bar_bottom_ratio: default_bar_bottom_ratio(),
            alive_brightness: default_alive_brightness(),
            oor_brightness: default_oor_brightness(),
            min_saturation: default_min_saturation(),
            roi_calibrated: false,
        }
    }
}

fn default_strategy() -> String {
    "holy".to_owned()
}
fn default_support_slot() -> usize {
    1
}
fn default_emergency_key() -> String {
    "8".to_owned()
}
fn default_heal_key() -> String {
    "9".to_owned()
}
fn default_aoe_key() -> String {
    "0".to_owned()
}
fn default_shield_key() -> String {
    "7".to_owned()
}
fn default_assist_cd() -> u64 {
    800
}
fn default_emergency_pct() -> u8 {
    45
}
fn default_heal_pct() -> u8 {
    80
}
fn default_aoe_pct() -> u8 {
    80
}
fn default_aoe_min_count() -> usize {
    2
}
fn default_target_cast_gap() -> u64 {
    55
}
fn default_action_cd() -> u64 {
    350
}
fn default_shield_lock_sec() -> f32 {
    7.5
}
fn default_radiance_lock_sec() -> f32 {
    10.0
}

/// 職業專精層級的小隊支援／補血策略設定（`spec.party_support`）
#[derive(Debug, Clone, Deserialize)]
pub struct PartySupportConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_strategy")]
    pub strategy: String,
    #[serde(default = "default_support_slot")]
    pub support_slot: usize,
    #[serde(default = "default_emergency_key")]
    pub emergency_key: String,
    #[serde(default = "default_heal_key")]
    pub heal_key: String,
    #[serde(default = "default_aoe_key")]
    pub aoe_key: String,
    #[serde(default = "default_shield_key")]
    pub shield_key: String,
    #[serde(default)]
    pub assist_key: String,
    #[serde(default = "default_assist_cd")]
    pub assist_cooldown_ms: u64,
    #[serde(default = "default_emergency_pct")]
    pub emergency_pct: u8,
    #[serde(default = "default_heal_pct")]
    pub heal_pct: u8,
    #[serde(default = "default_aoe_pct")]
    pub aoe_pct: u8,
    #[serde(default = "default_aoe_min_count")]
    pub aoe_min_count: usize,
    #[serde(default = "default_target_cast_gap")]
    pub target_cast_gap_ms: u64,
    #[serde(default = "default_action_cd")]
    pub action_cooldown_ms: u64,
    #[serde(default = "default_shield_lock_sec")]
    pub shield_lock_sec: f32,
    #[serde(default = "default_radiance_lock_sec")]
    pub radiance_lock_sec: f32,
}

impl Default for PartySupportConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            strategy: default_strategy(),
            support_slot: default_support_slot(),
            emergency_key: default_emergency_key(),
            heal_key: default_heal_key(),
            aoe_key: default_aoe_key(),
            shield_key: default_shield_key(),
            assist_key: String::new(),
            assist_cooldown_ms: default_assist_cd(),
            emergency_pct: default_emergency_pct(),
            heal_pct: default_heal_pct(),
            aoe_pct: default_aoe_pct(),
            aoe_min_count: default_aoe_min_count(),
            target_cast_gap_ms: default_target_cast_gap(),
            action_cooldown_ms: default_action_cd(),
            shield_lock_sec: default_shield_lock_sec(),
            radiance_lock_sec: default_radiance_lock_sec(),
        }
    }
}

/// 解析並驗證小隊框架 ROI `'left,top,width,height'`
pub fn parse_roi(raw: &str) -> Result<(i32, i32, i32, i32), String> {
    let parts: Vec<&str> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 4 {
        return Err("小隊框架 ROI 格式需為 left,top,width,height 四個整數".to_owned());
    }
    let left: i32 = parts[0]
        .parse()
        .map_err(|_| "小隊框架 ROI left 必須為整數".to_owned())?;
    let top: i32 = parts[1]
        .parse()
        .map_err(|_| "小隊框架 ROI top 必須為整數".to_owned())?;
    let width: i32 = parts[2]
        .parse()
        .map_err(|_| "小隊框架 ROI width 必須為整數".to_owned())?;
    let height: i32 = parts[3]
        .parse()
        .map_err(|_| "小隊框架 ROI height 必須為整數".to_owned())?;
    if !(-100_000..=100_000).contains(&left) || !(-100_000..=100_000).contains(&top) {
        return Err("小隊框架 ROI 起始座標超出合理範圍".to_owned());
    }
    if !(20..=2000).contains(&width) || !(50..=2000).contains(&height) {
        return Err("小隊框架 ROI 寬高需介於 20–2000 / 50–2000 px".to_owned());
    }
    Ok((left, top, width, height))
}

fn validate_key(raw: &str, label: &str) -> Result<String, String> {
    let norm = raw.trim().to_ascii_lowercase();
    if norm.is_empty() || norm.len() > 24 || !norm.chars().all(|c| c.is_ascii_graphic()) {
        return Err(format!("{} 按鍵格式無效：「{}」", label, raw));
    }
    Ok(norm)
}

impl PartyScannerConfig {
    pub fn validate(&self) -> Result<(i32, i32, i32, i32), String> {
        let roi = parse_roi(&self.roi)?;
        if !(0..=120).contains(&self.header_px) {
            return Err("小隊標題列高度 header_px 需為 0–120 整數".to_owned());
        }
        if self.slots != 5 {
            return Err("小隊格數 slots 目前固定支援 5 人隊伍".to_owned());
        }
        if self.target_keys.len() != 5 {
            return Err("target_keys 必須剛好包含 5 個選隊友按鍵".to_owned());
        }
        let mut seen = HashSet::new();
        for (i, k) in self.target_keys.iter().enumerate() {
            let norm = validate_key(k, &format!("隊友 {} 按鍵", i + 1))?;
            if !seen.insert(norm) {
                return Err("5 個選隊友按鍵不可重複".to_owned());
            }
        }
        if !(0.0..=1.0).contains(&self.bar_top_ratio)
            || !(0.0..=1.0).contains(&self.bar_bottom_ratio)
            || self.bar_top_ratio >= self.bar_bottom_ratio
        {
            return Err("bar_top_ratio / bar_bottom_ratio 需介於 0.0–1.0 且上界小於下界".to_owned());
        }
        if self.alive_brightness > 255
            || self.oor_brightness > 255
            || self.min_saturation > 255
            || self.oor_brightness >= self.alive_brightness
        {
            return Err("小隊血條亮度／飽和度參數無效（需 0–255 且 oor < alive）".to_owned());
        }
        Ok(roi)
    }
}

impl PartySupportConfig {
    pub fn validate(&self, scanner: &PartyScannerConfig) -> Result<(), String> {
        if !matches!(
            self.strategy.as_str(),
            "holy" | "discipline" | "direct_heal" | "preventive_heal" | "ally_utility"
        ) {
            return Err(format!("不支援的小隊支援策略：「{}」", self.strategy));
        }
        if self.support_slot > 5 {
            return Err("support_slot 需為 0–5（0 代表自動選最低血量）".to_owned());
        }
        let ek = validate_key(&self.emergency_key, "緊急大補鍵")?;
        let hk = validate_key(&self.heal_key, "常規單補鍵")?;
        let ak = validate_key(&self.aoe_key, "群補／耀鍵")?;
        let sk = validate_key(&self.shield_key, "護盾／HoT 鍵")?;
        let skill_keys: HashSet<String> = [ek, hk, ak, sk].into_iter().collect();
        let target_keys: HashSet<String> = scanner
            .target_keys
            .iter()
            .map(|k| k.trim().to_ascii_lowercase())
            .collect();
        if !target_keys.is_disjoint(&skill_keys) {
            return Err("選隊友按鍵不可與治療／輔助技能鍵重複".to_owned());
        }
        if !self.assist_key.trim().is_empty() {
            let ask = validate_key(&self.assist_key, "協助目標鍵")?;
            if target_keys.contains(&ask) || skill_keys.contains(&ask) {
                return Err("協助目標鍵不可與選隊友或治療／輔助技能鍵重複".to_owned());
            }
        }
        if !(200..=5000).contains(&self.assist_cooldown_ms) {
            return Err("assist_cooldown_ms 需介於 200–5000 ms".to_owned());
        }
        for pct in [self.emergency_pct, self.heal_pct, self.aoe_pct] {
            if !(5..=100).contains(&pct) {
                return Err("血線百分比需介於 5–100".to_owned());
            }
        }
        if self.emergency_pct > self.heal_pct {
            return Err("緊急血線 emergency_pct 不可高於常規血線 heal_pct".to_owned());
        }
        if !(2..=5).contains(&self.aoe_min_count) {
            return Err("群補觸發人數 aoe_min_count 需介於 2–5".to_owned());
        }
        if !(15..=500).contains(&self.target_cast_gap_ms) {
            return Err("選目標與施法間隔 target_cast_gap_ms 需介於 15–500 ms".to_owned());
        }
        if !(80..=5000).contains(&self.action_cooldown_ms) {
            return Err("動作冷卻 action_cooldown_ms 需介於 80–5000 ms".to_owned());
        }
        if !(0.5..=60.0).contains(&self.shield_lock_sec)
            || !(0.5..=60.0).contains(&self.radiance_lock_sec)
        {
            return Err("shield_lock_sec / radiance_lock_sec 需介於 0.5–60.0 秒".to_owned());
        }
        Ok(())
    }
}

// ============================================================================
// 掃描結果與 10 段血條演算法
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartySlotState {
    Ok,
    Absent,
    Dead,
    OutOfRange,
}

#[derive(Debug, Clone)]
pub struct PartySlotScan {
    pub slot: usize, // 1..=5
    pub state: PartySlotState,
    pub hp_pct: u8,
}

/// 計算有效血條區段數：容許名字文字或職責圖示造成的單格遮擋，連續兩格暗段才視為真實缺血
fn count_filled_segments(seg_filled: &[bool; SEGMENTS]) -> usize {
    let mut filled = 0usize;
    let mut i = 0usize;
    while i < SEGMENTS {
        if seg_filled[i] {
            filled = i + 1;
            i += 1;
        } else if i + 1 < SEGMENTS && seg_filled[i + 1] {
            filled = i + 2;
            i += 2;
        } else {
            break;
        }
    }
    filled
}

/// 分析 BGRA 32-bit 小隊框架緩衝，回傳 5 格隊友血量與狀態
pub fn scan_party_bgra(
    bgra: &[u8],
    width: usize,
    height: usize,
    cfg: &PartyScannerConfig,
) -> Result<Vec<PartySlotScan>, String> {
    if width < 20 || height < cfg.slots * 4 || bgra.len() < width * height * 4 {
        return Err("小隊框架截圖尺寸不足，無法切分 5 格血條".to_owned());
    }
    let slots = cfg.slots;
    let header_px = (cfg.header_px.max(0) as usize).min(height.saturating_sub(slots * 4));
    let body_h = height - header_px;
    if body_h < slots * 4 {
        return Err("小隊框架扣除標題列後高度不足".to_owned());
    }

    let x0 = ((width as f32) * 0.06) as usize;
    let x1 = (((width as f32) * 0.94) as usize).max(x0 + SEGMENTS).min(width);
    let mut seg_edges = [0usize; SEGMENTS + 1];
    for (s, edge) in seg_edges.iter_mut().enumerate() {
        *edge = x0 + (x1 - x0) * s / SEGMENTS;
    }

    let alive_b = cfg.alive_brightness as f32;
    let oor_b = cfg.oor_brightness as f32;
    let min_sat = cfg.min_saturation as f32;
    // 牧師白色職業條飽和度低但亮度極高，額外放寬高亮度判定
    let white_b = (alive_b + 55.0).min(250.0);

    let mut results = Vec::with_capacity(slots);
    for idx in 0..slots {
        let y_start = header_px + (idx * body_h) / slots;
        let y_end = header_px + ((idx + 1) * body_h) / slots;
        let cell_h = y_end.saturating_sub(y_start);
        if cell_h == 0 {
            results.push(PartySlotScan {
                slot: idx + 1,
                state: PartySlotState::Absent,
                hp_pct: 0,
            });
            continue;
        }

        // 計算整格平均亮度（低於 16.0 代表空位）
        let mut cell_sum = 0.0_f64;
        let cell_px = (cell_h * width) as f64;
        for yy in y_start..y_end {
            let row_base = yy * width * 4;
            for xx in 0..width {
                let p = row_base + xx * 4;
                let b = bgra[p] as f64;
                let g = bgra[p + 1] as f64;
                let r = bgra[p + 2] as f64;
                cell_sum += (r + g + b) / 3.0;
            }
        }
        let cell_mean = cell_sum / cell_px.max(1.0);
        if cell_mean < 16.0 {
            results.push(PartySlotScan {
                slot: idx + 1,
                state: PartySlotState::Absent,
                hp_pct: 0,
            });
            continue;
        }

        let by0 = y_start + ((cell_h as f32) * cfg.bar_top_ratio) as usize;
        let by1 = (y_start + ((cell_h as f32) * cfg.bar_bottom_ratio) as usize)
            .max(by0 + 1)
            .min(y_end);

        let mut seg_filled = [false; SEGMENTS];
        let mut seg_brightness = [0.0_f32; SEGMENTS];

        for s in 0..SEGMENTS {
            let sx0 = seg_edges[s];
            let sx1 = seg_edges[s + 1];
            let mut total = 0usize;
            let mut hits = 0usize;
            let mut b_sum = 0.0_f32;
            for yy in by0..by1 {
                let row_base = yy * width * 4;
                for xx in sx0..sx1 {
                    let p = row_base + xx * 4;
                    let b = bgra[p] as f32;
                    let g = bgra[p + 1] as f32;
                    let r = bgra[p + 2] as f32;
                    let bright = (r + g + b) / 3.0;
                    let max_c = r.max(g).max(b);
                    let min_c = r.min(g).min(b);
                    let sat = max_c - min_c;
                    if bright >= alive_b && (sat >= min_sat || bright >= white_b) {
                        hits += 1;
                    }
                    b_sum += bright;
                    total += 1;
                }
            }
            if total > 0 {
                seg_filled[s] = (hits as f32 / total as f32) >= 0.35;
                seg_brightness[s] = b_sum / total as f32;
            }
        }

        let filled = count_filled_segments(&seg_filled);
        let left_b = seg_brightness[0];
        let max_b = seg_brightness
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);

        let (state, hp_pct) = if filled == 0 {
            if (oor_b <= left_b && left_b < alive_b) || (oor_b <= max_b && max_b < alive_b) {
                (PartySlotState::OutOfRange, 0)
            } else {
                (PartySlotState::Dead, 0)
            }
        } else {
            (PartySlotState::Ok, ((filled * 10).min(100)) as u8)
        };

        results.push(PartySlotScan {
            slot: idx + 1,
            state,
            hp_pct,
        });
    }

    Ok(results)
}

/// 格式化 5 格小隊血量摘要字串（例如 `P1:100%  P2:70%  P3:超距  P4:空位  P5:空位`）
pub fn format_party_status(slots: &[PartySlotScan]) -> String {
    slots
        .iter()
        .map(|s| match s.state {
            PartySlotState::Ok => format!("P{}:{}%", s.slot, s.hp_pct),
            PartySlotState::Absent => format!("P{}:空位", s.slot),
            PartySlotState::Dead => format!("P{}:死亡", s.slot),
            PartySlotState::OutOfRange => format!("P{}:超距", s.slot),
        })
        .collect::<Vec<_>>()
        .join("  ")
}

// ============================================================================
// 上層小隊補師／支援兩段式狀態機
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LockKind {
    None,
    Shield,
    Radiance,
}

struct PendingPartyCast {
    due: Instant,
    slot: usize,
    spell_key: String,
    reason: String,
    lock_kind: LockKind,
}

pub struct PartyHealerEngine {
    scanner: PartyScannerConfig,
    support: PartySupportConfig,
    pending_cast: Option<PendingPartyCast>,
    next_action_at: Option<Instant>,
    next_assist_at: Option<Instant>,
    shield_lock_until: BTreeMap<usize, Instant>,
    radiance_lock_until: Option<Instant>,
    pub last_reason: String,
}

impl PartyHealerEngine {
    pub fn new(scanner: PartyScannerConfig, support: PartySupportConfig) -> Self {
        Self {
            scanner,
            support,
            pending_cast: None,
            next_action_at: None,
            next_assist_at: None,
            shield_lock_until: BTreeMap::new(),
            radiance_lock_until: None,
            last_reason: "idle".to_owned(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.support.enabled
    }

    pub fn reset(&mut self) {
        self.pending_cast = None;
        self.next_action_at = None;
        self.next_assist_at = None;
        self.shield_lock_until.clear();
        self.radiance_lock_until = None;
        self.last_reason = "idle".to_owned();
    }

    fn select_plan(
        &self,
        active_slots: &[&PartySlotScan],
        now: Instant,
    ) -> Option<(usize, String, String, LockKind)> {
        let lowest = *active_slots
            .iter()
            .min_by_key(|s| (s.hp_pct, s.slot))?;
        let aoe_hurt_count = active_slots
            .iter()
            .filter(|s| s.hp_pct < self.support.aoe_pct)
            .count();

        match self.support.strategy.as_str() {
            "holy" | "direct_heal" => {
                let prefix = if self.support.strategy == "holy" {
                    "holy"
                } else {
                    "direct"
                };
                if lowest.hp_pct < self.support.emergency_pct {
                    return Some((
                        lowest.slot,
                        self.support.emergency_key.clone(),
                        format!("{}_emergency", prefix),
                        LockKind::None,
                    ));
                }
                if aoe_hurt_count >= self.support.aoe_min_count {
                    return Some((
                        lowest.slot,
                        self.support.aoe_key.clone(),
                        format!("{}_aoe", prefix),
                        LockKind::None,
                    ));
                }
                if lowest.hp_pct < self.support.heal_pct {
                    return Some((
                        lowest.slot,
                        self.support.heal_key.clone(),
                        format!("{}_single", prefix),
                        LockKind::None,
                    ));
                }
                None
            }
            "discipline" | "preventive_heal" => {
                let prefix = if self.support.strategy == "discipline" {
                    "disc"
                } else {
                    "prev"
                };
                if lowest.hp_pct < self.support.emergency_pct {
                    return Some((
                        lowest.slot,
                        self.support.emergency_key.clone(),
                        format!("{}_emergency", prefix),
                        LockKind::None,
                    ));
                }
                let rad_ready = self
                    .radiance_lock_until
                    .map(|t| now >= t)
                    .unwrap_or(true);
                if aoe_hurt_count >= self.support.aoe_min_count && rad_ready {
                    return Some((
                        lowest.slot,
                        self.support.aoe_key.clone(),
                        format!("{}_radiance", prefix),
                        LockKind::Radiance,
                    ));
                }
                let target = active_slots
                    .iter()
                    .filter(|s| {
                        s.hp_pct < self.support.heal_pct
                            && self
                                .shield_lock_until
                                .get(&s.slot)
                                .map(|t| now >= *t)
                                .unwrap_or(true)
                    })
                    .min_by_key(|s| (s.hp_pct, s.slot))
                    .copied()?;
                Some((
                    target.slot,
                    self.support.shield_key.clone(),
                    format!("{}_shield", prefix),
                    LockKind::Shield,
                ))
            }
            // ally_utility：先救危急隊友，否則對指定槽位（預設 P1 主坦）定期施放輔助鍵
            _ => {
                if lowest.hp_pct < self.support.emergency_pct {
                    return Some((
                        lowest.slot,
                        self.support.emergency_key.clone(),
                        "utility_emergency".to_owned(),
                        LockKind::None,
                    ));
                }
                let preferred = self.support.support_slot;
                let target = if preferred > 0 {
                    active_slots
                        .iter()
                        .copied()
                        .find(|s| s.slot == preferred)
                        .unwrap_or(lowest)
                } else {
                    lowest
                };
                let ready = self
                    .shield_lock_until
                    .get(&target.slot)
                    .map(|t| now >= *t)
                    .unwrap_or(true);
                if ready {
                    Some((
                        target.slot,
                        self.support.shield_key.clone(),
                        "utility_support".to_owned(),
                        LockKind::Shield,
                    ))
                } else {
                    None
                }
            }
        }
    }

    /// 根據最新 5 格掃描結果決定下一個兩段式動作（選隊友 → 施法）
    pub fn decide(
        &mut self,
        scan_results: &[PartySlotScan],
        now: Instant,
        is_casting: bool,
    ) -> Option<CombatDispatch> {
        if !self.support.enabled {
            self.last_reason = "disabled".to_owned();
            return None;
        }
        if is_casting {
            self.pending_cast = None;
            self.last_reason = "casting_pause".to_owned();
            return None;
        }

        // 第二段：選隊友間隔已到，送出治療／護盾／輔助鍵
        if let Some(pending) = &self.pending_cast {
            if now < pending.due {
                return None;
            }
        }
        if let Some(pending) = self.pending_cast.take() {
            self.next_action_at =
                Some(now + Duration::from_millis(self.support.action_cooldown_ms));
            match pending.lock_kind {
                LockKind::Shield => {
                    self.shield_lock_until.insert(
                        pending.slot,
                        now + Duration::from_secs_f32(self.support.shield_lock_sec),
                    );
                }
                LockKind::Radiance => {
                    self.radiance_lock_until =
                        Some(now + Duration::from_secs_f32(self.support.radiance_lock_sec));
                }
                LockKind::None => {}
            }
            self.last_reason = pending.reason;
            return Some(CombatDispatch {
                node_name: format!("Party_Heal_{}", pending.slot),
                action: "tap".to_owned(),
                key: pending.spell_key,
                delay_ms: 0,
            });
        }

        if self.next_action_at.map(|t| now < t).unwrap_or(false) {
            return None;
        }

        let active_slots: Vec<&PartySlotScan> = scan_results
            .iter()
            .filter(|s| s.state == PartySlotState::Ok)
            .collect();
        if active_slots.is_empty() {
            self.last_reason = "no_active_party".to_owned();
            return None;
        }

        let Some((slot, spell_key, reason, lock_kind)) = self.select_plan(&active_slots, now) else {
            self.last_reason = "party_healthy_or_locked".to_owned();
            return None;
        };

        let target_key = self
            .scanner
            .target_keys
            .get(slot.saturating_sub(1))
            .cloned()
            .unwrap_or_else(|| "f1".to_owned());
        self.pending_cast = Some(PendingPartyCast {
            due: now + Duration::from_millis(self.support.target_cast_gap_ms),
            slot,
            spell_key,
            reason: reason.clone(),
            lock_kind,
        });
        self.last_reason = format!("{}_target", reason);
        Some(CombatDispatch {
            node_name: format!("Party_Target_{}", slot),
            action: "tap".to_owned(),
            key: target_key,
            delay_ms: 0,
        })
    }

    /// 隊伍健康且戰鬥中卻沒有敵對目標時，自動按 `assist_key` 切回主坦目標繼續輸出
    pub fn decide_assist(
        &mut self,
        has_target: bool,
        in_combat: bool,
        now: Instant,
        is_casting: bool,
    ) -> Option<CombatDispatch> {
        let assist = self.support.assist_key.trim();
        if !self.support.enabled
            || assist.is_empty()
            || has_target
            || !in_combat
            || is_casting
            || self.pending_cast.is_some()
        {
            return None;
        }
        if self.next_action_at.map(|t| now < t).unwrap_or(false)
            || self.next_assist_at.map(|t| now < t).unwrap_or(false)
        {
            return None;
        }
        self.next_assist_at = Some(now + Duration::from_millis(self.support.assist_cooldown_ms));
        self.last_reason = "assist_target".to_owned();
        Some(CombatDispatch {
            node_name: "Party_Assist".to_owned(),
            action: "tap".to_owned(),
            key: assist.to_owned(),
            delay_ms: 0,
        })
    }
}

/// 傳回主控台 UI 顯示的小隊補師即時快照
#[derive(Debug, Clone, Default)]
pub struct PartyHealerSnapshot {
    pub enabled: bool,
    pub strategy: String,
    pub status_line: String,
    pub last_reason: String,
    pub action_count: u64,
}

// ============================================================================
// 單元測試
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn make_party_frame(slot_colors: [(u8, u8, u8, usize); 5]) -> (Vec<u8>, usize, usize) {
        let width = 100usize;
        let header = 20usize;
        let cell_h = 40usize;
        let height = header + cell_h * 5;
        let mut bgra = vec![0u8; width * height * 4];

        for (idx, (r, g, b, fill_pct)) in slot_colors.iter().enumerate() {
            let y0 = header + idx * cell_h;
            let y1 = y0 + cell_h;
            // 背景深灰（非空位時底色亮度 25，空位為 0）
            let bg_val = if *r == 0 && *g == 0 && *b == 0 { 0u8 } else { 25u8 };
            for yy in y0..y1 {
                for xx in 0..width {
                    let p = (yy * width + xx) * 4;
                    bgra[p] = bg_val;
                    bgra[p + 1] = bg_val;
                    bgra[p + 2] = bg_val;
                    bgra[p + 3] = 255;
                }
            }
            if *fill_pct > 0 {
                let by0 = y0 + 8;
                let by1 = y0 + 28;
                let fill_x = (width * (*fill_pct)) / 100;
                for yy in by0..by1 {
                    for xx in 0..fill_x.min(width) {
                        let p = (yy * width + xx) * 4;
                        bgra[p] = *b;
                        bgra[p + 1] = *g;
                        bgra[p + 2] = *r;
                        bgra[p + 3] = 255;
                    }
                }
            }
        }
        (bgra, width, height)
    }

    #[test]
    fn scanner_detects_ok_dead_oor_and_absent_slots() {
        let mut scanner = PartyScannerConfig::default();
        scanner.header_px = 20;
        let (bgra, w, h) = make_party_frame([
            (30, 220, 60, 100), // P1: 100% 滿血綠條
            (30, 220, 60, 50),  // P2: ~50% 半血
            (44, 44, 44, 100),  // P3: 亮度 44 介於 oor(38)..alive(55) → 超距
            (25, 25, 25, 0),    // P4: 底色 25 無血條 → 死亡
            (0, 0, 0, 0),       // P5: 全黑 → 空位
        ]);
        let res = scan_party_bgra(&bgra, w, h, &scanner).expect("掃描應成功");
        assert_eq!(res.len(), 5);
        assert_eq!(res[0].state, PartySlotState::Ok);
        assert_eq!(res[0].hp_pct, 100);
        assert_eq!(res[1].state, PartySlotState::Ok);
        assert!(res[1].hp_pct <= 60 && res[1].hp_pct >= 40);
        assert_eq!(res[2].state, PartySlotState::OutOfRange);
        assert_eq!(res[3].state, PartySlotState::Dead);
        assert_eq!(res[4].state, PartySlotState::Absent);
    }

    #[test]
    fn holy_strategy_runs_two_phase_target_then_cast() {
        let scanner = PartyScannerConfig::default();
        let mut support = PartySupportConfig::default();
        support.enabled = true;
        support.strategy = "holy".to_owned();
        support.emergency_pct = 45;
        support.emergency_key = "8".to_owned();
        support.target_cast_gap_ms = 50;
        support.validate(&scanner).expect("補師設定應合法");

        let mut eng = PartyHealerEngine::new(scanner, support);
        let t0 = Instant::now();
        let scan = vec![
            PartySlotScan { slot: 1, state: PartySlotState::Ok, hp_pct: 90 },
            PartySlotScan { slot: 2, state: PartySlotState::Ok, hp_pct: 30 },
        ];

        // 第一段：選中危急隊友 P2 (f2)
        let d1 = eng.decide(&scan, t0, false).expect("應先送出選隊友鍵");
        assert_eq!(d1.node_name, "Party_Target_2");
        assert_eq!(d1.key, "f2");

        // 間隔未滿 50ms 不送第二段
        assert!(eng.decide(&scan, t0 + Duration::from_millis(20), false).is_none());

        // 滿 50ms 送出緊急大補鍵 (8)
        let d2 = eng
            .decide(&scan, t0 + Duration::from_millis(60), false)
            .expect("應送出大補鍵");
        assert_eq!(d2.node_name, "Party_Heal_2");
        assert_eq!(d2.key, "8");
    }

    #[test]
    fn discipline_locks_shield_and_assists_target_in_combat() {
        let scanner = PartyScannerConfig::default();
        let mut support = PartySupportConfig::default();
        support.enabled = true;
        support.strategy = "discipline".to_owned();
        support.heal_pct = 80;
        support.shield_key = "7".to_owned();
        support.assist_key = "t".to_owned();
        support.shield_lock_sec = 7.5;
        support.target_cast_gap_ms = 30;
        support.action_cooldown_ms = 100;
        support.validate(&scanner).expect("戒律設定應合法");

        let mut eng = PartyHealerEngine::new(scanner, support);
        let t0 = Instant::now();
        let scan = vec![PartySlotScan {
            slot: 1,
            state: PartySlotState::Ok,
            hp_pct: 70,
        }];

        // 兩段式上盾
        assert_eq!(eng.decide(&scan, t0, false).unwrap().key, "f1");
        assert_eq!(
            eng.decide(&scan, t0 + Duration::from_millis(40), false)
                .unwrap()
                .key,
            "7"
        );

        // 護盾鎖定期內不再重覆套盾，交回輸出
        assert!(eng
            .decide(&scan, t0 + Duration::from_millis(200), false)
            .is_none());

        // 戰鬥中無敵對目標時自動按 assist_key 切回主坦目標
        let assist = eng
            .decide_assist(false, true, t0 + Duration::from_millis(200), false)
            .expect("應觸發 assist_key");
        assert_eq!(assist.key, "t");
    }
}
