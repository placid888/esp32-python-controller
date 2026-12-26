//! 自動抓色塊座標：戰鬥循環開始時、視窗動過、心跳抓不到時，在背景重新找一次，
//! 位置不一樣就換成新的並重新載入戰鬥循環；找不到就在電腦和 S31 上跳出警告。
//!
//! 找到的位置只記在主控台裡，不改設定檔。

use crate::safety_guards::HeartbeatState;
use crate::strip_finder::{self, Miss, Place};
use crate::theme::Palette;
use crate::vision::Rect;
use crate::ControllerApp;
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 心跳停這麼久才算抓不到；讀取畫面一閃而過的不算
const LOST: Duration = Duration::from_millis(1200);
/// 自動找過還是抓不到，這麼久以後跳出警告
const ALARM: Duration = Duration::from_millis(3500);
/// 剛重新載入，等它看到心跳
const SETTLE: Duration = Duration::from_millis(2500);
/// 電腦上警告視窗的大小
const ALARM_SIZE: [f32; 2] = [560.0, 236.0];
const LOOK: Duration = Duration::from_millis(250);
/// 比這個窄，多半是電腦螢幕關了、只剩 S31 副屏
const TINY: i32 = 1100;

type Answer = Result<Place, Miss>;

/// 這一刻的情形
#[derive(Clone, Copy, Debug)]
struct Now {
    at: Instant,
    /// 戰鬥循環在跑
    live: bool,
    /// 魔獸在最前面
    front: bool,
    beat: HeartbeatState,
    win: Option<Rect>,
}

#[derive(Default)]
pub(crate) struct Locator {
    place: Option<Place>,
    /// 正在找；是不是按按鈕叫的
    job: Option<(Receiver<Answer>, bool)>,
    /// 從什麼時候開始抓不到
    lost: Option<Instant>,
    tries: u32,
    next: Option<Instant>,
    /// 還沒確認過座標
    fresh: bool,
    settle: Option<Instant>,
    miss: Option<Miss>,
    alarm: bool,
    hushed: bool,
    win: Option<Rect>,
    front: bool,
    looked: Option<Instant>,
    live: bool,
    found: Option<Instant>,
}

impl Locator {
    /// 戰鬥循環剛開始：確認一次座標
    pub fn begin(&mut self) {
        let place = self.place.take();
        *self = Self { place, fresh: true, ..Self::default() };
    }

    pub fn place(&self) -> Option<&Place> {
        self.place.as_ref()
    }

    pub fn searching(&self) -> bool {
        self.job.is_some()
    }

    /// 要跳出來的警告
    pub fn alarm(&self) -> Option<Miss> {
        self.miss.filter(|_| self.alarm && !self.hushed)
    }

    /// 最近一次找到色塊是什麼時候
    pub fn found(&self) -> Option<Instant> {
        self.found
    }

    /// 遊戲要重新載入，看不到色塊是正常的；先不要警告
    pub fn calm(&mut self) {
        (self.lost, self.tries, self.miss, self.alarm, self.hushed) = (None, 0, None, false, false);
        self.settle = Some(Instant::now() + SETTLE);
    }

    fn raise(&mut self, m: Miss) {
        self.miss = Some(m);
        self.alarm = true;
    }

