//! 「練專業」：選專業 → 選資料片 → 幾級到幾級做什麼、要準備多少材料。

use super::*;
use crate::goods::Data;
use crate::trade_intro::intro;
use crate::trades::{plan, stock, Line, Need, Plan, Skill, Step, Stock, Trades};

/// 專業、資料片、材料一頁幾格；路線一頁幾段
const EACH: usize = 9;
const ROWS: usize = 4;
/// 介紹一頁幾行
const TIPS: usize = 3;

#[derive(Default)]
pub(super) struct Route {
    tried: bool,
    data: Arc<Trades>,
    /// 哪一版材料、哪個專業、哪個資料片算出來的
    key: Option<(u64, usize, usize)>,
    goods: Arc<Data>,
    who: String,
    stock: Stock,
    rank: Option<u32>,
    plan: Plan,
    /// 使用者自己選過了，就不再自動換成角色會的專業
    chosen: bool,
    skill: usize,
    line: usize,
    step: usize,
    skills_at: usize,
    lines_at: usize,
    steps_at: usize,
    needs_at: usize,
    /// 介紹頁：某個專業的，或新手先看
    basics: bool,
    about_at: usize,
}

fn brief(s: &str, most: usize) -> String {
    if s.chars().count() > most { s.chars().take(most - 1).chain(['…']).collect() } else { s.to_owned() }
}

fn back() -> Cell {
    cell(2, 3, "返回", "", Look::Plain, Act::Back)
}

fn more(col: i32, row: i32, at: usize, pages: usize, act: &'static str) -> Option<Cell> {
    (pages > 1).then(|| cell(col, row, "看其他的", format!("第 {} / {pages} 頁", at % pages + 1), Look::Plain, Act::Next(act)))
}

/// 三欄三列的一頁
fn grid(all: Vec<Cell>, at: usize, act: &'static str) -> Vec<Cell> {
    let pages = all.len().div_ceil(EACH).max(1);
    let mut out: Vec<Cell> = all.into_iter().skip(at % pages * EACH).take(EACH).enumerate().map(|(n, c)| Cell { col: n as i32 % 3, row: n as i32 / 3, ..c }).collect();
    out.extend(more(1, 3, at, pages, act));
    out.push(back());
    out
}

/// 一種材料的狀況；十二個字以內
fn state(n: &Need) -> String {
    match n {
        Need { short: 0, make: 0, need, .. } => format!("夠了，要 {need} 個"),
        Need { short: 0, make, slow: true, .. } => format!("自己做 {make} 個，一天一次"),
        Need { short: 0, make, .. } => format!("自己先做 {make} 個"),
        Need { short, others: 0, need, .. } => format!("還差 {short}（要 {need}）"),
        Need { short, others, .. } => format!("還差 {short}，別人有 {others}"),
    }
}

/// 這一段要注意什麼
pub(crate) fn note(s: &Step) -> Option<String> {
    match &s.paper {
        Some(p) => Some(format!("要先買到「{p}」學會")),
        None => (s.learn > s.from).then(|| format!("訓練師大約 {} 級才教，還沒到就繼續做上一樣", s.learn)),
    }
}

/// 專業的地方名稱：「艾澤拉斯裁縫」→「艾澤拉斯」
pub(crate) fn place<'a>(skill: &Skill, line: &'a Line) -> &'a str {
    line.name.strip_suffix(skill.name.as_str()).or_else(|| line.name.strip_suffix("鍊金")).filter(|s| !s.is_empty()).unwrap_or(&line.name)
}

impl Route {
    fn now(&self) -> Option<(&Skill, &Line)> {
        let s = self.data.skills.get(self.skill)?;
        Some((s, s.lines.get(self.line)?))
    }

    /// 會的排前面
    fn skills(&self) -> Vec<(usize, &Skill, bool)> {
        let mut l: Vec<_> = self.data.skills.iter().enumerate().map(|(i, s)| (i, s, s.known(&self.goods, &self.who))).collect();
        l.sort_by_key(|x| !x.2);
        l
    }

