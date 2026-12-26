//! 「新手教學」：一次只教一件事，學會了再教下一個；後半段教自己快捷列上的每一招。
//! 「自己按按看」：戰鬥循環先不按，S31 寫出現在該按哪一鍵，由使用者自己按。
//!
//! 該按哪一鍵和自動送鍵看的是同一組燈、同一個施放順序；有沒有放出來看插件的回報（`cast_report.rs`）。

use super::report::ReportTop;
use super::*;
use crate::decision::normalize_skill_priority;
use crate::s31_hits::Hit;
use crate::safety_guards::HeartbeatState;
use crate::skill_book::{key_of, node_of, Skill};
use crate::vision::VisionSnapshot;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// 自己放出來這麼多次就算學會
const ENOUGH: u32 = 5;
/// 燈剛熄就按到的，還是算按對
const LATE: Duration = Duration::from_millis(1500);
/// 名單一頁幾課
const EACH: usize = 9;

/// 做過就知道的事
#[derive(Clone, Copy, PartialEq)]
enum Did {
    Fight,
    Quest,
    Spec,
}

struct Basic {
    /// 存在偏好裡的代號，不要改
    id: &'static str,
    /// 七個字以內才放得下
    name: &'static str,
    text: &'static str,
    test: &'static str,
    did: Option<Did>,
}

const fn it(id: &'static str, name: &'static str, text: &'static str, test: &'static str, did: Option<Did>) -> Basic {
    Basic { id, name, text, test, did }
}

const BASICS: [Basic; 13] = [
    it("target", "選一個敵人", "要先選敵人，技能才知道打誰。按 Tab 會選前面的敵人，用滑鼠點牠也可以。\n名字紅色的會主動打你；黃色的你不打牠，牠就不理你。", "走到怪附近，按一次 Tab", None),
    it("health", "看自己的血", "綠色長條是你的血，扣光就會倒下。\n血剩一半就要小心：喝藥水、按保命的技能，或先跑開。", "找到畫面上自己的綠色長條", None),
    it("one", "一次打一隻", "怪站得很近時，打一隻，旁邊的也會一起來打你。\n先挑站最外面、落單的那一隻，打完再找下一隻。", "找一隻落單的怪，把牠打倒", Some(Did::Fight)),
    it("rest", "打完先補血", "打完先看血，沒滿就坐下來吃東西，不用急著打下一隻。\n食物在背包裡，按右鍵就會吃。走動或打架會中斷，要重新吃。", "站在沒有怪的地方，吃一次東西", None),
    it("loot", "撿怪身上的東西", "怪倒下後如果身上發亮，就是有東西可以撿，對牠按右鍵。\n不想每次自己點，可以打開「其他」→「拾取與加工」的「戰後自動拾取」。", "撿一次東西", None),
    it("quest", "接任務、交任務", "頭上有驚嘆號的人有任務給你；有問號的，是可以交任務了。\n跟著任務走，升級最輕鬆。在遊戲裡點任務，S31 會寫出怎麼做。", "接一個任務", Some(Did::Quest)),
    it("map", "看地圖找路", "按 M 打開地圖，看得到自己在哪裡，和任務要去的地方。\n再按一次 M 就會關掉。", "打開地圖，找到自己", None),
    it("bag", "清背包", "背包滿了就撿不到東西。找商人說話，把用不到的東西賣掉。\n名字是灰色的東西沒有別的用處，可以放心賣。", "賣掉一個灰色的東西", None),
    it("repair", "修裝備", "打架和倒下都會讓裝備變舊，壞掉就等於沒有穿。\n有些商人可以修裝備，在他的視窗裡找修理的按鈕。快壞時 S31 會提醒你。", "找到一個可以修裝備的商人", None),
    it("fall", "倒下了怎麼辦", "按「釋放靈魂」，會變成靈魂回到附近的墓地，再跑回身體旁邊就能復活。\n身體旁邊怪很多時，先站遠一點再復活。S31 的「倒下原因」會寫下次怎麼避開。", "先知道就好，不用真的倒下", None),
    it("stone", "用爐石回家", "背包裡的「爐石」可以直接回到旅店，用過要等一陣子才能再用。\n跟旅店老闆說話，可以把那裡設成家。", "把最近的旅店設成家", None),
    it("new", "學到新技能", "升級有時會學到新技能，S31 會告訴你學到什麼。\n按「等級同步」，新技能就會放上快捷列、加進戰鬥循環。", "升級後按一次「等級同步」", None),
    it("spec", "選專精", "10 級可以選專精，決定你怎麼打。\n不知道選哪個，先看 S31 的「專精與天賦」，有寫每一種差在哪。選錯了之後可以換。", "選好一個專精", Some(Did::Spec)),
];

