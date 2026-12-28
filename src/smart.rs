//! 灵动岛用的纯逻辑：认出复制的文字是什么、列表翻页、文件去重。不碰窗口，也不联网。
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};

/// 复制的文字是什么
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Text, Link, Color(u32), Path, /** 时间戳，换算成秒 */ Time(i64), Json }

pub fn kind(s: &str) -> Kind {
    let t = s.trim();
    if is_link(t) { return Kind::Link; }
    if let Some(c) = color(t) { return Kind::Color(c); }
    if path(t).is_some() { return Kind::Path; }
    if let Some(n) = stamp(t) { return Kind::Time(n); }
    if t.starts_with(['{', '[']) && serde_json::from_str::<serde::de::IgnoredAny>(t).is_ok() { return Kind::Json; }
    Kind::Text
}
pub fn is_link(t: &str) -> bool {
    let host = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://"));
    host.is_some_and(|h| !h.is_empty() && !h.starts_with('/')) && !t.contains(char::is_whitespace) && t.len() <= 2000
}
fn color(t: &str) -> Option<u32> {
    if let Some(h) = t.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        return match h.len() {
            3 => { let v = u32::from_str_radix(h, 16).ok()?; Some((v >> 8 & 15) * 0x110000 + (v >> 4 & 15) * 0x1100 + (v & 15) * 0x11) }
            6 => u32::from_str_radix(h, 16).ok(),
            _ => None,
        };
    }
    let v: Vec<u8> = t.strip_prefix("rgb(")?.strip_suffix(')')?.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [r, g, b] = v[..] else { return None };
    Some((r as u32) << 16 | (g as u32) << 8 | b as u32)
}
/// 单个完整路径；「复制文件地址」带的引号去掉
pub fn path(t: &str) -> Option<&str> {
    let t = t.trim();
    let t = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(t);
    let b = t.as_bytes();
    let full = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' || t.strip_prefix("\\\\").is_some_and(|x| x.starts_with(|c: char| c.is_alphanumeric()) && x.contains('\\'));
    (full && t.len() <= 1000 && !t.contains(|c: char| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))).then_some(t)
}
/// 10 位是秒，13 位是毫秒；只认 2001 到 2100 年之间的
fn stamp(t: &str) -> Option<i64> {
    if !t.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let n: i64 = t.parse().ok()?;
    let n = match t.len() { 10 => n, 13 => n / 1000, _ => return None };
    (1_000_000_000..4_102_444_800).contains(&n).then_some(n)
}

/// 换一种写法：颜色在两种写法间换，时间戳换成日期，JSON 排好版
pub fn turn(s: &str) -> Option<String> {
    let t = s.trim();
    match kind(t) {
        Kind::Color(c) => Some(if t.starts_with('#') { format!("rgb({}, {}, {})", c >> 16, c >> 8 & 255, c & 255) } else { format!("#{c:06X}") }),
        Kind::Time(n) => local(n),
        Kind::Json => Some(pretty(t)),
        _ => None,
    }
}
/// 本地时间，按那一天的夏令时算
pub fn local(secs: i64) -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(f: *const FILETIME, s: *mut SYSTEMTIME) -> i32;
        fn SystemTimeToTzSpecificLocalTime(z: *const u8, u: *const SYSTEMTIME, l: *mut SYSTEMTIME) -> i32;
    }
    let v = (secs + 11_644_473_600) * 10_000_000;
    let f = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    if unsafe { FileTimeToSystemTime(&f, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l) == 0 } { return None; }
    Some(format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute, l.wSecond))
}
/// 只动空白：键的先后、数字的写法都保持原样。传进来的必须是合法的 JSON
fn pretty(t: &str) -> String {
    let (mut o, mut deep, mut quoted, mut esc) = (String::with_capacity(t.len() * 2), 0usize, false, false);
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if quoted {
            o.push(c);
            if esc { esc = false; } else if c == '\\' { esc = true; } else if c == '"' { quoted = false; }
            continue;
        }
        let line = |o: &mut String, n: usize| { o.push('\n'); o.extend(std::iter::repeat_n("  ", n)); };
        match c {
            _ if c.is_whitespace() => {}
            '"' => { quoted = true; o.push(c); }
            '{' | '[' => {
                o.push(c);
                while it.peek().is_some_and(|c| c.is_whitespace()) { it.next(); }
                if let Some(e) = it.next_if(|c| matches!(c, '}' | ']')) { o.push(e); } else { deep += 1; line(&mut o, deep); }
            }
            '}' | ']' => { deep = deep.saturating_sub(1); line(&mut o, deep); o.push(c); }
            ',' => { o.push(c); line(&mut o, deep); }
            ':' => o.push_str(": "),
            _ => o.push(c),
        }
    }
    o
}

