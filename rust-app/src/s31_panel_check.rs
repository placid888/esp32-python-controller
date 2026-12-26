//! S31 的「一鍵檢查」：開打前要對的九件事一次看完，有問題的寫出怎麼修，能直接修的按一下就修。
//!
//! 停在這一頁時每 3 秒自動重看一次。只讀檔案與畫面，不送按鍵、不改遊戲的設定。

use super::go::Ready;
use super::*;
use crate::safety_guards::{decode_frame_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const EVERY: Duration = Duration::from_secs(3);
/// 離開這麼久再回來，舊的結果就不要了
const OLD: Duration = Duration::from_secs(10);
/// 控制台要的韌體
const FIRMWARE: (u32, u32) = (5, 3);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Addon {
    /// 遊戲資料夾裡的版本
    installed: String,
    ours: String,
    /// 有幾個檔案不一樣
    differ: usize,
    /// 更新之後還沒重開魔獸
    stale: bool,
}

/// 在背景看到的
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Facts {
    wow: bool,
    front: bool,
    /// None＝電腦上找不到原始檔；Some(None)＝遊戲裡沒有裝
    addon: Option<Option<Addon>>,
    /// 色塊上寫的角色
    name: Option<String>,
    /// 技能回報那一排讀得到
    cast: bool,
    /// 綁到別處的技能鍵；None＝讀不到
    keys: Option<Vec<String>>,
}

/// 主控台自己知道的
struct Mine<'a> {
    profile: &'a str,
    need: Option<&'a str>,
    fighting: bool,
    ready: Ready,
    s31: bool,
    alive: bool,
    usb: bool,
    fw: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Good,
    Bad,
    /// 現在沒辦法看
    Skip,
}

#[derive(Clone, Debug, PartialEq)]
struct Check {
    name: &'static str,
    state: State,
    short: String,
    long: String,
    fix: Option<Act>,
}

fn version(s: &str) -> (u32, u32) {
    let mut n = s.split('.').map(|x| x.parse().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0))
}

