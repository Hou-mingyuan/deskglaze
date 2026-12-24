//! 真正的液态玻璃：实时取得屏幕画面，在显卡上按凸透镜折射后显示在玻璃区域。
//! 系统自带的背景模糊只能整块模糊，做不出边缘弯折，所以要自己捕获画面。
//! 我们自己的窗口必须从捕获中排除，否则玻璃会折射到自己；代价是截图、录屏里也看不到它们。
//! 独立线程；玻璃后面的画面没变就不重画；没有可见的玻璃时停止捕获。
use crate::config::log;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{s, Interface, Result};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::*;

/// 设备与交换链可以跨线程使用；立即上下文只在本模块的线程里用
#[derive(Clone)]
struct Free<T>(T);
unsafe impl<T> Send for Free<T> {}

struct Core { dev: Free<ID3D11Device>, wake: isize, gen: usize, ui: isize }
/// 一块玻璃：窗口位置（屏幕物理像素）、窗口内的圆角矩形、模糊强度
#[derive(Clone)]
struct Slot { id: usize, x: i32, y: i32, w: i32, h: i32, shapes: Vec<([f32; 4], f32)>, blur: f32, scale: f32, chain: Free<IDXGISwapChain1>, on: bool, dirty: bool }

static CORE: Mutex<Option<Core>> = Mutex::new(None);
static SLOTS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);
/// 自检统计：捕获到的帧数、实际重画的次数
pub static SEEN: AtomicU32 = AtomicU32::new(0);
pub static DREW: AtomicU32 = AtomicU32::new(0);

pub fn on() -> bool { CORE.lock().unwrap().is_some() }
fn wake() { if let Some(c) = &*CORE.lock().unwrap() { unsafe { let _ = SetEvent(HANDLE(c.wake as _)); } } }

/// 开关；返回是否成功
pub fn set(want: bool, ui: HWND) -> bool {
    if want == on() { return true; }
    if !want {
        wake();
        *CORE.lock().unwrap() = None;
        return true;
    }
    let make = || -> Result<Core> {
        let mut dev = None;
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
            let dev = dev.ok_or_else(windows::core::Error::empty)?;
            Ok(Core { dev: Free(dev), wake: CreateEventW(None, false, true, None)?.0 as isize, gen: NEXT.fetch_add(1, Relaxed), ui: ui.0 as isize })
        }
    };
    match make() {
        Ok(c) => {
            let (dev, ev, gen) = (c.dev.clone(), c.wake, c.gen);
            *CORE.lock().unwrap() = Some(c);
            let ok = std::thread::Builder::new().name("lens".into()).spawn(move || {
                let dev = dev;
                unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
                if let Err(e) = run(&dev.0, ev, gen) {
                    log(&format!("液态玻璃停止: {e}"));
                    let mut c = CORE.lock().unwrap();
                    if c.as_ref().is_some_and(|c| c.gen == gen) {
                        let ui = c.take().unwrap().ui;
                        unsafe { let _ = PostMessageW(Some(HWND(ui as _)), crate::WM_NOTE, WPARAM(crate::NOTE_LENS), LPARAM(0)); }
                    }
                }
                unsafe { let _ = CloseHandle(HANDLE(ev as _)); }
            }).is_ok();
            if !ok { *CORE.lock().unwrap() = None; }
            ok
        }
        Err(e) => { log(&format!("液态玻璃不可用: {e}")); false }
    }
}

