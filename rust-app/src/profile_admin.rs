//! Profile 管理與設定備份還原（對應 `python/profile_store.py` 的
//! select / create / rename / delete / select_character，以及 `python/settings_backup.py`）。
//!
//! 安全規則：
//! - 每次修改 `config.json` 前都先建立備份，備份失敗就不改原檔。
//! - 修改以 JSON DOM 進行，保留所有 Python 專屬欄位與原本的欄位順序。
//! - 寫入暫存檔 → `sync_all` → 寫入前再比對一次原檔雜湊（避免覆蓋 Python 版剛存的內容）→ 原子替換。
//! - 備份檔採 Python 相同的 `wow-controller-config-backup-v1` 信封格式（含 SHA-256），兩版可互相還原。

use crate::config::atomic_replace_file;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BACKUP_FORMAT: &str = "wow-controller-config-backup-v1";
const CONFIG_LIMIT: usize = 8 * 1024 * 1024;

/// 計算位元組的 SHA-256（小寫十六進位，與 Python `hashlib.sha256().hexdigest()` 相同）
pub fn sha256_hex(raw: &[u8]) -> String {
    let digest = Sha256::digest(raw);
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Profile 名稱規則（對齊 Python `validate_name`）：1–64 字、無控制字元、前後無空白
pub fn validate_profile_name(name: &str) -> Result<(), String> {
    let count = name.chars().count();
    if name.trim().is_empty()
        || name != name.trim()
        || count > 64
        || name.chars().any(|c| (c as u32) < 32)
    {
        return Err("名稱需為 1–64 字，且不能包含控制字元或前後空白".to_owned());
    }
    Ok(())
}

/// 手機設定檔管理指令：`{"op":"new","name":"新名稱"}`、`{"op":"rename","from":"舊","name":"新"}`、`{"op":"del","name":"名稱"}`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneProfileOp {
    New { name: String },
    Rename { from: String, name: String },
    Delete { name: String },
}

pub fn parse_phone_profile_op(arg: &str) -> Result<PhoneProfileOp, String> {
    let v: Value = serde_json::from_str(arg).map_err(|_| "設定檔指令格式錯誤".to_owned())?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let name = s("name").ok_or("缺少設定檔名稱")?;
    match v.get("op").and_then(Value::as_str) {
        Some("new") => Ok(PhoneProfileOp::New { name }),
        Some("rename") => Ok(PhoneProfileOp::Rename { from: s("from").ok_or("缺少原本的名稱")?, name }),
        Some("del") => Ok(PhoneProfileOp::Delete { name }),
        _ => Err("不認得的設定檔操作".to_owned()),
    }
}

/// 驗證一份設定檔內容是目前版本（schema_version 4 且至少有一個 Profile）
pub fn validate_config_bytes(raw: &[u8]) -> Result<Value, String> {
    if raw.len() > CONFIG_LIMIT {
        return Err("設定檔超過 8 MB".to_owned());
    }
    let text = std::str::from_utf8(raw).map_err(|e| format!("設定檔不是 UTF-8：{}", e))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let root: Value =
        serde_json::from_str(text).map_err(|e| format!("設定檔 JSON 格式無效：{}", e))?;
    if root.get("schema_version").and_then(Value::as_u64) != Some(4) {
        return Err("不是目前版本（schema_version = 4）的控制台設定檔".to_owned());
    }
    let has_profiles = root
        .get("profiles")
        .and_then(Value::as_object)
        .is_some_and(|m| !m.is_empty());
    if !has_profiles {
        return Err("設定檔內沒有任何 Profile".to_owned());
    }
    Ok(root)
}

fn iso_utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// 建立 Python 相容的信封備份（`settings-rust-<時間>.wowbackup.json`），建立後立即讀回驗證
pub fn create_envelope_backup(config: &Path, dir: &Path) -> Result<PathBuf, String> {
    let raw = std::fs::read(config)
        .map_err(|e| format!("無法讀取設定檔 {}：{}", config.display(), e))?;
    validate_config_bytes(&raw)?;
    let text = String::from_utf8(raw.clone()).map_err(|e| format!("設定檔不是 UTF-8：{}", e))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("無法建立備份資料夾 {}：{}", dir.display(), e))?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = dir.join(format!("settings-rust-{}.wowbackup.json", nanos));
    let envelope = json!({
        "format": BACKUP_FORMAT,
        "created": iso_utc_now(),
        "sha256": sha256_hex(&raw),
        "config_text": text,
    });
    let body = serde_json::to_string_pretty(&envelope)
        .map_err(|e| format!("序列化備份失敗：{}", e))?;
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("無法建立備份檔 {}：{}", path.display(), e))?;
    f.write_all(body.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("寫入備份檔失敗：{}", e))?;
    drop(f);

    if read_backup(&path)? != raw {
        return Err("備份讀回內容與原檔不符，請檢查磁碟".to_owned());
    }
    Ok(path)
}

