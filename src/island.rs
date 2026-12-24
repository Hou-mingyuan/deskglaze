//! 灵动岛：顶部中央的黑色胶囊，同时承载多个「活动」——倒计时、秒表、应用进度、正在播放、插件内容、文件中转站。
//! 主活动在胶囊里，其余缩成右侧的小圆点；音量、充电、耳机、断网等短暂提示；鼠标停留展开，滚轮切换。
//! 没有内容时窗口隐藏，没有动画时不重绘；不开对应功能就不检测。
use crate::app::*;
use crate::gfx::*;
use crate::plugin::Place;
use crate::popup::Act;
use crate::*;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

const BIG: f32 = 372.0;
const GREEN: u32 = 0x30D158;
const ORANGE: u32 = 0xFF9F0A;
const RED: u32 = 0xFF453A;

/// 岛上的操作
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do { Media(u8), Timer(u32), Add(u32), Pause, Stop, Watch, WatchStop, Page(usize), Focus(isize), File(usize), CopyFiles, ClearFiles, Clip(usize), ClearClips, Go }

/// 短暂提示
#[derive(Clone)]
pub enum Flash { Volume(f32, bool), Power(u8, bool), /** 图标 颜色 标题 小字 点击 */ Msg(u32, u32, String, String, Option<Act>) }

/// 一个活动
#[derive(Clone, Copy, PartialEq, Debug)]
enum A { Timer, Watch, Job(usize), Music(usize), Plug(usize), Privacy, Shelf, Tools }

#[derive(Clone, PartialEq, Debug)]
struct Job { win: isize, name: String, pct: f32, state: u32 }

/// 与窗口无关的状态：换材质、换缩放重建窗口时不丢
#[derive(Default)]
pub struct Isle {
    /// 倒计时：(结束时刻, 总秒数, 暂停时剩余秒数)
    timer: Option<(Instant, f32, Option<f32>)>,
    /// 秒表：(已累计秒数, 本段起点)
    watch: Option<(f32, Option<Instant>)>,
    jobs: Vec<Job>,
    pub shelf: Vec<String>,
    /// 最近复制的文字，只在内存里，退出即消失
    pub clips: Vec<String>,
    /// 正在使用麦克风 / 摄像头的应用
    mic: Option<String>,
    cam: Option<String>,
    page: usize,
    low: bool,
    caps: Option<bool>,
    out: String,
    beat: u8,
}
impl Isle {
    fn left(&self) -> Option<f32> { self.timer.map(|t| t.2.unwrap_or_else(|| t.0.saturating_duration_since(Instant::now()).as_secs_f32())) }
    fn passed(&self) -> Option<f32> { self.watch.map(|w| w.0 + w.1.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0)) }
    fn running(&self) -> bool { self.timer.is_some_and(|t| t.2.is_none()) || self.watch.is_some_and(|w| w.1.is_some()) }
}

pub struct Island {
    pub surf: Surface,
    /// 当前与目标尺寸；动画期间固定的画布
    cur: (f32, f32),
    to: (f32, f32),
    canvas: (f32, f32),
    pub open: bool,
    pub mouse: Option<(f32, f32)>,
    hits: Vec<(R, Do)>,
    pub flash: Option<(Flash, Instant)>,
    cover: Option<(u64, Option<ID2D1Bitmap>)>,
    last: Instant,
}

impl Island {
    pub fn new(scale: f32) -> windows::core::Result<Island> {
        let surf = Surface::bare(SURF_CLASS, false, scale)?;
        unsafe {
            DragAcceptFiles(surf.hwnd, true);
            for m in [WM_DROPFILES, 0x49] { let _ = ChangeWindowMessageFilterEx(surf.hwnd, m, MSGFLT_ALLOW, None); }
        }
        Ok(Island { surf, cur: (0.0, 0.0), to: (0.0, 0.0), canvas: (0.0, 0.0), open: false, mouse: None, hits: vec![], flash: None, cover: None, last: Instant::now() })
    }
    pub fn moving(&self) -> bool { self.cur != self.to }
    pub fn visible(&self) -> bool { self.to.0 > 0.0 }
    fn step(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.04);
        self.last = Instant::now();
        let k = 1.0 - (-dt / 0.055).exp();
        let go = |v: f32, t: f32| { let n = v + (t - v) * k; if (n - t).abs() < 0.6 { t } else { n } };
        self.cur = (go(self.cur.0, self.to.0), go(self.cur.1, self.to.1));
    }
}

/// 跳动的音柱：高度来自真实输出音量，t 只让各柱错开
pub fn bars(g: &Gfx, r: R, level: f32, t: f32, c: C) {
    let w = 2.4;
    let n = 4;
    let gap = (r.w - w * n as f32) / (n - 1) as f32;
    for i in 0..n {
        let k = 0.55 + 0.45 * (t * (7.0 + i as f32 * 1.7) + i as f32 * 1.9).sin();
        let h = (r.h * (level * 1.5).min(1.0) * k).max(w);
        g.fill(R::new(r.x + i as f32 * (w + gap), r.y + (r.h - h) / 2.0, w, h), w / 2.0, c);
    }
}

/// 65 → 1:05，3700 → 1:01:40
fn hms(s: f32) -> String { let s = s.max(0.0) as u64; if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) } }
fn base(p: &str) -> String { p.trim_end_matches('\\').rsplit('\\').next().unwrap_or(p).to_string() }

/// 正在使用某项隐私能力的应用（Windows 自己的使用记录：开始过、还没结束）
fn using(cap: &str) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::System::Registry::*;
    let root = format!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{cap}");
    for (path, plain) in [(root.clone(), false), (format!("{root}\\NonPackaged"), true)] {
        unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(&path), None, KEY_READ, &mut k).is_err() { continue; }
            let mut hit = None;
            for i in 0..400 {
                let (mut b, mut n) = ([0u16; 300], 300u32);
                if RegEnumKeyExW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() { break; }
                let get = |v: PCWSTR| { let (mut x, mut c) = (0u64, 8u32); RegGetValueW(k, PCWSTR(b.as_ptr()), v, RRF_RT_REG_QWORD, None, Some(&mut x as *mut _ as _), Some(&mut c)).is_ok().then_some(x) };
                if get(windows::core::w!("LastUsedTimeStart")).is_some_and(|x| x > 0) && get(windows::core::w!("LastUsedTimeStop")) == Some(0) {
                    let s = String::from_utf16_lossy(&b[..n as usize]);
                    hit = Some(if plain { tasks::display_name(&s.replace('#', "\\")).unwrap_or_else(|| s.rsplit('#').next().unwrap_or("").trim_end_matches(".exe").into()) } else { s.split('_').next().unwrap_or("").rsplit('.').next().unwrap_or("").into() });
                    break;
                }
            }
            let _ = RegCloseKey(k);
            if hit.is_some() { return hit; }
        }
    }
    None
}

