//! 「升級路線」：照種族、職業排好去哪裡、哪些任務一定要接、哪些不用接；
//! 「技能怎麼按」：幾級學到什麼、先按哪一個、為什麼。

use super::report::ReportTop;
use super::*;
use crate::lessons::{self, Lesson, Move};
use crate::quest_guide::Row;
use crate::quest_routes::{shared, Item, Me, Part, Routes, State, Take};

/// 一頁幾格；整頁文字一頁幾行、一行大約幾個字
const EACH: usize = 9;
const ROOM: usize = 8;
const WIDE: usize = 33;
const MANY: &str = "【怪很多】";
/// 九頁上面那一行
pub(super) const LINES: usize = ROTA_PICK - WAY + 1;

/// 技能教學現在看哪一種
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Show {
    /// 現在的等級怎麼按
    #[default]
    One,
    /// 同一份，從「怪很多」那一頁看起
    Many,
    /// 滿級打法
    Top,
    Why,
}

#[derive(Default)]
pub(super) struct Way {
    looked: Option<Instant>,
    routes: Arc<Routes>,
    who: String,
    me: Me,
    bag: Vec<Row>,
    path: Vec<Part>,
    now: usize,
    /// 正在看第幾段；`list_at` 沒翻過頁就停在接下來要做的那一頁
    part: usize,
    list_at: Option<usize>,
    /// 連建議不接的也列出來
    every: bool,
    parts_at: Option<usize>,
    races_at: usize,
    bag_at: usize,
    /// 技能教學：哪個職業專精、算好的內容、看第幾段
    spec: (String, String),
    chosen: bool,
    lesson: Lesson,
    all: Vec<(String, String)>,
    stage: Option<usize>,
    show: Show,
    text_at: usize,
    stages_at: Option<usize>,
    pick_at: usize,
}

fn brief(s: &str, most: usize) -> String {
    if s.chars().count() > most { s.chars().take(most - 1).chain(['…']).collect() } else { s.to_owned() }
}

fn back() -> Cell {
    cell(2, 3, "返回", "", Look::Plain, Act::Back)
}

/// 三欄三列的一頁；中間下面翻頁
fn grid(all: Vec<Cell>, at: usize, act: &'static str) -> Vec<Cell> {
    let pages = all.len().div_ceil(EACH).max(1);
    let mut out: Vec<Cell> = all.into_iter().skip(at % pages * EACH).take(EACH).enumerate().map(|(n, c)| Cell { col: n as i32 % 3, row: n as i32 / 3, ..c }).collect();
    if pages > 1 {
        out.push(cell(1, 3, "看其他的", format!("第 {} / {pages} 頁", at % pages + 1), Look::Plain, Act::Next(act)));
    }
    out.push(back());
    out
}

fn text(m: &Move) -> String {
    format!("{}{}：{}", m.name, if m.fresh { "（剛學會）" } else { "" }, m.why)
}

/// 照字數分頁：一頁放得下 `ROOM` 行，同一類盡量不拆開
fn paged(all: Vec<(String, Vec<String>)>) -> Vec<Vec<String>> {
    let tall = |s: &String| s.chars().count().div_ceil(WIDE).max(1);
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut left = 0;
    for (title, l) in all {
        let need = 1 + l.iter().map(tall).sum::<usize>();
        // 整類放得進新的一頁就換頁，不然從這裡接著放
        if out.is_empty() || (need > left && (need <= ROOM || left < 3)) {
            out.push(Vec::new());
            left = ROOM;
        }
        out.last_mut().unwrap().push(title.clone());
        left -= 1;
        for s in l {
            let n = tall(&s);
            if n > left && left + 1 < ROOM {
                out.push(vec![title.clone()]);
                left = ROOM - 1;
            }
            out.last_mut().unwrap().push(s);
            left = left.saturating_sub(n);
        }
    }
    out
}

fn levels(s: &lessons::Stage) -> String {
    if s.from == s.to { format!("{} 級", s.from) } else { format!("{} 到 {} 級", s.from, s.to) }
}

impl Way {
    fn refresh(&mut self) {
        self.path = self.routes.path(&self.me);
        let have = self.have();
        let old = self.now;
        self.now = self.routes.now(&self.me, &have);
        // 正在看「現在這一段」時跟著往前走
        if self.part == old || self.part >= self.path.len() {
            self.part = self.now;
        }
    }

