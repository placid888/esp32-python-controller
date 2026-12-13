//! 實戰安全防護閘門（1:1 移植自 Python `heartbeat_guard.py`、`identity_guard.py`、`cast_guard.py`）。
//!
//! 職責單一：純邏輯與狀態機判定，不直接操作視窗、網路或截圖 API，便於在背景視覺執行緒與單元測試中重用。
//! 三道防呆閘門：
//! 1. Heartbeat Guard（心跳監控）：偵測插件白／橘交替閃爍，停格或被遮擋時立刻暫停送鍵。
//! 2. Identity Guard（角色身分比對）：解碼插件 v4.3 的 56 格四階色條（CRC-8），職業或專精不符時暫停送鍵。
//! 3. Cast Guard（施法防打斷）：偵測讀條／引導施法中，僅放行白名單內的容許穿插鍵（如打斷／順發保命）。

use serde::Deserialize;
use std::time::{Duration, Instant};

// ============================================================================
// 共用輔助
// ============================================================================

/// 採樣模式對應像素邊長（無效值一律拒絕）
pub fn sample_mode_size(mode: &str) -> Result<i32, String> {
    match mode {
        "single_pixel" => Ok(1),
        "3x3" => Ok(3),
        "5x5" => Ok(5),
        other => Err(format!("不支援的 sample_mode：「{}」（需為 single_pixel / 3x3 / 5x5）", other)),
    }
}

/// 統一的安全防護事件（供背景執行緒回報給主控台紀錄區）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardEvent {
    HeartbeatOk { recovered: bool },
    HeartbeatLost { reason: String, was_alive: bool },
    IdentityUnknown,
    IdentityOk { recovered: bool, summary: String },
    IdentityMismatch { summary: String, expected: String, reason: String },
}

// ============================================================================
// 1. Heartbeat Guard（插件心跳監控）
// ============================================================================

pub const HEARTBEAT_WHITE: (u8, u8, u8) = (255, 255, 255);
pub const HEARTBEAT_ORANGE: (u8, u8, u8) = (255, 128, 0);

fn default_true() -> bool {
    true
}
fn default_hb_x() -> i32 {
    392
}
fn default_hb_y() -> i32 {
    166
}
fn default_hb_sample_mode() -> String {
    "3x3".to_owned()
}
fn default_hb_tolerance() -> u16 {
    40
}
fn default_hb_timeout_ms() -> u64 {
    1000
}

#[derive(Debug, Clone, Deserialize)]
pub struct HeartbeatGuardConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_hb_x")]
    pub x: i32,
    #[serde(default = "default_hb_y")]
    pub y: i32,
    #[serde(default = "default_hb_sample_mode")]
    pub sample_mode: String,
    #[serde(default = "default_hb_tolerance")]
    pub tolerance: u16,
    #[serde(default = "default_hb_timeout_ms")]
    pub timeout_ms: u64,
}

impl Default for HeartbeatGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            x: default_hb_x(),
            y: default_hb_y(),
            sample_mode: default_hb_sample_mode(),
            tolerance: default_hb_tolerance(),
            timeout_ms: default_hb_timeout_ms(),
        }
    }
}

