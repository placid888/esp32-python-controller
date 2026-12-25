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
                    // 按鍵：空白沿用預設鍵，超過 15 字元拒絕
                    let keys = [("ck", "甩竿"), ("ik", "互動"), ("lk", "魚餌"), ("ok", "開物"), ("tk", "清廢")];
                    let mut bad = None;
                    for (k, label) in keys {
                        if let Some(s) = v.get(k).and_then(|x| x.as_str()) {
                            if s.trim().chars().count() > 15 {
                                bad = Some(format!("{label}按鍵超過 15 字元"));
                            }
                        }
                    }
                    if let Some(msg) = bad {
                        self.phone_reply(msg.clone());
                        return;
                    }
                    let key = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|s| s.trim().to_owned());
                    let c = &mut self.fishing_cfg;
                    if let Some(s) = key("ck") {
                        c.cast_key = s;
                    }
                    if let Some(s) = key("ik") {
                        c.interact_key = s;
                    }
                    if let Some(s) = key("lk") {
                        c.lure_key = s;
                    }
                    if let Some(s) = key("ok") {
                        c.open_key = s;
                    }
                    if let Some(s) = key("tk") {
                        c.trash_key = s;
                    }
                    *c = c.normalized();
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
            "audio_refresh" => {
                self.audio_refresh();
                self.fishing_hint.clone()
            }
            "audio_esp" => {
                self.audio_switch_to_esp();
                self.fishing_hint.clone()
            }
            "audio_restore" => {
                self.audio_restore();
                self.fishing_hint.clone()
            }
            "fish_boot_audio" | "fish_game_sound" => {
                if cmd == "fish_boot_audio" {
                    self.fishing_cfg.boot_auto_audio = on;
                } else {
                    self.fishing_cfg.sync_game_sound = on;
                }
                self.save_and_push_fishing_config(false);
                format!(
                    "{}已{}",
                    if cmd == "fish_boot_audio" { "開釣自動切喇叭" } else { "開釣自動切遊戲音效" },
                    if on { "開啟" } else { "關閉" }
                )
            }
            "fight_scan" => {
                self.rescan_fights();
                self.report_hint.clone()
            }
            "fight_sel" => match arg.parse::<usize>() {
                Ok(i) if i < self.fight_files.len() => {
                    self.select_fight(i);
                    format!("已切換到第 {} 筆紀錄", i + 1)
                }
                _ => "找不到這筆紀錄".to_owned(),
            },
            "opt_cat" => {
                let id = match arg {
                    "world" | "dungeon" | "pvp" => arg,
                    _ => "all",
                };
                self.opt_category = id.to_owned();
                self.run_opt_analysis();
                "已重新分析".to_owned()
            }
            "opt_run" => {
                self.run_opt_analysis();
                "已重新分析".to_owned()
            }
            "opt_apply" => {
                self.apply_spam_tuning_now();
                self.opt_text.lines().last().unwrap_or("").to_owned()
            }
            "fight_keep" => match arg.parse::<usize>() {
                Ok(n) => {
                    self.combat_log_keep_files = n.min(500);
                    self.save_ui_prefs();
                    format!("自動保留上限：{} 筆", self.combat_log_keep_files)
                }
                Err(_) => "保留筆數格式錯誤".to_owned(),
            },
            "fight_prune" => {
                self.prune_fight_logs();
                self.opt_text.clone()
            }
            "fight_clear" => {
                self.clear_fight_logs();
                self.opt_text.clone()
            }
            "wowlog" => {
                self.load_wow_combatlog();
                self.report_hint.clone()
            }
            c if c.starts_with("calc_") => self.calc_phone_cmd(c, arg),
            "pick" => self.phone_pick(arg),
            "node_set" => self.phone_node_set(arg),
            "tac_set" => self.phone_tac_set(arg),
            "party_set" => self.phone_party_set(arg),
            "boost_set" => self.phone_boost_set(arg),
            "pause" => self.phone_pause(arg),
            "away" => self.phone_away_set(arg),
            "timer" => self.phone_timer_set(arg),
            "prof_admin" => self.phone_profile_admin(arg),
            "char_sync" => match self.switch_to_game_character(true) {
                Ok(m) | Err(m) => m,
            },
            "loot_clear" => {
                self.clear_loot();
                "已清空拾取統計".to_owned()
            }
            _ => return,
        };
        // 狀態可能變了：較重的手機資料（戰報分析、技能計算）立刻重送
        self.phone_slow_at = Instant::now();
        self.push_log(format!("[手機遙控 ({})] {}", source, reply));
        self.phone_reply(reply);
    }

    /// 組出手機遙控頁需要的主控台狀態
    fn phone_ctl_status(&self) -> PhoneCtlStatus {
        let (done, total) = self.prof_runner.progress();
        let c = &self.fishing_cfg;
        let esp = find_esp32_speaker(&self.audio_devices, self.board_s31);
        let gs = self.game_audio.as_ref().map(|g| g.status()).unwrap_or_default();
        let aw = self.away.with(|s| s.clone());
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
            fish_keys: [
                c.cast_key.clone(),
                c.interact_key.clone(),
                c.lure_key.clone(),
                c.open_key.clone(),
                c.trash_key.clone(),
            ],
            away_on: aw.enabled,
            away_kinds: aw.kinds.clone(),
            away_left: aw.remaining_s(Instant::now()),
            away_min: aw.timer_min,
            away_reason: aw.last_reason.clone(),
            away_hit: aw.hit_id,
            prof_running: self.prof_runner.is_running(),
            prof_key: self.prof_key.clone(),
            prof_count: self.prof_count_str.trim().parse().unwrap_or(0),
            prof_ms: self.prof_interval_str.trim().parse().unwrap_or(0),
            prof_done: done,
            prof_total: total,
            gather_pending: self.gather_runner.is_pending(),
            gather_mount: self.gather_mount_key.clone(),
            gather_ms: self.gather_cast_ms.min(u32::MAX as u64) as u32,
            audio_cur: self
                .audio_current_default_id
                .as_deref()
                .map(|id| label_for_id(&self.audio_devices, id).to_owned())
                .unwrap_or_else(|| "未知裝置".to_owned()),
            audio_esp: esp.is_some(),
            audio_is_esp: match (&esp, &self.audio_current_default_id) {
                (Some(d), Some(cur)) => d.id.eq_ignore_ascii_case(cur),
                _ => false,
            },
            audio_can_restore: crate::audio_switcher::restore_target(
                &self.audio_devices,
                self.audio_prev_default_id.as_deref(),
                self.audio_current_default_id.as_deref(),
            )
            .is_some(),
            gs_state: gs.state,
            gs_text: gs.text,
            gs_n: gs.listeners,
            wow_scale: crate::wow_perf::live_scale_pct(),
            boot_auto_audio: self.fishing_cfg.boot_auto_audio,
            sync_game_sound: self.fishing_cfg.sync_game_sound,
            msg: self.phone_ctl_msg.clone(),
            msg_id: self.phone_ctl_msg_id,
        }
    }

    /// 把遙控狀態同步給手機（有變化時 0.25 秒內推送，否則每 3 秒補送）
    /// 遊戲警示與聲音串流：啟動背景執行緒、更新讀取位置、把警示寫進主控台紀錄
    fn pump_game_feeds(&mut self, refresh_pos: bool) {
        if self.game_alerts.is_none() {
            let guard = self.away.clone();
            self.game_alerts = Some(crate::game_alerts::AlertWatcher::start(
                self.cyd_client.phones.send_handle(),
                std::sync::Arc::new(move |kind| guard.on_alert(kind)),
            ));
            self.game_audio = Some(crate::game_audio::GameAudio::start(self.cyd_client.phones.audio_wants()));
            crate::game_view::start(self.cyd_client.phones.view_wants());
        }
        self.cyd_client.phones.set_remote_allowed(self.cyd_phone_control);
        if refresh_pos {
            let pos = self
                .active_profile_summary()
                .map(|s| s.identity_guard)
                .filter(|g| g.enabled && (self.cyd_client.phones.active() || self.vision.is_combat_running()))
                .map(|g| (g.x, g.y, g.tolerance));
            if let Some(w) = &self.game_alerts {
                if let Ok(mut p) = w.pos.lock() {
                    *p = pos;
                }
            }
        }
        let alerts = self.game_alerts.as_ref().map(|w| w.drain()).unwrap_or_default();
        for a in alerts {
            if a.kind == 13 {
                self.fight.died();
            }
            if !self.cyd_client.phones.active() {
                continue;
            }
            let label = crate::game_alerts::kind_label(a.kind);
            self.push_log(if a.text.is_empty() {
                format!("🔔 遊戲警示：{label}（已轉給手機）")
            } else {
                format!("🔔 遊戲警示：{label}｜{}（已轉給手機）", a.text)
            });
        }
    }

    pub(crate) fn sync_phone_ctl(&mut self) {
        let refresh = Instant::now() >= self.phone_slow_at;
        self.pump_game_feeds(refresh);
        self.poll_away();
        self.poll_auto_character();
        let st = self.phone_ctl_status();
        // 「最近回覆秒數」每秒都在變，簽章只取粗略分級，避免每秒重送
        let mut sig_src = st.clone();
        sig_src.ack_s = match st.ack_s {
            -1 => -1,
            0..=5 => 0,
            _ => 1,
        };
        // 定時剩餘秒數每 30 秒才算變化（手機自己倒數）
        if sig_src.away_left > 0 {
            sig_src.away_left /= 30;
        }
        let sig = format!("{:?}", sig_src);
        let payload = cmd_phone_ctl(&st);
        self.cyd_client.sync_keyed_phone(
            "ctl",
            sig,
            &payload,
            Duration::from_millis(250),
            Duration::from_secs(3),
        );

        // 戰報分析與技能計算比較重：每 1.5 秒（或遙控後立刻）重算一次，有變化才送
        let now = Instant::now();
        if now >= self.phone_slow_at && self.cyd_client.phones.active() {
            self.phone_slow_at = now + Duration::from_millis(1500);
            let anal = self.fight_phone_payload();
            self.cyd_client.sync_keyed_phone(
                "anal",
                anal.to_string(),
                &anal,
                Duration::ZERO,
                Duration::from_secs(15),
            );
            let ncfg = self.pick_phone_payload();
            self.cyd_client.sync_keyed_phone(
                "ncfg",
                ncfg.to_string(),
                &ncfg,
                Duration::ZERO,
                Duration::from_secs(15),
            );
            let loot = self.loot_phone_payload();
            self.cyd_client.sync_keyed_phone("loot", loot.to_string(), &loot, Duration::ZERO, Duration::from_secs(15));
            let tac = self.tactics_phone_payload();
            self.cyd_client.sync_keyed_phone("tac", tac.to_string(), &tac, Duration::ZERO, Duration::from_secs(15));
            let calc = self.calc_phone_payload();
            self.cyd_client.sync_keyed_phone(
                "calc",
                calc.to_string(),
                &calc,
                Duration::ZERO,
                Duration::from_secs(15),
            );
        }
    }

    /// 手機戰報分析頁：選中的那筆紀錄、跨場分析與 WoWCombatLog
    fn fight_phone_payload(&self) -> Value {
        const MAX_TEXT: usize = 3000;
        let cut = |t: &str| t.chars().take(MAX_TEXT).collect::<String>();
        let files: Vec<String> = self
            .fight_files
            .iter()
            .take(60)
            .map(|p| p.file_name().and_then(|n| n.to_str()).unwrap_or("fight").to_owned())
            .collect();
        let rep = self.current_report.as_ref().map(|r| {
            let total = r.total_dispatches.max(1) as f64;
            let keys: Vec<Value> = r
                .per_key
                .iter()
                .map(|(k, n)| {
                    json!([
                        k,
                        r.skill_names.get(k).cloned().unwrap_or_default(),
                        n,
                        ((*n as f64) * 1000.0 / total).round() / 10.0
                    ])
                })
                .collect();
            json!({
                "name": r.file_name,
                "spec": r.class_spec_zh(),
                "dur": (r.duration_s * 10.0).round() / 10.0,
                "sent": r.total_dispatches,
                "eff": r.effective_casts,
                "util": (r.utilization_pct * 10.0).round() / 10.0,
                "apm": (r.apm * 10.0).round() / 10.0,
                "idle": r.idle_gaps,
                "idle_max": (r.max_idle_gap_s * 100.0).round() / 100.0,
                "ack": [r.ack_ok, r.ack_err],
                "keys": keys,
                "spam": r.spam_keys.iter().map(|(k, n)| json!([k, n])).collect::<Vec<_>>(),
                "dmg": combat_report::format_damage_lines(r),
                "sug": r.suggestions,
                "err": r.error.clone().unwrap_or_default(),
            })
        });
        let wl = self.wow_combatlog_report.as_ref().map(|c| {
            json!({
                "name": c.file_name,
                "who": c.player_name,
                "dur": (c.duration_s * 10.0).round() / 10.0,
                "dps": c.dps.round(),
                "total": c.total_damage.round(),
                "crit": (c.crit_pct * 10.0).round() / 10.0,
                "intr": c.interrupts_done,
                "spells": c.top_spells.iter().take(12).map(|(n, d, h)| json!([n, d.round(), h])).collect::<Vec<_>>(),
                "err": c.error.clone().unwrap_or_default(),
            })
        });
        json!({
            "cmd": "anal",
            "files": files,
            "sel": self.selected_fight_idx,
            "rep": rep,
            "cat": self.opt_category,
            "opt": cut(&self.opt_text),
            "tune": self.opt_summary.as_ref().is_some_and(|s| !s.spam_tuning.is_empty()),
            "keep": self.combat_log_keep_files,
            "rec": self.recorder.is_recording(),
            "wl": wl,
            "hint": self.report_hint,
        })
    }

    /// 啟動後第一次執行：依偏好自動初始化 ESP32 UDP
    pub(crate) fn maybe_auto_connect_udp(&mut self) {
        if self.auto_udp_done {
            return;
        }
        // S31 的 IP 可能換過，等剛啟動時的掃描結果
        if self.board_s31 && self.lan_discoverer.scanning {
            return;
        }
        self.auto_udp_done = true;
        if self.auto_udp
            && crate::ui_snapshot::snapshot_dir().is_none()
            && !self.transport.is_open()
            && !self.udp_host.trim().is_empty()
        {
            // 主控台一律從模擬模式開始；勾了自動連線就是要實機輸出。只連線，不會開始送按鍵
            let _ = self.transport.set_output_mode(OutputMode::Normal);
            self.push_log("[自動連線] 依設定於啟動時初始化 ESP32 UDP。");
            self.connect_udp();
        }
    }
}

