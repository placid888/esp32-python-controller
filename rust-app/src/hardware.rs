//! 硬體與進階模組：ESP32 區網 UDP 探索、LCD 測試、Wi-Fi 設定與安全設定檔備份（Phase 5）。
//!
//! 安全紅線：
//! - 嚴禁硬編碼 Wi-Fi 密碼；Wi-Fi 設定封包僅直接送往已驗證的目標 ESP32，絕不寫入日誌。
//! - 設定備份採用 `create_new(true)` 建立全新快照檔，絕不覆寫既有 `python/config.json`。

use crate::config::{candidate_repo_roots, find_config_path};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::Write;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 區網探索到的單台 ESP32 裝置資訊
#[derive(Debug, Clone)]
pub struct DiscoveredDevice {
    pub ip: String,
    pub port: u16,
    /// 韌體名稱：主按鍵器 uac-fishing、S31 是 s31
    pub firmware: String,
    pub summary: String,
}

/// 非阻塞區網探索控制器
pub struct LanDiscoverer {
    rx: Option<mpsc::Receiver<Result<Vec<DiscoveredDevice>, String>>>,
    pub scanning: bool,
    pub devices: Vec<DiscoveredDevice>,
    pub status: String,
}

impl LanDiscoverer {
    pub fn new() -> Self {
        Self {
            rx: None,
            scanning: false,
            devices: Vec::new(),
            status: "按下「掃描區網 ESP32」將廣播 discover 封包（1.5 秒超時）。".to_owned(),
        }
    }

    /// 啟動背景 UDP 廣播探索（不阻塞 UI）
    pub fn start_scan(&mut self, port: u16) {
        if self.scanning {
            return;
        }
        let target_port = if port == 0 { 8888 } else { port };
        let (tx, rx) = mpsc::sync_channel(1);
        self.rx = Some(rx);
        self.scanning = true;
        self.devices.clear();
        self.status = format!("正在掃描區網 UDP Port {}…", target_port);

        let _ = thread::Builder::new()
            .name("esp32-lan-discover".to_owned())
            .spawn(move || {
                let res = run_lan_discover(target_port, Duration::from_millis(1500));
                let _ = tx.try_send(res);
            });
    }

    /// 檢查背景掃描是否完成
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(list)) => {
                self.scanning = false;
                self.rx = None;
                self.status = if list.is_empty() {
                    "掃描完成：區網內未收到 ESP32 回覆（請確認裝置已上電且在同一網段）。".to_owned()
                } else {
                    format!("掃描完成：找到 {} 台 ESP32 裝置！", list.len())
                };
                self.devices = list;
                true
            }
            Ok(Err(err)) => {
                self.scanning = false;
                self.rx = None;
                self.status = format!("區網掃描失敗：{}", err);
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scanning = false;
                self.rx = None;
                true
            }
        }
    }
}

