//! Windows DXGI Desktop Duplication 高速螢幕擷取、GDI BitBlt 自動回退與節點採色比對引擎（Phase 3）。
//!
//! 職責單一：
//! - 優先透過 DXGI Desktop Duplication 僅拷貝啟用節點的最小外接矩形（frame_rect），避免全螢幕 CPU 拷貝。
//! - 若遇跨螢幕、遠端桌面、雙顯卡或 DXGI ACCESS_LOST，自動回退至 Win32 GDI BitBlt 並明確回報後端狀態。
//! - 100% 對齊 Python `v4.4.0`（`decision.py` / `detector.py`）的像素比對、容差、亮度閾值與 1x1 / 3x3 / 5x5 取樣規則。
//! - 以獨立背景執行緒運作並統計每秒 `avg_grab_ms` / `max_grab_ms` / `avg_scan_ms` / `scan_hz`。

use crate::combat_tactics::{
    apply_priority_boosts, match_color_region, validate_priority_boosts, BossPriorityConfig,
    CombatTacticsSnapshot, DispelGuardConfig, DispelGuardEngine, HunterMarkConfig, OpenerMark,
    PriorityBoostRule, ReflexGuardConfig, ReflexGuardEngine,
};
use crate::config::{AoeModeConfig, ColorNode};
use crate::decision::{
    pick_tactical, AoeTabScheduler, AutoAoeDetector, CombatDispatch, DecisionEngine, DecisionSnapshot, TacticalPick,
};
use crate::party_healer::{
    format_party_status, parse_roi, scan_party_bgra, PartyHealerEngine, PartyHealerSnapshot,
    PartyScannerConfig, PartySlotScan, PartySupportConfig,
};
use crate::profession::{PostCombatLootController, ProfessionAssistConfig};
use crate::safety_guards::{
    evaluate_cast_guard, quantize_rgb, CastGuardConfig, ForegroundGuard, GuardEvent,
    HeartbeatGuardConfig, HeartbeatMonitor, IdentityGuardConfig, IdentityMonitor,
    SafetyGuardSnapshot, IDENTITY_CELLS, IDENTITY_CELL_W,
};
use crate::transport::CommandSink;
use eframe::egui;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 戰鬥決策啟動參數（僅在戰鬥循環模式使用；純視覺監控模式為 None）
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(Default))]
pub struct CombatConfig {
    pub combat_mode: String,
    pub selected_class: String,
    pub selected_spec: String,
    pub skill_priority: Vec<String>,
    pub aoe_mode: AoeModeConfig,
    pub heartbeat_guard: HeartbeatGuardConfig,
    pub identity_guard: IdentityGuardConfig,
    pub cast_guard: CastGuardConfig,
    pub reflex_guard: ReflexGuardConfig,
    pub dispel_guard: DispelGuardConfig,
    pub boss_priority: BossPriorityConfig,
    pub priority_boosts: Vec<PriorityBoostRule>,
    pub hunter_mark: HunterMarkConfig,
    pub party_scanner: PartyScannerConfig,
    pub party_support: PartySupportConfig,
    pub profession_assist: ProfessionAssistConfig,
    pub require_wow_foreground: bool,
}

/// 螢幕矩形區域（座標可為負值，以支援多螢幕虛擬桌面）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn right(self) -> i32 {
        self.left + self.width
    }

    pub fn bottom(self) -> i32 {
        self.top + self.height
    }

    pub fn contains_rect(self, inner: Rect) -> bool {
        inner.left >= self.left
            && inner.top >= self.top
            && inner.right() <= self.right()
            && inner.bottom() <= self.bottom()
    }
}

/// 單輪共用畫面緩衝（BGRA 32-bit 連續記憶體）
#[derive(Debug, Clone)]
pub struct FrameBuffer {
    pub bounds: Rect,
    pub bgra: Vec<u8>,
}

impl FrameBuffer {
    /// 從緩衝區安全讀取單一像素並轉換為 RGB（越界時回傳 None）
    pub fn pixel_rgb(&self, x: i32, y: i32) -> Option<(u8, u8, u8)> {
        if x < self.bounds.left
            || y < self.bounds.top
            || x >= self.bounds.right()
            || y >= self.bounds.bottom()
        {
            return None;
        }
        let ox = (x - self.bounds.left) as usize;
        let oy = (y - self.bounds.top) as usize;
        let stride = self.bounds.width as usize;
        let idx = (oy * stride + ox) * 4;
        if idx + 3 >= self.bgra.len() {
            return None;
        }
        // Windows DXGI / GDI 皆為 BGRA 排列
        Some((self.bgra[idx + 2], self.bgra[idx + 1], self.bgra[idx]))
    }

    /// 讀取以 (x, y) 為中心的 size×size 區域像素（與 Python `get_region_rgb` 邊界鉗制規則一致）
    pub fn region_rgb(&self, x: i32, y: i32, size: i32) -> Vec<(u8, u8, u8)> {
        let s = size.max(1);
        let max_left = (self.bounds.right() - s).max(self.bounds.left);
        let max_top = (self.bounds.bottom() - s).max(self.bounds.top);
        let start_x = (x - s / 2).clamp(self.bounds.left, max_left);
        let start_y = (y - s / 2).clamp(self.bounds.top, max_top);

        let mut out = Vec::with_capacity((s * s) as usize);
        for dy in 0..s {
            for dx in 0..s {
                if let Some(rgb) = self.pixel_rgb(start_x + dx, start_y + dy) {
                    out.push(rgb);
                }
            }
        }
        out
    }
}

/// 單一節點即時取樣結果
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(Default))]
#[allow(dead_code)]
pub struct NodeLiveState {
    pub name: String,
    pub target_x: i32,
    pub target_y: i32,
    pub target_rgb: (u8, u8, u8),
    pub tolerance: u16,
    pub mode: String,
    pub sample_mode: String,
    pub actual_rgb: (u8, u8, u8),
    pub brightness: f32,
    pub matching_pixels: usize,
    pub total_pixels: usize,
    pub ratio: f32,
    pub matched: bool,
    pub note: String,
}

/// 視覺引擎效能與狀態快照（供 UI 讀取）
#[derive(Debug, Clone)]
pub struct VisionSnapshot {
    pub running: bool,
    pub combat_active: bool,
    pub backend_label: String,
    pub frame_rect: Option<Rect>,
    pub avg_grab_ms: f32,
    pub max_grab_ms: f32,
    pub avg_scan_ms: f32,
    pub scan_hz: f32,
    pub total_scans: u64,
    pub last_error: Option<String>,
    pub node_states: Vec<NodeLiveState>,
    pub decision: Option<DecisionSnapshot>,
    pub safety: SafetyGuardSnapshot,
    pub tactics: CombatTacticsSnapshot,
    pub party: PartyHealerSnapshot,
    /// 插件回報的技能結果
    pub cast: crate::cast_report::CastView,
}

impl Default for VisionSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            combat_active: false,
            backend_label: "待命（尚未啟動）".to_owned(),
            frame_rect: None,
            avg_grab_ms: 0.0,
            max_grab_ms: 0.0,
            avg_scan_ms: 0.0,
            scan_hz: 0.0,
            total_scans: 0,
            last_error: None,
            node_states: Vec::new(),
            decision: None,
            safety: SafetyGuardSnapshot::default(),
            tactics: CombatTacticsSnapshot::default(),
            party: PartyHealerSnapshot::default(),
            cast: Default::default(),
        }
    }
}

/// 依 `sample_mode` 取得對應取樣邊長（與 Python `detector.py::sample_node` 一致）
pub fn sample_size_for_mode(sample_mode: &str) -> i32 {
    match sample_mode {
        "3x3" => 3,
        "5x5" => 5,
        _ => 1,
    }
}

/// 單一像素是否符合節點條件（100% 對齊 Python `decision.py::node_matches`）
pub fn node_matches_pixel(rgb: (u8, u8, u8), node: &ColorNode) -> bool {
    if !node.enabled {
        return false;
    }
    let (r, g, b) = rgb;
    if node.mode == "color" {
        let tol = i32::from(node.tolerance);
        return (i32::from(r) - i32::from(node.r)).abs() <= tol
            && (i32::from(g) - i32::from(node.g)).abs() <= tol
            && (i32::from(b) - i32::from(node.b)).abs() <= tol;
    }
    let value = if node.mode == "red" {
        f32::from(r)
    } else {
        (f32::from(r) + f32::from(g) + f32::from(b)) / 3.0
    };
    value > f32::from(node.threshold)
}

/// 計算所有已啟用且為 `desktop_absolute` 節點的最小外接矩形（±8px 緩衝，上限 600,000 px）
pub fn compute_frame_rect(nodes: &[(String, ColorNode)], desktop: Rect) -> Option<Rect> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut count = 0usize;

    for (_, node) in nodes {
        if node.enabled && node.coordinate_mode == "desktop_absolute" {
            min_x = min_x.min(node.x);
            min_y = min_y.min(node.y);
            max_x = max_x.max(node.x);
            max_y = max_y.max(node.y);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }

    let x0 = (min_x - 8).max(desktop.left);
    let y0 = (min_y - 8).max(desktop.top);
    let x1 = (max_x + 8).min(desktop.right());
    let y1 = (max_y + 8).min(desktop.bottom());
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0 || h <= 0 || (i64::from(w) * i64::from(h)) > 600_000 {
        return None;
    }
    Some(Rect {
        left: x0,
        top: y0,
        width: w,
        height: h,
    })
}

/// 依啟用的安全防護區域動態擴張單輪擷取外接矩形（盡可能 0 額外截圖開銷；若施法條過遠超限則改用獨立 5x5 取樣）
/// 讀插件的一排色條，每格取中間那一點
fn strip_cells(frame: &FrameBuffer, x: i32, y: i32, tolerance: u16) -> Vec<Option<(u8, u8, u8)>> {
    (0..IDENTITY_CELLS as i32).map(|i| frame.pixel_rgb(x + i * IDENTITY_CELL_W + IDENTITY_CELL_W / 2, y).and_then(|rgb| quantize_rgb(rgb, tolerance))).collect()
}

