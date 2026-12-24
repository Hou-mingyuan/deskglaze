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

#[derive(Clone, Debug)]
pub struct Note { pub id: u32, pub app: String, pub aumid: String, pub title: String, pub body: String, /** UTC FILETIME */ pub time: i64 }

pub enum Cmd { Sync, Remove(u32), Clear, Ask }

pub static LIST: Mutex<Vec<Note>> = Mutex::new(Vec::new());
pub static FRESH: Mutex<Vec<Note>> = Mutex::new(Vec::new());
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

fn read(n: &UserNotification) -> Option<Note> {
    let info = n.AppInfo().ok();
    let b = n.Notification().ok()?.Visual().ok()?.GetBinding(&KnownNotificationBindings::ToastGeneric().ok()?).ok()?;
    let mut t = b.GetTextElements().ok()?.into_iter().filter_map(|t| t.Text().ok()).map(|s| s.to_string()).filter(|s| !s.trim().is_empty());
    let title = t.next()?;
    Some(Note {
        id: n.Id().ok()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()).and_then(|d| d.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: t.collect::<Vec<_>>().join(" "),
        time: n.CreationTime().map(|t| t.UniversalTime).unwrap_or(0),
    })
}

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
        let mut cmd = Some(Cmd::Sync);
        loop {
            match cmd.take() {
                Some(Cmd::Ask) => {
                    let ok = l.RequestAccessAsync().and_then(|o| o.join()).ok() == Some(UserNotificationListenerAccessStatus::Allowed);
                    if !ok { crate::tasks::launch("ms-settings:privacy-notifications", ""); }
                }
                Some(Cmd::Remove(id)) => { let _ = l.RemoveNotification(id); }
                Some(Cmd::Clear) => { let _ = l.ClearNotifications(); }
                _ => {}
            }
            let ok = l.GetAccessStatus().ok() == Some(UserNotificationListenerAccessStatus::Allowed);
            ALLOWED.store(ok, std::sync::atomic::Ordering::Relaxed);
            if ok {
                if let Ok(v) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|o| o.join()) {
                    let mut all: Vec<Note> = v.into_iter().filter_map(|n| read(&n)).collect();
                    all.sort_by_key(|n| -n.time);
                    if !first { FRESH.lock().unwrap().extend(all.iter().filter(|n| !seen.contains(&n.id)).cloned()); }
                    let same = !first && all.len() == seen.len() && all.iter().all(|n| seen.contains(&n.id));
                    seen = all.iter().map(|n| n.id).collect();
                    *LIST.lock().unwrap() = all;
                    first = false;
                    if same { match rx.recv() { Ok(c) => { cmd = Some(c); continue } Err(_) => return } }
                }
            } else {
                LIST.lock().unwrap().clear();
            }
            tell();
            match rx.recv() { Ok(c) => cmd = Some(c), Err(_) => return }
        }
    });
}
