//! 手機遙控：把主控台常用操作開放給已配對的 Android 副屏，並回推目前狀態

use crate::*;
use crate::cyd_panel::{cmd_phone_ctl, PhoneCtlStatus};

impl ControllerApp {
    /// 立即採集並在讀條結束後自動上坐騎（主控台按鈕與手機共用）
    pub(crate) fn trigger_gather(&mut self) {
        let can_send = self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
        if !can_send {
            self.prof_hint = "實機模式請先初始化 UDP 再採集。".to_owned();
            return;
        }
        if self.gather_runner.is_pending() {
            self.prof_hint = "上一次採集還在等待讀條。".to_owned();
            return;
        }
        if self.settings_draft_profile != self.selected_profile {
            self.sync_settings_draft_from_active();
        }
        let ik = self.settings_draft.profession_assist.interact_key.clone();
        match self
            .gather_runner
            .trigger(Instant::now(), &ik, &self.gather_mount_key, self.gather_cast_ms)
        {
            Ok((key, will_mount)) => {
                let payload = json!({ "action": "tap", "key": key });
                if let Err(err) = self.transport.send_command(&payload, "採集互動鍵") {
                    self.gather_runner.stop();
                    self.prof_hint = format!("送出採集鍵失敗：{}", err);
                } else if will_mount {
                    self.prof_hint = format!(
                        "已送出採集鍵 [{}]，將於 {}ms 後自動上坐騎…",
                        key, self.gather_cast_ms
                    );
                } else {
                    self.prof_hint = format!("已送出採集鍵 [{}]（坐騎鍵留空，略過自動上坐騎）。", key);
                }
                self.push_log(format!("[採集輔助] {}", self.prof_hint));
            }
            Err(err) => {
                self.prof_hint = format!("❌ {}", err);
            }
        }
    }

    /// 依目前的按鍵／次數／間隔啟動批量加工節拍器（主控台按鈕與手機共用）
    pub(crate) fn start_prof_runner(&mut self) {
        if self.transport.output_mode() == OutputMode::Normal && !self.transport.is_open() {
            self.prof_hint = "實機模式請先至「戰鬥主控台」按「初始化 UDP」再啟動。".to_owned();
            return;
        }
        let cnt = self.prof_count_str.trim().parse::<u32>().unwrap_or(0);
        let ms = self.prof_interval_str.trim().parse::<u32>().unwrap_or(0);
        match self.prof_runner.start(Instant::now(), &self.prof_key, cnt, ms) {
            Ok(()) => {
                self.prof_hint = format!(
                    "已啟動批量節拍：按鍵 [{}]，共 {} 次，間隔 {} ms。",
                    self.prof_key, cnt, ms
                );
                self.push_log(format!("[生活專業] {}", self.prof_hint));
            }
            Err(e) => self.prof_hint = format!("參數錯誤：{}", e),
        }
    }

    /// 記下要回給手機看的結果訊息
    fn phone_reply(&mut self, msg: impl Into<String>) {
        self.phone_ctl_msg = msg.into();
        self.phone_ctl_msg_id = self.phone_ctl_msg_id.wrapping_add(1);
    }