impl HeartbeatGuardConfig {
    /// 驗證心跳設定欄位範圍，避免異常值導致靜默失效
    pub fn validate(&self) -> Result<(), String> {
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("heartbeat_guard 座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.tolerance > 100 {
            return Err("heartbeat_guard.tolerance 需介於 0–100".to_owned());
        }
        if !(100..=5000).contains(&self.timeout_ms) {
            return Err("heartbeat_guard.timeout_ms 需介於 100–5000".to_owned());
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatColor {
    White,
    Orange,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatState {
    Disabled,
    Waiting,
    Alive,
    Lost,
}

impl HeartbeatState {
    pub fn label(self) -> &'static str {
        match self {
            HeartbeatState::Disabled => "已停用",
            HeartbeatState::Waiting => "等待心跳",
            HeartbeatState::Alive => "正常跳動",
            HeartbeatState::Lost => "心跳中斷",
        }
    }
}

fn rgb_near(rgb: (u8, u8, u8), target: (u8, u8, u8), tol: u16) -> bool {
    let dr = (rgb.0 as i32 - target.0 as i32).unsigned_abs() as u16;
    let dg = (rgb.1 as i32 - target.1 as i32).unsigned_abs() as u16;
    let db = (rgb.2 as i32 - target.2 as i32).unsigned_abs() as u16;
    dr <= tol && dg <= tol && db <= tol
}

/// 多數像素為白 → White；多數為橘 → Orange；否則 Other。
pub fn classify_heartbeat(pixels: &[(u8, u8, u8)], tolerance: u16) -> HeartbeatColor {
    if pixels.is_empty() {
        return HeartbeatColor::Other;
    }
    let white = pixels
        .iter()
        .filter(|&&p| rgb_near(p, HEARTBEAT_WHITE, tolerance))
        .count();
    let orange = pixels
        .iter()
        .filter(|&&p| rgb_near(p, HEARTBEAT_ORANGE, tolerance))
        .count();
    let need = pixels.len() / 2 + 1;
    if white >= need {
        HeartbeatColor::White
    } else if orange >= need {
        HeartbeatColor::Orange
    } else {
        HeartbeatColor::Other
    }
}

#[derive(Debug, Clone)]
pub struct HeartbeatObservation {
    pub alive: bool,
    pub state: HeartbeatState,
    pub actual_rgb: (u8, u8, u8),
    pub ms_since_change: Option<u64>,
    pub event: Option<GuardEvent>,
}

/// 插件心跳狀態機（與 Python `HeartbeatMonitor` 語意一致）
pub struct HeartbeatMonitor {
    cfg: HeartbeatGuardConfig,
    last_color: Option<HeartbeatColor>,
    last_change: Option<Instant>,
    started: Option<Instant>,
    state: HeartbeatState,
    lost_reported: bool,
}

impl HeartbeatMonitor {
    pub fn new(cfg: HeartbeatGuardConfig) -> Self {
        let initial = if cfg.enabled {
            HeartbeatState::Waiting
        } else {
            HeartbeatState::Disabled
        };
        Self {
            cfg,
            last_color: None,
            last_change: None,
            started: None,
            state: initial,
            lost_reported: false,
        }
    }

    pub fn config(&self) -> &HeartbeatGuardConfig {
        &self.cfg
    }

    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.last_color = None;
        self.last_change = None;
        self.started = None;
        self.state = if self.cfg.enabled {
            HeartbeatState::Waiting
        } else {
            HeartbeatState::Disabled
        };
        self.lost_reported = false;
    }

    pub fn observe_pixels(&mut self, pixels: &[(u8, u8, u8)], now: Instant) -> HeartbeatObservation {
        if !self.cfg.enabled {
            return HeartbeatObservation {
                alive: true,
                state: HeartbeatState::Disabled,
                actual_rgb: (0, 0, 0),
                ms_since_change: None,
                event: None,
            };
        }

        let started = *self.started.get_or_insert(now);
        let color = classify_heartbeat(pixels, self.cfg.tolerance);

        // 必須看到白 ↔ 橘交替才更新 last_change（單純白色會與目標色塊混淆）
        if matches!(color, HeartbeatColor::White | HeartbeatColor::Orange)
            && matches!(
                self.last_color,
                Some(HeartbeatColor::White | HeartbeatColor::Orange)
            )
            && Some(color) != self.last_color
        {
            self.last_change = Some(now);
        }
        self.last_color = Some(color);

        let timeout = Duration::from_millis(self.cfg.timeout_ms);
        let alive = matches!(color, HeartbeatColor::White | HeartbeatColor::Orange)
            && self
                .last_change
                .map(|t| now.saturating_duration_since(t) <= timeout)
                .unwrap_or(false);

        let mut event = None;
        if alive {
            if self.state != HeartbeatState::Alive {
                event = Some(GuardEvent::HeartbeatOk {
                    recovered: self.state == HeartbeatState::Lost,
                });
            }
            self.state = HeartbeatState::Alive;
            self.lost_reported = false;
        } else if self.state == HeartbeatState::Alive {
            self.state = HeartbeatState::Lost;
            event = Some(GuardEvent::HeartbeatLost {
                reason: self.lost_reason(color, now),
                was_alive: true,
            });
            self.lost_reported = true;
        } else if !self.lost_reported && now.saturating_duration_since(started) > timeout {
            self.state = HeartbeatState::Lost;
            event = Some(GuardEvent::HeartbeatLost {
                reason: self.lost_reason(color, now),
                was_alive: false,
            });
            self.lost_reported = true;
        }

        let middle = if pixels.is_empty() {
            (0, 0, 0)
        } else {
            pixels[pixels.len() / 2]
        };
        let ms_since_change = self
            .last_change
            .map(|t| now.saturating_duration_since(t).as_millis() as u64);

        HeartbeatObservation {
            alive,
            state: self.state,
            actual_rgb: middle,
            ms_since_change,
            event,
        }
    }

    fn lost_reason(&self, color: HeartbeatColor, now: Instant) -> String {
        if color == HeartbeatColor::Other {
            return format!(
                "心跳色塊 ({},{}) 看不到白／橘色（插件未啟用 v4.1、位置不對或被擋住）",
                self.cfg.x, self.cfg.y
            );
        }
        match self.last_change {
            None => "心跳色塊沒有閃爍（插件可能沒有更新）".to_owned(),
            Some(t) => format!(
                "心跳已 {}ms 沒有變化（插件停止更新或畫面凍結）",
                now.saturating_duration_since(t).as_millis()
            ),
        }
    }
}

// ============================================================================
// 2. Identity Guard（角色身分色條比對，插件 v4.3）
// ============================================================================

pub const IDENTITY_CELLS: usize = 56;
pub const IDENTITY_CELL_W: i32 = 4;
pub const IDENTITY_LEVEL_STEP: i32 = 85;
pub const IDENTITY_SYNC: [(u8, u8, u8); 2] = [(3, 0, 3), (0, 3, 3)];
pub const IDENTITY_MAGIC: u8 = 0x45; // 'E'
pub const IDENTITY_VERSION: u8 = 1;
#[allow(dead_code)]
pub const IDENTITY_MAX_PAYLOAD: usize = (IDENTITY_CELLS - 2) * 6 / 8 - 4; // 36 bytes

fn default_id_x() -> i32 {
    412
}
fn default_id_y() -> i32 {
    166
}
fn default_id_tolerance() -> u16 {
    30
}
fn default_id_interval_ms() -> u64 {
    250
}
fn default_id_confirm_reads() -> u32 {
    2
}

#[derive(Debug, Clone, Deserialize)]
pub struct IdentityGuardConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_id_x")]
    pub x: i32,
    #[serde(default = "default_id_y")]
    pub y: i32,
    #[serde(default = "default_id_tolerance")]
    pub tolerance: u16,
    #[serde(default = "default_id_interval_ms")]
    pub interval_ms: u64,
    #[serde(default = "default_id_confirm_reads")]
    pub confirm_reads: u32,
}

impl Default for IdentityGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            x: default_id_x(),
            y: default_id_y(),
            tolerance: default_id_tolerance(),
            interval_ms: default_id_interval_ms(),
            confirm_reads: default_id_confirm_reads(),
        }
    }
}

