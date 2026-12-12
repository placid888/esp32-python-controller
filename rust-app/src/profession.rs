//! 生活專業模組：常用專業巨集範本與非阻塞批量加工節拍器（Phase 5）。
//!
//! 設計原則：
//! - 全程非阻塞（純 `Instant` 時間戳推進），絕不 sleep 卡住 UI 主執行緒。
//! - 每次送鍵皆走 `UdpTransport`，完全受 Dry Run 安全鎖與「停止全部」保護。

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
}
