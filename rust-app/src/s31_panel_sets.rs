//! S31 控制台上可以改的數字、開關與按鍵，以及放它們的細部頁
//!
//! 數字按 －／＋ 換到下一格，停手 0.9 秒才存檔：每次存檔都會先備份，戰鬥循環也要重新套用，不能每按一下做一次。

use super::*;
use crate::config::{ProfileSummary, RuntimeSettingsPatch};
use crate::fishing::FishingConfig;
use crate::phone_pick::check_key;
use crate::phone_tactics::PARTY_STRATEGIES;
use crate::profession::PROFESSION_PRESETS;

/// 第一排技能格
const SLOTS: &str = "1234567890";
const SETTLE: Duration = Duration::from_millis(900);

/// 選按鍵那一頁的方格
pub(super) const KEY_CHOICES: [&str; 27] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "shift+1", "shift+2", "shift+3", "shift+4", "shift+5", "shift+6", "shift+7",
    "shift+8", "shift+9", "shift+0", "q", "e", "r", "f", "f11", "-", "tab",
];

/// 可以改的按鍵：（代號, 名稱）。`f_` 開頭是釣魚的
pub(super) const KEYS: [(&str, &str); 16] = [
    ("lowhp", "低血保命"),
    ("int", "自動斷法"),
    ("disp", "優先驅散"),
    ("tab", "換目標"),
    ("p_emergency", "緊急大補"),
    ("p_heal", "常規單補"),
    ("p_aoe", "群補"),
    ("p_shield", "護盾／HoT"),
    ("loot", "互動拾取"),
    ("skin", "剝皮"),
    ("prof", "批量加工"),
    ("f_cast", "釣魚：甩竿"),
    ("f_interact", "釣魚：收竿"),
    ("f_lure", "釣魚：魚餌"),
    ("f_open", "釣魚：開箱"),
    ("f_trash", "釣魚：清廢物"),
];
/// 前面這幾個放在「改按鍵」頁，後面的在「釣魚細部」
const PLAIN_KEYS: usize = 11;

/// 離開模式可以選的警示
const ALERTS: [u8; 8] = [8, 13, 14, 22, 9, 18, 4, 6];

fn patch_key<'a>(p: &'a mut RuntimeSettingsPatch, id: &str) -> Option<&'a mut String> {
    Some(match id {
        "lowhp" => &mut p.reflex_guard.lowhp_key,
        "int" => &mut p.reflex_guard.interrupt_key,
        "disp" => &mut p.dispel_guard.key,
        "tab" => &mut p.aoe_mode.as_mut()?.tab_key,
        "p_emergency" => &mut p.party_support.emergency_key,
        "p_heal" => &mut p.party_support.heal_key,
        "p_aoe" => &mut p.party_support.aoe_key,
        "p_shield" => &mut p.party_support.shield_key,
        "loot" => &mut p.profession_assist.interact_key,
        "skin" => &mut p.profession_assist.skin_key,
        _ => return None,
    })
}

fn fish_key<'a>(c: &'a mut FishingConfig, id: &str) -> Option<&'a mut String> {
    Some(match id {
        "f_cast" => &mut c.cast_key,
        "f_interact" => &mut c.interact_key,
        "f_lure" => &mut c.lure_key,
        "f_open" => &mut c.open_key,
        "f_trash" => &mut c.trash_key,
        _ => return None,
    })
}