/// 第几页：(这一页从第几条到第几条, 页码, 一共几页)。页码超出时停在最后一页
pub fn leaf(n: usize, per: usize, at: usize) -> (std::ops::Range<usize>, usize, usize) {
    let all = n.div_ceil(per).max(1);
    let at = at.min(all - 1);
    (at * per..((at + 1) * per).min(n), at, all)
}

/// 放进中转站：返回 (新增, 已经有了, 放不下)
pub fn stash(shelf: &mut Vec<String>, files: Vec<String>, cap: usize) -> (usize, usize, usize) {
    let mut n = (0, 0, 0);
    for f in files {
        if shelf.iter().any(|x| x.eq_ignore_ascii_case(&f)) { n.1 += 1; } else if shelf.len() >= cap { n.2 += 1; } else { shelf.push(f); n.0 += 1; }
    }
    n
}

/// 自定义倒计时的分钟数加减一档
pub fn minutes(m: u32, up: bool) -> u32 {
    const V: [u32; 17] = [1, 2, 3, 5, 10, 15, 20, 25, 30, 40, 50, 60, 75, 90, 120, 180, 240];
    if up { V.into_iter().find(|v| *v > m).unwrap_or(240) } else { V.into_iter().rev().find(|v| *v < m).unwrap_or(1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kinds() {
        for (s, k) in [
            ("https://a.com/x?y=1", Kind::Link), ("https://", Kind::Text), ("https://a.com b", Kind::Text),
            ("#fff", Kind::Color(0xFFFFFF)), (" #0A84ff ", Kind::Color(0x0A84FF)), ("rgb(1, 2,3)", Kind::Color(0x010203)), ("rgb(1,2,300)", Kind::Text), ("#12", Kind::Text), ("#标题", Kind::Text),
            (r"C:\a b\c.txt", Kind::Path), ("\"D:\\x\\y\"", Kind::Path), (r"\\nas\share", Kind::Path), ("C:\\a\nC:\\b", Kind::Text), (r"\\", Kind::Text),
            ("1700000000", Kind::Time(1_700_000_000)), ("1700000000123", Kind::Time(1_700_000_000)), ("13800138000", Kind::Text), ("0000000000", Kind::Text),
            ("{\"a\":1}", Kind::Json), ("[1,2]", Kind::Json), ("{a}", Kind::Text), ("[草稿]", Kind::Text), ("", Kind::Text),
        ] { assert_eq!(kind(s), k, "{s}"); }
    }
    #[test]
    fn turns() {
        assert_eq!(turn("#0A84FF").as_deref(), Some("rgb(10, 132, 255)"));
        assert_eq!(turn("rgb(10, 132, 255)").as_deref(), Some("#0A84FF"));
        // 键的先后、长数字、字符串里的符号都不能变
        assert_eq!(turn(r#"{"b":12345678901234567890,"a":[ ],"s":"x,{\"}"}"#).unwrap(), "{\n  \"b\": 12345678901234567890,\n  \"a\": [],\n  \"s\": \"x,{\\\"}\"\n}");
        assert!(turn("1700000000").unwrap().starts_with("2023-11-1"));
        assert_eq!(turn("你好"), None);
    }
    #[test]
    fn leaves() {
        assert_eq!(leaf(12, 12, 0), (0..12, 0, 1));
        assert_eq!(leaf(13, 12, 1), (12..13, 1, 2));
        assert_eq!(leaf(50, 12, 9), (48..50, 4, 5));
        assert_eq!(leaf(0, 6, 3), (0..0, 0, 1));
    }
    #[test]
    fn stashes() {
        let v = |a: usize, b: usize| (a..b).map(|i| format!("C:\\{i}.txt")).collect::<Vec<_>>();
        for (n, want) in [(12, (12, 0, 0)), (13, (13, 0, 0)), (50, (50, 0, 0)), (51, (50, 0, 1))] { assert_eq!(stash(&mut vec![], v(0, n), 50), want); }
        let mut s = v(0, 49);
        // 满了以后，重复的仍然算重复
        assert_eq!(stash(&mut s, vec!["c:\\0.TXT".into(), "D:\\a".into(), "D:\\b".into(), "D:\\a".into()], 50), (1, 2, 1));
    }
    #[test]
    fn steps() {
        assert_eq!((minutes(15, true), minutes(15, false), minutes(1, false), minutes(240, true)), (20, 10, 1, 240));
    }
}
