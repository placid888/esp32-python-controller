//! 戰鬥決策核心（1:1 對齊 `python/decision.py` 與 `python/skill_model.py`）。
//!
//! 職責單一：
//! - 依 `Node_Target` / `Node_Combat` 與 `combat_mode` 判定 `Skill_Gate`。
//! - 依單體／群怪 AoE 優先序與戰術格規則選出最高順位技能。
//! - 套用隨機反應延遲（`min_delay..=max_delay`）、單一 `in-flight` 鎖與送出後 400ms 防連發冷卻鎖。
//! - 支援群怪模式脫戰逾時自動退回單體模式。

use crate::config::{AoeModeConfig, ColorNode};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 預設送出後防連發冷卻鎖（毫秒，對應 WoW `SpellQueueWindow=400`）
pub const DEFAULT_POST_DISPATCH_COOLDOWN_MS: u32 = 400;

/// 第一排主輸出技能順位預設
pub const SKILL_PRIORITY: [&str; 10] = [
    "Skill_1", "Skill_2", "Skill_3", "Skill_4", "Skill_5", "Skill_6", "Skill_7", "Skill_8",
    "Skill_9", "Skill_0",
];

/// 第二排戰術技能格（Shift+1..Shift+0）
pub const TACTICAL_SKILL_SLOTS: [&str; 10] = [
    "Skill_S1", "Skill_S2", "Skill_S3", "Skill_S4", "Skill_S5", "Skill_S6", "Skill_S7",
    "Skill_S8", "Skill_S9", "Skill_S0",
];

/// AoE 專區格位（S1~S3）：單體時不自動按，僅群怪模式白名單帶出
pub const AOE_ZONE_SLOTS: [&str; 3] = ["Skill_S1", "Skill_S2", "Skill_S3"];

/// 準備送出的戰鬥按鍵指令
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombatDispatch {
    pub node_name: String,
    pub action: String,
    pub key: String,
    pub delay_ms: u32,
}

/// 決策引擎對外快照（供 UI 顯示燈號與仲裁結果）
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct DecisionSnapshot {
    pub node_target: bool,
    pub node_combat: bool,
    pub skill_gate: bool,
    pub aoe_active: bool,
    pub chosen_skill: Option<String>,
    pub pending_skill: Option<String>,
    pub gate_reason: String,
    pub dispatch_count: u64,
}

#[derive(Debug, Clone)]
struct PendingArm {
    node_name: String,
    deadline: Instant,
    action: String,
    key: String,
    delay_ms: u32,
}

/// 極輕量 Xorshift64 亂數產生器（零外部 crate 依賴，支援測試固定種子）
struct FastRng {
    state: u64,
}

impl FastRng {
    fn from_time() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self::with_seed(nanos ^ 0xA076_1D64_78BD_642F)
    }

    fn with_seed(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn range_inclusive(&mut self, low: u32, high: u32) -> u32 {
        if high <= low {
            return low;
        }
        let span = u64::from(high - low) + 1;
        low + (self.next_u64() % span) as u32
    }
}

/// 解析技能格位對應的 HID 指令（優先使用節點內設定，否則對照固定鍵位表）
pub fn resolve_skill_command(name: &str, node: &ColorNode) -> Option<(String, String)> {
    if let Some(cmd) = &node.command {
        let key = cmd.key.trim();
        if !key.is_empty() {
            let action = if cmd.action.trim().is_empty() {
                "tap".to_owned()
            } else {
                cmd.action.trim().to_owned()
            };
            return Some((action, key.to_owned()));
        }
    }
    if let Some(digit) = name.strip_prefix("Skill_S") {
        if digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()) {
            return Some(("tap".to_owned(), format!("shift+{}", digit)));
        }
    }
    if let Some(digit) = name.strip_prefix("Skill_") {
        if digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()) {
            return Some(("tap".to_owned(), digit.to_owned()));
        }
    }
    None
}

