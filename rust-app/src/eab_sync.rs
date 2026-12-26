//! 唯讀解析魔獸世界 `/eab` 插件 `SavedVariables/ESP32AssistBlocks.lua`（對齊 `python/eab_sync.py`）。
//!
//! 職責單一：
//! - 自動掃描常見魔獸目錄中最新更新的 `ESP32AssistBlocks.lua`。
//! - 以純 Rust 詞法＋語法解析器安全讀取 `ESP32AssistBlocksDB` Lua 表格（零外部依賴、不改寫任何檔案）。
//! - 整理指定職業的狀態色塊與快捷欄座標摘要供 UI 檢視與對照。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;


use crate::wow_paths::WOW_FLAVORS;

/// Lua 值型別
#[derive(Debug, Clone, PartialEq)]
pub enum LuaValue {
    Table(BTreeMap<String, LuaValue>),
    Str(String),
    Num(f64),
    Bool(bool),
    Nil,
}

impl LuaValue {
    pub fn as_table(&self) -> Option<&BTreeMap<String, LuaValue>> {
        match self {
            LuaValue::Table(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            LuaValue::Num(n) => Some(*n as i32),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            LuaValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// 單一 `/eab` 節點座標摘要
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct EabNodeCoord {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub enabled: bool,
}

/// `/eab` SavedVariables 唯讀解析摘要
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct EabSyncSummary {
    pub source_path: Option<PathBuf>,
    pub wow_class: String,
    pub available_classes: Vec<String>,
    pub action_bar_enabled: bool,
    pub row2_enabled: bool,
    pub bar_origin: (i32, i32, i32),
    pub nodes: Vec<EabNodeCoord>,
    pub error: Option<String>,
}

/// 將設定檔職業 ID 轉換為魔獸大寫職業識別碼
pub fn class_id_to_wow(class_id: &str) -> &'static str {
    match class_id.trim().to_ascii_lowercase().as_str() {
        "warrior" => "WARRIOR",
        "paladin" => "PALADIN",
        "hunter" => "HUNTER",
        "rogue" => "ROGUE",
        "priest" => "PRIEST",
        "death_knight" | "deathknight" => "DEATHKNIGHT",
        "shaman" => "SHAMAN",
        "mage" => "MAGE",
        "warlock" => "WARLOCK",
        "monk" => "MONK",
        "druid" => "DRUID",
        "demon_hunter" | "demonhunter" => "DEMONHUNTER",
        "evoker" => "EVOKER",
        _ => "HUNTER",
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Eq,
    Comma,
    Str(String),
    Num(f64),
    Bool(bool),
    Nil,
    Ident(String),
}

fn tokenize_lua(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut out = Vec::new();

    while i < n {
        let ch = bytes[i] as char;
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // 略過 Lua 單行註解 --
        if ch == '-' && i + 1 < n && bytes[i + 1] == b'-' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        match ch {
            '{' => {
                out.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Token::RBrace);
                i += 1;
            }
            '[' => {
                out.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                out.push(Token::RBracket);
                i += 1;
            }
            '=' => {
                out.push(Token::Eq);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < n {
                    let c = bytes[i] as char;
                    if c == '\\' && i + 1 < n {
                        let next = bytes[i + 1] as char;
                        match next {
                            'n' => s.push('\n'),
                            'r' => s.push('\r'),
                            't' => s.push('\t'),
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            other => s.push(other),
                        }
                        i += 2;
                    } else if c == '"' {
                        i += 1;
                        break;
                    } else {
                        // 支援 UTF-8 多位元組字元
                        let rem = &src[i..];
                        if let Some(ch_utf8) = rem.chars().next() {
                            s.push(ch_utf8);
                            i += ch_utf8.len_utf8();
                        } else {
                            break;
                        }
                    }
                }
                out.push(Token::Str(s));
            }
            c if c.is_ascii_digit()
                || (c == '-' && i + 1 < n && (bytes[i + 1] as char).is_ascii_digit()) =>
            {
                let start = i;
                if c == '-' {
                    i += 1;
                }
                while i < n && ((bytes[i] as char).is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                if let Ok(val) = src[start..i].parse::<f64>() {
                    out.push(Token::Num(val));
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < n && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &src[start..i];
                match word {
                    "true" => out.push(Token::Bool(true)),
                    "false" => out.push(Token::Bool(false)),
                    "nil" => out.push(Token::Nil),
                    other => out.push(Token::Ident(other.to_owned())),
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    out
}

fn parse_lua_value(tokens: &[Token], pos: &mut usize) -> LuaValue {
    match tokens.get(*pos) {
        Some(Token::LBrace) => parse_lua_table(tokens, pos),
        Some(Token::Str(s)) => {
            *pos += 1;
            LuaValue::Str(s.clone())
        }
        Some(Token::Num(n)) => {
            *pos += 1;
            LuaValue::Num(*n)
        }
        Some(Token::Bool(b)) => {
            *pos += 1;
            LuaValue::Bool(*b)
        }
        Some(Token::Nil) => {
            *pos += 1;
            LuaValue::Nil
        }
        Some(Token::Ident(s)) => {
            *pos += 1;
            LuaValue::Str(s.clone())
        }
        _ => {
            *pos += 1;
            LuaValue::Nil
        }
    }
}

fn parse_lua_table(tokens: &[Token], pos: &mut usize) -> LuaValue {
    *pos += 1; // 跳過 '{'
    let mut map = BTreeMap::new();
    let mut auto_idx = 1usize;

    while let Some(tok) = tokens.get(*pos) {
        match tok {
            Token::RBrace => {
                *pos += 1;
                break;
            }
            Token::Comma => {
                *pos += 1;
            }
            Token::LBracket => {
                *pos += 1;
                let key_val = parse_lua_value(tokens, pos);
                if matches!(tokens.get(*pos), Some(Token::RBracket)) {
                    *pos += 1;
                }
                if matches!(tokens.get(*pos), Some(Token::Eq)) {
                    *pos += 1;
                }
                let val = parse_lua_value(tokens, pos);
                let key_str = match key_val {
                    LuaValue::Str(s) => s,
                    LuaValue::Num(n) => (n as i64).to_string(),
                    _ => continue,
                };
                map.insert(key_str, val);
            }
            Token::Ident(name) if matches!(tokens.get(*pos + 1), Some(Token::Eq)) => {
                let k = name.clone();
                *pos += 2;
                let val = parse_lua_value(tokens, pos);
                map.insert(k, val);
            }
            _ => {
                let val = parse_lua_value(tokens, pos);
                map.insert(auto_idx.to_string(), val);
                auto_idx += 1;
            }
        }
    }
    LuaValue::Table(map)
}

/// 解析 `ESP32AssistBlocks.lua` 文字內容，回傳 `ESP32AssistBlocksDB` 頂層表格
pub fn parse_saved_variables_lua(text: &str) -> Result<BTreeMap<String, LuaValue>, String> {
    let idx = text
        .find("ESP32AssistBlocksDB")
        .ok_or("檔案中找不到 ESP32AssistBlocksDB 資料表")?;
    let brace_rel = text[idx..]
        .find('{')
        .ok_or("ESP32AssistBlocksDB 格式不完整（缺少 '{'）")?;
    let tokens = tokenize_lua(&text[idx + brace_rel..]);
    let mut pos = 0usize;
    match parse_lua_value(&tokens, &mut pos) {
        LuaValue::Table(map) => Ok(map),
        _ => Err("無法將 ESP32AssistBlocksDB 解析為 Lua 表格".to_owned()),
    }
}

/// 解析 `anchor` 後第一個 `{` 起的 Lua 表格（例如 `NS.BUILTIN_MACROS`）
pub fn parse_lua_table_after(text: &str, anchor: &str) -> Result<BTreeMap<String, LuaValue>, String> {
    let idx = text.find(anchor).ok_or_else(|| format!("找不到 {anchor}"))?;
    let brace_rel = text[idx..].find('{').ok_or_else(|| format!("{anchor} 表格格式不完整"))?;
    let tokens = tokenize_lua(&text[idx + brace_rel..]);
    let mut pos = 0usize;
    match parse_lua_value(&tokens, &mut pos) {
        LuaValue::Table(map) => Ok(map),
        _ => Err(format!("{anchor} 解析結果不是有效的資料表")),
    }
}

/// 依數字鍵排序取出 Lua 陣列元素（BTreeMap 以字串排序，"10" 會排在 "2" 前面）
pub fn lua_array_values(tbl: &BTreeMap<String, LuaValue>) -> Vec<(String, &LuaValue)> {
    let mut out: Vec<(String, &LuaValue)> = tbl.iter().map(|(k, v)| (k.clone(), v)).collect();
    out.sort_by_key(|(k, _)| (k.parse::<i64>().map(|n| (0, n)).unwrap_or((1, 0)), k.clone()));
    out
}

/// 自動尋找本機魔獸安裝目錄中最新更新的 `ESP32AssistBlocks.lua`
pub fn find_saved_variables() -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;

    for root in crate::wow_paths::candidate_roots() {
        for flavor in WOW_FLAVORS {
            let acc_dir = root.join(flavor).join("WTF").join("Account");
            let Ok(entries) = std::fs::read_dir(&acc_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let candidate = entry
                    .path()
                    .join("SavedVariables")
                    .join("ESP32AssistBlocks.lua");
                if !candidate.is_file() {
                    continue;
                }
                let mtime = std::fs::metadata(&candidate)
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                    best = Some((mtime, candidate));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// 插件存檔裡身分色塊的左上位置（拾取、傷害、警示三排都以它為準）
pub fn strip_pos_from_lua(raw: &str) -> Option<(i32, i32)> {
    let db = parse_saved_variables_lua(raw).ok()?;
    let t = db.get("identityStrip")?.as_table()?;
    Some((t.get("x")?.as_i32()?, t.get("y")?.as_i32()?))
}

/// 插件色塊的座標：（原廠位置, 現在存的位置）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub strip: Option<(i32, i32)>,
    pub beat: Option<(i32, i32)>,
    pub blocks: Vec<((i32, i32), (i32, i32))>,
}

/// 插件的狀態色塊，順序同 `ESP32AssistBlocks.lua` 的 DEFAULT_BLOCKS；原廠都在 y=166，每 28 像素一個
const STATUS_BLOCKS: [&str; 13] =
    ["combat", "mark", "target", "proc1", "interrupt", "proc2", "boss", "cd1", "lowhp", "resource", "execute", "selfbuff", "snare"];

/// 讀出某個職業的色塊座標；存檔裡沒寫的用原廠位置
pub fn layout_from_lua(raw: &str, class_id: &str) -> Layout {
    let db = parse_saved_variables_lua(raw).unwrap_or_default();
    let class = db.get("classes").and_then(|c| c.as_table()).and_then(|c| c.get(class_id_to_wow(class_id))).and_then(|c| c.as_table());
    let blocks = class.and_then(|c| c.get("blocks")).and_then(|b| b.as_table());
    let xy = |k: &str| {
        let b = blocks?.get(k)?.as_table()?;
        Some((b.get("x")?.as_i32()?, b.get("y")?.as_i32()?))
    };
    let bar = db.get("actionBar").and_then(|b| b.as_table());
    let n = |k: &str, or: i32| bar.and_then(|b| b.get(k)).and_then(|v| v.as_i32()).unwrap_or(or);
    let (x, y, step, low) = (n("startX", 24), n("y", 194), n("stepX", 28), n("row2OffsetY", 26));
    let mut out: Vec<_> = STATUS_BLOCKS.iter().enumerate().map(|(i, k)| ((24 + 28 * i as i32, 166), xy(k).unwrap_or((24 + 28 * i as i32, 166)))).collect();
    out.extend((0..10).map(|i| ((24 + 28 * i, 194), (x + step * i, y))));
    out.extend((0..10).map(|i| ((24 + 28 * i, 220), (x + step * i, y + low))));
    Layout { strip: strip_pos_from_lua(raw), beat: Some(xy("heartbeat").unwrap_or((392, 166))), blocks: out }
}

/// 從這台電腦上插件的存檔讀；沒有存檔就全部用原廠位置
pub fn saved_layout(class_id: &str) -> Layout {
    let raw = find_saved_variables().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    layout_from_lua(&String::from_utf8_lossy(&raw), class_id)
}

/// 目前插件色塊的位置；在遊戲內拖動並 /reload 後幾秒內跟上。讀不到回傳 None（沿用設定檔的座標）
pub fn live_strip_pos() -> Option<(i32, i32)> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    struct Cache {
        at: Instant,
        file: Option<(PathBuf, SystemTime)>,
        pos: Option<(i32, i32)>,
    }
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let mut g = CACHE.lock().ok()?;
    if let Some(c) = g.as_ref() {
        if c.at.elapsed() < Duration::from_secs(5) {
            return c.pos;
        }
    }
    let file = find_saved_variables().and_then(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.modified().ok()?)));
    let old = g.take();
    let pos = match (&file, old) {
        (Some(f), Some(c)) if c.file.as_ref() == Some(f) => c.pos,
        // 遊戲正在寫檔而解析失敗時，先沿用上次的位置
        (Some((p, _)), old) => std::fs::read_to_string(p)
            .ok()
            .and_then(|raw| strip_pos_from_lua(&raw))
            .or(old.and_then(|c| c.pos)),
        (None, _) => None,
    };
    *g = Some(Cache { at: Instant::now(), file, pos });
    pos
}

/// 從指定路徑解析並整理 `/eab` 節點摘要
pub fn load_eab_summary_from_path(class_id: &str, path: &Path) -> EabSyncSummary {
    let wow_class = class_id_to_wow(class_id).to_owned();
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            return EabSyncSummary {
                source_path: Some(path.to_path_buf()),
                wow_class,
                error: Some(format!("讀取 SavedVariables 失敗：{}", err)),
                ..Default::default()
            };
        }
    };

    let db = match parse_saved_variables_lua(&raw) {
        Ok(tbl) => tbl,
        Err(err) => {
            return EabSyncSummary {
                source_path: Some(path.to_path_buf()),
                wow_class,
                error: Some(err),
                ..Default::default()
            };
        }
    };

    let classes_map = db.get("classes").and_then(|v| v.as_table());
    let available_classes: Vec<String> = classes_map
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();

    let mut nodes = Vec::new();
    if let Some(blocks) = classes_map
        .and_then(|m| m.get(&wow_class))
        .and_then(|v| v.as_table())
        .and_then(|m| m.get("blocks"))
        .and_then(|v| v.as_table())
    {
        for (bkey, node_name) in [
            ("combat", "Node_Combat"),
            ("mark", "Node_Mark"),
            ("target", "Node_Target"),
        ] {
            if let Some(bcfg) = blocks.get(bkey).and_then(|v| v.as_table()) {
                let x = bcfg.get("x").and_then(|v| v.as_i32()).unwrap_or(24);
                let y = bcfg.get("y").and_then(|v| v.as_i32()).unwrap_or(166);
                let enabled = bcfg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                nodes.push(EabNodeCoord {
                    name: node_name.to_owned(),
                    x,
                    y,
                    enabled,
                });
            }
        }
    }

    let ab = db.get("actionBar").and_then(|v| v.as_table());
    let action_bar_enabled = ab
        .and_then(|m| m.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let row2_enabled = action_bar_enabled
        && ab
            .and_then(|m| m.get("row2Enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let start_x = ab.and_then(|m| m.get("startX")).and_then(|v| v.as_i32()).unwrap_or(24);
    let step_x = ab.and_then(|m| m.get("stepX")).and_then(|v| v.as_i32()).unwrap_or(28);
    let bar_y = ab.and_then(|m| m.get("y")).and_then(|v| v.as_i32()).unwrap_or(194);
    let row2_offset_y = ab
        .and_then(|m| m.get("row2OffsetY"))
        .and_then(|v| v.as_i32())
        .unwrap_or(26);

    for (idx, ch) in "1234567890".chars().enumerate() {
        nodes.push(EabNodeCoord {
            name: format!("Skill_{}", ch),
            x: start_x + (idx as i32) * step_x,
            y: bar_y,
            enabled: action_bar_enabled,
        });
    }
    if row2_enabled {
        for (idx, ch) in "1234567890".chars().enumerate() {
            nodes.push(EabNodeCoord {
                name: format!("Skill_S{}", ch),
                x: start_x + (idx as i32) * step_x,
                y: bar_y + row2_offset_y,
                enabled: true,
            });
        }
    }

    EabSyncSummary {
        source_path: Some(path.to_path_buf()),
        wow_class,
        available_classes,
        action_bar_enabled,
        row2_enabled,
        bar_origin: (start_x, bar_y, step_x),
        nodes,
        error: None,
    }
}

/// 自動搜尋並讀取本機 `/eab` SavedVariables
pub fn load_default_eab_summary(class_id: &str) -> EabSyncSummary {
    let Some(path) = find_saved_variables() else {
        return EabSyncSummary {
            wow_class: class_id_to_wow(class_id).to_owned(),
            error: Some(
                "未自動偵測到魔獸 SavedVariables/ESP32AssistBlocks.lua（請在遊戲內輸入 /reload 存檔一次）"
                    .to_owned(),
            ),
            ..Default::default()
        };
    };
    load_eab_summary_from_path(class_id, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_reads_dragged_blocks() {
        let lua = "ESP32AssistBlocksDB = {\n[\"classes\"] = {\n[\"ROGUE\"] = {\n[\"blocks\"] = {\n[\"target\"] = {\n[\"x\"] = 300,\n[\"y\"] = 40,\n},\n[\"heartbeat\"] = {\n[\"y\"] = 56,\n[\"x\"] = 800,\n},\n},\n},\n},\n[\"actionBar\"] = {\n[\"stepX\"] = 30,\n[\"y\"] = 200,\n},\n}\n";
        let l = layout_from_lua(lua, "rogue");
        assert_eq!((l.beat, l.blocks[2], l.blocks[0]), (Some((800, 56)), ((80, 166), (300, 40)), ((24, 166), (24, 166))));
        assert_eq!((l.blocks[14], l.blocks[23]), (((52, 194), (54, 200)), ((24, 220), (24, 226))));
        let none = layout_from_lua("", "mage");
        assert_eq!((none.strip, none.beat), (None, Some((392, 166))));
        assert!(none.blocks.iter().all(|(a, b)| a == b));
    }

    #[test]
    fn strip_pos_reads_addon_position() {
        let lua = "ESP32AssistBlocksDB = {\n[\"identityStrip\"] = {\n[\"enabled\"] = true,\n[\"x\"] = 540,\n[\"y\"] = 48,\n},\n}\n";
        assert_eq!(strip_pos_from_lua(lua), Some((540, 48)));
        assert_eq!(strip_pos_from_lua("ESP32AssistBlocksDB = {\n}\n"), None);
    }

    /// 開著魔獸時：用插件存檔的位置讀身分與拾取色塊
    #[test]
    #[ignore = "需開著魔獸"]
    fn live_strips_readable() {
        let (x, y) = live_strip_pos().expect("插件存檔沒有位置");
        println!("pos=({x},{y}) loot={:?}", crate::loot_tracker::read_strip_loot(x, y, 30));
    }

    #[test]
    fn parse_sample_saved_variables_lua() {
        let lua = r#"
        ESP32AssistBlocksDB = {
            ["actionBar"] = {
                ["enabled"] = true,
                ["startX"] = 24,
                ["stepX"] = 28,
                ["y"] = 194,
                ["row2Enabled"] = true,
                ["row2OffsetY"] = 26,
            },
            ["classes"] = {
                ["HUNTER"] = {
                    ["blocks"] = {
                        ["combat"] = { ["x"] = 24, ["y"] = 166, ["enabled"] = true },
                        ["target"] = { ["x"] = 80, ["y"] = 166, ["enabled"] = true },
                    },
                },
            },
        }
        "#;
        let tmp = std::env::temp_dir().join("esp32_rust_test_eab.lua");
        std::fs::write(&tmp, lua).expect("寫入暫存 Lua 失敗");
        let summary = load_eab_summary_from_path("hunter", &tmp);
        let _ = std::fs::remove_file(&tmp);

        assert!(summary.error.is_none());
        assert_eq!(summary.wow_class, "HUNTER");
        assert!(summary.row2_enabled);
        assert_eq!(summary.bar_origin, (24, 194, 28));
        // 2 status blocks + 10 row1 + 10 row2 = 22
        assert_eq!(summary.nodes.len(), 22);
    }
}