impl App {
    fn feat(&self, k: &str) -> bool { self.plugins.at(Place::Island).any(|p| p.feats.iter().any(|f| f == k)) }

    /// 当前的活动，重要的在前；末尾总有一个工具页
    fn acts(&self) -> Vec<A> {
        let s = &self.isle;
        let mut v = vec![];
        if s.timer.is_some() { v.push(A::Timer); }
        v.extend((0..s.jobs.len()).map(A::Job));
        if s.watch.is_some() { v.push(A::Watch); }
        for (i, p) in self.plugins.list.iter().enumerate().filter(|p| p.1.place == Place::Island && p.1.visible()) { v.push(if p.music() { A::Music(i) } else { A::Plug(i) }); }
        if s.mic.is_some() || s.cam.is_some() { v.push(A::Privacy); }
        if !s.shelf.is_empty() { v.push(A::Shelf); }
        v.push(A::Tools);
        v
    }
    /// (主活动, 旁边的小圆点)
    fn stage(&self) -> (A, Vec<(usize, A)>) {
        let v = self.acts();
        let open = self.island.as_ref().is_some_and(|i| i.open);
        let last = if open || v.len() == 1 { v.len() - 1 } else { v.len() - 2 };
        let k = self.isle.page.min(last);
        let rest = v.iter().copied().enumerate().filter(|(i, a)| *i != k && *a != A::Tools).take(2).collect();
        (v[k], rest)
    }
    fn isle_h(&self) -> f32 { if self.cfg.bar && !self.cfg.low() { (self.cfg.bar_h - 2.0).max(26.0) } else { 32.0 } }
    /// 收起时的 (宽, 高)；没有内容返回 None
    fn island_compact(&self) -> Option<(f32, f32)> {
        let i = self.island.as_ref()?;
        let h = self.isle_h();
        let tw = |s: &str, step: f32| (self.g.width(s, 12.5, true) / step).ceil() * step;
        match &i.flash {
            Some((Flash::Msg(_, _, t, s, _), _)) => return Some((64.0 + tw(t, 8.0).max(self.g.width(s, 11.5, false)).clamp(90.0, 300.0), if s.is_empty() { h } else { h.max(46.0) })),
            Some(_) => return Some((232.0, h)),
            None => {}
        }
        let (a, _) = self.stage();
        let w = match a {
            A::Tools if !self.feat("idle") => return None,
            A::Tools => 80.0,
            A::Timer => h + tw(&hms(self.isle.left().unwrap_or(0.0)), 12.0) + 14.0,
            A::Watch => h + tw(&hms(self.isle.passed().unwrap_or(0.0)), 12.0) + 14.0,
            A::Job(k) => h + tw(&self.isle.jobs[k].name, 12.0).min(150.0) + 56.0,
            A::Shelf => h + tw(&format!("{} 个文件", self.isle.shelf.len()), 8.0) + 14.0,
            A::Privacy => h + tw(self.isle.cam.as_ref().or(self.isle.mic.as_ref()).map(String::as_str).unwrap_or(""), 12.0).min(160.0) + 16.0,
            A::Music(k) | A::Plug(k) => {
                let p = &self.plugins.list[k];
                let lead = if p.cover || p.bar.icon != 0 || p.bar.value.is_some() { h } else { 14.0 };
                // 宽度取整，歌词换行时不频繁抖动
                lead + tw(&p.bar.text, 24.0).clamp(24.0, 300.0) + if p.anim { 34.0 } else { 14.0 }
            }
        };
        Some((w, h))
    }
    /// 顶栏要让出的宽度
    pub fn island_gap(&self) -> f32 {
        if self.cfg.low() || !self.island.as_ref().is_some_and(|i| i.visible()) { return 0.0; }
        let n = if self.island.as_ref().is_some_and(|i| i.flash.is_some()) { 0 } else { self.stage().1.len() };
        self.island_compact().map(|c| c.0 + 16.0 + n as f32 * 2.0 * (self.isle_h() + 6.0)).unwrap_or(0.0)
    }
    /// 展开后的高度
    fn isle_open_h(&self, a: A) -> f32 {
        let dots = if self.acts().len() > 1 { 12.0 } else { 0.0 };
        dots + match a { A::Music(_) => 158.0, A::Timer | A::Watch => 112.0, A::Job(_) => 34.0 + self.isle.jobs.len().min(4) as f32 * 42.0, A::Shelf => 74.0 + self.isle.shelf.len().min(4) as f32 * 28.0, A::Plug(_) => 84.0, A::Privacy => 84.0, A::Tools => {
            let part = |n: usize, max: usize| 30.0 + if n == 0 { 20.0 } else { n.min(max) as f32 * 26.0 };
            104.0 + if self.feat("hist") { part(self.isle.clips.len(), 4) } else { 0.0 } + part(self.isle.shelf.len(), 3)
        } }
    }

