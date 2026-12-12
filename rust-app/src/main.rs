//! ESP32 Controller — Rust 原生商業風主控台進入點（Phase 5 全分頁完成）。
//!
//! 目標：
//! - Phase 0：商業深色主題、繁體中文字型與 7 分頁左側導覽骨架。
//! - Phase 1：唯讀解析既有 `python/config.json` 與完整「版本資訊」分頁。
//! - Phase 2：有界非同步 UDP 傳輸層、Dry Run 安全鎖、韌體錯誤保護與「戰鬥主控台」基本控制。
//! - Phase 3：Windows DXGI 高速截圖（含 GDI 自動回退）、節點即時比對、F8 採色校準與 `avg_grab_ms` 效能監控。
//! - Phase 4：無 GIL 25ms 戰鬥決策核心、全域熱鍵（Delete / AoE）與 `/eab` SavedVariables 唯讀解析。
//! - Phase 5：自動釣魚（UAC）、硬體與進階（LCD/Wi-Fi/備份）、戰鬥報告（fight_*.jsonl）與生活專業全面補齊。

mod addon_sync;
mod audio_switcher;
mod brightness_cal;
mod class_presets;
mod combat_recorder;
mod combat_report;
mod combat_tactics;
mod config;
mod decision;
mod eab_sync;
mod firmware_replies;
mod fishing;
mod game_reload;
mod global_hotkeys;
mod hardware;
mod hotkey_f8;
mod lcd_sync;
mod party_healer;
mod profession;
mod safety_guards;
mod scene_modes;
mod theme;
mod transport;
mod version_info;
mod vision;
mod wow_combatlog;

use addon_sync::{find_installed_addon_dir, find_project_addon_dir, sync_addon_files};
use audio_switcher::{
    find_esp32_speaker, get_default_playback_id, label_for_id, list_active_playback_devices,
    set_default_playback_id, AudioDevice,
};
use brightness_cal::{compute_brightness_threshold, BrightnessCalResult};
use class_presets::{class_icon, spec_logic_summary};
use combat_recorder::CombatRecorder;
use combat_report::{
    analyze_fight_file, build_lcd_summary_items, format_report_text, list_fight_files,
    CombatReportSummary,
};
use config::{
    load_default_config, save_node_patches_safely, save_runtime_settings_safely, ColorNode,
    LoadedConfig, NodePatch, ProfileSummary, RuntimeSettingsPatch,
};
use eab_sync::{load_default_eab_summary, EabSyncSummary};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use firmware_replies::ReplyWatch;
use fishing::{
    cmd_fish_action, cmd_fish_config, cmd_fish_reset_stats, cmd_fish_status, cmd_fish_stop,
    FishingConfig, FishingTelemetry, FISHING_MACROS,
};
use game_reload::{ReloadPrompter, ReloadTickResult};
use global_hotkeys::{play_aoe_beep, GlobalHotkeyEvent, GlobalHotkeyManager};
use hardware::{
    backup_directory, cmd_lcd_test, cmd_wifi_set, create_safe_config_backup, list_backups,
    LanDiscoverer,
};
use hotkey_f8::{F8Event, F8HotkeyListener};
use lcd_sync::{
    combat_summary_commands, icon_bitmap, identity_commands, mismatch_commands, parse_hex_rgb,
    theme_to_udp_command, LCD_THEME_PRESETS,
};
use profession::{BatchCraftRunner, GatherMountRunner, PROFESSION_PRESETS};
use safety_guards::{class_key_zh, is_wow_foreground_now, HeartbeatState, IdentityState};
use scene_modes::{apply_scene_to_patch, find_scene, SCENE_MODES};
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use theme::{apply_dark_visuals, card_frame, install_cjk_fonts, Palette};
use transport::{OutputMode, TransportEvent, UdpTransport};
use version_info::{
    collect_all_versions, format_version_summary, VersionSnapshot, PYTHON_BASELINE,
    RUST_APP_VERSION,
};
use vision::{CombatConfig, VisionMonitor};
use wow_combatlog::{
    analyze_combatlog_file, build_lcd_items_from_combatlog, find_latest_combatlog_file,
    WowCombatLogSummary,
};

const MAX_LOG_LINES: usize = 120;

/// 七個主分頁列舉，與 Python 版側欄順序一致
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    Fishing,
    Profession,
    Skills,
    Settings,
    Reports,
    Versions,
}

impl Page {
    const ALL: [Page; 7] = [
        Page::Dashboard,
        Page::Fishing,
        Page::Profession,
        Page::Skills,
        Page::Settings,
        Page::Reports,
        Page::Versions,
    ];

    fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Page::Dashboard => ("[戰]", "戰鬥主控台", "ESP32 UDP 連線、設定檔預覽與即時通訊紀錄"),
            Page::Fishing => ("[釣]", "自動釣魚", "釣魚流程、音訊偵測與 UAC 監控"),
            Page::Profession => ("[工]", "生活專業", "採集、製作與專業輔助"),
            Page::Skills => ("[技]", "技能與採色", "職業專精、技能節點與螢幕採色校準"),
            Page::Settings => ("[設]", "硬體與進階", "ESP32 硬體、LCD、Wi-Fi 與備份還原"),
            Page::Reports => ("[報]", "戰鬥報告", "戰鬥紀錄分析與效率報表"),
            Page::Versions => ("[版]", "版本資訊", "Rust 主控台、ESP32 韌體與遊戲 UI 插件版本對照"),
        }
    }
}

/// 頂部與底部連線狀態列舉
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnState {
    Idle,
    Waiting,
    Connected,
}

struct ControllerApp {
    active_page: Page,
    conn_state: ConnState,
    transport: UdpTransport,
    reply_watch: ReplyWatch,
    vision: VisionMonitor,
    recorder: CombatRecorder,
    hotkeys: GlobalHotkeyManager,
    eab_summary: EabSyncSummary,
    f8_listener: F8HotkeyListener,
    f8_ready: bool,
    f8_selected_node: String,
    f8_last_sample: Option<(i32, i32, (u8, u8, u8))>,
    f8_status_hint: String,
    session_node_overrides: BTreeMap<String, ColorNode>,
    udp_host: String,
    udp_port_str: String,
    connected_host: String,
    last_ack_at: Option<Instant>,
    font_notice: String,
    loaded_config: LoadedConfig,
    selected_profile: String,
    versions: VersionSnapshot,
    version_hint: String,
    logs: VecDeque<String>,
    last_frame_ms: f32,
    // Phase 5：自動釣魚
    fishing_cfg: FishingConfig,
    fishing_telemetry: FishingTelemetry,
    fishing_hint: String,
    // Phase 5：硬體與進階
    lan_discoverer: LanDiscoverer,
    lcd_test_msg: String,
    wifi_ssid: String,
    wifi_password: String,
    hardware_hint: String,
    backup_files: Vec<PathBuf>,
    // Phase 5：戰鬥報告
    fight_files: Vec<PathBuf>,
    selected_fight_idx: usize,
    current_report: Option<CombatReportSummary>,
    report_hint: String,
    // Phase 5：生活專業
    prof_preset_idx: usize,
    prof_key: String,
    prof_count_str: String,
    prof_interval_str: String,
    prof_runner: BatchCraftRunner,
    prof_hint: String,
    // Phase 9：Mini HUD 懸浮小視窗與 ESP32 LCD 同步
    mini_hud_open: bool,
    mini_hud_expanded: bool,
    lcd_theme_idx: usize,
    lcd_last_identity_key: String,
    // Phase 11：圖形化安全防護／進階戰術／小隊補師參數編輯草稿
    settings_draft: RuntimeSettingsPatch,
    settings_draft_profile: String,
    settings_save_hint: String,
    // Phase 12：一鍵場景模式與魔獸前景守衛
    active_scene_id: String,
    require_wow_foreground: bool,
    // Phase 13：戰鬥結束自動推播結算至 ESP32 LCD
    auto_push_summary_lcd: bool,
    // Phase 14：一鍵採集＋自動上坐騎與 ST7789 預覽模式
    gather_mount_key: String,
    gather_cast_ms: u64,
    gather_runner: GatherMountRunner,
    lcd_preview_mode: u8, // 0=ST, 1=AOE, 2=PAUSED
    // Phase 15：釣魚音訊切換與遊戲安全重載排程
    audio_devices: Vec<AudioDevice>,
    audio_prev_default_id: Option<String>,
    audio_current_default_id: Option<String>,
    reload_prompter: ReloadPrompter,
    // Phase 16：WoWCombatLog 最新真實傷害戰報與 AoE 提示音開關
    wow_combatlog_report: Option<WowCombatLogSummary>,
    aoe_beep_enabled: bool,
    // Phase 17：亮度門檻自動校正與快速上手導覽彈窗
    cal_dark_rgb: Option<(u8, u8, u8)>,
    cal_bright_rgb: Option<(u8, u8, u8)>,
    cal_result: Option<BrightnessCalResult>,
    show_guide_modal: bool,
}

