//! 应用名称的拼音搜索。读音由 Windows 自带的 ICU 转换，不必带字典；只在读取应用列表的子进程里加载，用完随进程释放。
//! 全拼、首字母、只打一半、几种混着打都能搜到；英文按单词首字母也能搜到。
use std::collections::HashSet;
use std::sync::Mutex;
use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::*;

pub fn han(c: char) -> bool { ('\u{4e00}'..='\u{9fff}').contains(&c) }

/// 应用名称里常见的多音字：ICU 只给一个读音，这里列出的都算
const MANY: &str = "乐le/yue 长chang/zhang 行xing/hang 重zhong/chong 调diao/tiao 会hui/kuai 传chuan/zhuan 藏cang/zang 率lü/shuai 单dan/shan 朝chao/zhao 校xiao/jiao 觉jue/jiao 大da/dai 都dou/du 还hai/huan 便bian/pian 参can/shen 曾ceng/zeng 差cha/chai 弹dan/tan 度du/duo 给gei/ji 盛sheng/cheng 识shi/zhi 省sheng/xing 说shuo/shui 宿su/xiu 提ti/di 降jiang/xiang 角jiao/jue 解jie/xie 露lu/lou 落luo/la 模mo/mu 屏ping/bing 强qiang/jiang 色se/shai 熟shu/shou 数shu/shuo 属shu/zhu 折zhe/she 着zhe/zhao/zhuo 扎za/zha 择ze/zhai 粘zhan/nian 系xi/ji 血xue/xie 薄bao/bo 核he/hu 圈quan/juan 卡ka/qia 车che/ju 查cha/zha 奇qi/ji 夹jia/ga 堡bao/bu 泊bo/po 秘mi/bi 脉mai/mo 什shen/shi 谁shei/shui 拓tuo/ta 番fan/pan 嗯en/n 哦o/e 阿a/e 了le/liao 地di/de 得de/dei 的de/di 壳ke/qiao 仔zi/zai 钥yao/yue";

type Open = unsafe extern "C" fn(*const u16, i32, i32, *const u16, i32, *mut core::ffi::c_void, *mut i32) -> *mut core::ffi::c_void;
type Trans = unsafe extern "C" fn(*const core::ffi::c_void, *mut u16, *mut i32, i32, i32, *mut i32, *mut i32);
/// 转换器（地址）与转换函数；None 是还没加载，Some(None) 是系统里没有
static ICU: Mutex<Option<Option<(usize, Trans)>>> = Mutex::new(None);

fn load() -> Option<(usize, Trans)> {
    unsafe {
        let m = LoadLibraryExW(w!("icu.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let open: Open = std::mem::transmute(GetProcAddress(m, s!("utrans_openU"))?);
        let trans: Trans = std::mem::transmute(GetProcAddress(m, s!("utrans_transUChars"))?);
        // 去掉声调，但留着 ü 的两点
        let id: Vec<u16> = "Han-Latin; NFD; [[:Mn:]-[\u{308}]] Remove; NFC".encode_utf16().collect();
        let mut e = 0;
        let h = open(id.as_ptr(), id.len() as i32, 0, std::ptr::null(), 0, std::ptr::null_mut(), &mut e);
        (e <= 0 && !h.is_null()).then_some((h as usize, trans))
    }
}
fn latin(s: &str) -> Option<String> {
    let mut g = ICU.lock().unwrap();
    let (h, f) = (*g.get_or_insert_with(load))?;
    let mut b: Vec<u16> = s.encode_utf16().collect();
    let (mut n, mut lim, mut e) = (b.len() as i32, b.len() as i32, 0);
    b.resize(b.len() * 8 + 16, 0);
    unsafe { f(h as _, b.as_mut_ptr(), &mut n, b.len() as i32, 0, &mut lim, &mut e); }
    (e <= 0).then(|| String::from_utf16_lossy(&b[..(n.max(0) as usize).min(b.len())]))
}

/// 名称里每个汉字的读音，空格隔开，多个读音用 / 隔开；ü 记作 v 和 u。没有汉字或转换不了时为空
pub fn read(name: &str) -> String {
    let v: Vec<char> = name.chars().filter(|c| han(*c)).collect();
    if v.is_empty() { return String::new(); }
    let t = latin(&v.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let t: Vec<&str> = t.split(' ').collect();
    if t.len() != v.len() { return String::new(); }
    let one = |c: char, r: &str| {
        let more = MANY.split(' ').find_map(|m| m.strip_prefix(c)).unwrap_or("");
        let mut o: Vec<String> = vec![];
        for r in std::iter::once(r).chain(more.split('/')) {
            for x in [r.replace('ü', "v"), r.replace('ü', "u")] { if !x.is_empty() && x.bytes().all(|b| b.is_ascii_lowercase()) && !o.contains(&x) { o.push(x); } }
        }
        // 转换不了的字占个位，免得后面的错开
        if o.is_empty() { "?".into() } else { o.join("/") }
    };
    v.iter().zip(t).map(|(c, r)| one(*c, r)).collect::<Vec<_>>().join(" ")
}

/// 名称里的一个字：小写、是否一个词的开头、读音
struct Unit<'a> { c: char, head: bool, say: Vec<&'a str> }
fn units<'a>(name: &str, read: &'a str) -> Vec<Unit<'a>> {
    let mut r = read.split(' ').filter(|s| !s.is_empty());
    let (mut v, mut was) = (vec![], ' ');
    for c in name.chars() {
        let head = han(c) || !was.is_alphanumeric() || han(was) || c.is_uppercase() && was.is_lowercase() || c.is_numeric() != was.is_numeric();
        if c.is_alphanumeric() {
            let say = if han(c) { r.next().map(|s| s.split('/').collect()).unwrap_or_default() } else { vec![] };
            v.push(Unit { c: c.to_lowercase().next().unwrap_or(c), head, say });
        }
        was = c;
    }
    v
}

