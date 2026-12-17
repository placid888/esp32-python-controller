//! 手機遠端遊玩時的魔獸效能設定（`wowperf:phone` / `wowperf:full`）與關閉魔獸（`wowquit`）。
//!
//! 「配合手機」：限制幀數 30、3D 畫面以一半解析度繪製（介面文字不受影響）——手機只收 960 寬、每秒 30 格，
//! 多畫的都是浪費，內顯省下來給截圖與壓縮。「還原全速」：改回第一次套用前的原始值。
//!
//! 魔獸關閉時會把設定寫回 Config.wtf，所以一定要先關遊戲、改檔、再重新啟動。
//! 原始值存在 `Config.wtf.esp32-orig`（每行 `鍵=值`，值空白代表原本沒有這一行）。

use std::path::{Path, PathBuf};

/// 「配合手機」要改的設定
/// GamePadEnable：開啟魔獸內建手把支援（ESP32 模擬 Xbox 手把時用；沒接手把也無影響）
pub const PHONE_SET: &[(&str, &str)] =
    &[("maxFPS", "30"), ("maxFPSBk", "30"), ("renderScale", "0.5"), ("GamePadEnable", "1")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfMode {
    /// 3D 解析度百分比（30~100，預設 50）
    Phone(u8),
    Full,
}

impl PerfMode {
    pub fn parse(arg: &str) -> Option<Self> {
        let mut it = arg.split(',').map(str::trim);
        match it.next()? {
            "phone" => {
                let pct = it.next().and_then(|v| v.parse::<u8>().ok()).unwrap_or(50).clamp(30, 100);
                Some(Self::Phone(pct))
            }
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// 讀 `SET 鍵 "值"` 的值
pub fn get_cvar(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("SET ")?;
        let (k, v) = rest.split_once(' ')?;
        k.eq_ignore_ascii_case(key).then(|| v.trim().trim_matches('"').to_owned())
    })
}

/// 設定（Some）或移除（None）一個鍵，回傳新內容；保留原本的換行格式
pub fn set_cvar(text: &str, key: &str, value: Option<&str>) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.strip_prefix("SET ")
                .and_then(|r| r.split_once(' '))
                .is_some_and(|(k, _)| k.eq_ignore_ascii_case(key))
        })
        .map(str::to_owned)
        .collect();
    if let Some(v) = value {
        lines.push(format!("SET {key} \"{v}\""));
    }
    let mut out = lines.join(nl);
    out.push_str(nl);
    out
}

/// 原始值快照（鍵, 原本的值）
pub fn snapshot(text: &str) -> Vec<(String, Option<String>)> {
    PHONE_SET.iter().map(|(k, _)| (k.to_string(), get_cvar(text, k))).collect()
}

/// 補上快照裡沒有的設定（用目前設定檔的值）；已記錄的不動
pub fn fill_missing(mut snap: Vec<(String, Option<String>)>, text: &str) -> Vec<(String, Option<String>)> {
    for (k, v) in snapshot(text) {
        if !snap.iter().any(|(have, _)| *have == k) {
            snap.push((k, v));
        }
    }
    snap
}

pub fn encode_snapshot(s: &[(String, Option<String>)]) -> String {
    s.iter().map(|(k, v)| format!("{k}={}\n", v.as_deref().unwrap_or(""))).collect()
}

pub fn decode_snapshot(raw: &str) -> Vec<(String, Option<String>)> {
    raw.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), Some(v.trim().to_owned()).filter(|v| !v.is_empty())))
        .collect()
}

/// 套用配合手機；pct＝3D 解析度百分比
pub fn apply_phone(text: &str, pct: u8) -> String {
    let scale = format!("{}", pct.clamp(30, 100) as f32 / 100.0);
    PHONE_SET.iter().fold(text.to_owned(), |t, (k, v)| {
        let v = if *k == "renderScale" { scale.as_str() } else { v };
        set_cvar(&t, k, Some(v))
    })
}

pub fn apply_restore(text: &str, orig: &[(String, Option<String>)]) -> String {
    orig.iter().fold(text.to_owned(), |t, (k, v)| set_cvar(&t, k, v.as_deref()))
}

