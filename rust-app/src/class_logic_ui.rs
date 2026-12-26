//! 「職業循環一鍵套用」卡片（移植 Python `class_logic_ui.py`）：依目前 Profile 的職業／專精與角色等級
//! 顯示循環說明與專精參數，一鍵寫回設定並同步遊戲 `/eab` 色塊與快捷列。

use crate::class_logic::{self, Item};
use crate::skill_calc;
use crate::theme::{card_frame, pill_choice, Palette};
use crate::transport::OutputMode;
use crate::ControllerApp;
use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Instant;

/// 卡片狀態（存在 `ControllerApp.cl`）
#[derive(Default)]
pub struct ClassLogicState {
    ctx: Option<class_logic::Ctx<'static>>,
    knob_key: String,
    view_key: String,
    version: String,
    level: i64,
    /// `level` 是哪個設定檔的
    level_of: String,
    /// 這次開啟後各角色確定過的等級（從遊戲讀到或自己選的）
    levels: std::collections::HashMap<String, i64>,
    /// 上次從遊戲讀到的（角色, 等級）；沒變就不動，才能自己選別的等級看看
    game_level: Option<(String, i64)>,
    /// 該重新套用循環的原因
    need: Option<String>,
    /// 上次套用時的等級
    applied: Option<i64>,
    defn: Option<class_logic::SpecLogic>,
    knobs: Item,
    summary: String,
    plan: Vec<Item>,
    status: String,
    calc_scenario: String,
    calc_stand: f64,
    calc_key: String,
    calc_result: Option<(skill_calc::Recommendation, skill_calc::Recommendation)>,
    calc_status: String,
    calc_apply_armed: bool,
    calc_restore_armed: bool,
    calc_use_real: bool,
}

fn zone_label(zone: &str) -> &'static str {
    match zone {
        "single" => "單體",
        "dps" => "輸出",
        "heal" => "補血",
        "utility" => "功能",
        "aoe" => "群怪",
        "ext" => "擴充",
        "tactical" => "戰術",
        "macro" => "巨集",
        _ => "",
    }
}

impl ControllerApp {
    /// 抓取遊戲人物後同步角色等級（並記到 guide_state.json）
    pub(crate) fn cl_set_level(&mut self, level: i64) {
        self.cl_refresh(false);
        self.cl.level = level.max(1);
        self.cl_remember_level();
        if let Some(dir) = self.cl_python_dir() {
            let _ = class_logic::save_guide_state(&dir, &self.cl.version, self.cl.level);
        }
        self.cl_refresh(true);
    }

    fn cl_remember_level(&mut self) {
        self.cl.level_of = self.selected_profile.clone();
        self.cl.levels.insert(self.selected_profile.clone(), self.cl.level);
    }

    /// 從遊戲讀到目前這個角色：等級不同就跟著改，該重新套用時提醒一次
    pub(crate) fn cl_follow_game(&mut self, snap: &crate::combat_settings::CharacterSnapshot, force: bool) {
        if snap.player_name != self.selected_profile || self.active_profile_summary().is_none_or(|s| s.selected_class != snap.class_id) {
            return;
        }
        let lv = snap.logic_level();
        let seen = self.cl.game_level.replace((snap.player_name.clone(), lv));
        if !force && seen == self.cl.game_level {
            return;
        }
        self.cl_refresh(false);
        let changed = self.cl.level != lv;
        let before = self.cl.need.take();
        self.cl_set_level(lv);
        if changed {
            self.push_log(format!("[職業循環] 遊戲裡的「{}」是 {} 級，技能頁已跟著改。", snap.player_name, snap.level));
        }
        if let Some(n) = self.cl.need.clone().filter(|n| before.as_ref() != Some(n)) {
            self.push_log(format!("[職業循環] {n}，請重新套用職業循環。"));
        }
    }

    pub(crate) fn cl_level(&self) -> i64 {
        self.cl.level
    }

    /// 目前技能頁選的 (遊戲版本, 角色等級)
    pub(crate) fn cl_version_level(&mut self) -> (String, i64) {
        self.cl_refresh(false);
        (if self.cl.version.is_empty() { "retail".into() } else { self.cl.version.clone() }, self.cl.level)
    }

    /// 自訂技能表改了之後重讀（Ctx 內含 custom_spellbook.json）
    pub(crate) fn cl_reload_ctx(&mut self) {
        self.cl.ctx = None;
        self.cl.calc_key.clear();
        self.cl_refresh(true);
    }