/// 主控台按鈕與手機遙控共用的動作（釣魚喇叭、戰報分析）
impl ControllerApp {
    pub(crate) fn audio_refresh(&mut self) {
        self.audio_devices = list_active_playback_devices();
        self.audio_current_default_id = get_default_playback_id();
        self.fishing_hint = format!("已偵測到 {} 個啟用中的播放裝置。", self.audio_devices.len());
    }

    /// 把 Windows 預設播放裝置切到目前這塊板子的喇叭（記住原本的裝置以便還原）
    pub(crate) fn audio_switch_to_esp(&mut self) {
        self.audio_switch(self.board_s31);
    }

    pub(crate) fn audio_switch(&mut self, s31: bool) {
        self.audio_devices = list_active_playback_devices();
        let Some(target) = find_esp32_speaker(&self.audio_devices, s31).cloned() else {
            self.fishing_hint = "⚠ 沒找到這塊板子的喇叭，請確認 USB 有接上，再重新整理裝置。".to_owned();
            self.push_log(format!("[音訊錯誤] {}", self.fishing_hint));
            return;
        };
        if self.audio_prev_default_id.is_none() {
            if let Some(cur_id) = get_default_playback_id() {
                if !cur_id.eq_ignore_ascii_case(&target.id) {
                    self.audio_prev_default_id = Some(cur_id);
                }
            }
        }
        match set_default_playback_id(&target.id) {
            Ok(()) => {
                self.audio_current_default_id = Some(target.id.clone());
                self.fishing_hint = format!("✅ 已切換 Windows 預設音訊至：{}", target.label);
                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                self.unbind_wow_speaker();
            }
            Err(err) => {
                self.fishing_hint = format!("❌ 切換音訊失敗：{}", err);
                self.push_log(format!("[音訊錯誤] {}", err));
            }
        }
    }