/// 正規化第一排技能優先序，補齊未列出的 `Skill_1..Skill_0`
pub fn normalize_skill_priority(raw: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(10);
    for item in raw {
        let trimmed = item.trim();
        let canonical = if SKILL_PRIORITY.contains(&trimmed) || TACTICAL_SKILL_SLOTS.contains(&trimmed) {
            trimmed.to_owned()
        } else if trimmed.len() == 1 && trimmed.chars().all(|c| c.is_ascii_digit()) {
            format!("Skill_{}", trimmed)
        } else {
            continue;
        };
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    for slot in SKILL_PRIORITY {
        if !out.iter().any(|s| s == slot) {
            out.push(slot.to_owned());
        }
    }
    out
}

pub struct DecisionEngine {
    rng: FastRng,
    pending: Option<PendingArm>,
    inflight: Option<String>,
    chosen_skill: Option<String>,
    cooldown_until: BTreeMap<String, Instant>,
    cooldown_ms_map: BTreeMap<String, u32>,
    skill_gate: bool,
    node_target: bool,
    node_combat: bool,
    ooc_since: Option<Instant>,
    /// 本次 AoE 開啟後是否進過戰鬥（Python aoe_mode：進戰過才開始脫戰倒數，預開 AoE 不會被立刻關掉）
    aoe_saw_combat: bool,
    prev_aoe_active: bool,
    dispatch_count: u64,
}

impl DecisionEngine {
    pub fn new() -> Self {
        Self::with_rng(FastRng::from_time())
    }

    #[cfg(test)]
    pub fn with_seed(seed: u64) -> Self {
        Self::with_rng(FastRng::with_seed(seed))
    }

    fn with_rng(rng: FastRng) -> Self {
        Self {
            rng,
            pending: None,
            inflight: None,
            chosen_skill: None,
            cooldown_until: BTreeMap::new(),
            cooldown_ms_map: BTreeMap::new(),
            skill_gate: false,
            node_target: false,
            node_combat: false,
            ooc_since: None,
            aoe_saw_combat: false,
            prev_aoe_active: false,
            dispatch_count: 0,
        }
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.inflight = None;
        self.chosen_skill = None;
        self.cooldown_until.clear();
        self.cooldown_ms_map.clear();
        self.skill_gate = false;
        self.node_target = false;
        self.node_combat = false;
        self.ooc_since = None;
        self.aoe_saw_combat = false;
        self.prev_aoe_active = false;
    }

    fn cooldown_remaining_ms(&self, name: &str, now: Instant) -> u32 {
        match self.cooldown_until.get(name) {
            Some(&until) if until > now => until.duration_since(now).as_millis().max(1) as u32,
            _ => 0,
        }
    }

    fn sanitize_delay_bounds(node: &ColorNode) -> (u32, u32) {
        let low = node.min_delay;
        let high = node.max_delay;
        // 禁止零延遲或上下界顛倒，避免 HID 異常連發
        if low < 1 || high < low || high > 5000 {
            (25, 60)
        } else {
            (low, high)
        }
    }

    fn arm(&mut self, now: Instant, name: &str, node: &ColorNode) {
        let Some((action, key)) = resolve_skill_command(name, node) else {
            return;
        };
        let (low, high) = Self::sanitize_delay_bounds(node);
        let delay_ms = self.rng.range_inclusive(low, high);
        self.pending = Some(PendingArm {
            node_name: name.to_owned(),
            deadline: now + Duration::from_millis(u64::from(delay_ms)),
            action,
            key,
            delay_ms,
        });
    }

    /// 觀察本輪視覺採色結果並更新決策狀態。
    /// 若 AoE 模式因脫戰逾時自動退出，回傳 `true` 通知外層同步切換 AoE 旗標。
    pub fn observe(
        &mut self,
        now: Instant,
        conditions: &BTreeMap<String, bool>,
        nodes: &BTreeMap<String, ColorNode>,
        combat_mode: &str,
        base_priority: &[String],
        aoe_active: bool,
        aoe_cfg: &AoeModeConfig,
    ) -> bool {
        let target_enabled = nodes.get("Node_Target").map(|n| n.enabled).unwrap_or(false);
        let target_hit = target_enabled && *conditions.get("Node_Target").unwrap_or(&false);
        self.node_target = target_hit;

        let combat_enabled = nodes.get("Node_Combat").map(|n| n.enabled).unwrap_or(false);
        let combat_hit = combat_enabled && *conditions.get("Node_Combat").unwrap_or(&false);
        self.node_combat = combat_hit;

        let gate = target_hit && (combat_mode == "auto" || (combat_mode == "manual_first_hit" && combat_hit));
        self.skill_gate = gate;

        // 檢查群怪 AoE 脫戰自動回單體
        let mut aoe_auto_exited = false;
        let mut effective_aoe = aoe_active;
        if !aoe_active || !self.prev_aoe_active {
            self.aoe_saw_combat = false;
        }
        self.prev_aoe_active = aoe_active;
        let in_fight = if combat_enabled { combat_hit } else { target_hit };
        if aoe_active && in_fight {
            self.aoe_saw_combat = true;
        }
        if aoe_active && aoe_cfg.auto_exit_on_ooc && self.aoe_saw_combat {
            if in_fight {
                self.ooc_since = None;
            } else {
                let since = *self.ooc_since.get_or_insert(now);
                if now.duration_since(since).as_millis() as u64 >= aoe_cfg.ooc_exit_delay_ms {
                    aoe_auto_exited = true;
                    effective_aoe = false;
                    self.ooc_since = None;
                    self.aoe_saw_combat = false;
                }
            }
        } else {
            self.ooc_since = None;
        }

        // 決定本輪優先序（對齊 Python decision.py 與 aoe_mode.py）
        let priority: Vec<String> = if effective_aoe && !aoe_cfg.skill_priority.is_empty() {
            aoe_cfg.skill_priority.clone()
        } else {
            let normalized = normalize_skill_priority(base_priority);
            let mut list = Vec::with_capacity(normalized.len() + 7);
            for slot in TACTICAL_SKILL_SLOTS {
                if !AOE_ZONE_SLOTS.contains(&slot)
                    && !normalized.iter().any(|s| s == slot)
                    && nodes.get(slot).map(|n| n.enabled).unwrap_or(false)
                {
                    list.push(slot.to_owned());
                }
            }
            list.extend(normalized);
            list
        };

        let mut chosen: Option<String> = None;
        for name in &priority {
            let Some(node) = nodes.get(name) else {
                continue;
            };
            let cd_ms = if node.post_dispatch_cooldown_ms <= 60_000 {
                node.post_dispatch_cooldown_ms
            } else {
                DEFAULT_POST_DISPATCH_COOLDOWN_MS
            };
            self.cooldown_ms_map.insert(name.clone(), cd_ms);

            let rem = self.cooldown_remaining_ms(name, now);
            let cond = *conditions.get(name).unwrap_or(&false);
            if gate && node.enabled && cond && rem == 0 && chosen.is_none() {
                chosen = Some(name.clone());
            }
        }

        // 若目標技能改變或無可施放技能，立即取消舊排程
        let pending_matches_chosen = match (&self.pending, &chosen) {
            (Some(p), Some(c)) => &p.node_name == c,
            (None, None) => true,
            _ => false,
        };
        if !pending_matches_chosen {
            self.pending = None;
        }

        self.chosen_skill = chosen.clone();
        if let Some(skill_name) = &chosen {
            if self.pending.is_none() && self.inflight.is_none() {
                if let Some(node) = nodes.get(skill_name) {
                    self.arm(now, skill_name, node);
                }
            }
        }

        aoe_auto_exited
    }

    /// 檢查是否有已到期的排程指令（每次最多送出一筆，避免並發連發）
    pub fn poll_due(&mut self, now: Instant) -> Option<CombatDispatch> {
        if self.inflight.is_some() {
            return None;
        }
        let due = self.pending.as_ref().map(|p| now >= p.deadline).unwrap_or(false);
        if !due {
            return None;
        }
        let armed = self.pending.take()?;
        if !self.skill_gate || self.chosen_skill.as_deref() != Some(armed.node_name.as_str()) {
            return None;
        }
        self.inflight = Some(armed.node_name.clone());
        self.dispatch_count += 1;
        Some(CombatDispatch {
            node_name: armed.node_name,
            action: armed.action,
            key: armed.key,
            delay_ms: armed.delay_ms,
        })
    }

    /// 指令排入傳輸層後呼叫：解除 in-flight 並啟動該技能的防連發冷卻鎖
    pub fn complete_dispatch(&mut self, now: Instant, node_name: &str) {
        if self.inflight.as_deref() != Some(node_name) {
            return;
        }
        self.inflight = None;
        let cd_ms = *self
            .cooldown_ms_map
            .get(node_name)
            .unwrap_or(&DEFAULT_POST_DISPATCH_COOLDOWN_MS);
        if cd_ms > 0 {
            self.cooldown_until.insert(
                node_name.to_owned(),
                now + Duration::from_millis(u64::from(cd_ms)),
            );
        }
    }

    /// 產出目前決策狀態快照
    pub fn snapshot(&self, aoe_active: bool) -> DecisionSnapshot {
        let gate_reason = if self.skill_gate {
            "放行（可輸出）".to_owned()
        } else if !self.node_target {
            "等待敵對目標 (Node_Target)".to_owned()
        } else {
            "等待進戰狀態 (Node_Combat)".to_owned()
        };
        DecisionSnapshot {
            node_target: self.node_target,
            node_combat: self.node_combat,
            skill_gate: self.skill_gate,
            aoe_active,
            chosen_skill: self.chosen_skill.clone(),
            pending_skill: self.pending.as_ref().map(|p| p.node_name.clone()),
            gate_reason,
            dispatch_count: self.dispatch_count,
        }
    }
}

/// Phase 14：自動判別群怪 AoE 狀態機（1:1 移植自 Python `aoe_mode.py::observe_auto`）。
///
/// 規則：
/// - 連續亮滿 `auto_enter_ms` → 自動切進 AoE（標記 `auto_owned = true`）
/// - 連續熄滿 `auto_exit_ms` → 只自動關閉自己開的 AoE（尊重玩家手動按 F7）
/// - 色塊亮著時被手動關掉 → 設定 `auto_suppressed = true`，等色塊熄過一次才恢復自動開
pub struct AutoAoeDetector {
    auto_owned: bool,
    auto_suppressed: bool,
    lit_since: Option<Instant>,
    dark_since: Option<Instant>,
    last_active_seen: bool,
}

impl AutoAoeDetector {
    pub fn new() -> Self {
        Self {
            auto_owned: false,
            auto_suppressed: false,
            lit_since: None,
            dark_since: None,
            last_active_seen: false,
        }
    }

    /// 回傳 `Some(true)` 代表自動開啟 AoE、`Some(false)` 代表自動切回單體、`None` 代表維持現狀
    pub fn observe(
        &mut self,
        cfg: &AoeModeConfig,
        lit: bool,
        current_active: bool,
        now: Instant,
    ) -> Option<bool> {
        if !(cfg.enabled && cfg.auto_detect && cfg.auto_x >= 0) {
            self.last_active_seen = current_active;
            return None;
        }
        if current_active != self.last_active_seen {
            self.auto_owned = false;
            if !current_active && lit {
                self.auto_suppressed = true;
            }
            self.last_active_seen = current_active;
        }

        if lit {
            self.dark_since = None;
            let since = *self.lit_since.get_or_insert(now);
            let held =
                now.saturating_duration_since(since) >= Duration::from_millis(cfg.auto_enter_ms);
            if held && !current_active && !self.auto_suppressed {
                self.auto_owned = true;
                self.last_active_seen = true;
                return Some(true);
            }
        } else {
            self.lit_since = None;
            self.auto_suppressed = false;
            let since = *self.dark_since.get_or_insert(now);
            let held =
                now.saturating_duration_since(since) >= Duration::from_millis(cfg.auto_exit_ms);
            if held && current_active && self.auto_owned {
                self.auto_owned = false;
                self.last_active_seen = false;
                return Some(false);
            }
        }
        None
    }
}

/// AoE 戰鬥中自動換目標排程（移植 Python `aoe_mode.AoeTargetController` 的換目標部分）：
/// 戰鬥中失去目標 → 等 `tab_delay_ms` 送換目標鍵 → 仍沒目標每 `tab_retry_ms` 重試，最多 `tab_max_attempts` 次；
/// 選到目標或脫戰立刻清除；沒有啟用 Node_Combat 時一律不送（避免脫戰誤引怪）。
#[derive(Debug, Default)]
pub struct AoeTabScheduler {
    deadline: Option<Instant>,
    attempts: u32,
    exhausted: bool,
    blocked_warned: bool,
    last_active: bool,
}

impl AoeTabScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    fn clear(&mut self) {
        self.deadline = None;
        self.attempts = 0;
        self.exhausted = false;
    }

    /// 每輪掃描推進狀態；需要提示時回傳一段說明（例如 Node_Combat 沒啟用）
    pub fn observe(
        &mut self,
        cfg: &AoeModeConfig,
        aoe_active: bool,
        node_target: bool,
        node_combat: bool,
        combat_node_enabled: bool,
        now: Instant,
    ) -> Option<&'static str> {
        let active = cfg.enabled && aoe_active;
        if !active {
            self.clear();
            self.last_active = false;
            return None;
        }
        if !self.last_active {
            self.clear();
            self.blocked_warned = false;
            self.last_active = true;
        }
        if !combat_node_enabled {
            self.clear();
            if cfg.auto_tab && !self.blocked_warned {
                self.blocked_warned = true;
                return Some("[AoE 換目標] 沒有啟用「戰鬥中」節點（Node_Combat），為避免脫戰誤引怪，自動換目標已停用。");
            }
            return None;
        }
        self.blocked_warned = false;
        if node_combat {
            if node_target {
                self.clear();
            } else if cfg.auto_tab && !self.exhausted {
                if self.deadline.is_none() {
                    let delay = if self.attempts == 0 { cfg.tab_delay_ms } else { cfg.tab_retry_ms };
                    self.deadline = Some(now + Duration::from_millis(delay));
                }
            } else {
                self.deadline = None;
            }
        } else {
            self.clear();
        }
        None
    }

    /// 是否該送換目標鍵（Python `aoe_tab_allowed` ＋ `is_tab_due`）
    pub fn is_due(
        &self,
        cfg: &AoeModeConfig,
        aoe_active: bool,
        node_target: bool,
        node_combat: bool,
        combat_node_enabled: bool,
        now: Instant,
    ) -> bool {
        cfg.enabled
            && aoe_active
            && cfg.auto_tab
            && combat_node_enabled
            && !node_target
            && node_combat
            && !self.exhausted
            && self.deadline.map(|d| now >= d).unwrap_or(false)
    }

    /// 送出後推進次數與下次排程；回傳 (第幾次, 上限, 是否已達上限)
    pub fn mark_dispatched(&mut self, cfg: &AoeModeConfig, now: Instant) -> (u32, u32, bool) {
        self.attempts += 1;
        if self.attempts >= cfg.tab_max_attempts {
            self.exhausted = true;
            self.deadline = None;
        } else if cfg.enabled && cfg.auto_tab {
            self.deadline = Some(now + Duration::from_millis(cfg.tab_retry_ms));
        } else {
            self.deadline = None;
        }
        (self.attempts, cfg.tab_max_attempts, self.exhausted)
    }

    /// (等待送鍵中, 已送次數, 已達上限)，給 AoE 浮層顯示
    pub fn status(&self) -> (bool, u32, bool) {
        (self.deadline.is_some(), self.attempts, self.exhausted)
    }
}