fn expand_rect_for_guards(base: Rect, combat: Option<&CombatConfig>, desktop: Rect) -> Rect {
    let Some(cfg) = combat else {
        return base;
    };
    let mut x0 = base.left;
    let mut y0 = base.top;
    let mut x1 = base.right();
    let mut y1 = base.bottom();

    let mut include_box = |bx0: i32, by0: i32, bx1: i32, by1: i32| {
        let nx0 = x0.min(bx0 - 4).max(desktop.left);
        let ny0 = y0.min(by0 - 4).max(desktop.top);
        let nx1 = x1.max(bx1 + 4).min(desktop.right());
        let ny1 = y1.max(by1 + 4).min(desktop.bottom());
        let w = nx1 - nx0;
        let h = ny1 - ny0;
        if w > 0 && h > 0 && (i64::from(w) * i64::from(h)) <= 600_000 {
            x0 = nx0;
            y0 = ny0;
            x1 = nx1;
            y1 = ny1;
        }
    };

    if cfg.heartbeat_guard.enabled {
        let half = cfg.heartbeat_guard.sample_size() / 2;
        include_box(
            cfg.heartbeat_guard.x - half,
            cfg.heartbeat_guard.y - half,
            cfg.heartbeat_guard.x + half + 1,
            cfg.heartbeat_guard.y + half + 1,
        );
    }
    if cfg.identity_guard.enabled {
        include_box(
            cfg.identity_guard.x,
            cfg.identity_guard.y,
            cfg.identity_guard.x + cfg.identity_guard.strip_width(),
            cfg.identity_guard.y + 1,
        );
    }
    let cast_y = cfg.identity_guard.y + crate::cast_report::CAST_Y_OFFSET;
    include_box(cfg.identity_guard.x, cast_y, cfg.identity_guard.x + cfg.identity_guard.strip_width(), cast_y + 1);
    if cfg.cast_guard.enabled {
        let half = cfg.cast_guard.sample_size() / 2;
        include_box(
            cfg.cast_guard.x - half,
            cfg.cast_guard.y - half,
            cfg.cast_guard.x + half + 1,
            cfg.cast_guard.y + half + 1,
        );
    }
    if cfg.reflex_guard.lowhp_enabled {
        let half = cfg.reflex_guard.sample_size() / 2;
        include_box(
            cfg.reflex_guard.lowhp_x - half,
            cfg.reflex_guard.lowhp_y - half,
            cfg.reflex_guard.lowhp_x + half + 1,
            cfg.reflex_guard.lowhp_y + half + 1,
        );
    }
    if cfg.reflex_guard.interrupt_enabled {
        let half = cfg.reflex_guard.sample_size() / 2;
        include_box(
            cfg.reflex_guard.interrupt_x - half,
            cfg.reflex_guard.interrupt_y - half,
            cfg.reflex_guard.interrupt_x + half + 1,
            cfg.reflex_guard.interrupt_y + half + 1,
        );
    }
    if cfg.dispel_guard.enabled {
        let half = cfg.dispel_guard.sample_size() / 2;
        include_box(
            cfg.dispel_guard.x - half,
            cfg.dispel_guard.y - half,
            cfg.dispel_guard.x + half + 1,
            cfg.dispel_guard.y + half + 1,
        );
    }
    if cfg.boss_priority.enabled {
        let half = cfg.boss_priority.sample_size() / 2;
        include_box(
            cfg.boss_priority.x - half,
            cfg.boss_priority.y - half,
            cfg.boss_priority.x + half + 1,
            cfg.boss_priority.y + half + 1,
        );
    }
    for rule in &cfg.priority_boosts {
        if rule.enabled {
            let half = rule.sample_size() / 2;
            include_box(
                rule.x - half,
                rule.y - half,
                rule.x + half + 1,
                rule.y + half + 1,
            );
        }
    }
    if cfg.aoe_mode.enabled && cfg.aoe_mode.auto_detect && cfg.aoe_mode.auto_x >= 0 {
        include_box(
            cfg.aoe_mode.auto_x - 1,
            cfg.aoe_mode.auto_y - 1,
            cfg.aoe_mode.auto_x + 2,
            cfg.aoe_mode.auto_y + 2,
        );
    }

    Rect {
        left: x0,
        top: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

/// 針對單一節點從共用畫面緩衝執行取樣與比例判定（完整支援 `desktop_absolute` 與 `wow_client`）
pub fn evaluate_node(frame: &FrameBuffer, name: &str, node: &ColorNode) -> NodeLiveState {
    let size = sample_size_for_mode(&node.sample_mode);
    let (pixels, resolved_x, resolved_y) = if node.coordinate_mode == "desktop_absolute" {
        (frame.region_rgb(node.x, node.y, size), node.x, node.y)
    } else if node.coordinate_mode == "wow_client" {
        match platform::wow_client_origin() {
            Some((ox, oy)) => {
                let sx = ox + node.x;
                let sy = oy + node.y;
                let px = if sx - size / 2 >= frame.bounds.left
                    && sy - size / 2 >= frame.bounds.top
                    && sx + size / 2 < frame.bounds.right()
                    && sy + size / 2 < frame.bounds.bottom()
                {
                    frame.region_rgb(sx, sy, size)
                } else {
                    platform::capture_region_rgb(sx, sy, size).unwrap_or_default()
                };
                (px, sx, sy)
            }
            None => {
                return NodeLiveState {
                    name: name.to_owned(),
                    target_x: node.x,
                    target_y: node.y,
                    target_rgb: (node.r, node.g, node.b),
                    tolerance: node.tolerance,
                    mode: node.mode.clone(),
                    sample_mode: node.sample_mode.clone(),
                    actual_rgb: (0, 0, 0),
                    brightness: 0.0,
                    matching_pixels: 0,
                    total_pixels: 0,
                    ratio: 0.0,
                    matched: false,
                    note: "找不到魔獸世界視窗，無法換算 wow_client 相對座標".to_owned(),
                };
            }
        }
    } else {
        return NodeLiveState {
            name: name.to_owned(),
            target_x: node.x,
            target_y: node.y,
            target_rgb: (node.r, node.g, node.b),
            tolerance: node.tolerance,
            mode: node.mode.clone(),
            sample_mode: node.sample_mode.clone(),
            actual_rgb: (0, 0, 0),
            brightness: 0.0,
            matching_pixels: 0,
            total_pixels: 0,
            ratio: 0.0,
            matched: false,
            note: format!("未知的座標模式：{}", node.coordinate_mode),
        };
    };

    if pixels.is_empty() {
        return NodeLiveState {
            name: name.to_owned(),
            target_x: resolved_x,
            target_y: resolved_y,
            target_rgb: (node.r, node.g, node.b),
            tolerance: node.tolerance,
            mode: node.mode.clone(),
            sample_mode: node.sample_mode.clone(),
            actual_rgb: (0, 0, 0),
            brightness: 0.0,
            matching_pixels: 0,
            total_pixels: 0,
            ratio: 0.0,
            matched: false,
            note: "座標超出擷取區域".to_owned(),
        };
    }

    let hits = pixels
        .iter()
        .filter(|&&rgb| node_matches_pixel(rgb, node))
        .count();
    let total = pixels.len();
    let ratio = hits as f32 / total as f32;
    let center = pixels[total / 2];
    let brightness = (f32::from(center.0) + f32::from(center.1) + f32::from(center.2)) / 3.0;
    let matched = ratio >= node.match_ratio;

    NodeLiveState {
        name: name.to_owned(),
        target_x: node.x,
        target_y: node.y,
        target_rgb: (node.r, node.g, node.b),
        tolerance: node.tolerance,
        mode: node.mode.clone(),
        sample_mode: node.sample_mode.clone(),
        actual_rgb: center,
        brightness,
        matching_pixels: hits,
        total_pixels: total,
        ratio,
        matched,
        note: String::new(),
    }
}

/// 戰鬥執行緒已直接送出（或被擋下）的一筆按鍵指令，附帶送出瞬間的精確時間戳記
#[derive(Debug, Clone)]
pub struct DispatchOutcome {
    pub cmd: CombatDispatch,
    pub result: Result<usize, String>,
    pub sent_at: Instant,
}

/// 戰鬥執行緒的送鍵出口：直接排入 UDP 佇列，不等 UI 畫面更新
struct DispatchOut {
    sink: Option<CommandSink>,
    halt: Arc<AtomicBool>,
    ui_tx: mpsc::SyncSender<DispatchOutcome>,
    repaint: Option<egui::Context>,
}

impl DispatchOut {
    fn halted(&self) -> bool {
        self.halt.load(Ordering::SeqCst)
    }

    /// 急停後一律不再送鍵；送出結果另外通知 UI（UI 只負責記錄，不在送鍵路徑上）
    fn try_send(&self, cmd: CombatDispatch) -> Result<(), ()> {
        if self.halted() {
            return Err(());
        }
        let sent_at = Instant::now();
        let result = match &self.sink {
            Some(sink) => sink.send(
                &json!({ "action": cmd.action, "key": cmd.key }),
                &format!("{} ({}ms)", cmd.node_name, cmd.delay_ms),
            ),
            None => Err("戰鬥執行緒沒有可用的送出口".to_owned()),
        };
        let _ = self.ui_tx.try_send(DispatchOutcome {
            cmd,
            result,
            sent_at,
        });
        if let Some(ctx) = &self.repaint {
            ctx.request_repaint();
        }
        Ok(())
    }
}

/// 背景執行緒結束（含 panic）時自動清除「戰鬥進行中」旗標
struct LiveFlagGuard(Arc<AtomicBool>);

impl Drop for LiveFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// 背景視覺與戰鬥決策監控控制器（不阻塞 UI，停止時安全回收執行緒與 DXGI/GDI 資源）
pub struct VisionMonitor {
    stop_flag: Arc<AtomicBool>,
    aoe_active: Arc<AtomicBool>,
    /// 實戰中可即時切換的「僅在魔獸前景時送鍵」原子開關（不需重啟戰鬥循環）
    fg_required: Arc<AtomicBool>,
    /// 急停旗標：熱鍵執行緒可直接設定，戰鬥執行緒下一輪立刻停止送鍵並結束
    halt: Arc<AtomicBool>,
    /// 戰鬥執行緒是否仍在跑（執行緒結束時自動清除）
    combat_live: Arc<AtomicBool>,
    /// 手機暫停送鍵：迴圈照跑、狀態照更新，只是不送鍵（重新套用設定時保留）
    paused: Arc<AtomicBool>,
    combat_running: bool,
    snapshot: Arc<Mutex<VisionSnapshot>>,
    log_rx: Option<mpsc::Receiver<String>>,
    dispatch_rx: Option<mpsc::Receiver<DispatchOutcome>>,
    handle: Option<JoinHandle<()>>,
    repaint: Option<egui::Context>,
}

impl VisionMonitor {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            aoe_active: Arc::new(AtomicBool::new(false)),
            fg_required: Arc::new(AtomicBool::new(false)),
            halt: Arc::new(AtomicBool::new(false)),
            combat_live: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            combat_running: false,
            snapshot: Arc::new(Mutex::new(VisionSnapshot::default())),
            log_rx: None,
            dispatch_rx: None,
            handle: None,
            repaint: None,
        }
    }

    /// 實戰執行期間即時切換「僅在魔獸前景時送鍵」開關
    pub fn set_require_wow_foreground(&self, req: bool) {
        self.fg_required.store(req, Ordering::SeqCst);
    }

    /// 背景執行緒有新事件時喚醒 UI（不必等下一次定時重繪）
    pub fn set_repaint_context(&mut self, ctx: egui::Context) {
        self.repaint = Some(ctx);
    }

    /// 給熱鍵執行緒用的急停旗標
    pub fn halt_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.halt)
    }

    /// 給熱鍵執行緒判斷戰鬥是否進行中
    pub fn combat_live_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.combat_live)
    }

    /// 給熱鍵執行緒直接切換 AoE
    pub fn aoe_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.aoe_active)
    }

    /// 執行緒仍存活才算運作中（初始化失敗或急停後執行緒已結束，就不再回報運作中）
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn pause_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.paused)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
            && !self.stop_flag.load(Ordering::Relaxed)
    }

    pub fn is_combat_running(&self) -> bool {
        self.is_running() && self.combat_running
    }

    pub fn is_aoe_active(&self) -> bool {
        self.aoe_active.load(Ordering::Relaxed)
    }

    /// 執行緒安全切換單體／群怪 AoE 模式，並回傳切換後狀態
    pub fn toggle_aoe(&self) -> bool {
        let prev = self.aoe_active.fetch_xor(true, Ordering::SeqCst);
        !prev
    }

    pub fn set_aoe_active(&self, active: bool) {
        self.aoe_active.store(active, Ordering::SeqCst);
    }

    /// 讀取最新視覺與效能快照
    pub fn snapshot(&self) -> VisionSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// 拉取背景視覺執行緒產生的系統紀錄
    pub fn poll_logs(&mut self, max_items: usize) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(rx) = &self.log_rx {
            for _ in 0..max_items {
                match rx.try_recv() {
                    Ok(msg) => out.push(msg),
                    Err(_) => break,
                }
            }
        }
        out
    }

    /// 拉取戰鬥執行緒已直接送出的按鍵結果（僅供記錄，送鍵本身不經過 UI）
    pub fn poll_dispatches(&mut self, max_items: usize) -> Vec<DispatchOutcome> {
        let mut out = Vec::new();
        if let Some(rx) = &self.dispatch_rx {
            for _ in 0..max_items {
                match rx.try_recv() {
                    Ok(cmd) => out.push(cmd),
                    Err(_) => break,
                }
            }
        }
        out
    }

    /// 啟動背景高速採色監控（純讀取螢幕，絕不送出 HID 指令）
    pub fn start(&mut self, nodes: Vec<(String, ColorNode)>, interval_ms: u64) -> Result<(), String> {
        self.start_internal(nodes, interval_ms, None, None)
    }

    /// 啟動戰鬥決策監控迴圈（25ms 無 GIL 穩定節拍）
    pub fn start_combat(
        &mut self,
        nodes: Vec<(String, ColorNode)>,
        interval_ms: u64,
        combat: CombatConfig,
        sink: CommandSink,
    ) -> Result<(), String> {
        self.start_internal(nodes, interval_ms, Some(combat), Some(sink))
    }

    fn start_internal(
        &mut self,
        nodes: Vec<(String, ColorNode)>,
        interval_ms: u64,
        combat: Option<CombatConfig>,
        sink: Option<CommandSink>,
    ) -> Result<(), String> {
        self.stop();
        if let Some(cfg) = &combat {
            cfg.heartbeat_guard.validate()?;
            cfg.identity_guard.validate()?;
            cfg.cast_guard.validate()?;
            cfg.reflex_guard.validate()?;
            cfg.dispel_guard.validate()?;
            cfg.boss_priority.validate()?;
            validate_priority_boosts(&cfg.priority_boosts)?;
            cfg.hunter_mark.validate()?;
            if cfg.party_support.enabled {
                let _ = cfg.party_scanner.validate()?;
                cfg.party_support.validate(&cfg.party_scanner)?;
            }
            cfg.profession_assist.validate()?;
        }
        let desktop = platform::virtual_desktop_rect()?;
        let Some(base_rect) = compute_frame_rect(&nodes, desktop) else {
            return Err("目前設定檔沒有可擷取的 desktop_absolute 啟用節點，或節點涵蓋面積超過 600,000 px。".to_owned());
        };
        let frame_rect = expand_rect_for_guards(base_rect, combat.as_ref(), desktop);

        if let Some(cfg) = &combat {
            self.fg_required
                .store(cfg.require_wow_foreground, Ordering::SeqCst);
        }
        let is_combat = combat.is_some();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let aoe_flag = Arc::clone(&self.aoe_active);
        let fg_flag = Arc::clone(&self.fg_required);
        let pause_flag = Arc::clone(&self.paused);
        let snapshot = Arc::clone(&self.snapshot);
        if let Ok(mut guard) = snapshot.lock() {
            *guard = VisionSnapshot {
                running: true,
                combat_active: is_combat,
                backend_label: "初始化中…".to_owned(),
                frame_rect: Some(frame_rect),
                ..Default::default()
            };
        }

        let (log_tx, log_rx) = mpsc::sync_channel::<String>(64);
        let (disp_tx, disp_rx) = mpsc::sync_channel::<DispatchOutcome>(64);
        // 新一輪啟動前清除上一次的急停
        self.halt.store(false, Ordering::SeqCst);
        self.combat_live.store(is_combat, Ordering::SeqCst);
        let live_guard = LiveFlagGuard(Arc::clone(&self.combat_live));
        let dispatch_out = DispatchOut {
            sink,
            halt: Arc::clone(&self.halt),
            ui_tx: disp_tx,
            repaint: self.repaint.clone(),
        };
        let worker_stop = Arc::clone(&stop_flag);
        let worker_snap = Arc::clone(&snapshot);
        let target_interval = Duration::from_millis(interval_ms.clamp(10, 250));

        let handle = thread::Builder::new()
            .name(if is_combat {
                "combat-detector".to_owned()
            } else {
                "vision-monitor".to_owned()
            })
            .spawn(move || {
                let _live = live_guard;
                run_vision_loop(
                    nodes,
                    frame_rect,
                    target_interval,
                    combat,
                    aoe_flag,
                    fg_flag,
                    pause_flag,
                    worker_stop,
                    worker_snap,
                    log_tx,
                    dispatch_out,
                );
            })
            .map_err(|err| {
                self.combat_live.store(false, Ordering::SeqCst);
                format!("無法建立視覺監控背景執行緒：{}", err)
            })?;

        self.stop_flag = stop_flag;
        self.combat_running = is_combat;
        self.log_rx = Some(log_rx);
        self.dispatch_rx = Some(disp_rx);
        self.handle = Some(handle);
        Ok(())
    }

    /// 安全停止背景視覺監控並等待執行緒回收
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.combat_running = false;
        if let Ok(mut guard) = self.snapshot.lock() {
            guard.running = false;
            guard.combat_active = false;
            guard.backend_label = "已停止".to_owned();
        }
    }
}

