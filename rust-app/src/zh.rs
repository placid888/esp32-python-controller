//! 介面中文顯示名稱：只影響畫面文字，設定檔與 Python 互通的值仍存英文代號。

use crate::safety_guards::class_key_zh;

/// 職業代號 → 中文（例：rogue → 盜賊）
pub fn class(id: &str) -> String {
    class_key_zh(id).to_owned()
}

/// 專精代號 → 中文（例：rogue/assassination → 刺殺）；查不到時原樣回傳
pub fn spec(class_id: &str, spec_id: &str) -> String {
    crate::class_logic::data()
        .spec_def(class_id, spec_id)
        .map(|s| s.name.clone())
        .unwrap_or_else(|| spec_id.to_owned())
}

/// 「盜賊／刺殺」
pub fn class_spec(class_id: &str, spec_id: &str) -> String {
    if spec_id.is_empty() {
        return class(class_id);
    }
    format!("{}／{}", class(class_id), spec(class_id, spec_id))
}

/// 魔獸職業檔名 → 中文（例：ROGUE → 盜賊）；查不到時原樣回傳
pub fn wow_class(file: &str) -> String {
    let up = file.trim().to_uppercase();
    crate::class_logic::data()
        .classes
        .iter()
        .find(|c| crate::eab_sync::class_id_to_wow(&c.id) == up)
        .map(|c| class(&c.id))
        .unwrap_or_else(|| file.to_owned())
}

/// 逗號分隔的魔獸職業清單 → 中文
pub fn wow_class_list(text: &str) -> String {
    text.split(',')
        .map(|s| wow_class(s.trim()))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("、")
}

/// 開戰模式
pub fn combat_mode(m: &str) -> &'static str {
    match m {
        "manual_first_hit" => "手動第一下",
        _ => "自動開戰",
    }
}

/// 節點名稱 → 中文（Node_Combat → 進戰狀態、Skill_3 → 技能鍵 3、Skill_S3 → 技能鍵 Shift+3）
pub fn node(name: &str) -> String {
    match name {
        "Node_Combat" => return "進戰狀態".to_owned(),
        "Node_Target" => return "敵對目標".to_owned(),
        "Node_Mark" => return "印記色塊".to_owned(),
        _ => {}
    }
    if let Some(rest) = name.strip_prefix("Skill_S") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return format!("技能鍵 Shift+{rest}");
        }
    }
    if let Some(rest) = name.strip_prefix("Skill_") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return format!("技能鍵 {rest}");
        }
    }
    name.to_owned()
}

/// 技能優先序（節點名稱清單）→「鍵 1 → 鍵 2 → …」
pub fn priority(list: &[String]) -> String {
    list.iter()
        .map(|n| match n.strip_prefix("Skill_S") {
            Some(k) => format!("Shift+{k}"),
            None => n.strip_prefix("Skill_").map(|k| format!("鍵 {k}")).unwrap_or_else(|| node(n)),
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

/// 節點判斷方式
pub fn node_mode(m: &str) -> String {
    match m {
        "brightness" => "亮度門檻".to_owned(),
        "red" => "紅色門檻".to_owned(),
        "color" => "指定顏色".to_owned(),
        other => other.to_owned(),
    }
}

/// 取樣範圍
pub fn sample_mode(m: &str) -> String {
    match m {
        "single_pixel" => "單點".to_owned(),
        "3x3" => "3×3 區域".to_owned(),
        "5x5" => "5×5 區域".to_owned(),
        other => other.to_owned(),
    }
}

/// 施法防打斷判斷方式（Python `CAST_MODE_LABELS`）
pub fn cast_mode(m: &str) -> String {
    match m {
        "dark" => "變暗觸發（黑底）".to_owned(),
        "brightness" => "變亮觸發（亮條）".to_owned(),
        "color" => "指定顏色（RGB）".to_owned(),
        other => other.to_owned(),
    }
}

/// 小隊補師策略（Python `HEALER_STRATEGY_LABELS`）
pub fn party_strategy(s: &str) -> String {
    match s {
        "holy" => "神聖直補".to_owned(),
        "discipline" => "戒律救贖".to_owned(),
        "direct_heal" => "通用直覺補血".to_owned(),
        "preventive_heal" => "通用預鋪 HoT／盾".to_owned(),
        "ally_utility" => "隊友支援（誤導／保命）".to_owned(),
        other => other.to_owned(),
    }
}

/// 節點觸發指令（tap/hold/release + 按鍵）
pub fn command(action: &str, key: &str) -> String {
    let verb = match action {
        "tap" => "按",
        "hold" | "press" => "按住",
        "release" => "放開",
        other => other,
    };
    format!("{verb} {key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(class_spec("rogue", "assassination"), "盜賊／刺殺");
        assert_eq!(node("Node_Combat"), "進戰狀態");
        assert_eq!(node("Skill_0"), "技能鍵 0");
        assert_eq!(node("Skill_S2"), "技能鍵 Shift+2");
        assert_eq!(node("cast_guard"), "cast_guard");
        assert_eq!(priority(&["Skill_1".into(), "Skill_S2".into()]), "鍵 1 → Shift+2");
        assert_eq!(wow_class_list("HUNTER, ROGUE"), "獵人、盜賊");
        assert_eq!(command("tap", "0"), "按 0");
    }
}