/// 讀取備份並回傳原始設定檔位元組。
///
/// 支援兩種格式：Python／Rust 共用的 `.wowbackup.json` 信封（會檢查 SHA-256），
/// 以及 Rust 舊版存檔前自動建立的原始 `config.json` 複本。
pub fn read_backup(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("無法讀取備份：{}", e))?;
    if meta.len() as usize > CONFIG_LIMIT * 2 {
        return Err("備份檔過大".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("無法讀取備份：{}", e))?;
    let text = std::str::from_utf8(&bytes).map_err(|e| format!("備份不是 UTF-8：{}", e))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("備份 JSON 格式無效：{}", e))?;

    if value.get("format").and_then(Value::as_str) == Some(BACKUP_FORMAT) {
        let raw = value
            .get("config_text")
            .and_then(Value::as_str)
            .ok_or("備份缺少 config_text")?
            .as_bytes()
            .to_vec();
        if value.get("sha256").and_then(Value::as_str) != Some(sha256_hex(&raw).as_str()) {
            return Err("備份完整性檢查失敗；檔案可能已被修改".to_owned());
        }
        validate_config_bytes(&raw)?;
        return Ok(raw);
    }
    if value.get("schema_version").is_some() {
        validate_config_bytes(&bytes)?;
        return Ok(bytes);
    }
    Err("請選擇由本控制台建立的備份檔".to_owned())
}