impl Drop for VisionMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn push_worker_log(tx: &mpsc::SyncSender<String>, msg: impl Into<String>) {
    let _ = tx.try_send(msg.into());
}

#[allow(clippy::too_many_arguments)]
fn run_vision_loop(
    nodes: Vec<(String, ColorNode)>,
    frame_rect: Rect,
    interval: Duration,
    combat_cfg: Option<CombatConfig>,
    aoe_active_flag: Arc<AtomicBool>,
    fg_required_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    snapshot: Arc<Mutex<VisionSnapshot>>,
    log_tx: mpsc::SyncSender<String>,
    dispatch_tx: DispatchOut,
) {
    let is_combat = combat_cfg.is_some();
    let node_map: BTreeMap<String, ColorNode> = nodes.iter().cloned().collect();
    let mut engine = DecisionEngine::new();
    let mut cast_reader = crate::cast_report::CastReader::default();

    // 初始化三大實戰安全防護狀態機（僅於戰鬥循環模式啟用）
    let mut hb_monitor = combat_cfg
        .as_ref()
        .map(|c| HeartbeatMonitor::new(c.heartbeat_guard.clone()));
    let mut id_monitor = combat_cfg.as_ref().map(|c| {
        IdentityMonitor::new(
            c.identity_guard.clone(),
            c.selected_class.clone(),
            c.selected_spec.clone(),
        )
    });
    let mut heartbeat_hold_count: u64 = 0;
    let mut identity_hold_count: u64 = 0;
    let mut cast_hold_count: u64 = 0;
    let mut fg_guard = combat_cfg
        .as_ref()
        .map(|c| ForegroundGuard::new(c.require_wow_foreground));
    let mut foreground_hold_count: u64 = 0;
    let mut post_loot = combat_cfg
        .as_ref()
        .map(|c| PostCombatLootController::new(c.profession_assist.clone()));
    let mut auto_aoe = AutoAoeDetector::new();

    // 初始化進階戰鬥輔助引擎（緊急反射／優先驅散／獵人印記開場）
    let mut reflex_engine = combat_cfg
        .as_ref()
        .map(|c| ReflexGuardEngine::new(c.reflex_guard.clone()));
    let mut dispel_engine = combat_cfg
        .as_ref()
        .map(|c| DispelGuardEngine::new(c.dispel_guard.clone()));
    let mut opener_mark = combat_cfg
        .as_ref()
        .map(|c| OpenerMark::new(c.hunter_mark.clone()));
    // 獵人印記原生目標減益圖示偵測（detect_mode = debuff_icon／both，移植 Python mark_icon）
    let mark_icon_det = combat_cfg
        .as_ref()
        .filter(|c| c.hunter_mark.uses_icon())
        .and_then(|c| {
            match crate::mark_icon::MarkIconDetector::new(
                &c.hunter_mark.hunter_mark_icon_roi,
                c.hunter_mark.hunter_mark_icon_size,
                c.hunter_mark.hunter_mark_icon_threshold,
            ) {
                Ok(d) => Some(d),
                Err(e) => {
                    push_worker_log(&log_tx, format!("[獵人印記] 原生圖示偵測無法啟用：{}", e));
                    None
                }
            }
        });
    let mark_detect_mode = combat_cfg
        .as_ref()
        .map(|c| c.hunter_mark.hunter_mark_detect_mode.clone())
        .unwrap_or_default();
    let mut aoe_tab = AoeTabScheduler::new();
    let combat_node_enabled = node_map.get("Node_Combat").map(|n| n.enabled).unwrap_or(false);
    let mut reflex_count: u64 = 0;
    let mut dispel_count: u64 = 0;
    let mut mark_count: u64 = 0;

    // 初始化 5 人小隊補師／支援引擎（僅於啟用時以 50ms 節流擷取小隊 ROI）
    let mut party_engine = combat_cfg
        .as_ref()
        .map(|c| PartyHealerEngine::new(c.party_scanner.clone(), c.party_support.clone()));
    let party_roi_rect = combat_cfg.as_ref().and_then(|c| {
        if !c.party_support.enabled {
            return None;
        }
        parse_roi(&c.party_scanner.roi)
            .ok()
            .map(|(left, top, width, height)| Rect {
                left,
                top,
                width,
                height,
            })
    });
    let mut last_party_scan_at: Option<Instant> = None;
    let mut cached_party_slots: Vec<PartySlotScan> = Vec::new();
    let mut party_action_count: u64 = 0;

    let mut capturer = match platform::ScreenCapturer::new(frame_rect) {
        Ok(cap) => {
            push_worker_log(
                &log_tx,
                format!(
                    "[{}] 已啟動：{}，擷取區 ({}, {}) {}×{}",
                    if is_combat { "戰鬥循環" } else { "視覺引擎" },
                    cap.backend_label(),
                    frame_rect.left,
                    frame_rect.top,
                    frame_rect.width,
                    frame_rect.height
                ),
            );
            cap
        }
        Err(err) => {
            push_worker_log(&log_tx, format!("[視覺錯誤] 無法初始化螢幕擷取：{}", err));
            if let Ok(mut guard) = snapshot.lock() {
                guard.running = false;
                guard.combat_active = false;
                guard.backend_label = "初始化失敗".to_owned();
                guard.last_error = Some(err);
            }
            return;
        }
    };

    let mut grab_samples_ms: Vec<f32> = Vec::with_capacity(64);
    let mut scan_samples_ms: Vec<f32> = Vec::with_capacity(64);
    let mut window_start = Instant::now();
    let mut window_scans: u32 = 0;
    let mut total_scans: u64 = 0;
    let mut last_perf_avg_grab = 0.0_f32;
    let mut last_perf_max_grab = 0.0_f32;
    let mut last_perf_avg_scan = 0.0_f32;
    let mut last_perf_hz = 0.0_f32;
    let mut last_backend_reported = capturer.backend_label().to_owned();

    while !stop_flag.load(Ordering::Relaxed) && !dispatch_tx.halted() {
        let loop_begin = Instant::now();

        let grab_t = Instant::now();
        let eval_res = match capturer.grab() {
            Ok(frame) => {
                let grab_ms = grab_t.elapsed().as_secs_f32() * 1000.0;
                let scan_t = Instant::now();
                let node_states: Vec<NodeLiveState> = nodes
                    .iter()
                    .map(|(name, node)| evaluate_node(frame, name, node))
                    .collect();

                // 在同一幀共用緩衝中同步取樣三大安全防護區域（0 額外全螢幕拷貝）
                let now_guard = Instant::now();
                let hb_pixels = hb_monitor.as_ref().and_then(|mon| {
                    if !mon.enabled() {
                        return None;
                    }
                    let cfg = mon.config();
                    Some(frame.region_rgb(cfg.x, cfg.y, cfg.sample_size()))
                });

                let id_cells = id_monitor.as_ref().and_then(|mon| {
                    if !mon.should_sample(now_guard) {
                        return None;
                    }
                    let cfg = mon.config();
                    Some(strip_cells(frame, cfg.x, cfg.y, cfg.tolerance))
                });

                // 技能回報那一排：每一輪都讀，越早知道結果越好
                if let Some(c) = &combat_cfg {
                    let id = &c.identity_guard;
                    let row = strip_cells(frame, id.x, id.y + crate::cast_report::CAST_Y_OFFSET, id.tolerance);
                    let events = cast_reader.read(&row, now_guard);
                    engine.feed(cast_reader.view.live, cast_reader.view.casting, now_guard, &events);
                }

                let cast_pixels = combat_cfg.as_ref().and_then(|c| {
                    if !c.cast_guard.enabled {
                        return None;
                    }
                    let cg = &c.cast_guard;
                    let sz = cg.sample_size();
                    let half = sz / 2;
                    let in_frame = cg.x - half >= frame.bounds.left
                        && cg.y - half >= frame.bounds.top
                        && cg.x + half < frame.bounds.right()
                        && cg.y + half < frame.bounds.bottom();
                    if in_frame {
                        Some(frame.region_rgb(cg.x, cg.y, sz))
                    } else {
                        platform::capture_region_rgb(cg.x, cg.y, sz).ok()
                    }
                });

                // 同步取樣進階戰鬥輔助色塊（緊急反射／優先驅散／王血切換／條件插隊／自動群怪，0 額外截圖）
                let (
                    lowhp_matched,
                    interrupt_matched,
                    dispel_matched,
                    boss_matched,
                    boost_matches,
                    auto_aoe_lit,
                ) = if let Some(c) = &combat_cfg {
                        let rg = &c.reflex_guard;
                        let lowhp = if rg.lowhp_enabled {
                            let px = frame.region_rgb(rg.lowhp_x, rg.lowhp_y, rg.sample_size());
                            match_color_region(
                                &px,
                                (rg.lowhp_r, rg.lowhp_g, rg.lowhp_b),
                                rg.lowhp_tolerance,
                                rg.match_ratio,
                            )
                        } else {
                            false
                        };
                        let interrupt = if rg.interrupt_enabled {
                            let px =
                                frame.region_rgb(rg.interrupt_x, rg.interrupt_y, rg.sample_size());
                            match_color_region(
                                &px,
                                (rg.interrupt_r, rg.interrupt_g, rg.interrupt_b),
                                rg.interrupt_tolerance,
                                rg.match_ratio,
                            )
                        } else {
                            false
                        };
                        let dg = &c.dispel_guard;
                        let dispel = if dg.enabled {
                            let px = frame.region_rgb(dg.x, dg.y, dg.sample_size());
                            match_color_region(&px, (dg.r, dg.g, dg.b), dg.tolerance, dg.match_ratio)
                        } else {
                            false
                        };
                        let bp = &c.boss_priority;
                        let boss = if bp.enabled {
                            let px = frame.region_rgb(bp.x, bp.y, bp.sample_size());
                            match_color_region(&px, (bp.r, bp.g, bp.b), bp.tolerance, bp.match_ratio)
                        } else {
                            false
                        };
                        let boosts: Vec<bool> = c
                            .priority_boosts
                            .iter()
                            .map(|r| {
                                if !r.enabled {
                                    return false;
                                }
                                let px = frame.region_rgb(r.x, r.y, r.sample_size());
                                match_color_region(
                                    &px,
                                    (r.r, r.g, r.b),
                                    r.tolerance,
                                    r.match_ratio,
                                )
                            })
                            .collect();
                        let aoe_lit = if c.aoe_mode.enabled
                            && c.aoe_mode.auto_detect
                            && c.aoe_mode.auto_x >= 0
                        {
                            let px = frame.region_rgb(c.aoe_mode.auto_x, c.aoe_mode.auto_y, 3);
                            match_color_region(
                                &px,
                                (c.aoe_mode.auto_r, c.aoe_mode.auto_g, c.aoe_mode.auto_b),
                                c.aoe_mode.auto_tolerance,
                                0.30,
                            )
                        } else {
                            false
                        };
                        (lowhp, interrupt, dispel, boss, boosts, aoe_lit)
                    } else {
                        (false, false, false, false, Vec::new(), false)
                    };

                let scan_ms = scan_t.elapsed().as_secs_f32() * 1000.0;
                Ok((
                    grab_ms,
                    scan_ms,
                    node_states,
                    hb_pixels,
                    id_cells,
                    cast_pixels,
                    lowhp_matched,
                    interrupt_matched,
                    dispel_matched,
                    boss_matched,
                    boost_matches,
                    auto_aoe_lit,
                ))
            }
            Err(err) => Err(err),
        };

        let current_backend = capturer.backend_label().to_owned();
        if current_backend != last_backend_reported {
            push_worker_log(
                &log_tx,
                format!("[視覺引擎] 擷取後端已切換為：{}", current_backend),
            );
            last_backend_reported = current_backend.clone();
        }

        match eval_res {
            Ok((
                grab_ms,
                scan_ms,
                node_states,
                hb_pixels,
                id_cells,
                cast_pixels,
                lowhp_matched,
                interrupt_matched,
                dispel_matched,
                boss_matched,
                boost_matches,
                auto_aoe_lit,
            )) => {

                grab_samples_ms.push(grab_ms);
                scan_samples_ms.push(scan_ms);
                window_scans += 1;
                total_scans += 1;

                let elapsed = window_start.elapsed().as_secs_f32();
                if elapsed >= 1.0 {
                    last_perf_avg_grab =
                        grab_samples_ms.iter().sum::<f32>() / grab_samples_ms.len().max(1) as f32;
                    last_perf_max_grab = grab_samples_ms
                        .iter()
                        .copied()
                        .fold(0.0_f32, f32::max);
                    last_perf_avg_scan =
                        scan_samples_ms.iter().sum::<f32>() / scan_samples_ms.len().max(1) as f32;
                    last_perf_hz = window_scans as f32 / elapsed.max(0.001);
                    grab_samples_ms.clear();
                    scan_samples_ms.clear();
                    window_scans = 0;
                    window_start = Instant::now();
                } else if total_scans == 1 {
                    // 首輪即先顯示即時數據，讓使用者不必等滿 1 秒才看到數字
                    last_perf_avg_grab = grab_ms;
                    last_perf_max_grab = grab_ms;
                    last_perf_avg_scan = scan_ms;
                }

                // 若處於戰鬥決策模式，先通過三大安全防護閘門，再執行小隊補師與五層進階戰術仲裁
                let mut safety_snap = SafetyGuardSnapshot::default();
                let mut tactics_snap = CombatTacticsSnapshot::default();
                let mut party_snap = PartyHealerSnapshot::default();
                let decision_snap = if let Some(cfg) = &combat_cfg {
                    let now = Instant::now();
                    let mut aoe_now = aoe_active_flag.load(Ordering::Relaxed);
                    // Phase 14：自動判別群怪 AoE（尊重手動切換，防抖動進出）
                    if let Some(next_aoe) =
                        auto_aoe.observe(&cfg.aoe_mode, auto_aoe_lit, aoe_now, now)
                    {
                        aoe_active_flag.store(next_aoe, Ordering::SeqCst);
                        aoe_now = next_aoe;
                        push_worker_log(
                            &log_tx,
                            if next_aoe {
                                "[自動群怪] 偵測到多隻敵人，已自動切換為 AoE 模式。"
                            } else {
                                "[自動群怪] 附近敵人減少，已自動切回單體模式。"
                            },
                        );
                    }

                    // 50ms（20Hz）節流掃描 5 人小隊血條（僅在 party_support.enabled 時執行）
                    if let Some(p_rect) = party_roi_rect {
                        let need_scan = last_party_scan_at
                            .map(|t| now.saturating_duration_since(t) >= Duration::from_millis(50))
                            .unwrap_or(true);
                        if need_scan {
                            if let Ok(bgra) = platform::capture_rect_bgra(p_rect) {
                                if let Ok(slots) = scan_party_bgra(
                                    &bgra,
                                    p_rect.width as usize,
                                    p_rect.height as usize,
                                    &cfg.party_scanner,
                                ) {
                                    cached_party_slots = slots;
                                }
                            }
                            last_party_scan_at = Some(now);
                        }
                    }

                    // 1. 心跳防護判定
                    let hb_obs = if let Some(mon) = &mut hb_monitor {
                        let obs = mon.observe_pixels(hb_pixels.as_deref().unwrap_or(&[]), now);
                        if let Some(ev) = &obs.event {
                            emit_guard_event(&log_tx, ev);
                        }
                        Some(obs)
                    } else {
                        None
                    };

                    // 2. 角色身分防護判定（依 interval_ms 節流）
                    let id_obs = if let Some(mon) = &mut id_monitor {
                        let obs = if let Some(cells) = &id_cells {
                            mon.observe_cells(cells, now)
                        } else {
                            mon.cached_observation()
                        };
                        if let Some(ev) = &obs.event {
                            emit_guard_event(&log_tx, ev);
                        }
                        Some(obs)
                    } else {
                        None
                    };

                    // 3. 施法防打斷判定
                    let cast_obs = evaluate_cast_guard(
                        cast_pixels.as_deref().unwrap_or(&[]),
                        &cfg.cast_guard,
                    );

                    let hb_alive = hb_obs.as_ref().map(|o| o.alive).unwrap_or(true);
                    let id_blocked = id_obs.as_ref().map(|o| o.blocked).unwrap_or(false);
                    if let Some(g) = fg_guard.as_mut() {
                        g.set_enabled(fg_required_flag.load(Ordering::Relaxed));
                    }
                    let fg_ok = fg_guard.as_mut().map(|g| g.check(now)).unwrap_or(true);
                    let mut active_boosts_labels: Vec<String> = Vec::new();

                    let mut snap = if pause_flag.load(Ordering::Relaxed) {
                        engine.reset();
                        if let Some(pe) = &mut party_engine {
                            pe.reset();
                        }
                        if let Some(pl) = &mut post_loot {
                            pl.reset();
                        }
                        let mut s = engine.snapshot(aoe_now);
                        s.gate_reason = "已從手機暫停送鍵".to_owned();
                        s
                    } else if !fg_ok {
                        foreground_hold_count = foreground_hold_count.saturating_add(1);
                        engine.reset();
                        if let Some(pe) = &mut party_engine {
                            pe.reset();
                        }
                        if let Some(pl) = &mut post_loot {
                            pl.reset();
                        }
                        let mut s = engine.snapshot(aoe_now);
                        s.gate_reason = "魔獸世界非前景視窗（已暫停送鍵防誤按）".to_owned();
                        s
                    } else if !hb_alive {
                        heartbeat_hold_count = heartbeat_hold_count.saturating_add(1);
                        engine.reset();
                        if let Some(pe) = &mut party_engine {
                            pe.reset();
                        }
                        let mut s = engine.snapshot(aoe_now);
                        s.gate_reason = "心跳防護暫停送鍵（等待插件白／橘交替）".to_owned();
                        s
                    } else if id_blocked {
                        identity_hold_count = identity_hold_count.saturating_add(1);
                        engine.reset();
                        if let Some(pe) = &mut party_engine {
                            pe.reset();
                        }
                        let mut s = engine.snapshot(aoe_now);
                        s.gate_reason = "角色身分不符（已自動鎖定送鍵）".to_owned();
                        s
                    } else {
                        let mut conditions = BTreeMap::new();
                        for st in &node_states {
                            conditions.insert(st.name.clone(), st.matched);
                        }
                        let has_target = conditions.get("Node_Target").copied().unwrap_or(false);
                        let in_combat = conditions.get("Node_Combat").copied().unwrap_or(false);
                        // 印記判定：WA 綠方塊與原生目標減益圖示依 detect_mode 組合（與 Python sample_mark 相同）
                        let wa_mark = conditions.get("Node_Mark").copied().unwrap_or(false);
                        let need_icon = mark_icon_det.is_some()
                            && has_target
                            && !(mark_detect_mode == "both" && wa_mark)
                            && (cfg.hunter_mark.hunter_mark_mode == "pre_combat" || in_combat);
                        let icon_mark = need_icon
                            && mark_icon_det
                                .as_ref()
                                .and_then(|d| d.detect_screen().ok())
                                .map(|(m, _)| m.matched)
                                .unwrap_or(false);
                        let has_mark = match mark_detect_mode.as_str() {
                            "wa_node" => wa_mark,
                            "debuff_icon" => icon_mark,
                            _ => wa_mark || icon_mark,
                        };
                        // AoE 自動換目標狀態機（每輪都推進，與 Python 在送鍵判斷前先 observe 相同）
                        if let Some(warn) = aoe_tab.observe(
                            &cfg.aoe_mode,
                            aoe_now,
                            has_target,
                            in_combat,
                            combat_node_enabled,
                            now,
                        ) {
                            push_worker_log(&log_tx, warn);
                        }

                        // 戰術插隊優先順序：小隊支援 > 緊急反射 > 優先驅散 > 獵人印記 > 補師協助 > AoE 換目標 > 一般循環
                        let pick = {
                            let mut eng = (&mut party_engine, &mut reflex_engine, &mut dispel_engine, &mut opener_mark);
                            pick_tactical(
                                &mut eng,
                                |e| {
                                    e.0.as_mut().and_then(|eng| {
                                        if !eng.enabled() {
                                            return None;
                                        }
                                        eng.decide(&cached_party_slots, now, cast_obs.is_casting)
                                    })
                                },
                                |e| {
                                    e.1.as_mut().and_then(|eng| {
                                        eng.decide(lowhp_matched, interrupt_matched, has_target, cast_obs.is_casting, now)
                                    })
                                },
                                |e| e.2.as_mut().and_then(|eng| eng.decide(dispel_matched, has_target, cast_obs.is_casting, now)),
                                |e| e.3.as_mut().and_then(|op| op.step(has_target, in_combat, has_mark, cast_obs.is_casting, now)),
                                // 補師自動協助切回主坦目標（戰鬥中無敵對目標時）
                                |e| e.0.as_mut().and_then(|eng| eng.decide_assist(has_target, in_combat, now, cast_obs.is_casting)),
                                |_| aoe_tab.is_due(&cfg.aoe_mode, aoe_now, has_target, in_combat, combat_node_enabled, now),
                            )
                        };
                        match pick {
                            TacticalPick::Party(disp) => {
                                party_action_count = party_action_count.saturating_add(1);
                                let label = disp.node_name.clone();
                                let key = disp.key.clone();
                                let _ = dispatch_tx.try_send(disp);
                                engine.reset();
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("小隊支援出手：{} [{}]", label, key);
                                s
                            }
                            TacticalPick::Reflex(disp) => {
                                reflex_count = reflex_count.saturating_add(1);
                                let label = disp.node_name.clone();
                                let key = disp.key.clone();
                                let _ = dispatch_tx.try_send(disp);
                                engine.reset();
                                push_worker_log(&log_tx, format!("[緊急反射] {} 立即插隊送出按鍵 [{}]", label, key));
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("緊急反射插隊：{} [{}]", label, key);
                                s
                            }
                            TacticalPick::Dispel(disp) => {
                                dispel_count = dispel_count.saturating_add(1);
                                let key = disp.key.clone();
                                let _ = dispatch_tx.try_send(disp);
                                engine.reset();
                                push_worker_log(&log_tx, format!("[優先驅散] 偵測到目標可驅散增益，送出 [{}]", key));
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("優先驅散出手 [{}]", key);
                                s
                            }
                            TacticalPick::Mark(disp) => {
                                mark_count = mark_count.saturating_add(1);
                                let key = disp.key.clone();
                                let _ = dispatch_tx.try_send(disp);
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("獵人印記開場補鍵 [{}]", key);
                                s
                            }
                            TacticalPick::Assist(disp) => {
                                party_action_count = party_action_count.saturating_add(1);
                                let key = disp.key.clone();
                                let _ = dispatch_tx.try_send(disp);
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("補師協助切回主坦目標 [{}]", key);
                                s
                            }
                            TacticalPick::AoeTab => {
                                // AoE 戰鬥中目標消失：送換目標鍵（不論是否排入成功都推進次數，避免無限狂按）
                                let key = cfg.aoe_mode.tab_key.clone();
                                let _ = dispatch_tx.try_send(CombatDispatch {
                                    node_name: "Aoe_AutoTab".to_owned(),
                                    action: "tap".to_owned(),
                                    key: key.clone(),
                                    delay_ms: 0,
                                });
                                let (n, max, exhausted) = aoe_tab.mark_dispatched(&cfg.aoe_mode, now);
                                push_worker_log(
                                    &log_tx,
                                    format!(
                                        "[AoE 換目標] 送出 [{}]（第 {}/{} 次{}）",
                                        key,
                                        n,
                                        max,
                                        if exhausted { "，已達上限，選到新目標前不再送" } else { "" }
                                    ),
                                );
                                let mut s = engine.snapshot(aoe_now);
                                s.gate_reason = format!("AoE 自動換目標 [{}] {}/{}", key, n, max);
                                s
                            }
                            TacticalPick::Rotation => {
                                    // 第四＋第五優先：高血量王戰順位切換 ＋ 條件式觸發技插隊
                                    let base_priority: &[String] =
                                        if boss_matched && !cfg.boss_priority.skill_priority.is_empty()
                                        {
                                            &cfg.boss_priority.skill_priority
                                        } else {
                                            &cfg.skill_priority
                                        };
                                    let mut effective_aoe = cfg.aoe_mode.clone();
                                    let mut effective_priority = base_priority.to_vec();

                                    if !cfg.priority_boosts.is_empty() {
                                        let use_aoe_list = aoe_now
                                            && effective_aoe.enabled
                                            && !effective_aoe.skill_priority.is_empty();
                                        let target_list = if use_aoe_list {
                                            effective_aoe.skill_priority.as_slice()
                                        } else {
                                            effective_priority.as_slice()
                                        };
                                        let (reordered, boosted_conds, applied) =
                                            apply_priority_boosts(
                                                target_list,
                                                &conditions,
                                                &cfg.priority_boosts,
                                                &boost_matches,
                                            );
                                        conditions = boosted_conds;
                                        if use_aoe_list {
                                            effective_aoe.skill_priority = reordered;
                                        } else {
                                            effective_priority = reordered;
                                        }
                                        active_boosts_labels = applied
                                            .into_iter()
                                            .map(|(i, sk)| {
                                                let lbl = &cfg.priority_boosts[i].label;
                                                if lbl.is_empty() {
                                                    sk
                                                } else {
                                                    format!("{}({})", sk, lbl)
                                                }
                                            })
                                            .collect();
                                    }

                                    let exited = engine.observe(
                                        now,
                                        &conditions,
                                        &node_map,
                                        &cfg.combat_mode,
                                        &effective_priority,
                                        aoe_now,
                                        &effective_aoe,
                                    );
                                    if exited {
                                        aoe_active_flag.store(false, Ordering::SeqCst);
                                        aoe_now = false;
                                        push_worker_log(
                                            &log_tx,
                                            "[AoE 模式] 脫戰逾時，已自動切換回單體模式。",
                                        );
                                    }
                                    let mut cast_blocked_now = false;
                                    if let Some(dispatch) = engine.poll_due(now) {
                                        if cast_obs.is_casting
                                            && !cfg.cast_guard.allows_key(&dispatch.key)
                                        {
                                            cast_hold_count = cast_hold_count.saturating_add(1);
                                            cast_blocked_now = true;
                                            engine.cancel_dispatch();
                                        } else {
                                            let dispatched_name = dispatch.node_name.clone();
                                            let _ = dispatch_tx.try_send(dispatch);
                                            engine.complete_dispatch(now, &dispatched_name);
                                        }
                                    }
                                    let mut s = engine.snapshot(aoe_now);
                                    if cast_blocked_now {
                                        s.gate_reason =
                                            "施法防打斷攔截中（僅放行容許穿插鍵）".to_owned();
                                    }
                                    // 脫戰後自動拾取與自動剝皮（進戰立刻清空，絕不搶輸出）
                                    if let Some(pl) = &mut post_loot {
                                        if let Some(loot_disp) = pl.step(in_combat, now) {
                                            let tag = loot_disp.node_name.clone();
                                            let key = loot_disp.key.clone();
                                            let _ = dispatch_tx.try_send(loot_disp);
                                            push_worker_log(
                                                &log_tx,
                                                format!("[戰後輔助] {} 送出 [{}]", tag, key),
                                            );
                                            s.gate_reason = format!("戰後自動輔助：{} [{}]", tag, key);
                                        }
                                    }
                                    s
                            }
                        }
                    };

                    if let Some(hb) = &hb_obs {
                        safety_snap.heartbeat_state = hb.state;
                        safety_snap.heartbeat_rgb = hb.actual_rgb;
                        safety_snap.heartbeat_ms_since_change = hb.ms_since_change;
                    }
                    safety_snap.heartbeat_hold_count = heartbeat_hold_count;
                    if let Some(id) = &id_obs {
                        safety_snap.identity_state = id.state;
                        safety_snap.identity_summary = id
                            .identity
                            .as_ref()
                            .map(|p| p.describe())
                            .unwrap_or_default();
                    }
                    safety_snap.identity_hold_count = identity_hold_count;
                    safety_snap.cast_guard_enabled = cfg.cast_guard.enabled;
                    safety_snap.cast_guard_active = cast_obs.is_casting;
                    safety_snap.cast_hold_count = cast_hold_count;
                    safety_snap.foreground_guard_enabled =
                        fg_guard.as_ref().map(|g| g.enabled()).unwrap_or(false);
                    safety_snap.foreground_ok = fg_ok;
                    safety_snap.foreground_hold_count = foreground_hold_count;

                    tactics_snap.boss_mode_enabled = cfg.boss_priority.enabled;
                    tactics_snap.boss_mode_active = boss_matched;
                    tactics_snap.active_boosts = active_boosts_labels;
                    tactics_snap.reflex_count = reflex_count;
                    tactics_snap.dispel_count = dispel_count;
                    tactics_snap.mark_count = mark_count;
                    (tactics_snap.aoe_tab_pending, tactics_snap.aoe_tab_attempts, tactics_snap.aoe_tab_exhausted) =
                        aoe_tab.status();
                    tactics_snap.last_reflex_reason = reflex_engine
                        .as_ref()
                        .map(|e| e.last_reason.clone())
                        .unwrap_or_default();

                    party_snap.enabled = cfg.party_support.enabled;
                    party_snap.strategy = cfg.party_support.strategy.clone();
                    party_snap.status_line = format_party_status(&cached_party_slots);
                    party_snap.last_reason = party_engine
                        .as_ref()
                        .map(|e| e.last_reason.clone())
                        .unwrap_or_default();
                    party_snap.action_count = party_action_count;

                    if snap.gate_reason.is_empty() && cast_obs.is_casting {
                        snap.gate_reason = "施法中（已啟用施法防打斷）".to_owned();
                    }
                    Some(snap)
                } else {
                    None
                };

                if let Ok(mut guard) = snapshot.lock() {
                    guard.running = true;
                    guard.combat_active = is_combat;
                    guard.backend_label = current_backend;
                    guard.frame_rect = Some(frame_rect);
                    guard.avg_grab_ms = last_perf_avg_grab;
                    guard.max_grab_ms = last_perf_max_grab;
                    guard.avg_scan_ms = last_perf_avg_scan;
                    guard.scan_hz = last_perf_hz;
                    guard.total_scans = total_scans;
                    guard.last_error = None;
                    guard.node_states = node_states;
                    guard.decision = decision_snap;
                    guard.safety = safety_snap;
                    guard.tactics = tactics_snap;
                    guard.party = party_snap;
                    guard.cast = crate::cast_report::CastView { benched: engine.benched(), ..cast_reader.view.clone() };
                }
            }
            Err(err) => {
                push_worker_log(&log_tx, format!("[視覺錯誤] 擷取失敗：{}", err));
                if let Ok(mut guard) = snapshot.lock() {
                    guard.last_error = Some(err);
                    guard.backend_label = current_backend;
                }
                thread::sleep(Duration::from_millis(120));
            }
        }

        // 至少讓出 5ms，避免高負載時與遊戲或 UI 搶佔 CPU
        let used = loop_begin.elapsed();
        let sleep_dur = interval
            .saturating_sub(used)
            .max(Duration::from_millis(5));
        thread::sleep(sleep_dur);
    }

    engine.reset();
    if let Ok(mut guard) = snapshot.lock() {
        guard.running = false;
        guard.combat_active = false;
        guard.backend_label = "已停止".to_owned();
    }
    push_worker_log(
        &log_tx,
        if is_combat {
            "[戰鬥循環] 已安全停止。"
        } else {
            "[視覺引擎] 背景採色監控已安全停止。"
        },
    );
}

