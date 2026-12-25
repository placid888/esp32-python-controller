//! 互動式新手導覽與離線 WA 色塊模擬器（移植 Python `guided_tour.py`、`wa_simulator_ui.py`）。
//!
//! 導覽：逐步切換到對應分頁，並在導覽卡內播放擬真的魔獸畫面動畫（純視覺演示，不影響遊戲）；
//! 每步 6.5 秒自動前進，可暫停、上一步、下一步。Rust 版不畫螢幕浮層指標，改在說明裡指出按鈕位置。
//! WA 模擬器：在指定螢幕座標顯示置頂純色方塊，不開魔獸也能測採色與送鍵。

use crate::theme::Palette;
use crate::{ControllerApp, Page};
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SceneMode {
    Idle,
    Priority,
    F8,
    CastGuard,
    Combat,
}

pub struct TourStep {
    pub page: Page,
    pub title: &'static str,
    pub body: &'static str,
    pub mode: SceneMode,
}

pub const TOUR_STEPS: [TourStep; 7] = [
    TourStep {
        page: Page::Skills,
        title: "步驟 1 / 7｜確認專精與技能順序",
        body: "先在「技能與採色」選好職業與專精，或用「職業循環」卡片一鍵套用建議排法。\n技能順序由左到右優先判斷：爆發與上狀態放前面，\n無冷卻的填充技放最後，保命技留著手動按！",
        mode: SceneMode::Priority,
    },
    TourStep {
        page: Page::Skills,
        title: "步驟 2 / 7｜用 F8 自動抓座標與顏色",
        body: "不用自己算螢幕座標！\n在「F8 全域座標與顏色採集校準」卡片開啟採集後，切回《魔獸世界》，\n把滑鼠移到 WA 色塊或目標血條上按 F8，X、Y 與 RGB 會自動填進表格。",
        mode: SceneMode::F8,
    },
    TourStep {
        page: Page::Settings,
        title: "步驟 3 / 7｜施法條防打斷",
        body: "在「硬體與進階 → 戰鬥參數」勾選「啟用施法防打斷」，讀條或引導法術期間會自動暫停送鍵，\n不會把引導法術中途打斷。\n右方模擬畫面：讀條時偵測點變暗即自動鎖定！",
        mode: SceneMode::CastGuard,
    },
    TourStep {
        page: Page::Skills,
        title: "步驟 4 / 7｜改完記得儲存",
        body: "每次調整技能順序、F8 採集或防打斷參數後，\n按「寫入儲存至 config.json（自動備份）」，\n設定才會正式寫入並立即生效。",
        mode: SceneMode::Idle,
    },
    TourStep {
        page: Page::Dashboard,
        title: "步驟 5 / 7｜初始化 UDP 連線 ESP32",
        body: "切回「戰鬥主控台」，確認 ESP32 IP 與 Port 正確後，\n點「初始化 UDP」，右上角亮起綠燈代表連線就緒。\n（可先維持 Dry Run 安全模式確認判斷正確。）",
        mode: SceneMode::Idle,
    },
    TourStep {
        page: Page::Dashboard,
        title: "步驟 6 / 7｜啟動戰鬥循環並切回遊戲",
        body: "按「▶ 啟動戰鬥循環 (Delete)」或在遊戲內按 Delete，\n切回《魔獸世界》選取敵人，控制器就會依序送出按鍵、讀條時自動防打斷！\n（右方為模擬實戰時技能欄與防打斷聯動的樣子。）",
        mode: SceneMode::Combat,
    },
    TourStep {
        page: Page::Dashboard,
        title: "步驟 7 / 7｜隨時按「停止全部」立刻煞車",
        body: "打完怪或要手動操作時，點右上角紅色「■ 停止全部」或按 F12，\n就能立刻停止監控並釋放按鍵。\n祝你練功順利！現在可以關閉導覽開始使用。",
        mode: SceneMode::Idle,
    },
];

pub const AUTO_STEP: Duration = Duration::from_millis(6500);
const SCENE_W: f32 = 460.0;
const SCENE_H: f32 = 225.0;

pub struct TourState {
    pub open: bool,
    pub step: usize,
    pub autoplay: bool,
    step_started: Instant,
    scene_started: Instant,
}

impl Default for TourState {
    fn default() -> Self {
        Self { open: false, step: 0, autoplay: true, step_started: Instant::now(), scene_started: Instant::now() }
    }
}

