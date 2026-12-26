//! 用 Windows 內建的中文語音說話；聲音從電腦目前的喇叭出來（切到 S31 就從 S31 出來）。
//!
//! 說話要等它說完，所以在自己的執行緒裡做，不會卡住畫面。積太多時只說最新的幾句。

use std::sync::mpsc::{self, Receiver, Sender};

/// 來不及說時最多留幾句
const KEEP: usize = 3;
/// 一句最多幾個字
const LONG: usize = 60;
/// 使用者按了要聽整段的
const WHOLE: usize = 200;

#[derive(Default)]
pub struct Speech(Option<Sender<(String, u16, usize)>>);

impl Speech {
    /// `volume`：0～100
    pub fn say(&mut self, text: &str, volume: u16) {
        self.send(text, volume, LONG);
    }

    /// 唸一整段
    pub fn read(&mut self, text: &str, volume: u16) {
        self.send(text, volume, WHOLE);
    }

    fn send(&mut self, text: &str, volume: u16, most: usize) {
        let tx = self.0.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            let _ = std::thread::Builder::new().name("speech".to_owned()).spawn(move || talk(&rx));
            tx
        });
        let _ = tx.send((text.to_owned(), volume, most));
    }
}

fn talk(rx: &Receiver<(String, u16, usize)>) {
    while let Ok(first) = rx.recv() {
        let mut all: Vec<_> = std::iter::once(first).chain(rx.try_iter()).collect();
        let extra = all.len().saturating_sub(KEEP);
        for (text, volume, most) in all.drain(extra..) {
            let _ = speak(&text, volume, most);
        }
    }
}

/// 指定用中文；引號不用唸，直角引號換成停頓
fn markup(text: &str, most: usize) -> String {
    let body: String = text
        .chars()
        .take(most)
        .map(|c| match c {
            '&' => "＆".to_owned(),
            '<' | '>' => String::new(),
            '「' | '」' | '　' => " ".to_owned(),
            c => c.to_string(),
        })
        .collect();
    format!("<lang langid=\"404\">{body}</lang>")
}

/// 說完才回來。每一句都重新開，換過喇叭才會跟著換
#[cfg(windows)]
fn speak(text: &str, volume: u16, most: usize) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_IS_XML};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        voice.SetVolume(volume.min(100))?;
        voice.Speak(&HSTRING::from(markup(text, most)), SPF_IS_XML.0 as u32, None)
    }
}

#[cfg(not(windows))]
fn speak(_: &str, _: u16, _: usize) -> Result<(), ()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_text_cannot_break_the_markup() {
        assert_eq!(markup("學會「腳踢」<b>&", LONG), "<lang langid=\"404\">學會 腳踢 b＆</lang>");
        assert!(markup(&"長".repeat(500), LONG).chars().count() < 100);
    }

    /// 音量 0，不會吵到人；英文語音唸中文會直接跳過，一下就結束
    #[test]
    #[ignore = "要有喇叭與中文語音"]
    fn windows_can_say_chinese() {
        let t = std::time::Instant::now();
        speak("背包只剩兩格，找商人賣掉用不到的", 0, LONG).unwrap();
        let s = t.elapsed().as_secs_f64();
        assert!((1.5..15.0).contains(&s), "{s}");
    }
}
