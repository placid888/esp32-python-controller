//! 標準介面：把一個角色的介面排列存成標準，其他角色按一下就換成一樣的；也能換回原本的，或只重新載入遊戲介面。
//!
//! 真正動手的是遊戲裡的插件（`ESP32AssistBlocks_LayoutSync.lua`）：這裡只送一個按鍵，
//! 再看插件存檔有沒有更新，確認遊戲真的重新載入過，最後重新抓一次色塊座標。

use crate::eab_sync::{find_saved_variables, parse_saved_variables_lua, LuaValue};
use crate::ControllerApp;
use serde_json::json;
use std::time::{Duration, Instant, SystemTime};

/// 等魔獸到最前面、脫離戰鬥
const PATIENCE: Duration = Duration::from_secs(15);
/// 送出按鍵後，遊戲多久內要開始重新載入
const REACT: Duration = Duration::from_secs(12);
/// 重新載入開始後，畫面先等一下再找色塊
const LOADING: Duration = Duration::from_secs(3);
const FIND_EVERY: Duration = Duration::from_millis(2500);
const GIVE_UP: Duration = Duration::from_secs(75);
const REREAD: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Apply,
    Standard,
    Restore,
    Reload,
    /// 把 1～0 對回快捷列第 1～10 格
    Keys,
    /// 重新載入並直接套用主控台剛寫好的循環
    Level,
    /// 同上，但遊戲裡是舊插件：跳出確認視窗，要使用者按
    LevelAsk,
}

impl What {
    /// 必須與插件的 NS.LAYOUT_KEYS 一致
    fn key(self) -> &'static str {
        match self {
            Self::Apply => "ctrl+shift+f9",
            Self::Standard => "ctrl+shift+f8",
            Self::Restore => "ctrl+shift+f7",
            Self::Reload => "ctrl+shift+f6",
            Self::Keys => "ctrl+shift+f5",
            Self::Level => "ctrl+shift+f4",
            Self::LevelAsk => crate::game_reload::RELOAD_PROMPT_KEY,
        }
    }

    fn done(self) -> &'static str {
        match self {
            Self::Apply => "已換成標準介面",
            Self::Standard => "已把這個角色的介面存成標準",
            Self::Restore => "已換回這個角色原本的介面",
            Self::Reload => "遊戲介面已重新載入",
            Self::Keys => "已把 1 到 0 對回快捷列第 1 到 10 格",
            Self::Level | Self::LevelAsk => "等級同步好了，新技能放進循環了",
        }
    }

    /// 送出按鍵後等多久；要使用者按確認的等久一點
    fn react(self) -> Duration {
        if self == Self::LevelAsk { Duration::from_secs(60) } else { REACT }
    }
}

/// 插件存檔裡的標準介面
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Saved {
    /// 哪個角色的介面是標準（不含伺服器名）
    pub source: Option<String>,
    /// 標準是不是用新版插件存的；舊版存的版面編號會差兩格，要重存一次
    pub fresh: bool,
    /// 套用過、可以換回去的角色
    pub before: Vec<String>,
    /// 補開了插件，還要再套用一次
    more: bool,
}

/// 插件上次登出或重新載入時記下的：這個角色的 1～0 各綁到什麼
pub(crate) fn key_state(raw: &str, who: &str) -> Option<std::collections::HashMap<String, String>> {
    let db = parse_saved_variables_lua(raw).ok()?;
    let all = db.get("keyState")?.as_table()?;
    let own = all.iter().find(|(k, _)| short(k) == who)?.1.as_table()?;
    Some(own.iter().filter_map(|(k, v)| if let LuaValue::Str(s) = v { Some((k.clone(), s.clone())) } else { None }).collect())
}

fn short(key: &str) -> String {
    key.split(" - ").next().unwrap_or(key).to_owned()
}

