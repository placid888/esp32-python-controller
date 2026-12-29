//! 集中查詢 Rust 主控台、ESP32 韌體與魔獸遊戲 UI 插件（.toc）的版本資訊。
//! 與 Python 版 `version_info.py` 保持相同欄位語意，方便雙軌對照。

use crate::config::candidate_repo_roots;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const RUST_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PYTHON_BASELINE: &str = "v4.4.0 (58d4200)";

use crate::wow_paths::WOW_FLAVORS;

/// 預設魔獸主程式搜尋根目錄（與 Python `eab_sync.py` 一致）

#[derive(Debug, Clone)]
pub struct AppVersionInfo {
    pub rust_version: String,
    pub python_baseline: String,
    pub git_branch: String,
    pub git_commit: String,
    pub git_commit_date: String,
    pub git_dirty: Option<bool>,
    pub error: Option<String>,
}

/// 專案裡的 S31 韌體；板子上現在跑的版本由 `S31Probe` 問
#[derive(Debug, Clone)]
pub struct Esp32VersionInfo {
    pub firmware_version: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct InstalledAddonEntry {
    pub flavor: String,
    pub path: String,
    pub version: String,
    pub matched: bool,
}

#[derive(Debug, Clone)]
pub struct AddonVersionInfo {
    pub addon_name: String,
    pub repo_version: String,
    pub repo_interface: String,
    pub installed: Vec<InstalledAddonEntry>,
    pub all_synced: Option<bool>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct VersionSnapshot {
    pub app: AppVersionInfo,
    pub esp32: Esp32VersionInfo,
    pub addon: AddonVersionInfo,
}

#[derive(Debug, Default)]
pub struct TocFields {
    pub version: String,
    pub interface: String,
}

/// 解析 `.toc` 檔案標頭中的 `## Version:` 與 `## Interface:` 欄位。
pub fn parse_toc_text(text: &str) -> TocFields {
    let mut out = TocFields::default();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("##") else {
            continue;
        };
        let Some((key, val)) = rest.split_once(':') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "version" => out.version = val.trim().to_owned(),
            "interface" => out.interface = val.trim().to_owned(),
            _ => {}
        }
    }
    out
}

/// 從 S31 韌體的 `CMakeLists.txt` 讀 `set(PROJECT_VER "5.6")`
pub fn parse_project_ver(cmake: &str) -> Option<String> {
    let rest = cmake.split_once("set(PROJECT_VER")?.1.trim_start().strip_prefix('"')?;
    rest.split_once('"').map(|v| v.0.to_owned()).filter(|v| !v.is_empty())
}

fn run_git(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo_root).args(args);
    #[cfg(windows)]
    {
        // 視窗程式模式下呼叫 git 不要閃出命令視窗（CREATE_NO_WINDOW）
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .output()
        .map_err(|err| format!("無法執行 git：{}", err))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("git 退出碼：{:?}", output.status.code())
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn collect_app_info(repo_root: &Path) -> AppVersionInfo {
    let branch = run_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let commit = run_git(repo_root, &["rev-parse", "--short", "HEAD"]);
    let commit_date = run_git(repo_root, &["show", "-s", "--format=%ci", "HEAD"]);
    let dirty = run_git(repo_root, &["status", "--porcelain"]).map(|s| !s.is_empty());

    let mut errors = Vec::new();
    let git_branch = match branch {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            "未知".to_owned()
        }
    };
    let git_commit = match commit {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            "未知".to_owned()
        }
    };

    AppVersionInfo {
        rust_version: RUST_APP_VERSION.to_owned(),
        python_baseline: PYTHON_BASELINE.to_owned(),
        git_branch,
        git_commit,
        git_commit_date: commit_date.unwrap_or_else(|_| "未知".to_owned()),
        git_dirty: dirty.ok(),
        error: if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        },
    }
}

pub fn collect_esp32_info_in(roots: &[PathBuf]) -> Esp32VersionInfo {
    let found = roots
        .iter()
        .find_map(|r| std::fs::read_to_string(r.join("esp32-s31-waker").join("CMakeLists.txt")).ok().and_then(|s| parse_project_ver(&s)));
    Esp32VersionInfo {
        error: found.is_none().then(|| "找不到 esp32-s31-waker/CMakeLists.txt 裡的版本".to_owned()),
        firmware_version: found.unwrap_or_else(|| "未知".to_owned()),
    }
}

