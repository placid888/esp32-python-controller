//! 全 13 職業 × 12.1 Midnight 專精循環速查表（Phase 16，精簡整理自 Python `class_logic_presets.py`）。
//!
//! 職責單一：純靜態資料查詢，讓玩家在 Rust 主控台「🎯 技能與採色」分頁直接查看目前角色專精的循環要點。

/// 取得職業圖示
pub fn class_icon(class_id: &str) -> &'static str {
    match class_id.to_ascii_lowercase().as_str() {
        "rogue" => "🗡️",
        "hunter" => "🏹",
        "warrior" => "⚔️",
        "mage" => "❄️",
        "paladin" => "🛡️",
        "warlock" => "🔥",
        "druid" => "🌿",
        "priest" => "✨",
        "shaman" => "⚡",
        "death_knight" => "💀",
        "monk" => "🥋",
        "demon_hunter" => "😈",
        "evoker" => "🐉",
        _ => "🎮",
    }
}

/// 查詢指定 `(職業, 專精)` 的 WoW 12.1 Midnight 循環邏輯要點
pub fn spec_logic_summary(class_id: &str, spec_id: &str) -> &'static str {
    let c = class_id.trim().to_ascii_lowercase();
    let s = spec_id.trim().to_ascii_lowercase();
    match (c.as_str(), s.as_str()) {
        // 盜賊
        ("rogue", "outlaw") => "暴徒循環：邪惡攻擊存星 → 滿星打正中眉心／抹殺；手槍射擊限免費發光搶按；劍刃亂舞內建防連發。",
        ("rogue", "assassination") => "刺殺循環：絞喉起手掛流血 → 截肢存星 → 滿星先掛割裂再打毒化；死印與王禍 CD 到就開。",
        ("rogue", "subtlety") => "敏銳循環：潛行／暗影之舞期間用暗影打擊高傷集星，平時背刺存星 → 滿星打幻影秘技／剔骨。",
        // 獵人
        ("hunter", "beast_mastery") => "野獸控制（12.1）：狂野怒火爆發 → 擊殺命令 → 黑蝕箭發光 → 鋒銳射擊維持狂亂 → 眼鏡蛇射擊保留集中值。",
        ("hunter", "marksmanship") => "射擊（12.1）：強擊爆發 → 瞄準射擊主力 → 擊殺射擊／黑蝕箭斬殺 → 急速射擊回能 → 秘法射擊洩集中。",
        ("hunter", "survival") => "生存（12.1）：擊倒同步爆發 → 擊殺命令回能 → 野火炸彈 CD 到就放 → 猛禽一擊保留集中值。",
        // 戰士
        ("warrior", "arms") => "武器戰（12.1）：低血量斬殺優先 → 千鈞潰擊破甲 → 致死打擊 → 壓制增傷。",
        ("warrior", "fury") => "狂怒戰（12.1）：魯莽爆發 → 怒氣滿立刻暴怒觸發激怒 → 低血量斬殺 → 嗜血／狂怒之擊集怒。",
        ("warrior", "protection") => "防護戰（12.1）：優先維持盾牌格擋與無視苦痛減傷 → 盾牌猛擊／雷霆一擊拉怪 → 復仇發光免費按。",
        // 法師
        ("mage", "frost") => "冰霜法（12.1）：寒冰箭讀條觸發 → 冰霜長矛(冰指)／冰雪紛飛(腦部凍結)限發光立刻搶按。",
        ("mage", "fire") => "火焰法（12.1）：燃灼期間傾瀉瞬發 → 炎爆術限「焦炎之痕」發光瞬發，避免硬讀炎爆。",
        ("mage", "arcane") => "秘法法（12.1）：秘法飛彈限節能施法發光 → 秘法衝擊疊層 → 秘法彈幕達充能門檻消層。",
        // 聖騎士
        ("paladin", "retribution") => "懲戒騎（12.1）：審判／正義之刃／十字軍聖擊產聖能 → 滿聖能施放聖殿騎士之裁決（AoE 用神性風暴）。",
        ("paladin", "protection") => "防護騎（12.1）：復仇之盾／審判／奉獻拉怪產聖能 → 滿聖能常駐公正之盾，低血量榮耀聖言自補。",
        ("paladin", "holy") => "神聖騎（12.1）：神聖震擊／十字軍聖擊產聖能，小隊補血由「5人小隊補師」模組自動接管。",
        // 術士
        ("warlock", "affliction") => "痛苦術（12.1）：維持痛苦／腐蝕術 DoT（防連發）→ 碎片足夠打痛苦動盪／邪惡狂喜，腐蝕種子群怪。",
        ("warlock", "demonology") => "惡魔術（12.1）：暗影箭／惡魔箭產碎片 → 古爾丹之手召喚小鬼，召喚恐懼潛獵犬需 2 碎片。",
        ("warlock", "destruction") => "毀滅術（12.1）：維持獻祭 DoT（防連發）→ 焚燒／燒盡產碎片 → 碎片足夠施放混沌箭爆發。",
        // 德魯伊
        ("druid", "feral") => "野性德（12.1）：撕碎／掃擊存連擊點 → 滿星掛撕扯（防連發）與兇猛撕咬終結。",
        ("druid", "balance") => "平衡德（12.1）：維持月火／日炎 DoT（防連發）→ 憤怒／星火攢星能 → 達門檻施放星湧術。",
        ("druid", "guardian") => "守護德（12.1）：割碎／痛擊拉怪產怒氣 → 達怒氣門檻常駐鋼鐵毛皮護甲。",
        ("druid", "restoration") => "恢復德（12.1）：小隊預鋪 HoT 由「5人小隊補師 (preventive_heal)」接管；單刷月火術自動防連發。",
        // 牧師
        ("priest", "shadow") => "暗影牧（12.1）：吸血之觸＋暗言術：痛常駐（防連發）→ 心靈震爆產狂亂 → 暗言術：瘋洩狂亂。",
        ("priest", "discipline") => "戒律牧（12.1）：套盾鋪贖罪後打懺悟／心靈震爆／懲擊轉化治療（搭配小隊補師 discipline 策略）。",
        ("priest", "holy") => "神聖牧（12.1）：副本補血由小隊補師 holy 策略接管；單刷神聖之火／神聖新星／懲擊填充。",
        // 薩滿
        ("shaman", "enhancement") => "增強薩（12.1）：風暴打擊亮燈必按 → 閃電箭限氣漩武器發光瞬發 → 烈焰震擊防連發。",
        ("shaman", "elemental") => "元素薩（12.1）：烈焰震擊掛火（防連發）→ 熔岩爆發 → 滿元能打大地震擊。",
        ("shaman", "restoration") => "恢復薩（12.1）：副本補血由小隊補師 direct_heal 接管；輔助輸出烈焰震擊自動防連發。",
        // 死亡騎士
        ("death_knight", "frost") => "冰霜死騎（12.1）：冰霜之柱爆發 → 滅寂主力 → 凜風衝擊（白霜免費）→ 冰霜打擊洩符能。",
        ("death_knight", "unholy") => "穢邪死騎（12.1）：疫病爆發上毒（防連發）→ 膿瘡潰擊上傷口 → 天譴打擊引爆 → 死亡纏繞洩符能。",
        ("death_knight", "blood") => "血魄死騎（12.1）：撕骨裂髓維持骸骨之盾 → 沸血／碎心產符能 → 保留符能給死亡打擊回血。",
        // 武僧
        ("monk", "windwalker") => "御風武僧（12.1）：虎掌產真氣 → 翔陽腳／狂拳連打／滅寂腿依真氣門檻施放；低血量幽冥掌斬殺。",
        ("monk", "brewmaster") => "釀酒武僧（12.1）：酒罈破／火焰吐息／滅寂腿減傷拉怪 → 虎掌保留能量不卡資源。",
        ("monk", "mistweaver") => "織霧武僧（12.1）：近戰虎掌／滅寂腿／翔陽腳轉化治療；小隊補血由小隊補師模組接管。",
        // 惡魔獵人
        ("demon_hunter", "havoc") => "災虐惡魔獵人（12.1）：惡魔化身／魔眼光束爆發 → 劍刃之舞 CD 到就放 → 混沌之擊洩魔怒。",
        ("demon_hunter", "vengeance") => "復仇惡魔獵人（12.1）：惡魔尖刺常駐減傷 → 獻祭光環／火焰符印拉怪 → 破魂斬吃魂回血。",
        ("demon_hunter", "devourer") => "噬滅惡魔獵人（12.1 新專精）：虛無惡魔化身爆發 → 吞噬／虛無之刃產能 → 收割／虛無射線傾瀉。",
        // 喚能師
        ("evoker", "devastation") => "破滅喚能師（12.1）：龍之怒爆發 → 火焰之息／永恆奔騰蓄力 → 崩解達精華門檻施放。",
        ("evoker", "augmentation") => "強化喚能師（12.1）：黯黑力量維持團隊增傷（防連發）→ 爆發依精華門檻延長覆蓋。",
        ("evoker", "preservation") => "護存喚能師（12.1）：小隊補血由小隊補師接管；翡翠之花依精華門檻施放。",
        _ => "依目前設定檔技能順位由高到低判定，亮燈即依安全延遲送出。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_core_specs_and_icons() {
        assert_eq!(class_icon("hunter"), "🏹");
        assert!(spec_logic_summary("hunter", "beast_mastery").contains("狂野怒火"));
        assert!(spec_logic_summary("demon_hunter", "devourer").contains("虛無"));
    }
}
