//! 技能表編輯與單點 6 色 WA 色塊（移植 Python `spec_ui.open_spellbook_editor`、`wow_spellbook.save/reset_custom_spec_spells`、
//! `spec_ui.open_wa_six_color_dialog`）。自訂技能表寫在 `python/custom_spellbook.json`，Python 與 Rust 共用。

use crate::class_logic::{self, SpellEntry};
use crate::theme::Palette;
use crate::ControllerApp;
use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub fn custom_spellbook_path(python_dir: &Path) -> PathBuf {
    python_dir.join("custom_spellbook.json")
}

/// 對齊 Python `_validate_entry`：檢查並整理一列（名稱去空白、說明最多 60 字）
pub fn validate_entry(e: &SpellEntry, max_lv: i64) -> Result<SpellEntry, String> {
    if !(1..=max_lv).contains(&e.unlock_level) {
        return Err(format!("解鎖等級必須為 1..{max_lv} 的整數"));
    }
    if e.key.chars().count() != 1 || !"1234567890".contains(e.key.as_str()) {
        return Err("按鍵必須為單一數字 1..0".into());
    }
    let name = e.name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("技能名稱不可為空且最多 40 字".into());
    }
    if !(0..=99).contains(&e.priority) {
        return Err("優先順序必須為 0..99 的整數（越小越優先）".into());
    }
    let role: String = e.role.trim().chars().take(60).collect();
    Ok(SpellEntry { unlock_level: e.unlock_level, key: e.key.clone(), name: name.to_owned(), role, priority: e.priority })
}

fn load(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// 與 Python `json.dump(indent=2, ensure_ascii=False)` 相同格式，先寫暫存檔再取代
fn write(path: &Path, data: &Map<String, Value>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(data.clone())).map_err(|e| e.to_string())? + "\n";
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("寫入失敗：{e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("寫入失敗：{e}")
    })
}

pub fn save_custom_spec_spells(path: &Path, version: &str, max_lv: i64, class_id: &str, spec_id: &str, entries: &[SpellEntry]) -> Result<Vec<SpellEntry>, String> {
    if entries.is_empty() {
        return Err("至少需保留 1 個技能".into());
    }
    let clean = entries.iter().map(|e| validate_entry(e, max_lv)).collect::<Result<Vec<_>, _>>()?;
    let mut data = load(path);
    let ver = data.entry(version).or_insert_with(|| json!({}));
    if !ver.is_object() {
        *ver = json!({});
    }
    let cls = ver.as_object_mut().expect("object").entry(class_id).or_insert_with(|| json!({}));
    if !cls.is_object() {
        *cls = json!({});
    }
    let rows: Vec<Value> = clean
        .iter()
        .map(|e| json!({"unlock_level": e.unlock_level, "key": e.key, "name": e.name, "role": e.role, "priority": e.priority}))
        .collect();
    cls.as_object_mut().expect("object").insert(spec_id.to_owned(), Value::Array(rows));
    write(path, &data)?;
    Ok(clean)
}

pub fn reset_custom_spec_spells(path: &Path, version: &str, class_id: &str, spec_id: &str) -> Result<bool, String> {
    let mut data = load(path);
    let Some(cls) = data.get_mut(version).and_then(|v| v.get_mut(class_id)).and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    if cls.shift_remove(spec_id).is_none() {
        return Ok(false);
    }
    let cls_empty = cls.is_empty();
    if cls_empty {
        if let Some(v) = data.get_mut(version).and_then(Value::as_object_mut) {
            v.shift_remove(class_id);
        }
    }
    if data.get(version).and_then(Value::as_object).is_none_or(|v| v.is_empty()) {
        data.shift_remove(version);
    }
    write(path, &data)?;
    Ok(true)
}

