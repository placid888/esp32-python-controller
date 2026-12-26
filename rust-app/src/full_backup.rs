//! 完整備份：把主控台的全部設定（角色、介面、釣魚、自訂技能表）存成一個檔案，改壞了能整份還原，
//! 也能把檔案放到另一台電腦的同一個資料夾還原。
//!
//! 檔案在設定檔旁邊的 `settings-backups/full/`。裡面有 S31 的配對碼，不要傳給別人。
//! 只還原認得的那幾個檔案；備份檔裡寫的名稱只拿來對照，不會當成路徑。

use crate::profile_admin::{create_envelope_backup, sha256_hex, validate_config_bytes, write_config_atomically};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const FORMAT: &str = "wow-controller-full-v1";
const CONFIG: &str = "config.json";
const LIMIT: u64 = 32 * 1024 * 1024;

/// 誰存的
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Me,
    Auto,
    /// 還原之前自動存的
    Undo,
}

impl Kind {
    const ALL: [(Self, &'static str); 3] = [(Self::Me, "me"), (Self::Auto, "auto"), (Self::Undo, "undo")];

    fn id(self) -> &'static str {
        Self::ALL.iter().find(|k| k.0 == self).map_or("me", |k| k.1)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Me => "自己存的",
            Self::Auto => "自動存的",
            Self::Undo => "還原前存的",
        }
    }

    /// 自己存的不會自動刪
    fn keep(self) -> usize {
        match self {
            Self::Me => usize::MAX,
            Self::Auto => 14,
            Self::Undo => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// 20261227213005：什麼時候存的，也拿來當編號
    pub stamp: u64,
    pub kind: Kind,
    path: PathBuf,
}

impl Item {
    fn read(path: PathBuf) -> Option<Self> {
        let name = path.file_name()?.to_str()?.strip_prefix("full-")?.strip_suffix(".json")?;
        let (kind, at) = name.split_once('-')?;
        let kind = Kind::ALL.iter().find(|k| k.1 == kind)?.0;
        let stamp = (at.len() == 14 && at.bytes().all(|b| b.is_ascii_digit())).then(|| at.parse().ok())??;
        Some(Self { stamp, kind, path })
    }

    /// 12 月 27 日 21:30
    pub fn when(&self) -> String {
        let s = self.stamp;
        format!("{} 月 {} 日 {:02}:{:02}", s / 100_000_000 % 100, s / 1_000_000 % 100, s / 10_000 % 100, s / 100 % 100)
    }

    /// 哪一天，例如 20261227
    pub fn day(&self) -> u64 {
        self.stamp / 1_000_000
    }
}

pub fn stamp_now() -> u64 {
    let (y, mo, d, h, mi, s) = crate::class_logic::local_now();
    [mo as u64, d as u64, h as u64, mi as u64, s as u64].iter().fold(y as u64, |a, v| a * 100 + v)
}

/// 新的在前
pub fn list(dir: &Path) -> Vec<Item> {
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Item::read(e.path())).collect();
    v.sort_by(|a, b| b.stamp.cmp(&a.stamp));
    v
}

/// 要一起存的檔案：（存在備份裡的名稱, 在哪裡）；第一個一定是 config.json
pub struct Files(pub Vec<(&'static str, PathBuf)>);

impl Files {
    /// `config`：正在用的 config.json
    pub fn of(config: &Path) -> Self {
        let near = |n: &str| config.with_file_name(n);
        let mut v = vec![(CONFIG, config.to_owned()), ("custom_spellbook.json", near("custom_spellbook.json")), ("guide_state.json", near("guide_state.json"))];
        v.extend(crate::config::rust_ui_prefs_path().map(|p| ("rust_ui_prefs.json", p)));
        v.extend(crate::fishing::fishing_ui_config_path().map(|p| ("fishing.json", p)));
        Self(v)
    }

    fn config(&self) -> Result<&Path, String> {
        self.0.first().filter(|f| f.0 == CONFIG).map(|f| f.1.as_path()).ok_or_else(|| "找不到 config.json".to_owned())
    }

    pub fn save(&self, dir: &Path, kind: Kind, stamp: u64) -> Result<Item, String> {
        let mut files = Map::new();
        for (name, path) in &self.0 {
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                // 沒用過的功能就沒有那個檔案
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && *name != CONFIG => continue,
                Err(e) => return Err(format!("讀不到 {name}：{e}")),
            };
            check(name, &text)?;
            files.insert((*name).to_owned(), json!({ "sha256": sha256_hex(text.as_bytes()), "text": text }));
        }
        let body = serde_json::to_string(&json!({ "format": FORMAT, "stamp": stamp, "files": files })).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("無法建立備份資料夾：{e}"))?;
        let path = dir.join(format!("full-{}-{stamp:014}.json", kind.id()));
        if path.exists() {
            return Err("剛剛才存過，過一秒再按".to_owned());
        }
        replace(&path, &body)?;
        // 讀回來對一次，確定真的能用
        open(&path)?;
        for old in list(dir).into_iter().filter(|i| i.kind == kind).skip(kind.keep()) {
            let _ = std::fs::remove_file(old.path);
        }
        Ok(Item { stamp, kind, path })
    }

    /// 還原一份；先把現在的存起來。全部檢查過才開始寫
    pub fn restore(&self, dir: &Path, item: &Item, now: u64) -> Result<(), String> {
        let saved = open(&item.path)?;
        let config = self.config()?;
        let new = saved.iter().find(|f| f.0 == CONFIG).ok_or("備份裡沒有角色設定")?;
        self.save(dir, Kind::Undo, now).map_err(|e| format!("還原前要先備份現在的設定，但{e}"))?;
        let old = std::fs::read(config).map_err(|e| format!("讀不到 config.json：{e}"))?;
        // 和電腦上「還原設定」用同一種安全備份，那裡也找得到
        if let Some(d) = dir.parent() {
            create_envelope_backup(config, d)?;
        }
        write_config_atomically(config, new.1.as_bytes(), &sha256_hex(&old))?;
        for (name, path) in &self.0[1..] {
            if let Some((_, text)) = saved.iter().find(|f| f.0 == *name) {
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                replace(path, text).map_err(|e| format!("角色設定已還原，但 {name} 沒有：{e}"))?;
            }
        }
        Ok(())
    }
}

fn check(name: &str, text: &str) -> Result<(), String> {
    if name == CONFIG {
        return validate_config_bytes(text.as_bytes()).map(drop);
    }
    serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).map(drop).map_err(|e| format!("{name} 讀不懂：{e}"))
}

