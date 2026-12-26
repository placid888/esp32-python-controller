//! 「設定備份」：把主控台的全部設定存一份，改壞了按兩下就回來。每天第一次開主控台會自動存一份。

use super::*;
use crate::full_backup::{list, stamp_now, Files, Item, Kind};
use std::path::PathBuf;

/// 一頁幾份
const EACH: usize = 6;
/// 多久重新看一次資料夾
const LOOK: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Backups {
    list: Vec<Item>,
    looked: Option<Instant>,
    /// 今天的自動備份處理過了
    day: u64,
}

fn page(all: &[Item], at: usize, asked: impl Fn(u64) -> bool, restored: bool) -> Vec<Cell> {
    let mut out = vec![cell(2, 3, "返回", "", Look::Plain, Act::Back)];
    if restored {
        out.push(cell(0, 0, "設定已經還原", "請把電腦上的主控台關掉再打開；重開之前改的設定不會留下來", Look::Plain, Act::Seen).wide(3).still().icon(paint::DONE, Tone::Good));
        return out;
    }
    let last = all.first().map_or("還沒有備份過".to_owned(), |i| format!("上次 {}", i.when()));
    out.push(cell(0, 0, "馬上備份", last, Look::Plain, Act::Next("backup")));
    out.push(cell(1, 0, "每天會自動存一份", "只存在這台電腦；裡面有配對碼，不要傳給別人", Look::Plain, Act::Seen).wide(2).still());
    let pages = all.len().div_ceil(EACH).max(1);
    for (n, i) in all.iter().skip(at % pages * EACH).take(EACH).enumerate() {
        let (col, row) = (n as i32 % 3, n as i32 / 3 + 1);
        out.push(if asked(i.stamp) {
            cell(col, row, "再按一次還原", format!("回到 {}", i.when()), Look::Ask, Act::Restore(i.stamp))
        } else {
            cell(col, row, i.when(), format!("{}，按兩次還原", i.kind.name()), Look::Plain, Act::Restore(i.stamp))
        });
    }
    if all.is_empty() {
        out.push(cell(0, 1, "還沒有可以還原的", "按「馬上備份」存第一份", Look::Plain, Act::Seen).wide(3).still());
    }
    if pages > 1 {
        out.push(cell(1, 3, "更早的備份", format!("第 {} / {pages} 頁", at % pages + 1), Look::Plain, Act::Next("backups")));
    }
    out
}

impl ControllerApp {
    pub(crate) fn full_backup_dir(&self) -> Option<PathBuf> {
        Some(self.settings_backup_dir()?.join("full"))
    }

    /// 現在有哪些備份，新的在前
    pub(crate) fn full_backups(&self) -> &[Item] {
        &self.s31_panel.backups.list
    }

    fn look_backups(&mut self) {
        let dir = self.full_backup_dir();
        self.s31_panel.backups.list = dir.map(|d| list(&d)).unwrap_or_default();
        self.s31_panel.backups.looked = Some(Instant::now());
    }

    /// 每天自動存一份；資料夾裡多了別台電腦拿來的檔案也看得到
    pub(crate) fn tick_backups(&mut self) {
        if self.s31_panel.backups.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.look_backups();
        let today = stamp_now() / 1_000_000;
        if self.restored || std::mem::replace(&mut self.s31_panel.backups.day, today) == today {
            return;
        }
        if !self.full_backups().iter().any(|i| i.kind == Kind::Auto && i.day() == today) {
            if let Err(e) = self.full_backup(Kind::Auto) {
                self.push_log(format!("[設定備份] 今天的自動備份沒有成功：{e}"));
            }
        }
    }

    fn full_backup(&mut self, kind: Kind) -> Result<Item, String> {
        let (Some(cfg), Some(dir)) = (self.loaded_config.source_path.clone(), self.full_backup_dir()) else {
            return Err("找不到 config.json".to_owned());
        };
        // 現在的偏好先寫進檔案，存到的才是最新的
        self.save_ui_prefs();
        let done = Files::of(&cfg).save(&dir, kind, stamp_now());
        self.look_backups();
        done
    }