impl TourState {
    pub fn go(&mut self, index: isize) -> Page {
        let n = TOUR_STEPS.len() as isize;
        self.step = index.rem_euclid(n) as usize;
        self.step_started = Instant::now();
        self.scene_started = Instant::now();
        TOUR_STEPS[self.step].page
    }

    /// 動畫節拍（每 50ms 一拍、120 拍一輪，與 Python 相同）
    fn tick(&self) -> u32 {
        ((self.scene_started.elapsed().as_millis() / 50) % 120) as u32
    }
}

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// 某一拍要呈現的畫面狀態（純資料，方便測試）
#[derive(Debug, PartialEq)]
pub struct SceneFrame {
    pub status: String,
    pub status_col: u32,
    pub key: Option<&'static str>,
    pub cursor: Option<(f32, f32)>,
    pub cast: Option<(f32, String)>,
    pub guard_tag: String,
    pub guard_col: u32,
    pub f8_badge: &'static str,
    pub hp: f32,
}

const SKILLS: [(&str, &str, u32); 7] = [
    ("1", "痛", 0xb91c1c),
    ("2", "震爆", 0xd97706),
    ("3", "吸血", 0x1d4ed8),
    ("4", "瘟", 0x3730a3),
    ("5", "盾", 0xeab308),
    ("6", "鞭笞", 0x0284c7),
    ("7", "影散", 0x6b21a8),
];

fn key_pos(k: &str) -> (f32, f32) {
    let idx = SKILLS.iter().position(|s| s.0 == k).unwrap_or(0) as f32;
    (114.0 + idx * 34.0, 178.0)
}

pub fn scene_frame(mode: SceneMode, t: u32) -> SceneFrame {
    let mut f = SceneFrame {
        status: "依照主控台指引操作即可".into(),
        status_col: 0x94a3b8,
        key: None,
        cursor: None,
        cast: None,
        guard_tag: String::new(),
        guard_col: 0xfbbf24,
        f8_badge: "",
        hp: 1.0,
    };
    let tf = t as f32;
    match mode {
        SceneMode::Priority => {
            let order = ["4", "2", "3", "1", "5", "6"];
            let k = order[(t as usize / 15) % order.len()];
            let (kx, ky) = key_pos(k);
            f.key = Some(k);
            f.cursor = Some((kx + 15.0, ky + 15.0));
            f.status = format!("建議優先順序：4 → 2 → 3 → 1 → 5 → 6（目前 {k}）");
            f.status_col = 0xfde047;
        }
        SceneMode::F8 => {
            if t < 40 {
                let p = tf / 40.0;
                f.cursor = Some((180.0 - 164.0 * p, 120.0 - 68.0 * p));
                f.status = "切回遊戲，將滑鼠移到目標色塊…".into();
                f.status_col = 0x38bdf8;
            } else if t < 80 {
                f.cursor = Some((16.0, 52.0));
                f.f8_badge = "📸 按下 F8！已抓取 (X, Y, RGB)";
                f.status = "✅ 已自動填入採色表格！".into();
                f.status_col = 0x34d399;
            } else {
                let p = (tf - 80.0) / 40.0;
                f.cursor = Some((16.0 + 310.0 * p, 52.0 + 88.0 * p));
                f.status = "也可對準目標血條按 F8 採集".into();
                f.status_col = 0x38bdf8;
            }
        }
        SceneMode::CastGuard => {
            if t < 65 {
                let prog = tf / 65.0;
                f.cast = Some((prog, format!("吸血之觸  {:.1} / 1.5 秒", prog * 1.5)));
                f.guard_tag = "🛡 偵測點變暗：暫停按鍵，保護讀條！".into();
                f.status = "🛡 施法條防打斷生效中".into();
                f.status_col = 0xfbbf24;
                f.key = Some("3");
            } else {
                f.guard_tag = "✅ 讀條結束恢復亮色：放行下一招".into();
                f.guard_col = 0x34d399;
                f.status = "✅ 讀條完成，放行送鍵".into();
                f.status_col = 0x34d399;
                f.key = Some(if t < 95 { "2" } else { "4" });
            }
        }
        SceneMode::Combat => {
            f.hp = (1.0 - (tf / 120.0) * 0.75).max(0.15);
            f.status_col = 0x34d399;
            if t < 25 {
                f.key = Some("2");
                f.status = "⚡ 送出 [2] 心靈震爆".into();
            } else if t < 50 {
                f.key = Some("4");
                f.status = "⚡ 送出 [4] 暗言術：瘟".into();
            } else if t < 95 {
                let prog = (tf - 50.0) / 45.0;
                f.cast = Some((prog, format!("精神鞭笞  {:.1} / 3.0 秒", prog * 3.0)));
                f.guard_tag = "🛡 防打斷暫停中".into();
                f.status = "🛡 引導 [6] 精神鞭笞（防打斷保護中）".into();
                f.status_col = 0xfbbf24;
                f.key = Some("6");
            } else {
                f.key = Some("1");
                f.status = "⚡ 送出 [1] 暗言術：痛".into();
            }
        }
        SceneMode::Idle => {}
    }
    f
}

