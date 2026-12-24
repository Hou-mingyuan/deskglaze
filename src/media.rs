//! 正在播放：订阅系统媒体会话事件，不轮询；没有插件用到时线程不启动。
//! 歌词先找本地 lyrics\歌手 - 歌名.lrc；插件写明 lyrics=online 时才向 lrclib.net 查询并缓存到本地。
use crate::tasks::Pixels;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Default)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// 秒；at 时刻的播放位置
    pos: f64,
    pub dur: f64,
    at: Option<Instant>,
    pub cover: Option<Pixels>,
    /// 换歌或封面更新时递增
    pub rev: u64,
    lyrics: Vec<(f64, String)>,
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);
static TX: Mutex<Option<Sender<Msg>>> = Mutex::new(None);
static UI: AtomicIsize = AtomicIsize::new(0);
static LYRICS: AtomicBool = AtomicBool::new(false);
static ONLINE: AtomicBool = AtomicBool::new(false);

#[derive(PartialEq)]
enum Msg { Session, Props, State, Stop }

/// 按启用的插件决定是否工作
pub fn want(on: bool, lyrics: bool, online: bool, ui: HWND) {
    UI.store(ui.0 as isize, Relaxed);
    let more = (lyrics && !LYRICS.swap(lyrics, Relaxed)) | (online && !ONLINE.swap(online, Relaxed));
    LYRICS.store(lyrics, Relaxed);
    ONLINE.store(online, Relaxed);
    let mut tx = TX.lock().unwrap();
    match (&*tx, on) {
        (Some(t), false) => { let _ = t.send(Msg::Stop); *tx = None; *NOW.lock().unwrap() = None; }
        (Some(t), true) if more => { let _ = t.send(Msg::Session); }
        (None, true) => {
            let (t, r) = channel();
            let me = t.clone();
            if std::thread::Builder::new().stack_size(512 * 1024).spawn(move || work(me, r)).is_ok() { *tx = Some(t); }
        }
        _ => {}
    }
}

/// 自检用：假装正在播放
#[cfg(feature = "shot")]
pub fn fake(playing: bool) {
    let px: Vec<u8> = (0..64 * 64).flat_map(|i| { let (x, y) = (i % 64, i / 64); [(200 - x * 2) as u8, (60 + y) as u8, (x * 3 + 40) as u8, 255] }).collect();
    *NOW.lock().unwrap() = Some(Now {
        title: "晴天 | icon=x".into(), artist: "周杰伦".into(), playing, pos: 62.0, dur: 269.0, at: Some(Instant::now()), cover: Some((64, px)), rev: 7,
        lyrics: vec![(60.0, "从前从前 有个人爱你很久".into()), (64.0, "但偏偏 风渐渐 把距离吹得好远".into()), (70.0, "好不容易".into())],
    });
    tell();
}

pub fn get<R>(f: impl FnOnce(&Now) -> R) -> Option<R> { NOW.lock().unwrap().as_ref().map(f) }
pub fn playing() -> bool { get(|n| n.playing).unwrap_or(false) }

impl Now {
    pub fn position(&self) -> f64 {
        let p = self.pos + if self.playing { self.at.map(|a| a.elapsed().as_secs_f64()).unwrap_or(0.0) } else { 0.0 };
        if self.dur > 0.0 { p.clamp(0.0, self.dur) } else { p.max(0.0) }
    }
    pub fn name(&self) -> String { if self.artist.is_empty() { self.title.clone() } else { format!("{} - {}", self.title, self.artist) } }
    /// (当前这句歌词, 距离下一句的秒数)
    pub fn lyric(&self) -> (Option<&str>, Option<f64>) {
        let p = self.position() + 0.15;
        let i = self.lyrics.partition_point(|l| l.0 <= p);
        (i.checked_sub(1).map(|i| self.lyrics[i].1.as_str()).filter(|s| !s.is_empty()), self.lyrics.get(i).map(|l| l.0 - p))
    }
}
pub fn mmss(s: f64) -> String { format!("{}:{:02}", s as u64 / 60, s as u64 % 60) }