    /// 回傳要不要自動找一次
    fn step(&mut self, n: &Now) -> bool {
        self.front = n.front;
        let stopped = std::mem::replace(&mut self.live, n.live) && !n.live;
        if stopped {
            (self.miss, self.alarm) = (None, false);
        }
        if !n.live {
            (self.lost, self.tries, self.next, self.fresh, self.hushed) = (None, 0, None, false, false);
            // 沒在戰鬥時按按鈕找不到，警告留著給人看
            return false;
        }
        if n.beat == HeartbeatState::Alive {
            (self.lost, self.tries, self.miss, self.alarm, self.hushed) = (None, 0, None, false, false);
        }
        if !n.front {
            // 已經另外有「魔獸不在最前面」的說明
            self.lost = None;
            return false;
        }
        if n.win.is_some() && n.win != self.win {
            self.fresh |= self.win.is_some();
            self.win = n.win;
        }
        if n.beat == HeartbeatState::Lost {
            self.lost.get_or_insert(n.at);
        }
        let gone = self.lost.map(|t| n.at.saturating_duration_since(t));
        let settling = self.settle.is_some_and(|t| n.at < t);
        if gone.is_some_and(|d| d >= ALARM) && !settling {
            if let Some(m) = self.miss {
                self.raise(m);
            }
        }
        let due = self.next.is_none_or(|t| n.at >= t);
        if self.job.is_some() || settling || !(self.fresh || (due && gone.is_some_and(|d| d >= LOST))) {
            return false;
        }
        self.fresh = false;
        // 一直找不到就慢慢來，不要拖慢遊戲
        self.next = Some(n.at + Duration::from_secs([3, 5, 10][self.tries.min(2) as usize]));
        self.tries += 1;
        true
    }

    /// 找完了。`moved`：位置和現在用的不一樣；回傳要不要重新載入戰鬥循環
    fn done(&mut self, a: &Answer, asked: bool, moved: bool, now: Instant) -> bool {
        match a {
            Ok(p) => {
                self.miss = self.lost.map(|_| if p.beat.is_none() { Miss::NoBeat } else { Miss::Slow });
                self.settle = (moved || asked).then_some(now + SETTLE);
                if asked {
                    // 先收起來，過一會兒還是抓不到會再跳
                    (self.alarm, self.hushed) = (false, false);
                }
                moved || asked
            }
            Err(m) => {
                if asked || self.lost.is_some() {
                    self.miss = Some(*m);
                }
                if asked {
                    self.raise(*m);
                    self.hushed = false;
                }
                false
            }
        }
    }
}

/// 警告上的說明：（發生什麼事, 怎麼辦, 補充）
pub(crate) fn words(m: Miss, win: Option<Rect>) -> (String, String, String) {
    let (a, b) = m.text();
    let more = match win {
        Some(w) if w.width < TINY => format!("遊戲畫面現在只有 {}×{}，電腦螢幕可能關了、只剩 S31 副屏", w.width, w.height),
        _ => String::new(),
    };
    (a.to_owned(), b.to_owned(), more)
}

impl ControllerApp {
    /// 戰鬥循環會看的位置；拿來比有沒有變
    fn spots(&self) -> Option<String> {
        let sum = self.active_profile_summary()?;
        let nodes: Vec<_> = self.effective_active_nodes().into_iter().map(|(n, c)| (n, c.x, c.y)).collect();
        let c = self.combat_config_from(sum);
        let (h, i, r) = (&c.heartbeat_guard, &c.identity_guard, &c.reflex_guard);
        Some(format!("{nodes:?}{:?}", [h.x, h.y, i.x, i.y, r.lowhp_x, r.lowhp_y, r.interrupt_x, r.interrupt_y, c.dispel_guard.x, c.dispel_guard.y, c.boss_priority.x, c.boss_priority.y, c.aoe_mode.auto_x, c.aoe_mode.auto_y]))
    }

    /// 按了「重新抓座標」
    pub(crate) fn locate_now(&mut self) -> String {
        if self.locate.searching() {
            return "正在找色塊…".to_owned();
        }
        self.start_locate(true);
        "正在找遊戲裡的色塊，約兩秒".to_owned()
    }

    /// 找到就換成新的位置，找不到也不說
    pub(crate) fn locate_quietly(&mut self) {
        if !self.locate.searching() {
            self.start_locate(false);
        }
    }

    pub(crate) fn locate_hush(&mut self) {
        self.locate.hushed = true;
        self.locate.alarm = self.vision.is_combat_running() && self.locate.alarm;
    }

