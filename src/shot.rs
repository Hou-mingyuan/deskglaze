//! 离屏自检（cargo build --features shot，然后 deskglaze --shot 场景…）：
//! 完整走一遍真实的界面代码，但所有窗口都不显示，结果存为图片并统计耗时、内存和 CPU。
//! 用 APPDATA 环境变量指向临时目录，不碰主人的配置。
use crate::*;
use std::time::{Duration, Instant};

/// 真正显示窗口（只在验证系统合成效果时短暂打开）
pub static SHOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 记录悬停相关事件的先后
pub fn trace(e: &Ev) {
    if !SHOW.load(std::sync::atomic::Ordering::Relaxed) { return; }
    if matches!(e, Ev::Move(..) | Ev::Leave(_) | Ev::Timer(app::T_HOVER | app::T_LEAVE) | Ev::FullScreen) { config::log(&format!("{:?} {e:?}", START.elapsed())); }
}
static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

fn pump(ms: u64) -> (Duration, Duration) {
    let end = Instant::now() + Duration::from_millis(ms);
    let (mut worst, mut sum) = (Duration::ZERO, Duration::ZERO);
    while Instant::now() < end {
        let mut m = MSG::default();
        let t = Instant::now();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
        }
        APP.with(|a| if let Some(a) = a.borrow_mut().as_mut() { if a.animating() { a.tick(); } });
        let t = t.elapsed();
        worst = worst.max(t);
        sum += t;
        // 空闲时像正式版一样阻塞，测出的 CPU 才有意义
        unsafe { MsgWaitForMultipleObjects(None, false, 10.min(end.saturating_duration_since(Instant::now()).as_millis() as u32), QS_ALLINPUT); }
    }
    (worst, sum)
}

fn cpu() -> Duration {
    use windows::Win32::System::Threading::*;
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u); }
    let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    Duration::from_nanos((n(&t[2]) + n(&t[3])) * 100)
}

fn with(f: impl FnOnce(&mut app::App)) { APP.with(|a| if let Some(a) = a.borrow_mut().as_mut() { f(a) }) }