    pub(crate) fn cl_python_dir(&self) -> Option<PathBuf> {
        self.loaded_config.source_path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    pub(crate) fn cl_profile_json(&self) -> Value {
        self.loaded_config
            .source_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .map(|root| root["profiles"][self.selected_profile.as_str()].clone())
            .unwrap_or(Value::Null)
    }

    /// 職業／專精／等級改變時重算；`force` 用於套用後重新讀取已存參數
    pub(crate) fn cl_refresh(&mut self, force: bool) {
        let Some(sum) = self.active_profile_summary() else { return };
        if self.cl.ctx.is_none() {
            let dir = self.cl_python_dir();
            let (ver, lv) = dir.as_deref().map(class_logic::load_guide_state).unwrap_or(("retail".into(), 20));
            self.cl.version = ver;
            self.cl.level = lv;
            self.cl.ctx = Some(class_logic::Ctx::load(dir.as_deref()));
        }
        // 等級跟著角色走：這次確定過的 → 遊戲存檔裡同名角色（/reload 後更新）→ 上次套用時的。
        // 都沒有才沿用畫面上的，不然換到新手角色會拿別人的高等級去套
        if self.cl.level_of != self.selected_profile {
            let name = self.selected_profile.clone();
            let found = self.cl.levels.get(&name).copied().or_else(|| {
                let saved = crate::combat_settings::load_character_levels().get(&name).copied().filter(|v| *v > 0);
                saved.or_else(|| class_logic::applied_level(&self.cl_profile_json(), &sum.selected_class))
            });
            if let Some(lv) = found {
                self.cl.level = lv;
            }
            self.cl.level_of = name;
        }
        let (cid, sid, lv) = (sum.selected_class.clone(), sum.selected_spec.clone(), self.cl.level);
        let starter = class_logic::is_starter(&cid, lv);
        let knob_key = format!("{}|{}|{}", self.selected_profile, cid, if starter { "starter" } else { sid.as_str() });
        let view_key = format!("{knob_key}|{lv}|{}", self.cl.version);
        if !force && view_key == self.cl.view_key {
            return;
        }
        let reload_knobs = force || knob_key != self.cl.knob_key;
        let profile = self.cl_profile_json();
        let st = &mut self.cl;
        let Some(ctx) = st.ctx.as_ref() else { return };
        let defn = class_logic::get_spec_logic(ctx, &cid, &sid, lv);
        st.knobs = if reload_knobs {
            class_logic::saved_knobs(ctx, &profile, &cid, &sid, lv)
        } else {
            class_logic::validate_knobs_with(&defn, Some(&st.knobs))
        };
        st.summary = class_logic::summary_text(ctx, &cid, &sid, lv, &st.version);
        st.plan = class_logic::zone_plan(ctx, &cid, &sid, lv, &st.version, Some(&st.knobs));
        st.applied = class_logic::applied_level(&profile, &cid);
        st.need = class_logic::needs_apply(&profile, &cid, lv, &st.plan);
        st.defn = Some(defn);
        st.knob_key = knob_key;
        st.view_key = view_key;
    }

    fn cl_recompute_plan(&mut self) {
        let Some(sum) = self.active_profile_summary() else { return };
        let st = &mut self.cl;
        if let (Some(ctx), Some(defn)) = (st.ctx.as_ref(), st.defn.as_ref()) {
            st.knobs = class_logic::validate_knobs_with(defn, Some(&st.knobs));
            st.plan = class_logic::zone_plan(ctx, &sum.selected_class, &sum.selected_spec, st.level, &st.version, Some(&st.knobs));
        }
    }

    pub(crate) fn cl_need(&self) -> Option<&str> {
        self.cl.need.as_deref()
    }

    /// 現在的等級是從遊戲畫面上讀到的，不是猜的
    pub(crate) fn cl_level_is_live(&self) -> bool {
        self.cl.game_level.as_ref().is_some_and(|(n, lv)| *n == self.selected_profile && *lv == self.cl.level)
    }

    /// 上次套用循環之後又升過級
    pub(crate) fn cl_behind(&self) -> bool {
        self.cl.applied.is_some_and(|a| a < self.cl.level)
    }

    /// 這個技能在目前的循環裡放哪個鍵（S3＝Shift+3）
    pub(crate) fn cl_key_of(&self, spell: &str) -> Option<String> {
        let text = |x: &Item, k: &str| x.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        let same = |name: &str| name.split(['/', '／']).any(|n| class_logic::base_name(n) == spell);
        self.cl.plan.iter().find(|x| same(&text(x, "name"))).map(|x| text(x, "key")).filter(|k| !k.is_empty())
    }

    pub(crate) fn cl_status(&self) -> &str {
        &self.cl.status
    }

    /// 回傳有沒有寫進遊戲插件
    pub(crate) fn cl_apply(&mut self) -> bool {
        if self.vision.is_running() {
            self.cl.status = "請先停止視覺監控，再套用職業循環與 /eab 色塊同步。".into();
            return false;
        }
        // 套用前先看遊戲裡現在是幾級、有沒有專精
        if let Some(snap) = self.read_live_character() {
            self.cl_follow_game(&snap, true);
        }
        self.cl_refresh(false);
        let (Some(sum), Some(cfg), Some(dir)) =
            (self.active_profile_summary(), self.loaded_config.source_path.clone(), self.cl_python_dir())
        else {
            self.cl.status = "找不到 python/config.json。".into();
            return false;
        };
        // 套用前重新讀自訂技能書與 /eab 巨集庫（遊戲或專案插件可能剛更新）
        let ctx = class_logic::Ctx::load(Some(&dir));
        let res = class_logic::apply_and_sync(
            &ctx,
            &cfg,
            &dir.join("backups"),
            &self.selected_profile.clone(),
            &sum.selected_class,
            &sum.selected_spec,
            self.cl.level,
            Some(&self.cl.knobs.clone()),
            &self.cl.version.clone(),
        );
        self.cl.ctx = Some(ctx);
        let wrote = res.as_ref().is_ok_and(|r| r.pending_path.is_some());
        let msg = match res {
            Err(e) => format!("套用失敗：{e}"),
            Ok(r) => {
                let o = &r.outcome;
                let mut keys = if o.enabled_keys.is_empty() {
                    "無（該等級尚無已解鎖輸出鍵）".to_owned()
                } else {
                    o.enabled_keys.join("、")
                };
                if !o.reflex_keys.is_empty() {
                    let mut rk = o.reflex_keys.clone();
                    rk.sort();
                    let parts: Vec<String> = rk
                        .iter()
                        .map(|(k, v)| format!("{}鍵 {v}", if k == "interrupt_key" { "斷法" } else { "保命" }))
                        .collect();
                    keys += &format!("；反射守護：{}", parts.join("、"));
                }
                let text = if r.pending_path.is_some() {
                    let mut m = format!(
                        "已套用【{}】！已啟用鍵：{keys}；已寫入 {} 條 /eab 色塊規則。",
                        o.title,
                        o.rules.len()
                    );
                    let esp_ready = self.transport.is_open() && self.transport.output_mode() == OutputMode::Normal;
                    match self.reload_prompter.request("職業邏輯套用", esp_ready, Instant::now()) {
                        Ok(()) => m += "切回遊戲會跳出「重新載入」確認視窗，按「立即重新載入」後自動生效。",
                        Err(_) => m += "ESP32 沒連線：請在遊戲輸入 /reload 並點「套用」。",
                    }
                    if !r.detail.is_empty() {
                        m += " ";
                        m += &r.detail;
                    }
                    m
                } else {
                    format!(
                        "已套用【{}】（啟用鍵：{keys}），但尚未同步到魔獸插件：{}",
                        o.title,
                        r.pending_error.clone().unwrap_or_default()
                    )
                };
                self.push_log(format!("[職業循環] 設定已備份：{}", r.backup.display()));
                self.reload_config();
                self.refresh_eab_summary();
                text
            }
        };
        self.push_log(format!("[職業循環] {msg}"));
        self.cl.status = msg;
        self.cl_refresh(true);
        wrote
    }

    pub(crate) fn render_class_logic_card(&mut self, ui: &mut egui::Ui) {
        self.cl_refresh(false);
        let Some(sum) = self.active_profile_summary() else { return };
        let Some(defn) = self.cl.defn.clone() else { return };
        let data = class_logic::data();
        let (cid, sid) = (sum.selected_class.clone(), sum.selected_spec.clone());
        let lv = self.cl.level;
        let starter = class_logic::is_starter(&cid, lv);
        let cls_name = data.class_def(&cid).map(|c| c.name.clone()).unwrap_or_else(|| cid.clone());
        let spec_name = if starter {
            format!("新手 Lv.{lv}")
        } else {
            data.spec_def(&cid, &sid).map(|s| s.name.clone()).unwrap_or_else(|| sid.clone())
        };
        let icon = data.class_icons.get(&cid).cloned().unwrap_or_else(|| "⚙".into());

        let mut knobs_changed = false;
        let mut view_changed = false;
        let mut apply = false;
        let mut open_talents = false;
        let mut open_editor = false;
        let mut open_wa = false;
        let mut open_designer = false;
        let mut grab_level = false;
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{icon} {cls_name}・{spec_name}　職業循環一鍵套用"))
                        .size(13.5)
                        .strong()
                        .color(Palette::CYAN),
                );
                ui.add_space(12.0);
                if ui.button("🌳 天賦頁").on_hover_text("三區模擬天賦樹、10~90 級流派攻略、1~0 配鍵建議與 /eab 連動檢查").clicked() {
                    open_talents = true;
                }
                if ui.button("🎮 20 格技能條").on_hover_text("視覺化 20 格技能條與 /eab 巨集排程：拖曳交換、放入巨集、單格情境規則").clicked() {
                    open_designer = true;
                }
                if ui.button("✏ 編輯技能表").on_hover_text("自訂這個專精的技能表預設（寫入 custom_spellbook.json，Python 共用）").clicked() {
                    open_editor = true;
                }
                if ui.button("🎨 單點 6 色 WA").on_hover_text("把 Skill_1～6 設成同一座標的 6 種純色").clicked() {
                    open_wa = true;
                }
                ui.label(RichText::new("角色等級").size(12.0).color(Palette::FG_MUTED));
                let max_lv = data.max_level_for(&self.cl.version);
                if ui.add(egui::DragValue::new(&mut self.cl.level).range(1..=max_lv)).changed() {
                    view_changed = true;
                }
                // Python spec_ui 的 −1／+1／+5 快速升降級
                for (lbl, d) in [("−1", -1i64), ("+1", 1), ("+5", 5)] {
                    if ui.small_button(lbl).clicked() {
                        self.cl.level = (self.cl.level + d).clamp(1, max_lv);
                        view_changed = true;
                    }
                }
                if ui
                    .small_button("👤 抓遊戲等級")
                    .on_hover_text("讀遊戲畫面的身分色條（沒開就讀 /reload 後的存檔），把目前角色的等級填進來；連線中也能用")
                    .clicked()
                {
                    grab_level = true;
                }
                let mut ver = self.cl.version.clone();
                for (vid, vlbl) in [("retail", "正式服 12.1"), ("classic", "經典服")] {
                    if pill_choice(ui, ver == vid, vlbl).clicked() {
                        ver = vid.to_owned();
                    }
                }
                if ver == "classic" && data.class_def(&cid).map(|c| !c.classic_available).unwrap_or(false) {
                    ui.label(RichText::new(format!("⚠ 經典服沒有{}", cls_name)).size(12.0).color(Palette::GOLD));
                }
                if ver != self.cl.version {
                    self.cl.version = ver;
                    self.cl.level = self.cl.level.min(data.max_level_for(&self.cl.version));
                    view_changed = true;
                }
            });
            ui.add_space(4.0);
            if let Some(n) = &self.cl.need {
                ui.label(RichText::new(format!("要重新套用：{n}")).size(12.5).strong().color(Palette::GOLD));
            }
            ui.label(RichText::new(&self.cl.summary).size(12.0).color(Palette::FG));
            ui.add_space(6.0);

            if defn.knobs.is_empty() {
                ui.label(
                    RichText::new("此專精無需額外資源門檻，直接按下方按鈕即可同步 1~0 技能與 /eab 色塊。")
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                );
            }
            // 數值參數排成一列，選單與勾選各占一行
            let ints: Vec<&class_logic::Knob> = defn.knobs.iter().filter(|k| k.kind == "int").collect();
            if !ints.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for k in ints {
                        let mut v = self.cl.knobs.get(&k.key).and_then(Value::as_i64).unwrap_or(k.min_val);
                        let r = ui.label(RichText::new(&k.label).size(12.0));
                        if !k.hint.is_empty() {
                            r.on_hover_text(&k.hint);
                        }
                        if ui.add(egui::DragValue::new(&mut v).range(k.min_val..=k.max_val)).changed() {
                            self.cl.knobs.insert(k.key.clone(), json!(v));
                            knobs_changed = true;
                        }
                        if !k.unit.is_empty() {
                            ui.label(RichText::new(&k.unit).size(11.5).color(Palette::FG_MUTED));
                        }
                        ui.add_space(10.0);
                    }
                });
            }
            for k in defn.knobs.iter().filter(|k| k.kind != "int") {
                if k.kind == "choice" {
                    let cur = self.cl.knobs.get(&k.key).map(class_logic::py_str).unwrap_or_default();
                    let cur_label = k.choices.iter().find(|(v, _)| *v == cur).map(|(_, l)| l.clone()).unwrap_or(cur.clone());
                    let mut pick = cur.clone();
                    ui.horizontal_wrapped(|ui| {
                        let r = ui.label(RichText::new(format!("{}：", k.label)).size(12.0));
                        if !k.hint.is_empty() {
                            r.on_hover_text(&k.hint);
                        }
                        egui::ComboBox::from_id_salt(format!("cl_knob_{}", k.key))
                            .selected_text(cur_label)
                            .width(320.0)
                            .show_ui(ui, |ui| {
                                for (v, l) in &k.choices {
                                    ui.selectable_value(&mut pick, v.clone(), l);
                                }
                            });
                    });
                    if pick != cur {
                        self.cl.knobs.insert(k.key.clone(), json!(pick));
                        knobs_changed = true;
                    }
                } else {
                    let mut b = class_logic::truthy(self.cl.knobs.get(&k.key));
                    let r = ui.checkbox(&mut b, RichText::new(&k.label).size(12.0));
                    let changed = r.changed();
                    if !k.hint.is_empty() {
                        r.on_hover_text(&k.hint);
                    }
                    if changed {
                        self.cl.knobs.insert(k.key.clone(), json!(b));
                        knobs_changed = true;
                    }
                }
            }
            if defn.show_hunter_barbed || defn.show_hunter_mark {
                ui.label(
                    RichText::new("獵人的鋒銳射擊節奏與獵人印記偵測，請在節點與印記相關設定調整。")
                        .size(11.0)
                        .color(Palette::FG_MUTED),
                );
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let running = self.vision.is_running();
                let btn = egui::Button::new(
                    RichText::new("🔄 套用本專精循環並同步遊戲 /eab 色塊").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                let r = ui.add_enabled(!running, btn);
                if running {
                    r.on_disabled_hover_text("請先停止視覺監控");
                } else if r.clicked() {
                    apply = true;
                }
            });
            let status = if self.cl.status.is_empty() {
                "按下後會自動設定已解鎖輸出鍵並寫入遊戲 /eab 色塊規則，遊戲會跳出重新載入確認，按下即生效。"
            } else {
                self.cl.status.as_str()
            };
            ui.label(RichText::new(status).size(11.5).color(Palette::CYAN));

            egui::CollapsingHeader::new(RichText::new("預覽快捷列擺位（1~0、Shift+1~0）").size(12.0))
                .id_salt("cl_plan_preview")
                .show(ui, |ui| {
                    egui::Grid::new("cl_plan_grid").striped(true).num_columns(4).show(ui, |ui| {
                        for h in ["鍵", "分區", "技能／巨集", "解鎖"] {
                            ui.label(RichText::new(h).size(11.5).color(Palette::FG_MUTED));
                        }
                        ui.end_row();
                        for item in &self.cl.plan {
                            let key = class_logic::py_str(item.get("key").unwrap_or(&Value::Null));
                            let shown = match key.strip_prefix('S') {
                                Some(d) => format!("Shift+{d}"),
                                None => key.clone(),
                            };
                            let unlock = item.get("unlock_level").and_then(Value::as_i64).unwrap_or(1);
                            let locked = unlock > lv;
                            let name = class_logic::py_str(item.get("name").unwrap_or(&Value::Null));
                            let macro_tag = if class_logic::truthy(item.get("macroName")) { "（巨集）" } else { "" };
                            let color = if locked { Palette::FG_DISABLED } else { Palette::FG };
                            ui.label(RichText::new(shown).size(11.5).color(color));
                            ui.label(
                                RichText::new(zone_label(&class_logic::py_str(item.get("zone").unwrap_or(&Value::Null))))
                                    .size(11.5)
                                    .color(Palette::FG_MUTED),
                            );
                            ui.label(RichText::new(format!("{name}{macro_tag}")).size(11.5).color(color));
                            ui.label(RichText::new(format!("Lv.{unlock}")).size(11.5).color(color));
                            ui.end_row();
                        }
                    });
                });
            if let Some(guide) = data.rotation_guide(&cid, &sid) {
                egui::CollapsingHeader::new(RichText::new("循環說明（Icy Veins 12.1.7）").size(12.0))
                    .id_salt("cl_rotation_guide")
                    .show(ui, |ui| {
                        for (k, title) in [("talents", "天賦"), ("rotation", "單體"), ("aoe", "群怪")] {
                            if let Some(t) = guide.get(k) {
                                ui.label(RichText::new(format!("{title}：{t}")).size(11.5).color(Palette::FG));
                            }
                        }
                        for (key, role, skill) in data.healer_keys(&cid, &sid) {
                            ui.label(RichText::new(format!("鍵 {key}｜{role}：{skill}")).size(11.5).color(Palette::FG_MUTED));
                        }
                    });
            }
        });
        if grab_level {
            match self.read_game_character() {
                Some(snap) if snap.class_id == cid => {
                    self.cl_set_level(snap.logic_level());
                    self.cl.status = format!("已從遊戲讀到【{}】Lv.{}（來源：{}）", snap.player_name, snap.level,
                        if snap.source == "live_strip" { "即時身分色條" } else { "SavedVariables，需 /reload 才會更新" });
                    return;
                }
                Some(snap) => {
                    self.cl.status = format!(
                        "遊戲目前的角色是【{}】{}，和這個 Profile 的職業（{}）不同，等級沒有改。",
                        snap.player_name, crate::zh::class(&snap.class_id), crate::zh::class(&cid)
                    );
                }
                None => {
                    self.cl.status = "讀不到遊戲角色：請在遊戲內開啟 /eab 身分色條，或 /reload 讓插件存檔。".into();
                }
            }
        }
        if view_changed {
            self.cl_remember_level();
            if let Some(dir) = self.cl_python_dir() {
                if let Err(e) = class_logic::save_guide_state(&dir, &self.cl.version, self.cl.level) {
                    self.push_log(format!("[職業循環] {e}"));
                }
            }
            self.cl_refresh(false);
        } else if knobs_changed {
            self.cl_recompute_plan();
        }
        if apply {
            self.cl_apply();
        }
        if open_talents {
            self.tg_open();
        }
        if open_editor {
            self.sb_open_editor();
        }
        if open_wa {
            self.sb_open_wa();
        }
        if open_designer {
            self.bd_open();
        }
        ui.add_space(8.0);
        self.render_skill_calc_card(ui);
    }

    /// 技能計算建議的站樁順序；算不出來就沒有
    pub(crate) fn calc_order(&self, class_id: &str, spec_id: &str) -> Option<Vec<String>> {
        let st = &self.cl;
        let avg = self.calc_real_damage().filter(|_| st.calc_use_real);
        let r = skill_calc::recommend(st.ctx.as_ref()?, class_id, spec_id, "stationary", st.level, &st.version, skill_calc::DEFAULT_STAND_S, None, avg.as_ref());
        (r.order.len() > 1).then(|| skill_calc::priority_list(&r.order))
    }

    fn calc_recompute(&mut self) {
        let Some(sum) = self.active_profile_summary() else { return };
        let avg = self.calc_real_damage().filter(|_| self.cl.calc_use_real);
        let st = &mut self.cl;
        let Some(ctx) = st.ctx.as_ref() else { return };
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{:?}",
            sum.selected_class, sum.selected_spec, st.level, st.version, st.calc_scenario, st.calc_stand, avg
        );
        if key == st.calc_key {
            return;
        }
        let (c, s) = (sum.selected_class.as_str(), sum.selected_spec.as_str());
        let normal = skill_calc::recommend(ctx, c, s, &st.calc_scenario, st.level, &st.version, st.calc_stand, None, avg.as_ref());
        let elite = skill_calc::recommend(ctx, c, s, "elite", st.level, &st.version, st.calc_stand, None, avg.as_ref());
        st.calc_result = Some((normal, elite));
        st.calc_key = key;
    }

    /// 跨場分析算出的每鍵每次施放平均傷害（沒有分析或沒有對到鍵位時是 None）
    fn calc_real_damage(&self) -> Option<std::collections::BTreeMap<String, f64>> {
        self.opt_summary.as_ref().map(|s| s.avg_dmg_by_key.clone()).filter(|m| !m.is_empty())
    }

    fn calc_record_text(&self, class_id: &str, spec_id: &str) -> Option<String> {
        let rec = skill_calc::last_record(&self.cl_profile_json(), class_id, spec_id)?;
        let lv = rec.get("level").and_then(Value::as_i64).unwrap_or(0);
        let scen = rec.get("scenario").and_then(Value::as_str).unwrap_or("");
        let mut msg = format!(
            "上次套用：{}，Lv.{lv}，平常用「{}」。",
            rec.get("time").and_then(Value::as_str).unwrap_or(""),
            skill_calc::scenario_label(scen)
        );
        if lv != self.cl.level {
            msg += &format!("　⚠ 現在是 Lv.{}，等級變了（可能解鎖新技能），建議重新套用。", self.cl.level);
        }
        Some(msg)
    }

    fn calc_apply(&mut self, restore: bool) {
        if self.vision.is_running() {
            self.cl.calc_status = "請先停止視覺監控，再套用或還原技能順序。".into();
            return;
        }
        let (Some(sum), Some(cfg), Some(dir)) =
            (self.active_profile_summary(), self.loaded_config.source_path.clone(), self.cl_python_dir())
        else {
            self.cl.calc_status = "找不到 python/config.json。".into();
            return;
        };
        let ctx = class_logic::Ctx::load(Some(&dir));
        let profile = self.selected_profile.clone();
        let (c, s, lv, ver) = (sum.selected_class.clone(), sum.selected_spec.clone(), self.cl.level, self.cl.version.clone());
        let esp_ready = self.transport.is_open() && self.transport.output_mode() == OutputMode::Normal;
        let msg = if restore {
            match skill_calc::restore_last(&ctx, &cfg, &dir.join("backups"), &profile, &c, &s, lv, &ver) {
                Err(e) => format!("還原失敗：{e}"),
                Ok(pending_ok) => {
                    let asked = pending_ok && self.reload_prompter.request("技能計算：還原上一套", esp_ready, Instant::now()).is_ok();
                    format!("已還原上一套設定。{}", if asked { "切回遊戲會跳出重新載入確認。" } else { "請在遊戲輸入 /reload。" })
                }
            }
        } else {
            let scen = self.cl.calc_scenario.clone();
            match skill_calc::apply_plan(&ctx, &cfg, &dir.join("backups"), &profile, &c, &s, lv, &scen, self.cl.calc_stand, &ver) {
                Err(e) => format!("套用失敗：{e}"),
                Ok(r) => {
                    let name = r.backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut m = format!("已套用「{}」順序（備份：{name}）。", skill_calc::scenario_label(&scen));
                    if let Some(e) = &r.pending_error {
                        m += &format!("遊戲端沒有同步：{e}");
                    } else if r.pending_ok
                        && self.reload_prompter.request(&format!("技能計算套用（{}）", skill_calc::scenario_label(&scen)), esp_ready, Instant::now()).is_ok()
                    {
                        m += "切回遊戲會跳出「重新載入」確認，按下就生效。";
                    } else {
                        m += "請在遊戲輸入 /reload 讓快捷列與色塊條件生效。";
                    }
                    if !r.boss_enabled {
                        m += "（王／精英順序已存好，但「高血量／王自動切順位」沒有啟用，需要時在「防打斷與王戰」設定勾選。）";
                    }
                    m
                }
            }
        };
        self.cl.ctx = Some(ctx);
        self.reload_config();
        self.refresh_eab_summary();
        self.push_log(format!("[技能計算] {msg}"));
        self.cl.calc_status = msg;
        self.cl.calc_key.clear();
        self.cl_refresh(true);
    }

    /// 第一次使用時依上次套用紀錄帶入情境與站樁秒數
    fn calc_ensure_defaults(&mut self, class_id: &str, spec_id: &str) {
        if !self.cl.calc_scenario.is_empty() {
            return;
        }
        let rec = skill_calc::last_record(&self.cl_profile_json(), class_id, spec_id);
        let scen = rec
            .as_ref()
            .and_then(|r| r.get("scenario").and_then(Value::as_str))
            .filter(|s| skill_calc::NORMAL_CHOICES.contains(s))
            .unwrap_or("stationary");
        self.cl.calc_scenario = scen.to_owned();
        self.cl.calc_stand = rec
            .and_then(|r| r.get("stand_s").and_then(Value::as_f64))
            .filter(|v| *v > 0.0)
            .unwrap_or(skill_calc::DEFAULT_STAND_S);
    }

    /// 手機技能頁：目前專精的技能計算結果
    pub(crate) fn calc_phone_payload(&mut self) -> Value {
        let Some(sum) = self.active_profile_summary() else {
            return json!({ "cmd": "calc", "ok": false });
        };
        self.cl_refresh(false);
        self.calc_ensure_defaults(&sum.selected_class, &sum.selected_spec);
        self.calc_recompute();
        let record = self.calc_record_text(&sum.selected_class, &sum.selected_spec);
        let has_real = self.calc_real_damage().is_some();
        let st = &self.cl;
        let name_of = |r: &skill_calc::Recommendation, k: &String| {
            r.row(k).map(|x| format!("{} {}", k, x.name)).unwrap_or_else(|| k.clone())
        };
        let (rows, normal, elite, desc, changes) = match &st.calc_result {
            Some((n, e)) => (
                skill_calc::value_table(n)
                    .into_iter()
                    .map(|r| {
                        json!([r.key, r.name, r.kind, r.cd, r.weight, (r.factor * 100.0).round(), r.value, r.note])
                    })
                    .collect::<Vec<_>>(),
                n.output_order().iter().map(|k| name_of(n, k)).collect::<Vec<_>>(),
                e.output_order().iter().map(|k| name_of(e, k)).collect::<Vec<_>>(),
                format!(
                    "【{}】{}",
                    skill_calc::scenario_label(&n.scenario),
                    skill_calc::scenario_desc(&n.scenario)
                ),
                n.changes.clone(),
            ),
            None => (Vec::new(), Vec::new(), Vec::new(), String::new(), Vec::new()),
        };
        let scens: Vec<Value> = skill_calc::NORMAL_CHOICES
            .iter()
            .map(|id| json!([id, skill_calc::scenario_label(id)]))
            .collect();
        json!({
            "cmd": "calc",
            "ok": true,
            "spec": crate::zh::class_spec(&sum.selected_class, &sum.selected_spec),
            "lv": st.level,
            "prio": crate::zh::priority(&sum.skill_priority),
            "scen": st.calc_scenario,
            "scens": scens,
            "stand": (st.calc_stand * 10.0).round() / 10.0,
            "real_ok": has_real,
            "real": st.calc_use_real && has_real,
            "rows": rows,
            "normal": normal,
            "elite": elite,
            "desc": desc,
            "changes": changes,
            "has_record": record.is_some(),
            "record": record.unwrap_or_default(),
            "status": st.calc_status,
            "vis": self.vision.is_running(),
        })
    }

    /// 手機遙控技能計算：情境、站樁秒數、實測校正、套用、還原
    pub(crate) fn calc_phone_cmd(&mut self, cmd: &str, arg: &str) -> String {
        match cmd {
            "calc_scen" => {
                if skill_calc::NORMAL_CHOICES.contains(&arg) {
                    self.cl.calc_scenario = arg.to_owned();
                    format!("平常情境：{}", skill_calc::scenario_label(arg))
                } else {
                    "未知的情境".to_owned()
                }
            }
            "calc_stand" => match arg.parse::<f64>() {
                Ok(v) if v.is_finite() => {
                    self.cl.calc_stand = v.clamp(0.5, 10.0);
                    format!("高機動站樁秒數：{:.1}", self.cl.calc_stand)
                }
                _ => "站樁秒數格式錯誤".to_owned(),
            },
            "calc_real" => {
                let on = arg == "1";
                if on && self.calc_real_damage().is_none() {
                    "先跑一次跨場分析（要有傷害結算）才能用實測傷害校正".to_owned()
                } else {
                    self.cl.calc_use_real = on;
                    format!("實測傷害校正已{}", if on { "開啟" } else { "關閉" })
                }
            }
            "calc_apply" | "calc_restore" => {
                self.calc_apply(cmd == "calc_restore");
                self.cl.calc_status.clone()
            }
            _ => String::new(),
        }
    }

    pub(crate) fn render_skill_calc_card(&mut self, ui: &mut egui::Ui) {
        let Some(sum) = self.active_profile_summary() else { return };
        self.calc_ensure_defaults(&sum.selected_class, &sum.selected_spec);
        let record = self.calc_record_text(&sum.selected_class, &sum.selected_spec);
        let mut do_apply = false;
        let mut do_restore = false;
        card_frame().show(ui, |ui| {
            egui::CollapsingHeader::new(RichText::new("📊 技能計算／一鍵套用最佳順序").size(13.0).strong().color(Palette::GOLD))
                .id_salt("skill_calc_card")
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("用遊戲資料估算每個技能的價值（施法時間、冷卻、傷害係數），算出不同情境的建議順序。這是估算：套用後用戰鬥報告的「和上一場比較」確認有沒有變好，覺得不好按「還原上一套」。")
                            .size(11.5)
                            .color(Palette::FG_MUTED),
                    );
                    ui.label(
                        RichText::new(record.clone().unwrap_or_else(|| "這個專精還沒套用過計算結果。".into()))
                            .size(11.5)
                            .color(Palette::GOLD),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("平常（打小怪）用：").size(12.0));
                        egui::ComboBox::from_id_salt("calc_scenario")
                            .selected_text(skill_calc::scenario_label(&self.cl.calc_scenario))
                            .show_ui(ui, |ui| {
                                for s in skill_calc::NORMAL_CHOICES {
                                    ui.selectable_value(&mut self.cl.calc_scenario, s.to_owned(), skill_calc::scenario_label(s));
                                }
                            });
                        ui.label(RichText::new("高機動時平均能站").size(12.0));
                        ui.add(egui::DragValue::new(&mut self.cl.calc_stand).range(0.5..=10.0).speed(0.1).fixed_decimals(1));
                        ui.label(RichText::new("秒就要移動｜王／精英（王色塊亮）用：精英／王長戰").size(12.0));
                    });
                    let has_real = self.calc_real_damage().is_some();
                    ui.add_enabled(has_real, egui::Checkbox::new(&mut self.cl.calc_use_real, "用實測傷害校正權重"))
                        .on_hover_text("取「戰鬥報告 → 跨場分析」算出的每次施放平均傷害取代遊戲資料係數；要先按過跨場分析、且有傷害結算才可勾選。")
                        .on_disabled_hover_text("先到戰鬥報告按「跨場分析」，有傷害結算後才能用。");
                    self.calc_recompute();
                    if let Some((normal, elite)) = &self.cl.calc_result {
                        egui::Grid::new("calc_grid").striped(true).num_columns(8).show(ui, |ui| {
                            for h in ["鍵", "技能", "施法", "冷卻", "權重", "打得完", "期望值", "備註"] {
                                ui.label(RichText::new(h).size(11.5).color(Palette::FG_MUTED));
                            }
                            ui.end_row();
                            for r in skill_calc::value_table(normal) {
                                ui.label(RichText::new(&r.key).size(11.5));
                                ui.label(RichText::new(&r.name).size(11.5));
                                ui.label(RichText::new(&r.kind).size(11.5));
                                ui.label(RichText::new(&r.cd).size(11.5));
                                ui.label(RichText::new(format!("{}", r.weight)).size(11.5));
                                ui.label(RichText::new(format!("{:.0}%", r.factor * 100.0)).size(11.5));
                                ui.label(RichText::new(format!("{}", r.value)).size(11.5));
                                ui.label(RichText::new(&r.note).size(11.0).color(Palette::FG_MUTED));
                                ui.end_row();
                            }
                        });
                        ui.label(
                            RichText::new(format!(
                                "平常順序：{}　｜　王／精英：{}",
                                normal.output_order().join(" → "),
                                elite.output_order().join(" → ")
                            ))
                            .size(12.5)
                            .strong(),
                        );
                        ui.label(
                            RichText::new(format!("【{}】{}", skill_calc::scenario_label(&normal.scenario), skill_calc::scenario_desc(&normal.scenario)))
                                .size(11.5),
                        );
                        for line in &normal.changes {
                            ui.label(RichText::new(format!("・{line}")).size(11.5));
                        }
                        ui.label(RichText::new("・讀條／引導技一律加上「移動中不放」（觸發瞬發時照放），套用時一起寫進遊戲色塊條件。").size(11.5).color(Palette::FG_MUTED));
                        ui.label(RichText::new("・權重來自遊戲資料的傷害係數（不含天賦加成），「估算權重」表示資料裡找不到、先當作 1。").size(11.5).color(Palette::FG_MUTED));
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let apply_label = if self.cl.calc_apply_armed { "⚠ 再按一次確認套用（會先備份）" } else { "⚡ 一鍵套用（設定＋遊戲快捷列）" };
                        if ui.add(egui::Button::new(RichText::new(apply_label).strong().color(Color32::WHITE)).fill(Palette::ACCENT)).clicked() {
                            if self.cl.calc_apply_armed {
                                do_apply = true;
                            }
                            self.cl.calc_apply_armed = !self.cl.calc_apply_armed;
                            self.cl.calc_restore_armed = false;
                        }
                        let restore_label = if self.cl.calc_restore_armed { "⚠ 再按一次確認還原" } else { "↩ 還原上一套" };
                        if ui.add_enabled(record.is_some(), egui::Button::new(restore_label)).clicked() {
                            if self.cl.calc_restore_armed {
                                do_restore = true;
                            }
                            self.cl.calc_restore_armed = !self.cl.calc_restore_armed;
                            self.cl.calc_apply_armed = false;
                        }
                    });
                    if self.cl.calc_apply_armed {
                        ui.label(RichText::new("會先自動備份目前設定，再改技能順序（平常／王戰），讀條技加「移動中不放」並同步遊戲快捷列與色塊條件。").size(11.0).color(Palette::GOLD));
                    }
                    if !self.cl.calc_status.is_empty() {
                        ui.label(RichText::new(&self.cl.calc_status).size(11.5).color(Palette::GREEN));
                    }
                });
        });
        if do_apply || do_restore {
            self.cl.calc_apply_armed = false;
            self.cl.calc_restore_armed = false;
            self.calc_apply(do_restore);
        }
    }
}