/// 讀 Config.wtf：每個位元組對應一個字元（Latin-1），寫回時完全不變。
/// 魔獸會把中文喇叭名稱截斷寫進去（`Sound_OutputDriverName`），檔案不一定是合法 UTF-8。
pub fn read_cfg(path: &Path) -> std::io::Result<String> {
    Ok(std::fs::read(path)?.into_iter().map(char::from).collect())
}

/// 寫回 [`read_cfg`] 讀到的內容；我們加的設定都是 ASCII
fn write_cfg(path: &Path, text: &str) -> std::io::Result<()> {
    let bytes: Result<Vec<u8>, _> = text.chars().map(u8::try_from).collect();
    std::fs::write(path, bytes.map_err(std::io::Error::other)?)
}

/// 設定檔裡的 3D 解析度百分比；沒有這一行代表遊戲預設 100
pub fn scale_pct(text: &str) -> u32 {
    let v = get_cvar(text, "renderScale").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
    (v * 100.0).round().clamp(1.0, 200.0) as u32
}

/// 目前魔獸設定的 3D 解析度百分比（5 秒內重複呼叫用快取，讀不到回傳 0）
pub fn live_scale_pct() -> u32 {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let Ok(mut g) = CACHE.lock() else { return 0 };
    if let Some((at, v)) = *g {
        if at.elapsed() < Duration::from_secs(5) {
            return v;
        }
    }
    let v = config_path().and_then(|p| read_cfg(&p).ok()).map_or(0, |t| scale_pct(&t));
    *g = Some((Instant::now(), v));
    v
}

pub fn config_path() -> Option<PathBuf> {
    crate::wow_paths::flavor_paths(&["_retail_"], &["WTF", "Config.wtf"]).into_iter().find(|p| p.is_file())
}

fn orig_path(cfg: &Path) -> PathBuf {
    cfg.with_file_name("Config.wtf.esp32-orig")
}

