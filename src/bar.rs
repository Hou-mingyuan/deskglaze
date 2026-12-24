//! 顶栏
use crate::app::App;
use crate::gfx::*;
use crate::popup::*;
use crate::tasks;
use crate::*;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

#[derive(Clone, Debug, PartialEq)]
pub enum Hit { Logo, App, Edit, Window, Native(usize), Tray(isize, u32), More, Ime, Desk, Control, Clock, Bell, Plug(usize), Gap }

pub struct Bar {
    pub surf: Surface,
    pub hits: Vec<(R, Hit)>,
    pub hover: Option<Hit>,
    pub net: sys::Net,
    pub battery: Option<(u8, bool)>,
    pub desks: (usize, usize),
    pub vol: Option<(f32, bool)>,
    pub ime: String,
    /// 音乐动画的位置
    pub eq: Option<R>,
    /// 前台窗口最大化时的变色方式与颜色
    pub over: Option<(u8, u32)>,
    /// 实际文字颜色：0 跟随主题 1 浅色 2 深色
    pub ink: u8,
    minute: u16,
    pub tray: RefCell<HashMap<u64, Option<ID2D1Bitmap>>>,
}

impl Bar {
    pub fn new(g: &Gfx, scale: f32) -> windows::core::Result<Bar> {
        Ok(Bar {
            surf: Surface::new(g, SURF_CLASS, false, scale)?, hits: vec![], hover: None, net: sys::Net::Off, battery: None, desks: (1, 0),
            vol: None, ime: String::new(), eq: None, over: None, ink: 0, minute: 99, tray: Default::default(),
        })
    }
    pub fn minute_changed(&mut self) -> bool {
        let m = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wMinute;
        std::mem::replace(&mut self.minute, m) != m
    }
    pub fn rect(&self, h: &Hit) -> R { self.hits.iter().find(|x| x.1 == *h).map(|x| x.0).unwrap_or_default() }
}

pub const WEEK: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

/// 传统 Win32 程序的菜单栏：(序号, 文字)
pub fn native_menu(h: isize) -> Vec<(usize, String)> {
    unsafe {
        let m = GetMenu(tasks::hw(h));
        let n = GetMenuItemCount(Some(m));
        if m.0.is_null() || !(1..=14).contains(&n) { return vec![]; }
        (0..n).filter_map(|i| {
            let mut b = [0u16; 64];
            let k = GetMenuStringW(m, i as u32, Some(&mut b), MF_BYPOSITION);
            let s = clean(&String::from_utf16_lossy(&b[..k.max(0) as usize]));
            (!s.is_empty() && !GetSubMenu(m, i).0.is_null()).then_some((i as usize, s))
        }).collect()
    }
}

/// 去掉 & 加速键标记及「(F)」后缀
pub fn clean(s: &str) -> String {
    let mut t = s.split('\t').next().unwrap_or("").to_string();
    if let Some(p) = t.find("(&") {
        if let Some(e) = t[p..].find(')') { t.replace_range(p..p + e + 1, ""); }
    }
    t.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&").trim().to_string()
}

pub fn wifi_glyph(n: sys::Net) -> u32 { match n { sys::Net::Off => 0xEB55, sys::Net::Wifi => 0xE701, sys::Net::Wired => 0xE839 } }
pub fn vol_glyph(v: Option<(f32, bool)>) -> u32 {
    match v {
        None | Some((_, true)) => 0xE74F,
        Some((v, _)) if v <= 0.005 => 0xE992,
        Some((v, _)) if v < 0.34 => 0xE993,
        Some((v, _)) if v < 0.67 => 0xE994,
        _ => 0xE995,
    }
}

/// 顶栏上的一小块：宽度、点击目标、画法
struct Piece { w: f32, hit: Hit, d: D }
enum D { Logo, Text(String, bool, Al), Status, Desks, Tray(usize), Glyph(u32), Plug(usize), Bell(usize), Gap }

