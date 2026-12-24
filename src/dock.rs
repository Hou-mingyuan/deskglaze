//! Dock：放大动画、运行指示、进度 / 角标、拖拽排序、自动隐藏
use crate::app::*;
use crate::config::{Opts, Pin, CLEAR};
use crate::gfx::*;
use crate::popup::*;
use crate::tasks;
use crate::*;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum K { Apps, App, Sep, Bin, Plug, Prefs }

#[derive(Clone, Debug)]
pub struct Item { pub k: K, pub key: String, pub name: String, pub target: String, pub args: String, pub icon: String, pub pinned: bool, pub wins: Vec<isize>, pub exe: String, pub aumid: String }
impl Item {
    /// 图标缓存键：自定义图标换了文件就换键
    fn icon_key(&self) -> std::borrow::Cow<'_, str> { if self.icon.is_empty() { (&self.key).into() } else { format!("{}#{}", self.key, self.icon).into() } }
}

pub struct Drag { pub key: String, start: (f32, f32), pos: (f32, f32), on: bool }

pub struct Dock {
    pub surf: Surface,
    pub sensor: Surface,
    pub items: Vec<Item>,
    /// 运行中但按设置不显示的应用（顶栏仍要用到名称）
    pub others: Vec<Item>,
    /// 鼠标（逻辑坐标）；None 表示不在 Dock 上
    pub mouse: Option<(f32, f32)>,
    last_x: f32,
    amp: f32,
    hide: f32,
    pub dirty: bool,
    bounce: HashMap<String, Instant>,
    pub drag: Option<Drag>,
    rects: Vec<R>,
    pub plate: R,
    last: Instant,
    pub bin_full: bool,
    /// 实际显示的图标大小（条目过多时小于设置值）
    icon: f32,
    gap: f32,
    /// 悬停计时器是否在走
    pub armed: bool,
    cover: Option<(u64, Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>)>,
    wheel: Instant,
}

const PAD: f32 = 7.0;
const FOOT: f32 = 9.0;
const SEP: f32 = 13.0;

impl Dock {
    pub fn new(g: &Gfx, scale: f32) -> windows::core::Result<Dock> {
        let surf = Surface::new(g, SURF_CLASS, false, scale)?;
        unsafe {
            DragAcceptFiles(surf.hwnd, true);
            for m in [WM_DROPFILES, 0x49] { let _ = ChangeWindowMessageFilterEx(surf.hwnd, m, MSGFLT_ALLOW, None); }
        }
        Ok(Dock {
            surf, sensor: Surface::bare(SURF_CLASS, false, scale)?, items: vec![], others: vec![], mouse: None, last_x: 0.0, amp: 0.0, hide: 0.0, dirty: true,
            bounce: HashMap::new(), drag: None, rects: vec![], plate: R::default(), last: Instant::now(), bin_full: false, icon: 48.0, gap: 6.0, armed: false, cover: None, wheel: Instant::now(),
        })
    }
    fn plate_h(c: &Opts) -> f32 { c.icon + PAD + FOOT + c.dock_h }
    /// 需要向系统申请保留的高度
    pub fn reserve(&self, c: &Opts) -> f32 { Self::plate_h(c) + c.margin + c.margin.min(6.0) }
    fn size(k: K, c: &Opts) -> f32 { if k == K::Sep { SEP } else { c.icon + c.gap } }
    fn base(&self, c: &Opts) -> f32 { self.items.iter().map(|i| Self::size(i.k, c)).sum::<f32>() }
    /// 静止时底板宽度：内容宽度与「最小宽度」设置取大者
    fn rest(base: f32, c: &Opts, sw: f32) -> f32 { (base + 2.0 * PAD).max(sw * c.dock_w / 100.0).min(sw) }

    pub fn moving(&self, c: &Opts) -> bool {
        self.amp != self.amp_to(c) || self.hide != self.hide_to(c) || !self.bounce.is_empty()
    }
    fn amp_to(&self, c: &Opts) -> f32 { if c.magnify && self.mouse.is_some() && self.drag.as_ref().is_none_or(|d| !d.on) { 1.0 } else { 0.0 } }
    fn hide_to(&self, c: &Opts) -> f32 { if c.autohide && self.mouse.is_none() && self.drag.is_none() { 1.0 } else { 0.0 } }