/// 6 色 WA 預設：(節點, 鍵, 顏色名, RGB)
type WaColor = (&'static str, &'static str, &'static str, (u8, u8, u8));
pub const WA_SIX_COLOR_PRESET: [WaColor; 6] = [
    ("Skill_1", "1", "紅", (255, 0, 0)),
    ("Skill_2", "2", "綠", (0, 255, 0)),
    ("Skill_3", "3", "藍", (0, 0, 255)),
    ("Skill_4", "4", "黃", (255, 255, 0)),
    ("Skill_5", "5", "紫", (255, 0, 255)),
    ("Skill_6", "6", "青", (0, 255, 255)),
];

/// 把單點 6 色 WA 色塊寫進目前 Profile 選的專精的 Skill_1～Skill_6
pub fn apply_wa_six_color(root: &mut Map<String, Value>, profile: &str, x: i64, y: i64, tol: i64, unlocked_keys: Option<&[String]>) -> Result<String, String> {
    if x < 0 || y < 0 || !(1..=120).contains(&tol) {
        return Err("請輸入有效的非負座標與容差（1～120）。".into());
    }
    let prof = root
        .get_mut("profiles")
        .and_then(Value::as_object_mut)
        .and_then(|p| p.get_mut(profile))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("找不到 Profile「{profile}」"))?;
    let cls = prof.get("selected_class").map(class_logic::py_str).unwrap_or_default();
    let sp = prof.get("selected_spec").map(class_logic::py_str).unwrap_or_default();
    let nodes = prof
        .get_mut("classes")
        .and_then(|c| c.get_mut(&cls))
        .and_then(|c| c.get_mut("specs"))
        .and_then(|s| s.get_mut(&sp))
        .and_then(|s| s.get_mut("nodes"))
        .and_then(Value::as_object_mut)
        .ok_or("找不到目前專精的技能節點")?;
    for (node, key, _, (r, g, b)) in WA_SIX_COLOR_PRESET {
        let enable = unlocked_keys.is_none_or(|u| u.iter().any(|k| k == key));
        let n = nodes.entry(node).or_insert_with(|| json!({}));
        if !n.is_object() {
            *n = json!({});
        }
        let o = n.as_object_mut().expect("object");
        for (k, v) in [
            ("x", json!(x)),
            ("y", json!(y)),
            ("mode", json!("color")),
            ("r", json!(r)),
            ("g", json!(g)),
            ("b", json!(b)),
            ("tolerance", json!(tol)),
            ("sample_mode", json!("3x3")),
            ("enabled", json!(enable)),
        ] {
            o.insert(k.to_owned(), v);
        }
    }
    Ok(format!("單點 6 色 WA 色塊（X={x}, Y={y}, 容差={tol}）"))
}

// ------------------------------------------------------------------ 視窗

struct Row {
    lv: String,
    key: String,
    name: String,
    prio: String,
    role: String,
}

#[derive(Default)]
pub struct SpellbookEditorState {
    pub open: bool,
    rows: Vec<Row>,
    is_custom: bool,
    title: String,
    error: String,
    pub wa_open: bool,
    wa_x: i64,
    wa_y: i64,
    wa_tol: i64,
    wa_only_unlocked: bool,
    wa_error: String,
}

impl ControllerApp {
    fn sb_context(&mut self) -> Option<(PathBuf, String, String, String, i64)> {
        let sum = self.active_profile_summary()?;
        let dir = self.loaded_config.source_path.as_ref()?.parent()?.to_path_buf();
        let (ver, lv) = self.cl_version_level();
        Some((dir, ver, sum.selected_class.clone(), sum.selected_spec.clone(), lv))
    }

