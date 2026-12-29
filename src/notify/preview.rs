//! 用户逐项启用后，仅读飞书和钉钉已显示的消息横幅。窗口事件回调不等待 UIA，
//! 后台只取消息标签，不取输入框的值，不隐藏、激活或点击第三方窗口。
use crate::{config::Opts, taskbar, tasks};
use std::cell::RefCell;
use std::sync::{Arc, Weak};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum App { Feishu, DingTalk }

#[derive(Clone, Copy, PartialEq)]
struct Enabled { feishu: bool, ding: bool }

impl Enabled {
    fn app(self, exe: &str) -> Option<App> {
        let name = exe.rsplit(['\\', '/']).next()?;
        if self.feishu && ["Feishu.exe", "Lark.exe"].iter().any(|s| name.eq_ignore_ascii_case(s)) {
            Some(App::Feishu)
        } else if self.ding && name.eq_ignore_ascii_case("DingTalk.exe") {
            Some(App::DingTalk)
        } else { None }
    }
}

pub fn enabled(cfg: &Opts, exe: &str) -> bool {
    Enabled { feishu: cfg.preview_feishu, ding: cfg.preview_dingtalk }.app(exe).is_some()
}

pub struct Message { pub exe: String, pub title: String, pub body: String }
struct Event { hwnd: isize, pid: u32, at: Instant }
struct Watch {
    enabled: Arc<Enabled>,
    hook: HWINEVENTHOOK,
    events: SyncSender<Event>,
    messages: Receiver<Message>,
}
thread_local! { static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) }; }

unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != 0 || child != 0 || h.0.is_null() || GetAncestor(h, GA_ROOT) != h { return; }
    WATCH.with_borrow(|slot| {
        let Some(w) = slot else { return };
        let class = tasks::class_of(h);
        if w.enabled.feishu && class == "Chrome_WidgetWin_1" || w.enabled.ding && class.starts_with("Qt") {
            let _ = w.events.try_send(Event { hwnd: h.0 as isize, pid: taskbar::pid_of(h), at: Instant::now() });
        }
    });
}

pub fn watch(cfg: &Opts, active: bool) {
    if cfg!(feature = "shot") { return; }
    let enabled = Enabled { feishu: active && cfg.preview_feishu, ding: active && cfg.preview_dingtalk };
    if WATCH.with_borrow(|w| w.as_ref().is_some_and(|w| *w.enabled == enabled)) { return; }
    if let Some(w) = WATCH.take() { unsafe { let _ = UnhookWinEvent(w.hook); } }
    if !enabled.feishu && !enabled.ding { return; }
    let Some(&ctl) = crate::APP_CTL.get() else { return };
    let (events, rx) = sync_channel(32);
    let (tx, messages) = sync_channel(8);
    let enabled = Arc::new(enabled);
    let current = Arc::downgrade(&enabled);
    let hook = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), 0, 0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
    if hook.0.is_null() { return; }
    if std::thread::Builder::new().name("chat-preview".into()).spawn(move || {
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() { return; }
        run(current, ctl, rx, tx);
        unsafe { CoUninitialize(); }
    }).is_err() {
        unsafe { let _ = UnhookWinEvent(hook); }
        return;
    }
    WATCH.set(Some(Watch { enabled, hook, events, messages }));
}

pub fn drain() -> Vec<Message> {
    WATCH.with_borrow(|w| w.as_ref().map(|w| w.messages.try_iter().collect()).unwrap_or_default())
}

fn run(current: Weak<Enabled>, ctl: isize, events: Receiver<Event>, messages: SyncSender<Message>) {
    let Ok(ui): windows::core::Result<IUIAutomation2> = (unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }) else { return };
    unsafe {
        let _ = ui.SetConnectionTimeout(500);
        let _ = ui.SetTransactionTimeout(500);
    }
    for event in events {
        let Some(enabled) = current.upgrade().map(|c| *c) else { break };
        if event.pid == 0 || event.at.elapsed() > Duration::from_secs(2) { continue; }
        let h = tasks::hw(event.hwnd);
        let Some(exe) = tasks::exe_of(event.pid) else { continue };
        let Some(app) = enabled.app(&exe) else { continue };
        // 刚显示时动画和文字可能还没就位。只在这次显示后的短时间内补读。
        for delay in [60, 160, 380] {
            std::thread::sleep(Duration::from_millis(delay).saturating_sub(event.at.elapsed()));
            if current.strong_count() == 0 { return; }
            if !visible(h, event.pid) { break; }
            if !candidate(h, app) { continue; }
            let Some((title, body)) = (unsafe { read(&ui, h, app) }) else { continue };
            if !visible(h, event.pid) || event.at.elapsed() > Duration::from_secs(2) { break; }
            if messages.try_send(Message { exe, title, body }).is_ok() {
                unsafe { let _ = PostMessageW(Some(tasks::hw(ctl)), crate::WM_NOTE, WPARAM(crate::NOTE_CHAT_PREVIEW), LPARAM(0)); }
            }
            break;
        }
    }
}

fn visible(h: HWND, pid: u32) -> bool {
    unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetAncestor(h, GA_ROOT) == h
        && taskbar::pid_of(h) == pid && tasks::cloaked(h) == 0 }
}

fn candidate(h: HWND, app: App) -> bool {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_err() { return false; }
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) }.max(96) as f32 / 96.0;
    let (width, height) = ((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale);
    match app {
        App::Feishu => tasks::class_of(h) == "Chrome_WidgetWin_1" && (300.0..=440.0).contains(&width) && (50.0..=160.0).contains(&height) && tasks::title_of(h).is_empty(),
        App::DingTalk => tasks::class_of(h).starts_with("Qt") && (180.0..=640.0).contains(&width) && (40.0..=320.0).contains(&height),
    }
}

