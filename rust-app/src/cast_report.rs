//! 技能回報：讀插件（`ESP32AssistBlocks_Cast.lua`，v5.4 起）畫在身分色塊下方第 6 排的色條，
//! 知道剛按的技能放出來了沒、沒放出來是什麼原因。
//!
//! 和其他色塊在同一張擷取畫面裡一起讀，不另外截圖。沒有這一排（舊插件、被擋住）時一切照舊。

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// 相對身分色塊 y
pub const CAST_Y_OFFSET: i32 = 50;
pub const MAGIC: u8 = 0x43; // 'C'
/// 一次多出這麼多，當作插件重新載入、次數重算
const JUMP: u8 = 40;
/// 這麼久沒讀到就當作沒有
const LOST: Duration = Duration::from_secs(1);
/// 原因代碼 1..=REASONS，與插件同步
pub const REASONS: usize = 11;

/// （簡短說法, 怎麼做）
pub fn reason_text(code: u8) -> (&'static str, &'static str) {
    match code {
        1 => ("離太遠", "離目標太遠，靠近一點"),
        2 => ("沒有面向敵人", "轉過去面向敵人"),
        3 => ("被擋住", "中間有東西擋住，換個位置"),
        4 => ("移動中不能放", "這個技能要站著不動才能放"),
        5 => ("目標不對", "這個目標不能打，換一個"),
        6 => ("能量或資源不夠", "等一下就會補回來"),
        7 => ("被控制住", "被暈住或沉默，等它結束"),
        8 => ("要在敵人背後", "繞到敵人背後"),
        9 => ("要先潛行", "這個技能要在潛行時才能放"),
        10 => ("離太近", "退後一點"),
        11 => ("騎著坐騎", "先下坐騎"),
        _ => ("沒放出來", "遊戲沒有說原因"),
    }
}

/// 插件的格號 → 設定檔裡的節點名稱
fn node(slot: u8) -> Option<String> {
    match slot {
        1..=10 => Some(format!("Skill_{}", slot % 10)),
        11..=20 => Some(format!("Skill_S{}", (slot - 10) % 10)),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CastEvent {
    Good(String),
    /// 沒放出來：哪一格（不一定知道）、原因
    Bad(Option<String>, u8),
}

/// 給畫面看的
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CastView {
    /// 插件有在回報
    pub live: bool,
    /// 角色正在讀條或引導
    pub casting: bool,
    pub good: u32,
    /// 放成功過的技能格
    pub slots: BTreeSet<String>,
    /// 各技能格最近一次放成功是什麼時候
    pub done: BTreeMap<String, Instant>,
    /// 各原因累計幾次；第 0 個不用
    pub bad: [u32; REASONS + 1],
    /// 剛剛沒放出來的原因，之後有放成功就清掉
    pub last_bad: Option<(u8, Instant)>,
    /// 按了一陣子都放不出來、先讓位的技能格
    pub benched: Vec<String>,
}

#[derive(Default)]
pub struct CastReader {
    seen: Option<(u8, u8)>,
    at: Option<Instant>,
    pub view: CastView,
}

impl CastReader {
    /// `cells` 是這一輪讀到的 56 格；回傳新發生的事
    pub fn read(&mut self, cells: &[Option<(u8, u8, u8)>], now: Instant) -> Vec<CastEvent> {
        let mut out = Vec::new();
        if let Some(&[good, a, b, bad, slot, reason, busy]) = crate::safety_guards::decode_frame_cells(cells, MAGIC).as_deref() {
            self.at = Some(now);
            self.view.casting = busy != 0;
            if let Some((g0, b0)) = self.seen.replace((good, bad)) {
                let (g, f) = (good.wrapping_sub(g0), bad.wrapping_sub(b0));
                if g < JUMP && f < JUMP {
                    if g > 0 {
                        self.view.good += u32::from(g);
                        self.view.last_bad = None;
                        let last = if g > 1 { vec![b, a] } else { vec![a] };
                        let last: Vec<_> = last.into_iter().filter_map(node).collect();
                        self.view.slots.extend(last.iter().cloned());
                        self.view.done.extend(last.iter().map(|n| (n.clone(), now)));
                        out.extend(last.into_iter().map(CastEvent::Good));
                    }
                    if f > 0 {
                        let r = if usize::from(reason) <= REASONS { reason } else { 0 };
                        self.view.bad[usize::from(r)] += u32::from(f);
                        self.view.last_bad = Some((r, now));
                        out.push(CastEvent::Bad(node(slot), r));
                    }
                }
            }
        }
        self.view.live = self.at.is_some_and(|t| now.saturating_duration_since(t) < LOST);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_guards::frame_to_cells;

    fn strip(p: [u8; 6]) -> Vec<Option<(u8, u8, u8)>> {
        let mut p = p.to_vec();
        p.push(0);
        frame_to_cells(MAGIC, &p)
    }

    #[test]
    fn reads_what_the_addon_draws() {
        // 用 LuaJIT 跑插件真正畫出來的顏色
        let lua = "303 033 100 300 010 013 001 000 230 002 000 100 030 001 000 030 110";
        let mut cells: Vec<_> = lua.split(' ').map(|c| { let b = c.as_bytes(); Some((b[0] - 48, b[1] - 48, b[2] - 48)) }).collect();
        cells.resize(56, Some((0, 0, 0)));
        assert_eq!(cells, strip([4, 11, 2, 1, 3, 1]));
        let t = Instant::now();
        let mut r = CastReader::default();
        assert!(r.read(&strip([2, 1, 1, 0, 0, 0]), t).is_empty(), "第一次讀到只記數字");
        let ev = r.read(&cells, t);
        assert_eq!(ev, [CastEvent::Good("Skill_2".into()), CastEvent::Good("Skill_S1".into()), CastEvent::Bad(Some("Skill_3".into()), 1)]);
        assert!(r.read(&cells, t).is_empty());
        assert_eq!(r.view.done, BTreeMap::from([("Skill_2".into(), t), ("Skill_S1".into(), t)]));
        assert_eq!((r.view.good, r.view.bad[1], r.view.last_bad), (2, 1, Some((1, t))));
    }

    #[test]
    fn counts_wrap_and_reloads_do_not_count() {
        let t = Instant::now();
        let mut r = CastReader::default();
        r.read(&strip([255, 10, 1, 9, 0, 2]), t);
        assert_eq!(r.read(&strip([0, 20, 10, 9, 0, 2]), t), [CastEvent::Good("Skill_S0".into())]);
        r.read(&strip([90, 1, 1, 90, 1, 1]), t);
        assert!(r.read(&strip([0, 0, 0, 0, 0, 0]), t).is_empty(), "/reload 之後重新算");
        assert_eq!(r.read(&strip([1, 0, 0, 1, 0, 99]), t), [CastEvent::Bad(None, 0)]);
        assert!(r.view.live);
        r.read(&[None; 56], t + Duration::from_millis(500));
        assert!(r.view.live, "閃一下不算");
        r.read(&[None; 56], t + Duration::from_secs(2));
        assert!(!r.view.live);
    }
}
