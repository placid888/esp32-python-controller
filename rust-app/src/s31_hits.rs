//! 哪些技能是「終結技」和「大招」，戰鬥畫面和戰後報告用來標顏色。
//!
//! 遊戲在戰鬥中不給每一下的傷害，所以照技能種類分，不是照實際打了多少。

/// 把攢好的點數（連擊點、聖能、裂片）一次打出去，或只能打快死的目標
const FINISH: [&str; 17] = [
    "剔骨", "抹殺", "割裂", "毒化", "正中眉心", "黑火藥", "兇猛撕咬", "撕扯", "聖殿騎士之裁決", "神性風暴", "公正之盾", "斬殺", "擊殺射擊",
    "幽冥掌", "暗言術：死", "混沌箭", "暗影灼燒",
];

/// 單下特別痛，或要等很久才能再按一次的爆發
const BIG: [&str; 56] = [
    // 獵人
    "狂野怒火", "強擊", "瞄準射擊", "急速射擊", "擊倒", "火槍", // 盜賊
    "伏擊", "死印", "暗影之舞", // 戰士
    "致死打擊", "千鈞潰擊", "劍刃風暴", "魯莽", "暴怒", "歐丁之怒", // 法師
    "冰霜射線", "冰霜之球", "燃灼", "炎爆術", "隕石", "秘法奔騰", // 聖騎士
    "復仇之怒", "灰燼甦醒", // 術士
    "召喚暗凝", "召喚惡魔暴君", "召喚煉獄火", "邪惡狂喜", // 德魯伊
    "狂暴", "星湧術", "星殞術", // 牧師
    "聖言術：譴", "暗言術：瘋", "虛無形態", // 薩滿
    "野性之魂", "末日之風", "火元素", "大地震擊", "風暴守護者", // 死亡騎士
    "冰霜之柱", "滅寂", "冰霜巨龍之怒", "黑暗變身", "亡靈大軍", "符文武器幻舞", // 武僧
    "狂拳連打", "召喚白虎雪怒", "召喚玄牛怒兆", // 惡魔獵人
    "惡魔化身", "魔眼光束", "獵殺追擊", "虛無惡魔化身", "收割", // 喚能師
    "龍之怒", "永恆奔騰", "深層吐息", "地裂崩引",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hit {
    #[default]
    Plain,
    Big,
    Finish,
}

impl Hit {
    pub fn of(name: &str) -> Self {
        let n = crate::class_logic::base_name(name);
        if FINISH.contains(&n.as_str()) {
            Self::Finish
        } else if BIG.contains(&n.as_str()) {
            Self::Big
        } else {
            Self::Plain
        }
    }

    /// 送給手機的代號
    pub fn code(self) -> u8 {
        match self {
            Self::Plain => 0,
            Self::Big => 1,
            Self::Finish => 2,
        }
    }

    /// 顏色以外也要看得出來
    pub fn word(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Big => "大招",
            Self::Finish => "終結技",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_name_is_a_real_skill() {
        let known: HashSet<String> = crate::class_logic::data().classes.iter().flat_map(|c| crate::class_logic::spell_names(&c.id).into_values()).collect();
        let odd: Vec<_> = FINISH.iter().chain(&BIG).filter(|n| !known.contains(**n)).collect();
        assert!(odd.is_empty(), "遊戲裡沒有：{odd:?}");
        let all: HashSet<_> = FINISH.iter().chain(&BIG).collect();
        assert_eq!(all.len(), FINISH.len() + BIG.len(), "不要重複");
    }

    #[test]
    fn tells_them_apart() {
        assert_eq!(Hit::of("剔骨（滿星）"), Hit::Finish);
        assert_eq!(Hit::of("炎爆術"), Hit::Big);
        for n in ["邪惡攻擊", "普通攻擊", "6 號技能", ""] {
            assert_eq!(Hit::of(n), Hit::Plain);
        }
    }
}