fn read(raw: &str) -> Saved {
    let db = parse_saved_variables_lua(raw).unwrap_or_default();
    let Some(st) = db.get("standardLayout").and_then(|s| s.as_table()) else { return Saved::default() };
    let sub = |k: &str| st.get(k).and_then(|v| v.as_table());
    Saved {
        source: match st.get("sourceChar") {
            Some(LuaValue::Str(s)) => Some(short(s)),
            _ => None,
        },
        fresh: st.get("format").and_then(|v| v.as_i32()) == Some(2),
        before: sub("before").map(|b| b.keys().map(|k| short(k)).collect()).unwrap_or_default(),
        more: sub("last").and_then(|l| l.get("more")).and_then(|m| m.as_bool()).unwrap_or(false),
    }
}

/// 這一刻的情形
struct Now {
    at: Instant,
    front: bool,
    fighting: bool,
    /// 送出按鍵之後，插件存檔更新過
    saved: bool,
    more: bool,
    /// 這個時間點之後找到過色塊
    found: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Send(&'static str),
    Find,
    Done(String),
    Fail(&'static str),
}

struct Job {
    what: What,
    since: Instant,
    sent: Option<Instant>,
    reloaded: Option<Instant>,
    looked: Option<Instant>,
    again: bool,
}

impl Job {
    fn new(what: What, now: Instant) -> Self {
        Self { what, since: now, sent: None, reloaded: None, looked: None, again: false }
    }

    fn step(&mut self, n: &Now) -> Step {
        let past = |t: Instant| n.at.saturating_duration_since(t);
        let Some(sent) = self.sent else {
            if n.front && !n.fighting {
                self.sent = Some(n.at);
                return Step::Send(self.what.key());
            }
            return match past(self.since) < PATIENCE {
                true => Step::Wait,
                false if n.front => Step::Fail("沒辦法動介面：還在戰鬥中，脫離戰鬥後再按一次"),
                false => Step::Fail("沒辦法把魔獸叫到最前面，請點一下遊戲視窗再按一次"),
            };
        };
        let Some(reloaded) = self.reloaded else {
            if n.saved {
                self.reloaded = Some(n.at);
            } else if past(sent) >= self.what.react() {
                return Step::Fail(match self.what {
                    What::LevelAsk => "循環寫好了，遊戲還沒重新載入；在遊戲裡輸入 /reload 就會套用",
                    _ => "沒辦法重新載入：遊戲沒有反應。人物要在遊戲裡、沒在戰鬥；插件更新後要完全重開魔獸",
                });
            }
            return Step::Wait;
        };
        if let Some(f) = n.found.filter(|f| *f > reloaded + LOADING) {
            // 剛找到時插件還在忙，等一下再送第二次
            if self.what == What::Apply && n.more && !self.again {
                if past(f) < FIND_EVERY {
                    return Step::Wait;
                }
                *self = Self { again: true, ..Self::new(self.what, n.at) };
                return Step::Wait;
            }
            return Step::Done(self.what.done().to_owned());
        }
        if past(reloaded) >= GIVE_UP {
            return Step::Fail("遊戲重新載入了，但是找不到色塊；請按「重新抓座標」");
        }
        if past(reloaded) >= LOADING && self.looked.is_none_or(|t| past(t) >= FIND_EVERY) {
            self.looked = Some(n.at);
            return Step::Find;
        }
        Step::Wait
    }
}

#[derive(Default)]
pub(crate) struct LayoutStd {
    job: Option<(Job, SystemTime)>,
    saved: Saved,
    file: Option<SystemTime>,
    looked: Option<Instant>,
    /// 等級同步要看的：上一個成功了沒、說了什麼
    pub result: Option<(bool, String)>,
}

impl LayoutStd {
    pub fn busy(&self) -> Option<What> {
        self.job.as_ref().map(|j| j.0.what)
    }

    pub fn saved(&self) -> &Saved {
        &self.saved
    }

    /// 插件存檔有更新才重讀
    fn refresh(&mut self, every: Duration) {
        if self.looked.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        self.looked = Some(Instant::now());
        let Some(p) = find_saved_variables() else { return };
        let time = p.metadata().and_then(|m| m.modified()).ok();
        if time != self.file {
            if let Ok(b) = std::fs::read(&p) {
                (self.saved, self.file) = (read(&String::from_utf8_lossy(&b)), time);
            }
        }
    }
}

impl ControllerApp {
    /// 現在不能做的原因
    pub(crate) fn layout_refuse(&self, w: What, fishing: bool) -> Option<&'static str> {
        if self.layout_std.busy().is_some() {
            Some("還在處理上一個，請等一下")
        } else if fishing {
            Some("正在釣魚，請先停止釣魚")
        } else if self.prof_runner.is_running() {
            Some("正在加工，請先停止加工")
        } else if w != What::Reload && self.vision.is_combat_running() {
            Some("請先停止戰鬥循環")
        } else {
            None
        }
    }

    /// 已經確認過、按鍵也連上了
    pub(crate) fn layout_begin(&mut self, w: What) -> String {
        self.layout_std.job = Some((Job::new(w, Instant::now()), SystemTime::now()));
        self.locate.calm();
        "正在處理，遊戲會重新載入，先不要動滑鼠鍵盤".to_owned()
    }

    /// 每一輪畫面迴圈呼叫；`watch`＝S31 正在看控制台
    pub(crate) fn tick_layout(&mut self, watch: bool) {
        let Some((job, asked)) = &self.layout_std.job else {
            if watch {
                self.layout_std.refresh(REREAD);
            }
            return;
        };
        let (fresh, asked) = (job.sent.is_some() && job.reloaded.is_none(), *asked);
        self.layout_std.refresh(if fresh { Duration::from_millis(400) } else { REREAD });
        let n = Now {
            at: Instant::now(),
            front: crate::safety_guards::is_wow_foreground_now(),
            fighting: self.vision.snapshot().decision.is_some_and(|d| d.node_combat) && self.vision.is_combat_running(),
            saved: self.layout_std.file.is_some_and(|t| t > asked),
            more: self.layout_std.saved.more,
            found: self.locate.found(),
        };
        let Some((job, _)) = &mut self.layout_std.job else { return };
        let what = job.what;
        let mut end = None;
        let step = job.step(&n);
        let ok = matches!(step, Step::Done(_));
        match step {
            Step::Wait => {}
            Step::Find => self.locate_quietly(),
            Step::Send(key) => {
                if let Some(j) = &mut self.layout_std.job {
                    j.1 = SystemTime::now();
                }
                if let Err(e) = self.transport.send_command(&json!({ "action": "tap", "key": key }), "標準介面") {
                    end = Some(format!("送出失敗：{e}"));
                }
            }
            Step::Done(m) => end = Some(m),
            Step::Fail(m) => end = Some(m.to_owned()),
        }
        if let Some(m) = end {
            self.layout_std.job = None;
            self.layout_std.result = Some((ok, m.clone()));
            self.locate.calm();
            self.push_log(format!("[介面] {m}（{what:?}）。"));
            self.panel_say(m);
        }
    }

    /// 截圖用
    pub(crate) fn snapshot_layout(&mut self) {
        self.layout_std.saved = Saved { source: Some("測試角色".to_owned()), fresh: true, before: vec![self.selected_profile.clone()], more: false };
        self.layout_std.looked = Some(Instant::now());
    }
}

#[cfg(test)]
pub(crate) fn sample(source: &str, before: &[&str]) -> Saved {
    Saved { source: Some(source.to_owned()), fresh: true, before: before.iter().map(|s| (*s).to_owned()).collect(), more: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T(Instant);

    impl T {
        fn now(&self, s: f32) -> Now {
            Now { at: self.0 + Duration::from_secs_f32(s), front: true, fighting: false, saved: false, more: false, found: None }
        }
        fn at(&self, s: f32) -> Option<Instant> {
            Some(self.0 + Duration::from_secs_f32(s))
        }
    }

    #[test]
    fn an_old_addon_gives_the_user_time_to_agree() {
        let t = T(Instant::now());
        for (w, key, early) in [(What::Level, "ctrl+shift+f4", false), (What::LevelAsk, "ctrl+shift+f11", true)] {
            let mut j = Job::new(w, t.0);
            assert_eq!(j.step(&t.now(0.0)), Step::Send(key));
            assert_eq!(j.step(&t.now(30.0)) == Step::Wait, early);
            assert!(matches!(j.step(&t.now(61.0)), Step::Fail(_)));
        }
    }

    #[test]
    fn sends_once_then_waits_for_the_game() {
        let t = T(Instant::now());
        let mut j = Job::new(What::Standard, t.0);
        assert_eq!(j.step(&Now { front: false, ..t.now(0.0) }), Step::Wait);
        assert_eq!(j.step(&Now { fighting: true, ..t.now(1.0) }), Step::Wait);
        assert_eq!(j.step(&t.now(2.0)), Step::Send("ctrl+shift+f8"));
        assert_eq!(j.step(&t.now(3.0)), Step::Wait);
        assert_eq!(j.step(&Now { saved: true, found: t.at(0.5), ..t.now(4.0) }), Step::Wait);
        assert_eq!(j.step(&Now { saved: true, found: t.at(0.5), ..t.now(5.0) }), Step::Wait, "還在讀取畫面");
        assert_eq!(j.step(&Now { saved: true, ..t.now(7.5) }), Step::Find);
        assert_eq!(j.step(&Now { saved: true, ..t.now(8.0) }), Step::Wait);
        assert_eq!(j.step(&Now { saved: true, ..t.now(10.1) }), Step::Find);
        assert!(matches!(j.step(&Now { saved: true, more: true, found: t.at(11.0), ..t.now(11.0) }), Step::Done(m) if m.contains("標準")));
    }

    #[test]
    fn applies_twice_when_addons_were_switched_on() {
        let t = T(Instant::now());
        let mut j = Job::new(What::Apply, t.0);
        assert_eq!(j.step(&t.now(0.0)), Step::Send("ctrl+shift+f9"));
        j.step(&Now { saved: true, ..t.now(1.0) });
        let on = |s| Now { saved: true, more: true, found: t.at(9.0), ..t.now(s) };
        assert_eq!(j.step(&on(9.1)), Step::Wait);
        assert_eq!(j.step(&on(12.0)), Step::Wait);
        assert_eq!(j.step(&t.now(12.1)), Step::Send("ctrl+shift+f9"));
        j.step(&Now { saved: true, ..t.now(13.0) });
        assert!(matches!(j.step(&Now { saved: true, more: true, found: t.at(20.0), ..t.now(20.0) }), Step::Done(_)), "最多兩次");
    }

    #[test]
    fn says_why_nothing_happened() {
        let t = T(Instant::now());
        let fail = |mut j: Job, n: Now| match j.step(&n) {
            Step::Fail(m) => m,
            s => panic!("{s:?}"),
        };
        assert!(fail(Job::new(What::Apply, t.0), Now { fighting: true, ..t.now(16.0) }).contains("戰鬥"));
        assert!(fail(Job::new(What::Apply, t.0), Now { front: false, ..t.now(16.0) }).contains("最前面"));
        let sent = Job { sent: Some(t.0), ..Job::new(What::Apply, t.0) };
        assert!(fail(sent, t.now(13.0)).contains("插件"));
        let gone = Job { sent: Some(t.0), reloaded: Some(t.0), ..Job::new(What::Reload, t.0) };
        assert!(fail(gone, t.now(80.0)).contains("重新抓座標"));
    }

    #[test]
    fn reads_what_the_addon_saved() {
        let lua = "ESP32AssistBlocksDB = {\n[\"standardLayout\"] = {\n[\"sourceChar\"] = \"測試角色 - 某地\",\n[\"format\"] = 2,\n[\"before\"] = {\n[\"別的角色 - 某地\"] = {\n[\"preset\"] = 1,\n},\n},\n[\"last\"] = {\n[\"what\"] = \"apply\",\n[\"more\"] = true,\n},\n},\n}\n";
        assert_eq!(read(lua), Saved { source: Some("測試角色".into()), fresh: true, before: vec!["別的角色".into()], more: true });
        assert_eq!(read(""), Saved::default());
    }

    #[test]
    fn keys_match_the_addon() {
        let lua = include_str!("../../wow-addon/ESP32AssistBlocks/ESP32AssistBlocks_LayoutSync.lua");
        for (name, w) in [("apply", What::Apply), ("standard", What::Standard), ("restore", What::Restore), ("reload", What::Reload), ("keys", What::Keys)] {
            assert!(lua.contains(&format!("{name} = \"{}\"", w.key().to_uppercase().replace('+', "-"))), "{name}");
        }
    }
}