    /// 還原切到釣魚喇叭之前的預設播放裝置
    pub(crate) fn audio_restore(&mut self) {
        self.audio_devices = list_active_playback_devices();
        let cur = get_default_playback_id().or_else(|| self.audio_current_default_id.clone());
        let Some(prev_id) = crate::audio_switcher::restore_target(
            &self.audio_devices,
            self.audio_prev_default_id.as_deref(),
            cur.as_deref(),
        ) else {
            self.fishing_hint = "沒有可還原的原本喇叭。".to_owned();
            return;
        };
        match set_default_playback_id(&prev_id) {
            Ok(()) => {
                self.audio_current_default_id = Some(prev_id.clone());
                let lbl = label_for_id(&self.audio_devices, &prev_id).to_owned();
                self.fishing_hint = format!("✅ 已還原 Windows 預設音訊至：{}", lbl);
                self.push_log(format!("[音訊切換] {}", self.fishing_hint));
                self.audio_prev_default_id = None;
            }
            Err(err) => {
                self.fishing_hint = format!("❌ 還原音訊失敗：{}", err);
                self.push_log(format!("[音訊錯誤] {}", err));
            }
        }
    }

    pub(crate) fn rescan_fights(&mut self) {
        self.fight_files = list_fight_files();
        self.selected_fight_idx = 0;
        self.current_report = self.fight_files.first().map(|p| analyze_fight_file(p));
        self.report_hint = format!("已掃描到 {} 筆戰鬥紀錄。", self.fight_files.len());
    }

