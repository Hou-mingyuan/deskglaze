//! 通知：官方 UserNotificationListener。只有主人在 Windows 隐私设置中允许后才读取；
//! 未授权时系统原生通知照常工作。通知内容只在内存中，不写日志。
use std::collections::HashSet;
use std::sync::mpsc::*;
use std::sync::{Mutex, OnceLock};
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Debug, PartialEq)]
pub struct Note { pub id: u32, pub app: String, pub aumid: String, pub title: String, pub body: String, /** UTC FILETIME */ pub time: i64 }

pub enum Cmd { Sync, Remove(u32), RemoveMany(Vec<u32>), Clear, Ask }

pub static LIST: Mutex<Vec<Note>> = Mutex::new(Vec::new());
pub static FRESH: Mutex<Vec<Note>> = Mutex::new(Vec::new());
/// 不走系统通知的应用（微信、飞书等自己画弹窗）闪烁图标时，我们代记的一条；aumid 里放程序路径
static LOCAL: Mutex<Vec<Note>> = Mutex::new(Vec::new());
const OURS: u32 = 0xF000_0000;
/// 每个程序只留最新一条
pub fn local(app: &str, exe: &str) {
    static ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(OURS);
    let f = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let time = ((f.dwHighDateTime as i64) << 32) | f.dwLowDateTime as i64;
    let mut l = LOCAL.lock().unwrap();
    l.retain(|n| n.aumid != exe);
    l.push(Note { id: ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed), app: app.into(), aumid: exe.into(), title: "有新消息".into(), body: "点击打开查看".into(), time });
    drop(l);
    send(Cmd::Sync);
}
/// 有没有替这个程序记着新消息：Dock 图标上亮红点
pub fn waiting(exe: &str) -> bool { !exe.is_empty() && LOCAL.lock().unwrap().iter().any(|n| n.aumid.eq_ignore_ascii_case(exe)) }
/// 主人已经切到这个程序：代记的那条不用留了
pub fn seen(exe: &str) {
    let mut l = LOCAL.lock().unwrap();
    let k = l.len();
    l.retain(|n| !n.aumid.eq_ignore_ascii_case(exe));
    if l.len() != k { drop(l); send(Cmd::Sync); }
}

static ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn allowed() -> bool { ALLOWED.load(std::sync::atomic::Ordering::Relaxed) }
pub fn send(c: Cmd) {
    if let Some(t) = TX.get() { let _ = t.lock().unwrap().send(c); }
}

/// 通知库的索引头（48 字节，只含变更计数，不含通知内容）变了就同步一次。
/// 目录监听不可用：系统会延迟更新内存映射文件的时间戳。由界面线程现有的每秒定时器调用。
pub fn poll() {
    use std::io::Read;
    static LAST: Mutex<[u8; 48]> = Mutex::new([0; 48]);
    static AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !allowed() { return; }
    let p = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Microsoft\\Windows\\Notifications\\wpndatabase.db-shm");
    let mut b = [0u8; 48];
    if std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_err() { return; }
    let mut l = LAST.lock().unwrap();
    let changed = *l != b;
    *l = b;
    // 变化后下一秒再补一次，避免计数先于通知可读
    if AGAIN.swap(changed, std::sync::atomic::Ordering::Relaxed) || changed { send(Cmd::Sync); }
}

