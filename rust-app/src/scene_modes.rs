//! 一鍵場景模式切換模組（Phase 12，1:1 移植自 Python `scene_modes.py`）。
//!
//! 職責單一：定義 4 大遊玩場景（練等單刷 / 5人副本 / 打木樁測試 / 自動釣魚）的
//! 開戰模式、反射層開關、AoE 與脫戰寬容時間，並產出純設定補丁供無損安全存檔使用。

use crate::config::RuntimeSettingsPatch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneModePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub description: &'static str,
    /// None 代表依職業決定（盜賊維持 `manual_first_hit` 保護潛行，其餘 `auto`）
    pub combat_mode: Option<&'static str>,
    pub lowhp_enabled: Option<bool>,
    pub interrupt_enabled: Option<bool>,
    pub aoe_enabled: Option<bool>,
    pub ooc_exit_delay_ms: Option<u64>,
    pub switch_to_fishing_tab: bool,
}

pub const SCENE_MODES: &[SceneModePreset] = &[
    SceneModePreset {
        id: "solo",
        label: "🗺️ 練等單刷",
        short_label: "單刷",
        description: "開啟低血量保命與自動斷法、單體模式、脫戰延遲 8 秒（盜賊維持手動第一下保護潛行）",
        combat_mode: None,
        lowhp_enabled: Some(true),
        interrupt_enabled: Some(true),
        aoe_enabled: Some(false),
        ooc_exit_delay_ms: Some(8000),
        switch_to_fishing_tab: false,
    },
    SceneModePreset {
        id: "dungeon",
        label: "🏰 5人副本",
        short_label: "副本",
        description: "強制「手動第一下」防誤開怪 ADD、開啟低血量保命與自動斷法、脫戰延遲 10 秒",
        combat_mode: Some("manual_first_hit"),
        lowhp_enabled: Some(true),
        interrupt_enabled: Some(true),
        aoe_enabled: None,
        ooc_exit_delay_ms: Some(10000),
        switch_to_fishing_tab: false,
    },
    SceneModePreset {
        id: "dummy",
        label: "🎯 打木樁",
        short_label: "木樁",
        description: "自動開戰、關閉保命與斷法、鎖定單體模式，專心測試純輸出循環節奏",
        combat_mode: Some("auto"),
        lowhp_enabled: Some(false),
        interrupt_enabled: Some(false),
        aoe_enabled: Some(false),
        ooc_exit_delay_ms: Some(8000),
        switch_to_fishing_tab: false,
    },
    SceneModePreset {
        id: "fishing",
        label: "🎣 自動釣魚",
        short_label: "釣魚",
        description: "安全停止戰鬥監控並切換至自動釣魚分頁，避免誤按戰鬥鍵",
        combat_mode: None,
        lowhp_enabled: None,
        interrupt_enabled: None,
        aoe_enabled: None,
        ooc_exit_delay_ms: None,
        switch_to_fishing_tab: true,
    },
];

pub fn find_scene(scene_id: &str) -> Option<&'static SceneModePreset> {
    let key = scene_id.trim().to_ascii_lowercase();
    SCENE_MODES.iter().find(|m| m.id == key)
}

/// 依場景與職業決定開戰模式（練等單刷時盜賊預設手動第一下保護潛行）
pub fn resolve_combat_mode(scene: &SceneModePreset, class_id: &str) -> &'static str {
    if let Some(m) = scene.combat_mode {
        return m;
    }
    if class_id.eq_ignore_ascii_case("rogue") {
        "manual_first_hit"
    } else {
        "auto"
    }
}

/// 將場景設定套用至 `RuntimeSettingsPatch`（不動座標、技能順位與專精循環參數）
pub fn apply_scene_to_patch(
    scene: &SceneModePreset,
    class_id: &str,
    patch: &mut RuntimeSettingsPatch,
) {
    if scene.switch_to_fishing_tab {
        return;
    }
    patch.combat_mode = Some(resolve_combat_mode(scene, class_id).to_owned());
    if let Some(v) = scene.lowhp_enabled {
        patch.reflex_guard.lowhp_enabled = v;
    }
    if let Some(v) = scene.interrupt_enabled {
        patch.reflex_guard.interrupt_enabled = v;
    }
    if let Some(delay) = scene.ooc_exit_delay_ms {
        patch.aoe_ooc_exit_delay_ms = Some(delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_scene_protects_rogue_stealth_and_auto_for_hunter() {
        let solo = find_scene("solo").expect("應找到 solo 場景");
        assert_eq!(resolve_combat_mode(solo, "rogue"), "manual_first_hit");
        assert_eq!(resolve_combat_mode(solo, "hunter"), "auto");

        let dungeon = find_scene("dungeon").expect("應找到 dungeon 場景");
        assert_eq!(resolve_combat_mode(dungeon, "hunter"), "manual_first_hit");

        let dummy = find_scene("dummy").expect("應找到 dummy 場景");
        assert_eq!(resolve_combat_mode(dummy, "rogue"), "auto");
    }
}
