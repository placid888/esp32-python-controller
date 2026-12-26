//! S31 的「倒下原因」：被誰的哪一招打死、最後幾秒受了哪些傷害、下次怎麼避開。
//!
//! 資料來自遊戲自己寫的戰鬥紀錄，見 `combat_feed.rs`；遊戲還沒寫出來時先說明要等。

use super::report::{big, ReportTop};
use super::*;
use crate::combat_feed::{Death, MELEE};

/// 一下打掉這麼多百分比的血，就提醒別單挑
const HARD: u32 = 40;

/// 「被『狼』的『撕咬』打死」
pub(super) fn how(d: &Death) -> String {
    match (d.env, d.who.as_str(), d.spell.as_str()) {
        (true, _, s) => s.to_owned(),
        (_, "" | "nil", s) => format!("被「{s}」打死"),
        (_, w, MELEE) => format!("被「{w}」用普通攻擊打死"),
        (_, w, s) => format!("被「{w}」的「{s}」打死"),
    }
}

/// 下次怎麼避開，要緊的在前，最多兩句
pub(super) fn advice(d: &Death) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if d.env {
        let s = d.spell.as_str();
        out.push(
            if s.contains("摔") {
                "從高處下來先找坡道或樓梯；真的要跳，先跳到中間的平台"
            } else if s.contains("溺水") {
                "在水裡會出現呼吸條，剩一半就先浮上水面換氣"
            } else if s.contains("疲勞") {
                "離岸太遠會出現疲勞條，看到就馬上往回走"
            } else {
                "看到腳下冒火或變色就馬上走開，不要站著打"
            }
            .to_owned(),
        );
        return out;
    }
    if d.foes >= 3 {
        out.push(format!("同時有 {} 隻在打你：從最旁邊那隻開始，一次拉一隻", d.foes));
    }
    if d.cast {
        out.push(format!("「{}」要唸完才會放：看到牠在唸，就打斷或走開", d.spell));
    }
    if let Some((what, p)) = d.worst.as_ref().filter(|w| w.1 >= HARD) {
        out.push(format!("「{what}」一下就 {p}% 的血：先避開牠，升級或找人一起打"));
    }
    if d.foes == 2 {
        out.push("有兩隻一起打你：先集中打倒一隻，再打另一隻".to_owned());
    }
    out.push("血剩一半就先喝藥水或跑開，不要撐到快沒血".to_owned());
    out.truncate(2);
    out
}

/// 受傷來源最多列幾個
const ROWS: usize = 4;

/// `when`：哪一次；`wait`：遊戲還沒把紀錄寫出來
fn top(when: &str, d: Option<&Death>, wait: bool) -> ReportTop {
    let Some(d) = d else {
        let tips = if wait {
            ["遊戲大約三分鐘才寫一次紀錄，寫出來就會自動顯示在這裡", "可以先去跑屍體、復活，等一下再回來看"]
        } else {
            ["倒下之後，這裡會說是被誰、哪一招打死的，和下次怎麼避開", "一直沒有的話，在遊戲裡輸入 /eab combatlog on 打開戰鬥紀錄"]
        };
        let line = if wait { "等遊戲寫出紀錄…" } else { "最近沒有倒下的紀錄" };
        return ReportTop { head: "倒下原因".into(), line: line.into(), tips: tips.map(str::to_owned).to_vec(), ..Default::default() };
    };
    let max = d.rows.first().map_or(1, |r| r.2).max(1);
    let row = |(who, spell, sum, n): &(String, String, u64, u32)| {
        let by = if who.is_empty() || who == "nil" { String::new() } else { format!("　{who}") };
        (spell.clone(), (sum * 1000 / max) as i32, format!("{}　{n} 下{by}", big(*sum)))
    };
    ReportTop {
        head: format!("倒下原因　{when}"),
        line: format!("{}；倒下前 {:.0} 秒共受傷 {}", how(d), d.secs.max(1.0), big(d.total)),
        rows: d.rows.iter().take(ROWS).map(row).collect(),
        tips: advice(d),
        ..Default::default()
    }
}