    pub fn step(&mut self, c: &Opts) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let go = |v: f32, to: f32, t: f32| { let n = v + (to - v) * (1.0 - (-dt / t).exp()); if (n - to).abs() < 0.004 { to } else { n } };
        self.amp = go(self.amp, self.amp_to(c), 0.05);
        self.hide = go(self.hide, self.hide_to(c), 0.07);
        self.bounce.retain(|_, t| t.elapsed().as_secs_f32() < 1.8);
        self.dirty = true;
    }
    pub fn bounce(&mut self, k: &str) { self.bounce.insert(k.into(), Instant::now()); self.dirty = true; }

    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let top = self.rects.iter().map(|r| r.y).fold(f32::MAX, f32::min).min(self.plate.y);
        if y < top { return None; }
        self.rects.iter().position(|r| x >= r.x - self.gap / 2.0 && x < r.x + r.w + self.gap / 2.0).filter(|&i| self.items.get(i).is_some_and(|i| i.k != K::Sep))
    }
    pub fn center(&self, i: usize) -> f32 { self.rects.get(i).map(|r| r.x + r.w / 2.0).unwrap_or(0.0) }
    pub fn top(&self) -> f32 { self.plate.y }
    pub fn cursor_over(&self) -> bool {
        let mut p = POINT::default();
        unsafe { let _ = GetCursorPos(&mut p); }
        let s = &self.surf;
        let y = s.y + (self.plate.y.min(s.h as f32 / s.scale - 8.0) * s.scale) as i32;
        p.x >= s.x && p.x < s.x + s.w && p.y >= y && p.y <= s.y + s.h
    }
}

/// 鼠标附近按余弦放大；返回每项宽度倍率。纯函数，便于测试
pub fn magnify(sizes: &[f32], mx: f32, amp: f32, mag: f32, range: f32) -> (Vec<f32>, f32) {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(sizes.len());
    let (mut mapped, mut acc) = (None, 0.0);
    for &s in sizes {
        let d = ((x + s / 2.0 - mx) / range).abs().min(1.0);
        let f = (d * std::f32::consts::FRAC_PI_2).cos().powi(2);
        let k = 1.0 + amp * (mag - 1.0) * f;
        if mapped.is_none() && mx < x + s { mapped = Some(acc + (mx - x).max(0.0) * k + (mx - x).min(0.0)); }
        out.push(k);
        acc += s * k;
        x += s;
    }
    // 使鼠标下的点保持不动
    let off = mx - mapped.unwrap_or(acc + (mx - x));
    (out, off)
}

/// 标题里的未读数，如「(12) 收件箱」
pub fn unread(t: &str) -> Option<String> {
    let r = t.strip_prefix('(').or_else(|| t.strip_prefix('（'))?;
    let n: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = &r[n.len()..];
    let plus = rest.starts_with('+');
    let rest = rest.trim_start_matches('+');
    (!n.is_empty() && n.len() < 5 && n != "0" && (rest.starts_with(')') || rest.starts_with('）'))).then(|| if plus || n.len() > 2 { "99+".into() } else { n })
}

impl App {
    /// 固定项 + 运行中的窗口 → Dock 条目
    pub fn sync_dock(&mut self) {
        let mut old = std::mem::take(&mut self.dock.items);
        old.append(&mut self.dock.others);
        let mk = |k, name: &str, key: &str| Item { k, key: key.into(), name: name.into(), target: String::new(), args: String::new(), icon: String::new(), pinned: true, wins: vec![], exe: String::new(), aumid: String::new() };
        let mut v = vec![];
        if self.cfg.apps_button { v.push(mk(K::Apps, "应用程序", "#apps")); }
        for p in &self.cfg.pins {
            let key = old.iter().find(|i| i.k == K::App && i.target == p.target).map(|i| i.key.clone()).unwrap_or_else(|| tasks::target_key(&p.target));
            v.push(Item { target: p.target.clone(), args: p.args.clone(), icon: p.icon.clone(), ..mk(K::App, &p.name, &key) });
        }
        let mut running = vec![];
        for w in &self.wins {
            let hit = v.iter_mut().chain(running.iter_mut()).find(|i: &&mut Item| i.k == K::App && i.key == w.key);
            match hit {
                Some(i) => { i.wins.push(w.hwnd); if i.exe.is_empty() { i.exe = w.exe.clone(); i.aumid = w.aumid.clone(); } }
                None => {
                    let target = if w.aumid.contains('!') { format!("shell:AppsFolder\\{}", w.aumid) } else { w.exe.clone() };
                    let name = old.iter().find(|i| i.key == w.key).map(|i| i.name.clone())
                        .or_else(|| if w.key.contains('|') { Some(w.title.clone()) } else { tasks::display_name(&target) })
                        .filter(|s| !s.is_empty()).unwrap_or_else(|| w.title.clone());
                    running.push(Item { k: K::App, key: w.key.clone(), name, target, args: String::new(), icon: String::new(), pinned: false, wins: vec![w.hwnd], exe: w.exe.clone(), aumid: w.aumid.clone() });
                }
            }
        }
        // 新出现的应用排在后面，已有的保持顺序
        running.sort_by_key(|r| old.iter().position(|o| o.key == r.key).unwrap_or(usize::MAX));
        for r in v.iter().chain(running.iter()) { if !r.wins.is_empty() && old.iter().any(|o| o.key == r.key && o.wins.is_empty()) { self.dock.bounce.remove(&r.key); } }
        if !self.cfg.show_running { self.dock.others = std::mem::take(&mut running); }
        if !running.is_empty() { if !v.is_empty() { v.push(mk(K::Sep, "", "#sep1")); } v.extend(running); }
        // 设置窗口打开或最小化时占一个位置，点它还原
        if self.prefs_mut().is_some() { v.push(mk(K::Prefs, "Dock 设置", "#prefs")); }
        let plugs: Vec<Item> = self.plugins.at(plugin::Place::Dock).map(|p| Item { target: p.id.clone(), ..mk(K::Plug, &p.name, &format!("#plug:{}", p.id)) }).collect();
        if !plugs.is_empty() { if !v.is_empty() { v.push(mk(K::Sep, "", "#sep3")); } v.extend(plugs); }
        if self.cfg.show_bin {
            if !v.is_empty() { v.push(mk(K::Sep, "", "#sep2")); }
            self.dock.bin_full = tasks::bin_full();
            v.push(mk(K::Bin, "回收站", "#bin"));
        }
        let live: Vec<String> = v.iter().map(|i| i.icon_key().into_owned()).collect();
        self.dock.items = v;
        // 释放已关闭应用的图标
        self.icons.retain(|k| k.starts_with("bin:") || live.iter().any(|l| l == k));
        self.layout_dock();
    }

