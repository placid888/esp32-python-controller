//! 在整個遊戲畫面裡找插件的色塊，算出每個色塊現在真正的位置。
//!
//! 設定檔與插件存的都是「插件座標」：從遊戲畫面左上角算起的像素。視窗移動、換螢幕、改解析度之後，
//! 螢幕上的位置就不一樣了。身分色塊有固定的開頭顏色和檢查碼，心跳會白橘交替，這兩個可以認出來，
//! 其他色塊再照它們推算。只擷取畫面，不送按鍵、不改任何檔案。

use crate::eab_sync::Layout;
use crate::safety_guards::{decode_identity_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use crate::vision::{CombatConfig, Rect};
use std::time::Duration;

/// 顏色差這麼多以內都算
const TOL: u16 = 42;
/// 插件畫的心跳邊長
const BEAT: f32 = 24.0;
/// 設定檔的座標離插件的色塊這麼近，就是指那一個（色塊邊長 20、相隔 28）
const NEAR: i32 = 6;
/// 心跳要看好幾張才知道有沒有在閃
const SHOTS: usize = 16;
const BETWEEN: Duration = Duration::from_millis(45);

type Pt = (i32, i32);

/// 為什麼找不到
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Miss {
    NoGame,
    /// 魔獸不在最前面，或縮到最小
    Behind,
    /// 抓到的畫面全黑
    Black,
    NoStrip,
    /// 看到開頭，後面讀不出來
    Torn,
    /// 色塊的大小不是插件畫的大小
    Squeezed,
    /// 身分色塊找到了，心跳沒有在閃
    NoBeat,
    /// 座標都對，心跳還是斷斷續續
    Slow,
}

impl Miss {
    /// （發生什麼事, 怎麼辦）
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::NoGame => ("魔獸沒有開", "先開遊戲、進到角色，再按「重新抓座標」"),
            Self::Behind => ("魔獸不在最前面", "按「重新抓座標」會把它叫到最前面"),
            Self::Black => ("抓到的畫面是黑的", "電腦螢幕可能關了或鎖定了，先喚醒電腦"),
            Self::NoStrip => ("遊戲畫面裡沒有插件的色塊", "人物要在遊戲裡，插件清單要勾選 ESP32"),
            Self::Torn => ("插件的色塊被擋住了一部分", "把蓋在上面的視窗或遊戲介面移開"),
            Self::Squeezed => ("插件色塊的大小不對", "在遊戲裡輸入 /reload，再按「重新抓座標」"),
            Self::NoBeat => ("找到角色色塊，但心跳沒有在閃", "讀取畫面等一下就好；一直這樣就輸入 /reload"),
            Self::Slow => ("座標是對的，但心跳斷斷續續", "遊戲可能很卡或正在讀取，順了會自己恢復"),
        }
    }
}

/// 找到的位置（桌面座標）
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub win: Rect,
    /// 身分色塊：左緣、中線
    pub strip: Pt,
    pub beat: Option<Pt>,
    /// 其他色塊被縮放了多少；插件 5.4 以前畫面大小變了不會重排
    pub scale: (f32, f32),
    pub layout: Layout,
}

impl Place {
    fn build(win: Rect, strip: Pt, beat: Option<(Pt, i32)>, layout: Layout) -> Self {
        let mut scale = (1.0, 1.0);
        if let (Some(((x, y), size)), Some((sx, sy))) = (beat, layout.beat) {
            let k = ((x - win.left) as f32 / sx.max(1) as f32, (y - win.top) as f32 / sy.max(1) as f32);
            let by_size = size as f32 / BEAT;
            // 大小也跟著變才是縮放；只有位置變是被拖走了
            if (by_size - 1.0).abs() > 0.06 && (k.0 - by_size).abs() < 0.08 && (k.1 - by_size).abs() < 0.08 {
                scale = k;
            }
        }
        Self { win, strip, beat: beat.map(|b| b.0), scale, layout }
    }

    /// 插件座標在螢幕上的位置
    fn real(&self, p: Pt) -> Pt {
        (self.win.left + (p.0 as f32 * self.scale.0).round() as i32, self.win.top + (p.1 as f32 * self.scale.1).round() as i32)
    }

