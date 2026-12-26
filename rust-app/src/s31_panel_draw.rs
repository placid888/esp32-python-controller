//! 把控制台的一頁畫成 1024×608 的圖。
//!
//! 看得出能不能按：按鈕是實心圓角方塊；只是說明的只有外框。開關有撥桿也寫「開／關」，會換頁的有「＞」。
//! 圖示用 Windows 內建的圖示字型，不另外帶檔案。

use super::*;
use crate::quest_guide::render::{Canvas, Face};
use crate::s31_hits::Hit;

const BG: u32 = 0x000B_0D10;
/// 按鈕
const CARD: u32 = 0x0023_2932;
/// 比按鈕暗一階：現在不能按的、還沒選的分頁、長條的底
const KEY: u32 = 0x0015_191F;
/// 按鈕上面再疊一層的東西
const RAISED: u32 = 0x0036_3F4B;
const TEXT: u32 = 0x00EC_F0F5;
const SUB: u32 = 0x00A3_ADBB;
const DIM: u32 = 0x007C_8696;
const BLUE: u32 = 0x004F_B3FF;
const GREEN: u32 = 0x0058_D68D;
const YELLOW: u32 = 0x00FF_C848;
/// 大招與終結技；旁邊一定有圖示或字，不只靠顏色
const BIG: u32 = 0x00C9_A2FF;
const FINISH: u32 = 0x00FF_9A3D;
/// 物品品質：遊戲的顏色調亮一點，深色底才看得清楚
const QUALITY: [u32; 6] = [0x009D_9D9D, TEXT, 0x0058_E05A, 0x005C_AEFF, 0x00C7_8DFF, 0x00FF_9A3D];
const RED: u32 = 0x00B9_1C1C;
/// 開著的開關、正在跑的動作
const ON_SOFT: u32 = 0x0017_2B22;
const ON_DEEP: u32 = 0x001C_4F35;
const WHITE: u32 = 0x00FF_FFFF;
const R: i32 = 14;

pub(super) const STAR: char = '\u{E734}';
pub(super) const WRENCH: char = '\u{E90F}';
pub(super) const BAG: char = '\u{E7B8}';
pub(super) const DONE: char = '\u{E930}';
pub(super) const FLAG: char = '\u{E7C1}';
pub(super) const BELL: char = '\u{EA8F}';
pub(super) const UP: char = '\u{E74A}';
/// 金錢：畫一個金幣，不是字
pub(super) const COIN: char = '\0';
const BIG_HIT: char = '\u{E735}';
const BOLT: char = '\u{E945}';
const INFO: char = '\u{E946}';
const WARN: char = '\u{E7BA}';
const NEXT: char = '\u{E76C}';
const PLAY: char = '\u{E768}';
const STOP: char = '\u{E71A}';
const PAUSE: char = '\u{E769}';
const PLUS: char = '\u{E710}';
const MINUS: char = '\u{E738}';

