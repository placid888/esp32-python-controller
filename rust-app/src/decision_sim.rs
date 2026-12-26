//! 小型遊戲模型：公共冷卻、400 毫秒佇列（只記最後按的一個）、冷卻、資源與網路延遲，
//! 用真正的 `DecisionEngine` 跑，比較有沒有技能回報的差別。數字只代表這個模型，不是遊戲實測。

use super::*;

const QUEUE: u64 = 400;
/// 主控台送出 → 遊戲收到（實戰紀錄中位數約 67 毫秒）
const SEND: u64 = 67;
/// 遊戲發生 → 主控台在畫面上看到
const SEE: u64 = 60;

#[derive(Clone)]
struct Spell {
    node: &'static str,
    cd: u64,
    cost: f64,
    /// 遊戲裡放不出來：0 可以放，其他是原因；255 不說原因
    broken: u8,
    /// 從第幾毫秒起放不出來
    from: u64,
}

fn spell(node: &'static str, cd: u64, cost: f64) -> Spell {
    Spell { node, cd, cost, broken: 0, from: 0 }
}

struct Game {
    spells: Vec<Spell>,
    ready: Vec<u64>,
    power: f64,
    regen: f64,
    gcd: u64,
    gcd_end: u64,
    queued: Option<usize>,
    casts: Vec<u32>,
}

impl Game {
    fn usable(&self, i: usize, t: u64) -> bool {
        self.ready[i] <= t && self.power >= self.spells[i].cost
    }

    fn cast(&mut self, i: usize, t: u64) -> Option<CastEvent> {
        let s = self.spells[i].clone();
        if !self.usable(i, t) {
            return None;
        }
        match s.broken {
            _ if t < s.from => {}
            0 => {}
            255 => return None,
            r => return Some(CastEvent::Bad(Some(s.node.into()), r)),
        }
        self.power -= s.cost;
        self.ready[i] = t + s.cd;
        self.gcd_end = t + self.gcd;
        self.casts[i] += 1;
        Some(CastEvent::Good(s.node.into()))
    }

    fn press(&mut self, i: usize, t: u64) -> Option<CastEvent> {
        if t >= self.gcd_end {
            return self.cast(i, t);
        }
        if self.gcd_end - t <= QUEUE {
            self.queued = Some(i);
        }
        None
    }
}

/// 換 3 組亂數各跑 `secs` 秒，回傳各技能平均放了幾次
fn play(spells: Vec<Spell>, regen: f64, timing: (u32, u32, u32), feedback: bool, secs: u64) -> Vec<f64> {
    let mut sum = vec![0.0; spells.len()];
    for seed in 1..=3 {
        for (s, n) in sum.iter_mut().zip(once(spells.clone(), regen, timing, feedback, secs, seed)) {
            *s += f64::from(n) / 3.0;
        }
    }
    sum
}

fn once(spells: Vec<Spell>, regen: f64, timing: (u32, u32, u32), feedback: bool, secs: u64, seed: u64) -> Vec<u32> {
    let n = spells.len();
    let node = |s: &Spell| ColorNode { enabled: true, min_delay: timing.0, max_delay: timing.1, post_dispatch_cooldown_ms: timing.2, command: Some(crate::config::NodeCommand { action: "tap".into(), key: s.node.into() }), ..Default::default() };
    let mut nodes: BTreeMap<String, ColorNode> = spells.iter().map(|s| (s.node.to_owned(), node(s))).collect();
    nodes.insert("Node_Target".into(), ColorNode { enabled: true, ..Default::default() });
    let order: Vec<String> = spells.iter().map(|s| s.node.to_owned()).collect();
    let mut g = Game { ready: vec![0; n], casts: vec![0; n], spells, power: 100.0, regen, gcd: 1500, gcd_end: 0, queued: None };
    let mut e = DecisionEngine::with_seed(seed * 7919);
    let t0 = Instant::now();
    let mut keys: Vec<(u64, usize)> = Vec::new();
    let mut news: Vec<(u64, CastEvent)> = Vec::new();
    // 每一刻亮哪些燈，主控台晚一點才看得到
    let mut lamps: Vec<Vec<bool>> = Vec::new();
    for t in 0..secs * 1000 {
        g.power = (g.power + g.regen / 1000.0).min(100.0);
        if t == g.gcd_end {
            if let Some(i) = g.queued.take() {
                news.extend(g.cast(i, t).map(|e| (t + SEE, e)));
            }
        }
        while keys.first().is_some_and(|k| k.0 <= t) {
            let i = keys.remove(0).1;
            news.extend(g.press(i, t).map(|e| (t + SEE, e)));
        }
        lamps.push((0..n).map(|i| g.usable(i, t)).collect());
        if t % 25 != 0 || t < SEE {
            continue;
        }
        let now = t0 + Duration::from_millis(t);
        let (old, later) = std::mem::take(&mut news).into_iter().partition(|e| e.0 <= t);
        news = later;
        let old: Vec<(u64, CastEvent)> = old;
        e.feed(feedback, false, now, &old.into_iter().filter(|_| feedback).map(|e| e.1).collect::<Vec<_>>());
        let lit = &lamps[(t - SEE) as usize];
        let mut cond: BTreeMap<String, bool> = order.iter().cloned().zip(lit.iter().copied()).collect();
        cond.insert("Node_Target".into(), true);
        e.observe(now, &cond, &nodes, "auto", &order, false, &AoeModeConfig::default());
        if let Some(d) = e.poll_due(now) {
            keys.push((t + SEND, order.iter().position(|o| *o == d.node_name).unwrap()));
            e.complete_dispatch(now, &d.node_name);
        }
    }
    g.casts
}