    pub(crate) fn sb_open_editor(&mut self) {
        if self.vision.is_running() {
            self.push_log("⚠ 請先停止監控再編輯技能表。".to_owned());
            return;
        }
        let Some((dir, ver, cid, sid, _)) = self.sb_context() else { return };
        let ctx = class_logic::Ctx::load(Some(&dir));
        let (entries, is_custom) = class_logic::get_raw_entries(&ctx, &ver, &cid, &sid);
        let d = class_logic::data();
        let cname = d.class_def(&cid).map(|c| c.name.clone()).unwrap_or(cid.clone());
        let sname = d.spec_def(&cid, &sid).map(|s| s.name.clone()).unwrap_or(sid.clone());
        let ver_label = if ver == "retail" { "正式服 12.1" } else { "經典服" };
        self.sb.title = format!("{ver_label} {cname}（{sname}）");
        self.sb.is_custom = is_custom;
        self.sb.rows = entries
            .into_iter()
            .map(|e| Row { lv: e.unlock_level.to_string(), key: e.key, name: e.name, prio: e.priority.to_string(), role: e.role })
            .collect();
        self.sb.error.clear();
        self.sb.open = true;
    }

    pub(crate) fn sb_open_wa(&mut self) {
        if self.vision.is_running() {
            self.push_log("⚠ 請先停止監控再套用 WA 色塊設定。".to_owned());
            return;
        }
        let (mut x, mut y) = (24, 194);
        if let Some(sum) = self.active_profile_summary() {
            let p = self.cl_profile_json();
            let n = &p["classes"][sum.selected_class.as_str()]["specs"][sum.selected_spec.as_str()]["nodes"]["Skill_1"];
            let (nx, ny) = (n["x"].as_i64().unwrap_or(0), n["y"].as_i64().unwrap_or(0));
            if nx > 0 && ny > 0 {
                (x, y) = (nx, ny);
            }
        }
        self.sb.wa_x = x;
        self.sb.wa_y = y;
        self.sb.wa_tol = 25;
        self.sb.wa_error.clear();
        self.sb.wa_open = true;
    }

    fn sb_save(&mut self, reset: bool) {
        let Some((dir, ver, cid, sid, _)) = self.sb_context() else { return };
        let path = custom_spellbook_path(&dir);
        let res = if reset {
            reset_custom_spec_spells(&path, &ver, &cid, &sid).map(|_| format!("↩ 已將 {} 還原為內建 12.1 技能表預設。", self.sb.title))
        } else {
            let parsed: Result<Vec<SpellEntry>, String> = self
                .sb
                .rows
                .iter()
                .map(|r| {
                    Ok(SpellEntry {
                        unlock_level: r.lv.trim().parse().map_err(|_| "解鎖等級必須是整數".to_owned())?,
                        key: r.key.trim().to_owned(),
                        name: r.name.trim().to_owned(),
                        role: r.role.trim().to_owned(),
                        priority: r.prio.trim().parse().map_err(|_| "優先順序必須是整數".to_owned())?,
                    })
                })
                .collect();
            let max_lv = class_logic::data().max_level_for(&ver);
            parsed
                .and_then(|p| save_custom_spec_spells(&path, &ver, max_lv, &cid, &sid, &p))
                .map(|c| format!("💾 已儲存 {} 自訂技能表預設（共 {} 招）。", self.sb.title, c.len()))
        };
        match res {
            Ok(msg) => {
                self.push_log(msg);
                self.sb.open = false;
                self.cl_reload_ctx();
            }
            Err(e) => self.sb.error = e,
        }
    }

    fn sb_apply_wa(&mut self) {
        let Some((dir, ver, cid, sid, lv)) = self.sb_context() else { return };
        let Some(cfg) = self.loaded_config.source_path.clone() else { return };
        let unlocked: Option<Vec<String>> = self.sb.wa_only_unlocked.then(|| {
            let ctx = class_logic::Ctx::load(Some(&dir));
            class_logic::get_spells(&ctx, &ver, &cid, &sid, lv).unlocked.into_iter().map(|s| s.key).collect()
        });
        let profile = self.selected_profile.clone();
        let (x, y, tol) = (self.sb.wa_x, self.sb.wa_y, self.sb.wa_tol);
        match crate::profile_admin::modify_config(&cfg, &dir.join("backups"), |root| apply_wa_six_color(root, &profile, x, y, tol, unlocked.as_deref())) {
            Ok((backup, msg)) => {
                let name = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.push_log(format!("🎨 已將{msg}套用到 Skill_1～Skill_6 並存檔（備份：{name}）。"));
                self.sb.wa_open = false;
                self.reload_config();
            }
            Err(e) => self.sb.wa_error = e,
        }
    }