/// 這個動作配哪個圖示
pub(super) fn icon_of(b: &Cell) -> Option<char> {
    use crate::layout_std::What;
    Some(match b.act? {
        Act::Tab(p) => match p {
            FIGHT => '\u{E945}',
            REPORT => '\u{E9F9}',
            REMIND | AUTO_NOTE => BELL,
            HOME => '\u{E80F}',
            DUMMY | BOSS_ORDER => '\u{F272}',
            CHECK => '\u{E95E}',
            LAYOUT => '\u{E8A9}',
            PROGRESS => UP,
            SPELLS | SPECS | TALENTS => '\u{E736}',
            DEATH | FOES => WARN,
            BOOK => '\u{E82D}',
            COOL => '\u{E916}',
            VOICE => '\u{E7F5}',
            INDEX => '\u{E8FD}',
            TODAY => STAR,
            FISH => BAG,
            CATCH => '\u{E8FD}',
            DUNGEON | DUNGEON_IN => '\u{E825}',
            PROFILES => '\u{E77B}',
            ORDER => '\u{E8CB}',
            AOE_LIST => '\u{E902}',
            GUARDS | GUARD_MORE => '\u{EA18}',
            SCREEN | AUTO_SHOW => '\u{E7F4}',
            LIFE => '\u{E734}',
            PARTY => '\u{E716}',
            AWAY => '\u{E708}',
            QUICK_EDIT => '\u{E70F}',
            KEY_LIST => '\u{E765}',
            // 挑選項目的各個分類，名稱就夠清楚
            QUICK_SET..DUNGEON => return None,
            p if p >= PICK => '\u{E765}',
            _ => '\u{E713}',
        },
        Act::Back | Act::Dummy("close") => '\u{E72B}',
        // 報告頁的「返回」和提醒頁的「知道了」是同一個動作
        Act::Seen if b.label == "返回" => '\u{E72B}',
        Act::Seen if b.label == "知道了" => '\u{E73E}',
        Act::Combat | Act::Fish | Act::Prof if b.look == Look::On || b.label.starts_with("停止") => STOP,
        Act::Combat | Act::Fish | Act::Prof | Act::Dummy("start" | "more") => PLAY,
        Act::Dummy("stop") | Act::StopAll => STOP,
        Act::Pause => if b.label.starts_with("繼續") { PLAY } else { PAUSE },
        Act::Aoe => if b.look == Look::On { '\u{E902}' } else { '\u{F272}' },
        Act::Connect => '\u{E703}',
        Act::Profile(_) | Act::CharSync => '\u{E77B}',
        Act::Speaker | Act::Sound => '\u{E7F5}',
        Act::StandSide => '\u{E7AD}',
        Act::Guide | Act::DungeonShow(_) => '\u{E736}',
        Act::DungeonTier(_) => '\u{E825}',
        Act::OpenLit | Act::Guard(..) => '\u{E73E}',
        Act::Reapply | Act::Locate | Act::AddonSync | Act::Layout(What::Reload) => '\u{E72C}',
        Act::Layout(What::Restore) | Act::QuickReset | Act::AoeClear | Act::CatchClear | Act::FishReset => '\u{E7A7}',
        Act::Layout(What::Keys) => '\u{E765}',
        Act::Layout(What::Standard) | Act::Dummy("apply") => '\u{E74E}',
        Act::Layout(_) => '\u{E8C8}',
        Act::FixAll => WRENCH,
        Act::Wow | Act::GameMode => '\u{E7FC}',
        Act::Hush => '\u{E711}',
        _ => return None,
    })
}

fn glyph(c: &mut Canvas, x: i32, y: i32, px: i32, g: char, color: u32) {
    if g == COIN {
        c.round(x + 1, y + 1, px - 2, px - 2, px, YELLOW);
        c.round(x + px / 4, y + px / 4, px - px / 4 * 2, px - px / 4 * 2, px, 0x00C8_9420);
        return;
    }
    c.face(px, Face::Icon);
    c.text(x, y, &g.to_string(), color);
}

/// 寫一行，太長就截短；回傳寫到多寬
fn say(c: &mut Canvas, x: i32, y: i32, px: i32, face: Face, max: i32, s: &str, color: u32) -> i32 {
    c.face(px, face);
    let s = c.cut(s, max);
    c.text(x, y, &s, color);
    c.width(&s)
}

/// 置中寫在 `x`～`x+w`
fn mid(c: &mut Canvas, x: i32, y: i32, w: i32, px: i32, face: Face, s: &str, color: u32) {
    c.face(px, face);
    let s = c.cut(s, w);
    c.text(x + (w - c.width(&s)) / 2, y, &s, color);
}

/// 只是說明的方塊：外框
fn frame(c: &mut Canvas, (x, y, w, h): (i32, i32, i32, i32)) {
    c.round(x, y, w, h, R, CARD);
    c.round(x + 2, y + 2, w - 4, h - 4, R - 2, BG);
}