fn draw_scene(ui: &mut egui::Ui, mode: SceneMode, t: u32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(SCENE_W, SCENE_H), egui::Sense::hover());
    let o = rect.min;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(o + Vec2::new(x0, y0), o + Vec2::new(x1, y1));
    let at = |x: f32, y: f32| o + Vec2::new(x, y);
    let f = scene_frame(mode, t);
    let p = ui.painter_at(rect);
    let font = |s: f32| FontId::proportional(s);
    p.rect_filled(r(0.0, 0.0, SCENE_W, 75.0), CornerRadius::ZERO, hex(0x1b2d1b));
    p.rect_filled(r(0.0, 75.0, SCENE_W, SCENE_H), CornerRadius::ZERO, hex(0x1e351a));
    for (gx, gy) in [(45.0, 95.0), (130.0, 120.0), (310.0, 88.0), (400.0, 115.0), (255.0, 130.0)] {
        p.circle_filled(at(gx + 14.0, gy + 5.0), 7.0, hex(0x254421));
    }
    p.rect_filled(r(0.0, 0.0, SCENE_W, 20.0), CornerRadius::ZERO, hex(0x0d131c));
    p.text(at(8.0, 10.0), egui::Align2::LEFT_CENTER, "🎮 魔獸世界畫面模擬（擬真演示）", font(10.5), hex(0x93c5fd));
    p.text(at(SCENE_W - 8.0, 10.0), egui::Align2::RIGHT_CENTER, &f.status, font(10.5), hex(f.status_col));
    for (idx, on) in [true, true, false, true, false, false].iter().enumerate() {
        let x0 = 10.0 + idx as f32 * 14.0;
        p.rect_filled(r(x0, 28.0, x0 + 11.0, 39.0), CornerRadius::ZERO, hex(if *on { 0x10b981 } else { 0x0f172a }));
    }
    p.rect_filled(r(10.0, 46.0, 22.0, 58.0), CornerRadius::ZERO, hex(0x2563eb));
    p.rect_filled(r(36.0, 46.0, 48.0, 58.0), CornerRadius::ZERO, hex(0x9333ea));
    // 敵人與血條
    p.circle(at(230.0, 70.0), 13.0, hex(0x2e1065), Stroke::new(2.0_f32, hex(0xa855f7)));
    p.text(at(230.0, 48.0), egui::Align2::CENTER_CENTER, "森林蜘蛛 Lv.12", font(10.0), hex(0xf87171));
    p.rect_filled(r(195.0, 36.0, 265.0, 42.0), CornerRadius::ZERO, hex(0x1f2937));
    p.rect_filled(r(196.0, 37.0, 196.0 + 68.0 * f.hp, 41.0), CornerRadius::ZERO, hex(0xef4444));
    // 玩家框
    p.rect_filled(r(52.0, 128.0, 198.0, 162.0), CornerRadius::ZERO, hex(0x111827));
    let casting = f.cast.is_some();
    p.rect_filled(r(53.0, 129.0, 197.0, 153.0), CornerRadius::ZERO, hex(if casting { 0x1f2937 } else { 0xa8a29e }));
    if let Some((prog, _)) = &f.cast {
        p.rect_filled(r(53.0, 129.0, 53.0 + 144.0 * prog, 153.0), CornerRadius::ZERO, hex(0x4b5563));
    }
    p.rect_filled(r(53.0, 154.0, 197.0, 161.0), CornerRadius::ZERO, hex(0x312e81));
    let label = f.cast.as_ref().map(|c| c.1.clone()).unwrap_or_else(|| "烏躂躂  Lv.13   100%".into());
    p.text(at(70.0, 141.0), egui::Align2::LEFT_CENTER, label, font(10.0), hex(0xf8fafc));
    p.circle(at(61.0, 144.0), 4.0, hex(if casting { 0x374151 } else { 0xe5e7eb }), Stroke::new(2.0_f32, hex(0xf59e0b)));
    if !f.guard_tag.is_empty() {
        p.text(at(52.0, 118.0), egui::Align2::LEFT_CENTER, &f.guard_tag, font(9.5), hex(f.guard_col));
    }
    // 目標框
    p.rect_filled(r(262.0, 128.0, 408.0, 162.0), CornerRadius::ZERO, hex(0x111827));
    p.rect_filled(r(263.0, 129.0, 263.0 + 144.0 * f.hp, 153.0), CornerRadius::ZERO, hex(0xdc2626));
    p.rect_filled(r(263.0, 154.0, 407.0, 161.0), CornerRadius::ZERO, hex(0x1e3a8a));
    p.text(at(268.0, 141.0), egui::Align2::LEFT_CENTER, "森林蜘蛛 Lv.12", font(10.0), hex(0xf8fafc));
    // 快捷列
    for (key, name, bg) in SKILLS {
        let (x0, y0) = key_pos(key);
        let rr = r(x0, y0, x0 + 30.0, y0 + 30.0);
        p.rect_filled(rr, CornerRadius::ZERO, hex(bg));
        let hot = f.key == Some(key);
        p.rect_stroke(rr, CornerRadius::ZERO, Stroke::new(if hot { 3.0_f32 } else { 2.0 }, hex(if hot { 0xfacc15 } else { 0x64748b })), StrokeKind::Inside);
        p.text(at(x0 + 4.0, y0 + 6.0), egui::Align2::LEFT_CENTER, key, FontId::monospace(9.5), Color32::WHITE);
        p.text(at(x0 + 15.0, y0 + 19.0), egui::Align2::CENTER_CENTER, name, font(9.0), hex(0xf8fafc));
    }
    if !f.f8_badge.is_empty() {
        p.text(at(85.0, 52.0), egui::Align2::LEFT_CENTER, f.f8_badge, font(10.0), hex(0x38bdf8));
    }
    if let Some((x, y)) = f.cursor {
        let pts: Vec<Pos2> = [(0.0, 0.0), (0.0, 14.0), (4.0, 11.0), (7.0, 16.0), (9.0, 15.0), (6.0, 10.0), (11.0, 10.0)].iter().map(|(dx, dy)| at(x + dx, y + dy)).collect();
        p.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::new(1.0_f32, hex(0x0f172a))));
    }
    p.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0_f32, hex(0x3b4a5e)), StrokeKind::Inside);
}