/// shift+3 → Shift+3、tab → Tab、f → F
pub(super) fn key_name(k: &str) -> String {
    let mut out = String::new();
    for (i, part) in k.split('+').enumerate() {
        if i > 0 {
            out.push('+');
        }
        let mut c = part.chars();
        if let Some(first) = c.next() {
            out.extend(first.to_uppercase());
            out.push_str(c.as_str());
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Unit {
    Ms,
    Sec,
    Min,
    Pct,
    /// 其他單位；第二個是 0 的意思
    Of(&'static str, &'static str),
}

impl Unit {
    fn show(self, v: u64) -> String {
        match self {
            Unit::Ms if v == 0 => "馬上".to_owned(),
            Unit::Ms if v < 1000 => format!("0.{} 秒", format!("{v:03}").trim_end_matches('0')),
            Unit::Ms if v % 1000 == 0 => format!("{} 秒", v / 1000),
            Unit::Ms => format!("{:.1} 秒", v as f64 / 1000.0),
            Unit::Sec if v == 0 => "不用".to_owned(),
            Unit::Sec if v % 60 == 0 => format!("{} 分鐘", v / 60),
            Unit::Sec => format!("{v} 秒"),
            Unit::Min if v == 0 => "不用".to_owned(),
            Unit::Min if v >= 60 && v % 60 == 0 => format!("{} 小時", v / 60),
            Unit::Min => format!("{v} 分鐘"),
            Unit::Pct => format!("{v}%"),
            Unit::Of(_, zero) if v == 0 && !zero.is_empty() => zero.to_owned(),
            Unit::Of(u, _) => format!("{v} {u}"),
        }
    }
}

struct Num {
    id: &'static str,
    label: &'static str,
    list: &'static [u64],
    unit: Unit,
}

const COOLDOWN: &[u64] = &[300, 500, 1000, 1500, 2000, 3000, 4000, 5000, 8000, 10000, 15000];
const LONG: &[u64] = &[500, 1000, 2000, 3000, 5000, 8000, 10000, 15000, 20000, 30000];
const PCT: &[u64] = &[5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100];
const EVERY: &[u64] = &[0, 5, 10, 15, 20, 30, 40, 50, 80, 100];
const TOTAL: &[u64] = &[0, 10, 20, 50, 100, 150, 200, 300, 500, 1000];

const NUMS: [Num; 27] = [
    Num { id: "lowhp_cd", label: "低血保命：間隔", list: COOLDOWN, unit: Unit::Ms },
    Num { id: "int_cd", label: "自動斷法：間隔", list: COOLDOWN, unit: Unit::Ms },
    Num { id: "disp_cd", label: "優先驅散：間隔", list: COOLDOWN, unit: Unit::Ms },
    Num { id: "hb_ms", label: "心跳停多久算斷", list: &[300, 500, 800, 1000, 1500, 2000, 3000, 5000], unit: Unit::Ms },
    Num { id: "id_n", label: "身分不符要連續", list: &[1, 2, 3, 4, 5, 6, 8, 10], unit: Unit::Of("次", "") },
    Num { id: "aoe_min", label: "幾隻算群怪", list: &[2, 3, 4, 5, 6, 7, 8, 9, 10], unit: Unit::Of("隻", "") },
    Num { id: "aoe_in", label: "多久換成群怪", list: &[0, 300, 500, 1000, 1500, 2000, 3000, 5000], unit: Unit::Ms },
    Num { id: "aoe_out", label: "多久換回單體", list: LONG, unit: Unit::Ms },
    Num { id: "ooc", label: "脫戰多久回單體", list: LONG, unit: Unit::Ms },
    Num { id: "tab_ms", label: "換目標前等", list: &[50, 100, 200, 300, 500, 800, 1000, 1500, 2000, 3000], unit: Unit::Ms },
    Num { id: "tab_n", label: "換目標最多試", list: &[1, 2, 3, 4, 5, 6, 8, 10], unit: Unit::Of("次", "") },
    Num { id: "p_emergency", label: "緊急大補血線", list: PCT, unit: Unit::Pct },
    Num { id: "p_heal", label: "常規單補血線", list: PCT, unit: Unit::Pct },
    Num { id: "p_aoe", label: "群補血線", list: PCT, unit: Unit::Pct },
    Num { id: "p_min", label: "幾個人才群補", list: &[2, 3, 4, 5], unit: Unit::Of("人", "") },
    Num { id: "loot_ms", label: "脫戰多久才拾取", list: &[150, 300, 500, 800, 1000, 1500, 2000, 3000, 5000], unit: Unit::Ms },
    Num { id: "skin_n", label: "剝皮按幾次", list: &[1, 2, 3, 4, 5], unit: Unit::Of("次", "") },
    Num { id: "f_thr", label: "水花門檻（越小越靈）", list: &[20, 30, 40, 50, 60, 70, 80, 100, 120, 150, 200, 300, 500, 800, 1200, 2000, 4000], unit: Unit::Of("", "") },
    Num { id: "f_casts", label: "甩幾竿就停", list: TOTAL, unit: Unit::Of("竿", "不限") },
    Num { id: "f_catches", label: "上鉤幾次就停", list: TOTAL, unit: Unit::Of("次", "不限") },
    Num { id: "f_lure", label: "多久上一次魚餌", list: &[0, 120, 300, 600, 900, 1200, 1800, 3600], unit: Unit::Sec },
    Num { id: "f_open", label: "每幾竿開箱子", list: EVERY, unit: Unit::Of("竿", "不開") },
    Num { id: "f_trash", label: "每幾竿清廢物", list: EVERY, unit: Unit::Of("竿", "不清") },
    Num { id: "vol", label: "S31 播放音量", list: &[5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100], unit: Unit::Pct },
    Num { id: "timer", label: "過多久全部停止", list: &[0, 15, 30, 45, 60, 90, 120, 180, 240, 360, 480], unit: Unit::Min },
    Num { id: "prof_n", label: "加工次數", list: &[1, 5, 10, 20, 30, 50, 80, 100, 150, 200, 300, 500], unit: Unit::Of("次", "") },
    Num { id: "prof_ms", label: "加工間隔", list: &[500, 1000, 1500, 1800, 2000, 2200, 2300, 2500, 3000, 4000, 5000, 8000], unit: Unit::Ms },
];

/// 往上或往下找清單裡的下一格；已經到底就不動
fn step(list: &[u64], v: u64, up: bool) -> u64 {
    let next = if up { list.iter().find(|x| **x > v) } else { list.iter().rev().find(|x| **x < v) };
    next.copied().unwrap_or(v)
}

/// 讀，有給新的就先寫
fn io<T: Copy + TryFrom<u64> + TryInto<u64>>(r: &mut T, new: Option<u64>) -> Option<u64> {
    if let Some(n) = new.and_then(|n| T::try_from(n).ok()) {
        *r = n;
    }
    (*r).try_into().ok()
}

fn patch_num(p: &mut RuntimeSettingsPatch, id: &str, new: Option<u64>) -> Option<u64> {
    if id == "ooc" {
        // 存檔時以另外這一欄為準，兩邊要一起改
        if new.is_some() {
            p.aoe_ooc_exit_delay_ms = new;
        }
        return io(&mut p.aoe_mode.as_mut()?.ooc_exit_delay_ms, new);
    }
    match id {
        "lowhp_cd" => io(&mut p.reflex_guard.lowhp_cooldown_ms, new),
        "int_cd" => io(&mut p.reflex_guard.interrupt_cooldown_ms, new),
        "disp_cd" => io(&mut p.dispel_guard.cooldown_ms, new),
        "hb_ms" => io(&mut p.heartbeat_guard.timeout_ms, new),
        "id_n" => io(&mut p.identity_guard.confirm_reads, new),
        "aoe_min" => io(&mut p.aoe_mode.as_mut()?.auto_min_enemies, new),
        "aoe_in" => io(&mut p.aoe_mode.as_mut()?.auto_enter_ms, new),
        "aoe_out" => io(&mut p.aoe_mode.as_mut()?.auto_exit_ms, new),
        "tab_ms" => io(&mut p.aoe_mode.as_mut()?.tab_delay_ms, new),
        "tab_n" => io(&mut p.aoe_mode.as_mut()?.tab_max_attempts, new),
        "p_emergency" => io(&mut p.party_support.emergency_pct, new),
        "p_heal" => io(&mut p.party_support.heal_pct, new),
        "p_aoe" => io(&mut p.party_support.aoe_pct, new),
        "p_min" => io(&mut p.party_support.aoe_min_count, new),
        "loot_ms" => io(&mut p.profession_assist.loot_delay_ms, new),
        "skin_n" => io(&mut p.profession_assist.skin_attempts, new),
        _ => None,
    }
}

fn fish_num(c: &mut FishingConfig, id: &str, new: Option<u64>) -> Option<u64> {
    match id {
        "f_thr" => io(&mut c.threshold, new),
        "f_casts" => io(&mut c.max_casts, new),
        "f_catches" => io(&mut c.max_catches, new),
        "f_lure" => io(&mut c.lure_interval_s, new),
        "f_open" => io(&mut c.open_every, new),
        "f_trash" => io(&mut c.trash_every, new),
        _ => None,
    }
}

/// 設定檔裡的開關：（代號, 名稱）
const FLAGS: [(&str, &str); 7] = [
    ("aoe_ooc", "脫戰自動回單體"),
    ("aoe_sound", "換群怪提示音"),
    ("aoe_text", "遊戲上顯示大字"),
    ("party", "小隊補師"),
    ("loot", "戰後自動拾取"),
    ("skin", "戰後自動剝皮"),
    ("tab", "自動換目標"),
];

fn patch_flag<'a>(p: &'a mut RuntimeSettingsPatch, id: &str) -> Option<&'a mut bool> {
    Some(match id {
        "aoe_ooc" => &mut p.aoe_mode.as_mut()?.auto_exit_on_ooc,
        "aoe_sound" => &mut p.aoe_mode.as_mut()?.sound_enabled,
        "aoe_text" => &mut p.aoe_mode.as_mut()?.overlay_enabled,
        "tab" => &mut p.aoe_mode.as_mut()?.auto_tab,
        "party" => &mut p.party_support.enabled,
        "loot" => &mut p.profession_assist.auto_loot,
        "skin" => &mut p.profession_assist.auto_skin,
        _ => return None,
    })
}

fn next_of<T: Copy + PartialEq>(list: &[T], now: T) -> T {
    let i = list.iter().position(|x| *x == now).map_or(0, |i| (i + 1) % list.len());
    list[i]
}

fn mark_name(m: &str) -> &'static str {
    match m {
        "pre_combat" => "開戰前上印記",
        "post_combat" => "開戰後上印記",
        _ => "不用",
    }
}