    /// 設定檔的座標現在該看哪裡。不是插件色塊的（遊戲自己的施法條等）照原樣
    pub fn at(&self, p: Pt) -> Pt {
        let far = |q: Pt| (p.0 - q.0).abs().max((p.1 - q.1).abs());
        let mut best: Option<(i32, Pt)> = None;
        // 差一樣多時，先當成插件現在的座標，再來是原廠的座標，最後才是已經換算過的
        for way in 0..3 {
            for (first, now) in &self.layout.blocks {
                let real = self.real(*now);
                let d = far([*now, *first, real][way]);
                if d <= NEAR && best.is_none_or(|b| d < b.0) {
                    best = Some((d, real));
                }
            }
        }
        best.map_or(p, |b| b.1)
    }

    pub fn beat_at(&self, p: Pt) -> Pt {
        self.beat.or(self.layout.beat.map(|b| self.real(b))).unwrap_or(p)
    }

    /// 戰鬥循環會看的每一個位置都換過去
    pub fn apply(&self, c: &mut CombatConfig) {
        let fix = |x: &mut i32, y: &mut i32| (*x, *y) = self.at((*x, *y));
        (c.heartbeat_guard.x, c.heartbeat_guard.y) = self.beat_at((c.heartbeat_guard.x, c.heartbeat_guard.y));
        (c.identity_guard.x, c.identity_guard.y) = self.strip;
        fix(&mut c.reflex_guard.lowhp_x, &mut c.reflex_guard.lowhp_y);
        fix(&mut c.reflex_guard.interrupt_x, &mut c.reflex_guard.interrupt_y);
        fix(&mut c.dispel_guard.x, &mut c.dispel_guard.y);
        fix(&mut c.boss_priority.x, &mut c.boss_priority.y);
        fix(&mut c.aoe_mode.auto_x, &mut c.aoe_mode.auto_y);
        fix(&mut c.cast_guard.x, &mut c.cast_guard.y);
        for b in &mut c.priority_boosts {
            fix(&mut b.x, &mut b.y);
        }
    }
}

// ============================================================ 認色塊

/// 一張 BGRA 畫面
struct Shot<'a> {
    px: &'a [u8],
    w: usize,
    h: usize,
}

impl Shot<'_> {
    fn rgb(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * self.w + x) * 4;
        (self.px[i + 2], self.px[i + 1], self.px[i])
    }

    fn is(&self, x: usize, y: usize, want: (u8, u8, u8)) -> bool {
        x < self.w && y < self.h && {
            let c = self.rgb(x, y);
            let near = |a: u8, b: u8| u16::from(a.abs_diff(b)) <= TOL;
            near(c.0, want.0) && near(c.1, want.1) && near(c.2, want.2)
        }
    }

    fn black(&self) -> bool {
        self.px.chunks_exact(4).step_by(97).all(|p| p[..3].iter().all(|v| *v < 8))
    }
}

const MAGENTA: (u8, u8, u8) = (255, 0, 255);
const CYAN: (u8, u8, u8) = (0, 255, 255);

/// 從第二格的左緣往回推，照格寬讀出整排；讀得出角色才算
fn reads(s: &Shot, edge: f32, y: usize, cell: f32) -> bool {
    let start = edge - cell;
    let cells: Vec<_> = (0..IDENTITY_CELLS)
        .map(|i| {
            let x = start + (i as f32 + 0.5) * cell;
            (x >= 0.0 && (x as usize) < s.w).then(|| s.rgb(x as usize, y)).and_then(|c| quantize_rgb(c, TOL))
        })
        .collect();
    decode_identity_cells(&cells).is_some()
}

/// 身分色塊：左緣、中線、格寬
fn find_strip(s: &Shot) -> Result<(Pt, f32), Miss> {
    let mut torn = false;
    // 色塊高 8 像素，隔行看就夠了
    for y in (0..s.h).step_by(2) {
        let mut x = 0;
        while x < s.w {
            if !s.is(x, y, MAGENTA) {
                x += 1;
                continue;
            }
            let from = x;
            while s.is(x, y, MAGENTA) {
                x += 1;
            }
            let first = x - from;
            // 縮放過的邊緣會有一點是混色
            let mixed = usize::from(!s.is(x, y, CYAN));
            let second = (0..=20).take_while(|i| s.is(x + mixed + i, y, CYAN)).count();
            if !(1..=20).contains(&first) || !(1..=20).contains(&second) {
                continue;
            }
            torn = true;
            let edge = x as f32 + mixed as f32 / 2.0;
            let std = IDENTITY_CELL_W as f32;
            let cell = if reads(s, edge, y, std) {
                Some(std)
            } else {
                let guess = (first + second + mixed) as f32 / 2.0;
                let ok: Vec<f32> = (-50..=50).map(|i| guess + i as f32 * 0.02).filter(|c| *c > 0.9 && reads(s, edge, y, *c)).collect();
                ok.first().zip(ok.last()).map(|(a, b)| (a + b) / 2.0)
            };
            let Some(cell) = cell else { continue };
            let mid = from + first / 2;
            let top = (0..y).rev().take_while(|r| s.is(mid, *r, MAGENTA)).count();
            let low = (y..s.h).take_while(|r| s.is(mid, *r, MAGENTA)).count();
            return Ok((((edge - cell).round() as i32, (y - top + (top + low) / 2) as i32), cell));
        }
    }
    Err(if torn { Miss::Torn } else { Miss::NoStrip })
}