// ------------------------------------------------------------------ 離線 WA 色塊模擬器

pub const WA_COLORS: [(&str, u32); 7] = [
    ("⚫ 黑（無觸發）", 0x000000),
    ("🔴 紅 → 鍵 1", 0xff0000),
    ("● 綠 → 鍵 2", 0x00ff00),
    ("🔵 藍 → 鍵 3", 0x0000ff),
    ("● 黃 → 鍵 4", 0xffff00),
    ("● 紫 → 鍵 5", 0xff00ff),
    ("● 青 → 鍵 6", 0x00ffff),
];
const SWATCH: f32 = 44.0;

pub struct WaSimState {
    pub open: bool,
    x: i32,
    y: i32,
    x_text: String,
    y_text: String,
    color: usize,
    auto: Option<Instant>,
    auto_idx: usize,
    status: String,
}

impl Default for WaSimState {
    fn default() -> Self {
        Self {
            open: false,
            x: 24,
            y: 194,
            x_text: "24".into(),
            y_text: "194".into(),
            color: 0,
            auto: None,
            auto_idx: 1,
            status: "目前：⚫ 黑".into(),
        }
    }
}

/// 自動輪播的下一個顏色（跳過黑色，1→6 循環）
pub fn next_auto_idx(i: usize) -> usize {
    1 + (i % (WA_COLORS.len() - 1))
}

impl ControllerApp {
    pub(crate) fn tour_start(&mut self) {
        self.tour.open = true;
        self.tour.autoplay = true;
        self.active_page = self.tour.go(0);
    }

