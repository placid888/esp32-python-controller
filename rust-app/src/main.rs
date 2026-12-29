//! ESP32 Controller — Rust 原生商業風主控台進入點（Phase 5 全分頁完成）。
//!
//! 目標：
//! - Phase 0：商業深色主題、繁體中文字型與 7 分頁左側導覽骨架。
//! - Phase 1：唯讀解析既有 `python/config.json` 與完整「版本資訊」分頁。
//! - Phase 2：有界非同步 UDP 傳輸層、Dry Run 安全鎖、韌體錯誤保護與「戰鬥主控台」基本控制。
//! - Phase 3：Windows DXGI 高速截圖（含 GDI 自動回退）、節點即時比對、F8 採色校準與 `avg_grab_ms` 效能監控。
//! - Phase 4：無 GIL 25ms 戰鬥決策核心、全域熱鍵（Delete / AoE）與 `/eab` SavedVariables 唯讀解析。
//! - Phase 5：自動釣魚（UAC）、硬體與進階（LCD/Wi-Fi/備份）、戰鬥報告（fight_*.jsonl）與生活專業全面補齊。

// release 版不開背景命令視窗（debug 版保留主控台方便看錯誤訊息）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addon_sync;
mod audio_switcher;
mod brightness_cal;
mod class_presets;
mod class_logic;
mod class_logic_ui;
mod game_bindings;
mod board;
mod boss_data;
mod side_screen;
mod s31_auto;
mod s31_hits;
mod s31_more;
mod full_backup;
mod side_turn;
#[cfg(windows)]
mod side_usb;
mod skill_calc;
mod talent_guide;
mod talent_guide_ui;
mod spec_help;
mod spellbook_editor;
mod bar_designer;
mod bar_designer_ui;
mod loot_tracker;
mod loot_ui;
mod diagnostics;
mod guided_tour;
mod mark_icon;
mod combat_settings;
mod combat_settings_ui;
mod combat_feed;
mod speech;
mod fight_book;
mod combat_optimizer;
mod combat_recorder;
mod combat_report;
mod combat_tactics;
mod damage_strip;
mod strip_finder;
mod locate;
mod layout_std;
mod lessons;
mod config;
mod cyd_panel;
mod cast_report;
mod decision;
mod eab_sync;
mod firmware_replies;
mod fishing;
mod game_alerts;
mod game_audio;
mod remote_input;
mod game_view;
mod gamepad;
mod net_test;
mod wow_perf;
mod game_video;
#[cfg(windows)]
mod hw_video;
#[cfg(windows)]
mod wgc;
#[cfg(windows)]
mod window_guard;
mod window_home;
mod game_reload;
mod global_hotkeys;
mod hardware;
mod hotkey_f8;
mod lcd_sync;
mod party_healer;
mod phone_panel;
mod progress;
mod skill_book;
mod goods;
mod trades;
mod trade_intro;
mod phone_book;
mod quest_book;
mod phone_pick;
mod phone_away;
mod phone_tactics;
mod phone_remote;
mod profession;
mod profile_admin;
mod safety_guards;
mod scene_modes;
mod theme;
mod transport;
mod version_info;
mod vision;
mod wow_combatlog;
mod wow_paths;
mod quest_data;
mod quest_guide;
mod quest_routes;
mod game_status;
mod s31_panel;
mod mouse_bridge;
mod ui;
mod ui_snapshot;
mod zh;

use addon_sync::{find_installed_addon_dir, find_project_addon_dir, sync_addon_files};
use audio_switcher::{
    find_esp32_speaker, get_default_playback_id, label_for_id, list_active_playback_devices,
    set_default_playback_id, AudioDevice,
};
use brightness_cal::{compute_brightness_threshold, BrightnessCalResult};
use combat_recorder::CombatRecorder;
use combat_report::{
    analyze_fight_file, build_lcd_summary_items, format_report_text, list_fight_files,
    CombatReportSummary,
};
use config::{
    load_default_config, save_node_patches_safely, save_runtime_settings_safely, ColorNode,
    LoadedConfig, NodePatch, ProfileSummary, RuntimeSettingsPatch,
};
use cyd_panel::{
    build_cyd_report_json, build_cyd_wifi_set_command, cmd_cyd_bright, cmd_cyd_orient,
    cmd_cyd_power, cmd_cyd_screensaver, cmd_cyd_touch_cal, list_serial_ports,
    redact_cyd_json_for_log, CydEvent, CydFishState, CydLanScanner, CydLinkMode, CydLiveState,
    CydPanelClient, CydTile, CydTouchAction, DEFAULT_CYD_UDP_PORT,
};
use cyd_panel::{
    cmd_cyd_cd, cmd_cyd_cfg, cmd_cyd_curve, cmd_cyd_gamma, cmd_cyd_party, cmd_cyd_profiles,
    cmd_cyd_time, cyd_date_label, cyd_short_key, cyd_skill_label, parse_party_status_line,
    CydCooldownTracker,
};
use eab_sync::{load_default_eab_summary, EabSyncSummary};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use firmware_replies::ReplyWatch;
use fishing::{
    append_fishing_csv, cmd_fish_action, cmd_fish_config, cmd_fish_reset_stats, cmd_fish_status,
    cmd_fish_stop, cmd_fish_subscribe, load_fishing_ui_config, save_fishing_ui_config,
    FishingConfig, FishingTelemetry, FishingTransition, FISHING_MACROS,
};
use game_reload::{ReloadPrompter, ReloadTickResult};
use global_hotkeys::{play_aoe_beep, GlobalHotkeyEvent, GlobalHotkeyManager, HotkeyHooks};
use hardware::{
    backup_directory, cmd_lcd_test, cmd_wifi_set, list_backups,
    LanDiscoverer,
};
use hotkey_f8::{F8Event, F8HotkeyListener};
use lcd_sync::{
    build_custom_combat_summary_commands, build_skill_summary_page_commands,
    combat_summary_commands, icon_bitmap, icon_label, identity_commands,
    lcd_display_to_udp_command, mismatch_commands, parse_hex_rgb, skill_summary_mode_label,
    summary_slot_label, LcdCombatMetrics, LCD_ICON_CHOICES, LCD_SKILL_SUMMARY_MODES,
    LCD_SUMMARY_SLOT_CHOICES, LCD_THEME_PRESETS,
};
use profession::{BatchCraftRunner, GatherMountRunner, PROFESSION_PRESETS};
use safety_guards::{
    class_key_zh, is_wow_foreground_now, quantize_rgb, HeartbeatState, IdentityState, IDENTITY_CELLS,
    IDENTITY_CELL_W,
};
use scene_modes::{apply_scene_to_patch, find_scene, SCENE_MODES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use theme::{apply_dark_visuals, card_frame, install_cjk_fonts, pill_choice, Palette};
use transport::{OutputMode, TransportEvent, UdpTransport};
use version_info::{
    collect_all_versions, format_version_summary, VersionSnapshot, PYTHON_BASELINE,
    RUST_APP_VERSION,
};
use vision::{CombatConfig, VisionMonitor};
use wow_combatlog::{
    analyze_combatlog_file, find_latest_combatlog_file, WowCombatLogSummary,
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
            Page::Settings => ("[設]", "硬體與進階", "板子連線、任務攻略、螢幕、戰鬥參數與備份"),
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

/// 設定頁安全防護／戰術／小隊血條 ROI 的獨立 F8 抓點目標
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPickTarget {
    Heartbeat,
    Identity,
    CastGuard,
    BossPriority,
    DispelGuard,
    PartyRoiTopLeft,
    PartyRoiBottomRight,
}

impl SettingsPickTarget {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Heartbeat => "心跳監控色塊",
            Self::Identity => "角色身分色條起點",
            Self::CastGuard => "施法防打斷色塊",
            Self::BossPriority => "王戰判定色塊",
            Self::DispelGuard => "優先驅散色塊",
            Self::PartyRoiTopLeft => "小隊血條 ROI 左上角",
            Self::PartyRoiBottomRight => "小隊血條 ROI 右下角",
        }
    }
}

