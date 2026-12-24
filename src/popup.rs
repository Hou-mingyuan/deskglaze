//! 弹出面板：菜单、控制中心、日历与通知、应用列表、托盘溢出、窗口预览、设置、通知横幅。
//! 立即模式：每次绘制时登记可点击区域，点击后执行对应 Act。
use crate::app::*;
use crate::bar::{clean, shown, vol_glyph, wifi_glyph, Hit, WEEK};
use crate::config::Pin;
use crate::dock::K;
use crate::gfx::*;
use crate::jump::Jump;
use crate::notify::Note;
use crate::tasks;
use crate::*;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Dwm::*;

pub const M: f32 = 12.0;

pub fn slider(g: &Gfx, hits: &mut Vec<(R, Act)>, x: f32, y: f32, w: f32, v: f32, icon: u32, a: Act) {
    // 细轨道 + 胶囊滑块；icon 为 0 时不画左侧图标
    let lead = if icon == 0 { 0.0 } else { 28.0 };
    if icon != 0 { g.glyph(icon, R::new(x, y, 22.0, 26.0), 14.0, g.fg()); }
    let r = R::new(x + lead, y, w - lead, 26.0);
    let k = (r.w - 26.0) * v.clamp(0.0, 1.0);
    let t = R::new(r.x, y + 10.5, r.w, 5.0);
    g.fill(t, 2.5, g.track());
    g.fill(R::new(t.x, t.y, k + 13.0, 5.0), 2.5, g.accent);
    g.knob(R::new(r.x + k + 1.0, y + 5.0, 24.0, 16.0));
    hits.push((r, a));
}

