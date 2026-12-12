//! 集中查詢 Rust 主控台、ESP32 韌體與魔獸遊戲 UI 插件（.toc）的版本資訊。
//! 與 Python 版 `version_info.py` 保持相同欄位語意，方便雙軌對照。

use crate::config::candidate_repo_roots;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

pub const RUST_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PYTHON_BASELINE: &str = "v4.4.0 (58d4200)";

const WOW_FLAVORS: [&str; 3] = ["_retail_", "_classic_", "_classic_era_"];

/// 預設魔獸主程式搜尋根目錄（與 Python `eab_sync.py` 一致）
const DEFAULT_WOW_ROOTS: [&str; 9] = [
    r"C:\Program Files (x86)\World of Warcraft",
    r"C:\Program Files\World of Warcraft",
    r"C:\World of Warcraft",
    r"D:\World of Warcraft",
    r"D:\Games\World of Warcraft",
    r"D:\Blizzard\World of Warcraft",
    r"E:\World of Warcraft",
    r"E:\Games\World of Warcraft",
    r"F:\World of Warcraft",
];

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

#[derive(Debug, Clone)]
pub struct Esp32VersionInfo {
    pub project_name: String,
    pub firmware_version: String,
    pub target: String,
    pub idf_version: String,
    pub lcd_version: Option<u32>,
    pub bin_built_at: String,
    pub built: bool,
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

/// 從 `wifi_udp.c` 原始碼擷取 `lcd_version` 數值。
pub fn parse_lcd_version_from_c(source: &str) -> Option<u32> {
    let marker = "\"lcd_version\"";
    let idx = source.find(marker)?;
    let after = &source[idx + marker.len()..];
    let comma = after.find(',')?;
    let num_part = after[comma + 1..].trim_start();
    let digits: String = num_part.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

fn run_git(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(args)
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

#[derive(Deserialize)]
struct ProjectDescriptionJson {
    #[serde(default)]
    project_name: String,
    #[serde(default)]
    project_version: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    idf_path: String,
}

fn format_mtime_local(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("無法讀取檔案時間：{}", e))?;
    let modified = meta.modified().map_err(|e| format!("無法取得修改時間：{}", e))?;
    let secs = modified
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("時間換算失敗：{}", e))?
        .as_secs();
    // 簡易 UTC+8（台北時間）格式化，避免額外引入大型時區套件
    let local_secs = secs + 8 * 3600;
    let days = local_secs / 86_400;
    let rem = local_secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days as i64);
    Ok(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} (UTC+8)",
        year, month, day, hour, min, sec
    ))
}

/// Howard Hinnant 曆法演算法：將自 1970-01-01 起的天數轉為 (年, 月, 日)。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