    fn start_locate(&mut self, asked: bool) {
        let class = self.active_profile_summary().map(|s| s.selected_class).unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("locate-strip".to_owned()).spawn(move || {
            let _ = tx.send(strip_finder::locate(crate::eab_sync::saved_layout(&class), asked));
        });
        self.locate.job = Some((rx, asked));
    }

    /// 每一輪畫面迴圈呼叫
    pub(crate) fn tick_locate(&mut self) {
        let answer = match &self.locate.job {
            Some((rx, asked)) => match rx.try_recv() {
                Ok(a) => Some((a, *asked)),
                Err(TryRecvError::Disconnected) => Some((Err(Miss::Black), *asked)),
                Err(TryRecvError::Empty) => None,
            },
            None => None,
        };
        if let Some((a, asked)) = answer {
            self.locate.job = None;
            self.located(a, asked);
        }
        if self.layout_std.busy().is_some() {
            return;
        }
        if self.locate.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.locate.looked = Some(Instant::now());
        let live = self.vision.is_combat_running();
        if !live && self.locate.alarm().is_none() {
            self.locate.step(&Now { at: Instant::now(), live, front: false, beat: HeartbeatState::Disabled, win: None });
            return;
        }
        let front = crate::safety_guards::is_wow_foreground_now();
        let now = Now { at: Instant::now(), live, front, beat: self.vision.snapshot().safety.heartbeat_state, win: if front { crate::game_view::wow_rect() } else { None } };
        let quiet = self.locate.alarm().is_none();
        if self.locate.step(&now) {
            self.start_locate(false);
        }
        if let Some(m) = self.locate.alarm().filter(|_| quiet) {
            self.push_log(format!("[座標] 抓不到遊戲裡的色塊，已停止送按鍵：{}。{}。", m.text().0, m.text().1));
            alarm_sound();
        }
    }

    fn located(&mut self, a: Answer, asked: bool) {
        let before = self.spots();
        let old = self.active_profile_summary().map(|s| (s.identity_guard.x, s.identity_guard.y));
        if let Ok(p) = &a {
            self.locate.place = Some(p.clone());
            self.locate.found = Some(Instant::now());
        }
        let moved = before != self.spots();
        let reload = self.locate.done(&a, asked, moved, Instant::now());
        let reloaded = reload && self.reload_running_combat().is_some();
        let tail = if reloaded { "，戰鬥循環已重新載入" } else { "" };
        let say = match &a {
            Ok(p) if moved => {
                let by = old.map(|o| (p.strip.0 - o.0, p.strip.1 - o.1)).filter(|d| *d != (0, 0)).map(|d| format!("（移動了 {}, {}）", d.0, d.1)).unwrap_or_default();
                format!("已重新抓到座標{by}{tail}")
            }
            Ok(_) if asked => format!("座標沒有變{tail}"),
            Err(m) if asked => format!("找不到色塊：{}", m.text().0),
            _ => return,
        };
        self.push_log(format!("[座標] {say}。"));
        self.panel_say(say);
    }

    /// 截圖用
    pub(crate) fn snapshot_locate(&mut self, on: bool) {
        self.locate.raise(Miss::NoStrip);
        self.locate.alarm = on;
    }