fn edge_name(e: crate::mouse_bridge::Edge) -> &'static str {
    use crate::mouse_bridge::Edge::*;
    match e {
        Off => "不用",
        Left => "從左邊推過去",
        Right => "從右邊推過去",
        Top => "從上面推過去",
        Bottom => "從下面推過去",
    }
}

fn slot_name(i: u8) -> String {
    format!("Skill_{}", &SLOTS[i as usize..=i as usize])
}

/// 把一個技能排到前一個開著的技能前面
fn move_up(list: &[String], name: &str, on: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = list.to_vec();
    if let Some(i) = out.iter().position(|s| s == name) {
        if let Some(j) = out[..i].iter().rposition(|s| on(s)) {
            let s = out.remove(i);
            out.insert(j, s);
        }
    }
    out
}

/// 選按鍵那一頁
pub(super) fn pick_cells(v: &View, i: usize) -> Vec<Cell> {
    let now = v.keys.get(i).map(String::as_str).unwrap_or_default();
    let mut out: Vec<Cell> = KEY_CHOICES
        .iter()
        .enumerate()
        .map(|(n, k)| {
            let look = if *k == now { Look::On } else { Look::Plain };
            let mut c = cell(n as i32 % 7, n as i32 / 7, key_name(k).replace("Shift+", "S+"), "", look, Act::SetKey(i, k));
            c.cols = 7;
            c
        })
        .collect();
    let mut back = cell(6, 3, "返回", "", Look::Plain, Act::Back);
    back.cols = 7;
    out.push(back);
    out
}