/// 哪些點又看過白、又看過橘
struct Beat {
    seen: Vec<u8>,
    w: usize,
    h: usize,
}

impl Beat {
    fn new(w: usize, h: usize) -> Self {
        Self { seen: vec![0; w * h], w, h }
    }

    fn feed(&mut self, s: &Shot) {
        for (m, p) in self.seen.iter_mut().zip(s.px.chunks_exact(4)) {
            // 白與橘的紅色都是滿的；藍色一個滿一個空
            if p[2] < 215 {
                continue;
            }
            if p[0] >= 215 && p[1] >= 215 {
                *m |= 1;
            } else if p[0] <= 40 && (88..=168).contains(&p[1]) {
                *m |= 2;
            }
        }
    }

    fn both(&self, x: usize, y: usize) -> bool {
        x < self.w && y < self.h && self.seen[y * self.w + x] == 3
    }

    /// 閃爍的正方形：（中心, 邊長）；有好幾個時挑離 `hope` 最近的
    fn find(&self, hope: Pt) -> Option<(Pt, i32)> {
        let mut all = Vec::new();
        for y in 0..self.h {
            let mut x = 0;
            while x < self.w {
                let n = (x..self.w).take_while(|i| self.both(*i, y)).count();
                if (6..=80).contains(&n) && (y == 0 || !self.both(x + n / 2, y - 1)) {
                    let m = (y..self.h).take_while(|j| self.both(x + n / 2, *j)).count();
                    let solid = [(1, m - 1), (n - 2, m - 1), (1, m / 2), (n - 2, m / 2)].iter().all(|(a, b)| self.both(x + a, y + b));
                    if n.abs_diff(m) <= 1 + n / 8 && solid {
                        all.push((((x + n / 2) as i32, (y + m / 2) as i32), n as i32));
                    }
                }
                x += n.max(1);
            }
        }
        all.into_iter().min_by_key(|(p, _)| (p.0 - hope.0).abs() + (p.1 - hope.1).abs())
    }
}

/// 看好幾張畫面找出色塊；`shot` 每次給一張同樣大小的 BGRA 畫面
fn search(win: Rect, layout: Layout, mut shot: impl FnMut() -> Option<Vec<u8>>, wait: impl Fn()) -> Result<Place, Miss> {
    let (w, h) = (win.width as usize, win.height as usize);
    let mut beat = Beat::new(w, h);
    let mut strip: Result<(Pt, f32), Miss> = Err(Miss::NoStrip);
    let hope = layout.beat.unwrap_or_default();
    let mut found = None;
    for i in 0..SHOTS {
        if i > 0 {
            wait();
        }
        let Some(px) = shot().filter(|p| p.len() >= w * h * 4) else { return Err(Miss::Black) };
        let s = Shot { px: &px, w, h };
        if strip.is_err() {
            if s.black() {
                strip = Err(Miss::Black);
                continue;
            }
            strip = find_strip(&s);
            // 沒有色塊就不用再等心跳；多看幾張免得剛好在換畫面
            if strip.is_err() && i >= 4 {
                break;
            }
        }
        beat.feed(&s);
        if i % 3 == 2 || i + 1 == SHOTS {
            found = beat.find(hope);
            if found.is_some() && strip.is_ok() {
                break;
            }
        }
    }
    let ((x, y), cell) = strip?;
    if (cell - IDENTITY_CELL_W as f32).abs() > 0.03 {
        return Err(Miss::Squeezed);
    }
    let desk = |p: Pt| (p.0 + win.left, p.1 + win.top);
    Ok(Place::build(win, desk((x, y)), found.map(|(p, n)| (desk(p), n)), layout))
}