    /// 電腦上的警告：蓋在遊戲上面的小視窗，不搶焦點
    pub(crate) fn render_locate_alarm(&mut self, ctx: &egui::Context) {
        let Some(miss) = self.locate.alarm() else { return };
        // 切去做別的事時不要一直擋著
        if !(self.locate.front || self.locate.searching() || !self.vision.is_combat_running()) {
            return;
        }
        if crate::ui_snapshot::snapshot_dir().is_some() {
            let words = words(miss, Some(Rect { left: 0, top: 0, width: 1024, height: 600 }));
            egui::Area::new(egui::Id::new("locate_alarm")).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.set_max_size(ALARM_SIZE.into());
                alarm_ui(ui, &words, false)
            });
            return;
        }
        let ppp = ctx.pixels_per_point().max(0.5);
        let win = self.locate.win.or(self.locate.place().map(|p| p.win));
        let size = ALARM_SIZE;
        let at = match win {
            Some(w) => [(w.left as f32 + w.width as f32 / 2.0) / ppp - size[0] / 2.0, (w.top as f32 + w.height as f32 * 0.42) / ppp],
            None => [400.0, 320.0],
        };
        let builder = egui::ViewportBuilder::default()
            .with_title("抓不到遊戲色塊")
            .with_decorations(false)
            .with_always_on_top()
            .with_active(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_position(at)
            .with_inner_size(size);
        let (busy, words) = (self.locate.searching(), words(miss, win));
        let mut did = None;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("locate_alarm"), builder, |c, _| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(c, |ui| did = alarm_ui(ui, &words, busy));
        });
        match did {
            Some(true) => {
                self.locate_now();
            }
            Some(false) => self.locate_hush(),
            None => {}
        }
        ctx.request_repaint_after(LOOK);
    }
}

/// 回傳按了什麼：Some(true)＝重新抓，Some(false)＝先不管
fn alarm_ui(ui: &mut egui::Ui, (what, how, more): &(String, String, String), busy: bool) -> Option<bool> {
    const RED: Color32 = Color32::from_rgb(0xb9, 0x1c, 0x1c);
    let mut did = None;
    let frame = egui::Frame::new().fill(Palette::BG_APP).stroke(egui::Stroke::new(3.0_f32, RED));
    frame.show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.spacing_mut().item_spacing.y = 6.0;
        egui::Frame::new().fill(RED).inner_margin(egui::Margin::symmetric(18, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("抓不到遊戲色塊，已停止送按鍵").size(23.0).strong().color(Color32::WHITE));
        });
        egui::Frame::new().inner_margin(egui::Margin::symmetric(18, 6)).show(ui, |ui| {
            ui.label(RichText::new(what).size(18.0).strong().color(Palette::FG));
            ui.label(RichText::new(how).size(15.0).color(Palette::FG));
            if !more.is_empty() {
                ui.label(RichText::new(more).size(14.0).color(Palette::GOLD));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let main = egui::Button::new(RichText::new(if busy { "正在找…" } else { "重新抓座標並重新載入" }).size(18.0).strong().color(Color32::WHITE));
                if ui.add_enabled(!busy, main.fill(Palette::BG_BTN_ACTIVE).min_size(egui::vec2(360.0, 48.0))).clicked() {
                    did = Some(true);
                }
                if ui.add(egui::Button::new(RichText::new("先不管").size(16.0).color(Palette::FG)).min_size(egui::vec2(130.0, 48.0))).clicked() {
                    did = Some(false);
                }
            });
        });
    });
    did
}