impl ControllerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_visuals(&cc.egui_ctx);
        let font_notice = match install_cjk_fonts(&cc.egui_ctx) {
            Ok(path) => format!("字型已載入：{}", path),
            Err(err) => format!("字型警告：{}", err),
        };
        let loaded_config = load_default_config();
        let initial_summary = loaded_config
            .doc
            .as_ref()
            .and_then(|d| d.summarize_profile(""));
        let selected_profile = initial_summary
            .as_ref()
            .map(|s| s.profile_name.clone())
            .unwrap_or_default();
        let udp_host = initial_summary
            .as_ref()
            .map(|s| s.udp_host.clone())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "192.168.31.118".to_owned());
        let udp_port_str = initial_summary
            .as_ref()
            .map(|s| s.udp_port.to_string())
            .unwrap_or_else(|| "8888".to_owned());

        let f8_selected_node = initial_summary
            .as_ref()
            .and_then(|s| s.active_nodes.first().map(|(n, _)| n.clone()))
            .unwrap_or_default();
        let initial_class = initial_summary
            .as_ref()
            .map(|s| s.selected_class.as_str())
            .unwrap_or("hunter");
        let initial_aoe_hotkey = initial_summary
            .as_ref()
            .map(|s| s.aoe_mode.hotkey.as_str())
            .unwrap_or("F7");

        let mut hotkeys = GlobalHotkeyManager::new();
        hotkeys.start(initial_aoe_hotkey);
        let eab_summary = load_default_eab_summary(initial_class);

        let mut logs = VecDeque::with_capacity(MAX_LOG_LINES);
        logs.push_back("主控台已啟動（預設 Dry Run 安全模式；實機測試請切換為 UDP 實機輸出）。".to_owned());

        let backup_files = list_backups();
        let fight_files = list_fight_files();
        let current_report = fight_files.first().map(|p| analyze_fight_file(p));

        let settings_draft = initial_summary
            .as_ref()
            .map(Self::draft_from_summary)
            .unwrap_or_else(Self::default_draft);
        let settings_draft_profile = selected_profile.clone();

        Self {
            active_page: Page::Dashboard,
            conn_state: ConnState::Idle,
            transport: UdpTransport::new(OutputMode::DryRun),
            reply_watch: ReplyWatch::new(15.0, 8),
            vision: VisionMonitor::new(),
            recorder: CombatRecorder::new(),
            hotkeys,
            eab_summary,
            f8_listener: F8HotkeyListener::new(),
            f8_ready: false,
            f8_selected_node,
            f8_last_sample: None,
            f8_status_hint: "選取節點後啟用 F8 採集，切到遊戲畫面將滑鼠移至目標色塊按 F8 即可抓點。".to_owned(),
            session_node_overrides: BTreeMap::new(),
            udp_host,
            udp_port_str,
            connected_host: String::new(),
            last_ack_at: None,
            font_notice,
            loaded_config,
            selected_profile,
            versions: collect_all_versions(),
            version_hint: String::new(),
            logs,
            last_frame_ms: 0.0,
            fishing_cfg: FishingConfig::default(),
            fishing_telemetry: FishingTelemetry::default(),
            fishing_hint: String::new(),
            lan_discoverer: LanDiscoverer::new(),
            lcd_test_msg: "ESP32 Rust OK".to_owned(),
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            hardware_hint: String::new(),
            backup_files,
            fight_files,
            selected_fight_idx: 0,
            current_report,
            report_hint: String::new(),
            prof_preset_idx: 0,
            prof_key: "0".to_owned(),
            prof_count_str: "20".to_owned(),
            prof_interval_str: PROFESSION_PRESETS[0].default_interval_ms.to_string(),
            prof_runner: BatchCraftRunner::new(),
            prof_hint: String::new(),
            mini_hud_open: false,
            mini_hud_expanded: true,
            lcd_theme_idx: 0,
            lcd_last_identity_key: String::new(),
            settings_draft,
            settings_draft_profile,
            settings_save_hint: String::new(),
            active_scene_id: String::new(),
            require_wow_foreground: false,
            auto_push_summary_lcd: true,
            gather_mount_key: String::new(),
            gather_cast_ms: 2400,
            gather_runner: GatherMountRunner::new(),
            lcd_preview_mode: 0,
            audio_devices: list_active_playback_devices(),
            audio_prev_default_id: None,
            audio_current_default_id: get_default_playback_id(),
            reload_prompter: ReloadPrompter::new(),
            wow_combatlog_report: None,
            aoe_beep_enabled: true,
            cal_dark_rgb: None,
            cal_bright_rgb: None,
            cal_result: None,
            show_guide_modal: false,
        }
    }

    fn default_draft() -> RuntimeSettingsPatch {
        RuntimeSettingsPatch {
            combat_mode: None,
            aoe_ooc_exit_delay_ms: None,
            heartbeat_guard: Default::default(),
            identity_guard: Default::default(),
            cast_guard: Default::default(),
            reflex_guard: Default::default(),
            dispel_guard: Default::default(),
            boss_priority: Default::default(),
            hunter_mark: Default::default(),
            party_scanner: Default::default(),
            party_support: Default::default(),
            profession_assist: Default::default(),
        }
    }

    fn draft_from_summary(s: &ProfileSummary) -> RuntimeSettingsPatch {
        RuntimeSettingsPatch {
            combat_mode: Some(s.combat_mode.clone()),
            aoe_ooc_exit_delay_ms: Some(s.aoe_mode.ooc_exit_delay_ms),
            heartbeat_guard: s.heartbeat_guard.clone(),
            identity_guard: s.identity_guard.clone(),
            cast_guard: s.cast_guard.clone(),
            reflex_guard: s.reflex_guard.clone(),
            dispel_guard: s.dispel_guard.clone(),
            boss_priority: s.boss_priority.clone(),
            hunter_mark: s.hunter_mark.clone(),
            party_scanner: s.party_scanner.clone(),
            party_support: s.party_support.clone(),
            profession_assist: s.profession_assist.clone(),
        }
    }

    /// 當使用者切換角色或重新載入設定檔時，將編輯器草稿同步為目前角色設定
    fn sync_settings_draft_from_active(&mut self) {
        if let Some(sum) = self.active_profile_summary() {
            self.settings_draft = Self::draft_from_summary(&sum);
            self.settings_draft_profile = sum.profile_name;
        }
    }

    /// 一鍵套用場景模式（單刷 / 5人副本 / 打木樁 / 自動釣魚），並無損存檔至 config.json
    fn apply_scene_mode(&mut self, scene_id: &str) {
        let Some(scene) = find_scene(scene_id) else {
            self.push_log(format!("[場景錯誤] 未知的場景模式：{}", scene_id));
            return;
        };
        self.active_scene_id = scene.id.to_owned();

        if scene.switch_to_fishing_tab {
            if self.vision.is_combat_running() {
                self.vision.stop();
                self.finish_combat_recording();
            }
            self.active_page = Page::Fishing;
            self.push_log(format!("🎯 已切換場景：【{}】— {}", scene.label, scene.description));
            return;
        }

        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }
        let class_id = self
            .active_profile_summary()
            .map(|s| s.selected_class)
            .unwrap_or_else(|| "hunter".to_owned());
        apply_scene_to_patch(scene, &class_id, &mut self.settings_draft);
        if let Some(aoe_en) = scene.aoe_enabled {
            self.vision.set_aoe_active(aoe_en);
        }

        if let (Some(cfg_path), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) {
            match save_runtime_settings_safely(
                &cfg_path,
                &bdir,
                &self.settings_draft_profile,
                &self.settings_draft,
            ) {
                Ok(_) => {
                    self.backup_files = list_backups();
                    self.reload_config();
                    self.push_log(format!(
                        "🎯 已切換場景：【{}】並完成無損存檔 — {}",
                        scene.label, scene.description
                    ));
                }
                Err(err) => {
                    self.push_log(format!(
                        "[場景存檔警告] 已套用至記憶體草稿，但寫入設定檔失敗：{}",
                        err
                    ));
                }
            }
        } else {
            self.push_log(format!(
                "🎯 已切換場景：【{}】（未找到 config.json，僅套用於目前草稿）",
                scene.label
            ));
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(msg.into());
    }

    fn sync_endpoint_from_profile(&mut self) {
        if self.transport.is_open() {
            return;
        }
        if let Some(sum) = self.active_profile_summary() {
            if !sum.udp_host.is_empty() {
                self.udp_host = sum.udp_host;
            }
            if sum.udp_port > 0 {
                self.udp_port_str = sum.udp_port.to_string();
            }
        }
    }

    fn reload_config(&mut self) {
        self.loaded_config = load_default_config();
        if let Some(doc) = &self.loaded_config.doc {
            if let Some(summary) = doc.summarize_profile(&self.selected_profile) {
                self.selected_profile = summary.profile_name;
            }
        }
        self.sync_endpoint_from_profile();
        self.sync_settings_draft_from_active();
        self.push_log("已重新載入 python/config.json。");
    }

    fn active_profile_summary(&self) -> Option<ProfileSummary> {
        self.loaded_config
            .doc
            .as_ref()
            .and_then(|doc| doc.summarize_profile(&self.selected_profile))
    }

    /// 取得套用「本次試測覆寫」後的啟用節點清單（絕不修改硬碟上的 config.json）
    fn effective_active_nodes(&self) -> Vec<(String, ColorNode)> {
        let Some(sum) = self.active_profile_summary() else {
            return Vec::new();
        };
        sum.active_nodes
            .into_iter()
            .map(|(name, node)| {
                let effective = self
                    .session_node_overrides
                    .get(&name)
                    .cloned()
                    .unwrap_or(node);
                (name, effective)
            })
            .collect()
    }

    fn start_vision_monitor(&mut self) {
        let nodes = self.effective_active_nodes();
        if nodes.is_empty() {
            self.push_log("[視覺引擎] 目前角色沒有啟用的節點可供擷取。");
            return;
        }
        match self.vision.start(nodes, 25) {
            Ok(()) => {}
            Err(err) => self.push_log(format!("[視覺錯誤] {}", err)),
        }
    }

    fn stop_vision_monitor(&mut self) {
        if self.vision.is_running() {
            self.vision.stop();
        }
    }

    fn finish_combat_recording(&mut self) {
        if let Some(path) = self.recorder.finish() {
            self.push_log(format!("[戰鬥紀錄] 已儲存：{}", path.display()));
            self.fight_files = list_fight_files();
            self.selected_fight_idx = 0;
            let analyzed = self.fight_files.first().map(|p| analyze_fight_file(p));
            if self.auto_push_summary_lcd && self.transport.is_open() {
                if let Some(rep) = &analyzed {
                    if rep.error.is_none() && rep.total_dispatches > 0 {
                        self.push_report_to_lcd(rep);
                    }
                }
            }
            self.current_report = analyzed;
        }
    }

    /// 將戰鬥報告結算（中文 4 格點陣＋全螢幕觸發）推播至 ESP32 LCD
    fn push_report_to_lcd(&mut self, rep: &CombatReportSummary) {
        let (zh_items, ascii_lines) = build_lcd_summary_items(rep);
        let cmds = combat_summary_commands(&zh_items, &ascii_lines, "戰鬥結算", 6000);
        for cmd in &cmds {
            if let Err(err) = self.transport.send_command(cmd, "LCD 戰鬥結算") {
                self.report_hint = format!("推播 LCD 結算失敗：{}", err);
                self.push_log(format!("[LCD 結算錯誤] {}", err));
                return;
            }
        }
        self.report_hint = format!(
            "已推播戰鬥結算至 ESP32 LCD（{} 筆指令）。",
            cmds.len()
        );
        self.push_log(format!("[LCD 結算] {}", self.report_hint));
    }

    fn toggle_combat_loop(&mut self) {
        if self.vision.is_combat_running() {
            self.vision.stop();
            self.finish_combat_recording();
            self.push_log("[戰鬥循環] 已停止戰鬥決策監控。");
            return;
        }
        if self.transport.output_mode() == OutputMode::Normal && !self.transport.is_open() {
            self.push_log("[阻擋] 實機輸出模式請先按「初始化 UDP」連線後，再啟動戰鬥循環！");
            return;
        }
        let Some(sum) = self.active_profile_summary() else {
            self.push_log("[戰鬥錯誤] 尚未載入有效的角色設定檔。");
            return;
        };
        let nodes = self.effective_active_nodes();
        if nodes.is_empty() {
            self.push_log("[戰鬥錯誤] 目前角色沒有已啟用的採色節點。");
            return;
        }
        let class_for_rec = sum.selected_class.clone();
        let spec_for_rec = sum.selected_spec.clone();
        let combat_cfg = CombatConfig {
            combat_mode: sum.combat_mode,
            selected_class: sum.selected_class.clone(),
            selected_spec: sum.selected_spec.clone(),
            skill_priority: sum.skill_priority,
            aoe_mode: sum.aoe_mode,
            heartbeat_guard: sum.heartbeat_guard,
            identity_guard: sum.identity_guard,
            cast_guard: sum.cast_guard,
            reflex_guard: sum.reflex_guard,
            dispel_guard: sum.dispel_guard,
            boss_priority: sum.boss_priority,
            priority_boosts: sum.priority_boosts,
            hunter_mark: sum.hunter_mark,
            party_scanner: sum.party_scanner,
            party_support: sum.party_support,
            profession_assist: sum.profession_assist,
            require_wow_foreground: self.require_wow_foreground,
        };
        match self.vision.start_combat(nodes, 25, combat_cfg) {
            Ok(()) => {
                let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                match self
                    .recorder
                    .start_default(&class_for_rec, &spec_for_rec, is_dry)
                {
                    Ok(rec_path) => {
                        self.push_log(format!("[戰鬥紀錄] 開始寫入：{}", rec_path.display()));
                    }
                    Err(e) => {
                        self.push_log(format!("[戰鬥紀錄警告] 無法建立紀錄檔（不影響戰鬥）：{}", e));
                    }
                }
                let mode_tag = if is_dry {
                    "Dry Run 模擬（安全攔截）"
                } else {
                    "UDP 實機輸出"
                };
                self.push_log(format!("[戰鬥循環] 已啟動（{}，25ms 無 GIL 節拍）。", mode_tag));
            }
            Err(err) => self.push_log(format!("[戰鬥錯誤] {}", err)),
        }
    }

    fn toggle_aoe_mode(&mut self, source: &str) {
        let now_active = self.vision.toggle_aoe();
        if self.aoe_beep_enabled {
            play_aoe_beep(now_active);
        }
        self.push_log(format!(
            "[AoE 切換 ({})] 目前切換為：{}",
            source,
            if now_active { "群怪 AoE 模式" } else { "單體輸出模式" }
        ));
    }

    fn refresh_eab_summary(&mut self) {
        let cls = self
            .active_profile_summary()
            .map(|s| s.selected_class)
            .unwrap_or_else(|| "hunter".to_owned());
        self.eab_summary = load_default_eab_summary(&cls);
    }

    fn toggle_f8_capture(&mut self) {
        if self.f8_listener.is_running() {
            self.f8_listener.stop();
            self.f8_ready = false;
            self.f8_status_hint = "已停止 F8 全域採集並解除系統熱鍵。".to_owned();
            self.push_log("[F8 採集] 已停止並解除系統熱鍵。");
            return;
        }
        match self.f8_listener.start() {
            Ok(()) => {
                self.f8_status_hint = "正在註冊 Windows 全域 F8 熱鍵…".to_owned();
            }
            Err(err) => {
                self.f8_status_hint = format!("啟動失敗：{}", err);
                self.push_log(format!("[F8 錯誤] {}", err));
            }
        }
    }

    fn poll_vision_and_f8_events(&mut self) {
        for line in self.vision.poll_logs(32) {
            self.push_log(line);
        }
        if self.vision.is_combat_running() {
            self.recorder.record_frame_throttled();
        }
        for cmd in self.vision.poll_dispatches(16) {
            let payload = json!({
                "action": cmd.action,
                "key": cmd.key,
            });
            let src = format!("{} ({}ms)", cmd.node_name, cmd.delay_ms);
            match self.transport.send_command(&payload, &src) {
                Ok(_) => self.recorder.record_dispatch(&cmd.node_name, &cmd.key, true),
                Err(err) => {
                    self.recorder.record_dispatch(&cmd.node_name, &cmd.key, false);
                    self.push_log(format!("[送鍵失敗 {}] {}", cmd.node_name, err));
                }
            }
        }
        for ev in self.hotkeys.poll_events(16) {
            match ev {
                GlobalHotkeyEvent::ToggleCombat => self.toggle_combat_loop(),
                GlobalHotkeyEvent::ToggleAoe => self.toggle_aoe_mode("全域熱鍵"),
                GlobalHotkeyEvent::EmergencyStop => {
                    self.push_log("[全域熱鍵 F12] 觸發急停，停止全部操作！");
                    self.stop_all();
                }
                GlobalHotkeyEvent::ToggleMiniHud => {
                    self.mini_hud_open = !self.mini_hud_open;
                    self.push_log(format!(
                        "[全域熱鍵 Ctrl+Del] 迷你控制列：{}",
                        if self.mini_hud_open { "開啟" } else { "關閉" }
                    ));
                }
                GlobalHotkeyEvent::SwitchScene(scene_id) => {
                    self.apply_scene_mode(scene_id);
                }
                GlobalHotkeyEvent::Status(msg) => self.push_log(format!("[熱鍵] {}", msg)),
                GlobalHotkeyEvent::Warning(msg) => self.push_log(format!("[熱鍵警告] {}", msg)),
            }
        }
        for ev in self.f8_listener.poll_events(16) {
            match ev {
                F8Event::Ready => {
                    self.f8_ready = true;
                    self.f8_status_hint =
                        "F8 全域採集已就緒！切回遊戲將滑鼠對準色塊按 F8（僅取樣、不送鍵）。"
                            .to_owned();
                    self.push_log("[F8 採集] 全域熱鍵已就緒（僅取樣、不送出 HID）。");
                }
                F8Event::Captured { x, y, rgb } => {
                    self.f8_last_sample = Some((x, y, rgb));
                    let target_label = if self.f8_selected_node.is_empty() {
                        "未指定節點"
                    } else {
                        self.f8_selected_node.as_str()
                    };
                    self.f8_status_hint = format!(
                        "F8 已抓點 → ({}, {}) RGB({}, {}, {})",
                        x, y, rgb.0, rgb.1, rgb.2
                    );
                    self.push_log(format!(
                        "[F8 採集] 目標「{}」抓得 X={}, Y={}, RGB=({}, {}, {})",
                        target_label, x, y, rgb.0, rgb.1, rgb.2
                    ));
                }
                F8Event::CaptureError(msg) => {
                    self.f8_status_hint = format!("F8 像素擷取失敗：{}", msg);
                    self.push_log(format!("[F8 擷取失敗] {}", msg));
                }
                F8Event::Error(msg) => {
                    self.f8_ready = false;
                    self.f8_status_hint = msg.clone();
                    self.push_log(format!("[F8 錯誤] {}", msg));
                }
                F8Event::Stopped => {
                    self.f8_ready = false;
                }
            }
        }
    }

    fn connect_udp(&mut self) {
        let port: u16 = match self.udp_port_str.trim().parse() {
            Ok(p) if p > 0 => p,
            _ => {
                self.push_log("[錯誤] UDP Port 必須是 1 到 65535 的整數。");
                return;
            }
        };
        match self.transport.connect(&self.udp_host, port) {
            Ok(endpoint) => {
                self.reply_watch.reset();
                self.connected_host = endpoint.ip().to_string();
                self.last_ack_at = None;
                self.conn_state = ConnState::Waiting;
                self.push_log(format!("[UDP] 已初始化端點 {}，發送 Ping 確認連線…", endpoint));
                if let Err(err) = self.transport.send_ping() {
                    self.push_log(format!("[UDP] Ping 排入失敗：{}", err));
                }
            }
            Err(err) => {
                self.push_log(format!("[錯誤] 無法初始化 UDP：{}", err));
            }
        }
    }

    fn stop_all(&mut self) {
        self.stop_vision_monitor();
        self.finish_combat_recording();
        self.vision.set_aoe_active(false);
        self.prof_runner.stop();
        self.gather_runner.stop();
        self.reload_prompter.cancel();
        if self.f8_listener.is_running() {
            self.f8_listener.stop();
            self.f8_ready = false;
        }
        if self.transport.is_open() {
            self.transport.disconnect();
            self.push_log("[安全停止] 已停止視覺／F8 並請求中斷 UDP 送出 release_all。");
        } else {
            self.push_log("[安全停止] 已停止視覺／F8，UDP 未連線，狀態已歸零。");
        }
        self.conn_state = ConnState::Idle;
        self.last_ack_at = None;
        self.connected_host.clear();
        self.reply_watch.reset();
    }

    /// 遮蔽日誌中任何含密碼機密的 JSON 欄位，防止明文外洩
    fn redact_payload_for_log(payload: &str) -> String {
        if payload.contains("\"password\"") {
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(payload) {
                if let Some(obj) = v.as_object_mut() {
                    if obj.contains_key("password") {
                        obj.insert("password".to_owned(), json!("***"));
                        return v.to_string();
                    }
                }
            }
        }
        payload.to_owned()
    }

    fn poll_transport_events(&mut self) {
        let events = self.transport.poll_events(64);
        for ev in events {
            match ev {
                TransportEvent::TxSent {
                    source,
                    payload,
                    bytes,
                } => {
                    let safe = Self::redact_payload_for_log(&payload);
                    self.push_log(format!("[TX {}] {} ({} B)", source, safe, bytes));
                }
                TransportEvent::DryBlocked { source, payload } => {
                    let safe = Self::redact_payload_for_log(&payload);
                    self.push_log(format!("[DRY RUN 攔截 {}] {}", source, safe));
                }
                TransportEvent::Ack { reply, received_at } => {
                    self.last_ack_at = Some(received_at);
                    self.conn_state = ConnState::Connected;
                    let _ = self.fishing_telemetry.observe_reply(&reply);
                    let obs = self.reply_watch.observe(&reply, received_at);
                    self.recorder.record_ack(
                        !obs.is_error,
                        if obs.is_error {
                            Some(obs.text.as_str())
                        } else {
                            None
                        },
                    );
                    if obs.is_error {
                        self.push_log(format!("[ESP32 錯誤] {}", obs.text));
                        if obs.stop {
                            self.push_log("[安全保護] 連續致命錯誤達門檻，自動停止全部操作！");
                            self.stop_all();
                        }
                    } else {
                        self.push_log(format!("[ACK] {}", reply));
                    }
                }
                TransportEvent::Error { message } => {
                    self.push_log(format!("[UDP 錯誤] {}", message));
                }
                TransportEvent::Closed => {
                    self.conn_state = ConnState::Idle;
                    self.last_ack_at = None;
                    self.connected_host.clear();
                    self.push_log("[UDP] 背景執行緒已安全關閉。");
                }
            }
        }
    }

    fn conn_badge_info(&self) -> (String, Color32) {
        match self.conn_state {
            ConnState::Idle => ("● UDP 待命".to_owned(), Palette::FG_MUTED),
            ConnState::Waiting => (
                format!("● UDP 等待回覆 {}", self.connected_host),
                Palette::GOLD,
            ),
            ConnState::Connected => (
                format!("● ESP32 已連線 {}", self.connected_host),
                Palette::GREEN,
            ),
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(216.0)
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 16)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("ESP32 Controller")
                        .size(16.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.label(
                    RichText::new("WoW HID · Rust Native")
                        .size(11.0)
                        .color(Palette::FG_MUTED),
                );
                ui.add_space(18.0);

                ui.label(
                    RichText::new("功能選單")
                        .size(11.0)
                        .strong()
                        .color(Palette::FG_DISABLED),
                );
                ui.add_space(6.0);

                for page in Page::ALL {
                    let (tag, label, _) = page.meta();
                    let selected = self.active_page == page;
                    let fill = if selected {
                        Palette::ACCENT_TINT
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text_color = if selected {
                        Palette::FG
                    } else {
                        Palette::FG_MUTED
                    };
                    let stroke = if selected {
                        Stroke::new(1.0_f32, Palette::ACCENT)
                    } else {
                        Stroke::NONE
                    };

                    let btn = egui::Button::new(
                        RichText::new(format!("{}  {}", tag, label))
                            .size(13.5)
                            .strong()
                            .color(text_color),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(ui.available_width(), 36.0));

                    if ui.add(btn).clicked() {
                        self.active_page = page;
                    }
                    ui.add_space(2.0);
                }

                // 底部區域：快捷切換輸出模式（連線中鎖定）
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                    let mode_btn = egui::Button::new(
                        RichText::new(if is_dry {
                            "模式：Dry Run 安全鎖"
                        } else {
                            "模式：UDP 實機輸出"
                        })
                        .size(12.0)
                        .color(if is_dry { Palette::GOLD } else { Palette::CYAN }),
                    )
                    .fill(Palette::BG_BTN)
                    .min_size(Vec2::new(ui.available_width(), 32.0));
                    if ui
                        .add_enabled(!self.transport.is_open(), mode_btn)
                        .clicked()
                    {
                        let next = if is_dry {
                            OutputMode::Normal
                        } else {
                            OutputMode::DryRun
                        };
                        match self.transport.set_output_mode(next) {
                            Ok(()) => self.push_log(format!("已切換輸出模式為：{:?}", next)),
                            Err(err) => self.push_log(format!("[模式切換失敗] {}", err)),
                        }
                    }
                });
            });
    }

    fn render_statusbar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                    let (mode_text, mode_color) = if is_dry {
                        ("● Dry Run 模擬模式", Palette::GOLD)
                    } else {
                        ("● UDP 實機輸出", Palette::CYAN)
                    };
                    ui.label(RichText::new(mode_text).size(11.5).strong().color(mode_color));
                    ui.separator();
                    let (conn_text, conn_color) = self.conn_badge_info();
                    ui.label(RichText::new(conn_text).size(11.5).color(conn_color));

                    let vsnap = self.vision.snapshot();
                    if vsnap.running {
                        ui.separator();
                        if vsnap.combat_active {
                            let (c_text, c_col) = if self.vision.is_aoe_active() {
                                ("● 戰鬥循環中 [群怪 AoE]", Palette::GOLD)
                            } else {
                                ("● 戰鬥循環中 [單體]", Palette::GREEN)
                            };
                            ui.label(RichText::new(c_text).size(11.5).strong().color(c_col));
                            ui.separator();
                        }
                        let grab_color = if vsnap.avg_grab_ms <= 5.0 {
                            Palette::GREEN
                        } else if vsnap.avg_grab_ms <= 12.0 {
                            Palette::GOLD
                        } else {
                            Palette::RED
                        };
                        ui.label(
                            RichText::new(format!(
                                "● Grab {:.2} / {:.2} ms ({:.0} Hz)",
                                vsnap.avg_grab_ms, vsnap.max_grab_ms, vsnap.scan_hz
                            ))
                            .size(11.5)
                            .strong()
                            .color(grab_color),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "v{} · Baseline {} · {:.1} ms/frame",
                                RUST_APP_VERSION, PYTHON_BASELINE, self.last_frame_ms
                            ))
                            .size(11.0)
                            .color(Palette::FG_MUTED),
                        );
                    });
                });
            });
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        let (_, title, subtitle) = self.active_page.meta();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(22.0).strong().color(Palette::FG));
                ui.label(RichText::new(subtitle).size(12.5).color(Palette::FG_MUTED));
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stop_btn = egui::Button::new(
                    RichText::new("■  停止全部")
                        .size(13.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(Palette::RED)
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(104.0, 34.0));
                if ui.add(stop_btn).clicked() {
                    self.stop_all();
                }

                ui.add_space(8.0);
                let hud_btn = egui::Button::new(
                    RichText::new(if self.mini_hud_open {
                        "📌 關閉迷你列"
                    } else {
                        "📌 迷你列"
                    })
                    .size(12.5)
                    .strong()
                    .color(Color32::WHITE),
                )
                .fill(if self.mini_hud_open {
                    Palette::ACCENT
                } else {
                    Palette::BG_BTN
                })
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(104.0, 34.0));
                if ui.add(hud_btn).clicked() {
                    self.mini_hud_open = !self.mini_hud_open;
                }

                ui.add_space(6.0);
                let guide_btn = egui::Button::new(
                    RichText::new("❓ 導覽")
                        .size(12.0)
                        .color(Palette::FG),
                )
                .fill(Palette::BG_BTN)
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(72.0, 34.0));
                if ui.add(guide_btn).clicked() {
                    self.show_guide_modal = !self.show_guide_modal;
                }

                ui.add_space(8.0);
                let (badge_text, badge_color) = self.conn_badge_info();
                egui::Frame::new()
                    .fill(Palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, badge_color))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.label(RichText::new(badge_text).size(12.5).strong().color(badge_color));
                    });
            });
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(10.0);
    }

    fn render_kv_row(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, large: bool) {
        ui.horizontal(|ui| {
            ui.add_sized(
                [170.0, 20.0],
                egui::Label::new(RichText::new(format!("{}：", label)).color(Palette::FG_MUTED)),
            );
            let mut rt = RichText::new(value).color(color);
            if large {
                rt = rt.size(15.0).strong();
            }
            ui.label(rt);
        });
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        let is_open = self.transport.is_open();
        let is_dry = self.transport.output_mode() == OutputMode::DryRun;

        // 卡片 1：ESP32 UDP 連線與即時控制
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("ESP32 UDP 連線與即時控制")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("輸出模式：").color(Palette::FG_MUTED));
                let mut selected_mode = self.transport.output_mode();
                ui.add_enabled_ui(!is_open, |ui| {
                    if ui
                        .selectable_value(&mut selected_mode, OutputMode::DryRun, "Dry Run 模擬")
                        .clicked()
                    {
                        let _ = self.transport.set_output_mode(OutputMode::DryRun);
                        self.push_log("已切換為 Dry Run 安全模擬模式（不送出實體封包）。");
                    }
                    if ui
                        .selectable_value(&mut selected_mode, OutputMode::Normal, "UDP 實機輸出")
                        .clicked()
                    {
                        let _ = self.transport.set_output_mode(OutputMode::Normal);
                        self.push_log("已切換為 UDP 實機輸出模式。");
                    }
                });

                ui.add_space(12.0);
                ui.label(RichText::new("IP：").color(Palette::FG_MUTED));
                ui.add_enabled(
                    !is_open,
                    egui::TextEdit::singleline(&mut self.udp_host).desired_width(130.0),
                );
                ui.label(RichText::new("Port：").color(Palette::FG_MUTED));
                ui.add_enabled(
                    !is_open,
                    egui::TextEdit::singleline(&mut self.udp_port_str).desired_width(58.0),
                );
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let init_btn = egui::Button::new(
                    RichText::new("初始化 UDP").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                if ui.add_enabled(!is_open && !is_dry, init_btn).clicked() {
                    self.connect_udp();
                }

                if ui.add_enabled(is_open || is_dry, egui::Button::new("發送 Ping")).clicked() {
                    match self.transport.send_ping() {
                        Ok(_) => {}
                        Err(err) => self.push_log(format!("[錯誤] Ping 失敗：{}", err)),
                    }
                }

                if ui
                    .add_enabled(is_open || is_dry, egui::Button::new("全部放開 (release_all)"))
                    .clicked()
                {
                    match self.transport.send_release_all() {
                        Ok(_) => {}
                        Err(err) => self.push_log(format!("[錯誤] release_all 失敗：{}", err)),
                    }
                }

                if ui.add_enabled(is_open, egui::Button::new("中斷連線")).clicked() {
                    self.stop_all();
                }

                if let Some(ack_at) = self.last_ack_at {
                    let ago = ack_at.elapsed().as_secs_f32();
                    ui.label(
                        RichText::new(format!("最近回覆：{:.1} 秒前", ago))
                            .size(11.5)
                            .color(Palette::GREEN),
                    );
                }
            });
        });

        ui.add_space(10.0);

        // 卡片 1.5：戰鬥決策循環與全域熱鍵控制（Phase 4）
        let vsnap = self.vision.snapshot();
        let combat_running = self.vision.is_combat_running();
        let aoe_active = self.vision.is_aoe_active();
        let aoe_key_label = self.hotkeys.active_aoe_label().to_owned();

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("戰鬥決策循環與全域熱鍵控制（25ms 無 GIL）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let aoe_btn = egui::Button::new(
                        RichText::new(if aoe_active {
                            format!("● 群怪 AoE 中 ({})", aoe_key_label)
                        } else {
                            format!("單體模式 ({})", aoe_key_label)
                        })
                        .strong()
                        .color(if aoe_active { Color32::BLACK } else { Palette::FG }),
                    )
                    .fill(if aoe_active {
                        Palette::GOLD
                    } else {
                        Palette::BG_BTN
                    });
                    if ui.add(aoe_btn).clicked() {
                        self.toggle_aoe_mode("按鈕");
                    }

                    ui.add_space(6.0);
                    let combat_btn = egui::Button::new(
                        RichText::new(if combat_running {
                            "■  停止戰鬥循環 (Delete)"
                        } else {
                            "▶  啟動戰鬥循環 (Delete)"
                        })
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .fill(if combat_running {
                        Palette::RED
                    } else {
                        Palette::GREEN
                    });
                    if ui.add(combat_btn).clicked() {
                        self.toggle_combat_loop();
                    }
                });

                // Phase 12：一鍵場景模式快速切換列 ＋ 魔獸前景守衛開關
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("🎯 一鍵場景：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG_MUTED),
                    );
                    for sc in SCENE_MODES {
                        let is_cur = self.active_scene_id == sc.id;
                        let btn = egui::Button::new(
                            RichText::new(sc.label).size(11.5).color(if is_cur {
                                Color32::WHITE
                            } else {
                                Palette::FG
                            }),
                        )
                        .fill(if is_cur {
                            Palette::ACCENT
                        } else {
                            Palette::BG_BTN
                        })
                        .corner_radius(CornerRadius::same(5));
                        if ui.add(btn).on_hover_text(sc.description).clicked() {
                            self.apply_scene_mode(sc.id);
                        }
                    }
                    ui.separator();
                    ui.checkbox(&mut self.require_wow_foreground, "🪟 僅在魔獸前景時送鍵")
                        .on_hover_text("勾選後若切換視窗離開魔獸世界，將自動暫停送鍵防止誤按聊天框（重啟戰鬥循環生效）");
                    ui.checkbox(&mut self.aoe_beep_enabled, "🔔 AoE 提示音");
                });
            });
            ui.add_space(8.0);

            if let Some(dec) = &vsnap.decision {
                ui.horizontal(|ui| {
                    let badge = |ui: &mut egui::Ui, label: &str, ok: bool| {
                        let col = if ok { Palette::GREEN } else { Palette::FG_MUTED };
                        ui.label(
                            RichText::new(format!("{} {}", if ok { "●" } else { "○" }, label))
                                .strong()
                                .color(col),
                        );
                        ui.add_space(10.0);
                    };
                    badge(ui, "敵對目標", dec.node_target);
                    badge(ui, "進戰狀態", dec.node_combat);
                    badge(ui, "輸出閘門 Gate", dec.skill_gate);
                    ui.label(
                        RichText::new(format!(
                            "｜ 選中技能：{}  ｜ 累計送出：{} 次  ｜ Grab：{:.2}/{:.2} ms",
                            dec.chosen_skill.as_deref().unwrap_or("—"),
                            dec.dispatch_count,
                            vsnap.avg_grab_ms,
                            vsnap.max_grab_ms
                        ))
                        .size(12.0)
                        .color(Palette::CYAN),
                    );
                });
                ui.label(
                    RichText::new(format!("閘門狀態：{}", dec.gate_reason))
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                );
                // 實戰三大安全防護狀態（心跳／角色身分／施法防打斷）
                ui.add_space(4.0);
                let sf = &vsnap.safety;
                let hb_color = match sf.heartbeat_state {
                    HeartbeatState::Alive => Palette::GREEN,
                    HeartbeatState::Waiting => Palette::GOLD,
                    HeartbeatState::Lost => Palette::RED,
                    HeartbeatState::Disabled => Palette::FG_MUTED,
                };
                let id_color = match sf.identity_state {
                    IdentityState::Match => Palette::GREEN,
                    IdentityState::Unknown => Palette::GOLD,
                    IdentityState::Mismatch => Palette::RED,
                    IdentityState::Disabled => Palette::FG_MUTED,
                };
                let cast_color = if !sf.cast_guard_enabled {
                    Palette::FG_MUTED
                } else if sf.cast_guard_active {
                    Palette::GOLD
                } else {
                    Palette::GREEN
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("🛡️ 安全防護：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG),
                    );
                    let hb_ms = sf
                        .heartbeat_ms_since_change
                        .map(|ms| format!(" ({}ms)", ms))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "心跳：{}{}[攔截 {}]",
                            sf.heartbeat_state.label(),
                            hb_ms,
                            sf.heartbeat_hold_count
                        ))
                        .size(11.5)
                        .color(hb_color),
                    );
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let id_desc = if sf.identity_summary.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", sf.identity_summary)
                    };
                    ui.label(
                        RichText::new(format!(
                            "身分：{}{}[攔截 {}]",
                            sf.identity_state.label(),
                            id_desc,
                            sf.identity_hold_count
                        ))
                        .size(11.5)
                        .color(id_color),
                    );
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let cast_label = if !sf.cast_guard_enabled {
                        "已停用"
                    } else if sf.cast_guard_active {
                        "施法攔截中"
                    } else {
                        "就緒"
                    };
                    ui.label(
                        RichText::new(format!(
                            "施法防打斷：{}[攔截 {}]",
                            cast_label, sf.cast_hold_count
                        ))
                        .size(11.5)
                        .color(cast_color),
                    );
                    if sf.foreground_guard_enabled {
                        ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                        let (fg_txt, fg_col) = if sf.foreground_ok {
                            (
                                format!("前景:魔獸[攔截 {}]", sf.foreground_hold_count),
                                Palette::GREEN,
                            )
                        } else {
                            (
                                format!("前景:已暫停[攔截 {}]", sf.foreground_hold_count),
                                Palette::RED,
                            )
                        };
                        ui.label(RichText::new(fg_txt).size(11.5).color(fg_col));
                    }
                });
                // 進階職業與戰鬥輔助狀態（王戰順位／條件插隊／緊急反射／優先驅散／獵人印記）
                ui.add_space(2.0);
                let tc = &vsnap.tactics;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("⚔️ 進階戰術：")
                            .size(11.5)
                            .strong()
                            .color(Palette::FG),
                    );
                    let (boss_text, boss_col) = if !tc.boss_mode_enabled {
                        ("王戰順位：未啟用", Palette::FG_MUTED)
                    } else if tc.boss_mode_active {
                        ("王戰順位：生效中", Palette::GOLD)
                    } else {
                        ("王戰順位：一般目標", Palette::GREEN)
                    };
                    ui.label(RichText::new(boss_text).size(11.5).color(boss_col));
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    let boost_text = if tc.active_boosts.is_empty() {
                        "插隊：無".to_owned()
                    } else {
                        format!("插隊：{}", tc.active_boosts.join(", "))
                    };
                    let boost_col = if tc.active_boosts.is_empty() {
                        Palette::FG_MUTED
                    } else {
                        Palette::CYAN
                    };
                    ui.label(RichText::new(boost_text).size(11.5).color(boost_col));
                    ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                    ui.label(
                        RichText::new(format!(
                            "反射：{} 次  ｜ 驅散：{} 次  ｜ 印記：{} 次",
                            tc.reflex_count, tc.dispel_count, tc.mark_count
                        ))
                        .size(11.5)
                        .color(Palette::FG_MUTED),
                    );
                });
                // 5 人小隊補師／隊友支援狀態（僅在啟用時展開 5 格血量）
                let pt = &vsnap.party;
                if pt.enabled {
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("💚 小隊支援 ({})：", pt.strategy))
                                .size(11.5)
                                .strong()
                                .color(Palette::GREEN),
                        );
                        let line = if pt.status_line.is_empty() {
                            "等待小隊掃描…".to_owned()
                        } else {
                            pt.status_line.clone()
                        };
                        ui.label(RichText::new(line).size(11.5).color(Palette::FG));
                        ui.label(RichText::new("｜").size(11.5).color(Palette::FG_MUTED));
                        ui.label(
                            RichText::new(format!(
                                "動作：{} 次（{}）",
                                pt.action_count, pt.last_reason
                            ))
                            .size(11.5)
                            .color(Palette::CYAN),
                        );
                    });
                }
            } else {
                ui.label(
                    RichText::new(format!(
                        "待命中：按「啟動戰鬥循環」或於遊戲內按 Delete 一鍵啟停；按 {} 切換單體／群怪 AoE。（Dry Run 模式下會自動攔截送鍵供安全驗證）",
                        aoe_key_label
                    ))
                    .size(12.0)
                    .color(Palette::FG_MUTED),
                );
            }
        });

        ui.add_space(10.0);

        let profile_names: Vec<String> = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.profile_names())
            .unwrap_or_default();
        let summary = self.active_profile_summary();

        // 卡片 2：既有 config.json 唯讀相容狀態與角色切換
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("既有設定檔相容（唯讀載入 python/config.json）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新讀取設定檔").clicked() {
                        self.reload_config();
                    }
                });
            });
            ui.add_space(8.0);

            if let Some(path) = &self.loaded_config.source_path {
                Self::render_kv_row(
                    ui,
                    "設定檔來源",
                    &path.display().to_string(),
                    Palette::CYAN,
                    false,
                );
            }
            if let Some(err) = &self.loaded_config.error {
                Self::render_kv_row(ui, "讀取錯誤", err, Palette::GOLD, false);
            }

            if let Some(sum) = &summary {
                ui.add_space(4.0);
                let prev_profile = self.selected_profile.clone();
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [170.0, 20.0],
                        egui::Label::new(RichText::new("角色設定檔：").color(Palette::FG_MUTED)),
                    );
                    egui::ComboBox::from_id_salt("profile_selector")
                        .selected_text(&self.selected_profile)
                        .show_ui(ui, |ui| {
                            for name in &profile_names {
                                ui.selectable_value(&mut self.selected_profile, name.clone(), name);
                            }
                        });
                });
                if self.selected_profile != prev_profile {
                    self.sync_endpoint_from_profile();
                    self.refresh_eab_summary();
                    if let Some(next_sum) = self.active_profile_summary() {
                        self.hotkeys.start(&next_sum.aoe_mode.hotkey);
                    }
                }

                ui.add_space(4.0);
                Self::render_kv_row(
                    ui,
                    "職業 / 專精",
                    &format!("{}  /  {}", sum.selected_class, sum.selected_spec),
                    Palette::FG,
                    false,
                );
                Self::render_kv_row(ui, "戰鬥模式", &sum.combat_mode, Palette::FG, false);
                Self::render_kv_row(
                    ui,
                    "已啟用節點數",
                    &format!(
                        "共用狀態 {} 個 ＋ 技能 {} 個",
                        sum.enabled_shared_nodes, sum.enabled_skill_nodes
                    ),
                    Palette::ACCENT,
                    false,
                );
                if !sum.skill_priority.is_empty() {
                    Self::render_kv_row(
                        ui,
                        "技能優先序",
                        &sum.skill_priority.join(" → "),
                        Palette::FG_MUTED,
                        false,
                    );
                }
            }
        });

        // 卡片 3：已啟用節點與色塊預覽
        if let Some(sum) = &summary {
            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("目前啟用之採色節點預覽（唯讀）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.add_space(8.0);
                egui::Grid::new("nodes_preview_grid")
                    .num_columns(5)
                    .spacing([16.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for h in ["節點名稱", "座標 (X, Y)", "目標色 RGB", "容差", "觸發按鍵"] {
                            ui.label(RichText::new(h).strong().color(Palette::FG_MUTED));
                        }
                        ui.end_row();

                        for (name, node) in &sum.active_nodes {
                            ui.label(RichText::new(name).color(Palette::FG));
                            ui.label(format!("({}, {})", node.x, node.y));
                            ui.horizontal(|ui| {
                                let swatch = Color32::from_rgb(node.r, node.g, node.b);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), swatch);
                                ui.label(format!("({}, {}, {})", node.r, node.g, node.b));
                            });
                            ui.label(format!("±{}", node.tolerance));
                            let cmd_text = match &node.command {
                                Some(c) if !c.key.is_empty() => format!("{} [{}]", c.action, c.key),
                                _ => "狀態偵測".to_owned(),
                            };
                            ui.label(RichText::new(cmd_text).color(Palette::CYAN));
                            ui.end_row();
                        }
                    });
            });
        }

        // 卡片 4：即時通訊與系統紀錄
        ui.add_space(10.0);
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("即時通訊與系統紀錄")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("清除紀錄").clicked() {
                        self.logs.clear();
                    }
                });
            });
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(Palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("udp_log_scroll")
                        .max_height(150.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &self.logs {
                                ui.label(
                                    RichText::new(line)
                                        .size(11.5)
                                        .monospace()
                                        .color(Palette::FG_MUTED),
                                );
                            }
                        });
                });
        });

        ui.add_space(8.0);
        ui.label(RichText::new(&self.font_notice).size(11.0).color(Palette::FG_DISABLED));
    }

    fn render_versions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let refresh_btn = egui::Button::new(
                RichText::new("重新檢查版本").strong().color(Color32::WHITE),
            )
            .fill(Palette::ACCENT);
            if ui.add(refresh_btn).clicked() {
                self.versions = collect_all_versions();
                self.version_hint = "已重新讀取最新三方版本狀態".to_owned();
            }
            if ui.button("複製版本摘要").clicked() {
                let text = format_version_summary(&self.versions);
                ctx.copy_text(text);
                self.version_hint = "已複製版本摘要至剪貼簿".to_owned();
            }
            if ui
                .add(
                    egui::Button::new("🔄 一鍵同步最新版插件至魔獸目錄")
                        .fill(Palette::GREEN)
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                let Some(src) = find_project_addon_dir() else {
                    self.version_hint = "❌ 找不到專案 wow-addon/ESP32AssistBlocks 目錄。".to_owned();
                    return;
                };
                let Some(dst) = find_installed_addon_dir() else {
                    self.version_hint = "❌ 找不到魔獸 _retail_\\Interface\\AddOns\\ESP32AssistBlocks 目錄。".to_owned();
                    return;
                };
                let Some(bak) = backup_directory() else {
                    self.version_hint = "❌ 找不到備份目錄，為確保安全已中止覆蓋。".to_owned();
                    return;
                };
                match sync_addon_files(&src, &dst, &bak) {
                    Ok(res) => {
                        if res.updated_files.is_empty() {
                            self.version_hint = "✅ 遊戲內插件已是最新版本，無需更新。".to_owned();
                        } else {
                            let reload_tip = if res.needs_game_restart {
                                "（含 .toc 或新檔，請重開魔獸）"
                            } else {
                                "（進遊戲 /reload 或按迷你列「⟳ 重載」即可生效）"
                            };
                            self.version_hint = format!(
                                "✅ 已備份並同步 {} 個檔案：{}{}",
                                res.updated_files.len(),
                                res.updated_files.join(", "),
                                reload_tip
                            );
                        }
                        self.push_log(format!("[插件同步] {}", self.version_hint));
                        self.versions = collect_all_versions();
                    }
                    Err(err) => {
                        self.version_hint = format!("❌ 同步插件失敗：{}", err);
                        self.push_log(format!("[插件同步錯誤] {}", err));
                    }
                }
            }
            if !self.version_hint.is_empty() {
                ui.label(RichText::new(&self.version_hint).color(Palette::GREEN));
            }
        });
        ui.add_space(10.0);

        let app = &self.versions.app;
        let esp = &self.versions.esp32;
        let addon = &self.versions.addon;

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("Rust 主控台程式版本")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "Rust 主程式版本",
                &format!("v{}", app.rust_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(ui, "對齊 Python 基準", &app.python_baseline, Palette::FG, false);
            let dirty = match app.git_dirty {
                Some(true) => "（工作區有未提交修改）",
                Some(false) => "（工作區乾淨）",
                None => "",
            };
            Self::render_kv_row(
                ui,
                "Git 分支 / Commit",
                &format!("{}  @  {}  {}", app.git_branch, app.git_commit, dirty),
                Palette::FG,
                false,
            );
            Self::render_kv_row(ui, "最近提交時間", &app.git_commit_date, Palette::FG_MUTED, false);
            if let Some(err) = &app.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("ESP32 韌體版本（專案建置資訊）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "韌體版本",
                &esp.firmware_version,
                if esp.built { Palette::GREEN } else { Palette::GOLD },
                true,
            );
            Self::render_kv_row(
                ui,
                "目標晶片 / ESP-IDF",
                &format!("{}  /  {}", esp.target, esp.idf_version),
                Palette::FG,
                false,
            );
            let lcd_str = esp
                .lcd_version
                .map(|v| format!("v{}", v))
                .unwrap_or_else(|| "未偵測".to_owned());
            Self::render_kv_row(ui, "LCD 顯示協定版本", &lcd_str, Palette::FG, false);
            Self::render_kv_row(ui, "韌體編譯時間", &esp.bin_built_at, Palette::FG_MUTED, false);
            if let Some(err) = &esp.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
        ui.add_space(10.0);

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("遊戲 UI 插件版本（{}）", addon.addon_name))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            Self::render_kv_row(
                ui,
                "專案內插件版本",
                &format!("v{}", addon.repo_version),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(
                ui,
                "支援遊戲介面 (Interface)",
                &addon.repo_interface,
                Palette::FG,
                false,
            );
            let (sync_text, sync_color) = if addon.installed.is_empty() {
                (
                    "未自動偵測到魔獸遊戲目錄中的插件".to_owned(),
                    Palette::FG_MUTED,
                )
            } else if addon.all_synced == Some(true) {
                (
                    format!("全部一致（已偵測 {} 個遊戲目錄）", addon.installed.len()),
                    Palette::GREEN,
                )
            } else {
                (
                    "偵測到遊戲目錄內版本與專案不一致，建議同步".to_owned(),
                    Palette::GOLD,
                )
            };
            Self::render_kv_row(ui, "遊戲目錄安裝比對", &sync_text, sync_color, false);

            for item in &addon.installed {
                let c = if item.matched {
                    Palette::GREEN
                } else {
                    Palette::GOLD
                };
                let state = if item.matched { "一致" } else { "需同步" };
                ui.label(
                    RichText::new(format!(
                        "  • [{}] v{}（{}） — {}",
                        item.flavor, item.version, state, item.path
                    ))
                    .size(11.5)
                    .color(c),
                );
            }
            if let Some(err) = &addon.error {
                Self::render_kv_row(ui, "狀態提醒", err, Palette::GOLD, false);
            }
        });
    }

    fn render_skills(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let snap = self.vision.snapshot();
        let active_nodes = self.effective_active_nodes();

        if (self.f8_selected_node.is_empty()
            || !active_nodes.iter().any(|(n, _)| n == &self.f8_selected_node))
            && !active_nodes.is_empty()
        {
            self.f8_selected_node = active_nodes[0].0.clone();
        }

        // Phase 16：12.1 全職業專精循環邏輯速查卡片
        if let Some(sum) = self.active_profile_summary() {
            let icon = class_icon(&sum.selected_class);
            let cls_zh = class_key_zh(&sum.selected_class);
            let guide = spec_logic_summary(&sum.selected_class, &sum.selected_spec);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} WoW 12.1 專精循環速查 — {} / {}",
                        icon, cls_zh, sum.selected_spec
                    ))
                    .size(13.5)
                    .strong()
                    .color(Palette::CYAN),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(guide).size(12.0).color(Palette::FG));
            });
            ui.add_space(8.0);
        }

        // Phase 17：亮度門檻自動校正小工具（由 F8 最新取樣直接計算暗態／亮態最佳中點門檻）
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("🔆 亮度門檻自動校正助手（先用 F8 抓暗態與亮態）：")
                        .size(12.5)
                        .strong()
                        .color(Palette::GOLD),
                );
                let has_f8 = self.f8_last_sample.is_some();
                if ui
                    .add_enabled(has_f8, egui::Button::new("記為暗態(冷卻)"))
                    .clicked()
                {
                    if let Some((_, _, rgb)) = self.f8_last_sample {
                        self.cal_dark_rgb = Some(rgb);
                        if let Some(b) = self.cal_bright_rgb {
                            self.cal_result = Some(compute_brightness_threshold(rgb, b));
                        }
                    }
                }
                if ui
                    .add_enabled(has_f8, egui::Button::new("記為亮態(可用)"))
                    .clicked()
                {
                    if let Some((_, _, rgb)) = self.f8_last_sample {
                        self.cal_bright_rgb = Some(rgb);
                        if let Some(d) = self.cal_dark_rgb {
                            self.cal_result = Some(compute_brightness_threshold(d, rgb));
                        }
                    }
                }
                if let Some(res) = &self.cal_result {
                    ui.label(
                        RichText::new(format!(
                            "建議門檻：{}（暗 {:.0} / 亮 {:.0}，對比 {:.0}）",
                            res.recommended_threshold, res.dark_luma, res.bright_luma, res.contrast
                        ))
                        .size(12.0)
                        .strong()
                        .color(if res.warning.is_some() { Palette::GOLD } else { Palette::GREEN }),
                    );
                }
            });
            if let Some(warn) = self.cal_result.as_ref().and_then(|r| r.warning.as_ref()) {
                ui.label(RichText::new(format!("⚠️ {}", warn)).size(11.5).color(Palette::GOLD));
            }
        });
        ui.add_space(8.0);

        // 卡片 1：DXGI 高速截圖與即時效能監控
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("DXGI 高速截圖與即時效能監控（僅讀取螢幕、不送出按鍵）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.vision.is_running() {
                        let stop_btn = egui::Button::new(
                            RichText::new("停止視覺監控").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::RED);
                        if ui.add(stop_btn).clicked() {
                            self.stop_vision_monitor();
                        }
                    } else {
                        let start_btn = egui::Button::new(
                            RichText::new("啟動即時視覺監控").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::ACCENT);
                        if ui.add_enabled(!active_nodes.is_empty(), start_btn).clicked() {
                            self.start_vision_monitor();
                        }
                    }
                });
            });
            ui.add_space(8.0);

            let backend_color = if snap.backend_label.starts_with("DXGI") {
                Palette::GREEN
            } else if snap.running {
                Palette::GOLD
            } else {
                Palette::FG_MUTED
            };
            Self::render_kv_row(ui, "目前擷取後端", &snap.backend_label, backend_color, false);

            let rect_text = match snap.frame_rect {
                Some(r) => format!(
                    "({}, {})  {} × {} px（共 {} px）",
                    r.left,
                    r.top,
                    r.width,
                    r.height,
                    i64::from(r.width) * i64::from(r.height)
                ),
                None => "尚未計算".to_owned(),
            };
            Self::render_kv_row(ui, "最小外接擷取區", &rect_text, Palette::FG, false);

            let perf_color = if !snap.running {
                Palette::FG_MUTED
            } else if snap.avg_grab_ms <= 5.0 {
                Palette::GREEN
            } else if snap.avg_grab_ms <= 12.0 {
                Palette::GOLD
            } else {
                Palette::RED
            };
            Self::render_kv_row(
                ui,
                "擷取耗時 avg / max",
                &format!(
                    "{:.2} ms  /  {:.2} ms  （節點比對 {:.2} ms · {:.1} Hz · 累計 {} 輪）",
                    snap.avg_grab_ms,
                    snap.max_grab_ms,
                    snap.avg_scan_ms,
                    snap.scan_hz,
                    snap.total_scans
                ),
                perf_color,
                true,
            );

            if let Some(err) = &snap.last_error {
                Self::render_kv_row(ui, "最近錯誤", err, Palette::RED, false);
            }
        });

        ui.add_space(10.0);

        // 卡片 2：F8 全域採色校準
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("F8 全域座標與顏色採集校準")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let running_f8 = self.f8_listener.is_running();
                    let label = if running_f8 {
                        "停止 F8 採集"
                    } else {
                        "啟用 F8 全域採集"
                    };
                    let fill = if running_f8 {
                        Palette::RED
                    } else {
                        Palette::ACCENT
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                                .fill(fill),
                        )
                        .clicked()
                    {
                        self.toggle_f8_capture();
                    }
                });
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("校準目標節點：").color(Palette::FG_MUTED));
                egui::ComboBox::from_id_salt("f8_node_selector")
                    .selected_text(if self.f8_selected_node.is_empty() {
                        "（無啟用節點）"
                    } else {
                        &self.f8_selected_node
                    })
                    .show_ui(ui, |ui| {
                        for (name, _) in &active_nodes {
                            ui.selectable_value(&mut self.f8_selected_node, name.clone(), name);
                        }
                    });

                let state_color = if self.f8_ready {
                    Palette::CYAN
                } else {
                    Palette::FG_MUTED
                };
                ui.label(RichText::new(&self.f8_status_hint).size(12.0).color(state_color));
            });

            if let Some((sx, sy, (sr, sg, sb))) = self.f8_last_sample {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let swatch = Color32::from_rgb(sr, sg, sb);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(22.0, 22.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(4), swatch);
                    ui.label(
                        RichText::new(format!(
                            "最近 F8 抓點：X={}  Y={}  RGB=({}, {}, {})",
                            sx, sy, sr, sg, sb
                        ))
                        .strong()
                        .color(Palette::FG),
                    );

                    if let Some((_, target_node)) =
                        active_nodes.iter().find(|(n, _)| n == &self.f8_selected_node)
                    {
                        let dr = i32::from(sr) - i32::from(target_node.r);
                        let dg = i32::from(sg) - i32::from(target_node.g);
                        let db = i32::from(sb) - i32::from(target_node.b);
                        ui.label(
                            RichText::new(format!("（與目標色差 ΔR:{:+} ΔG:{:+} ΔB:{:+}）", dr, dg, db))
                                .size(11.5)
                                .color(Palette::FG_MUTED),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.f8_selected_node.is_empty(),
                            egui::Button::new("套用至本次試測（不寫入 config.json）"),
                        )
                        .clicked()
                    {
                        if let Some((_, base_node)) =
                            active_nodes.iter().find(|(n, _)| n == &self.f8_selected_node)
                        {
                            let mut updated = base_node.clone();
                            updated.x = sx;
                            updated.y = sy;
                            updated.r = sr;
                            updated.g = sg;
                            updated.b = sb;
                            self.session_node_overrides
                                .insert(self.f8_selected_node.clone(), updated);
                            self.push_log(format!(
                                "[F8 試測] 已將「{}」暫時覆寫為 ({}, {}) RGB({}, {}, {})（未修改 config.json）。",
                                self.f8_selected_node, sx, sy, sr, sg, sb
                            ));
                            if self.vision.is_running() {
                                self.start_vision_monitor();
                            }
                        }
                    }

                    if ui.button("複製座標與 RGB").clicked() {
                        ctx.copy_text(format!("x={}, y={}, r={}, g={}, b={}", sx, sy, sr, sg, sb));
                        self.f8_status_hint = "已複製座標與 RGB 至剪貼簿。".to_owned();
                    }

                    let save_btn = egui::Button::new(
                        RichText::new("寫入儲存至 config.json（自動備份）")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Palette::GREEN);
                    if ui
                        .add_enabled(!self.f8_selected_node.is_empty(), save_btn)
                        .clicked()
                    {
                        if let (Some(cfg_path), Some(bdir)) =
                            (self.loaded_config.source_path.clone(), backup_directory())
                        {
                            let mut patches: Vec<NodePatch> = self
                                .session_node_overrides
                                .iter()
                                .map(|(n, node)| NodePatch {
                                    name: n.clone(),
                                    x: node.x,
                                    y: node.y,
                                    rgb: Some((node.r, node.g, node.b)),
                                    enabled: None,
                                })
                                .collect();
                            if !patches.iter().any(|p| p.name == self.f8_selected_node) {
                                patches.push(NodePatch {
                                    name: self.f8_selected_node.clone(),
                                    x: sx,
                                    y: sy,
                                    rgb: Some((sr, sg, sb)),
                                    enabled: None,
                                });
                            }
                            match save_node_patches_safely(
                                &cfg_path,
                                &bdir,
                                &self.selected_profile,
                                &patches,
                            ) {
                                Ok((bak, cnt)) => {
                                    self.session_node_overrides.clear();
                                    self.reload_config();
                                    self.backup_files = list_backups();
                                    self.f8_status_hint = format!(
                                        "已安全寫入 {} 個節點！（自動備份：{}）",
                                        cnt,
                                        bak.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("backup")
                                    );
                                    self.push_log(format!(
                                        "[設定存檔] 已無損更新 {} 個節點；自動備份於 {}",
                                        cnt,
                                        bak.display()
                                    ));
                                    if self.vision.is_running() && !self.vision.is_combat_running() {
                                        self.start_vision_monitor();
                                    }
                                }
                                Err(e) => {
                                    self.f8_status_hint = format!("存檔失敗：{}", e);
                                    self.push_log(format!("[設定存檔失敗] {}", e));
                                }
                            }
                        } else {
                            self.f8_status_hint = "找不到 python/config.json 無法存檔。".to_owned();
                        }
                    }

                    if !self.session_node_overrides.is_empty()
                        && ui.button("還原全部試測覆寫").clicked()
                    {
                        self.session_node_overrides.clear();
                        self.push_log("[F8 試測] 已還原為 config.json 原始節點設定。");
                        if self.vision.is_running() {
                            self.start_vision_monitor();
                        }
                    }
                });
            }
        });

        ui.add_space(10.0);

        // 卡片 3：已啟用節點即時比對監控表
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("啟用節點即時採色比對表")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            if active_nodes.is_empty() {
                ui.label(
                    RichText::new("目前設定檔沒有已啟用的採色節點。")
                        .color(Palette::FG_MUTED),
                );
                return;
            }

            egui::Grid::new("skills_live_nodes_grid")
                .num_columns(6)
                .spacing([14.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in [
                        "節點名稱",
                        "座標 / 取樣",
                        "目標色 / 容差",
                        "即時實測色 RGB",
                        "命中率",
                        "狀態",
                    ] {
                        ui.label(RichText::new(h).strong().color(Palette::FG_MUTED));
                    }
                    ui.end_row();

                    if snap.running && !snap.node_states.is_empty() {
                        for st in &snap.node_states {
                            let is_overridden = self.session_node_overrides.contains_key(&st.name);
                            let name_label = if is_overridden {
                                format!("{} [試測]", st.name)
                            } else {
                                st.name.clone()
                            };
                            ui.label(RichText::new(name_label).color(Palette::FG));
                            ui.label(format!("({}, {}) · {}", st.target_x, st.target_y, st.sample_mode));

                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(st.target_rgb.0, st.target_rgb.1, st.target_rgb.2);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!(
                                    "({}, {}, {}) ±{}",
                                    st.target_rgb.0, st.target_rgb.1, st.target_rgb.2, st.tolerance
                                ));
                            });

                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(st.actual_rgb.0, st.actual_rgb.1, st.actual_rgb.2);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!(
                                    "({}, {}, {})",
                                    st.actual_rgb.0, st.actual_rgb.1, st.actual_rgb.2
                                ));
                            });

                            ui.label(format!(
                                "{}/{} ({:.0}%)",
                                st.matching_pixels,
                                st.total_pixels,
                                st.ratio * 100.0
                            ));

                            if !st.note.is_empty() {
                                ui.label(RichText::new(&st.note).color(Palette::GOLD));
                            } else if st.matched {
                                ui.label(RichText::new("● 命中").strong().color(Palette::GREEN));
                            } else {
                                ui.label(RichText::new("○ 未命中").color(Palette::FG_MUTED));
                            }
                            ui.end_row();
                        }
                    } else {
                        for (name, node) in &active_nodes {
                            ui.label(RichText::new(name).color(Palette::FG));
                            ui.label(format!("({}, {}) · {}", node.x, node.y, node.sample_mode));
                            ui.horizontal(|ui| {
                                let sw = Color32::from_rgb(node.r, node.g, node.b);
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, CornerRadius::same(3), sw);
                                ui.label(format!("({}, {}, {}) ±{}", node.r, node.g, node.b, node.tolerance));
                            });
                            ui.label(RichText::new("（尚未啟動）").color(Palette::FG_DISABLED));
                            ui.label("—");
                            ui.label(RichText::new("待命").color(Palette::FG_MUTED));
                            ui.end_row();
                        }
                    }
                });
        });

        ui.add_space(10.0);

        // 卡片 4：魔獸 /eab SavedVariables 唯讀同步摘要（Phase 4）
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("魔獸 /eab SavedVariables 唯讀讀取（ESP32AssistBlocks.lua）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新掃描 /eab 存檔").clicked() {
                        self.refresh_eab_summary();
                        self.push_log("[/eab 同步] 已重新掃描本機魔獸 SavedVariables。");
                    }
                    let sync_btn = egui::Button::new(
                        RichText::new("一鍵同步 /eab 座標至 config.json（自動備份）")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Palette::ACCENT);
                    if ui
                        .add_enabled(
                            self.eab_summary.error.is_none() && !self.eab_summary.nodes.is_empty(),
                            sync_btn,
                        )
                        .clicked()
                    {
                        if let (Some(cfg_path), Some(bdir)) =
                            (self.loaded_config.source_path.clone(), backup_directory())
                        {
                            let patches: Vec<NodePatch> = self
                                .eab_summary
                                .nodes
                                .iter()
                                .map(|n| NodePatch {
                                    name: n.name.clone(),
                                    x: n.x,
                                    y: n.y,
                                    rgb: None,
                                    enabled: Some(n.enabled),
                                })
                                .collect();
                            match save_node_patches_safely(
                                &cfg_path,
                                &bdir,
                                &self.selected_profile,
                                &patches,
                            ) {
                                Ok((bak, cnt)) => {
                                    self.session_node_overrides.clear();
                                    self.reload_config();
                                    self.backup_files = list_backups();
                                    self.push_log(format!(
                                        "[/eab 同步完成] 已無損更新 {} 個節點座標；自動備份於 {}",
                                        cnt,
                                        bak.display()
                                    ));
                                    if self.vision.is_running() && !self.vision.is_combat_running() {
                                        self.start_vision_monitor();
                                    }
                                }
                                Err(e) => {
                                    self.push_log(format!("[/eab 同步失敗] {}", e));
                                }
                            }
                        }
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(path) = &self.eab_summary.source_path {
                Self::render_kv_row(
                    ui,
                    "偵測存檔路徑",
                    &path.display().to_string(),
                    Palette::CYAN,
                    false,
                );
            }
            Self::render_kv_row(ui, "對應魔獸職業", &self.eab_summary.wow_class, Palette::FG, false);
            if let Some(err) = &self.eab_summary.error {
                Self::render_kv_row(ui, "讀取狀態", err, Palette::GOLD, false);
            } else {
                let (sx, sy, step) = self.eab_summary.bar_origin;
                Self::render_kv_row(
                    ui,
                    "已存職業清單",
                    &if self.eab_summary.available_classes.is_empty() {
                        "（無）".to_owned()
                    } else {
                        self.eab_summary.available_classes.join(", ")
                    },
                    Palette::FG,
                    false,
                );
                Self::render_kv_row(
                    ui,
                    "快捷欄綠燈條",
                    &format!(
                        "起點 ({}, {}) · 間距 {} px · 第二排戰術格：{} · 解析節點 {} 個",
                        sx,
                        sy,
                        step,
                        if self.eab_summary.row2_enabled { "已啟用" } else { "未啟用" },
                        self.eab_summary.nodes.len()
                    ),
                    Palette::GREEN,
                    false,
                );
            }
        });
    }

    fn render_fishing(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let can_send = self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;

        // 卡片 0（Phase 15）：Windows 釣魚音訊裝置一鍵切換（ESP32 Fishing Speaker ↔ 原喇叭）
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("🔊 Windows 釣魚音訊輸出切換（ESP32 UAC 喇叭）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新整理裝置").clicked() {
                        self.audio_devices = list_active_playback_devices();
                        self.audio_current_default_id = get_default_playback_id();
                        self.fishing_hint = format!("已偵測到 {} 個啟用中的播放裝置。", self.audio_devices.len());
                    }
                });
            });
            ui.add_space(4.0);
            let cur_label = self
                .audio_current_default_id
                .as_deref()
                .map(|id| label_for_id(&self.audio_devices, id))
                .unwrap_or("未知裝置");
            let esp_dev = find_esp32_speaker(&self.audio_devices).cloned();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("目前預設播放：{}", cur_label))
                        .size(12.0)
                        .color(Palette::CYAN),
                );
                ui.separator();
                let esp_txt = esp_dev
                    .as_ref()
                    .map(|d| format!("✅ 已偵測：{}", d.label))
                    .unwrap_or_else(|| "⚠️ 未偵測到 ESP32 Fishing Speaker".to_owned());
                ui.label(
                    RichText::new(esp_txt)
                        .size(12.0)
                        .color(if esp_dev.is_some() { Palette::GREEN } else { Palette::GOLD }),
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        esp_dev.is_some(),
                        egui::Button::new("🔊 一鍵切至 ESP32 釣魚喇叭")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(target) = &esp_dev {
                        if self.audio_prev_default_id.is_none() {
                            if let Some(cur_id) = get_default_playback_id() {
                                if !cur_id.eq_ignore_ascii_case(&target.id) {
                                    self.audio_prev_default_id = Some(cur_id);
                                }
                            }
                        }
                        match set_default_playback_id(&target.id) {
                            Ok(()) => {
                                self.audio_current_default_id = Some(target.id.clone());
                                self.fishing_hint = format!("✅ 已切換 Windows 預設音訊至：{}", target.label);
                                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                            }
                            Err(err) => {
                                self.fishing_hint = format!("❌ 切換音訊失敗：{}", err);
                                self.push_log(format!("[音訊錯誤] {}", err));
                            }
                        }
                    }
                }
                if ui
                    .add_enabled(
                        self.audio_prev_default_id.is_some(),
                        egui::Button::new("↩️ 還原原本喇叭")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(prev_id) = self.audio_prev_default_id.clone() {
                        match set_default_playback_id(&prev_id) {
                            Ok(()) => {
                                self.audio_current_default_id = Some(prev_id.clone());
                                let lbl = label_for_id(&self.audio_devices, &prev_id).to_owned();
                                self.fishing_hint = format!("✅ 已還原 Windows 預設音訊至：{}", lbl);
                                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                            }
                            Err(err) => {
                                self.fishing_hint = format!("❌ 還原音訊失敗：{}", err);
                                self.push_log(format!("[音訊錯誤] {}", err));
                            }
                        }
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 卡片 1：ESP32-S3 UAC 釣魚即時狀態與遠端控制
        let tel = &self.fishing_telemetry;
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ESP32-S3 UAC 音訊釣魚監控與遠端控制")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge_col = if tel.armed { Palette::GREEN } else { Palette::FG_MUTED };
                    ui.label(
                        RichText::new(if tel.armed { "● 釣魚啟動中" } else { "○ 待命中" })
                            .strong()
                            .color(badge_col),
                    );
                });
            });
            ui.add_space(8.0);

            Self::render_kv_row(ui, "目前狀態", &tel.state, Palette::CYAN, true);
            Self::render_kv_row(
                ui,
                "統計進度",
                &format!(
                    "拋竿 {} 次 ｜ 上鉤 {} 次 ｜ 漏竿 {} 次 ｜ 目標 {} 次",
                    tel.casts, tel.catches, tel.misses, tel.goal
                ),
                Palette::FG,
                false,
            );
            Self::render_kv_row(
                ui,
                "水花音訊峰值 / 閾值",
                &format!(
                    "{} / {}（最近事件：{}）",
                    tel.peak,
                    tel.threshold,
                    if tel.last_event.is_empty() { "—" } else { &tel.last_event }
                ),
                Palette::FG_MUTED,
                false,
            );

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(can_send, egui::Button::new("刷新釣魚狀態")).clicked() {
                    let _ = self.transport.send_command(&cmd_fish_status(), "Fishing.status");
                }
                let stop_btn = egui::Button::new(
                    RichText::new("■ 遠端急停 (fish_stop)").strong().color(Color32::WHITE),
                )
                .fill(Palette::RED);
                if ui.add_enabled(can_send, stop_btn).clicked() {
                    let _ = self.transport.send_command(&cmd_fish_stop(), "Fishing.stop");
                }
                if ui.add_enabled(can_send, egui::Button::new("歸零統計")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_reset_stats(), "Fishing.reset");
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：上釣餌")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("lure"), "Fishing.lure");
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：開物品")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("open"), "Fishing.open");
                }
                if ui.add_enabled(can_send, egui::Button::new("測試：清廢物")).clicked() {
                    let _ = self
                        .transport
                        .send_command(&cmd_fish_action("trash"), "Fishing.trash");
                }
            });
        });

        ui.add_space(10.0);

        // 卡片 2：推送 UAC 釣魚參數（fish_config）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("釣魚參數推送（fish_config）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("拋竿鍵：");
                ui.add(egui::TextEdit::singleline(&mut self.fishing_cfg.cast_key).desired_width(48.0));
                ui.label("水花閾值：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.threshold).range(100..=32767));
                ui.label("目標上鉤（0=不限）：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.goal_catches).range(0..=9999));
                ui.label("上餌間隔(秒)：");
                ui.add(egui::DragValue::new(&mut self.fishing_cfg.lure_interval_sec).range(0..=3600));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let push_btn = egui::Button::new(
                    RichText::new("推送設定至 ESP32").strong().color(Color32::WHITE),
                )
                .fill(Palette::ACCENT);
                if ui.add_enabled(can_send, push_btn).clicked() {
                    match cmd_fish_config(&self.fishing_cfg) {
                        Ok(cmd) => match self.transport.send_command(&cmd, "Fishing.config") {
                            Ok(_) => self.fishing_hint = "已排入 fish_config 指令。".to_owned(),
                            Err(e) => self.fishing_hint = format!("送出失敗：{}", e),
                        },
                        Err(e) => self.fishing_hint = format!("參數錯誤：{}", e),
                    }
                }
                if !self.fishing_hint.is_empty() {
                    ui.label(RichText::new(&self.fishing_hint).color(Palette::GREEN));
                }
            });
        });

        ui.add_space(10.0);

        // 卡片 3：魔獸釣魚與音效巨集範本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("魔獸釣魚與音效切換巨集（一鍵複製）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            for (title, body) in FISHING_MACROS {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong().color(Palette::CYAN));
                    if ui.button("複製巨集").clicked() {
                        ctx.copy_text(body.to_owned());
                        self.fishing_hint = format!("已複製「{}」至剪貼簿。", title);
                    }
                });
                ui.label(RichText::new(body).size(11.5).monospace().color(Palette::FG_MUTED));
                ui.add_space(4.0);
            }
        });
    }

    fn render_profession(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let preset = &PROFESSION_PRESETS[self.prof_preset_idx];
        let running = self.prof_runner.is_running();
        let (sent, total) = self.prof_runner.progress();

        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }

        // 卡片 0（Phase 12）：戰後自動拾取與自動剝皮（非阻塞狀態機，進戰立刻中止）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("🔪 戰後自動拾取與自動剝皮（脫戰觸發、重進戰立刻讓位）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.settings_draft.profession_assist.auto_loot,
                    "戰後自動互動拾取",
                );
                ui.checkbox(
                    &mut self.settings_draft.profession_assist.auto_skin,
                    "拾取後順便自動剝皮",
                );
                ui.label("互動鍵:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.profession_assist.interact_key)
                        .desired_width(42.0),
                );
                ui.label("剝皮鍵(留空同互動):");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_draft.profession_assist.skin_key)
                        .desired_width(42.0),
                );
                ui.label("次數:");
                ui.add(
                    egui::DragValue::new(&mut self.settings_draft.profession_assist.skin_attempts)
                        .range(1..=5),
                );
                if ui
                    .add(
                        egui::Button::new("💾 儲存戰後輔助設定")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let (Some(cfg_path), Some(bdir)) =
                        (self.loaded_config.source_path.clone(), backup_directory())
                    {
                        match save_runtime_settings_safely(
                            &cfg_path,
                            &bdir,
                            &self.settings_draft_profile,
                            &self.settings_draft,
                        ) {
                            Ok(_) => {
                                self.prof_hint = "✅ 已無損儲存戰後自動拾取／剝皮設定（重啟戰鬥循環生效）。".to_owned();
                                self.push_log(format!("[生活專業] {}", self.prof_hint));
                                self.backup_files = list_backups();
                                self.reload_config();
                            }
                            Err(err) => {
                                self.prof_hint = format!("❌ 儲存失敗：{}", err);
                                self.push_log(format!("[生活專業錯誤] {}", err));
                            }
                        }
                    } else {
                        self.prof_hint = "找不到 config.json 或備份目錄，無法存檔。".to_owned();
                    }
                }
            });
            ui.label(
                RichText::new("安全原則：需於遊戲「系統 → 控制」開啟互動鍵與自動拾取；僅在戰鬥持續 ≥ 1.5 秒後脫戰才觸發，中途引到新怪立刻取消。")
                    .size(11.5)
                    .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("⛏️ 採礦／採草＋自動上坐騎：")
                        .size(12.0)
                        .strong()
                        .color(Palette::CYAN),
                );
                ui.label("坐騎鍵:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.gather_mount_key)
                        .desired_width(48.0)
                        .hint_text("如 x"),
                );
                ui.label("讀條等待(ms):");
                ui.add(egui::DragValue::new(&mut self.gather_cast_ms).range(800..=6000));
                let can_send =
                    self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                if ui
                    .add_enabled(
                        can_send && !self.gather_runner.is_pending(),
                        egui::Button::new("⛏️ 立即採集並上坐騎")
                            .fill(Palette::GREEN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let ik = self.settings_draft.profession_assist.interact_key.clone();
                    match self.gather_runner.trigger(
                        Instant::now(),
                        &ik,
                        &self.gather_mount_key,
                        self.gather_cast_ms,
                    ) {
                        Ok((key, will_mount)) => {
                            let payload = json!({ "action": "tap", "key": key });
                            if let Err(err) = self.transport.send_command(&payload, "採集互動鍵") {
                                self.gather_runner.stop();
                                self.prof_hint = format!("送出採集鍵失敗：{}", err);
                            } else if will_mount {
                                self.prof_hint = format!(
                                    "已送出採集鍵 [{}]，將於 {}ms 後自動上坐騎…",
                                    key, self.gather_cast_ms
                                );
                            } else {
                                self.prof_hint = format!(
                                    "已送出採集鍵 [{}]（坐騎鍵留空，略過自動上坐騎）。",
                                    key
                                );
                            }
                            self.push_log(format!("[採集輔助] {}", self.prof_hint));
                        }
                        Err(err) => {
                            self.prof_hint = format!("❌ {}", err);
                        }
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 卡片 1：批量加工節拍器
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("非阻塞批量加工／分解／開箱節拍器")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running {
                        let stop_btn = egui::Button::new(
                            RichText::new("■ 停止節拍器").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::RED);
                        if ui.add(stop_btn).clicked() {
                            self.prof_runner.stop();
                            self.prof_hint = "已手動停止批量加工節拍器。".to_owned();
                        }
                    } else {
                        let start_btn = egui::Button::new(
                            RichText::new("▶ 開始批量節拍").strong().color(Color32::WHITE),
                        )
                        .fill(Palette::ACCENT);
                        if ui.add(start_btn).clicked() {
                            if self.transport.output_mode() == OutputMode::Normal
                                && !self.transport.is_open()
                            {
                                self.prof_hint =
                                    "實機模式請先至「戰鬥主控台」按「初始化 UDP」再啟動。".to_owned();
                            } else {
                                let cnt = self.prof_count_str.trim().parse::<u32>().unwrap_or(0);
                                let ms = self.prof_interval_str.trim().parse::<u32>().unwrap_or(0);
                                match self.prof_runner.start(Instant::now(), &self.prof_key, cnt, ms) {
                                    Ok(()) => {
                                        self.prof_hint = format!(
                                            "已啟動批量節拍：按鍵 [{}]，共 {} 次，間隔 {} ms。",
                                            self.prof_key, cnt, ms
                                        );
                                        self.push_log(format!("[生活專業] {}", self.prof_hint));
                                    }
                                    Err(e) => self.prof_hint = format!("參數錯誤：{}", e),
                                }
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label("觸發按鍵：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_key).desired_width(56.0),
                );
                ui.label("總次數 (1~500)：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_count_str).desired_width(60.0),
                );
                ui.label("間隔 ms (500~30000)：");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.prof_interval_str).desired_width(72.0),
                );
                if running {
                    ui.label(
                        RichText::new(format!("● 執行進度：{}/{}", sent, total))
                            .strong()
                            .color(Palette::GREEN),
                    );
                }
            });
            if !self.prof_hint.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&self.prof_hint).size(12.0).color(Palette::CYAN));
            }
        });

        ui.add_space(10.0);

        // 卡片 2：常用專業巨集範本
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("常用生活專業巨集範本")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);

            let prev_idx = self.prof_preset_idx;
            ui.horizontal(|ui| {
                ui.label("選擇專業：");
                egui::ComboBox::from_id_salt("prof_preset_combo")
                    .selected_text(preset.label)
                    .show_ui(ui, |ui| {
                        for (idx, item) in PROFESSION_PRESETS.iter().enumerate() {
                            ui.selectable_value(&mut self.prof_preset_idx, idx, item.label);
                        }
                    });
                if ui.button("複製巨集").clicked() {
                    ctx.copy_text(preset.macro_text.to_owned());
                    self.prof_hint = format!("已複製「{}」巨集至剪貼簿。", preset.label);
                }
            });
            if self.prof_preset_idx != prev_idx && !running {
                self.prof_interval_str =
                    PROFESSION_PRESETS[self.prof_preset_idx].default_interval_ms.to_string();
            }

            let cur = &PROFESSION_PRESETS[self.prof_preset_idx];
            ui.add_space(6.0);
            ui.label(RichText::new(cur.note).size(12.0).color(Palette::FG_MUTED));
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.label(RichText::new(cur.macro_text).monospace().color(Palette::FG));
                });
        });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        let can_send = self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;

        // 卡片 0（Phase 9）：ESP32 LCD 中文身分同步與主題樣式
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("🖥️ ESP32 LCD 中文身分同步與主題樣式（240×135 ST7789）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("快速套用主題：").size(12.0).color(Palette::FG_MUTED));
                for (idx, preset) in LCD_THEME_PRESETS.iter().enumerate() {
                    let selected = self.lcd_theme_idx == idx;
                    if ui
                        .selectable_label(selected, RichText::new(preset.label).size(12.0))
                        .clicked()
                    {
                        self.lcd_theme_idx = idx;
                    }
                }
                if ui
                    .add_enabled(
                        can_send,
                        egui::Button::new("推送主題至 ESP32")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let preset = &LCD_THEME_PRESETS[self.lcd_theme_idx];
                    let cmd = theme_to_udp_command(preset);
                    match self.transport.send_command(&cmd, "LCD 主題同步") {
                        Ok(_) => {
                            self.hardware_hint = format!("已送出 LCD 主題「{}」。", preset.label);
                            self.push_log(format!("[LCD 同步] {}", self.hardware_hint));
                        }
                        Err(e) => {
                            self.hardware_hint = format!("推送 LCD 主題失敗：{}", e);
                            self.push_log(format!("[LCD 錯誤] {}", e));
                        }
                    }
                }
                if ui
                    .add_enabled(
                        can_send,
                        egui::Button::new("同步目前角色中文至 LCD")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.push_profile_identity_to_lcd();
                }
            });
            ui.label(
                RichText::new("提示：戰鬥循環開啟並連線 ESP32 時，若插件 v4.3 身分色條驗證通過或不符，會自動同步中文點陣至 LCD。")
                    .size(11.5)
                    .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);
            // Phase 14：ESP32-S3 ST7789 (240×135) 所見即所得即時預覽畫布
            ui.horizontal(|ui| {
                ui.label(RichText::new("📺 ST7789 預覽狀態：").size(11.5).color(Palette::FG_MUTED));
                ui.selectable_value(&mut self.lcd_preview_mode, 0, "單體 ST");
                ui.selectable_value(&mut self.lcd_preview_mode, 1, "群怪 AoE");
                ui.selectable_value(&mut self.lcd_preview_mode, 2, "暫停 PAUSED");
            });
            ui.add_space(4.0);
            let preset = &LCD_THEME_PRESETS[self.lcd_theme_idx];
            let (rect, _) = ui.allocate_exact_size(Vec2::new(360.0, 202.0), egui::Sense::hover());
            let painter = ui.painter();
            let to_col = |hex: &str| {
                let (r, g, b) = parse_hex_rgb(hex);
                Color32::from_rgb(r, g, b)
            };
            let bg_c = to_col(preset.bg_color);
            let hdr_c = match self.lcd_preview_mode {
                1 => to_col(preset.aoe_header_color),
                2 => to_col(preset.pause_header_color),
                _ => to_col(preset.st_header_color),
            };
            let key_c = to_col(preset.key_color);
            let stat_c = to_col(preset.stat_color);
            let icon_c = to_col(preset.icon_color);

            painter.rect_filled(rect, CornerRadius::same(6), bg_c);
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(2.0_f32, Palette::BORDER),
                egui::StrokeKind::Outside,
            );
            let hdr_rect = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 38.0));
            painter.rect_filled(hdr_rect, CornerRadius::same(4), hdr_c);
            let mode_tag = match self.lcd_preview_mode {
                1 => "AOE MODE",
                2 => "PAUSED",
                _ => "ST COMBAT",
            };
            let title_str = if preset.title_text.is_empty() {
                mode_tag.to_owned()
            } else {
                format!("{}  ·  {}", preset.title_text, mode_tag)
            };
            painter.text(
                egui::pos2(rect.min.x + 12.0, rect.min.y + 19.0),
                egui::Align2::LEFT_CENTER,
                title_str,
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
            if let Some(bm) = icon_bitmap(preset.icon) {
                let px_sz = 2.0_f32;
                let ox = rect.max.x - 44.0;
                let oy = rect.min.y + 52.0;
                for (row_i, row) in bm.iter().enumerate() {
                    for (col_i, ch) in row.chars().enumerate() {
                        if ch == '#' {
                            let dot = egui::Rect::from_min_size(
                                egui::pos2(ox + col_i as f32 * px_sz, oy + row_i as f32 * px_sz),
                                Vec2::splat(px_sz),
                            );
                            painter.rect_filled(dot, 0.0, icon_c);
                        }
                    }
                }
            }
            let key_display = format!("{}3", preset.key_prefix);
            painter.text(
                egui::pos2(rect.min.x + 18.0, rect.min.y + 98.0),
                egui::Align2::LEFT_CENTER,
                key_display,
                egui::FontId::monospace(36.0),
                key_c,
            );
            painter.text(
                egui::pos2(rect.min.x + 18.0, rect.max.y - 36.0),
                egui::Align2::LEFT_CENTER,
                "APM: 48   RATE: 40Hz   OK: 128",
                egui::FontId::monospace(12.0),
                stat_c,
            );
            painter.text(
                egui::pos2(rect.min.x + 18.0, rect.max.y - 16.0),
                egui::Align2::LEFT_CENTER,
                "ESP32-S3 ST7789 240x135 PREVIEW",
                egui::FontId::monospace(10.0),
                Palette::FG_MUTED,
            );
        });
        ui.add_space(10.0);

        // 若使用者切換了角色設定檔，自動把參數編輯草稿同步至新角色
        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }

        // 卡片 0.5（Phase 11）：實戰安全防護、進階戰術與小隊補師圖形化編輯器（無損安全存檔）
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("⚙️ 實戰防護、進階戰術與小隊補師參數編輯器（自動備份＋無損存檔）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.label(
                RichText::new(format!(
                    "目前編輯角色：{}（存檔前會強制先備份至 backups/，並 100% 保留 Python 專屬欄位）",
                    if self.settings_draft_profile.is_empty() {
                        "—"
                    } else {
                        &self.settings_draft_profile
                    }
                ))
                .size(11.5)
                .color(Palette::FG_MUTED),
            );
            ui.add_space(6.0);

            // 分區 1：三大安全防護
            egui::CollapsingHeader::new(
                RichText::new("🛡️ 三大實戰安全防護（心跳／角色身分／施法防打斷）")
                    .size(12.5)
                    .strong()
                    .color(Palette::CYAN),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.heartbeat_guard.enabled, "啟用心跳監控");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.y).range(-100000..=100000));
                    ui.label("容差:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.tolerance).range(0..=100));
                    ui.label("逾時(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.heartbeat_guard.timeout_ms).range(100..=5000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.identity_guard.enabled, "啟用角色身分比對");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.y).range(-100000..=100000));
                    ui.label("容差:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.tolerance).range(0..=42));
                    ui.label("確認次數:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.identity_guard.confirm_reads).range(1..=10));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.cast_guard.enabled, "啟用施法防打斷");
                    egui::ComboBox::from_id_salt("cast_guard_mode_cb")
                        .selected_text(&self.settings_draft.cast_guard.mode)
                        .width(96.0)
                        .show_ui(ui, |ui| {
                            for m in ["dark", "brightness", "color"] {
                                ui.selectable_value(
                                    &mut self.settings_draft.cast_guard.mode,
                                    m.to_owned(),
                                    m,
                                );
                            }
                        });
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.y).range(-100000..=100000));
                    ui.label("門檻:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.cast_guard.threshold).range(0..=255));
                    ui.label("穿插鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.cast_guard.allow_keys)
                            .desired_width(64.0)
                            .hint_text("如 2,5"),
                    );
                });
            });

            // 分區 2：五大進階戰術
            egui::CollapsingHeader::new(
                RichText::new("⚔️ 進階戰術（緊急反射／優先驅散／王戰順位／獵人印記）")
                    .size(12.5)
                    .strong()
                    .color(Palette::GOLD),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.reflex_guard.lowhp_enabled, "低血保命");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.reflex_guard.lowhp_key)
                            .desired_width(48.0),
                    );
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.reflex_guard.lowhp_cooldown_ms).range(200..=30000));
                    ui.separator();
                    ui.checkbox(&mut self.settings_draft.reflex_guard.interrupt_enabled, "自動斷法");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.reflex_guard.interrupt_key)
                            .desired_width(48.0),
                    );
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.reflex_guard.interrupt_cooldown_ms).range(200..=30000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.dispel_guard.enabled, "優先驅散");
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.dispel_guard.key)
                            .desired_width(48.0),
                    );
                    ui.label("冷卻(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.dispel_guard.cooldown_ms).range(300..=15000));
                    ui.separator();
                    ui.checkbox(&mut self.settings_draft.boss_priority.enabled, "王戰自動切順位");
                    ui.label("X:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.boss_priority.x).range(-100000..=100000));
                    ui.label("Y:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.boss_priority.y).range(-100000..=100000));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("獵人印記模式：");
                    egui::ComboBox::from_id_salt("hunter_mark_mode_cb")
                        .selected_text(&self.settings_draft.hunter_mark.hunter_mark_mode)
                        .width(105.0)
                        .show_ui(ui, |ui| {
                            for m in ["off", "pre_combat", "post_combat"] {
                                ui.selectable_value(
                                    &mut self.settings_draft.hunter_mark.hunter_mark_mode,
                                    m.to_owned(),
                                    m,
                                );
                            }
                        });
                    ui.label("鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.hunter_mark.hunter_mark_key)
                            .desired_width(36.0),
                    );
                    ui.label("重試(ms):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.hunter_mark.hunter_mark_retry_ms).range(1..=60000));
                    ui.label("上限次數:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.hunter_mark.hunter_mark_max_attempts).range(1..=10));
                });
            });

            // 分區 3：5 人小隊補師與支援
            egui::CollapsingHeader::new(
                RichText::new("💚 5 人小隊補師與隊友支援（策略／血線／按鍵／ROI）")
                    .size(12.5)
                    .strong()
                    .color(Palette::GREEN),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.settings_draft.party_support.enabled, "啟用小隊補師／支援");
                    ui.label("策略:");
                    egui::ComboBox::from_id_salt("party_strategy_cb")
                        .selected_text(&self.settings_draft.party_support.strategy)
                        .width(130.0)
                        .show_ui(ui, |ui| {
                            for st in ["holy", "direct_heal", "discipline", "preventive_heal", "ally_utility"] {
                                ui.selectable_value(
                                    &mut self.settings_draft.party_support.strategy,
                                    st.to_owned(),
                                    st,
                                );
                            }
                        });
                    ui.label("急補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.emergency_pct).range(5..=100));
                    ui.label("單補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.heal_pct).range(5..=100));
                    ui.label("群補%:");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.aoe_pct).range(5..=100));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("急補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.emergency_key).desired_width(42.0));
                    ui.label("單補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.heal_key).desired_width(42.0));
                    ui.label("群補鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.aoe_key).desired_width(42.0));
                    ui.label("盾/HoT鍵:");
                    ui.add(egui::TextEdit::singleline(&mut self.settings_draft.party_support.shield_key).desired_width(42.0));
                    ui.label("協助目標鍵:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.party_support.assist_key)
                            .desired_width(48.0)
                            .hint_text("留空停用"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("小隊框架 ROI (left,top,w,h):");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.party_scanner.roi)
                            .desired_width(140.0),
                    );
                    ui.label("標題列(px):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_scanner.header_px).range(0..=120));
                    ui.label("指定槽位(0=自動):");
                    ui.add(egui::DragValue::new(&mut self.settings_draft.party_support.support_slot).range(0..=5));
                });
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        egui::Button::new("💾 驗證並無損儲存至 config.json")
                            .fill(Palette::GREEN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let Some(cfg_path) = self.loaded_config.source_path.clone() else {
                        self.settings_save_hint = "找不到 python/config.json，無法存檔。".to_owned();
                        return;
                    };
                    let Some(bdir) = backup_directory() else {
                        self.settings_save_hint = "找不到 backups 備份目錄，為確保安全已中止存檔。".to_owned();
                        return;
                    };
                    match save_runtime_settings_safely(
                        &cfg_path,
                        &bdir,
                        &self.settings_draft_profile,
                        &self.settings_draft,
                    ) {
                        Ok(backup_path) => {
                            let bname = backup_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("備份完成");
                            let running_note = if self.vision.is_combat_running() {
                                "（戰鬥循環執行中，重啟循環即可套用新參數）"
                            } else {
                                ""
                            };
                            self.settings_save_hint = format!(
                                "✅ 已驗證並無損存檔！自動備份：{}{}",
                                bname, running_note
                            );
                            self.push_log(format!("[安全存檔] {}", self.settings_save_hint));
                            self.backup_files = list_backups();
                            self.reload_config();
                        }
                        Err(err) => {
                            self.settings_save_hint = format!("❌ 存檔中止：{}", err);
                            self.push_log(format!("[安全存檔失敗] {}", err));
                        }
                    }
                }
                if ui
                    .add(
                        egui::Button::new("↺ 還原為目前設定檔")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.sync_settings_draft_from_active();
                    self.settings_save_hint = "已還原為目前 config.json 內的設定值。".to_owned();
                }
            });
            if !self.settings_save_hint.is_empty() {
                ui.add_space(4.0);
                let col = if self.settings_save_hint.starts_with('❌') {
                    Palette::RED
                } else {
                    Palette::GREEN
                };
                ui.label(RichText::new(&self.settings_save_hint).size(11.5).color(col));
            }
        });
        ui.add_space(10.0);

        // 卡片 1：區網探索 ESP32 裝置
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("區網自動探索 ESP32（UDP Discover）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let scan_btn = egui::Button::new(
                        RichText::new(if self.lan_discoverer.scanning {
                            "掃描中…"
                        } else {
                            "掃描區網 ESP32"
                        })
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .fill(Palette::ACCENT);
                    if ui
                        .add_enabled(!self.lan_discoverer.scanning, scan_btn)
                        .clicked()
                    {
                        let port = self.udp_port_str.trim().parse::<u16>().unwrap_or(8888);
                        self.lan_discoverer.start_scan(port);
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(&self.lan_discoverer.status)
                    .size(12.0)
                    .color(Palette::FG_MUTED),
            );
            let mut apply_ip: Option<(String, u16)> = None;
            for dev in &self.lan_discoverer.devices {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("● {}:{} — {}", dev.ip, dev.port, dev.summary))
                            .color(Palette::GREEN),
                    );
                    if ui
                        .add_enabled(!self.transport.is_open(), egui::Button::new("套用此 IP"))
                        .clicked()
                    {
                        apply_ip = Some((dev.ip.clone(), dev.port));
                    }
                });
            }
            if let Some((ip, port)) = apply_ip {
                self.udp_host = ip.clone();
                self.udp_port_str = port.to_string();
                self.hardware_hint = format!("已套用 ESP32 IP：{}:{}", ip, port);
            }
        });

        ui.add_space(10.0);

        // 卡片 2：LCD 顯示測試與 Wi-Fi 設定推送
        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new("ESP32 LCD 測試與 Wi-Fi 設定（密碼不寫入日誌）")
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("LCD 測試訊息：");
                ui.add(egui::TextEdit::singleline(&mut self.lcd_test_msg).desired_width(220.0));
                if ui.add_enabled(can_send, egui::Button::new("發送 LCD 測試")).clicked() {
                    match cmd_lcd_test(&self.lcd_test_msg) {
                        Ok(cmd) => match self.transport.send_command(&cmd, "Hardware.lcd_test") {
                            Ok(_) => self.hardware_hint = "已發送 LCD 測試訊息。".to_owned(),
                            Err(e) => self.hardware_hint = format!("送出失敗：{}", e),
                        },
                        Err(e) => self.hardware_hint = format!("格式錯誤：{}", e),
                    }
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Wi-Fi SSID：");
                ui.add(egui::TextEdit::singleline(&mut self.wifi_ssid).desired_width(150.0));
                ui.label("密碼：");
                ui.add(
                    egui::TextEdit::singleline(&mut self.wifi_password)
                        .password(true)
                        .desired_width(150.0),
                );
                if ui.add_enabled(can_send, egui::Button::new("推送 Wi-Fi 設定")).clicked() {
                    match cmd_wifi_set(&self.wifi_ssid, &self.wifi_password) {
                        Ok(cmd) => match self.transport.send_command(&cmd, "Hardware.wifi_set") {
                            Ok(_) => {
                                self.wifi_password.clear();
                                self.hardware_hint =
                                    "已排入 Wi-Fi 設定（密碼已從記憶體清除且未記錄於日誌）。".to_owned();
                            }
                            Err(e) => self.hardware_hint = format!("送出失敗：{}", e),
                        },
                        Err(e) => self.hardware_hint = format!("格式錯誤：{}", e),
                    }
                }
            });

            if !self.hardware_hint.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(&self.hardware_hint).color(Palette::CYAN));
            }
        });

        ui.add_space(10.0);

        // 卡片 3：設定檔安全備份（不覆寫原檔）
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("python/config.json 安全備份快照（唯讀建立新檔）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("重新整理備份清單").clicked() {
                        self.backup_files = list_backups();
                    }
                    if ui.button("立即建立備份快照").clicked() {
                        if let (Some(src), Some(dir)) =
                            (&self.loaded_config.source_path, backup_directory())
                        {
                            match create_safe_config_backup(src, &dir) {
                                Ok(out) => {
                                    self.backup_files = list_backups();
                                    self.hardware_hint =
                                        format!("已建立備份：{}", out.display());
                                    self.push_log(format!("[備份] 已建立 {}", out.display()));
                                }
                                Err(e) => self.hardware_hint = format!("備份失敗：{}", e),
                            }
                        } else {
                            self.hardware_hint = "找不到 python/config.json 來源檔案。".to_owned();
                        }
                    }
                });
            });
            ui.add_space(6.0);
            if self.backup_files.is_empty() {
                ui.label(RichText::new("目前備份目錄尚無備份檔。").color(Palette::FG_MUTED));
            } else {
                for p in self.backup_files.iter().take(8) {
                    ui.label(
                        RichText::new(format!("  • {}", p.display()))
                            .size(11.5)
                            .monospace()
                            .color(Palette::FG_MUTED),
                    );
                }
            }
        });
    }

    fn render_reports(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let refresh_btn = egui::Button::new(
                RichText::new("重新掃描戰鬥紀錄").strong().color(Color32::WHITE),
            )
            .fill(Palette::ACCENT);
            if ui.add(refresh_btn).clicked() {
                self.fight_files = list_fight_files();
                self.selected_fight_idx = 0;
                self.current_report = self.fight_files.first().map(|p| analyze_fight_file(p));
                self.report_hint = format!("已掃描到 {} 筆戰鬥紀錄。", self.fight_files.len());
            }

            if !self.fight_files.is_empty() {
                let prev = self.selected_fight_idx;
                let cur_name = self.fight_files[self.selected_fight_idx]
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("fight");
                egui::ComboBox::from_id_salt("fight_report_selector")
                    .selected_text(cur_name)
                    .show_ui(ui, |ui| {
                        for (idx, p) in self.fight_files.iter().enumerate() {
                            let label = p.file_name().and_then(|n| n.to_str()).unwrap_or("fight");
                            ui.selectable_value(&mut self.selected_fight_idx, idx, label);
                        }
                    });
                if self.selected_fight_idx != prev {
                    self.current_report = Some(analyze_fight_file(&self.fight_files[self.selected_fight_idx]));
                }
            }

            let mut want_push_lcd = false;
            if let Some(rep) = &self.current_report {
                if ui.button("複製戰報摘要").clicked() {
                    ctx.copy_text(format_report_text(rep));
                    self.report_hint = "已複製戰鬥報告摘要至剪貼簿。".to_owned();
                }
                let can_send =
                    self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                if ui
                    .add_enabled(
                        can_send && rep.error.is_none(),
                        egui::Button::new("📺 推播結算至 ESP32 LCD")
                            .fill(Palette::BG_BTN)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    want_push_lcd = true;
                }
            }
            ui.checkbox(&mut self.auto_push_summary_lcd, "戰後自動推播 LCD");
            if want_push_lcd {
                if let Some(rep) = self.current_report.clone() {
                    self.push_report_to_lcd(&rep);
                }
            }
            if !self.report_hint.is_empty() {
                ui.label(RichText::new(&self.report_hint).color(Palette::GREEN));
            }
        });

        ui.add_space(10.0);

        // Phase 16：直接解析魔獸 `_retail_\Logs\WoWCombatLog-*.txt` 最新一場真實傷害戰報
        card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("⚔️ 魔獸 WoWCombatLog 最新一場真實傷害分析（唯讀尾端 4MB）")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                if ui
                    .add(
                        egui::Button::new("讀取最新 WoWCombatLog")
                            .fill(Palette::ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    if let Some(path) = find_latest_combatlog_file() {
                        let parsed = analyze_combatlog_file(&path);
                        self.report_hint = format!("已解析魔獸戰報：{}", parsed.file_name);
                        self.wow_combatlog_report = Some(parsed);
                    } else {
                        self.report_hint = "找不到魔獸 _retail_\\Logs\\WoWCombatLog-*.txt（請確認遊戲內已執行 /combatlog）。".to_owned();
                    }
                }
                let can_send =
                    self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                let mut push_cl = false;
                if let Some(cl) = &self.wow_combatlog_report {
                    if ui
                        .add_enabled(
                            can_send && cl.error.is_none(),
                            egui::Button::new("📺 推播真實 DPS 至 ESP32 LCD")
                                .fill(Palette::BG_BTN)
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        push_cl = true;
                    }
                }
                if push_cl {
                    if let Some(cl) = self.wow_combatlog_report.clone() {
                        let (zh, ascii) = build_lcd_items_from_combatlog(&cl);
                        let cmds = combat_summary_commands(&zh, &ascii, "真實戰報", 6000);
                        for cmd in &cmds {
                            let _ = self.transport.send_command(cmd, "LCD 真實戰報");
                        }
                        self.report_hint = "已推播 WoWCombatLog 真實傷害結算至 ESP32 LCD。".to_owned();
                    }
                }
            });
            if let Some(cl) = &self.wow_combatlog_report {
                ui.add_space(6.0);
                if let Some(err) = &cl.error {
                    Self::render_kv_row(ui, "解析提示", err, Palette::GOLD, false);
                } else {
                    Self::render_kv_row(
                        ui,
                        "角色 / 時長 / 真實 DPS",
                        &format!(
                            "{}  ｜  {:.1} 秒  ｜  {:.0} DPS（總傷 {:.0}）",
                            cl.player_name, cl.duration_s, cl.dps, cl.total_damage
                        ),
                        Palette::GREEN,
                        true,
                    );
                    Self::render_kv_row(
                        ui,
                        "爆擊率 / 斷法數",
                        &format!(
                            "{:.1}%（{}/{} 次）  ｜  成功斷法 {} 次",
                            cl.crit_pct, cl.crit_hits, cl.total_hits, cl.interrupts_done
                        ),
                        Palette::CYAN,
                        false,
                    );
                    if !cl.top_spells.is_empty() {
                        let sp_str = cl
                            .top_spells
                            .iter()
                            .map(|(n, d, c)| format!("{} ({:.0} / {}次)", n, d, c))
                            .collect::<Vec<_>>()
                            .join("  ｜  ");
                        Self::render_kv_row(ui, "傷害前 4 名技能", &sp_str, Palette::FG, false);
                    }
                }
            }
        });
        ui.add_space(10.0);

        let Some(rep) = &self.current_report else {
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("尚未在 python/combat_logs/ 偵測到 fight_*.jsonl 戰鬥紀錄檔。")
                        .color(Palette::FG_MUTED),
                );
            });
            return;
        };

        card_frame().show(ui, |ui| {
            ui.label(
                RichText::new(format!("戰鬥效能總覽 — {}", rep.file_name))
                    .size(14.0)
                    .strong()
                    .color(Palette::FG),
            );
            ui.add_space(6.0);
            if let Some(err) = &rep.error {
                Self::render_kv_row(ui, "解析錯誤", err, Palette::RED, false);
                return;
            }
            Self::render_kv_row(ui, "職業 / 專精", &rep.class_spec, Palette::FG, false);
            Self::render_kv_row(
                ui,
                "時長 / 送鍵 / APM",
                &format!(
                    "{:.1} 秒  ｜  {} 次  ｜  {:.1} APM",
                    rep.duration_s, rep.total_dispatches, rep.apm
                ),
                Palette::ACCENT,
                true,
            );
            Self::render_kv_row(
                ui,
                "深度效率 (GCD 利用率)",
                &format!(
                    "有效施放 {} 次（{:.1} CPM） ｜ 利用率 {:.1}%（基準 GCD {:.1}s）",
                    rep.effective_casts, rep.casts_per_min, rep.utilization_pct, rep.gcd_s
                ),
                if rep.utilization_pct >= 80.0 {
                    Palette::GREEN
                } else if rep.utilization_pct >= 55.0 {
                    Palette::GOLD
                } else {
                    Palette::RED
                },
                true,
            );
            if let Some(dps) = rep.combatlog_dps {
                let dmg_line = format!(
                    "DPS {:.0}  ｜  總傷 {:.0}  ｜  爆擊 {:.1}%  ｜  斷法 {} 次",
                    dps,
                    rep.combatlog_total_dmg.unwrap_or(0.0),
                    rep.combatlog_crit_pct.unwrap_or(0.0),
                    rep.combatlog_interrupts.unwrap_or(0)
                );
                Self::render_kv_row(ui, "CombatLog 傷害摘要", &dmg_line, Palette::CYAN, true);
            }
            if !rep.spam_keys.is_empty() {
                let spam_str = rep
                    .spam_keys
                    .iter()
                    .map(|(k, n)| format!("[{}] 多按 {} 次", k, n))
                    .collect::<Vec<_>>()
                    .join("、");
                Self::render_kv_row(ui, "重按浪費偵測", &spam_str, Palette::GOLD, false);
            }
            if !rep.suggestions.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("💡 循環優化建議：")
                        .size(12.5)
                        .strong()
                        .color(Palette::CYAN),
                );
                for tip in &rep.suggestions {
                    ui.label(RichText::new(format!("  • {}", tip)).size(12.0).color(Palette::FG));
                }
            }
            Self::render_kv_row(
                ui,
                "ESP32 ACK 統計",
                &format!("成功 {} 次  ／  錯誤 {} 次", rep.ack_ok, rep.ack_err),
                if rep.ack_err == 0 { Palette::GREEN } else { Palette::GOLD },
                false,
            );
            Self::render_kv_row(
                ui,
                "空轉區段 (>1.8s)",
                &format!(
                    "{} 次（最長空轉 {:.2} 秒 · 總掃描幀 {} · 略過壞行 {}）",
                    rep.idle_gaps, rep.max_idle_gap_s, rep.total_frames, rep.skipped_lines
                ),
                if rep.idle_gaps == 0 { Palette::GREEN } else { Palette::GOLD },
                false,
            );
        });

        if !rep.per_key.is_empty() {
            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("各鍵位送出次數與佔比")
                        .size(14.0)
                        .strong()
                        .color(Palette::FG),
                );
                ui.add_space(8.0);
                for (key, cnt) in &rep.per_key {
                    let ratio = if rep.total_dispatches > 0 {
                        (*cnt as f32) / (rep.total_dispatches as f32)
                    } else {
                        0.0
                    };
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [90.0, 18.0],
                            egui::Label::new(RichText::new(format!("鍵 [{}]", key)).strong()),
                        );
                        ui.add(
                            egui::ProgressBar::new(ratio)
                                .desired_width(280.0)
                                .text(format!("{} 次 ({:.1}%)", cnt, ratio * 100.0)),
                        );
                    });
                }
            });
        }
    }

    fn render_page_body(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        match self.active_page {
            Page::Dashboard => self.render_dashboard(ui),
            Page::Fishing => self.render_fishing(ctx, ui),
            Page::Profession => self.render_profession(ctx, ui),
            Page::Skills => self.render_skills(ctx, ui),
            Page::Settings => self.render_settings(ui),
            Page::Reports => self.render_reports(ctx, ui),
            Page::Versions => self.render_versions(ctx, ui),
        }
    }

    /// 手動將目前選中的設定檔角色名稱／職業／專精渲染為中文點陣並送至 ESP32 LCD
    fn push_profile_identity_to_lcd(&mut self) {
        let Some(sum) = self.active_profile_summary() else {
            self.hardware_hint = "尚未載入任何設定檔，無法同步 LCD。".to_owned();
            return;
        };
        let cls_zh = class_key_zh(&sum.selected_class);
        let cmds = identity_commands(&sum.profile_name, cls_zh, &sum.selected_spec, "");
        let mut sent = 0usize;
        for cmd in &cmds {
            if let Err(e) = self.transport.send_command(cmd, "LCD 角色點陣") {
                self.hardware_hint = format!("同步中文角色至 LCD 失敗：{}", e);
                self.push_log(format!("[LCD 錯誤] {}", e));
                return;
            }
            sent += 1;
        }
        self.hardware_hint = format!(
            "已同步角色「{}（{}／{}）」至 ESP32 LCD（{} 筆點陣指令）。",
            sum.profile_name, cls_zh, sum.selected_spec, sent
        );
        self.push_log(format!("[LCD 同步] {}", self.hardware_hint));
    }

    /// 戰鬥中依 IdentityGuard 狀態自動同步中文角色或「職業不符」警示至 ESP32 LCD（具去重快取）
    fn sync_lcd_identity_if_needed(&mut self) {
        if !self.transport.is_open() || !self.vision.is_combat_running() {
            return;
        }
        let snap = self.vision.snapshot();
        let sf = &snap.safety;
        match sf.identity_state {
            IdentityState::Match if !sf.identity_summary.is_empty() => {
                let key = format!("match:{}", sf.identity_summary);
                if self.lcd_last_identity_key == key {
                    return;
                }
                self.lcd_last_identity_key = key;
                let parts: Vec<&str> = sf.identity_summary.split('／').collect();
                let name = parts.first().copied().unwrap_or("");
                let cls_zh = parts.get(1).copied().unwrap_or("");
                let spec_zh = parts.get(2).copied().unwrap_or("");
                let hero = parts.get(3).copied().unwrap_or("");
                for cmd in identity_commands(name, cls_zh, spec_zh, hero) {
                    let _ = self.transport.send_command(&cmd, "LCD 自動同步身分");
                }
                self.push_log(format!("[LCD 自動同步] 已推送角色：{}", sf.identity_summary));
            }
            IdentityState::Mismatch => {
                let key = format!("mismatch:{}", sf.identity_summary);
                if self.lcd_last_identity_key == key {
                    return;
                }
                self.lcd_last_identity_key = key;
                let expected = self
                    .active_profile_summary()
                    .map(|s| format!("{}／{}", class_key_zh(&s.selected_class), s.selected_spec))
                    .unwrap_or_else(|| "未知設定".to_owned());
                for cmd in mismatch_commands(&sf.identity_summary, &expected) {
                    let _ = self.transport.send_command(&cmd, "LCD 身分不符警示");
                }
                self.push_log("[LCD 自動同步] 已推送「職業不符」紅色警示至 ESP32 螢幕。");
            }
            _ => {}
        }
    }

    /// 繪製實戰置頂懸浮小視窗（Mini HUD，原生無邊框置頂 Immediate Viewport）
    fn render_mini_hud_viewport(&mut self, ctx: &egui::Context) {
        if !self.mini_hud_open {
            return;
        }
        let expanded = self.mini_hud_expanded;
        let width = if expanded { 575.0 } else { 155.0 };
        let height = if expanded { 68.0 } else { 38.0 };

        let vp_id = egui::ViewportId::from_hash_of("esp32_rust_mini_hud");
        let builder = egui::ViewportBuilder::default()
            .with_title("ESP32 迷你控制列")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_inner_size([width, height]);

        ctx.show_viewport_immediate(vp_id, builder, |hud_ctx, _class| {
            let running = self.vision.is_combat_running();
            let is_dry = self.transport.output_mode() == OutputMode::DryRun;
            let aoe_on = self.vision.is_aoe_active();
            let vsnap = self.vision.snapshot();

            let (mon_text, mon_bg, border_col) = if running {
                if is_dry {
                    ("● DRY", Color32::from_rgb(0x7f, 0x1d, 0x1d), Palette::RED)
                } else if aoe_on {
                    ("🔥 AoE", Color32::from_rgb(0xc2, 0x41, 0x0c), Palette::GOLD)
                } else {
                    ("● 監控中", Color32::from_rgb(0x15, 0x80, 0x3d), Palette::GREEN)
                }
            } else {
                ("▶ 監控", Palette::BG_BTN, Palette::BORDER)
            };

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x16, 0x1b, 0x26))
                        .stroke(Stroke::new(2.0_f32, border_col))
                        .inner_margin(egui::Margin::symmetric(6, 5)),
                )
                .show(hud_ctx, |ui| {
                    ui.horizontal(|ui| {
                        // 左側拖曳把手（按住拖曳移動懸浮列）
                        let grip = ui.add(
                            egui::Label::new(
                                RichText::new("⠿").size(13.0).strong().color(Palette::FG_MUTED),
                            )
                            .sense(egui::Sense::drag()),
                        );
                        if grip.drag_started() {
                            hud_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(mon_text)
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(mon_bg)
                                .corner_radius(CornerRadius::same(4)),
                            )
                            .clicked()
                        {
                            self.toggle_combat_loop();
                        }

                        if expanded {
                            let aoe_btn_txt = if aoe_on { "🔥 AoE" } else { "🎯 單體" };
                            let aoe_btn_bg = if aoe_on {
                                Color32::from_rgb(0xc2, 0x41, 0x0c)
                            } else {
                                Palette::BG_BTN
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(aoe_btn_txt)
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(aoe_btn_bg)
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                let next = self.vision.toggle_aoe();
                                self.push_log(format!(
                                    "[迷你列] 已切換為：{}",
                                    if next { "群怪 AoE" } else { "單體模式" }
                                ));
                            }

                            // 迷你列一鍵場景快選（單刷／副本／木樁）
                            for sc_id in ["solo", "dungeon", "dummy"] {
                                if let Some(sc) = find_scene(sc_id) {
                                    let is_cur = self.active_scene_id == sc.id;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(sc.short_label)
                                                    .size(10.5)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(if is_cur {
                                                Palette::ACCENT
                                            } else {
                                                Palette::BG_BTN
                                            })
                                            .corner_radius(CornerRadius::same(4)),
                                        )
                                        .clicked()
                                    {
                                        self.apply_scene_mode(sc.id);
                                    }
                                }
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⟳ 重載")
                                            .size(10.5)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(if self.reload_prompter.is_pending() {
                                        Palette::GOLD
                                    } else {
                                        Palette::BG_BTN
                                    })
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .on_hover_text("安全切回魔獸且脫戰時送出 Ctrl+Shift+F11 觸發重新載入確認")
                                .clicked()
                            {
                                let esp_ready = self.transport.is_open()
                                    && self.transport.output_mode() == OutputMode::Normal;
                                match self.reload_prompter.request(
                                    "迷你列：遊戲重新載入",
                                    esp_ready,
                                    Instant::now(),
                                ) {
                                    Ok(()) => self.push_log("[遊戲重載] 已排程，切回魔獸且脫戰將自動跳出重新載入確認。"),
                                    Err(msg) => self.push_log(format!("[遊戲重載] {}", msg)),
                                }
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⛔ 急停")
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Palette::RED)
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                self.stop_all();
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("✕").size(11.0).color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.mini_hud_open = false;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if expanded { "◂" } else { "▸" })
                                            .size(12.0)
                                            .color(Palette::FG_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.mini_hud_expanded = !self.mini_hud_expanded;
                            }
                        });
                    });

                    if expanded {
                        ui.add_space(2.0);
                        let status_line = if running {
                            let boss_tag = if vsnap.tactics.boss_mode_active {
                                "｜王戰"
                            } else {
                                ""
                            };
                            format!(
                                "心跳:{} ｜ 身分:{} {} ｜ Grab:{:.1}ms",
                                vsnap.safety.heartbeat_state.label(),
                                vsnap.safety.identity_state.label(),
                                boss_tag,
                                vsnap.avg_grab_ms
                            )
                        } else {
                            "待命中（拖曳 ⠿ 移動，點 ▶ 立即啟動戰鬥循環）".to_owned()
                        };
                        ui.label(RichText::new(status_line).size(10.5).color(Palette::FG_MUTED));
                    }
                });

            if hud_ctx.input(|i| i.viewport().close_requested()) {
                self.mini_hud_open = false;
            }
        });
    }
}