    pub(crate) fn select_fight(&mut self, idx: usize) {
        if let Some(p) = self.fight_files.get(idx) {
            self.selected_fight_idx = idx;
            self.current_report = Some(analyze_fight_file(p));
        }
    }

    /// 跨場分析（目前職業／專精、目前分類）
    pub(crate) fn run_opt_analysis(&mut self) {
        let files = list_fight_files();
        let (cls, spec) = self
            .active_profile_summary()
            .map(|s| (s.selected_class.clone(), s.selected_spec.clone()))
            .unwrap_or_default();
        let summary = combat_optimizer::analyze_history(
            &files,
            Some(cls.as_str()).filter(|c| !c.is_empty()),
            Some(spec.as_str()).filter(|c| !c.is_empty()),
            Some(self.opt_category.as_str()),
            500,
        );
        self.opt_text = combat_optimizer::format_summary(&summary, &cls);
        self.opt_summary = Some(summary);
    }

    /// 把跨場分析的防連發建議寫進目前專精（只調高、先備份）
    pub(crate) fn apply_spam_tuning_now(&mut self) {
        let tuning = self
            .opt_summary
            .as_ref()
            .map(|s| s.spam_tuning.clone())
            .unwrap_or_default();
        if tuning.is_empty() {
            self.opt_text = format!("{}\n目前沒有防連發建議，先跑一次跨場分析。", self.opt_text);
            return;
        }
        let profile = self.selected_profile.clone();
        let mut changed_keys = Vec::new();
        let ok = self.run_profile_admin(|root| {
            let changed = combat_optimizer::apply_spam_tuning(root, &profile, &tuning)?;
            if changed.is_empty() {
                return Err("目前冷卻已經不低於建議值，不需要調整".to_owned());
            }
            changed_keys = changed.clone();
            Ok(format!("已調高鍵 {} 的防連發冷卻", changed.join("、")))
        });
        if ok {
            self.opt_text = format!("{}\n✅ 已套用：鍵 {}", self.opt_text, changed_keys.join("、"));
        } else {
            self.opt_text = format!("{}\n{}", self.opt_text, self.profile_admin_hint);
        }
    }