impl ControllerApp {
    /// 目前的數字；剛按過還沒存的優先
    fn panel_num(&self, p: &mut RuntimeSettingsPatch, id: &str) -> Option<u64> {
        if let Some((_, _, v, _)) = self.s31_panel.pend.as_ref().filter(|x| x.1 == id) {
            return Some(*v);
        }
        patch_num(p, id, None).or_else(|| fish_num(&mut self.fishing_cfg.clone(), id, None)).or_else(|| match id {
            "vol" => Some(self.side_screen_volume.into()),
            "timer" => Some(self.away.with(|s| if s.deadline.is_some() { s.timer_min.into() } else { 0 })),
            "prof_n" => self.prof_count_str.trim().parse().ok(),
            "prof_ms" => self.prof_interval_str.trim().parse().ok(),
            _ => None,
        })
    }

    fn num_cell(&self, p: &mut RuntimeSettingsPatch, col: i32, row: i32, id: &str) -> Option<Cell> {
        let n = NUMS.iter().find(|n| n.id == id)?;
        let v = self.panel_num(p, id)?;
        Some(cell(col, row, n.label, n.unit.show(v), Look::Plain, Act::Step(n.id, 0)))
    }

    /// 按了 －／＋：先記著，停手才存
    pub(super) fn panel_step(&mut self, id: &'static str, dir: i8) {
        let Some(sum) = self.active_profile_summary() else { return };
        let Some(n) = NUMS.iter().find(|n| n.id == id) else { return };
        let Some(v) = self.panel_num(&mut Self::draft_from_summary(&sum), id) else { return };
        self.s31_panel.pend = Some((self.selected_profile.clone(), id, step(n.list, v, dir > 0), Instant::now()));
    }

    /// 停手了（或 `now`＝要做別的事了）就存檔，回傳要顯示的訊息
    pub(super) fn panel_settle(&mut self, now: bool) -> Option<String> {
        if !self.s31_panel.pend.as_ref().is_some_and(|p| now || p.3.elapsed() > SETTLE) {
            return None;
        }
        let (who, id, v, _) = self.s31_panel.pend.take()?;
        if who != self.selected_profile {
            return None;
        }
        let n = NUMS.iter().find(|n| n.id == id)?;
        let what = format!("{}：{}", n.label, n.unit.show(v));
        Some(match id {
            "vol" => {
                self.side_screen_volume = v as u8;
                if let Some(s) = &self.side_screen {
                    s.set_sound(self.side_screen_sound.then_some(self.side_screen_volume));
                }
                self.save_ui_prefs();
                what
            }
            "timer" => self.phone_timer_set(&v.to_string()),
            "prof_n" => {
                self.prof_count_str = v.to_string();
                what
            }
            "prof_ms" => {
                self.prof_interval_str = v.to_string();
                what
            }
            _ if fish_num(&mut self.fishing_cfg, id, Some(v)).is_some() => self.panel_save_fishing(what),
            _ => self.save_patch(|p| {
                patch_num(p, id, Some(v)).ok_or("目前角色沒有這個設定")?;
                Ok(what.clone())
            }),
        })
    }

    fn panel_save_fishing(&mut self, what: String) -> String {
        let send = self.transport.is_open() || self.transport.output_mode() == OutputMode::DryRun;
        self.save_and_push_fishing_config(send);
        if ["失敗", "錯誤"].iter().any(|w| self.fishing_hint.contains(w)) {
            self.fishing_hint.clone()
        } else if send {
            what
        } else {
            format!("{what}；連線後才會送到板子")
        }
    }

    pub(super) fn panel_flag(&mut self, id: &str) -> String {
        let label = FLAGS.iter().find(|f| f.0 == id).map_or(id, |f| f.1);
        self.save_patch(|p| {
            let f = patch_flag(p, id).ok_or("目前角色沒有這個設定")?;
            *f = !*f;
            Ok(format!("{label}{}", if *f { "已開啟" } else { "已關閉" }))
        })
    }