struct Lesson {
    id: String,
    name: String,
    /// 自己寫的部分，也拿來唸
    say: String,
    /// 遊戲給的說明，只顯示
    more: String,
    line: String,
    /// 看起來已經會了
    did: Option<Did>,
}

/// 這一招什麼時候按
fn when(s: &Skill) -> &'static str {
    match (Hit::of(&s.name), s.cooldown_ms) {
        (Hit::Finish, _) => "終結技：先用別的招把點數攢起來，或等敵人快倒了再按，會特別痛。",
        (Hit::Big, 60_000..) => "大招：很久才能按一次，留給難打的怪，一開打就按。",
        (Hit::Big, _) => "主力招：傷害高，亮了就先按它。",
        (_, 60_000..) => "要等很久才能再按一次。先看下面寫什麼用處，留到真正需要的時候。",
        (_, 5_000..) => "按過要等一下才會好；好了、用得上就按。",
        _ => "隨時都可以按。別的招都還沒好的時候，就按它。",
    }
}

fn lessons(skills: &BTreeMap<u8, Skill>) -> Vec<Lesson> {
    let mut out: Vec<Lesson> = BASICS
        .iter()
        .enumerate()
        .map(|(i, b)| Lesson { id: b.id.into(), name: b.name.into(), say: format!("{}\n試試看：{}。", b.text, b.test), more: String::new(), line: format!("基本功　第 {} / {} 課", i + 1, BASICS.len()), did: b.did })
        .collect();
    for (slot, s) in skills {
        let id = format!("s{}", s.id);
        // 同一招放兩格只教一次
        if out.iter().any(|l| l.id == id) {
            continue;
        }
        let say = format!("{}\n試試看：按「自己按按看」，自己放 {ENOUGH} 次就算學會。", when(s));
        out.push(Lesson { id, name: s.name.clone(), say, more: s.text.clone(), line: format!("你的技能　{}", s.line(*slot)), did: None });
    }
    out
}

/// 從第 `from` 課的下一課起，第一個還沒學的；全部學過就是 None
fn next(all: &[Lesson], learned: &[String], from: usize) -> Option<usize> {
    (from + 1..all.len()).chain(0..=from.min(all.len() - 1)).find(|i| !learned.contains(&all[*i].id))
}

fn at(all: &[Lesson], learned: &[String], now: Option<&str>) -> usize {
    now.and_then(|id| all.iter().position(|l| l.id == id)).or_else(|| next(all, learned, all.len() - 1)).unwrap_or(0)
}

/// （上面的大字與說明, 按鈕）
fn page(all: &[Lesson], learned: &[String], now: Option<&str>, did: impl Fn(Did) -> bool) -> (ReportTop, Vec<Cell>) {
    let i = at(all, learned, now);
    let l = &all[i];
    let known = learned.contains(&l.id);
    let left = all.iter().filter(|l| !learned.contains(&l.id)).count();
    let state = match () {
        _ if left == 0 => "全部學會了",
        _ if known => "學會了",
        _ if l.did.is_some_and(did) => "你已經做到了",
        _ => "",
    };
    let line = if state.is_empty() { l.line.clone() } else { format!("{state}　{}", l.line) };
    let mut tips = vec![l.say.clone()];
    tips.extend((!l.more.is_empty()).then(|| format!("遊戲的說明：{}", l.more)));
    let cells = vec![
        cell(0, 2, "上一課", all[(i + all.len() - 1) % all.len()].name.clone(), Look::Plain, Act::Next("lesson_back")),
        cell(1, 2, "唸給我聽", "用說的唸一遍", Look::Plain, Act::Next("lesson_say")),
        cell(2, 2, "全部課程", format!("學會 {} / {}", all.len() - left, all.len()), Look::Plain, Act::Tab(LESSONS)),
        if known {
            cell(0, 3, "下一課", all[(i + 1) % all.len()].name.clone(), Look::Plain, Act::Next("lesson_next"))
        } else {
            cell(0, 3, "學會了", "教我下一個", Look::On, Act::Next("lesson_ok"))
        },
        cell(1, 3, "自己按按看", "S31 告訴你按哪一鍵", Look::Plain, Act::Tab(DRILL)),
        cell(2, 3, "返回", "", Look::Plain, Act::Back),
    ];
    (ReportTop { head: l.name.clone(), line, tips, ..Default::default() }, cells)
}