    pub fn layout_dock(&mut self) {
        let mut c = self.cfg.o;
        let sw = (self.screen.right - self.screen.left) as f32 / self.scale;
        let extra = |c: &Opts| if c.magnify { (c.mag_scale - 1.0) * c.icon * 4.0 } else { 0.0 };
        let width = |c: &Opts, d: &Dock| (d.base(c) + extra(c) + 2.0 * PAD + 40.0).max(260.0);
        // 太多图标时自动缩小，避免超出屏幕
        while width(&c, &self.dock) > sw && c.icon > 24.0 { c.icon -= 2.0; }
        self.dock.icon = c.icon;
        self.dock.gap = c.gap;
        let c = &c;
        let rest = Dock::rest(self.dock.base(c), c, sw);
        let w = width(c, &self.dock).max(rest + 24.0);
        let h = c.icon * if c.magnify { c.mag_scale } else { 1.0 } + PAD + FOOT + c.dock_h + c.margin + 44.0;
        let (pw, ph) = ((w.min(sw) * self.scale).round() as i32, (h * self.scale).round() as i32);
        // 底板在窗口内居中；靠边对齐时窗口可以略微伸出屏幕
        let side = ((pw as f32 / self.scale - rest) / 2.0 - c.margin.max(4.0)) * self.scale;
        let x = match c.align { 0 => self.screen.left - side as i32, 2 => self.screen.right - pw + side as i32, _ => self.screen.left + (self.screen.right - self.screen.left - pw) / 2 };
        self.dock.surf.place(x, self.screen.bottom - ph, pw, ph);
        if c.autohide {
            let hpx = 3;
            self.dock.sensor.place(x, self.screen.bottom - hpx, pw, hpx);
            self.dock.sensor.draw(&self.g, |g| g.fill(R::new(0.0, 0.0, 9999.0, 10.0), 0.0, rgba(0, 0.02)));
        } else if self.dock.sensor.shown.get() { self.dock.sensor.show(false); }
        self.dock.dirty = true;
    }

