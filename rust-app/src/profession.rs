//! 生活專業模組：常用專業巨集範本與非阻塞批量加工節拍器（Phase 5）。
//!
//! 設計原則：
//! - 全程非阻塞（純 `Instant` 時間戳推進），絕不 sleep 卡住 UI 主執行緒。
//! - 每次送鍵皆走 `UdpTransport`，完全受 Dry Run 安全鎖與「停止全部」保護。

use crate::decision::CombatDispatch;
use serde::Deserialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// 單一生活專業巨集範本
#[allow(dead_code)]
pub struct ProfessionPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub default_interval_ms: u32,
    pub macro_text: &'static str,
    pub note: &'static str,
}

/// 常用生活專業預設清單（對齊 `python/profession_assist.py`）
pub const PROFESSION_PRESETS: [ProfessionPreset; 7] = [
    ProfessionPreset {
        id: "enchanting",
        label: "附魔：分解綠藍裝 (Disenchant)",
        default_interval_ms: 2200,
        macro_text: "#showtooltip 分解\n/cast 分解\n/use 0 1",
        note: "每次間隔約 2.2 秒，適合將待拆裝備依序放進對應背包格批量分解。",
    },
    ProfessionPreset {
        id: "jewelcrafting",
        label: "珠寶：批量勘探礦石 (Prospecting)",
        default_interval_ms: 2200,
        macro_text: "#showtooltip 勘探\n/cast 勘探\n/use 礦石名稱",
        note: "請將「礦石名稱」換成目標礦石名稱後使用單鍵節拍。",
    },
    ProfessionPreset {
        id: "inscription",
        label: "銘文：批量研磨草藥 (Milling)",
        default_interval_ms: 2200,
        macro_text: "#showtooltip 研磨\n/cast 研磨\n/use 草藥名稱",
        note: "請將「草藥名稱」換成目標草藥，適合消化大批零散草藥。",
    },
    ProfessionPreset {
        id: "engineering",
        label: "工程：拆解廢料／開零件 (Salvage)",
        default_interval_ms: 2200,
        macro_text: "/use 一堆廢料\n/use 工程零件箱",
        note: "適合連續拆解廢料堆或開啟工程戰利品箱。",
    },
    ProfessionPreset {
        id: "tailoring",
        label: "裁縫：拆布／重複加工 (Unravel)",
        default_interval_ms: 2200,
        macro_text: "#showtooltip 拆解\n/cast 拆解\n/use 布料名稱",
        note: "適合批量拆解布料或重複製捲。",
    },
    ProfessionPreset {
        id: "blacksmithing",
        label: "鍛造：開材料箱／重複加工",
        default_interval_ms: 2300,
        macro_text: "/use 鍛造材料箱",
        note: "適合連續開啟材料箱或重複精煉加工。",
    },
    ProfessionPreset {
        id: "leatherworking",
        label: "製皮：開材料袋／批量加工",
        default_interval_ms: 2300,
        macro_text: "/use 製皮材料袋",
        note: "適合連續開啟製皮材料袋或重複加工。",
    },
];

/// 非阻塞批量加工節拍器（純時間戳狀態機）
#[derive(Debug, Clone)]
pub struct BatchCraftRunner {
    running: bool,
    key: String,
    total_count: u32,
    sent_count: u32,
    interval: Duration,
    next_due: Option<Instant>,
}