fn judge(f: &Facts, m: &Mine) -> [Check; 9] {
    let good = |name, short: &str| Check { name, state: State::Good, short: short.to_owned(), long: format!("{name}：{short}"), fix: None };
    let bad = |name, short: &str, long: &str, fix| Check { name, state: State::Bad, short: short.to_owned(), long: long.to_owned(), fix };
    let skip = |name, short: &str| Check { name, state: State::Skip, short: short.to_owned(), long: String::new(), fix: None };
    let seen = f.wow && f.front;

    let wow = match (f.wow, f.front) {
        (false, _) => bad("魔獸", "還沒開", "魔獸還沒有開，先開遊戲、進到角色", None),
        (_, false) => bad("魔獸", "按一下叫到最前面", "魔獸不在最前面，按一下「魔獸」把它叫出來", Some(Act::Wow)),
        _ => good("魔獸", "開著，在最前面"),
    };
    let addon = match &f.addon {
        None => skip("插件", "電腦上找不到原始檔"),
        Some(None) => bad("插件", "遊戲裡沒有裝", "遊戲的 AddOns 資料夾裡沒有 ESP32AssistBlocks，要先在電腦上裝一次", None),
        Some(Some(a)) if a.differ > 0 && a.installed != a.ours => bad("插件", &format!("{}，按一下更新", a.installed), &format!("遊戲裡的插件是 {}，最新是 {}；按「插件」兩次更新", a.installed, a.ours), Some(Act::AddonSync)),
        Some(Some(a)) if a.differ > 0 => bad("插件", "按一下更新", &format!("有 {} 個插件檔案不是最新的；按「插件」兩次更新", a.differ), Some(Act::AddonSync)),
        Some(Some(a)) if a.stale => bad("插件", "要重開魔獸", "插件更新過了，要完全關掉魔獸再開才會生效", None),
        Some(Some(a)) => good("插件", &format!("{}，最新", a.ours)),
    };
    let strip = match (seen, &f.name) {
        (false, _) => skip("畫面色塊", "魔獸在前面才看得到"),
        (_, None) => bad("畫面色塊", "按一下重新抓", "看不到遊戲裡的色塊：人物要在遊戲裡、插件要勾選；按「畫面色塊」自動抓座標", Some(Act::Locate)),
        _ => good("畫面色塊", "看得到"),
    };
    let cast = match (seen && f.name.is_some(), f.cast) {
        (false, _) => skip("技能回報", "看得到色塊才知道"),
        (_, false) => bad("技能回報", "沒有回報", "看不到技能回報：插件要 5.4 以上，更新後要完全關掉魔獸再開", None),
        _ => good("技能回報", "有在回報"),
    };
    let who = match &f.name {
        None => skip("角色", "看得到色塊才知道"),
        Some(n) if n == m.profile => good("角色", n),
        Some(n) if m.fighting => bad("角色", "和設定檔不同", &format!("遊戲裡是「{n}」，設定檔是「{}」；先停止戰鬥循環再換", m.profile), None),
        Some(n) => bad("角色", "按一下換設定檔", &format!("遊戲裡是「{n}」，設定檔是「{}」；按「角色」換過去", m.profile), Some(Act::CharSync)),
    };
    let rota = match m.need {
        Some(n) => bad("職業循環", "按一下重新套用", &format!("{n}；按「職業循環」兩次重新套用"), Some(Act::Reapply)),
        None => good("職業循環", "已套用"),
    };
    let keys = match &f.keys {
        None => skip("鍵位", "讀不到遊戲的設定"),
        Some(k) if k.is_empty() => good("鍵位", "沒有發現衝突"),
        Some(k) if k.iter().all(|k| k.len() == 1 && k.as_bytes()[0].is_ascii_digit()) => bad("鍵位", &format!("{} 鍵綁錯，按一下修", k.join("、")), &format!("遊戲裡的 {} 鍵沒有對到同一格快捷列，會放錯技能；按「鍵位」兩次，把 1 到 0 都對回去", k.join("、")), Some(Act::Layout(crate::layout_std::What::Keys))),
        Some(k) => bad("鍵位", &format!("{} 鍵綁到別的", k.join("、")), &format!("遊戲裡的 {} 鍵不是同一格快捷列，可能會放錯技能；請到遊戲的「按鍵設定」看一下", k.join("、")), None),
    };
    let r = m.ready;
    let link = if !r.open {
        bad("按鍵連線", "按一下連線", "按鍵還沒有連線，按「按鍵連線」就會連", Some(Act::Connect))
    } else if r.dry {
        bad("按鍵連線", "模擬模式", "現在是模擬模式，不會真的送按鍵；要到電腦上換成實際送鍵", None)
    } else if !r.connected {
        bad("按鍵連線", "板子沒有回覆", "板子沒有回覆，請看一下它的電源與 Wi-Fi", None)
    } else {
        good("按鍵連線", "已連線")
    };
    let board = if !m.s31 {
        skip("S31", "現在用的是 S3 板子")
    } else if !m.alive {
        bad("S31", "沒有回應", "S31 沒有回應，請看一下電源與 Wi-Fi", None)
    } else if !m.usb {
        bad("S31", "USB 沒接到電腦", "按鍵是從 USB 送進電腦的，請把 S31 的 USB 線接到電腦", None)
    } else if r.side_mode {
        bad("S31", "按一下切遊戲模式", "S31 在副屏模式，不會送按鍵；按「S31」切到遊戲模式", Some(Act::GameMode))
    } else if version(m.fw) < FIRMWARE {
        bad("S31", "韌體要更新", &format!("S31 的韌體是 {}，要 {}.{} 以上", m.fw, FIRMWARE.0, FIRMWARE.1), None)
    } else {
        good("S31", &format!("遊戲模式，韌體 {}", m.fw))
    };
    [wow, addon, strip, cast, who, rota, keys, link, board]
}

