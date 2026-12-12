//! 魔獸世界安裝目錄的統一來源（取代各模組各自寫死的 `D:\World of Warcraft` 清單）。
//!
//! 搜尋順序：
//! 1. 環境變數 `ESP32_WOW_ROOT`（可用 `;` 分隔多個）
//! 2. Blizzard 安裝程式寫在登錄檔的 `InstallPath`
//! 3. 常見安裝路徑

use std::path::{Path, PathBuf};

pub const WOW_FLAVORS: [&str; 3] = ["_retail_", "_classic_", "_classic_era_"];

const COMMON_ROOTS: [&str; 10] = [
    r"D:\World of Warcraft",
    r"C:\Program Files (x86)\World of Warcraft",
    r"C:\Program Files\World of Warcraft",
    r"C:\World of Warcraft",
    r"D:\Games\World of Warcraft",
    r"D:\Blizzard\World of Warcraft",
    r"E:\World of Warcraft",
    r"E:\Games\World of Warcraft",
    r"F:\World of Warcraft",
    r"G:\World of Warcraft",
];

/// 登錄檔或環境變數給的路徑可能直接指到 `_retail_`；統一轉成安裝根目錄
pub fn normalize_root(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('"').trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    let last = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if WOW_FLAVORS.contains(&last) {
        return p.parent().map(Path::to_path_buf);
    }
    Some(p)
}

fn push_unique(out: &mut Vec<PathBuf>, p: PathBuf) {
    let key = p.to_string_lossy().to_lowercase();
    if !out.iter().any(|q| q.to_string_lossy().to_lowercase() == key) {
        out.push(p);
    }
}

/// 所有候選安裝根目錄（不檢查是否存在，順序即優先權）
pub fn candidate_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(env) = std::env::var("ESP32_WOW_ROOT") {
        for part in env.split(';') {
            if let Some(p) = normalize_root(part) {
                push_unique(&mut out, p);
            }
        }
    }
    for raw in registry_install_paths() {
        if let Some(p) = normalize_root(&raw) {
            push_unique(&mut out, p);
        }
    }
    for r in COMMON_ROOTS {
        push_unique(&mut out, PathBuf::from(r));
    }
    out
}

/// 每個候選根目錄底下的某個版本子路徑，例如 `("_retail_", "Logs")`
pub fn flavor_paths(flavors: &[&str], rel: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in candidate_roots() {
        for f in flavors {
            let mut p = root.join(f);
            for r in rel {
                p = p.join(r);
            }
            out.push(p);
        }
    }
    out
}

#[cfg(windows)]
fn registry_install_paths() -> Vec<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let value = wide("InstallPath");
    let mut out = Vec::new();
    for key in [
        r"SOFTWARE\WOW6432Node\Blizzard Entertainment\World of Warcraft",
        r"SOFTWARE\Blizzard Entertainment\World of Warcraft",
    ] {
        let k = wide(key);
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: 緩衝區大小以位元組傳入，API 只寫入不超過 len 的資料
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(k.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if rc.is_ok() {
            let n = (len as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned();
            if !s.is_empty() {
                out.push(s);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn registry_install_paths() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_flavor_and_slashes() {
        assert_eq!(normalize_root(r"D:\World of Warcraft\_retail_\"), Some(PathBuf::from(r"D:\World of Warcraft")));
        assert_eq!(normalize_root(r#""E:\Games\WoW""#), Some(PathBuf::from(r"E:\Games\WoW")));
        assert_eq!(normalize_root("  "), None);
    }

    #[test]
    fn candidates_are_unique_and_include_common() {
        let c = candidate_roots();
        assert!(c.iter().any(|p| p == Path::new(r"D:\World of Warcraft")));
        let mut keys: Vec<String> = c.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
        let logs = flavor_paths(&["_retail_"], &["Logs"]);
        assert!(logs.iter().any(|p| p.ends_with(r"_retail_\Logs")));
    }
}
