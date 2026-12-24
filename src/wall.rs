//! 桌面壁纸采样：顶栏按壁纸明暗选择黑 / 白文字，Dock 的玻璃边缘折射壁纸。
//! 只在启动和更换壁纸时解码一次，之后只留底部一条半分辨率像素（约 1 MB）。
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Wall {
    /// 所在屏的左上角
    org: (i32, i32),
    /// 半分辨率像素（BGRX），只有屏幕底部 h 行
    w: i32,
    h: i32,
    /// 第一行对应的半分辨率纵坐标
    y0: i32,
    px: Vec<u8>,
    /// 顶栏区域的平均亮度 0..1
    pub top: f32,
    /// 屏幕底边同样高度的平均亮度
    pub bot: f32,
    /// 壁纸里最有代表性的鲜艳颜色，用作强调色
    pub tone: u32,
}
/// 按色相分 24 组，按鲜艳程度投票，取票数最多的一组的平均色，再调到适合做强调色的明暗
pub fn tone(px: &[u8]) -> u32 {
    let mut b = [[0.0f32; 4]; 24];
    for p in px.chunks_exact(4).step_by(37) {
        let c: [f32; 3] = [p[2] as f32 / 255.0, p[1] as f32 / 255.0, p[0] as f32 / 255.0];
        let (hi, lo) = (c.iter().copied().fold(0.0, f32::max), c.iter().copied().fold(1.0, f32::min));
        let d = hi - lo;
        if d < 0.12 { continue; }
        let h = if hi == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if hi == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
        let e = &mut b[(h * 4.0) as usize % 24];
        for i in 0..3 { e[i] += c[i] * d; }
        e[3] += d;
    }
    let m = b.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    // 几乎没有颜色的壁纸：用默认的蓝色
    if m[3] < 1.0 { return 0x0A84FF; }
    let c: [f32; 3] = std::array::from_fn(|i| m[i] / m[3]);
    let (hi, lo) = (c.iter().copied().fold(0.0, f32::max), c.iter().copied().fold(1.0, f32::min));
    // 饱和度拉到 0.72、明度 0.92
    let q = |v: f32| ((((v - lo) / (hi - lo).max(0.001) * 0.72 + 0.28) * 0.92) * 255.0) as u32;
    q(c[0]) << 16 | q(c[1]) << 8 | q(c[2])
}
/// 每块屏一份，按显示器句柄存
static WALL: Mutex<Option<HashMap<isize, Arc<Wall>>>> = Mutex::new(None);
/// 界面线程正在画哪块屏
static CUR: AtomicIsize = AtomicIsize::new(0);
pub fn pick(mon: isize) { CUR.store(mon, Relaxed); }
pub fn get() -> Option<Arc<Wall>> { WALL.lock().unwrap().as_ref()?.get(&CUR.load(Relaxed)).cloned() }

pub fn lum(b: f32, g: f32, r: f32) -> f32 { b * 0.0722 + g * 0.7152 + r * 0.2126 }

impl Wall {
    /// 屏幕物理坐标（全桌面）处的颜色，双线性
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = (x - self.org.0 as f32, y - self.org.1 as f32);
        let (x, y) = ((x / 2.0).clamp(0.0, self.w as f32 - 1.01), (y / 2.0 - self.y0 as f32).clamp(0.0, self.h as f32 - 1.01));
        let (i, j) = (x as i32, y as i32);
        let (u, v) = (x - i as f32, y - j as f32);
        let p = |i: i32, j: i32, c: usize| self.px[((j * self.w + i) * 4) as usize + c] as f32;
        std::array::from_fn(|c| (p(i, j, c) * (1.0 - u) + p(i + 1, j, c) * u) * (1.0 - v) + (p(i, j + 1, c) * (1.0 - u) + p(i + 1, j + 1, c) * u) * v)
    }
}

/// 后台载入，完成后通知界面
pub fn load(ui: HWND, all: Vec<(isize, RECT, i32)>) {
    let ui = ui.0 as isize;
    let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let own = if all.len() > 1 { each_path().unwrap_or_default() } else { vec![] };
        let m = all.into_iter().filter_map(|(mon, r, bar)| {
            let p = own.iter().find(|p| p.0 == r).map(|p| p.1.clone()).unwrap_or_else(path);
            read(&p, r.right - r.left, r.bottom - r.top, bar).map(|w| (mon, Arc::new(Wall { org: (r.left, r.top), ..w })))
        }).collect();
        *WALL.lock().unwrap() = Some(m);
        let _ = PostMessageW(Some(HWND(ui as _)), crate::WM_NOTE, WPARAM(crate::NOTE_WALL), LPARAM(0));
        CoUninitialize();
    });
}