impl eframe::App for ControllerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.last_frame_ms = ctx.input(|i| i.stable_dt * 1000.0);
        self.poll_transport_events();
        self.poll_vision_and_f8_events();
        self.sync_lcd_identity_if_needed();
        let _ = self.lan_discoverer.poll();
        if let Some((key, idx, total)) = self.prof_runner.poll_due(Instant::now()) {
            let payload = json!({ "action": "tap", "key": key });
            let src = format!("Profession ({}/{})", idx, total);
            if let Err(err) = self.transport.send_command(&payload, &src) {
                self.push_log(format!("[生活專業錯誤] {}", err));
                self.prof_runner.stop();
            }
            if idx >= total {
                self.prof_hint = format!("批量節拍已完成（共 {} 次）。", total);
                self.push_log(format!("[生活專業] {}", self.prof_hint));
            }
        }

        if let Some(mount_key) = self.gather_runner.poll_mount(Instant::now()) {
            let payload = json!({ "action": "tap", "key": mount_key });
            match self.transport.send_command(&payload, "採集自動上坐騎") {
                Ok(_) => {
                    self.prof_hint = format!("✅ 讀條結束，已送出坐騎鍵 [{}]！", mount_key);
                    self.push_log(format!("[採集輔助] {}", self.prof_hint));
                }
                Err(err) => {
                    self.prof_hint = format!("送出坐騎鍵失敗：{}", err);
                    self.push_log(format!("[採集錯誤] {}", err));
                }
            }
        }

        if self.reload_prompter.is_pending() {
            let esp_ready =
                self.transport.is_open() && self.transport.output_mode() == OutputMode::Normal;
            let wow_fg = is_wow_foreground_now();
            let in_combat = self
                .vision
                .snapshot()
                .decision
                .as_ref()
                .map(|d| d.node_combat)
                .unwrap_or(false);
            match self
                .reload_prompter
                .tick(esp_ready, wow_fg, in_combat, Instant::now())
            {
                ReloadTickResult::Idle => {}
                ReloadTickResult::Waiting(msg)
                | ReloadTickResult::TimedOut(msg)
                | ReloadTickResult::AbortedDisconnected(msg) => {
                    self.push_log(format!("[遊戲重載] {}", msg));
                }
                ReloadTickResult::DispatchKey { reason, key } => {
                    let payload = json!({ "action": "tap", "key": key });
                    match self.transport.send_command(&payload, "Game_Reload_Prompt") {
                        Ok(_) => self.push_log(format!(
                            "[遊戲重載] 🔁 {}：已送出 {}，請於遊戲點「立即重新載入」。",
                            reason, key
                        )),
                        Err(err) => self.push_log(format!("[遊戲重載錯誤] {}", err)),
                    }
                }
            }
        }

        if self.vision.is_running()
            || self.f8_listener.is_running()
            || self.prof_runner.is_running()
            || self.gather_runner.is_pending()
            || self.reload_prompter.is_pending()
            || self.lan_discoverer.scanning
        {
            // 視覺監控、戰鬥循環、批量加工或區網掃描運作中，每 50ms 刷新一次
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            // 維持輕量輪詢（150ms），確保全域 Delete / AoE 熱鍵在背景未聚焦時也能即時響應
            ctx.request_repaint_after(Duration::from_millis(150));
        }

        self.render_sidebar(ctx);
        self.render_statusbar(ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_APP)
                    .inner_margin(egui::Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| {
                self.render_header(ui);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.render_page_body(ctx, ui);
                });
            });

        self.render_mini_hud_viewport(ctx);

        // Phase 17：互動式快速上手導覽與完整快捷鍵一覽彈窗
        if self.show_guide_modal {
            let mut open = self.show_guide_modal;
            egui::Window::new("❓ ESP32 Rust 主控台 — 快速導覽與快捷鍵一覽")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(520.0)
                .show(ctx, |ui| {
                    ui.label(RichText::new("🚀 五步快速上手：").strong().color(Palette::CYAN));
                    ui.label("1. 到「版本資訊」確認 ESP32 韌體與魔獸插件皆為最新（可一鍵同步插件）。");
                    ui.label("2. 維持預設「Dry Run 安全模式」，切進魔獸按 Delete 啟動，確認心跳綠燈與角色身分正確。");
                    ui.label("3. 點右上角「📌 迷你列」開啟置頂懸浮列，可隨時切單刷／副本／木樁／AoE。");
                    ui.label("4. 確認無誤後切換為「UDP 實機輸出」→「初始化 UDP」→ 開始實戰！");
                    ui.label("5. 打完可到「戰鬥報告」查看 GCD 利用率、WoWCombatLog 真實 DPS 並推播至 LCD。");
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(RichText::new("⌨️ 全域快捷鍵一覽：").strong().color(Palette::GOLD));
                    ui.label("• Delete          ：一鍵啟動／停止戰鬥循環");
                    ui.label("• F7（可自訂）    ：切換 單體 / 群怪 AoE 模式（附提示音）");
                    ui.label("• Ctrl + Delete   ：開關 Mini HUD 置頂懸浮列");
                    ui.label("• Ctrl + Alt + 1/2/3 ：熱切場景（1=單刷 / 2=副本 / 3=打木樁）");
                    ui.label("• F8              ：螢幕採色抓點（於技能分頁啟用時）");
                    ui.label("• F12             ：全域急停（立即停止戰鬥、釣魚與批量加工）");
                });
            self.show_guide_modal = open;
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ESP32 Controller — Rust 原生主控台 (Phase 17 · 100% 完整版)")
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ESP32 Controller (Rust)",
        options,
        Box::new(|cc| Ok(Box::new(ControllerApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seven_pages_have_non_empty_metadata() {
        assert_eq!(Page::ALL.len(), 7);
        for page in Page::ALL {
            let (tag, title, sub) = page.meta();
            assert!(!tag.is_empty());
            assert!(!title.is_empty());
            assert!(!sub.is_empty());
        }
    }
}