fn list(all: &[Lesson], learned: &[String], page: usize) -> Vec<Cell> {
    let pages = all.len().div_ceil(EACH);
    let page = page % pages;
    let mut out: Vec<Cell> = all
        .iter()
        .enumerate()
        .skip(page * EACH)
        .take(EACH)
        .map(|(n, l)| {
            let at = (n % EACH) as i32;
            let c = cell(at % 3, at / 3, l.name.clone(), "", Look::Plain, Act::Lesson(n as u16));
            if learned.contains(&l.id) {
                Cell { value: "學會了，再看一次".into(), ..c }.icon(paint::DONE, Tone::Good)
            } else {
                Cell { value: if n < BASICS.len() { "基本功" } else { "你的技能" }.into(), ..c }
            }
        })
        .collect();
    if pages > 1 {
        out.push(cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", page + 1), Look::Plain, Act::Next("lessons")));
    }
    out.push(cell(2, 3, "返回", "", Look::Plain, Act::Back));
    out
}

/// 現在該做什麼
#[derive(Debug, PartialEq)]
enum Want {
    Key(String),
    Lost,
    Target,
    Casting,
    Wait,
}

/// 和自動送鍵一樣：照施放順序，第一個亮著的
fn want(s: &VisionSnapshot, order: &[String]) -> Want {
    if matches!(s.safety.heartbeat_state, HeartbeatState::Lost | HeartbeatState::Waiting) {
        return Want::Lost;
    }
    let lit = |n: &str| s.node_states.iter().find(|x| x.name == n).map(|x| x.matched);
    if lit("Node_Target") == Some(false) {
        return Want::Target;
    }
    if s.cast.casting {
        return Want::Casting;
    }
    order.iter().find(|n| n.starts_with("Skill_") && lit(n) == Some(true)).map_or(Want::Wait, |n| Want::Key(n.clone()))
}

/// Skill_S1 → Shift+1
fn key_text(node: &str) -> String {
    let k = node.trim_start_matches("Skill_").replace('S', "Shift+");
    if k.len() > 1 { k } else { format!("{k} 鍵") }
}

/// 自己按的這一輪
#[derive(Default)]
pub(super) struct Drill {
    on: bool,
    looked: Option<Instant>,
    seen: BTreeMap<String, Instant>,
    /// 各技能格最近一次該按是什麼時候
    due: HashMap<String, Instant>,
    good: u32,
    other: u32,
    /// 新的在前
    recent: VecDeque<String>,
    /// 技能編號 → 自己放出來幾次
    times: HashMap<u32, u32>,
}

impl Drill {
    fn stop(&mut self, seen: &BTreeMap<String, Instant>) {
        self.on = false;
        if self.seen != *seen {
            self.seen = seen.clone();
        }
    }

    /// 回傳這次新放出來的技能格
    fn step(&mut self, done: &BTreeMap<String, Instant>, want: &Want, now: Instant) -> Vec<String> {
        if !std::mem::replace(&mut self.on, true) {
            (self.good, self.other) = (0, 0);
            self.recent.clear();
            self.due.clear();
        }
        let new: Vec<String> = done.iter().filter(|(n, t)| self.seen.get(*n) != Some(t)).map(|(n, _)| n.clone()).collect();
        for n in &new {
            let ok = self.due.get(n).is_some_and(|t| now.saturating_duration_since(*t) <= LATE);
            *(if ok { &mut self.good } else { &mut self.other }) += 1;
            self.recent.push_front(n.clone());
        }
        self.recent.truncate(5);
        if !new.is_empty() {
            self.seen = done.clone();
        }
        if let Want::Key(n) = want {
            self.due.insert(n.clone(), now);
        }
        new
    }
}

impl ControllerApp {
    fn lessons(&self) -> Vec<Lesson> {
        lessons(&self.spells_of().1)
    }

    fn drill_want(&self, s: &VisionSnapshot) -> Want {
        let Some(sum) = self.active_profile_summary() else { return Want::Wait };
        let aoe = self.vision.is_aoe_active() && !sum.aoe_mode.skill_priority.is_empty();
        // 群怪名單只用名單裡的；單體會補齊沒寫到的
        let order = if aoe { sum.aoe_mode.skill_priority } else { normalize_skill_priority(&sum.skill_priority) };
        want(s, &order)
    }

    /// 看使用者自己放了哪些招
    pub(super) fn tick_drill(&mut self) {
        let now = Instant::now();
        if self.s31_panel.drill.looked.is_some_and(|t| now.duration_since(t) < Duration::from_millis(100)) {
            return;
        }
        self.s31_panel.drill.looked = Some(now);
        if !self.vision.is_combat_running() {
            self.s31_panel.drill.stop(&BTreeMap::new());
            return;
        }
        let snap = self.vision.snapshot();
        if !self.vision.is_paused() {
            self.s31_panel.drill.stop(&snap.cast.done);
            return;
        }
        let want = self.drill_want(&snap);
        let new = self.s31_panel.drill.step(&snap.cast.done, &want, now);
        if new.is_empty() {
            return;
        }
        for (slot, s) in self.spells_of().1 {
            if !new.contains(&node_of(slot)) {
                continue;
            }
            let n = self.s31_panel.drill.times.entry(s.id).or_insert(0);
            *n += 1;
            let id = format!("s{}", s.id);
            if *n >= ENOUGH && !self.s31_more.learned.contains(&id) {
                self.s31_more.learned.push(id);
                self.save_ui_prefs();
                let said = format!("「{}」學會了", s.name);
                self.push_log(format!("[新手教學] {said}"));
                self.say(Say::Goal, &said);
                self.s31_panel.msg = Some((said, now));
            }
        }
    }

    /// 課程頁、名單頁
    pub(super) fn learn_pages(&self) -> ((ReportTop, Vec<Cell>), Vec<Cell>) {
        let all = self.lessons();
        let learned = &self.s31_more.learned;
        let did = |d| match d {
            Did::Fight => self.fight.log.count > 0 || !self.s31_panel.book.days(&self.record_name()).is_empty(),
            Did::Quest => !self.quest_guide.tracked(1).is_empty(),
            Did::Spec => self.quest_guide.reminders.status().is_some_and(|s| s.level >= 10 && !s.no_spec),
        };
        (page(&all, learned, self.s31_panel.lesson.as_deref(), did), list(&all, learned, self.s31_panel.lessons_at))
    }

    pub(super) fn lesson_pick(&mut self, n: usize) {
        self.s31_panel.lesson = self.lessons().get(n).map(|l| l.id.clone());
    }

    /// 課程頁上的按鈕
    pub(super) fn lesson_do(&mut self, what: &str) -> Option<String> {
        let all = self.lessons();
        let i = at(&all, &self.s31_more.learned, self.s31_panel.lesson.as_deref());
        let to = match what {
            "lesson_say" => {
                let text = format!("{}。{}", all[i].name, all[i].say.replace('\n', "，"));
                return Some(self.read_out(&text));
            }
            "lesson_back" => (i + all.len() - 1) % all.len(),
            "lesson_next" => (i + 1) % all.len(),
            _ => {
                if !self.s31_more.learned.contains(&all[i].id) {
                    self.s31_more.learned.push(all[i].id.clone());
                    self.save_ui_prefs();
                }
                next(&all, &self.s31_more.learned, i).unwrap_or(i)
            }
        };
        self.s31_panel.lesson = Some(all[to].id.clone());
        None
    }

    /// 自己按按看：（上面的大字, 那一行說明, 按鈕）。`combat`：「戰鬥」分頁上的開始鈕
    pub(super) fn drill_page(&self, combat: &Cell) -> (fight::FightTop, String, Vec<Cell>) {
        let (run, paused) = (self.vision.is_combat_running(), self.vision.is_paused());
        let snap = self.vision.snapshot();
        let d = &self.s31_panel.drill;
        let mine = run && paused;
        let now = self.drill_want(&snap);
        let (label, skill, hit) = match (&now, mine) {
            _ if !run => ("第一步", "按「開始戰鬥循環」".to_owned(), Hit::Plain),
            (_, false) => ("第二步", "按「換我自己按」".to_owned(), Hit::Plain),
            (Want::Key(n), _) => {
                let name = self.fight.label(n);
                ("現在按", format!("{}　{name}", key_text(n)), Hit::of(&name))
            }
            (Want::Lost, _) => ("等一下", "抓不到遊戲畫面".to_owned(), Hit::Plain),
            (Want::Target, _) => ("先做這個", "選一個敵人".to_owned(), Hit::Plain),
            (Want::Casting, _) => ("等一下", "正在放，先別按".to_owned(), Hit::Plain),
            (Want::Wait, _) => ("等一下", "還沒有招能放".to_owned(), Hit::Plain),
        };
        let line = match () {
            _ if !run => "先讓主控台看著遊戲，它才知道哪一招好了".to_owned(),
            _ if !mine => "現在是主控台在按；換你按之後它只告訴你按什麼，保命也要自己按".to_owned(),
            _ if !snap.cast.live => "插件沒有回報，不會算次數；照著按還是可以練".to_owned(),
            _ => format!("在遊戲裡按鍵盤上的這一鍵；慢一點沒關係，同一招放 {ENOUGH} 次就算學會"),
        };
        let top = fight::FightTop {
            head: if mine { "換你按".to_owned() } else { "自己按按看".to_owned() },
            good: mine,
            skill,
            hit,
            flash: false,
            quiet: !mine,
            recent: d.recent.iter().filter(|_| mine).map(|n| self.fight.label(n)).map(|n| (n.clone(), Hit::of(&n))).collect(),
            info: vec![("按對".to_owned(), format!("{} 次", d.good)), ("按別的".to_owned(), format!("{} 次", d.other))],
            label: label.to_owned(),
        };
        let cells = vec![
            Cell { cols: 3, col: 0, span: 2, row: 2, ..combat.clone() },
            match (run, paused) {
                (false, _) => cell(2, 2, "換我自己按", "要先開始戰鬥循環", Look::Off, Act::Pause),
                (_, false) => cell(2, 2, "換我自己按", "主控台先不按", Look::Ask, Act::Pause),
                _ => cell(2, 2, "換它自動按", "練完按這裡", Look::Plain, Act::Pause),
            },
            cell(0, 3, "招式冷卻", "哪些好了、要等多久", Look::Plain, Act::Tab(COOL)),
            cell(1, 3, "新手教學", "每一招在做什麼", Look::Plain, Act::Tab(LEARN)),
            cell(2, 3, "返回", "", Look::Plain, Act::Back),
        ];
        (top, line, cells)
    }

    /// 截圖用：正在自己按的樣子
    pub(super) fn drill_sample(&self) -> (fight::FightTop, String, Vec<Cell>) {
        let (_, _, mut cells) = self.drill_page(&cell(0, 0, "停止戰鬥循環", "執行中，按一下就停", Look::On, Act::Combat));
        cells[1] = cell(2, 2, "換它自動按", "練完按這裡", Look::Plain, Act::Pause);
        let top = fight::FightTop {
            head: "換你按".into(),
            good: true,
            skill: format!("{}　剔骨", key_of(3) + " 鍵"),
            hit: Hit::Finish,
            flash: false,
            quiet: false,
            recent: ["邪惡攻擊", "伏擊", "邪惡攻擊"].map(|n| (n.to_owned(), Hit::of(n))).into(),
            info: vec![("按對".into(), "8 次".into()), ("按別的".into(), "2 次".into())],
            label: "現在按".into(),
        };
        (top, format!("在遊戲裡按鍵盤上的這一鍵；慢一點沒關係，同一招放 {ENOUGH} 次就算學會"), cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::NodeLiveState;

    fn skills() -> BTreeMap<u8, Skill> {
        let s = |id, name: &str, cooldown_ms| Skill { id, name: name.into(), cooldown_ms, text: "說明".into(), ..Default::default() };
        [(1, s(10, "測試突刺", 0)), (3, s(11, "剔骨", 0)), (4, s(12, "測試疾跑", 120_000)), (12, s(10, "測試突刺", 0))].into()
    }

    #[test]
    fn one_thing_at_a_time() {
        let all = lessons(&skills());
        assert_eq!(all.len(), BASICS.len() + 3, "同一招只教一次");
        let mut learned = Vec::new();
        let (top, cells) = page(&all, &learned, None, |_| false);
        assert_eq!((top.head.as_str(), cells[3].label.as_str(), cells[2].value.as_str()), ("選一個敵人", "學會了", "學會 0 / 16"));
        learned.push("target".to_owned());
        assert_eq!(at(&all, &learned, None), 1, "從還沒學的開始");
        assert_eq!(next(&all, &learned, all.len() - 1), Some(1), "到底就回頭找");
        let (top, cells) = page(&all, &learned, Some("target"), |_| false);
        assert!(top.line.starts_with("學會了") && cells[3].label == "下一課");
        assert!(page(&all, &learned, Some("one"), |d| d == Did::Fight).0.line.starts_with("你已經做到了"));
        assert!(page(&all, &learned, Some("s11"), |_| true).0.tips[0].starts_with("終結技"));
        assert!(page(&all, &learned, Some("s12"), |_| true).0.line.contains("4 鍵　冷卻 2 分鐘"));
        assert_eq!(at(&all, &learned, Some("s999")), 1, "那一招不見了");
        let every: Vec<_> = all.iter().map(|l| l.id.clone()).collect();
        assert_eq!((next(&all, &every, 3), at(&all, &every, None)), (None, 0));
        assert!(page(&all, &every, None, |_| false).0.line.starts_with("全部學會了"));
    }

    #[test]
    fn lessons_fit_the_page() {
        for (i, b) in BASICS.iter().enumerate() {
            assert!(b.name.chars().count() <= 7 && b.id.len() <= 16 && b.text.lines().count() == 2, "{}", b.id);
            assert!(BASICS[i + 1..].iter().all(|x| x.id != b.id));
        }
        let all = lessons(&skills());
        let n: usize = (0..2).map(|p| list(&all, &["one".to_owned()], p).iter().filter(|c| matches!(c.act, Some(Act::Lesson(_)))).count()).sum();
        assert_eq!(n, all.len());
        assert_eq!(list(&all, &["one".to_owned()], 2)[2].value, "學會了，再看一次", "翻到底從頭來");
        // 從名單挑一課，回到同一頁，不會越疊越多
        let mut p = vec![MENU, INDEX, LEARN, LESSONS];
        go(&mut p, Act::Lesson(4));
        assert_eq!(p, [MENU, INDEX, LEARN]);
        let mut p = vec![QUICK, LESSONS];
        go(&mut p, Act::Lesson(4));
        assert_eq!(p, [QUICK, LESSONS, LEARN]);
    }

    fn snap(lit: &[&str]) -> VisionSnapshot {
        let node = |n: &str| NodeLiveState { name: n.into(), matched: lit.contains(&n), ..Default::default() };
        VisionSnapshot { node_states: ["Node_Target", "Skill_1", "Skill_3"].map(node).into(), ..Default::default() }
    }

    #[test]
    fn points_at_the_same_key_the_loop_would_press() {
        let order = ["Skill_3", "Skill_2", "Skill_1"].map(str::to_owned);
        assert_eq!(want(&snap(&[]), &order), Want::Target);
        assert_eq!(want(&snap(&["Node_Target"]), &order), Want::Wait);
        assert_eq!(want(&snap(&["Node_Target", "Skill_1"]), &order), Want::Key("Skill_1".into()));
        assert_eq!(want(&snap(&["Node_Target", "Skill_1", "Skill_3"]), &order), Want::Key("Skill_3".into()));
        let mut s = snap(&["Node_Target", "Skill_1"]);
        s.cast.casting = true;
        assert_eq!(want(&s, &order), Want::Casting);
        s.safety.heartbeat_state = HeartbeatState::Lost;
        assert_eq!(want(&s, &order), Want::Lost);
        assert_eq!((key_text("Skill_3"), key_text("Skill_S0")), ("3 鍵".into(), "Shift+0".into()));
    }

    #[test]
    fn counts_only_what_you_pressed_yourself() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut done: BTreeMap<String, Instant> = [("Skill_1".to_owned(), t)].into();
        let mut d = Drill::default();
        d.stop(&done);
        let k = Want::Key("Skill_3".into());
        assert!(d.step(&done, &k, ms(100)).is_empty(), "換手之前放的不算");
        done.insert("Skill_3".into(), ms(900));
        assert_eq!(d.step(&done, &Want::Wait, ms(900)), ["Skill_3"]);
        assert!(d.step(&done, &Want::Wait, ms(1000)).is_empty());
        done.insert("Skill_1".into(), ms(3000));
        d.step(&done, &k, ms(3000));
        assert_eq!((d.good, d.other, d.recent.len()), (1, 1, 2));
        done.insert("Skill_3".into(), ms(9000));
        d.step(&done, &Want::Wait, ms(9000));
        assert_eq!((d.good, d.other), (1, 2), "燈熄很久才按");
        d.stop(&done);
        d.step(&done, &k, ms(9100));
        assert_eq!((d.good, d.other), (0, 0), "重新開始");
    }
}
