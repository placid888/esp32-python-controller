//! S31 控制台上每個按鈕實際做的事；全部呼叫主控台原本的函式

use super::{plain, Act, Say};
use crate::side_screen::{LinkPref, SideScreen};
use crate::transport::OutputMode;
use crate::ControllerApp;
use serde_json::json;
use std::net::UdpSocket;
use std::time::Instant;

fn onoff(on: bool) -> &'static str {
    if on { "已開啟" } else { "已關閉" }
}

impl ControllerApp {
    /// 要按兩次的：第一次只記下來，回傳 false
    pub(super) fn panel_confirm(&mut self, a: Act) -> bool {
        let yes = self.s31_panel.asked(a);
        self.s31_panel.ask = (!yes).then(|| (a, Instant::now()));
        yes
    }

    pub(super) fn panel_do(&mut self, a: Act) {
        let began = Instant::now();
        // 中間按了別的，就要重新按兩次
        if self.s31_panel.ask.is_some_and(|(b, _)| b != a) {
            self.s31_panel.ask = None;
        }
        // 剛調過的數字先存，免得被後面的動作蓋掉；還在調同一個就不用
        let same = matches!((a, &self.s31_panel.pend), (Act::Step(id, _), Some(p)) if p.1 == id);
        if !same {
            if let Some(m) = self.panel_settle(true) {
                self.push_log(format!("[S31 控制台] {m}"));
            }
        }
        // None＝什麼都不顯示；空字串＝用剛寫進紀錄的那一句
        let said = match self.panel_run(a) {
            None => {
                self.s31_panel.msg = None;
                return;
            }
            Some(s) if s.is_empty() => self.toast_msg.as_ref().filter(|t| t.2 >= began).map(|t| plain(&t.0)).unwrap_or_default(),
            Some(s) => {
                self.push_log(format!("[S31 控制台] {s}"));
                s
            }
        };
        self.s31_panel.msg = (!said.is_empty()).then(|| (said, Instant::now()));
    }