    /// 按启用的插件创建 / 销毁
    pub fn island_sync(&mut self) {
        let want = self.plugins.at(Place::Island).next().is_some();
        if want != self.island.is_some() { self.island = if want { Island::new(self.scale).ok() } else { None }; }
        // 复制链接时提示：只在打开时监听剪贴板
        thread_local! { static CLIP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
        let clip = want && (self.feat("clip") || self.feat("hist"));
        if !self.feat("hist") { self.isle.clips.clear(); }
        if CLIP.replace(clip) != clip { unsafe { use windows::Win32::System::DataExchange::*; let _ = if clip { AddClipboardFormatListener(self.ctl) } else { RemoveClipboardFormatListener(self.ctl) }; } }
        if !self.feat("mic") { (self.isle.mic, self.isle.cam) = (None, None); }
        self.isle_progress();
        self.island_update();
    }

    /// 内容变化后重新计算目标尺寸并重绘
    pub fn island_update(&mut self) {
        let c = self.island_compact();
        let was = self.island_gap();
        let big = self.isle_open_h(self.stage().0);
        let Some(i) = &mut self.island else { return };
        i.to = match c { Some(_) if i.open && i.flash.is_none() => (BIG, big), Some(c) => c, None => (0.0, 0.0) };
        if c.is_none() { i.open = false; }
        // 首次出现从中间一点展开
        if i.cur.0 == 0.0 && i.to.0 > 0.0 { i.cur = (i.to.1, i.to.1); }
        i.canvas = (i.cur.0.max(i.to.0), i.cur.1.max(i.to.1));
        i.last = Instant::now();
        self.island_draw();
        if self.island_gap() != was { self.draw_bar(); }
    }
    pub fn island_flash(&mut self, f: Flash) {
        let on = match &f { Flash::Volume(..) => self.feat("volume"), Flash::Power(..) => self.feat("power"), _ => true };
        let secs = match &f { Flash::Msg(_, _, _, s, go) => if go.is_some() || !s.is_empty() { self.cfg.toast_secs } else { 2.6 }, _ => 1.6 };
        let Some(i) = &mut self.island else { return };
        if self.full || !on { return; }
        i.flash = Some((f, Instant::now()));
        i.open = false;
        self.timer(T_FLASH, (secs * 1000.0) as u32);
        self.island_update();
        self.draw_bar();
    }
    fn say(&mut self, ic: u32, c: u32, t: &str, s: &str) { self.island_flash(Flash::Msg(ic, c, t.into(), s.into(), None)); }
    pub fn island_tick(&mut self) {
        if let Some(i) = &mut self.island { i.step(); }
        self.island_draw();
    }

    // ---------- 事件来源 ----------

    /// 倒计时、秒表每半秒走一次；都停了就不再计时
    pub fn isle_beat(&mut self) {
        if self.isle.timer.is_some_and(|t| t.2.is_none()) && self.isle.left().is_some_and(|l| l <= 0.0) {
            let total = self.isle.timer.take().map(|t| t.1).unwrap_or(0.0);
            unsafe { let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONEXCLAMATION); }
            self.say(0xE916, ORANGE, "时间到", &format!("{} 分钟倒计时已结束", (total / 60.0).round().max(1.0)));
        }
        if self.isle.running() { self.timer(T_BEAT, 500); } else { self.untimer(T_BEAT); }
        if self.island.as_ref().is_some_and(|i| i.flash.is_none()) { self.island_update(); }
    }
    /// 每秒一次的轻量检查
    pub fn isle_second(&mut self) {
        if self.island.is_none() || self.full { return; }
        if self.feat("lock") {
            let on = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
            if self.isle.caps.replace(on).is_some_and(|o| o != on) { self.say(0xE84B, if on { GREEN } else { 0xFFFFFF }, if on { "大写锁定已开启" } else { "大写锁定已关闭" }, ""); }
        }
        self.isle.beat = (self.isle.beat + 1) % 3;
        if self.isle.beat == 0 {
            if self.feat("mic") {
                let n = (using("microphone"), using("webcam"));
                if n != (self.isle.mic.clone(), self.isle.cam.clone()) { (self.isle.mic, self.isle.cam) = n; self.island_update(); self.draw_bar(); }
            }
            self.isle_battery();
        }
    }
    pub fn isle_battery(&mut self) {
        let Some((p, ac)) = self.bar.battery else { return };
        if ac || p > 25 { self.isle.low = false; }
        else if p <= 20 && !self.isle.low && self.feat("low") { self.isle.low = true; self.say(0xE850, RED, "电量不足", &format!("还剩 {p}%，请连接电源")); }
    }
    pub fn isle_net(&mut self, n: sys::Net) {
        if !self.feat("net") { return; }
        match n { sys::Net::Off => self.say(0xEB55, RED, "网络已断开", ""), sys::Net::Wifi => self.say(0xE701, GREEN, "无线网络已连接", ""), sys::Net::Wired => self.say(0xE839, GREEN, "有线网络已连接", "") }
    }
    /// 换了输出设备：插上耳机、连上蓝牙音箱等
    pub fn isle_output(&mut self) {
        let n = self.audio.as_ref().and_then(|a| a.outputs().into_iter().find(|o| o.2)).map(|o| o.1).unwrap_or_default();
        let old = std::mem::replace(&mut self.isle.out, n.clone());
        if !old.is_empty() && !n.is_empty() && old != n && self.feat("device") { self.say(0xE7F6, 0x64D2FF, &n, "声音已切换到此设备"); }
    }
    pub fn isle_dnd(&mut self) { if self.feat("dnd") { let on = self.cfg.dnd; self.say(0xE7ED, 0xBF5AF2, if on { "勿扰已打开" } else { "勿扰已关闭" }, ""); } }
    /// 复制了网址：点一下打开
    pub fn isle_clip(&mut self) {
        if self.feat("hist") {
            if let Some(t) = tasks::clip_note() {
                self.isle.clips.retain(|c| *c != t);
                self.isle.clips.insert(0, t);
                self.isle.clips.truncate(20);
                if self.island.as_ref().is_some_and(|i| i.open) { self.island_update(); }
            }
        }
        if !self.feat("clip") { return; }
        let t = tasks::clip_text();
        if !(t.starts_with("https://") || t.starts_with("http://")) || t.contains(char::is_whitespace) || t.len() > 2000 { return; }
        let host = t.split('/').nth(2).unwrap_or("").to_string();
        self.island_flash(Flash::Msg(0xE71B, 0x0A84FF, "打开复制的链接".into(), host, Some(Act::Launch(t, String::new()))));
    }
    /// 应用在任务栏上报告的进度（下载、复制、安装、转码……）
    pub fn isle_progress(&mut self) {
        let mut v = vec![];
        if self.island.is_some() && self.feat("jobs") {
            let t = tray::TASKS.lock().unwrap();
            for w in &self.wins { if let Some(k) = t.get(&w.hwnd).filter(|k| k.state != 0) { v.push(Job { win: w.hwnd, name: self.name_of(w), pct: if k.state == 1 { -1.0 } else { (k.progress as f32 / 65534.0).clamp(0.0, 1.0) }, state: k.state }); } }
        }
        if v == self.isle.jobs { return; }
        let old = std::mem::replace(&mut self.isle.jobs, v);
        // 走到接近末尾后消失，视为完成
        if let Some(j) = old.iter().find(|o| o.pct > 0.9 && !self.isle.jobs.iter().any(|n| n.win == o.win)) {
            let (n, w) = (j.name.clone(), j.win);
            self.island_flash(Flash::Msg(0xE73E, GREEN, n, "已完成，点击查看".into(), Some(Act::Activate(w))));
        } else { self.island_update(); }
        self.draw_bar();
    }
    pub fn isle_drop(&mut self, files: Vec<String>) {
        for f in files { if !self.isle.shelf.contains(&f) && self.isle.shelf.len() < 50 { self.isle.shelf.push(f); } }
        self.isle.page = self.acts().iter().position(|a| *a == A::Shelf).unwrap_or(0);
        self.island_update();
        self.draw_bar();
    }
    pub fn feat_note(&self) -> bool { self.feat("note") }
    /// 通知并入灵动岛；返回是否已处理
    pub fn isle_note(&mut self, n: &notify::Note) -> bool {
        if self.island.is_none() || !self.feat("note") { return false; }
        let body = n.body.lines().next().unwrap_or("").to_string();
        self.island_flash(Flash::Msg(0xEA8F, 0x0A84FF, format!("{}：{}", n.app, n.title), if body.is_empty() { "点击查看".into() } else { body }, Some(Act::NoteOpen(n.id, n.aumid.clone()))));
        true
    }