/// 三个区域各自的起点与放得下的块。右侧优先，中间其次，左侧用剩余空间；返回 [(起点, 起始下标, 结束下标); 3]
fn arrange(w: [&[f32]; 3], x0: f32, x1: f32) -> [(f32, usize, usize); 3] {
    let total = x1 - x0;
    // 右侧放不下时从最左边的块开始舍弃
    let (mut rs, mut rw) = (w[2].len(), 0.0);
    while rs > 0 && rw + w[2][rs - 1] <= total * 0.75 { rs -= 1; rw += w[2][rs]; }
    let r0 = x1 - rw;
    let (mut ce, mut cw) = (0, 0.0);
    while ce < w[1].len() && cw + w[1][ce] <= r0 - x0 { cw += w[1][ce]; ce += 1; }
    // 中间区域尽量居中，被右侧挤到时左移
    let c0 = (x0 + (total - cw) / 2.0).min(r0 - cw).max(x0);
    let limit = if ce > 0 { c0 } else { r0 };
    let (mut le, mut lw) = (0, 0.0);
    while le < w[0].len() && x0 + lw + w[0][le] <= limit { lw += w[0][le]; le += 1; }
    [(x0, 0, le), (c0, 0, ce), (r0, rs, w[2].len())]
}

impl App {
    fn pieces(&self, m: &str, tray: &[tray::Icon]) -> Vec<Piece> {
        let (g, b, c) = (&self.g, &self.bar, &self.cfg);
        let f = c.bar_font;
        let text = |s: String, bold: bool, max: f32, hit: Hit| Piece { w: g.width(&s, f, bold).min(max) + 21.0, hit, d: D::Text(s, bold, Al::L) };
        match m {
            "logo" => vec![Piece { w: 36.0, hit: Hit::Logo, d: D::Logo }],
            "app" => vec![text(self.active().map(|a| self.name_of(a)).unwrap_or("桌面".into()), true, 260.0, Hit::App)],
            "menu" => {
                let Some(a) = self.active() else { return vec![] };
                let v = native_menu(a.hwnd);
                if v.is_empty() { return vec![text("编辑".into(), false, 260.0, Hit::Edit), text("窗口".into(), false, 260.0, Hit::Window)]; }
                v.into_iter().map(|(i, s)| text(s, false, 260.0, Hit::Native(i))).collect()
            }
            "plugins" => self.plugins.list.iter().enumerate().filter(|p| p.1.visible() && p.1.place == plugin::Place::Bar).map(|(i, p)| {
                let ic = if p.bar.icon != 0 { c.bar_icon + 5.0 } else { 0.0 };
                // 宽度取整到 8，数字跳动时相邻内容不跟着抖
                let tw = if p.bar.text.is_empty() { 0.0 } else { (g.width(&p.bar.text, f, false) / 8.0).ceil() * 8.0 };
                Piece { w: tw.min(320.0) + ic + 14.0 + if p.anim { 24.0 } else { 0.0 }, hit: Hit::Plug(i), d: D::Plug(i) }
            }).collect(),
            "tray" => {
                let vis: Vec<usize> = (0..tray.len()).filter(|&i| shown(&tray[i])).collect();
                let (show, more) = tray::pick(&vis.iter().map(|&i| tray[i].promoted).collect::<Vec<_>>(), c.tray_max as usize);
                let mut v: Vec<Piece> = show.iter().rev().map(|&k| { let i = &tray[vis[k]]; Piece { w: c.bar_icon + 12.0, hit: Hit::Tray(i.hwnd, i.uid), d: D::Tray(vis[k]) } }).collect();
                if more { v.insert(0, Piece { w: 24.0, hit: Hit::More, d: D::Glyph(0xE70D) }); }
                v
            }
            "desks" if b.desks.0 > 1 => vec![Piece { w: b.desks.0.min(9) as f32 * 11.0 + 12.0, hit: Hit::Desk, d: D::Desks }],
            "ime" if !b.ime.is_empty() => vec![Piece { w: g.width(&b.ime, f - 1.0, true).max(12.0) + 16.0, hit: Hit::Ime, d: D::Text(b.ime.clone(), true, Al::C) }],
            "status" => {
                let n = c.st_net as u8 as f32 + c.st_volume as u8 as f32 + c.st_control as u8 as f32;
                let bat = b.battery.filter(|_| c.st_battery).map(|p| 40.0 + if c.st_percent { g.width(&format!("{}%", p.0), f - 1.0, false) + 6.0 } else { 0.0 }).unwrap_or(0.0);
                if n + bat == 0.0 { vec![] } else { vec![Piece { w: n * (c.bar_icon + 11.0) + bat + 6.0, hit: Hit::Control, d: D::Status }] }
            }
            "notif" => vec![Piece { w: c.bar_icon + 13.0, hit: Hit::Bell, d: D::Bell(notify::LIST.lock().unwrap().len()) }],
            "clock" => {
                let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                vec![text(crate::config::fmt_time(&c.clock, &t), false, 500.0, Hit::Clock)]
            }
            _ => vec![],
        }
    }