/// 任何一项读不到都不丢弃整条通知：至少显示是哪个应用、什么时候
fn read(n: &UserNotification) -> Option<Note> {
    let id = n.Id().ok()?;
    let info = n.AppInfo().ok();
    let app = info.as_ref().and_then(|i| i.DisplayInfo().ok()).and_then(|d| d.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default();
    let aumid = info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default();
    let texts = |b: NotificationBinding| -> Vec<String> {
        b.GetTextElements().map(|t| t.into_iter().filter_map(|t| t.Text().ok()).map(|s| s.to_string()).filter(|s| !s.trim().is_empty()).collect()).unwrap_or_default()
    };
    let v = n.Notification().and_then(|x| x.Visual()).ok();
    let mut t = v.as_ref().and_then(|v| v.GetBinding(&KnownNotificationBindings::ToastGeneric().ok()?).ok()).map(texts).unwrap_or_default();
    // 老程序用的是旧模板（ToastText01 等），不在 ToastGeneric 里
    if t.is_empty() { t = v.and_then(|v| v.Bindings().ok()).into_iter().flatten().map(texts).find(|t| !t.is_empty()).unwrap_or_default(); }
    let mut t = t.into_iter();
    let title = t.next().unwrap_or_else(|| "新通知".into());
    let app = if app.is_empty() { aumid.rsplit(['\\', '.']).next().unwrap_or("").to_string() } else { app };
    Some(Note { id, app, aumid, title, body: t.collect::<Vec<_>>().join("\n"), time: n.CreationTime().map(|t| t.UniversalTime).unwrap_or(0) })
}

/// 取图标、打开应用用的目标：系统通知给的是应用标识，代记的是程序路径
pub fn target(aumid: &str) -> String { if aumid.contains(":\\") { aumid.into() } else { format!("shell:AppsFolder\\{aumid}") } }

pub fn start(ui: HWND) {
    let (tx, rx) = channel();
    if TX.set(Mutex::new(tx)).is_err() { return; }
    let ui = ui.0 as isize;
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let tell = || unsafe { let _ = PostMessageW(Some(HWND(ui as _)), crate::WM_NOTE, WPARAM(crate::NOTE_NOTIF), LPARAM(0)); };
        let Ok(l) = UserNotificationListener::Current() else { return };
        let mut seen: HashSet<u32> = HashSet::new();
        let mut first = true;
        // 主人清除过、系统却还在返回的：不再显示
        let mut gone: HashSet<u32> = HashSet::new();
        let mut cmd = Some(Cmd::Sync);
        loop {
            match cmd.take() {
                Some(Cmd::Ask) => {
                    let ok = l.RequestAccessAsync().and_then(|o| o.join()).ok() == Some(UserNotificationListenerAccessStatus::Allowed);
                    if !ok { crate::tasks::launch("ms-settings:privacy-notifications", ""); }
                }
                Some(c @ (Cmd::Remove(_) | Cmd::RemoveMany(_) | Cmd::Clear)) => {
                    let ids: Vec<u32> = match c {
                        Cmd::Remove(id) => vec![id],
                        Cmd::RemoveMany(v) => v,
                        _ => LIST.lock().unwrap().iter().map(|n| n.id).collect(),
                    };
                    gone.extend(&ids);
                    LOCAL.lock().unwrap().retain(|n| !gone.contains(&n.id));
                    // 界面先更新，不等系统
                    LIST.lock().unwrap().retain(|n| !gone.contains(&n.id));
                    tell();
                    // 逐条移除：ClearNotifications 对非商店程序不可靠
                    let bad: Vec<_> = ids.iter().filter(|id| **id < OURS).filter_map(|id| l.RemoveNotification(*id).err()).collect();
                    if let Some(e) = bad.first() { crate::config::log(&format!("{} 条通知未能从系统中移除: {e}", bad.len())); }
                }
                _ => {}
            }
            let ok = l.GetAccessStatus().ok() == Some(UserNotificationListenerAccessStatus::Allowed);
            ALLOWED.store(ok, std::sync::atomic::Ordering::Relaxed);
            if ok {
                if let Ok(v) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|o| o.join()) {
                    let mut all: Vec<Note> = v.into_iter().filter_map(|n| read(&n)).collect();
                    all.extend(LOCAL.lock().unwrap().iter().cloned());
                    gone.retain(|id| all.iter().any(|n| n.id == *id));
                    all.retain(|n| !gone.contains(&n.id));
                    all.sort_by_key(|n| -n.time);
                    if !first { FRESH.lock().unwrap().extend(all.iter().filter(|n| !seen.contains(&n.id)).cloned()); }
                    // 内容也要比：下载进度之类的通知会原地更新
                    let same = !first && *LIST.lock().unwrap() == all;
                    seen = all.iter().map(|n| n.id).collect();
                    *LIST.lock().unwrap() = all;
                    first = false;
                    if same { match rx.recv() { Ok(c) => { cmd = Some(c); continue } Err(_) => return } }
                }
            } else {
                *LIST.lock().unwrap() = LOCAL.lock().unwrap().clone();
            }
            tell();
            match rx.recv() { Ok(c) => cmd = Some(c), Err(_) => return }
        }
    });
}