    fn have(&self) -> Vec<u32> {
        self.bag.iter().map(|r| r.id).collect()
    }

    fn name(&self, i: usize) -> &str {
        self.path.get(i).and_then(|p| self.routes.guides.get(&p.key)).map_or("", |g| &g.n)
    }

    fn items(&self, i: usize) -> Vec<Item> {
        self.path.get(i).map_or(Vec::new(), |p| self.routes.items(&p.key, &self.me, &self.have()))
    }

    fn race(&self) -> String {
        let side = if self.me.save.side == "H" { "部落" } else { "聯盟" };
        self.routes.race(&self.me.save.race).map_or("還沒選，按這裡選".to_owned(), |r| format!("{}（{side}）", r.n))
    }

    /// 選得到的（種族, 陣營）
    fn races(&self) -> Vec<(&crate::quest_routes::Race, &'static str)> {
        let of = |side: &'static str| self.routes.races.iter().filter(move |r| r.s == side || r.s == "N").map(move |r| (r, side));
        of("A").chain(of("H")).collect()
    }

    /// 身上的任務，建議不接的排前面
    fn bag(&self) -> Vec<(&Row, Option<crate::quest_routes::Verdict>)> {
        let mut l: Vec<_> = self.bag.iter().map(|r| (r, self.routes.verdict(r.id, Some(&self.me)))).collect();
        l.sort_by_key(|x| match &x.1 {
            Some(v) if v.take == Take::Skip => 0,
            Some(v) if v.take == Take::Must => 1,
            Some(_) => 2,
            None => 3,
        });
        l
    }

    fn home(&self) -> Vec<Cell> {
        let mut out = vec![back(), cell(1, 3, "技能怎麼按", "每一級先按哪個", Look::Plain, Act::Tab(ROTA_HOME))];
        if self.routes.is_empty() {
            out.push(cell(0, 0, "電腦上沒有升級路線資料", "攻略資料夾裡少了 quest_routes.json", Look::Plain, Act::Seen).wide(3).still());
            return out;
        }
        let items = self.items(self.now);
        let where_ = format!("現在：{}", self.name(self.now));
        out.push(cell(0, 0, where_, format!("第 {} 段，共 {} 段；按一下看任務", self.now + 1, self.path.len()), Look::On, Act::WayPart(self.now as u8)).wide(2));
        let drop = self.bag().iter().filter(|x| x.1.as_ref().is_some_and(|v| v.take == Take::Skip)).count();
        let v = if drop > 0 { format!("{drop} 個可以不做") } else { format!("共 {} 個", self.bag.len()) };
        out.push(cell(2, 0, "身上的任務", v, Look::Plain, Act::Tab(WAY_BAG)));
        out.push(match Routes::next(&items).map(|i| &items[i]) {
            Some(i) => {
                let have = if i.state == State::Have { "已經在身上；" } else { "" };
                cell(0, 1, format!("先做：{}", brief(&i.name, 20)), brief(&format!("{have}{}：{}", i.take.text(), i.why), 40), Look::Plain, Act::ShowQuest(i.id)).wide(3)
            }
            None => cell(0, 1, "這一段該接的都做完了", "按「全部路線」看下一段去哪裡", Look::Plain, Act::Tab(WAY_PARTS)).wide(3),
        });
        out.push(cell(0, 2, "全部路線", "每一段去哪裡", Look::Plain, Act::Tab(WAY_PARTS)));
        out.push(cell(1, 2, "我的種族", brief(&self.race(), 12), if self.me.save.race.is_empty() { Look::On } else { Look::Plain }, Act::Tab(WAY_RACE)));
        out.push(cell(2, 2, "10 到 70 級去哪", self.routes.era(&self.me.save.era).map_or("", |e| &e.n), Look::Plain, Act::Tab(WAY_ERA)));
        // 盟友種族、死亡騎士這些沒得選
        let own = self.routes.race(&self.me.save.race).filter(|r| !r.ten);
        if let Some(r) = own.filter(|_| self.me.level < 10) {
            out.push(cell(0, 3, "新手區", if self.me.save.home { format!("{}的家鄉", r.n) } else { "放逐之境".to_owned() }, Look::Plain, Act::Next("way_home")));
        }
        out
    }