    /// 執行手機送來的遙控指令（指令名稱已在解析時過白名單）
    pub(crate) fn handle_phone_remote(&mut self, source: &str, cmd: &str, arg: &str) {
        if !self.cyd_phone_control {
            self.phone_reply("主控台未開放手機遙控（設定 → 多機顯示）");
            self.push_log(format!("[手機遙控] 已拒絕 {} 的「{}」：主控台未開放遙控。", source, cmd));
            return;
        }
        let on = matches!(arg, "1" | "true" | "on");
        let reply: String = match cmd {
            "udp_connect" => {
                if self.transport.output_mode() == OutputMode::DryRun {
                    "目前是模擬模式，不需要連線".to_owned()
                } else if self.transport.is_open() {
                    "ESP32 已經連線".to_owned()
                } else {
                    self.connect_udp();
                    format!("正在連線 ESP32 {}", self.udp_host)
                }
            }
            "udp_disconnect" => {
                self.stop_all();
                "已中斷 ESP32 並停止所有自動操作".to_owned()
            }
            "out_mode" => {
                if self.transport.is_open() {
                    "請先中斷連線再切換輸出模式".to_owned()
                } else {
                    let (mode, label) = if arg == "dry" {
                        (OutputMode::DryRun, "模擬（不送出實體按鍵）")
                    } else {
                        (OutputMode::Normal, "UDP 實機輸出")
                    };
                    let _ = self.transport.set_output_mode(mode);
                    self.push_log(format!("[手機遙控] 已切換為{}。", label));
                    format!("輸出模式：{}", label)
                }
            }
            "ping" => match self.transport.send_ping() {
                Ok(_) => "已送出 Ping".to_owned(),
                Err(e) => format!("Ping 失敗：{}", e),
            },
            "release_all" => match self.transport.send_release_all() {
                Ok(_) => "已放開全部按鍵".to_owned(),
                Err(e) => format!("放開按鍵失敗：{}", e),
            },
            "combat_mode" => {
                let mode = if arg == "manual_first_hit" { "manual_first_hit" } else { "auto" };
                self.set_combat_mode(mode);
                format!("開戰模式：{}", crate::zh::combat_mode(mode))
            }
            "fg_guard" => {
                self.require_wow_foreground = on;
                self.vision.set_require_wow_foreground(on);
                self.save_ui_prefs();
                self.push_log(format!("[手機遙控] 僅在魔獸前景時送鍵：{}", if on { "開" } else { "關" }));
                format!("前景守衛已{}", if on { "開啟" } else { "關閉" })
            }
            "aoe_beep" => {
                self.aoe_beep_enabled = on;
                format!("AoE 提示音已{}", if on { "開啟" } else { "關閉" })
            }
            "auto_udp" => {
                self.auto_udp = on;
                self.save_ui_prefs();
                format!("啟動時自動連線已{}", if on { "開啟" } else { "關閉" })
            }
            "fish_status" => match self.transport.send_command(&cmd_fish_status(), "手機遙控 Fishing.status") {
                Ok(_) => "已要求刷新釣魚狀態".to_owned(),
                Err(e) => format!("送出失敗：{}", e),
            },
            "fish_sub" => {
                self.subscribe_fishing_telemetry(false);
                "已訂閱釣魚即時遙測".to_owned()
            }
            "fish_reset" => {
                let _ = self.transport.send_command(&cmd_fish_reset_stats(), "手機遙控 Fishing.reset");
                self.fishing_telemetry.reset_local_stats();
                self.clear_loot();
                "釣魚統計已歸零".to_owned()
            }
            "fish_trash" => match self.transport.send_command(&cmd_fish_action("trash"), "手機遙控 清廢物") {
                Ok(_) => "已送出清廢物".to_owned(),
                Err(e) => format!("送出失敗：{}", e),
            },
            "fish_cfg" => match serde_json::from_str::<Value>(arg) {
                Ok(v) => {
                    let get = |k: &str| v.get(k).and_then(|x| x.as_u64()).map(|n| n.min(u32::MAX as u64) as u32);
                    let c = &mut self.fishing_cfg;
                    if let Some(n) = get("thr") {
                        c.threshold = n;
                    }
                    if let Some(n) = get("mc") {
                        c.max_casts = n;
                    }
                    if let Some(n) = get("mk") {
                        c.max_catches = n;
                    }
                    if let Some(n) = get("li") {
                        c.lure_interval_s = n;
                    }
                    if let Some(n) = get("oe") {
                        c.open_every = n;
                    }
                    if let Some(n) = get("te") {
                        c.trash_every = n;
                    }
                    let can_send =
                        self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
                    self.save_and_push_fishing_config(can_send);
                    self.fishing_hint.clone()
                }
                Err(_) => "釣魚設定格式錯誤".to_owned(),
            },
            "gather" => {
                self.trigger_gather();
                self.prof_hint.clone()
            }
            "prof_start" => {
                if self.prof_runner.is_running() {
                    "節拍器已在執行".to_owned()
                } else {
                    if let Ok(v) = serde_json::from_str::<Value>(arg) {
                        if let Some(k) = v.get("key").and_then(|x| x.as_str()) {
                            self.prof_key = k.trim().chars().take(16).collect();
                        }
                        if let Some(n) = v.get("n").and_then(|x| x.as_u64()) {
                            self.prof_count_str = n.to_string();
                        }
                        if let Some(ms) = v.get("ms").and_then(|x| x.as_u64()) {
                            self.prof_interval_str = ms.to_string();
                        }
                    }
                    self.start_prof_runner();
                    self.prof_hint.clone()
                }
            }
            "prof_stop" => {
                self.prof_runner.stop();
                self.prof_hint = "已從手機停止批量加工節拍器。".to_owned();
                self.prof_hint.clone()
            }
            "log_clear" => {
                self.logs.clear();
                "已清除主控台紀錄".to_owned()
            }
            _ => return,
        };
        self.push_log(format!("[手機遙控 ({})] {}", source, reply));
        self.phone_reply(reply);
    }

