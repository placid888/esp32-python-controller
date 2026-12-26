//! 釣魚拾取追蹤（移植 Python `wow_loot_tracker.py` 與 `uac_fishing_monitor` 的拾取清單部分）：
//! 讀魔獸 `/chatlog` 寫出的 `Logs\WoWChatLog.txt`（唯讀），以及插件拾取色塊（身分色塊下方 10px）。

use crate::safety_guards::{decode_frame_cells, quantize_rgb, IDENTITY_CELLS, IDENTITY_CELL_W};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const LOOT_MAGIC: u8 = 0x4C;
pub const LOOT_Y_OFFSET: i32 = 10;
/// 遊戲裡的品質名稱，順序同顏色
const QUALITY_WORDS: [&str; 6] = ["粗糙", "普通", "優秀", "精良", "史詩", "傳說"];

pub fn quality_word(q: u8) -> &'static str {
    QUALITY_WORDS.get(usize::from(q)).copied().unwrap_or("")
}

/// 月、日、時、分、秒；聊天紀錄沒有年份
pub type Stamp = [i64; 5];

pub fn stamp_now() -> Stamp {
    let (_, mo, d, h, mi, s) = crate::class_logic::local_now();
    [mo, d, h, mi, s]
}

/// 聊天紀錄每行開頭的「12/26 20:38:24.123」
fn line_stamp(line: &str) -> Option<Stamp> {
    let mut w = line.trim_start_matches('\u{feff}').split_whitespace();
    let (md, hms) = (w.next()?, w.next()?);
    let mut n = md.split('/').chain(hms.split('.').next()?.split(':')).map(|x| x.parse().ok());
    let s = [n.next()??, n.next()??, n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(s)
}

const QUALITY_COLORS: [&str; 6] = ["#9D9D9D", "#FFFFFF", "#1EFF00", "#0070DD", "#A335EE", "#FF8000"];

const ZH_PREFIXES: [&str; 5] = ["你獲得了戰利品", "你拾取了物品", "你得到了戰利品", "你獲得了物品", "你获得了物品"];

/// 先找 SavedVariables 所在的遊戲版本目錄，再退回常見安裝路徑
pub fn guess_chatlog_path() -> PathBuf {
    if let Some(flavor) = crate::eab_sync::find_saved_variables().and_then(|sv| sv.ancestors().nth(5).map(Path::to_path_buf)) {
        let p = flavor.join("Logs").join("WoWChatLog.txt");
        if p.exists() || p.parent().is_some_and(Path::exists) {
            return p;
        }
    }
    let cands: Vec<PathBuf> = crate::wow_paths::flavor_paths(&crate::wow_paths::WOW_FLAVORS, &["Logs", "WoWChatLog.txt"]);
    cands
        .iter()
        .find(|p| p.exists())
        .or_else(|| cands.iter().find(|p| p.parent().is_some_and(Path::exists)))
        .cloned()
        .unwrap_or_else(|| cands[0].clone())
}

fn is_x(c: char) -> bool {
    matches!(c, 'x' | 'X' | '×')
}

/// 去掉尾端 `\s*[xX×]\s*(\d+)`，回傳 (剩下的文字, 數量)
fn split_qty_suffix(s: &str) -> (&str, Option<u32>) {
    let t = s.trim_end();
    let digits_start = t.char_indices().rev().take_while(|(_, c)| c.is_ascii_digit()).last().map(|(i, _)| i);
    let Some(ds) = digits_start else { return (s, None) };
    let before = t[..ds].trim_end();
    match before.chars().last() {
        Some(c) if is_x(c) => {
            let qty = t[ds..].parse().ok();
            (before[..before.len() - c.len_utf8()].trim_end(), qty)
        }
        _ => (s, None),
    }
}

/// `[名稱]` 後面只能接 `xN`；不符時交給純文字規則（與 Python 正規式回溯結果相同）
fn bracketed(tail: &str) -> Option<(String, u32)> {
    let inner = tail.strip_prefix('[')?;
    let close = inner.find(']')?;
    let name = inner[..close].trim();
    let after = inner[close + 1..].trim();
    let qty = if after.is_empty() {
        1
    } else {
        let a = after.strip_prefix(is_x)?.trim();
        if a.is_empty() || !a.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        a.parse().ok()?
    };
    (!inner[..close].is_empty()).then(|| (name.to_owned(), qty))
}

/// 解析一行聊天紀錄的拾取訊息（繁中／簡中／英文，可有中括號與 xN）
pub fn parse_loot_line(line: &str) -> Option<(String, u32)> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut rest: Option<(&str, bool)> = None;
    for p in ZH_PREFIXES {
        if let Some(pos) = line.find(p) {
            let after = &line[pos + p.len()..];
            if let Some(a) = after.strip_prefix('：').or_else(|| after.strip_prefix(':')) {
                rest = Some((a.trim_start(), true));
                break;
            }
        }
    }
    if rest.is_none() {
        if let Some(pos) = line.find("You receive loot:") {
            rest = Some((line[pos + "You receive loot:".len()..].trim_start(), false));
        }
    }
    let (body, zh) = rest?;
    // 尾端句號與空白
    let mut tail = body.trim_end();
    tail = tail.strip_suffix('。').or_else(|| tail.strip_suffix('.')).unwrap_or(tail).trim_end();
    if let Some(found) = bracketed(tail) {
        return Some(found);
    }
    let stop = |c: char| if zh { matches!(c, '。' | '.') } else { c == '.' };
    if tail.contains(stop) {
        return None;
    }
    let (name, qty) = split_qty_suffix(tail);
    let name = name.trim();
    (!name.is_empty()).then(|| (name.to_owned(), qty.unwrap_or(1)))
}

