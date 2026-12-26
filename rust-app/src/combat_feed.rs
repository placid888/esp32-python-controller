//! 追讀魔獸的戰鬥紀錄檔（`Logs\WoWCombatLog*.txt`），找出自己打得最痛的一下、倒下時是被誰打的。
//!
//! 只讀不寫。遊戲大約三分鐘才把紀錄寫進檔案一次，所以資料會晚到；`covers()` 說明讀到了什麼時候，
//! 還沒到的由畫面先寫「等遊戲寫出紀錄」，到了自動補上。只留最近一段時間，放在記憶體。

use crate::wow_combatlog::{damage_of, find_latest_combatlog_file, split_csv_fields};
use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

/// 留多久、最多幾筆
const KEEP: f64 = 1800.0;
const MOST: usize = 12_000;
/// 第一次只看檔尾這麼多；中途換檔時多看一點
const TAIL: u64 = 256 * 1024;
const TAIL_NEW: u64 = 4 * 1024 * 1024;
/// 倒下前這麼久受的傷害算進原因
const BEFORE: f64 = 20.0;
/// 同時有幾隻在打，只看最後這麼久
const TOGETHER: f64 = 10.0;
/// 紀錄這麼久沒動就當作遊戲沒在記
const IDLE: Duration = Duration::from_secs(900);
pub const MELEE: &str = "普通攻擊";

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// 自己打的；`pet`＝寵物打的
    Dealt { pet: bool },
    Taken { from: String, env: bool },
    Died,
}

#[derive(Clone, Debug, PartialEq)]
struct Event {
    at: f64,
    what: What,
    who: String,
    spell: String,
    amount: u64,
    crit: bool,
}

/// 打得最痛的一下
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Best {
    pub spell: String,
    pub amount: u64,
    pub crit: bool,
    pub pet: bool,
}

/// 倒下的經過
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Death {
    pub who: String,
    pub spell: String,
    /// 摔死、溺水這類，不是怪打的
    pub env: bool,
    /// 最後那段時間總共受了多少、從第一下到倒下幾秒
    pub total: u64,
    pub secs: f64,
    /// （誰, 哪一招, 傷害, 幾下），多的在前
    pub rows: Vec<(String, String, u64, u32)>,
    /// 同時有幾隻在打
    pub foes: usize,
    /// 打死人的那一招要唸，可以打斷
    pub cast: bool,
    /// 最痛的一下（誰的哪一招, 占滿血百分之幾）；不知道血量就是 None
    pub worst: Option<(String, u32)>,
}

#[derive(Default)]
struct Data {
    events: VecDeque<Event>,
    /// 讀到的最後一行是什麼時候
    through: f64,
    /// 怪唸過的招
    casts: HashSet<String>,
    hp: u64,
    rev: u64,
    /// 檔案最近一次變大
    wrote: Option<SystemTime>,
}

/// 西元日期換成從 1970 年起第幾天
fn day(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, m) = (y.div_euclid(400), (m + 9) % 12);
    let yoe = y - era * 400;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 + d - 1 - 719_468
}

/// 這台電腦的時間，秒；和紀錄檔裡的時間是同一種
pub fn now() -> f64 {
    let (y, mo, d, h, mi, s) = crate::class_logic::local_now();
    (day(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s) as f64
}

/// `12/25/2026 18:21:41.2188`；後面可能接時區，舊版沒有年份
fn stamp(s: &str) -> Option<f64> {
    let (date, time) = s.trim().split_once(' ')?;
    let mut n = date.split('/').map(|x| x.parse::<i64>().ok());
    let (m, d) = (n.next()??, n.next()??);
    let y = n.next().flatten().unwrap_or_else(|| crate::class_logic::local_now().0);
    let mut t = time.split(['+', '-']).next()?.split(':');
    let (h, mi, s): (f64, f64, f64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| (day(y, m, d) * 86_400) as f64 + h * 3600.0 + mi * 60.0 + s)
}

fn env_name(s: &str) -> Option<&'static str> {
    Some(match s.to_ascii_lowercase().as_str() {
        "falling" => "從高處摔下來",
        "drowning" => "溺水",
        "fatigue" => "游太遠或走出地圖，疲勞",
        "fire" => "站在火裡",
        "lava" => "站在岩漿裡",
        "slime" => "站在毒液裡",
        _ => return None,
    })
}