    fn parts(&self) -> Vec<Cell> {
        let all = self.path.iter().enumerate().map(|(i, p)| {
            let l = self.items(i);
            let must: Vec<_> = l.iter().filter(|x| x.take == Take::Must).collect();
            let done = must.iter().filter(|x| x.state == State::Done).count();
            let v = match p.group {
                _ if i == self.now => "現在在這裡".to_owned(),
                _ if done > 0 => format!("必接做了 {done} / {}", must.len()),
                g => g.levels().to_owned(),
            };
            let c = cell(0, 0, brief(self.name(i), 8), v, if i == self.now { Look::On } else { Look::Plain }, Act::WayPart(i as u8));
            if done > 0 && done == must.len() { c.icon(paint::DONE, Tone::Good) } else { c }
        });
        grid(all.collect(), self.parts_at.unwrap_or(self.now / EACH), "way_parts")
    }

    fn list(&self) -> Vec<Cell> {
        let all: Vec<Item> = self.items(self.part).into_iter().filter(|i| self.every || i.take > Take::Skip || i.state == State::Have).collect();
        let next = Routes::next(&all);
        let at = self.list_at.unwrap_or(next.unwrap_or(0) / EACH);
        let cells = all.iter().enumerate().map(|(n, i)| {
            let v = match i.state {
                State::Done => "做完了",
                State::Have => "在身上",
                State::Todo => i.take.text(),
            };
            let c = cell(0, 0, brief(&i.name, 8), v, if next == Some(n) { Look::On } else { Look::Plain }, Act::ShowQuest(i.id));
            match (i.state, i.take) {
                (State::Done, _) => c.icon(paint::DONE, Tone::Good),
                (_, Take::Must) => c.icon(paint::STAR, Tone::Warn),
                (_, Take::Skip) => c.icon(paint::NO, Tone::Calm),
                _ => c,
            }
        });
        let mut out = grid(cells.collect(), at, "way_list");
        out.push(cell(0, 3, if self.every { "只看該接的" } else { "不接的也列出來" }, "", Look::Plain, Act::Next("way_every")));
        out
    }

    fn race_page(&self) -> Vec<Cell> {
        let all = self.races().into_iter().enumerate().map(|(i, (r, side))| {
            let on = r.id == self.me.save.race && (self.me.save.side == side);
            cell(0, 0, r.n.clone(), if side == "A" { "聯盟" } else { "部落" }, if on { Look::On } else { Look::Plain }, Act::WayRace(i as u8))
        });
        grid(all.collect(), self.races_at, "way_race")
    }

    fn era_page(&self) -> Vec<Cell> {
        let now = self.routes.era(&self.me.save.era).map(|e| &e.id);
        let all = self.routes.eras.iter().enumerate().map(|(i, e)| {
            let on = now == Some(&e.id);
            cell(0, 0, e.n.clone(), brief(&e.tip, 12), if on { Look::On } else { Look::Plain }, Act::WayEra(i as u8))
        });
        grid(all.collect(), 0, "")
    }

    fn bag_page(&self) -> Vec<Cell> {
        let all = self.bag().into_iter().map(|(r, v)| {
            let take = v.as_ref().map(|v| v.take);
            let c = cell(0, 0, brief(&r.title, 8), if r.ready { "可以交了" } else { take.map_or("路線上沒有", Take::text) }, Look::Plain, Act::ShowQuest(r.id));
            match take {
                Some(Take::Must) => c.icon(paint::STAR, Tone::Warn),
                Some(Take::Skip) => c.icon(paint::NO, Tone::Calm),
                _ => c,
            }
        });
        let mut out = grid(all.collect(), self.bag_at, "way_bag");
        if self.bag.is_empty() {
            out.push(cell(0, 0, "還沒收到身上的任務", "開著魔獸，任務清單就會送過來", Look::Plain, Act::Seen).wide(3).still());
        }
        out
    }

    fn stage(&self) -> usize {
        self.stage.unwrap_or_else(|| self.lesson.at(self.level())).min(self.lesson.stages.len().saturating_sub(1))
    }

    /// 看別的職業時不管自己幾級
    fn level(&self) -> i64 {
        self.me.level.max(1)
    }