    pub(super) fn panel_set_key(&mut self, i: usize, key: &str) -> String {
        let Some((id, label)) = KEYS.get(i) else { return String::new() };
        let what = format!("{label}：{}", key_name(key));
        if *id == "prof" {
            self.prof_key = key.to_owned();
            return what;
        }
        if let Some(k) = fish_key(&mut self.fishing_cfg, id) {
            *k = key.to_owned();
            return self.panel_save_fishing(what);
        }
        self.save_patch(|p| {
            *patch_key(p, id).ok_or("目前角色沒有這個設定")? = check_key(key)?;
            Ok(what.clone())
        })
    }

    /// 輪流換下一個選項
    pub(super) fn panel_next(&mut self, id: &str) -> String {
        match id {
            "strategy" => self.save_patch(|p| {
                let s = &mut p.party_support.strategy;
                *s = next_of(&PARTY_STRATEGIES, PARTY_STRATEGIES.iter().copied().find(|x| x == s).unwrap_or_default()).to_owned();
                Ok(format!("補師方式：{}", crate::zh::party_strategy(s)))
            }),
            "slot" => self.save_patch(|p| {
                let s = &mut p.party_support.support_slot;
                *s = (*s + 1) % 6;
                Ok(if *s == 0 { "補誰：血最少的人".to_owned() } else { format!("補誰：第 {s} 格") })
            }),
            "mark" => self.save_patch(|p| {
                let m = &mut p.hunter_mark.hunter_mark_mode;
                *m = next_of(&["off", "pre_combat", "post_combat"], ["pre_combat", "post_combat"].into_iter().find(|x| x == m).unwrap_or("off")).to_owned();
                Ok(format!("獵人印記：{}", mark_name(m)))
            }),
            "edge" => {
                use crate::mouse_bridge::Edge::*;
                self.mouse_edge = next_of(&[Off, Left, Right, Top, Bottom], self.mouse_edge);
                self.save_ui_prefs();
                format!("滑鼠移到 S31：{}", edge_name(self.mouse_edge))
            }
            _ => {
                self.prof_preset_idx = (self.prof_preset_idx + 1) % PROFESSION_PRESETS.len();
                let p = &PROFESSION_PRESETS[self.prof_preset_idx];
                self.prof_interval_str = p.default_interval_ms.to_string();
                format!("加工項目：{}", p.label)
            }
        }
    }

    /// 開關第一排的一格技能
    pub(super) fn panel_slot(&mut self, i: u8) -> String {
        let name = slot_name(i);
        let on = self.active_profile_summary().is_some_and(|s| s.active_nodes.iter().any(|n| n.0 == name));
        self.set_slots(&[name], !on)
    }

    /// 技能往前一格；`boss`＝王戰用的順序
    pub(super) fn panel_up(&mut self, i: u8, boss: bool) -> String {
        let Some(sum) = self.active_profile_summary() else { return "沒有載入角色設定".to_owned() };
        let list = if boss && !sum.boss_priority.skill_priority.is_empty() { &sum.boss_priority.skill_priority } else { &sum.skill_priority };
        let name = self.fight.label(&slot_name(i));
        let list = move_up(list, &slot_name(i), |s| sum.active_nodes.iter().any(|n| n.0 == s));
        self.save_patch(|p| {
            if boss {
                p.boss_priority.skill_priority = list.clone();
            } else {
                p.skill_priority = Some(list.clone());
            }
            Ok(format!("「{name}」往前一格"))
        })
    }

    /// 群怪名單：加入或拿掉；None＝清空
    pub(super) fn panel_aoe_list(&mut self, i: Option<u8>) -> String {
        let say = i.map(|i| self.fight.label(&slot_name(i))).unwrap_or_default();
        self.save_patch(|p| {
            let list = &mut p.aoe_mode.as_mut().ok_or("目前角色沒有群怪設定")?.skill_priority;
            let Some(i) = i else {
                list.clear();
                return Ok("群怪名單已清空，全部技能都會用".to_owned());
            };
            let name = slot_name(i);
            Ok(if list.contains(&name) {
                list.retain(|s| *s != name);
                format!("群怪時不用「{say}」")
            } else {
                list.push(name);
                format!("群怪時會用「{say}」")
            })
        })
    }

    pub(super) fn panel_alert(&mut self, kind: u8) -> String {
        let (on, mut k) = self.away.with(|s| (s.enabled, s.kinds.clone()));
        if k.contains(&kind) { k.retain(|x| *x != kind) } else { k.push(kind) }
        self.phone_away_set(&serde_json::json!({ "on": on, "k": k }).to_string())
    }

    /// 改按鍵那兩頁的一格
    fn key_cell(&self, keys: &[String], col: i32, row: i32, i: usize) -> Cell {
        let k = keys.get(i).map(String::as_str).unwrap_or_default();
        cell(col, row, KEYS[i].1, if k.is_empty() { "沒有設定".to_owned() } else { format!("按鍵 {}", key_name(k)) }, Look::Plain, Act::Tab(PICK + i))
    }