/// 列出可還原的備份（共用信封備份＋Rust 自動備份），新到舊排序
pub fn list_restorable_backups(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let ok = p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".json"));
            if ok {
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                files.push((mtime, p));
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

pub(crate) fn write_config_atomically(config: &Path, body: &[u8], expected_hash: &str) -> Result<(), String> {
    let parent = config.parent().ok_or("無效的設定檔路徑")?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!("config.rust-admin-{}.tmp", nanos));
    let result = (|| {
        let mut f =
            std::fs::File::create(&tmp).map_err(|e| format!("建立暫存檔失敗：{}", e))?;
        f.write_all(body)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("寫入暫存檔失敗：{}", e))?;
        drop(f);
        let current = std::fs::read(config).map_err(|e| format!("讀取設定檔失敗：{}", e))?;
        if sha256_hex(&current) != expected_hash {
            return Err("設定檔剛被其他程式修改（可能是 Python 版），已取消，請重新操作".to_owned());
        }
        atomic_replace_file(&tmp, config)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// 套用一個修改函式到 `config.json`：先備份 → 修改 DOM → 原子寫回。回傳（備份路徑, 修改說明）
pub fn modify_config<F>(config: &Path, backup_dir: &Path, f: F) -> Result<(PathBuf, String), String>
where
    F: FnOnce(&mut Map<String, Value>) -> Result<String, String>,
{
    let raw = std::fs::read(config).map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let expected = sha256_hex(&raw);
    let mut root = validate_config_bytes(&raw)?;
    let obj = root.as_object_mut().ok_or("設定檔根節點必須是物件")?;
    let message = f(obj)?;

    // 與 Python `profile_store.write` 相同使用緊湊格式（檔案小約 60%），結尾補換行
    let mut body = serde_json::to_string(&root)
        .map_err(|e| format!("序列化設定檔失敗：{}", e))?;
    body.push('\n');
    validate_config_bytes(body.as_bytes())?;

    let backup = create_envelope_backup(config, backup_dir)?;
    write_config_atomically(config, body.as_bytes(), &expected)?;
    Ok((backup, message))
}

fn profiles_mut(root: &mut Map<String, Value>) -> Result<&mut Map<String, Value>, String> {
    root.get_mut("profiles")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "設定檔缺少 profiles".to_owned())
}

/// 設為目前使用的 Profile（寫入 `last_used`，Python 版下次啟動也會沿用）
pub fn select_profile(root: &mut Map<String, Value>, name: &str) -> Result<String, String> {
    if !profiles_mut(root)?.contains_key(name) {
        return Err(format!("Profile「{}」不存在", name));
    }
    root.insert("last_used".to_owned(), json!(name));
    Ok(format!("已切換為 Profile「{}」", name))
}

/// 複製目前 Profile 成新 Profile 並切換過去
pub fn create_profile(root: &mut Map<String, Value>, source: &str, name: &str) -> Result<String, String> {
    validate_profile_name(name)?;
    let profiles = profiles_mut(root)?;
    if profiles.contains_key(name) {
        return Err("名稱已存在".to_owned());
    }
    let copy = profiles
        .get(source)
        .cloned()
        .ok_or_else(|| format!("來源 Profile「{}」不存在", source))?;
    profiles.insert(name.to_owned(), copy);
    root.insert("last_used".to_owned(), json!(name));
    Ok(format!("已從「{}」複製出新 Profile「{}」", source, name))
}

/// 重新命名 Profile（保留原本順序）
pub fn rename_profile(root: &mut Map<String, Value>, old: &str, new: &str) -> Result<String, String> {
    validate_profile_name(new)?;
    let profiles = profiles_mut(root)?;
    if !profiles.contains_key(old) {
        return Err(format!("Profile「{}」不存在", old));
    }
    if new != old && profiles.contains_key(new) {
        return Err("名稱已存在".to_owned());
    }
    let renamed: Map<String, Value> = std::mem::take(profiles)
        .into_iter()
        .map(|(k, v)| if k == old { (new.to_owned(), v) } else { (k, v) })
        .collect();
    *profiles = renamed;
    root.insert("last_used".to_owned(), json!(new));
    Ok(format!("已將「{}」改名為「{}」", old, new))
}

/// 刪除 Profile（不能刪最後一個），刪除後切到第一個 Profile
pub fn delete_profile(root: &mut Map<String, Value>, name: &str) -> Result<String, String> {
    let profiles = profiles_mut(root)?;
    if profiles.len() <= 1 {
        return Err("不能刪除最後一個 Profile".to_owned());
    }
    if profiles.shift_remove(name).is_none() {
        return Err(format!("Profile「{}」不存在", name));
    }
    let next = profiles.keys().next().cloned().unwrap_or_default();
    root.insert("last_used".to_owned(), json!(next));
    Ok(format!("已刪除「{}」，目前改用「{}」", name, next))
}

/// 切換 Profile 的職業與專精（必須是設定檔裡已有的職業專精）
pub fn select_character(
    root: &mut Map<String, Value>,
    profile: &str,
    class_id: &str,
    spec_id: &str,
) -> Result<String, String> {
    let p = profiles_mut(root)?
        .get_mut(profile)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("Profile「{}」不存在", profile))?;
    let spec_exists = p
        .get("classes")
        .and_then(|c| c.get(class_id))
        .and_then(|c| c.get("specs"))
        .and_then(|s| s.get(spec_id))
        .is_some();
    if !spec_exists {
        return Err(format!("設定檔裡沒有 {} / {} 的專精資料", class_id, spec_id));
    }
    p.insert("selected_class".to_owned(), json!(class_id));
    p.insert("selected_spec".to_owned(), json!(spec_id));
    Ok(format!("已切換角色為 {} / {}", class_id, spec_id))
}

