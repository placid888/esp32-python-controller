//! S31 的「遊戲介面」頁：重新抓座標、重新載入、把一個角色的排列存成標準、套用到別的角色、換回原本的。

use super::*;
use crate::layout_std::{Saved, What};

pub(super) struct Info<'a> {
    pub saved: &'a Saved,
    /// 遊戲裡現在是誰
    pub who: Option<&'a str>,
    pub asked: Option<What>,
    pub busy: Option<What>,
    /// 按了，正在等按鍵連線
    pub waiting: Option<What>,
    /// 現在不能動介面的原因
    pub locked: Option<&'a str>,
    pub searching: bool,
}

pub(super) fn reload_cell(i: &Info, col: i32, row: i32) -> Cell {
    button(i, (col, row), What::Reload, "重新載入遊戲介面", "色塊還是怪怪的時候用", None)
}

fn button(i: &Info, (col, row): (i32, i32), w: What, label: &str, tip: &str, off: Option<&str>) -> Cell {
    let act = Act::Layout(w);
    if i.busy == Some(w) {
        cell(col, row, "正在處理…", "遊戲會重新載入", Look::Off, act)
    } else if i.waiting == Some(w) {
        cell(col, row, "正在準備…", "按一下取消", Look::Ask, act)
    } else if let Some(why) = off.or(i.busy.map(|_| "還在處理上一個")) {
        cell(col, row, label, why, Look::Off, act)
    } else if i.asked == Some(w) {
        let sure = match w {
            What::Standard => "再按一次存成標準",
            What::Apply => "再按一次套用",
            What::Restore => "再按一次還原",
            What::Reload => "再按一次載入",
            What::Keys => "再按一次修正",
        };
        cell(col, row, sure, "遊戲會重新載入一次", Look::Ask, act)
    } else {
        cell(col, row, label, tip, Look::Plain, act)
    }
}

pub(super) fn page(i: &Info) -> Vec<Cell> {
    let s = i.saved;
    let own = i.who.is_some() && i.who == s.source.as_deref();
    let apply = match (&s.source, s.fresh) {
        (None, _) => Err("還沒有標準，先在排好的角色按「存成標準」"),
        (_, false) => Err("標準是舊版插件存的，要先重存一次"),
        _ if own => Err("這個角色就是標準"),
        (Some(n), true) => Ok(format!("換成和「{n}」一樣的排列")),
    };
    // 不知道是誰就讓他按，遊戲裡的插件會再看一次
    let undo = i.who.map_or(!s.before.is_empty(), |w| s.before.iter().any(|b| b == w));
    let who = i.who.map_or("把現在這個角色的排列存起來".to_owned(), |w| format!("把「{w}」現在的排列存起來"));
    vec![
        if i.searching {
            cell(0, 0, "正在找色塊…", "約兩秒", Look::Off, Act::Locate)
        } else {
            cell(0, 0, "重新抓座標", "技能不放、心跳斷掉時按這裡", Look::Plain, Act::Locate)
        }
        .wide(2),
        button(i, (2, 0), What::Reload, "重新載入介面", "抓不到再用，要按兩次", None),
        button(i, (0, 1), What::Apply, "套用標準介面", apply.as_deref().unwrap_or_default(), i.locked.or(apply.as_ref().err().copied())).wide(2),
        button(i, (2, 1), What::Restore, "換回原本介面", "這個角色套用前的樣子", i.locked.or((!undo).then_some("這個角色沒有套用過"))),
        button(i, (0, 2), What::Standard, "存成標準介面", &who, i.locked).wide(2),
        cell(2, 2, "一鍵檢查", "看還有什麼問題", Look::Plain, Act::Tab(CHECK)),
        cell(1, 3, "會一起換的", "快捷列、頭像、聊天等", Look::Plain, Act::Back).still(),
        cell(2, 3, "返回", "", Look::Plain, Act::Back),
    ]
}

impl ControllerApp {
    /// 給頁面看的；`f` 用完就丟
    pub(super) fn layout_info<T>(&self, f: impl FnOnce(&Info) -> T) -> T {
        let find = |ok: &dyn Fn(Act) -> bool| [What::Apply, What::Standard, What::Restore, What::Reload].into_iter().find(|w| ok(Act::Layout(*w)));
        let who = self.quest_guide.reminders.status().map(|s| s.name).filter(|n| !n.is_empty());
        f(&Info {
            saved: self.layout_std.saved(),
            who: who.as_deref(),
            asked: find(&|a| self.s31_panel.asked(a)),
            busy: self.layout_std.busy(),
            waiting: find(&|a| self.s31_panel.go.waiting(a)),
            locked: if self.layout_std.busy().is_some() { None } else { self.layout_refuse(What::Apply, self.panel_fishing()) },
            searching: self.locate.searching(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Saved {
        crate::layout_std::sample("標準角色", &["甲"])
    }

    fn info(saved: &Saved) -> Info<'_> {
        Info { saved, who: Some("甲"), asked: None, busy: None, waiting: None, locked: None, searching: false }
    }

    fn look(c: &[Cell], w: What) -> (Look, String) {
        c.iter().find(|c| c.act == Some(Act::Layout(w))).map(|c| (c.look, c.value.clone())).unwrap()
    }

    #[test]
    fn each_character_gets_what_it_can_use() {
        let s = saved();
        let c = page(&info(&s));
        assert!(look(&c, What::Apply).1.contains("標準角色"));
        assert_eq!((look(&c, What::Apply).0, look(&c, What::Restore).0), (Look::Plain, Look::Plain));
        let c = page(&Info { who: Some("標準角色"), ..info(&s) });
        assert_eq!((look(&c, What::Apply).0, look(&c, What::Restore).0, look(&c, What::Standard).0), (Look::Off, Look::Off, Look::Plain));
        let none = Saved::default();
        assert!(look(&page(&info(&none)), What::Apply).1.contains("還沒有標準"));
    }

    #[test]
    fn waits_for_its_turn() {
        let s = saved();
        let c = page(&Info { locked: Some("請先停止戰鬥循環"), ..info(&s) });
        assert_eq!((look(&c, What::Apply).0, look(&c, What::Standard).0, look(&c, What::Reload).0), (Look::Off, Look::Off, Look::Plain), "戰鬥循環在跑也能重新載入");
        let c = page(&Info { busy: Some(What::Apply), ..info(&s) });
        assert!([What::Apply, What::Standard, What::Restore, What::Reload].iter().all(|w| look(&c, *w).0 == Look::Off));
        let c = page(&Info { asked: Some(What::Standard), ..info(&s) });
        assert_eq!((look(&c, What::Standard).0, look(&c, What::Apply).0), (Look::Ask, Look::Plain));
    }
}