fn meter(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, part: i32, color: u32) {
    c.round(x, y, w, h, h / 2, KEY);
    if part > 0 {
        c.round(x, y, (w * part.min(1000) / 1000).max(h), h, h / 2, color);
    }
}

fn button(c: &mut Canvas, b: &Cell) {
    let (x, y, w, h) = b.rect();
    let toggle = b.toggle.filter(|_| matches!(b.look, Look::Plain | Look::On));
    let (bg, fg, sub, mark) = match b.look {
        Look::Plain => (CARD, TEXT, SUB, BLUE),
        Look::On if toggle.is_some() => (ON_SOFT, TEXT, GREEN, GREEN),
        Look::On => (ON_DEEP, WHITE, 0x00B5_EBCB, GREEN),
        Look::Ask => (YELLOW, BG, 0x002B_2410, BG),
        Look::Off => (KEY, DIM, DIM, DIM),
    };
    if b.act.is_none() {
        frame(c, (x, y, w, h));
    } else {
        c.round(x, y, w, h, R, bg);
    }
    if let Some(Act::Step(..)) = b.act {
        for (bx, g) in [(x + 10, MINUS), (x + w - 74, PLUS)] {
            c.round(bx, y + 10, 64, h - 20, 10, RAISED);
            glyph(c, bx + 18, y + 35, 28, g, BLUE);
        }
        mid(c, x + 80, y + 10, w - 160, 22, Face::Bold, &b.label, sub);
        mid(c, x + 80, y + 40, w - 160, 34, Face::Bold, &b.value, fg);
        return;
    }
    // 選按鍵的頁面：像鍵帽，字放中間
    if b.cols > 3 {
        mid(c, x + 6, y + if b.value.is_empty() { 28 } else { 10 }, w - 12, 32, Face::Bold, &b.label, fg);
        mid(c, x + 6, y + 56, w - 12, 22, Face::Bold, &b.value, sub);
        return;
    }
    let top = if b.value.is_empty() { y + 28 } else { y + 10 };
    let mut left = x + 20;
    let tone = |t| match (b.look, t) {
        (Look::Plain, Tone::Good) => GREEN,
        (Look::Plain, Tone::Warn) => YELLOW,
        _ => mark,
    };
    let icon = b.icon.map(|(g, t)| (g, tone(t))).or_else(|| icon_of(b).filter(|_| toggle.is_none()).map(|g| (g, mark)));
    c.font(31);
    // 字太長就不放圖示，先讓人看懂
    if let Some((g, color)) = icon.filter(|_| c.width(&b.label) <= w - 40 - 40 || w > 400) {
        glyph(c, left, top + 7, 28, g, color);
        left += 40;
    }
    say(c, left, top, 31, Face::Bold, x + w - 16 - left, &b.label, fg);
    let opens = matches!(b.act, Some(Act::Tab(_) | Act::DungeonTier(_) | Act::DungeonShow(_) | Act::ShowQuest(_) | Act::Spell(_) | Act::Spec(_)));
    let tail = if toggle.is_some() { 72 } else if opens { 30 } else { 0 };
    say(c, x + 20, if b.bar.is_some() { y + 51 } else { y + 55 }, 23, Face::Bold, w - 38 - tail, &b.value, sub);
    if let Some(on) = toggle {
        let (tx, ty) = (x + w - 76, y + 54);
        c.round(tx, ty, 58, 30, 15, if on { GREEN } else { RAISED });
        c.round(if on { tx + 31 } else { tx + 3 }, ty + 3, 24, 24, 12, if on { ON_SOFT } else { SUB });
    } else if opens {
        glyph(c, x + w - 38, if b.value.is_empty() { y + 39 } else { y + 60 }, 20, NEXT, if b.look == Look::Ask { BG } else { DIM });
    }
    if let Some(p) = b.bar {
        meter(c, x + 20, y + 86, w - 40, 5, p, BLUE);
    }
}