const TUNED: (u32, u32, u32) = (25, 60, 220);
const STOCK: (u32, u32, u32) = (180, 280, 400);

#[test]
fn important_skills_are_not_pushed_out() {
    // 兩個有冷卻的重要技能，加一個隨時能放的填充技
    let kit = || vec![spell("Skill_1", 9_000, 0.0), spell("Skill_2", 15_000, 0.0), spell("Skill_3", 0, 0.0)];
    for timing in [TUNED, STOCK] {
        let (old, new) = (play(kit(), 0.0, timing, false, 400), play(kit(), 0.0, timing, true, 400));
        println!("冷卻技能 {timing:?}：沒有回報 {old:?}　有回報 {new:?}");
        assert!(new[0] + new[1] >= old[0] + old[1] - 1.0, "{timing:?} {old:?} {new:?}");
        assert!(new.iter().sum::<f64>() + 2.0 >= old.iter().sum(), "總次數不能變少");
        if timing == TUNED {
            assert!(new[0] > old[0] * 1.1, "{old:?} {new:?}");
        }
    }
}

#[test]
fn a_skill_that_cannot_be_cast_makes_way() {
    for (why, least) in [(1, 150), (255, 110)] {
        for from in [0, 20_000] {
            let kit = || vec![Spell { broken: why, from, ..spell("Skill_1", 8_000, 0.0) }, spell("Skill_2", 0, 0.0)];
            let (old, new) = (play(kit(), 0.0, TUNED, false, 300), play(kit(), 0.0, TUNED, true, 300));
            println!("第 {} 秒起放不出來（{why}）：沒有回報 {old:?}　有回報 {new:?}", from / 1000);
            assert!(new[1] >= f64::from(least), "{why} {old:?} {new:?}");
        }
    }
}

#[test]
fn low_level_rogue_is_already_at_the_limit() {
    // 45 能量、每秒回 10：每 4.5 秒一次就是上限，怎麼按都一樣
    let kit = || vec![spell("Skill_1", 0, 45.0)];
    let (old, new) = (play(kit(), 10.0, TUNED, false, 300), play(kit(), 10.0, TUNED, true, 300));
    println!("低等盜賊：沒有回報 {old:?}　有回報 {new:?}");
    assert!((old[0] - new[0]).abs() <= 1.0 && new[0] >= 66.0);
}

#[test]
fn a_skill_that_stays_lit_does_not_starve_the_rest() {
    // 排第一又一直亮著的技能（例如沒設防連發的持續傷害）：後面的仍要輪得到
    let kit = || vec![spell("Skill_1", 0, 0.0), spell("Skill_2", 0, 0.0)];
    let (old, new) = (play(kit(), 0.0, TUNED, false, 300), play(kit(), 0.0, TUNED, true, 300));
    println!("一直亮著：沒有回報 {old:?}　有回報 {new:?}");
    assert!(new[1] >= 50.0, "{old:?} {new:?}");
}