    /// 練到一半的資料片；都沒有就從最早的開始
    fn best_line(&self, skill: usize) -> usize {
        let rank = |l: &Line| l.rank(&self.goods, &self.who);
        let lines = self.data.skills.get(skill).map_or(&[][..], |s| &s.lines);
        lines.iter().position(|l| rank(l).is_some_and(|r| r < l.max)).or_else(|| lines.iter().rposition(|l| rank(l).is_some())).unwrap_or(0)
    }

    /// 現在該做哪一段
    fn next(&self) -> Option<usize> {
        self.plan.crafts.iter().position(|n| *n > 0)
    }

    fn count(&mut self, version: u64) {
        let key = (version, self.skill, self.line);
        if self.key == Some(key) {
            return;
        }
        if self.key.is_none_or(|k| k.0 != version) {
            self.stock = stock(&self.goods, &self.who);
        }
        let moved = self.key.is_none_or(|k| (k.1, k.2) != (key.1, key.2));
        self.key = Some(key);
        let data = self.data.clone();
        let Some(line) = data.skills.get(self.skill).and_then(|s| s.lines.get(self.line)) else { return };
        let old = self.next();
        self.rank = line.rank(&self.goods, &self.who);
        self.plan = plan(&data, line, self.rank.unwrap_or(1).max(1), &self.stock);
        if moved || old != self.next() {
            self.steps_at = self.next().unwrap_or(0) / ROWS;
        }
        if moved {
            (self.step, self.needs_at) = (0, 0);
        }
    }

    fn list(&self) -> Vec<Cell> {
        let all = self.skills().into_iter().map(|(i, s, known)| {
            let l = s.lines.get(self.best_line(i));
            let v = match l.and_then(|l| Some((l.rank(&self.goods, &self.who)?, l.max))) {
                Some((r, m)) if known => format!("學會了，{r} / {m} 級"),
                _ if known => "學會了".to_owned(),
                _ if s.gathers() => "去野外採集".to_owned(),
                _ => "看怎麼升級".to_owned(),
            };
            let c = cell(0, 0, s.name.clone(), v, Look::Plain, Act::Trade(i as u16));
            if known { c.icon(paint::DONE, Tone::Good) } else { c }
        });
        let first = cell(0, 0, "新手先看", "怎麼選、去哪裡學", Look::Plain, Act::TradeAbout(true));
        let mut out = grid(std::iter::once(first).chain(all).collect(), self.skills_at, "trades");
        if self.data.skills.is_empty() {
            out.push(cell(0, 0, "電腦上沒有升級路線資料", "攻略資料夾裡少了 trades.json", Look::Plain, Act::Seen).wide(3).still());
        }
        out.push(cell(0, 3, "所有人物材料", "背包、銀行加在一起", Look::Plain, Act::Tab(GOODS)));
        out
    }

    /// 學過的在前，再來是新的資料片
    fn lines(&self) -> Vec<Cell> {
        let Some(s) = self.data.skills.get(self.skill) else { return vec![back()] };
        let mut l: Vec<_> = s.lines.iter().enumerate().rev().map(|(i, l)| (i, l, l.rank(&self.goods, &self.who))).collect();
        l.sort_by_key(|x| x.2.is_none());
        let all = l.into_iter().map(|(i, l, rank)| {
            let v = rank.map_or("還沒學".to_owned(), |r| if r >= l.max { format!("練滿了，{r} 級") } else { format!("{r} / {} 級", l.max) });
            let c = cell(0, 0, brief(place(s, l), 8), v, Look::Plain, Act::TradeLine(i as u16));
            if rank.is_some() { c.icon(paint::DONE, Tone::Good) } else { c }
        });
        let mut out = grid(all.collect(), self.lines_at, "lines");
        out.push(cell(0, 3, "這個專業做什麼", "用途、材料、配什麼", Look::Plain, Act::TradeAbout(false)));
        out
    }