/// 上面那一行：（文字, 要不要用黃字）
fn headline(all: &[Check]) -> (String, bool) {
    let bad: Vec<_> = all.iter().filter(|c| c.state == State::Bad).collect();
    match bad.first() {
        Some(c) if bad.len() > 1 => (format!("{} 項要處理。先看：{}", bad.len(), c.long), true),
        Some(c) => (c.long.clone(), true),
        None if all.iter().any(|c| c.state == State::Skip) => ("看得到的都正常；暗的那幾項現在還沒辦法看".to_owned(), false),
        None => ("都正常，可以開打了".to_owned(), false),
    }
}

/// 看不看得到要兩次確認的：插件更新、重新套用
fn page(all: &[Check], asked: impl Fn(Act) -> bool, fixing: bool, combat: &Cell) -> Vec<Cell> {
    let mut out: Vec<Cell> = all
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (col, row) = (i as i32 % 3, i as i32 / 3);
            match (c.state, c.fix) {
                (State::Bad, Some(a)) if asked(a) => cell(col, row, "再按一次確認", c.name, Look::Ask, a),
                (State::Bad, a) => cell(col, row, c.name, c.short.clone(), Look::Ask, a.unwrap_or(Act::Tell(i as u8))),
                (State::Good, _) => cell(col, row, c.name, format!("正常　{}", c.short), Look::Plain, Act::Tell(i as u8)),
                (State::Skip, _) => cell(col, row, c.name, c.short.clone(), Look::Off, Act::Tell(i as u8)),
            }
        })
        .collect();
    let n = all.iter().filter_map(|c| c.fix).filter(|a| fix::can(*a)).count();
    match fix::fix_cell(n, fixing, asked(Act::FixAll)) {
        Some(c) => out.extend([c, Cell { row: 3, col: 1, span: 1, ..combat.clone() }]),
        None => out.push(Cell { row: 3, ..combat.clone() }.wide(2)),
    }
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

// ============================================================ 在背景看

/// `.toc` 裡的版本
fn toc_version(dir: &Path) -> String {
    let text = std::fs::read(dir.join("ESP32AssistBlocks.toc")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("## Version:")).map(|v| v.trim().to_owned()).unwrap_or_else(|| "?".to_owned())
}

fn look_addon(src: &Path, game: Option<&Path>, wow_since: Option<SystemTime>) -> Option<Addon> {
    let game = game?;
    let toc = game.join("ESP32AssistBlocks.toc").metadata().and_then(|m| m.modified()).ok();
    Some(Addon {
        installed: toc_version(game),
        ours: toc_version(src),
        differ: crate::addon_sync::outdated(src, game),
        stale: toc.zip(wow_since).is_some_and(|(a, b)| a > b),
    })
}

/// 遊戲的按鍵設定檔：哪個鍵 → 做什麼
fn binds(text: &str) -> HashMap<String, String> {
    text.lines().filter_map(|l| l.trim().strip_prefix("bind ")?.split_once(' ')).map(|(k, c)| (k.to_owned(), c.to_owned())).collect()
}

/// 哪些技能鍵明確綁到別的地方。沒寫的是遊戲預設，不算
fn wrong_keys(bound: &HashMap<String, String>, slots: &[(u32, String)]) -> Vec<String> {
    let fits = |cmd: &str, n: u32| {
        // 動作條插件（Dominos 之類）用「CLICK 按鈕名稱第幾個:」
        let click = cmd.strip_prefix("CLICK ").and_then(|c| c.split(':').next());
        match click {
            Some(b) => b[b.trim_end_matches(|c: char| c.is_ascii_digit()).len()..].parse() == Ok(n),
            None => cmd == format!("ACTIONBUTTON{n}"),
        }
    };
    slots.iter().filter(|(n, k)| bound.get(k).is_some_and(|c| !fits(c, *n))).map(|(_, k)| k.clone()).collect()
}