fn tell() { unsafe { let _ = PostMessageW(Some(HWND(UI.load(Relaxed) as _)), crate::WM_NOTE, WPARAM(crate::NOTE_MEDIA), LPARAM(0)); } }

struct Watch { s: Session, t: [i64; 3] }
impl Watch {
    fn new(s: Session, tx: &Sender<Msg>) -> Watch {
        let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
        let t = [
            s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = a.send(Msg::Props); Ok(()) })).unwrap_or(0),
            s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| { let _ = b.send(Msg::State); Ok(()) })).unwrap_or(0),
            s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = c.send(Msg::State); Ok(()) })).unwrap_or(0),
        ];
        Watch { s, t }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.s.RemoveMediaPropertiesChanged(self.t[0]);
        let _ = self.s.RemovePlaybackInfoChanged(self.t[1]);
        let _ = self.s.RemoveTimelinePropertiesChanged(self.t[2]);
    }
}

fn work(tx: Sender<Msg>, rx: std::sync::mpsc::Receiver<Msg>) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let Some(m) = Manager::RequestAsync().ok().and_then(|o| o.join().ok()) else { return };
    let t = tx.clone();
    let token = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| { let _ = t.send(Msg::Session); Ok(()) })).unwrap_or(0);
    let mut watch: Option<Watch> = None;
    let mut song = String::new();
    let mut msg = Msg::Session;
    loop {
        // 播放器常一次触发好几个事件，合并处理
        std::thread::sleep(Duration::from_millis(40));
        let mut props = msg != Msg::State;
        let mut again = msg == Msg::Session;
        for n in rx.try_iter() {
            if n == Msg::Stop { msg = Msg::Stop; break; }
            props |= n != Msg::State;
            again |= n == Msg::Session;
        }
        if msg == Msg::Stop { break; }
        if again { watch = m.GetCurrentSession().ok().map(|s| Watch::new(s, &tx)); song.clear(); }
        update(watch.as_ref().map(|w| &w.s), props, &mut song);
        tell();
        msg = match rx.recv() { Ok(Msg::Stop) | Err(_) => break, Ok(n) => n };
    }
    drop(watch);
    let _ = m.RemoveCurrentSessionChanged(token);
}

fn update(s: Option<&Session>, props: bool, song: &mut String) {
    let Some(s) = s else { *NOW.lock().unwrap() = None; return };
    let mut n = NOW.lock().unwrap().take().unwrap_or_default();
    n.playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok() == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    if let Ok(t) = s.GetTimelineProperties() {
        let sec = |d: windows::core::Result<windows::Foundation::TimeSpan>| d.map(|d| d.Duration as f64 / 1e7).unwrap_or(0.0);
        n.dur = sec(t.EndTime());
        n.pos = sec(t.Position());
        // 播放器上报位置的时刻可能早于现在，补上差值
        let late = t.LastUpdatedTime().map(|u| (now_filetime() - u.UniversalTime) as f64 / 1e7).unwrap_or(0.0);
        if n.playing && (0.0..3600.0).contains(&late) { n.pos += late; }
        n.at = Some(Instant::now());
    }
    if props {
        if let Some(p) = s.TryGetMediaPropertiesAsync().ok().and_then(|o| o.join().ok()) {
            n.title = p.Title().unwrap_or_default().to_string();
            n.artist = p.Artist().unwrap_or_default().to_string();
            let key = format!("{}\n{}", n.artist, n.title);
            let fresh = key != *song;
            if fresh { n.lyrics.clear(); }
            if fresh || n.cover.is_none() {
                let c = p.Thumbnail().ok().and_then(|t| cover(&t));
                if fresh || c.is_some() { n.cover = c; n.rev += 1; }
            }
            if fresh {
                *song = key;
                if !n.title.is_empty() && LYRICS.load(Relaxed) {
                    // 联网可能要几秒，先让歌名显示出来
                    let (a, t) = (n.artist.clone(), n.title.clone());
                    *NOW.lock().unwrap() = Some(n.clone());
                    tell();
                    n.lyrics = lyrics(&a, &t);
                }
            }
        }
    }
    *NOW.lock().unwrap() = (!n.title.is_empty()).then_some(n);
}