pub fn run() {
    let out = config::dir();
    let say = |s: String| { config::log(&s); };
    pump(1500);
    let save = |n: &str| with(|a| {
        a.tick();
        a.draw_bar();
        a.bar.surf.save(&out.join(format!("{n}-bar.bmp")));
        a.dock.surf.save(&out.join(format!("{n}-dock.bmp")));
        if let Some(i) = &a.island { i.surf.save(&out.join(format!("{n}-island.bmp"))); }
        if let Some(p) = &a.prefs { p.surf.save(&out.join(format!("{n}-set.bmp"))); }
        if let Some(p) = &a.pop { p.surf.save(&out.join(format!("{n}-pop.bmp"))); }
    });
    for s in std::env::args().skip(2) {
        let (k, v) = s.split_once(':').unwrap_or((&s, ""));
        match k {
            // 应用列表：打开耗时、图标到达期间界面线程最长卡顿
            "apps" => for n in 1..=2 {
                let t = Instant::now();
                with(|a| a.open_by_code(3));
                let open = t.elapsed();
                let (worst, sum) = pump(3500);
                save(&format!("apps{n}"));
                let t = Instant::now();
                with(|a| a.close_pop());
                say(format!("应用列表第 {n} 次: 打开 {open:?} 最长卡顿 {worst:?} 界面线程合计 {sum:?} 关闭 {:?}", t.elapsed()));
                pump(300);
            },
            // 点击后鼠标仍停在图标上：预览应能再次弹出（用中键「无」动作，不影响主人的窗口）
            "again" => {
                let mut p = None;
                with(|a| { a.cfg.middle = 2; if let Some(i) = a.dock.items.iter().position(|i| !i.wins.is_empty()) { p = Some((a.dock.center(i), a.dock.surf.h as f32 / a.scale - 24.0, a.scale, a.dock.surf.hwnd.0 as isize)); } });
                let Some((x, y, s, h)) = p else { continue };
                let at = |d: i32| ((x * s) as i32 + d, (y * s) as i32);
                for d in 0..3 { let p = at(d); emit(Ev::Move(h, p.0, p.1)); pump(30); }
                let p = at(0);
                emit(Ev::Down(h, 2, p.0, p.1));
                emit(Ev::Up(h, 2, p.0, p.1));
                for d in 0..40 { let p = at(d % 3); emit(Ev::Move(h, p.0, p.1)); pump(30); }
                with(|a| { say(format!("点击后继续悬停: {:?}", a.pop.as_ref().map(|p| p.kind.id()))); a.close_pop(); });
            }
            "isle" => { with(|a| if let Some(i) = &mut a.island { i.open = v == "1"; a.island_update(); }); pump(700); }
            "vol" => { with(|a| a.island_flash(island::Flash::Volume(0.62, false))); pump(500); }
            "fake" => { media::fake(v == "1"); pump(700); }
            "media" => { pump(1500); say(format!("正在播放: {:?}", media::get(|n| (n.name(), n.playing, n.position(), n.dur, n.cover.is_some(), n.lyric().0.map(String::from))))); }
            "page" => { with(|a| a.run(popup::Act::PlugPage(v.into()))); pump(200); }
            "zoom" => { with(|a| a.in_prefs(|a| a.run(popup::Act::Win(2)))); pump(200); }
            // 真实上屏约 1.5 秒，截取设置窗口与 Dock 所在区域，核对系统合成效果
            "live" => {
                SHOW.store(true, std::sync::atomic::Ordering::Relaxed);
                with(|a| { a.open_prefs(); a.dock.surf.show(true); if let Some(p) = &a.prefs { p.surf.show(true); } });
                pump(1500);
                with(|a| {
                    a.dock.surf.save_screen(&out.join("live.dock.bmp"));
                    if let Some(p) = &a.prefs { p.surf.save_screen(&out.join("live.set.bmp")); }
                    a.prefs = None;
                    a.dock.surf.show(false);
                });
                SHOW.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            // 顶栏变色：over:2,FFFFFF
            "over" => with(|a| { let (k, c) = v.split_once(',').unwrap_or((v, "0")); a.bar.over = Some((k.parse().unwrap_or(1), u32::from_str_radix(c, 16).unwrap_or(0))); }),
            "point" => { with(|a| { let x: f32 = v.parse().unwrap_or(0.0); a.dock.mouse = Some((a.dock.surf.w as f32 / a.scale * x, a.dock.surf.h as f32 / a.scale - 24.0)); a.dock.dirty = true; }); pump(600); }
            // 完整走一遍设置窗口的点击、输入、最小化、还原、关闭
            "drive" => {
                let click = |f: &dyn Fn(&popup::Act) -> bool| {
                    let mut p = None;
                    with(|a| if let Some(w) = &a.prefs { if let Some(r) = w.find(f) { p = Some((w.surf.hwnd.0 as isize, ((r.x + r.w / 2.0) * a.scale) as i32, ((r.y + r.h / 2.0) * a.scale) as i32)); } });
                    let Some((h, x, y)) = p else { return false };
                    emit(Ev::Move(h, x, y)); emit(Ev::Down(h, 0, x, y)); emit(Ev::Up(h, 0, x, y)); pump(120);
                    true
                };
                let state = || { let mut s = String::new(); with(|a| s = format!("窗口={:?} Dock图标={}", a.prefs.as_ref().map(|p| (p.min, p.zoom, p.tab, p.page.clone())), a.dock.items.iter().any(|i| i.k == dock::K::Prefs))); s };
                with(|a| a.open_prefs());
                say(format!("打开: {}", state()));
                click(&|a| matches!(a, popup::Act::Tab(5)));
                say(format!("点插件页={} {}", click(&|a| matches!(a, popup::Act::PlugPage(p) if p == "links")), state()));
                say(format!("点输入框={}", click(&|a| matches!(a, popup::Act::PlugFocus(_)))));
                let mut h = 0;
                with(|a| h = a.prefs.as_ref().map(|p| p.surf.hwnd.0 as isize).unwrap_or(0));
                for _ in 0..12 { emit(Ev::Key(h, 8)); }
                for c in "测试ab".encode_utf16() { emit(Ev::Char(h, c)); }
                emit(Ev::Key(h, 13));
                with(|a| say(format!("保存的设置: {:?}", a.cfg.sets)));
                click(&|a| matches!(a, popup::Act::Win(1)));
                say(format!("最小化: {}", state()));
                with(|a| a.prefs_click());
                say(format!("还原: {}", state()));
                click(&|a| matches!(a, popup::Act::Win(2)));
                say(format!("拉高: {}", state()));
                emit(Ev::Blur(h));
                say(format!("点别处: {}", state()));
                click(&|a| matches!(a, popup::Act::Win(0)));
                say(format!("关闭: {}", state()));
            }
            "tray" => for i in tray::ICONS.lock().unwrap().iter() { say(format!("托盘 {} 隐藏={} 始终显示={} 有图={}", i.exe.rsplit('\\').next().unwrap_or(""), i.hidden, i.promoted, i.px.is_some())); },
            "wait" => { pump(v.parse().unwrap_or(1000)); }
            "save" => save(v),
            "open" => { with(|a| a.open_by_code(v.parse().unwrap_or(4))); pump(400); }
            "tab" => { with(|a| a.in_prefs(|a| a.setting(popup::Act::Tab(v.parse().unwrap_or(0))))); pump(200); }
            "scroll" => { with(|a| if a.prefs.is_some() { a.in_prefs(|a| a.pop_wheel(-v.parse::<i32>().unwrap_or(0))) } else { a.pop_wheel(-v.parse::<i32>().unwrap_or(0)) }); }
            "preset" => { with(|a| a.setting(popup::Act::Preset(v.parse().unwrap_or(0)))); pump(300); }
            "flip" => { with(|a| a.flip(v)); pump(300); }
            // 鼠标停在第 n 个运行中的应用上，检查预览
            "hover" => {
                let mut p = None;
                with(|a| if let Some(i) = a.dock.items.iter().position(|i| !i.wins.is_empty()) { p = Some((a.dock.center(i), a.dock.surf.h as f32 / a.scale - 24.0, a.scale, a.dock.surf.hwnd.0 as isize)); });
                let Some((x, y, s, h)) = p else { say("没有运行中的应用".into()); continue };
                for d in 0..6 { emit(Ev::Move(h, ((x + d as f32) * s) as i32, (y * s) as i32)); pump(30); }
                pump(900);
                with(|a| say(format!("悬停后弹出: {:?}", a.pop.as_ref().map(|p| p.kind.id()))));
                save("hover");
            }
            // 真机验证窗口缩略图：预览标题以 v 开头的窗口，短暂显示并截取面板所在的那一小块屏幕
            "thumb" => {
                let mut ok = false;
                with(|a| if let Some(k) = a.wins.iter().find(|w| w.title.starts_with(v)).map(|w| w.key.clone()) {
                    if let Some(i) = a.dock.items.iter().position(|i| i.key == k) {
                        let at = a.above(i);
                        SHOW.store(true, std::sync::atomic::Ordering::Relaxed);
                        a.open(popup::Kind::Preview(k), at);
                        ok = true;
                    }
                });
                if !ok { say(format!("没找到窗口 {v}")); continue; }
                pump(900);
                with(|a| if let Some(p) = &a.pop { p.surf.save_screen(&out.join("thumb.bmp")); });
                with(|a| a.close_pop());
                SHOW.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            // 真实鼠标悬停：等主人停手 5 秒后借用光标约 2 秒，随后放回原位
            "real" => {
                use windows::Win32::UI::Input::KeyboardAndMouse::*;
                use windows::Win32::System::SystemInformation::GetTickCount;
                let idle = || { let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 }; unsafe { let _ = GetLastInputInfo(&mut l); GetTickCount().wrapping_sub(l.dwTime) } };
                let t = Instant::now();
                while idle() < 5000 && t.elapsed().as_secs() < 40 { pump(200); }
                if idle() < 5000 { say("主人正在使用电脑，放弃".into()); continue; }
                SHOW.store(true, std::sync::atomic::Ordering::Relaxed);
                let mut p = None;
                with(|a| {
                    a.dock.surf.show(true);
                    if let Some(i) = a.dock.items.iter().position(|i| !i.wins.is_empty()) { p = Some((a.dock.surf.x + (a.dock.center(i) * a.scale) as i32, a.dock.surf.y + a.dock.surf.h - (22.0 * a.scale) as i32)); }
                });
                let Some((x, y)) = p else { continue };
                let mut old = POINT::default();
                unsafe { let _ = GetCursorPos(&mut old); }
                for d in 0..8 { unsafe { let _ = SetCursorPos(x, y - 60 + d * 8); } pump(25); }
                pump(1300);
                with(|a| say(format!("真实悬停后弹出: {:?} mouse={:?}", a.pop.as_ref().map(|p| p.kind.id()), a.dock.mouse)));
                unsafe { let _ = SetCursorPos(old.x, old.y); }
                pump(700);
                with(|a| { say(format!("移开后: {:?}", a.pop.as_ref().map(|p| p.kind.id()))); a.close_pop(); a.dock.surf.show(false); });
                SHOW.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            "idle" => {
                let ms: u64 = v.parse().unwrap_or(15000);
                let c = cpu();
                pump(ms);
                let c = cpu() - c;
                say(format!("空闲 {ms} ms 用 CPU {c:?}（单核 {:.2}%），私有内存 {:.1} MB", c.as_secs_f64() * 100_000.0 / ms as f64, private() as f64 / 1048576.0));
            }
            _ => say(format!("未知场景 {s}")),
        }
    }
}

fn private() -> usize {
    use windows::Win32::System::ProcessStatus::*;
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe { let _ = GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut m as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32); }
    m.PrivateUsage
}