    pub(super) fn panel_keys(&self, sum: Option<&ProfileSummary>) -> Vec<String> {
        let mut p = sum.map(Self::draft_from_summary);
        let mut f = self.fishing_cfg.clone();
        KEYS.iter()
            .map(|(id, _)| match fish_key(&mut f, id) {
                Some(k) => k.clone(),
                None if *id == "prof" => self.prof_key.clone(),
                None => p.as_mut().and_then(|p| patch_key(p, id)).map(|k| k.clone()).unwrap_or_default(),
            })
            .map(|k| k.trim().to_lowercase())
            .collect()
    }

    /// 技能、群怪、其他，和各個細部頁
    pub(super) fn more_pages(&self, sum: Option<&ProfileSummary>, keys: &[String], pages: &mut [Vec<Cell>; PAGES]) {
        let back = |row| cell(2, row, "返回", "", Look::Plain, Act::Back);
        let go = |col, row, label: &str, value: &str, page| cell(col, row, label, value, Look::Plain, Act::Tab(page));

        let (fight, dry, open) = (self.vision.is_combat_running(), self.transport.output_mode() == OutputMode::DryRun, self.transport.is_open());
        pages[MENU] = vec![
            go(0, 0, "畫面與任務", "副屏、音量、滑鼠", SCREEN),
            go(1, 0, "小隊補師", "血線、方式、補誰", PARTY),
            go(2, 0, "拾取與加工", "拾取、剝皮、批量加工", LIFE),
            go(0, 1, "掛機自動停止", "定時、遇到狀況就停", AWAY),
            go(1, 1, "遊戲介面", "重新抓座標、標準介面", LAYOUT),
            go(2, 1, "一鍵檢查", "不能打的時候按這裡", CHECK),
            cell(0, 2, "照遊戲換角色", "讀遊戲裡現在是誰", if fight { Look::Off } else { Look::Plain }, Act::CharSync),
            if self.s31_panel.asked(Act::Reapply) {
                cell(1, 2, "再按一次套用", if fight { "會先停止戰鬥循環" } else { "會先自動備份" }, Look::Ask, Act::Reapply)
            } else {
                cell(1, 2, "重新套用循環", "技能格照職業重新設定", Look::Plain, Act::Reapply)
            },
            go(2, 2, "技能說明", "每個技能做什麼", SPELLS),
            self.remind_entry(),
            go(1, 3, "副本攻略", "每隻首領怎麼打", DUNGEON),
            cell(2, 3, "全部停止", "全部停下，並中斷連線", Look::Plain, Act::StopAll),
        ];

        // 畫面與任務：前面幾個在 s31_panel.rs，這裡補上會調數字的
        let busy = self.prof_runner.is_running();
        let preset = PROFESSION_PRESETS[self.prof_preset_idx].label;
        let make = if busy {
            let (n, all) = self.prof_runner.progress();
            cell(1, 2, "停止加工", format!("已按 {n} / {all} 次"), Look::On, Act::Prof)
        } else if fight || self.panel_fishing() {
            cell(1, 2, "開始加工", "戰鬥循環或釣魚中，要先停止", Look::Off, Act::Prof)
        } else if !open && !dry {
            cell(1, 2, "開始加工", "要先按「連線」", Look::Off, Act::Prof)
        } else if self.s31_panel.asked(Act::Prof) {
            cell(1, 2, "再按一次開始", format!("會一直按 {}", key_name(&self.prof_key)), Look::Ask, Act::Prof)
        } else {
            cell(1, 2, "開始加工", format!("按鍵 {}，要按兩次才會開始", key_name(&self.prof_key)), Look::Plain, Act::Prof)
        };

        let mut alerts = vec![
            switch(0, 0, "遇到狀況就停", self.away.with(|s| s.enabled), Act::Away),
        ];
        let kinds = self.away.with(|s| s.kinds.clone());
        for (i, k) in ALERTS.iter().enumerate() {
            alerts.push(switch(i as i32 % 3, i as i32 / 3 + 1, crate::game_alerts::kind_label(*k), kinds.contains(k), Act::Alert(*k)));
        }
        alerts.push(back(3));

        for i in PLAIN_KEYS..KEYS.len() {
            let n = i - PLAIN_KEYS + 6;
            pages[FISH_MORE].push(self.key_cell(keys, n as i32 % 3, n as i32 / 3, i));
        }
        pages[FISH_MORE].push(back(3));
        for i in 0..PLAIN_KEYS {
            pages[KEY_LIST].push(self.key_cell(keys, i as i32 % 3, i as i32 / 3, i));
        }
        pages[KEY_LIST].push(back(3));

        let Some(sum) = sum else {
            pages[AWAY] = alerts;
            for p in [SCREEN, LIFE, PARTY, ORDER, BOSS_ORDER, AOE_LIST, GUARD_MORE] {
                pages[p].push(back(3));
            }
            return;
        };
        let mut patch = Self::draft_from_summary(sum);
        let p = &mut patch;
        let mut put = |pages: &mut [Vec<Cell>; PAGES], page: usize, list: &[(i32, i32, &str)]| {
            for (col, row, id) in list {
                pages[page].extend(self.num_cell(p, *col, *row, id));
            }
        };
        put(pages, FISH_MORE, &[(0, 0, "f_thr"), (1, 0, "f_casts"), (2, 0, "f_catches"), (0, 1, "f_lure"), (1, 1, "f_open"), (2, 1, "f_trash")]);
        put(pages, SCREEN, &[(1, 2, "vol")]);
        put(pages, GUARD_MORE, &[(0, 0, "lowhp_cd"), (1, 0, "int_cd"), (2, 0, "disp_cd"), (0, 1, "hb_ms"), (1, 1, "id_n")]);
        put(pages, CROWD, &[(0, 2, "aoe_min"), (1, 2, "aoe_in"), (2, 2, "aoe_out"), (0, 3, "ooc"), (1, 3, "tab_ms"), (2, 3, "tab_n")]);
        put(pages, LIFE, &[(2, 0, "skin_n"), (0, 1, "loot_ms"), (2, 1, "prof_n"), (0, 2, "prof_ms")]);
        put(pages, PARTY, &[(0, 1, "p_emergency"), (1, 1, "p_heal"), (2, 1, "p_aoe"), (0, 2, "p_min")]);
        put(pages, AWAY, &[(1, 0, "timer")]);
        if let Some(c) = pages[AWAY].first_mut() {
            c.span = 2;
            let left = self.away.with(|s| s.remaining_s(Instant::now()));
            if left >= 0 && self.s31_panel.pend.is_none() {
                c.value = format!("還有 {} 分鐘", (left + 59) / 60);
            }
        }
        pages[AWAY].extend(alerts);

        let mut flag = |pages: &mut [Vec<Cell>; PAGES], page: usize, col, row, id: &'static str| {
            let label = FLAGS.iter().find(|f| f.0 == id).map_or("", |f| f.1);
            if let Some(on) = patch_flag(&mut patch, id) {
                pages[page].push(switch(col, row, label, *on, Act::Flag(id)));
            }
        };
        flag(pages, CROWD, 2, 0, "tab");
        flag(pages, CROWD, 0, 1, "aoe_ooc");
        flag(pages, CROWD, 1, 1, "aoe_sound");
        flag(pages, CROWD, 2, 1, "aoe_text");
        flag(pages, LIFE, 0, 0, "loot");
        flag(pages, LIFE, 1, 0, "skin");
        flag(pages, PARTY, 0, 0, "party");
        for (col, id, label) in [(0, "aoe", "群怪模式"), (1, "aoe_auto", "自動判斷群怪")] {
            if let Some((on, _)) = crate::phone_tactics::guard_state(&patch, id) {
                pages[CROWD].push(switch(col, 0, label, on, Act::Guard(id, !on)));
            }
        }