    fn panel_run(&mut self, a: Act) -> Option<String> {
        let logged = String::new;
        Some(match a {
            Act::Tab(_) | Act::Back | Act::Guide | Act::Seen => return None,
            Act::Next("report") => {
                self.s31_panel.report_at += 1;
                return None;
            }
            Act::Next("tiers") => {
                self.s31_panel.dungeon.0 += 1;
                return None;
            }
            Act::Next("dungeons") => {
                self.s31_panel.dungeon.2 += 1;
                return None;
            }
            Act::DungeonTier(i) => {
                (self.s31_panel.dungeon.1, self.s31_panel.dungeon.2) = (usize::from(i), 0);
                return None;
            }
            Act::DungeonShow(inst) => {
                self.quest_guide.show_bosses(u32::from(inst));
                return None;
            }
            Act::Next("days") => {
                self.s31_panel.days_at += 1;
                return None;
            }
            Act::Next("book") => {
                self.s31_panel.book_at += 1;
                return None;
            }
            Act::Next("foes") => {
                self.s31_panel.foes_at += 1;
                return None;
            }
            Act::Next("index") => {
                self.s31_panel.index_at += 1;
                return None;
            }
            Act::Next("cool") => {
                self.s31_panel.cool_at += 1;
                return None;
            }
            Act::Next("spells") => {
                self.s31_panel.spells.0 += 1;
                return None;
            }
            Act::Spell(n) => {
                self.s31_panel.spells.1 = n;
                return None;
            }
            Act::Spec(n) => {
                self.spec_pick(n);
                return None;
            }
            Act::Talents(n) => {
                self.s31_panel.spec.page = Some(usize::from(n));
                return None;
            }
            Act::Next("remind") => {
                self.s31_panel.remind_at += 1;
                return None;
            }
            Act::Next("lessons") => {
                self.s31_panel.lessons_at += 1;
                return None;
            }
            Act::Next("week") => {
                self.s31_panel.week_at += 1;
                return None;
            }
            Act::Good(_) | Act::Owner(_) | Act::Next("goods" | "good" | "owners") => {
                self.goods_do(a);
                return None;
            }
            Act::Trade(_) | Act::TradeLine(_) | Act::TradeStep(_) | Act::TradeNeed(_) | Act::TradeAbout(_) | Act::Next("trades" | "lines" | "steps" | "needs" | "about") => {
                self.trades_do(a);
                return None;
            }
            Act::WayPart(_) | Act::WayRace(_) | Act::WayEra(_) | Act::Rota(_) | Act::RotaStage(_) | Act::RotaSpec(_) | Act::Next("way_home" | "way_every" | "way_parts" | "way_list" | "way_race" | "way_bag" | "rota_more" | "rota_list" | "rota_pick") => {
                self.way_do(a);
                return None;
            }
            Act::Next("backups") => {
                self.s31_panel.backups_at += 1;
                return None;
            }
            Act::Lesson(n) => {
                self.lesson_pick(usize::from(n));
                return None;
            }
            Act::Next(id @ ("lesson_say" | "lesson_back" | "lesson_next" | "lesson_ok")) => return self.lesson_do(id),
            Act::Next("week_say") => self.week_say(),
            Act::Next("goal_auto") => self.goal_auto(),
            Act::Next("goal_none") => self.goal_none(),
            Act::Next("backup") => self.backup_now(),
            Act::Restore(stamp) => return self.restore_press(stamp),
            Act::Look(id) => self.look_press(id),
            Act::Step(id, dir) => {
                if !self.more_step(id, dir > 0) {
                    self.panel_step(id, dir);
                }
                return None;
            }
            Act::Flag(id) => self.panel_flag(id),
            Act::Next("voice") => self.voice_test(),
            Act::Next("today") => self.today_say(),
            Act::Next(id) => self.panel_next(id),
            Act::SetKey(i, k) => self.panel_set_key(i, k),
            Act::Slot(i) => self.panel_slot(i),
            Act::Up(i) => self.panel_up(i, false),
            Act::BossUp(i) => self.panel_up(i, true),
            Act::AoePick(i) => self.panel_aoe_list(Some(i)),
            Act::AoeClear => self.panel_aoe_list(None),
            Act::Alert(k) => self.panel_alert(k),
            Act::Away => {
                let on = self.away.with(|s| s.enabled);
                self.phone_away_set(&json!({ "on": !on }).to_string())
            }
            Act::CharSync => match self.switch_to_game_character(true) {
                Ok(m) | Err(m) => m,
            },
            Act::AutoUdp => {
                self.auto_udp ^= true;
                self.save_ui_prefs();
                format!("開主控台就自動連線{}", onoff(self.auto_udp))
            }
            Act::StopAll => {
                if self.panel_fishing() {
                    self.panel_stop_fishing();
                }
                self.s31_panel.go.cancel();
                self.stop_all();
                "已全部停止並中斷連線".to_owned()
            }
            Act::Prof => {
                if self.prof_runner.is_running() {
                    self.prof_runner.stop();
                    return Some("已停止加工".to_owned());
                }
                if self.vision.is_combat_running() || self.panel_fishing() {
                    return Some("請先停止戰鬥循環與釣魚".to_owned());
                }
                if !self.panel_confirm(a) {
                    return None;
                }
                self.start_prof_runner();
                plain(&self.prof_hint)
            }
            Act::Dummy(what) => return self.dummy_do(what),
            Act::OpenLit => self.open_lit_slots(),
            Act::ShowQuest(id) => {
                self.quest_guide.show_again(id);
                return None;
            }
            Act::QuickPick(i) => self.quick_pick(i),
            Act::QuickReset => {
                if !self.panel_confirm(a) {
                    return None;
                }
                self.quick_reset()
            }
            Act::Reapply => {
                if !self.panel_confirm(a) {
                    return None;
                }
                self.level_begin()
            }
            Act::Combat => {
                if !self.vision.is_combat_running() {
                    if crate::side_turn::standing() == Some(true) {
                        return Some("畫面是直的，先關掉「副屏直立」再開始".to_owned());
                    }
                    if self.panel_fishing() {
                        return Some("正在釣魚，請先停止釣魚".to_owned());
                    }
                    let mock = self.transport.is_open() && self.transport.output_mode() == OutputMode::DryRun;
                    if !mock {
                        if let Some(said) = self.go_first(a) {
                            return said;
                        }
                    }
                    if !self.panel_confirm(a) {
                        return None;
                    }
                    if !mock {
                        self.wow_to_front(false);
                    }
                }
                self.toggle_combat_loop();
                logged()
            }
            Act::Aoe => {
                self.toggle_aoe_mode("S31");
                logged()
            }
            Act::Scene(id) => {
                self.apply_scene_mode(id);
                self.reload_running_combat().unwrap_or_default()
            }
            Act::Wow => {
                self.wow_to_front(true);
                return None;
            }
            Act::FixAll => return self.fix_all(),
            Act::Tell(i) => return self.check_tell(i),
            Act::Locate => self.locate_now(),
            Act::Layout(w) => {
                if let Some(m) = self.layout_refuse(w, self.panel_fishing()) {
                    return Some(m.to_owned());
                }
                if let Some(said) = self.go_first(a) {
                    return said;
                }
                if !self.panel_confirm(a) {
                    return None;
                }
                self.wow_to_front(false);
                self.layout_begin(w)
            }
            Act::Hush => {
                self.locate_hush();
                return None;
            }
            Act::AddonSync => {
                if !self.panel_confirm(a) {
                    return None;
                }
                self.sync_addon_now();
                // 原本的訊息會列出每個檔案，S31 上放不下
                match &self.version_hint {
                    h if h.contains("重開魔獸") => "插件已更新，請完全關掉魔獸再開".to_owned(),
                    h if h.contains("/reload") => "插件已更新，在遊戲裡輸入 /reload 就生效".to_owned(),
                    h => plain(h),
                }
            }
            Act::GameMode => {
                self.send_game_mode();
                return None;
            }
            Act::Connect => {
                self.s31_panel.go.cancel();
                if self.transport.is_open() {
                    self.stop_all();
                    "已中斷連線，自動操作全部停止".to_owned()
                } else {
                    // 在 S31 上按「連線」就是要真的送按鍵；只連線，不會開始動作
                    let _ = self.transport.set_output_mode(OutputMode::Normal);
                    self.connect_udp();
                    logged()
                }
            }
            Act::Pause => {
                let p = if self.vision.is_paused() { "0" } else { "1" };
                self.phone_pause(p)
            }
            Act::CombatMode => {
                let manual = self.active_profile_summary().is_some_and(|s| s.combat_mode == "manual_first_hit");
                self.set_combat_mode(if manual { "auto" } else { "manual_first_hit" });
                self.reload_running_combat().unwrap_or_default()
            }
            Act::Profile(i) => {
                let name = self.loaded_config.doc.as_ref().and_then(|d| d.profile_names().get(i).cloned())?;
                self.switch_profile_from_cyd(&name);
                if self.selected_profile == name { format!("角色設定檔：{name}") } else { "沒有換成功，請先停止戰鬥循環".to_owned() }
            }
            Act::Fish => {
                if self.panel_fishing() {
                    return Some(self.panel_stop_fishing());
                }
                if self.vision.is_combat_running() {
                    return Some("戰鬥循環執行中，請先停止".to_owned());
                }
                if let Some(said) = self.go_first(a) {
                    return said;
                }
                if !self.panel_confirm(a) {
                    return None;
                }
                // 要把魔獸叫到最前面，會等一下，不能卡住介面
                let (sink, fight, tx) = (self.transport.command_sink(), self.vision.is_combat_running(), self.s31_panel.notes.0.clone());
                let _ = std::thread::Builder::new().name("s31-fish".to_owned()).spawn(move || {
                    let _ = tx.send(crate::remote_input::start_fishing(&sink, fight, "S31 開始釣魚"));
                });
                "正在開始釣魚".to_owned()
            }
            Act::FishAudio => {
                self.fishing_cfg.boot_auto_audio ^= true;
                self.save_and_push_fishing_config(false);
                format!("釣魚自動切喇叭{}", onoff(self.fishing_cfg.boot_auto_audio))
            }
            Act::FishGameSound => {
                self.fishing_cfg.sync_game_sound ^= true;
                self.save_and_push_fishing_config(false);
                format!("釣魚自動切遊戲音效{}", onoff(self.fishing_cfg.sync_game_sound))
            }
            Act::CatchMore => {
                self.s31_panel.catch_at += 1;
                return None;
            }
            Act::CatchClear => {
                if !self.panel_confirm(a) {
                    return None;
                }
                self.clear_loot();
                self.s31_panel.catch_at = 0;
                "釣到的清單已清空，重新算起".to_owned()
            }
            Act::FishReset => {
                let _ = self.transport.send_command(&crate::cmd_fish_reset_stats(), "S31 釣魚歸零");
                self.fishing_telemetry.reset_local_stats();
                "釣魚次數已歸零".to_owned()
            }
            Act::Speaker => {
                if self.s31_probe.state().speaker { self.audio_restore() } else { self.audio_switch(true) }
                plain(&self.fishing_hint)
            }
            Act::Guard(id, on) => self.phone_tac_set(&json!({ "g": id, "en": on }).to_string()),
            Act::Foreground => {
                self.require_wow_foreground ^= true;
                self.vision.set_require_wow_foreground(self.require_wow_foreground);
                self.save_ui_prefs();
                format!("只在魔獸最前面時送按鍵{}", onoff(self.require_wow_foreground))
            }
            Act::Side => {
                self.set_side_screen(self.side_screen.is_none());
                format!("電腦副屏{}", onoff(self.side_screen.is_some()))
            }
            Act::Quality => {
                // 一般 → 高畫質 → 速度優先
                let (fast, high, name) = match (self.side_screen_fast, self.side_screen_high) {
                    (false, false) => (false, true, "高畫質：走 USB 時彩色小字更清楚"),
                    (false, true) => (true, true, "速度優先：動作比較順，漸層會有色帶"),
                    (true, _) => (false, false, "一般畫質"),
                };
                (self.side_screen_fast, self.side_screen_high) = (fast, high);
                if let Some(s) = &self.side_screen {
                    s.set_fast(fast);
                    s.set_high(high);
                }
                self.save_ui_prefs();
                name.to_owned()
            }
            Act::Link => {
                let (link, name) = match self.side_screen_link {
                    LinkPref::Auto => (LinkPref::Usb, "只用 USB"),
                    LinkPref::Usb => (LinkPref::Wifi, "只用 Wi-Fi"),
                    LinkPref::Wifi => (LinkPref::Auto, "自動，有接 USB 就用 USB"),
                };
                self.side_screen_link = link;
                if let Some(s) = &self.side_screen {
                    s.set_link(link);
                }
                self.save_ui_prefs();
                format!("副屏傳輸：{name}")
            }
            Act::Touch => {
                self.side_screen_touch ^= true;
                if let Some(s) = &self.side_screen {
                    s.set_touch(self.side_screen_touch);
                }
                self.save_ui_prefs();
                format!("點副屏操作電腦{}", onoff(self.side_screen_touch))
            }
            Act::Sound => {
                self.side_screen_sound ^= true;
                if let Some(s) = &self.side_screen {
                    s.set_sound(self.side_screen_sound.then_some(self.side_screen_volume));
                }
                self.save_ui_prefs();
                format!("S31 播電腦聲音{}", onoff(self.side_screen_sound))
            }
            Act::Stand => {
                let up = crate::side_turn::standing().is_none();
                if up {
                    if self.side_screen.is_none() {
                        return Some("請先打開「電腦副屏」".to_owned());
                    }
                    if self.vision.is_combat_running() || self.panel_fishing() {
                        return Some("請先停止戰鬥循環與釣魚".to_owned());
                    }
                    if crate::remote_input::wow_running() && !self.panel_confirm(a) {
                        return None;
                    }
                }
                crate::side_turn::turn(up);
                if up { "正在轉成直立…" } else { "正在轉回橫的…" }.to_owned()
            }
            Act::StandSide => {
                self.side_screen_right_down ^= true;
                crate::side_turn::set_right_down(self.side_screen_right_down);
                // 畫面沒變時不會重送，重新連線才會馬上換方向
                if self.side_screen.is_some() && crate::side_turn::standing().is_some() {
                    self.side_screen = None;
                    self.set_side_screen(true);
                } else {
                    self.save_ui_prefs();
                }
                format!("立起來時 S31 {}朝下", if self.side_screen_right_down { "右邊" } else { "左邊" })
            }
            Act::Quest => {
                self.quest_guide_on ^= true;
                self.quest_set_at = Instant::now();
                self.save_ui_prefs();
                format!("點任務顯示攻略{}", onoff(self.quest_guide_on))
            }
            Act::Report => {
                self.s31_report ^= true;
                self.save_ui_prefs();
                format!("打完一場自動顯示報告{}", onoff(self.s31_report))
            }
            Act::Home => {
                self.s31_home ^= true;
                self.save_ui_prefs();
                format!("沒在戰鬥時顯示總覽{}", onoff(self.s31_home))
            }
            Act::BossAuto => {
                self.s31_boss ^= true;
                self.quest_set_at = Instant::now();
                self.save_ui_prefs();
                format!("進副本自動顯示首領攻略{}", onoff(self.s31_boss))
            }
            Act::Auto(id) => {
                let said = self.s31_auto.press(id);
                if id == "voice" {
                    self.say(Say::Note, &said);
                }
                self.quest_set_at = Instant::now();
                self.save_ui_prefs();
                said
            }
            Act::Remind => {
                self.s31_remind ^= true;
                self.quest_set_at = Instant::now();
                self.save_ui_prefs();
                format!("自動跳出提醒{}", onoff(self.s31_remind))
            }
            Act::BringBack => {
                self.side_bring_back ^= true;
                crate::window_home::set_on(self.side_bring_back);
                self.save_ui_prefs();
                format!("遊戲模式時把副屏的視窗搬回主螢幕{}", onoff(self.side_bring_back))
            }
            Act::AutoMode => {
                self.s31_auto_mode ^= true;
                self.wow_watch.reset();
                self.save_ui_prefs();
                format!("魔獸開著時自動切到遊戲模式{}", onoff(self.s31_auto_mode))
            }
        })
    }