    /// 手機管理設定檔：複製目前的、改名、刪除（與主控台相同：先備份，戰鬥或 UDP 連線中拒絕）
    pub(crate) fn phone_profile_admin(&mut self, arg: &str) -> String {
        use crate::profile_admin::{self as pa, PhoneProfileOp};
        let op = match pa::parse_phone_profile_op(arg) {
            Ok(op) => op,
            Err(e) => return e,
        };
        let cur = self.selected_profile.clone();
        let ok = match op {
            PhoneProfileOp::New { name } => self.run_profile_admin(|root| pa::create_profile(root, &cur, &name)),
            PhoneProfileOp::Rename { from, name } => self.run_profile_admin(|root| pa::rename_profile(root, &from, &name)),
            PhoneProfileOp::Delete { name } => self.run_profile_admin(|root| pa::delete_profile(root, &name)),
        };
        if ok {
            // 設定檔清單立刻重送給手機
            self.cyd_client.reset_throttle();
        }
        self.profile_admin_hint.clone()
    }

    /// 依保留上限刪除最舊的戰鬥紀錄
    pub(crate) fn prune_fight_logs(&mut self) {
        if self.combat_log_keep_files == 0 {
            self.opt_text = "目前保留上限為 0（不限），不會刪除舊紀錄。".to_owned();
        } else if let Some(dir) = combat_recorder::combat_logs_directory() {
            let removed = combat_recorder::prune_old_fight_logs(&dir, self.combat_log_keep_files, None);
            self.fight_files = list_fight_files();
            self.selected_fight_idx = 0;
            self.current_report = self.fight_files.first().map(|p| analyze_fight_file(p));
            self.opt_text = format!(
                "已清理 {} 筆過舊戰鬥紀錄（目前保留最新 {} 筆）。",
                removed,
                self.fight_files.len()
            );
            self.push_log(format!("[戰鬥紀錄] {}", self.opt_text));
        }
    }

