//! 視覺化 20 格技能條與 /eab 巨集排程視窗（移植 Python `action_bar_designer_ui.open_action_bar_designer`）。

use crate::bar_designer::{self as bd, LibraryItem, SlotMap};
use crate::class_logic::{self, py_str, LibMacro, Rules};
use crate::theme::Palette;
use crate::transport::OutputMode;
use crate::ControllerApp;
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use serde_json::Value;
use std::time::Instant;

#[derive(Default)]
pub struct BarDesignerState {
    pub open: bool,
    ctx: Option<class_logic::Ctx<'static>>,
    class_id: String,
    spec_id: String,
    level: i64,
    version: String,
    title: String,
    knobs: Option<class_logic::Item>,
    map: SlotMap,
    rules: Rules,
    custom: Vec<LibMacro>,
    selected: i64,
    drag_from: Option<i64>,
    cat: String,
    search: String,
    lib_sel: Option<LibraryItem>,
    status: String,
    sync_armed: bool,
}

const CATS: [(&str, &str); 5] = [
    ("class_macros", "🔥 本職業 /eab 巨集"),
    ("common_macros", "🌐 全職業通用巨集"),
    ("wow_custom", "⭐ 遊戲自建巨集 (/m)"),
    ("spec_spells", "⚔ 本專精建議技能"),
    ("all_macros", "🔍 全部巨集"),
];

impl ControllerApp {
    pub(crate) fn bd_open(&mut self) {
        let Some(sum) = self.active_profile_summary() else { return };
        let dir = self.loaded_config.source_path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let (ver, lv) = self.cl_version_level();
        let ctx = class_logic::Ctx::load(dir.as_deref());
        let (cid, sid) = (sum.selected_class.clone(), sum.selected_spec.clone());
        let lv = lv.clamp(1, 90);
        let key = bd::store_key(&cid, &sid, lv);
        let profile = self.cl_profile_json();
        let knobs = profile["global"]["class_logic"][key.as_str()].as_object().cloned();
        let (map, rules) = bd::saved_bar(&profile, &key).unwrap_or_else(|| bd::build_default_bar_state(&ctx, &cid, &sid, lv, knobs.as_ref(), &ver));
        let d = class_logic::data();
        let cname = d.class_def(&cid).map(|c| c.name.clone()).unwrap_or(cid.clone());
        let sname = d.spec_def(&cid, &sid).map(|s| s.name.clone()).unwrap_or(sid.clone());
        let builtin: usize = ctx.library.iter().filter(|(k, _)| k.as_str() != "WOW_CUSTOM").map(|(_, v)| v.len()).sum();
        let custom = bd::load_wow_custom_macros();
        self.bd = bd_state(BarDesignerInit { ctx, cid, sid, lv, ver, knobs, map, rules, custom });
        self.bd.title = format!("{cname}・{sname}（Lv.{lv}）");
        self.bd.status = format!(
            "提示：上方 20 格可按住拖曳交換位置、右鍵清空；下方雙擊巨集或技能即可放入選中格。已載入 /eab 內建巨集 {builtin} 顆＋遊戲自建 /m {} 顆。",
            self.bd.custom.len()
        );
    }