/// 从第 i 个字起能不能把 q 用完；whole 要求名称也正好用完。dead 记下走不通的，免得反复试
fn eat(u: &[Unit], i: usize, q: &[char], whole: bool, dead: &mut HashSet<(usize, usize)>) -> bool {
    if q.is_empty() { return !whole || i == u.len(); }
    let Some(x) = u.get(i) else { return false };
    if dead.contains(&(i, q.len())) { return false; }
    let mut go = |j: usize, n: usize| eat(u, j, &q[n..], whole, dead);
    let ok = q[0] == x.c && (go(i + 1, 1)
        // 英文打了开头几个字母就跳到下一个词
        || !han(x.c) && (i + 1..u.len()).find(|&j| u[j].head).is_some_and(|j| go(j, 1)))
        || x.say.iter().any(|s| {
            let n = s.chars().zip(q).take_while(|(a, b)| a == *b).count();
            // 整个音节；最后一个字可以只打一半；中间的字可以只打声母
            n == s.len() && go(i + 1, n) || n == q.len() && go(i + 1, n) || n > 0 && go(i + 1, 1) || n > 1 && s.as_bytes()[1] == b'h' && go(i + 1, 2)
        });
    if !ok { dead.insert((i, q.len())); }
    ok
}

/// 匹配得有多好：0 正好是整个名称，1 从头开始，2 从中间某个词开始
pub fn hit(name: &str, read: &str, q: &str) -> Option<u8> {
    let q: Vec<char> = q.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(|c| if c == 'ü' { 'v' } else { c }).collect();
    if q.is_empty() { return None; }
    let u = units(name, read);
    if eat(&u, 0, &q, true, &mut HashSet::new()) { return Some(0); }
    let mut dead = HashSet::new();
    if eat(&u, 0, &q, false, &mut dead) { return Some(1); }
    // 只打一个字母时不从中间找，否则几乎什么都能对上
    (q.len() > 1 && (1..u.len()).any(|i| u[i].head && eat(&u, i, &q, false, &mut dead))).then_some(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads() {
        for (s, r) in [("微信", "wei xin"), ("QQ音乐", "yin le/yue"), ("绿色", "lv/lu se/shai"), ("Word", "")] { assert_eq!(read(s), r, "{s}"); }
        assert!(read("银行").ends_with("xing/hang"));
    }
    #[test]
    fn finds() {
        let h = |n: &str, q: &str| hit(n, &read(n), q);
        for q in ["wx", "weixin", "wei xin", "微信", "WeiXin", "weix", "wxin", "wxi", "微x", "微xin"] { assert_eq!(h("微信", q), Some(0), "{q}"); }
        for q in ["w", "wei", "we", "微"] { assert_eq!(h("微信", q), Some(1), "{q}"); }
        assert_eq!((h("企业微信", "weixin"), h("企业微信", "qywx"), h("微信开发者工具", "wx")), (Some(2), Some(0), Some(1)));
        // 多音字、ü、翘舌音的声母
        for (n, q) in [("QQ音乐", "qqyinyue"), ("QQ音乐", "qqyy"), ("QQ音乐", "yinyue"), ("网易云音乐", "wyyyy"), ("网易云音乐", "wangyiyun"), ("招商银行", "yinhang"), ("招商银行", "zhshyh"), ("绿色", "lvse"), ("绿色", "luse"), ("重庆", "chongqing"), ("设置", "shezhi")] { assert!(h(n, q).is_some(), "{n} {q}"); }
        // 英文单词首字母
        for (n, q) in [("Visual Studio Code", "vsc"), ("Visual Studio Code", "vscode"), ("WPS Office", "wpso"), ("PowerShell", "ps"), ("Git Bash", "gitbash"), ("Python 3.8", "py3")] { assert!(h(n, q).is_some(), "{n} {q}"); }
        for (n, q) in [("微信", "wxx"), ("微信", "xw"), ("微信", "weixim"), ("微信", "ei"), ("微信", "x"), ("Word", "od"), ("微信", " "), ("", "a")] { assert_eq!(h(n, q), None, "{n} {q}"); }
    }
    #[test]
    fn stays_fast() {
        let n = "a a".repeat(60);
        let t = std::time::Instant::now();
        assert_eq!(hit(&n, "", &format!("{}b", "a".repeat(80))), None);
        assert!(t.elapsed().as_millis() < 500);
    }
}