fn now_filetime() -> i64 {
    let f = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64
}

fn cover(r: &windows::Storage::Streams::IRandomAccessStreamReference) -> Option<Pixels> {
    use windows::Storage::Streams::*;
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 8 << 20 { return None; }
    let d = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    d.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    d.ReadBytes(&mut b).ok()?;
    crate::tasks::image_bytes(&b, 128)
}

// ---------- 歌词 ----------

fn dir() -> PathBuf { crate::config::dir().join("lyrics") }

fn lyrics(artist: &str, title: &str) -> Vec<(f64, String)> {
    let name: String = format!("{artist} - {title}").chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(120).collect();
    let f = dir().join(format!("{name}.lrc"));
    if let Ok(s) = std::fs::read_to_string(&f) { return parse_lrc(&s); }
    if !ONLINE.load(Relaxed) || artist.is_empty() { return vec![]; }
    // 参数全部百分号编码，歌名里的引号等字符不会影响命令行
    let url = format!("https://lrclib.net/api/get?artist_name={}&track_name={}", enc(artist), enc(title));
    let Ok(s) = crate::plugin::exec(&format!("curl.exe -sf --max-time 8 \"{url}\""), &crate::config::dir(), 10, 64) else { return vec![] };
    let Some(l) = json_str(&s, "syncedLyrics") else { return vec![] };
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(f, &l);
    parse_lrc(&l)
}

fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

/// 从 JSON 中取一个字符串字段
fn json_str(s: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\":");
    let mut c = s[s.find(&k)? + k.len()..].trim_start().strip_prefix('"')?.chars();
    let mut u: Vec<u16> = vec![];
    let mut b = [0; 2];
    loop {
        match c.next()? {
            '"' => return Some(String::from_utf16_lossy(&u)),
            '\\' => match c.next()? {
                'n' => u.push(10),
                'r' | 't' | 'b' | 'f' => u.push(32),
                'u' => { let h: String = c.by_ref().take(4).collect(); u.push(u16::from_str_radix(&h, 16).ok()?); }
                x => u.extend_from_slice(x.encode_utf16(&mut b)),
            },
            x => u.extend_from_slice(x.encode_utf16(&mut b)),
        }
    }
}

fn parse_lrc(s: &str) -> Vec<(f64, String)> {
    let mut v = vec![];
    for l in s.lines() {
        let (mut r, mut at) = (l.trim(), vec![]);
        while let Some((t, rest)) = r.strip_prefix('[').and_then(|x| x.split_once(']')) {
            let Some(x) = t.split_once(':').and_then(|(m, s)| Some(m.parse::<u32>().ok()? as f64 * 60.0 + s.replace(':', ".").parse::<f64>().ok()?)) else { break };
            at.push(x);
            r = rest.trim();
        }
        for t in at { v.push((t, r.to_string())); }
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc() {
        let v = parse_lrc("[ar:x]\n[00:01.50]一\n[00:10.00][01:00.0]二\n[00:05]\n乱七八糟");
        assert_eq!(v.iter().map(|x| (x.0, x.1.as_str())).collect::<Vec<_>>(), [(1.5, "一"), (5.0, ""), (10.0, "二"), (60.0, "二")]);
        let n = Now { lyrics: v, pos: 7.0, ..Default::default() };
        assert_eq!(n.lyric().0, None);
        let n = Now { pos: 12.0, ..n };
        assert_eq!(n.lyric().0, Some("二"));
        assert!((n.lyric().1.unwrap() - 47.85).abs() < 0.01);
    }
    #[test]
    fn json() {
        let s = r#"{"id":1,"plainLyrics":null,"syncedLyrics":"[00:01.00] \"a\"\n[00:02.00] \u4f60\ud83d\ude00"}"#;
        assert_eq!(json_str(s, "syncedLyrics").unwrap(), "[00:01.00] \"a\"\n[00:02.00] 你😀");
        assert_eq!(json_str(s, "plainLyrics"), None);
        assert_eq!(json_str(r#"{"a":"断"#, "a"), None);
        assert_eq!(enc("a\"&你"), "a%22%26%E4%BD%A0");
    }
}