    fn level(&self, l: &Line) -> Cell {
        let v = self.rank.map_or("還沒學，從 1 級算".to_owned(), |r| format!("{r} / {} 級", l.max));
        cell(2, 0, "現在的等級", v, Look::Plain, Act::Seen).still()
    }

    fn route(&self) -> Vec<Cell> {
        let mut out = vec![back()];
        let Some((s, l)) = self.now() else { return out };
        if s.gathers() {
            for (n, (a, b)) in intro().how(s.id, place(s, l)).into_iter().enumerate() {
                out.push(cell(0, n as i32, a, b, Look::Plain, Act::Seen).wide(3).still());
            }
            out.push(Cell { col: 0, row: 3, ..self.level(l) });
            let (a, b, p) = if s.id == 356 { ("自動釣魚", "站到水邊再開", FISHING) } else { ("生活專業", "自動拾取、剝皮", LIFE) };
            out.push(cell(1, 3, a, b, Look::Plain, Act::Tab(p)));
            return out;
        }
        let pages = l.steps.len().div_ceil(ROWS).max(1);
        for (n, (i, st)) in l.steps.iter().enumerate().skip(self.steps_at % pages * ROWS).take(ROWS).enumerate() {
            let k = self.plan.crafts.get(i).copied().unwrap_or(0);
            let now = self.next() == Some(i);
            let v = match k {
                0 => format!("{} 到 {} 級，已經練過", st.from, st.to),
                k if now => format!("現在做這個：到 {} 級，大約 {k} 個", st.to),
                k => format!("{} 到 {} 級，大約做 {k} 個", st.from, st.to),
            };
            let c = cell(0, n as i32, brief(&st.name, 14), v, if now { Look::On } else { Look::Plain }, Act::TradeStep(i as u16)).wide(2);
            out.push(match k {
                0 => c.icon(paint::DONE, Tone::Good),
                _ if note(st).is_some() => c.icon(paint::PAPER, Tone::Warn),
                _ => c.icon(paint::WRENCH, Tone::Calm),
            });
        }
        out.push(self.level(l));
        let short = self.plan.needs.iter().filter(|n| n.short > 0).count();
        let v = if self.plan.needs.is_empty() { "不用再準備".to_owned() } else if short == 0 { "都夠了".to_owned() } else { format!("還差 {short} 種") };
        out.push(cell(2, 1, "要準備的材料", v, Look::Plain, Act::Tab(NEEDS)));
        out.extend(more(2, 2, self.steps_at, pages, "steps"));
        out
    }

    fn one(&self) -> Vec<Cell> {
        let mut out = vec![back()];
        let Some((_, l)) = self.now() else { return out };
        let Some(s) = l.steps.get(self.step) else { return out };
        let left = self.plan.crafts.get(self.step).copied().unwrap_or(0);
        let k = if left > 0 { left } else { s.crafts(s.from) };
        let v = if left > 0 { format!("{} 到 {} 級，大約做 {k} 個", s.from.max(self.rank.unwrap_or(1)), s.to) } else { format!("{} 到 {} 級，已經練過", s.from, s.to) };
        out.push(cell(0, 0, s.name.clone(), v, Look::Plain, Act::Seen).wide(3).still());
        for (n, (id, each)) in s.mats.iter().take(8).enumerate() {
            let (name, need) = (self.data.item(*id), each * k);
            let have = self.stock.get(&name).map_or(0, |s| s.0);
            let made = l.steps[..self.step].iter().any(|x| x.makes.is_some_and(|m| m.0 == *id));
            let v = if have >= need { format!("夠了，要 {need} 個") } else if made { format!("要 {need}，前面做的留著") } else { format!("要 {need}，有 {have}") };
            let c = cell(n as i32 % 3, n as i32 / 3 + 1, brief(&name, 8), v, Look::Plain, Act::Seen).still();
            out.push(if have >= need { c.icon(paint::DONE, Tone::Good) } else { c });
        }
        out
    }

