//! 職業天賦頁視窗（移植 Python `rogue_talent_guide.RogueTalentGuideWindow`）：三區模擬天賦樹、
//! 10~90 級流派攻略、1~0 配鍵建議、/eab 連動檢查清單、套用流派配鍵。

use crate::class_logic::py_str;
use crate::talent_guide::{self as tg, EabState, Points, Snapshot};
use crate::theme::Palette;
use crate::transport::OutputMode;
use crate::ControllerApp;
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use serde_json::Value;
use std::time::Instant;

const GOLD: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24);
const PURPLE: Color32 = Color32::from_rgb(0xc0, 0x84, 0xfc);
const BLUE: Color32 = Color32::from_rgb(0x60, 0xa5, 0xfa);
const TREE_BG: Color32 = Color32::from_rgb(0x0d, 0x11, 0x17);

#[derive(Default)]
pub struct TalentGuideState {
    pub open: bool,
    class_id: String,
    data: Option<Value>,
    error: Option<String>,
    spec_id: String,
    build_id: String,
    level: i64,
    eab: Option<EabState>,
    selected: Option<(String, String)>,
    apply_armed: bool,
    status: String,
}

/// (標題, 標題色, 樹, 建議點數, 強調色, 鎖定, 寬度比例)
type TreeSpec<'a> = (String, Color32, Option<&'a Value>, &'a Points, Color32, bool, f32);

struct TreeView<'a> {
    tree: &'a Value,
    points: &'a Points,
    snap: Option<&'a Snapshot>,
    accent: Color32,
    locked: bool,
    hero_unlock: i64,
}

fn node_status(rec: i64, learned: bool, snap: bool, locked: bool, hero_unlock: i64) -> String {
    if locked {
        format!("尚未解鎖（需達 Lv.{hero_unlock}）")
    } else if learned {
        "遊戲內已學會 ✔".into()
    } else if rec > 0 && snap {
        "目前等級建議點出（遊戲還沒學）".into()
    } else if rec > 0 {
        "目前等級建議點出".into()
    } else {
        "這個階段暫時不用點".into()
    }
}