/// 將 egui 按鍵＋修飾鍵轉為標準熱鍵字串（如 `ctrl+shift+f10`、`alt+q`、`f7`、`1`）
fn format_egui_hotkey(key: egui::Key, mods: egui::Modifiers) -> Option<String> {
    let base = match key {
        egui::Key::A => "a",
        egui::Key::B => "b",
        egui::Key::C => "c",
        egui::Key::D => "d",
        egui::Key::E => "e",
        egui::Key::F => "f",
        egui::Key::G => "g",
        egui::Key::H => "h",
        egui::Key::I => "i",
        egui::Key::J => "j",
        egui::Key::K => "k",
        egui::Key::L => "l",
        egui::Key::M => "m",
        egui::Key::N => "n",
        egui::Key::O => "o",
        egui::Key::P => "p",
        egui::Key::Q => "q",
        egui::Key::R => "r",
        egui::Key::S => "s",
        egui::Key::T => "t",
        egui::Key::U => "u",
        egui::Key::V => "v",
        egui::Key::W => "w",
        egui::Key::X => "x",
        egui::Key::Y => "y",
        egui::Key::Z => "z",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::F1 => "f1",
        egui::Key::F2 => "f2",
        egui::Key::F3 => "f3",
        egui::Key::F4 => "f4",
        egui::Key::F5 => "f5",
        egui::Key::F6 => "f6",
        egui::Key::F7 => "f7",
        egui::Key::F8 => "f8",
        egui::Key::F9 => "f9",
        egui::Key::F10 => "f10",
        egui::Key::F11 => "f11",
        egui::Key::Minus => "-",
        egui::Key::Equals => "=",
        egui::Key::Backtick => "`",
        egui::Key::Tab => "tab",
        egui::Key::Space => "space",
        egui::Key::Insert => "insert",
        egui::Key::Home => "home",
        egui::Key::End => "end",
        egui::Key::PageUp => "pageup",
        egui::Key::PageDown => "pagedown",
        _ => return None,
    };
    let mut parts: Vec<&str> = Vec::new();
    if mods.ctrl {
        parts.push("ctrl");
    }
    if mods.alt {
        parts.push("alt");
    }
    if mods.shift {
        parts.push("shift");
    }
    parts.push(base);
    Some(parts.join("+"))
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
    /// 插件脫戰傷害結算色條（對齊 Python `_poll_damage_strip`，每秒讀一次）
    dmg_collector: damage_strip::DamageCollector,
    /// 自動抓色塊座標
    locate: locate::Locator,
    layout_std: layout_std::LayoutStd,
    /// 跨場分析（combat_optimizer）
    opt_summary: Option<combat_optimizer::HistorySummary>,
    opt_text: String,
    opt_category: String,
    opt_clear_armed: bool,
    /// 職業循環一鍵套用卡片（class_logic_ui）
    cl: class_logic_ui::ClassLogicState,
    cs: combat_settings_ui::CombatSettingsUiState,
    snapshot: ui_snapshot::SnapshotRunner,
    tg: talent_guide_ui::TalentGuideState,
    sb: spellbook_editor::SpellbookEditorState,
    bd: bar_designer_ui::BarDesignerState,
    loot: loot_ui::LootState,
    diag: diagnostics::Diagnostics,
    tour: guided_tour::TourState,
    wa_sim: guided_tour::WaSimState,
    last_dmg_poll: Option<Instant>,
    /// Profile 管理（新增／改名／刪除／切換職業專精）輸入與提示
    profile_name_input: String,
    profile_admin_hint: String,
    profile_delete_armed: bool,
    char_class_pick: String,
    char_spec_pick: String,
    /// 設定備份還原
    restore_candidates: Vec<PathBuf>,
    restore_pick: usize,
    restore_armed: bool,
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
    /// 所有人物材料：要找的字
    goods_find: String,
    // Phase 9：Mini HUD 懸浮小視窗與 ESP32 LCD 同步
    mini_hud_open: bool,
    mini_hud_expanded: bool,
    lcd_theme_idx: usize,
    lcd_last_identity_key: String,
    /// 遊戲角色等級表（SavedVariables，角色名 → 等級）與上次讀取時間，供 Profile 下拉顯示
    character_levels: std::collections::HashMap<String, i64>,
    character_levels_at: Option<std::time::Instant>,
    // Phase 11：圖形化安全防護／進階戰術／小隊補師參數編輯草稿
    settings_draft: RuntimeSettingsPatch,
    settings_draft_profile: String,
    settings_save_hint: String,
    // Phase 12：一鍵場景模式與魔獸前景守衛
    active_scene_id: String,
    require_wow_foreground: bool,
    // Phase 13：戰鬥結束自動推播結算至 ESP32 LCD（支援自訂 4 格＋第 2 頁技能統計＋完整樣式／電源）
    auto_push_summary_lcd: bool,
    lcd_display_draft: config::LcdDisplayConfig,
    lcd_power_draft: config::LcdPower,
    lcd_display_hint: String,
    lcd_power_hint: String,
    dispatch_seq: u64,
    combat_had_dispatch: bool,
    was_in_combat: bool,
    last_lcd_summary_at: Option<Instant>,
    pending_lcd_page1: Option<(Instant, u64, LcdCombatMetrics)>,
    pending_lcd_page2: Option<(Instant, u64, LcdCombatMetrics)>,
    // Phase 14：一鍵採集＋自動上坐騎與 ST7789 預覽模式
    gather_mount_key: String,
    gather_cast_ms: u64,
    gather_runner: GatherMountRunner,
    lcd_preview_mode: u8, // 0=ST, 1=AOE, 2=PAUSED
    // Phase 15：釣魚音訊切換與遊戲安全重載排程
    audio_devices: Vec<AudioDevice>,
    audio_prev_default_id: Option<String>,
    audio_current_default_id: Option<String>,
    /// 上次處理過的釣魚狀態（true＝正在釣）
    fish_on: Option<bool>,
    s31_probe: board::S31Probe,
    s31_panel: s31_panel::S31Panel,
    fight: s31_panel::FightWatch,
    s31_taps: Option<i64>,
    reload_prompter: ReloadPrompter,
    // Phase 16：WoWCombatLog 最新真實傷害戰報與 AoE 提示音開關
    wow_combatlog_report: Option<WowCombatLogSummary>,
    aoe_beep_enabled: bool,
    // Phase 17：亮度門檻自動校正與快速上手導覽彈窗
    cal_dark_rgb: Option<(u8, u8, u8)>,
    cal_bright_rgb: Option<(u8, u8, u8)>,
    cal_result: Option<BrightnessCalResult>,
    show_guide_modal: bool,
    // 維護與便利工具：戰報保留上限、快捷鍵直接錄入、設定頁 F8 獨立抓點、全域點擊回饋 Toast
    combat_log_keep_files: usize,
    hotkey_capture_slot: Option<String>,
    hotkey_capture_hint: String,
    settings_pick_target: Option<SettingsPickTarget>,
    toast_msg: Option<(String, Color32, Instant)>,
    // CYD 2.8 吋雙模觸控戰術副螢幕（ESP32-2432S028）
    cyd_client: CydPanelClient,
    cyd_scanner: CydLanScanner,
    cyd_mode: CydLinkMode,
    cyd_com_port: String,
    cyd_serial_ports: Vec<String>,
    cyd_udp_host: String,
    cyd_udp_port: u16,
    cyd_usb_left: bool,
    cyd_brightness: u8,
    cyd_only_display: bool,
    cyd_hint: String,
    cyd_last_key: String,
    cyd_last_skill: String,
    cyd_dispatch_times: VecDeque<Instant>,
    /// CYD 實戰頁自訂資訊格（代碼清單）與場景鈕顯示開關
    cyd_tiles: Vec<String>,
    cyd_scene_buttons: bool,
    /// 戰鬥計時與本場送鍵計數（供 CYD 資訊格「戰鬥時間」「本場送鍵」）
    cyd_combat_since: Option<Instant>,
    cyd_combat_last_secs: u64,
    cyd_combat_dispatch_base: u64,
    cyd_combat_last_keys: u64,
    /// 上一場戰後結算第 1 格文字（供 CYD 資訊格「上場結算」）
    cyd_last_report_m1: String,
    /// 最近 60 秒送鍵時間（即時節奏曲線）與最近 5 個按鍵（送鍵歷史）
    cyd_dispatch_log: VecDeque<Instant>,
    cyd_key_hist: VecDeque<String>,
    cyd_cd_tracker: CydCooldownTracker,
    /// CYD 副螢幕偏好
    cyd_gamma: u8,
    cyd_idle_screen: u8,
    cyd_longpress: bool,
    cyd_sound: bool,
    cyd_volume: u8,
    cyd_pair: String,
    /// 多機顯示（Android 手機副屏）
    cyd_multi: bool,
    cyd_phones: Vec<phone_panel::PhoneTarget>,
    cyd_phones_dirty: bool,
    cyd_phone_control: bool,
    auto_udp: bool,
    /// S31 副屏：有值表示開著
    side_screen: Option<side_screen::SideScreen>,
    side_screen_fast: bool,
    side_screen_high: bool,
    side_screen_touch: bool,
    side_screen_sound: bool,
    side_screen_volume: u8,
    side_screen_link: side_screen::LinkPref,
    side_screen_right_down: bool,
    side_bring_back: bool,
    board_s31: bool,
    s31_host: String,
    s31_auto_mode: bool,
    /// 遊戲裡點任務就在 S31 顯示攻略
    quest_guide_on: bool,
    s31_remind: bool,
    s31_report: bool,
    s31_home: bool,
    s31_boss: bool,
    s31_auto: s31_auto::Auto,
    /// S31 快捷頁上的項目
    s31_quick: Vec<String>,
    s31_seen: Vec<String>,
    s31_more: s31_more::More,
    /// 剛還原過備份：重開之前不要把舊的設定寫回去
    restored: bool,
    /// 設定頁「完整備份」下面那一句
    full_backup_hint: String,
    s31_code: String,
    quest_guide: quest_guide::QuestGuide,
    quest_find: ui::settings::QuestFind,
    settings_tab: ui::settings::SettingsTab,
    /// 滑鼠移到 S31 的攻略頁
    mouse_edge: mouse_bridge::Edge,
    mouse_bridge: mouse_bridge::MouseBridge,
    quest_set_at: Instant,
    wow_watch: board::WowWatch,
    auto_mode_rx: Option<std::sync::mpsc::Receiver<String>>,
    auto_udp_done: bool,
    /// 手機遙控的最新結果訊息與流水號（推送給手機顯示）
    phone_ctl_msg: String,
    phone_ctl_msg_id: u32,
    /// 戰報分析與技能計算這類較重的手機資料，下次重算時間
    phone_slow_at: Instant,
    /// 手機離開模式與定時停止（主控台執行）
    away: phone_away::AwayGuard,
    /// 上次讀遊戲身分色條自動對應設定檔的時間
    char_probe_at: Option<Instant>,
    /// 遊戲警示轉發與遊戲聲音串流（背景執行緒，第一次同步手機狀態時啟動）
    game_alerts: Option<game_alerts::AlertWatcher>,
    game_audio: Option<game_audio::GameAudio>,
    /// 新增手機副屏的輸入欄位：(名稱, IP, 配對碼)
    cyd_phone_draft: (String, String, String),
    /// 待送到手機的主控台紀錄
    cyd_phone_log: VecDeque<String>,
    cyd_phone_log_at: Instant,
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
            .unwrap_or_default();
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

        // 送鍵、急停與 AoE 切換都由背景執行緒直接處理，不等 UI 畫面更新
        let transport = UdpTransport::new(OutputMode::DryRun);
        let mut vision = VisionMonitor::new();
        let combat_live = vision.combat_live_handle();
        let quest_guide = quest_guide::QuestGuide::start();
        vision.set_repaint_context(cc.egui_ctx.clone());
        let mut hotkeys = GlobalHotkeyManager::new();
        hotkeys.set_hooks(HotkeyHooks {
            sink: transport.command_sink(),
            halt: vision.halt_handle(),
            combat_live: vision.combat_live_handle(),
            aoe: vision.aoe_handle(),
            repaint: Some(cc.egui_ctx.clone()),
        });
        // 手機急停與 F12 相同：背景執行緒直接停止送鍵並放開按鍵，不等 UI（最小化時也有效）
        let phone_fast_stop: phone_panel::FastStop = {
            let sink = transport.command_sink();
            let halt = vision.halt_handle();
            let ctx = cc.egui_ctx.clone();
            std::sync::Arc::new(move || {
                halt.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = sink.send(&json!({"action": "release_all"}), "手機急停");
                ctx.request_repaint();
            })
        };
        let away_guard = phone_away::AwayGuard::start(transport.command_sink(), vision.halt_handle(), cc.egui_ctx.clone());
        // 介面快照模式不註冊全域熱鍵，避免背景執行時誤觸
        if ui_snapshot::snapshot_dir().is_none() {
            hotkeys.start(initial_aoe_hotkey);
        }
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

        let initial_lcd_display = initial_summary
            .as_ref()
            .map(|s| s.lcd_display.clone())
            .unwrap_or_default();
        let initial_lcd_power = initial_summary
            .as_ref()
            .map(|s| s.lcd_power.clone())
            .unwrap_or_default();
        let initial_auto_push_lcd = initial_lcd_display.show_dps;
        let ui_prefs = config::load_rust_ui_prefs();
        vision.set_require_wow_foreground(ui_prefs.require_wow_foreground);
        let cyd_serial_ports = list_serial_ports();
        let initial_cyd_com = if !ui_prefs.cyd_com_port.is_empty() {
            ui_prefs.cyd_com_port.clone()
        } else if cyd_serial_ports.iter().any(|p| p == "COM4") {
            "COM4".to_owned()
        } else {
            cyd_serial_ports.last().cloned().unwrap_or_default()
        };
        let initial_cyd_mode = CydLinkMode::from_id(&ui_prefs.cyd_mode);

        let mut app = Self {
            active_page: Page::Dashboard,
            conn_state: ConnState::Idle,
            transport,
            reply_watch: ReplyWatch::new(15.0, 8),
            vision,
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
            profile_name_input: String::new(),
            dmg_collector: damage_strip::DamageCollector::new(),
            locate: Default::default(),
            layout_std: Default::default(),
            opt_summary: None,
            opt_text: String::new(),
            opt_category: "all".to_owned(),
            opt_clear_armed: false,
            cl: Default::default(),
            cs: combat_settings_ui::CombatSettingsUiState::new(),
            snapshot: Default::default(),
            tg: Default::default(),
            sb: Default::default(),
            bd: Default::default(),
            loot: Default::default(),
            diag: Default::default(),
            tour: Default::default(),
            wa_sim: Default::default(),
            last_dmg_poll: None,
            profile_admin_hint: String::new(),
            profile_delete_armed: false,
            char_class_pick: String::new(),
            char_spec_pick: String::new(),
            restore_candidates: Vec::new(),
            restore_pick: 0,
            restore_armed: false,
            versions: collect_all_versions(),
            version_hint: String::new(),
            logs,
            last_frame_ms: 0.0,
            fishing_cfg: load_fishing_ui_config(),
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
            goods_find: String::new(),
            mini_hud_open: ui_prefs.mini_hud_open,
            mini_hud_expanded: ui_prefs.mini_hud_expanded,
            lcd_theme_idx: 0,
            lcd_last_identity_key: String::new(),
            character_levels: Default::default(),
            character_levels_at: None,
            settings_draft,
            settings_draft_profile,
            settings_save_hint: String::new(),
            active_scene_id: ui_prefs.active_scene_id,
            require_wow_foreground: ui_prefs.require_wow_foreground,
            auto_push_summary_lcd: initial_auto_push_lcd,
            lcd_display_draft: initial_lcd_display,
            lcd_power_draft: initial_lcd_power,
            lcd_display_hint: String::new(),
            lcd_power_hint: String::new(),
            dispatch_seq: 0,
            combat_had_dispatch: false,
            was_in_combat: false,
            last_lcd_summary_at: None,
            pending_lcd_page1: None,
            pending_lcd_page2: None,
            gather_mount_key: String::new(),
            gather_cast_ms: 2400,
            gather_runner: GatherMountRunner::new(),
            lcd_preview_mode: 0,
            audio_devices: list_active_playback_devices(),
            audio_prev_default_id: None,
            audio_current_default_id: get_default_playback_id(),
            fish_on: None,
            s31_probe: {
                let p = board::S31Probe::start();
                window_home::watch(p.shared());
                p
            },
            s31_panel: s31_panel::S31Panel::start(cc.egui_ctx.clone(), window_title(), combat_live, quest_guide.reminders.clone()),
            fight: Default::default(),
            s31_taps: None,
            reload_prompter: ReloadPrompter::new(),
            wow_combatlog_report: None,
            aoe_beep_enabled: true,
            cal_dark_rgb: None,
            cal_bright_rgb: None,
            cal_result: None,
            show_guide_modal: false,
            combat_log_keep_files: ui_prefs.combat_log_keep_files,
            hotkey_capture_slot: None,
            hotkey_capture_hint: String::new(),
            settings_pick_target: None,
            toast_msg: None,
            cyd_client: CydPanelClient::new(),
            cyd_scanner: CydLanScanner::new(),
            cyd_mode: initial_cyd_mode,
            cyd_com_port: initial_cyd_com,
            cyd_serial_ports,
            cyd_udp_host: ui_prefs.cyd_udp_host,
            cyd_udp_port: ui_prefs.cyd_udp_port,
            cyd_usb_left: ui_prefs.cyd_usb_left,
            cyd_brightness: ui_prefs.cyd_brightness,
            cyd_only_display: ui_prefs.cyd_only_display,
            cyd_hint: String::new(),
            cyd_last_key: "—".to_owned(),
            cyd_last_skill: "待命".to_owned(),
            cyd_dispatch_times: VecDeque::with_capacity(64),
            cyd_tiles: cyd_panel::normalize_cyd_tile_ids(&ui_prefs.cyd_tiles),
            cyd_scene_buttons: ui_prefs.cyd_scene_buttons,
            cyd_combat_since: None,
            cyd_combat_last_secs: 0,
            cyd_combat_dispatch_base: 0,
            cyd_combat_last_keys: 0,
            cyd_last_report_m1: String::new(),
            cyd_dispatch_log: VecDeque::with_capacity(256),
            cyd_key_hist: VecDeque::with_capacity(8),
            cyd_cd_tracker: CydCooldownTracker::default(),
            cyd_gamma: ui_prefs.cyd_gamma,
            cyd_idle_screen: ui_prefs.cyd_idle_screen,
            cyd_longpress: ui_prefs.cyd_longpress,
            cyd_sound: ui_prefs.cyd_sound,
            cyd_volume: ui_prefs.cyd_volume,
            cyd_pair: ui_prefs.cyd_pair.clone(),
            cyd_multi: ui_prefs.cyd_multi,
            cyd_phones: ui_prefs.cyd_phones.clone(),
            cyd_phones_dirty: true,
            cyd_phone_control: ui_prefs.cyd_phone_control,
            auto_udp: ui_prefs.auto_udp,
            side_screen: (ui_prefs.side_screen && ui_snapshot::snapshot_dir().is_none()).then(|| {
                let sound = ui_prefs.side_screen_sound.then_some(ui_prefs.side_screen_volume);
                side_screen::SideScreen::start(ui_prefs.side_screen_fast, ui_prefs.side_screen_high, ui_prefs.side_screen_touch, sound, side_screen::LinkPref::from_id(&ui_prefs.side_screen_link))
            }),
            side_screen_fast: ui_prefs.side_screen_fast,
            side_screen_high: ui_prefs.side_screen_high,
            side_screen_touch: ui_prefs.side_screen_touch,
            side_screen_sound: ui_prefs.side_screen_sound,
            side_screen_volume: ui_prefs.side_screen_volume,
            side_screen_link: side_screen::LinkPref::from_id(&ui_prefs.side_screen_link),
            side_screen_right_down: {
                side_turn::set_right_down(ui_prefs.side_screen_right_down);
                ui_prefs.side_screen_right_down
            },
            side_bring_back: {
                window_home::set_on(ui_prefs.side_bring_back);
                ui_prefs.side_bring_back
            },
            board_s31: ui_prefs.board_s31,
            s31_host: ui_prefs.s31_host.clone(),
            s31_auto_mode: ui_prefs.s31_auto_mode,
            quest_guide_on: ui_prefs.quest_guide,
            s31_remind: ui_prefs.s31_remind,
            s31_report: ui_prefs.s31_report,
            s31_home: ui_prefs.s31_home,
            s31_boss: ui_prefs.s31_boss,
            s31_auto: ui_prefs.s31_auto.normalized(),
            s31_quick: s31_panel::quick::clean(&ui_prefs.s31_quick),
            s31_seen: s31_panel::index::clean(&ui_prefs.s31_seen),
            s31_more: ui_prefs.s31_more.normalized(),
            restored: false,
            full_backup_hint: String::new(),
            s31_code: ui_prefs.s31_code.clone(),
            quest_guide,
            quest_find: Default::default(),
            settings_tab: Default::default(),
            mouse_edge: mouse_bridge::Edge::from_id(&ui_prefs.s31_mouse),
            mouse_bridge: mouse_bridge::MouseBridge::start(),
            quest_set_at: Instant::now(),
            wow_watch: Default::default(),
            auto_mode_rx: None,
            auto_udp_done: false,
            phone_ctl_msg: String::new(),
            phone_ctl_msg_id: 0,
            phone_slow_at: Instant::now(),
            away: away_guard,
            char_probe_at: None,
            game_alerts: None,
            game_audio: None,
            cyd_phone_draft: ("手機".to_owned(), String::new(), String::new()),
            cyd_phone_log: VecDeque::with_capacity(64),
            cyd_phone_log_at: Instant::now(),
        };
        app.cyd_client.phones.set_fast_stop(phone_fast_stop);
        app.away.set_phones(app.cyd_client.phones.send_handle());
        app.cyd_client.phones.set_combat_pause(app.vision.pause_handle(), app.vision.combat_live_handle());
        let remote_inputs = remote_input::RemoteInputs::start(
            app.transport.command_sink(),
            app.vision.combat_live_handle(),
            app.cyd_client.phones.send_handle(),
        );
        app.cyd_client.phones.set_remote_inputs(remote_inputs);
        let gamepad = gamepad::Gamepad::start(
            app.transport.command_sink(),
            app.vision.combat_live_handle(),
            app.cyd_client.phones.send_handle(),
        );
        app.cyd_client.phones.set_gamepad(gamepad);
        app.quest_guide.set_phones(app.cyd_client.phones.send_handle());
        app.cyd_client.phones.set_quests(app.quest_guide.remote());
        app.cyd_client.phones.set_panel(app.s31_panel.phone());
        app.cyd_client.phones.set_book(phone_book::PhoneBook::new(app.quest_guide.goods.clone()));
        if app.cyd_mode != CydLinkMode::Off {
            app.connect_cyd_panel(false);
        }
        if app.board_s31 {
            app.udp_host = app.s31_host.clone();
            app.scan_boards();
        }
        app
    }

    fn default_draft() -> RuntimeSettingsPatch {
        RuntimeSettingsPatch {
            combat_mode: None,
            aoe_ooc_exit_delay_ms: None,
            skill_priority: None,
            aoe_mode: None,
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
            skill_priority: Some(s.skill_priority.clone()),
            aoe_mode: Some(s.aoe_mode.clone()),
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
            self.lcd_display_draft = sum.lcd_display.clone();
            self.lcd_power_draft = sum.lcd_power.clone();
            self.auto_push_summary_lcd = sum.lcd_display.show_dps;
            self.cs.dirty = true;
            // AoE 提示音跟著專精的 aoe_mode.sound_enabled（Python「提示音」勾選）
            self.aoe_beep_enabled = sum.aoe_mode.sound_enabled;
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
        self.save_ui_prefs();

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

    /// 主控台一鍵切換開戰模式（自動開戰 / 手動第一下），並無損存檔至 config.json
    pub(crate) fn set_combat_mode(&mut self, mode: &str) {
        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }
        self.settings_draft.combat_mode = Some(mode.to_owned());
        let label = crate::zh::combat_mode(mode);
        let running_note =
            if self.vision.is_combat_running() { "（戰鬥循環執行中，停止後重新啟動才會生效）" } else { "" };
        if let (Some(cfg_path), Some(bdir)) = (self.loaded_config.source_path.clone(), backup_directory()) {
            match save_runtime_settings_safely(&cfg_path, &bdir, &self.settings_draft_profile, &self.settings_draft) {
                Ok(_) => {
                    self.backup_files = list_backups();
                    self.reload_config();
                    self.push_log(format!("開戰模式已切換為【{}】並存檔{}", label, running_note));
                }
                Err(err) => self.push_log(format!("[存檔警告] 開戰模式已改為【{}】，但寫入設定檔失敗：{}", label, err)),
            }
        } else {
            self.push_log(format!("開戰模式已切換為【{}】（未找到 config.json，僅套用於目前草稿）", label));
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        let text = msg.into();
        if self.cyd_client.phones.active() && !text.starts_with("[TX ") && !text.starts_with("[ACK]") {
            if self.cyd_phone_log.len() >= 60 {
                self.cyd_phone_log.pop_front();
            }
            self.cyd_phone_log.push_back(text.chars().take(160).collect());
        }
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        // 非高頻底層封包日誌時，自動彈出右下角操作回饋氣泡，讓每次點擊都有明確確認感
        let noisy = text.starts_with("[ACK]")
            || text.starts_with("[TX ")
            || text.starts_with("[DRY RUN 攔截");
        if !noisy {
            let col = if text.contains("錯誤") || text.contains("失敗") || text.contains("阻擋") {
                Palette::RED
            } else if text.contains("警告") || text.contains("⚠") {
                Palette::GOLD
            } else {
                Palette::GREEN
            };
            self.toast_msg = Some((text.clone(), col, Instant::now()));
        }
        self.logs.push_back(text);
    }

    /// 繪製右下角半透明可穿透的點擊回饋 Toast 氣泡（顯示 2.6 秒自動消失）
    fn render_toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((msg, accent, at)) = self.toast_msg.clone() else {
            return;
        };
        let elapsed = at.elapsed().as_secs_f32();
        if elapsed >= 2.6 {
            self.toast_msg = None;
            return;
        }
        let alpha = if elapsed > 2.1 {
            ((2.6 - elapsed) / 0.5).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let a_u8 = (alpha * 238.0) as u8;
        let bg = Color32::from_rgba_unmultiplied(0x16, 0x1d, 0x2c, a_u8);
        let stroke_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a_u8);
        let fg = Color32::from_rgba_unmultiplied(0xf4, 0xf7, 0xff, a_u8);
        let short_msg: String = msg.chars().take(72).collect();

        egui::Area::new(egui::Id::new("global_action_toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -34.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.5_f32, stroke_col))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("✓ {}", short_msg))
                                .size(12.5)
                                .strong()
                                .color(fg),
                        );
                    });
            });
    }

    fn sync_endpoint_from_profile(&mut self) {
        if self.transport.is_open() {
            return;
        }
        if let Some(sum) = self.active_profile_summary() {
            if !sum.udp_host.is_empty() && !self.board_s31 {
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

    /// 監控、戰鬥、UDP 或背景工作進行中時，不允許改動整份設定（對齊 Python `settings_backup_ui.blocked`）
    fn config_admin_blocker(&self) -> Option<&'static str> {
        if self.vision.is_running()
            || self.transport.is_open()
            || self.f8_listener.is_running()
            || self.prof_runner.is_running()
            || self.gather_runner.is_pending()
        {
            return Some("請先停止監控／戰鬥循環、中斷 UDP 並停止 F8 採集與背景工作，再修改設定。");
        }
        None
    }

    fn settings_backup_dir(&self) -> Option<PathBuf> {
        self.loaded_config
            .source_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("settings-backups")))
    }

    /// 對 config.json 做一次 Profile 管理操作：先備份、原子寫回、再重新載入
    fn run_profile_admin<F>(&mut self, f: F) -> bool
    where
        F: FnOnce(&mut serde_json::Map<String, Value>) -> Result<String, String>,
    {
        if let Some(reason) = self.config_admin_blocker() {
            self.profile_admin_hint = reason.to_owned();
            return false;
        }
        let (Some(cfg), Some(dir)) = (self.loaded_config.source_path.clone(), self.settings_backup_dir())
        else {
            self.profile_admin_hint = "找不到 python/config.json。".to_owned();
            return false;
        };
        match profile_admin::modify_config(&cfg, &dir, f) {
            Ok((backup, msg)) => {
                // 以檔案中的 last_used 為準
                if let Ok(raw) = std::fs::read(&cfg) {
                    if let Ok(root) = serde_json::from_slice::<Value>(&raw) {
                        if let Some(name) = root.get("last_used").and_then(Value::as_str) {
                            self.selected_profile = name.to_owned();
                        }
                    }
                }
                self.reload_config();
                self.refresh_eab_summary();
                if let Some(sum) = self.active_profile_summary() {
                    self.hotkeys.start(&sum.aoe_mode.hotkey);
                }
                self.profile_admin_hint = format!("{}（修改前已備份）", msg);
                self.push_log(format!("[Profile] {}；備份：{}", msg, backup.display()));
                true
            }
            Err(e) => {
                self.profile_admin_hint = format!("未修改：{}", e);
                self.push_log(format!("[Profile 錯誤] {}", e));
                false
            }
        }
    }

    fn active_profile_summary(&self) -> Option<ProfileSummary> {
        self.loaded_config
            .doc
            .as_ref()
            .and_then(|doc| doc.summarize_profile(&self.selected_profile))
            .map(|mut s| {
                // 色塊位置以插件為準（身分、拾取、傷害、警示、任務五排共用），設定檔的座標只是後備
                // 在畫面上真的找到過的最準
                if let Some((x, y)) = self.locate.place().map(|p| p.strip).or_else(crate::eab_sync::live_strip_pos) {
                    s.identity_guard.x = x;
                    s.identity_guard.y = y;
                }
                s
            })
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
                (name, self.on_screen(effective))
            })
            .collect()
    }

    /// 節點換成現在畫面上的位置
    fn on_screen(&self, mut n: ColorNode) -> ColorNode {
        if let Some(p) = self.locate.place().filter(|_| n.coordinate_mode == "desktop_absolute") {
            (n.x, n.y) = p.at((n.x, n.y));
        }
        n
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
        self.diag.end("monitor_stopped");
        self.fight.finish();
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
    /// 讀插件脫戰後的傷害結算色條；收齊一場就附到戰鬥紀錄並刷新戰報
    fn poll_damage_strip(&mut self) {
        if !self.vision.is_running() {
            return;
        }
        let now = Instant::now();
        if self
            .last_dmg_poll
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return;
        }
        self.last_dmg_poll = Some(now);
        let Some(sum) = self.active_profile_summary() else {
            return;
        };
        let id_cfg = sum.identity_guard;
        let width = (IDENTITY_CELLS as i32) * IDENTITY_CELL_W;
        let Ok(row) = vision::capture_row_rgb(id_cfg.x, id_cfg.y + damage_strip::DAMAGE_Y_OFFSET, width)
        else {
            return;
        };
        let cells: Vec<Option<(u8, u8, u8)>> = (0..IDENTITY_CELLS)
            .map(|i| {
                row.get(i * IDENTITY_CELL_W as usize + IDENTITY_CELL_W as usize / 2)
                    .and_then(|px| quantize_rgb(*px, id_cfg.tolerance))
            })
            .collect();
        let page = damage_strip::decode_cells(&cells);
        // 舊結算在戰鬥中也會一直顯示；確定在打卻沒看到，就是沒有舊的，這一場的結算不能略過
        let fighting = || self.vision.snapshot().node_states.iter().any(|n| n.name == "Node_Combat" && n.matched);
        if page.is_none() && self.dmg_collector.waiting() && fighting() {
            self.dmg_collector.nothing_old();
        }
        let Some(summary) = self.dmg_collector.feed(page) else {
            return;
        };
        self.fight.damage(&summary);
        let written = self.recorder.record_damage(&summary.to_record_json());
        if summary.readable {
            let dps = summary
                .dps
                .map(|v| format!("、DPS {:.0}", v))
                .unwrap_or_default();
            self.push_log(format!(
                "💥 本場傷害結算：總傷害 {}、{:.1} 秒{}（已附到戰鬥報告）",
                summary.total, summary.duration_s, dps
            ));
        } else {
            self.push_log("💥 本場傷害結算讀不到（遊戲把數值設成秘密值）；將改用 WoWCombatLog 補齊 LCD 結算。");
        }
        // 實戰中每場脫戰收齊傷害結算後立即排程推播 ESP32 LCD（不再卡 !is_recording()）
        let metrics = self.build_live_lcd_metrics(Some(&summary));
        self.schedule_lcd_combat_summary(metrics);

        if let Some(path) = written {
            if !self.recorder.is_recording() {
                let rep = analyze_fight_file(&path);
                self.fight_files = list_fight_files();
                self.selected_fight_idx = 0;
                self.current_report = Some(rep);
            }
        }
        // 測完會停掉戰鬥循環，所以要等上面都寫好
        self.dummy_damage(&summary);
    }

    /// 合併插件 `damage_strip` 與最新 `WoWCombatLog` 產出 LCD 戰鬥結算指標
    fn build_live_lcd_metrics(&self, dmg: Option<&damage_strip::DamageSummary>) -> LcdCombatMetrics {
        let cl = find_latest_combatlog_file()
            .map(|p| analyze_combatlog_file(&p))
            .filter(|c| c.error.is_none());
        let mut m = LcdCombatMetrics::default();
        if let Some(c) = &cl {
            m.dps = c.dps;
            m.total = c.total_damage;
            m.crit_pct = c.crit_pct;
            m.in_dodge = c.in_dodge;
            m.in_parry = c.in_parry;
            m.in_block = c.in_block;
            m.interrupts = c.interrupts_done;
            m.out_miss = c.out_miss;
            m.top_spells = c.top_spells.clone();
        }
        if let Some(s) = dmg {
            if s.readable {
                if let Some(d) = s.dps {
                    if d > 0.0 {
                        m.dps = d;
                    }
                }
                if s.total > 0 {
                    m.total = s.total as f64;
                }
                if m.top_spells.is_empty() && !s.spells.is_empty() {
                    m.top_spells = s
                        .spells
                        .iter()
                        .take(4)
                        .map(|sp| (format!("技能{}", sp.id), sp.amount as f64, 0))
                        .collect();
                }
            }
        }
        m
    }

    /// 排程推播第 1 頁戰後 LCD 戰鬥結算（含去重與脫戰延遲；同時支援主 LCD 與 CYD 2.8 吋副螢幕）
    fn schedule_lcd_combat_summary(&mut self, metrics: LcdCombatMetrics) {
        let cyd_open = self.cyd_client.is_open();
        if !cyd_open && (!self.auto_push_summary_lcd || !self.lcd_display_draft.is_summary_enabled()) {
            return;
        }
        let can_send = cyd_open
            || self.transport.is_open()
            || self.transport.output_mode() == OutputMode::DryRun;
        if !can_send {
            return;
        }
        let now = Instant::now();
        if self
            .last_lcd_summary_at
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(3))
        {
            return;
        }
        let delay = Duration::from_secs(self.lcd_display_draft.summary_delay_s.clamp(0, 10) as u64);
        self.pending_lcd_page1 = Some((now + delay, self.dispatch_seq, metrics));
        self.pending_lcd_page2 = None;
    }

    /// 每幀檢查到期的第 1 頁／第 2 頁 LCD 戰鬥結算排程（若下一波已開打則自動取消）
    fn poll_pending_lcd_summaries(&mut self) {
        let now = Instant::now();
        if let Some((due, expected_seq, _)) = &self.pending_lcd_page1 {
            if self.dispatch_seq != *expected_seq {
                self.pending_lcd_page1 = None;
            } else if now >= *due {
                let (_, seq, mut metrics) = self.pending_lcd_page1.take().unwrap();
                // 若當下尚未讀到最新 WoWCombatLog（寫盤延遲），推播前補讀一次
                if metrics.dps <= 0.0 || metrics.top_spells.is_empty() {
                    let refreshed = self.build_live_lcd_metrics(None);
                    if metrics.dps <= 0.0 {
                        metrics.dps = refreshed.dps;
                    }
                    if metrics.total <= 0.0 {
                        metrics.total = refreshed.total;
                    }
                    if metrics.crit_pct <= 0.0 {
                        metrics.crit_pct = refreshed.crit_pct;
                    }
                    if metrics.top_spells.is_empty() {
                        metrics.top_spells = refreshed.top_spells;
                    }
                    metrics.in_dodge = metrics.in_dodge.max(refreshed.in_dodge);
                    metrics.in_parry = metrics.in_parry.max(refreshed.in_parry);
                    metrics.in_block = metrics.in_block.max(refreshed.in_block);
                    metrics.interrupts = metrics.interrupts.max(refreshed.interrupts);
                    metrics.out_miss = metrics.out_miss.max(refreshed.out_miss);
                }
                self.push_custom_lcd_summary_now(&metrics, Some(seq));
            }
        }
        if let Some((due, expected_seq, _)) = &self.pending_lcd_page2 {
            if self.dispatch_seq != *expected_seq {
                self.pending_lcd_page2 = None;
            } else if now >= *due {
                let (_, _, metrics) = self.pending_lcd_page2.take().unwrap();
                let cmds = build_skill_summary_page_commands(&self.lcd_display_draft, &metrics);
                if !cmds.is_empty() {
                    let mut ok = true;
                    for cmd in &cmds {
                        if let Err(err) = self.transport.send_command(cmd, "LCD 技能統計") {
                            self.push_log(format!("[LCD 第 2 頁錯誤] {}", err));
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        self.push_log(format!(
                            "[LCD 結算] 已切換第 2 頁技能統計至 ESP32 LCD（{} 筆指令）。",
                            cmds.len()
                        ));
                    }
                }
            }
        }
    }

    /// 立即推播第 1 頁 4 格自訂戰鬥結算，並視設定排程第 2 頁技能統計（同步推送 CYD 全中文戰報）
    pub(crate) fn push_custom_lcd_summary_now(
        &mut self,
        metrics: &LcdCombatMetrics,
        guard_seq: Option<u64>,
    ) {
        let cyd_open = self.cyd_client.is_open();
        if cyd_open {
            let cyd_rep = build_cyd_report_json(&self.lcd_display_draft, metrics, true);
            if let Some(m1) = cyd_rep.get("m1").and_then(|v| v.as_str()) {
                self.cyd_last_report_m1 = m1.to_owned();
            }
            self.cyd_client.send_phone_only(&cyd_panel::cmd_phone_report_full(metrics));
            match self.cyd_client.send_raw(&cyd_rep) {
                Ok(()) => self.push_log("[CYD 戰報] 已同步推送 4 格結算＋技能傷害長條圖至 CYD 副螢幕。"),
                Err(e) => self.push_log(format!("[CYD 戰報錯誤] {}", e)),
            }
        }
        if self.cyd_only_display && cyd_open {
            self.last_lcd_summary_at = Some(Instant::now());
            self.lcd_display_hint = "已推播中文戰鬥結算至 CYD 2.8 吋副螢幕（僅 CYD 顯示模式）。".to_owned();
            return;
        }

        let cmds = build_custom_combat_summary_commands(&self.lcd_display_draft, metrics);
        if cmds.is_empty() {
            return;
        }
        for cmd in &cmds {
            if let Err(err) = self.transport.send_command(cmd, "LCD 戰鬥結算") {
                self.lcd_display_hint = format!("推播 LCD 結算失敗：{}", err);
                self.push_log(format!("[LCD 結算錯誤] {}", err));
                return;
            }
        }
        self.last_lcd_summary_at = Some(Instant::now());
        self.lcd_display_hint = format!("已推播第 1 頁戰鬥結算至 ESP32 LCD（{} 筆指令）。", cmds.len());
        self.push_log(format!("[LCD 結算] {}", self.lcd_display_hint));

        let norm = self.lcd_display_draft.normalized();
        if norm.show_skill_summary && norm.skill_summary_mode != "off" && !metrics.top_spells.is_empty() {
            let dur = Duration::from_secs(norm.summary_duration_s.clamp(2, 30) as u64);
            let seq = guard_seq.unwrap_or(self.dispatch_seq);
            self.pending_lcd_page2 = Some((Instant::now() + dur, seq, metrics.clone()));
        }
    }

    /// 無損儲存目前角色的 LCD 戰鬥資訊設定至 `python/config.json`
    pub(crate) fn save_lcd_display_config(&mut self) {
        let Some(cfg_path) = self.loaded_config.source_path.clone() else {
            self.lcd_display_hint = "找不到 python/config.json，無法儲存。".to_owned();
            return;
        };
        let Some(bdir) = backup_directory() else {
            self.lcd_display_hint = "找不到 backups 目錄，為確保安全已中止寫入。".to_owned();
            return;
        };
        let norm = self.lcd_display_draft.normalized();
        self.lcd_display_draft = norm.clone();
        self.auto_push_summary_lcd = norm.show_dps;
        match config::save_lcd_display_safely(&cfg_path, &bdir, &self.selected_profile, &norm) {
            Ok(backup) => {
                self.loaded_config = load_default_config();
                self.lcd_display_hint = format!(
                    "已安全儲存 LCD 樣式與戰鬥資訊設定（備份：{}）。",
                    backup.file_name().and_then(|n| n.to_str()).unwrap_or("backup")
                );
                self.push_log(format!("[LCD 設定] {}", self.lcd_display_hint));
            }
            Err(err) => {
                self.lcd_display_hint = format!("儲存失敗：{}", err);
                self.push_log(format!("[LCD 設定錯誤] {}", err));
            }
        }
    }

    /// 立即將目前自訂的完整 `lcd_display_draft` 推送至 ESP32 LCD（寫入 NVS）
    pub(crate) fn push_lcd_style_now(&mut self) {
        let norm = self.lcd_display_draft.normalized();
        self.lcd_display_draft = norm.clone();
        let cmd = lcd_display_to_udp_command(&norm);
        match self.transport.send_command(&cmd, "LCD 樣式同步") {
            Ok(_) => {
                self.lcd_display_hint = "已推送自訂 LCD 樣式與設定至 ESP32。".to_owned();
                self.push_log(format!("[LCD 同步] {}", self.lcd_display_hint));
            }
            Err(err) => {
                self.lcd_display_hint = format!("推送 LCD 樣式失敗：{}", err);
                self.push_log(format!("[LCD 錯誤] {}", err));
            }
        }
    }

    /// 無損儲存 LCD 螢幕保護／休眠設定，若已連線並同步推送 `lcd_config` 至 ESP32
    pub(crate) fn save_and_push_lcd_power(&mut self) {
        let Some(cfg_path) = self.loaded_config.source_path.clone() else {
            self.lcd_power_hint = "找不到 python/config.json，無法儲存。".to_owned();
            return;
        };
        let Some(bdir) = backup_directory() else {
            self.lcd_power_hint = "找不到 backups 目錄，為確保安全已中止寫入。".to_owned();
            return;
        };
        self.lcd_power_draft.screensaver_seconds =
            self.lcd_power_draft.screensaver_seconds.clamp(5, 86400);
        self.lcd_power_draft.sleep_seconds = self.lcd_power_draft.sleep_seconds.clamp(5, 86400);
        match config::save_lcd_power_safely(
            &cfg_path,
            &bdir,
            &self.selected_profile,
            &self.lcd_power_draft,
        ) {
            Ok(backup) => {
                self.loaded_config = load_default_config();
                let mut msg = format!(
                    "已安全儲存 LCD 電源設定（備份：{}）",
                    backup.file_name().and_then(|n| n.to_str()).unwrap_or("backup")
                );
                if self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun {
                    match self
                        .transport
                        .send_command(&self.lcd_power_draft.to_udp_command(), "LCD 電源設定")
                    {
                        Ok(_) => msg.push_str("，並已推送至 ESP32。"),
                        Err(e) => msg.push_str(&format!("，但推送 ESP32 失敗：{}", e)),
                    }
                } else {
                    msg.push_str("（連線 ESP32 後將自動套用）。");
                }
                if self.cyd_client.is_open() {
                    let dim_s = if self.lcd_power_draft.screensaver_enabled {
                        self.lcd_power_draft.screensaver_seconds
                    } else {
                        0
                    };
                    let sleep_s = if self.lcd_power_draft.sleep_enabled {
                        self.lcd_power_draft.sleep_seconds
                    } else {
                        0
                    };
                    let _ = self.cyd_client.send_raw(&cmd_cyd_power(dim_s, sleep_s));
                }
                self.lcd_power_hint = msg;
                self.push_log(format!("[LCD 電源] {}", self.lcd_power_hint));
            }
            Err(err) => {
                self.lcd_power_hint = format!("儲存失敗：{}", err);
                self.push_log(format!("[LCD 電源錯誤] {}", err));
            }
        }
    }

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

    /// 由角色設定組出戰鬥執行緒的設定
    fn combat_config_from(&self, sum: ProfileSummary) -> CombatConfig {
        let mut cfg = CombatConfig {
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
        if let Some(p) = self.locate.place() {
            p.apply(&mut cfg);
        }
        self.dummy_config(&mut cfg);
        cfg
    }

    /// 戰鬥循環執行中改了設定：用新設定立刻重啟戰鬥執行緒（AoE 狀態與暫停狀態保留，戰鬥紀錄繼續寫）。
    /// 沒在戰鬥就回傳 None。
    pub(crate) fn reload_running_combat(&mut self) -> Option<String> {
        if !self.vision.is_combat_running()
            || !self.vision.combat_live_handle().load(std::sync::atomic::Ordering::SeqCst)
            || self.vision.halt_handle().load(std::sync::atomic::Ordering::SeqCst)
        {
            return None;
        }
        let Some(sum) = self.active_profile_summary() else {
            return Some("找不到角色設定，戰鬥循環沿用舊設定".to_owned());
        };
        let nodes = self.effective_active_nodes();
        if nodes.is_empty() {
            return Some("目前角色沒有啟用的採色節點，戰鬥循環沿用舊設定".to_owned());
        }
        let cfg = self.combat_config_from(sum);
        let sink = self.transport.command_sink();
        match self.vision.start_combat(nodes, 25, cfg, sink) {
            Ok(()) => {
                self.push_log("[戰鬥循環] 已用新設定立即重新套用。");
                Some("戰鬥中已立即生效".to_owned())
            }
            Err(e) => {
                self.finish_combat_recording();
                self.push_log(format!("[戰鬥錯誤] 新設定無法套用，戰鬥循環已停止：{e}"));
                Some(format!("新設定無法套用，戰鬥循環已停止：{e}"))
            }
        }
    }

    fn toggle_combat_loop(&mut self) {
        self.level_stay_stopped();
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
        if side_turn::standing() == Some(true) {
            self.push_log("[阻擋] 電腦畫面現在是直的，色塊位置對不上；請先在 S31「畫面與任務」把「副屏直立」關掉。");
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
        let diag_info = (sum.profile_name.clone(), sum.combat_mode.clone(), sum.skill_priority.clone());
        let combat_cfg = self.combat_config_from(sum);
        self.fight.begin();
        self.locate.begin();
        // 新一輪戰鬥從「未暫停」開始
        self.vision.set_paused(false);
        let sink = self.transport.command_sink();
        match self.vision.start_combat(nodes, 25, combat_cfg, sink) {
            Ok(()) => {
                let is_dry = self.transport.output_mode() == OutputMode::DryRun;
                if let Some(dir) = self.loaded_config.source_path.as_ref().and_then(|p| p.parent()).map(|d| d.join("diagnostics")) {
                    self.diag.begin(dir, is_dry, &diag_info.0, &class_for_rec, &spec_for_rec, &diag_info.1, &diag_info.2);
                }
                match self.recorder.start_default_with_retention(
                    &class_for_rec,
                    &spec_for_rec,
                    is_dry,
                    self.combat_log_keep_files,
                ) {
                    Ok((rec_path, pruned)) => {
                        self.push_log(format!("[戰鬥紀錄] 開始寫入：{}", rec_path.display()));
                        if pruned > 0 {
                            self.push_log(format!(
                                "[戰鬥紀錄] 已依保留上限 ({}) 自動清理 {} 筆舊紀錄。",
                                self.combat_log_keep_files, pruned
                            ));
                        }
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
                // 對齊 Python `gui.py`：啟動實機戰鬥循環時自動單向同步目前 Profile 的 LCD 樣式
                if !is_dry && self.transport.is_open() {
                    let style_cmd = lcd_display_to_udp_command(&self.lcd_display_draft);
                    let _ = self.transport.send_command(&style_cmd, "LCD 啟動自動同步樣式");
                }
                self.push_log(format!("[戰鬥循環] 已啟動（{}，每 25 毫秒判斷一次）。", mode_tag));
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
            let snap = self.vision.snapshot();
            // 這一輪有取樣戰鬥節點就用它判斷「戰鬥中」，否則用「有目標」（與 Python 相同）
            let active = snap
                .node_states
                .iter()
                .find(|n| n.name == "Node_Combat")
                .map(|n| n.matched)
                .or_else(|| snap.decision.as_ref().map(|d| d.node_target));
            let in_combat_now = active.unwrap_or(false);
            // 偵測脫戰（true -> false）且該波有送鍵：備援排程 LCD 戰後結算（避免未啟用 damage_strip 時漏推播）
            if self.was_in_combat && !in_combat_now && self.combat_had_dispatch {
                self.combat_had_dispatch = false;
                if self.pending_lcd_page1.is_none() {
                    let metrics = self.build_live_lcd_metrics(None);
                    self.schedule_lcd_combat_summary(metrics);
                }
            }
            self.was_in_combat = in_combat_now;
            self.fight.combat(in_combat_now, Instant::now());
            self.s31_panel.dummy_combat(in_combat_now, snap.decision.as_ref().is_some_and(|d| d.node_target));
            self.recorder.record_frame_throttled(active, diagnostics::is_moving());
            self.diag.scan(&snap.node_states, snap.decision.as_ref());
        }
        // 按鍵已由戰鬥執行緒直接送出，這裡以戰鬥執行緒送出瞬間的精確時間戳記寫入紀錄
        for out in self.vision.poll_dispatches(64) {
            let cmd = &out.cmd;
            self.dispatch_seq = self.dispatch_seq.wrapping_add(1);
            self.combat_had_dispatch = true;
            self.cyd_last_key = cmd.key.clone();
            self.cyd_last_skill = cmd.node_name.clone();
            self.cyd_dispatch_times.push_back(out.sent_at);
            while self.cyd_dispatch_times.len() > 240 {
                self.cyd_dispatch_times.pop_front();
            }
            self.cyd_dispatch_log.push_back(out.sent_at);
            while self.cyd_dispatch_log.len() > 1200 {
                self.cyd_dispatch_log.pop_front();
            }
            self.cyd_key_hist.push_back(cyd_short_key(&cmd.key));
            while self.cyd_key_hist.len() > 5 {
                self.cyd_key_hist.pop_front();
            }
            self.diag.dispatch(cmd, &out.result);
            if out.result.is_ok() {
                self.fight.key(&cmd.node_name, &cmd.key, out.sent_at);
                self.s31_panel.dummy_key(&cmd.node_name, out.sent_at);
            }
            match &out.result {
                Ok(_) => self
                    .recorder
                    .record_dispatch_at(&cmd.node_name, &cmd.key, true, out.sent_at),
                Err(err) => {
                    self.recorder
                        .record_dispatch_at(&cmd.node_name, &cmd.key, false, out.sent_at);
                    self.push_log(format!("[送鍵失敗 {}] {}", cmd.node_name, err));
                }
            }
        }
        // 戰鬥執行緒自行結束（初始化失敗等）時，補做收尾並存下戰鬥紀錄
        if self.recorder.is_recording() && !self.vision.is_combat_running() {
            self.vision.stop();
            self.finish_combat_recording();
            self.push_log("[戰鬥循環] 背景戰鬥執行緒已結束，已自動收尾。");
        }
        for ev in self.hotkeys.poll_events(16) {
            match ev {
                GlobalHotkeyEvent::ToggleCombat => self.toggle_combat_loop(),
                GlobalHotkeyEvent::CombatHalted => {
                    self.vision.stop();
                    self.finish_combat_recording();
                    self.push_log("[全域熱鍵 Delete] 已停止戰鬥決策監控。");
                }
                GlobalHotkeyEvent::ToggleAoe => self.toggle_aoe_mode("全域熱鍵"),
                GlobalHotkeyEvent::AoeToggled(now_active) => {
                    if self.aoe_beep_enabled {
                        play_aoe_beep(now_active);
                    }
                    self.push_log(format!(
                        "[AoE 切換 (全域熱鍵)] 目前切換為：{}",
                        if now_active { "群怪 AoE 模式" } else { "單體輸出模式" }
                    ));
                }
                GlobalHotkeyEvent::EmergencyStop => {
                    self.push_log("[全域熱鍵 F12] 觸發急停，停止全部操作！");
                    self.stop_all();
                }
                GlobalHotkeyEvent::ToggleMiniHud => {
                    self.mini_hud_open = !self.mini_hud_open;
                    self.save_ui_prefs();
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
                    if self.apply_settings_f8_pick(x, y, rgb) {
                        continue;
                    }
                    if self.cs_on_f8(x, y) {
                        continue;
                    }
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
                // 對齊 Python `connect_hw`：連線後立即送 LCD 電源設定與中文角色身分，並自動訂閱釣魚即時遙測
                self.push_lcd_on_connect();
                self.subscribe_fishing_telemetry(true);
            }
            Err(err) => {
                self.push_log(format!("[錯誤] 無法初始化 UDP：{}", err));
            }
        }
    }

    fn stop_all(&mut self) {
        self.level_stay_stopped();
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

    /// 背景送遊戲音效快捷鍵（要等待，不能卡住介面）；開釣與停釣接得很近時，舊的那次自動作廢
    fn send_game_sound_keys(&mut self, start: bool) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static TURN: AtomicU32 = AtomicU32::new(0);
        if !self.fishing_cfg.sync_game_sound || !self.transport.is_open() {
            return;
        }
        let keys = fishing::game_sound_keys(start, &self.fishing_cfg.normalized().game_sound_hotkey);
        let sink = self.transport.command_sink();
        let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = std::thread::Builder::new().name("fish-game-sound".to_owned()).spawn(move || {
            for (wait_ms, key) in keys {
                std::thread::sleep(Duration::from_millis(wait_ms));
                if TURN.load(Ordering::SeqCst) != turn {
                    return;
                }
                let _ = sink.send(&json!({ "action": "tap", "key": key }), "釣魚遊戲音效");
            }
        });
    }

    /// 魔獸若被 Windows 綁在固定喇叭，改回「預設」，聲音才會跟著切到 ESP32（停止後也跟著切回）
    pub(crate) fn unbind_wow_speaker(&mut self) {
        match audio_switcher::unbind_wow_output() {
            Ok(true) => self.push_log("[釣魚音訊] 魔獸原本綁定固定喇叭，已改成跟隨 Windows 預設。"),
            Ok(false) => {}
            Err(e) => {
                self.push_log(format!("[釣魚音訊錯誤] {}", e));
                let t = format!("魔獸的聲音可能沒有送到 ESP32：{e}");
                self.cyd_client.phones.send_handle().send(json!({"cmd": "rcmsg", "t": t}).to_string());
            }
        }
    }

    /// 釣魚開始或停止：依設定自動切換 Windows 喇叭與遊戲音效熱鍵。s31：是哪塊板子在釣
    fn handle_fishing_transition(&mut self, tr: FishingTransition, s31: bool) {
        let start = tr == FishingTransition::Start;
        if self.fish_on == Some(start) {
            return;
        }
        self.fish_on = Some(start);
        // 停止時先還原 Windows 預設喇叭，再讓魔獸重新認喇叭
        if self.fishing_cfg.boot_auto_audio {
            if start { self.audio_switch(s31) } else { self.audio_restore() }
        }
        self.send_game_sound_keys(start);
    }

    /// 儲存釣魚設定至共享 JSON，若已連線則同步推送 `fish_config` 給 ESP32
    pub(crate) fn save_and_push_fishing_config(&mut self, also_push: bool) {
        let norm = self.fishing_cfg.normalized();
        self.fishing_cfg = norm.clone();
        let saved = if self.restored { Err("剛還原過備份，重開主控台後才能改".to_owned()) } else { save_fishing_ui_config(&norm).map_err(|e| e.to_string()) };
        let save_msg = match saved {
            Ok(_) => "已儲存至 uac_fishing_ui_config.json".to_owned(),
            Err(e) => format!("存檔失敗：{}", e),
        };
        if also_push {
            match cmd_fish_config(&norm) {
                Ok(cmd) => match self.transport.send_command(&cmd, "Fishing.config") {
                    Ok(_) => {
                        self.fishing_hint = format!("{}，並已推送 fish_config 至 ESP32。", save_msg);
                        self.push_log(format!("[釣魚設定] {}", self.fishing_hint));
                    }
                    Err(e) => {
                        self.fishing_hint = format!("{}；但推送失敗：{}", save_msg, e);
                        self.push_log(format!("[釣魚錯誤] {}", self.fishing_hint));
                    }
                },
                Err(e) => {
                    self.fishing_hint = format!("參數錯誤：{}", e);
                }
            }
        } else {
            self.fishing_hint = save_msg;
            self.push_log(format!("[釣魚設定] {}", self.fishing_hint));
        }
    }

    /// 啟動設定頁某個欄位的 F8 獨立抓點（若 F8 監聽尚未開啟會自動啟動）
    pub(crate) fn arm_settings_f8_pick(&mut self, target: SettingsPickTarget) {
        if !self.f8_listener.is_running() {
            if let Err(err) = self.f8_listener.start() {
                self.settings_save_hint = format!("無法啟動 F8 抓點：{}", err);
                return;
            }
        }
        self.settings_pick_target = Some(target);
        self.settings_save_hint = format!(
            "🎯 抓點待命中（{}）— 請切到遊戲畫面將滑鼠移至目標色塊按 F8！",
            target.label()
        );
    }

    /// 收到 F8 抓點時回填至設定頁草稿對應欄位（回傳 true 代表已消費此次 F8）
    fn apply_settings_f8_pick(&mut self, x: i32, y: i32, rgb: (u8, u8, u8)) -> bool {
        let Some(target) = self.settings_pick_target.take() else {
            return false;
        };
        match target {
            SettingsPickTarget::Heartbeat => {
                self.settings_draft.heartbeat_guard.x = x;
                self.settings_draft.heartbeat_guard.y = y;
            }
            SettingsPickTarget::Identity => {
                self.settings_draft.identity_guard.x = x;
                self.settings_draft.identity_guard.y = y;
            }
            SettingsPickTarget::CastGuard => {
                self.settings_draft.cast_guard.x = x;
                self.settings_draft.cast_guard.y = y;
                self.settings_draft.cast_guard.r = rgb.0;
                self.settings_draft.cast_guard.g = rgb.1;
                self.settings_draft.cast_guard.b = rgb.2;
            }
            SettingsPickTarget::BossPriority => {
                self.settings_draft.boss_priority.x = x;
                self.settings_draft.boss_priority.y = y;
                self.settings_draft.boss_priority.r = rgb.0;
                self.settings_draft.boss_priority.g = rgb.1;
                self.settings_draft.boss_priority.b = rgb.2;
            }
            SettingsPickTarget::DispelGuard => {
                self.settings_draft.dispel_guard.x = x;
                self.settings_draft.dispel_guard.y = y;
                self.settings_draft.dispel_guard.r = rgb.0;
                self.settings_draft.dispel_guard.g = rgb.1;
                self.settings_draft.dispel_guard.b = rgb.2;
            }
            SettingsPickTarget::PartyRoiTopLeft => {
                let parts: Vec<i32> = self
                    .settings_draft
                    .party_scanner
                    .roi
                    .split(',')
                    .filter_map(|s| s.trim().parse::<i32>().ok())
                    .collect();
                let w = parts.get(2).copied().unwrap_or(200).max(20);
                let h = parts.get(3).copied().unwrap_or(240).max(20);
                self.settings_draft.party_scanner.roi = format!("{},{},{},{}", x, y, w, h);
            }
            SettingsPickTarget::PartyRoiBottomRight => {
                let parts: Vec<i32> = self
                    .settings_draft
                    .party_scanner
                    .roi
                    .split(',')
                    .filter_map(|s| s.trim().parse::<i32>().ok())
                    .collect();
                let left = parts.first().copied().unwrap_or(0);
                let top = parts.get(1).copied().unwrap_or(0);
                let w = (x - left).max(20);
                let h = (y - top).max(20);
                self.settings_draft.party_scanner.roi = format!("{},{},{},{}", left, top, w, h);
                self.settings_draft.party_scanner.roi_calibrated = true;
            }
        }
        self.settings_save_hint = format!(
            "✅ 已透過 F8 回填「{}」：({}, {}) RGB({},{},{})（請記得按儲存設定）。",
            target.label(),
            x,
            y,
            rgb.0,
            rgb.1,
            rgb.2
        );
        self.push_log(format!("[F8 設定抓點] {}", self.settings_save_hint));
        true
    }

    /// 共用快捷鍵「直接按下錄入」按鈕（點擊後直接按鍵盤組合鍵即可填入，Esc 取消）
    pub(crate) fn render_hotkey_capture_btn(
        ui: &mut egui::Ui,
        active_slot: &mut Option<String>,
        hint: &mut String,
        slot_id: &str,
        target: &mut String,
    ) {
        let is_armed = active_slot.as_deref() == Some(slot_id);
        let label = if is_armed {
            RichText::new("⌨ 請按鍵…(Esc)").color(Palette::GOLD).strong()
        } else {
            RichText::new("⌨ 錄入").size(11.5)
        };
        if ui
            .button(label)
            .on_hover_text("點擊後直接按下鍵盤按鍵或組合鍵即可自動填入（按 Esc 取消）")
            .clicked()
        {
            if is_armed {
                *active_slot = None;
            } else {
                *active_slot = Some(slot_id.to_owned());
                hint.clear();
            }
        }
        if is_armed {
            let captured = ui.ctx().input(|i| {
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        return Some((*key, *modifiers));
                    }
                }
                None
            });
            if let Some((key, mods)) = captured {
                if key == egui::Key::Escape {
                    *active_slot = None;
                    *hint = "已取消熱鍵錄入。".to_owned();
                } else if matches!(key, egui::Key::Delete | egui::Key::F12) {
                    *active_slot = None;
                    *hint = "Delete 與 F12 為系統保留急停鍵，請改用其他按鍵。".to_owned();
                } else if let Some(spec) = format_egui_hotkey(key, mods) {
                    *target = spec.clone();
                    *active_slot = None;
                    *hint = format!("已錄入按鍵：{}", spec);
                }
            }
        }
    }

    /// 送出 `fish_subscribe` 主動訂閱 ESP32-S3 UAC 釣魚即時音量波形與 BOOT 事件推播
    pub(crate) fn subscribe_fishing_telemetry(&mut self, quiet: bool) {
        let Some(local_port) = self.transport.local_port() else {
            if !quiet {
                self.fishing_hint = "請先初始化 UDP 連線後再訂閱即時遙測。".to_owned();
            }
            return;
        };
        let cmd = cmd_fish_subscribe(local_port);
        match self.transport.send_command(&cmd, "Fishing.subscribe") {
            Ok(_) => {
                let msg = format!("已訂閱 ESP32 釣魚即時遙測（本機 UDP:{}）。", local_port);
                if !quiet {
                    self.fishing_hint = msg.clone();
                }
                self.push_log(format!("[釣魚訂閱] {}", msg));
            }
            Err(err) => {
                if !quiet {
                    self.fishing_hint = format!("訂閱失敗：{}", err);
                }
                self.push_log(format!("[釣魚錯誤] 訂閱失敗：{}", err));
            }
        }
    }

    /// 將目前個人介面偏好設定同步寫入 `python/rust_ui_prefs.json`（失敗時寫入系統日誌，不靜默吞錯）
    pub(crate) fn save_ui_prefs(&mut self) {
        if ui_snapshot::snapshot_dir().is_some() || self.restored {
            return;
        }
        let prefs = config::RustUiPrefs {
            require_wow_foreground: self.require_wow_foreground,
            combat_log_keep_files: self.combat_log_keep_files,
            active_scene_id: self.active_scene_id.clone(),
            mini_hud_open: self.mini_hud_open,
            mini_hud_expanded: self.mini_hud_expanded,
            cyd_mode: self.cyd_mode.as_id().to_owned(),
            cyd_com_port: self.cyd_com_port.clone(),
            cyd_udp_host: self.cyd_udp_host.clone(),
            cyd_udp_port: self.cyd_udp_port,
            cyd_usb_left: self.cyd_usb_left,
            cyd_brightness: self.cyd_brightness,
            cyd_only_display: self.cyd_only_display,
            cyd_tiles: self.cyd_tiles.clone(),
            cyd_scene_buttons: self.cyd_scene_buttons,
            cyd_gamma: self.cyd_gamma,
            cyd_idle_screen: self.cyd_idle_screen,
            cyd_longpress: self.cyd_longpress,
            cyd_sound: self.cyd_sound,
            cyd_volume: self.cyd_volume,
            cyd_pair: self.cyd_pair.clone(),
            cyd_multi: self.cyd_multi,
            cyd_phones: self.cyd_phones.clone(),
            cyd_phone_control: self.cyd_phone_control,
            auto_udp: self.auto_udp,
            side_screen: self.side_screen.is_some(),
            side_screen_fast: self.side_screen_fast,
            side_screen_high: self.side_screen_high,
            side_screen_touch: self.side_screen_touch,
            side_screen_sound: self.side_screen_sound,
            side_screen_volume: self.side_screen_volume,
            side_screen_link: self.side_screen_link.id().to_owned(),
            side_screen_right_down: self.side_screen_right_down,
            side_bring_back: self.side_bring_back,
            board_s31: self.board_s31,
            s31_host: self.s31_host.clone(),
            s31_auto_mode: self.s31_auto_mode,
            quest_guide: self.quest_guide_on,
            s31_remind: self.s31_remind,
            s31_report: self.s31_report,
            s31_home: self.s31_home,
            s31_boss: self.s31_boss,
            s31_auto: self.s31_auto,
            s31_quick: self.s31_quick.clone(),
            s31_seen: self.s31_seen.clone(),
            s31_more: self.s31_more.clone(),
            s31_code: self.s31_code.clone(),
            s31_mouse: self.mouse_edge.id().to_owned(),
        };
        if let Err(err) = config::save_rust_ui_prefs(&prefs) {
            self.push_log(format!("[偏好設定警告] 無法儲存 rust_ui_prefs.json：{}", err));
        }
    }

    pub(crate) fn refresh_cyd_serial_ports(&mut self) {
        self.cyd_serial_ports = list_serial_ports();
        if self.cyd_com_port.is_empty() {
            if self.cyd_serial_ports.iter().any(|p| p == "COM4") {
                self.cyd_com_port = "COM4".to_owned();
            } else if let Some(last) = self.cyd_serial_ports.last() {
                self.cyd_com_port = last.clone();
            }
        }
        self.cyd_hint = if self.cyd_serial_ports.is_empty() {
            "目前未偵測到任何 Windows COM 序列埠（請檢查 CH340 USB 線是否支援資料傳輸）。".to_owned()
        } else {
            format!("偵測到序列埠：{}", self.cyd_serial_ports.join(", "))
        };
    }

    pub(crate) fn connect_cyd_panel(&mut self, toast_on_ok: bool) {
        match self.cyd_client.connect(
            self.cyd_mode,
            &self.cyd_com_port,
            &self.cyd_udp_host,
            self.cyd_udp_port,
        ) {
            Ok(summary) => {
                self.cyd_hint = format!("✅ {}", summary);
                self.push_log(format!("[CYD 副螢幕] {}", summary));
                let _ = self.cyd_client.send_raw(&cmd_cyd_orient(self.cyd_usb_left));
                let _ = self.cyd_client.send_raw(&cmd_cyd_bright(self.cyd_brightness));
                let dim_s = if self.lcd_power_draft.screensaver_enabled {
                    self.lcd_power_draft.screensaver_seconds
                } else {
                    0
                };
                let sleep_s = if self.lcd_power_draft.sleep_enabled {
                    self.lcd_power_draft.sleep_seconds
                } else {
                    0
                };
                let _ = self.cyd_client.send_raw(&cmd_cyd_power(dim_s, sleep_s));
                self.cyd_client.set_pair_key(&self.cyd_pair);
                self.push_cyd_cfg();
                self.save_ui_prefs();
                if toast_on_ok {
                    self.toast_msg = Some((
                        format!("📱 CYD 已連線：{}", summary),
                        Palette::GREEN,
                        Instant::now(),
                    ));
                }
            }
            Err(err) => {
                self.cyd_hint = format!("⚠ {}", err);
                self.push_log(format!("[CYD 連線提示] {}", err));
                if toast_on_ok {
                    self.toast_msg = Some((format!("⚠ CYD：{}", err), Palette::GOLD, Instant::now()));
                }
            }
        }
    }

    pub(crate) fn disconnect_cyd_panel(&mut self) {
        self.cyd_client.disconnect();
        self.cyd_hint = "已中斷 CYD 副螢幕連線。".to_owned();
        self.push_log("[CYD 副螢幕] 已手動中斷連線。");
    }

    pub(crate) fn flip_cyd_orientation(&mut self) {
        self.cyd_usb_left = !self.cyd_usb_left;
        self.save_ui_prefs();
        let dir_str = if self.cyd_usb_left {
            "USB 線朝左"
        } else {
            "USB 線朝右"
        };
        if self.cyd_client.is_open() {
            match self.cyd_client.send_raw(&cmd_cyd_orient(self.cyd_usb_left)) {
                Ok(()) => {
                    self.cyd_hint = format!("已切換 CYD 螢幕方向為：{}（已寫入晶片記憶）。", dir_str);
                    self.push_log(format!("[CYD 方向] {}", self.cyd_hint));
                }
                Err(e) => self.cyd_hint = format!("切換方向失敗：{}", e),
            }
        } else {
            self.cyd_hint = format!("已預設螢幕方向為：{}（連線時自動套用）。", dir_str);
        }
    }

    pub(crate) fn push_cyd_brightness(&mut self) {
        self.save_ui_prefs();
        if self.cyd_client.is_open() {
            let _ = self.cyd_client.send_raw(&cmd_cyd_bright(self.cyd_brightness));
        }
    }

    pub(crate) fn push_wifi_to_cyd(&mut self) {
        match build_cyd_wifi_set_command(&self.wifi_ssid, &self.wifi_password) {
            Ok(cmd) => {
                let safe_preview = redact_cyd_json_for_log(&cmd.to_string());
                match self.cyd_client.send_raw(&cmd) {
                    Ok(()) => {
                        self.cyd_hint = format!(
                            "已將 Wi-Fi「{}」安全寫入 CYD NVS，等待副螢幕取得區網 IP…",
                            self.wifi_ssid.trim()
                        );
                        self.push_log(format!(
                            "[CYD 配網] 已透過直連通道送出：{}",
                            safe_preview
                        ));
                        self.toast_msg = Some((
                            format!("📶 已送出 Wi-Fi「{}」至 CYD", self.wifi_ssid.trim()),
                            Palette::CYAN,
                            Instant::now(),
                        ));
                    }
                    Err(e) => {
                        self.cyd_hint = format!("寫入 CYD Wi-Fi 失敗：{}", e);
                        self.push_log(format!("[CYD 配網錯誤] {}", e));
                    }
                }
            }
            Err(e) => {
                self.cyd_hint = format!("Wi-Fi 格式錯誤：{}", e);
            }
        }
    }

    pub(crate) fn push_sample_report_to_cyd(&mut self) {
        let sample = LcdCombatMetrics {
            dps: 125_400.0,
            total: 1_520_000.0,
            crit_pct: 38.0,
            in_dodge: 3,
            in_parry: 1,
            in_block: 2,
            interrupts: 2,
            out_miss: 1,
            top_spells: vec![
                ("邪惡攻擊".to_owned(), 620_000.0, 24),
                ("剔骨".to_owned(), 410_000.0, 8),
                ("偷襲".to_owned(), 210_000.0, 5),
                ("致命毒藥".to_owned(), 180_000.0, 12),
            ],
        };
        let payload = build_cyd_report_json(&self.lcd_display_draft, &sample, true);
        match self.cyd_client.send_raw(&payload) {
            Ok(()) => {
                self.cyd_hint = "✅ 已推播全彩繁體中文戰報＋技能長條圖至 CYD！".to_owned();
                self.push_log("[CYD 測試] 已推播繁體中文戰報與前 4 招技能長條圖至 CYD。");
            }
            Err(e) => self.cyd_hint = format!("推播測試戰報失敗：{}", e),
        }
    }

    pub(crate) fn trigger_cyd_touch_cal(&mut self) {
        match self.cyd_client.send_raw(&cmd_cyd_touch_cal()) {
            Ok(()) => {
                self.cyd_hint = "🎯 已通知 CYD 進入 4 步精準觸控校正，請依序點擊副螢幕四角準星！".to_owned();
                self.push_log("[CYD 校正] 已遠端啟動 CYD 觸控螢幕 4 步校正。");
            }
            Err(e) => self.cyd_hint = format!("啟動遠端觸控校正失敗：{}", e),
        }
    }

    pub(crate) fn trigger_cyd_screensaver(&mut self) {
        match self.cyd_client.send_raw(&cmd_cyd_screensaver()) {
            Ok(()) => {
                self.cyd_hint = "🎬 已啟動 CYD 魔獸 13 職業對戰螢幕保護動畫（輕觸副螢幕即可喚醒）。".to_owned();
                self.push_log("[CYD 屏保] 已啟動 320×240 魔獸對戰螢幕保護動畫。");
            }
            Err(e) => self.cyd_hint = format!("啟動螢幕保護預覽失敗：{}", e),
        }
    }

    /// 每幀輪詢 CYD 觸控回傳指令並節流同步實戰／釣魚狀態至 CYD 副螢幕
    /// 套用多機顯示設定（啟動或停止手機副屏推送）
    pub(crate) fn apply_cyd_phones(&mut self) {
        self.cyd_phones_dirty = false;
        let enabled = self.cyd_multi;
        let list = self.cyd_phones.clone();
        match self.cyd_client.phones.configure(enabled, &list) {
            Ok(()) => {
                // 重新推送全部資料給新加入的手機
                self.cyd_client.reset_throttle();
            }
            Err(e) => self.push_log(format!("[手機副屏錯誤] {}", e)),
        }
    }

    /// 推送副螢幕偏好（閒置畫面／長按啟動／提示音）
    pub(crate) fn push_cyd_cfg(&mut self) {
        if self.cyd_client.is_open() {
            let _ = self.cyd_client.send_raw(&cmd_cyd_cfg(
                self.cyd_idle_screen,
                self.cyd_longpress,
                self.cyd_sound,
                self.cyd_volume,
            ));
        }
    }

    pub(crate) fn push_cyd_gamma(&mut self) {
        self.save_ui_prefs();
        if self.cyd_client.is_open() {
            let _ = self.cyd_client.send_raw(&cmd_cyd_gamma(self.cyd_gamma));
        }
    }

    /// 副螢幕點選切換角色設定檔：戰鬥循環執行中一律拒絕，避免中途換配置
    fn switch_profile_from_cyd(&mut self, name: &str) {
        let exists = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.profiles.contains_key(name))
            .unwrap_or(false);
        if !exists {
            self.push_log(format!("[CYD 觸控] 找不到設定檔「{}」，已忽略。", name));
            return;
        }
        if self.vision.snapshot().running {
            self.toast_msg = Some((
                "📱 CYD：戰鬥循環執行中，請先停止再切換設定檔".to_owned(),
                Palette::GOLD,
                Instant::now(),
            ));
            return;
        }
        if self.selected_profile == name {
            return;
        }
        self.selected_profile = name.to_owned();
        self.profile_delete_armed = false;
        let chosen = self.selected_profile.clone();
        if self.config_admin_blocker().is_none() {
            self.run_profile_admin(|root| profile_admin::select_profile(root, &chosen));
        }
        self.sync_endpoint_from_profile();
        self.refresh_eab_summary();
        if let Some(next_sum) = self.active_profile_summary() {
            self.hotkeys.start(&next_sum.aoe_mode.hotkey);
        }
        self.push_log(format!("[CYD 觸控] 已切換角色設定檔：{}", name));
        self.toast_msg = Some((format!("📱 CYD：已切換設定檔「{}」", name), Palette::CYAN, Instant::now()));
    }

    /// 低頻資料推送：冷卻監看、隊伍血量、即時節奏曲線、校時、設定檔清單、副螢幕偏好
    fn sync_cyd_extras(&mut self, snap: &vision::VisionSnapshot, now: Instant) {
        // 冷卻監看：只看技能節點
        let nodes: Vec<(String, bool)> = if snap.running {
            snap.node_states
                .iter()
                .filter(|n| n.name.starts_with("Skill_"))
                .map(|n| (cyd_skill_label(&n.name), n.matched))
                .collect()
        } else {
            self.cyd_cd_tracker.clear();
            Vec::new()
        };
        let cds = self.cyd_cd_tracker.update(&nodes, now);
        let cd_sig = cds
            .iter()
            .map(|c| format!("{}:{}:{}", c.label, c.ready, c.est_ds))
            .collect::<Vec<_>>()
            .join("|");
        self.cyd_client.sync_keyed(
            "cd",
            cd_sig,
            &cmd_cyd_cd(&cds),
            Duration::from_millis(150),
            Duration::from_secs(3),
        );

        // 隊伍血量
        let slots = parse_party_status_line(&snap.party.status_line);
        let party_sig = format!("{}{:?}", snap.party.enabled, slots);
        self.cyd_client.sync_keyed(
            "party",
            party_sig,
            &cmd_cyd_party(snap.party.enabled, &slots),
            Duration::from_millis(250),
            Duration::from_secs(4),
        );

        // 即時節奏曲線：最近 60 秒，每 2 秒一格換算 APM
        while self
            .cyd_dispatch_log
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            self.cyd_dispatch_log.pop_front();
        }
        let mut buckets = [0u16; 30];
        for t in &self.cyd_dispatch_log {
            let age = now.duration_since(*t).as_millis() as usize / 2000;
            if age < 30 {
                buckets[29 - age] = buckets[29 - age].saturating_add(30);
            }
        }
        let curve_sig = format!("{:?}", buckets);
        self.cyd_client.sync_keyed(
            "curve",
            curve_sig,
            &cmd_cyd_curve(&buckets, "APM"),
            Duration::from_millis(1900),
            Duration::from_secs(10),
        );

        // 校時（每分鐘變動一次簽章；30 秒補送）
        let (y, mo, d, h, mi, sec) = class_logic::local_now();
        let sod = (h * 3600 + mi * 60 + sec).clamp(0, 86_399) as u32;
        let date = cyd_date_label(y, mo, d);
        self.cyd_client.sync_keyed(
            "time",
            format!("{} {:02}:{:02}", date, h, mi),
            &cmd_cyd_time(sod, &date),
            Duration::ZERO,
            Duration::from_secs(30),
        );

        // 角色設定檔清單
        let names = self
            .loaded_config
            .doc
            .as_ref()
            .map(|d| d.profile_names())
            .unwrap_or_default();
        let prof_sig = format!("{}|{}", names.join(","), self.selected_profile);
        self.cyd_client.sync_keyed(
            "profiles",
            prof_sig,
            &cmd_cyd_profiles(&names, &self.selected_profile),
            Duration::from_millis(300),
            Duration::from_secs(20),
        );

        // 手機專屬：全部視覺節點與主控台紀錄
        if self.cyd_client.phones.active() {
            let nodes: Vec<(String, bool)> = snap
                .node_states
                .iter()
                .take(64)
                .map(|n| (n.name.clone(), n.matched))
                .collect();
            let payload = cyd_panel::cmd_phone_nodes(&nodes, snap.scan_hz, snap.avg_grab_ms);
            let sig = format!("{:?}{:.0}", nodes, snap.scan_hz);
            self.cyd_client.sync_keyed_phone("nodes", sig, &payload, Duration::from_millis(200), Duration::from_secs(3));
            if !self.cyd_phone_log.is_empty() && self.cyd_phone_log_at.elapsed() >= Duration::from_millis(400) {
                let lines: Vec<String> = self.cyd_phone_log.drain(..).collect();
                self.cyd_client.send_phone_only(&serde_json::json!({ "cmd": "log", "l": lines }));
                self.cyd_phone_log_at = Instant::now();
            }
        }

        // 副螢幕偏好（CYD 重開機後 30 秒內自動恢復）
        let cfg = cmd_cyd_cfg(self.cyd_idle_screen, self.cyd_longpress, self.cyd_sound, self.cyd_volume);
        self.cyd_client.sync_keyed(
            "cfg",
            cfg.to_string(),
            &cfg,
            Duration::from_millis(200),
            Duration::from_secs(30),
        );
    }

    /// 依使用者在設定頁勾選的項目，計算 CYD 實戰頁右側資訊格內容
    fn build_cyd_tiles(
        &mut self,
        snap: &vision::VisionSnapshot,
        apm: u16,
        dry_run: bool,
        ids: &[String],
    ) -> Vec<CydTile> {
        // 戰鬥計時：進戰記錄起點與送鍵基準，脫戰保留上一場數值
        let dispatch = snap.decision.as_ref().map(|d| d.dispatch_count).unwrap_or(0);
        match (snap.combat_active, self.cyd_combat_since) {
            (true, None) => {
                self.cyd_combat_since = Some(Instant::now());
                self.cyd_combat_dispatch_base = dispatch;
            }
            (false, Some(t)) => {
                self.cyd_combat_last_secs = t.elapsed().as_secs();
                self.cyd_combat_last_keys = dispatch.saturating_sub(self.cyd_combat_dispatch_base);
                self.cyd_combat_since = None;
            }
            _ => {}
        }
        let in_combat = self.cyd_combat_since.is_some();
        let (secs, keys) = match self.cyd_combat_since {
            Some(t) => (t.elapsed().as_secs(), dispatch.saturating_sub(self.cyd_combat_dispatch_base)),
            None => (self.cyd_combat_last_secs, self.cyd_combat_last_keys),
        };
        let live_col = if in_combat { 'w' } else { 'm' };

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let Some((_, label, _)) = cyd_panel::cyd_tile_meta(id) else {
                continue;
            };
            let tile = match id.as_str() {
                "hb" => match snap.safety.heartbeat_state {
                    HeartbeatState::Alive => CydTile::new(label, "正常", 'g'),
                    HeartbeatState::Lost => CydTile::new(label, "失聯!", 'r'),
                    _ => CydTile::new(label, "待命", 'm'),
                },
                "id" => match snap.safety.identity_state {
                    IdentityState::Match => CydTile::new(label, "吻合", 'g'),
                    IdentityState::Mismatch => CydTile::new(label, "不符!", 'r'),
                    _ => CydTile::new(label, "未開", 'm'),
                },
                "fg" => {
                    if !snap.safety.foreground_guard_enabled {
                        CydTile::new(label, "關閉", 'm')
                    } else if snap.safety.foreground_ok {
                        CydTile::new(label, "魔獸中", 'c')
                    } else {
                        CydTile::new(label, "已暫停", 'y')
                    }
                }
                "ctime" => CydTile::new(label, format!("{:02}:{:02}", secs / 60, secs % 60), live_col),
                "keys" => CydTile::new(label, keys.to_string(), live_col),
                "apm" => CydTile::new(label, apm.to_string(), if apm > 0 { 'c' } else { 'm' }),
                "next" => {
                    let v = snap
                        .decision
                        .as_ref()
                        .and_then(|d| d.pending_skill.clone())
                        .unwrap_or_else(|| "—".to_owned());
                    CydTile::new(label, v, 'c')
                }
                "gate" => {
                    let v = snap
                        .decision
                        .as_ref()
                        .map(|d| d.gate_reason.trim().to_owned())
                        .filter(|r| !r.is_empty());
                    match v {
                        Some(r) => CydTile::new(label, r, 'y'),
                        None => CydTile::new(label, "—", 'm'),
                    }
                }
                "boost" => {
                    if snap.tactics.active_boosts.is_empty() {
                        CydTile::new(label, "—", 'm')
                    } else {
                        CydTile::new(label, snap.tactics.active_boosts.join("、"), 'o')
                    }
                }
                "boss" => {
                    if !snap.tactics.boss_mode_enabled {
                        CydTile::new(label, "關閉", 'm')
                    } else if snap.tactics.boss_mode_active {
                        CydTile::new(label, "啟動", 'o')
                    } else {
                        CydTile::new(label, "待命", 'c')
                    }
                }
                "reflex" => CydTile::new(label, snap.tactics.reflex_count.to_string(), 'w'),
                "dispel" => CydTile::new(label, snap.tactics.dispel_count.to_string(), 'w'),
                "heal" => {
                    if snap.party.enabled {
                        let v = if snap.party.status_line.trim().is_empty() {
                            "啟用".to_owned()
                        } else {
                            snap.party.status_line.trim().to_owned()
                        };
                        CydTile::new(label, v, 'g')
                    } else {
                        CydTile::new(label, "關閉", 'm')
                    }
                }
                "mon" => {
                    if !self.vision.is_combat_running() {
                        CydTile::new(label, "▶ 啟動", 'm')
                    } else if dry_run {
                        CydTile::new(label, "● 模擬", 'y')
                    } else if self.vision.is_aoe_active() {
                        CydTile::new(label, "● AoE", 'y')
                    } else {
                        CydTile::new(label, "● 監控中", 'g')
                    }
                }
                "mode" => {
                    if dry_run {
                        CydTile::new(label, "模擬", 'y')
                    } else {
                        CydTile::new(label, "實送", 'g')
                    }
                }
                "scene" => {
                    let v = match self.active_scene_id.as_str() {
                        "solo" => "單刷",
                        "dungeon" => "副本",
                        "dummy" => "木樁",
                        _ => "—",
                    };
                    CydTile::new(label, v, 'c')
                }
                "fps" => {
                    if snap.running {
                        CydTile::new(label, format!("{:.0}Hz", snap.scan_hz), 'c')
                    } else {
                        CydTile::new(label, "停止", 'm')
                    }
                }
                "last" => {
                    if self.cyd_last_report_m1.is_empty() {
                        CydTile::new(label, "—", 'm')
                    } else {
                        CydTile::new(label, self.cyd_last_report_m1.clone(), 'g')
                    }
                }
                "fish" => {
                    let f = &self.fishing_telemetry;
                    if f.armed {
                        CydTile::new(label, format!("上鉤{}/{}", f.catches, f.casts), 'g')
                    } else {
                        CydTile::new(label, "待命", 'm')
                    }
                }
                "clock" => {
                    let (_, _, _, h, mi, _) = class_logic::local_now();
                    CydTile::new(label, format!("{:02}:{:02}", h, mi), 'w')
                }
                _ => continue,
            };
            out.push(tile);
        }
        out
    }

    fn poll_and_sync_cyd_panel(&mut self) {
        if self.cyd_phones_dirty {
            self.apply_cyd_phones();
        }
        let _ = self.cyd_scanner.poll();
        for ev in self.cyd_client.poll_events(32) {
            match ev {
                CydEvent::Connected { transport, detail } => {
                    self.push_log(format!("[CYD {}] {}", transport, detail));
                }
                CydEvent::Ack {
                    source,
                    kind,
                    ip,
                    usb_left,
                    bright,
                    gamma,
                    pair,
                    message,
                } => {
                    if let Some(ul) = usb_left {
                        self.cyd_usb_left = ul;
                    }
                    if let Some(b) = bright {
                        self.cyd_brightness = b;
                    }
                    // 色階以副螢幕上實際選的為準
                    if let Some(g) = gamma {
                        if g != self.cyd_gamma {
                            self.cyd_gamma = g;
                            self.save_ui_prefs();
                        }
                    }
                    // USB 連線時自動取得 Wi-Fi 配對碼
                    if let Some(p) = pair {
                        if p != self.cyd_pair {
                            self.cyd_pair = p;
                            self.cyd_client.set_pair_key(&self.cyd_pair);
                            self.save_ui_prefs();
                            self.push_log("[CYD 副螢幕] 已經由 USB 取得 Wi-Fi 配對碼並儲存。");
                        }
                    }
                    if kind == "wifi_saved" {
                        self.cyd_hint = format!("✅ CYD ({}) 已儲存 Wi-Fi「{}」並開始連線！", source, message);
                        self.push_log(format!("[CYD {}] 已儲存 Wi-Fi「{}」並重連區網。", source, message));
                    } else if !ip.is_empty() && ip != "0.0.0.0" {
                        self.cyd_hint = format!("✅ CYD ({}) 在線 · Wi-Fi IP：{}:{}", source, ip, DEFAULT_CYD_UDP_PORT);
                    }
                }
                CydEvent::Touch { source, action } => match action {
                    CydTouchAction::ToggleCombat => {
                        self.push_log(format!("[CYD 觸控 ({})] 切換戰鬥循環啟停", source));
                        self.toggle_combat_loop();
                        self.toast_msg = Some(("📱 CYD 觸控：切換戰鬥循環".to_owned(), Palette::CYAN, Instant::now()));
                    }
                    CydTouchAction::ToggleAoe => {
                        self.toggle_aoe_mode("CYD 觸控");
                        self.toast_msg = Some(("📱 CYD 觸控：切換單體 / AoE".to_owned(), Palette::GOLD, Instant::now()));
                    }
                    CydTouchAction::EmergencyStop => {
                        self.push_log(format!("[CYD 觸控 ({})] 觸發緊急停止！", source));
                        self.stop_all();
                        self.toast_msg = Some(("📱 CYD 觸控：已緊急停止全部操作！".to_owned(), Palette::RED, Instant::now()));
                    }
                    CydTouchAction::SetScene(sc) => {
                        let static_id = match sc.as_str() {
                            "solo" => "solo",
                            "dungeon" => "dungeon",
                            _ => "dummy",
                        };
                        self.apply_scene_mode(static_id);
                        self.toast_msg = Some((
                            format!("📱 CYD 觸控：已切換場景 ({})", static_id),
                            Palette::CYAN,
                            Instant::now(),
                        ));
                    }
                    CydTouchAction::FishStop => {
                        match self.transport.send_command(&cmd_fish_stop(), "CYD 遠端停釣") {
                            Ok(_) => self.push_log("[CYD 觸控] 已送出遠端停止釣魚指令。"),
                            Err(e) => self.push_log(format!("[CYD 停釣錯誤] {}", e)),
                        }
                        self.toast_msg = Some(("📱 CYD 觸控：遠端停止釣魚".to_owned(), Palette::GOLD, Instant::now()));
                    }
                    CydTouchAction::FishLure => {
                        match self.transport.send_command(&cmd_fish_action("lure"), "CYD 補釣餌") {
                            Ok(_) => self.push_log("[CYD 觸控] 已送出測試上釣餌指令。"),
                            Err(e) => self.push_log(format!("[CYD 上餌錯誤] {}", e)),
                        }
                    }
                    CydTouchAction::SetProfile(name) => {
                        self.switch_profile_from_cyd(&name);
                    }
                    CydTouchAction::Remote { cmd, arg } => {
                        // 遙控只接受手機副屏來源，CYD 本體不會送這類事件
                        if source.starts_with("手機") {
                            self.handle_phone_remote(&source, &cmd, &arg);
                        }
                    }
                    CydTouchAction::FishOpen => {
                        match self.transport.send_command(&cmd_fish_action("open"), "CYD 開魚箱") {
                            Ok(_) => self.push_log("[CYD 觸控] 已送出測試開箱子指令。"),
                            Err(e) => self.push_log(format!("[CYD 開箱錯誤] {}", e)),
                        }
                    }
                },
                CydEvent::Error(err) => {
                    self.cyd_hint = format!("⚠ {}", err);
                    self.push_log(format!("[CYD 警告] {}", err));
                }
                CydEvent::Disconnected => {
                    self.push_log("[CYD 副螢幕] 背景連線已中斷。");
                }
            }
        }

        self.sync_phone_ctl();

        if !self.cyd_client.is_open() {
            return;
        }

        let now = Instant::now();
        while self
            .cyd_dispatch_times
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(15))
        {
            self.cyd_dispatch_times.pop_front();
        }
        let apm = (self.cyd_dispatch_times.len() * 4).min(999) as u16;

        let snap = self.vision.snapshot();
        let (mut role, mut spec) = self
            .active_profile_summary()
            .map(|s| {
                (
                    s.profile_name.clone(),
                    format!(
                        "{}{}",
                        class_key_zh(&s.selected_class),
                        Self::spec_zh_name(&s.selected_class, &s.selected_spec)
                    ),
                )
            })
            .unwrap_or_else(|| ("待命角色".to_owned(), "未選專精".to_owned()));

        if snap.safety.identity_state == IdentityState::Match
            && !snap.safety.identity_summary.is_empty()
        {
            let parts: Vec<&str> = snap.safety.identity_summary.split('／').collect();
            if let Some(n) = parts.first().filter(|s| !s.is_empty()) {
                role = (*n).to_owned();
            }
            let c = parts.get(1).copied().unwrap_or("");
            let sp = parts.get(2).copied().unwrap_or("");
            if !c.is_empty() || !sp.is_empty() {
                spec = format!("{}{}", c, sp);
            }
        }

        let skill_lbl = snap
            .decision
            .as_ref()
            .and_then(|d| d.chosen_skill.clone().or_else(|| d.pending_skill.clone()))
            .unwrap_or_else(|| self.cyd_last_skill.clone());

        let hb_state = match snap.safety.heartbeat_state {
            HeartbeatState::Alive => 1,
            HeartbeatState::Lost => 3,
            _ => 0,
        };
        let id_state = match snap.safety.identity_state {
            IdentityState::Match => 1,
            IdentityState::Mismatch => 2,
            _ => 0,
        };
        let fg_state = if !snap.safety.foreground_guard_enabled {
            0
        } else if snap.safety.foreground_ok {
            1
        } else {
            2
        };

        if self.cyd_client.phones.active() {
            let names = self.skill_names(&skill_lbl);
            self.cyd_client.sync_keyed_phone("names", names.to_string(), &names, Duration::from_millis(100), Duration::from_secs(3));
        }
        let live = CydLiveState {
            role,
            spec,
            key: self.cyd_last_key.clone(),
            skill: skill_lbl,
            scene: self.active_scene_id.clone(),
            running: snap.combat_active,
            dry_run: self.transport.output_mode() == OutputMode::DryRun,
            aoe: self.vision.is_aoe_active(),
            hb_state,
            id_state,
            fg_state,
            paused: self.vision.is_combat_running() && self.vision.is_paused(),
            apm,
            key_history: self.cyd_key_hist.iter().cloned().collect::<Vec<_>>().join(" "),
        };
        self.cyd_client.sync_live_state(&live);
        self.sync_cyd_extras(&snap, now);

        let ids = self.cyd_tiles.clone();
        let tiles = self.build_cyd_tiles(&snap, apm, live.dry_run, &ids);
        if self.cyd_client.phones.active() {
            let all_ids: Vec<String> = cyd_panel::CYD_TILE_CATALOG.iter().map(|(k, ..)| k.to_string()).collect();
            let all = self.build_cyd_tiles(&snap, apm, live.dry_run, &all_ids);
            let payload = cyd_panel::cmd_phone_tiles_all(&all_ids, &all);
            self.cyd_client.sync_keyed_phone("tiles_all", payload.to_string(), &payload, Duration::from_millis(250), Duration::from_secs(3));
        }
        let scene_buttons = self.cyd_scene_buttons;
        self.cyd_client.sync_tiles(&tiles, scene_buttons);

        if self.active_page == Page::Fishing
            || self.fishing_telemetry.armed
            || self.cyd_client.fish_shown_armed()
            || self.fishing_telemetry.casts > 0
            || !self.loot.latest_item.is_empty()
        {
            let rate = self
                .fishing_telemetry
                .success_rate_pct()
                .map(|r| format!("{:.0}%", r))
                .unwrap_or_else(|| "—".to_owned());
            let fish = CydFishState {
                armed: self.fishing_telemetry.armed,
                state: self.fishing_telemetry.state.clone(),
                level: self.fishing_telemetry.level,
                peak: self.fishing_telemetry.peak,
                threshold: self.fishing_telemetry.threshold.max(1),
                casts: self.fishing_telemetry.casts,
                catches: self.fishing_telemetry.catches,
                rate,
                loot: self.loot.latest_item.clone(),
                loot_seq: self.loot.picked,
            };
            self.cyd_client.sync_fish_state(&fish);
        }
    }

    /// 以 Windows 檔案總管開啟指定資料夾（若目錄尚未建立則先自動建立）
    pub(crate) fn open_folder_in_explorer(&mut self, dir: &std::path::Path, label: &str) {
        if let Err(err) = std::fs::create_dir_all(dir) {
            self.push_log(format!("[開啟目錄錯誤] 無法建立 {} ({})：{}", label, dir.display(), err));
            return;
        }
        match std::process::Command::new("explorer.exe").arg(dir).spawn() {
            Ok(_) => self.push_log(format!("[開啟目錄] 已打開 {}：{}", label, dir.display())),
            Err(err) => self.push_log(format!("[開啟目錄錯誤] 無法開啟檔案總管：{}", err)),
        }
    }

    /// 用預設瀏覽器開網頁
    pub(crate) fn open_web_page(&mut self, url: &str) {
        match open_url(url) {
            Ok(()) => self.push_log(format!("[開啟網頁] {url}")),
            Err(code) => self.push_log(format!("[開啟網頁錯誤] 瀏覽器打不開 {url}（代碼 {code}）")),
        }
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
                    if let Some(tr) = self.fishing_telemetry.observe_reply(&reply) {
                        self.handle_fishing_transition(tr, self.board_s31);
                    }
                    if let Some(ev_name) = reply.get("event").and_then(|v| v.as_str()) {
                        if !ev_name.is_empty() && ev_name != "heartbeat" {
                            let _ = append_fishing_csv(&self.fishing_telemetry, ev_name);
                        }
                    }
                    let obs = self.reply_watch.observe(&reply, received_at);
                    self.recorder.record_ack_at(
                        !obs.is_error,
                        if obs.is_error {
                            Some(obs.text.as_str())
                        } else {
                            None
                        },
                        received_at,
                    );
                    if obs.is_error {
                        self.push_log(format!("[ESP32 錯誤] {}", obs.text));
                        // 手機按的開始釣魚被韌體拒絕：把原因告訴手機
                        if reply.get("action").and_then(|v| v.as_str()) == Some("fish_start") {
                            let code = reply.get("msg").and_then(|v| v.as_str()).unwrap_or("");
                            let text = format!("沒有開始釣魚：{}", firmware_replies::error_text(code));
                            self.cyd_client.phones.send_handle().send(json!({"cmd": "rcmsg", "t": text}).to_string());
                        }
                        if obs.stop {
                            self.push_log("[安全保護] 連續致命錯誤達門檻，自動停止全部操作！");
                            self.stop_all();
                        }
                    } else {
                        self.push_log(format!("[ACK] {}", reply));
                    }
                }
                TransportEvent::Push { reply, received_at } => {
                    // 釣魚遙測推播：更新狀態與 CSV，不寫日誌（每次上鉤／拋竿都會推，太多）
                    self.last_ack_at = Some(received_at);
                    self.conn_state = ConnState::Connected;
                    if let Some(tr) = self.fishing_telemetry.observe_reply(&reply) {
                        self.handle_fishing_transition(tr, self.board_s31);
                    }
                    if let Some(ev_name) = reply.get("event").and_then(|v| v.as_str()) {
                        if !ev_name.is_empty() && ev_name != "heartbeat" {
                            let _ = append_fishing_csv(&self.fishing_telemetry, ev_name);
                        }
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

    pub(crate) fn board_name(&self) -> &'static str {
        if self.board_s31 { "S31" } else { "S3" }
    }

    fn conn_badge_info(&self) -> (String, Color32) {
        match self.conn_state {
            ConnState::Idle => (format!("○ {} 按鍵未連線", self.board_name()), Palette::FG_MUTED),
            ConnState::Waiting => (format!("● 等待 {} 回覆 {}", self.board_name(), self.connected_host), Palette::GOLD),
            ConnState::Connected => (format!("● {} 已連線 {}", self.board_name(), self.connected_host), Palette::GREEN),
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

    /// 初始化 UDP 後：送 `lcd_config`（電源設定）與中文角色身分（Python `send_lcd_power_config` + `push_lcd_identity`）
    fn push_lcd_on_connect(&mut self) {
        let power = self
            .loaded_config
            .doc
            .as_ref()
            .and_then(|d| d.profiles.get(&self.selected_profile))
            .map(|p| p.global.lcd_power.clone())
            .unwrap_or_default();
        match self.transport.send_command(&power.to_udp_command(), "LCD 電源設定") {
            Ok(_) => self.push_log("[LCD] 電源設定已排入 UDP，等待 ESP32 確認。"),
            Err(e) => self.push_log(format!("[LCD 錯誤] 電源設定未送出：{}", e)),
        }
        // 讓戰鬥中的自動身分同步重新推送一次
        self.lcd_last_identity_key.clear();
        self.push_profile_identity_to_lcd();
    }

    /// Profile 下拉顯示文字：「名稱　職業・專精・Lv.等級」（等級來自遊戲 SavedVariables，每 30 秒重讀）
    pub(crate) fn profile_display_label(&mut self, name: &str) -> String {
        if self.character_levels_at.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            self.character_levels = crate::combat_settings::load_character_levels();
            self.character_levels_at = Some(std::time::Instant::now());
        }
        let Some(p) = self.loaded_config.doc.as_ref().and_then(|d| d.profiles.get(name)) else {
            return name.to_owned();
        };
        let mut parts: Vec<String> = Vec::new();
        if !p.selected_class.is_empty() {
            parts.push(class_key_zh(&p.selected_class).to_owned());
        }
        if !p.selected_spec.is_empty() {
            parts.push(Self::spec_zh_name(&p.selected_class, &p.selected_spec));
        }
        let class_key = format!("#{}", crate::eab_sync::class_id_to_wow(&p.selected_class));
        if let Some(lv) = self.character_levels.get(name).or_else(|| self.character_levels.get(&class_key)) {
            parts.push(format!("Lv.{lv}"));
        }
        if parts.is_empty() {
            name.to_owned()
        } else {
            format!("{name}　{}", parts.join("・"))
        }
    }

    /// 專精代號轉中文名稱（找不到時原樣回傳）
    fn spec_zh_name(class_id: &str, spec_id: &str) -> String {
        crate::class_logic::data()
            .spec_def(class_id, spec_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| spec_id.to_owned())
    }

    /// 將角色身分渲染為中文點陣並送至 ESP32 LCD：
    /// 遊戲身分已比對相符時用遊戲角色名／英雄天賦，否則用 Profile 名稱（Python `push_lcd_identity`）
    fn push_profile_identity_to_lcd(&mut self) {
        let Some(sum) = self.active_profile_summary() else {
            self.hardware_hint = "尚未載入任何設定檔，無法同步 LCD。".to_owned();
            return;
        };
        let cls_zh = class_key_zh(&sum.selected_class);
        let mut name = sum.profile_name.clone();
        let mut spec_zh = Self::spec_zh_name(&sum.selected_class, &sum.selected_spec);
        let mut hero = String::new();
        let snap = self.vision.snapshot();
        if snap.safety.identity_state == IdentityState::Match && !snap.safety.identity_summary.is_empty() {
            let parts: Vec<&str> = snap.safety.identity_summary.split('／').collect();
            if parts.get(1).copied() == Some(cls_zh) {
                name = parts.first().copied().unwrap_or("").to_owned();
                if let Some(s) = parts.get(2).filter(|s| !s.is_empty()) {
                    spec_zh = (*s).to_owned();
                }
                hero = parts.get(3).copied().unwrap_or("").to_owned();
            }
        }
        let cmds = identity_commands(&name, cls_zh, &spec_zh, &hero);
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
            name, cls_zh, spec_zh, sent
        );
        self.push_log(format!("[LCD 同步] {}", self.hardware_hint));
    }

    /// 戰鬥中依 IdentityGuard 狀態自動同步中文角色或「職業不符」警示至 ESP32 LCD（具去重快取）
    fn sync_lcd_identity_if_needed(&mut self) {
        if self.cyd_only_display && self.cyd_client.is_open() {
            return;
        }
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
                    .map(|s| crate::zh::class_spec(&s.selected_class, &s.selected_spec))
                    .unwrap_or_else(|| "未知設定".to_owned());
                for cmd in mismatch_commands(&sf.identity_summary, &expected) {
                    let _ = self.transport.send_command(&cmd, "LCD 身分不符警示");
                }
                self.push_log("[LCD 自動同步] 已推送「職業不符」紅色警示至 ESP32 螢幕。");
            }
            _ => {}
        }
    }

}