/// 技能種類的圖示與顏色
fn mark(hit: Hit) -> Option<(char, u32)> {
    match hit {
        Hit::Plain => None,
        Hit::Big => Some((BIG_HIT, BIG)),
        Hit::Finish => Some((BOLT, FINISH)),
    }
}

fn fight(c: &mut Canvas, f: &fight::FightTop, warn: bool) {
    let (g, color) = if f.good { (PLAY, GREEN) } else if warn { (WARN, YELLOW) } else { ('\u{E916}', SUB) };
    glyph(c, 40, 26, 42, g, color);
    say(c, 98, 14, 48, Face::Bold, 690, &f.head, if f.good { GREEN } else if warn { YELLOW } else { TEXT });
    // 左邊兩欄兩列：剛按的技能，下面是之前按的鍵
    frame(c, (40, 152, 623, 208));
    if f.flash {
        c.round(48, 160, 607, 106, 10, FINISH);
    }
    let w = say(c, 62, 164, 23, Face::Bold, 400, "剛按的技能", if f.flash { BG } else { SUB });
    match mark(f.hit) {
        Some((g, color)) => {
            let color = if f.flash { BG } else { color };
            say(c, 62 + w + 18, 164, 23, Face::Bold, 200, f.hit.word(), color);
            glyph(c, 62, 206, 44, g, color);
            say(c, 118, 194, 52, Face::Bold, 524, &f.skill, color);
        }
        None => {
            say(c, 62, 194, 52, Face::Bold, 580, &f.skill, if f.recent.is_empty() && f.quiet { SUB } else { TEXT });
        }
    }
    if !f.recent.is_empty() {
        say(c, 62, 272, 23, Face::Bold, 400, "再之前", SUB);
        let mut x = 62;
        for (i, (name, hit)) in f.recent.iter().enumerate() {
            c.font(27);
            let mark = mark(*hit);
            let pad = if mark.is_some() { 32 } else { 0 };
            let w = c.width(name) + 28 + pad;
            if x + w > 645 {
                break;
            }
            c.round(x, 304, w, 44, 10, CARD);
            // 越久以前的越淡
            if let Some((g, color)) = mark {
                glyph(c, x + 12, 314, 24, g, color);
            }
            say(c, x + 14 + pad, 308, 27, Face::Bold, w, name, mark.map_or(if i < 2 { TEXT } else { SUB }, |m| m.1));
            x += w + 10;
        }
    }
    numbers(c, &f.info);
}

fn quality(q: Option<u8>) -> u32 {
    q.and_then(|q| QUALITY.get(usize::from(q)).copied()).unwrap_or(TEXT)
}

fn fish(c: &mut Canvas, f: &catch::FishTop) {
    let (g, color) = if f.good { (PLAY, GREEN) } else { (STOP, SUB) };
    glyph(c, 40, 26, 42, g, color);
    say(c, 98, 14, 48, Face::Bold, 690, &f.head, if f.good { GREEN } else { TEXT });
    frame(c, (40, 152, 623, 208));
    say(c, 62, 164, 23, Face::Bold, 580, &f.label(), SUB);
    match &f.item {
        Some((name, q, _)) => say(c, 62, 194, 52, Face::Bold, 580, name, quality(*q)),
        None => say(c, 62, 194, 52, Face::Bold, 580, "還沒有釣到", SUB),
    };
    if !f.recent.is_empty() {
        say(c, 62, 272, 23, Face::Bold, 400, "再之前", SUB);
        let mut x = 62;
        for (name, q) in &f.recent {
            c.font(27);
            let w = c.width(name) + 28;
            if x + w > 645 {
                break;
            }
            c.round(x, 304, w, 44, 10, CARD);
            say(c, x + 14, 308, 27, Face::Bold, w, name, quality(*q));
            x += w + 10;
        }
    }
    numbers(c, &f.info);
}