impl IdentityGuardConfig {
    /// 驗證身分色條設定範圍
    pub fn validate(&self) -> Result<(), String> {
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("identity_guard 座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.tolerance > 42 {
            return Err("identity_guard.tolerance 需介於 0–42".to_owned());
        }
        if !(50..=5000).contains(&self.interval_ms) {
            return Err("identity_guard.interval_ms 需介於 50–5000".to_owned());
        }
        if !(1..=10).contains(&self.confirm_reads) {
            return Err("identity_guard.confirm_reads 需介於 1–10".to_owned());
        }
        Ok(())
    }

    pub fn strip_width(&self) -> i32 {
        (IDENTITY_CELLS as i32) * IDENTITY_CELL_W
    }
}

/// 魔獸職業 ID 轉設定檔 key
pub fn class_id_to_key(class_id: u8) -> &'static str {
    match class_id {
        1 => "warrior",
        2 => "paladin",
        3 => "hunter",
        4 => "rogue",
        5 => "priest",
        6 => "death_knight",
        7 => "shaman",
        8 => "mage",
        9 => "warlock",
        10 => "monk",
        11 => "druid",
        12 => "demon_hunter",
        13 => "evoker",
        _ => "",
    }
}

/// 職業 key 轉繁體中文名稱
pub fn class_key_zh(class_key: &str) -> &str {
    match class_key {
        "warrior" => "戰士",
        "paladin" => "聖騎士",
        "hunter" => "獵人",
        "rogue" => "盜賊",
        "priest" => "牧師",
        "death_knight" => "死亡騎士",
        "shaman" => "薩滿",
        "mage" => "法師",
        "warlock" => "術士",
        "monk" => "武僧",
        "druid" => "德魯伊",
        "demon_hunter" => "惡魔獵人",
        "evoker" => "喚能師",
        "" => "未知",
        other => other,
    }
}

/// WoW specID 轉 `(職業 key, 專精 key)`
pub fn spec_id_to_key(spec_id: u16) -> Option<(&'static str, &'static str)> {
    match spec_id {
        71 => Some(("warrior", "arms")),
        72 => Some(("warrior", "fury")),
        73 => Some(("warrior", "protection")),
        65 => Some(("paladin", "holy")),
        66 => Some(("paladin", "protection")),
        70 => Some(("paladin", "retribution")),
        253 => Some(("hunter", "beast_mastery")),
        254 => Some(("hunter", "marksmanship")),
        255 => Some(("hunter", "survival")),
        259 => Some(("rogue", "assassination")),
        260 => Some(("rogue", "outlaw")),
        261 => Some(("rogue", "subtlety")),
        256 => Some(("priest", "discipline")),
        257 => Some(("priest", "holy")),
        258 => Some(("priest", "shadow")),
        250 => Some(("death_knight", "blood")),
        251 => Some(("death_knight", "frost")),
        252 => Some(("death_knight", "unholy")),
        262 => Some(("shaman", "elemental")),
        263 => Some(("shaman", "enhancement")),
        264 => Some(("shaman", "restoration")),
        62 => Some(("mage", "arcane")),
        63 => Some(("mage", "fire")),
        64 => Some(("mage", "frost")),
        265 => Some(("warlock", "affliction")),
        266 => Some(("warlock", "demonology")),
        267 => Some(("warlock", "destruction")),
        268 => Some(("monk", "brewmaster")),
        269 => Some(("monk", "windwalker")),
        270 => Some(("monk", "mistweaver")),
        102 => Some(("druid", "balance")),
        103 => Some(("druid", "feral")),
        104 => Some(("druid", "guardian")),
        105 => Some(("druid", "restoration")),
        577 => Some(("demon_hunter", "havoc")),
        581 => Some(("demon_hunter", "vengeance")),
        1480 => Some(("demon_hunter", "devourer")),
        1467 => Some(("evoker", "devastation")),
        1468 => Some(("evoker", "preservation")),
        1473 => Some(("evoker", "augmentation")),
        _ => None,
    }
}

/// 判斷是否為低等級尚未選擇專精的新手 specID
pub fn is_starter_spec(spec_id: u16) -> bool {
    matches!(
        spec_id,
        0 | 1444
            | 1446
            | 1447
            | 1448
            | 1449
            | 1450
            | 1451
            | 1452
            | 1453
            | 1454
            | 1455
            | 1456
            | 1465
    )
}

