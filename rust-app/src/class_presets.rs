//! 職業圖示（Phase 16）。專精循環說明與一鍵套用已改由 `class_logic.rs`（Phase 19）提供。

/// 取得職業圖示
pub fn class_icon(class_id: &str) -> &'static str {
    match class_id.to_ascii_lowercase().as_str() {
        "rogue" => "🗡",
        "hunter" => "🎯",
        "warrior" => "⚔",
        "mage" => "❄",
        "paladin" => "🛡",
        "warlock" => "🔥",
        "druid" => "🌿",
        "priest" => "✨",
        "shaman" => "⚡",
        "death_knight" => "💀",
        "monk" => "☯",
        "demon_hunter" => "😈",
        "evoker" => "🐉",
        _ => "🎮",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_core_specs_and_icons() {
        assert_eq!(class_icon("hunter"), "🎯");
    }
}