/// 這台電腦各張網卡的 IPv4。255.255.255.255 只會從其中一張送出，有虛擬網卡時常常送錯張
pub fn local_ips() -> Vec<IpAddr> {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut v: Vec<IpAddr> = (name.as_str(), 0u16)
        .to_socket_addrs()
        .map(|it| it.map(|a| a.ip()).filter(|ip| ip.is_ipv4() && !ip.is_loopback()).collect())
        .unwrap_or_default();
    if v.is_empty() {
        v.push(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
    }
    v
}

fn run_lan_discover(port: u16, timeout: Duration) -> Result<Vec<DiscoveredDevice>, String> {
    let socks: Vec<UdpSocket> = local_ips()
        .into_iter()
        .filter_map(|ip| {
            let s = UdpSocket::bind((ip, 0)).ok()?;
            s.set_broadcast(true).ok()?;
            s.set_read_timeout(Some(Duration::from_millis(30))).ok()?;
            Some(s)
        })
        .collect();

    let payload = br#"{"action":"discover"}"#;
    let bcast_addr: SocketAddr = format!("255.255.255.255:{}", port)
        .parse()
        .map_err(|e| format!("無效廣播位址：{}", e))?;
    // 每張網卡都送；一張都送不出去才算失敗
    let sent = socks.iter().filter(|s| s.send_to(payload, bcast_addr).is_ok()).count();
    if sent == 0 {
        return Err("發送廣播失敗：沒有可用的網路卡".to_owned());
    }

    let start = Instant::now();
    let mut found: Vec<DiscoveredDevice> = Vec::new();
    let mut buf = [0u8; 2048];

    for sock in socks.iter().cycle() {
        if start.elapsed() >= timeout {
            break;
        }
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let ip = src.ip().to_string();
                if found.iter().any(|d| d.ip == ip) {
                    continue;
                }
                let text = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
                let mut firmware = String::new();
                let summary = match serde_json::from_str::<Value>(&text) {
                    Ok(v) => {
                        firmware = v["firmware"].as_str().unwrap_or("").to_owned();
                        let mac = v.get("mac").and_then(|m| m.as_str()).unwrap_or("");
                        let ver = v.get("version").and_then(|m| m.as_str()).unwrap_or("");
                        let wifi = v.get("ssid").and_then(|m| m.as_str()).unwrap_or("");
                        let mut parts = Vec::new();
                        match firmware.as_str() {
                            crate::board::S31_FIRMWARE => parts.push("S31 七吋板".to_owned()),
                            "uac-fishing" => parts.push("主按鍵器（S3）".to_owned()),
                            _ => {}
                        }
                        if !ver.is_empty() {
                            parts.push(format!("v{}", ver));
                        }
                        if !wifi.is_empty() {
                            parts.push(format!("Wi-Fi: {}", wifi));
                        }
                        if !mac.is_empty() {
                            parts.push(format!("MAC: {}", mac));
                        }
                        if parts.is_empty() {
                            text
                        } else {
                            parts.join(" · ")
                        }
                    }
                    Err(_) => text,
                };
                found.push(DiscoveredDevice {
                    ip,
                    port: src.port(),
                    firmware,
                    summary,
                });
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            // 某張網卡收不到就算了，其他張還能收
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    Ok(found)
}

/// 建構 LCD 測試訊息指令
pub fn cmd_lcd_test(message: &str) -> Result<Value, String> {
    let trimmed = message.trim();
    if trimmed.is_empty() || trimmed.len() > 120 {
        return Err("LCD 測試文字不可為空且不可超過 120 bytes".to_owned());
    }
    Ok(json!({
        "action": "lcd_test",
        "message": trimmed,
    }))
}

/// 建構 Wi-Fi 設定指令（呼叫端嚴禁將回傳字串或密碼寫入日誌）
pub fn cmd_wifi_set(ssid: &str, password: &str) -> Result<Value, String> {
    let s = ssid.trim();
    if s.is_empty() || s.len() > 32 {
        return Err("Wi-Fi SSID 必須為 1～32 字元".to_owned());
    }
    if password.len() > 64 {
        return Err("Wi-Fi 密碼不可超過 64 字元".to_owned());
    }
    Ok(json!({
        "action": "wifi_set",
        "ssid": s,
        "password": password,
    }))
}

/// 取得設定檔備份目錄（優先 `python/backups`）
pub fn backup_directory() -> Option<PathBuf> {
    if let Some(cfg) = find_config_path() {
        if let Some(parent) = cfg.parent() {
            return Some(parent.join("backups"));
        }
    }
    candidate_repo_roots()
        .into_iter()
        .next()
        .map(|r| r.join("python").join("backups"))
}

/// 列出既有設定備份檔（依修改時間新到舊排序）
pub fn list_backups() -> Vec<PathBuf> {
    let Some(dir) = backup_directory() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.ends_with(".json"))
                    .unwrap_or(false)
        })
        .map(|p| {
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (mtime, p)
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

/// 安全建立一份 `python/config.json` 唯讀備份快照（驗證 JSON schema_version == 4，絕不覆寫原檔）
pub fn create_safe_config_backup(config_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let raw = std::fs::read_to_string(config_path)
        .map_err(|e| format!("無法讀取設定檔 {}：{}", config_path.display(), e))?;
    if raw.len() > 8 * 1024 * 1024 {
        return Err("設定檔超過 8 MB 安全上限".to_owned());
    }
    let parsed: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("設定檔 JSON 格式無效：{}", e))?;
    if parsed.get("schema_version").and_then(|v| v.as_u64()) != Some(4) {
        return Err("不是 schema_version=4 的控制台設定檔，已中止備份".to_owned());
    }
    if parsed
        .get("profiles")
        .and_then(|v| v.as_object())
        .map(|m| m.is_empty())
        .unwrap_or(true)
    {
        return Err("設定檔內沒有任何 profile 資料，已中止備份".to_owned());
    }

    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("無法建立備份目錄 {}：{}", dest_dir.display(), e))?;

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let out_path = dest_dir.join(format!("settings-rust-{}.backup.json", ts));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&out_path)
        .map_err(|e| format!("無法建立備份檔 {}：{}", out_path.display(), e))?;
    f.write_all(raw.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("寫入備份檔失敗：{}", e))?;

    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_lcd_and_wifi_commands() {
        assert!(cmd_lcd_test("").is_err());
        let lcd = cmd_lcd_test("Hello ESP32").expect("合法 LCD 測試訊息");
        assert_eq!(lcd["action"], "lcd_test");

        assert!(cmd_wifi_set("", "secret").is_err());
        let wifi = cmd_wifi_set("MyWiFi", "pass1234").expect("合法 Wi-Fi 設定");
        assert_eq!(wifi["action"], "wifi_set");
        assert_eq!(wifi["ssid"], "MyWiFi");
    }

    #[test]
    fn create_backup_verifies_schema_and_writes_new_file() {
        let dir = std::env::temp_dir().join("esp32_rust_backup_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.json");
        std::fs::write(&cfg, r#"{"schema_version":4,"profiles":{"A":{}}}"#).unwrap();

        let out = create_safe_config_backup(&cfg, &dir).expect("應成功建立備份");
        assert!(out.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