/// 列出設定檔中某 Profile 可選的（職業, 專精）
pub fn available_characters(root: &Value, profile: &str) -> Vec<(String, Vec<String>)> {
    let Some(classes) = root
        .get("profiles")
        .and_then(|p| p.get(profile))
        .and_then(|p| p.get("classes"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    classes
        .iter()
        .map(|(cid, c)| {
            let specs = c
                .get("specs")
                .and_then(Value::as_object)
                .map(|s| s.keys().cloned().collect())
                .unwrap_or_default();
            (cid.clone(), specs)
        })
        .collect()
}

/// 還原備份：先替目前設定建立安全備份，再原子覆寫。回傳安全備份路徑
pub fn restore_backup(config: &Path, backup: &Path, backup_dir: &Path) -> Result<PathBuf, String> {
    let raw = read_backup(backup)?;
    let current = std::fs::read(config).map_err(|e| format!("讀取設定檔失敗：{}", e))?;
    let expected = sha256_hex(&current);
    let safety = create_envelope_backup(config, backup_dir)?;
    write_config_atomically(config, &raw, &expected)?;
    Ok(safety)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_profile_op_parses() {
        assert_eq!(parse_phone_profile_op(r#"{"op":"new","name":"副本"}"#), Ok(PhoneProfileOp::New { name: "副本".into() }));
        assert_eq!(
            parse_phone_profile_op(r#"{"op":"rename","from":"A","name":"B"}"#),
            Ok(PhoneProfileOp::Rename { from: "A".into(), name: "B".into() })
        );
        assert_eq!(parse_phone_profile_op(r#"{"op":"del","name":"A"}"#), Ok(PhoneProfileOp::Delete { name: "A".into() }));
        assert!(parse_phone_profile_op(r#"{"op":"rename","name":"B"}"#).is_err());
        assert!(parse_phone_profile_op(r#"{"op":"zap","name":"B"}"#).is_err());
        assert!(parse_phone_profile_op("x").is_err());
    }

    fn sample() -> &'static str {
        r#"{"schema_version":4,"last_used":"B","profiles":{"B":{"selected_class":"hunter","selected_spec":"bm","classes":{"hunter":{"specs":{"bm":{},"mm":{}}}},"python_only":1},"A":{"selected_class":"hunter","selected_spec":"bm"}}}"#
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("esp32_profile_admin_{}", tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_python_hexdigest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn names_follow_python_rules() {
        assert!(validate_profile_name("主號").is_ok());
        assert!(validate_profile_name(" a").is_err());
        assert!(validate_profile_name("").is_err());
        assert!(validate_profile_name("a\tb").is_err());
        assert!(validate_profile_name(&"字".repeat(64)).is_ok());
        assert!(validate_profile_name(&"字".repeat(65)).is_err());
    }

    #[test]
    fn profile_operations_keep_order_and_python_fields() {
        let mut root: Value = serde_json::from_str(sample()).unwrap();
        let obj = root.as_object_mut().unwrap();
        create_profile(obj, "B", "C").unwrap();
        assert_eq!(obj["last_used"], "C");
        assert_eq!(obj["profiles"]["C"]["python_only"], 1);
        assert!(create_profile(obj, "B", "A").is_err(), "重複名稱要拒絕");

        rename_profile(obj, "B", "主號").unwrap();
        let keys: Vec<_> = obj["profiles"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, vec!["主號", "A", "C"], "改名要保留原本順序");

        select_character(obj, "主號", "hunter", "mm").unwrap();
        assert_eq!(obj["profiles"]["主號"]["selected_spec"], "mm");
        assert!(select_character(obj, "主號", "hunter", "sv").is_err());

        delete_profile(obj, "主號").unwrap();
        assert_eq!(obj["last_used"], "A");
        delete_profile(obj, "A").unwrap();
        assert!(delete_profile(obj, "C").is_err(), "不能刪最後一個");
    }

    #[test]
    fn modify_backup_and_restore_roundtrip() {
        let dir = temp_dir("roundtrip");
        let cfg = dir.join("config.json");
        std::fs::write(&cfg, sample()).unwrap();
        let backups = dir.join("settings-backups");

        let (backup, _) =
            modify_config(&cfg, &backups, |root| select_profile(root, "A")).unwrap();
        let after: Value = serde_json::from_slice(&std::fs::read(&cfg).unwrap()).unwrap();
        assert_eq!(after["last_used"], "A");
        assert_eq!(read_backup(&backup).unwrap(), sample().as_bytes());

        // 竄改備份內容要被 SHA-256 擋下
        let tampered = dir.join("tampered.wowbackup.json");
        let text = std::fs::read_to_string(&backup).unwrap().replace("\\\"B\\\"", "\\\"Z\\\"");
        std::fs::write(&tampered, text).unwrap();
        assert!(read_backup(&tampered).is_err());

        let safety = restore_backup(&cfg, &backup, &backups).unwrap();
        assert_eq!(std::fs::read(&cfg).unwrap(), sample().as_bytes());
        let safety_raw = read_backup(&safety).unwrap();
        let safety_val: Value = serde_json::from_slice(&safety_raw).unwrap();
        assert_eq!(safety_val["last_used"], "A", "安全備份要是還原前的內容");

        assert!(list_restorable_backups(&[backups]).len() >= 2);
    }

    #[test]
    fn invalid_change_does_not_touch_file() {
        let dir = temp_dir("invalid");
        let cfg = dir.join("config.json");
        std::fs::write(&cfg, sample()).unwrap();
        let backups = dir.join("b");
        assert!(modify_config(&cfg, &backups, |root| select_profile(root, "不存在")).is_err());
        assert_eq!(std::fs::read(&cfg).unwrap(), sample().as_bytes());
        assert!(!backups.exists(), "修改失敗時不應建立備份");
    }
}