/// 角色自己的按鍵設定；沒有就用整個帳號的
fn bindings_file(name: &str) -> Option<PathBuf> {
    let acct = crate::eab_sync::find_saved_variables()?.ancestors().nth(2)?.to_path_buf();
    let own = std::fs::read_dir(&acct).ok()?.flatten().map(|e| e.path().join(name).join("bindings-cache.wtf")).find(|p| !name.is_empty() && p.is_file());
    own.or_else(|| Some(acct.join("bindings-cache.wtf")).filter(|p| p.is_file()))
}

/// 設定檔不一定馬上寫，插件記的比較新就以它為準
fn bound_now(who: &str) -> Option<HashMap<String, String>> {
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    let text = |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let file = bindings_file(who);
    let mut all = file.as_deref().and_then(text).map(|t| binds(&t));
    if let Some(sv) = crate::eab_sync::find_saved_variables().filter(|sv| time(sv) >= file.as_deref().and_then(time)) {
        if let Some(own) = text(&sv).and_then(|t| crate::layout_std::key_state(&t, who)) {
            all.get_or_insert_default().extend(own);
        }
    }
    all
}

fn look(profile: &str, pos: Option<(i32, i32, u16)>, slots: &[(u32, String)]) -> Facts {
    let wow = crate::remote_input::wow_running();
    let front = wow && crate::safety_guards::is_wow_foreground_now();
    let row = |dy: i32| -> Option<Vec<_>> {
        let (x, y, tol) = pos.filter(|_| front)?;
        let px = crate::vision::capture_row_rgb(x, y + dy, IDENTITY_CELLS as i32 * IDENTITY_CELL_W).ok()?;
        Some((0..IDENTITY_CELLS).map(|i| px.get(i * IDENTITY_CELL_W as usize + IDENTITY_CELL_W as usize / 2).and_then(|c| quantize_rgb(*c, tol))).collect())
    };
    let name = row(0).and_then(|c| crate::safety_guards::decode_identity_cells(&c)).and_then(|id| crate::combat_settings::snapshot_from_identity(&id)).map(|s| s.player_name).filter(|n| !n.is_empty());
    let who = name.as_deref().unwrap_or(profile);
    Facts {
        wow,
        front,
        addon: crate::addon_sync::find_project_addon_dir().map(|src| look_addon(&src, crate::addon_sync::find_installed_addon_dir().as_deref(), crate::remote_input::wow_since())),
        cast: row(crate::cast_report::CAST_Y_OFFSET).is_some_and(|c| decode_frame_cells(&c, crate::cast_report::MAGIC).is_some()),
        keys: bound_now(who).map(|b| wrong_keys(&b, slots)),
        name,
    }
}

#[derive(Default)]
pub(super) struct Checker {
    facts: Option<(Facts, Instant)>,
    job: Option<Receiver<Facts>>,
    began: Option<Instant>,
}