    pub fn draw_dock(&mut self) {
        self.dock.dirty = false;
        if self.full { return; }
        let mut c = self.cfg.o;
        c.icon = self.dock.icon;
        let s = self.scale;
        let (w, h) = (self.dock.surf.w as f32 / s, self.dock.surf.h as f32 / s);
        let slide = self.dock.hide * (h + 4.0);
        let ph = Dock::plate_h(&c);
        let py = h - c.margin - ph + slide;
        let foot = FOOT + c.dock_h / 2.0;
        if let Some(m) = self.dock.mouse { self.dock.last_x = m.0; }
        let sizes: Vec<f32> = self.dock.items.iter().map(|i| Dock::size(i.k, &c)).collect();
        let base: f32 = sizes.iter().sum();
        let left = (w - base) / 2.0;
        let mx = (self.dock.last_x - left).clamp(0.0, base);
        let (ks, off) = magnify(&sizes, mx, self.dock.amp, c.mag_scale, c.icon * 2.8);
        let total: f32 = sizes.iter().zip(&ks).map(|(s, k)| s * k).sum();
        // 放大时不超出屏幕左右边缘
        let (lo, hi) = ((self.screen.left - self.dock.surf.x) as f32 / s + PAD + 2.0, (self.screen.right - self.dock.surf.x) as f32 / s - PAD - 2.0);
        let mut x = (left + off).min(hi - total).max(lo);
        let x0 = x;
        let mut rects = vec![];
        for (i, k) in ks.iter().enumerate() {
            let cw = sizes[i] * k;
            if self.dock.items[i].k == K::Sep { rects.push(R::new(x, py, cw, ph)); } else {
                let sz = c.icon * k;
                rects.push(R::new(x + (cw - sz) / 2.0, py + ph - foot - sz, sz, sz));
            }
            x += cw;
        }
        let half = Dock::rest(base, &c, (self.screen.right - self.screen.left) as f32 / s) / 2.0;
        let (pl, pr) = ((x0 - PAD).min(w / 2.0 - half), (x + PAD).max(w / 2.0 + half));
        let plate = R::new(pl, py, pr - pl, ph);
        self.dock.rects = rects.clone();
        self.dock.plate = plate;
        let rad = ph * c.radius;
        self.dock.surf.glass((self.dock.hide < 0.98 && c.style < CLEAR).then_some(plate), rad, c.blur);
        let hover = self.dock.mouse.and_then(|m| self.dock.at(m.0, m.1));
        let menu_open = self.pop.is_some();
        let tk = tray::TASKS.lock().unwrap().clone();
        let icon_px = ((c.icon * if c.magnify { c.mag_scale } else { 1.0 }) * s).ceil().max(64.0) as i32;
        let imgs: Vec<_> = self.dock.items.iter().map(|i| match i.k {
            K::App => self.icons.get(&i.icon_key(), if i.icon.is_empty() { &i.target } else { &i.icon }, i.wins.first().copied().unwrap_or(0), icon_px),
            K::Bin => { let t = if self.dock.bin_full { "bin:1" } else { "bin:0" }; self.icons.get(t, t, 0, icon_px) }
            _ => None,
        }).collect();
        if self.plugins.at(plugin::Place::Dock).any(|p| p.cover) {
            let d = &mut self.dock;
            if media::get(|n| if d.cover.as_ref().map(|c| c.0) != Some(n.rev) { d.cover = Some((n.rev, n.cover.as_ref().and_then(|(k, px)| self.g.bitmap(*k, px)))); }).is_none() { d.cover = None; }
        } else { self.dock.cover = None; }
        let plugins = &self.plugins.list;
        let (ox, oy) = (self.dock.surf.x - self.screen.left, self.dock.surf.y - self.screen.top);
        let Dock { surf, items, bounce, drag, cover, .. } = &mut self.dock;
        let (wins, flash, fg_win) = (&self.wins, &self.flash, self.fg);
        surf.draw(&self.g, |g| {
            if slide > h { return; }
            g.origin.set(Some((ox, oy, s)));
            g.plate(plate, rad, (c.style, c.alpha));
            g.origin.set(None);
            for (i, it) in items.iter().enumerate() {
                let mut r = rects[i];
                if it.k == K::Sep {
                    g.fill(R::new(r.x + r.w / 2.0 - 0.5, py + 9.0, 1.0, ph - 18.0), 0.0, g.line());
                    continue;
                }
                if let Some(t) = bounce.get(&it.key) {
                    let t = t.elapsed().as_secs_f32();
                    r.y -= (t * std::f32::consts::PI / 0.6).sin().abs() * c.icon * 0.38 * (1.0 - t / 2.2);
                }
                let mut op = 1.0;
                if let Some(d) = drag.as_ref().filter(|d| d.on && d.key == it.key) {
                    r.x = d.pos.0 - r.w / 2.0;
                    r.y = (d.pos.1 - r.h / 2.0).max(0.0);
                    op = 0.75;
                }
                if it.k == K::Apps { apps_icon(g, r); }
                else if it.k == K::Prefs { prefs_icon(g, r); }
                else if it.k == K::Plug { if let Some(p) = plugins.iter().find(|p| p.id == it.target) { widget(g, r, p, cover.as_ref().and_then(|c| c.1.as_ref())); } }
                else if let Some(b) = &imgs[i] { g.image(b, r, op); }
                else {
                    // 图标还在加载或缺失：首字占位
                    g.fill(r.inset(r.w * 0.08), r.w * 0.22, rgba(0x8E8E93, 0.9));
                    let ch: String = it.name.chars().take(1).collect();
                    g.text(&ch, r, r.h * 0.45, true, Al::C, rgba(0xFFFFFF, 1.0));
                }
                // 运行指示点；前台应用更醒目
                if !it.wins.is_empty() || it.k == K::Prefs {
                    let on = it.wins.contains(&fg_win);
                    let cx = r.x + r.w / 2.0;
                    let y = py + ph - c.dock_h / 2.0 - 4.6;
                    g.circle(cx, y, if on { 2.2 } else { 1.9 }, if on { g.fg() } else { g.fg2() });
                }
                // 进度条
                let p = it.wins.iter().filter_map(|h| tk.get(h)).find(|t| t.state != 0);
                if let Some(p) = p {
                    let b = R::new(r.x + r.w * 0.12, r.y + r.h * 0.80, r.w * 0.76, 5.0);
                    g.fill(b, 2.5, rgba(0, 0.55));
                    let f = if p.state == 1 { 1.0 } else { (p.progress as f32 / 65534.0).clamp(0.03, 1.0) };
                    let col = match p.state { 4 => rgba(0xFF453A, 1.0), 8 => rgba(0xFFD60A, 1.0), _ => rgba(0x32D74B, 1.0) };
                    g.fill(R::new(b.x + 1.0, b.y + 1.0, (b.w - 2.0) * f, 3.0), 1.5, col);
                }
                // 角标：标题未读数 > 应用设置的叠加图标 / 请求注意
                let n = it.wins.iter().filter_map(|h| wins.iter().find(|w| w.hwnd == *h)).find_map(|w| unread(&w.title));
                let dot = it.wins.iter().any(|h| flash.contains(h) || tk.get(h).is_some_and(|t| t.overlay));
                if n.is_some() || dot {
                    let bh = (r.h * 0.34).clamp(13.0, 22.0);
                    let t = n.unwrap_or_default();
                    let bw = if t.is_empty() { bh * 0.62 } else { (g.width(&t, bh * 0.66, true) + bh * 0.55).max(bh) };
                    let bh = if t.is_empty() { bw } else { bh };
                    let b = R::new(r.x + r.w - bw * 0.8, r.y - bh * 0.1, bw, bh);
                    g.fill(b, bh / 2.0, rgba(0xFF3B30, 1.0));
                    g.text(&t, b, bh * 0.66, true, Al::C, rgba(0xFFFFFF, 1.0));
                }
            }
            // 名称气泡
            let tip = match drag.as_ref().filter(|d| d.on) {
                Some(d) if d.pos.1 < py - 24.0 => items.iter().position(|i| i.key == d.key && i.pinned).map(|i| (i, "移除".to_string())),
                Some(_) => None,
                None => hover.filter(|_| !menu_open && c.labels).map(|i| (i, items[i].name.clone())),
            };
            if let Some((i, t)) = tip {
                let tw = g.width(&t, 13.0, false).min(300.0);
                let cx = (rects[i].x + rects[i].w / 2.0).clamp(tw / 2.0 + 16.0, w - tw / 2.0 - 16.0);
                let b = R::new(cx - tw / 2.0 - 11.0, (rects[i].y - 36.0).max(2.0), tw + 22.0, 26.0);
                let q = g.soft(8.0).min(13.0);
                g.fill(b, q, if g.dark { rgba(0x323235, 0.96) } else { rgba(0xFAFAFC, 0.96) });
                g.stroke(b.inset(0.5), q, if g.dark { rgba(0xFFFFFF, 0.20) } else { rgba(0, 0.10) }, 0.8);
                g.text(&t, R::new(b.x + 11.0, b.y, tw + 1.0, b.h), 13.0, false, Al::L, g.fg());
            }
        });
    }