/// CRC-8（多項式 0x07，與插件 `ESP32AssistBlocks_Identity.lua` 一致）
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc: u8 = 0;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// 將 RGB 量化為 0..=3 四階；任一通道與最近階差超過 tolerance 即回傳 None。
pub fn quantize_rgb(rgb: (u8, u8, u8), tolerance: u16) -> Option<(u8, u8, u8)> {
    let quantize_ch = |v: u8| -> Option<u8> {
        let lv = ((v as f32) / (IDENTITY_LEVEL_STEP as f32)).round() as i32;
        let lv = lv.clamp(0, 3);
        let diff = (v as i32 - lv * IDENTITY_LEVEL_STEP).unsigned_abs() as u16;
        if diff > tolerance {
            None
        } else {
            Some(lv as u8)
        }
    };
    Some((
        quantize_ch(rgb.0)?,
        quantize_ch(rgb.1)?,
        quantize_ch(rgb.2)?,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerIdentity {
    pub class_id: u8,
    pub class_key: String,
    pub spec_id: u16,
    pub spec_key: String,
    pub starter_spec: bool,
    pub level: u8,
    pub hero: String,
    pub name: String,
}

impl PlayerIdentity {
    /// 產生人類可讀的角色身分摘要（例如「獵人王／獵人／beast_mastery」）
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        parts.push(if self.name.is_empty() {
            "?".to_owned()
        } else {
            self.name.clone()
        });
        parts.push(class_key_zh(&self.class_key).to_owned());
        if !self.spec_key.is_empty() {
            parts.push(self.spec_key.clone());
        } else if self.starter_spec {
            parts.push("未選專精".to_owned());
        }
        if !self.hero.is_empty() {
            parts.push(self.hero.clone());
        }
        parts.join("／")
    }
}

/// 共用色條訊框解碼（身分 'E'、拾取、傷害 'D' 皆同格式）：
/// `[同步碼 2 格][magic][版本][長度][資料][CRC-8]`，每格 6 bits。同步碼、magic、版本、長度或 CRC 不符回傳 None。
pub fn decode_frame_cells(cells: &[Option<(u8, u8, u8)>], magic: u8) -> Option<Vec<u8>> {
    if cells.len() < IDENTITY_CELLS {
        return None;
    }
    if cells[0] != Some(IDENTITY_SYNC[0]) || cells[1] != Some(IDENTITY_SYNC[1]) {
        return None;
    }
    // 每格 6 bits，54 格共 324 bits = 40 bytes（餘 4 bits 補 0）
    let mut bit_acc: u32 = 0;
    let mut bit_cnt: u32 = 0;
    let mut raw = Vec::with_capacity(40);
    for cell in &cells[2..IDENTITY_CELLS] {
        let (r, g, b) = (*cell)?;
        let val = ((r as u32 & 3) << 4) | ((g as u32 & 3) << 2) | (b as u32 & 3);
        bit_acc = (bit_acc << 6) | val;
        bit_cnt += 6;
        while bit_cnt >= 8 {
            bit_cnt -= 8;
            raw.push(((bit_acc >> bit_cnt) & 0xFF) as u8);
        }
    }
    if raw.len() < 4 || raw[0] != magic || raw[1] != IDENTITY_VERSION {
        return None;
    }
    let payload_len = raw[2] as usize;
    if 3 + payload_len + 1 > raw.len() {
        return None;
    }
    let body = &raw[..3 + payload_len];
    if crc8(body) != raw[3 + payload_len] {
        return None;
    }
    Some(raw[3..3 + payload_len].to_vec())
}

/// 把資料編成色條格（與插件、Python `identity_guard.frame_to_cells` 相同；測試與模擬用）
#[cfg_attr(not(test), allow(dead_code))]
pub fn frame_to_cells(magic: u8, payload: &[u8]) -> Vec<Option<(u8, u8, u8)>> {
    let mut data = vec![magic, IDENTITY_VERSION, payload.len() as u8];
    data.extend_from_slice(payload);
    data.push(crc8(&data));
    let mut bits: Vec<u8> = data
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1))
        .collect();
    bits.resize((IDENTITY_CELLS - 2) * 6, 0);
    let mut cells = vec![Some(IDENTITY_SYNC[0]), Some(IDENTITY_SYNC[1])];
    for chunk in bits.chunks(6).take(IDENTITY_CELLS - 2) {
        let v = chunk.iter().fold(0u8, |acc, b| (acc << 1) | b);
        cells.push(Some((v >> 4, (v >> 2) & 3, v & 3)));
    }
    cells
}

/// 從 56 格量化後的四階色條解碼角色身分；同步碼、magic、版本、長度或 CRC-8 不符即回傳 None。
pub fn decode_identity_cells(cells: &[Option<(u8, u8, u8)>]) -> Option<PlayerIdentity> {
    let payload_vec = decode_frame_cells(cells, IDENTITY_MAGIC)?;
    let payload = &payload_vec[..];
    if payload.len() < 5 {
        return None;
    }
    let hero_len = payload[4] as usize;
    if 5 + hero_len > payload.len() {
        return None;
    }
    let hero = String::from_utf8_lossy(&payload[5..5 + hero_len]).into_owned();
    let name = String::from_utf8_lossy(&payload[5 + hero_len..]).into_owned();
    let class_id = payload[0];
    let spec_id = u16::from_be_bytes([payload[1], payload[2]]);
    let class_key = class_id_to_key(class_id).to_owned();
    let spec_key = match spec_id_to_key(spec_id) {
        Some((mapped_cls, mapped_spec)) if mapped_cls == class_key => mapped_spec.to_owned(),
        _ => String::new(),
    };

    Some(PlayerIdentity {
        class_id,
        class_key,
        spec_id,
        spec_key,
        starter_spec: is_starter_spec(spec_id),
        level: payload[3],
        hero,
        name,
    })
}