impl BatchCraftRunner {
    pub fn new() -> Self {
        Self {
            running: false,
            key: "0".to_owned(),
            total_count: 20,
            sent_count: 0,
            interval: Duration::from_millis(2200),
            next_due: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn progress(&self) -> (u32, u32) {
        (self.sent_count, self.total_count)
    }

    /// 啟動批量節拍（驗證按鍵、次數 1..=500 與間隔 500..=30000 ms）
    pub fn start(
        &mut self,
        now: Instant,
        key: &str,
        count: u32,
        interval_ms: u32,
    ) -> Result<(), String> {
        let trimmed = key.trim();
        if trimmed.is_empty() || trimmed.len() > 16 {
            return Err("批量加工按鍵不可為空且不可超過 16 字元".to_owned());
        }
        if count == 0 || count > 500 {
            return Err("批量次數必須介於 1 到 500".to_owned());
        }
        if !(500..=30_000).contains(&interval_ms) {
            return Err("加工間隔必須介於 500 到 30000 毫秒".to_owned());
        }
        self.running = true;
        self.key = trimmed.to_owned();
        self.total_count = count;
        self.sent_count = 0;
        self.interval = Duration::from_millis(u64::from(interval_ms));
        self.next_due = Some(now + Duration::from_millis(300));
        Ok(())
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.next_due = None;
    }

    /// 檢查是否到達下一次送鍵時間；回傳 `Some((key, 第幾次, 總次數))`
    pub fn poll_due(&mut self, now: Instant) -> Option<(String, u32, u32)> {
        if !self.running {
            return None;
        }
        let due = self.next_due?;
        if now < due {
            return None;
        }
        self.sent_count += 1;
        let current = self.sent_count;
        let total = self.total_count;
        if self.sent_count >= self.total_count {
            self.running = false;
            self.next_due = None;
        } else {
            self.next_due = Some(now + self.interval);
        }
        Some((self.key.clone(), current, total))
    }
}

// ============================================================================
// Phase 12：戰後自動拾取與自動剝皮狀態機（1:1 移植自 Python `profession_assist.py`）
// ============================================================================

fn default_interact_key() -> String {
    "f".to_owned()
}
fn default_loot_delay_ms() -> u64 {
    650
}
fn default_skin_delay_ms() -> u64 {
    950
}
fn default_skin_interval_ms() -> u64 {
    1850
}
fn default_skin_attempts() -> u32 {
    1
}
fn default_min_combat_s() -> f32 {
    1.5
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfessionAssistConfig {
    #[serde(default)]
    pub auto_loot: bool,
    #[serde(default)]
    pub auto_skin: bool,
    #[serde(default = "default_interact_key")]
    pub interact_key: String,
    #[serde(default)]
    pub skin_key: String,
    #[serde(default = "default_loot_delay_ms")]
    pub loot_delay_ms: u64,
    #[serde(default = "default_skin_delay_ms")]
    pub skin_delay_ms: u64,
    #[serde(default = "default_skin_interval_ms")]
    pub skin_interval_ms: u64,
    #[serde(default = "default_skin_attempts")]
    pub skin_attempts: u32,
    #[serde(default = "default_min_combat_s")]
    pub min_combat_s: f32,
}

impl Default for ProfessionAssistConfig {
    fn default() -> Self {
        Self {
            auto_loot: false,
            auto_skin: false,
            interact_key: default_interact_key(),
            skin_key: String::new(),
            loot_delay_ms: default_loot_delay_ms(),
            skin_delay_ms: default_skin_delay_ms(),
            skin_interval_ms: default_skin_interval_ms(),
            skin_attempts: default_skin_attempts(),
            min_combat_s: default_min_combat_s(),
        }
    }
}

impl ProfessionAssistConfig {
    pub fn validate(&self) -> Result<(), String> {
        let ik = self.interact_key.trim();
        if ik.is_empty() || ik.len() > 15 {
            return Err("互動拾取鍵不可為空且不可超過 15 字元".to_owned());
        }
        if self.skin_key.trim().len() > 15 {
            return Err("剝皮鍵不可超過 15 字元".to_owned());
        }
        if !(150..=5000).contains(&self.loot_delay_ms) {
            return Err("拾取延遲 loot_delay_ms 需介於 150–5000 ms".to_owned());
        }
        if !(300..=5000).contains(&self.skin_delay_ms) {
            return Err("剝皮延遲 skin_delay_ms 需介於 300–5000 ms".to_owned());
        }
        if !(600..=6000).contains(&self.skin_interval_ms) {
            return Err("剝皮間隔 skin_interval_ms 需介於 600–6000 ms".to_owned());
        }
        if !(1..=5).contains(&self.skin_attempts) {
            return Err("剝皮次數 skin_attempts 需介於 1–5".to_owned());
        }
        if !(0.2..=30.0).contains(&self.min_combat_s) {
            return Err("最短戰鬥時間 min_combat_s 需介於 0.2–30.0 秒".to_owned());
        }
        Ok(())
    }
}

/// 戰後自動拾取與剝皮非阻塞排程器（重進戰立刻取消，絕不搶戰鬥鍵）
pub struct PostCombatLootController {
    cfg: ProfessionAssistConfig,
    in_combat: bool,
    combat_started_at: Option<Instant>,
    queue: VecDeque<(Instant, &'static str, String)>,
}

impl PostCombatLootController {
    pub fn new(cfg: ProfessionAssistConfig) -> Self {
        Self {
            cfg,
            in_combat: false,
            combat_started_at: None,
            queue: VecDeque::new(),
        }
    }

    pub fn reset(&mut self) {
        self.in_combat = false;
        self.combat_started_at = None;
        self.queue.clear();
    }

    fn schedule_post_combat(&mut self, now: Instant) {
        self.queue.clear();
        if !(self.cfg.auto_loot || self.cfg.auto_skin) {
            return;
        }
        let ik = self.cfg.interact_key.trim().to_ascii_lowercase();
        let sk = if self.cfg.skin_key.trim().is_empty() {
            ik.clone()
        } else {
            self.cfg.skin_key.trim().to_ascii_lowercase()
        };
        let mut cursor = now + Duration::from_millis(self.cfg.loot_delay_ms);
        if self.cfg.auto_loot {
            self.queue.push_back((cursor, "PROF_LOOT", ik));
            cursor += Duration::from_millis(self.cfg.skin_delay_ms);
        }
        if self.cfg.auto_skin {
            for i in 0..self.cfg.skin_attempts {
                let due = cursor + Duration::from_millis(self.cfg.skin_interval_ms * u64::from(i));
                self.queue.push_back((due, "PROF_SKIN", sk.clone()));
            }
        }
    }

    /// 推進狀態機：僅在脫戰且戰鬥持續 >= min_combat_s 後排程送出拾取／剝皮鍵
    pub fn step(&mut self, in_combat: bool, now: Instant) -> Option<CombatDispatch> {
        if in_combat {
            if !self.in_combat {
                self.in_combat = true;
                self.combat_started_at = Some(now);
            }
            if !self.queue.is_empty() {
                self.queue.clear();
            }
            return None;
        }

        // 偵測戰鬥結束（true -> false）
        if self.in_combat && !in_combat {
            let dur = self
                .combat_started_at
                .map(|t| now.saturating_duration_since(t).as_secs_f32())
                .unwrap_or(0.0);
            self.in_combat = false;
            self.combat_started_at = None;
            if dur >= self.cfg.min_combat_s {
                self.schedule_post_combat(now);
            }
        }

        let (due, _, _) = self.queue.front()?;
        if now.saturating_duration_since(*due) > Duration::from_secs(8) {
            self.queue.clear();
            return None;
        }
        if now < *due {
            return None;
        }
        let (_, kind, key) = self.queue.pop_front()?;
        Some(CombatDispatch {
            node_name: kind.to_owned(),
            action: "tap".to_owned(),
            key,
            delay_ms: 0,
        })
    }
}

/// Phase 14：非阻塞「一鍵採礦／採草 → 等待讀條 → 自動上坐騎」兩段式排程器
#[derive(Debug, Clone)]
pub struct GatherMountRunner {
    pending_mount: Option<(Instant, String)>,
}

impl GatherMountRunner {
    pub fn new() -> Self {
        Self {
            pending_mount: None,
        }
    }

    pub fn is_pending(&self) -> bool {
        self.pending_mount.is_some()
    }

    pub fn stop(&mut self) {
        self.pending_mount = None;
    }

    /// 啟動採集流程：驗證按鍵與讀條時間（800..=6000ms），立即回傳第一段互動鍵並排程第二段坐騎鍵
    pub fn trigger(
        &mut self,
        now: Instant,
        interact_key: &str,
        mount_key: &str,
        cast_ms: u64,
    ) -> Result<(String, bool), String> {
        let ik = interact_key.trim().to_ascii_lowercase();
        if ik.is_empty() || ik.len() > 15 {
            return Err("採集互動鍵不可為空且不可超過 15 字元".to_owned());
        }
        if !(800..=6000).contains(&cast_ms) {
            return Err("採集讀條等待時間需介於 800–6000 ms".to_owned());
        }
        let mk = mount_key.trim().to_ascii_lowercase();
        if mk.len() > 15 {
            return Err("坐騎按鍵不可超過 15 字元".to_owned());
        }
        if mk.is_empty() {
            self.pending_mount = None;
            Ok((ik, false))
        } else {
            self.pending_mount = Some((now + Duration::from_millis(cast_ms), mk));
            Ok((ik, true))
        }
    }

    /// 檢查讀條等待是否到期，到期回傳坐騎鍵並清除排程
    pub fn poll_mount(&mut self, now: Instant) -> Option<String> {
        let (due, _) = self.pending_mount.as_ref()?;
        if now < *due {
            return None;
        }
        self.pending_mount.take().map(|(_, key)| key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_runner_validates_and_completes_cleanly() {
        let mut runner = BatchCraftRunner::new();
        let t0 = Instant::now();
        assert!(runner.start(t0, "", 5, 1000).is_err());
        assert!(runner.start(t0, "0", 0, 1000).is_err());
        assert!(runner.start(t0, "0", 5, 100).is_err());

        runner.start(t0, "0", 2, 1000).expect("合法參數應啟動成功");
        assert!(runner.is_running());
        assert!(runner.poll_due(t0 + Duration::from_millis(100)).is_none());

        let first = runner
            .poll_due(t0 + Duration::from_millis(350))
            .expect("第 1 次應到期");
        assert_eq!(first, ("0".to_owned(), 1, 2));
        assert!(runner.is_running());

        let second = runner
            .poll_due(t0 + Duration::from_millis(1400))
            .expect("第 2 次應到期");
        assert_eq!(second, ("0".to_owned(), 2, 2));
        assert!(!runner.is_running());
    }

    #[test]
    fn post_combat_loot_schedules_after_min_duration_and_cancels_on_recombat() {
        let mut cfg = ProfessionAssistConfig::default();
        cfg.auto_loot = true;
        cfg.auto_skin = true;
        cfg.interact_key = "f".to_owned();
        cfg.loot_delay_ms = 500;
        cfg.skin_delay_ms = 800;
        cfg.skin_attempts = 1;
        cfg.min_combat_s = 1.0;
        cfg.validate().expect("專業輔助設定應合法");

        let mut ctrl = PostCombatLootController::new(cfg);
        let t0 = Instant::now();

        // 進入戰鬥持續 1.5s 後脫戰
        assert!(ctrl.step(true, t0).is_none());
        assert!(ctrl.step(false, t0 + Duration::from_millis(1500)).is_none());

        // 等 550ms 後送出拾取鍵 f
        let loot = ctrl
            .step(false, t0 + Duration::from_millis(2050))
            .expect("應送出戰後拾取鍵");
        assert_eq!(loot.node_name, "PROF_LOOT");
        assert_eq!(loot.key, "f");

        // 尚未到剝皮時間突然重新進戰 → 立即清空排程
        assert!(ctrl.step(true, t0 + Duration::from_millis(2200)).is_none());
        assert!(ctrl.step(false, t0 + Duration::from_millis(2300)).is_none()); // 短戰 < 1.0s 不觸發
        assert!(ctrl.step(false, t0 + Duration::from_millis(4000)).is_none());
    }

    #[test]
    fn gather_mount_runner_schedules_mount_and_respects_stop() {
        let mut gm = GatherMountRunner::new();
        let t0 = Instant::now();
        let (ik, will_mount) = gm.trigger(t0, "f", "x", 2400).expect("應啟動採集上坐騎");
        assert_eq!(ik, "f");
        assert!(will_mount);
        assert!(gm.is_pending());
        assert!(gm.poll_mount(t0 + Duration::from_millis(2000)).is_none());
        assert_eq!(
            gm.poll_mount(t0 + Duration::from_millis(2500)),
            Some("x".to_owned())
        );
        assert!(!gm.is_pending());

        // 中途停止會清除待按坐騎鍵
        let _ = gm.trigger(t0, "f", "x", 1500).unwrap();
        gm.stop();
        assert!(gm.poll_mount(t0 + Duration::from_millis(2000)).is_none());
    }
}