/// 將安全防護事件格式化並推入背景紀錄佇列
fn emit_guard_event(tx: &mpsc::SyncSender<String>, event: &GuardEvent) {
    match event {
        GuardEvent::HeartbeatOk { recovered } => {
            if *recovered {
                push_worker_log(tx, "[心跳防護] 插件心跳已恢復跳動，解除送鍵鎖定。");
            } else {
                push_worker_log(tx, "[心跳防護] 已偵測到插件白／橘交替心跳，保護就緒。");
            }
        }
        GuardEvent::HeartbeatLost { reason, .. } => {
            push_worker_log(tx, format!("[心跳防護] 暫停送鍵：{}", reason));
        }
        GuardEvent::IdentityUnknown => {
            push_worker_log(
                tx,
                "[身分防護] 尚未偵測到插件 v4.3 身分色條（僅提醒，不封鎖送鍵）。",
            );
        }
        GuardEvent::IdentityOk { recovered, summary } => {
            if *recovered {
                push_worker_log(
                    tx,
                    format!("[身分防護] 角色已切回相符設定（{}），解除鎖定。", summary),
                );
            } else {
                push_worker_log(tx, format!("[身分防護] 角色驗證通過：{}", summary));
            }
        }
        GuardEvent::IdentityMismatch {
            summary,
            expected,
            reason,
        } => {
            push_worker_log(
                tx,
                format!(
                    "[身分防護] 鎖定送鍵！偵測到「{}」，但目前設定為「{}」（不符項：{}）",
                    summary, expected, reason
                ),
            );
        }
    }
}