/// 戰鬥執行緒每輪的戰術插隊選擇結果
#[derive(Debug, PartialEq)]
pub enum TacticalPick<D> {
    Party(D),
    Reflex(D),
    Dispel(D),
    Mark(D),
    Assist(D),
    AoeTab,
    Rotation,
}

/// 依優先順序逐一詢問：小隊支援 > 緊急反射 > 優先驅散 > 獵人印記 > 補師協助 > AoE 換目標 > 一般循環。
/// 前面有結果就不再呼叫後面的判斷（各引擎的 decide 會更新自己的冷卻，順序與呼叫與否都要固定）。
/// 引擎都放在 `ctx`，讓同一個引擎（小隊補師）可以在兩個階段使用。
pub fn pick_tactical<C, D>(
    ctx: &mut C,
    party: impl FnOnce(&mut C) -> Option<D>,
    reflex: impl FnOnce(&mut C) -> Option<D>,
    dispel: impl FnOnce(&mut C) -> Option<D>,
    mark: impl FnOnce(&mut C) -> Option<D>,
    assist: impl FnOnce(&mut C) -> Option<D>,
    aoe_tab_due: impl FnOnce(&mut C) -> bool,
) -> TacticalPick<D> {
    if let Some(d) = party(ctx) {
        return TacticalPick::Party(d);
    }
    if let Some(d) = reflex(ctx) {
        return TacticalPick::Reflex(d);
    }
    if let Some(d) = dispel(ctx) {
        return TacticalPick::Dispel(d);
    }
    if let Some(d) = mark(ctx) {
        return TacticalPick::Mark(d);
    }
    if let Some(d) = assist(ctx) {
        return TacticalPick::Assist(d);
    }
    if aoe_tab_due(ctx) {
        return TacticalPick::AoeTab;
    }
    TacticalPick::Rotation
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每個來源是否有結果，並記錄被呼叫的順序
    fn run(has: [bool; 6]) -> (TacticalPick<&'static str>, Vec<&'static str>) {
        let mut calls: Vec<&'static str> = Vec::new();
        let ask = |name: &'static str, yes: bool| move |c: &mut Vec<&'static str>| {
            c.push(name);
            yes.then_some(name)
        };
        let pick = pick_tactical(
            &mut calls,
            ask("party", has[0]),
            ask("reflex", has[1]),
            ask("dispel", has[2]),
            ask("mark", has[3]),
            ask("assist", has[4]),
            |c: &mut Vec<&'static str>| {
                c.push("aoe_tab");
                has[5]
            },
        );
        (pick, calls)
    }

    #[test]
    fn tactical_priority_order_and_short_circuit() {
        assert_eq!(run([true; 6]), (TacticalPick::Party("party"), vec!["party"]));
        assert_eq!(run([false, true, true, true, true, true]), (TacticalPick::Reflex("reflex"), vec!["party", "reflex"]));
        assert_eq!(
            run([false, false, true, true, true, true]),
            (TacticalPick::Dispel("dispel"), vec!["party", "reflex", "dispel"])
        );
        // 印記有結果時不詢問補師協助（與原本 `if mark_disp.is_none()` 相同）
        assert_eq!(
            run([false, false, false, true, true, true]),
            (TacticalPick::Mark("mark"), vec!["party", "reflex", "dispel", "mark"])
        );
        assert_eq!(run([false, false, false, false, true, true]).0, TacticalPick::Assist("assist"));
        let (p, calls) = run([false, false, false, false, false, true]);
        assert_eq!((p, calls.len()), (TacticalPick::AoeTab, 6));
        let (p, calls) = run([false; 6]);
        assert_eq!((p, calls.len()), (TacticalPick::Rotation, 6));
    }

    fn enabled_node(key: &str) -> ColorNode {
        ColorNode {
            enabled: true,
            min_delay: 25,
            max_delay: 25,
            post_dispatch_cooldown_ms: 400,
            command: if key.is_empty() {
                None
            } else {
                Some(crate::config::NodeCommand {
                    action: "tap".to_owned(),
                    key: key.to_owned(),
                })
            },
            ..Default::default()
        }
    }

    #[test]
    fn gate_blocks_without_target_or_combat_in_manual_first_hit() {
        let mut engine = DecisionEngine::with_seed(42);
        let t0 = Instant::now();
        let mut nodes = BTreeMap::new();
        nodes.insert("Node_Target".to_owned(), enabled_node(""));
        nodes.insert("Node_Combat".to_owned(), enabled_node(""));
        nodes.insert("Skill_1".to_owned(), enabled_node("1"));

        let mut cond = BTreeMap::new();
        cond.insert("Node_Target".to_owned(), true);
        cond.insert("Node_Combat".to_owned(), false);
        cond.insert("Skill_1".to_owned(), true);

        let aoe = AoeModeConfig::default();
        engine.observe(t0, &cond, &nodes, "manual_first_hit", &[], false, &aoe);
        assert!(!engine.snapshot(false).skill_gate);
        assert!(engine.poll_due(t0 + Duration::from_millis(50)).is_none());

        cond.insert("Node_Combat".to_owned(), true);
        engine.observe(t0, &cond, &nodes, "manual_first_hit", &[], false, &aoe);
        assert!(engine.snapshot(false).skill_gate);
        let disp = engine
            .poll_due(t0 + Duration::from_millis(30))
            .expect("進戰且達延遲後應送出 Skill_1");
        assert_eq!(disp.node_name, "Skill_1");
        assert_eq!(disp.key, "1");
    }

    #[test]
    fn tactical_slot_beats_row1_while_aoe_zone_waits_for_aoe_mode() {
        let mut engine = DecisionEngine::with_seed(7);
        let t0 = Instant::now();
        let mut nodes = BTreeMap::new();
        nodes.insert("Node_Target".to_owned(), enabled_node(""));
        nodes.insert("Skill_1".to_owned(), enabled_node("1"));
        nodes.insert("Skill_S1".to_owned(), enabled_node("shift+1"));
        nodes.insert("Skill_S4".to_owned(), enabled_node("shift+4"));

        let mut cond = BTreeMap::new();
        cond.insert("Node_Target".to_owned(), true);
        cond.insert("Skill_1".to_owned(), true);
        cond.insert("Skill_S1".to_owned(), true);
        cond.insert("Skill_S4".to_owned(), true);

        let aoe_cfg = AoeModeConfig {
            enabled: true,
            skill_priority: vec!["Skill_S1".to_owned(), "Skill_1".to_owned()],
            ..Default::default()
        };

        // 單體模式：非 AoE 專區的戰術格 Skill_S4 應優先於第一排 Skill_1，且不選 S1
        engine.observe(t0, &cond, &nodes, "auto", &[], false, &aoe_cfg);
        assert_eq!(engine.snapshot(false).chosen_skill.as_deref(), Some("Skill_S4"));

        // 群怪模式：使用 AoE 白名單，優先選 Skill_S1
        engine.observe(t0, &cond, &nodes, "auto", &[], true, &aoe_cfg);
        assert_eq!(engine.snapshot(true).chosen_skill.as_deref(), Some("Skill_S1"));
    }

    #[test]
    fn cooldown_locks_dispatched_skill_and_falls_through_to_next() {
        let mut engine = DecisionEngine::with_seed(99);
        let t0 = Instant::now();
        let mut nodes = BTreeMap::new();
        nodes.insert("Node_Target".to_owned(), enabled_node(""));
        nodes.insert("Skill_1".to_owned(), enabled_node("1"));
        nodes.insert("Skill_2".to_owned(), enabled_node("2"));

        let mut cond = BTreeMap::new();
        cond.insert("Node_Target".to_owned(), true);
        cond.insert("Skill_1".to_owned(), true);
        cond.insert("Skill_2".to_owned(), true);

        let aoe = AoeModeConfig::default();
        engine.observe(t0, &cond, &nodes, "auto", &[], false, &aoe);
        let t1 = t0 + Duration::from_millis(30);
        let disp = engine.poll_due(t1).expect("應先送出 Skill_1");
        assert_eq!(disp.node_name, "Skill_1");
        engine.complete_dispatch(t1, &disp.node_name);

        // 冷卻鎖 400ms 期間，Skill_1 被鎖住，應改選第二順位的 Skill_2
        let t2 = t1 + Duration::from_millis(50);
        engine.observe(t2, &cond, &nodes, "auto", &[], false, &aoe);
        assert_eq!(engine.snapshot(false).chosen_skill.as_deref(), Some("Skill_2"));
    }

    #[test]
    fn aoe_auto_exits_after_ooc_delay() {
        let mut engine = DecisionEngine::with_seed(1);
        let t0 = Instant::now();
        let mut nodes = BTreeMap::new();
        nodes.insert("Node_Target".to_owned(), enabled_node(""));
        nodes.insert("Node_Combat".to_owned(), enabled_node(""));

        let mut cond = BTreeMap::new();
        cond.insert("Node_Target".to_owned(), false);
        cond.insert("Node_Combat".to_owned(), false);

        let aoe_cfg = AoeModeConfig {
            enabled: true,
            auto_exit_on_ooc: true,
            ooc_exit_delay_ms: 2000,
            ..Default::default()
        };

        // 預開 AoE、還沒進戰：不會開始脫戰倒數（與 Python 相同）
        assert!(!engine.observe(t0, &cond, &nodes, "auto", &[], true, &aoe_cfg));
        assert!(!engine.observe(t0 + Duration::from_millis(5000), &cond, &nodes, "auto", &[], true, &aoe_cfg));
        // 進戰一次後才開始倒數
        let mut fight = cond.clone();
        fight.insert("Node_Combat".to_owned(), true);
        assert!(!engine.observe(t0 + Duration::from_millis(5100), &fight, &nodes, "auto", &[], true, &aoe_cfg));
        let t0 = t0 + Duration::from_millis(5200);
        assert!(!engine.observe(t0, &cond, &nodes, "auto", &[], true, &aoe_cfg));
        assert!(!engine.observe(
            t0 + Duration::from_millis(1500),
            &cond,
            &nodes,
            "auto",
            &[],
            true,
            &aoe_cfg
        ));
        assert!(engine.observe(
            t0 + Duration::from_millis(2100),
            &cond,
            &nodes,
            "auto",
            &[],
            true,
            &aoe_cfg
        ));
    }

    #[test]
    fn auto_aoe_detector_debounces_and_respects_manual_override() {
        let mut det = AutoAoeDetector::new();
        let cfg = AoeModeConfig {
            enabled: true,
            auto_detect: true,
            auto_x: 100,
            auto_y: 100,
            auto_enter_ms: 500,
            auto_exit_ms: 2000,
            ..Default::default()
        };
        let t0 = Instant::now();

        assert_eq!(det.observe(&cfg, true, false, t0), None);
        assert_eq!(
            det.observe(&cfg, true, false, t0 + Duration::from_millis(550)),
            Some(true)
        );
        assert_eq!(
            det.observe(&cfg, true, false, t0 + Duration::from_millis(1200)),
            None
        );
        assert_eq!(
            det.observe(&cfg, false, false, t0 + Duration::from_millis(1400)),
            None
        );
        assert_eq!(
            det.observe(&cfg, true, false, t0 + Duration::from_millis(1500)),
            None
        );
        assert_eq!(
            det.observe(&cfg, true, false, t0 + Duration::from_millis(2050)),
            Some(true)
        );
        assert_eq!(
            det.observe(&cfg, false, true, t0 + Duration::from_millis(2100)),
            None
        );
        assert_eq!(
            det.observe(&cfg, false, true, t0 + Duration::from_millis(4200)),
            Some(false)
        );
    }
    #[test]
    fn aoe_auto_tab_schedules_retries_and_stops_at_limit() {
        let cfg = AoeModeConfig { enabled: true, tab_delay_ms: 220, tab_retry_ms: 450, tab_max_attempts: 2, ..Default::default() };
        let mut t = AoeTabScheduler::new();
        let t0 = Instant::now();
        // 戰鬥中有目標：不排程
        t.observe(&cfg, true, true, true, true, t0);
        assert!(!t.is_due(&cfg, true, false, true, true, t0 + Duration::from_millis(500)));
        // 目標死亡：220ms 後才到期
        t.observe(&cfg, true, false, true, true, t0);
        assert!(!t.is_due(&cfg, true, false, true, true, t0 + Duration::from_millis(200)));
        let t1 = t0 + Duration::from_millis(230);
        assert!(t.is_due(&cfg, true, false, true, true, t1));
        assert_eq!(t.mark_dispatched(&cfg, t1), (1, 2, false));
        t.observe(&cfg, true, false, true, true, t1);
        assert!(!t.is_due(&cfg, true, false, true, true, t1 + Duration::from_millis(400)));
        let t2 = t1 + Duration::from_millis(460);
        assert!(t.is_due(&cfg, true, false, true, true, t2));
        assert_eq!(t.mark_dispatched(&cfg, t2), (2, 2, true));
        t.observe(&cfg, true, false, true, true, t2);
        assert!(!t.is_due(&cfg, true, false, true, true, t2 + Duration::from_secs(5)));
        // 選到新目標後重新計數
        t.observe(&cfg, true, true, true, true, t2);
        t.observe(&cfg, true, false, true, true, t2);
        assert!(t.is_due(&cfg, true, false, true, true, t2 + Duration::from_millis(230)));
        // 脫戰立刻清除
        t.observe(&cfg, true, false, false, true, t2);
        assert!(!t.is_due(&cfg, true, false, true, true, t2 + Duration::from_secs(5)));
    }

    #[test]
    fn aoe_auto_tab_requires_combat_node_and_auto_tab() {
        let cfg = AoeModeConfig { enabled: true, ..Default::default() };
        let mut t = AoeTabScheduler::new();
        let t0 = Instant::now();
        assert!(t.observe(&cfg, true, false, true, false, t0).is_some());
        assert!(t.observe(&cfg, true, false, true, false, t0).is_none(), "只提示一次");
        assert!(!t.is_due(&cfg, true, false, true, false, t0 + Duration::from_secs(1)));
        let off = AoeModeConfig { enabled: true, auto_tab: false, ..Default::default() };
        let mut t = AoeTabScheduler::new();
        t.observe(&off, true, false, true, true, t0);
        assert!(!t.is_due(&off, true, false, true, true, t0 + Duration::from_secs(1)));
        // AoE 沒開：不送
        let mut t = AoeTabScheduler::new();
        t.observe(&cfg, false, false, true, true, t0);
        assert!(!t.is_due(&cfg, false, false, true, true, t0 + Duration::from_secs(1)));
    }
}