    fn bd_library(&self) -> Vec<LibraryItem> {
        let st = &self.bd;
        let Some(ctx) = st.ctx.as_ref() else { return Vec::new() };
        let wow = crate::eab_sync::class_id_to_wow(&st.class_id);
        let mut items: Vec<LibraryItem> = match st.cat.as_str() {
            "class_macros" => ctx.library.get(wow).into_iter().flatten().map(|m| LibraryItem::from_macro(m, None)).collect(),
            "common_macros" => ctx.library.get("COMMON").into_iter().flatten().map(|m| LibraryItem::from_macro(m, None)).collect(),
            "wow_custom" => st.custom.iter().map(|m| LibraryItem::from_macro(m, None)).collect(),
            "spec_spells" => {
                let mut v: Vec<LibraryItem> = class_logic::build_spec_slots(ctx, &st.class_id, &st.spec_id, st.level, &st.version, true, None)
                    .iter()
                    .map(|sp| {
                        let ul = sp.get("unlock_level").and_then(class_logic::py_int).unwrap_or(1);
                        LibraryItem {
                            name: py_str(&sp["name"]),
                            title: format!("[鍵 {}] {}（Lv.{ul}）", py_str(&sp["key"]), py_str(&sp["name"])),
                            desc: format!("本專精建議技能（預設鍵 {}）", py_str(&sp["key"])),
                            body: None,
                            id: sp.get("id").or_else(|| sp.get("spell_id")).and_then(class_logic::py_int),
                            unlock_level: ul,
                        }
                    })
                    .collect();
                for sp in class_logic::tactical_row2_slots(ctx, &st.class_id, &st.spec_id, st.level) {
                    let note = sp.get("note").map(py_str).unwrap_or_default();
                    v.push(LibraryItem {
                        name: py_str(&sp["name"]),
                        title: format!("[戰術 {}] {} — {note}", py_str(&sp["key"]), py_str(&sp["name"])),
                        desc: note,
                        body: None,
                        id: sp.get("id").and_then(class_logic::py_int),
                        unlock_level: sp.get("unlock_level").and_then(class_logic::py_int).unwrap_or(10),
                    });
                }
                v
            }
            _ => {
                let mut keys: Vec<&String> = ctx.library.keys().collect();
                keys.sort();
                let mut v: Vec<LibraryItem> = keys
                    .into_iter()
                    .flat_map(|k| ctx.library[k].iter().map(move |m| LibraryItem::from_macro(m, Some(&bd::class_label(k)))))
                    .collect();
                v.extend(st.custom.iter().map(|m| LibraryItem::from_macro(m, Some(&bd::class_label("WOW_CUSTOM")))));
                v
            }
        };
        let q = st.search.trim().to_lowercase();
        if !q.is_empty() {
            items.retain(|it| {
                [&it.name, &it.title, &it.desc, it.body.as_ref().unwrap_or(&String::new())].iter().any(|s| s.to_lowercase().contains(&q))
            });
        }
        items
    }

    fn bd_sync(&mut self) {
        if self.vision.is_running() {
            self.bd.status = "請先停止視覺監控，再同步視覺化技能條。".into();
            return;
        }
        let Some(cfg) = self.loaded_config.source_path.clone() else { return };
        let Some(ctx) = self.bd.ctx.as_ref() else { return };
        let backup_dir = cfg.parent().map(|d| d.join("backups")).unwrap_or_default();
        let profile = self.selected_profile.clone();
        let st = &self.bd;
        let res = bd::sync_designer_bar(ctx, &cfg, &backup_dir, &profile, &st.class_id, &st.spec_id, st.level, &st.map, &st.rules);
        let msg = match res {
            Err(e) => format!("同步失敗：{e}"),
            Ok(r) => {
                let keys = if r.outcome.enabled_keys.is_empty() { "無".to_owned() } else { r.outcome.enabled_keys.join("、") };
                if r.pending_ok {
                    let esp_ready = self.transport.is_open() && self.transport.output_mode() == OutputMode::Normal;
                    let mut m = format!("✅ 已同步【{}】！啟用鍵：{keys}（寫入 {} 條規則）。", r.outcome.title, self.bd.rules.len());
                    if self.reload_prompter.request("視覺化技能條同步", esp_ready, Instant::now()).is_ok() && esp_ready {
                        m += "切回遊戲按「立即重新載入」後，點「套用到快捷列」即自動建巨集並上格！";
                    } else {
                        m += "請切回魔獸輸入 /reload 後點「套用到快捷列」。";
                    }
                    if !r.detail.is_empty() {
                        m += &format!(" {}", r.detail);
                    }
                    m
                } else {
                    format!("⚠ 設定已更新（備份 {}），但沒有寫入遊戲：{}", r.backup.display(), r.pending_error.unwrap_or_default())
                }
            }
        };
        self.reload_config();
        self.refresh_eab_summary();
        self.cl_reload_ctx();
        self.push_log(format!("[20 格技能條] {msg}"));
        self.bd.status = msg;
    }

