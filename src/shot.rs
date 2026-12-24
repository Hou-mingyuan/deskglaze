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
        if let Some(p) = &a.sub { p.surf.save(&out.join(format!("{n}-sub.bmp"))); }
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
            // 灵动岛的各种活动：act:timer|watch|jobs|shelf|mic|msg|all
            "wall" => {
                let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
                if let Some(px) = wall::picture(w, h) { let _ = std::fs::write(out.join("wall.raw"), [&w.to_le_bytes()[..], &h.to_le_bytes()[..], &px].concat()); }
            }
            // 上次 cut 以来被裁掉的文字
            "cut" => { let v: Vec<String> = std::mem::take(&mut *gfx::CUT.lock().unwrap()).into_iter().collect(); say(format!("被裁 {}: {v:?}", v.len()).chars().take(900).collect()); }
            // 面板里每个应用的图标状态
            "icons" => with(|a| {
                let all = app::APPS.lock().unwrap();
                let (mut n, mut miss) = ([0; 3], vec![]);
                for i in all.iter().filter(|i| i.tier == 0) { match a.icons.app(&a.g, &i.target) { app::AppIcon::Ready(_) => n[0] += 1, app::AppIcon::Wait => n[1] += 1, app::AppIcon::Missing => { n[2] += 1; miss.push(i.name.clone()); } } }
                say(format!("应用图标: 有 {} 等待 {} 无 {} {miss:?}", n[0], n[1], n[2]));
            }),
            // 上屏约 1 秒：捕获里应该看不到我们自己（只比较像素差，不保存画面）
            "self" => {
                let peek = || { let mut v = vec![]; with(|a| v = a.dock.surf.peek()); v };
                let diff = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12)).count() * 100 / (a.len() / 4).max(1);
                let a0 = peek();
                pump(300);
                let a1 = peek();
                SHOW.store(true, std::sync::atomic::Ordering::Relaxed);
                with(|a| { a.dock.surf.show(false); a.dock.surf.show(true); });
                pump(900);
                let b = peek();
                with(|a| a.dock.surf.show(false));
                SHOW.store(false, std::sync::atomic::Ordering::Relaxed);
                say(format!("真玻璃={} 自然变化 {}% 显示 Dock 后截图变化 {}%", lens::on(), diff(&a0, &a1), diff(&a1, &b)));
            }
            "state" => with(|a| say(format!("面板={:?} 子菜单={} 设置={:?} 样式={} 可撤销={}", a.pop.as_ref().map(|p| p.kind.id()), a.sub.is_some(), a.prefs.as_ref().map(|p| p.tab), a.cfg.apps_view, a.undo.is_some()))),
            "goto" => { with(|a| a.run(popup::Act::Goto(v.parse().unwrap_or(0)))); pump(300); }
            "view" => { with(|a| a.run(popup::Act::AppsView(v.parse().unwrap_or(0)))); pump(300); }
            // 真实点击子菜单里的「分栏」
            "pickview" => {
                let mut p = None;
                with(|a| if let Some(w) = &a.sub { if let Some(r) = w.find(&|a| matches!(a, popup::Act::AppsView(4))) { p = Some((w.surf.hwnd.0 as isize, ((r.x + r.w / 2.0) * a.scale) as i32, ((r.y + r.h / 2.0) * a.scale) as i32)); } });
                if let Some((h, x, y)) = p { emit(Ev::Move(h, x, y)); emit(Ev::Down(h, 0, x, y)); emit(Ev::Up(h, 0, x, y)); pump(300); } else { say("没有子菜单".into()); }
            }
            "close" => with(|a| a.close_pop()),
            "sub" => { with(|a| a.run(popup::Act::AppsViews)); pump(200); }
            "act" => { with(|a| island::stage_for(a, v)); pump(700); }
            "layout" => { with(|a| a.in_prefs(|a| a.setting(popup::Act::Layout(v.parse().unwrap_or(0))))); pump(400); }
            "plug" => { with(|a| a.setting(popup::Act::Plug(v.into()))); pump(500); }
            // 玻璃实际重画频率：真实捕获屏幕，但不保存任何画面
            "lens" => {
                let n = |x: &std::sync::atomic::AtomicU32| x.load(std::sync::atomic::Ordering::Relaxed);
                pump(1500);
                let (a, b, c) = (n(&lens::SEEN), n(&lens::DREW), cpu());
                pump(5000);
                say(format!("液态玻璃: 开={} 5 秒内捕获 {} 帧, 重画 {} 次, CPU {:?}, 私有内存 {:.1} MB", lens::on(), n(&lens::SEEN) - a, n(&lens::DREW) - b, cpu() - c, private() as f64 / 1048576.0));
            }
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
                click(&|a| matches!(a, popup::Act::Tab(settings::PLUG)));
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
            // 改设置：set:apps_view=2
            "set" => { let (k, v) = v.split_once('=').unwrap_or((v, "1")); with(|a| { let old = a.cfg.clone(); if let Some(x) = a.cfg.pick(k) { *x.0 = v.parse().unwrap_or(0); } if let Some(x) = a.cfg.num(k) { *x.0 = v.parse().unwrap_or(0.0); } if let Some(x) = a.cfg.flag(k) { *x = v == "1"; } a.apply(&old); }); pump(200); }
            // 激活面板后键盘焦点应在面板上，输入应进入搜索框
            "type" => {
                let mut h = 0;
                with(|a| h = a.pop.as_ref().map(|p| p.surf.hwnd.0 as isize).unwrap_or(0));
                unsafe { SendMessageW(HWND(h as _), WM_ACTIVATE, Some(WPARAM(1)), Some(LPARAM(0))); say(format!("键盘焦点在面板上: {}", GetFocus().0 as isize == h)); }
                for c in v.encode_utf16() { unsafe { SendMessageW(HWND(h as _), WM_CHAR, Some(WPARAM(c as usize)), Some(LPARAM(0))); } }
                pump(200);
                with(|a| { let q = a.pop.as_ref().map(|p| p.query.clone()).unwrap_or_default(); say(format!("搜索 {q:?} → {:?}", a.apps_first(&q))); });
            }
            // 在第一个应用上点右键：菜单打开，面板仍在
            "rclick" => {
                let mut p = None;
                with(|a| if let Some(w) = &a.pop { if let Some(r) = w.find(&|a| matches!(a, popup::Act::App(_) | popup::Act::NoteOpen(..) | popup::Act::NoteGroup(_))) { p = Some((w.surf.hwnd.0 as isize, ((r.x + r.w / 2.0) * a.scale) as i32, ((r.y + r.h / 2.0) * a.scale) as i32)); } });
                let Some((h, x, y)) = p else { say("没有可点的项目".into()); continue };
                emit(Ev::Move(h, x, y)); emit(Ev::Down(h, 1, x, y)); emit(Ev::Up(h, 1, x, y));
                pump(200);
                with(|a| {
                    say(format!("右键后: 面板={:?} 菜单={}", a.pop.as_ref().map(|p| p.kind.id()), a.sub.is_some()));
                    if let Some(p) = &a.sub { p.surf.save(&out.join("sub.bmp")); }
                });
                emit(Ev::Down(h, 0, 30, 30)); emit(Ev::Up(h, 0, 30, 30));
                with(|a| say(format!("点面板别处: 面板={:?} 菜单={}", a.pop.as_ref().map(|p| p.kind.id()), a.sub.is_some())));
            }
            // 动画自检，只作用于标题为 DeskGlazeProbe 的测试窗口：fx:min fx:restore fx:drag fx:close
            "fx" => {
                let Ok(h) = (unsafe { FindWindowW(None, windows::core::w!("DeskGlazeProbe")) }) else { say("没有测试窗口".into()); continue };
                let id = h.0 as isize;
                let s = crate::fx::Spot { x: 1280.0, y: 1500.0, w: 80.0 };
                let v = if let Some(x) = v.strip_suffix('!') { crate::fx::probe::EVERY.store(4, std::sync::atomic::Ordering::Relaxed); x } else { crate::fx::probe::EVERY.store(0, std::sync::atomic::Ordering::Relaxed); v };
                *crate::fx::probe::NAME.lock().unwrap() = v.into();
                crate::fx::probe::TIMES.lock().unwrap().clear();
                let t0 = Instant::now();
                let test = windows::core::w!("DeskGlaze.Test");
                if v == "drag" { unsafe { let _ = SetPropW(h, test, Some(HANDLE(1 as _))); } }
                let _ = crate::fx::send(match v { "min" => crate::fx::Cmd::Min(id, s), "restore" => crate::fx::Cmd::Restore(id, s), "open" => crate::fx::Cmd::Open(id, s), "drag" => crate::fx::Cmd::Drag(id), _ => crate::fx::Cmd::Close(id, s) });
                if v == "drag" {
                    // 左右快速拖动，再停下
                    pump(120);
                    let mut r = RECT::default();
                    unsafe { let _ = GetWindowRect(h, &mut r); }
                    for i in 0..60 {
                        let x = (i as f32 / 60.0 * std::f32::consts::TAU).sin() * 400.0;
                        unsafe { let _ = SetWindowPos(h, None, r.left + x as i32, r.top + (x / 8.0) as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
                        pump(16);
                    }
                    unsafe { let _ = RemovePropW(h, test); }
                }
                pump(1100);
                let t = crate::fx::probe::TIMES.lock().unwrap().clone();
                if let (Some(a), Some(b)) = (t.first(), t.last()) {
                    let gaps: Vec<f32> = t.windows(2).map(|w| (w[1] - w[0]).as_secs_f32() * 1000.0).collect();
                    say(format!("{v}: 首帧 {:.0}ms, {} 帧 {:.0}ms, 平均间隔 {:.1}ms, 最长 {:.1}ms", (*a - t0).as_secs_f32() * 1000.0, t.len(), (*b - *a).as_secs_f32() * 1000.0, gaps.iter().sum::<f32>() / gaps.len().max(1) as f32, gaps.iter().fold(0.0f32, |a, b| a.max(*b))));
                }
                unsafe { say(format!("{v} 后: 存在={} 最小化={} 仍透明={}", IsWindow(Some(h)).as_bool(), IsIconic(h).as_bool(), !GetPropW(h, windows::core::w!("DeskGlaze.Fade")).0.is_null())); }
            }
            // 只清除标题为 DeskGlazeProbe 的测试通知
            "clear" => {
                notify::send(notify::Cmd::Sync);
                pump(800);
                let n = |t: &str| notify::LIST.lock().unwrap().iter().filter(|n| n.title == t).map(|n| n.id).collect::<Vec<_>>();
                let (ids, all) = (n("DeskGlazeProbe"), notify::LIST.lock().unwrap().len());
                notify::send(notify::Cmd::RemoveMany(ids.clone()));
                pump(800);
                say(format!("清除测试通知: 找到 {}，清除后剩 {}；总数 {all} → {}", ids.len(), n("DeskGlazeProbe").len(), notify::LIST.lock().unwrap().len()));
            }
            // 只统计数量，不输出内容
            "count" => { pump(800); say(format!("通知权限={} 数量={}", notify::allowed(), notify::LIST.lock().unwrap().len())); }
            // 用编造的通知检查界面，不碰真实通知
            "notes" => {
                let t = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 11_644_473_600) * 10_000_000;
                let n = |id, app: &str, aumid: &str, title: &str, body: &str, m: i64| notify::Note { id, app: app.into(), aumid: aumid.into(), title: title.into(), body: body.into(), time: t - m * 600_000_000 };
                with(|a| a.open_notes());
                pump(400);
                *notify::LIST.lock().unwrap() = vec![
                    n(1, "示例聊天", "Chrome", "小明", "晚上一起吃饭吗？我订了七点的位置，地址稍后发你", 0), n(2, "示例聊天", "Chrome", "小红", "好的", 3), n(3, "示例聊天", "Chrome", "项目群", "[图片]", 9),
                    n(4, "示例邮件", "Microsoft.Office.WINWORD.EXE.15", "本周周报", "各位好，附件是本周的工作进展，请在周五下班前补充各自负责的部分。如有问题随时联系，谢谢大家的配合与支持，辛苦了！", 42),
                    n(5, "旧程序", "", "下载完成", "", 130),
                ];
                with(|a| { a.wraps.borrow_mut().clear(); if v == "open" { a.run(popup::Act::NoteGroup("Chrome".into())); } a.draw_pop(); });
                pump(500);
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