    fn rota_home(&self) -> Vec<Cell> {
        let mut out = vec![back()];
        let Some(s) = self.lesson.stages.get(self.lesson.at(self.level())) else {
            out.push(cell(0, 0, "沒有這個職業的資料", "在電腦主控台選好角色設定檔再看", Look::Plain, Act::Seen).wide(3).still());
            return out;
        };
        let new: Vec<_> = s.fresh().iter().map(|m| m.name.as_str()).collect();
        let v = if new.is_empty() { "先按哪個、為什麼".to_owned() } else { format!("這一段學會：{}", new.join("、")) };
        out.push(cell(0, 0, format!("現在 {} 級怎麼按", self.level()), brief(&v, 26), Look::On, Act::Rota(Show::One)).wide(3));
        out.extend([
            cell(0, 1, "怪很多、保命", "一群怪、快死的時候", Look::Plain, Act::Rota(Show::Many)),
            cell(1, 1, "各個等級", "幾級學會什麼", Look::Plain, Act::Tab(ROTA_LIST)),
            cell(2, 1, "滿級怎麼打", "完整順序、天賦", Look::Plain, Act::Rota(Show::Top)),
            cell(0, 2, "為什麼這樣按", "看懂順序的道理", Look::Plain, Act::Rota(Show::Why)),
            cell(1, 2, "看別的職業", format!("{}{}", self.lesson.name, self.lesson.job), Look::Plain, Act::Tab(ROTA_PICK)),
            cell(2, 2, "每一招在做什麼", "遊戲的說明", Look::Plain, Act::Tab(SPELLS)),
            cell(0, 3, "升級路線", "去哪裡、接哪些任務", Look::Plain, Act::Tab(WAY)),
            cell(1, 3, "專精與天賦", "差在哪、先點哪些", Look::Plain, Act::Tab(SPECS)),
        ]);
        out
    }

    /// 一段等級的內容，照先後分成幾類
    fn stage_text(&self, s: &lessons::Stage) -> Vec<(&'static str, Vec<String>)> {
        let steps = |l: &[Move]| l.iter().enumerate().map(|(i, m)| format!("{}. {}", i + 1, text(m))).collect::<Vec<_>>();
        let many = if s.many.is_empty() { vec!["還沒學到打一群的招，一次拉一兩隻就好".to_owned()] } else { steps(&s.many) };
        let mut out = vec![
            (if s.heal.is_empty() { "【順序】" } else { "【沒人掉血時打怪】" }, steps(&s.one)),
            (MANY, many),
            ("【保命、打斷、控場】", s.safe.iter().map(|m| format!("・{}", text(m))).collect()),
            ("【提醒】", s.tip.lines().map(str::to_owned).collect()),
        ];
        if !s.heal.is_empty() {
            out.insert(0, ("【有人掉血先補】", steps(&s.heal)));
        }
        out.retain(|x| !x.1.is_empty());
        out
    }

    /// 現在看的這一種，分好頁
    fn text_pages(&self) -> Vec<Vec<String>> {
        match self.show {
            Show::Why => paged(lessons::WHY.iter().map(|w| (format!("【{}】", w.0), vec![w.1.to_owned()])).collect()),
            Show::Top => paged(self.lesson.top.iter().map(|w| (format!("【{}】", w.0), vec![w.1.clone()])).collect()),
            Show::One | Show::Many => paged(self.lesson.stages.get(self.stage()).map_or(Vec::new(), |s| self.stage_text(s)).into_iter().map(|(a, b)| (a.to_owned(), b)).collect()),
        }
    }