/// 擷取一條 1 像素高的橫線 RGB（供傷害結算等色條讀取，GDI 單次擷取）
pub fn capture_row_rgb(x: i32, y: i32, width: i32) -> Result<Vec<(u8, u8, u8)>, String> {
    if width <= 0 {
        return Err("擷取寬度必須大於 0".to_owned());
    }
    let bgra = platform::capture_rect_bgra(Rect {
        left: x,
        top: y,
        width,
        height: 1,
    })?;
    Ok(bgra
        .chunks_exact(4)
        .take(width as usize)
        .map(|px| (px[2], px[1], px[0]))
        .collect())
}

/// 擷取一塊矩形的 BGRA（GDI 單次擷取；供獵人印記圖示偵測與各項「測試」按鈕使用）
/// 連續擷取同一範圍用的擷取器（優先 DXGI，必要時回退 GDI）
pub use platform::ScreenCapturer;

pub fn capture_rect_bgra(left: i32, top: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
    if width <= 0 || height <= 0 {
        return Err("擷取範圍的寬高必須大於 0".to_owned());
    }
    platform::capture_rect_bgra(Rect { left, top, width, height })
}

/// 擷取以 (x, y) 為中心的 size×size 區域 RGB（供設定頁「測試」按鈕）
pub fn capture_region_rgb(x: i32, y: i32, size: i32) -> Result<Vec<(u8, u8, u8)>, String> {
    platform::capture_region_rgb(x, y, size)
}