/// 比對遊戲角色身分與設定檔預期的職業／專精。
pub fn compare_identity(
    identity: &PlayerIdentity,
    expected_class: &str,
    expected_spec: &str,
) -> (bool, &'static str) {
    let exp_cls = expected_class.trim().to_ascii_lowercase();
    let exp_spec = expected_spec.trim().to_ascii_lowercase();
    if identity.class_key != exp_cls {
        return (false, "class");
    }
    if identity.starter_spec || identity.spec_key.is_empty() || exp_spec.is_empty() {
        return (true, "class_only");
    }
    if identity.spec_key != exp_spec {
        return (false, "spec");
    }
    (true, "ok")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityState {
    Disabled,
    Unknown,
    Match,
    Mismatch,
}

impl IdentityState {
    pub fn label(self) -> &'static str {
        match self {
            IdentityState::Disabled => "已停用",
            IdentityState::Unknown => "未偵測到色條",
            IdentityState::Match => "角色相符",
            IdentityState::Mismatch => "角色不符（已鎖定）",
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct IdentityObservation {
    pub blocked: bool,
    pub state: IdentityState,
    pub identity: Option<PlayerIdentity>,
    pub reason: String,
    pub event: Option<GuardEvent>,
}

/// 角色身分比對狀態機（依 `interval_ms` 節流，連續 `confirm_reads` 次不符才封鎖）
pub struct IdentityMonitor {
    cfg: IdentityGuardConfig,
    expected_class: String,
    expected_spec: String,
    state: IdentityState,
    identity: Option<PlayerIdentity>,
    mismatch_streak: u32,
    last_read: Option<Instant>,
    reason: String,
    unknown_reported: bool,
}

impl IdentityMonitor {
    pub fn new(cfg: IdentityGuardConfig, expected_class: String, expected_spec: String) -> Self {
        let initial = if cfg.enabled {
            IdentityState::Unknown
        } else {
            IdentityState::Disabled
        };
        Self {
            cfg,
            expected_class: expected_class.to_ascii_lowercase(),
            expected_spec: expected_spec.to_ascii_lowercase(),
            state: initial,
            identity: None,
            mismatch_streak: 0,
            last_read: None,
            reason: String::new(),
            unknown_reported: false,
        }
    }

    pub fn config(&self) -> &IdentityGuardConfig {
        &self.cfg
    }

    #[allow(dead_code)]
    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    /// 依 `interval_ms` 判斷本輪是否需要重新解析身分色條
    pub fn should_sample(&self, now: Instant) -> bool {
        if !self.cfg.enabled {
            return false;
        }
        match self.last_read {
            None => true,
            Some(last) => {
                now.saturating_duration_since(last) >= Duration::from_millis(self.cfg.interval_ms)
            }
        }
    }

    /// 若本輪不需重讀，直接回傳目前快取狀態
    pub fn cached_observation(&self) -> IdentityObservation {
        IdentityObservation {
            blocked: self.state == IdentityState::Mismatch,
            state: self.state,
            identity: self.identity.clone(),
            reason: self.reason.clone(),
            event: None,
        }
    }

    /// 餵入本輪取樣並量化後的 56 格色條資料
    pub fn observe_cells(
        &mut self,
        cells: &[Option<(u8, u8, u8)>],
        now: Instant,
    ) -> IdentityObservation {
        if !self.cfg.enabled {
            return self.cached_observation();
        }
        self.last_read = Some(now);
        let Some(ident) = decode_identity_cells(cells) else {
            // 讀不到色條不改變已確認狀態，亦不封鎖送鍵（避免游標短暫遮擋誤停）
            let mut event = None;
            if self.state == IdentityState::Unknown && !self.unknown_reported {
                self.unknown_reported = true;
                event = Some(GuardEvent::IdentityUnknown);
            }
            return IdentityObservation {
                blocked: self.state == IdentityState::Mismatch,
                state: self.state,
                identity: self.identity.clone(),
                reason: self.reason.clone(),
                event,
            };
        };

        let changed = self.identity.as_ref() != Some(&ident);
        self.identity = Some(ident.clone());
        let (ok, reason) = compare_identity(&ident, &self.expected_class, &self.expected_spec);
        let mut event = None;

        if ok {
            self.mismatch_streak = 0;
            if self.state != IdentityState::Match || changed {
                event = Some(GuardEvent::IdentityOk {
                    recovered: self.state == IdentityState::Mismatch,
                    summary: ident.describe(),
                });
            }
            self.state = IdentityState::Match;
            self.reason = reason.to_owned();
        } else {
            self.mismatch_streak = self.mismatch_streak.saturating_add(1);
            if self.mismatch_streak >= self.cfg.confirm_reads {
                if self.state != IdentityState::Mismatch || changed {
                    let expected = format!(
                        "{}／{}",
                        class_key_zh(&self.expected_class),
                        self.expected_spec
                    );
                    event = Some(GuardEvent::IdentityMismatch {
                        summary: ident.describe(),
                        expected,
                        reason: reason.to_owned(),
                    });
                }
                self.state = IdentityState::Mismatch;
                self.reason = reason.to_owned();
            }
        }

        IdentityObservation {
            blocked: self.state == IdentityState::Mismatch,
            state: self.state,
            identity: self.identity.clone(),
            reason: self.reason.clone(),
            event,
        }
    }
}

// ============================================================================
// 3. Cast Guard（施法防打斷）
// ============================================================================

fn default_cg_x() -> i32 {
    680
}
fn default_cg_y() -> i32 {
    738
}
fn default_cg_mode() -> String {
    "dark".to_owned()
}
fn default_cg_threshold() -> u16 {
    85
}
fn default_cg_r() -> u8 {
    255
}
fn default_cg_g() -> u8 {
    180
}
fn default_cg_b() -> u8 {
    0
}
fn default_cg_tolerance() -> u16 {
    30
}
fn default_cg_sample_mode() -> String {
    "5x5".to_owned()
}
fn default_cg_match_ratio() -> f32 {
    0.50
}

#[derive(Debug, Clone, Deserialize)]
pub struct CastGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cg_x")]
    pub x: i32,
    #[serde(default = "default_cg_y")]
    pub y: i32,
    #[serde(default = "default_cg_mode")]
    pub mode: String,
    #[serde(default = "default_cg_threshold")]
    pub threshold: u16,
    #[serde(default = "default_cg_r")]
    pub r: u8,
    #[serde(default = "default_cg_g")]
    pub g: u8,
    #[serde(default = "default_cg_b")]
    pub b: u8,
    #[serde(default = "default_cg_tolerance")]
    pub tolerance: u16,
    #[serde(default = "default_cg_sample_mode")]
    pub sample_mode: String,
    #[serde(default = "default_cg_match_ratio")]
    pub match_ratio: f32,
    #[serde(default)]
    pub allow_keys: String,
}

impl Default for CastGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            x: default_cg_x(),
            y: default_cg_y(),
            mode: default_cg_mode(),
            threshold: default_cg_threshold(),
            r: default_cg_r(),
            g: default_cg_g(),
            b: default_cg_b(),
            tolerance: default_cg_tolerance(),
            sample_mode: default_cg_sample_mode(),
            match_ratio: default_cg_match_ratio(),
            allow_keys: String::new(),
        }
    }
}

