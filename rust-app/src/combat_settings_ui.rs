//! 「進階安全與戰術參數」補完區塊（移植 Python `profile_ui.py` 中 Rust 還沒有的欄位與按鈕）：
//! 開戰模式、1~0 技能順序、王戰順位／驅散色塊與測試、獵人印記原生圖示偵測、完整 AoE 群怪設定、
//! 小隊隊友鍵／群補人數／專精建議／F8 框選 ROI／掃描測試、鋒銳射擊節奏、節點表編輯、抓取遊戲人物。
//! 純邏輯在 `combat_settings.rs`。

use crate::combat_settings as cs;
use crate::theme::{pill_choice, Palette};
use crate::ControllerApp;
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 「測試」按鈕延遲擷取秒數（Python 是隱藏視窗 250ms；Rust 給時間切回遊戲）
const TEST_DELAY_SECS: u64 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoiTarget {
    Party,
    MarkIcon,
}

/// 區塊狀態（存在 `ControllerApp.cs`）
#[derive(Default)]
pub struct CombatSettingsUiState {
    /// 草稿重新同步後要重填文字欄
    pub dirty: bool,
    slots: [String; 10],
    boss_prio: String,
    boss_rgb: String,
    dispel_rgb: String,
    aoe_prio: String,
    target_keys: String,
    errors: BTreeMap<&'static str, String>,
    barbed_mode: String,
    barbed_skill: String,
    nodes: Vec<cs::NodeRow>,
    nodes_only_enabled: bool,
    nodes_advanced: bool,
    guide: Option<(&'static str, String)>,
    test_rx: Option<mpsc::Receiver<(&'static str, Result<(String, bool), String>)>>,
    test_hint: String,
    roi_pick: Option<RoiTarget>,
    roi_first: Option<(i32, i32)>,
    hint: String,
    /// AoE 浮層解鎖拖曳中（解鎖時不穿透滑鼠）
    overlay_unlocked: bool,
}

impl CombatSettingsUiState {
    pub fn new() -> Self {
        Self { dirty: true, ..Default::default() }
    }
}

fn rgb_text(r: u8, g: u8, b: u8) -> String {
    format!("{},{},{}", r, g, b)
}

fn avg_rgb(px: &[(u8, u8, u8)]) -> (u8, u8, u8) {
    if px.is_empty() {
        return (0, 0, 0);
    }
    let n = px.len() as u32;
    let s = px.iter().fold((0u32, 0u32, 0u32), |a, p| (a.0 + p.0 as u32, a.1 + p.1 as u32, a.2 + p.2 as u32));
    ((s.0 / n) as u8, (s.1 / n) as u8, (s.2 / n) as u8)
}

fn combat_mode_label(m: &str) -> &str {
    match m {
        "manual_first_hit" => "手動第一下",
        _ => "自動開戰",
    }
}

fn mark_mode_label(m: &str) -> &str {
    match m {
        "pre_combat" => "A－開戰前印記",
        "post_combat" => "B－開戰後印記",
        _ => "關閉",
    }
}

fn mark_detect_label(m: &str) -> &str {
    match m {
        "debuff_icon" => "僅原生目標圖示(免WA)",
        "wa_node" => "僅 WA 綠方塊",
        _ => "WA＋原生目標圖示(雙保險)",
    }
}

fn err_label(ui: &mut egui::Ui, errors: &BTreeMap<&'static str, String>, key: &str) {
    if let Some(e) = errors.get(key) {
        ui.label(RichText::new(format!("⚠ {}", e)).size(11.5).color(Palette::RED));
    }
}

impl ControllerApp {
    /// 設定檔整份 JSON（節點表、鋒銳射擊模式等不在 ProfileSummary 的欄位）
    fn cs_root(&self) -> Option<Value> {
        self.loaded_config
            .source_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
    }

    fn cs_reload_buffers(&mut self) {
        let d = &self.settings_draft;
        let st = &mut self.cs;
        st.dirty = false;
        st.errors.clear();
        st.slots = cs::slots_from_priority(d.skill_priority.as_deref().unwrap_or(&[]));
        st.boss_prio = cs::format_skill_priority(&d.boss_priority.skill_priority);
        st.boss_rgb = rgb_text(d.boss_priority.r, d.boss_priority.g, d.boss_priority.b);
        st.dispel_rgb = rgb_text(d.dispel_guard.r, d.dispel_guard.g, d.dispel_guard.b);
        st.aoe_prio = d.aoe_mode.as_ref().map(|a| cs::format_aoe_priority(&a.skill_priority)).unwrap_or_default();
        st.target_keys = cs::format_healer_keys(&d.party_scanner.target_keys);
        let root = self.cs_root();
        let profile = self.settings_draft_profile.clone();
        let spec = root.as_ref().and_then(|r| {
            let p = &r["profiles"][profile.as_str()];
            let c = p["selected_class"].as_str()?;
            let s = p["selected_spec"].as_str()?;
            Some(p["classes"][c]["specs"][s].clone())
        });
        let st = &mut self.cs;
        st.barbed_mode = spec
            .as_ref()
            .and_then(|s| s["barbed_shot_mode"].as_str())
            .unwrap_or("full_2_charges")
            .to_owned();
        st.barbed_skill = spec.as_ref().and_then(|s| s["barbed_shot_skill"].as_str()).unwrap_or("Skill_3").to_owned();
        st.nodes = root.as_ref().map(|r| cs::load_node_rows(r, &profile)).unwrap_or_default();
    }

    /// 文字欄 → 草稿；解析失敗時保留舊值並記錄錯誤（存檔前會擋下）
    fn cs_apply_buffers(&mut self) {
        let st = &mut self.cs;
        let d = &mut self.settings_draft;
        st.errors.clear();
        match cs::priority_from_slots(&st.slots) {
            Ok(v) => d.skill_priority = Some(v),
            Err(e) => {
                st.errors.insert("slots", e);
            }
        }
        match cs::parse_skill_priority(&st.boss_prio) {
            Ok(v) => d.boss_priority.skill_priority = v,
            Err(e) => {
                st.errors.insert("boss_prio", e);
            }
        }
        match cs::parse_rgb(&st.boss_rgb, "255,0,255") {
            Ok((r, g, b)) => (d.boss_priority.r, d.boss_priority.g, d.boss_priority.b) = (r, g, b),
            Err(e) => {
                st.errors.insert("boss_rgb", e);
            }
        }
        match cs::parse_rgb(&st.dispel_rgb, "0,255,255") {
            Ok((r, g, b)) => (d.dispel_guard.r, d.dispel_guard.g, d.dispel_guard.b) = (r, g, b),
            Err(e) => {
                st.errors.insert("dispel_rgb", e);
            }
        }
        if let Some(a) = d.aoe_mode.as_mut() {
            match cs::parse_aoe_priority(&st.aoe_prio) {
                Ok(v) => a.skill_priority = v,
                Err(e) => {
                    st.errors.insert("aoe_prio", e);
                }
            }
            let mut probe = a.clone();
            probe.ooc_exit_delay_ms = d.aoe_ooc_exit_delay_ms.unwrap_or(probe.ooc_exit_delay_ms);
            if let Err(e) = cs::validate_aoe(&mut probe) {
                st.errors.insert("aoe", e);
            }
        }
        match cs::parse_healer_keys(&st.target_keys, d.party_scanner.slots.max(1), "f1,f2,f3,f4,f5") {
            Ok(v) => d.party_scanner.target_keys = v,
            Err(e) => {
                st.errors.insert("target_keys", e);
            }
        }
    }

    /// 主存檔按鈕呼叫：有未通過的欄位就不存
    pub(crate) fn cs_first_error(&self) -> Option<String> {
        self.cs.errors.values().next().cloned()
    }

    /// F8 抓點交給框選 ROI 時回傳 true（不再當一般採色處理）
    pub(crate) fn cs_on_f8(&mut self, x: i32, y: i32) -> bool {
        let Some(target) = self.cs.roi_pick else { return false };
        let Some(first) = self.cs.roi_first else {
            self.cs.roi_first = Some((x, y));
            self.cs.hint = format!("📐 第 1 角 ({}, {}) 已記下，移到對角再按一次 F8", x, y);
            return true;
        };
        self.cs.roi_pick = None;
        self.cs.roi_first = None;
        let roi = cs::roi_from_corners(first, (x, y)).and_then(|r| match target {
            RoiTarget::Party => crate::party_healer::parse_roi(&r).map(|_| r),
            RoiTarget::MarkIcon => crate::mark_icon::format_icon_roi(&r),
        });
        match roi {
            Ok(roi) => match target {
                RoiTarget::Party => {
                    self.settings_draft.party_scanner.roi = roi.clone();
                    self.settings_draft.party_scanner.roi_calibrated = true;
                    self.cs.hint = format!("📐 小隊血條 ROI={}（已標記校準，記得按下方存檔）", roi);
                }
                RoiTarget::MarkIcon => {
                    self.settings_draft.hunter_mark.hunter_mark_icon_roi = roi.clone();
                    self.cs.hint = format!("🎯 目標減益圖示區 ROI={}（記得按下方存檔）", roi);
                }
            },
            Err(e) => self.cs.hint = format!("📐 框選取消：{}", e),
        }
        self.push_log(format!("[框選 ROI] {}", self.cs.hint));
        true
    }

    fn cs_start_roi_pick(&mut self, target: RoiTarget) {
        if !self.f8_listener.is_running() {
            self.toggle_f8_capture();
        }
        self.cs.roi_pick = Some(target);
        self.cs.roi_first = None;
        self.cs.hint = "📐 切到遊戲，滑鼠移到框選區的一個角按 F8，再到對角按一次 F8".to_owned();
    }

    fn cs_spawn_test<F>(&mut self, ctx: &egui::Context, label: &'static str, job: F)
    where
        F: FnOnce() -> Result<(String, bool), String> + Send + 'static,
    {
        if self.cs.test_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(TEST_DELAY_SECS));
            let _ = tx.send((label, job()));
            ctx.request_repaint();
        });
        self.cs.test_rx = Some(rx);
        self.cs.test_hint = format!("⏳ {} 秒後擷取「{}」，請切到遊戲畫面…", TEST_DELAY_SECS, label);
    }

