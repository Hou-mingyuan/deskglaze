//! 灵动岛：顶部中央的黑色胶囊。平时显示插件内容或正在播放，音量 / 充电变化时短暂提示，鼠标停留时展开。
//! 没有内容时窗口隐藏，没有动画时不重绘。
use crate::app::*;
use crate::gfx::*;
use crate::popup::Act;
use crate::*;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

const BIG: (f32, f32) = (372.0, 158.0);

#[derive(Clone, PartialEq)]
pub enum Flash { Volume(f32, bool), Power(u8, bool) }

pub struct Island {
    pub surf: Surface,
    /// 当前与目标尺寸
    cur: (f32, f32),
    to: (f32, f32),
    pub open: bool,
    pub mouse: Option<(f32, f32)>,
    hits: Vec<(R, u8)>,
    pub flash: Option<(Flash, Instant)>,
    cover: Option<(u64, Option<ID2D1Bitmap>)>,
    last: Instant,
}

impl Island {
    pub fn new(scale: f32) -> windows::core::Result<Island> {
        Ok(Island { surf: Surface::bare(SURF_CLASS, false, scale)?, cur: (0.0, 0.0), to: (0.0, 0.0), open: false, mouse: None, hits: vec![], flash: None, cover: None, last: Instant::now() })
    }
    pub fn moving(&self) -> bool { self.cur != self.to }
    pub fn visible(&self) -> bool { self.to.0 > 0.0 }
    /// 顶栏为它让出的宽度
    pub fn gap(&self, compact: f32) -> f32 { if self.visible() { compact + 16.0 } else { 0.0 } }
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

impl App {
    /// 收起时的 (宽, 高)；没有内容返回 None
    fn island_compact(&self) -> Option<(f32, f32)> {
        let i = self.island.as_ref()?;
        let h = if self.cfg.bar { (self.cfg.bar_h - 2.0).max(26.0) } else { 32.0 };
        if i.flash.is_some() { return Some((232.0, h)); }
        let p = self.plugins.at(plugin::Place::Island).next()?;
        if !p.visible() { return None; }
        let lead = if p.cover || p.bar.icon != 0 { h } else { 14.0 };
        // 宽度取整，歌词换行时不频繁抖动
        let tw = (self.g.width(&p.bar.text, 12.5, true) / 24.0).ceil() * 24.0;
        Some((lead + tw.clamp(24.0, 300.0) + if p.anim { 34.0 } else { 14.0 }, h))
    }
    pub fn island_gap(&self) -> f32 { self.island_compact().map(|c| self.island.as_ref().map(|i| i.gap(c.0)).unwrap_or(0.0)).unwrap_or(0.0) }

    /// 按启用的插件创建 / 销毁
    pub fn island_sync(&mut self) {
        let want = self.plugins.at(plugin::Place::Island).next().is_some();
        if want != self.island.is_some() { self.island = if want { Island::new(self.scale).ok() } else { None }; }
        self.island_update();
    }

    /// 内容变化后重新计算目标尺寸并重绘
    pub fn island_update(&mut self) {
        let c = self.island_compact();
        let was = self.island_gap();
        let Some(i) = &mut self.island else { return };
        let big = i.open && i.flash.is_none() && media::get(|_| ()).is_some();
        i.to = match c { Some(_) if big => BIG, Some(c) => c, None => (0.0, 0.0) };
        if c.is_none() { i.open = false; }
        // 首次出现从中间一点展开
        if i.cur.0 == 0.0 && i.to.0 > 0.0 { i.cur = (i.to.1, i.to.1); }
        i.last = Instant::now();
        self.island_draw();
        if self.island_gap() != was { self.draw_bar(); }
    }
    pub fn island_flash(&mut self, f: Flash) {
        let Some(i) = &mut self.island else { return };
        let hints = self.plugins.at(plugin::Place::Island).next().map(|p| p.hints).unwrap_or_default();
        if self.full || !(match f { Flash::Volume(..) => hints.0, Flash::Power(..) => hints.1 }) { return; }
        i.flash = Some((f, Instant::now()));
        self.timer(T_FLASH, 1600);
        self.island_update();
        self.draw_bar();
    }
    pub fn island_tick(&mut self) {
        if let Some(i) = &mut self.island { i.step(); }
        self.island_draw();
    }