    /// 組出手機遙控頁需要的主控台狀態
    fn phone_ctl_status(&self) -> PhoneCtlStatus {
        let (done, total) = self.prof_runner.progress();
        let c = &self.fishing_cfg;
        PhoneCtlStatus {
            allowed: self.cyd_phone_control,
            udp_open: self.transport.is_open(),
            conn: match self.conn_state {
                ConnState::Idle => 0,
                ConnState::Waiting => 1,
                ConnState::Connected => 2,
            },
            host: if self.connected_host.is_empty() {
                self.udp_host.clone()
            } else {
                self.connected_host.clone()
            },
            dry_run: self.transport.output_mode() == OutputMode::DryRun,
            auto_udp: self.auto_udp,
            ack_s: self
                .last_ack_at
                .map(|t| t.elapsed().as_secs().min(9_999) as i32)
                .unwrap_or(-1),
            combat_mode: self
                .active_profile_summary()
                .map(|s| s.combat_mode.clone())
                .unwrap_or_else(|| "auto".to_owned()),
            fg_guard: self.require_wow_foreground,
            aoe_beep: self.aoe_beep_enabled,
            vision: self.vision.is_running(),
            fish: [c.threshold, c.max_casts, c.max_catches, c.lure_interval_s, c.open_every, c.trash_every],
            prof_running: self.prof_runner.is_running(),
            prof_key: self.prof_key.clone(),
            prof_count: self.prof_count_str.trim().parse().unwrap_or(0),
            prof_ms: self.prof_interval_str.trim().parse().unwrap_or(0),
            prof_done: done,
            prof_total: total,
            gather_pending: self.gather_runner.is_pending(),
            gather_mount: self.gather_mount_key.clone(),
            gather_ms: self.gather_cast_ms.min(u32::MAX as u64) as u32,
            msg: self.phone_ctl_msg.clone(),
            msg_id: self.phone_ctl_msg_id,
        }
    }

    /// 把遙控狀態同步給手機（有變化時 0.25 秒內推送，否則每 3 秒補送）
    pub(crate) fn sync_phone_ctl(&mut self) {
        let st = self.phone_ctl_status();
        // 「最近回覆秒數」每秒都在變，簽章只取粗略分級，避免每秒重送
        let mut sig_src = st.clone();
        sig_src.ack_s = match st.ack_s {
            -1 => -1,
            0..=5 => 0,
            _ => 1,
        };
        let sig = format!("{:?}", sig_src);
        let payload = cmd_phone_ctl(&st);
        self.cyd_client.sync_keyed_phone(
            "ctl",
            sig,
            &payload,
            Duration::from_millis(250),
            Duration::from_secs(3),
        );
    }

    /// 啟動後第一次執行：依偏好自動初始化 ESP32 UDP
    pub(crate) fn maybe_auto_connect_udp(&mut self) {
        if self.auto_udp_done {
            return;
        }
        self.auto_udp_done = true;
        if self.auto_udp
            && self.transport.output_mode() == OutputMode::Normal
            && !self.transport.is_open()
            && !self.udp_host.trim().is_empty()
        {
            self.push_log("[自動連線] 依設定於啟動時初始化 ESP32 UDP。");
            self.connect_udp();
        }
    }
}