    /// 刪除全部戰鬥紀錄（呼叫端負責二次確認）
    pub(crate) fn clear_fight_logs(&mut self) {
        if self.recorder.is_recording() {
            self.opt_text = "戰鬥紀錄中，請先停止戰鬥循環再歸零。".to_owned();
        } else if let Some(dir) = combat_recorder::combat_logs_directory() {
            let n = combat_optimizer::clear_combat_logs(&dir);
            self.fight_files = list_fight_files();
            self.selected_fight_idx = 0;
            self.current_report = None;
            self.opt_summary = None;
            self.opt_text = format!("已刪除 {} 筆戰鬥紀錄。", n);
            self.push_log(format!("[戰鬥紀錄] 已歸零，刪除 {} 筆。", n));
        }
    }

    /// 解析魔獸 WoWCombatLog 最新一場
    pub(crate) fn load_wow_combatlog(&mut self) {
        if let Some(path) = find_latest_combatlog_file() {
            let parsed = analyze_combatlog_file(&path);
            self.report_hint = format!("已解析魔獸戰報：{}", parsed.file_name);
            self.wow_combatlog_report = Some(parsed);
        } else {
            self.report_hint =
                "找不到魔獸 _retail_\\Logs\\WoWCombatLog-*.txt（請確認遊戲內已執行 /combatlog）。".to_owned();
        }
    }
}