impl ControllerApp {
    /// 停在檢查頁時定時重看；`on` 是現在有沒有在看這一頁。回傳有沒有新的結果
    pub(super) fn tick_check(&mut self, on: bool) -> bool {
        let c = &mut self.s31_panel.check;
        let mut new = false;
        if let Some(rx) = &c.job {
            match rx.try_recv() {
                Ok(f) => {
                    (c.facts, c.job, new) = (Some((f, c.began.unwrap_or_else(Instant::now))), None, true);
                }
                Err(mpsc::TryRecvError::Disconnected) => c.job = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if c.facts.as_ref().is_some_and(|f| f.1.elapsed() > OLD) {
            c.facts = None;
        }
        if !on || c.job.is_some() || c.facts.as_ref().is_some_and(|f| f.1.elapsed() < EVERY) {
            return new;
        }
        let pos = self.active_profile_summary().map(|s| s.identity_guard).map(|g| (g.x, g.y, g.tolerance));
        let slots: Vec<_> = self
            .effective_active_nodes()
            .iter()
            .filter_map(|(name, node)| {
                let n: u32 = name.strip_prefix("Skill_")?.parse().ok()?;
                let key = crate::decision::resolve_skill_command(name, node)?.1;
                Some((if n == 0 { 10 } else { n }, crate::game_bindings::to_wow_binding_key(&key)?))
            })
            .collect();
        let profile = self.selected_profile.clone();
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("s31-check".to_owned()).spawn(move || {
            let _ = tx.send(look(&profile, pos, &slots));
        });
        (self.s31_panel.check.job, self.s31_panel.check.began) = (Some(rx), Some(Instant::now()));
        new
    }

    fn checks(&self) -> Option<[Check; 9]> {
        let (f, _) = self.s31_panel.check.facts.as_ref()?;
        let board = self.s31_probe.state();
        Some(judge(f, &Mine {
            profile: &self.selected_profile,
            need: self.cl_need(),
            fighting: self.vision.is_combat_running(),
            ready: self.ready(),
            s31: self.board_s31,
            alive: board.alive(),
            usb: board.usb,
            fw: &board.fw,
        }))
    }

    /// （能自動修的, 還有問題的名稱, 什麼時候開始看的）
    pub(super) fn fixable(&self) -> (Vec<Act>, Vec<&'static str>, Option<Instant>) {
        let all = self.checks();
        let bad = || all.iter().flatten().filter(|c| c.state == State::Bad);
        (bad().filter_map(|c| c.fix).filter(|a| fix::can(*a)).collect(), bad().map(|c| c.name).collect(), self.s31_panel.check.facts.as_ref().map(|f| f.1))
    }

    pub(super) fn check_tell(&self, i: u8) -> Option<String> {
        self.checks().and_then(|c| c.get(usize::from(i)).map(|c| c.long.clone()))
    }

    pub(super) fn check_page(&self, combat: &Cell) -> ((String, bool), Vec<Cell>) {
        match self.checks() {
            Some(all) => (headline(&all), page(&all, |a| self.s31_panel.asked(a), self.s31_panel.fixer.on(), combat)),
            None => (("正在檢查…".to_owned(), false), page(&[], |_| false, self.s31_panel.fixer.on(), combat)),
        }
    }

    /// 截圖用
    pub(super) fn snapshot_check(&mut self) {
        let addon = Addon { installed: "5.0".into(), ours: "5.4".into(), differ: 7, stale: false };
        let f = Facts { wow: true, front: true, addon: Some(Some(addon)), name: Some(self.selected_profile.clone()), cast: false, keys: Some(vec!["0".into()]) };
        self.s31_panel.check.facts = Some((f, Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: Ready = Ready { open: true, connected: true, dry: false, side_mode: false };

    fn fine() -> Facts {
        Facts { wow: true, front: true, addon: Some(Some(Addon { installed: "5.4".into(), ours: "5.4".into(), differ: 0, stale: false })), name: Some("測試角色".into()), cast: true, keys: Some(vec![]) }
    }

    fn mine() -> Mine<'static> {
        Mine { profile: "測試角色", need: None, fighting: false, ready: READY, s31: true, alive: true, usb: true, fw: "5.3" }
    }

    fn bad(f: &Facts, m: &Mine) -> Vec<(&'static str, Option<Act>)> {
        judge(f, m).iter().filter(|c| c.state == State::Bad).map(|c| (c.name, c.fix)).collect()
    }

    #[test]
    fn all_good_means_ready() {
        let all = judge(&fine(), &mine());
        assert!(all.iter().all(|c| c.state == State::Good), "{all:?}");
        assert_eq!(headline(&all), ("都正常，可以開打了".into(), false));
    }

    #[test]
    fn each_problem_has_its_own_fix() {
        let one = |f: Facts, m: Mine, name, fix| assert_eq!(bad(&f, &m), [(name, fix)]);
        one(Facts { front: false, name: None, cast: false, ..fine() }, mine(), "魔獸", Some(Act::Wow));
        let addon = |installed: &str, differ, stale| Facts { addon: Some(Some(Addon { installed: installed.into(), ours: "5.4".into(), differ, stale })), ..fine() };
        one(addon("5.0", 6, false), mine(), "插件", Some(Act::AddonSync));
        one(addon("5.4", 1, false), mine(), "插件", Some(Act::AddonSync));
        one(addon("5.4", 0, true), mine(), "插件", None);
        one(Facts { cast: false, ..fine() }, mine(), "技能回報", None);
        one(Facts { name: None, cast: false, ..fine() }, mine(), "畫面色塊", Some(Act::Locate));
        one(Facts { name: Some("別人".into()), ..fine() }, mine(), "角色", Some(Act::CharSync));
        one(Facts { name: Some("別人".into()), ..fine() }, Mine { fighting: true, ..mine() }, "角色", None);
        one(fine(), Mine { need: Some("升到 10 級"), ..mine() }, "職業循環", Some(Act::Reapply));
        one(Facts { keys: Some(vec!["0".into()]), ..fine() }, mine(), "鍵位", Some(Act::Layout(crate::layout_std::What::Keys)));
        one(Facts { keys: Some(vec!["0".into(), "SHIFT-2".into()]), ..fine() }, mine(), "鍵位", None);
        one(fine(), Mine { ready: Ready::default(), ..mine() }, "按鍵連線", Some(Act::Connect));
        one(fine(), Mine { ready: Ready { side_mode: true, ..READY }, ..mine() }, "S31", Some(Act::GameMode));
        one(fine(), Mine { usb: false, ..mine() }, "S31", None);
        one(fine(), Mine { fw: "5.2", ..mine() }, "S31", None);
    }

    #[test]
    fn what_cannot_be_seen_is_not_called_a_problem() {
        let f = Facts { wow: false, front: false, name: None, cast: false, keys: None, ..fine() };
        assert_eq!(bad(&f, &mine()), [("魔獸", None)]);
        let all = judge(&f, &mine());
        let combat = cell(0, 0, "開始戰鬥循環", "", Look::Plain, Act::Combat);
        let some = judge(&Facts { keys: Some(vec!["0".into()]), ..fine() }, &mine());
        let cells = page(&some, |_| false, false, &combat);
        assert_eq!((cells.len(), cells[9].act, cells[10].act), (12, Some(Act::FixAll), Some(Act::Combat)));
        let cells = page(&all, |_| false, false, &combat);
        assert_eq!((cells.len(), cells[2].look, cells[9].span), (11, Look::Off, 2));
    }

    #[test]
    fn finds_keys_bound_elsewhere() {
        let slots: Vec<_> = [1, 2, 3, 4, 10].map(|n: u32| (n, (n % 10).to_string())).into();
        let text = "bindingmode 0\r\nbind 0 CLICK DominosActionButton22:HOTKEY\r\nbind 1 ACTIONBUTTON1\r\nbind 2 CLICK DominosActionButton2:HOTKEY\r\nbind 3 MULTIACTIONBAR1BUTTON3\r\nbind SHIFT-4 JUMP\r\n";
        assert_eq!(wrong_keys(&binds(text), &slots), ["3", "0"]);
        let mut b = binds(text);
        let lua = "ESP32AssistBlocksDB = {\n[\"keyState\"] = {\n[\"測試角色 - 某地\"] = {\n[\"0\"] = \"ACTIONBUTTON10\",\n[\"4\"] = \"\",\n},\n},\n}\n";
        b.extend(crate::layout_std::key_state(lua, "測試角色").unwrap());
        assert_eq!(wrong_keys(&b, &slots), ["3", "4"], "改好的不再說有問題；空的是真的沒綁");
        assert!(crate::layout_std::key_state(lua, "別人").is_none());
        assert!(wrong_keys(&HashMap::new(), &slots).is_empty(), "沒寫就是遊戲預設");
    }

    #[test]
    #[ignore = "看這台電腦現在的情形；只讀"]
    fn this_computer() {
        let slots: Vec<_> = (1..=10u32).map(|n| (n, (n % 10).to_string())).collect();
        println!("{:#?} {:?}", look("", Some((412, 166, 30)), &slots), crate::remote_input::wow_since());
    }
}