    pub fn draw_bar(&mut self) {
        if self.full { return; }
        if !self.cfg.bar {
            if self.bar.surf.shown.get() { self.bar.surf.show(false); }
            self.bar.hits.clear();
            self.bar.eq = None;
            return;
        }
        let c = self.cfg.o;
        let s = self.scale;
        let (sw, h) = ((self.screen.right - self.screen.left) as f32 / s, c.bar_total());
        self.bar.surf.place(self.screen.left, self.screen.top, self.screen.right - self.screen.left, (h * s).round() as i32);
        // 不贴边或不满宽时是悬浮条
        let pw = sw * c.bar_w / 100.0 - 2.0 * c.bar_gap;
        let plate = R::new((sw - pw) / 2.0, c.bar_gap, pw, c.bar_h);
        let float = c.bar_gap > 0.0 || c.bar_w < 100.0;
        let rad = c.bar_radius.min(c.bar_h / 2.0);
        let mut look = c.bar_look();
        // 液态玻璃的顶栏与 macOS 一样只有壁纸和文字，没有底板
        if c.bar_style == 0 && look.0 == crate::config::LIQUID && !float { look = (crate::config::CLEAR, 0.0); }
        let over = self.bar.over;
        if over.is_some_and(|o| o.0 == 1) { look = (crate::config::FROST, 0.82); }
        let solid = match over { Some((2, k)) => Some(k), Some((3, _)) => Some(0), _ => None };
        let see = look.0 != crate::config::SOLID && look.1 <= 0.5;
        self.bar.ink = match (c.bar_ink, solid) {
            (0, Some(k)) => if crate::wall::lum((k & 255) as f32, (k >> 8 & 255) as f32, (k >> 16) as f32) > 150.0 { 2 } else { 1 },
            (0, None) if see => crate::wall::get().map(|w| if w.top > 0.62 { 2 } else { 1 }).unwrap_or(0),
            (k, _) => k,
        };
        self.bar.surf.glass((look.0 < crate::config::CLEAR && solid.is_none()).then_some(plate), rad, c.blur);

        // 只在取快照时占锁：绘制可能被显示系统拖住（如睡眠唤醒），占着锁会堵死托盘线程，进而卡住所有应用
        let mut tray = tray::snap(|rev| self.bar.tray.borrow().contains_key(&rev));
        {
            // 图标位图按版本号缓存，旧的丢弃
            let mut m = self.bar.tray.borrow_mut();
            m.retain(|r, _| tray.iter().any(|i| i.rev == *r));
            for i in tray.iter() {
                if let Some((n, px)) = &i.px { m.entry(i.rev).or_insert_with(|| self.g.bitmap(*n, px)); }
            }
        }
        let mut zones: [Vec<Piece>; 3] = std::array::from_fn(|z| self.cfg.zones[z].iter().flat_map(|m| self.pieces(crate::config::MODS[*m as usize].0, &tray)).collect());
        // 灵动岛占据正中，原本居中的模块移到右侧最前面
        let gap = self.island_gap();
        if gap > 0.0 {
            let mid = std::mem::replace(&mut zones[1], vec![Piece { w: gap, hit: Hit::Gap, d: D::Gap }]);
            zones[2].splice(0..0, mid);
        }
        let mut eq = None;
        let ws: [Vec<f32>; 3] = std::array::from_fn(|z| zones[z].iter().map(|p| p.w).collect());
        let pad = 8.0 + rad * 0.3;
        let pos = arrange([&ws[0], &ws[1], &ws[2]], plate.x + pad, plate.x + plate.w - pad);
        for i in &mut tray { i.rect = RECT::default(); }

        let mut hits: Vec<(R, Hit)> = vec![];
        let (b, g, plugins) = (&self.bar, &self.g, &self.plugins.list);
        let (f, y, bh) = (c.bar_font, plate.y, plate.h);
        let mid = y + bh / 2.0;
        g.ink.set(b.ink);
        b.surf.draw(g, |g| {
            if let Some(k) = solid { g.fill(plate, rad, rgba(k, 1.0)); }
            else if float || rad > 0.0 { g.plate(plate, rad, look); } else {
                // 底色跟着文字走：深色壁纸上是深底白字，不会发灰
                let t = g.tint(look.0, look.1);
                g.fill(plate, 0.0, match b.ink { 1 if see => rgba(0x1E1E20, t.a), 2 if see => rgba(0xF6F6F8, t.a), _ => t });
                if look.0 == crate::config::CLEAR { g.fade(plate, if g.lit() { rgba(0, 0.20) } else { rgba(0xFFFFFF, 0.22) }); }
                else { g.fill(R::new(0.0, y + bh - 0.6, sw, 0.6), 0.0, g.line()); }
            }
            let fg = g.fg();
            for (z, (mut x, from, to)) in pos.into_iter().enumerate() {
                for p in &zones[z][from..to] {
                    let r = R::new(x, y, p.w, bh);
                    if b.hover.as_ref() == Some(&p.hit) { g.fill(R::new(r.x, y + 3.0, r.w, bh - 6.0), 5.0f32.max(rad - 3.0), g.hover()); }
                    match &p.d {
                        D::Gap => { x += p.w; continue; }
                        D::Logo => logo(g, c.logo, x + 18.0, mid, fg),
                        D::Text(s, bold, Al::C) => g.text(s, r, f - 1.0, *bold, Al::C, fg),
                        D::Text(s, bold, _) => g.text(s, R::new(x + 10.0, y, p.w - 19.0, bh), f, *bold, Al::L, fg),
                        D::Glyph(k) => g.glyph(*k, r, 10.0, fg),
                        D::Desks => for i in 0..b.desks.0.min(9) {
                            let on = i == b.desks.1;
                            g.circle(x + 11.5 + i as f32 * 11.0, mid, if on { 3.6 } else { 2.6 }, if on { fg } else { g.fg2() });
                        },
                        D::Tray(i) => {
                            let ic = &mut tray[*i];
                            let n = c.bar_icon + 1.0;
                            if let Some(Some(bm)) = b.tray.borrow().get(&ic.rev) { g.image(bm, R::new(x + (p.w - n) / 2.0, mid - n / 2.0, n, n), 1.0); }
                            let (l, t) = (self.screen.left, self.screen.top);
                            ic.rect = RECT { left: l + (x * s) as i32, top: t + (y * s) as i32, right: l + ((x + p.w) * s) as i32, bottom: t + (h * s) as i32 };
                        }
                        D::Plug(i) => {
                            let l = &plugins[*i].bar;
                            let col = l.color.map(|k| rgba(k, 1.0)).unwrap_or(fg);
                            let mut x = x + 7.0;
                            if l.icon != 0 { g.glyph(l.icon, R::new(x, y, c.bar_icon, bh), c.bar_icon - 1.0, col); x += c.bar_icon + 5.0; }
                            g.text(&l.text, R::new(x, y, r.x + p.w - 6.0 - x - if plugins[*i].anim { 24.0 } else { 0.0 }, bh), f, false, Al::L, col);
                            if plugins[*i].anim && eq.is_none() { eq = Some(R::new(r.x + p.w - 26.0, y, 20.0, bh)); }
                        }
                        D::Bell(n) => {
                            g.glyph(if c.dnd { 0xE7ED } else { 0xEA8F }, r, c.bar_icon, fg);
                            if *n > 0 && !c.dnd { g.circle(x + p.w / 2.0 + c.bar_icon * 0.32, mid - c.bar_icon * 0.30, 3.2, rgba(0xFF3B30, 1.0)); }
                        }
                        D::Status => {
                            let mut k = x + 3.0;
                            if let Some((p, ac)) = b.battery.filter(|_| c.st_battery) {
                                if c.st_percent {
                                    let t = format!("{p}%");
                                    let w = g.width(&t, f - 1.0, false);
                                    g.text(&t, R::new(k + 4.0, y, w + 1.0, bh), f - 1.0, false, Al::L, fg);
                                    k += w + 6.0;
                                }
                                battery(g, k + 6.0, mid, p, ac);
                                k += 40.0;
                            }
                            for (on, gl) in [(c.st_net, wifi_glyph(b.net)), (c.st_volume, vol_glyph(b.vol)), (c.st_control, 0xE9E9)] {
                                if !on { continue; }
                                g.glyph(gl, R::new(k, y, c.bar_icon + 11.0, bh), c.bar_icon, fg);
                                k += c.bar_icon + 11.0;
                            }
                        }
                    }
                    // 点击范围延伸到屏幕边缘
                    hits.push((R::new(x, 0.0, p.w, h), p.hit.clone()));
                    x += p.w;
                }
            }
        });
        g.ink.set(0);
        tray::set_rects(&tray);
        self.bar.hits = hits;
        // 动画层跟着内容移动；出现或消失时才需要重新安排
        if self.bar.eq != eq { self.bar.eq = eq; self.anim(); }
    }