    /// 停止一定要停得下來：按鍵沒連線時也直接告訴 S31
    fn panel_stop_fishing(&mut self) -> String {
        let cmd = crate::cmd_fish_stop();
        let sent = self.transport.is_open() && self.transport.send_command(&cmd, "S31 停止釣魚").is_ok();
        let direct = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(cmd.to_string().as_bytes(), (self.s31_host.as_str(), 8888))).is_ok();
        if sent || direct { "已送出停止釣魚".to_owned() } else { "停止失敗，請按 S31 主頁的「全部放開」".to_owned() }
    }

    /// 轉完的結果；轉不動要說原因
    pub(crate) fn poll_side_turn(&mut self) {
        let Some(r) = crate::side_turn::take_done() else { return };
        let said = match r {
            Ok(true) => "副屏已轉成直立，把 S31 立起來看".to_owned(),
            Ok(false) => "副屏已轉回橫的".to_owned(),
            Err(e) => format!("轉不過去：{e}"),
        };
        self.push_log(format!("[S31 控制台] {said}"));
        self.s31_panel.msg = Some((said, Instant::now()));
    }

    /// 開關電腦副屏（設定頁與 S31 控制台共用）
    pub(crate) fn set_side_screen(&mut self, on: bool) {
        let sound = self.side_screen_sound.then_some(self.side_screen_volume);
        self.side_screen = on.then(|| SideScreen::start(self.side_screen_fast, self.side_screen_high, self.side_screen_touch, sound, self.side_screen_link));
        self.save_ui_prefs();
    }
}