    // ---------- 交互 ----------

    pub fn dock_move(&mut self, x: i32, y: i32) {
        let p = self.dock.surf.to_logical(x, y);
        let was = self.dock.mouse.and_then(|m| self.dock.at(m.0, m.1));
        self.dock.mouse = Some(p);
        self.dock.dirty = true;
        if let Some(d) = &mut self.dock.drag {
            d.pos = p;
            if !d.on && ((d.start.0 - p.0).abs() + (d.start.1 - p.1).abs()) > 8.0 { d.on = true; self.close_pop(); }
            if self.dock.drag.as_ref().is_some_and(|d| d.on) { self.reorder(); return; }
        }
        let now = self.dock.at(p.0, p.1);
        if now != was {
            if matches!(self.pop, Some(Popup { kind: Kind::Preview(_), .. })) { self.hover_preview(); } else { self.dock.armed = true; self.timer(T_HOVER, 420); }
        } else if self.pop.is_none() && !self.dock.armed && self.cfg.previews && now.is_some_and(|i| !self.dock.items[i].wins.is_empty()) {
            // 点击会取消计时；鼠标没离开图标也要能再次弹出
            self.dock.armed = true;
            self.timer(T_HOVER, 700);
        }
    }

    pub fn hover_preview(&mut self) {
        if !self.cfg.previews { return; }
        let i = self.dock.mouse.and_then(|m| self.dock.at(m.0, m.1));
        if self.pop.as_ref().is_some_and(|p| !matches!(p.kind, Kind::Preview(_))) { return; }
        let Some(i) = i else { return };
        let it = &self.dock.items[i];
        if it.k != K::App || it.wins.is_empty() { if self.pop.is_some() { self.close_pop(); } return; }
        if matches!(&self.pop, Some(Popup { kind: Kind::Preview(k), .. }) if *k == it.key) { return; }
        let at = self.above(i);
        self.open(Kind::Preview(it.key.clone()), at);
    }