/// 界面线程持有的一块玻璃
pub struct Pane { id: usize, pub chain: IDXGISwapChain1 }
impl Pane {
    pub fn new(scale: f32) -> Option<Pane> {
        let dev = CORE.lock().unwrap().as_ref()?.dev.clone().0;
        let chain = unsafe {
            let f: IDXGIFactory2 = dev.cast::<IDXGIDevice>().ok()?.GetAdapter().ok()?.GetParent().ok()?;
            f.CreateSwapChainForComposition(&dev, &DXGI_SWAP_CHAIN_DESC1 { Width: 8, Height: 8, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED, ..Default::default() }, None)
        };
        let chain = chain.map_err(|e| log(&format!("液态玻璃画布: {e}"))).ok()?;
        let id = NEXT.fetch_add(1, Relaxed);
        SLOTS.lock().unwrap().push(Slot { id, x: 0, y: 0, w: 0, h: 0, shapes: vec![], blur: 1.0, scale, chain: Free(chain.clone()), on: false, dirty: false });
        Some(Pane { id, chain })
    }
    fn edit(&self, f: impl FnOnce(&mut Slot) -> bool) {
        let hit = SLOTS.lock().unwrap().iter_mut().find(|s| s.id == self.id).is_some_and(|s| { let d = f(s); s.dirty |= d; d });
        if hit { wake(); }
    }
    pub fn place(&self, x: i32, y: i32, w: i32, h: i32) {
        self.edit(|s| { let d = (s.x, s.y, s.w, s.h) != (x, y, w, h); (s.x, s.y, s.w, s.h) = (x, y, w, h); d });
    }
    /// 圆角矩形用窗口内的物理像素表示；blur 0..1
    pub fn shapes(&self, v: Vec<([f32; 4], f32)>, blur: f32) {
        self.edit(|s| { let d = s.shapes != v || s.blur != blur; s.shapes = v; s.blur = blur; d });
    }
    pub fn show(&self, on: bool) { self.edit(|s| { let d = s.on != on; s.on = on; d }); }
    /// 自检：读回玻璃的像素（宽, 高, BGRA）
    #[cfg(feature = "shot")]
    pub fn read(&self) -> Option<(u32, u32, Vec<u8>)> {
        let (tx, rx) = std::sync::mpsc::channel();
        *GRAB.lock().unwrap() = Some((self.id, tx));
        self.edit(|_| true);
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }
}
impl Drop for Pane { fn drop(&mut self) { SLOTS.lock().unwrap().retain(|s| s.id != self.id); wake(); } }
#[cfg(feature = "shot")]
#[allow(clippy::type_complexity)]
static GRAB: Mutex<Option<(usize, std::sync::mpsc::Sender<(u32, u32, Vec<u8>)>)>> = Mutex::new(None);

// ---------- 显卡 ----------

/// 边缘一圈按圆弧截面的透镜向内折射，红绿蓝折射率略有不同；光从左上来，亮边随法线变化
const SHADER: &str = r#"
Texture2D t : register(t0); SamplerState s : register(s0);
cbuffer C : register(b0) { float4 box; float2 off; float2 tex; float rad; float band; float push; float lod; };
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1); }
float sd(float2 p) { float2 h = box.zw * .5; float2 q = abs(p - box.xy - h) - h + rad; return length(max(q, 0)) + min(max(q.x, q.y), 0) - rad; }
float3 at(float2 p, float l) { return t.SampleLevel(s, (p + off) / tex, l).rgb; }
float3 soft(float2 p) {
  if (lod < .05) return at(p, 0);
  float r = exp2(lod) * .8; float3 c = at(p, lod) * .16;
  [unroll] for (int i = 0; i < 6; i++) { float a = i * 1.0472; float2 d = float2(cos(a), sin(a)); c += at(p + d * r, lod) * .085 + at(p + float2(-d.y, d.x) * r * 1.9, lod) * .055; }
  return c;
}
float4 ps(float4 v : SV_Position) : SV_Target {
  float2 p = v.xy; float d = -sd(p); float cov = saturate(d + .5);
  if (cov <= 0) discard;
  float e = 1 - saturate(d / band);
  float2 n = float2(sd(p + float2(.5, 0)) - sd(p - float2(.5, 0)), sd(p + float2(0, .5)) - sd(p - float2(0, .5)));
  n /= max(length(n), .001);
  float m = push * (1 - sqrt(saturate(1 - e * e)));
  float3 c = e > .02 ? float3(soft(p - n * m * .9).r, soft(p - n * m).g, soft(p - n * m * 1.1).b) : soft(p);
  float l = dot(c, float3(.2126, .7152, .0722));
  c = l + (c - l) * 1.3;
  float g = dot(n, float2(-.55, -.835));
  c += pow(abs(g), 2.5) * smoothstep(.72, 1, e) * (g > 0 ? .34 : .20);
  c -= smoothstep(.0, .8, e) * (1 - smoothstep(.8, 1, e)) * .05;
  return float4(saturate(c) * cov, cov);
}"#;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Consts { rect: [f32; 4], off: [f32; 2], tex: [f32; 2], rad: f32, band: f32, push: f32, lod: f32 }

