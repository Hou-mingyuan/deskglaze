//! 跳转列表：任务（customDestinations 文件）+ 最近文档（IApplicationDocumentLists）
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug)]
pub struct Jump { pub title: String, pub target: String, pub args: String }

/// 系统用 CRC-64 对大写 AppID（UTF-16LE）求值作为文件名
pub fn app_hash(id: &str) -> u64 {
    let mut c = u64::MAX;
    for b in id.to_uppercase().encode_utf16().flat_map(|u| u.to_le_bytes()) {
        c ^= b as u64;
        for _ in 0..8 { c = if c & 1 != 0 { (c >> 1) ^ 0x92C6_4265_D321_39A4 } else { c >> 1 }; }
    }
    c
}

/// 没有显式 AppID 的程序，系统用「已知文件夹 GUID + 相对路径」作为 AppID
fn implicit_ids(exe: &str) -> Vec<String> {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let win = env("SystemRoot");
    let mut v = vec![];
    if exe.to_lowercase().ends_with("\\explorer.exe") { v.push("Microsoft.Windows.Explorer".into()); }
    for (g, base) in [
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", format!("{win}\\System32")),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", win.clone()),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", env("ProgramFiles(x86)")),
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", env("ProgramFiles")),
    ] {
        if !base.is_empty() && exe.len() > base.len() && exe.is_char_boundary(base.len()) && exe[..base.len()].eq_ignore_ascii_case(&base) && exe[base.len()..].starts_with('\\') {
            v.push(format!("{g}{}", &exe[base.len()..]));
            break;
        }
    }
    v.push(exe.to_string());
    v
}

fn title(l: &IShellLinkW) -> Option<String> {
    unsafe {
        let ps: IPropertyStore = l.cast().ok()?;
        let p = PropVariantToStringAlloc(&ps.GetValue(&PKEY_Title).ok()?).ok()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        if s.starts_with('@') {
            let mut b = [0u16; 256];
            SHLoadIndirectString(&HSTRING::from(&s), &mut b, None).ok()?;
            let n = b.iter().position(|&c| c == 0).unwrap_or(0);
            return Some(String::from_utf16_lossy(&b[..n]));
        }
        (!s.is_empty()).then_some(s)
    }
}

fn link(l: &IShellLinkW) -> Option<Jump> {
    unsafe {
        let mut b = [0u16; 1024];
        let z = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(0)]);
        let _ = l.GetPath(&mut b, std::ptr::null_mut(), 0);
        let target = z(&b);
        b.fill(0);
        let _ = l.GetArguments(&mut b);
        let args = z(&b);
        let title = title(l)?;
        (!target.is_empty()).then_some(Jump { title, target, args })
    }
}

fn tasks(hash: u64) -> Vec<Jump> {
    let p = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join(format!("Microsoft\\Windows\\Recent\\CustomDestinations\\{hash:x}.customDestinations-ms"));
    let Ok(d) = std::fs::read(p) else { return vec![] };
    if d.len() > 4 << 20 { return vec![]; }
    // 每个条目 = ShellLink CLSID + 标准 .lnk 数据（自带 0x4C 头与相同 CLSID）
    const HEAD: [u8; 20] = [0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    let mut v = vec![];
    let mut i = 0;
    while i + 20 <= d.len() && v.len() < 14 {
        if d[i..i + 20] == HEAD {
            unsafe {
                if let (Some(s), Ok(l)) = (SHCreateMemStream(Some(&d[i..])), CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)) {
                    if l.cast::<IPersistStream>().and_then(|p| p.Load(&s)).is_ok() {
                        if let Some(j) = link(&l) { v.push(j); }
                    }
                }
            }
            i += 20;
        } else { i += 1; }
    }
    v
}

fn recent(id: &str) -> Vec<Jump> {
    let mut v = vec![];
    unsafe {
        const CLSID: GUID = GUID::from_u128(0x86bec222_30f2_47e0_9f25_60d11cd75c28);
        let Ok(l) = CoCreateInstance::<_, IApplicationDocumentLists>(&CLSID, None, CLSCTX_INPROC_SERVER) else { return v };
        if l.SetAppID(&HSTRING::from(id)).is_err() { return v; }
        let Ok(a) = l.GetList::<IObjectArray>(ADLT_RECENT, 8) else { return v };
        for i in 0..a.GetCount().unwrap_or(0) {
            if let Ok(it) = a.GetAt::<IShellItem>(i) {
                let get = |k| it.GetDisplayName(k).ok().map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s });
                if let (Some(title), Some(target)) = (get(SIGDN_NORMALDISPLAY), get(SIGDN_DESKTOPABSOLUTEPARSING)) {
                    v.push(Jump { title, target, args: String::new() });
                }
            } else if let Ok(l) = a.GetAt::<IShellLinkW>(i) {
                if let Some(j) = link(&l) { v.push(j); }
            }
        }
    }
    v
}

/// (最近文档, 任务)
pub fn lists(exe: &str, aumid: &str) -> (Vec<Jump>, Vec<Jump>) {
    let mut ids = vec![];
    if !aumid.is_empty() { ids.push(aumid.to_string()); }
    if !exe.is_empty() { ids.extend(implicit_ids(exe)); }
    let r = ids.iter().map(|i| recent(i)).find(|v| !v.is_empty()).unwrap_or_default();
    let t = ids.iter().map(|i| tasks(app_hash(i))).find(|v| !v.is_empty()).unwrap_or_default();
    (r, t)
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_hash() {
        // 资源管理器的 AppID 与其在 Win10/11 上固定的文件名
        assert_eq!(format!("{:x}", super::app_hash("Microsoft.Windows.Explorer")), "f01b4d95cf55d32a");
    }
    #[test]
    fn implicit() {
        std::env::set_var("ProgramFiles", "C:\\Program Files");
        assert_eq!(super::implicit_ids("c:\\program files\\a\\b.exe")[0], "{6D809377-6AF0-444B-8957-A3773F02200E}\\a\\b.exe");
    }
}
