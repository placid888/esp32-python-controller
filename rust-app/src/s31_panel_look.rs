//! 「畫面風格」：S31 控制台的字體、配色，和 S31 的亮度（可以晚上自動調暗）。
//!
//! 亮度用韌體本來就有的 `screen` 指令，S31 會自己記住，所以只在要變的時候才送。

use super::*;
use crate::s31_more::hour;
use serde_json::json;

/// 停手這麼久才送，不要每按一下就寫進 S31
const SETTLE: Duration = Duration::from_millis(800);
const RETRY: Duration = Duration::from_secs(30);

/// 畫控制台時要用的
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Style {
    pub big: bool,
    pub theme: Theme,
}

/// 問 S31 現在多亮；帶數字就順便改。沒回答就是 None
fn ask(host: &str, bright: Option<u16>) -> Option<u16> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((host, 8888)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(600))).ok()?;
    let mut q = json!({ "action": "screen" });
    if let Some(b) = bright {
        q["bright"] = b.into();
    }
    s.send(q.to_string().as_bytes()).ok()?;
    let mut buf = [0u8; 512];
    let n = s.recv(&mut buf).ok()?;
    let v: Value = serde_json::from_slice(&buf[..n]).ok()?;
    v["bright"].as_u64().and_then(|v| u16::try_from(v).ok())
}

/// S31 的亮度
#[derive(Default)]
pub(super) struct Bright {
    /// S31 上次說它是多少
    now: Option<u16>,
    /// 使用者按了 －／＋，或關掉自動調暗：要照我們的
    ours: bool,
    pressed: Option<Instant>,
    busy: Option<Receiver<Option<u16>>>,
    retry: Option<Instant>,
}

fn page(l: &crate::s31_more::Look, dark: bool, now: Option<u16>) -> Vec<Cell> {
    // 沒打開自動調暗時，那幾格變灰
    let sub = |c: Cell| if l.night { c } else { Cell { look: Look::Off, toggle: None, ..c } };
    vec![
        if now.is_some() { cell(0, 0, "平常的亮度", format!("{}%", l.bright), Look::Plain, Act::Step("k_bright", 0)) } else { cell(0, 0, "S31 沒有連線", "連上才能調亮度", Look::Off, Act::Seen) },
        cell(1, 0, "配色", format!("{}，按一下換", l.theme.name()), Look::Plain, Act::Look("theme")),
        switch(2, 0, "字大一點", l.big, Act::Look("big")),
        switch(0, 1, "晚上自動調暗", l.night, Act::Look("night")),
        sub(cell(1, 1, "晚上的亮度", format!("{}%", l.dim), Look::Plain, Act::Step("k_dim", 0))),
        sub(switch(2, 1, "晚上換暖色", l.warm, Act::Look("warm"))),
        sub(cell(0, 2, "從幾點開始", hour(l.from), Look::Plain, Act::Step("k_from", 0))),
        sub(cell(1, 2, "到幾點結束", hour(l.to), Look::Plain, Act::Step("k_to", 0))),
        cell(2, 2, if dark { "現在是晚上" } else { "現在是平常" }, now.map_or("還沒問到 S31 多亮".to_owned(), |v| format!("S31 亮度 {v}%")), Look::Plain, Act::Seen).still(),
        cell(0, 3, "自動顯示", "哪些畫面自己跳出來", Look::Plain, Act::Tab(AUTO_SHOW)),
        cell(2, 3, "返回", "", Look::Plain, Act::Back),
    ]
}

/// 現在幾點（0～23）
fn clock() -> u32 {
    (crate::full_backup::stamp_now() / 10_000 % 100) as u32
}

impl ControllerApp {
    pub(super) fn style(&self) -> Style {
        let l = &self.s31_more.look;
        Style { big: l.big, theme: l.theme_now(clock()) }
    }

    pub(super) fn look_page(&self) -> Vec<Cell> {
        page(&self.s31_more.look, self.s31_more.look.dark_now(clock()), self.s31_panel.bright.now)
    }