/// 逐次讀 WoWChatLog.txt 新增的內容；第一次只記住檔尾，不重播舊紀錄
pub struct ChatLogTailer {
    pub path: PathBuf,
    offset: Option<u64>,
    /// 比這個早的不算；遊戲寫檔會晚幾分鐘，光跳過已寫的還不夠
    pub since: Option<Stamp>,
}

impl ChatLogTailer {
    pub fn new(path: PathBuf) -> Self {
        Self { path, offset: None, since: None }
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.path = path;
        self.offset = None;
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    pub fn read_all_loot(&mut self) -> Vec<(String, u32)> {
        let Ok(raw) = std::fs::read(&self.path) else {
            self.offset = None;
            return Vec::new();
        };
        self.offset = Some(raw.len() as u64);
        String::from_utf8_lossy(&raw).lines().filter_map(parse_loot_line).collect()
    }

    pub fn poll_new_loot(&mut self) -> Vec<(String, u32)> {
        let Ok(size) = std::fs::metadata(&self.path).map(|m| m.len()) else {
            self.offset = None;
            return Vec::new();
        };
        let Some(mut off) = self.offset else {
            self.offset = Some(size);
            return Vec::new();
        };
        if size < off {
            off = 0;
        }
        if size == off {
            self.offset = Some(off);
            return Vec::new();
        }
        let mut buf = Vec::new();
        let ok = std::fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(off))?;
            f.read_to_end(&mut buf)
        });
        if ok.is_err() {
            return Vec::new();
        }
        self.offset = Some(off + buf.len() as u64);
        let fresh = |l: &&str| self.since.zip(line_stamp(l)).is_none_or(|(a, b)| b >= a);
        String::from_utf8_lossy(&buf).lines().filter(fresh).filter_map(parse_loot_line).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StripLoot {
    pub seq: u8,
    pub quality: u8,
    pub qty: u32,
    pub item_id: u32,
    pub name: String,
}

pub fn decode_loot_cells(cells: &[Option<(u8, u8, u8)>]) -> Option<StripLoot> {
    let p = decode_frame_cells(cells, LOOT_MAGIC)?;
    if p.len() < 7 {
        return None;
    }
    Some(StripLoot {
        seq: p[0],
        quality: p[1],
        qty: u32::from(p[2]) << 8 | u32::from(p[3]),
        item_id: u32::from(p[4]) << 16 | u32::from(p[5]) << 8 | u32::from(p[6]),
        name: String::from_utf8_lossy(&p[7..]).into_owned(),
    })
}

/// 截身分色塊下方 10px 的拾取色塊並解碼
pub fn read_strip_loot(x: i32, y: i32, tolerance: u16) -> Option<StripLoot> {
    let width = IDENTITY_CELLS as i32 * IDENTITY_CELL_W;
    let row = crate::vision::capture_row_rgb(x, y + LOOT_Y_OFFSET, width).ok()?;
    let cells: Vec<Option<(u8, u8, u8)>> = (0..IDENTITY_CELLS)
        .map(|i| row.get(i * IDENTITY_CELL_W as usize + IDENTITY_CELL_W as usize / 2).and_then(|px| quantize_rgb(*px, tolerance)))
        .collect();
    decode_loot_cells(&cells)
}

fn quality_color(q: Option<u8>) -> Option<&'static str> {
    q.and_then(|q| QUALITY_COLORS.get(q as usize).copied())
}