    pub(crate) fn wa_sim_open(&mut self) {
        if !self.wa_sim.open {
            // 預設放在 Skill_1 的座標
            let prof = self.cl_profile_json();
            let sel_c = prof["selected_class"].as_str().unwrap_or_default().to_owned();
            let sel_s = prof["selected_spec"].as_str().unwrap_or_default().to_owned();
            let n = &prof["classes"][sel_c.as_str()]["specs"][sel_s.as_str()]["nodes"]["Skill_1"];
            let (x, y) = (n["x"].as_i64().unwrap_or(0) as i32, n["y"].as_i64().unwrap_or(0) as i32);
            self.wa_sim = WaSimState::default();
            if x > 0 && y > 0 {
                self.wa_sim.x = x;
                self.wa_sim.y = y;
                self.wa_sim.x_text = x.to_string();
                self.wa_sim.y_text = y.to_string();
            }
        }
        self.wa_sim.open = true;
    }

    pub(crate) fn render_tour_and_wa(&mut self, ctx: &egui::Context) {
        if self.tour.open {
            self.render_tour(ctx);
        }
        if self.wa_sim.open {
            self.render_wa_sim(ctx);
        }
    }

    fn render_tour(&mut self, ctx: &egui::Context) {
        if self.tour.autoplay && self.tour.step_started.elapsed() >= AUTO_STEP {
            self.active_page = self.tour.go(self.tour.step as isize + 1);
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        let step = &TOUR_STEPS[self.tour.step];
        let mut open = true;
        let mut nav: Option<isize> = None;
        let mut toggle = false;
        let mut close = false;
        egui::Window::new("🎓 新手引導教學（互動演示）")
            .id(egui::Id::new("guided_tour"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([ctx.screen_rect().right() - 520.0, 80.0])
            .frame(egui::Frame::window(&ctx.style()).stroke(Stroke::new(2.0_f32, hex(0xf59e0b))))
            .show(ctx, |ui| {
                ui.label(RichText::new(step.title).size(15.0).strong().color(hex(0xfbbf24)));
                ui.add_space(4.0);
                ui.label(RichText::new(step.body).size(12.5).color(hex(0xe5e7eb)));
                ui.add_space(6.0);
                draw_scene(ui, step.mode, self.tour.tick());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let (txt, col) = if self.tour.autoplay { ("⏸ 暫停自動播放", hex(0x1d4ed8)) } else { ("▶ 繼續自動播放", hex(0x0284c7)) };
                    if ui.add(egui::Button::new(RichText::new(txt).strong().color(Color32::WHITE)).fill(col)).clicked() {
                        toggle = true;
                    }
                    if ui.button("◀ 上一步").clicked() {
                        nav = Some(-1);
                    }
                    if ui.add(egui::Button::new(RichText::new("下一步 ▶").strong().color(Color32::WHITE)).fill(hex(0x059669))).clicked() {
                        nav = Some(1);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("× 關閉").color(hex(0xfecaca))).fill(hex(0x7f1d1d))).clicked() {
                            close = true;
                        }
                        ui.label(RichText::new(format!("{} / {}", self.tour.step + 1, TOUR_STEPS.len())).color(Palette::FG_MUTED));
                    });
                });
            });
        if toggle {
            self.tour.autoplay = !self.tour.autoplay;
            // 繼續播放時從現在起算 5.5 秒（與 Python 相同）
            self.tour.step_started = Instant::now() - (AUTO_STEP - Duration::from_millis(5500));
        }
        if let Some(d) = nav {
            self.active_page = self.tour.go(self.tour.step as isize + d);
        }
        if !open || close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.tour.open = false;
        }
    }

    fn render_wa_sim(&mut self, ctx: &egui::Context) {
        let st = &mut self.wa_sim;
        if let Some(t) = st.auto {
            if t.elapsed() >= Duration::from_secs(1) {
                st.color = st.auto_idx;
                st.status = format!("目前：{}", WA_COLORS[st.color].0);
                st.auto_idx = next_auto_idx(st.auto_idx);
                st.auto = Some(Instant::now());
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // 置頂無邊框純色方塊：中心對準 (x, y) 實體像素
        let ppp = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.5);
        let half = SWATCH / 2.0;
        let pos = egui::pos2(((st.x as f32) / ppp - half).max(0.0), ((st.y as f32) / ppp - half).max(0.0));
        let color = hex(WA_COLORS[st.color].1);
        let builder = egui::ViewportBuilder::default()
            .with_title("WA 模擬色塊")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_position(pos)
            .with_inner_size([SWATCH, SWATCH]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("wa_swatch"), builder, |c, _| {
            c.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(color).stroke(Stroke::new(1.0_f32, Color32::WHITE))).show(c, |_| {});
        });

        let mut open = true;
        egui::Window::new("🔬 離線 WA 6 色模擬測試器（免開魔獸）")
            .id(egui::Id::new("wa_sim"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("會在指定 (X, Y) 螢幕座標顯示一個置頂純色方塊，不用開魔獸就能直接測試採色與送鍵！").size(12.0).color(Palette::FG_MUTED));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("方塊中心 X：");
                    ui.add(egui::TextEdit::singleline(&mut st.x_text).desired_width(56.0));
                    ui.label("Y：");
                    ui.add(egui::TextEdit::singleline(&mut st.y_text).desired_width(56.0));
                    if ui.button("移動色塊").clicked() {
                        match (st.x_text.trim().parse::<i32>(), st.y_text.trim().parse::<i32>()) {
                            (Ok(x), Ok(y)) => {
                                st.x = x;
                                st.y = y;
                                st.status = format!("已移至 ({x}, {y})");
                            }
                            _ => st.status = "⚠ 座標格式錯誤".into(),
                        }
                    }
                });
                ui.add_space(6.0);
                egui::Grid::new("wa_sim_grid").num_columns(2).spacing([6.0, 6.0]).show(ui, |ui| {
                    for (i, (label, c)) in WA_COLORS.iter().enumerate() {
                        let bg = hex(*c);
                        let fg = if matches!(*c, 0x00ff00 | 0xffff00 | 0x00ffff) { Color32::BLACK } else if *c == 0 { hex(0x94a3b8) } else { Color32::WHITE };
                        if ui.add(egui::Button::new(RichText::new(*label).strong().color(fg)).fill(bg).min_size(Vec2::new(190.0, 28.0))).clicked() {
                            st.color = i;
                            st.status = format!("目前：{label}");
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let txt = if st.auto.is_some() { "⏹ 停止輪播" } else { "▶ 自動輪播 6 色（每秒切換）" };
                    if ui.add(egui::Button::new(RichText::new(txt).strong().color(Color32::WHITE)).fill(Palette::ACCENT)).clicked() {
                        st.auto = if st.auto.is_some() { None } else { Some(Instant::now() - Duration::from_secs(1)) };
                    }
                    ui.label(RichText::new(&st.status).color(Palette::CYAN));
                });
            });
        if !open {
            st.open = false;
            st.auto = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_frames_follow_python_timeline() {
        let f = scene_frame(SceneMode::Priority, 16);
        assert_eq!(f.key, Some("2"));
        assert_eq!(f.cursor, Some((114.0 + 34.0 + 15.0, 193.0)));
        assert_eq!(scene_frame(SceneMode::F8, 50).f8_badge, "📸 按下 F8！已抓取 (X, Y, RGB)");
        assert_eq!(scene_frame(SceneMode::F8, 0).cursor, Some((180.0, 120.0)));
        let c = scene_frame(SceneMode::CastGuard, 13);
        assert_eq!(c.cast.as_ref().map(|x| x.1.as_str()), Some("吸血之觸  0.3 / 1.5 秒"));
        assert_eq!(scene_frame(SceneMode::CastGuard, 100).key, Some("4"));
        assert_eq!(scene_frame(SceneMode::Combat, 60).key, Some("6"));
        assert!((scene_frame(SceneMode::Combat, 119).hp - 0.256).abs() < 0.01);
        assert_eq!(scene_frame(SceneMode::Idle, 3).key, None);
    }

    #[test]
    fn tour_navigation_wraps_and_auto_cycles_colors() {
        let mut t = TourState::default();
        assert_eq!(t.go(-1), Page::Dashboard);
        assert_eq!(t.step, 6);
        assert_eq!(t.go(7), Page::Skills);
        assert_eq!(t.step, 0);
        assert_eq!(t.go(2), Page::Settings);
        let mut i = 1;
        let mut seen = Vec::new();
        for _ in 0..7 {
            seen.push(i);
            i = next_auto_idx(i);
        }
        assert_eq!(seen, vec![1, 2, 3, 4, 5, 6, 1]);
    }
}