    pub(crate) fn render_spellbook_windows(&mut self, ctx: &egui::Context) {
        if self.sb.open {
            let mut open = true;
            let mut action: Option<bool> = None;
            egui::Window::new(format!("✏ 編輯技能表預設 — {}", self.sb.title))
                .id(egui::Id::new("spellbook_editor"))
                .open(&mut open)
                .default_width(760.0)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!("{} 技能表預設{}", self.sb.title, if self.sb.is_custom { "（目前為自訂）" } else { "（目前為內建 12.1）" }))
                            .strong()
                            .color(Palette::GOLD),
                    );
                    ui.label(RichText::new("可依版本變動新增、修改或刪除技能；「順位」數字越小越優先施放。儲存後寫入 custom_spellbook.json。").color(Palette::FG_MUTED));
                    ui.add_space(6.0);
                    let mut remove: Option<usize> = None;
                    egui::Grid::new("sb_grid").num_columns(6).striped(true).show(ui, |ui| {
                        for h in ["解鎖Lv", "按鍵", "技能名稱", "順位", "角色說明 / 備註", ""] {
                            ui.label(RichText::new(h).strong());
                        }
                        ui.end_row();
                        for (i, r) in self.sb.rows.iter_mut().enumerate() {
                            ui.add(egui::TextEdit::singleline(&mut r.lv).desired_width(44.0));
                            egui::ComboBox::from_id_salt(("sb_key", i)).width(44.0).selected_text(r.key.clone()).show_ui(ui, |ui| {
                                for k in "1234567890".chars() {
                                    ui.selectable_value(&mut r.key, k.to_string(), k.to_string());
                                }
                            });
                            ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(160.0));
                            ui.add(egui::TextEdit::singleline(&mut r.prio).desired_width(36.0));
                            ui.add(egui::TextEdit::singleline(&mut r.role).desired_width(240.0));
                            if ui.small_button("×").clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                    if let Some(i) = remove {
                        if self.sb.rows.len() <= 1 {
                            self.sb.error = "至少需保留 1 個技能。".into();
                        } else {
                            self.sb.rows.remove(i);
                        }
                    }
                    if !self.sb.error.is_empty() {
                        ui.label(RichText::new(&self.sb.error).color(Palette::RED));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("➕ 新增技能").clicked() {
                            if self.sb.rows.len() >= 10 {
                                self.sb.error = "每個專精最多支援 10 個技能列（鍵 1～0）。".into();
                            } else {
                                self.sb.rows.push(Row { lv: "10".into(), key: "1".into(), name: String::new(), prio: "2".into(), role: String::new() });
                            }
                        }
                        if ui.button("↩ 還原內建 12.1 預設").clicked() {
                            action = Some(true);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("💾 儲存為專精預設").strong().color(Color32::WHITE)).fill(Palette::ACCENT)).clicked() {
                                action = Some(false);
                            }
                        });
                    });
                });
            if let Some(reset) = action {
                self.sb_save(reset);
            }
            if !open {
                self.sb.open = false;
            }
        }
        if self.sb.wa_open {
            let mut open = true;
            let mut apply = false;
            egui::Window::new("🎨 單點 6 色 WA 色塊一鍵設定")
                .id(egui::Id::new("wa_six_color"))
                .open(&mut open)
                .default_width(520.0)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("先用 F8 點一次遊戲裡 WA 色塊的座標，再按套用即可一次設定 Skill_1～Skill_6 的 RGB 純色與容差（會先備份並直接存檔）。")
                            .color(Palette::FG_MUTED),
                    );
                    ui.horizontal(|ui| {
                        ui.label("色塊座標 X：");
                        ui.add(egui::DragValue::new(&mut self.sb.wa_x).range(0..=100000));
                        ui.label("Y：");
                        ui.add(egui::DragValue::new(&mut self.sb.wa_y).range(0..=100000));
                        ui.label("容差：");
                        ui.add(egui::DragValue::new(&mut self.sb.wa_tol).range(1..=120));
                    });
                    for (node, key, cname, (r, g, b)) in WA_SIX_COLOR_PRESET {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 14.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, egui::CornerRadius::same(2), Color32::from_rgb(r, g, b));
                            ui.label(RichText::new(format!("{node}（鍵 {key}）")).strong());
                            ui.label(RichText::new(format!("{cname} RGB({r}, {g}, {b})")).monospace().color(Palette::FG_MUTED));
                        });
                    }
                    ui.checkbox(&mut self.sb.wa_only_unlocked, "只啟用目前等級已解鎖的技能格（取消勾選則全部 6 格都啟用）");
                    if !self.sb.wa_error.is_empty() {
                        ui.label(RichText::new(&self.sb.wa_error).color(Palette::RED));
                    }
                    if ui.add(egui::Button::new(RichText::new("✅ 套用至 Skill_1～Skill_6").strong().color(Color32::WHITE)).fill(Palette::ACCENT)).clicked() {
                        apply = true;
                    }
                });
            if apply {
                self.sb_apply_wa();
            }
            if !open {
                self.sb.wa_open = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(lv: i64, key: &str, name: &str, prio: i64) -> SpellEntry {
        SpellEntry { unlock_level: lv, key: key.into(), name: name.into(), role: "  說明  ".into(), priority: prio }
    }

    #[test]
    fn save_and_reset_round_trip() {
        let dir = std::env::temp_dir().join(format!("sb_test_{}", std::process::id()));
        let path = dir.join("custom_spellbook.json");
        let _ = std::fs::remove_file(&path);
        assert!(save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[]).is_err());
        assert!(save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[entry(0, "1", "a", 1)]).is_err());
        assert!(save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[entry(1, "a", "a", 1)]).is_err());
        assert!(save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[entry(1, "1", "  ", 1)]).is_err());
        assert!(save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[entry(1, "1", "a", 100)]).is_err());
        let saved = save_custom_spec_spells(&path, "retail", 90, "hunter", "bm", &[entry(5, "2", " 眼鏡蛇射擊 ", 3)]).unwrap();
        assert_eq!(saved[0].name, "眼鏡蛇射擊");
        assert_eq!(saved[0].role, "說明");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"name\": \"眼鏡蛇射擊\"") && text.ends_with("}\n"));
        let ctx = class_logic::Ctx::load(Some(&dir));
        let (e, custom) = class_logic::get_raw_entries(&ctx, "retail", "hunter", "bm");
        assert!(custom);
        assert_eq!(e[0].key, "2");
        assert!(reset_custom_spec_spells(&path, "retail", "hunter", "bm").unwrap());
        assert!(!reset_custom_spec_spells(&path, "retail", "hunter", "bm").unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wa_six_color_patches_nodes() {
        let mut root = json!({"profiles": {"P": {"selected_class": "hunter", "selected_spec": "bm",
            "classes": {"hunter": {"specs": {"bm": {"nodes": {"Skill_1": {"enabled": false, "threshold": 50}}}}}}}}})
        .as_object()
        .cloned()
        .unwrap();
        assert!(apply_wa_six_color(&mut root, "P", 10, 20, 0, None).is_err());
        apply_wa_six_color(&mut root, "P", 10, 20, 25, Some(&["1".to_owned(), "3".to_owned()])).unwrap();
        let n = &root["profiles"]["P"]["classes"]["hunter"]["specs"]["bm"]["nodes"];
        assert_eq!(n["Skill_1"]["enabled"], true);
        assert_eq!(n["Skill_1"]["threshold"], 50);
        assert_eq!(n["Skill_2"]["enabled"], false);
        assert_eq!(n["Skill_5"]["r"], 255);
        assert_eq!(n["Skill_6"]["mode"], "color");
    }
}