    /// Dock 第 i 项上方的弹出位置（屏幕逻辑坐标）
    pub fn above(&self, i: usize) -> At {
        let s = self.scale;
        let x = (self.dock.surf.x - self.screen.left) as f32 / s + self.dock.center(i);
        let icon = self.dock.icon * if self.cfg.magnify { self.cfg.mag_scale } else { 1.0 };
        At::Above(x, icon + PAD + FOOT + self.cfg.dock_h / 2.0 + self.cfg.margin + 6.0)
    }

    fn reorder(&mut self) {
        let Some(d) = &self.dock.drag else { return };
        let Some(from) = self.dock.items.iter().position(|i| i.key == d.key) else { return };
        if self.dock.items[from].k != K::App || d.pos.1 < self.dock.top() - 30.0 { return; }
        // 只在同一区段内交换；未固定的应用拖进固定区即固定
        let to = self.dock.rects.iter().position(|r| d.pos.0 >= r.x && d.pos.0 < r.x + r.w);
        if let Some(to) = to {
            if to != from && self.dock.items[to].k == K::App {
                let pin = self.dock.items[to].pinned;
                // 固定项不会因为划过「运行中」区域而被取消固定（向上拖出 Dock 才是移除）
                if self.dock.items[from].pinned && !pin { return; }
                let mut it = self.dock.items.remove(from);
                it.pinned = pin;
                self.dock.items.insert(to, it);
            }
        }
    }

    pub fn dock_down(&mut self, b: u8, x: i32, y: i32) {
        let p = self.dock.surf.to_logical(x, y);
        let i = self.dock.at(p.0, p.1);
        if !matches!(self.pop, Some(Popup { kind: Kind::Preview(_), .. })) || b == 1 { self.close_pop(); }
        if b == 0 {
            if let Some(i) = i {
                self.dock.drag = Some(Drag { key: self.dock.items[i].key.clone(), start: p, pos: p, on: false });
                unsafe { SetCapture(self.dock.surf.hwnd); }
            }
        }
    }

    pub fn dock_up(&mut self, b: u8, x: i32, y: i32) {
        unsafe { let _ = ReleaseCapture(); }
        let p = self.dock.surf.to_logical(x, y);
        if let Some(d) = self.dock.drag.take() {
            if d.on {
                if p.1 < self.dock.top() - 24.0 { self.cfg.pins.retain(|q| self.dock.items.iter().any(|i| i.key != d.key && i.target == q.target)); } else { self.save_pins(); }
                self.cfg.save();
                self.sync_dock();
                if !self.dock.plate.has(p.0, p.1) { self.dock.mouse = None; }
                return;
            }
        }
        let Some(i) = self.dock.at(p.0, p.1) else {
            // 空白处右键：Dock 自身的菜单
            if b == 1 && self.dock.plate.has(p.0, p.1) {
                let x = (self.dock.surf.x - self.screen.left) as f32 / self.scale + p.0;
                self.open(Kind::Menu(self.dock_self_menu()), At::Above(x, self.dock.reserve(&self.cfg)));
            }
            return;
        };
        self.untimer(T_HOVER);
        self.dock.armed = false;
        match b {
            1 => { let m = self.dock_menu(i); let at = self.above(i); self.open(Kind::Menu(m), at); }
            2 => {
                let it = self.dock.items[i].clone();
                match self.cfg.middle {
                    _ if it.k != K::App => {}
                    0 => self.start_app(&it),
                    1 => if let Some(h) = self.mru.iter().find(|h| it.wins.contains(h)).or(it.wins.first()) { self.win_close(*h) },
                    _ => {}
                }
            }
            _ => self.dock_click(i),
        }
    }

    pub fn save_pins(&mut self) {
        self.cfg.pins = self.dock.items.iter().filter(|i| i.k == K::App && i.pinned && !i.target.is_empty()).map(|i| Pin { name: i.name.clone(), target: i.target.clone(), args: i.args.clone(), icon: i.icon.clone() }).collect();
    }

    /// 设置固定项的自定义图标；空字符串恢复默认
    pub fn set_icon(&mut self, key: &str, file: String) {
        let Some(i) = self.dock.items.iter_mut().find(|i| i.key == key && i.pinned) else { return };
        i.icon = file;
        self.save_pins();
        self.cfg.save();
        self.sync_dock();
    }

