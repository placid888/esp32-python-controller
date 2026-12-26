//! S31 的「一鍵開打」：按開始時，還沒連線就先連線、S31 在副屏模式就先切遊戲模式、角色不對就先換設定檔，
//! 都好了才開始；哪一關過不了就用白話說怎麼辦。釣魚與木樁測試也走同一套。
//!
//! 開始一樣要按兩次。等的時候再按一下就取消。

use super::*;

/// 等這麼久還沒好就放棄
const PATIENCE: Duration = Duration::from_secs(8);

/// 開始前要看的幾件事
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Ready {
    pub open: bool,
    pub connected: bool,
    /// 模擬模式，按鍵不會真的送出去
    pub dry: bool,
    /// S31 在副屏模式，不會送按鍵
    pub side_mode: bool,
}

impl Ready {
    pub fn ok(&self) -> bool {
        self.open && self.connected && !self.dry && !self.side_mode
    }

    /// 等太久了，卡在哪裡
    fn stuck(&self) -> &'static str {
        if !self.open || self.dry {
            "沒辦法開始：按鍵沒有連上，請到電腦看一下連線設定"
        } else if !self.connected {
            "沒辦法開始：板子沒有回覆，請看一下它的電源與 Wi-Fi"
        } else {
            "沒辦法開始：S31 沒有切到遊戲模式，請在它的主頁按一下模式"
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Wait,
    Start(Act),
    GiveUp(&'static str),
}

/// 按了開始、正在準備
#[derive(Default)]
pub(super) struct Go(Option<(Act, Instant)>);

impl Go {
    pub fn begin(&mut self, a: Act, now: Instant) {
        self.0 = Some((a, now));
    }

    pub fn waiting(&self, a: Act) -> bool {
        self.0.is_some_and(|g| g.0 == a)
    }

    pub fn any(&self) -> bool {
        self.0.is_some()
    }

    /// 取消；回傳原本是不是在等
    pub fn cancel(&mut self) -> bool {
        self.0.take().is_some()
    }

    fn step(&mut self, r: Ready, now: Instant) -> Step {
        let Some((a, since)) = self.0 else { return Step::Wait };
        if r.ok() {
            self.0 = None;
            return Step::Start(a);
        }
        if now.saturating_duration_since(since) < PATIENCE {
            return Step::Wait;
        }
        self.0 = None;
        Step::GiveUp(r.stuck())
    }
}

/// 開始鈕：準備中、再按一次、平常三種樣子
pub(super) fn start_cell(at: (i32, i32), label: &str, sure: &str, r: Ready, waiting: bool, asked: bool, a: Act) -> Cell {
    if waiting {
        cell(at.0, at.1, "正在準備…", "好了就會開始，按一下取消", Look::Ask, a)
    } else if asked {
        cell(at.0, at.1, "再按一次開始", if r.ok() { sure } else { "會先自動連線再開始" }, Look::Ask, a)
    } else {
        cell(at.0, at.1, label, if r.ok() { "要按兩次" } else { "會先自動連線，要按兩次" }, Look::Plain, a)
    }
}

impl ControllerApp {
    pub(super) fn ready(&self) -> Ready {
        let board = self.s31_probe.state();
        Ready {
            open: self.transport.is_open(),
            connected: self.conn_state == ConnState::Connected,
            dry: self.transport.output_mode() == OutputMode::DryRun,
            side_mode: self.board_s31 && board.alive() && !board.game,
        }
    }

    /// 開始之前：回傳 None 表示都好了，照原本的做；Some 是要顯示的話
    pub(super) fn go_first(&mut self, a: Act) -> Option<Option<String>> {
        if self.s31_panel.go.cancel() {
            return Some(Some("已取消，沒有開始".to_owned()));
        }
        let r = self.ready();
        if r.ok() {
            return None;
        }
        if !crate::remote_input::wow_running() {
            return Some(Some("沒辦法開始：魔獸還沒有開".to_owned()));
        }
        if !self.panel_confirm(a) {
            return Some(None);
        }
        if !self.vision.snapshot().running {
            let _ = self.switch_to_game_character(false);
        }
        if r.dry || !r.open {
            let _ = self.transport.set_output_mode(OutputMode::Normal);
        }
        if !r.open {
            self.connect_udp();
        }
        if r.side_mode {
            self.send_game_mode();
        }
        self.s31_panel.go.begin(a, Instant::now());
        Some(Some("正在準備，好了就會自動開始".to_owned()))
    }

    pub(super) fn send_game_mode(&self) {
        let (host, port) = (self.s31_host.clone(), self.udp_port_str.trim().parse().unwrap_or(8888));
        let tx = self.s31_panel.notes.0.clone();
        let _ = std::thread::Builder::new().name("s31-mode".to_owned()).spawn(move || {
            let _ = tx.send(match crate::board::send_mode(&host, port, true) {
                Ok(()) => "S31 已切到遊戲模式".to_owned(),
                Err(e) => format!("切到遊戲模式失敗：{e}"),
            });
        });
    }

    /// 魔獸不在最前面就叫出來；會等一下，放在背景做
    pub(super) fn wow_to_front(&self, tell: bool) {
        let tx = self.s31_panel.notes.0.clone();
        let _ = std::thread::Builder::new().name("wow-front".to_owned()).spawn(move || {
            let ok = crate::safety_guards::is_wow_foreground_now() || crate::remote_input::platform::bring_wow_front();
            if tell || !ok {
                let _ = tx.send(if ok { "魔獸在最前面了" } else { "沒辦法把魔獸叫到最前面，請點一下遊戲視窗" }.to_owned());
            }
        });
    }

    pub(super) fn tick_go(&mut self) -> bool {
        let r = self.ready();
        match self.s31_panel.go.step(r, Instant::now()) {
            Step::Wait => return false,
            // 等的時候已經在電腦上開始了：再按一次會變成停止
            Step::Start(a) if (self.vision.is_combat_running() && !matches!(a, Act::Layout(_))) || (a == Act::Fish && self.panel_fishing()) => {}
            Step::Start(a) => {
                // 前面已經按過兩次了
                self.s31_panel.ask = Some((a, Instant::now()));
                self.panel_do(a);
            }
            Step::GiveUp(m) => {
                self.push_log(format!("[S31 控制台] {m}"));
                self.s31_panel.msg = Some((m.to_owned(), Instant::now()));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Ready = Ready { open: true, connected: true, dry: false, side_mode: false };

    #[test]
    fn starts_by_itself_when_everything_is_ready() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut g = Go::default();
        assert_eq!(g.step(GOOD, t), Step::Wait, "沒有按就不會開始");
        g.begin(Act::Combat, t);
        assert_eq!(g.step(Ready { connected: false, ..GOOD }, at(1)), Step::Wait);
        assert_eq!(g.step(Ready { side_mode: true, ..GOOD }, at(2)), Step::Wait);
        assert_eq!(g.step(Ready { dry: true, ..GOOD }, at(2)), Step::Wait, "模擬模式不算準備好");
        assert_eq!(g.step(GOOD, at(3)), Step::Start(Act::Combat));
        assert_eq!(g.step(GOOD, at(4)), Step::Wait, "只開始一次");
        g.begin(Act::Fish, t);
        assert!(g.waiting(Act::Fish) && g.cancel() && !g.cancel());
        assert_eq!(g.step(GOOD, at(5)), Step::Wait, "取消了就不開始");
    }

    #[test]
    fn says_what_is_missing() {
        let t = Instant::now();
        let give_up = |r| {
            let mut g = Go::default();
            g.begin(Act::Combat, t);
            match g.step(r, t + PATIENCE) {
                Step::GiveUp(m) => m,
                s => panic!("{s:?}"),
            }
        };
        assert!(give_up(Ready { connected: false, ..GOOD }).contains("電源"));
        assert!(give_up(Ready { side_mode: true, ..GOOD }).contains("遊戲模式"));
        assert!(give_up(Ready { open: false, connected: false, ..GOOD }).contains("連線設定"));
    }

    #[test]
    fn the_button_says_it_will_connect() {
        let c = |r, w, a| start_cell((0, 0), "開始戰鬥循環", "會開始自動送戰鬥按鍵", r, w, a, Act::Combat);
        assert_eq!(c(GOOD, false, false).value, "要按兩次");
        assert!(c(Ready::default(), false, true).value.starts_with("會先自動連線"));
        assert_eq!(c(GOOD, true, false).label, "正在準備…");
    }
}
