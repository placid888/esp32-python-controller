//! 魔獸世界插件 `ESP32AssistBlocks` 安全比對與一鍵同步模組（Phase 17，1:1 移植自 Python `sync_addon_files`）。
//!
//! 安全原則：
//! - 只比對與複製 `.lua` / `.toc` / `.xml`，自動跳過 `ESP32AssistBlocks_Pending.lua`。
//! - 覆蓋任何遊戲目錄內的既有檔案前，強制先備份至 `backup_root/addon_backup_<ts>/`。
//! - 絕不刪除遊戲目錄裡既有的其他檔案或 `SavedVariables`。

use crate::config::candidate_repo_roots;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SKIP_FILES: &[&str] = &["esp32assistblocks_pending.lua"];

#[derive(Debug, Clone, Default)]
pub struct AddonSyncResult {
    pub updated_files: Vec<String>,
    pub backup_dir: Option<PathBuf>,
    pub needs_game_restart: bool,
    pub target_dir: PathBuf,
}

/// 尋找專案內的 `wow-addon/ESP32AssistBlocks` 來源目錄
pub fn find_project_addon_dir() -> Option<PathBuf> {
    for root in candidate_repo_roots() {
        let dir = root.join("wow-addon").join("ESP32AssistBlocks");
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

/// 尋找魔獸 `_retail_\Interface\AddOns\ESP32AssistBlocks` 安裝目錄
pub fn find_installed_addon_dir() -> Option<PathBuf> {
    crate::wow_paths::flavor_paths(&["_retail_"], &["Interface", "AddOns", "ESP32AssistBlocks"])
        .into_iter()
        .find(|p| p.is_dir())
}

fn is_syncable_addon_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let low = name.to_ascii_lowercase();
    if SKIP_FILES.contains(&low.as_str()) {
        return false;
    }
    low.ends_with(".lua") || low.ends_with(".toc") || low.ends_with(".xml")
}

/// 遊戲資料夾裡有幾個檔案和專案的不一樣（少的也算）
pub fn outdated(source_dir: &Path, game_addon_dir: &Path) -> usize {
    let files = std::fs::read_dir(source_dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_syncable_addon_file(p));
    files.filter(|p| p.file_name().is_some_and(|n| std::fs::read(p).ok() != std::fs::read(game_addon_dir.join(n)).ok())).count()
}

/// 將 `source_dir` 中與 `game_addon_dir` 內容不同的插件檔安全同步過去（覆蓋前強制先備份）
pub fn sync_addon_files(
    source_dir: &Path,
    game_addon_dir: &Path,
    backup_root: &Path,
) -> Result<AddonSyncResult, String> {
    if !source_dir.is_dir() {
        return Err(format!("找不到專案插件目錄：{}", source_dir.display()));
    }
    if !game_addon_dir.is_dir() {
        std::fs::create_dir_all(game_addon_dir)
            .map_err(|e| format!("無法建立遊戲插件目錄：{}", e))?;
    }

    let entries = std::fs::read_dir(source_dir)
        .map_err(|e| format!("無法讀取專案插件目錄：{}", e))?;

    let mut result = AddonSyncResult {
        target_dir: game_addon_dir.to_path_buf(),
        ..Default::default()
    };

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let candidate_backup_dir = backup_root.join(format!("addon_backup_{}", ts));

    for entry in entries.flatten() {
        let src = entry.path();
        if !is_syncable_addon_file(&src) {
            continue;
        }
        let Some(fname) = src.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let dst = game_addon_dir.join(fname);
        let src_bytes = std::fs::read(&src)
            .map_err(|e| format!("讀取專案插件檔 {} 失敗：{}", fname, e))?;

        if dst.is_file() {
            if let Ok(dst_bytes) = std::fs::read(&dst) {
                if dst_bytes == src_bytes {
                    continue; // 內容完全一致，無須覆蓋
                }
            }
            // 覆蓋舊檔前強制先備份
            if result.backup_dir.is_none() {
                std::fs::create_dir_all(&candidate_backup_dir)
                    .map_err(|e| format!("建立插件備份目錄失敗：{}", e))?;
                result.backup_dir = Some(candidate_backup_dir.clone());
            }
            let backup_file = candidate_backup_dir.join(fname);
            std::fs::copy(&dst, &backup_file)
                .map_err(|e| format!("備份舊插件檔 {} 失敗（已中止覆蓋）：{}", fname, e))?;
        } else {
            // 新檔案不會被 /reload 載入，提醒需重開遊戲
            result.needs_game_restart = true;
        }

        if fname.to_ascii_lowercase().ends_with(".toc") {
            result.needs_game_restart = true;
        }

        std::fs::write(&dst, &src_bytes)
            .map_err(|e| format!("寫入遊戲插件檔 {} 失敗：{}", fname, e))?;
        result.updated_files.push(fname.to_owned());
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_addon_files_backs_up_changed_skips_pending_and_flags_toc() {
        let dir = std::env::temp_dir().join("esp32_rust_addon_sync_test");
        let _ = std::fs::remove_dir_all(&dir);
        let src = dir.join("src");
        let dst = dir.join("dst");
        let bak = dir.join("backups");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();

        std::fs::write(src.join("Core.lua"), "-- v2").unwrap();
        std::fs::write(src.join("ESP32AssistBlocks.toc"), "## Version: 4.5").unwrap();
        std::fs::write(src.join("ESP32AssistBlocks_Pending.lua"), "-- should skip").unwrap();

        std::fs::write(dst.join("Core.lua"), "-- v1").unwrap();
        std::fs::write(dst.join("ESP32AssistBlocks.toc"), "## Version: 4.5").unwrap();

        let res = sync_addon_files(&src, &dst, &bak).expect("同步應成功");
        assert_eq!(res.updated_files, vec!["Core.lua".to_owned()]);
        assert!(!res.needs_game_restart);
        assert!(res.backup_dir.as_ref().unwrap().join("Core.lua").is_file());
        assert!(!dst.join("ESP32AssistBlocks_Pending.lua").exists());
        assert_eq!(std::fs::read_to_string(dst.join("Core.lua")).unwrap(), "-- v2");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