    pub fn isle_do(&mut self, d: Do) {
        let s = &mut self.isle;
        let sec = std::time::Duration::from_secs_f32;
        match d {
            Do::Media(k) => return self.run(Act::Media(k)),
            Do::Timer(n) => { s.timer = Some((Instant::now() + sec(n as f32), n as f32, None)); s.page = 0; }
            Do::Add(n) => if let Some(t) = &mut s.timer { t.1 += n as f32; match &mut t.2 { Some(l) => *l += n as f32, None => t.0 += sec(n as f32) } },
            Do::Pause => { let l = s.left(); if let Some(t) = &mut s.timer { t.2 = match t.2 { Some(l) => { t.0 = Instant::now() + sec(l); None } None => l }; } }
            Do::Stop => s.timer = None,
            Do::Watch => { let p = s.passed(); s.watch = Some(match s.watch { None => (0.0, Some(Instant::now())), Some((_, Some(_))) => (p.unwrap_or(0.0), None), Some((a, None)) => (a, Some(Instant::now())) }); }
            Do::WatchStop => s.watch = None,
            Do::Page(i) => s.page = i,
            Do::Focus(h) => { self.win_show(h); return; }
            Do::File(i) => { if let Some(f) = s.shelf.get(i) { tasks::launch(f, ""); } return; }
            Do::CopyFiles => { tasks::copy_files(&s.shelf); let n = s.shelf.len(); return self.say(0xE8C8, GREEN, &format!("已复制 {n} 个文件"), ""); }
            Do::ClearFiles => s.shelf.clear(),
            Do::Clip(i) => { if let Some(t) = s.clips.get(i) { tasks::copy_text(t); return self.say(0xE8C8, GREEN, "已复制", ""); } return; }
            Do::ClearClips => s.clips.clear(),
            Do::Go => {
                let a = self.island.as_mut().and_then(|i| i.flash.take()).and_then(|f| match f.0 { Flash::Msg(_, _, _, _, a) => a, _ => None });
                self.island_update();
                if let Some(a) = a { self.run(a); }
                return;
            }
        }
        if d == Do::Watch { self.isle.page = self.acts().iter().position(|a| *a == A::Watch).unwrap_or(0); }
        self.isle_beat();
        self.draw_bar();
    }

    // ---------- 绘制 ----------

