//! 介面快照模式（開發用）：設定環境變數 `ESP32_UI_SNAPSHOT=<資料夾>` 啟動時，
//! 依序切換每個分頁與主要彈出視窗，用 egui 自己的畫面擷取（讀 OpenGL 畫面，不受螢幕擷取限制）
//! 存成 PNG，全部完成後自動關閉程式。不設這個環境變數時完全不作用。
//!
//! 快照模式不送任何按鍵、不連 UDP；可摺疊區塊全部預設展開，方便一次看完。

use crate::ui::settings::SettingsTab;
use crate::{ControllerApp, Page};
use eframe::egui;
use std::path::PathBuf;
use std::sync::OnceLock;

/// 每個步驟切換後等幾個畫面再擷取（讓版面穩定、字型載入）
const SETTLE_FRAMES: u32 = 12;

pub fn snapshot_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| std::env::var_os("ESP32_UI_SNAPSHOT").map(PathBuf::from)).as_ref()
}

/// 快照模式下可摺疊區塊預設展開
pub fn expand_all() -> bool {
    snapshot_dir().is_some()
}

#[derive(Clone, Copy, Debug)]
enum Extra {
    None,
    Talents,
    BarDesigner,
    Guide,
    /// 抓不到色塊的警告
    Lost,
    /// 設定頁的分頁；false＝選 S3
    Settings(SettingsTab, bool),
}

struct Step {
    name: String,
    page: Page,
    zoom: f32,
    scroll: f32,
    extra: Extra,
}

#[derive(Default)]
pub struct SnapshotRunner {
    steps: Vec<Step>,
    idx: usize,
    frames: u32,
    requested: bool,
    started: bool,
    pub log: Vec<String>,
}

fn page_slug(p: Page) -> &'static str {
    match p {
        Page::Dashboard => "dashboard",
        Page::Fishing => "fishing",
        Page::Profession => "profession",
        Page::Skills => "skills",
        Page::Settings => "settings",
        Page::Reports => "reports",
        Page::Versions => "versions",
    }
}

impl SnapshotRunner {
    pub fn new() -> Self {
        let mut steps = Vec::new();
        for s31 in [true, false] {
            for (n, tab) in SettingsTab::list(s31).iter().enumerate() {
                for (i, scroll) in [0.0f32, 480.0].into_iter().enumerate() {
                    let name = format!("set_{}_{n}_{i}", if s31 { "s31" } else { "s3" });
                    steps.push(Step { name, page: Page::Settings, zoom: 1.0, scroll, extra: Extra::Settings(*tab, s31) });
                }
            }
        }
        for p in Page::ALL.into_iter().filter(|p| *p != Page::Settings) {
            // 每頁從上到下捲動擷取（一般大小），長頁面一張拍不完
            for (i, scroll) in [0.0f32, 700.0, 1400.0, 2100.0, 2800.0].into_iter().enumerate() {
                steps.push(Step { name: format!("{}_{}", page_slug(p), i), page: p, zoom: 1.0, scroll, extra: Extra::None });
            }
        }
        steps.push(Step { name: "profession_trades".into(), page: Page::Profession, zoom: 1.0, scroll: 440.0, extra: Extra::None });
        steps.push(Step { name: "profession_needs".into(), page: Page::Profession, zoom: 1.0, scroll: 860.0, extra: Extra::None });
        steps.push(Step { name: "profession_goods".into(), page: Page::Profession, zoom: 1.0, scroll: 1600.0, extra: Extra::None });
        steps.push(Step { name: "skills_talents".into(), page: Page::Skills, zoom: 1.0, scroll: 0.0, extra: Extra::Talents });
        steps.push(Step { name: "skills_bar_designer".into(), page: Page::Skills, zoom: 1.0, scroll: 0.0, extra: Extra::BarDesigner });
        steps.push(Step { name: "guide".into(), page: Page::Dashboard, zoom: 1.0, scroll: 0.0, extra: Extra::Guide });
        steps.push(Step { name: "lost".into(), page: Page::Dashboard, zoom: 1.0, scroll: 0.0, extra: Extra::Lost });
        Self { steps, ..Default::default() }
    }

    pub fn current_scroll(&self) -> Option<f32> {
        self.steps.get(self.idx).map(|s| s.scroll)
    }
}

fn save_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.size[0] as u32, img.size[1] as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
    w.write_image_data(&data).map_err(|e| e.to_string())
}

impl ControllerApp {
    /// 截圖用的角色狀態，看得到提醒頁的排版
    pub(crate) fn snapshot_status(&self) {
        let f = [&self.selected_profile, "6", "45", "15", "腳", "2", "36", "5", "0", "0", "6", "腳踢", "暗影護甲頭盔\u{1e}頭部\u{1e}12\u{1e}5", "123456"];
        self.quest_guide.reminders.feed(&format!("0\u{1f}6\u{1f}{}", f.join("\u{1f}")));
    }

    /// 每幀呼叫；快照模式外直接返回
    pub(crate) fn snapshot_tick(&mut self, ctx: &egui::Context) {
        let Some(dir) = snapshot_dir() else { return };
        let mut runner = std::mem::take(&mut self.snapshot);
        if !runner.started {
            runner = SnapshotRunner::new();
            runner.started = true;
            let _ = std::fs::create_dir_all(dir);
            self.quest_find.text = "地心".to_owned(); // 看得到搜尋結果的排版
            crate::quest_data::index(); // 先讀完名稱，才拍得到結果列表
        }
        // 收擷取結果
        let shots: Vec<(String, std::sync::Arc<egui::ColorImage>)> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot { user_data, image, .. } => user_data
                        .data
                        .as_ref()
                        .and_then(|d| d.downcast_ref::<String>())
                        .map(|n| (n.clone(), image.clone())),
                    _ => None,
                })
                .collect()
        });
        for (name, img) in shots {
            let path = dir.join(format!("{}.png", name));
            let msg = match save_png(&path, &img) {
                Ok(()) => format!("{} {}x{}", path.display(), img.size[0], img.size[1]),
                Err(e) => format!("{} 失敗：{}", name, e),
            };
            runner.log.push(msg);
            runner.idx += 1;
            runner.frames = 0;
            runner.requested = false;
        }
        if runner.idx >= runner.steps.len() {
            let _ = std::fs::write(dir.join("snapshot_log.txt"), runner.log.join("\n"));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.snapshot = runner;
            return;
        }
        let step = &runner.steps[runner.idx];
        if runner.frames == 0 {
            self.active_page = step.page;
            ctx.set_zoom_factor(step.zoom);
            self.show_guide_modal = matches!(step.extra, Extra::Guide);
            self.tg.open = false;
            self.bd.open = false;
            match step.extra {
                Extra::Talents => self.tg_open(),
                Extra::BarDesigner => self.bd_open(),
                Extra::Lost => self.snapshot_locate(true),
                Extra::Settings(tab, s31) => {
                    self.settings_tab = tab;
                    self.board_s31 = s31;
                }
                _ => {}
            }
        }
        runner.frames += 1;
        if runner.frames >= SETTLE_FRAMES && !runner.requested {
            runner.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(step.name.clone())));
        }
        ctx.request_repaint();
        self.snapshot = runner;
    }

    /// 快照模式指定的捲動位置
    pub(crate) fn snapshot_scroll(&self) -> Option<f32> {
        snapshot_dir()?;
        self.snapshot.current_scroll()
    }
}