    /// 滚轮在同一应用的窗口间切换
    pub fn dock_wheel(&mut self, d: i32) {
        if !self.cfg.wheel || self.dock.wheel.elapsed().as_millis() < 160 { return; }
        let Some(i) = self.dock.mouse.and_then(|m| self.dock.at(m.0, m.1)) else { return };
        let w = &self.dock.items[i].wins;
        if w.is_empty() { return; }
        let n = w.len();
        let to = match w.iter().position(|h| *h == self.fg) { Some(k) => (k + if d < 0 { 1 } else { n - 1 }) % n, None => 0 };
        self.dock.wheel = Instant::now();
        self.win_show(w[to]);
    }

    pub fn start_app(&mut self, it: &Item) {
        if self.cfg.bounce { self.dock.bounce(&it.key); }
        tasks::launch(&it.target, &it.args);
    }

    pub fn dock_click(&mut self, i: usize) {
        let it = self.dock.items[i].clone();
        match it.k {
            K::Apps => { let at = self.above(i); self.toggle(Kind::Apps, at); }
            K::Bin => { self.close_pop(); tasks::launch("shell:RecycleBinFolder", ""); }
            K::Sep => {}
            K::Prefs => { self.close_pop(); self.prefs_click(); }
            K::Plug => { let (m, at) = (self.dock_menu(i), self.above(i)); self.toggle(Kind::Menu(m), at); }
            K::App => {
                self.close_pop();
                if it.wins.is_empty() || unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { return self.start_app(&it); }
                let act = it.wins.contains(&self.fg) && !unsafe { IsIconic(tasks::hw(self.fg)) }.as_bool();
                if act && it.wins.len() == 1 { if self.cfg.click_min { self.win_min(self.fg); } }
                else if act {
                    // 多窗口：依次切换
                    let k = it.wins.iter().position(|h| *h == self.fg).unwrap_or(0);
                    self.win_show(it.wins[(k + 1) % it.wins.len()]);
                } else {
                    let h = self.mru.iter().find(|h| it.wins.contains(h)).or(it.wins.first()).copied();
                    if let Some(h) = h { self.win_show(h); }
                }
            }
        }
    }

    /// 窗口对应的 Dock 图标中心（屏幕物理像素）；没有图标时用 Dock 中间，Dock 隐藏时用屏幕底边
    pub fn spot(&self, h: isize) -> crate::fx::Spot {
        let s = self.scale;
        let i = self.dock.items.iter().position(|i| i.wins.contains(&h));
        let r = i.and_then(|i| self.dock.rects.get(i)).copied().unwrap_or(R::new(self.dock.plate.x + self.dock.plate.w / 2.0 - 20.0, self.dock.plate.y, 40.0, self.dock.plate.h));
        let y = if self.dock.hide > 0.5 { self.screen.bottom as f32 } else { self.dock.surf.y as f32 + (r.y + r.h / 2.0) * s };
        crate::fx::Spot { x: self.dock.surf.x as f32 + (r.x + r.w / 2.0) * s, y, w: r.w * s * 0.8 }
    }

    pub fn dock_drop(&mut self, files: Vec<String>, x: i32) {
        let x = x as f32 / self.scale;
        let g = self.dock.gap / 2.0;
        let i = self.dock.rects.iter().position(|r| x >= r.x - g && x < r.x + r.w + g);
        self.dock.mouse = None;
        self.dock.dirty = true;
        let it = i.map(|i| self.dock.items[i].clone());
        match it {
            Some(it) if it.k == K::Bin => tasks::recycle(&files),
            Some(it) if it.k == K::App && !files.iter().all(|f| is_app(f)) && !it.target.starts_with("shell:") => {
                for f in &files { tasks::launch(&it.target, &format!("\"{f}\"")); }
            }
            _ => {
                for f in files.iter().filter(|f| can_pin(f)) {
                    if self.cfg.pins.iter().any(|p| p.target == *f) { continue; }
                    let p = std::path::Path::new(f);
                    let name = if p.is_dir() { p.file_name() } else { p.file_stem() }.map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.clone());
                    self.cfg.pins.push(Pin { name, target: f.clone(), ..Default::default() });
                }
                self.cfg.save();
                self.sync_dock();
            }
        }
    }
}

fn is_app(f: &str) -> bool { let l = f.to_lowercase(); l.ends_with(".lnk") || l.ends_with(".exe") }
/// 除应用外，文件夹和网址快捷方式也能固定
fn can_pin(f: &str) -> bool { is_app(f) || f.to_lowercase().ends_with(".url") || std::path::Path::new(f).is_dir() }