impl CastGuardConfig {
    /// 驗證施法防打斷設定
    pub fn validate(&self) -> Result<(), String> {
        if !(-100_000..=100_000).contains(&self.x) || !(-100_000..=100_000).contains(&self.y) {
            return Err("施法防打斷座標超出範圍 (-100000..=100000)".to_owned());
        }
        if self.threshold > 255 || self.tolerance > 255 {
            return Err("施法防打斷 threshold / tolerance 範圍需為 0–255".to_owned());
        }
        if !matches!(self.mode.as_str(), "dark" | "brightness" | "color") {
            return Err(format!("未知的施法防打斷模式：「{}」", self.mode));
        }
        let _ = sample_mode_size(&self.sample_mode)?;
        if !(self.match_ratio > 0.0 && self.match_ratio <= 1.0) {
            return Err("施法防打斷 match_ratio 需介於 (0, 1]".to_owned());
        }
        for ch in self.allow_keys.chars() {
            if ch != ',' && ch != ' ' && !ch.is_ascii_digit() {
                return Err("容許穿插鍵僅接受數字鍵 1–0（可用逗號分隔）".to_owned());
            }
        }
        Ok(())
    }

    pub fn sample_size(&self) -> i32 {
        sample_mode_size(&self.sample_mode).unwrap_or(5)
    }