/// 比较画面是否变化用的层级：每格代表 16×16 像素
const CELL: u32 = 4;

struct Screen { tex: ID3D11Texture2D, srv: ID3D11ShaderResourceView, small: ID3D11Texture2D, w: u32, h: u32, last: Vec<u8>, pitch: usize }
struct Cap { pool: Direct3D11CaptureFramePool, session: GraphicsCaptureSession, size: SizeInt32 }
impl Drop for Cap { fn drop(&mut self) { let _ = self.session.Close(); let _ = self.pool.Close(); } }

fn compile(entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Result<Vec<u8>> {
    let (mut b, mut err) = (None, None);
    unsafe {
        let r = D3DCompile(SHADER.as_ptr() as _, SHADER.len(), None, None, None, entry, target, 0, 0, &mut b, Some(&mut err));
        if let Some(e) = err.filter(|_| r.is_err()) { log(&format!("着色器: {}", String::from_utf8_lossy(std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize())))); }
        r?;
        let b = b.ok_or_else(windows::core::Error::empty)?;
        Ok(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

impl Screen {
    fn new(dev: &ID3D11Device, w: u32, h: u32) -> Result<Screen> {
        let none = windows::core::Error::empty;
        unsafe {
            let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 6, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, CPUAccessFlags: 0, MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 };
            let (mut tex, mut srv, mut small) = (None, None, None);
            dev.CreateTexture2D(&d, None, Some(&mut tex))?;
            let tex = tex.ok_or_else(none)?;
            dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: (w >> CELL).max(1), Height: (h >> CELL).max(1), MipLevels: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d }, None, Some(&mut small))?;
            Ok(Screen { tex, srv: srv.ok_or_else(none)?, small: small.ok_or_else(none)?, w, h, last: vec![], pitch: 0 })
        }
    }
    /// 换上新画面；返回缩略图里每一格是否变化
    fn load(&mut self, ctx: &ID3D11DeviceContext, src: &ID3D11Texture2D) -> Result<Vec<bool>> {
        unsafe {
            ctx.CopySubresourceRegion(&self.tex, 0, 0, 0, 0, src, 0, Some(&D3D11_BOX { left: 0, top: 0, front: 0, right: self.w, bottom: self.h, back: 1 }));
            ctx.GenerateMips(&self.srv);
            ctx.CopySubresourceRegion(&self.small, 0, 0, 0, 0, &self.tex, CELL, None);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&self.small, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let (cw, ch) = ((self.w >> CELL).max(1) as usize, (self.h >> CELL).max(1) as usize);
            let mut now = Vec::with_capacity(cw * ch * 4);
            for y in 0..ch { now.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), cw * 4)); }
            ctx.Unmap(&self.small, 0);
            let first = self.last.len() != now.len();
            let diff = (0..cw * ch).map(|i| first || self.last[i * 4..i * 4 + 3] != now[i * 4..i * 4 + 3]).collect();
            (self.last, self.pitch) = (now, cw);
            Ok(diff)
        }
    }
    /// 玻璃后面（外扩折射距离）有没有变化
    fn touched(&self, diff: &[bool], s: &Slot) -> bool {
        let (cw, ch) = (self.pitch as i32, (diff.len() / self.pitch.max(1)) as i32);
        s.shapes.iter().any(|(r, _)| {
            let c = 1 << CELL;
            let (l, t) = (((s.x + r[0] as i32) / c - 1).clamp(0, cw), ((s.y + r[1] as i32) / c - 1).clamp(0, ch));
            let (e, b) = (((s.x + (r[0] + r[2]) as i32) / c + 2).clamp(0, cw), ((s.y + (r[1] + r[3]) as i32) / c + 2).clamp(0, ch));
            (t..b).any(|y| (l..e).any(|x| diff[(y * cw + x) as usize]))
        })
    }
}