    /// 整頁文字和下面四個按鈕
    fn rota(&self) -> (ReportTop, Vec<Cell>) {
        let four = |col, label: &str, value: String, look, act| Cell { cols: 4, ..cell(col, 3, label, value, look, act) };
        let mut cells = vec![four(3, "返回", String::new(), Look::Plain, Act::Back)];
        let who = format!("{}{}", self.lesson.name, self.lesson.job);
        let mut pages = self.text_pages();
        let n = pages.len().max(1);
        // 從「怪很多、保命」進來的先翻到那一頁
        let first = if self.show == Show::Many { pages.iter().position(|p| p.iter().any(|l| l == MANY)).unwrap_or(0) } else { 0 };
        let at = (first + self.text_at) % n;
        let mut top = ReportTop { tips: if pages.is_empty() { Vec::new() } else { pages.swap_remove(at) }, ..Default::default() };
        let more = |col| four(col, "看其他的", format!("第 {} / {n} 頁", at + 1), if n > 1 { Look::Plain } else { Look::Off }, Act::Next("rota_more"));
        match self.show {
            Show::Why => {
                (top.head, top.line) = ("為什麼這樣按".into(), "看懂這幾點，換職業也用得到".into());
                cells.extend([more(0), four(1, "照順序按", "看我的職業".into(), Look::Plain, Act::Rota(Show::One))]);
            }
            Show::Top => {
                (top.head, top.line) = (format!("{who}　滿級"), "箭頭前面的先按；要點到那些天賦才有的技能就跳過".into());
                cells.extend([more(0), four(1, "照順序按", "看現在的等級".into(), Look::Plain, Act::Rota(Show::One)), four(2, "為什麼這樣按", String::new(), Look::Plain, Act::Rota(Show::Why))]);
            }
            Show::One | Show::Many => {
                let i = self.stage();
                let near = |i: Option<usize>| i.and_then(|i| self.lesson.stages.get(i)).map(levels);
                let (old, new) = (near(i.checked_sub(1)), near(Some(i + 1)));
                let look = |x: &Option<String>| if x.is_some() { Look::Plain } else { Look::Off };
                top.head = format!("{who}　{}", near(Some(i)).unwrap_or_default());
                top.line = "上面的先按，還在冷卻就按下一個".into();
                cells.extend([
                    four(0, "前一段", old.clone().unwrap_or_default(), look(&old), Act::RotaStage(i.saturating_sub(1) as u8)),
                    four(1, "下一段", new.clone().unwrap_or_default(), look(&new), Act::RotaStage((i + 1) as u8)),
                    more(2),
                ]);
            }
        }
        (top, cells)
    }

    fn stages(&self) -> Vec<Cell> {
        let now = self.lesson.at(self.level());
        let all = self.lesson.stages.iter().enumerate().map(|(i, s)| {
            let new: Vec<_> = s.fresh().iter().map(|m| m.name.as_str()).collect();
            let c = cell(0, 0, levels(s), brief(&new.join("、"), 12), if i == now { Look::On } else { Look::Plain }, Act::RotaStage(i as u8));
            if i < now { c.icon(paint::DONE, Tone::Good) } else { c }
        });
        grid(all.collect(), self.stages_at.unwrap_or(now / EACH), "rota_list")
    }

    fn pick(&self) -> Vec<Cell> {
        let all = self.all.iter().enumerate().map(|(i, x)| {
            let d = crate::class_logic::data();
            let name = |c: Option<&str>| crate::talent_guide::short_title(c.unwrap_or_default());
            let on = *x == self.spec;
            let v = crate::spec_help::of(&x.0, &x.1).map_or(String::new(), |h| h.role.to_owned());
            cell(0, 0, format!("{}{}", name(d.spec_def(&x.0, &x.1).map(|s| s.name.as_str())), name(d.class_def(&x.0).map(|c| c.name.as_str()))), v, if on { Look::On } else { Look::Plain }, Act::RotaSpec(i as u8))
        });
        grid(all.collect(), self.pick_at, "rota_pick")
    }

    fn says(&self) -> [String; LINES] {
        let g = self.path.get(self.part);
        let part = g.map_or(String::new(), |p| {
            let l = self.items(self.part);
            let count = |t| l.iter().filter(|i| i.take == t).count();
            let tip = self.routes.guides.get(&p.key).map_or("", |g| &g.tip);
            let tip = if tip.is_empty() { String::new() } else { format!("；{tip}") };
            format!("{}：必接 {}、順路 {}、不接 {}{tip}", self.name(self.part), count(Take::Must), count(Take::Along), count(Take::Skip))
        });
        [
            "要不要接是從任務的前後關係推出來的，不是官方說法".into(),
            "從頭到尾要去的地方；按一下看那一段的任務".into(),
            part,
            "只要選一次；選了才知道從哪裡開始".into(),
            "選一個就好，10 到 70 級都在那裡；推薦第一個".into(),
            "星星是一定要接的；建議不接的可以放棄".into(),
            format!("{}{}：教的順序和主控台自動按的一樣", self.lesson.name, self.lesson.job),
            String::new(),
            "幾級學會什麼；按一下看那幾級怎麼按".into(),
            "看別的職業、專精怎麼按；不會改到設定".into(),
        ]
    }
}

/// 遊戲的職業代號換成設定檔的
fn class_of(wow: &str) -> Option<&'static str> {
    lessons::CLASSES.into_iter().find(|c| crate::eab_sync::class_id_to_wow(c) == wow)
}