        pages[LIFE].extend([
            cell(1, 1, "加工項目", preset.split(" (").next().unwrap_or(preset), Look::Plain, Act::Next("prof")),
            make.wide(2),
            go(0, 3, "改按鍵", "拾取、剝皮、加工", KEY_LIST).wide(2),
            back(3),
        ]);
        let ps = &sum.party_support;
        let who = if ps.support_slot == 0 { "血最少的人".to_owned() } else { format!("第 {} 格", ps.support_slot) };
        pages[PARTY].extend([
            cell(1, 0, "補師方式", crate::zh::party_strategy(&ps.strategy), Look::Plain, Act::Next("strategy")),
            cell(2, 0, "補誰", who, Look::Plain, Act::Next("slot")),
            go(1, 2, "改按鍵", "大補、單補、群補、護盾", KEY_LIST).wide(2),
            back(3),
        ]);
        pages[SCREEN].push(cell(2, 2, "滑鼠移到 S31", edge_name(self.mouse_edge), Look::Plain, Act::Next("edge")));
        pages[SCREEN].push(back(3));
        if sum.selected_class == "hunter" {
            pages[GUARD_MORE].push(cell(2, 1, "獵人印記", mark_name(&sum.hunter_mark.hunter_mark_mode), Look::Plain, Act::Next("mark")));
        }
        pages[GUARD_MORE].push(back(3));

        // 技能：開關、順序、群怪名單
        let on = |name: &str| sum.active_nodes.iter().any(|n| n.0 == name);
        for i in 0..10u8 {
            let (name, key, col, row) = (slot_name(i), &SLOTS[i as usize..=i as usize], i32::from(i) % 3, i32::from(i) / 3);
            let label = self.fight.label(&name);
            let mut c = switch(col, row, &label, on(&name), Act::Slot(i));
            c.value = format!("{key} 號　{}", if on(&name) { "開" } else { "關" });
            pages[SKILLS].push(c);
            let used = sum.aoe_mode.skill_priority.iter().position(|s| *s == name);
            let mut c = switch(col, row, &label, used.is_some(), Act::AoePick(i));
            c.value = match used {
                Some(n) => format!("{key} 號　排第 {}", n + 1),
                None => format!("{key} 號　不用"),
            };
            pages[AOE_LIST].push(c);
        }
        pages[SKILLS].push(go(1, 3, "施放順序", "亮好幾個時先按哪個", ORDER));
        pages[SKILLS].push(go(2, 3, "群怪名單", if sum.aoe_mode.skill_priority.is_empty() { "空的，全部都用" } else { "群怪時只用這些" }, AOE_LIST));
        pages[AOE_LIST].push(cell(1, 3, "清空名單", "空的＝全部技能都用", Look::Plain, Act::AoeClear));
        pages[AOE_LIST].push(back(3));