impl Data {
    fn line(&mut self, line: &str) {
        let Some((when, rest)) = line.trim_end().split_once("  ") else { return };
        let Some(at) = stamp(when) else { return };
        self.through = self.through.max(at);
        let ev = rest.split(',').next().unwrap_or_default();
        if !matches!(ev, "SWING_DAMAGE" | "SWING_DAMAGE_LANDED" | "SPELL_DAMAGE" | "SPELL_PERIODIC_DAMAGE" | "RANGE_DAMAGE" | "ENVIRONMENTAL_DAMAGE" | "UNIT_DIED" | "SPELL_CAST_START") {
            return;
        }
        let f = split_csv_fields(rest);
        if f.len() < 9 {
            return;
        }
        let flags = |i: usize| u32::from_str_radix(f[i].trim_start_matches("0x"), 16).unwrap_or(0);
        let (src, dst) = (flags(3), flags(7));
        let mine = |x: u32| x & 1 != 0;
        let me = |x: u32| mine(x) && x & 0x400 != 0;
        let push = |d: &mut Self, what, who: &str, spell: &str, amount, crit| {
            d.events.push_back(Event { at, what, who: who.to_owned(), spell: spell.to_owned(), amount, crit });
        };
        match ev {
            // 最後一欄 1＝假死
            "UNIT_DIED" if me(dst) && f.get(9).is_none_or(|x| x != "1") => push(self, What::Died, "", "", 0, false),
            "SPELL_CAST_START" if src & 0x10 == 0 && f.len() > 10 => {
                if self.casts.len() > 500 {
                    self.casts.clear();
                }
                self.casts.insert(f[10].clone());
            }
            "ENVIRONMENTAL_DAMAGE" if me(dst) => {
                let Some((i, name)) = f.iter().enumerate().skip(9).find_map(|(i, x)| Some((i, env_name(x)?))) else { return };
                // 種類後面可能先接一段角色狀態
                let n = i + if f.get(i + 1).is_some_and(|x| x.contains('-')) { 20 } else { 1 };
                let Some(amount) = f.get(n).and_then(|x| x.parse().ok()) else { return };
                push(self, What::Taken { from: String::new(), env: true }, "", name, amount, false);
            }
            // 這一筆和 SWING_DAMAGE 是同一下，只拿自己的血量
            "SWING_DAMAGE_LANDED" if me(dst) => self.blood(&f, 9),
            "SWING_DAMAGE" | "SPELL_DAMAGE" | "SPELL_PERIODIC_DAMAGE" | "RANGE_DAMAGE" => {
                let start = if ev == "SWING_DAMAGE" { 9 } else { 12 };
                let Some((amount, crit)) = damage_of(&f, start) else { return };
                let spell = if start == 9 { MELEE } else { f[10].as_str() };
                if me(dst) {
                    self.blood(&f, start);
                    push(self, What::Taken { from: f[1].clone(), env: false }, &f[2], spell, amount as u64, crit);
                } else if mine(src) && dst & 0x10 == 0 {
                    push(self, What::Dealt { pet: !me(src) }, &f[6], spell, amount as u64, crit);
                }
            }
            _ => {}
        }
    }

    /// 角色狀態是自己的才記滿血是多少
    fn blood(&mut self, f: &[String], start: usize) {
        if f.get(start) == f.get(5) {
            if let Some(hp) = f.get(start + 3).and_then(|x| x.parse().ok()).filter(|x| *x > 0) {
                self.hp = hp;
            }
        }
    }

    fn trim(&mut self) {
        while self.events.len() > MOST || self.events.front().is_some_and(|e| e.at < self.through - KEEP) {
            self.events.pop_front();
        }
    }

    fn best(&self, from: f64, to: f64) -> Option<Best> {
        let hits = self.events.iter().filter(|e| (from..=to).contains(&e.at) && e.amount > 0);
        let mut best = None::<Best>;
        for e in hits {
            let What::Dealt { pet } = e.what else { continue };
            if best.as_ref().is_none_or(|b| e.amount > b.amount) {
                best = Some(Best { spell: e.spell.clone(), amount: e.amount, crit: e.crit, pet });
            }
        }
        best
    }