    pub fn bar_hit(&self, x: i32, y: i32) -> Option<Hit> {
        let (x, y) = self.bar.surf.to_logical(x, y);
        self.bar.hits.iter().find(|h| h.0.has(x, y)).map(|h| h.1.clone())
    }

    /// btn：0 左 1 右 2 中 3 双击
    pub fn bar_click(&mut self, btn: u8, x: i32, y: i32) {
        let Some(h) = self.bar_hit(x, y) else { self.close_pop(); return };
        let r = self.bar.rect(&h);
        if let Hit::Tray(hw, uid) = h {
            self.close_pop();
            self.tray_click(hw, uid, btn);
            return;
        }
        if btn == 1 && h == Hit::Clock { return self.open_notes(); }
        if btn == 1 && h == Hit::Control {
            let f = |t: &str, k: &'static str, on: bool| mi(t, Act::Toggle(k)).check(on);
            let c = &self.cfg;
            let m = vec![f("显示电池", "st_battery", c.st_battery), f("显示电量百分比", "st_percent", c.st_percent), f("显示网络", "st_net", c.st_net), f("显示音量", "st_volume", c.st_volume), mi("Dock 与顶栏设置…", Act::Settings)];
            return self.toggle(Kind::Menu(m), At::Below(r.x));
        }
        match h {
            Hit::Logo => self.toggle(Kind::Menu(self.system_menu()), At::Below(r.x)),
            Hit::App => self.toggle(Kind::Menu(self.app_menu()), At::Below(r.x)),
            Hit::Edit => self.toggle(Kind::Menu(edit_menu()), At::Below(r.x)),
            Hit::Window => self.toggle(Kind::Menu(self.window_menu()), At::Below(r.x)),
            Hit::Native(i) => { let m = self.native_popup(i); self.toggle(Kind::Menu(m), At::Below(r.x)) }
            Hit::More => self.toggle(Kind::Tray, At::BelowRight(r.x + r.w + 60.0)),
            Hit::Ime => { self.close_pop(); tasks::keys(&[VK_LWIN, VK_SPACE]); }
            Hit::Desk => { self.close_pop(); tasks::keys(&[VK_LWIN, VK_TAB]); }
            Hit::Control => { self.info_async(); self.toggle(Kind::Control, At::BelowRight(r.x + r.w)) }
            Hit::Clock => self.toggle(Kind::Clock, At::BelowRight(r.x + r.w)),
            Hit::Bell => self.open_notes(),
            Hit::Plug(i) => { let m = self.plugin_menu(i); self.toggle(Kind::Menu(m), At::Below(r.x)) }
            Hit::Tray(..) | Hit::Gap => {}
        }
    }