impl eframe::App for ControllerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.last_frame_ms = ctx.input(|i| i.stable_dt * 1000.0);
        self.snapshot_tick(ctx);
        self.poll_transport_events();
        self.poll_vision_and_f8_events();
        self.poll_damage_strip();
        self.poll_pending_lcd_summaries();
        self.poll_loot();
        self.sync_lcd_identity_if_needed();
        self.maybe_auto_connect_udp();
        // 在 S31 上點選了傳輸方式：跟著改並記住
        if let Some(link) = self.side_screen.as_ref().map(|s| s.link()).filter(|l| *l != self.side_screen_link) {
            self.side_screen_link = link;
            self.save_ui_prefs();
        }
        self.poll_side_turn();
        self.poll_and_sync_cyd_panel();
        if self.lan_discoverer.poll() {
            self.on_boards_scanned();
        }
        self.tick_auto_mode();
        self.tick_quest_guide();
        self.tick_s31();
        self.tick_locate();
        self.tick_s31_panel();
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
            || self.cyd_scanner.scanning
            || self.cyd_client.is_open()
        {
            // 視覺監控、戰鬥循環、批量加工或區網掃描運作中，每 50ms 刷新一次
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            // 維持輕量輪詢（150ms），確保全域 Delete / AoE 熱鍵在背景未聚焦時也能即時響應
            ctx.request_repaint_after(Duration::from_millis(150));
        }

        self.render_sidebar(ctx);
        self.render_statusbar(ctx);

        let narrow = ctx.screen_rect().width() < 860.0;
        let pad_x = if narrow { 10 } else { 18 };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Palette::BG_APP)
                    .inner_margin(egui::Margin::symmetric(pad_x, 12)),
            )
            .show(ctx, |ui| {
                self.render_header(ui);
                let mut area = egui::ScrollArea::vertical();
                if let Some(off) = self.snapshot_scroll() {
                    area = area.vertical_scroll_offset(off);
                }
                area.show(ui, |ui| {
                    self.render_page_body(ctx, ui);
                });
            });

        self.render_mini_hud_viewport(ctx);
        self.render_aoe_overlay(ctx);
        self.render_locate_alarm(ctx);
        self.render_talent_window(ctx);
        self.render_spellbook_windows(ctx);
        self.render_bar_designer(ctx);
        self.render_tour_and_wa(ctx);
        self.render_toast_overlay(ctx);

        // Phase 17：互動式快速上手導覽與完整快捷鍵一覽彈窗
        if self.show_guide_modal {
            let mut open = self.show_guide_modal;
            let mut start_tour = false;
            egui::Window::new("❓ ESP32 Rust 主控台 — 快速導覽與快捷鍵一覽")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(520.0)
                .show(ctx, |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("🎓 開始互動導覽（逐步切換分頁＋模擬畫面）").strong().color(Color32::WHITE))
                                .fill(Palette::ACCENT),
                        )
                        .clicked()
                    {
                        start_tour = true;
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("🚀 五步快速上手：").strong().color(Palette::CYAN));
                    ui.label("1. 到「版本資訊」確認 ESP32 韌體與魔獸插件皆為最新（可一鍵同步插件）。");
                    ui.label("2. 維持預設「Dry Run 安全模式」，切進魔獸按 Delete 啟動，確認心跳綠燈與角色身分正確。");
                    ui.label("3. 點右上角「📌 迷你列」開啟置頂懸浮列，可隨時切單刷／副本／木樁／AoE。");
                    ui.label("4. 確認無誤後切換為「UDP 實機輸出」→「初始化 UDP」→ 開始實戰！");
                    ui.label("5. 打完可到「戰鬥報告」查看 GCD 利用率、WoWCombatLog 真實 DPS 並推播至 LCD。");
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(RichText::new("⌨ 全域快捷鍵一覽：").strong().color(Palette::GOLD));
                    ui.label("• Delete          ：一鍵啟動／停止戰鬥循環");
                    ui.label("• F7（可自訂）    ：切換 單體 / 群怪 AoE 模式（附提示音）");
                    ui.label("• Ctrl + Delete   ：開關 Mini HUD 置頂懸浮列");
                    ui.label("• Ctrl + Alt + 1/2/3 ：熱切場景（1=單刷 / 2=副本 / 3=打木樁）");
                    ui.label("• F8              ：螢幕採色抓點（於技能分頁啟用時）");
                    ui.label("• F12             ：全域急停（立即停止戰鬥、釣魚與批量加工）");
                });
            self.show_guide_modal = open && !start_tour;
            if start_tour {
                self.tour_start();
            }
        }
    }
}