/// 三聲低音，和群怪切換的提示音不一樣
fn alarm_sound() {
    #[cfg(windows)]
    let _ = std::thread::Builder::new().name("locate-beep".to_owned()).spawn(|| {
        for _ in 0..3 {
            let _ = unsafe { windows::Win32::System::Diagnostics::Debug::Beep(330, 160) };
            std::thread::sleep(Duration::from_millis(90));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eab_sync::Layout;
    use HeartbeatState::{Alive, Lost, Waiting};

    const WIN: Rect = Rect { left: 0, top: 0, width: 2560, height: 1440 };

    fn place(beat: bool) -> Place {
        Place { win: WIN, strip: (412, 166), beat: beat.then_some((392, 166)), scale: (1.0, 1.0), layout: Layout::default() }
    }

    struct Clock(Instant);

    impl Clock {
        fn now(&self, ms: u64, beat: HeartbeatState) -> Now {
            Now { at: self.0 + Duration::from_millis(ms), live: true, front: true, beat, win: Some(WIN) }
        }
    }

    #[test]
    fn checks_once_when_the_loop_starts() {
        let (c, mut l) = (Clock(Instant::now()), Locator::default());
        l.begin();
        assert!(!l.step(&Now { front: false, ..c.now(0, Waiting) }), "魔獸不在前面先不找");
        assert!(l.step(&c.now(250, Waiting)));
        assert!(!l.done(&Ok(place(true)), false, false, c.0), "位置一樣就不用重新載入");
        assert!(!l.step(&c.now(500, Alive)) && !l.step(&c.now(60_000, Alive)), "正常時不再找");
        assert_eq!(l.alarm(), None);
        let moved = Now { win: Some(Rect { left: 100, ..WIN }), ..c.now(61_000, Alive) };
        assert!(l.step(&moved) && !l.step(&moved), "視窗移動了要重找一次");
    }

    #[test]
    fn finds_again_and_reloads_without_bothering_anyone() {
        let (c, mut l) = (Clock(Instant::now()), Locator::default());
        assert!(!l.step(&c.now(0, Alive)) && !l.step(&c.now(250, Lost)) && !l.step(&c.now(1000, Lost)));
        assert!(l.step(&c.now(1500, Lost)));
        assert!(l.done(&Ok(place(true)), false, true, c.0 + Duration::from_millis(2500)), "位置變了就重新載入");
        assert!(!l.step(&c.now(3000, Waiting)) && !l.step(&c.now(4000, Lost)));
        assert_eq!(l.alarm(), None, "剛重新載入，先等一下");
        assert!(!l.step(&c.now(4250, Alive)));
        assert_eq!((l.alarm(), l.lost), (None, None));
    }

    #[test]
    fn raises_the_alarm_until_it_is_back() {
        let (c, mut l) = (Clock(Instant::now()), Locator::default());
        l.step(&c.now(0, Lost));
        assert!(l.step(&c.now(1300, Lost)));
        assert!(!l.done(&Err(Miss::NoStrip), false, false, c.0));
        l.step(&c.now(2000, Lost));
        assert_eq!(l.alarm(), None);
        l.step(&c.now(3600, Lost));
        assert_eq!(l.alarm(), Some(Miss::NoStrip));
        assert!(l.step(&c.now(4400, Lost)), "警告時還是會自己再找");
        l.hushed = true;
        assert_eq!(l.alarm(), None);
        l.step(&c.now(20_000, Alive));
        assert!(!l.hushed && !l.alarm, "恢復之後，下次抓不到還是要警告");
    }

    #[test]
    fn the_button_answers_either_way() {
        let (c, mut l) = (Clock(Instant::now()), Locator::default());
        assert!(!l.done(&Err(Miss::Torn), true, false, c.0));
        assert_eq!(l.alarm(), Some(Miss::Torn), "沒在戰鬥時按了也要說為什麼");
        l.step(&Now { live: false, ..c.now(0, Lost) });
        assert_eq!(l.alarm(), Some(Miss::Torn));
        l.step(&c.now(10, Waiting));
        l.step(&Now { live: false, ..c.now(20, Lost) });
        assert_eq!(l.alarm(), None, "停止戰鬥就收掉");
        l.done(&Err(Miss::Torn), true, false, c.0);
        assert!(l.done(&Ok(place(true)), true, false, c.0), "按了就重新載入");
        assert_eq!(l.alarm(), None);
        // 重新載入後還是沒有心跳
        l.step(&c.now(100, Lost));
        l.done(&Ok(place(false)), true, false, c.0 + Duration::from_millis(200));
        l.step(&c.now(2000, Lost));
        assert_eq!(l.alarm(), None);
        l.step(&c.now(4000, Lost));
        assert_eq!(l.alarm(), Some(Miss::NoBeat));
    }

    #[test]
    fn tells_when_only_the_side_screen_is_left() {
        assert!(words(Miss::NoStrip, Some(Rect { width: 1024, height: 600, ..WIN })).2.contains("1024×600"));
        assert!(words(Miss::NoStrip, Some(WIN)).2.is_empty());
    }
}