/// 釣魚畫面最新拾取一行，例如「金鱗鱘魚 ×2 共7」；空字串清除
pub fn loot_command(item: &str, qty: u32, quality: Option<u8>, total: u32) -> Value {
    let mut text = if qty > 1 { format!("{item} ×{qty}") } else { item.to_owned() };
    if !text.is_empty() && total > 0 && total > qty.max(1) {
        text += &format!(" 共{total}");
    }
    crate::lcd_sync::bitmap_command("loot", &text, quality_color(quality))
}

/// 拾取瞬間的大字畫面（最多兩行、每行 16px，韌體放大 2 倍顯示 4 秒）
pub fn loot_big_command(item: &str, qty: u32, quality: Option<u8>) -> Value {
    let text = if qty > 1 { format!("{item}×{qty}") } else { item.to_owned() };
    let (w, h, data) = render_two_lines(&text, 16, 116);
    if w == 0 {
        return json!({"action": "lcd_bitmap", "slot": "loot_big", "w": 0, "h": 0});
    }
    let color = quality_color(quality).unwrap_or_else(|| crate::lcd_sync::default_slot_color("loot"));
    json!({"action": "lcd_bitmap", "slot": "loot_big", "w": w, "h": h, "data": crate::lcd_sync::base64_encode(&data), "color": color})
}

/// 依字寬把文字拆成最多兩行，各自置中疊成一張 1bpp 點陣（MSB 在左、每列對齊位元組）
fn render_two_lines(text: &str, line_h: u32, max_w: u32) -> (u32, u32, Vec<u8>) {
    let text = text.trim();
    if text.is_empty() {
        return (0, 0, Vec::new());
    }
    let width_of = |s: &str| crate::lcd_sync::render_bitmap(s, line_h, 10_000).0;
    let mut lines: Vec<String> = vec![String::new()];
    for ch in text.chars() {
        let n = lines.len();
        let trial = format!("{}{ch}", lines[n - 1]);
        if !lines[n - 1].is_empty() && n < 2 && width_of(&trial) > max_w {
            lines.push(ch.to_string());
        } else {
            lines[n - 1] = trial;
        }
    }
    let imgs: Vec<(u32, u32, Vec<u8>)> = lines.iter().map(|l| crate::lcd_sync::render_bitmap(l, line_h, max_w)).collect();
    let w = imgs.iter().map(|i| i.0).max().unwrap_or(0).min(max_w);
    if w == 0 {
        return (0, 0, Vec::new());
    }
    let stride = w.div_ceil(8) as usize;
    let mut out = vec![0u8; stride * (line_h as usize) * imgs.len()];
    for (k, (iw, ih, data)) in imgs.iter().enumerate() {
        let iw = (*iw).min(w);
        let src_stride = iw.max(1).div_ceil(8) as usize;
        let src_stride = if *ih > 0 && !data.is_empty() { data.len() / *ih as usize } else { src_stride };
        let x0 = (w - iw) / 2;
        let y0 = (*ih).min(line_h);
        for yy in 0..y0 as usize {
            for xx in 0..iw as usize {
                if data.get(yy * src_stride + (xx >> 3)).is_some_and(|b| b & (0x80 >> (xx & 7)) != 0) {
                    let dx = x0 as usize + xx;
                    let dy = k * line_h as usize + yy;
                    out[dy * stride + (dx >> 3)] |= 0x80 >> (dx & 7);
                }
            }
        }
    }
    (w, line_h * imgs.len() as u32, out)
}

/// 本次的拾取統計（由多到少）
#[derive(Default)]
pub struct LootTally {
    pub counts: BTreeMap<String, u32>,
    pub total: u32,
}

impl LootTally {
    pub fn add(&mut self, name: &str, qty: u32) -> u32 {
        let c = self.counts.entry(name.to_owned()).or_insert(0);
        *c += qty;
        self.total += qty;
        *c
    }

    pub fn clear(&mut self) {
        self.counts.clear();
        self.total = 0;
    }

    pub fn sorted(&self) -> Vec<(String, u32, f64)> {
        let mut v: Vec<(String, u32, f64)> =
            self.counts.iter().map(|(k, c)| (k.clone(), *c, if self.total > 0 { *c as f64 / self.total as f64 * 100.0 } else { 0.0 })).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }
}

/// 手機專屬：拾取統計（依數量排序，最多 40 種）
pub fn cmd_phone_loot(src: &str, rows: &[(String, u32)], latest: &str) -> Value {
    let total: u64 = rows.iter().map(|(_, c)| u64::from(*c)).sum();
    let list: Vec<Value> = rows
        .iter()
        .take(40)
        .map(|(n, c)| json!([n.chars().take(24).collect::<String>(), c]))
        .collect();
    json!({
        "cmd": "loot",
        "src": src,
        "n": total,
        "kinds": rows.len(),
        "last": latest.chars().take(32).collect::<String>(),
        "l": list,
    })
}