    pub(super) fn look_press(&mut self, id: &str) -> String {
        let said = self.s31_more.look.press(id);
        if id == "night" {
            // 關掉時要回到平常的亮度
            (self.s31_panel.bright.ours, self.s31_panel.bright.retry) = (true, None);
        }
        self.save_ui_prefs();
        said
    }

    /// 今日目標與畫面風格的 －／＋；不是這兩種就回 false
    pub(super) fn more_step(&mut self, id: &str, up: bool) -> bool {
        // 還不知道 S31 多亮時不能亂調
        if id == "k_bright" && self.s31_panel.bright.now.is_none() {
            return true;
        }
        if !self.s31_more.goals.step(id, up) && !self.s31_more.look.step(id, up) {
            return false;
        }
        if id.starts_with("k_") {
            let b = &mut self.s31_panel.bright;
            (b.pressed, b.retry) = (Some(Instant::now()), None);
            b.ours |= id == "k_bright";
        }
        self.save_ui_prefs();
        true
    }

    pub(super) fn tick_look(&mut self) {
        let host = self.s31_host.trim().to_owned();
        let b = &mut self.s31_panel.bright;
        if let Some(rx) = &b.busy {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                r => {
                    b.busy = None;
                    let got = r.ok().flatten();
                    b.now = got.or(b.now);
                    b.retry = got.is_none().then(|| Instant::now() + RETRY);
                    // 沒在自動調暗，也沒按過：以 S31 現在的為準
                    let l = &mut self.s31_more.look;
                    if let Some(v) = got.filter(|_| l.bright == 0 || !l.night && !b.ours) {
                        l.bright = v;
                    }
                }
            }
        }
        if !self.s31_probe.state().alive() {
            // 重新連上再問一次，可能在 S31 上改過
            (b.now, b.retry) = (None, None);
            return;
        }
        if host.is_empty() || b.retry.is_some_and(|t| Instant::now() < t) || b.pressed.is_some_and(|t| t.elapsed() < SETTLE) {
            return;
        }
        let l = &self.s31_more.look;
        let want = l.want(clock()).or_else(|| (b.ours && l.bright > 0).then_some(l.bright));
        let send = match (b.now, want) {
            (None, _) => None,
            (Some(a), Some(w)) if a != w => Some(w),
            _ => return,
        };
        let (tx, rx) = mpsc::channel();
        b.busy = Some(rx);
        let _ = std::thread::Builder::new().name("s31-bright".to_owned()).spawn(move || tx.send(ask(&host, send)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s31_more::Look as Set;

    #[test]
    fn night_details_need_the_switch() {
        let off = |p: &[Cell]| p.iter().filter(|c| c.look == Look::Off).count();
        let l = Set { bright: 70, ..Set::default() };
        let night = Set { bright: 70, night: true, ..Set::default() };
        assert_eq!(off(&page(&l, false, Some(70))), 4);
        assert_eq!(off(&page(&night, false, Some(70))), 0);
        let p = page(&night, false, None);
        assert_eq!((off(&p), p[0].label.as_str()), (1, "S31 沒有連線"));
        let mut at: Vec<_> = p.iter().map(|c| (c.row, c.col)).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), p.len());
    }

    #[test]
    fn talks_to_the_board() {
        let s = UdpSocket::bind("127.0.0.24:8888").unwrap();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 256];
            for _ in 0..2 {
                let (n, from) = s.recv_from(&mut buf).unwrap();
                let v: Value = serde_json::from_slice(&buf[..n]).unwrap();
                assert_eq!(v["action"], "screen");
                let b = v["bright"].as_u64().unwrap_or(70);
                s.send_to(json!({ "status": "ok", "action": "screen", "screen": "game", "bright": b }).to_string().as_bytes(), from).unwrap();
            }
        });
        assert_eq!((ask("127.0.0.24", None), ask("127.0.0.24", Some(20))), (Some(70), Some(20)));
        t.join().unwrap();
    }
}