    fn needs(&self) -> Vec<Cell> {
        let all = self.plan.needs.iter().enumerate().map(|(i, n)| {
            let c = cell(0, 0, brief(&n.name, 8), state(n), Look::Plain, Act::TradeNeed(i as u16));
            // 手上或別人那裡有的，按下去看在誰那裡
            let c = if self.stock.contains_key(&n.name) { c } else { c.still() };
            if n.short > 0 { c } else { c.icon(if n.make > 0 { paint::WRENCH } else { paint::DONE }, Tone::Good) }
        });
        let mut out = grid(all.collect(), self.needs_at, "needs");
        if self.plan.needs.is_empty() {
            out.push(cell(0, 0, "沒有要準備的材料", "這一段已經練完了", Look::Plain, Act::Seen).wide(3).still());
        }
        out.push(cell(0, 3, "所有人物材料", "背包、銀行加在一起", Look::Plain, Act::Tab(GOODS)));
        out
    }

    /// 新手先看，或這個專業做什麼用
    fn about(&self) -> Vec<Cell> {
        let all = if self.basics { intro().start.clone() } else { self.data.skills.get(self.skill).map_or(Vec::new(), |s| intro().about(s.id)) };
        let pages = all.len().div_ceil(TIPS).max(1);
        let mut out = vec![back()];
        for (n, (a, b)) in all.into_iter().skip(self.about_at % pages * TIPS).take(TIPS).enumerate() {
            out.push(cell(0, n as i32, a, b, Look::Plain, Act::Seen).wide(3).still());
        }
        out.extend(more(1, 3, self.about_at, pages, "about"));
        out.push(if self.basics { cell(0, 3, "選一個專業", "看介紹和路線", Look::Plain, Act::Tab(TRADES)) } else { cell(0, 3, "新手先看", "怎麼選、去哪裡學", Look::Plain, Act::TradeAbout(true)) });
        out
    }

    /// 六頁上面那一行
    fn says(&self) -> [String; 6] {
        let who = if self.who.is_empty() { String::new() } else { format!("{}：", self.goods.short(&self.who)) };
        let Some((s, l)) = self.now() else {
            let mut none: [String; 6] = Default::default();
            none[5] = "學生活技能之前先看這幾點".to_owned();
            return none;
        };
        let end = l.steps.last().map_or(0, |s| s.to);
        let route = match (self.rank, self.next().and_then(|i| l.steps.get(i))) {
            _ if s.gathers() => format!("{}：不用做東西，去採就會升", l.name),
            (Some(r), _) if r >= l.max => format!("{}：已經練到頂了", l.name),
            (Some(r), None) => format!("{}：{r} 級以後沒有省材料的做法，要做難一點的配方", l.name),
            (None, _) => format!("{}：還沒學或還沒登入這個角色，從 1 級算；數字都是大約", l.name),
            _ if end < l.max => format!("{}：路線只到 {end} 級；數字都是大約", l.name),
            _ => format!("{}：按一下看要什麼材料；數字都是大約", l.name),
        };
        let step = l.steps.get(self.step).map_or(String::new(), |s| note(s).unwrap_or_else(|| "升級要靠運氣，材料多準備一點比較保險".to_owned()));
        let needs = format!("{} 從 {} 級練到 {end} 級要的；扣掉自己和戰隊銀行有的", l.name, self.rank.unwrap_or(1).max(1));
        let skills = format!("{who}選一個專業，看幾級做什麼、要多少材料");
        let about = if self.basics { "學生活技能之前先看這幾點".to_owned() } else { format!("{}：做什麼用、材料哪裡來", s.name) };
        [skills, format!("{}：每個資料片分開練，選一個", s.name), route, step, needs, about]
    }
}