    pub(crate) fn render_bar_designer(&mut self, ctx: &egui::Context) {
        if !self.bd.open {
            return;
        }
        let mut open = true;
        egui::Window::new(format!("🎮 視覺化 20 格技能條與 /eab 巨集排程 — {}", self.bd.title))
            .id(egui::Id::new("bar_designer"))
            .open(&mut open)
            .default_size([1120.0, 760.0])
            .resizable(true)
            .show(ctx, |ui| self.render_bar_designer_body(ui));
        if !open {
            self.bd.open = false;
        }
    }

    fn render_bar_designer_body(&mut self, ui: &mut egui::Ui) {
        let mut reload = false;
        let mut sync = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("🎮 {}｜20 格技能條（拖曳交換格子、從下方巨集／技能庫雙擊放入）", self.bd.title)).strong().color(Palette::GOLD));
            if ui.button("📥 重載本專精建議").clicked() {
                reload = true;
            }
            let label = if self.bd.sync_armed { "⚠ 再按一次確認同步（會先備份）" } else { "🔄 套用並同步到遊戲 /eab" };
            if ui.add(egui::Button::new(RichText::new(label).strong().color(Color32::WHITE)).fill(Palette::ACCENT)).clicked() {
                if self.bd.sync_armed {
                    sync = true;
                }
                self.bd.sync_armed = !self.bd.sync_armed;
            }
        });
        if reload {
            if let Some(ctx) = self.bd.ctx.as_ref() {
                let st = &self.bd;
                let (m, r) = bd::build_default_bar_state(ctx, &st.class_id, &st.spec_id, st.level, st.knobs.as_ref(), &st.version);
                self.bd.map = m;
                self.bd.rules = r;
                self.bd.status = "📥 已重載本專精預設 20 格建議（含天賦技能＋第二排戰術格）。".into();
            }
        }
        if sync {
            self.bd.sync_armed = false;
            self.bd_sync();
        }
        ui.add_space(4.0);
        self.render_bar_board(ui);
        ui.add_space(4.0);
        self.render_bar_inspector(ui);
        ui.add_space(4.0);
        self.render_bar_library(ui);
        ui.label(RichText::new(&self.bd.status).size(11.5).color(Palette::FG_MUTED));
    }

    fn render_bar_board(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let cell_w = ((width - 9.0 * 4.0) / 10.0).max(60.0);
        let cell = Vec2::new(cell_w, 74.0);
        let mut rects: Vec<(i64, Rect)> = Vec::new();
        let mut pressed: Option<i64> = None;
        let mut cleared: Option<i64> = None;
        for (title, slots, base_bg) in [
            ("第二排戰術格（Shift+1～Shift+0）", 11..=20, Color32::from_rgb(0x1a, 0x13, 0x2c)),
            ("第一排主快捷列（1～0）", 1..=10, Color32::from_rgb(0x11, 0x18, 0x27)),
        ] {
            ui.label(RichText::new(title).size(11.0).strong().color(Palette::FG_MUTED));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for slot in slots {
                    let (rect, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
                    rects.push((slot, rect));
                    let item = self.bd.map.get(&slot);
                    let sel = slot == self.bd.selected;
                    let bg = if sel { Color32::from_rgb(0x1e, 0x3a, 0x5f) } else { base_bg };
                    let border = if sel {
                        Color32::from_rgb(0xf5, 0x9e, 0x0b)
                    } else if slot > 10 && item.is_some() {
                        Color32::from_rgb(0x7c, 0x3a, 0xed)
                    } else {
                        Color32::from_rgb(0x33, 0x41, 0x55)
                    };
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(4), bg);
                    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(2.0_f32, border), StrokeKind::Inside);
                    let key_col = if slot <= 10 { Color32::from_rgb(0xfb, 0xbf, 0x24) } else { Color32::from_rgb(0xd8, 0xb4, 0xfe) };
                    p.text(rect.left_top() + Vec2::new(5.0, 4.0), egui::Align2::LEFT_TOP, bd::slot_key_label(slot), FontId::proportional(11.0), key_col);
                    let (name, col) = match item {
                        Some(it) => (py_str(&it["name"]), Color32::from_rgb(0xf8, 0xfa, 0xfc)),
                        None => ("（空）".to_owned(), Color32::from_rgb(0x47, 0x55, 0x69)),
                    };
                    let galley = ui.fonts(|f| f.layout(name, FontId::proportional(11.0), col, cell_w - 8.0));
                    let gpos = Pos2::new(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0);
                    ui.painter().galley(gpos, galley, col);
                    if let Some(ctx) = self.bd.ctx.as_ref() {
                        let badge = bd::rule_badge(ctx, &self.bd.map, &self.bd.rules, slot);
                        if !badge.is_empty() {
                            ui.painter().text(
                                Pos2::new(rect.center().x, rect.bottom() - 6.0),
                                egui::Align2::CENTER_BOTTOM,
                                badge,
                                FontId::proportional(9.5),
                                Palette::CYAN,
                            );
                        }
                    }
                    if resp.drag_started() || resp.clicked() {
                        pressed = Some(slot);
                    }
                    if resp.drag_started() {
                        self.bd.drag_from = Some(slot);
                    }
                    if resp.secondary_clicked() {
                        cleared = Some(slot);
                    }
                }
            });
        }
        if let Some(s) = pressed {
            self.bd.selected = s;
        }
        if let Some(s) = cleared {
            self.bd.map.remove(&s);
            self.bd.rules.remove(&s);
            self.bd.selected = s;
            self.bd.status = format!("🗑 已清空鍵 {}（同步時保留遊戲原格不覆蓋）。", bd::slot_key_label(s));
        }
        if let Some(src) = self.bd.drag_from {
            if let Some(pos) = ui.ctx().pointer_latest_pos() {
                ui.painter().circle_filled(pos, 5.0, Color32::from_rgb(0xf5, 0x9e, 0x0b));
            }
            if ui.input(|i| i.pointer.any_released()) {
                self.bd.drag_from = None;
                let dst = ui.ctx().pointer_interact_pos().and_then(|p| rects.iter().find(|(_, r)| r.contains(p)).map(|(s, _)| *s));
                if let Some(dst) = dst.filter(|d| *d != src) {
                    bd::swap_slots(&mut self.bd.map, &mut self.bd.rules, src, dst);
                    self.bd.selected = dst;
                    self.bd.status = format!("🔀 已交換鍵 {} 與鍵 {}。", bd::slot_key_label(src), bd::slot_key_label(dst));
                }
            }
        }
    }

    fn render_bar_inspector(&mut self, ui: &mut egui::Ui) {
        let slot = self.bd.selected;
        let label = bd::slot_key_label(slot);
        let item = self.bd.map.get(&slot).cloned();
        let rule = self.bd.rules.get(&slot).cloned().unwrap_or_default();
        let mut tm = rule.get("targetMode").and_then(Value::as_str).unwrap_or("any").to_owned();
        let mut no_range = rule.get("checkRange") == Some(&Value::Bool(false));
        let mut enabled = rule.get("enabled") != Some(&Value::Bool(false));
        let mut changed = false;
        let mut clear = false;
        crate::theme::card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let title = match &item {
                    Some(it) => format!("鍵 {label}：{}（{}）", py_str(&it["name"]), if it.contains_key("macroName") { "巨集" } else { "技能" }),
                    None => format!("鍵 {label}：（目前為空）"),
                };
                ui.label(RichText::new(title).strong().color(Palette::CYAN));
                ui.add_enabled_ui(item.is_some(), |ui| {
                    ui.label("自動情境：");
                    let cur = bd::TARGET_MODE_CHOICES.iter().find(|x| x.0 == tm).map(|x| x.1).unwrap_or(bd::TARGET_MODE_CHOICES[0].1);
                    egui::ComboBox::from_id_salt("bd_tm").width(220.0).selected_text(cur).show_ui(ui, |ui| {
                        for (v, l) in bd::TARGET_MODE_CHOICES {
                            if ui.selectable_value(&mut tm, v.to_owned(), l).changed() {
                                changed = true;
                            }
                        }
                    });
                    changed |= ui.checkbox(&mut no_range, "免射程檢查(自補/巨集)").changed();
                    changed |= ui.checkbox(&mut enabled, "參與自動亮燈").changed();
                });
                if ui.button("🗑 清空此格").clicked() {
                    clear = true;
                }
            });
        });
        if changed && item.is_some() {
            bd::set_slot_rule(&mut self.bd.rules, slot, &tm, no_range, enabled);
        }
        if clear {
            self.bd.map.remove(&slot);
            self.bd.rules.remove(&slot);
            self.bd.status = format!("🗑 已清空鍵 {label}（同步時保留遊戲原格不覆蓋）。");
        }
    }

    fn render_bar_library(&mut self, ui: &mut egui::Ui) {
        if self.bd.cat.is_empty() {
            self.bd.cat = "class_macros".into();
        }
        ui.horizontal_wrapped(|ui| {
            for (v, l) in CATS {
                ui.radio_value(&mut self.bd.cat, v.to_owned(), l);
            }
            ui.label("搜尋：");
            ui.add(egui::TextEdit::singleline(&mut self.bd.search).desired_width(160.0));
        });
        let items = self.bd_library();
        let mut place: Option<LibraryItem> = None;
        let avail = ui.available_width();
        ui.horizontal_top(|ui| {
            ui.allocate_ui(Vec2::new(avail * 0.58, 240.0), |ui| {
                egui::ScrollArea::vertical().id_salt("bd_lib").max_height(240.0).auto_shrink([false, false]).show(ui, |ui| {
                    for it in &items {
                        let prefix = if it.body.is_some() { "📜 " } else { "⚔ " };
                        let text = format!("{prefix}{}", if it.title.is_empty() { &it.name } else { &it.title });
                        let sel = self.bd.lib_sel.as_ref() == Some(it);
                        let item_btn = egui::Button::new(
                            RichText::new(text)
                                .size(12.0)
                                .color(if sel { Color32::WHITE } else { Palette::FG }),
                        )
                        .fill(if sel { Palette::ACCENT } else { Palette::BG_BTN })
                        .stroke(if sel {
                            Stroke::new(1.5_f32, Palette::CYAN)
                        } else {
                            Stroke::new(1.0_f32, Palette::BORDER)
                        })
                        .corner_radius(CornerRadius::same(5))
                        .min_size(Vec2::new(ui.available_width(), 24.0));
                        let r = ui.add(item_btn);
                        if r.clicked() {
                            self.bd.lib_sel = Some(it.clone());
                        }
                        if r.double_clicked() {
                            place = Some(it.clone());
                        }
                    }
                });
            });
            ui.vertical(|ui| {
                match &self.bd.lib_sel {
                    Some(it) => {
                        ui.label(RichText::new(if it.title.is_empty() { &it.name } else { &it.title }).strong().color(Palette::GOLD));
                        let text = match &it.body {
                            Some(b) => format!("【說明】{}\n\n【巨集內容】\n{b}", it.desc),
                            None => format!(
                                "【技能名稱】{}\n【Spell ID】{}\n【說明】{}",
                                it.name,
                                it.id.map(|v| v.to_string()).unwrap_or_else(|| "自動比對".into()),
                                it.desc
                            ),
                        };
                        egui::ScrollArea::vertical().id_salt("bd_prev").max_height(180.0).show(ui, |ui| {
                            ui.label(RichText::new(text).monospace().size(11.0));
                        });
                        if ui.button("➕ 放入目前選中的快捷鍵格").clicked() {
                            place = Some(it.clone());
                        }
                    }
                    None => {
                        ui.label(RichText::new("點選左側技能或巨集查看詳情").color(Palette::GOLD));
                    }
                }
            });
        });
        if let Some(it) = place {
            let slot = self.bd.selected;
            bd::place_item(&mut self.bd.map, &mut self.bd.rules, slot, &it);
            self.bd.status = format!("✅ 已將「{}」放入鍵 {}。", it.name, bd::slot_key_label(slot));
        }
    }
}

struct BarDesignerInit {
    ctx: class_logic::Ctx<'static>,
    cid: String,
    sid: String,
    lv: i64,
    ver: String,
    knobs: Option<class_logic::Item>,
    map: SlotMap,
    rules: Rules,
    custom: Vec<LibMacro>,
}

fn bd_state(i: BarDesignerInit) -> BarDesignerState {
    BarDesignerState {
        open: true,
        ctx: Some(i.ctx),
        class_id: i.cid,
        spec_id: i.sid,
        level: i.lv,
        version: i.ver,
        knobs: i.knobs,
        map: i.map,
        rules: i.rules,
        custom: i.custom,
        selected: 1,
        cat: "class_macros".into(),
        ..Default::default()
    }
}