impl ControllerApp {
    /// 一秒看一次等級、身上的任務有沒有變
    pub(super) fn tick_way(&mut self, now: bool) {
        if !now && self.s31_panel.way.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let book = shared();
        let g = &self.quest_guide;
        let (data, long, status) = (g.goods.data(), g.goods.who(), g.reminders.status());
        let person = data.people.get(&long);
        let sum = self.active_profile_summary();
        let who = self.quest_guide.who();
        let class = person.and_then(|p| class_of(&p.class)).map(str::to_owned).or(sum.as_ref().map(|s| s.selected_class.clone())).unwrap_or_default();
        let level = status.as_ref().map(|s| s.level).filter(|l| *l > 0).or(person.map(|p| i64::from(p.level))).unwrap_or(1);
        let me = Me { class, level, save: book.save(&who) };
        let bag = self.quest_guide.tracked(usize::MAX);
        let routes = book.routes();
        let spec = match &sum {
            Some(s) if s.selected_class == me.class => s.selected_spec.clone(),
            _ => lessons::specs(&me.class).into_iter().next().map_or(String::new(), |x| x.0),
        };
        let dir = self.cl_python_dir();
        book.set_now(&me, &spec, bag.iter().map(|r| r.id).collect());
        let w = &mut self.s31_panel.way;
        w.looked = Some(Instant::now());
        if w.all.is_empty() {
            w.all = lessons::CLASSES.iter().flat_map(|c| lessons::specs(c).into_iter().map(|s| ((*c).to_owned(), s.0))).collect();
        }
        if !w.chosen && w.spec != (me.class.clone(), spec.clone()) {
            w.spec = (me.class.clone(), spec);
            (w.stage, w.stages_at) = (None, None);
            w.lesson = Lesson::default();
        }
        if w.lesson.stages.is_empty() && !w.spec.1.is_empty() {
            if let Some(d) = &dir {
                w.lesson = lessons::lesson(&lessons::read_class(d, &w.spec.0), &w.spec.0, &w.spec.1);
            }
        }
        if w.who != who || w.me != me || w.bag != bag || !Arc::ptr_eq(&w.routes, &routes) {
            if w.who != who {
                (w.list_at, w.parts_at, w.part) = (None, None, w.now);
            }
            (w.who, w.me, w.bag, w.routes) = (who, me, bag, routes);
            w.refresh();
        }
    }

    pub(super) fn way_do(&mut self, act: Act) {
        let book = shared();
        let w = &mut self.s31_panel.way;
        match act {
            Act::WayPart(i) => (w.part, w.list_at) = (usize::from(i), None),
            Act::WayRace(i) => {
                if let Some((race, side)) = w.races().get(usize::from(i)).map(|(r, s)| (r.id.clone(), (*s).to_owned())) {
                    book.edit(&w.who, |s| (s.race, s.side) = (race, side));
                }
                (w.list_at, w.parts_at) = (None, None);
            }
            Act::WayEra(i) => {
                if let Some(e) = w.routes.eras.get(usize::from(i)).map(|e| e.id.clone()) {
                    book.edit(&w.who, |s| s.era = e);
                }
                (w.list_at, w.parts_at) = (None, None);
            }
            Act::Next("way_home") => book.edit(&w.who, |s| s.home ^= true),
            Act::Next("way_every") => (w.every, w.list_at) = (!w.every, None),
            Act::Next("way_parts") => w.parts_at = Some(w.parts_at.unwrap_or(w.now / EACH) + 1),
            Act::Next("way_list") => {
                let all: Vec<Item> = w.items(w.part).into_iter().filter(|i| w.every || i.take > Take::Skip || i.state == State::Have).collect();
                w.list_at = Some(w.list_at.unwrap_or(Routes::next(&all).unwrap_or(0) / EACH) + 1);
            }
            Act::Next("way_race") => w.races_at += 1,
            Act::Next("way_bag") => w.bag_at += 1,
            // 從首頁點進來的都看現在的等級
            Act::Rota(s) => (w.show, w.stage, w.text_at) = (s, None, 0),
            Act::RotaStage(i) => {
                (w.show, w.stage, w.text_at) = (Show::One, Some(usize::from(i)), 0);
            }
            Act::RotaSpec(i) => {
                if let Some(s) = w.all.get(usize::from(i)).cloned() {
                    (w.spec, w.chosen, w.stage, w.stages_at, w.lesson) = (s, true, None, None, Lesson::default());
                }
            }
            Act::Next("rota_more") => w.text_at += 1,
            Act::Next("rota_list") => w.stages_at = Some(w.stages_at.unwrap_or(w.lesson.at(w.level()) / EACH) + 1),
            Act::Next("rota_pick") => w.pick_at += 1,
            _ => {}
        }
        self.tick_way(true);
    }

