//! 傷害結算色條（對應 `python/damage_strip.py`）。
//!
//! 插件脫戰後，在身分色條下方 `y + 20` 畫一排色條，內容是 C_DamageMeter 的本場結算。
//! 格式（magic `'D'` = 0x44，與身分色條同一套訊框）：
//! 序號(1) 頁碼(1：高 4 位第幾頁、低 4 位共幾頁) 旗標(1：bit0 讀得到) 總傷害(5) 戰鬥時間 0.1 秒(2)
//! ＋ 最多 3 個技能：技能ID(3) 傷害(5)。插件每 0.4 秒換一頁，收齊同一序號的所有頁就是一場的結算。

use crate::safety_guards::decode_frame_cells;
#[cfg(test)]
use crate::safety_guards::frame_to_cells;
use std::collections::BTreeMap;

pub const DAMAGE_MAGIC: u8 = 0x44;
pub const DAMAGE_Y_OFFSET: i32 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellDamage {
    pub id: u32,
    pub amount: u64,
}

/// 單頁解碼結果
#[derive(Debug, Clone, PartialEq)]
pub struct DamagePage {
    pub seq: u8,
    pub page: u8,
    pub pages: u8,
    pub readable: bool,
    pub total: u64,
    pub duration_s: f64,
    pub spells: Vec<SpellDamage>,
}

/// 收齊一場後的結算
#[derive(Debug, Clone, PartialEq)]
pub struct DamageSummary {
    pub readable: bool,
    pub total: u64,
    pub duration_s: f64,
    pub dps: Option<f64>,
    pub spells: Vec<SpellDamage>,
}

impl DamageSummary {
    /// 寫進戰鬥紀錄的格式（與 Python `combat_recorder.damage` 相同欄位）
    pub fn to_record_json(&self) -> serde_json::Value {
        serde_json::json!({
            "readable": self.readable,
            "total": self.total,
            "duration": self.duration_s,
            "dps": self.dps,
            "spells": self
                .spells
                .iter()
                .map(|s| serde_json::json!({"id": s.id, "amount": s.amount}))
                .collect::<Vec<_>>(),
        })
    }
}

fn be(data: &[u8]) -> u64 {
    data.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b))
}

/// 解碼一排色條格
pub fn decode_cells(cells: &[Option<(u8, u8, u8)>]) -> Option<DamagePage> {
    let p = decode_frame_cells(cells, DAMAGE_MAGIC)?;
    if p.len() < 10 {
        return None;
    }
    let mut spells = Vec::new();
    let mut i = 10;
    while i + 8 <= p.len() {
        spells.push(SpellDamage {
            id: be(&p[i..i + 3]) as u32,
            amount: be(&p[i + 3..i + 8]),
        });
        i += 8;
    }
    Some(DamagePage {
        seq: p[0],
        page: (p[1] >> 4) + 1,
        pages: (p[1] & 0x0F).max(1),
        readable: p[2] & 1 != 0,
        total: be(&p[3..8]),
        duration_s: be(&p[8..10]) as f64 / 10.0,
        spells,
    })
}

/// 與插件 `NS.DamageBuildCells` 相同的編碼（測試用）
#[cfg(test)]
pub fn encode_cells(
    seq: u8,
    page: u8,
    pages: u8,
    readable: bool,
    total: u64,
    duration_s: f64,
    spells: &[(u32, u64)],
) -> Vec<Option<(u8, u8, u8)>> {
    let mut payload = vec![seq, ((page - 1) << 4) | pages, u8::from(readable)];
    payload.extend_from_slice(&total.to_be_bytes()[3..]);
    let dur = ((duration_s * 10.0) as u64).min(65_535) as u16;
    payload.extend_from_slice(&dur.to_be_bytes());
    for (id, amount) in spells {
        payload.extend_from_slice(&id.to_be_bytes()[1..]);
        payload.extend_from_slice(&amount.to_be_bytes()[3..]);
    }
    frame_to_cells(DAMAGE_MAGIC, &payload)
}

/// 收齊同一序號的各頁；開始監控時畫面上的舊結算（第一個看到的序號）不算
#[derive(Debug, Default)]
pub struct DamageCollector {
    started: bool,
    /// 戰鬥中幾次沒看到結算
    blank: u8,
    ignored_seq: Option<u8>,
    done_seq: Option<u8>,
    cur_seq: Option<u8>,
    pages: BTreeMap<u8, DamagePage>,
}