/// 每块屏各自的壁纸：(位置, 文件)
unsafe fn each_path() -> windows::core::Result<Vec<(RECT, String)>> {
    use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
    let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
    let take = |p: windows::core::PWSTR| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s };
    let mut v = vec![];
    for i in 0..d.GetMonitorDevicePathCount()? {
        let id = HSTRING::from(take(d.GetMonitorDevicePathAt(i)?));
        // 记着但没接上的显示器取不到位置
        if let (Ok(r), Ok(p)) = (d.GetMonitorRECT(&id), d.GetWallpaper(&id)) { v.push((r, take(p))); }
    }
    Ok(v)
}

fn path() -> String {
    #[cfg(feature = "shot")]
    if let Ok(p) = std::env::var("DESKGLAZE_WALL") { return p; }
    let mut b = [0u16; 520];
    unsafe { let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, b.len() as u32, Some(b.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}

fn read(path: &str, sw: i32, sh: i32, bar: i32) -> Option<Wall> {
    let (w, h) = (sw / 2, sh / 2);
    if w < 16 || h < 16 { return None; }
    let px = decode(path, w, h).unwrap_or_else(|| {
        // 纯色桌面
        let c = unsafe { GetSysColor(COLOR_BACKGROUND) };
        [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255].repeat((w * h) as usize)
    });
    let rows = ((bar / 2).clamp(4, h) * w * 4) as usize;
    let avg = |b: &[u8]| (b.chunks_exact(4).map(|p| lum(p[0] as f32, p[1] as f32, p[2] as f32) as f64).sum::<f64>() / (rows / 4) as f64 / 255.0) as f32;
    let y0 = h - h / 4;
    Some(Wall { org: (0, 0), w, h: h - y0, y0, top: avg(&px[..rows]), bot: avg(&px[px.len() - rows..]), tone: tone(&px), px: px[(y0 * w * 4) as usize..].to_vec() })
}

/// 自检：整张图片，尺寸同屏幕
#[cfg(feature = "shot")]
pub fn picture(w: i32, h: i32) -> Option<Vec<u8>> { decode(&path(), w, h) }

/// 按「填充」方式缩放裁剪到 w × h
fn decode(path: &str, w: i32, h: i32) -> Option<Vec<u8>> {
    if path.is_empty() { return None; }
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let s = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        s.GetSize(&mut iw, &mut ih).ok()?;
        if iw == 0 || ih == 0 { return None; }
        let k = (w as f32 / iw as f32).max(h as f32 / ih as f32);
        let (tw, th) = (((iw as f32 * k).ceil() as i32).max(w), ((ih as f32 * k).ceil() as i32).max(h));
        if tw > 16384 || th > 16384 { return None; }
        let z = f.CreateBitmapScaler().ok()?;
        z.Initialize(&s, tw as u32, th as u32, WICBitmapInterpolationModeFant).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&z, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut v = vec![0u8; (w * h * 4) as usize];
        c.CopyPixels(&WICRect { X: (tw - w) / 2, Y: (th - h) / 2, Width: w, Height: h }, w as u32 * 4, &mut v).ok()?;
        Some(v)
    }
}

/// 屏幕上一行像素的代表色（按亮度取中位数，避开文字和图标）
pub fn row(x: i32, y: i32, w: i32) -> Option<u32> {
    if w < 32 { return None; }
    unsafe {
        let sd = GetDC(None);
        let md = CreateCompatibleDC(Some(sd));
        let b = CreateCompatibleBitmap(sd, w, 1);
        let old = SelectObject(md, b.into());
        let ok = BitBlt(md, 0, 0, w, 1, Some(sd), x, y, SRCCOPY).is_ok();
        SelectObject(md, old);
        // 一行就有整个屏幕那么宽，不能用给图标准备的限制
        let px = crate::gfx::dib_any(b, 16384).filter(|_| ok).map(|d| d.2);
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(md);
        ReleaseDC(None, sd);
        let px = px?;
        let mut v: Vec<(u32, u32)> = px.chunks_exact(4).step_by(7).map(|p| ((lum(p[0] as f32, p[1] as f32, p[2] as f32) * 16.0) as u32, (p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32)).collect();
        let m = v.len() / 2;
        Some(v.select_nth_unstable(m).1.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accent() {
        // 大片灰色里有一块暗橙：取橙色并提亮
        let mut px = [90u8, 90, 90, 255].repeat(20000);
        px.extend([20u8, 70, 140, 255].repeat(6000));
        let t = tone(&px);
        assert!(t >> 16 > 220 && (t >> 8 & 255) > (t & 255), "{t:06X}");
        assert_eq!(tone(&[90u8, 90, 90, 255].repeat(20000)), 0x0A84FF);
    }
}