fn caught(c: &mut Canvas, l: &catch::CatchTop) {
    say(c, 40, 14, 48, Face::Bold, 740, &l.head, TEXT);
    for (i, (name, part, value, q)) in l.rows.iter().enumerate() {
        let y = 150 + i as i32 * 56;
        say(c, 40, y, 30, Face::Bold, 330, name, quality(*q));
        meter(c, 390, y + 14, 270, 16, *part, BLUE);
        say(c, 684, y + 4, 25, Face::Bold, 300, value, TEXT);
    }
    if !l.tip.is_empty() {
        glyph(c, 40, 437, 26, INFO, YELLOW);
        say(c, 78, 431, 27, Face::Bold, 906, &l.tip, TEXT);
    }
}

/// 右上角兩個數字
fn numbers(c: &mut Canvas, info: &[(String, String)]) {
    for (i, (label, value)) in info.iter().enumerate() {
        let x = 684 + i as i32 * 156;
        say(c, x, 164, 23, Face::Bold, 146, label, SUB);
        say(c, x, 192, 40, Face::Bold, 146, value, TEXT);
    }
}

fn report(c: &mut Canvas, r: &report::ReportTop) {
    say(c, 40, 14, 48, Face::Bold, if r.best.is_some() { 380 } else { 740 }, &r.head, TEXT);
    if let Some((s, hit)) = &r.best {
        say(c, 440, 14, 23, Face::Bold, 350, "最痛的一下", SUB);
        let mark = mark(*hit);
        if let Some((g, color)) = mark {
            glyph(c, 440, 50, 28, g, color);
        }
        let x = if mark.is_some() { 476 } else { 440 };
        say(c, x, 42, 32, Face::Bold, 795 - x, s, mark.map_or(TEXT, |m| m.1));
    }
    for (i, (name, part, value)) in r.rows.iter().enumerate() {
        let y = 156 + i as i32 * 56;
        let mark = mark(r.hits.get(i).copied().unwrap_or_default());
        let w = say(c, 40, y, 30, Face::Bold, if mark.is_some() { 214 } else { 250 }, name, TEXT);
        if let Some((g, color)) = mark {
            glyph(c, 40 + w + 10, y + 7, 26, g, color);
        }
        meter(c, 306, y + 14, 320, 16, *part, mark.map_or(BLUE, |m| m.1));
        say(c, 650, y + 4, 25, Face::Bold, 334, value, TEXT);
    }
    for (i, t) in r.tips.iter().enumerate() {
        let y = if r.rows.is_empty() { 172 + i as i32 * 54 } else { 390 + i as i32 * 42 };
        glyph(c, 40, y + 6, 26, INFO, YELLOW);
        say(c, 78, y, 27, Face::Bold, 906, t, TEXT);
    }
}

fn home(c: &mut Canvas, h: &home::HomeTop) {
    say(c, 40, 14, 48, Face::Bold, 740, &h.head, TEXT);
    let mut x = 40;
    for (g, s, warn) in &h.stats {
        glyph(c, x, 102, 26, *g, if *warn { YELLOW } else { BLUE });
        x += 36 + say(c, x + 36, 95, 27, Face::Bold, 300, s, if *warn { YELLOW } else { TEXT }) + 34;
    }
    if let Some(p) = h.xp {
        meter(c, 40, 137, 944, 7, p as i32 * 10, BLUE);
    }
}

/// 名稱與整段說明；字太多就縮小，再放不下才截掉
fn spell(c: &mut Canvas, r: &report::ReportTop) {
    say(c, 40, 14, 48, Face::Bold, 740, &r.head, TEXT);
    let text = r.tips.join("\n");
    for (px, step) in [(32, 46), (27, 39), (23, 33)] {
        c.face(px, Face::Bold);
        let lines = crate::quest_guide::render::wrap(&text, 944, |s| c.width(s));
        let room = (320 / step) as usize;
        if lines.len() > room && px > 23 {
            continue;
        }
        for (i, l) in lines.iter().take(room).enumerate() {
            c.text(40, 152 + i as i32 * step, l, TEXT);
        }
        return;
    }
}