/// 畫一棵天賦樹，回傳被點到的 (節點 id, 狀態說明)
fn draw_tree(ui: &mut egui::Ui, size: Vec2, v: &TreeView, selected: Option<&str>) -> Option<(String, String)> {
    let (resp, painter) = ui.allocate_painter(size, Sense::click());
    let rect = resp.rect;
    painter.rect_filled(rect, CornerRadius::same(4), TREE_BG);
    let cols = v.tree.get("cols").and_then(Value::as_i64).unwrap_or(4).max(1) as f32;
    let rows = v.tree.get("rows").and_then(Value::as_i64).unwrap_or(5).max(1) as f32;
    let footer = if v.locked { 30.0 } else { 0.0 };
    let (pad_x, pad_y) = (6.0, 10.0);
    let cell_w = (rect.width() - pad_x * 2.0) / cols;
    let cell_h = (rect.height() - pad_y * 2.0 - footer) / rows;
    let box_w = (cell_w * 0.9).clamp(12.0, 96.0).floor();
    let box_h = (cell_h * 0.82).clamp(12.0, 64.0).floor();
    let font = FontId::proportional(10.0);
    let char_px = ui.fonts(|f| f.layout_no_wrap("字".into(), font.clone(), Color32::WHITE).size().x).max(1.0);
    let line_px = ui.fonts(|f| f.row_height(&font));
    let rank_px = 11.0;
    let top_px = if v.snap.is_some() && !v.locked { 13.0 } else { 2.0 };
    let chars_per_line = (((box_w - 6.0) / char_px).floor() as usize).max(2);
    let two_line_ok = box_h >= line_px * 2.0 + rank_px + top_px;

    let nodes: Vec<&Value> = v.tree["nodes"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let pos = |n: &Value| -> Pos2 {
        let c = n.get("col").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let r = n.get("row").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        Pos2::new(rect.left() + pad_x + (c + 0.5) * cell_w, rect.top() + pad_y + (r + 0.5) * cell_h)
    };
    let find = |id: &str| nodes.iter().find(|n| py_str(&n["id"]) == id).copied();
    for e in v.tree["edges"].as_array().into_iter().flatten() {
        let (Some(a), Some(b)) = (e.get(0).map(py_str), e.get(1).map(py_str)) else { continue };
        let (Some(na), Some(nb)) = (find(&a), find(&b)) else { continue };
        let both = !v.locked && tg::points_get(v.points, &a) > 0 && tg::points_get(v.points, &b) > 0;
        let stroke = if both { Stroke::new(2.4_f32, v.accent) } else { Stroke::new(1.2_f32, Color32::from_rgb(0x26, 0x30, 0x42)) };
        painter.line_segment([pos(na), pos(nb)], stroke);
    }
    let mut clicked = None;
    let click_pos = if resp.clicked() { resp.interact_pointer_pos() } else { None };
    for n in &nodes {
        let id = py_str(&n["id"]);
        let c = pos(n);
        let r = Rect::from_center_size(c, Vec2::new(box_w, box_h));
        let rec = if v.locked { 0 } else { tg::points_get(v.points, &id) };
        let max_rank = n.get("max_rank").and_then(Value::as_i64).unwrap_or(1);
        let learned = !v.locked && tg::is_node_learned(n, v.snap);
        let is_sel = selected == Some(id.as_str());
        let hero_style = rec > 0 && v.accent == PURPLE;
        let fill = if hero_style {
            Color32::from_rgb(0x1e, 0x1b, 0x2e)
        } else if rec > 0 {
            Color32::from_rgb(0x2a, 0x22, 0x16)
        } else {
            Color32::from_rgb(0x14, 0x19, 0x22)
        };
        let outline = if is_sel { Palette::CYAN } else if rec > 0 { v.accent } else { Color32::from_rgb(0x33, 0x41, 0x55) };
        let width: f32 = if is_sel { 3.0 } else if rec > 0 { 2.0 } else { 1.0 };
        let ntype = n.get("type").and_then(Value::as_str).unwrap_or("passive");
        let corner = if matches!(ntype, "active" | "choice") { CornerRadius::ZERO } else { CornerRadius::same(8) };
        painter.rect_filled(r, corner, fill);
        painter.rect_stroke(r, corner, Stroke::new(width, outline), StrokeKind::Inside);
        if ntype == "choice" {
            painter.rect_stroke(r.shrink(3.0), CornerRadius::ZERO, Stroke::new(1.0_f32, outline), StrokeKind::Inside);
        }
        let label = tg::wrap_node_name(&py_str(&n["name"]), chars_per_line, if two_line_ok { 2 } else { 1 });
        let txt = if hero_style {
            Color32::from_rgb(0xf5, 0xd0, 0xfe)
        } else if rec > 0 {
            Color32::from_rgb(0xfe, 0xf0, 0x8a)
        } else {
            Color32::from_rgb(0x7d, 0x85, 0x90)
        };
        let name_top = if box_h < line_px * 2.0 + rank_px + 12.0 { r.top() + top_px } else { r.top() };
        painter.text(
            Pos2::new(c.x, (name_top + r.bottom() - rank_px) / 2.0),
            egui::Align2::CENTER_CENTER,
            label,
            font.clone(),
            txt,
        );
        painter.text(
            Pos2::new(c.x, r.bottom() - rank_px / 2.0 - 1.0),
            egui::Align2::CENTER_CENTER,
            format!("{rec}/{max_rank}"),
            FontId::monospace(8.0),
            if rec > 0 { v.accent } else { Color32::from_rgb(0x4b, 0x55, 0x63) },
        );
        if learned || (rec > 0 && v.snap.is_some()) {
            let (dot_fill, dot_line, mark) = if learned {
                (Color32::from_rgb(0x06, 0x5f, 0x46), Color32::from_rgb(0x10, 0xb9, 0x81), "✔")
            } else {
                (Color32::from_rgb(0x7c, 0x2d, 0x12), Color32::from_rgb(0xf9, 0x73, 0x16), "!")
            };
            let dc = Pos2::new(r.right() - 8.0, r.top() + 8.0);
            painter.circle(dc, 6.0, dot_fill, Stroke::new(1.0_f32, dot_line));
            painter.text(dc, egui::Align2::CENTER_CENTER, mark, FontId::proportional(8.0), Color32::WHITE);
        }
        if click_pos.is_some_and(|p| r.contains(p)) {
            clicked = Some((id.clone(), node_status(rec, learned, v.snap.is_some(), v.locked, v.hero_unlock)));
        }
    }
    if v.locked {
        let fr = Rect::from_min_max(Pos2::new(rect.left() + 6.0, rect.bottom() - footer), Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0));
        painter.rect_filled(fr, CornerRadius::ZERO, Color32::from_rgb(0x1e, 0x1b, 0x2e));
        painter.rect_stroke(fr, CornerRadius::ZERO, Stroke::new(1.0_f32, Color32::from_rgb(0x7c, 0x3a, 0xed)), StrokeKind::Inside);
        painter.text(
            fr.center(),
            egui::Align2::CENTER_CENTER,
            format!("Lv.{} 解鎖（仍可點格子預習）", v.hero_unlock),
            FontId::proportional(10.0),
            Color32::from_rgb(0xd8, 0xb4, 0xfe),
        );
    }
    clicked
}