/// 交給 Windows 用預設瀏覽器開網址。不能用 explorer.exe：它把「=」當參數分隔，
/// 網址裡有「quest=編號」時會改開「文件」資料夾
#[cfg(windows)]
fn open_url(url: &str) -> Result<(), isize> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // 大於 32 才是成功
    if r.0 as isize > 32 { Ok(()) } else { Err(r.0 as isize) }
}

#[cfg(not(windows))]
fn open_url(_url: &str) -> Result<(), isize> {
    Err(0)
}

#[cfg(all(test, windows))]
mod open_url_tests {
    /// 會真的開瀏覽器，要看時才跑
    #[test]
    #[ignore]
    fn opens_quest_page() {
        assert_eq!(super::open_url(&crate::quest_guide::web_url(82946)), Ok(()));
    }
}

/// 只讓一個主控台執行：兩個同時開會重複送按鍵、搶著控制板子。
fn window_title() -> String {
    format!("ESP32 Macro Controller — Rust Native v{RUST_APP_VERSION}")
}

/// 已經有一個開著就把它叫到前面，回傳 false；剛關掉的等它結束
#[cfg(windows)]
fn only_instance(title: &str) -> bool {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
    for _ in 0..25 {
        unsafe {
            let Ok(m) = CreateMutexW(None, false, w!("Local\\esp32-rust-controller")) else { return true };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true; // 不關閉，程式結束時系統會收
            }
            let _ = CloseHandle(m);
            if let Ok(h) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                window_guard::rescue(h);
                let _ = SetForegroundWindow(h);
                return false;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

#[cfg(not(windows))]
fn only_instance(_title: &str) -> bool {
    true
}

fn main() -> eframe::Result<()> {
    if ui_snapshot::snapshot_dir().is_none() && !only_instance(&window_title()) {
        return Ok(());
    }
    #[cfg(windows)]
    window_guard::watch(window_title());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title())
            .with_inner_size([1020.0, 680.0])
            .with_min_inner_size([720.0, 480.0]),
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