    pub fn tray_click(&self, hw: isize, uid: u32, btn: u8) {
        let i = tray::ICONS.lock().unwrap().iter().find(|i| i.hwnd == hw && i.uid == uid).cloned();
        let mut p = POINT::default();
        unsafe { let _ = GetCursorPos(&mut p); }
        if let Some(i) = i { tray::click(&i, match btn { 1 => 1, 3 => 2, _ => 0 }, p.x, p.y); }
    }
}

/// explorer 自己的音量 / 网络图标由控制中心代替
/// 用 rev 判断有没有图：快照会省去已缓存图标的像素，px 为空不代表没有图
pub fn shown(i: &tray::Icon) -> bool { !i.hidden && i.rev != 0 &&!i.exe.to_lowercase().ends_with("\\explorer.exe") }

/// 自绘标志：四格圆角方块
fn logo(g: &Gfx, kind: u8, cx: f32, cy: f32, c: C) {
    match kind {
        1 => { g.stroke(R::new(cx - 6.0, cy - 6.0, 12.0, 12.0), 6.0, c, 2.2); return g.circle(cx, cy, 2.2, c); }
        2 => { for i in 0..3 { g.fill(R::new(cx - 7.0, cy - 5.6 + i as f32 * 4.8, 14.0, 1.8), 0.9, c); } return; }
        3 => return g.glyph(0xE735, R::new(cx - 10.0, cy - 10.0, 20.0, 20.0), 15.0, c),
        _ => {}
    }
    for (i, j) in [(-1.0, -1.0), (0.0, -1.0), (-1.0, 0.0), (0.0, 0.0)] {
        g.fill(R::new(cx + i * 7.0 + 0.4, cy + j * 7.0 + 0.4, 6.0, 6.0), 1.8, c);
    }
}