    fn cs_poll_test(&mut self) {
        let Some(rx) = &self.cs.test_rx else { return };
        let Ok((label, res)) = rx.try_recv() else { return };
        self.cs.test_rx = None;
        self.cs.test_hint = match res {
            Ok((msg, party_ok)) => {
                if party_ok {
                    self.settings_draft.party_scanner.roi_calibrated = true;
                }
                format!("{}：{}", label, msg)
            }
            Err(e) => format!("❌ {}測試失敗：{}", label, e),
        };
        self.push_log(format!("[測試] {}", self.cs.test_hint));
    }

    /// 透過 Profile 管理流程（備份＋原子寫回＋重載）修改設定檔
    fn cs_modify<F>(&mut self, f: F)
    where
        F: FnOnce(&mut serde_json::Map<String, Value>) -> Result<String, String>,
    {
        self.run_profile_admin(f);
        self.cs.hint = self.profile_admin_hint.clone();
        self.cs.dirty = true;
    }

    /// 只讀即時身分色條（遊戲畫面上看得到才讀得到）
    pub(crate) fn read_live_character(&self) -> Option<cs::CharacterSnapshot> {
        use crate::safety_guards::{decode_identity_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
        let cfg = self.active_profile_summary().map(|s| s.identity_guard)?;
        let row = crate::vision::capture_row_rgb(cfg.x, cfg.y, IDENTITY_CELLS as i32 * IDENTITY_CELL_W).ok()?;
        let cells: Vec<_> = (0..IDENTITY_CELLS)
            .map(|i| {
                row.get(i * IDENTITY_CELL_W as usize + IDENTITY_CELL_W as usize / 2)
                    .and_then(|&rgb| quantize_rgb(rgb, cfg.tolerance))
            })
            .collect();
        decode_identity_cells(&cells).and_then(|id| cs::snapshot_from_identity(&id))
    }

    /// 依遊戲人物切到同名設定檔。已有設定檔時只切換（UDP 連線中也可以）；
    /// 沒有時改走 `cs_sync_character` 建立（需先中斷 UDP）。
    /// `allow_saved`：讀不到即時色條時，是否改讀 SavedVariables（可能是上次 /reload 時的角色）。
    pub(crate) fn switch_to_game_character(&mut self, allow_saved: bool) -> Result<String, String> {
        let live = self.read_live_character();
        let from_live = live.is_some();
        let snap = if allow_saved { live.or_else(|| self.read_game_character()) } else { live }
            .ok_or("讀不到遊戲人物：請在遊戲內開啟 /eab 身分色條，並讓魔獸視窗在最前面")?;
        let name = snap.player_name.clone();
        if name.is_empty() {
            return Err("讀到的角色沒有名字，無法對應設定檔".to_owned());
        }
        let src = if from_live { "即時色條" } else { "遊戲存檔（上次 /reload）" };
        if name == self.selected_profile {
            return Ok(format!("目前已是「{}」的設定檔（{}）", name, src));
        }
        let exists = self.loaded_config.doc.as_ref().is_some_and(|d| d.profiles.contains_key(&name));
        if exists {
            if self.vision.snapshot().running {
                return Err("戰鬥循環執行中，請先停止再切換設定檔".to_owned());
            }
            self.switch_profile_from_cyd(&name);
            self.cyd_client.reset_throttle();
            return Ok(format!("已依遊戲角色切到「{}」（{}）", name, src));
        }
        self.cs_sync_character();
        Err(format!("沒有「{}」的設定檔：{}", name, self.cs.hint))
    }

    /// 每 5 秒讀一次即時身分色條；遊戲換角色且已有同名設定檔時自動切換（戰鬥／釣魚中不動）
    pub(crate) fn poll_auto_character(&mut self) {
        let now = Instant::now();
        if self.char_probe_at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(5)) {
            return;
        }
        self.char_probe_at = Some(now);
        if self.fishing_telemetry.armed {
            return;
        }
        let Some(snap) = self.read_live_character() else { return };
        if snap.player_name == self.selected_profile {
            self.cl_follow_game(&snap, false);
            return;
        }
        if snap.player_name.is_empty() || self.vision.snapshot().running {
            return;
        }
        let exists = self.loaded_config.doc.as_ref().is_some_and(|d| d.profiles.contains_key(&snap.player_name));
        if exists {
            let name = snap.player_name.clone();
            self.switch_profile_from_cyd(&name);
            self.cyd_client.reset_throttle();
            self.push_log(format!("[角色連動] 遊戲換成「{}」，已自動切換設定檔", name));
            self.cl_follow_game(&snap, false);
        }
    }