/// Dock 小组件：封面 / 环形进度 / 图标加文字 / 大字加小字
fn widget(g: &Gfx, r: R, p: &plugin::Plugin, cover: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>) {
    let q = r.inset(r.w * 0.05);
    let rad = q.w * 0.23;
    if p.cover {
        if let Some(b) = cover { g.image_round(b, q, rad); return g.stroke(q.inset(0.5), rad, rgba(0xFFFFFF, 0.25), 1.0); }
    }
    g.fill(q, rad, rgba(0x1C1C1E, 0.94));
    g.stroke(q.inset(0.5), rad, rgba(0xFFFFFF, 0.16), 1.0);
    let white = rgba(0xFFFFFF, 1.0);
    let c = p.bar.color.map(|c| rgba(c, 1.0)).unwrap_or(g.accent);
    let (t, cx, cy) = (&p.bar.text, q.x + q.w / 2.0, q.y + q.h / 2.0);
    // 文字按宽度缩小，保证放得下
    let fit = |s: &str, size: f32, w: f32| { let tw = g.width(s, 20.0, true) * size / 20.0; if tw > w { size * w / tw } else { size } };
    if let Some(v) = p.bar.value {
        let c = if p.bar.color.is_none() && v >= 85 { rgba(0xFF453A, 1.0) } else { c };
        let (rr, w) = (q.w * 0.37, q.w * 0.085);
        g.ring(cx, cy, rr, w, 1.0, rgba(0x3A3A3C, 1.0));
        g.ring(cx, cy, rr, w, v as f32 / 100.0, c);
        g.text(t, q, fit(t, q.h * 0.25, q.w * 0.56), true, Al::C, white);
    } else if !p.sub.is_empty() {
        g.text(&p.sub, R::new(q.x, q.y + q.h * 0.10, q.w, q.h * 0.30), fit(&p.sub, q.h * 0.20, q.w * 0.88), true, Al::C, c);
        g.text(t, R::new(q.x, q.y + q.h * 0.38, q.w, q.h * 0.46), fit(t, q.h * 0.36, q.w * 0.88), true, Al::C, white);
    } else {
        let ic = if p.bar.icon != 0 { p.bar.icon } else if p.cover { 0xE8D6 } else { 0xEA86 };
        if t.is_empty() { return g.glyph(ic, q, q.h * 0.44, white); }
        g.glyph(ic, R::new(q.x, q.y + q.h * 0.10, q.w, q.h * 0.42), q.h * 0.30, c);
        g.text(t, R::new(q.x, q.y + q.h * 0.52, q.w, q.h * 0.36), fit(t, q.h * 0.23, q.w * 0.86), true, Al::C, white);
    }
}

fn prefs_icon(g: &Gfx, r: R) {
    let q = r.inset(r.w * 0.05);
    g.fill(q, q.w * 0.23, rgba(0x8E8E93, 1.0));
    g.fill(R::new(q.x, q.y, q.w, q.h * 0.5), q.w * 0.23, rgba(0xFFFFFF, 0.14));
    g.glyph(0xE713, q, q.h * 0.62, rgba(0xFFFFFF, 1.0));
}

fn apps_icon(g: &Gfx, r: R) {
    let q = r.inset(r.w * 0.06);
    g.fill(q, q.w * 0.23, rgba(0xDADDE3, 1.0));
    g.fill(R::new(q.x, q.y, q.w, q.h * 0.5), q.w * 0.23, rgba(0xF1F3F6, 0.7));
    let c = [0xFF5F57, 0xFEBC2E, 0x28C840, 0x0A84FF, 0xBF5AF2, 0xFF9F0A, 0x64D2FF, 0xFF375F, 0x30D158];
    let u = q.w / 13.0;
    for (i, c) in c.iter().enumerate() {
        let (a, b) = ((i % 3) as f32, (i / 3) as f32);
        g.fill(R::new(q.x + u * (2.0 + a * 3.25), q.y + u * (2.0 + b * 3.25), u * 2.5, u * 2.5), u * 0.7, rgba(*c, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magnify_keeps_point_under_mouse() {
        let s = [54.0; 8];
        for mx in [0.0, 27.0, 100.0, 216.0, 431.0] {
            let (k, off) = magnify(&s, mx, 1.0, 1.6, 134.0);
            // 将鼠标下的基准点映射回放大后坐标，应当不变
            let (mut x, mut a, mut hit) = (0.0, off, None);
            for (i, z) in s.iter().enumerate() {
                if mx >= x && mx < x + z { hit = Some(a + (mx - x) * k[i]); }
                x += z;
                a += z * k[i];
            }
            assert!((hit.unwrap() - mx).abs() < 0.01, "{mx}");
        }
        let (k, off) = magnify(&s, 100.0, 0.0, 1.6, 134.0);
        assert!(k.iter().all(|k| *k == 1.0) && off.abs() < 0.001);
    }
    #[test]
    fn titles() {
        assert_eq!(unread("(12) 收件箱").as_deref(), Some("12"));
        assert_eq!(unread("(99+) Chat").as_deref(), Some("99+"));
        assert_eq!(unread("(草稿) a"), None);
        assert_eq!(unread("报告 (2)"), None);
    }
}