pub fn collect_esp32_info_in(roots: &[PathBuf]) -> Esp32VersionInfo {
    let mut lcd_version = None;
    let mut desc_path: Option<PathBuf> = None;
    let mut bin_path: Option<PathBuf> = None;

    for root in roots {
        let fw = root.join("esp32-uac-fishing");
        if lcd_version.is_none() {
            let udp_c = fw.join("main").join("wifi_udp.c");
            if let Ok(src) = std::fs::read_to_string(&udp_c) {
                lcd_version = parse_lcd_version_from_c(&src);
            }
        }
        let candidate_desc = fw.join("build").join("project_description.json");
        if desc_path.is_none() && candidate_desc.is_file() {
            desc_path = Some(candidate_desc);
            bin_path = Some(fw.join("build").join("esp32_uac_fishing.bin"));
        }
    }

    let mut info = Esp32VersionInfo {
        project_name: "esp32_uac_fishing".to_owned(),
        firmware_version: "尚未建置".to_owned(),
        target: "esp32s3".to_owned(),
        idf_version: "未知".to_owned(),
        lcd_version,
        bin_built_at: "尚未建置".to_owned(),
        built: false,
        error: None,
    };

    let Some(desc) = desc_path else {
        info.error = Some("找不到 build/project_description.json（本機尚未編譯韌體）".to_owned());
        return info;
    };

    match std::fs::read_to_string(&desc)
        .map_err(|e| format!("讀取失敗：{}", e))
        .and_then(|s| serde_json::from_str::<ProjectDescriptionJson>(&s).map_err(|e| format!("JSON 格式錯誤：{}", e)))
    {
        Ok(parsed) => {
            if !parsed.project_name.is_empty() {
                info.project_name = parsed.project_name;
            }
            if !parsed.project_version.is_empty() {
                info.firmware_version = parsed.project_version;
            }
            if !parsed.target.is_empty() {
                info.target = parsed.target;
            }
            if !parsed.idf_path.is_empty() {
                info.idf_version = Path::new(&parsed.idf_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(parsed.idf_path);
            }
            info.built = true;
        }
        Err(err) => {
            info.error = Some(err);
            return info;
        }
    }

    if let Some(bin) = bin_path {
        if bin.is_file() {
            match format_mtime_local(&bin) {
                Ok(ts) => info.bin_built_at = ts,
                Err(err) => info.error = Some(err),
            }
        }
    }
    info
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
    for r in DEFAULT_WOW_ROOTS {
        search_roots.push(PathBuf::from(r));
    }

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
    let lcd_text = snap
        .esp32
        .lcd_version
        .map(|v| format!("v{}", v))
        .unwrap_or_else(|| "未偵測".to_owned());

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
        format!(
            "ESP32 韌體：{} | 晶片: {} | IDF: {} | LCD 協定: {}",
            snap.esp32.firmware_version, snap.esp32.target, snap.esp32.idf_version, lcd_text
        ),
        format!("ESP32 編譯時間：{}", snap.esp32.bin_built_at),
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
    fn parse_toc_and_lcd_version() {
        let toc = "## Interface: 120107, 120105\n## Version: 4.4\n";
        let fields = parse_toc_text(toc);
        assert_eq!(fields.version, "4.4");
        assert_eq!(fields.interface, "120107, 120105");

        let c_code = r#"cJSON_AddNumberToObject(resp, "lcd_version", 3);"#;
        assert_eq!(parse_lcd_version_from_c(c_code), Some(3));
    }

    #[test]
    fn collect_esp32_and_addon_from_temp_dir() {
        let base = std::env::temp_dir().join("esp32_rust_ver_test");
        let _ = std::fs::remove_dir_all(&base);
        let fw_main = base.join("esp32-uac-fishing").join("main");
        let fw_build = base.join("esp32-uac-fishing").join("build");
        let repo_addon = base.join("wow-addon").join("ESP32AssistBlocks");
        let wow_root = base.join("WoW");
        let inst_addon = wow_root
            .join("_retail_")
            .join("Interface")
            .join("AddOns")
            .join("ESP32AssistBlocks");

        std::fs::create_dir_all(&fw_main).unwrap();
        std::fs::create_dir_all(&fw_build).unwrap();
        std::fs::create_dir_all(&repo_addon).unwrap();
        std::fs::create_dir_all(&inst_addon).unwrap();

        std::fs::write(
            fw_main.join("wifi_udp.c"),
            r#"cJSON_AddNumberToObject(resp, "lcd_version", 3);"#,
        )
        .unwrap();
        std::fs::write(
            fw_build.join("project_description.json"),
            r#"{"project_name":"esp32_uac_fishing","project_version":"abc1234","target":"esp32s3","idf_path":"C:/Espressif/frameworks/esp-idf-v5.5.5"}"#,
        )
        .unwrap();
        std::fs::write(fw_build.join("esp32_uac_fishing.bin"), b"bin").unwrap();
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
        assert!(esp.built);
        assert_eq!(esp.firmware_version, "abc1234");
        assert_eq!(esp.idf_version, "esp-idf-v5.5.5");
        assert_eq!(esp.lcd_version, Some(3));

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