fn capture(winrt: &IDirect3DDevice, ev: isize) -> Result<Cap> {
    let f = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe { f.CreateForMonitor(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY))? };
    let size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    pool.FrameArrived(&TypedEventHandler::new(move |_, _| { unsafe { let _ = SetEvent(HANDLE(ev as _)); } Ok(()) }))?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    session.SetIsBorderRequired(false)?;
    session.StartCapture()?;
    Ok(Cap { pool, session, size })
}

fn run(dev: &ID3D11Device, ev: isize, gen: usize) -> Result<()> {
    let none = windows::core::Error::empty;
    let alive = || CORE.lock().unwrap().as_ref().is_some_and(|c| c.gen == gen);
    unsafe {
        let ctx = dev.GetImmediateContext()?;
        let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()?;
        let (v, p) = (compile(s!("vs"), s!("vs_4_0"))?, compile(s!("ps"), s!("ps_4_0"))?);
        let (mut vs, mut ps, mut sm, mut cb) = (None, None, None, None);
        dev.CreateVertexShader(&v, None, Some(&mut vs))?;
        dev.CreatePixelShader(&p, None, Some(&mut ps))?;
        dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut sm))?;
        dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Consts>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut cb))?;
        let cb = cb.ok_or_else(none)?;
        ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.VSSetShader(vs.as_ref(), None);
        ctx.PSSetShader(ps.as_ref(), None);
        ctx.PSSetSamplers(0, Some(&[sm]));
        ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));

        let (mut cap, mut screen): (Option<Cap>, Option<Screen>) = (None, None);
        let mut sizes: HashMap<usize, (u32, u32)> = HashMap::new();
        let (mut idle, mut drawn) = (Instant::now(), Instant::now() - Duration::from_secs(1));
        loop {
            WaitForSingleObject(HANDLE(ev as _), if cap.is_some() { 1000 } else { INFINITE });
            if !alive() { return Ok(()); }
            // 高刷新率屏幕上也不超过每秒 60 次
            let gap = drawn.elapsed();
            if gap < Duration::from_millis(15) { std::thread::sleep(Duration::from_millis(15) - gap); }

            let live: Vec<Slot> = {
                let mut v = SLOTS.lock().unwrap();
                let out = v.iter().filter(|s| s.on && s.w > 0 && s.h > 0 && s.shapes.iter().any(|r| r.0[2] > 1.0 && r.0[3] > 1.0)).cloned().collect();
                v.iter_mut().for_each(|s| s.dirty = false);
                sizes.retain(|k, _| v.iter().any(|s| s.id == *k));
                out
            };
            if live.is_empty() {
                // 全屏、Dock 隐藏时：两秒后停掉捕获
                if idle.elapsed() > Duration::from_secs(2) { (cap, screen) = (None, None); }
                continue;
            }
            idle = Instant::now();

            let mut diff = vec![];
            #[cfg(feature = "shot")]
            if screen.is_none() && std::env::var_os("DESKGLAZE_WALL").is_some() {
                // 自检用指定的图片代替真实屏幕
                let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                if let Some(px) = crate::wall::picture(w, h) {
                    let mut t = None;
                    dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: w as u32, Height: h as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() }, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr() as _, SysMemPitch: w as u32 * 4, SysMemSlicePitch: 0 }), Some(&mut t))?;
                    let mut sc = Screen::new(dev, w as u32, h as u32)?;
                    diff = sc.load(&ctx, &t.ok_or_else(none)?)?;
                    screen = Some(sc);
                }
            }
            let fake = cfg!(feature = "shot") && std::env::var_os("DESKGLAZE_WALL").is_some();
            if !fake {
                if cap.is_none() { cap = Some(capture(&winrt, ev)?); }
                let c = cap.as_mut().unwrap();
                // 只要最新的一帧
                let mut newest = None;
                while let Ok(f) = c.pool.TryGetNextFrame() { newest = Some(f); SEEN.fetch_add(1, Relaxed); }
                if let Some(f) = newest {
                    let n = f.ContentSize()?;
                    let src: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                    if (n.Width, n.Height) != (c.size.Width, c.size.Height) && n.Width > 0 && n.Height > 0 {
                        c.size = n;
                        screen = None;
                        let _ = f.Close();
                        c.pool.Recreate(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, n)?;
                        continue;
                    }
                    if screen.is_none() { screen = Some(Screen::new(dev, n.Width as u32, n.Height as u32)?); }
                    diff = screen.as_mut().unwrap().load(&ctx, &src)?;
                    let _ = f.Close();
                }
            }
            let Some(sc) = &screen else { continue };

            for q in &live {
                if !q.dirty && sizes.contains_key(&q.id) && !(!diff.is_empty() && sc.touched(&diff, q)) { continue; }
                let size = (q.w as u32, q.h as u32);
                let chain = &q.chain.0;
                if sizes.get(&q.id) != Some(&size) {
                    ctx.OMSetRenderTargets(None, None);
                    ctx.Flush();
                    chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                    sizes.insert(q.id, size);
                }
                let buf: ID3D11Texture2D = chain.GetBuffer(0)?;
                let mut rtv = None;
                dev.CreateRenderTargetView(&buf, None, Some(&mut rtv))?;
                let rtv = rtv.ok_or_else(none)?;
                ctx.ClearRenderTargetView(&rtv, &[0.0; 4]);
                ctx.OMSetRenderTargets(Some(&[Some(rtv)]), None);
                ctx.PSSetShaderResources(0, Some(&[Some(sc.srv.clone())]));
                let mut rs = None;
                dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rs))?;
                ctx.RSSetState(rs.as_ref());
                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
                for (r, rad) in &q.shapes {
                    if r[2] <= 1.0 || r[3] <= 1.0 { continue; }
                    let short = r[2].min(r[3]);
                    let band = (short * 0.42).min(26.0 * q.scale).max(2.0);
                    let c = Consts { rect: *r, off: [q.x as f32, q.y as f32], tex: [sc.w as f32, sc.h as f32], rad: rad.min(short / 2.0), band, push: band * 1.7, lod: q.blur * 3.6 };
                    ctx.UpdateSubresource(&cb, 0, None, &c as *const _ as _, 0, 0);
                    ctx.RSSetScissorRects(Some(&[RECT { left: r[0] as i32 - 1, top: r[1] as i32 - 1, right: (r[0] + r[2]) as i32 + 2, bottom: (r[1] + r[3]) as i32 + 2 }]));
                    ctx.Draw(3, 0);
                }
                #[cfg(feature = "shot")]
                grab(dev, &ctx, &buf, q.id);
                ctx.OMSetRenderTargets(None, None);
                chain.Present(0, DXGI_PRESENT(0)).ok()?;
                DREW.fetch_add(1, Relaxed);
            }
            drawn = Instant::now();
        }
    }
}

#[cfg(feature = "shot")]
unsafe fn grab(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, src: &ID3D11Texture2D, id: usize) {
    let mut g = GRAB.lock().unwrap();
    if g.as_ref().is_none_or(|x| x.0 != id) { return; }
    let (_, tx) = g.take().unwrap();
    let mut d = D3D11_TEXTURE2D_DESC::default();
    src.GetDesc(&mut d);
    (d.BindFlags, d.MiscFlags, d.Usage, d.CPUAccessFlags) = (0, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32);
    let mut t = None;
    if dev.CreateTexture2D(&d, None, Some(&mut t)).is_err() { return; }
    let Some(t) = t else { return };
    ctx.CopyResource(&t, src);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    if ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_err() { return; }
    let mut o = vec![];
    for y in 0..d.Height as usize { o.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), d.Width as usize * 4)); }
    ctx.Unmap(&t, 0);
    let _ = tx.send((d.Width, d.Height, o));
}