/// 擷取螢幕單一像素 RGB（供 F8 全域採色校準使用，跨螢幕安全）
pub fn capture_pixel_rgb(x: i32, y: i32) -> Result<(u8, u8, u8), String> {
    platform::capture_single_pixel_rgb(x, y)
}

#[cfg(windows)]
mod platform {
    use super::{FrameBuffer, Rect};
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
        DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    };
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP, HDC, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    /// 取得完整虛擬桌面範圍（支援多螢幕與負座標）
    pub fn virtual_desktop_rect() -> Result<Rect, String> {
        unsafe {
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if width <= 0 || height <= 0 {
                return Err("無法取得有效的 Windows 虛擬桌面解析度".to_owned());
            }
            Ok(Rect {
                left,
                top,
                width,
                height,
            })
        }
    }

    /// 單點 1×1 像素 GDI 擷取（供 F8 校準使用，跨多螢幕穩定）
    pub fn capture_single_pixel_rgb(x: i32, y: i32) -> Result<(u8, u8, u8), String> {
        let mut gdi = GdiCapturer::new(Rect {
            left: x,
            top: y,
            width: 1,
            height: 1,
        })?;
        let frame = gdi.grab()?;
        frame
            .pixel_rgb(x, y)
            .ok_or_else(|| format!("無法讀取座標 ({}, {}) 的像素資料", x, y))
    }

    /// 獨立小區域 GDI 擷取（供施法條距離頂部技能條過遠時使用，不拉大主 DXGI 外接矩形）
    pub fn capture_region_rgb(x: i32, y: i32, size: i32) -> Result<Vec<(u8, u8, u8)>, String> {
        let s = size.max(1);
        let half = s / 2;
        let mut gdi = GdiCapturer::new(Rect {
            left: x - half,
            top: y - half,
            width: s,
            height: s,
        })?;
        let frame = gdi.grab()?;
        Ok(frame.region_rgb(x, y, s))
    }

    /// 獨立矩形 BGRA 擷取（供 5 人小隊血條 50ms 節流掃描使用）
    pub fn capture_rect_bgra(rect: Rect) -> Result<Vec<u8>, String> {
        let mut gdi = GdiCapturer::new(rect)?;
        let frame = gdi.grab()?;
        Ok(frame.bgra.clone())
    }

    /// 查詢魔獸世界視窗客戶區左上角的桌面螢幕座標（供 `wow_client` 相對座標模式使用）
    pub fn wow_client_origin() -> Option<(i32, i32)> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        let titles = ["魔獸世界\0", "World of Warcraft\0", "魔兽世界\0"];
        unsafe {
            for title in titles {
                let wide: Vec<u16> = title.encode_utf16().collect();
                if let Ok(hwnd) = FindWindowW(None, PCWSTR(wide.as_ptr())) {
                    if !hwnd.0.is_null() {
                        let mut pt = POINT { x: 0, y: 0 };
                        if ClientToScreen(hwnd, &mut pt).as_bool() {
                            return Some((pt.x, pt.y));
                        }
                    }
                }
            }
        }
        None
    }

    /// DXGI Desktop Duplication 擷取器（僅拷貝目標矩形至小型 Staging Texture）
    struct DxgiCapturer {
        _device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        staging: ID3D11Texture2D,
        output_rect: Rect,
        target_rect: Rect,
        cache: FrameBuffer,
        has_frame: bool,
    }

    impl DxgiCapturer {
        fn new(target_rect: Rect) -> Result<Self, String> {
            unsafe {
                let factory: IDXGIFactory1 = CreateDXGIFactory1()
                    .map_err(|e| format!("CreateDXGIFactory1 失敗：{}", e))?;

                let mut adapter_idx = 0u32;
                while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
                    let mut output_idx = 0u32;
                    while let Ok(output) = adapter.EnumOutputs(output_idx) {
                        let desc = output
                            .GetDesc()
                            .map_err(|e| format!("IDXGIOutput::GetDesc 失敗：{}", e))?;
                        let r = desc.DesktopCoordinates;
                        let out_rect = Rect {
                            left: r.left,
                            top: r.top,
                            width: r.right - r.left,
                            height: r.bottom - r.top,
                        };
                        if out_rect.contains_rect(target_rect) {
                            // 轉過的螢幕，DXGI 給的是沒轉的圖，位置對不上；改走 GDI
                            if ![DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_MODE_ROTATION_IDENTITY].contains(&desc.Rotation) {
                                return Err("螢幕旋轉中".to_owned());
                            }
                            let mut device = None;
                            let mut context = None;
                            D3D11CreateDevice(
                                &adapter,
                                D3D_DRIVER_TYPE_UNKNOWN,
                                None,
                                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                None,
                                D3D11_SDK_VERSION,
                                Some(&mut device),
                                None,
                                Some(&mut context),
                            )
                            .map_err(|e| format!("D3D11CreateDevice 失敗：{}", e))?;

                            let device = device.ok_or("D3D11Device 為空")?;
                            let context = context.ok_or("D3D11DeviceContext 為空")?;

                            let output1: IDXGIOutput1 = output
                                .cast()
                                .map_err(|e| format!("轉型 IDXGIOutput1 失敗：{}", e))?;
                            let duplication = output1
                                .DuplicateOutput(&device)
                                .map_err(|e| format!("DuplicateOutput 失敗：{}", e))?;

                            let tex_desc = D3D11_TEXTURE2D_DESC {
                                Width: target_rect.width as u32,
                                Height: target_rect.height as u32,
                                MipLevels: 1,
                                ArraySize: 1,
                                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                SampleDesc: DXGI_SAMPLE_DESC {
                                    Count: 1,
                                    Quality: 0,
                                },
                                Usage: D3D11_USAGE_STAGING,
                                BindFlags: 0,
                                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                                MiscFlags: 0,
                            };
                            let mut staging = None;
                            device
                                .CreateTexture2D(&tex_desc, None, Some(&mut staging))
                                .map_err(|e| format!("CreateTexture2D(STAGING) 失敗：{}", e))?;
                            let staging = staging.ok_or("Staging Texture 為空")?;

                            let buf_len =
                                (target_rect.width as usize) * (target_rect.height as usize) * 4;
                            return Ok(Self {
                                _device: device,
                                context,
                                duplication,
                                staging,
                                output_rect: out_rect,
                                target_rect,
                                cache: FrameBuffer {
                                    bounds: target_rect,
                                    bgra: vec![0u8; buf_len],
                                },
                                has_frame: false,
                            });
                        }
                        output_idx += 1;
                    }
                    adapter_idx += 1;
                }
            }
            Err("目標擷取矩形跨越多螢幕或未落於單一 DXGI Output 範圍內".to_owned())
        }

        /// 回傳 Ok(true) 代表取得新畫面或安全重用快取；Err(code_msg) 代表需重建或回退
        fn grab(&mut self) -> Result<&FrameBuffer, DxgiGrabError> {
            unsafe {
                let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource = None;
                let timeout_ms = if self.has_frame { 0 } else { 50 };
                let hr = self
                    .duplication
                    .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource);

                match hr {
                    Ok(()) => {
                        let copy_res = (|| -> Result<(), String> {
                            let res = resource.ok_or("DXGI Resource 為空")?;
                            let desktop_tex: ID3D11Texture2D = res
                                .cast()
                                .map_err(|e| format!("轉型 ID3D11Texture2D 失敗：{}", e))?;

                            let src_left = (self.target_rect.left - self.output_rect.left) as u32;
                            let src_top = (self.target_rect.top - self.output_rect.top) as u32;
                            let src_box = D3D11_BOX {
                                left: src_left,
                                top: src_top,
                                front: 0,
                                right: src_left + self.target_rect.width as u32,
                                bottom: src_top + self.target_rect.height as u32,
                                back: 1,
                            };

                            self.context.CopySubresourceRegion(
                                &self.staging,
                                0,
                                0,
                                0,
                                0,
                                &desktop_tex,
                                0,
                                Some(&src_box),
                            );

                            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                            self.context
                                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                                .map_err(|e| format!("Map staging texture 失敗：{}", e))?;

                            let row_bytes = (self.target_rect.width as usize) * 4;
                            let height = self.target_rect.height as usize;
                            let pitch = mapped.RowPitch as usize;
                            let src_ptr = mapped.pData as *const u8;
                            for row in 0..height {
                                let src_row =
                                    std::slice::from_raw_parts(src_ptr.add(row * pitch), row_bytes);
                                let dst_start = row * row_bytes;
                                self.cache.bgra[dst_start..dst_start + row_bytes]
                                    .copy_from_slice(src_row);
                            }
                            self.context.Unmap(&self.staging, 0);
                            self.has_frame = true;
                            Ok(())
                        })();

                        let _ = self.duplication.ReleaseFrame();
                        copy_res.map_err(DxgiGrabError::Fatal)?;
                        Ok(&self.cache)
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        if self.has_frame {
                            // 畫面未變動，直接重用上一張快取，延遲接近 0ms
                            Ok(&self.cache)
                        } else {
                            Err(DxgiGrabError::NoInitialFrame)
                        }
                    }
                    Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                        Err(DxgiGrabError::AccessLost)
                    }
                    Err(e) => Err(DxgiGrabError::Fatal(format!("AcquireNextFrame 失敗：{}", e))),
                }
            }
        }
    }

    enum DxgiGrabError {
        NoInitialFrame,
        AccessLost,
        Fatal(String),
    }

    /// Win32 GDI BitBlt 擷取器（作為跨螢幕／遠端桌面／DXGI 失效時的保底後端）
    struct GdiCapturer {
        screen_dc: HDC,
        mem_dc: HDC,
        bitmap: HBITMAP,
        old_obj: windows::Win32::Graphics::Gdi::HGDIOBJ,
        bmi: BITMAPINFO,
        cache: FrameBuffer,
    }

    impl GdiCapturer {
        fn new(target_rect: Rect) -> Result<Self, String> {
            unsafe {
                let screen_dc = GetDC(None);
                if screen_dc.is_invalid() {
                    return Err("GetDC(桌面) 失敗".to_owned());
                }
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_invalid() {
                    let _ = ReleaseDC(None, screen_dc);
                    return Err("CreateCompatibleDC 失敗".to_owned());
                }
                let bitmap = CreateCompatibleBitmap(screen_dc, target_rect.width, target_rect.height);
                if bitmap.is_invalid() {
                    let _ = DeleteDC(mem_dc);
                    let _ = ReleaseDC(None, screen_dc);
                    return Err("CreateCompatibleBitmap 失敗".to_owned());
                }
                let old_obj = SelectObject(mem_dc, bitmap);
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: target_rect.width,
                    // 負值代表 Top-Down DIB（由上而下排列），與 DXGI 一致
                    biHeight: -target_rect.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let buf_len = (target_rect.width as usize) * (target_rect.height as usize) * 4;
                Ok(Self {
                    screen_dc,
                    mem_dc,
                    bitmap,
                    old_obj,
                    bmi,
                    cache: FrameBuffer {
                        bounds: target_rect,
                        bgra: vec![0u8; buf_len],
                    },
                })
            }
        }

        fn grab(&mut self) -> Result<&FrameBuffer, String> {
            unsafe {
                let b = self.cache.bounds;
                BitBlt(
                    self.mem_dc,
                    0,
                    0,
                    b.width,
                    b.height,
                    self.screen_dc,
                    b.left,
                    b.top,
                    SRCCOPY,
                )
                .map_err(|e| format!("GDI BitBlt 失敗：{}", e))?;

                let lines = GetDIBits(
                    self.mem_dc,
                    self.bitmap,
                    0,
                    b.height as u32,
                    Some(self.cache.bgra.as_mut_ptr() as *mut _),
                    &mut self.bmi,
                    DIB_RGB_COLORS,
                );
                if lines == 0 {
                    return Err("GDI GetDIBits 回傳 0 列".to_owned());
                }
                Ok(&self.cache)
            }
        }
    }

    impl Drop for GdiCapturer {
        fn drop(&mut self) {
            unsafe {
                let _ = SelectObject(self.mem_dc, self.old_obj);
                let _ = DeleteObject(self.bitmap);
                let _ = DeleteDC(self.mem_dc);
                let _ = ReleaseDC(None, self.screen_dc);
            }
        }
    }

    /// 混合式螢幕擷取器：優先 DXGI，必要時無縫回退 GDI BitBlt
    pub struct ScreenCapturer {
        target_rect: Rect,
        dxgi: Option<DxgiCapturer>,
        gdi: GdiCapturer,
        backend_label: String,
        dxgi_retry_cooldown: u32,
    }

    impl ScreenCapturer {
        pub fn new(target_rect: Rect) -> Result<Self, String> {
            let gdi = GdiCapturer::new(target_rect)?;
            match DxgiCapturer::new(target_rect) {
                Ok(dxgi) => Ok(Self {
                    target_rect,
                    dxgi: Some(dxgi),
                    gdi,
                    backend_label: "DXGI Desktop Duplication".to_owned(),
                    dxgi_retry_cooldown: 0,
                }),
                Err(reason) => Ok(Self {
                    target_rect,
                    dxgi: None,
                    gdi,
                    backend_label: format!("GDI BitBlt 回退（{}）", reason),
                    dxgi_retry_cooldown: 0,
                }),
            }
        }

        pub fn backend_label(&self) -> &str {
            &self.backend_label
        }

        pub fn grab(&mut self) -> Result<&FrameBuffer, String> {
            // 若因 ACCESS_LOST 暫時回退，等待約 2 秒（~80 輪）後嘗試恢復 DXGI
            if self.dxgi.is_none() && self.dxgi_retry_cooldown > 0 {
                self.dxgi_retry_cooldown -= 1;
                if self.dxgi_retry_cooldown == 0 {
                    if let Ok(dxgi) = DxgiCapturer::new(self.target_rect) {
                        self.dxgi = Some(dxgi);
                        self.backend_label = "DXGI Desktop Duplication".to_owned();
                    }
                }
            }

            if let Some(dxgi) = &mut self.dxgi {
                match dxgi.grab() {
                    Ok(_) => {
                        return Ok(&self.dxgi.as_ref().expect("dxgi 存在").cache);
                    }
                    Err(DxgiGrabError::NoInitialFrame) => {
                        // 首輪畫面靜止時先用 GDI 補上第一幀，同時保留 DXGI
                        return self.gdi.grab();
                    }
                    Err(DxgiGrabError::AccessLost) => {
                        self.dxgi = None;
                        self.dxgi_retry_cooldown = 80;
                        self.backend_label =
                            "GDI BitBlt 回退（DXGI ACCESS_LOST，等待恢復）".to_owned();
                    }
                    Err(DxgiGrabError::Fatal(msg)) => {
                        self.dxgi = None;
                        self.dxgi_retry_cooldown = 0;
                        self.backend_label = format!("GDI BitBlt 回退（{}）", msg);
                    }
                }
            }

            self.gdi.grab()
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{FrameBuffer, Rect};

    pub fn virtual_desktop_rect() -> Result<Rect, String> {
        Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
    }

    pub fn capture_single_pixel_rgb(_x: i32, _y: i32) -> Result<(u8, u8, u8), String> {
        Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
    }

    pub fn capture_region_rgb(_x: i32, _y: i32, _size: i32) -> Result<Vec<(u8, u8, u8)>, String> {
        Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
    }

    pub fn capture_rect_bgra(_rect: Rect) -> Result<Vec<u8>, String> {
        Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
    }

    pub fn wow_client_origin() -> Option<(i32, i32)> {
        None
    }

    pub struct ScreenCapturer;
    impl ScreenCapturer {
        pub fn new(_target_rect: Rect) -> Result<Self, String> {
            Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
        }
        pub fn backend_label(&self) -> &str {
            "不支援"
        }
        pub fn grab(&mut self) -> Result<&FrameBuffer, String> {
            Err("螢幕擷取目前僅支援 Windows 平台".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dispatch_out_sends_directly_and_stops_after_halt() {
        let t = crate::transport::UdpTransport::new(crate::transport::OutputMode::DryRun);
        let (ui_tx, ui_rx) = mpsc::sync_channel::<DispatchOutcome>(8);
        let out = DispatchOut {
            sink: Some(t.command_sink()),
            halt: Arc::new(AtomicBool::new(false)),
            ui_tx,
            repaint: None,
        };
        let cmd = CombatDispatch {
            node_name: "Skill_1".to_owned(),
            action: "tap".to_owned(),
            key: "1".to_owned(),
            delay_ms: 30,
        };
        assert!(out.try_send(cmd.clone()).is_ok());
        let got = ui_rx.try_recv().expect("UI 應收到送出結果");
        assert!(got.result.is_ok(), "Dry Run 下應視為已排入（被攔截）");

        out.halt.store(true, Ordering::SeqCst);
        assert!(out.try_send(cmd).is_err(), "急停後不可再送鍵");
        assert!(ui_rx.try_recv().is_err());
    }

    use super::*;

    #[test]
    fn reads_the_cast_strip_from_the_shared_frame() {
        use crate::cast_report::{CastEvent, CastReader, CAST_Y_OFFSET};
        let combat: CombatConfig = Default::default();
        let id = &combat.identity_guard;
        let desktop = Rect { left: 0, top: 0, width: 1920, height: 1080 };
        let rect = expand_rect_for_guards(Rect { left: 20, top: 180, width: 280, height: 30 }, Some(&combat), desktop);
        let mut frame = make_solid_frame(rect, 9, 9, 9);
        let mut paint = |payload: &[u8]| {
            for (i, c) in crate::safety_guards::frame_to_cells(0x43, payload).iter().enumerate() {
                let (r, g, b) = c.unwrap();
                for (dx, dy) in (0..IDENTITY_CELL_W).flat_map(|x| (-4..4).map(move |y| (x, y))) {
                    let (x, y) = (id.x + i as i32 * IDENTITY_CELL_W + dx - rect.left, id.y + CAST_Y_OFFSET + dy - rect.top);
                    if y < rect.height {
                        let at = (y * rect.width + x) as usize * 4;
                        frame.bgra[at..at + 3].copy_from_slice(&[b * 85, g * 85, r * 85]);
                    }
                }
            }
            strip_cells(&frame, id.x, id.y + CAST_Y_OFFSET, id.tolerance)
        };
        let mut r = CastReader::default();
        let t = Instant::now();
        r.read(&paint(&[0, 0, 0, 0, 0, 0, 0]), t);
        assert_eq!(r.read(&paint(&[1, 3, 0, 0, 0, 0, 1]), t), [CastEvent::Good("Skill_3".into())]);
        assert!(r.view.live && r.view.casting);
    }

    fn make_solid_frame(bounds: Rect, r: u8, g: u8, b: u8) -> FrameBuffer {
        let pixels = (bounds.width as usize) * (bounds.height as usize);
        let mut bgra = Vec::with_capacity(pixels * 4);
        for _ in 0..pixels {
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
        FrameBuffer { bounds, bgra }
    }

    #[test]
    fn node_matches_color_red_and_brightness_modes() {
        let color_node = ColorNode {
            enabled: true,
            mode: "color".to_owned(),
            r: 100,
            g: 200,
            b: 50,
            tolerance: 25,
            ..Default::default()
        };
        assert!(node_matches_pixel((120, 180, 75), &color_node));
        assert!(!node_matches_pixel((126, 200, 50), &color_node));

        let red_node = ColorNode {
            enabled: true,
            mode: "red".to_owned(),
            threshold: 200,
            ..Default::default()
        };
        assert!(node_matches_pixel((201, 0, 0), &red_node));
        assert!(!node_matches_pixel((200, 255, 255), &red_node));

        let bright_node = ColorNode {
            enabled: true,
            mode: "brightness".to_owned(),
            threshold: 180,
            ..Default::default()
        };
        assert!(node_matches_pixel((200, 180, 190), &bright_node));
        assert!(!node_matches_pixel((180, 180, 180), &bright_node));
    }

    #[test]
    fn compute_frame_rect_clamps_to_desktop_and_ignores_disabled() {
        let desktop = Rect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        };
        let nodes = vec![
            (
                "Skill_1".to_owned(),
                ColorNode {
                    enabled: true,
                    x: 4,
                    y: 100,
                    ..Default::default()
                },
            ),
            (
                "Skill_2".to_owned(),
                ColorNode {
                    enabled: true,
                    x: 120,
                    y: 140,
                    ..Default::default()
                },
            ),
            (
                "Disabled_Far".to_owned(),
                ColorNode {
                    enabled: false,
                    x: 1900,
                    y: 1000,
                    ..Default::default()
                },
            ),
        ];
        let rect = compute_frame_rect(&nodes, desktop).expect("應算出外接矩形");
        assert_eq!(
            rect,
            Rect {
                left: 0,
                top: 92,
                width: 128,
                height: 56,
            }
        );
    }

    #[test]
    fn evaluate_node_3x3_match_ratio() {
        let bounds = Rect {
            left: 10,
            top: 10,
            width: 20,
            height: 20,
        };
        let frame = make_solid_frame(bounds, 0, 255, 0);
        let node = ColorNode {
            enabled: true,
            x: 15,
            y: 15,
            mode: "color".to_owned(),
            r: 0,
            g: 240,
            b: 10,
            tolerance: 25,
            sample_mode: "3x3".to_owned(),
            match_ratio: 0.30,
            ..Default::default()
        };
        let res = evaluate_node(&frame, "Skill_1", &node);
        assert!(res.matched);
        assert_eq!(res.total_pixels, 9);
        assert_eq!(res.matching_pixels, 9);
        assert_eq!(res.actual_rgb, (0, 255, 0));
    }
}