    /// 判斷某個按鍵是否在「施法中容許穿插」白名單內
    pub fn allows_key(&self, key: &str) -> bool {
        let trimmed = key.trim();
        if trimmed.is_empty() || self.allow_keys.trim().is_empty() {
            return false;
        }
        self.allow_keys
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .any(|allowed| allowed.eq_ignore_ascii_case(trimmed))
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CastObservation {
    pub is_casting: bool,
    pub actual_rgb: (u8, u8, u8),
    pub ratio: f32,
}

fn cast_pixel_matches(rgb: (u8, u8, u8), cfg: &CastGuardConfig) -> bool {
    let avg = (rgb.0 as f32 + rgb.1 as f32 + rgb.2 as f32) / 3.0;
    match cfg.mode.as_str() {
        "dark" => avg < (cfg.threshold as f32),
        "brightness" => avg > (cfg.threshold as f32),
        "color" => rgb_near(rgb, (cfg.r, cfg.g, cfg.b), cfg.tolerance),
        _ => false,
    }
}

/// 評估施法防打斷區域像素是否命中「正在施法」
pub fn evaluate_cast_guard(pixels: &[(u8, u8, u8)], cfg: &CastGuardConfig) -> CastObservation {
    if !cfg.enabled || pixels.is_empty() {
        return CastObservation {
            is_casting: false,
            actual_rgb: (0, 0, 0),
            ratio: 0.0,
        };
    }
    let hits = pixels.iter().filter(|&&p| cast_pixel_matches(p, cfg)).count();
    let ratio = (hits as f32) / (pixels.len() as f32);
    let center = pixels[pixels.len() / 2];
    CastObservation {
        is_casting: ratio >= cfg.match_ratio,
        actual_rgb: center,
        ratio,
    }
}

// ============================================================================
// 整合快照（傳給 UI 顯示用）
// ============================================================================

#[derive(Debug, Clone)]
pub struct SafetyGuardSnapshot {
    pub heartbeat_state: HeartbeatState,
    pub heartbeat_rgb: (u8, u8, u8),
    pub heartbeat_ms_since_change: Option<u64>,
    pub heartbeat_hold_count: u64,
    pub identity_state: IdentityState,
    pub identity_summary: String,
    pub identity_hold_count: u64,
    pub cast_guard_enabled: bool,
    pub cast_guard_active: bool,
    pub cast_hold_count: u64,
    pub foreground_guard_enabled: bool,
    pub foreground_ok: bool,
    pub foreground_hold_count: u64,
}

impl Default for SafetyGuardSnapshot {
    fn default() -> Self {
        Self {
            heartbeat_state: HeartbeatState::Disabled,
            heartbeat_rgb: (0, 0, 0),
            heartbeat_ms_since_change: None,
            heartbeat_hold_count: 0,
            identity_state: IdentityState::Disabled,
            identity_summary: String::new(),
            identity_hold_count: 0,
            cast_guard_enabled: false,
            cast_guard_active: false,
            cast_hold_count: 0,
            foreground_guard_enabled: false,
            foreground_ok: true,
            foreground_hold_count: 0,
        }
    }
}

// ============================================================================
// 4. Foreground Guard（魔獸世界前景視窗防呆守衛，250ms 節流）
// ============================================================================

/// 判斷前景視窗標題是否屬於魔獸世界（支援繁中／簡中／英文用戶端）
pub fn is_wow_window_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    lower.contains("world of warcraft") || title.contains("魔獸世界") || title.contains("魔兽世界")
}

#[cfg(windows)]
pub fn is_wow_foreground_now() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        is_wow_window_title(&title)
    }
}

#[cfg(not(windows))]
pub fn is_wow_foreground_now() -> bool {
    true
}

/// 250ms 節流的前景視窗檢查器（避免每輪 25ms 頻繁呼叫 Win32 API）
pub struct ForegroundGuard {
    enabled: bool,
    last_checked: Option<Instant>,
    last_ok: bool,
}

impl ForegroundGuard {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            last_checked: None,
            last_ok: true,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 執行期間動態切換前景守衛開關；由關變開時立即重設節流計時以便下一輪馬上檢查
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.last_checked = None;
            if !enabled {
                self.last_ok = true;
            }
        }
    }

    pub fn check(&mut self, now: Instant) -> bool {
        if !self.enabled {
            return true;
        }
        let need_poll = self
            .last_checked
            .map(|t| now.saturating_duration_since(t) >= Duration::from_millis(250))
            .unwrap_or(true);
        if need_poll {
            self.last_ok = is_wow_foreground_now();
            self.last_checked = Some(now);
        }
        self.last_ok
    }
}