const DING_MESSAGE: &str = "desktop_msg_notification::DesktopMsgNotificationView";

fn message_label(app: App, kind: UIA_CONTROLTYPE_ID, class: &str) -> bool {
    match app {
        App::Feishu => kind == UIA_TextControlTypeId && class == "Label",
        App::DingTalk => kind != UIA_EditControlTypeId && class == "ddesign::Label",
    }
}

// 飞书的升级提示和菜单也会用同一窗口类，须同时认出消息标签和回复框。
fn parse(app: App, root: &str, reply_field: bool, mut labels: Vec<String>) -> Option<(String, String)> {
    if labels.len() < 2 { return None; }
    let title = labels.remove(0);
    match app {
        App::Feishu if !reply_field || title.contains('.') && title.split('.').all(|s| s.parse::<u32>().is_ok()) => return None,
        App::DingTalk if root != DING_MESSAGE => return None,
        _ => {}
    }
    Some((title, labels.join("\n")))
}

unsafe fn read(ui: &IUIAutomation2, h: HWND, app: App) -> Option<(String, String)> {
    let mut root = ui.ElementFromHandle(h).ok()?;
    let class = root.CurrentClassName().ok()?.to_string();
    if app == App::DingTalk && class != DING_MESSAGE { return None; }
    // 飞书托盘菜单的层次不同。先确认是横幅的内容区，再向 UIA 请求标签文字。
    let scope = if app == App::Feishu {
        let walker = ui.RawViewWalker().ok()?;
        for expected in ["RootView", "WidgetDelegateView"] {
            let mut part = walker.GetFirstChildElement(&root).ok()?;
            for _ in 0..8 {
                if part.CurrentClassName().ok()?.to_string() == expected { break; }
                part = walker.GetNextSiblingElement(&part).ok()?;
            }
            if part.CurrentClassName().ok()?.to_string() != expected { return None; }
            root = part;
        }
        TreeScope_Children
    } else { TreeScope_Descendants };
    let cache = ui.CreateCacheRequest().ok()?;
    cache.SetTreeFilter(&ui.RawViewCondition().ok()?).ok()?;
    for id in [UIA_ControlTypePropertyId, UIA_ClassNamePropertyId, UIA_IsOffscreenPropertyId] { cache.AddProperty(id).ok()?; }
    let parts = root.FindAllBuildCache(scope, &ui.CreateTrueCondition().ok()?, &cache).ok()?;
    let len = parts.Length().ok()?;
    if !(2..=96).contains(&len) { return None; }
    let mut reply = false;
    let mut fields = Vec::new();
    for i in 0..len {
        let elem = parts.GetElement(i).ok()?;
        let kind = elem.CachedControlType().ok()?;
        let class = elem.CachedClassName().ok()?.to_string();
        if kind == UIA_EditControlTypeId && class == "Textfield" { reply = true; }
        if !message_label(app, kind, &class) || elem.CachedIsOffscreen().ok()?.as_bool() { continue; }
        fields.push(elem);
    }
    if app == App::Feishu && !reply || fields.len() < 2 || fields.len() > 10 { return None; }
    let mut labels = Vec::new();
    for elem in fields {
        let s = elem.CurrentName().ok()?.to_string();
        if !s.trim().is_empty() { labels.push(s.trim().chars().take(1024).collect()); }
    }
    parse(app, &class, reply, labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_clients_can_supply_popup_text() {
        let cfg = Opts { preview_feishu: true, ..Default::default() };
        assert!(enabled(&cfg, r"C:\apps\Feishu.exe") && enabled(&cfg, "LARK.EXE"));
        for name in ["DingTalk.exe", "OtherFeishu.exe", "Feishu.exe.bak", "Weixin.exe", "QQ.exe", "chrome.exe"] {
            assert!(!enabled(&cfg, name));
        }
        let cfg = Opts { preview_dingtalk: true, ..Default::default() };
        assert!(enabled(&cfg, "DingTalk.exe") && !enabled(&cfg, "Lark.exe"));
    }

    #[test]
    fn feishu_rejects_menus_versions_and_input_controls() {
        let app = App::Feishu;
        assert!(!message_label(app, UIA_EditControlTypeId, "Textfield"));
        assert!(message_label(app, UIA_TextControlTypeId, "Label"));
        let labels = vec!["设计组".into(), "小林：更新了草图".into(), "请看第二页".into()];
        assert_eq!(parse(app, "", false, labels.clone()), None);
        assert_eq!(parse(app, "", true, vec!["8.9.2".into(), "更新".into()]), None);
        assert_eq!(parse(app, "", true, labels), Some(("设计组".into(), "小林：更新了草图\n请看第二页".into())));
    }

    #[test]
    fn ding_only_reads_message_labels_and_respects_hidden_details() {
        let app = App::DingTalk;
        assert!(message_label(app, UIA_TextControlTypeId, "ddesign::Label"));
        assert!(!message_label(app, UIA_EditControlTypeId, "ddesign::Label"));
        assert!(!message_label(app, UIA_TextControlTypeId, "Label"));
        let labels = vec!["项目群".into(), "你收到了一条消息".into()];
        assert_eq!(parse(app, "Meeting", false, labels.clone()), None);
        assert_eq!(parse(app, DING_MESSAGE, false, vec!["项目群".into()]), None);
        assert_eq!(parse(app, DING_MESSAGE, false, labels), Some(("项目群".into(), "你收到了一条消息".into())));
    }
}