/// 在這台電腦上找；要一兩秒，放在背景做。`call`：先把魔獸叫到最前面
pub fn locate(layout: Layout, call: bool) -> Result<Place, Miss> {
    if !crate::remote_input::wow_running() {
        return Err(Miss::NoGame);
    }
    if !crate::safety_guards::is_wow_foreground_now() {
        if !call || !crate::remote_input::platform::bring_wow_front() {
            return Err(Miss::Behind);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let win = crate::game_view::wow_rect().ok_or(Miss::Behind)?;
    let shot = || crate::vision::capture_rect_bgra(win.left, win.top, win.width, win.height).ok();
    search(win, layout, shot, || std::thread::sleep(BETWEEN))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::safety_guards::frame_to_cells;

    /// 假的遊戲畫面：灰底，照插件的畫法畫色塊
    pub(crate) struct Fake {
        pub w: usize,
        pub h: usize,
        pub px: Vec<u8>,
    }

    impl Fake {
        pub fn new(w: usize, h: usize) -> Self {
            // 有花紋的背景，混一點白、橘、洋紅
            let px = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / 7 % 241) as u8, (i / 3 % 256) as u8, 255]).collect();
            Self { w, h, px }
        }

        pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: (u8, u8, u8)) {
            for j in y.round() as usize..((y + h).round() as usize).min(self.h) {
                for i in x.round() as usize..((x + w).round() as usize).min(self.w) {
                    let k = (j * self.w + i) * 4;
                    self.px[k..k + 3].copy_from_slice(&[c.2, c.1, c.0]);
                }
            }
        }

        /// 身分色塊；`magic` 換掉就是別排
        pub fn strip(&mut self, x: f32, y: f32, cell: f32, magic: u8) {
            let mut p = vec![4, 5, 173, 6, 0];
            p.extend("測試角色".bytes());
            for (i, c) in frame_to_cells(magic, &p).into_iter().enumerate() {
                let (r, g, b) = c.unwrap();
                self.rect(x + i as f32 * cell, y - cell, cell, cell * 2.0, (r * 85, g * 85, b * 85));
            }
        }

        pub fn beat(&mut self, x: f32, y: f32, size: f32, on: bool) {
            self.rect(x - size / 2.0, y - size / 2.0, size, size, if on { (255, 255, 255) } else { (255, 128, 0) });
        }
    }

    pub(crate) fn layout() -> Layout {
        let mut blocks: Vec<_> = (0..13).map(|i| ((24 + 28 * i, 166), (24 + 28 * i, 166))).collect();
        blocks.extend((0..10).map(|i| ((24 + 28 * i, 194), (24 + 28 * i, 194))));
        Layout { strip: Some((412, 166)), beat: Some((392, 166)), blocks }
    }

    const FULL: Rect = Rect { left: 0, top: 0, width: 900, height: 500 };

    fn look(win: Rect, l: Layout, mut paint: impl FnMut(&mut Fake, usize)) -> Result<Place, Miss> {
        let mut n = 0;
        search(win, l, || {
            let mut f = Fake::new(win.width as usize, win.height as usize);
            paint(&mut f, n);
            n += 1;
            Some(f.px)
        }, || {})
    }

    #[test]
    fn finds_the_blocks_where_they_should_be() {
        let p = look(FULL, layout(), |f, n| {
            f.strip(412.0, 166.0, 4.0, b'E');
            f.beat(392.0, 166.0, 24.0, n % 2 == 0);
        })
        .unwrap();
        assert_eq!((p.strip, p.beat, p.scale), ((412, 166), Some((392, 166)), (1.0, 1.0)));
        for (_, b) in &p.layout.blocks {
            assert_eq!(p.at(*b), *b, "沒有移動就和原本一模一樣");
        }
    }

    #[test]
    fn follows_the_window() {
        let win = Rect { left: -1920, top: 31, ..FULL };
        let p = look(win, layout(), |f, n| {
            f.strip(412.0, 176.0, 4.0, b'L');
            f.strip(412.0, 166.0, 4.0, b'E');
            f.beat(392.0, 166.0, 24.0, n % 2 == 0);
        })
        .unwrap();
        assert_eq!((p.strip, p.beat), ((412 - 1920, 197), Some((392 - 1920, 197))));
        assert_eq!(p.at((24, 194)), (24 - 1920, 225));
        assert_eq!(p.at((24 - 1920, 225)), (24 - 1920, 225), "已經是螢幕座標的不會再移一次");
        assert_eq!(p.at((680, 738)), (680, 738), "不是插件的色塊不要動");
        assert_eq!(p.at((-1, -1)), (-1, -1), "沒有設定的不要動");
        let mut c = CombatConfig::default();
        (c.heartbeat_guard.x, c.heartbeat_guard.y) = (392, 166);
        (c.reflex_guard.interrupt_x, c.reflex_guard.interrupt_y) = (136, 166);
        p.apply(&mut c);
        assert_eq!((c.identity_guard.x, c.heartbeat_guard.x, c.reflex_guard.interrupt_x), (412 - 1920, 392 - 1920, 136 - 1920));
    }

    #[test]
    fn follows_blocks_dragged_in_the_game() {
        let mut l = layout();
        (l.strip, l.beat) = (Some((540, 48)), Some((800, 56)));
        l.blocks[2].1 = (300, 300);
        let p = look(FULL, l, |f, n| {
            f.strip(540.0, 48.0, 4.0, b'E');
            f.beat(810.0, 70.0, 24.0, n % 2 == 0);
        })
        .unwrap();
        assert_eq!((p.strip, p.beat, p.scale), ((540, 48), Some((810, 70)), (1.0, 1.0)), "拖走的心跳用看到的位置");
        assert_eq!((p.at((80, 166)), p.at((300, 300))), ((300, 300), (300, 300)), "設定檔還是原廠座標也找得到");
    }

    #[test]
    fn works_when_an_old_addon_did_not_move_its_blocks() {
        // 從 2250×1250 縮成 900×500：身分色塊有重排，其他的都縮成四成
        let p = look(FULL, layout(), |f, n| {
            f.strip(412.0, 166.0, 4.0, b'E');
            f.beat(392.0 * 0.4, 166.0 * 0.4, 9.6, n % 2 == 0);
        })
        .unwrap();
        assert!((p.scale.0 - 0.4).abs() < 0.01 && (p.scale.1 - 0.4).abs() < 0.02, "{:?}", p.scale);
        let (x, y) = p.at((276, 194));
        assert!((x - 110).abs() <= 1 && (y - 78).abs() <= 2, "{x},{y}");
    }

    #[test]
    fn says_why_it_cannot_find_them() {
        let beat = |f: &mut Fake, n: usize| f.beat(392.0, 166.0, 24.0, n % 2 == 0);
        assert_eq!(look(FULL, layout(), beat).unwrap_err(), Miss::NoStrip);
        assert_eq!(look(FULL, layout(), |f, _| f.px.fill(0)).unwrap_err(), Miss::Black);
        let torn = look(FULL, layout(), |f, n| {
            f.strip(412.0, 166.0, 4.0, b'E');
            f.rect(500.0, 150.0, 60.0, 40.0, (30, 30, 30));
            beat(f, n);
        });
        assert_eq!(torn.unwrap_err(), Miss::Torn);
        for cell in [2.9, 3.2, 5.0, 6.0] {
            let odd = look(FULL, layout(), |f, n| {
                f.strip(412.0, 166.0, cell, b'E');
                beat(f, n);
            });
            assert_eq!(odd.unwrap_err(), Miss::Squeezed, "格寬 {cell}");
        }
        let still = look(FULL, layout(), |f, _| {
            f.strip(412.0, 166.0, 4.0, b'E');
            f.beat(392.0, 166.0, 24.0, true);
        })
        .unwrap();
        assert_eq!((still.beat, still.beat_at((1, 1))), (None, (392, 166)));
        for m in [Miss::NoGame, Miss::Behind, Miss::Black, Miss::NoStrip, Miss::Torn, Miss::Squeezed, Miss::NoBeat, Miss::Slow] {
            let (a, b) = m.text();
            assert!(a.chars().count() <= 18 && b.chars().count() <= 28, "S31 上放不下：{a}／{b}");
        }
    }

    #[test]
    #[ignore = "看這台電腦現在的遊戲畫面；只讀"]
    fn this_computer() {
        let t = std::time::Instant::now();
        println!("{:?} {:?}", locate(crate::eab_sync::saved_layout("rogue"), false), t.elapsed());
    }
}