// ============================================================================
// 單元測試
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// 測試輔助：比照插件與 Python `encode_cells` 產生 56 格四階色條
    fn encode_test_cells(
        class_id: u8,
        spec_id: u16,
        level: u8,
        hero: &str,
        name: &str,
    ) -> Vec<Option<(u8, u8, u8)>> {
        let hero_b = hero.as_bytes();
        let name_b = name.as_bytes();
        let mut payload = Vec::new();
        payload.push(class_id);
        payload.extend_from_slice(&spec_id.to_be_bytes());
        payload.push(level);
        payload.push(hero_b.len() as u8);
        payload.extend_from_slice(hero_b);
        payload.extend_from_slice(name_b);
        assert!(payload.len() <= IDENTITY_MAX_PAYLOAD);

        let mut frame = vec![IDENTITY_MAGIC, IDENTITY_VERSION, payload.len() as u8];
        frame.extend_from_slice(&payload);
        let c = crc8(&frame);
        frame.push(c);

        let mut bits = Vec::new();
        for b in frame {
            for shift in (0..8).rev() {
                bits.push((b >> shift) & 1);
            }
        }
        while bits.len() < (IDENTITY_CELLS - 2) * 6 {
            bits.push(0);
        }

        let mut cells = vec![Some(IDENTITY_SYNC[0]), Some(IDENTITY_SYNC[1])];
        for i in 0..(IDENTITY_CELLS - 2) {
            let mut v = 0u8;
            for j in 0..6 {
                v = (v << 1) | bits[i * 6 + j];
            }
            cells.push(Some((v >> 4, (v >> 2) & 3, v & 3)));
        }
        cells
    }

    #[test]
    fn heartbeat_requires_white_orange_alternation_and_times_out() {
        let mut cfg = HeartbeatGuardConfig::default();
        cfg.timeout_ms = 500;
        let mut mon = HeartbeatMonitor::new(cfg);
        let t0 = Instant::now();

        // 剛開始只看到白色：尚未交替，不可視為 alive
        let obs1 = mon.observe_pixels(&[HEARTBEAT_WHITE; 9], t0);
        assert!(!obs1.alive);
        assert_eq!(obs1.state, HeartbeatState::Waiting);

        // 切到橘色：首次交替，立刻轉為 Alive 並發送 HEARTBEAT_OK
        let obs2 = mon.observe_pixels(&[HEARTBEAT_ORANGE; 9], t0 + Duration::from_millis(60));
        assert!(obs2.alive);
        assert_eq!(obs2.state, HeartbeatState::Alive);
        assert_eq!(obs2.event, Some(GuardEvent::HeartbeatOk { recovered: false }));

        // 超過 timeout_ms 停在橘色沒變：轉為 Lost 並發送 HEARTBEAT_LOST
        let obs3 = mon.observe_pixels(&[HEARTBEAT_ORANGE; 9], t0 + Duration::from_millis(620));
        assert!(!obs3.alive);
        assert_eq!(obs3.state, HeartbeatState::Lost);
        assert!(matches!(obs3.event, Some(GuardEvent::HeartbeatLost { was_alive: true, .. })));

        // 重新切回白色：恢復 Alive 且 recovered=true
        let obs4 = mon.observe_pixels(&[HEARTBEAT_WHITE; 9], t0 + Duration::from_millis(680));
        assert!(obs4.alive);
        assert_eq!(obs4.event, Some(GuardEvent::HeartbeatOk { recovered: true }));
    }

    #[test]
    fn identity_decode_roundtrip_and_crc_rejection() {
        let mut cells = encode_test_cells(3, 253, 80, "獸王群", "小獵人");
        let ident = decode_identity_cells(&cells).expect("應可正常解碼角色身分");
        assert_eq!(ident.class_key, "hunter");
        assert_eq!(ident.spec_key, "beast_mastery");
        assert_eq!(ident.level, 80);
        assert_eq!(ident.hero, "獸王群");
        assert_eq!(ident.name, "小獵人");

        // 破壞最後一格資料應觸發 CRC-8 失敗
        cells[5] = Some((3, 3, 3));
        assert!(decode_identity_cells(&cells).is_none());
    }

    #[test]
    fn identity_monitor_blocks_after_confirm_reads_and_ignores_unknown() {
        let mut cfg = IdentityGuardConfig::default();
        cfg.interval_ms = 50;
        cfg.confirm_reads = 2;
        let mut mon = IdentityMonitor::new(cfg, "hunter".to_owned(), "beast_mastery".to_owned());
        let t0 = Instant::now();

        // 讀不到色條（例如滑鼠擋住）：不封鎖
        let unknown_cells = vec![None; IDENTITY_CELLS];
        let o0 = mon.observe_pixels_via_cells_for_test(&unknown_cells, t0);
        assert!(!o0.blocked);
        assert_eq!(o0.state, IdentityState::Unknown);

        // 讀到法師（不符）：第 1 次尚未達到 confirm_reads=2
        let mage_cells = encode_test_cells(8, 64, 80, "", "冰法");
        let o1 = mon.observe_cells(&mage_cells, t0 + Duration::from_millis(60));
        assert!(!o1.blocked);

        // 第 2 次連續不符：鎖定送鍵
        let o2 = mon.observe_cells(&mage_cells, t0 + Duration::from_millis(120));
        assert!(o2.blocked);
        assert_eq!(o2.state, IdentityState::Mismatch);
        assert!(matches!(o2.event, Some(GuardEvent::IdentityMismatch { .. })));

        // 換回獵人獸王：立刻解除封鎖
        let hunter_cells = encode_test_cells(3, 253, 80, "", "小獵人");
        let o3 = mon.observe_cells(&hunter_cells, t0 + Duration::from_millis(180));
        assert!(!o3.blocked);
        assert_eq!(o3.state, IdentityState::Match);
        assert!(matches!(o3.event, Some(GuardEvent::IdentityOk { recovered: true, .. })));
    }

    impl IdentityMonitor {
        fn observe_pixels_via_cells_for_test(
            &mut self,
            cells: &[Option<(u8, u8, u8)>],
            now: Instant,
        ) -> IdentityObservation {
            self.observe_cells(cells, now)
        }
    }

    #[test]
    fn cast_guard_dark_mode_and_allow_keys() {
        let mut cfg = CastGuardConfig::default();
        cfg.enabled = true;
        cfg.mode = "dark".to_owned();
        cfg.threshold = 85;
        cfg.match_ratio = 0.5;
        cfg.allow_keys = "2, 5".to_owned();
        cfg.validate().expect("預設施法防打斷設定應合法");

        // 9 像素中有 6 顆暗像素 → 0.66 >= 0.50 → 判定正在施法
        let mut pixels = vec![(20, 20, 20); 6];
        pixels.extend_from_slice(&[(200, 200, 200); 3]);
        let obs = evaluate_cast_guard(&pixels, &cfg);
        assert!(obs.is_casting);
        assert!(cfg.allows_key("2"));
        assert!(cfg.allows_key("5"));
        assert!(!cfg.allows_key("1"));
    }
}