    /// 這段時間裡最後一次倒下
    fn death(&self, from: f64, to: f64) -> Option<Death> {
        let died = self.events.iter().rev().find(|e| e.what == What::Died && (from..=to).contains(&e.at))?.at;
        // 紀錄的先後不一定準，多看半秒；前一次倒下之前的不算
        let again = self.events.iter().rev().find(|e| e.what == What::Died && e.at < died).map_or(0.0, |e| e.at + 0.5);
        let hits: Vec<_> = self.events.iter().filter(|e| e.at >= (died - BEFORE).max(again) && e.at <= died + 0.5 && matches!(e.what, What::Taken { .. })).collect();
        let last = hits.last()?;
        let mut d = Death { who: last.who.clone(), spell: last.spell.clone(), env: matches!(last.what, What::Taken { env: true, .. }), secs: (died - hits[0].at).max(0.0), ..Default::default() };
        let mut foes = HashSet::new();
        for e in &hits {
            d.total += e.amount;
            match d.rows.iter_mut().find(|r| r.0 == e.who && r.1 == e.spell) {
                Some(r) => (r.2, r.3) = (r.2 + e.amount, r.3 + 1),
                None => d.rows.push((e.who.clone(), e.spell.clone(), e.amount, 1)),
            }
            match &e.what {
                What::Taken { from, env: false } if e.at >= died - TOGETHER => foes.insert(from),
                _ => false,
            };
        }
        d.rows.sort_by_key(|r| std::cmp::Reverse(r.2));
        d.foes = foes.len();
        d.cast = !d.env && d.spell != MELEE && self.casts.contains(&d.spell);
        d.worst = hits.iter().max_by_key(|e| e.amount).filter(|_| self.hp > 0).map(|e| (label(&e.who, &e.spell), (e.amount * 100 / self.hp).min(999) as u32));
        Some(d)
    }
}

/// 「狼的撕咬」；普通攻擊與摔傷沒有人名時只寫一邊
pub fn label(who: &str, spell: &str) -> String {
    if who.is_empty() || who == "nil" { spell.to_owned() } else { format!("{who}的{spell}") }
}

/// 畫面用的一份；背景執行緒跟著它一起結束
#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Data>>);

impl Feed {
    pub fn start() -> Self {
        let me = Self::default();
        let data = Arc::downgrade(&me.0);
        let _ = std::thread::Builder::new().name("combat-feed".to_owned()).spawn(move || follow(&data));
        me
    }

    #[cfg(test)]
    pub fn of(text: &str) -> Self {
        let mut d = Data { rev: 1, wrote: Some(SystemTime::now()), ..Default::default() };
        text.lines().for_each(|l| d.line(l));
        Self(Arc::new(Mutex::new(d)))
    }

    fn with<T: Default>(&self, f: impl FnOnce(&Data) -> T) -> T {
        self.0.lock().map(|d| f(&d)).unwrap_or_default()
    }

    /// 每次讀到新東西就加一
    pub fn rev(&self) -> u64 {
        self.with(|d| d.rev)
    }

    /// 這個時間以前的都讀到了
    pub fn covers(&self, at: f64) -> bool {
        self.with(|d| d.through >= at)
    }

    /// 遊戲有在記；等一下會有資料
    pub fn alive(&self) -> bool {
        self.with(|d| d.wrote.is_some_and(|t| t.elapsed().unwrap_or_default() < IDLE))
    }

    pub fn best(&self, from: f64, to: f64) -> Option<Best> {
        self.with(|d| d.best(from, to))
    }

    pub fn death(&self, from: f64, to: f64) -> Option<Death> {
        self.with(|d| d.death(from, to))
    }

    /// 最近一次倒下：多久以前（秒）
    pub fn last_death(&self) -> Option<(f64, Death)> {
        self.with(|d| {
            let at = d.events.iter().rev().find(|e| e.what == What::Died)?.at;
            Some((at, d.death(at, at)?))
        })
    }
}

/// 沒寫完的最後一行留到下次
fn lines(d: &mut Data, rest: &mut Vec<u8>, new: &[u8]) {
    rest.extend_from_slice(new);
    let Some(end) = rest.iter().rposition(|b| *b == b'\n') else { return };
    let whole: Vec<u8> = rest.drain(..=end).collect();
    String::from_utf8_lossy(&whole).lines().for_each(|l| d.line(l));
    d.trim();
}