/// 拾取 CSV（與 Python `uac_fishing_loot.csv` 欄位相同，UTF-8 BOM）
pub fn append_loot_csv(path: &Path, rows: &[(String, String, u32, u32, u32)]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let new = !path.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if new {
        f.write_all("\u{feff}timestamp,item_name,qty,session_item_total,session_grand_total\r\n".as_bytes())?;
    }
    let esc = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() };
    for (ts, name, q, it, gt) in rows {
        write!(f, "{},{},{q},{it},{gt}\r\n", esc(ts), esc(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_loot_payload_totals_and_caps() {
        let rows: Vec<(String, u32)> = (0..50).map(|i| (format!("魚{i}"), 50 - i)).collect();
        let v = cmd_phone_loot("chat", &rows, "魚0 x2");
        assert_eq!(v["cmd"], "loot");
        assert_eq!(v["kinds"], 50);
        assert_eq!(v["n"], (1..=50).sum::<u32>());
        assert_eq!(v["l"].as_array().unwrap().len(), 40);
        assert_eq!(v["l"][0][0], "魚0");
        assert_eq!(v["l"][0][1], 50);
    }

    #[test]
    fn parses_loot_lines_like_python() {
        let cases: [(&str, Option<(&str, u32)>); 13] = [
            ("你拾取了物品：生鮮的彩鰭魚", Some(("生鮮的彩鰭魚", 1))),
            ("你拾取了物品：黑口魚x2", Some(("黑口魚", 2))),
            ("你獲得了戰利品：[美味變異魚]。", Some(("美味變異魚", 1))),
            ("12/12 10:00:01.123  你獲得了戰利品：[美味變異魚]x3。", Some(("美味變異魚", 3))),
            ("You receive loot: [Deviate Fish]x2.", Some(("Deviate Fish", 2))),
            ("You receive loot: Raw Brilliant Smallfish.", Some(("Raw Brilliant Smallfish", 1))),
            ("你获得了物品: 金鳞鲟鱼 × 4", Some(("金鳞鲟鱼", 4))),
            ("你拾取了物品：", None),
            ("小隊：大家好", None),
            ("You receive loot: [A]junk.", Some(("[A]junk", 1))),
            ("你拾取了物品：魚。多", None),
            ("You receive loot: Fish x 3 .", Some(("Fish", 3))),
            ("你拾取了物品：[魚] x 2 。", Some(("魚", 2))),
        ];
        for (line, want) in cases {
            assert_eq!(parse_loot_line(line), want.map(|(n, q)| (n.to_owned(), q)), "{line}");
        }
    }

    #[test]
    fn tailer_skips_history_then_reads_appends() {
        let dir = std::env::temp_dir().join(format!("loot_tail_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("WoWChatLog.txt");
        std::fs::write(&p, "你拾取了物品：舊魚\n").unwrap();
        let mut t = ChatLogTailer::new(p.clone());
        assert!(t.poll_new_loot().is_empty());
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all("你拾取了物品：新魚x2\n".as_bytes()).unwrap();
        assert_eq!(t.poll_new_loot(), vec![("新魚".to_owned(), 2)]);
        std::fs::write(&p, "你拾取了物品：重來\n").unwrap();
        assert_eq!(t.poll_new_loot(), vec![("重來".to_owned(), 1)]);
        assert_eq!(t.read_all_loot().len(), 1);
        // 釣魚之前打怪撿的，晚寫進來也不算
        t.since = Some([12, 26, 20, 38, 0]);
        let late = "12/26 20:37:59.900  你拾取了物品：狼皮\n12/26 20:38:00.000  你拾取了物品：黑口魚x2\n";
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(late.as_bytes()).unwrap();
        assert_eq!(t.poll_new_loot(), vec![("黑口魚".to_owned(), 2)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loot_strip_roundtrip_and_tally() {
        let mut payload = vec![7u8, 3, 0, 2, 0x01, 0x02, 0x03];
        payload.extend_from_slice("金鱗鱘魚".as_bytes());
        let cells = crate::safety_guards::frame_to_cells(LOOT_MAGIC, &payload);
        let l = decode_loot_cells(&cells).unwrap();
        assert_eq!((l.seq, l.quality, l.qty, l.item_id, l.name.as_str()), (7, 3, 2, 0x010203, "金鱗鱘魚"));
        let mut t = LootTally::default();
        t.add("A", 1);
        t.add("B", 3);
        assert_eq!(t.add("A", 1), 2);
        assert_eq!(t.sorted()[0].0, "B");
        assert_eq!(t.total, 5);
    }
}