    pub fn island_draw(&mut self) {
        let full = self.full;
        let level = self.level;
        let t = self.born.elapsed().as_secs_f32();
        let compact = self.island_compact();
        let vol = self.accent_fg();
        let (act, rest) = self.stage();
        let (acts, hh) = (self.acts(), self.isle_h());
        let page = acts.iter().position(|a| *a == act).unwrap_or(0);
        let (g, s, st, plugins) = (&self.g, self.scale, &self.isle, &self.plugins.list);
        let Some(i) = &mut self.island else { return };
        if full || i.cur.0 < 1.0 || (!i.visible() && !i.moving()) {
            if i.surf.shown.get() { i.surf.show(false); }
            return;
        }
        // 动画途中画布大小固定，避免每帧重建位图；稳定后缩到刚好
        let bub = if i.flash.is_none() && !i.open { rest.len() as f32 * (hh + 6.0) } else { 0.0 };
        let (cw, ch) = if i.moving() { i.canvas } else { i.cur };
        let (w, h) = (cw + 4.0 + 2.0 * bub, ch + 4.0);
        let top = self.cfg.bar && !self.cfg.low();
        let y = if top { self.cfg.bar_gap + (self.cfg.bar_h - compact.map(|_| hh).unwrap_or(28.0)) / 2.0 } else { 6.0 };
        let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
        i.surf.place(self.screen.left + (self.screen.right - self.screen.left - pw) / 2, self.screen.top + (y * s).round() as i32 - (2.0 * s) as i32, pw, ph);
        let r = R::new((w - i.cur.0) / 2.0, 2.0, i.cur.0, i.cur.1);
        let rad = (r.h / 2.0).min(30.0);
        media::get(|n| if i.cover.as_ref().map(|c| c.0) != Some(n.rev) { i.cover = Some((n.rev, n.cover.as_ref().and_then(|(k, px)| g.bitmap(*k, px)))); });
        let cover = i.cover.as_ref().and_then(|c| c.1.as_ref());
        let (white, dim, faint) = (rgba(0xFFFFFF, 1.0), rgba(0xFFFFFF, 0.6), rgba(0xFFFFFF, 0.18));
        let mouse = i.mouse;
        let mut hits: Vec<(R, Do)> = vec![];
        let art = |g: &Gfx, q: R, rad: f32| match cover { Some(b) => g.image_round(b, q, rad), None => { g.fill(q, rad, rgba(0x3A3A3C, 1.0)); g.glyph(0xE8D6, q, q.w * 0.5, dim); } };
        let ring = |g: &Gfx, q: R, v: f32, c: C| {
            let (x, y, k) = (q.x + q.w / 2.0, q.y + q.h / 2.0, q.w / 2.0 - 2.0);
            g.ring(x, y, k, 2.8, 1.0, faint);
            // 不确定进度时转圈
            if v < 0.0 { let a = t * 4.0; g.circle(x + k * a.sin(), y - k * a.cos(), 2.4, c); } else { g.ring(x, y, k, 2.8, v, c); }
        };
        let tint = |j: &Job| rgba(match j.state { 4 => RED, 8 => 0xFFD60A, _ => GREEN }, 1.0);
        let share = |v: Option<f32>| st.timer.map(|t| (v.unwrap_or(0.0) / t.1.max(1.0)).clamp(0.0, 1.0)).unwrap_or(0.0);
        // 活动的小图标：胶囊左端、旁边的小圆点共用
        let badge = |g: &Gfx, a: A, q: R| match a {
            A::Timer => { ring(g, q, share(st.left()), rgba(ORANGE, 1.0)); }
            A::Watch => g.glyph(0xE916, q, q.w * 0.66, rgba(ORANGE, 1.0)),
            A::Job(k) => ring(g, q, st.jobs[k].pct, tint(&st.jobs[k])),
            A::Shelf => g.glyph(0xE8B7, q, q.w * 0.64, rgba(0x64D2FF, 1.0)),
            A::Privacy => g.glyph(if st.cam.is_some() { 0xE714 } else { 0xE720 }, q, q.w * 0.62, rgba(if st.cam.is_some() { GREEN } else { ORANGE }, 1.0)),
            A::Tools => g.glyph(0xE823, q, q.w * 0.6, dim),
            A::Music(k) | A::Plug(k) => {
                let p = &plugins[k];
                let c = p.bar.color.map(|c| rgba(c, 1.0));
                if let Some(v) = p.bar.value { ring(g, q, v as f32 / 100.0, c.unwrap_or(vol)); }
                else if p.cover || p.bar.icon == 0 { art(g, q, q.w * 0.26); }
                else { g.glyph(p.bar.icon, q, q.w * 0.64, c.unwrap_or(white)); }
            }
        };
        let hist = plugins.iter().any(|p| p.on && p.place == Place::Island && p.feats.iter().any(|f| f == "hist"));
        let flash = i.flash.as_ref().map(|f| &f.0);
        let big = i.open && flash.is_none() && i.cur.1 > hh + 26.0;
        i.surf.draw(g, |g| {
            g.fill(r, rad, rgba(0, 0.97));
            g.stroke(r.inset(0.5), rad - 0.5, rgba(0xFFFFFF, 0.12), 1.0);
            // 其他活动
            if bub > 0.0 && !i.moving() {
                for (k, (at, a)) in rest.iter().enumerate() {
                    let q = R::new(r.x + r.w + 6.0 + k as f32 * (hh + 6.0), r.y, hh, hh);
                    g.fill(q, hh / 2.0, rgba(0, 0.97));
                    g.stroke(q.inset(0.5), hh / 2.0 - 0.5, rgba(0xFFFFFF, 0.12), 1.0);
                    badge(g, *a, q.inset(hh * 0.2));
                    hits.push((q, Do::Page(*at)));
                }
            }
            g.clip(Some(r));
            let btn = |g: &Gfx, hits: &mut Vec<(R, Do)>, q: R, t: &str, c: C, d: Do| {
                g.fill(q, q.h / 2.0, C { a: 0.22, ..c });
                if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, q.h / 2.0, faint); }
                g.text(t, q, 12.0, true, Al::C, c);
                hits.push((q, d));
            };
            let x = r.x + 18.0;
            if let Some(f) = flash {
                match f {
                    Flash::Msg(ic, c, t, sub, go) => {
                        let q = R::new(r.x + 8.0, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0);
                        g.fill(q, 14.0, rgba(*c, 0.24));
                        g.glyph(*ic, q, 14.0, rgba(*c, 1.0));
                        let tw = r.w - 58.0;
                        if sub.is_empty() { g.text(t, R::new(r.x + 44.0, r.y, tw, r.h), 12.5, true, Al::L, white); }
                        else {
                            g.text(t, R::new(r.x + 44.0, r.y + r.h / 2.0 - 18.0, tw, 18.0), 12.5, true, Al::L, white);
                            g.text(sub, R::new(r.x + 44.0, r.y + r.h / 2.0, tw, 17.0), 11.5, false, Al::L, dim);
                        }
                        if go.is_some() { hits.push((r, Do::Go)); }
                    }
                    _ => {
                        let (ic, v, label, c) = match f {
                            Flash::Volume(v, m) => (bar::vol_glyph(Some((*v, *m))), if *m { 0.0 } else { *v }, if *m { "静音".into() } else { format!("{:.0}%", v * 100.0) }, white),
                            Flash::Power(p, ac) => (if *ac { 0xE945 } else { 0xE83F }, *p as f32 / 100.0, format!("{p}%"), if *ac { rgba(GREEN, 1.0) } else { white }),
                            _ => return,
                        };
                        g.glyph(ic, R::new(r.x + 8.0, r.y, 24.0, r.h), 14.0, c);
                        let b = R::new(r.x + 40.0, r.y + r.h / 2.0 - 3.0, r.w - 92.0, 6.0);
                        g.fill(b, 3.0, rgba(0xFFFFFF, 0.22));
                        g.fill(R::new(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), 6.0), 3.0, c);
                        g.text(&label, R::new(r.x + r.w - 48.0, r.y, 38.0, r.h), 12.0, true, Al::R, white);
                    }
                }
            } else if big {
                let or = rgba(ORANGE, 1.0);
                match act {
                    A::Music(_) => { media::get(|n| {
                        art(g, R::new(x, r.y + 16.0, 58.0, 58.0), 12.0);
                        g.text(&n.title, R::new(x + 72.0, r.y + 18.0, r.w - 150.0, 22.0), 14.0, true, Al::L, white);
                        g.text(&n.artist, R::new(x + 72.0, r.y + 39.0, r.w - 150.0, 18.0), 12.0, false, Al::L, dim);
                        g.text(n.lyric().0.unwrap_or(""), R::new(x + 72.0, r.y + 58.0, r.w - 108.0, 18.0), 12.0, false, Al::L, vol);
                        bars(g, R::new(r.x + r.w - 42.0, r.y + 20.0, 22.0, 20.0), if n.playing { level } else { 0.0 }, t, vol);
                        let (pos, y) = (n.position(), r.y + 86.0);
                        let b = R::new(x + 40.0, y + 6.0, r.w - 116.0, 5.0);
                        g.fill(b, 2.5, rgba(0xFFFFFF, 0.22));
                        if n.dur > 0.0 {
                            g.fill(R::new(b.x, b.y, (b.w * (pos / n.dur) as f32).max(5.0), 5.0), 2.5, white);
                            g.text(&media::mmss(pos), R::new(x, y, 36.0, 17.0), 10.5, false, Al::L, dim);
                            g.text(&media::mmss(n.dur), R::new(r.x + r.w - 54.0, y, 36.0, 17.0), 10.5, false, Al::R, dim);
                        }
                        for (k, c) in [0xE892, if n.playing { 0xE769 } else { 0xE768 }, 0xE893].into_iter().enumerate() {
                            let q = R::new(r.x + r.w / 2.0 - 63.0 + k as f32 * 44.0, r.y + 108.0, 38.0, 38.0);
                            if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 19.0, faint); }
                            g.glyph(c, q, if k == 1 { 20.0 } else { 16.0 }, white);
                            hits.push((q, Do::Media(k as u8)));
                        }
                    }); }
                    A::Timer => {
                        ring(g, R::new(x, r.y + 20.0, 40.0, 40.0), share(st.left()), or);
                        g.glyph(0xE916, R::new(x, r.y + 20.0, 40.0, 40.0), 15.0, or);
                        g.text(&hms(st.left().unwrap_or(0.0).ceil()), R::new(x + 54.0, r.y + 14.0, 200.0, 34.0), 27.0, true, Al::L, white);
                        g.text(&format!("倒计时，共 {}", hms(st.timer.map(|t| t.1).unwrap_or(0.0))), R::new(x + 54.0, r.y + 46.0, 200.0, 18.0), 11.5, false, Al::L, dim);
                        let y = r.y + 74.0;
                        let paused = st.timer.is_some_and(|t| t.2.is_some());
                        for (k, (t, c, d)) in [(if paused { "继续" } else { "暂停" }, or, Do::Pause), ("+1 分钟", white, Do::Add(60)), ("+5 分钟", white, Do::Add(300)), ("取消", rgba(RED, 1.0), Do::Stop)].into_iter().enumerate() { btn(g, &mut hits, R::new(x + k as f32 * 85.0, y, 78.0, 28.0), t, c, d); }
                    }
                    A::Watch => {
                        g.glyph(0xE916, R::new(x, r.y + 20.0, 40.0, 40.0), 24.0, or);
                        g.text(&hms(st.passed().unwrap_or(0.0)), R::new(x + 54.0, r.y + 14.0, 200.0, 34.0), 27.0, true, Al::L, white);
                        g.text("秒表", R::new(x + 54.0, r.y + 46.0, 200.0, 18.0), 11.5, false, Al::L, dim);
                        let run = st.watch.is_some_and(|w| w.1.is_some());
                        btn(g, &mut hits, R::new(x, r.y + 74.0, 162.0, 28.0), if run { "暂停" } else { "继续" }, or, Do::Watch);
                        btn(g, &mut hits, R::new(x + 172.0, r.y + 74.0, 162.0, 28.0), "结束", rgba(RED, 1.0), Do::WatchStop);
                    }
                    A::Job(_) => {
                        g.text("正在进行", R::new(x, r.y + 8.0, 200.0, 20.0), 11.5, true, Al::L, dim);
                        for (k, j) in st.jobs.iter().take(4).enumerate() {
                            let q = R::new(r.x + 10.0, r.y + 30.0 + k as f32 * 42.0, r.w - 20.0, 38.0);
                            if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 12.0, rgba(0xFFFFFF, 0.10)); }
                            ring(g, R::new(q.x + 8.0, q.y + 6.0, 26.0, 26.0), j.pct, tint(j));
                            g.text(&j.name, R::new(q.x + 44.0, q.y, q.w - 130.0, 38.0), 13.0, true, Al::L, white);
                            g.text(&match j.state { 4 => "出错".to_string(), 8 => "已暂停".into(), 1 => "进行中".into(), _ => format!("{:.0}%", j.pct * 100.0) }, R::new(q.x + q.w - 90.0, q.y, 80.0, 38.0), 12.5, true, Al::R, tint(j));
                            hits.push((q, Do::Focus(j.win)));
                        }
                    }
                    A::Shelf => {
                        g.text(&format!("中转站，{} 个文件", st.shelf.len()), R::new(x, r.y + 8.0, 220.0, 22.0), 12.5, true, Al::L, white);
                        for (k, f) in st.shelf.iter().rev().take(4).enumerate() {
                            let q = R::new(r.x + 10.0, r.y + 32.0 + k as f32 * 28.0, r.w - 20.0, 26.0);
                            if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 8.0, rgba(0xFFFFFF, 0.10)); }
                            g.glyph(0xE8A5, R::new(q.x + 6.0, q.y, 22.0, 26.0), 12.0, rgba(0x64D2FF, 1.0));
                            g.text(&base(f), R::new(q.x + 32.0, q.y, q.w - 40.0, 26.0), 12.5, false, Al::L, white);
                            hits.push((q, Do::File(st.shelf.len() - 1 - k)));
                        }
                        let y = r.y + 36.0 + st.shelf.len().min(4) as f32 * 28.0;
                        btn(g, &mut hits, R::new(x, y, 162.0, 28.0), "全部复制", rgba(0x64D2FF, 1.0), Do::CopyFiles);
                        btn(g, &mut hits, R::new(x + 172.0, y, 162.0, 28.0), "清空", rgba(RED, 1.0), Do::ClearFiles);
                    }
                    A::Privacy => {
                        for (k, (ic, c, n, t)) in [(0xE714, GREEN, &st.cam, "正在使用摄像头"), (0xE720, ORANGE, &st.mic, "正在使用麦克风")].into_iter().filter(|x| x.2.is_some()).enumerate() {
                            let y = r.y + 8.0 + k as f32 * 34.0 + if st.cam.is_some() && st.mic.is_some() { 0.0 } else { 16.0 };
                            g.glyph(ic, R::new(x, y, 30.0, 34.0), 17.0, rgba(c, 1.0));
                            g.text(&format!("{} {t}", n.as_deref().unwrap_or("")), R::new(x + 42.0, y, r.w - 80.0, 34.0), 13.0, true, Al::L, white);
                        }
                    }
                    A::Plug(k) => {
                        badge(g, act, R::new(x, r.y + 22.0, 40.0, 40.0));
                        g.text(&plugins[k].bar.text, R::new(x + 54.0, r.y + 18.0, r.w - 90.0, 26.0), 15.0, true, Al::L, white);
                        g.text(if plugins[k].sub.is_empty() { &plugins[k].name } else { &plugins[k].sub }, R::new(x + 54.0, r.y + 44.0, r.w - 90.0, 18.0), 12.0, false, Al::L, dim);
                    }
                    A::Tools => {
                        let n = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                        g.text(&crate::config::fmt_time("HH:mm", &n), R::new(x, r.y + 10.0, 120.0, 34.0), 26.0, true, Al::L, white);
                        g.text(&crate::config::fmt_time("M月d日 ddd", &n), R::new(x + 86.0, r.y + 14.0, 200.0, 30.0), 12.5, false, Al::L, dim);
                        g.text("倒计时", R::new(x, r.y + 46.0, 100.0, 18.0), 11.0, false, Al::L, dim);
                        for (k, m) in [1u32, 5, 10, 25].into_iter().enumerate() { btn(g, &mut hits, R::new(x + k as f32 * 67.0, r.y + 66.0, 61.0, 28.0), &format!("{m} 分"), or, Do::Timer(m * 60)); }
                        btn(g, &mut hits, R::new(x + 268.0, r.y + 66.0, 66.0, 28.0), "秒表", white, Do::Watch);
                        let mut y = r.y + 100.0;
                        // 小标题、右侧的文字按钮、几行内容
                        let blue = rgba(0x64D2FF, 1.0);
                        let mut part = |g: &Gfx, t: &str, ic: u32, hint: &str, rows: Vec<(String, Do)>, acts: &[(&str, Do)]| {
                            g.fill(R::new(x, y, r.w - 36.0, 0.8), 0.0, rgba(0xFFFFFF, 0.10));
                            g.text(t, R::new(x, y + 6.0, 160.0, 20.0), 11.5, true, Al::L, dim);
                            if !rows.is_empty() {
                                for (k, (s, d)) in acts.iter().enumerate() {
                                    let q = R::new(r.x + r.w - 18.0 - (k + 1) as f32 * 58.0, y + 5.0, 54.0, 21.0);
                                    if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 10.5, faint); }
                                    g.text(s, q, 11.5, false, Al::C, blue);
                                    hits.push((q, *d));
                                }
                            }
                            y += 28.0;
                            if rows.is_empty() { g.text(hint, R::new(x, y - 1.0, r.w - 36.0, 18.0), 11.5, false, Al::L, rgba(0xFFFFFF, 0.42)); y += 20.0; }
                            for (s, d) in rows {
                                let q = R::new(r.x + 10.0, y, r.w - 20.0, 25.0);
                                if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 8.0, rgba(0xFFFFFF, 0.12)); }
                                g.glyph(ic, R::new(q.x + 6.0, q.y, 20.0, 25.0), 11.0, blue);
                                g.text(&s, R::new(q.x + 30.0, q.y, q.w - 38.0, 25.0), 12.5, false, Al::L, white);
                                hits.push((q, d));
                                y += 26.0;
                            }
                            y += 2.0;
                        };
                        if hist {
                            let v = st.clips.iter().take(4).enumerate().map(|(k, s)| (s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect(), Do::Clip(k))).collect();
                            part(g, "剪贴板", 0xE8C8, "复制过的文字会出现在这里", v, &[("清空", Do::ClearClips)]);
                        }
                        let n = st.shelf.len();
                        let v = st.shelf.iter().rev().take(3).enumerate().map(|(k, f)| (base(f), Do::File(n - 1 - k))).collect();
                        part(g, &if n > 3 { format!("文件暂存（共 {n} 个）") } else { "文件暂存".into() }, 0xE8A5, "把文件拖到这里，需要时再全部复制", v, &[("清空", Do::ClearFiles), ("全部复制", Do::CopyFiles)]);
                    }
                }
                // 页码
                if acts.len() > 1 {
                    let x0 = r.x + r.w / 2.0 - (acts.len() - 1) as f32 * 6.0;
                    for k in 0..acts.len() {
                        let cx = x0 + k as f32 * 12.0;
                        g.circle(cx, r.y + r.h - 8.0, 2.4, if k == page { white } else { rgba(0xFFFFFF, 0.3) });
                        hits.push((R::new(cx - 6.0, r.y + r.h - 16.0, 12.0, 16.0), Do::Page(k)));
                    }
                }
            } else {
                let q = R::new(r.x + r.h * 0.18, r.y + r.h * 0.18, r.h * 0.64, r.h * 0.64);
                let tx = r.x + r.h;
                let or = rgba(ORANGE, 1.0);
                let line = |g: &Gfx, s: &str, c: C, x: f32, e: f32| g.text(s, R::new(x, r.y, e - x, r.h), 12.5, true, Al::L, c);
                let e = r.x + r.w - 10.0;
                match act {
                    A::Tools => { let n = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }; g.text(&crate::config::fmt_time("HH:mm", &n), r, 12.5, true, Al::C, white); }
                    A::Timer => { badge(g, act, q); line(g, &hms(st.left().unwrap_or(0.0).ceil()), or, tx, e); }
                    A::Watch => { badge(g, act, q); line(g, &hms(st.passed().unwrap_or(0.0)), or, tx, e); }
                    A::Job(k) => { badge(g, act, q); line(g, &st.jobs[k].name, white, tx, e - 42.0); if st.jobs[k].pct >= 0.0 { g.text(&format!("{:.0}%", st.jobs[k].pct * 100.0), R::new(e - 42.0, r.y, 40.0, r.h), 12.0, true, Al::R, tint(&st.jobs[k])); } }
                    A::Shelf => { badge(g, act, q); line(g, &format!("{} 个文件", st.shelf.len()), white, tx, e); }
                    A::Privacy => { badge(g, act, q); line(g, st.cam.as_ref().or(st.mic.as_ref()).map(String::as_str).unwrap_or(""), white, tx, e); }
                    A::Music(k) | A::Plug(k) => {
                        let p = &plugins[k];
                        let lead = p.cover || p.bar.icon != 0 || p.bar.value.is_some();
                        if lead { badge(g, act, q); }
                        line(g, &p.bar.text, white, if lead { tx } else { r.x + 14.0 }, if p.anim { r.x + r.w - 32.0 } else { e });
                        if p.anim { bars(g, R::new(r.x + r.w - 28.0, r.y + r.h * 0.24, 17.0, r.h * 0.52), if media::playing() { level } else { 0.0 }, t, vol); }
                    }
                }
            }
            g.clip(None);
        });
        i.hits = hits;
    }
    /// 黑底上的强调色：太暗时提亮
    fn accent_fg(&self) -> C {
        let a = self.g.accent;
        C { r: a.r * 0.8 + 0.2, g: a.g * 0.8 + 0.2, b: a.b * 0.8 + 0.2, a: 1.0 }
    }

    // ---------- 鼠标 ----------

    pub fn island_move(&mut self, x: i32, y: i32) {
        let Some(i) = &mut self.island else { return };
        let m = i.surf.to_logical(x, y);
        let key = |i: &Island, m: Option<(f32, f32)>| m.and_then(|m| i.hits.iter().rfind(|h| h.0.has(m.0, m.1)).map(|h| h.1));
        let (was, first) = (key(i, i.mouse), i.mouse.is_none());
        i.mouse = Some(m);
        let redraw = key(i, i.mouse) != was;
        if first { self.timer(T_ISLE, if self.island.as_ref().is_some_and(|i| i.open) { 10 } else { 220 }); }
        if redraw { self.island_draw(); }
    }
    pub fn island_leave(&mut self) {
        if let Some(i) = &mut self.island { i.mouse = None; }
        self.timer(T_ISLE, 450);
    }
    /// 停留 → 展开；离开 → 收起
    pub fn island_settle(&mut self) {
        let Some(i) = &mut self.island else { return };
        // 尺寸变化时系统会误报离开，以光标实际位置为准
        let mut p = POINT::default();
        unsafe { let _ = GetCursorPos(&mut p); }
        let s = &i.surf;
        let over = i.mouse.is_some() || (i.open && p.x >= s.x && p.x < s.x + s.w && p.y >= s.y && p.y < s.y + s.h);
        // 停在小圆点上：等点击，不展开主活动
        let dot = !i.open && i.flash.is_none() && i.mouse.is_some_and(|m| i.hits.iter().any(|h| h.0.has(m.0, m.1) && matches!(h.1, Do::Page(_))));
        if over != i.open && !dot && i.flash.is_none() { i.open = over; self.island_update(); self.anim(); }
        if over && self.island.as_ref().is_some_and(|i| i.mouse.is_none()) { self.timer(T_ISLE, 450); }
    }
    /// 滚轮切换活动
    pub fn island_wheel(&mut self, d: i32) {
        let n = self.acts().len();
        let last = if self.island.as_ref().is_some_and(|i| i.open) || n == 1 { n } else { n - 1 };
        let k = self.isle.page.min(last - 1);
        self.isle_do(Do::Page(if d < 0 { (k + 1) % last } else { (k + last - 1) % last }));
    }
    pub fn is_isle(&self, h: isize) -> bool { self.island.as_ref().is_some_and(|i| i.surf.hwnd.0 as isize == h) }
    pub fn island_up(&mut self, b: u8, x: i32, y: i32) {
        let Some(i) = &self.island else { return };
        let m = i.surf.to_logical(x, y);
        let hit = i.hits.iter().rfind(|h| h.0.has(m.0, m.1)).map(|h| h.1);
        match (b, hit) {
            (0, Some(d)) => self.isle_do(d),
            (1, _) => if let Some(k) = self.plugins.list.iter().position(|p| p.on && p.place == Place::Island) {
                let mut m = vec![popup::mi("倒计时 5 分钟", Act::Isle(Do::Timer(300))), popup::mi("倒计时 25 分钟", Act::Isle(Do::Timer(1500))), popup::mi("秒表", Act::Isle(Do::Watch)), popup::sep()];
                m.extend(self.plugin_menu(k));
                let w = (self.screen.right - self.screen.left) as f32 / self.scale;
                // 顶栏在底部时菜单也要出现在岛的下面
                let at = if self.cfg.low() { popup::At::Point(w / 2.0 - 100.0, 44.0) } else { popup::At::Below(w / 2.0 - 100.0) };
                self.toggle(popup::Kind::Menu(m), at);
            },
            _ => {}
        }
    }
}