fn follow(data: &Weak<Mutex<Data>>) {
    let mut file: Option<(PathBuf, u64)> = None;
    let mut looked = None::<Instant>;
    let mut rest = Vec::new();
    loop {
        if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            looked = Some(Instant::now());
            if let Some(p) = find_latest_combatlog_file().filter(|p| file.as_ref().is_none_or(|f| f.0 != *p)) {
                let len = std::fs::metadata(&p).map_or(0, |m| m.len());
                let from = len.saturating_sub(if file.is_none() { TAIL } else { TAIL_NEW });
                // 從中間切進去的第一行多半不完整，格式不對會自己跳過
                (file, rest) = (Some((p, from)), Vec::new());
            }
        }
        if let Some((path, at)) = &mut file {
            if let Ok(mut f) = std::fs::File::open(&*path) {
                let meta = f.metadata().ok();
                let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
                if len < *at {
                    (*at, rest) = (0, Vec::new());
                }
                let mut new = Vec::new();
                if len > *at && f.seek(SeekFrom::Start(*at)).is_ok() && f.take(len - *at).read_to_end(&mut new).is_ok() {
                    *at += new.len() as u64;
                    let Some(d) = data.upgrade() else { return };
                    if let Ok(mut d) = d.lock() {
                        lines(&mut d, &mut rest, &new);
                        d.rev += 1;
                        d.wrote = meta.and_then(|m| m.modified().ok());
                    };
                }
            }
        }
        if data.strong_count() == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ME: &str = r#"Player-1-AA,"測試角色",0x511,0x80000000"#;

    /// 一筆傷害，帶角色狀態；`info` 是狀態是誰的，`hp` 是滿血
    fn hurt(t: &str, ev: &str, src: &str, dst: &str, spell: &str, info: &str, hp: u32, amount: u32, crit: bool) -> String {
        let spell = if ev.starts_with("SWING") { String::new() } else { format!("99,\"{spell}\",0x1,") };
        let tail = if ev.starts_with("SWING") { "" } else { ",ST" };
        format!("12/25/2026 {t}  {ev},{src},{dst},{spell}{info},0000000000000000,50,{hp},{},{amount},{},-1,1,0,0,0,{},nil,nil{tail}\n", vec!["0"; 15].join(","), amount + 7, if crit { "1" } else { "nil" })
    }

    fn mob(n: u32) -> String {
        format!(r#"Creature-0-{n},"測試狼",0x10a48,0x80000000"#)
    }

    fn died(t: &str, fake: u8) -> String {
        format!("12/25/2026 {t}  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,{ME},{fake}\n")
    }

    /// 兩隻狼打死人；給別的檔案的測試用
    pub fn story() -> (String, f64) {
        let (a, b) = (mob(1), mob(2));
        let text = [
            hurt("18:00:01.5", "SPELL_DAMAGE", ME, &a, "剔骨", "Creature-0-1", 90, 59, true),
            hurt("18:00:02.5", "SWING_DAMAGE", ME, &a, "", "Player-1-AA", 100, 20, false),
            hurt("18:00:03.0", "SWING_DAMAGE", &a, ME, "", "Creature-0-1", 90, 10, false),
            hurt("18:00:03.0", "SWING_DAMAGE_LANDED", &a, ME, "", "Player-1-AA", 100, 10, false),
            hurt("18:00:04.0", "SWING_DAMAGE", &b, ME, "", "Creature-0-2", 90, 12, false),
            hurt("18:00:05.0", "SPELL_DAMAGE", &b, ME, "撕咬", "Player-1-AA", 100, 45, true),
            died("18:00:05.1", 0),
        ];
        (text.concat(), stamp("12/25/2026 18:00:00").unwrap())
    }

    #[test]
    fn reads_the_clock() {
        assert_eq!(day(1970, 1, 1), 0);
        assert_eq!(day(2026, 12, 25), 20_812);
        assert_eq!(stamp("12/26/2026 00:00:01.5").unwrap() - stamp("12/25/2026 23:59:59.5-08:00").unwrap(), 2.0);
        assert!(stamp("隨便 18:00:00").is_none());
        assert!((now() - 1.7e9).abs() < 1e9);
    }

    #[test]
    fn finds_the_hardest_hit() {
        let (text, t) = story();
        let f = Feed::of(&text);
        assert_eq!(f.best(t, t + 9.0), Some(Best { spell: "剔骨".into(), amount: 59, crit: true, pet: false }));
        assert_eq!(f.best(t + 2.0, t + 9.0).unwrap().spell, MELEE);
        assert_eq!(f.best(t + 100.0, t + 200.0), None);
        assert!(f.covers(t + 5.0) && !f.covers(t + 6.0) && f.alive());
        // 寵物也算，別人的不算
        let pet = r#"Pet-0-1,"測試寵物",0x1111,0x80000000"#;
        let other = r#"Player-1-BB,"別人",0x548,0x80000000"#;
        let f = Feed::of(&(hurt("18:00:01.5", "SPELL_DAMAGE", pet, &mob(1), "爪擊", "Creature-0-1", 9, 7, false) + &hurt("18:00:01.6", "SPELL_DAMAGE", other, &mob(1), "火球術", "Creature-0-1", 9, 700, false)));
        assert_eq!(f.best(t, t + 9.0), Some(Best { spell: "爪擊".into(), amount: 7, crit: false, pet: true }));
    }

    #[test]
    fn says_what_killed_you() {
        let (text, t) = story();
        let d = Feed::of(&text).death(t, t + 9.0).unwrap();
        assert_eq!((d.who.as_str(), d.spell.as_str(), d.total, d.foes, d.cast, d.env), ("測試狼", "撕咬", 67, 2, false, false));
        assert_eq!(d.rows, [("測試狼".into(), "撕咬".into(), 45, 1), ("測試狼".into(), MELEE.into(), 22, 2)]);
        assert_eq!(d.worst, Some(("測試狼的撕咬".into(), 45)));
        let cast = format!("12/25/2026 18:00:04.0  SPELL_CAST_START,{},0000000000000000,nil,0x80000000,0x80000000,99,\"撕咬\",0x1\n", mob(2));
        assert!(Feed::of(&(cast + &text)).last_death().unwrap().1.cast);
        // 假死、別人死都不算
        assert_eq!(Feed::of(&died("18:00:05.1", 1)).last_death(), None);
        assert_eq!(Feed::of(&died("18:00:05.1", 0).replace("0x511", "0x548")).last_death(), None);
    }

    #[test]
    fn falling_counts_whatever_the_order_of_fields() {
        let info = format!("Player-1-AA,0000000000000000,0,100,{}", vec!["0"; 15].join(","));
        for body in [format!("{info},Falling,80,80,-1,1,0,0,0,nil,nil,nil"), format!("Falling,{info},80,80,-1,1,0,0,0,nil,nil,nil"), "Falling,80,0,1,0,0,0,nil,nil,nil".to_owned()] {
            let text = format!("12/25/2026 18:00:05.0  ENVIRONMENTAL_DAMAGE,0000000000000000,nil,0x80000000,0x80000000,{ME},{body}\n") + &died("18:00:05.1", 0);
            let d = Feed::of(&text).last_death().unwrap().1;
            assert_eq!((d.env, d.total, d.foes, d.spell.as_str()), (true, 80, 0, "從高處摔下來"), "{body}");
        }
    }

    #[test]
    fn waits_for_the_rest_of_a_line() {
        let (text, t) = story();
        let (mut d, mut rest) = (Data::default(), Vec::new());
        // 中文字也可能被切一半
        for part in text.as_bytes().chunks(37) {
            lines(&mut d, &mut rest, part);
        }
        assert_eq!(d.events, Feed::of(&text).with(|x| x.events.clone()));
        assert_eq!(d.best(t, t + 9.0).unwrap().amount, 59);
        d.line("12/25/2026 19:00:00.0  ZONE_CHANGE,1");
        d.trim();
        assert!(d.events.is_empty(), "太舊的丟掉");
    }

    /// 手動：看真的紀錄讀出什麼
    #[test]
    #[ignore = "要有魔獸的戰鬥紀錄"]
    fn real_log() {
        let p = find_latest_combatlog_file().unwrap();
        for f in std::fs::read_dir(p.parent().unwrap()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("WoWCombatLog")) {
            let mut d = Data::default();
            let t = Instant::now();
            String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).lines().for_each(|l| d.line(l));
            let taken = d.events.iter().filter(|e| matches!(e.what, What::Taken { .. })).count();
            println!("{:?} {} 筆（被打 {taken}），{:?}，滿血 {}，怪會唸的 {} 種", f.file_name(), d.events.len(), t.elapsed(), d.hp, d.casts.len());
            println!("  最痛 {:?}\n  倒下 {:?}", d.best(0.0, f64::MAX), d.death(0.0, f64::MAX));
        }
    }
}