fn sev_color(sev: &str) -> Color32 {
    match sev {
        "ok" => Palette::GREEN,
        "error" => Palette::RED,
        "warn" => GOLD,
        _ => Color32::from_rgb(0x93, 0xc5, 0xfd),
    }
}

impl ControllerApp {
    /// 開啟天賦頁（依目前 Profile 的職業；沒有資料時用盜賊示範）
    pub(crate) fn tg_open(&mut self) {
        let Some(dir) = self.loaded_config.source_path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf())) else {
            self.tg.error = Some("找不到 python/config.json，無法定位天賦資料。".into());
            self.tg.open = true;
            return;
        };
        let sum = self.active_profile_summary();
        let want = sum.as_ref().map(|s| s.selected_class.clone()).unwrap_or_else(|| "rogue".into());
        match tg::load_class_data(&dir, &want) {
            Err(e) => {
                self.tg.error = Some(e);
                self.tg.data = None;
            }
            Ok((cid, data)) => {
                let specs = tg::specs(&data);
                let mut spec_id = data.get("default_spec").and_then(Value::as_str).map(str::to_owned).unwrap_or_default();
                if let Some(s) = sum.as_ref().filter(|s| s.selected_class == cid && data["specs"].get(&s.selected_spec).is_some()) {
                    spec_id = s.selected_spec.clone();
                }
                if data["specs"].get(&spec_id).is_none() {
                    spec_id = specs.first().map(|s| s.0.clone()).unwrap_or_default();
                }
                let build_id = tg::builds(&data["specs"][spec_id.as_str()]).first().map(|b| b.0.clone()).unwrap_or_default();
                let init = if self.cl_level() > 0 { self.cl_level() } else { 10 };
                self.tg.level = init.clamp(10, tg::max_level(&data));
                self.tg.class_id = cid;
                self.tg.spec_id = spec_id;
                self.tg.build_id = build_id;
                self.tg.data = Some(data);
                self.tg.error = None;
                self.tg.selected = None;
                self.tg.status.clear();
            }
        }
        self.tg_reload_eab();
        self.tg.open = true;
    }

    fn tg_reload_eab(&mut self) {
        self.tg.eab = tg::load_eab_state(&self.tg.class_id, None).ok();
    }

    fn tg_apply(&mut self) {
        if self.vision.is_running() {
            self.tg.status = "請先停止視覺監控，再套用建議草稿。".into();
            return;
        }
        let (Some(data), Some(cfg)) = (self.tg.data.clone(), self.loaded_config.source_path.clone()) else { return };
        let backup_dir = cfg.parent().map(|d| d.join("backups")).unwrap_or_default();
        let profile = self.selected_profile.clone();
        let (sid, bid, lv) = (self.tg.spec_id.clone(), self.tg.build_id.clone(), self.tg.level);
        let res = crate::profile_admin::modify_config(&cfg, &backup_dir, |root| tg::apply_draft(root, &profile, &data, &sid, &bid, lv));
        let msg = match res {
            Err(e) => format!("套用失敗：{e}"),
            Ok((backup, _)) => {
                let name = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let lua = tg::pending_bar_lua(&data, &sid, &bid, lv, &crate::class_logic::local_token());
                let bar = match crate::class_logic::write_pending_lua_file(&lua, &backup_dir) {
                    Err(e) => format!("遊戲聯動：沒有送出（{e}），請手動把技能拖到 1~0。"),
                    Ok(_) => {
                        let esp_ready = self.transport.is_open() && self.transport.output_mode() == OutputMode::Normal;
                        if self.reload_prompter.request("天賦頁套用流派", esp_ready, Instant::now()).is_ok() && esp_ready {
                            "遊戲聯動：已送出 1~0 技能擺位與 /eab 色塊循環規則。切回遊戲會跳出「重新載入」確認視窗，按「立即重新載入」後自動套用到快捷列（還沒學會的技能那格不動）。".into()
                        } else {
                            "遊戲聯動：已送出 1~0 技能擺位與 /eab 色塊循環規則。ESP32 沒連線，請在遊戲裡打 /reload，跳出確認視窗按「套用到快捷列」即生效。".into()
                        }
                    }
                };
                format!("已備份設定（{name}）並套用流派 1~0 配鍵（只啟用已解鎖輸出鍵，保命／斷法維持停用）。{bar}")
            }
        };
        self.reload_config();
        self.refresh_eab_summary();
        self.push_log(format!("[天賦頁] {msg}"));
        self.tg.status = msg;
    }

    pub(crate) fn render_talent_window(&mut self, ctx: &egui::Context) {
        if !self.tg.open {
            return;
        }
        let mut open = true;
        let title = match &self.tg.data {
            Some(d) => format!(
                "{}　{} 天賦樹・10~{} 級流派教學與 /eab 連動引導",
                tg::class_name_of(d),
                d.get("game_version").and_then(Value::as_str).unwrap_or("12.1 (Midnight)"),
                tg::max_level(d)
            ),
            None => "職業天賦頁".into(),
        };
        egui::Window::new(title)
            .id(egui::Id::new("talent_guide_window"))
            .open(&mut open)
            .default_size([1240.0, 820.0])
            .resizable(true)
            .show(ctx, |ui| self.render_talent_body(ui));
        if !open {
            self.tg.open = false;
            self.tg.apply_armed = false;
        }
    }

    fn render_talent_body(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = &self.tg.error {
            ui.label(RichText::new(e).color(Palette::RED));
            return;
        }
        let Some(data) = self.tg.data.clone() else { return };
        let hero_unlock = tg::hero_unlock_level(&data);
        let max_lv = tg::max_level(&data);
        let mut reload = false;

        // 第 1 列：專精、流派、重新讀取
        ui.horizontal_wrapped(|ui| {
            for (sid, sdata) in tg::specs(&data) {
                let mut label = py_str(&sdata["name"]);
                if sdata.get("recommended").is_some_and(|v| crate::class_logic::truthy(Some(v))) {
                    label += " ★推薦";
                }
                let sel = sid == self.tg.spec_id;
                let btn = egui::Button::new(RichText::new(label).strong().color(if sel { Color32::WHITE } else { Palette::FG }))
                    .fill(if sel { Color32::from_rgb(0xd9, 0x77, 0x06) } else { Palette::BG_BTN });
                if ui.add(btn).clicked() && !sel {
                    self.tg.build_id = tg::builds(sdata).first().map(|b| b.0.clone()).unwrap_or_default();
                    self.tg.spec_id = sid;
                    self.tg.selected = None;
                    self.tg.apply_armed = false;
                }
            }
            ui.label(RichText::new("流派：").strong());
            let spec = &data["specs"][self.tg.spec_id.as_str()];
            let cur = py_str(&spec["builds"][self.tg.build_id.as_str()]["name"]);
            egui::ComboBox::from_id_salt("tg_build").width(300.0).selected_text(cur).show_ui(ui, |ui| {
                for (bid, b) in tg::builds(spec) {
                    ui.selectable_value(&mut self.tg.build_id, bid, py_str(&b["name"]));
                }
            });
            if ui.button("重新讀取 /eab 狀態").clicked() {
                reload = true;
            }
        });
        if reload {
            self.tg_reload_eab();
        }

        // 第 2 列：等級
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("模擬等級：").strong().color(BLUE));
            let milestones: Vec<i64> = data["level_milestones"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .filter(|v: &Vec<i64>| !v.is_empty())
                .unwrap_or_else(|| vec![10, 15, 20, 30, 45, 60, 70, 90]);
            for lv in milestones {
                let txt = if lv >= max_lv { format!("滿{lv}") } else { lv.to_string() };
                if ui.small_button(txt).clicked() {
                    self.tg.level = lv.clamp(10, max_lv);
                }
            }
            ui.add(egui::Slider::new(&mut self.tg.level, 10..=max_lv).show_value(false));
            ui.label(RichText::new(format!("Lv.{}", self.tg.level)).strong().color(GOLD));
            let info = tg::describe_snapshot(self.tg.eab.as_ref().and_then(|e| e.snapshot.as_ref()), &self.tg.spec_id, &data);
            let col = if self.tg.eab.is_none() { Palette::FG_MUTED } else if info.usable { Palette::GREEN } else { GOLD };
            ui.label(RichText::new(info.label).strong().color(col));
        });
        ui.add_space(4.0);

        let spec = &data["specs"][self.tg.spec_id.as_str()];
        let build = &spec["builds"][self.tg.build_id.as_str()];
        let hero = tg::hero_tree(&data, build);
        let (cls_pts, hero_pts, spec_pts) = tg::resolve_build_points(build, self.tg.level, hero_unlock);
        let snap_info = tg::describe_snapshot(self.tg.eab.as_ref().and_then(|e| e.snapshot.as_ref()), &self.tg.spec_id, &data);
        let snap_owned: Option<Snapshot> = if snap_info.usable { self.tg.eab.as_ref().and_then(|e| e.snapshot.clone()) } else { None };
        let snap = snap_owned.as_ref();
        let total_w = ui.available_width();
        let left_w = (total_w * 0.64).max(560.0);
        let right_w = (total_w - left_w - 12.0).max(300.0);
        let tree_h = 430.0;
        let mut clicked: Option<(String, String)> = None;
        let selected_id = self.tg.selected.as_ref().map(|s| s.0.clone());

        ui.horizontal_top(|ui| {
            // 左：三棵樹＋圖例＋解析卡
            ui.allocate_ui(Vec2::new(left_w, tree_h + 160.0), |ui| {
                ui.vertical(|ui| {
                    let unit = (left_w - 16.0) / 28.0;
                    ui.horizontal_top(|ui| {
                        let lv = self.tg.level;
                        let class_title = data["class_tree"]
                            .get("title")
                            .and_then(Value::as_str)
                            .map(tg::short_title)
                            .unwrap_or_else(|| format!("{}通用職業樹", tg::class_name_of(&data)));
                        let hero_title = match hero {
                            Some(h) => format!(
                                "英雄：{}{}",
                                tg::short_title(&py_str(&h["name"])),
                                if lv >= hero_unlock { String::new() } else { format!("・Lv.{hero_unlock}") }
                            ),
                            None => "英雄天賦".into(),
                        };
                        let trees: [TreeSpec; 3] = [
                            (class_title, BLUE, Some(&data["class_tree"]), &cls_pts, GOLD, false, 10.0),
                            (hero_title, PURPLE, hero, &hero_pts, PURPLE, lv < hero_unlock, 8.0),
                            (tg::short_title(&py_str(&spec["tree_title"])), Color32::from_rgb(0xf5, 0x9e, 0x0b), Some(spec), &spec_pts, GOLD, false, 10.0),
                        ];
                        for (title, tcol, tree, pts, accent, locked, weight) in trees {
                            ui.vertical(|ui| {
                                ui.set_width(unit * weight);
                                ui.label(RichText::new(title).strong().size(12.0).color(tcol));
                                match tree {
                                    Some(t) => {
                                        let view = TreeView { tree: t, points: pts, snap, accent, locked, hero_unlock };
                                        if let Some(c) = draw_tree(ui, Vec2::new(unit * weight, tree_h), &view, selected_id.as_deref()) {
                                            clicked = Some(c);
                                        }
                                    }
                                    None => {
                                        ui.allocate_space(Vec2::new(unit * weight, tree_h));
                                    }
                                }
                            });
                        }
                    });
                    ui.label(
                        RichText::new("圖例：金框＝這個等級建議點　紫框＝英雄天賦（Lv.71 起）　右上綠點 ✔＝遊戲已學會　右上橘點 !＝建議點但遊戲還沒學　點任一格看說明")
                            .size(11.0)
                            .color(Palette::FG_MUTED),
                    );
                    crate::theme::card_frame().show(ui, |ui| {
                        ui.set_width(left_w - 24.0);
                        let node = self.tg.selected.as_ref().and_then(|(id, _)| {
                            [&data["class_tree"], spec, hero.unwrap_or(&Value::Null)]
                                .iter()
                                .flat_map(|t| t["nodes"].as_array().into_iter().flatten())
                                .find(|n| py_str(&n["id"]) == *id)
                                .cloned()
                        });
                        match (node, &self.tg.selected) {
                            (Some(n), Some((_, status))) => {
                                let en = n.get("en_name").filter(|v| crate::class_logic::truthy(Some(v))).map(|v| format!(" ({})", py_str(v))).unwrap_or_default();
                                let unlock = n.get("unlock_level").map(py_str).unwrap_or_else(|| "10".into());
                                ui.label(
                                    RichText::new(format!(
                                        "【{}{en}】｜{}｜解鎖 Lv.{unlock}｜狀態：{status}",
                                        py_str(&n["name"]),
                                        tg::node_type_label(n.get("type").and_then(Value::as_str).unwrap_or("passive"))
                                    ))
                                    .strong()
                                    .color(GOLD),
                                );
                                ui.label(format!("白話解說：{}", tg::strip_emoji(&n.get("plain_desc").map(py_str).unwrap_or_default())));
                                ui.label(
                                    RichText::new(format!("快捷鍵與 /eab 影響：{}", tg::strip_emoji(&n.get("hotkey_impact").map(py_str).unwrap_or_else(|| "無".into()))))
                                        .strong()
                                        .color(Color32::from_rgb(0x34, 0xd3, 0x99)),
                                );
                            }
                            _ => {
                                ui.label(RichText::new("點擊上方任一天賦格（通用／英雄／專精），查看中英文名稱與白話解說").strong().color(GOLD));
                                ui.label("這裡會用白話說明這個天賦對打怪與按鍵的實際幫助。");
                            }
                        }
                    });
                });
            });
            ui.add_space(8.0);
            // 右：階段攻略＋快捷鍵＋套用
            ui.allocate_ui(Vec2::new(right_w, tree_h + 160.0), |ui| {
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    self.render_stage_guide(ui, build, hero, hero_unlock);
                    ui.add_space(6.0);
                    ui.label(RichText::new("快捷鍵 1~0 建議配置（固定優先 1 > 2 > … > 0）").strong().color(GOLD));
                    let rec_ids: Vec<&String> = cls_pts.iter().chain(&hero_pts).chain(&spec_pts).map(|(k, _)| k).collect();
                    egui::ScrollArea::vertical().id_salt("tg_hotkeys").max_height(230.0).show(ui, |ui| {
                        for hk in tg::resolve_build_hotkeys(spec, build) {
                            let unlock = hk.get("unlock_level").and_then(Value::as_i64).unwrap_or(1);
                            let unlocked = self.tg.level >= unlock;
                            let req = hk.get("required_talent").filter(|v| crate::class_logic::truthy(Some(v))).map(py_str);
                            let has = req.as_ref().is_none_or(|r| rec_ids.contains(&r));
                            let active = unlocked && has;
                            let mut title = format!(
                                "{}（{}）",
                                hk.get("skill").map(py_str).unwrap_or_default(),
                                hk.get("category").map(py_str).unwrap_or_default()
                            );
                            if !unlocked {
                                title += &format!("［Lv.{unlock} 解鎖］");
                            } else if !has {
                                title += "［待點前置］";
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!("鍵 {}", hk.get("key").map(py_str).unwrap_or_default()))
                                        .monospace()
                                        .strong()
                                        .color(if active { GOLD } else { Palette::FG_DISABLED }),
                                );
                                ui.label(RichText::new(title).strong().color(if active { Palette::FG } else { Palette::FG_DISABLED }));
                                ui.label(
                                    RichText::new(tg::strip_emoji(&hk.get("resource_hint").map(py_str).unwrap_or_default()))
                                        .size(11.0)
                                        .color(if active { Color32::from_rgb(0x93, 0xc5, 0xfd) } else { Palette::FG_DISABLED }),
                                );
                            });
                            ui.separator();
                        }
                    });
                    ui.add_space(6.0);
                    let label = if self.tg.apply_armed {
                        "⚠ 再按一次確認套用（會先備份）"
                    } else {
                        "套用此流派配鍵到目前 Profile（先備份）"
                    };
                    if ui
                        .add_sized([right_w - 8.0, 30.0], egui::Button::new(RichText::new(label).strong().color(Color32::WHITE)).fill(Color32::from_rgb(0x23, 0x86, 0x36)))
                        .clicked()
                    {
                        if self.tg.apply_armed {
                            self.tg.apply_armed = false;
                            self.tg_apply();
                        } else {
                            self.tg.apply_armed = true;
                        }
                    }
                    if self.tg.apply_armed {
                        let target = self
                            .active_profile_summary()
                            .map(|s| format!("{}・{}", s.selected_class, s.selected_spec))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "會先備份 config.json，再：1. 把此流派 1~0 配鍵與優先順序寫進目前 Profile 選的專精（{target}），只啟用已解鎖輸出鍵，斷法／保命鍵維持停用；2. 同步遊戲快捷列與 /eab 色塊循環規則。"
                            ))
                            .size(11.0)
                            .color(GOLD),
                        );
                    }
                    if !self.tg.status.is_empty() {
                        ui.label(RichText::new(&self.tg.status).size(11.5).color(Palette::GREEN));
                    }
                });
            });
        });

        // 底部：/eab 檢查清單
        ui.add_space(4.0);
        ui.label(RichText::new("/eab 連動檢查").strong().color(Palette::CYAN));
        egui::ScrollArea::vertical().id_salt("tg_checks").max_height(150.0).show(ui, |ui| {
            for (sev, msg) in tg::evaluate_eab_checks(&data, &self.tg.spec_id, &self.tg.build_id, self.tg.level, self.tg.eab.as_ref()) {
                ui.label(RichText::new(tg::strip_emoji(&msg)).size(11.5).color(sev_color(&sev)));
            }
        });
        if let Some(c) = clicked {
            self.tg.selected = Some(c);
        }
    }

    fn render_stage_guide(&self, ui: &mut egui::Ui, build: &Value, hero: Option<&Value>, hero_unlock: i64) {
        let lv = self.tg.level;
        let stages: Vec<&Value> = build["stage_guides"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        let mut chosen: Option<&Value> = stages.first().copied();
        for st in &stages {
            if lv >= st.get("min_level").and_then(Value::as_i64).unwrap_or(10) {
                chosen = Some(st);
            }
        }
        let ctitle = chosen.and_then(|c| c.get("title")).map(py_str).unwrap_or_else(|| "階段攻略".into());
        ui.label(RichText::new(format!("{}（Lv.{lv}）", tg::strip_emoji(&ctitle))).strong().color(BLUE));
        let field = |k: &str| build.get(k).filter(|v| crate::class_logic::truthy(Some(v))).map(|v| tg::strip_emoji(&py_str(v)));
        egui::ScrollArea::vertical().id_salt("tg_guide").max_height(200.0).show(ui, |ui| {
            if let Some(s) = field("summary") {
                ui.label(RichText::new(format!("流派簡介：{s}")).color(Color32::from_rgb(0xcb, 0xd5, 0xe1)));
            }
            if let Some(s) = field("one_liner") {
                ui.label(RichText::new(format!("核心打法一句話：{s}")).strong().color(GOLD));
            }
            ui.label(RichText::new(format!("本階段重點（Lv.{lv}）：")).strong().color(Palette::CYAN));
            ui.label(tg::strip_emoji(&chosen.and_then(|c| c.get("text")).map(py_str).unwrap_or_default()));
            if let Some(s) = field("beginner_principle") {
                ui.label(RichText::new("新手運作原理：").strong().color(Palette::CYAN));
                ui.label(s);
            }
            if let Some(s) = field("opener_burst") {
                ui.label(RichText::new("起手與爆發循環：").strong().color(Palette::CYAN));
                ui.label(s);
            }
            if let Some(h) = hero.filter(|_| lv >= hero_unlock) {
                ui.label(RichText::new(format!("搭配英雄天賦【{}】：", tg::strip_emoji(&py_str(&h["name"])))).strong().color(Palette::CYAN));
                ui.label(tg::strip_emoji(&h.get("summary").map(py_str).unwrap_or_default()));
            }
            if let Some(src) = build.get("source").and_then(Value::as_object).filter(|s| s.get("site").is_some_and(|v| crate::class_logic::truthy(Some(v)))) {
                ui.label(
                    RichText::new(format!(
                        "資料來源：{}・{}\n{}",
                        src.get("site").map(py_str).unwrap_or_default(),
                        src.get("build").map(py_str).unwrap_or_default(),
                        src.get("url").map(py_str).unwrap_or_default()
                    ))
                    .size(10.5)
                    .color(Palette::FG_MUTED),
                );
            }
        });
    }
}