/// 先寫旁邊再換過去，寫到一半斷電也不會弄壞舊的
fn replace(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("寫不進去：{e}")
    })
}

/// 讀一份備份；有一點不對就整份不用
fn open(path: &Path) -> Result<Vec<(String, String)>, String> {
    if std::fs::metadata(path).map_err(|e| format!("讀不到備份：{e}"))?.len() > LIMIT {
        return Err("備份檔太大，不像是主控台存的".to_owned());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("讀不到備份：{e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| "備份檔壞了，讀不懂".to_owned())?;
    if v["format"] != FORMAT {
        return Err("這不是主控台的完整備份".to_owned());
    }
    let mut out = Vec::new();
    for (name, f) in v["files"].as_object().into_iter().flatten() {
        let text = f["text"].as_str().ok_or("備份檔少了內容")?;
        if f["sha256"].as_str() != Some(sha256_hex(text.as_bytes()).as_str()) {
            return Err("備份檔被改過或壞了，不能用".to_owned());
        }
        check(name, text)?;
        out.push((name.clone(), text.to_owned()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(who: &str) -> String {
        format!(r#"{{"schema_version":4,"last_used":"{who}","profiles":{{"{who}":{{"selected_class":"hunter","selected_spec":"bm"}}}}}}"#)
    }

    fn setup(tag: &str) -> (PathBuf, Files) {
        let root = std::env::temp_dir().join(format!("full-backup-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(CONFIG), config("甲")).unwrap();
        std::fs::write(root.join("prefs.json"), r#"{"a":1}"#).unwrap();
        let f = Files(vec![(CONFIG, root.join(CONFIG)), ("rust_ui_prefs.json", root.join("prefs.json")), ("custom_spellbook.json", root.join("none.json"))]);
        (root, f)
    }

    #[test]
    fn everything_comes_back() {
        let (root, f) = setup("all");
        let dir = root.join("settings-backups").join("full");
        let item = f.save(&dir, Kind::Me, 20260102_030405).unwrap();
        assert_eq!((item.when().as_str(), item.day()), ("1 月 2 日 03:04", 20260102));
        assert!(f.save(&dir, Kind::Me, 20260102_030405).is_err(), "同一秒不會蓋掉");
        std::fs::write(root.join(CONFIG), config("乙")).unwrap();
        std::fs::write(root.join("prefs.json"), r#"{"a":2}"#).unwrap();
        f.restore(&dir, &item, 20260102_040000).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(CONFIG)).unwrap(), config("甲"));
        assert_eq!(std::fs::read_to_string(root.join("prefs.json")).unwrap(), r#"{"a":1}"#);
        assert!(!root.join("none.json").exists(), "本來就沒有的不會跑出來");
        // 還原錯了還能回到還原前
        let all = list(&dir);
        assert_eq!(all.iter().map(|i| i.kind).collect::<Vec<_>>(), [Kind::Undo, Kind::Me]);
        f.restore(&dir, &all[0], 20260102_050000).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(CONFIG)).unwrap(), config("乙"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 用這台電腦真的設定存一份到暫存資料夾，讀回來對；`FULL_CONFIG`＝config.json 的位置
    #[test]
    #[ignore = "要有真的設定檔"]
    fn real_settings_can_be_saved() {
        let f = Files::of(Path::new(&std::env::var("FULL_CONFIG").unwrap()));
        let dir = std::env::temp_dir().join(format!("s31-full-real-{}", std::process::id()));
        let item = f.save(&dir, Kind::Me, stamp_now());
        let names: Vec<_> = item.as_ref().map(|i| open(&i.path).unwrap().into_iter().map(|x| x.0).collect()).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        println!("{names:?}");
        assert!(names.len() >= 3, "{item:?}");
    }

    #[test]
    fn a_damaged_file_changes_nothing() {
        let (root, f) = setup("bad");
        let dir = root.join("full");
        let item = f.save(&dir, Kind::Me, 20260102_030405).unwrap();
        let text = std::fs::read_to_string(&item.path).unwrap();
        std::fs::write(root.join(CONFIG), config("乙")).unwrap();
        for bad in [text.replace("甲", "丙"), text.chars().take(120).collect(), "{}".to_owned()] {
            std::fs::write(&item.path, bad).unwrap();
            assert!(f.restore(&dir, &item, 20260102_040000).is_err());
            assert_eq!(std::fs::read_to_string(root.join(CONFIG)).unwrap(), config("乙"));
        }
        assert_eq!(list(&dir).len(), 1, "還沒開始還原，不用多存一份");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names_in_the_file_are_never_paths() {
        let (root, f) = setup("path");
        let dir = root.join("full");
        let item = f.save(&dir, Kind::Me, 20260102_030405).unwrap();
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&item.path).unwrap()).unwrap();
        v["files"]["../evil.json"] = json!({ "sha256": sha256_hex(b"{}"), "text": "{}" });
        std::fs::write(&item.path, v.to_string()).unwrap();
        f.restore(&dir, &item, 20260102_040000).unwrap();
        assert!(!root.join("evil.json").exists() && !root.parent().unwrap().join("evil.json").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_automatic_ones_are_cleared_but_not_yours() {
        let (root, f) = setup("old");
        let dir = root.join("full");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("full-me-x.json"), "別人的檔案").unwrap();
        for i in 0..20 {
            f.save(&dir, Kind::Auto, 20260101_000000 + i).unwrap();
            f.save(&dir, Kind::Me, 20260101_000000 + i).unwrap();
        }
        let n = |k| list(&dir).iter().filter(|i| i.kind == k).count();
        assert_eq!((n(Kind::Auto), n(Kind::Me)), (14, 20));
        assert_eq!(list(&dir)[0].stamp, 20260101_000019);
        assert!(dir.join("full-me-x.json").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