/// 倒下原因按鈕
pub(super) fn entry(col: i32, d: Option<&Death>) -> Cell {
    let value = d.map_or("等遊戲寫出紀錄".to_owned(), |d| if d.who.is_empty() || d.who == "nil" { d.spell.clone() } else { d.who.clone() });
    cell(col, 3, "倒下原因", value, Look::Ask, Act::Tab(DEATH))
}

impl ControllerApp {
    /// 報告正在看的那一場有倒下就說那一場，不然說最近一次
    pub(super) fn death_page(&self, save: bool) -> (ReportTop, Vec<Cell>) {
        let log = &self.fight.log;
        let at = self.s31_panel.report_at % log.list.len().max(1);
        let feed = &self.s31_panel.feed;
        let head = match log.list.get(at).filter(|f| f.died) {
            Some(f) => {
                let when = if at == 0 { "上一場".to_owned() } else { format!("前 {} 場", at + 1) };
                top(&when, f.fate.as_ref(), f.waiting(feed))
            }
            None => {
                let d = feed.last_death();
                let when = d.as_ref().map_or(String::new(), |d| match ((crate::combat_feed::now() - d.0) / 60.0) as u32 {
                    0 => "剛剛".to_owned(),
                    m => format!("{m} 分鐘前"),
                });
                top(&when, d.as_ref().map(|d| &d.1), false)
            }
        };
        let mut cells = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
        if let Some(s) = self.active_profile_summary() {
            let key = &s.reflex_guard.lowhp_key;
            cells.push(cell(0, 3, "改保命按鍵", if key.is_empty() { "還沒設定".to_owned() } else { format!("現在是 {}", sets::key_name(key)) }, Look::Plain, Act::Tab(KEY_LIST)));
            cells.push(if key.is_empty() {
                cell(1, 3, "低血保命", "要先設定保命按鍵", Look::Off, Act::Guard("lowhp", true))
            } else if save {
                switch(1, 3, "低血保命", true, Act::Guard("lowhp", false))
            } else {
                cell(1, 3, "打開低血保命", "血太低時自動按保命技能", Look::Ask, Act::Guard("lowhp", true))
            });
        }
        (head, cells)
    }
}

/// 截圖用：自己編的
pub(super) fn sample() -> Death {
    let row = |s: &str, n, k| ("測試野狼".to_owned(), s.to_owned(), n, k);
    Death { who: "測試野狼".into(), spell: "撕咬".into(), total: 312, secs: 8.4, rows: vec![row("撕咬", 164, 2), row(MELEE, 118, 9), ("測試薩滿".into(), "閃電箭".into(), 30, 1)], foes: 3, cast: true, worst: Some(("測試野狼的撕咬".into(), 44)), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_who_and_what_to_do() {
        let d = sample();
        let t = top("上一場", Some(&d), false);
        assert_eq!(t.line, "被「測試野狼」的「撕咬」打死；倒下前 8 秒共受傷 312");
        assert_eq!(t.rows[0], ("撕咬".into(), 1000, "164　2 下　測試野狼".into()));
        assert!(t.tips[0].contains("3 隻") && t.tips[1].contains("打斷"), "{:?}", t.tips);
        let d = Death { foes: 1, cast: false, spell: MELEE.into(), ..d };
        assert_eq!(how(&d), "被「測試野狼」用普通攻擊打死");
        assert!(advice(&d)[0].contains("44%"));
        assert_eq!(advice(&Death { worst: None, ..d }), ["血剩一半就先喝藥水或跑開，不要撐到快沒血"]);
    }

    #[test]
    fn falling_is_not_a_monster() {
        let d = Death { env: true, spell: "從高處摔下來".into(), total: 90, rows: vec![(String::new(), "從高處摔下來".into(), 90, 1)], ..Default::default() };
        let t = top("剛剛", Some(&d), false);
        assert_eq!((t.line.as_str(), t.rows[0].2.as_str(), t.tips.len()), ("從高處摔下來；倒下前 1 秒共受傷 90", "90　1 下", 1));
        assert!(t.tips[0].contains("坡道"));
    }

    #[test]
    fn says_when_there_is_nothing_yet() {
        assert!(top("", None, true).line.contains("等"));
        assert!(top("", None, false).tips[1].contains("combatlog"));
        assert_eq!(entry(0, None).value, "等遊戲寫出紀錄");
    }
}