        let boss = if sum.boss_priority.skill_priority.is_empty() { &sum.skill_priority } else { &sum.boss_priority.skill_priority };
        for (page, list) in [(ORDER, &sum.skill_priority), (BOSS_ORDER, boss)] {
            let mut n = 0;
            for s in list.iter().filter(|s| on(s)) {
                let Some(i) = s.strip_prefix("Skill_").and_then(|k| SLOTS.find(k)).filter(|_| s.len() == 7) else { continue };
                let key = &SLOTS[i..=i];
                let mut c = cell(n % 3, n / 3, format!("{}　{}", n + 1, self.fight.label(s)), format!("{key} 號，按一下往前"), Look::Plain, if page == ORDER { Act::Up(i as u8) } else { Act::BossUp(i as u8) });
                if n == 0 {
                    c.value = format!("{key} 號，最先按");
                    c.act = None;
                }
                pages[page].push(c);
                n += 1;
            }
            // 十格全開時沒有空位，從戰後報告也進得去
            if page == ORDER && n < 10 {
                pages[page].push(go(0, 3, "木樁測試", "找出傷害最高的順序", DUMMY));
            }
            pages[page].push(back(3));
        }
        pages[ORDER].push(go(1, 3, "王戰順序", if sum.boss_priority.enabled { "開著" } else { "關著" }, BOSS_ORDER));
        pages[BOSS_ORDER].push(switch(1, 3, "使用王戰順序", sum.boss_priority.enabled, Act::Guard("boss", !sum.boss_priority.enabled)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_step_through_their_list() {
        for n in &NUMS {
            assert!(n.list.windows(2).all(|w| w[0] < w[1]), "{}", n.id);
        }
        let l = &[5, 10, 20];
        assert_eq!((step(l, 10, true), step(l, 10, false), step(l, 7, true), step(l, 7, false)), (20, 5, 10, 5));
        assert_eq!((step(l, 20, true), step(l, 5, false), step(l, 99, true)), (20, 5, 99));
        assert_eq!([0, 50, 300, 1500, 2200, 8000].map(|v| Unit::Ms.show(v)), ["馬上", "0.05 秒", "0.3 秒", "1.5 秒", "2.2 秒", "8 秒"]);
        assert_eq!(Unit::Of("竿", "不限").show(0), "不限");
        assert_eq!((Unit::Min.show(90), Unit::Min.show(120)), ("90 分鐘".to_owned(), "2 小時".to_owned()));
    }

    /// 每個數字的每一格都要通過存檔時的檢查
    #[test]
    fn every_choice_can_be_saved() {
        let base = || RuntimeSettingsPatch { aoe_mode: Some(Default::default()), ..ControllerApp::default_draft() };
        for n in &NUMS {
            for v in n.list {
                let mut p = base();
                if patch_num(&mut p, n.id, Some(*v)).is_none() {
                    assert!(n.id.starts_with("f_") || ["vol", "timer", "prof_n", "prof_ms"].contains(&n.id), "{}", n.id);
                    break;
                }
                // 緊急血線不能高於常規血線，這兩個會互相擋是正常的
                if n.id == "p_emergency" {
                    p.party_support.heal_pct = 100;
                } else if n.id == "p_heal" {
                    p.party_support.emergency_pct = 5;
                }
                p.validate().unwrap_or_else(|e| panic!("{} {v}：{e}", n.id));
                assert_eq!(patch_num(&mut p, n.id, None), Some(*v));
            }
        }
        for (id, _) in FLAGS {
            assert!(patch_flag(&mut base(), id).is_some(), "{id}");
        }
        for (id, _) in KEYS {
            let known = patch_key(&mut base(), id).is_some() || fish_key(&mut Default::default(), id).is_some() || id == "prof";
            assert!(known, "{id}");
        }
        for k in KEY_CHOICES {
            assert_eq!(check_key(k).as_deref(), Ok(k));
        }
    }

    #[test]
    fn a_skill_moves_past_the_one_that_is_on() {
        let l: Vec<String> = ["Skill_1", "Skill_2", "Skill_3"].map(str::to_owned).to_vec();
        assert_eq!(move_up(&l, "Skill_3", |s| s != "Skill_2"), ["Skill_3", "Skill_1", "Skill_2"]);
        assert_eq!(move_up(&l, "Skill_3", |_| true), ["Skill_1", "Skill_3", "Skill_2"]);
        assert_eq!(move_up(&l, "Skill_1", |_| true), l);
    }

    #[test]
    fn key_names() {
        assert_eq!(["shift+3", "tab", "f", "-"].map(key_name), ["Shift+3", "Tab", "F", "-"]);
    }
}