/// 改設定檔（魔獸必須已關閉）。第一次套用時保存原始值；早先手動備份的 `Config.wtf.bak-fps` 優先當原始值。
pub fn write_mode(cfg: &Path, mode: PerfMode) -> Result<(), String> {
    let text = read_cfg(cfg).map_err(|e| format!("讀不到 Config.wtf：{e}"))?;
    let orig_file = orig_path(cfg);
    let new_text = match mode {
        PerfMode::Phone(pct) => {
            if !orig_file.is_file() {
                let source = read_cfg(&cfg.with_file_name("Config.wtf.bak-fps")).unwrap_or_else(|_| text.clone());
                std::fs::write(&orig_file, encode_snapshot(&snapshot(&source))).map_err(|e| format!("無法保存原始設定：{e}"))?;
            } else {
                // 舊版存的快照可能少了後來才加的設定：套用前補記目前的值，還原時才改得回去
                let raw = std::fs::read_to_string(&orig_file).map_err(|e| format!("讀不到原始設定：{e}"))?;
                let old = decode_snapshot(&raw);
                let full = fill_missing(old.clone(), &text);
                if full.len() != old.len() {
                    std::fs::write(&orig_file, encode_snapshot(&full)).map_err(|e| format!("無法保存原始設定：{e}"))?;
                }
            }
            apply_phone(&text, pct)
        }
        PerfMode::Full => {
            let orig = std::fs::read_to_string(&orig_file)
                .map(|r| decode_snapshot(&r))
                // 沒有快照：移除這幾個限制，回到遊戲預設（不限幀、全解析度）
                .unwrap_or_else(|_| PHONE_SET.iter().map(|(k, _)| (k.to_string(), None)).collect());
            apply_restore(&text, &orig)
        }
    };
    let _ = std::fs::copy(cfg, cfg.with_file_name("Config.wtf.esp32-last"));
    write_cfg(cfg, &new_text).map_err(|e| format!("寫入 Config.wtf 失敗：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 舊快照沒有 GamePadEnable：重新套用後還原，手把設定也要改回去
    #[test]
    fn old_snapshot_gains_new_settings() {
        let dir = std::env::temp_dir().join(format!("wow-perf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("Config.wtf");
        std::fs::write(&cfg, "SET vsync \"1\"\nSET maxFPS \"30\"\nSET renderScale \"0.5\"\n").unwrap();
        std::fs::write(orig_path(&cfg), "maxFPS=\nmaxFPSBk=\nrenderScale=\n").unwrap();
        write_mode(&cfg, PerfMode::Phone(50)).unwrap();
        // 套用兩次也不能把「1」當成原始值
        write_mode(&cfg, PerfMode::Phone(67)).unwrap();
        let on = std::fs::read_to_string(&cfg).unwrap();
        assert_eq!(get_cvar(&on, "GamePadEnable").as_deref(), Some("1"));
        write_mode(&cfg, PerfMode::Full).unwrap();
        let back = std::fs::read_to_string(&cfg).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back, "SET vsync \"1\"\n");
    }

    #[test]
    fn phone_mode_and_restore_round_trip() {
        let orig = "SET gxMaximize \"1\"\r\nSET maxFPS \"45\"\r\nSET vsync \"1\"\r\n";
        let snap = snapshot(orig);
        let phone = apply_phone(orig, 50);
        assert_eq!(get_cvar(&phone, "maxFPS").as_deref(), Some("30"));
        assert_eq!(get_cvar(&phone, "renderScale").as_deref(), Some("0.5"));
        assert_eq!(get_cvar(&phone, "vsync").as_deref(), Some("1"));
        assert!(phone.contains("\r\n") && !phone.contains("\r\r"));
        let back = apply_restore(&phone, &decode_snapshot(&encode_snapshot(&snap)));
        assert_eq!(get_cvar(&back, "maxFPS").as_deref(), Some("45"));
        assert_eq!(get_cvar(&back, "maxFPSBk"), None);
        assert_eq!(get_cvar(&back, "renderScale"), None);
        assert_eq!(get_cvar(&phone, "GamePadEnable").as_deref(), Some("1"));
        assert_eq!(get_cvar(&back, "GamePadEnable"), None);
        // 只有一行 maxFPS
        assert_eq!(back.matches("maxFPS \"").count(), 1);
        assert_eq!(get_cvar(&apply_phone(orig, 67), "renderScale").as_deref(), Some("0.67"));
        assert_eq!(get_cvar(&apply_phone(orig, 100), "renderScale").as_deref(), Some("1"));
        assert_eq!(PerfMode::parse("phone"), Some(PerfMode::Phone(50)));
        assert_eq!(PerfMode::parse("phone,67"), Some(PerfMode::Phone(67)));
        assert_eq!(PerfMode::parse("phone,5"), Some(PerfMode::Phone(30)));
        assert_eq!(PerfMode::parse("x"), None);
        // 魔獸寫入的截斷中文喇叭名稱要原封不動
        let dir = std::env::temp_dir().join(format!("wow-perf-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("Config.wtf");
        let name = b"SET Sound_OutputDriverName \"\x87\xed (3- ESP32)\"\r\n";
        std::fs::write(&cfg, [name.as_slice(), b"SET renderScale \"0.6\"\r\n"].concat()).unwrap();
        write_mode(&cfg, PerfMode::Phone(100)).unwrap();
        let out = std::fs::read(&cfg).unwrap();
        assert!(out.starts_with(name));
        assert_eq!(scale_pct(&read_cfg(&cfg).unwrap()), 100);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(scale_pct("SET renderScale \"0.6\"\n"), 60);
        assert_eq!(scale_pct(&apply_phone("", 100)), 100);
        assert_eq!(scale_pct(""), 100);
    }

    /// 用真正的 Config.wtf 副本試改（不動原檔）：只有要改的設定不同
    #[test]
    #[ignore = "需有魔獸設定檔"]
    fn real_config_copy() {
        let real = config_path().expect("找不到 Config.wtf");
        let dir = std::env::temp_dir().join(format!("wow-perf-real-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("Config.wtf");
        std::fs::copy(&real, &cfg).unwrap();
        write_mode(&cfg, PerfMode::Phone(100)).unwrap();
        let (a, b) = (read_cfg(&real).unwrap(), read_cfg(&cfg).unwrap());
        assert_eq!(scale_pct(&b), 100);
        let keep = |t: &str| -> Vec<String> {
            t.lines().filter(|l| !PHONE_SET.iter().any(|(k, _)| l.contains(&format!("SET {k} ")))).map(str::to_owned).collect()
        };
        assert_eq!(keep(&a), keep(&b));
        println!("原檔 {}% → 副本 {}%，其餘 {} 行不變", scale_pct(&a), scale_pct(&b), keep(&b).len());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
