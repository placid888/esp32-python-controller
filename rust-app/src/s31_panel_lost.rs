//! S31 的「抓不到色塊」警告：整頁紅色標題，一個大按鈕重新抓座標。抓回來就自己收掉。

use super::*;
use crate::strip_finder::Miss;
use crate::vision::Rect;

#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct LostTop {
    pub what: String,
    pub how: String,
    pub more: String,
}

/// 什麼時候換到警告頁、什麼時候收掉
#[derive(Default)]
pub(super) struct Pop(bool);

impl Pop {
    /// 回傳是不是剛跳出來
    pub fn step(&mut self, lost: bool, path: &mut Vec<usize>) -> bool {
        let was = std::mem::replace(&mut self.0, lost);
        if lost && !was {
            path.retain(|p| *p != LOST);
            path.push(LOST);
        } else if !lost && was {
            path.retain(|p| *p != LOST);
            if path.is_empty() {
                path.push(0);
            }
        }
        lost && !was
    }
}

pub(super) fn page(miss: Miss, win: Option<Rect>, busy: bool, live: bool, reload: Cell) -> (LostTop, Vec<Cell>) {
    let (what, how, more) = crate::locate::words(miss, win);
    let main = if busy {
        cell(0, 2, "正在找色塊…", "約兩秒", Look::Off, Act::Locate)
    } else {
        cell(0, 2, "重新抓座標並重新載入", "會把魔獸叫到最前面，找到後自動繼續", Look::Ask, Act::Locate)
    };
    let cells = vec![
        main.wide(2),
        reload,
        cell(0, 3, "停止戰鬥循環", if live { "按一下就停" } else { "沒有在跑" }, if live { Look::Plain } else { Look::Off }, Act::Combat),
        cell(1, 3, "一鍵檢查", "看還有什麼問題", Look::Plain, Act::Tab(CHECK)),
        cell(2, 3, "先不管", "恢復後會再提醒", Look::Plain, Act::Hush),
    ];
    (LostTop { what, how, more }, cells)
}

impl ControllerApp {
    pub(super) fn lost_page(&self) -> (LostTop, Vec<Cell>) {
        let miss = self.locate.alarm().unwrap_or(Miss::NoStrip);
        page(miss, crate::game_view::wow_rect(), self.locate.searching(), self.vision.is_combat_running(), self.layout_info(|i| layout::reload_cell(i, 2, 2)))
    }

    /// 在 S31 上面那一行說剛做的事
    pub(crate) fn panel_say(&mut self, m: String) {
        self.s31_panel.msg = Some((m, Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_out_once_and_goes_back() {
        let (mut p, mut path) = (Pop::default(), vec![FIGHT]);
        assert!(p.step(true, &mut path) && !p.step(true, &mut path));
        assert_eq!(path, [FIGHT, LOST]);
        go(&mut path, Act::Tab(CHECK));
        assert!(!p.step(false, &mut path));
        assert_eq!(path, [FIGHT, CHECK], "已經去看別頁就不要動他");
        let mut path = vec![LOST];
        p.step(true, &mut path);
        p.step(false, &mut path);
        assert_eq!(path, [0]);
    }

    fn reload() -> Cell {
        cell(2, 2, "", "", Look::Plain, Act::Layout(crate::layout_std::What::Reload))
    }

    #[test]
    fn the_big_button_searches() {
        let (top, cells) = page(Miss::Torn, None, false, true, reload());
        assert!(top.what.contains("擋住") && top.more.is_empty());
        let mut v = View::default();
        v.pages[LOST] = cells;
        assert_eq!(hit(&v, LOST, 500, 420), Some(Act::Locate));
        assert_eq!(hit(&v, LOST, 900, 520), Some(Act::Hush));
        assert_eq!(hit(&v, LOST, 250, 40), None, "沒有分頁列");
        v.pages[LOST] = page(Miss::Torn, None, true, true, reload()).1;
        assert_eq!(hit(&v, LOST, 500, 420), None, "正在找時不能再按");
    }
}