    pub fn island_draw(&mut self) {
        let full = self.full;
        let level = self.level;
        let t = self.born.elapsed().as_secs_f32();
        let compact = self.island_compact();
        let vol = self.accent_fg();
        let (g, s) = (&self.g, self.scale);
        let Some(i) = &mut self.island else { return };
        if full || i.cur.0 < 1.0 || (!i.visible() && !i.moving()) {
            if i.surf.shown.get() { i.surf.show(false); }
            return;
        }
        // 动画途中固定用最大画布，避免每帧重建位图；稳定后缩到刚好
        let (w, h) = if i.moving() || i.open { (BIG.0 + 4.0, BIG.1 + 4.0) } else { (i.cur.0 + 4.0, i.cur.1 + 4.0) };
        let y = if self.cfg.bar { self.cfg.bar_gap + (self.cfg.bar_h - compact.map(|c| c.1).unwrap_or(28.0)) / 2.0 } else { 6.0 };
        let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
        i.surf.place(self.screen.left + (self.screen.right - self.screen.left - pw) / 2, self.screen.top + (y * s).round() as i32 - (2.0 * s) as i32, pw, ph);
        let r = R::new((w - i.cur.0) / 2.0, 2.0, i.cur.0, i.cur.1);
        let rad = (r.h / 2.0).min(30.0);
        let p = self.plugins.at(plugin::Place::Island).next();
        media::get(|n| if i.cover.as_ref().map(|c| c.0) != Some(n.rev) { i.cover = Some((n.rev, n.cover.as_ref().and_then(|(k, px)| g.bitmap(*k, px)))); });
        let cover = i.cover.as_ref().and_then(|c| c.1.as_ref());
        let (white, dim) = (rgba(0xFFFFFF, 1.0), rgba(0xFFFFFF, 0.6));
        let mouse = i.mouse;
        let mut hits = vec![];
        let art = |g: &Gfx, q: R, rad: f32| match cover { Some(b) => g.image_round(b, q, rad), None => { g.fill(q, rad, rgba(0x3A3A3C, 1.0)); g.glyph(0xE8D6, q, q.w * 0.5, dim); } };
        i.surf.draw(g, |g| {
            g.fill(r, rad, rgba(0, 0.97));
            g.stroke(r.inset(0.5), rad - 0.5, rgba(0xFFFFFF, 0.12), 1.0);
            g.clip(Some(r));
            let mid = R::new(r.x, r.y, r.w, r.h);
            if let Some((f, _)) = &i.flash {
                let (ic, v, label, c) = match f {
                    Flash::Volume(v, m) => (bar::vol_glyph(Some((*v, *m))), if *m { 0.0 } else { *v }, if *m { "静音".into() } else { format!("{:.0}%", v * 100.0) }, white),
                    Flash::Power(p, ac) => (if *ac { 0xE945 } else { 0xE83F }, *p as f32 / 100.0, format!("{p}%"), if *ac { rgba(0x30D158, 1.0) } else { white }),
                };
                g.glyph(ic, R::new(r.x + 8.0, r.y, 24.0, r.h), 14.0, c);
                let b = R::new(r.x + 40.0, r.y + r.h / 2.0 - 3.0, r.w - 92.0, 6.0);
                g.fill(b, 3.0, rgba(0xFFFFFF, 0.22));
                g.fill(R::new(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), 6.0), 3.0, c);
                g.text(&label, R::new(r.x + r.w - 48.0, r.y, 38.0, r.h), 12.0, true, Al::R, white);
            } else if i.cur.1 > 80.0 {
                media::get(|n| {
                    let x = r.x + 18.0;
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
                        if mouse.is_some_and(|m| q.has(m.0, m.1)) { g.fill(q, 19.0, rgba(0xFFFFFF, 0.18)); }
                        g.glyph(c, q, if k == 1 { 20.0 } else { 16.0 }, white);
                        hits.push((q, k as u8));
                    }
                });
            } else if let Some(p) = p {
                let mut x = r.x + 14.0;
                if p.cover { let n = r.h - 10.0; art(g, R::new(r.x + 6.0, r.y + 5.0, n, n), 6.0); x = r.x + r.h; }
                else if p.bar.icon != 0 { g.glyph(p.bar.icon, R::new(r.x + 4.0, r.y, r.h - 4.0, r.h), 13.0, p.bar.color.map(|c| rgba(c, 1.0)).unwrap_or(white)); x = r.x + r.h; }
                let e = r.x + r.w - if p.anim { 32.0 } else { 12.0 };
                g.text(&p.bar.text, R::new(x, r.y, e - x, r.h), 12.5, true, Al::L, white);
                if p.anim { bars(g, R::new(r.x + r.w - 28.0, mid.y + r.h * 0.24, 17.0, r.h * 0.52), if media::playing() { level } else { 0.0 }, t, vol); }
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

    pub fn island_move(&mut self, x: i32, y: i32) {
        let Some(i) = &mut self.island else { return };
        let m = i.surf.to_logical(x, y);
        let key = |i: &Island, m: Option<(f32, f32)>| m.and_then(|m| i.hits.iter().find(|h| h.0.has(m.0, m.1)).map(|h| h.1));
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
        if over != i.open { i.open = over; self.island_update(); }
        if over && self.island.as_ref().is_some_and(|i| i.mouse.is_none()) { self.timer(T_ISLE, 450); }
    }
    pub fn island_up(&mut self, b: u8, x: i32, y: i32) {
        let Some(i) = &self.island else { return };
        let m = i.surf.to_logical(x, y);
        let hit = i.hits.iter().find(|h| h.0.has(m.0, m.1)).map(|h| h.1);
        match (b, hit) {
            (0, Some(k)) => self.run(Act::Media(k)),
            (1, _) => if let Some(k) = self.plugins.list.iter().position(|p| p.on && p.place == plugin::Place::Island) {
                let m = self.plugin_menu(k);
                let w = (self.screen.right - self.screen.left) as f32 / self.scale;
                self.toggle(popup::Kind::Menu(m), popup::At::Below(w / 2.0 - 100.0));
            },
            _ => {}
        }
    }
}