fn lost(c: &mut Canvas, l: &lost::LostTop) {
    c.fill(0, 0, 1024, 146, RED);
    glyph(c, 40, 24, 54, WARN, WHITE);
    say(c, 112, 12, 54, Face::Bold, 680, "抓不到遊戲色塊", WHITE);
    say(c, 40, 168, 44, Face::Bold, 944, &l.what, TEXT);
    say(c, 40, 242, 30, Face::Bold, 944, &l.how, TEXT);
    say(c, 40, 300, 26, Face::Bold, 944, &l.more, YELLOW);
}

/// 上面那一行說明，和要不要用黃字
pub(super) fn line_of(v: &View, tab: usize) -> (String, bool) {
    let line = match tab.checked_sub(PICK).and_then(|i| sets::KEYS.get(i)) {
        Some(k) => format!("「{}」要按哪個鍵？S+ 是 Shift", k.1),
        None => match tab {
            REMIND => v.remind.clone(),
            REPORT => v.report.line.clone(),
            DUMMY if !v.warn => v.dummy.line.clone(),
            SPELL => v.spell.line.clone(),
            DEATH => v.death.line.clone(),
            BOOK => v.book.line.clone(),
            INDEX if !v.warn => index::LINE.to_owned(),
            COOL if !v.warn => "照基本冷卻時間算；急速或天賦會讓它更快好".to_owned(),
            FOES => v.foes.line.clone(),
            SPEC => v.spec.line.clone(),
            SPECS => "先看懂差在哪，再到遊戲裡選；選好後按「等級同步」".to_owned(),
            TALENTS => v.talents.clone(),
            FISH => v.fish.line.clone(),
            CATCH => v.catch.line.clone(),
            HOME if !v.home.stats.is_empty() => String::new(),
            HOME => v.home.line.clone(),
            CHECK => v.check.0.clone(),
            LOST => "已停止送按鍵，免得亂按".to_owned(),
            _ => v.line.clone(),
        },
    };
    let warn = match tab {
        CHECK => v.check.1,
        FISH => v.fish.warn,
        _ => v.warn,
    };
    (line, warn && !matches!(tab, REPORT | HOME | LOST | SPELL | DEATH | SPEC | SPECS | TALENTS | CATCH | BOOK | FOES) && (tab != REMIND || v.remind == v.line))
}

/// `root`：上面亮哪個分頁
pub(super) fn draw(v: &View, root: usize, tab: usize) -> Option<Vec<u8>> {
    let mut c = Canvas::new()?;
    c.fill(0, 0, 1024, 608, BG);
    match tab {
        FIGHT => fight(&mut c, &v.fight, v.warn),
        LOST => lost(&mut c, &v.lost),
        HOME => home(&mut c, &v.home),
        REPORT => report(&mut c, &v.report),
        DUMMY => report(&mut c, &v.dummy),
        SPELL => spell(&mut c, &v.spell),
        SPEC => spell(&mut c, &v.spec),
        DEATH => report(&mut c, &v.death),
        BOOK => report(&mut c, &v.book),
        FOES => report(&mut c, &v.foes),
        FISH => fish(&mut c, &v.fish),
        CATCH => caught(&mut c, &v.catch),
        _ => {}
    }
    for (i, (t, page)) in TABS.iter().enumerate().filter(|_| !bare(tab)) {
        let (x, y, w, h) = tab_rect(i);
        let on = *page == root;
        c.round(x, y, w, h, R, if on { BLUE } else { KEY });
        mid(&mut c, x, y + 13, w, 31, Face::Bold, t, if on { BG } else { SUB });
    }
    let (line, warn) = line_of(v, tab);
    let color = if tab == LOST { WHITE } else if warn { YELLOW } else { SUB };
    let mut x = 40;
    if warn && !line.is_empty() {
        glyph(&mut c, x, 102, 26, WARN, YELLOW);
        x += 36;
    }
    say(&mut c, x, 95, 27, Face::Bold, 984 - x, &line, color);
    for b in &cells(v, tab) {
        button(&mut c, b);
    }
    c.jpeg()
}