/// 自检：布置各种活动
#[cfg(feature = "shot")]
pub fn stage_for(a: &mut App, k: &str) {
    a.isle = Isle::default();
    match k {
        "timer" => a.isle_do(Do::Timer(1500)),
        "watch" => a.isle_do(Do::Watch),
        "jobs" => a.isle.jobs = vec![Job { win: 0, name: "示例浏览器".into(), pct: 0.64, state: 2 }, Job { win: 0, name: "示例安装程序".into(), pct: 0.3, state: 8 }],
        "shelf" => a.isle.shelf = vec!["C:\\示例\\报告.docx".into(), "C:\\示例\\照片.png".into()],
        "mic" => (a.isle.mic, a.isle.cam) = (Some("示例会议".into()), Some("示例会议".into())),
        "msg" => a.say(0xE7F6, 0x64D2FF, "示例蓝牙耳机", "声音已切换到此设备"),
        "all" => { a.isle_do(Do::Timer(300)); a.isle.jobs = vec![Job { win: 0, name: "示例浏览器".into(), pct: 0.64, state: 2 }]; a.isle.shelf = vec!["C:\\示例\\报告.docx".into()]; }
        _ => {}
    }
    a.island_update();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock() {
        assert_eq!((hms(65.2), hms(3700.0), hms(-1.0)), ("1:05".into(), "1:01:40".into(), "0:00".into()));
        assert_eq!(base("C:\\a\\b.txt"), "b.txt");
        let mut s = Isle { timer: Some((Instant::now() + std::time::Duration::from_secs(60), 60.0, None)), ..Default::default() };
        assert!(s.running() && s.left().unwrap() > 59.0);
        s.timer.as_mut().unwrap().2 = Some(12.0);
        assert!(!s.running() && s.left() == Some(12.0));
    }
}