impl ControllerApp {
    /// 等級或材料有變、換了專業才重算
    pub(super) fn tick_trades(&mut self) {
        let g = &self.quest_guide.goods;
        let r = &mut self.s31_panel.route;
        if !r.tried {
            r.tried = true;
            if !cfg!(test) {
                r.data = Arc::new(Trades::read().unwrap_or_default());
            }
        }
        let v = g.version();
        if r.key.is_none_or(|k| k.0 != v) {
            (r.goods, r.who) = (g.data(), g.who());
            if !r.chosen {
                r.skill = r.data.skills.iter().position(|s| !s.gathers() && s.known(&r.goods, &r.who)).unwrap_or(0);
                r.line = r.best_line(r.skill);
            }
        }
        r.count(v);
    }

    /// 電腦上的選單用：全部專業、選到第幾個專業的第幾個資料片
    pub(crate) fn trade_now(&self) -> (Arc<Trades>, usize, usize, Option<u32>, &Plan) {
        let r = &self.s31_panel.route;
        (r.data.clone(), r.skill, r.line, r.rank, &r.plan)
    }

    pub(crate) fn trade_pick(&mut self, skill: usize, line: Option<usize>) {
        let r = &mut self.s31_panel.route;
        (r.chosen, r.skill) = (true, skill);
        r.line = line.unwrap_or_else(|| r.best_line(skill));
        self.tick_trades();
    }

    pub(super) fn trades_do(&mut self, act: Act) {
        match act {
            Act::Trade(i) => {
                self.trade_pick(usize::from(i), None);
                self.s31_panel.route.lines_at = 0;
            }
            Act::TradeLine(i) => self.trade_pick(self.s31_panel.route.skill, Some(usize::from(i))),
            Act::TradeNeed(i) => {
                if let Some(n) = self.s31_panel.route.plan.needs.get(usize::from(i)) {
                    self.s31_panel.shelf.look_at(&n.name);
                }
            }
            _ => {}
        }
        let r = &mut self.s31_panel.route;
        match act {
            Act::TradeStep(i) => r.step = usize::from(i),
            Act::Next("trades") => r.skills_at += 1,
            Act::Next("lines") => r.lines_at += 1,
            Act::Next("steps") => r.steps_at += 1,
            Act::Next("needs") => r.needs_at += 1,
            Act::TradeAbout(basics) => (r.basics, r.about_at) = (basics, 0),
            Act::Next("about") => r.about_at += 1,
            _ => {}
        }
    }

    /// 專業、資料片、路線、單一段、材料總表、介紹
    pub(super) fn trade_pages(&self) -> [Vec<Cell>; 6] {
        let r = &self.s31_panel.route;
        [r.list(), r.lines(), r.route(), r.one(), r.needs(), r.about()]
    }

    pub(super) fn trade_lines(&self) -> [String; 6] {
        self.s31_panel.route.says()
    }