    /// 讀遊戲人物（唯讀）：先讀即時身分色條，失敗再讀 SavedVariables
    pub(crate) fn read_game_character(&self) -> Option<cs::CharacterSnapshot> {
        self.read_live_character().or_else(|| {
            let path = crate::eab_sync::find_saved_variables()?;
            let text = std::fs::read_to_string(path).ok()?;
            let db = crate::eab_sync::parse_saved_variables_lua(&text).ok()?;
            let inner = db.values().find_map(|v| v.as_table()).cloned().unwrap_or_default();
            cs::snapshot_from_saved_vars(&inner).or_else(|| cs::snapshot_from_saved_vars(&db))
        })
    }

    /// 👤 抓取遊戲人物：讀到後切 Profile、選職業專精，並同步技能頁等級
    pub(crate) fn cs_sync_character(&mut self) {
        let snap = self.read_game_character();
        let Some(snap) = snap else {
            self.cs.hint = "找不到遊戲人物：請在遊戲內開啟 /eab 身分色條，或 /reload 讓插件寫入 SavedVariables。".to_owned();
            return;
        };
        if snap.player_name.is_empty() {
            self.cs.hint = "讀到的角色沒有名字，無法對應 Profile。".to_owned();
            return;
        }
        let level = snap.logic_level();
        let s2 = snap.clone();
        let ok = self.run_profile_admin(move |root| cs::apply_character(root, &s2));
        self.cs.hint = self.profile_admin_hint.clone();
        if ok {
            self.cl_set_level(level);
        } else if snap.player_name == self.selected_profile {
            // 連線／戰鬥中不能寫 config.json，但等級只存在 guide_state.json，照樣同步
            self.cl_set_level(level);
            self.cs.hint = format!("已讀到【{}】Lv.{}，技能頁等級已更新；{}", snap.player_name, level, self.cs.hint);
        }
        self.cs.dirty = true;
    }