#[derive(Clone, Debug)]
pub enum Act {
    None, Launch(String, String), Keys(Vec<VIRTUAL_KEY>), Activate(isize), CloseWin(isize), CloseAll(Vec<isize>), Min(isize), Zoom(isize), MinAll(Vec<isize>),
    Pin(String), Unpin(String), Cmd(isize, u32), Sub(isize, isize, i32), Confirm(String, Box<Act>), Lock, Sleep, Shut(&'static str), Settings, Quit,
    EmptyBin, Vol, Mute, Bright, Wifi, Bt, Dark, Output(String), Media(u8), NoteOpen(u32, String), NoteDel(u32), NoteClear, NoteAsk, Month(i32),
    App(String), PinApp(String, String), Toggle(&'static str), Slide(&'static str), Tray(isize, u32),
    Tab(usize), Pick(&'static str, u8), Accent(u32), Preset(usize), ClockFmt(&'static str), AppsKey(&'static str), Place(u8, usize), Shift(u8, i32),
    Plug(String), PlugRun(String), PlugReload, PlugDir, PickIcon(String), ClearIcon(String), Reload,
    /// 设置窗口：0 关闭 1 最小化 2 拉高
    Win(u8), WinMove,
    PlugPage(String), PlugSet(String, String), PlugSlide(String), PlugFocus(String), PlugReset,
}

#[derive(Clone, Debug)]
pub struct Mi { text: String, hint: String, act: Act, check: bool, on: bool, kind: u8 }
pub fn mi(t: &str, a: Act) -> Mi { Mi { text: t.into(), hint: String::new(), act: a, check: false, on: true, kind: 0 } }
fn sep() -> Mi { Mi { kind: 1, ..mi("", Act::None) } }
fn head(t: &str) -> Mi { Mi { kind: 2, on: false, ..mi(t, Act::None) } }
impl Mi {
    fn hint(mut self, h: &str) -> Mi { self.hint = h.into(); self }
    fn check(mut self, c: bool) -> Mi { self.check = c; self }
}

#[derive(Clone, Debug)]
pub enum Kind { Menu(Vec<Mi>), Control, Tray, Clock, Apps, Settings, Preview(String), Toast(Note) }
impl Kind {
    pub fn id(&self) -> u32 {
        match self { Kind::Menu(_) => 1, Kind::Control => 2, Kind::Tray => 3, Kind::Clock => 4, Kind::Apps => 5, Kind::Settings => 6, Kind::Preview(_) => 7, Kind::Toast(_) => 8 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At { Below(f32), BelowRight(f32), Above(f32, f32), Center, /** 通知位置：0 右上 1 中上 2 左上 3 右下 */ Corner(u8), /** 左上角 */ Free(f32, f32) }

pub struct Popup {
    pub kind: Kind,
    pub surf: Surface,
    pub at: At,
    hits: Vec<(R, Act)>,
    pub mouse: (f32, f32),
    pub scroll: f32,
    pub tab: usize,
    max: f32,
    query: String,
    month: i32,
    drag: Option<(R, Act)>,
    thumbs: Vec<isize>,
    sel: usize,
    /// 以下只有设置窗口使用：插件子页面、正在输入的键、最小化、拉高、拖动起点、拉高前的位置
    pub page: Option<String>,
    pub focus: Option<String>,
    pub min: bool,
    pub zoom: bool,
    grab: (i32, i32),
    pub back: At,
}
impl Drop for Popup {
    fn drop(&mut self) { for t in self.thumbs.drain(..) { unsafe { let _ = DwmUnregisterThumbnail(t); } } }
}
impl Popup {
    pub fn new(kind: Kind, surf: Surface, at: At) -> Popup {
        Popup { kind, surf, at, hits: vec![], mouse: (-1.0, -1.0), scroll: 0.0, tab: 0, max: 0.0, query: String::new(), month: 0, drag: None, thumbs: vec![], sel: 0, page: None, focus: None, min: false, zoom: false, grab: (0, 0), back: at }
    }
    #[cfg(feature = "shot")]
    pub fn find(&self, f: &dyn Fn(&Act) -> bool) -> Option<R> { self.hits.iter().find(|h| f(&h.1)).map(|h| h.0) }
    pub fn under_cursor(&self) -> bool {
        let mut p = POINT::default();
        unsafe { let _ = GetCursorPos(&mut p); }
        let s = &self.surf;
        // 向下多留一点，允许从预览移回 Dock
        p.x >= s.x && p.x < s.x + s.w && p.y >= s.y && p.y < s.y + s.h + 12
    }
    fn hit(&self) -> Option<usize> { self.hits.iter().rposition(|h| h.0.has(self.mouse.0, self.mouse.1)) }
}

pub fn edit_menu() -> Vec<Mi> {
    let c = |t: &str, k: VIRTUAL_KEY, h: &str| mi(t, Act::Keys(vec![VK_CONTROL, k])).hint(h);
    vec![
        c("撤销", VK_Z, "Ctrl+Z"), c("重做", VK_Y, "Ctrl+Y"), sep(), c("剪切", VK_X, "Ctrl+X"), c("拷贝", VK_C, "Ctrl+C"), c("粘贴", VK_V, "Ctrl+V"),
        c("全选", VK_A, "Ctrl+A"), sep(), c("查找", VK_F, "Ctrl+F"), mi("剪贴板历史", Act::Keys(vec![VK_LWIN, VK_V])).hint("Win+V"),
        mi("表情与符号", Act::Keys(vec![VK_LWIN, VK_OEM_PERIOD])).hint("Win+."),
    ]
}

fn l(t: &str) -> Act { Act::Launch(t.into(), String::new()) }
fn shorten(s: &str, n: usize) -> String { if s.chars().count() > n { s.chars().take(n - 1).chain(['…']).collect() } else { s.into() } }

impl App {
    pub fn system_menu(&self) -> Vec<Mi> {
        vec![
            mi("关于本机", l("ms-settings:about")), sep(), mi("系统设置…", l("ms-settings:")), mi("应用商店…", l("ms-windows-store:")), mi("Dock 与顶栏设置…", Act::Settings), sep(),
            mi("任务管理器", l("taskmgr.exe")).hint("Ctrl+Shift+Esc"), mi("运行…", Act::Keys(vec![VK_LWIN, VK_R])).hint("Win+R"), mi("终端", l("wt.exe")), sep(),
            mi("睡眠", Act::Sleep), mi("重新启动…", Act::Confirm("确定要重新启动吗？".into(), Box::new(Act::Shut("/r")))), mi("关机…", Act::Confirm("确定要关机吗？".into(), Box::new(Act::Shut("/s")))), sep(),
            mi("锁定屏幕", Act::Lock).hint("Win+L"), mi("注销…", Act::Confirm("确定要注销吗？".into(), Box::new(Act::Shut("/l")))), sep(),
            mi("退出并恢复系统任务栏", Act::Quit),
        ]
    }
    pub fn app_menu(&self) -> Vec<Mi> {
        let Some(w) = self.active() else { return vec![mi("打开资源管理器", l("explorer.exe")), mi("显示设置", l("ms-settings:display")), mi("个性化", l("ms-settings:personalization"))] };
        let mine: Vec<isize> = self.wins.iter().filter(|x| x.key == w.key).map(|x| x.hwnd).collect();
        let others: Vec<isize> = self.wins.iter().filter(|x| x.key != w.key).map(|x| x.hwnd).collect();
        let n = self.name_of(w);
        let mut v = vec![mi("新建窗口", l(&self.launch_target(w)))];
        if !w.exe.is_empty() && !w.aumid.contains('!') { v.push(mi("在资源管理器中显示", Act::Launch("explorer.exe".into(), format!("/select,\"{}\"", w.exe)))); }
        v.extend([sep(), mi(&format!("隐藏 {}", shorten(&n, 20)), Act::MinAll(mine.clone())), mi("隐藏其他", Act::MinAll(others)), sep(), mi(&format!("退出 {}", shorten(&n, 20)), Act::CloseAll(mine)).hint("Alt+F4")]);
        v
    }
    fn launch_target(&self, w: &tasks::Win) -> String { self.dock.items.iter().find(|i| i.key == w.key).map(|i| i.target.clone()).unwrap_or(w.exe.clone()) }

    pub fn window_menu(&self) -> Vec<Mi> {
        let f = self.fg;
        let mut v = vec![
            mi("最小化", Act::Min(f)), mi("缩放", Act::Zoom(f)), sep(), mi("移到左半屏", Act::Keys(vec![VK_LWIN, VK_LEFT])).hint("Win+←"), mi("移到右半屏", Act::Keys(vec![VK_LWIN, VK_RIGHT])).hint("Win+→"),
            mi("窗口布局…", Act::Keys(vec![VK_LWIN, VK_Z])).hint("Win+Z"), sep(), mi("任务视图", Act::Keys(vec![VK_LWIN, VK_TAB])).hint("Win+Tab"), mi("显示桌面", Act::Keys(vec![VK_LWIN, VK_D])).hint("Win+D"),
            mi("新建虚拟桌面", Act::Keys(vec![VK_LWIN, VK_CONTROL, VK_D])),
        ];
        if let Some(w) = self.active() {
            v.push(sep());
            for x in self.wins.iter().filter(|x| x.key == w.key).take(12) { v.push(mi(&shorten(&x.title, 36), Act::Activate(x.hwnd)).check(x.hwnd == f)); }
        }
        v
    }

    pub fn dock_menu(&self, i: usize) -> Vec<Mi> {
        let it = &self.dock.items[i];
        match it.k {
            K::Bin => vec![mi("打开", l("shell:RecycleBinFolder")), sep(), Mi { on: self.dock.bin_full, ..mi("清空回收站…", Act::EmptyBin) }],
            K::Apps | K::Sep | K::Prefs => self.dock_self_menu(),
            K::Plug => self.plugins.list.iter().position(|p| p.id == it.target).map(|i| self.plugin_menu(i)).unwrap_or_default(),
            K::App => {
                let mut v = vec![];
                for h in it.wins.iter().take(10) {
                    if let Some(w) = self.wins.iter().find(|w| w.hwnd == *h) { v.push(mi(&shorten(&w.title, 38), Act::Activate(*h)).check(*h == self.fg)); }
                }
                if !v.is_empty() { v.push(sep()); }
                let (exe, id) = if it.exe.is_empty() && it.target.to_lowercase().ends_with(".lnk") { tasks::resolve_link(&it.target).unwrap_or_default() }
                    else if it.exe.is_empty() && !it.target.starts_with("shell:") { (it.target.clone(), String::new()) }
                    else { (it.exe.clone(), if it.aumid.is_empty() { it.target.strip_prefix("shell:AppsFolder\\").unwrap_or("").into() } else { it.aumid.clone() }) };
                let (rec, tk) = jump::lists(&exe, &id);
                let mut push = |t: &str, js: Vec<Jump>| if !js.is_empty() {
                    v.push(head(t));
                    v.extend(js.into_iter().map(|j| mi(&shorten(&j.title, 38), Act::Launch(j.target, j.args))));
                    v.push(sep());
                };
                push("最近使用", rec);
                push("任务", tk);
                v.push(mi(if it.wins.is_empty() { "打开" } else { "新建窗口" }, l(&it.target)));
                v.push(if it.pinned { mi("从 Dock 移除", Act::Unpin(it.key.clone())) } else { mi("在 Dock 中保留", Act::Pin(it.key.clone())) });
                if it.pinned {
                    v.push(mi("更换图标…", Act::PickIcon(it.key.clone())));
                    if !it.icon.is_empty() { v.push(mi("恢复默认图标", Act::ClearIcon(it.key.clone()))); }
                }
                if !exe.is_empty() && !id.contains('!') { v.push(mi("在资源管理器中显示", Act::Launch("explorer.exe".into(), format!("/select,\"{exe}\"")))); }
                if !it.wins.is_empty() { v.extend([sep(), mi("隐藏", Act::MinAll(it.wins.clone())), mi("退出", Act::CloseAll(it.wins.clone()))]); }
                v
            }
        }
    }

    /// Dock 自身（空白处、应用程序按钮）的右键菜单
    pub fn dock_self_menu(&self) -> Vec<Mi> {
        vec![
            mi("放大图标", Act::Toggle("magnify")).check(self.cfg.magnify), mi("自动隐藏", Act::Toggle("autohide")).check(self.cfg.autohide),
            mi("显示顶栏", Act::Toggle("bar")).check(self.cfg.bar), sep(), mi("Dock 与顶栏设置…", Act::Settings), sep(), mi("退出并恢复系统任务栏", Act::Quit),
        ]
    }
    pub fn plugin_menu(&self, i: usize) -> Vec<Mi> {
        let Some(p) = self.plugins.list.get(i) else { return vec![] };
        let mut v = vec![head(&p.name)];
        if !p.err.is_empty() { v.push(Mi { kind: 3, on: false, ..mi(&shorten(&p.err, 60), Act::None) }); }
        for l in p.menu() {
            let t = shorten(&l.text, 60);
            let media = [":prev", ":playpause", ":next"].iter().position(|m| *m == l.open);
            v.push(if l.sep { sep() } else if let Some(c) = media { mi(&t, Act::Media(c as u8)) } else if !l.open.is_empty() { mi(&t, Act::Launch(l.open, l.args)) } else if l.refresh { mi(&t, Act::PlugRun(p.id.clone())) } else { Mi { kind: 3, on: false, ..mi(&t, Act::None) } });
        }
        v.push(sep());
        if !p.fields.is_empty() { v.push(mi("插件设置…", Act::PlugPage(p.id.clone()))); }
        if !p.run.is_empty() { v.push(mi("立即刷新", Act::PlugRun(p.id.clone()))); }
        v.push(mi("停用此插件", Act::Plug(p.id.clone())));
        v
    }

    /// 读取传统程序菜单栏中某一项的内容
    pub fn native_popup(&self, i: usize) -> Vec<Mi> {
        let h = tasks::hw(self.fg);
        let sub = unsafe { GetSubMenu(GetMenu(h), i as i32) };
        self.read_menu(self.fg, sub, i as i32)
    }
    fn read_menu(&self, hw: isize, m: HMENU, idx: i32) -> Vec<Mi> {
        let mut v = vec![];
        if m.0.is_null() { return v; }
        unsafe {
            // 让程序先更新勾选 / 可用状态
            SendMessageTimeoutW(tasks::hw(hw), WM_INITMENUPOPUP, WPARAM(m.0 as usize), LPARAM(idx as isize), SMTO_ABORTIFHUNG, 300, None);
            for i in 0..GetMenuItemCount(Some(m)).min(40) {
                let mut b = [0u16; 160];
                let n = GetMenuStringW(m, i as u32, Some(&mut b), MF_BYPOSITION);
                let st = GetMenuState(m, i as u32, MF_BYPOSITION);
                let raw = String::from_utf16_lossy(&b[..n.max(0) as usize]);
                let sm = GetSubMenu(m, i);
                if !sm.0.is_null() {
                    v.push(mi(&clean(&raw), Act::Sub(hw, sm.0 as isize, i)).hint("›"));
                } else if st & MF_SEPARATOR.0 != 0 || raw.is_empty() {
                    if v.last().is_some_and(|l: &Mi| l.kind != 1) { v.push(sep()); }
                } else {
                    let mut x = mi(&clean(&raw), Act::Cmd(hw, GetMenuItemID(m, i))).hint(raw.split('\t').nth(1).unwrap_or("")).check(st & MF_CHECKED.0 != 0);
                    x.on = st & (MF_GRAYED.0 | MF_DISABLED.0) == 0;
                    v.push(x);
                }
            }
        }
        v
    }

    // ---------- 打开 / 关闭 ----------

    pub fn toggle(&mut self, k: Kind, at: At) {
        if let Some(p) = &self.pop {
            if p.kind.id() == k.id() && p.at == at { self.close_pop(); return; }
        }
        if self.closed_at.take().is_some_and(|(i, t)| i == k.id() && t.elapsed() < Duration::from_millis(120)) { return; }
        self.open(k, at);
    }

    pub fn open(&mut self, kind: Kind, at: At) {
        if matches!(kind, Kind::Settings) { return self.open_prefs(); }
        // 横幅与面板互不影响
        if !matches!(kind, Kind::Toast(_)) {
            if matches!(self.pop, Some(Popup { kind: Kind::Apps, .. })) { self.icons.apps_close(); }
            self.pop = None;
        }
        if matches!(&kind, Kind::Menu(v) if v.is_empty()) { return; }
        let passive = matches!(kind, Kind::Preview(_) | Kind::Toast(_));
        if matches!(kind, Kind::Apps) {
            self.icons.apps_open(self.ctl);
        }
        let Ok(surf) = Surface::new(&self.g, SURF_CLASS, !passive, self.scale) else { return };
        let h = surf.hwnd;
        // 只有应用搜索需要打字；其余面板不加载输入法，省下约 10-20 MB
        if !matches!(kind, Kind::Apps) { unsafe { let _ = windows::Win32::UI::Input::Ime::ImmAssociateContextEx(h, Default::default(), 0); } }
        let toast = matches!(kind, Kind::Toast(_));
        let p = Popup::new(kind, surf, at);
        if toast { self.toast = Some(p); self.draw_toast(); return; }
        self.pop = Some(p);
        self.draw_pop();
        if !passive && !cfg!(feature = "shot") { unsafe { let _ = SetForegroundWindow(h); } }
        self.dock.dirty = true;
    }

    pub fn close_pop(&mut self) {
        let Some(p) = self.pop.take() else { return };
        let (apps, front) = (matches!(p.kind, Kind::Apps), unsafe { GetForegroundWindow() } == p.surf.hwnd);
        // 焦点还给原来的应用
        if front && self.fg != 0 && !cfg!(feature = "shot") { unsafe { let _ = SetForegroundWindow(tasks::hw(self.fg)); } }
        drop(p);
        if apps {
            self.icons.apps_close();
            self.sync_dock();
        }
        self.dock.dirty = true;
    }

    pub fn open_by_code(&mut self, k: usize) {
        let w = (self.screen.right - self.screen.left) as f32 / self.scale;
        // 对应模块没显示时靠屏幕右侧弹出
        let rt = |r: R| At::BelowRight(if r.w > 0.0 { r.x + r.w } else { w - 8.0 });
        match k {
            1 => { self.info_async(); let a = rt(self.bar.rect(&Hit::Control)); self.toggle(Kind::Control, a) }
            2 => { let a = rt(self.bar.rect(&Hit::Clock)); self.toggle(Kind::Clock, a) }
            3 => {
                let a = match self.dock.items.iter().position(|i| i.k == K::Apps) { Some(i) => self.above(i), None => At::Above(w / 2.0, self.dock.reserve(&self.cfg) + 6.0) };
                self.toggle(Kind::Apps, a)
            }
            4 => self.toggle(Kind::Settings, At::Center),
            5 => self.toggle(Kind::Tray, At::BelowRight(w - 300.0)),
            6 => { let m = self.system_menu(); self.toggle(Kind::Menu(m), At::Below(8.0)) }
            7 | 8 => {
                let Some(i) = self.dock.items.iter().position(|i| i.k == K::App && !i.wins.is_empty()) else { return };
                let a = self.above(i);
                let kind = if k == 7 { Kind::Menu(self.dock_menu(i)) } else { Kind::Preview(self.dock.items[i].key.clone()) };
                self.toggle(kind, a);
            }
            99 => self.dump(),
            // 开发版测试钩子：锁屏时指定「前台窗口」
            _ if cfg!(debug_assertions) && k > 1000 => { self.fg = k as isize; self.draw_bar(); }
            100 => if matches!(self.pop, Some(Popup { kind: Kind::Control, .. })) { self.info_async() },
            _ => {}
        }
    }

    /// 诊断信息（--open dump），只写到本机配置目录
    fn dump(&self) {
        let s = self.scale;
        let mut o = format!("fg={} full={} net={:?} allowed={} notes={}\n", self.fg, self.full, self.bar.net, notify::allowed(), notify::LIST.lock().unwrap().len());
        for (r, h) in &self.bar.hits { o += &format!("bar {} {} {h:?}\n", ((r.x + r.w / 2.0) * s) as i32, (self.cfg.bar_total() * s / 2.0) as i32); }
        for (i, it) in self.dock.items.iter().enumerate() {
            o += &format!("dock {} {} {} wins={:?} pinned={}\n", self.dock.surf.x + (self.dock.center(i) * s) as i32, self.screen.bottom - (32.0 * s) as i32, it.name, it.wins, it.pinned);
        }
        if let Some(p) = &self.pop { for (r, a) in &p.hits { o += &format!("pop {} {} {a:?}\n", p.surf.x + ((r.x + r.w / 2.0) * s) as i32, p.surf.y + ((r.y + r.h / 2.0) * s) as i32); } }
        o += &format!("tasks {:?}\n", tray::TASKS.lock().unwrap());
        for i in tray::ICONS.lock().unwrap().iter() { o += &format!("tray {} hidden={} px={} v={}\n", i.exe, i.hidden, i.px.is_some(), i.version); }
        let _ = std::fs::write(config::dir().join("dump.txt"), o);
    }

    // ---------- 横幅 ----------

    pub fn next_toast(&mut self) {
        if self.toast.is_some() { return; }
        let n = { let mut f = notify::FRESH.lock().unwrap(); if f.is_empty() { None } else { Some(f.remove(0)) } };
        let Some(n) = n else { return };
        if !self.cfg.own_toasts || self.cfg.dnd || self.full { notify::FRESH.lock().unwrap().clear(); return; }
        self.open(Kind::Toast(n), At::Corner(self.cfg.toast_pos));
        self.timer(T_TOAST, (self.cfg.toast_secs * 1000.0) as u32);
    }
    pub fn draw_toast(&mut self) {
        let Some(mut p) = self.toast.take() else { return };
        self.render(&mut p);
        self.toast = Some(p);
    }
    pub fn draw_pop(&mut self) {
        let Some(mut p) = self.pop.take() else { return };
        self.render(&mut p);
        self.pop = Some(p);
    }

    pub fn draw_prefs(&mut self) {
        let Some(mut p) = self.prefs.take() else { return };
        self.render(&mut p);
        self.prefs = Some(p);
    }
    /// 圆角：液态玻璃更圆；设置是普通窗口
    pub fn pop_rad(&self, k: &Kind) -> f32 {
        let soft = self.g.style == crate::config::LIQUID;
        match k { Kind::Menu(_) => if soft { 13.0 } else { 9.0 }, Kind::Settings => if soft { 18.0 } else { 11.0 }, _ => if soft { 24.0 } else { 16.0 } }
    }
    /// 是否点在设置窗口的标题区
    pub fn on_title(&self, x: i32, y: i32) -> bool {
        self.pop.as_ref().filter(|p| matches!(p.kind, Kind::Settings)).is_some_and(|p| { let m = p.surf.to_logical(x, y); p.hits.iter().rfind(|h| h.0.has(m.0, m.1)).is_some_and(|h| matches!(h.1, Act::WinMove)) })
    }

    fn render(&self, p: &mut Popup) {
        if p.min { return; }
        let mut hits = vec![];
        let mut thumbs = vec![];
        self.g.dry.set(true);
        let (w, h, max) = self.content(&self.g, p, &mut hits, &mut thumbs);
        self.g.dry.set(false);
        p.max = max;
        p.scroll = p.scroll.clamp(0.0, max);
        let s = self.scale;
        let (sw, sh) = ((self.screen.right - self.screen.left) as f32 / s, (self.screen.bottom - self.screen.top) as f32 / s);
        let (fw, fh) = (w + 2.0 * M, h + 2.0 * M);
        let top = self.cfg.bar_total();
        let (x, y) = match p.at {
            At::Below(x) => (x - M, top + 4.0 - M),
            At::BelowRight(x) => (x - w - M, top + 6.0 - M),
            At::Corner(0) => (sw - w - 4.0 - M, top + 6.0 - M),
            At::Corner(1) => ((sw - fw) / 2.0, top + 6.0 - M),
            At::Corner(2) => (4.0 - M, top + 6.0 - M),
            At::Corner(_) => (sw - w - 4.0 - M, sh - if self.cfg.autohide { 0.0 } else { self.dock.reserve(&self.cfg) } - fh + M - 4.0),
            At::Above(cx, b) => (cx - fw / 2.0, sh - b - fh + M),
            // 至少留一截标题栏在屏幕内
            At::Free(x, y) => (x - M, y - M),
            At::Center => ((sw - fw) / 2.0, (sh - fh) / 2.0),
        };
        let (x, y) = if matches!(p.at, At::Free(..)) { (x.clamp(90.0 - fw, sw - 90.0), y.clamp(top - M, sh - 60.0)) } else { (x.clamp(-M + 6.0, (sw - fw + M - 6.0).max(-M + 6.0)), y.max(0.0)) };
        p.surf.place(self.screen.left + (x * s).round() as i32, self.screen.top + (y * s).round() as i32, (fw * s).round() as i32, (fh * s).round() as i32);
        let rad = self.pop_rad(&p.kind);
        let plate = R::new(M, M, w, h);
        let look = self.g.panel();
        p.surf.glass(Some(plate), rad, if look.0 == crate::config::LIQUID { self.g.blur.max(0.75) } else { 1.0 });
        hits.clear();
        thumbs.clear();
        p.surf.draw(&self.g, |g| {
            g.plate(plate, rad, look);
            self.content(g, p, &mut hits, &mut thumbs);
        });
        p.hits = hits;
        for t in p.thumbs.drain(..) { unsafe { let _ = DwmUnregisterThumbnail(t); } }
        for (src, r) in thumbs {
            unsafe {
                let Ok(t) = DwmRegisterThumbnail(p.surf.hwnd, tasks::hw(src)) else { continue };
                let sz = DwmQueryThumbnailSourceSize(t).unwrap_or_default();
                if sz.cx > 0 && sz.cy > 0 {
                    let k = (r.w / sz.cx as f32).min(r.h / sz.cy as f32);
                    let (tw, th) = (sz.cx as f32 * k, sz.cy as f32 * k);
                    let (tx, ty) = (r.x + (r.w - tw) / 2.0, r.y + (r.h - th) / 2.0);
                    let _ = DwmUpdateThumbnailProperties(t, &DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                        rcDestination: RECT { left: (tx * s) as i32, top: (ty * s) as i32, right: ((tx + tw) * s) as i32, bottom: ((ty + th) * s) as i32 },
                        opacity: 255, fVisible: true.into(), ..Default::default()
                    });
                }
                p.thumbs.push(t);
            }
        }
    }

    // ---------- 内容 ----------

    /// 返回 (宽, 高, 最大滚动)
    fn content(&self, g: &Gfx, p: &Popup, hits: &mut Vec<(R, Act)>, thumbs: &mut Vec<(isize, R)>) -> (f32, f32, f32) {
        let (mx, my) = p.mouse;
        let (fg, fg2) = (g.fg(), g.fg2());
        let white = rgba(0xFFFFFF, 1.0);
        match &p.kind {
            Kind::Menu(v) => {
                let w = v.iter().map(|i| g.width(&i.text, 13.0, false) + if i.hint.is_empty() { 0.0 } else { g.width(&i.hint, 12.0, false) + 28.0 }).fold(150.0f32, f32::max).min(420.0) + 48.0;
                let mut y = M + 5.0;
                for (k, i) in v.iter().enumerate() {
                    if i.kind == 1 {
                        g.fill(R::new(M + 12.0, y + 4.5, w - 24.0, 1.0), 0.0, g.line());
                        y += 10.0;
                        continue;
                    }
                    let r = R::new(M + 5.0, y, w - 10.0, 25.0);
                    if i.kind == 2 {
                        g.text(&i.text, R::new(r.x + 9.0, y, r.w - 18.0, 25.0), 11.5, true, Al::L, fg2);
                    } else {
                        let on = i.on && (r.has(mx, my) || p.sel == k + 1);
                        if on { g.fill(r, g.soft(6.0), g.accent); }
                        let c = if on { white } else if i.on || i.kind == 3 { fg } else { rgba(if g.dark { 0xFFFFFF } else { 0 }, 0.30) };
                        if i.check { g.glyph(0xE73E, R::new(r.x + 3.0, y, 16.0, 25.0), 11.0, c); }
                        g.text(&i.text, R::new(r.x + 21.0, y, r.w - 28.0, 25.0), 13.0, false, Al::L, c);
                        g.text(&i.hint, R::new(r.x + 21.0, y, r.w - 32.0, 25.0), 12.0, false, Al::R, if on { white } else { fg2 });
                        if i.on { hits.push((r, i.act.clone())); }
                    }
                    y += 25.0;
                }
                (w, y + 5.0 - M, 0.0)
            }
            Kind::Control => self.control(g, p, hits),
            Kind::Clock => self.clock(g, p, hits),
            Kind::Apps => self.apps(g, p, hits),
            Kind::Settings => self.settings(g, p, hits),
            Kind::Tray => {
                let ic = tray::ICONS.lock().unwrap();
                let v: Vec<_> = ic.iter().filter(|i| shown(i)).collect();
                let n = v.len().max(1);
                let cols = n.min(6);
                let hv = v.iter().enumerate().find(|(k, _)| R::new(M + 10.0 + (k % 6) as f32 * 42.0, M + 10.0 + (k / 6) as f32 * 42.0, 40.0, 40.0).has(mx, my));
                for (k, i) in v.iter().enumerate() {
                    let r = R::new(M + 10.0 + (k % 6) as f32 * 42.0, M + 10.0 + (k / 6) as f32 * 42.0, 40.0, 40.0);
                    if r.has(mx, my) { g.fill(r, 9.0, g.hover()); }
                    if let Some(Some(b)) = self.bar.tray.borrow().get(&i.rev) { g.image(b, r.inset(10.0), 1.0); }
                    hits.push((r, Act::Tray(i.hwnd, i.uid)));
                }
                let h = 20.0 + n.div_ceil(6) as f32 * 42.0;
                let tip = hv.map(|(_, i)| i.tip.lines().next().unwrap_or("").to_string()).unwrap_or(if v.is_empty() { "没有托盘图标".into() } else { "托盘图标".into() });
                let w = 18.0 + (cols.max(5)) as f32 * 42.0;
                g.text(&tip, R::new(M + 12.0, M + h - 6.0, w - 24.0, 20.0), 11.5, false, Al::C, fg2);
                (w, h + 20.0, 0.0)
            }
            Kind::Preview(key) => {
                let v: Vec<_> = self.wins.iter().filter(|w| w.key == *key).take(6).collect();
                let (cw, ch) = (208.0, 150.0);
                for (k, w) in v.iter().enumerate() {
                    let r = R::new(M + 8.0 + k as f32 * (cw + 6.0), M + 8.0, cw, ch);
                    let hv = r.has(mx, my);
                    g.fill(r, 11.0, if hv { g.hover() } else { rgba(0, 0.0) });
                    g.text(&w.title, R::new(r.x + 9.0, r.y + 3.0, cw - 38.0, 24.0), 12.0, false, Al::L, fg);
                    hits.push((r, Act::Activate(w.hwnd)));
                    let c = R::new(r.x + cw - 27.0, r.y + 5.0, 20.0, 20.0);
                    if hv {
                        g.circle(c.x + 10.0, c.y + 10.0, 9.0, if c.has(mx, my) { rgba(0xFF5F57, 1.0) } else { g.hover() });
                        g.glyph(0xE711, c, 8.0, if c.has(mx, my) { white } else { fg });
                    }
                    hits.push((c, Act::CloseWin(w.hwnd)));
                    let t = R::new(r.x + 8.0, r.y + 30.0, cw - 16.0, ch - 38.0);
                    if unsafe { IsIconic(tasks::hw(w.hwnd)) }.as_bool() {
                        g.fill(t, 7.0, g.card());
                        g.text("已最小化", t, 12.0, false, Al::C, fg2);
                    } else { thumbs.push((w.hwnd, t)); }
                }
                (10.0 + v.len().max(1) as f32 * (cw + 6.0), ch + 16.0, 0.0)
            }
            Kind::Toast(n) => {
                let r = R::new(M, M, 340.0, 74.0);
                hits.push((r, Act::NoteOpen(n.id, n.aumid.clone())));
                let q = R::new(M + 14.0, M + 17.0, 40.0, 40.0);
                let t = format!("shell:AppsFolder\\{}", n.aumid);
                match if n.aumid.is_empty() { None } else { self.icons.get(&t, &t, 0, 64) } {
                    Some(b) => g.image(&b, q, 1.0),
                    None => { g.fill(q, 10.0, g.accent); g.glyph(0xEA8F, q, 19.0, white); }
                }
                g.text(&n.app, R::new(M + 66.0, M + 9.0, 230.0, 16.0), 11.0, false, Al::L, fg2);
                g.text(&n.title, R::new(M + 66.0, M + 25.0, 258.0, 20.0), 13.0, true, Al::L, fg);
                g.text(&n.body.replace(['\n', '\r'], " "), R::new(M + 66.0, M + 44.0, 258.0, 20.0), 12.5, false, Al::L, fg);
                let c = R::new(M + 312.0, M + 6.0, 20.0, 20.0);
                if r.has(mx, my) { g.glyph(0xE711, c, 9.0, fg2); hits.push((c, Act::NoteDel(n.id))); }
                (340.0, 74.0, 0.0)
            }
        }
    }

    fn control(&self, g: &Gfx, p: &Popup, hits: &mut Vec<(R, Act)>) -> (f32, f32, f32) {
        let (mx, my) = p.mouse;
        let w = 330.0;
        let (x0, cw) = (M + 12.0, w - 24.0);
        let inf = app::INFO.lock().unwrap().clone().unwrap_or_default();
        let st = |b: Option<bool>| match b { None => "不可用", Some(true) => "已打开", Some(false) => "已关闭" };
        let mut y = M + 12.0;
        let net = match self.bar.net { sys::Net::Off => "未连接", sys::Net::Wifi => "已连接", sys::Net::Wired => "有线网络" };
        let tiles: [(&str, String, u32, bool, Act); 4] = [
            ("无线局域网", if inf.wifi == Some(true) { net.into() } else { st(inf.wifi).into() }, if inf.wifi.is_some() { 0xE701 } else { wifi_glyph(self.bar.net) }, inf.wifi == Some(true), Act::Wifi),
            ("蓝牙", st(inf.bt).into(), 0xE702, inf.bt == Some(true), Act::Bt),
            ("深色模式", if sys::dark() { "已打开" } else { "已关闭" }.into(), 0xE708, sys::dark(), Act::Dark),
            ("网络列表", net.into(), 0xE968, false, l("ms-availablenetworks:")),
        ];
        for (k, (t, s, ic, on, a)) in tiles.into_iter().enumerate() {
            let r = R::new(x0 + (k % 2) as f32 * (cw / 2.0 + 4.0), y + (k / 2) as f32 * 60.0, cw / 2.0 - 4.0, 52.0);
            g.fill(r, g.soft(14.0), g.card());
            if r.has(mx, my) { g.fill(r, g.soft(14.0), g.hover()); }
            g.circle(r.x + 26.0, r.y + 26.0, 15.0, if on { g.accent } else { g.hover() });
            g.glyph(ic, R::new(r.x + 11.0, r.y + 11.0, 30.0, 30.0), 14.0, if on { rgba(0xFFFFFF, 1.0) } else { g.fg() });
            g.text(t, R::new(r.x + 49.0, r.y + 8.0, r.w - 54.0, 18.0), 12.5, true, Al::L, g.fg());
            g.text(&s, R::new(r.x + 49.0, r.y + 26.0, r.w - 54.0, 16.0), 11.0, false, Al::L, g.fg2());
            hits.push((r, a));
        }
        y += 120.0;
        if let Some(m) = &inf.media {
            let r = R::new(x0, y, cw, 58.0);
            g.fill(r, g.soft(14.0), g.card());
            g.text(&m.title, R::new(r.x + 14.0, y + 10.0, cw - 130.0, 20.0), 13.0, true, Al::L, g.fg());
            g.text(&m.artist, R::new(r.x + 14.0, y + 30.0, cw - 130.0, 18.0), 11.5, false, Al::L, g.fg2());
            for (k, c) in [0xE892, if m.playing { 0xE769 } else { 0xE768 }, 0xE893].into_iter().enumerate() {
                let b = R::new(r.x + cw - 112.0 + k as f32 * 34.0, y + 13.0, 32.0, 32.0);
                if b.has(mx, my) { g.fill(b, 16.0, g.hover()); }
                g.glyph(c, b, 15.0, g.fg());
                hits.push((b, Act::Media(k as u8)));
            }
            y += 66.0;
        }
        if let Some(b) = inf.bright {
            let r = R::new(x0, y, cw, 62.0);
            g.fill(r, g.soft(14.0), g.card());
            g.text("显示器", R::new(r.x + 14.0, y + 6.0, 200.0, 18.0), 12.0, true, Al::L, g.fg());
            slider(g, hits, r.x + 12.0, y + 28.0, cw - 24.0, b, 0xE706, Act::Bright);
            y += 70.0;
        }
        let outs = if self.g.dry.get() || p.mouse.0 >= -1.0 { self.audio.as_ref().map(|a| a.outputs()).unwrap_or_default() } else { vec![] };
        let extra = if outs.len() > 1 { outs.len().min(6) as f32 * 26.0 + 6.0 } else { 0.0 };
        let r = R::new(x0, y, cw, 62.0 + extra);
        g.fill(r, g.soft(14.0), g.card());
        let (v, m) = self.bar.vol.unwrap_or((0.0, true));
        g.text("声音", R::new(r.x + 14.0, y + 6.0, 200.0, 18.0), 12.0, true, Al::L, g.fg());
        let mr = R::new(r.x + cw - 60.0, y + 5.0, 48.0, 19.0);
        g.text(if m { "取消静音" } else { "静音" }, mr, 11.0, false, Al::R, g.accent);
        hits.push((mr, Act::Mute));
        slider(g, hits, r.x + 12.0, y + 28.0, cw - 24.0, v, vol_glyph(self.bar.vol), Act::Vol);
        if extra > 0.0 {
            for (k, (id, n, on)) in outs.iter().take(6).enumerate() {
                let q = R::new(r.x + 8.0, y + 60.0 + k as f32 * 26.0, cw - 16.0, 25.0);
                if q.has(mx, my) { g.fill(q, 7.0, g.hover()); }
                if *on { g.glyph(0xE73E, R::new(q.x + 4.0, q.y, 16.0, 25.0), 11.0, g.accent); }
                g.text(n, R::new(q.x + 24.0, q.y, q.w - 28.0, 25.0), 12.0, false, Al::L, g.fg());
                hits.push((q, Act::Output(id.clone())));
            }
        }
        y += 70.0 + extra;
        let bs: [(u32, &str, Act); 5] = [
            (0xE7C5, "截屏", Act::Keys(vec![VK_LWIN, VK_SHIFT, VK_S])), (0xEBC6, "投屏", Act::Keys(vec![VK_LWIN, VK_K])), (0xF08C, "夜览", l("ms-settings:nightlight")),
            (0xE945, "电源", l("ms-settings:powersleep")), (0xE713, "设置", l("ms-settings:")),
        ];
        let bw = (cw - 32.0) / 5.0;
        for (k, (c, t, a)) in bs.into_iter().enumerate() {
            let b = R::new(x0 + k as f32 * (bw + 8.0), y, bw, 52.0);
            g.fill(b, g.soft(13.0), g.card());
            if b.has(mx, my) { g.fill(b, g.soft(13.0), g.hover()); }
            g.glyph(c, R::new(b.x, b.y + 5.0, bw, 26.0), 16.0, g.fg());
            g.text(t, R::new(b.x, b.y + 31.0, bw, 16.0), 10.5, false, Al::C, g.fg2());
            hits.push((b, a));
        }
        (w, y + 64.0 - M, 0.0)
    }

    fn clock(&self, g: &Gfx, p: &Popup, hits: &mut Vec<(R, Act)>) -> (f32, f32, f32) {
        let (mx, my) = p.mouse;
        let w = 330.0;
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let k = t.wYear as i32 * 12 + t.wMonth as i32 - 1 + p.month;
        let (yr, mo) = (k.div_euclid(12), k.rem_euclid(12) + 1);
        let x0 = M + 18.0;
        let mut y = M + 14.0;
        g.text(&format!("{yr}年{mo}月"), R::new(x0, y, 200.0, 24.0), 16.0, true, Al::L, g.fg());
        for (i, (c, d)) in [(0xE76B, -1), (0xE76C, 1)].into_iter().enumerate() {
            let b = R::new(M + w - 74.0 + i as f32 * 30.0, y, 26.0, 24.0);
            if b.has(mx, my) { g.fill(b, 7.0, g.hover()); }
            g.glyph(c, b, 11.0, g.fg());
            hits.push((b, Act::Month(d)));
        }
        y += 32.0;
        let cw = (w - 36.0) / 7.0;
        for i in 0..7 { g.text(&WEEK[(i + 1) % 7][3..], R::new(x0 + i as f32 * cw, y, cw, 20.0), 11.0, true, Al::C, g.fg2()); }
        y += 22.0;
        let first = (weekday(yr, mo, 1) + 6) % 7;
        let n = days(yr, mo);
        for d in 1..=n {
            let c = first + d - 1;
            let r = R::new(x0 + (c % 7) as f32 * cw, y + (c / 7) as f32 * 30.0, cw, 28.0);
            let today = p.month == 0 && d == t.wDay as i32;
            if today { g.circle(r.x + cw / 2.0, r.y + 14.0, 14.0, rgba(0xFF3B30, 1.0)); }
            let col = if today { rgba(0xFFFFFF, 1.0) } else if c % 7 >= 5 { g.fg2() } else { g.fg() };
            g.text(&d.to_string(), r, 13.0, today, Al::C, col);
        }
        y += ((first + n + 6) / 7) as f32 * 30.0 + 8.0;
        g.fill(R::new(x0, y, w - 36.0, 1.0), 0.0, g.line());
        y += 8.0;
        g.text("通知", R::new(x0, y, 120.0, 22.0), 13.0, true, Al::L, g.fg());
        let link = |g: &Gfx, s: &str, xr: f32, y: f32| { let tw = g.width(s, 12.0, false); let r = R::new(xr - tw - 8.0, y, tw + 8.0, 22.0); g.text(s, r, 12.0, false, Al::C, g.accent); r };
        let notes = notify::LIST.lock().unwrap();
        let r = link(g, "系统通知中心", M + w - 14.0, y);
        hits.push((r, Act::Keys(vec![VK_LWIN, VK_N])));
        if !notes.is_empty() { let r = link(g, "全部清除", r.x - 4.0, y); hits.push((r, Act::NoteClear)); }
        y += 28.0;
        let card = |g: &Gfx, y: f32, h: f32| { let r = R::new(M + 12.0, y, w - 24.0, h); g.fill(r, g.soft(12.0), g.card()); if r.has(mx, my) { g.fill(r, g.soft(12.0), g.hover()); } r };
        if !notify::allowed() {
            let r = card(g, y, 56.0);
            g.text("允许 Dock 显示通知…", R::new(r.x + 14.0, y + 9.0, r.w - 28.0, 20.0), 13.0, true, Al::L, g.accent);
            g.text("需要在 Windows 隐私设置中授权；未授权时用系统通知", R::new(r.x + 14.0, y + 29.0, r.w - 28.0, 18.0), 11.0, false, Al::L, g.fg2());
            hits.push((r, Act::NoteAsk));
            y += 62.0;
        } else if notes.is_empty() {
            g.text("没有新通知", R::new(M, y, w, 40.0), 12.5, false, Al::C, g.fg2());
            y += 44.0;
        }
        let off = p.scroll.round() as usize;
        let show = 5;
        for n in notes.iter().skip(off).take(show) {
            let r = card(g, y, 62.0);
            hits.push((r, Act::NoteOpen(n.id, n.aumid.clone())));
            let hv = r.has(mx, my);
            g.text(&n.app, R::new(r.x + 14.0, y + 6.0, r.w - 100.0, 16.0), 11.0, false, Al::L, g.fg2());
            if !hv { g.text(&ago(n.time), R::new(r.x + r.w - 94.0, y + 6.0, 82.0, 16.0), 11.0, false, Al::R, g.fg2()); }
            g.text(&n.title, R::new(r.x + 14.0, y + 22.0, r.w - 28.0, 18.0), 12.5, true, Al::L, g.fg());
            g.text(&n.body.replace(['\n', '\r'], " "), R::new(r.x + 14.0, y + 39.0, r.w - 28.0, 18.0), 12.0, false, Al::L, g.fg());
            if hv {
                let c = R::new(r.x + r.w - 27.0, y + 4.0, 20.0, 20.0);
                g.glyph(0xE711, c, 9.0, if c.has(mx, my) { rgba(0xFF3B30, 1.0) } else { g.fg2() });
                hits.push((c, Act::NoteDel(n.id)));
            }
            y += 68.0;
        }
        (w, y + 8.0 - M, notes.len().saturating_sub(show) as f32)
    }

    /// 匹配搜索词的应用下标；名称以搜索词开头的排在前面
    fn found(all: &[(String, String)], q: &str) -> Vec<usize> {
        let q = q.trim().to_lowercase();
        if q.is_empty() { return (0..all.len()).collect(); }
        let mut v: Vec<(bool, usize)> = all.iter().enumerate().filter_map(|(i, a)| a.0.to_lowercase().find(&q).map(|p| (p != 0, i))).collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect()
    }

    fn apps(&self, g: &Gfx, p: &Popup, hits: &mut Vec<(R, Act)>) -> (f32, f32, f32) {
        let (mx, my) = p.mouse;
        let (w, h, cols) = (760.0, 540.0, 7usize);
        let s = R::new(M + w / 2.0 - 160.0, M + 16.0, 320.0, 32.0);
        g.fill(s, g.soft(11.0), g.card());
        g.stroke(s, g.soft(11.0), g.line(), 1.0);
        g.glyph(0xE721, R::new(s.x + 6.0, s.y, 26.0, 32.0), 13.0, g.fg2());
        if p.query.is_empty() { g.text("搜索应用", R::new(s.x + 36.0, s.y, 260.0, 32.0), 13.0, false, Al::L, g.fg2()); }
        else {
            let tw = g.width(&p.query, 13.0, false).min(270.0);
            g.text(&p.query, R::new(s.x + 36.0, s.y, 272.0, 32.0), 13.0, false, Al::L, g.fg());
            g.fill(R::new(s.x + 37.0 + tw, s.y + 8.0, 1.5, 16.0), 0.0, g.accent);
        }
        let all = app::APPS.lock().unwrap();
        let v = Self::found(&all, &p.query);
        let top = M + 62.0;
        let (cw, ch) = ((w - 40.0) / cols as f32, 104.0);
        let vh = h - 72.0;
        if v.is_empty() { g.text(if all.is_empty() { "正在载入…" } else { "没有找到应用" }, R::new(M, top, w, 100.0), 13.0, false, Al::C, g.fg2()); }
        g.clip(Some(R::new(M, top, w, vh)));
        for (i, (n, t)) in v.iter().map(|k| &all[*k]).enumerate() {
            if g.dry.get() { break; }
            let r = R::new(M + 20.0 + (i % cols) as f32 * cw, top + (i / cols) as f32 * ch - p.scroll, cw, ch);
            if r.y + ch < top || r.y > top + vh { continue; }
            let on = (r.has(mx, my) && my > top && my < top + vh) || (i == 0 && !p.query.is_empty());
            if on { g.fill(r.inset(3.0), 14.0, g.hover()); }
            let q = R::new(r.x + (cw - 52.0) / 2.0, r.y + 11.0, 52.0, 52.0);
            if !g.dry.get() {
                match self.icons.get(t, t, 0, APP_ICON) {
                    Some(b) => g.image(&b, q, 1.0),
                    None => { g.fill(q.inset(3.0), 11.0, g.card()); g.text(&n.chars().take(1).collect::<String>(), q, 20.0, true, Al::C, g.fg2()); }
                }
            }
            g.text(n, R::new(r.x + 6.0, r.y + 68.0, cw - 12.0, 20.0), 11.5, false, Al::C, g.fg());
            let vis = R::new(r.x, r.y.max(top), r.w, (r.y + ch).min(top + vh) - r.y.max(top));
            hits.push((vis, Act::App(t.clone())));
        }
        g.clip(None);
        let max = ((v.len().div_ceil(cols)) as f32 * ch - vh).max(0.0);
        if max > 0.0 {
            let k = vh / (vh + max);
            g.fill(R::new(M + w - 8.0, top + (vh * (1.0 - k)) * p.scroll / max, 4.0, vh * k - 6.0), 2.0, g.fg2());
        }
        (w, h, max)
    }

    // ---------- 输入 ----------

    fn is_isle(&self, h: isize) -> bool { self.island.as_ref().is_some_and(|i| i.surf.hwnd.0 as isize == h) }
    fn is_toast(&self, h: isize) -> bool { self.toast.as_ref().is_some_and(|p| p.surf.hwnd.0 as isize == h) }

    pub fn on_move(&mut self, h: isize, x: i32, y: i32) {
        if h == self.dock.surf.hwnd.0 as isize { return self.dock_move(x, y); }
        if self.is_isle(h) { return self.island_move(x, y); }
        if h == self.dock.sensor.hwnd.0 as isize { self.dock.mouse = Some((x as f32 / self.scale, self.dock.surf.h as f32 / self.scale)); self.dock.dirty = true; self.timer(T_LEAVE, 400); return; }
        if h == self.bar.surf.hwnd.0 as isize {
            let n = self.bar_hit(x, y);
            if n != self.bar.hover {
                self.bar.hover = n.clone();
                // 菜单已展开时，滑过相邻标题直接切换
                let menuish = matches!(n, Some(Hit::Logo | Hit::App | Hit::Edit | Hit::Window | Hit::Native(_)));
                if menuish && matches!(&self.pop, Some(Popup { kind: Kind::Menu(_), at: At::Below(_), .. })) { self.bar_click(0, x, y); }
                self.draw_bar();
            }
            return;
        }
        let toast = self.is_toast(h);
        let Some(p) = (if toast { self.toast.as_mut() } else if self.is_pop(h) { self.pop.as_mut() } else { None }) else { return };
        let m = p.surf.to_logical(x, y);
        if let Some((r, a)) = p.drag.clone() {
            if matches!(a, Act::WinMove) {
                let mut c = POINT::default();
                unsafe { let _ = GetCursorPos(&mut c); }
                let (nx, ny) = (c.x - p.grab.0, c.y - p.grab.1);
                if (nx, ny) == (p.surf.x, p.surf.y) { return; }
                p.surf.shift(nx, ny);
                p.at = At::Free((nx - self.screen.left) as f32 / self.scale + M, (ny - self.screen.top) as f32 / self.scale + M);
                return;
            }
            p.mouse = m;
            let v = ((m.0 - r.x - 13.0) / (r.w - 26.0)).clamp(0.0, 1.0);
            self.slide(&a, v);
            return;
        }
        let was = p.hit();
        let inside = |m: (f32, f32)| m.0 >= M && m.1 >= M;
        let old = p.mouse;
        p.mouse = m;
        p.sel = 0;
        if p.hit() != was || inside(old) != inside(m) { if toast { self.untimer(T_TOAST); self.draw_toast() } else { self.draw_pop() } }
    }

    pub fn on_leave(&mut self, h: isize) {
        if self.is_isle(h) { return self.island_leave(); }
        if h == self.dock.surf.hwnd.0 as isize {
            if self.dock.drag.is_none() { self.dock.mouse = None; }
            self.dock.dirty = true;
            self.untimer(T_HOVER);
            self.dock.armed = false;
            self.timer(T_LEAVE, 220);
        } else if h == self.dock.sensor.hwnd.0 as isize {
            self.timer(T_LEAVE, 300);
        } else if h == self.bar.surf.hwnd.0 as isize {
            self.bar.hover = None;
            self.draw_bar();
        } else if self.is_toast(h) {
            if let Some(p) = &mut self.toast { p.mouse = (-1.0, -1.0); }
            self.timer(T_TOAST, 2500);
        } else if self.is_pop(h) {
            if let Some(p) = &mut self.pop { p.mouse = (-1.0, -1.0); }
            self.draw_pop();
            self.timer(T_LEAVE, 220);
        }
    }

    pub fn on_down(&mut self, h: isize, b: u8, x: i32, y: i32) {
        if h == self.dock.surf.hwnd.0 as isize { return self.dock_down(b, x, y); }
        if h == self.bar.surf.hwnd.0 as isize { return self.bar_click(b, x, y); }
        if let Some(p) = self.pop.as_mut().filter(|p| p.surf.hwnd.0 as isize == h) {
            p.mouse = p.surf.to_logical(x, y);
            if let Some((r, a)) = p.hit().map(|i| p.hits[i].clone()) {
                if b == 0 && matches!(a, Act::Vol | Act::Bright | Act::Slide(_) | Act::PlugSlide(_) | Act::WinMove) {
                    let mut c = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut c); }
                    p.grab = (c.x - p.surf.x, c.y - p.surf.y);
                    p.drag = Some((r, a));
                    unsafe { SetCapture(p.surf.hwnd); }
                    self.on_move(h, x, y);
                }
            }
        }
    }

    pub fn on_up(&mut self, h: isize, b: u8, x: i32, y: i32) {
        if h == self.dock.surf.hwnd.0 as isize { return self.dock_up(b, x, y); }
        if self.is_isle(h) { return self.island_up(b, x, y); }
        let toast = self.is_toast(h);
        let Some(p) = (if toast { self.toast.as_mut() } else if self.is_pop(h) { self.pop.as_mut() } else { None }) else { return };
        p.mouse = p.surf.to_logical(x, y);
        if let Some((_, a)) = p.drag.take() {
            unsafe { let _ = ReleaseCapture(); }
            if matches!(a, Act::Slide(_) | Act::PlugSlide(_)) { let c = self.cfg.clone(); self.apply(&c); return; }
            return self.draw_pop();
        }
        let a = p.hit().map(|i| p.hits[i].1.clone());
        if p.focus.is_some() && !matches!(&a, Some(Act::PlugFocus(k)) if Some(k) == p.focus.as_ref()) { self.commit(); }
        let Some(a) = a else { return };
        if toast { self.toast = None; self.untimer(T_TOAST); }
        match (b, a) {
            (0, a) => self.run(a),
            (1, Act::Tray(hw, u)) => { self.close_pop(); self.tray_click(hw, u, 1); }
            (1, Act::App(t)) => {
                let n = app::APPS.lock().unwrap().iter().find(|a| a.1 == t).map(|a| a.0.clone()).unwrap_or_default();
                let key = tasks::target_key(&t);
                let pinned = self.dock.items.iter().any(|i| i.pinned && (i.target == t || i.key == key));
                let m = vec![mi("打开", Act::App(t.clone())), if pinned { mi("从 Dock 移除", Act::Unpin(key)) } else { mi("在 Dock 中保留", Act::PinApp(n, t)) }];
                let at = At::Below((self.pop.as_ref().map(|p| p.surf.x).unwrap_or(0) + x - self.screen.left) as f32 / self.scale);
                let sy = self.pop.as_ref().map(|p| p.surf.y).unwrap_or(0) + y;
                self.open(Kind::Menu(m), at);
                // 菜单放到点击处
                if let Some(p) = &mut self.pop {
                    let px = p.surf.x;
                    let bottom = (((self.screen.bottom - self.screen.top - sy) as f32) / self.scale).max(0.0);
                    p.at = At::Above(px as f32 / self.scale + p.surf.w as f32 / self.scale / 2.0, bottom);
                }
                self.draw_pop();
            }
            (2, Act::Activate(h)) => self.run(Act::CloseWin(h)),
            _ => {}
        }
    }

    fn slide(&mut self, a: &Act, v: f32) {
        match a {
            Act::Vol => {
                if let Some(x) = &self.audio { x.set(v); }
                self.bar.vol = Some((v, false));
            }
            Act::Bright => {
                sys::set_brightness(v);
                if let Some(i) = app::INFO.lock().unwrap().as_mut() { i.bright = Some(v); }
            }
            Act::Slide(k) => {
                let Some((x, lo, hi)) = self.cfg.num(k) else { return };
                let step = if hi - lo > 3.0 { 1.0 } else { 0.05 };
                let n = ((lo + v * (hi - lo)) / step).round() * step;
                // 值没变就不重绘，拖动更省 CPU
                if (*x - n).abs() < 0.001 { return; }
                *x = (n * 100.0).round() / 100.0;
                (self.g.alpha, self.g.blur) = (self.cfg.alpha, self.cfg.blur);
                self.layout_dock();
                self.draw_bar();
            }
            Act::PlugSlide(k) => self.plug_slide(k, v),
            _ => {}
        }
        self.draw_pop();
    }

    pub fn pop_wheel(&mut self, d: i32) {
        if let Some(p) = &mut self.pop {
            let step = if matches!(p.kind, Kind::Clock) { 1.0 } else { 80.0 };
            p.scroll = (p.scroll - d as f32 / 120.0 * step).clamp(0.0, p.max);
        }
        self.draw_pop();
    }

    pub fn pop_key(&mut self, k: u16) {
        let Some(p) = &mut self.pop else { return };
        match (VIRTUAL_KEY(k), &p.kind) {
            (VK_BACK, Kind::Settings) => self.edit(|s| { s.pop(); }),
            (VK_RETURN | VK_ESCAPE, Kind::Settings) => self.commit(),
            (VK_ESCAPE, _) => self.close_pop(),
            (VK_BACK, Kind::Apps) => { p.query.pop(); p.scroll = 0.0; self.draw_pop(); }
            (VK_RETURN, Kind::Apps) => { let q = p.query.clone(); let t = { let all = app::APPS.lock().unwrap(); Self::found(&all, &q).first().map(|i| all[*i].1.clone()) }; if let Some(t) = t { self.run(Act::App(t)); } }
            (VK_DOWN | VK_UP, Kind::Menu(v)) => {
                let ok: Vec<usize> = v.iter().enumerate().filter(|i| i.1.kind == 0 && i.1.on).map(|i| i.0 + 1).collect();
                if ok.is_empty() { return; }
                let i = ok.iter().position(|x| *x == p.sel);
                let n = ok.len();
                p.sel = ok[match (i, k == VK_DOWN.0) { (None, true) => 0, (None, false) => n - 1, (Some(i), true) => (i + 1) % n, (Some(i), false) => (i + n - 1) % n }];
                p.mouse = (-1.0, -1.0);
                self.draw_pop();
            }
            (VK_RETURN, Kind::Menu(v)) => if let Some(a) = p.sel.checked_sub(1).and_then(|i| v.get(i)).map(|i| i.act.clone()) { self.run(a) },
            _ => {}
        }
    }
    pub fn pop_char(&mut self, c: u16) {
        if matches!(self.pop, Some(Popup { kind: Kind::Settings, .. })) {
            // Ctrl+V 粘贴
            if c == 22 { let t = tasks::clip_text(); self.edit(|s| s.push_str(&t)); }
            else if c >= 32 && c != 127 { if let Some(c) = char::from_u32(c as u32) { self.edit(|s| s.push(c)); } }
            return;
        }
        if c < 32 || c == 127 { return; }
        if let Some(p) = &mut self.pop {
            if matches!(p.kind, Kind::Apps) {
                if let Some(c) = char::from_u32(c as u32) { p.query.push(c); p.scroll = 0.0; }
                self.draw_pop();
            }
        }
    }

    pub fn run(&mut self, a: Act) {
        // 留在面板内的操作
        match &a {
            Act::Vol | Act::Bright | Act::Slide(_) | Act::PlugSlide(_) | Act::WinMove | Act::None => return,
            Act::PlugPage(_) if !matches!(self.pop, Some(Popup { kind: Kind::Settings, .. })) => { self.close_pop(); self.open_prefs(); return self.in_prefs(|s| s.setting(a)); }
            Act::Mute => { if let (Some(x), Some((_, m))) = (&self.audio, self.bar.vol) { x.mute(!m); } return; }
            Act::Wifi | Act::Bt => {
                let wifi = matches!(a, Act::Wifi);
                let cur = app::INFO.lock().unwrap().as_ref().and_then(|i| if wifi { i.wifi } else { i.bt });
                if let Some(c) = cur { self.bg(move || sys::set_radio(wifi, !c)); }
                return;
            }
            Act::Dark => { sys::set_dark(!sys::dark()); return; }
            Act::Output(id) => { sys::set_output(id); return; }
            Act::Media(c) => { let c = *c; if matches!(self.pop, Some(Popup { kind: Kind::Menu(_), .. })) { self.close_pop(); } self.bg(move || sys::media_cmd(c)); return; }
            Act::NoteDel(i) => { notify::send(notify::Cmd::Remove(*i)); return; }
            Act::NoteClear => { notify::send(notify::Cmd::Clear); return; }
            Act::Month(d) => { if let Some(p) = &mut self.pop { p.month += d; } return self.draw_pop(); }
            Act::Toggle(k) => {
                if matches!(self.pop, Some(Popup { kind: Kind::Menu(_), .. })) { self.close_pop(); }
                return self.flip(k);
            }
            Act::Plug(_) if matches!(self.pop, Some(Popup { kind: Kind::Menu(_), .. })) => { self.close_pop(); return self.setting(a); }
            Act::Tab(_) | Act::Pick(..) | Act::Accent(_) | Act::Preset(_) | Act::ClockFmt(_) | Act::AppsKey(_) | Act::Place(..) | Act::Shift(..) | Act::Plug(_) | Act::PlugReload | Act::Reload | Act::Win(_) | Act::PlugPage(_) | Act::PlugSet(..) | Act::PlugFocus(_) | Act::PlugReset => return self.setting(a),
            Act::Sub(hw, m, i) => {
                let v = self.read_menu(*hw, HMENU(*m as _), *i);
                if let Some(p) = &mut self.pop { p.kind = Kind::Menu(v); p.sel = 0; }
                return self.draw_pop();
            }
            Act::Confirm(t, x) => {
                let v = vec![head(t), mi("确定", (**x).clone()), mi("取消", Act::Keys(vec![]))];
                if let Some(p) = &mut self.pop { p.kind = Kind::Menu(v); p.sel = 0; }
                return self.draw_pop();
            }
            Act::CloseWin(h) => { tasks::close(*h); return; }
            _ => {}
        }
        // 设置是独立窗口，执行其他操作时不关闭
        if !matches!(self.pop, Some(Popup { kind: Kind::Settings, .. })) { self.close_pop(); }
        match a {
            Act::Launch(t, x) => tasks::launch(&t, &x),
            Act::App(t) => tasks::launch(&t, ""),
            Act::Keys(k) if !k.is_empty() => {
                // 等焦点回到原应用再发送
                std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(90)); tasks::keys(&k); });
            }
            Act::Activate(h) => tasks::activate(h),
            Act::CloseAll(v) => v.into_iter().for_each(tasks::close),
            Act::Min(h) => tasks::minimize(h),
            Act::Zoom(h) => tasks::zoom(h),
            Act::MinAll(v) => v.into_iter().for_each(tasks::minimize),
            Act::Cmd(h, id) => unsafe { let _ = PostMessageW(Some(tasks::hw(h)), WM_COMMAND, WPARAM(id as usize), LPARAM(0)); },
            Act::Pin(k) => {
                if let Some(i) = self.dock.items.iter_mut().find(|i| i.key == k) { i.pinned = true; }
                self.save_pins();
                self.cfg.save();
                self.sync_dock();
            }
            Act::Unpin(k) => {
                if let Some(i) = self.dock.items.iter_mut().find(|i| i.key == k) { i.pinned = false; }
                self.save_pins();
                self.cfg.save();
                self.sync_dock();
            }
            Act::PinApp(n, t) => { self.cfg.pins.push(Pin { name: n, target: t, ..Default::default() }); self.cfg.save(); self.sync_dock(); }
            Act::PlugRun(id) => { self.plugins.refresh(&id); self.plug_tick(); }
            Act::PlugDir => {
                let d = crate::plugin::user_dir();
                let _ = std::fs::create_dir_all(&d);
                tasks::launch(&d.to_string_lossy(), "");
            }
            Act::PickIcon(k) => {
                let ui = self.ctl.0 as isize;
                std::thread::spawn(move || {
                    let Some(f) = crate::helper::ask_file() else { return };
                    PICKED.lock().unwrap().push((k, f));
                    unsafe { let _ = PostMessageW(Some(HWND(ui as _)), WM_NOTE, WPARAM(NOTE_PICKED), LPARAM(0)); }
                });
            }
            Act::ClearIcon(k) => self.set_icon(&k, String::new()),
            Act::Lock => sys::lock(),
            Act::Sleep => sys::sleep(),
            Act::Shut(x) => sys::shutdown(x),
            Act::Settings => self.open(Kind::Settings, At::Center),
            Act::Quit => unsafe { let _ = PostMessageW(Some(self.ctl), WM_CLOSE, WPARAM(0), LPARAM(0)); },
            Act::EmptyBin => { std::thread::spawn(|| unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); let _ = SHEmptyRecycleBinW(None, None, 0); }); }
            Act::NoteOpen(id, m) => {
                notify::send(notify::Cmd::Remove(id));
                if !m.is_empty() { tasks::launch(&format!("shell:AppsFolder\\{m}"), ""); }
            }
            Act::NoteAsk => notify::send(notify::Cmd::Ask),
            Act::Tray(h, u) => self.tray_click(h, u, 0),
            _ => {}
        }
    }
}

pub fn days(y: i32, m: i32) -> i32 {
    match m { 2 => if y % 4 == 0 && y % 100 != 0 || y % 400 == 0 { 29 } else { 28 }, 4 | 6 | 9 | 11 => 30, _ => 31 }
}
/// 0 = 周日
pub fn weekday(y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d) % 7
}
fn ago(t: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let s = now - (t / 10_000_000 - 11_644_473_600);
    match s { i64::MIN..60 => "刚刚".into(), 60..3600 => format!("{} 分钟前", s / 60), 3600..86400 => format!("{} 小时前", s / 3600), _ => format!("{} 天前", s / 86400) }
}

#[allow(dead_code)]
fn _i(_: Instant) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar() {
        assert_eq!(weekday(2026, 12, 23), 3);
        assert_eq!(weekday(2024, 2, 29), 4);
        assert_eq!((days(2024, 2), days(2026, 2), days(1900, 2)), (29, 28, 28));
    }
}