fn battery(g: &Gfx, x: f32, cy: f32, p: u8, ac: bool) {
    let r = R::new(x, cy - 6.0, 24.0, 12.0);
    g.stroke(r, 3.5, g.fg2(), 1.0);
    g.fill(R::new(x + 25.2, cy - 2.0, 1.8, 4.0), 0.9, g.fg2());
    let c = if ac { rgba(0x30D158, 1.0) } else if p <= 20 { rgba(0xFF453A, 1.0) } else { g.fg() };
    g.fill(R::new(x + 2.0, cy - 4.0, 20.0 * p as f32 / 100.0, 8.0), 2.0, c);
    if ac { g.glyph(0xE945, r, 9.0, g.fg()); }
}

#[cfg(test)]
mod tests {
    use super::arrange;
    #[test]
    fn zones() {
        // 正常：左贴左、中居中、右贴右
        let p = arrange([&[50.0, 50.0], &[100.0], &[30.0, 70.0]], 0.0, 1000.0);
        assert_eq!(p, [(0.0, 0, 2), (450.0, 0, 1), (900.0, 0, 2)]);
        // 左侧太长：截断，不与中间重叠
        assert_eq!(arrange([&[200.0; 9], &[100.0], &[]], 0.0, 1000.0)[0].2, 2);
        // 右侧太长：舍弃最左边的块
        assert_eq!(arrange([&[], &[], &[400.0, 400.0, 300.0]], 0.0, 1000.0)[2], (300.0, 1, 3));
    }
    #[test]
    fn menu_text() {
        assert_eq!(super::clean("文件(&F)"), "文件");
        assert_eq!(super::clean("&Open...\tCtrl+O"), "Open...");
        assert_eq!(super::clean("A && B"), "A & B");
    }
}