    /// 路線五頁、身上的任務、技能四頁；第二個是整頁文字那一頁的內容
    pub(super) fn way_pages(&self) -> ([Vec<Cell>; LINES], ReportTop) {
        let w = &self.s31_panel.way;
        let (top, page) = w.rota();
        ([w.home(), w.parts(), w.list(), w.race_page(), w.era_page(), w.bag_page(), w.rota_home(), page, w.stages(), w.pick()], top)
    }

    pub(super) fn way_lines(&self) -> [String; LINES] {
        self.s31_panel.way.says()
    }

    pub(super) fn snapshot_way(&mut self) {
        shared().sample(&self.quest_guide.who());
        self.tick_way(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest_routes::{sample, Save};

    fn way(level: i64) -> Way {
        let row = |id: u32, ready| Row { id, title: format!("身上的任務{id}"), zone: String::new(), ready, done: 0, total: 1 };
        let save = Save { race: "human".into(), side: "A".into(), done: [61, 64].into(), ..Default::default() };
        let mut w = Way { routes: Arc::new(sample()), me: Me { class: "rogue".into(), level, save }, bag: vec![row(65, false), row(63, true), row(67, false), row(999, false)], ..Default::default() };
        w.refresh();
        w
    }

    #[test]
    fn tells_where_to_go_and_what_to_drop() {
        let w = way(23);
        let p = w.home();
        assert!(p.iter().any(|c| c.label == "現在：測試海岸" && c.act == Some(Act::WayPart(1))));
        assert!(p.iter().any(|c| c.label.starts_with("先做：") && c.act == Some(Act::ShowQuest(65)) && c.value.starts_with("已經在身上")));
        assert!(p.iter().any(|c| c.act == Some(Act::Tab(WAY_BAG)) && c.value == "2 個可以不做"));
        assert!(!p.iter().any(|c| c.act == Some(Act::Next("way_home"))), "過了 10 級就不用選新手區");
        assert!(way(5).home().iter().any(|c| c.act == Some(Act::Next("way_home"))));
        let b = w.bag_page();
        assert_eq!((b[0].value.as_str(), b[1].value.as_str(), b[3].value.as_str()), ("可以交了", "建議不接", "路線上沒有"));
    }

    #[test]
    fn hides_the_ones_not_worth_taking() {
        let mut w = way(23);
        let short = w.list();
        assert!(short.iter().all(|c| c.act != Some(Act::ShowQuest(66))));
        w.every = true;
        assert!(w.list().iter().any(|c| c.act == Some(Act::ShowQuest(66)) && c.value == "建議不接"));
        assert_eq!(w.races().len(), w.race_page().len() + w.races().len() - EACH - 2, "一頁九個，加上換頁和返回");
        assert_eq!(w.era_page().len(), EACH + 1);
        assert!(w.says()[2].contains("必接"));
        assert_eq!(Way::default().home().len(), 3);
    }

    /// 每個專精每一段都要整頁放得下，不能被截掉
    #[test]
    fn every_lesson_fits_the_page() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../python");
        let mut w = way(23);
        for class in lessons::CLASSES {
            let info = lessons::read_class(&dir, class);
            for (spec, _) in lessons::specs(class) {
                w.lesson = lessons::lesson(&info, class, &spec);
                for show in [Show::One, Show::Top, Show::Why] {
                    w.show = show;
                    for s in 0..if show == Show::One { w.lesson.stages.len() } else { 1 } {
                        w.stage = Some(s);
                        for p in w.text_pages() {
                            assert!(paint::fits(&p, 320), "{class} {spec} {show:?} {s}\n{}", p.join("\n"));
                        }
                    }
                }
            }
        }
        (w.show, w.stage) = (Show::Many, None);
        assert!(w.rota().0.tips.iter().any(|t| t == MANY));
    }
}