impl DamageCollector {
    pub fn new() -> Self {
        Self::default()
    }

    /// 還不知道畫面上有沒有舊結算
    pub fn waiting(&self) -> bool {
        !self.started
    }

    /// 戰鬥中沒看到結算：三次就確定沒有舊的，下一個看到的就是真的
    pub fn nothing_old(&mut self) {
        self.blank += 1;
        self.started |= self.blank >= 3;
    }

    /// 餵一筆解碼結果；收齊一場時回傳結算
    pub fn feed(&mut self, decoded: Option<DamagePage>) -> Option<DamageSummary> {
        let page = decoded?;
        let seq = page.seq;
        if !self.started {
            self.started = true;
            self.ignored_seq = Some(seq);
            return None;
        }
        if Some(seq) == self.ignored_seq || Some(seq) == self.done_seq {
            return None;
        }
        if Some(seq) != self.cur_seq {
            self.cur_seq = Some(seq);
            self.pages.clear();
        }
        let need = page.pages as usize;
        self.pages.insert(page.page, page);
        if self.pages.len() < need {
            return None;
        }
        self.done_seq = Some(seq);
        let spells = self.pages.values().flat_map(|p| p.spells.clone()).collect();
        let first = self.pages.values().next()?;
        let dps = if first.readable && first.duration_s > 0.0 {
            Some((first.total as f64 / first.duration_s * 10.0).round() / 10.0)
        } else {
            None
        };
        Some(DamageSummary {
            readable: first.readable,
            total: first.total,
            duration_s: first.duration_s,
            dps,
            spells,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_roundtrip_matches_addon_format() {
        let cells = encode_cells(7, 1, 2, true, 1_234_567, 42.5, &[(133, 500_000), (19434, 250)]);
        let p = decode_cells(&cells).expect("應能解碼");
        assert_eq!(p.seq, 7);
        assert_eq!((p.page, p.pages), (1, 2));
        assert!(p.readable);
        assert_eq!(p.total, 1_234_567);
        assert!((p.duration_s - 42.5).abs() < 1e-9);
        assert_eq!(p.spells[1], SpellDamage { id: 19434, amount: 250 });

        let mut bad = cells.clone();
        bad[20] = Some((0, 0, 0));
        bad[21] = Some((3, 3, 3));
        assert!(decode_cells(&bad).is_none() || decode_cells(&bad) != Some(p.clone()));
    }

    #[test]
    fn the_first_fight_counts_when_nothing_was_shown() {
        let mut c = DamageCollector::new();
        for _ in 0..3 {
            assert!(c.waiting() && c.feed(None).is_none());
            c.nothing_old();
        }
        assert!(!c.waiting());
        assert!(c.feed(decode_cells(&encode_cells(1, 1, 1, true, 10, 1.0, &[]))).is_some());
    }

    #[test]
    fn collector_skips_stale_and_merges_pages() {
        let mut c = DamageCollector::new();
        // 開始監控時畫面上的舊結算不算
        assert!(c.feed(decode_cells(&encode_cells(3, 1, 1, true, 10, 1.0, &[]))).is_none());
        assert!(c.feed(decode_cells(&encode_cells(3, 1, 1, true, 10, 1.0, &[]))).is_none());

        assert!(c
            .feed(decode_cells(&encode_cells(4, 1, 2, true, 9000, 30.0, &[(1, 5000)])))
            .is_none());
        let done = c
            .feed(decode_cells(&encode_cells(4, 2, 2, true, 9000, 30.0, &[(2, 4000)])))
            .expect("兩頁收齊");
        assert_eq!(done.total, 9000);
        assert_eq!(done.dps, Some(300.0));
        assert_eq!(done.spells.len(), 2);
        // 同一場不重複回報
        assert!(c
            .feed(decode_cells(&encode_cells(4, 1, 2, true, 9000, 30.0, &[(1, 5000)])))
            .is_none());

        let secret = c
            .feed(decode_cells(&encode_cells(5, 1, 1, false, 0, 12.0, &[])))
            .expect("讀不到也要回報");
        assert!(!secret.readable);
        assert_eq!(secret.dps, None);
    }
}