    pub(super) fn snapshot_trades(&mut self) {
        let r = &mut self.s31_panel.route;
        (r.tried, r.data, r.key) = (true, Arc::new(Trades::sample()), None);
        self.tick_trades();
        self.s31_panel.route.step = 3;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(skill: usize, line: usize) -> Route {
        let g = crate::goods::Goods::default();
        g.sample();
        let mut r = Route { data: Arc::new(Trades::sample()), goods: g.data(), who: g.who(), skill, line, ..Default::default() };
        r.count(1);
        r
    }

    #[test]
    fn learned_ones_come_first() {
        let r = route(0, 0);
        let p = r.list();
        assert_eq!((p[0].label.as_str(), p[0].act), ("新手先看", Some(Act::TradeAbout(true))));
        assert_eq!((p[1].label.as_str(), p[1].value.as_str(), p[1].icon.is_some()), ("裁縫", "學會了，45 / 300 級", true));
        assert_eq!(p[2].label, "附魔");
        assert!(p.iter().any(|c| c.act == Some(Act::Next("trades"))) && p.iter().any(|c| c.act == Some(Act::Tab(GOODS))));
        let l = r.lines();
        assert_eq!((l[0].label.as_str(), l[0].value.as_str(), l[1].label.as_str(), l[1].value.as_str()), ("艾澤拉斯", "45 / 300 級", "庫爾提拉斯", "還沒學"));
    }

    #[test]
    fn says_what_to_make_now() {
        let r = route(0, 0);
        let p = r.route();
        assert_eq!((p[1].icon.unwrap().0, p[1].value.as_str()), (paint::DONE, "1 到 40 級，已經練過"));
        assert!(p[2].look == Look::On && p[2].value.starts_with("現在做這個：到 75 級，大約 "), "{}", p[2].value);
        assert_eq!(p[4].icon.unwrap().0, paint::PAPER);
        assert!(p.iter().any(|c| c.act == Some(Act::Tab(NEEDS)) && c.value.starts_with("還差 ")));
        // 換一頁之後，等級沒變就留在那一頁
        let mut r = route(0, 0);
        r.steps_at = 1;
        r.count(2);
        assert_eq!((r.steps_at, r.route()[1].label.as_str()), (1, "測試絲綢手套"));
        let r = route(0, 1);
        assert!(r.says()[2].contains("還沒學") && r.route()[1].look == Look::On);
    }

    #[test]
    fn one_step_lists_its_materials() {
        let mut r = route(0, 0);
        r.step = 3;
        let p = r.one();
        assert_eq!((p[1].label.as_str(), p.len()), ("名字特別長的一種測試用成品披肩", 6));
        assert!(p[2].value.ends_with("前面做的留著") && r.says()[3].contains("圖樣"));
        r.step = 4;
        assert!(r.says()[3].contains("135 級才教"));
        let n = r.needs();
        assert!(n[0].value.starts_with("還差") && n.iter().any(|c| c.value.ends_with("一天一次")));
        assert!(n.iter().filter(|c| c.act.is_none()).all(|c| !r.stock.contains_key(&c.label)));
    }

    #[test]
    fn gathering_has_tips_instead() {
        let r = route(1, 0);
        let p = r.route();
        assert_eq!((p[1].label.as_str(), p[1].span), ("到「艾澤拉斯」的地圖採草", 3));
        assert!(p.iter().any(|c| c.act == Some(Act::Tab(LIFE))));
        let fish = r.data.skills.iter().position(|s| s.id == 356).unwrap();
        assert!(route(fish, 0).route().iter().any(|c| c.act == Some(Act::Tab(FISHING))));
    }

    #[test]
    fn introduces_a_skill() {
        let mut r = route(0, 0);
        let p = r.about();
        assert!(p.len() == 5 && p[1].label == "做什麼用" && p[1].value.contains("布甲") && r.says()[5].starts_with("裁縫"));
        assert_eq!(p[4].act, Some(Act::TradeAbout(true)));
        r.basics = true;
        let p = r.about();
        assert!(p.len() == 6 && p.iter().any(|c| c.act == Some(Act::Next("about"))) && r.says()[5].contains("之前先看"));
        r.about_at = 1;
        assert_eq!(r.about().len(), 5);
    }

    #[test]
    fn works_without_the_file() {
        let mut r = Route::default();
        r.count(1);
        assert!(r.list().iter().any(|c| c.value.contains("trades.json")));
        assert_eq!((r.lines().len(), r.route().len(), r.one().len()), (1, 1, 1));
        assert!(r.needs().iter().any(|c| c.act == Some(Act::Back)));
    }

    #[test]
    fn short_enough_to_fit() {
        let n = Need { need: 1200, short: 1100, others: 1340, ..Default::default() };
        assert_eq!(state(&n), "還差 1100，別人有 1340");
        assert_eq!(state(&Need { others: 0, ..n.clone() }), "還差 1100（要 1200）");
        assert_eq!(state(&Need { short: 0, make: 30, ..n }), "自己先做 30 個");
        assert_eq!(brief("名字特別長的一種材料", 8).chars().count(), 8);
    }
}