    pub(crate) fn backup_now(&mut self) -> String {
        if self.restored {
            return "剛還原過，請先重開主控台".to_owned();
        }
        match self.full_backup(Kind::Me) {
            Ok(i) => format!("備份好了：{}", i.when()),
            Err(e) => format!("備份失敗：{e}"),
        }
    }

    /// 現在能不能還原；不能就說為什麼
    fn restore_refuse(&self) -> Option<&'static str> {
        if self.restored {
            return Some("剛還原過，請先重開主控台");
        }
        self.config_admin_blocker().map(|_| "請先按「全部停止」，再來還原")
    }

    pub(crate) fn restore_asked(&self, stamp: u64) -> bool {
        self.s31_panel.asked(Act::Restore(stamp))
    }

    /// S31 與電腦上的還原鈕：第一次按只問，回傳 None
    pub(crate) fn restore_press(&mut self, stamp: u64) -> Option<String> {
        if let Some(m) = self.restore_refuse() {
            return Some(m.to_owned());
        }
        self.panel_confirm(Act::Restore(stamp)).then(|| self.restore_now(stamp))
    }

    fn restore_now(&mut self, stamp: u64) -> String {
        let (Some(cfg), Some(dir), Some(item)) = (self.loaded_config.source_path.clone(), self.full_backup_dir(), self.full_backups().iter().find(|i| i.stamp == stamp).cloned()) else {
            return "找不到這份備份".to_owned();
        };
        // 還原前會先把現在的樣子存一份，偏好要是最新的
        self.save_ui_prefs();
        match Files::of(&cfg).restore(&dir, &item, stamp_now()) {
            Ok(()) => {
                self.restored = true;
                self.selected_profile.clear();
                self.reload_config();
                self.refresh_eab_summary();
                self.look_backups();
                format!("已還原到 {}，請重開主控台", item.when())
            }
            Err(e) => {
                self.reload_config();
                format!("還原失敗：{e}")
            }
        }
    }

    pub(super) fn backup_page(&self) -> Vec<Cell> {
        page(self.full_backups(), self.s31_panel.backups_at, |s| self.restore_asked(s), self.restored)
    }

    /// 截圖用：只列名稱，沒有真的內容
    pub(super) fn snapshot_backups(&mut self) {
        let dir = std::env::temp_dir().join(format!("s31-backup-shot-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for n in ["auto-20260106080100", "me-20260105213000", "auto-20260105090200", "undo-20260104221500", "auto-20260104100000", "auto-20260103120000", "me-20260102120000"] {
            let _ = std::fs::write(dir.join(format!("full-{n}.json")), "");
        }
        self.s31_panel.backups.list = list(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_takes_two_presses_and_then_waits() {
        let dir = std::env::temp_dir().join(format!("s31-backup-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 1..=8 {
            std::fs::write(dir.join(format!("full-auto-2026010{i}080000.json")), "").unwrap();
        }
        let all = list(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let one = |p: &[Cell]| p.iter().filter(|c| matches!(c.act, Some(Act::Restore(_)))).count();
        let p = page(&all, 0, |s| s == all[1].stamp, false);
        assert_eq!((one(&p), p.iter().filter(|c| c.look == Look::Ask).count()), (6, 1));
        assert!(p.iter().any(|c| c.label == all[0].when() && c.value == format!("{}，按兩次還原", Kind::Auto.name())), "{p:?}");
        assert_eq!(one(&page(&all, 1, |_| false, false)), 2);
        assert_eq!(one(&page(&all, 0, |_| false, true)), 0, "重開之前不能再還原");
        assert_eq!(page(&[], 0, |_| false, false).len(), 4);
    }
}