pub fn collect_addon_info_in(roots: &[PathBuf], extra_wow_roots: &[PathBuf]) -> AddonVersionInfo {
    let mut info = AddonVersionInfo {
        addon_name: "ESP32AssistBlocks".to_owned(),
        repo_version: "未偵測".to_owned(),
        repo_interface: "未知".to_owned(),
        installed: Vec::new(),
        all_synced: None,
        error: None,
    };

    let mut repo_toc = None;
    for root in roots {
        let candidate = root
            .join("wow-addon")
            .join("ESP32AssistBlocks")
            .join("ESP32AssistBlocks.toc");
        if candidate.is_file() {
            repo_toc = Some(candidate);
            break;
        }
    }

    match repo_toc {
        Some(toc) => match std::fs::read_to_string(&toc) {
            Ok(text) => {
                let parsed = parse_toc_text(&text);
                info.repo_version = if parsed.version.is_empty() {
                    "未知".to_owned()
                } else {
                    parsed.version
                };
                info.repo_interface = if parsed.interface.is_empty() {
                    "未知".to_owned()
                } else {
                    parsed.interface
                };
            }
            Err(err) => info.error = Some(format!("讀取專案 .toc 失敗：{}", err)),
        },
        None => info.error = Some("找不到 wow-addon/ESP32AssistBlocks/ESP32AssistBlocks.toc".to_owned()),
    }

    // 掃描本機魔獸目錄中已安裝的插件版本
    let mut seen = HashSet::new();
    let mut search_roots: Vec<PathBuf> = extra_wow_roots.to_vec();
    search_roots.extend(crate::wow_paths::candidate_roots());

    for wow_root in search_roots {
        if !wow_root.is_dir() {
            continue;
        }
        for flavor in WOW_FLAVORS {
            let toc_path = wow_root
                .join(flavor)
                .join("Interface")
                .join("AddOns")
                .join("ESP32AssistBlocks")
                .join("ESP32AssistBlocks.toc");
            if !toc_path.is_file() {
                continue;
            }
            let dedup_key = toc_path.to_string_lossy().to_ascii_lowercase();
            if !seen.insert(dedup_key) {
                continue;
            }
            let ver = match std::fs::read_to_string(&toc_path) {
                Ok(text) => {
                    let parsed = parse_toc_text(&text);
                    if parsed.version.is_empty() {
                        "未知".to_owned()
                    } else {
                        parsed.version
                    }
                }
                Err(_) => "讀取失敗".to_owned(),
            };
            let matched = info.repo_version != "未偵測"
                && info.repo_version != "未知"
                && ver == info.repo_version;
            info.installed.push(InstalledAddonEntry {
                flavor: flavor.to_owned(),
                path: toc_path.display().to_string(),
                version: ver,
                matched,
            });
        }
    }

    if !info.installed.is_empty() {
        info.all_synced = Some(info.installed.iter().all(|i| i.matched));
    }
    info
}

/// 一次蒐集 Rust 主控台、ESP32 韌體與遊戲 UI 插件版本快照。
pub fn collect_all_versions() -> VersionSnapshot {
    let roots = candidate_repo_roots();
    let primary = roots
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    VersionSnapshot {
        app: collect_app_info(&primary),
        esp32: collect_esp32_info_in(&roots),
        addon: collect_addon_info_in(&roots, &[]),
    }
}

/// 產生易於複製分享的純文字版本摘要。
pub fn format_version_summary(snap: &VersionSnapshot) -> String {
    let dirty_tag = match snap.app.git_dirty {
        Some(true) => " (有未提交修改)",
        Some(false) => " (工作區乾淨)",
        None => "",
    };

    let mut lines = vec![
        "=== ESP32 Controller (Rust) 版本摘要 ===".to_owned(),
        format!(
            "Rust 主控台：v{} (對齊 Python {}) | Git: {}@{}{}",
            snap.app.rust_version,
            snap.app.python_baseline,
            snap.app.git_branch,
            snap.app.git_commit,
            dirty_tag
        ),
        format!("S31 韌體（專案內）：{}", snap.esp32.firmware_version),
        format!(
            "遊戲 UI 插件（專案內）：v{} | Interface: {}",
            snap.addon.repo_version, snap.addon.repo_interface
        ),
    ];

    if snap.addon.installed.is_empty() {
        lines.push("遊戲 UI 插件（遊戲目錄）：未偵測到已安裝路徑".to_owned());
    } else {
        for item in &snap.addon.installed {
            let state = if item.matched { "一致" } else { "版本不同，建議同步" };
            lines.push(format!(
                "遊戲 UI 插件（{}）：v{}（{}）",
                item.flavor, item.version, state
            ));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_toc_and_firmware_version() {
        let toc = "## Interface: 120107, 120105\n## Version: 4.4\n";
        let fields = parse_toc_text(toc);
        assert_eq!(fields.version, "4.4");
        assert_eq!(fields.interface, "120107, 120105");

        assert_eq!(parse_project_ver("include(x)\nset(PROJECT_VER \"5.6\")\nproject(a)").as_deref(), Some("5.6"));
        assert_eq!(parse_project_ver("set(PROJECT_VER \"\")"), None);
        assert_eq!(parse_project_ver("project(a)"), None);
    }

    #[test]
    fn collect_esp32_and_addon_from_temp_dir() {
        let base = std::env::temp_dir().join("esp32_rust_ver_test");
        let _ = std::fs::remove_dir_all(&base);
        let fw = base.join("esp32-s31-waker");
        let repo_addon = base.join("wow-addon").join("ESP32AssistBlocks");
        let wow_root = base.join("WoW");
        let inst_addon = wow_root
            .join("_retail_")
            .join("Interface")
            .join("AddOns")
            .join("ESP32AssistBlocks");

        std::fs::create_dir_all(&fw).unwrap();
        std::fs::create_dir_all(&repo_addon).unwrap();
        std::fs::create_dir_all(&inst_addon).unwrap();

        std::fs::write(fw.join("CMakeLists.txt"), "set(PROJECT_VER \"5.6\")\n").unwrap();
        std::fs::write(
            repo_addon.join("ESP32AssistBlocks.toc"),
            "## Interface: 120107\n## Version: 4.4\n",
        )
        .unwrap();
        std::fs::write(
            inst_addon.join("ESP32AssistBlocks.toc"),
            "## Interface: 120107\n## Version: 4.3\n",
        )
        .unwrap();

        let esp = collect_esp32_info_in(&[base.clone()]);
        assert_eq!((esp.firmware_version.as_str(), esp.error.is_none()), ("5.6", true));
        assert!(collect_esp32_info_in(&[base.join("wow-addon")]).error.is_some());

        let addon = collect_addon_info_in(&[base.clone()], &[wow_root]);
        assert_eq!(addon.repo_version, "4.4");
        let matched_entry = addon
            .installed
            .iter()
            .find(|x| x.path.contains("esp32_rust_ver_test"))
            .expect("應偵測到測試目錄內的插件");
        assert!(!matched_entry.matched);

        let _ = std::fs::remove_dir_all(&base);
    }
}