    /// 進階安全與戰術參數區塊內的補完欄位；放在主存檔按鈕上方
    pub(crate) fn render_combat_settings_extra(&mut self, ui: &mut egui::Ui) {
        if self.cs.dirty {
            self.cs_reload_buffers();
        }
        self.cs_poll_test();
        let Some(sum) = self.active_profile_summary() else { return };
        let ctx = ui.ctx().clone();
        let is_hunter = sum.selected_class == "hunter";

        // 分區 A：開戰模式與技能順序
        egui::CollapsingHeader::new(
            RichText::new("開戰模式與技能順序（1~0 順位／王戰順位／驅散色塊）").size(12.5).strong().color(Palette::FG),
        )
        .default_open(crate::ui_snapshot::expand_all())
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("開戰模式：");
                let cur = self.settings_draft.combat_mode.clone().unwrap_or_else(|| "auto".into());
                for m in ["auto", "manual_first_hit"] {
                    if pill_choice(ui, cur == m, combat_mode_label(m)).clicked() {
                        self.settings_draft.combat_mode = Some(m.to_owned());
                    }
                }
                if ui.button("👤 抓取遊戲人物").on_hover_text("讀遊戲即時身分色條（或 SavedVariables），切到同名 Profile 並選好職業專精與等級").clicked() {
                    self.cs_sync_character();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("技能順序 1~0：");
                for i in 0..10 {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.cs.slots[i]).desired_width(18.0).horizontal_align(egui::Align::Center));
                    if r.changed() {
                        self.cs.slots[i] = cs::sanitize_slot(&self.cs.slots[i]);
                    }
                }
                if ui.small_button("↺ 預設").on_hover_text("恢復 1,2,3,4,5,6,7,8,9,0").clicked() {
                    self.cs.slots = cs::slots_from_priority(&[]);
                }
            });
            err_label(ui, &self.cs.errors, "slots");
            ui.horizontal_wrapped(|ui| {
                ui.label("王戰順位：");
                ui.add(egui::TextEdit::singleline(&mut self.cs.boss_prio).desired_width(150.0).hint_text("如 3,1,2"));
                ui.label("RGB：");
                ui.add(egui::TextEdit::singleline(&mut self.cs.boss_rgb).desired_width(90.0));
                ui.label("容差：");
                ui.add(egui::DragValue::new(&mut self.settings_draft.boss_priority.tolerance).range(0..=255));
                if ui.button("🔬 測試").clicked() {
                    let mut cfg = self.settings_draft.boss_priority.clone();
                    cfg.enabled = true;
                    self.cs_spawn_test(&ctx, "高血量色塊", move || {
                        let px = crate::vision::capture_region_rgb(cfg.x, cfg.y, cfg.sample_size())?;
                        let hit = crate::combat_tactics::match_color_region(&px, (cfg.r, cfg.g, cfg.b), cfg.tolerance, cfg.match_ratio);
                        let a = avg_rgb(&px);
                        Ok((format!("{} RGB({},{},{})", if hit { "高血量/王(切順位)" } else { "一般怪(原順位)" }, a.0, a.1, a.2), false))
                    });
                }
                if ui.button("📖 WA 設定教學").clicked() {
                    self.cs.guide = Some(("WeakAuras 高血量 / 菁英色塊腳本", cs::WEAKAURAS_BOSS_GUIDE.to_owned()));
                }
            });
            err_label(ui, &self.cs.errors, "boss_prio");
            err_label(ui, &self.cs.errors, "boss_rgb");
            ui.horizontal_wrapped(|ui| {
                ui.label("驅散色塊 X:");
                ui.add(egui::DragValue::new(&mut self.settings_draft.dispel_guard.x).range(-100000..=100000));
                ui.label("Y:");
                ui.add(egui::DragValue::new(&mut self.settings_draft.dispel_guard.y).range(-100000..=100000));
                ui.label("RGB：");
                ui.add(egui::TextEdit::singleline(&mut self.cs.dispel_rgb).desired_width(90.0));
                if ui.button("🔬 測試").clicked() {
                    let cfg = self.settings_draft.dispel_guard.clone();
                    self.cs_spawn_test(&ctx, "驅散色塊", move || {
                        let px = crate::vision::capture_region_rgb(cfg.x, cfg.y, cfg.sample_size())?;
                        let hit = crate::combat_tactics::match_color_region(&px, (cfg.r, cfg.g, cfg.b), cfg.tolerance, cfg.match_ratio);
                        let a = avg_rgb(&px);
                        Ok((format!("{} RGB({},{},{})", if hit { "偵測到增益(優先驅散)" } else { "無增益(正常輸出)" }, a.0, a.1, a.2), false))
                    });
                }
            });
            ui.label(RichText::new(cs::class_dispel_hint(&sum.selected_class)).size(11.5).color(Palette::FG_MUTED));
            err_label(ui, &self.cs.errors, "dispel_rgb");
            ui.horizontal_wrapped(|ui| {
                if ui.button("🔬 測試施法條").clicked() {
                    let mut cfg = self.settings_draft.cast_guard.clone();
                    cfg.enabled = true;
                    self.cs_spawn_test(&ctx, "施法條", move || {
                        let px = crate::vision::capture_region_rgb(cfg.x, cfg.y, cfg.sample_size())?;
                        let obs = crate::safety_guards::evaluate_cast_guard(&px, &cfg);
                        let a = avg_rgb(&px);
                        let br = (a.0 as f32 + a.1 as f32 + a.2 as f32) / 3.0;
                        Ok((format!("{} 亮{:.0} ratio={:.2}", if obs.is_casting { "施法中(暫停)" } else { "未施法(放行)" }, br, obs.ratio), false))
                    });
                }
                ui.label(RichText::new("測試會在按下後延遲 3 秒擷取，方便切回遊戲").size(11.0).color(Palette::FG_MUTED));
            });
        });

        // 分區 B：獵人印記與鋒銳射擊（僅獵人）
        if is_hunter {
            egui::CollapsingHeader::new(RichText::new("獵人印記與鋒銳射擊節奏").size(12.5).strong().color(Palette::FG))
                .default_open(crate::ui_snapshot::expand_all())
                .show(ui, |ui| {
                    let hm = &mut self.settings_draft.hunter_mark;
                    ui.horizontal_wrapped(|ui| {
                        ui.label("印記模式：");
                        egui::ComboBox::from_id_salt("cs_mark_mode").selected_text(mark_mode_label(&hm.hunter_mark_mode)).show_ui(ui, |ui| {
                            for m in ["off", "pre_combat", "post_combat"] {
                                ui.selectable_value(&mut hm.hunter_mark_mode, m.to_owned(), mark_mode_label(m));
                            }
                        });
                        ui.label("偵測方式：");
                        egui::ComboBox::from_id_salt("cs_mark_detect")
                            .selected_text(mark_detect_label(&hm.hunter_mark_detect_mode))
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                for m in ["both", "debuff_icon", "wa_node"] {
                                    ui.selectable_value(&mut hm.hunter_mark_detect_mode, m.to_owned(), mark_detect_label(m));
                                }
                            });
                    });
                    let mut pick = false;
                    let mut test = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label("圖示區 ROI：");
                        ui.add(egui::TextEdit::singleline(&mut hm.hunter_mark_icon_roi).desired_width(130.0));
                        ui.label("圖示大小：");
                        ui.add(egui::DragValue::new(&mut hm.hunter_mark_icon_size).range(12..=96));
                        ui.label("門檻：");
                        ui.add(egui::DragValue::new(&mut hm.hunter_mark_icon_threshold).range(0.3..=0.99).speed(0.01));
                        pick = ui.button("📐 F8 框選").clicked();
                        test = ui.button("🔬 測試圖示偵測").clicked();
                    });
                    if pick {
                        self.cs_start_roi_pick(RoiTarget::MarkIcon);
                    }
                    if test {
                        let h = self.settings_draft.hunter_mark.clone();
                        self.cs_spawn_test(&ctx, "印記圖示", move || {
                            let det = crate::mark_icon::MarkIconDetector::new(&h.hunter_mark_icon_roi, h.hunter_mark_icon_size, h.hunter_mark_icon_threshold)?;
                            let (m, ms) = det.detect_screen()?;
                            Ok((format!("{}（ROI {}）", det.describe(&m, ms), det.roi_str()), false))
                        });
                    }
                    ui.separator();
                    let mut apply = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label("鋒銳射擊節奏：");
                        egui::ComboBox::from_id_salt("cs_barbed_mode")
                            .selected_text(cs::barbed_label(&self.cs.barbed_mode))
                            .width(260.0)
                            .show_ui(ui, |ui| {
                                for (k, v) in cs::BARBED_MODES {
                                    ui.selectable_value(&mut self.cs.barbed_mode, k.to_owned(), v);
                                }
                            });
                        ui.label("對應節點：");
                        egui::ComboBox::from_id_salt("cs_barbed_skill").selected_text(crate::zh::node(&self.cs.barbed_skill)).show_ui(ui, |ui| {
                            for s in crate::decision::SKILL_PRIORITY {
                                ui.selectable_value(&mut self.cs.barbed_skill, s.to_owned(), crate::zh::node(s));
                            }
                        });
                        apply = ui.button("套用節奏").on_hover_text("立即寫入設定檔（會先備份）；未存檔的上方欄位會被重新載入").clicked();
                    });
                    if apply {
                        let (prof, m, s) = (self.settings_draft_profile.clone(), self.cs.barbed_mode.clone(), self.cs.barbed_skill.clone());
                        self.cs_modify(move |root| cs::apply_barbed_preset(root, &prof, &m, &s));
                    }
                    ui.label(RichText::new(cs::boost_status(&sum.priority_boosts)).size(11.5).color(Palette::FG_MUTED));
                });
        }

        // 分區 C：AoE 群怪模式
        egui::CollapsingHeader::new(RichText::new("AoE 群怪模式（熱鍵／白名單／自動換目標／脫戰／自動判別）").size(12.5).strong().color(Palette::FG))
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                let Some(a) = self.settings_draft.aoe_mode.as_mut() else {
                    ui.label("目前沒有角色設定。");
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut a.enabled, "啟用 AoE 模式");
                    ui.label("切換熱鍵：");
                    ui.add(egui::TextEdit::singleline(&mut a.hotkey).desired_width(80.0).hint_text("如 Alt+Q"));
                    Self::render_hotkey_capture_btn(
                        ui,
                        &mut self.hotkey_capture_slot,
                        &mut self.hotkey_capture_hint,
                        "combat_aoe_hotkey",
                        &mut a.hotkey,
                    );
                    ui.label("白名單：");
                    ui.add(egui::TextEdit::singleline(&mut self.cs.aoe_prio).desired_width(150.0).hint_text("如 4,2,S1"));
                    ui.checkbox(&mut a.sound_enabled, "提示音");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut a.auto_tab, "目標死亡自動換目標");
                    ui.label("換目標鍵：");
                    ui.add(egui::TextEdit::singleline(&mut a.tab_key).desired_width(56.0));
                    ui.label("緩衝(ms):");
                    ui.add(egui::DragValue::new(&mut a.tab_delay_ms).range(50..=5000));
                    ui.label("重試(ms):");
                    ui.add(egui::DragValue::new(&mut a.tab_retry_ms).range(100..=5000));
                    ui.label("上限:");
                    ui.add(egui::DragValue::new(&mut a.tab_max_attempts).range(1..=10));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut a.auto_exit_on_ooc, "脫戰自動回單體");
                    ui.label("延遲(ms):");
                    let delay = self.settings_draft.aoe_ooc_exit_delay_ms.get_or_insert(a.ooc_exit_delay_ms);
                    ui.add(egui::DragValue::new(delay).range(200..=60000));
                    ui.checkbox(&mut a.overlay_enabled, "畫面大字提示");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut a.overlay_x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut a.overlay_y).range(-100000..=100000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut a.auto_detect, "自動判別群怪");
                    ui.label("敵人≥");
                    ui.add(egui::DragValue::new(&mut a.auto_min_enemies).range(2..=10));
                    ui.label("進入(ms):");
                    ui.add(egui::DragValue::new(&mut a.auto_enter_ms).range(0..=10000));
                    ui.label("退出(ms):");
                    ui.add(egui::DragValue::new(&mut a.auto_exit_ms).range(200..=60000));
                    let btn = if self.cs.overlay_unlocked { "🔒 鎖定浮層位置" } else { "📌 調整浮層位置" };
                    if ui.button(btn).on_hover_text("解鎖後拖曳藍色字標到顯眼處，再按鎖定恢復滑鼠穿透").clicked() {
                        self.cs.overlay_unlocked = !self.cs.overlay_unlocked;
                        self.cs.hint = if self.cs.overlay_unlocked {
                            "📌 AoE 提示浮層已解鎖：拖曳藍色字標到顯眼處，再按「鎖定浮層位置」。".to_owned()
                        } else {
                            "🔒 AoE 提示浮層已鎖定並恢復點擊穿透（座標記得按下方存檔）。".to_owned()
                        };
                    }
                    if ui.button("📖 安全換目標巨集").clicked() {
                        self.cs.guide = Some(("AoE 戰鬥安全換目標巨集", cs::aoe_macro_guide()));
                    }
                });
                err_label(ui, &self.cs.errors, "aoe_prio");
                err_label(ui, &self.cs.errors, "aoe");
            });

        // 分區 D：小隊補充欄位
        egui::CollapsingHeader::new(RichText::new("小隊掃描補充（隊友鍵／群補人數／專精建議／框選 ROI／掃描測試）").size(12.5).strong().color(Palette::FG))
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| {
                let data = crate::class_logic::data();
                let hint = data.party_support_hint(&sum.selected_class, &sum.selected_spec);
                if !hint.is_empty() {
                    ui.label(RichText::new(&hint).size(11.5).color(Palette::FG_MUTED));
                }
                let mut pick = false;
                let mut test = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("隊友 1~5 選取鍵：");
                    ui.add(egui::TextEdit::singleline(&mut self.cs.target_keys).desired_width(130.0).hint_text("f1,f2,f3,f4,f5"));
                    ui.label("群補人數≥");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.aoe_min_count).range(2..=5));
                    if ui.button("套用專精建議").on_hover_text("依目前專精推薦策略").clicked() {
                        self.settings_draft.party_support.strategy =
                            data.recommended_party_strategy(&sum.selected_class, &sum.selected_spec).to_owned();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let cal = if self.settings_draft.party_scanner.roi_calibrated { "✅ 已校準" } else { "⚠ 未校準" };
                    ui.label(format!("ROI：{}　{}", self.settings_draft.party_scanner.roi, cal));
                    pick = ui.button("📐 F8 框選血條區").clicked();
                    test = ui.button("🔬 掃描測試").clicked();
                });
                err_label(ui, &self.cs.errors, "target_keys");
                if pick {
                    self.cs_start_roi_pick(RoiTarget::Party);
                }
                if test {
                    let cfg = self.settings_draft.party_scanner.clone();
                    self.cs_spawn_test(&ctx, "小隊掃描", move || {
                        let (l, t, w, h) = crate::party_healer::parse_roi(&cfg.roi)?;
                        let bgra = crate::vision::capture_rect_bgra(l, t, w, h)?;
                        let slots = crate::party_healer::scan_party_bgra(&bgra, w as usize, h as usize, &cfg)?;
                        let ok = slots.iter().any(|s| s.state == crate::party_healer::PartySlotState::Ok);
                        Ok((crate::party_healer::format_party_status(&slots), ok))
                    });
                }
            });

        // 分區 E：節點表
        egui::CollapsingHeader::new(RichText::new("節點表（座標／門檻／延遲／色塊比對）").size(12.5).strong().color(Palette::FG))
            .default_open(crate::ui_snapshot::expand_all())
            .show(ui, |ui| self.cs_render_node_table(ui));

        if self.cs.roi_pick.is_some() {
            ui.label(RichText::new("📐 框選中：F8 抓第一角、再抓對角").size(12.0).color(Palette::GOLD));
        }
        for msg in [&self.cs.hint, &self.cs.test_hint] {
            if !msg.is_empty() {
                let col = if msg.starts_with('❌') || msg.starts_with("未修改") { Palette::RED } else { Palette::FG_MUTED };
                ui.label(RichText::new(msg.as_str()).size(12.0).color(col));
            }
        }

        if let Some((title, text)) = self.cs.guide.clone() {
            let mut open = true;
            egui::Window::new(title).open(&mut open).default_width(560.0).show(&ctx, |ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut text.as_str()).desired_width(f32::INFINITY).code_editor());
                });
                if ui.button("📋 複製全部").clicked() {
                    ui.ctx().copy_text(text.clone());
                }
            });
            if !open {
                self.cs.guide = None;
            }
        }

        self.cs_apply_buffers();
    }

    fn cs_render_node_table(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.cs.nodes_only_enabled, "只顯示已啟用");
            ui.checkbox(&mut self.cs.nodes_advanced, "進階欄位（RGB／容差／取樣）");
            if ui.button("↺ 重新讀取").clicked() {
                self.cs.dirty = true;
            }
        });
        if self.cs.nodes.is_empty() {
            ui.label("目前沒有節點資料。");
            return;
        }
        let adv = self.cs.nodes_advanced;
        egui::ScrollArea::horizontal().id_salt("cs_nodes_scroll").show(ui, |ui| {
            egui::Grid::new("cs_nodes_grid").striped(true).spacing([6.0, 3.0]).show(ui, |ui| {
                let mut heads = vec!["節點", "啟用", "X", "Y", "門檻", "最短(ms)", "最長(ms)", "模式"];
                if adv {
                    heads.extend(["R", "G", "B", "容差", "取樣", "比例"]);
                }
                for h in heads {
                    ui.label(RichText::new(h).strong().size(11.5));
                }
                ui.end_row();
                let only = self.cs.nodes_only_enabled;
                for (i, row) in self.cs.nodes.iter_mut().enumerate() {
                    if only && !row.enabled {
                        continue;
                    }
                    ui.label(crate::zh::node(&row.name)).on_hover_text(&row.name);
                    ui.checkbox(&mut row.enabled, "");
                    for f in [&mut row.x, &mut row.y, &mut row.threshold, &mut row.min_delay, &mut row.max_delay] {
                        ui.add(egui::TextEdit::singleline(f).desired_width(44.0));
                    }
                    egui::ComboBox::from_id_salt(("cs_node_mode", i)).selected_text(crate::zh::node_mode(&row.mode)).width(84.0).show_ui(ui, |ui| {
                        for m in ["brightness", "red", "color"] {
                            ui.selectable_value(&mut row.mode, m.to_owned(), crate::zh::node_mode(m));
                        }
                    });
                    if adv {
                        for f in [&mut row.r, &mut row.g, &mut row.b, &mut row.tolerance] {
                            ui.add(egui::TextEdit::singleline(f).desired_width(32.0));
                        }
                        egui::ComboBox::from_id_salt(("cs_node_sample", i)).selected_text(crate::zh::sample_mode(&row.sample_mode)).width(92.0).show_ui(ui, |ui| {
                            for m in ["single_pixel", "3x3", "5x5"] {
                                ui.selectable_value(&mut row.sample_mode, m.to_owned(), crate::zh::sample_mode(m));
                            }
                        });
                        ui.add(egui::TextEdit::singleline(&mut row.match_ratio).desired_width(36.0));
                    }
                    ui.end_row();
                }
            });
        });
        if ui.button("💾 儲存節點表").on_hover_text("閘門節點寫入職業共用、技能節點寫入目前專精；會先備份").clicked() {
            let (prof, rows) = (self.settings_draft_profile.clone(), self.cs.nodes.clone());
            match rows.iter().try_for_each(|r| cs::node_row_fields(r).map(|_| ())) {
                Ok(()) => self.cs_modify(move |root| cs::save_node_rows(root, &prof, &rows)),
                Err(e) => self.cs.hint = format!("❌ 節點表未儲存：{}", e),
            }
        }
    }

    /// 置頂 AoE 狀態字標（Python `AoeStatusOverlay`）：鎖定時滑鼠點擊穿透，解鎖時可拖曳
    pub(crate) fn render_aoe_overlay(&mut self, ctx: &egui::Context) {
        let Some(sum) = self.active_profile_summary() else { return };
        let a = self.settings_draft.aoe_mode.clone().unwrap_or(sum.aoe_mode);
        let unlocked = self.cs.overlay_unlocked;
        let running = self.vision.is_combat_running();
        if !unlocked && !(running && a.enabled && a.overlay_enabled && self.vision.is_aoe_active()) {
            return;
        }
        let t = self.vision.snapshot().tactics;
        let hk = &a.hotkey;
        let (text, bg, border) = if unlocked {
            ("📌 拖曳調整 AoE 提示位置（調整後請鎖定）".to_owned(), (0x1e, 0x3a, 0x8a), (0x38, 0xbd, 0xf8))
        } else if t.aoe_tab_exhausted {
            (format!("⚠ AOE 模式｜自動換目標達上限，請手動選怪（{} 切回）", hk), (0x99, 0x1b, 0x1b), (0xfb, 0xbf, 0x24))
        } else if t.aoe_tab_pending {
            (format!("🔄 AOE 模式｜自動換目標中 ({}/{})", t.aoe_tab_attempts, a.tab_max_attempts), (0xc2, 0x41, 0x0c), (0xfd, 0xba, 0x74))
        } else if a.auto_tab {
            (format!("🔥 AOE 模式 ON｜{} 切回單體｜換目標[{}]", hk, a.tab_key), (0x9a, 0x34, 0x12), (0xfb, 0x92, 0x3c))
        } else {
            (format!("🔥 AOE 模式 ON｜{} 切回單體", hk), (0x9a, 0x34, 0x12), (0xfb, 0x92, 0x3c))
        };
        let c = |(r, g, b): (u8, u8, u8)| egui::Color32::from_rgb(r, g, b);
        // 設定檔存實體像素（與 Python 相同）；egui 視窗位置用邏輯點
        let ppp = ctx.pixels_per_point().max(0.5);
        let width = text.chars().count() as f32 * 15.0 + 44.0;
        let x = if a.overlay_x < 0 {
            let screen_w = ctx.input(|i| i.viewport().monitor_size).map(|s| s.x).unwrap_or(1920.0 / ppp);
            ((screen_w - 340.0) / 2.0).max(20.0)
        } else {
            a.overlay_x as f32 / ppp
        };
        let y = a.overlay_y as f32 / ppp;
        let builder = egui::ViewportBuilder::default()
            .with_title("AoE 狀態")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_mouse_passthrough(!unlocked)
            .with_position([x, y])
            .with_inner_size([width, 40.0]);
        let mut moved: Option<(i32, i32)> = None;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("aoe_status_overlay"), builder, |octx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(c(bg)).stroke(egui::Stroke::new(2.0_f32, c(border))).inner_margin(egui::Margin::symmetric(12, 7)))
                .show(octx, |ui| {
                    let resp = ui
                        .add(egui::Label::new(RichText::new(&text).size(17.0).strong().color(egui::Color32::WHITE)).sense(egui::Sense::drag()))
                        .on_hover_cursor(if unlocked { egui::CursorIcon::Move } else { egui::CursorIcon::Default });
                    if unlocked && resp.drag_started() {
                        octx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    // Windows 拖曳視窗時放開滑鼠的事件不一定回得來，解鎖期間每幀直接讀視窗位置
                    if unlocked && !resp.dragged() {
                        if let Some(r) = octx.input(|i| i.viewport().outer_rect) {
                            moved = Some(((r.min.x * ppp).round() as i32, (r.min.y * ppp).round() as i32));
                        }
                    }
                });
        });
        if let Some((px, py)) = moved {
            if let Some(d) = self.settings_draft.aoe_mode.as_mut() {
                if (d.overlay_x, d.overlay_y) != (px, py) {
                    (d.overlay_x, d.overlay_y) = (px, py);
                    self.cs.hint = format!("📌 AoE 提示浮層座標 ({}, {})，按下方存檔即記住", px, py);
                }
            }
        }
    }
}
