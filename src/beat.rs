//! 音乐律动：旁听系统正在播放的声音（回环采集），分成低音到高音五段，只算强弱，不保存也不传出任何声音。
//! 只在需要显示音乐条时运行，停止后线程退出。
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub const N: usize = 5;
static ON: AtomicBool = AtomicBool::new(false);
static RUN: AtomicBool = AtomicBool::new(false);
/// 听不到（独占模式、没有声卡）时由界面退回到总音量
static DEAF: AtomicBool = AtomicBool::new(false);
static OUT: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];

/// 开始或停止旁听
pub fn want(on: bool) {
    ON.store(on, Relaxed);
    if on && !RUN.swap(true, Relaxed) {
        let ok = std::thread::Builder::new().name("beat".into()).stack_size(256 * 1024).spawn(|| {
            unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
            while ON.load(Relaxed) {
                let r = unsafe { listen() };
                DEAF.store(r.is_err(), Relaxed);
                put([0.0; N]);
                // 输出设备换了马上重来；出错则隔一会儿再试
                if r.is_err() { for _ in 0..20 { if ON.load(Relaxed) { std::thread::sleep(Duration::from_millis(100)); } } }
            }
            RUN.store(false, Relaxed);
            unsafe { CoUninitialize(); }
        }).is_ok();
        if !ok { RUN.store(false, Relaxed); DEAF.store(true, Relaxed); }
    }
}
fn put(v: [f32; N]) { for (o, x) in OUT.iter().zip(v) { o.store(x.to_bits(), Relaxed); } }
/// 各段此刻的强弱 0..1；听不到时返回 None
pub fn bands() -> Option<[f32; N]> { (!DEAF.load(Relaxed)).then(|| std::array::from_fn(|i| f32::from_bits(OUT[i].load(Relaxed)))) }

/// 带通滤波器（峰值增益为 1）
struct Band { b: f32, a1: f32, a2: f32, x1: f32, x2: f32, y1: f32, y2: f32 }
impl Band {
    fn new(f: f32, rate: f32) -> Band {
        let w = std::f32::consts::TAU * (f / rate).min(0.45);
        let k = w.sin() / (2.0 * 0.9);
        let a0 = 1.0 + k;
        Band { b: k / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - k) / a0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
    fn step(&mut self, x: f32) -> f32 {
        let y = self.b * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2;
        (self.x2, self.x1, self.y2, self.y1) = (self.x1, x, self.y1, y);
        y
    }
}

/// 把声音变成五段强弱。每段按自己最近几秒的最大值归一，所以小音量时一样有起伏
pub struct Meter { bands: [Band; N], top: [f32; N], sum: [f32; N], n: u32, chunk: u32 }
impl Meter {
    pub fn new(rate: f32) -> Meter { Meter { bands: [70.0, 230.0, 750.0, 2400.0, 7000.0].map(|f| Band::new(f, rate)), top: [0.0; N], sum: [0.0; N], n: 0, chunk: (rate * 0.012) as u32 } }
    pub fn push(&mut self, x: f32) -> Option<[f32; N]> {
        for (b, s) in self.bands.iter_mut().zip(&mut self.sum) { let y = b.step(x); *s += y * y; }
        self.n += 1;
        if self.n < self.chunk { return None; }
        let mut o = [0.0; N];
        for i in 0..N {
            let e = (self.sum[i] / self.n as f32).sqrt();
            // 约 4 秒降到一半
            self.top[i] = (self.top[i] * 0.998).max(e).max(0.0006);
            // 平方拉开强弱差别：鼓点明显，底噪不动
            let v = (e / self.top[i]).clamp(0.0, 1.0);
            o[i] = v * v * (3.0 - 2.0 * v);
            self.sum[i] = 0.0;
        }
        self.n = 0;
        Some(o)
    }
}

unsafe fn listen() -> Result<()> {
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let id = |d: &IMMDevice| d.GetId().map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s });
    let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let me = id(&dev)?;
    let c: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
    let f = c.GetMixFormat()?;
    let (ch, bits, rate) = ((*f).nChannels as usize, (*f).wBitsPerSample, (*f).nSamplesPerSec);
    let r = c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, f, None);
    CoTaskMemFree(Some(f as _));
    r?;
    let cap: IAudioCaptureClient = c.GetService()?;
    c.Start()?;
    let mut m = Meter::new(rate as f32);
    let (mut heard, mut check) = (Instant::now(), Instant::now());
    while ON.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(9));
        while cap.GetNextPacketSize()? > 0 {
            let (mut p, mut n, mut fl) = (std::ptr::null_mut(), 0u32, 0u32);
            cap.GetBuffer(&mut p, &mut n, &mut fl, None, None)?;
            let quiet = fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            for i in 0..n as usize {
                // 混音格式几乎总是 32 位浮点；16 位的也认
                let x = if quiet { 0.0 } else if bits == 32 { (0..ch).map(|k| (p as *const f32).add(i * ch + k).read_unaligned()).sum::<f32>() / ch as f32 } else if bits == 16 { (0..ch).map(|k| (p as *const i16).add(i * ch + k).read_unaligned() as f32 / 32768.0).sum::<f32>() / ch as f32 } else { 0.0 };
                if let Some(v) = m.push(if x.is_finite() { x } else { 0.0 }) { put(v); }
            }
            cap.ReleaseBuffer(n)?;
            if !quiet { heard = Instant::now(); }
        }
        if heard.elapsed() > Duration::from_millis(120) { put([0.0; N]); }
        if check.elapsed() > Duration::from_secs(2) {
            check = Instant::now();
            // 换了默认输出设备：回到外层重新打开
            if id(&en.GetDefaultAudioEndpoint(eRender, eConsole)?)? != me { break; }
        }
    }
    let _ = c.Stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(m: &mut Meter, f: f32, amp: f32, n: usize) -> [f32; N] {
        let mut o = [0.0; N];
        for i in 0..n { if let Some(v) = m.push(amp * (i as f32 * f * std::f32::consts::TAU / 48000.0).sin()) { o = v; } }
        o
    }
    #[test]
    fn bands_follow_pitch() {
        // 先让每段都听到过声音，再单独放低音、高音
        for (f, i) in [(70.0, 0), (7000.0, 4)] {
            let mut m = Meter::new(48000.0);
            for f in [70.0, 230.0, 750.0, 2400.0, 7000.0] { feed(&mut m, f, 0.3, 9600); }
            let v = feed(&mut m, f, 0.3, 9600);
            assert!(v[i] > 0.8 && v.iter().enumerate().all(|(k, x)| k == i || *x < 0.5), "{f}: {v:?}");
            // 停下来很快归零
            assert!(feed(&mut m, f, 0.0, 9600).iter().all(|x| *x < 0.02));
        }
    }
}
