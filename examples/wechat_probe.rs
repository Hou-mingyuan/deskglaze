//! cargo run --locked --offline --example wechat_probe
//! 只读、单次检测。仅报告状态与计数，不申请权限、不操作窗口、不输出或保存任何文字内容。
use windows::core::Result;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn wechat(name: &str) -> bool {
    ["微信", "WeChat", "Weixin", "WeChat.exe", "Weixin.exe", "Tencent.WeChat", "Tencent.Weixin"]
        .iter().any(|s| name.trim().eq_ignore_ascii_case(s))
}

fn meaningful(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && !matches!(s, "有新消息" | "你收到了一条消息" | "你收到了一条新消息" | "新消息" |
        "消息免打扰" | "置顶" | "已置顶" | "New message" | "Muted" | "Pinned" | "昨天" | "前天" | "Yesterday")
        && !s.starts_with("星期") && !s.starts_with("[草稿]")
        && !s.chars().all(|c| c.is_ascii_digit() || ":/- ".contains(c))
}

fn has_summary(name: &str) -> bool {
    name.lines().skip(1).any(|s| {
        let s = s.trim();
        let body = s.strip_prefix('[').and_then(|s| s.split_once("条]"))
            .filter(|(count, _)| count.trim_end_matches('+').parse::<u32>().is_ok()).map_or(s, |(_, body)| body);
        meaningful(body)
    })
}

fn notifications(count_only: bool) -> Result<()> {
    let listener = UserNotificationListener::Current()?;
    let status = listener.GetAccessStatus()?;
    if status != UserNotificationListenerAccessStatus::Allowed {
        println!("系统通知：{}，未申请权限，未读取。", if status == UserNotificationListenerAccessStatus::Denied { "拒绝访问" } else { "尚未授权" });
        return Ok(());
    }
    let (mut matched, mut preview, mut unknown) = (0, 0, 0);
    for note in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
        let Ok(info) = note.AppInfo() else { unknown += 1; continue };
        let id = info.AppUserModelId().map(|s| s.to_string()).unwrap_or_default();
        let app = info.DisplayInfo().and_then(|i| i.DisplayName()).map(|s| s.to_string()).unwrap_or_default();
        if !wechat(&app) && !wechat(&id) { continue; }
        matched += 1;
        if count_only { continue; }
        let Ok(visual) = note.Notification().and_then(|n| n.Visual()) else { continue };
        for b in visual.Bindings()? {
            let lines: Vec<_> = b.GetTextElements()?.into_iter().filter_map(|t| t.Text().ok())
                .map(|t| t.to_string()).filter(|t| !t.trim().is_empty()).collect();
            let start = if lines.len() >= 3 && wechat(&lines[0]) { 2 } else { 1 };
            if lines.iter().skip(start).any(|s| meaningful(s)) { preview += 1; break; }
        }
    }
    if count_only {
        println!("系统通知：已授权，当前匹配微信 {matched} 条，无法识别来源 {unknown} 条。");
    } else {
        println!("系统通知：已授权，当前匹配微信 {matched} 条，含疑似正文 {preview} 条，无法识别来源 {unknown} 条。");
    }
    Ok(())
}

unsafe fn client(h: HWND) -> bool {
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    // 仅查询可执行文件名，不申请内存读写权限。
    let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(p);
    ok && String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next()
        .is_some_and(|s| s.eq_ignore_ascii_case("Weixin.exe") || s.eq_ignore_ascii_case("WeChat.exe"))
}

unsafe extern "system" fn collect(h: HWND, param: LPARAM) -> windows::core::BOOL {
    let mut buf = [0u16; 96];
    let n = GetClassNameW(h, &mut buf);
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if (class.starts_with("Qt") || class == "WeChatMainWndForPC") && !class.contains("Tray") && client(h) {
        let len = GetWindowTextW(h, &mut buf);
        if wechat(&String::from_utf16_lossy(&buf[..len.max(0) as usize])) {
            (*(param.0 as *mut Vec<HWND>)).push(h);
        }
    }
    true.into()
}

unsafe fn inspect(ui: &IUIAutomation2, h: HWND) -> Result<()> {
    if !IsWindowVisible(h).as_bool() { println!("窗口已隐藏，跳过，不唤起。"); return Ok(()); }
    println!("窗口状态：{}", if IsIconic(h).as_bool() { "最小化" } else { "已显示" });
    let root = ui.ElementFromHandle(h)?;
    let raw = ui.RawViewCondition()?;
    let cache = ui.CreateCacheRequest()?;
    cache.SetTreeFilter(&raw)?;
    cache.AddProperty(UIA_ClassNamePropertyId)?;
    // 不抓整棵树的名称。只检查控件类型，命中会话列表后才读列表行。
    let nodes = root.FindAllBuildCache(TreeScope_Descendants, &raw, &cache)?;
    let mut mmui = 0;
    for i in 0..nodes.Length()? {
        if nodes.GetElement(i)?.CachedClassName()?.to_string().starts_with("mmui::") { mmui += 1; }
    }
    println!("辅助功能：子控件 {} 个，微信 mmui 控件 {mmui} 个。", nodes.Length()?);
    let condition = ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("session_list"))?;
    let lists = root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache)?;
    println!("可访问的会话列表 {} 个。", lists.Length()?);
    for i in 0..lists.Length()? {
        let rows = lists.GetElement(i)?.FindAll(TreeScope_Children, &raw)?;
        let (mut count, mut readable) = (0, 0);
        for j in 0..rows.Length()? {
            let row = rows.GetElement(j)?;
            if !row.CurrentAutomationId()?.to_string().starts_with("session_item_") { continue; }
            count += 1;
            if has_summary(&row.CurrentName()?.to_string()) { readable += 1; }
        }
        println!("会话行 {count} 个，含疑似消息摘要 {readable} 个。");
    }
    Ok(())
}

unsafe fn desktop() -> Result<()> {
    let mut windows: Vec<HWND> = vec![];
    EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize))?;
    println!("匹配微信窗口 {} 个。", windows.len());
    if windows.is_empty() { return Ok(()); }
    let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    ui.SetConnectionTimeout(1000)?;
    ui.SetTransactionTimeout(1500)?;
    for h in windows {
        if client(h) {
            if let Err(e) = inspect(&ui, h) { println!("窗口检测未完成：{:08X}", e.code().0); }
        }
    }
    Ok(())
}

fn main() {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() { println!("COM 初始化失败"); return; }
        let count_only = std::env::args_os().any(|arg| arg == "--counts-only");
        if !count_only {
            if let Err(e) = desktop() { println!("辅助功能检测失败：{:08X}", e.code().0); }
        }
        if let Err(e) = notifications(count_only) { println!("系统通知检测失败：{:08X}", e.code().0); }
        CoUninitialize();
    }
}

#[test]
fn detects_only_possible_previews() {
    assert!(!wechat("微信输入法") && wechat("Weixin"));
    assert!(!has_summary("会话\n[2条]\n昨天\n消息免打扰\n已置顶"));
    assert!(!has_summary("会话\n你收到了一条消息\n18:30"));
    assert!(has_summary("会话\n[1条] 测试内容\n18:30"));
}
