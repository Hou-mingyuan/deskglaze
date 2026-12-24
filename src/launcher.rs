//! 应用面板：筛选、分类、搜索、使用统计、图标缓存与绘制。
//! 名称、分类和图标存在 apps.cache，打开时直接读取，不必等子进程重新向 Shell 索取。
use crate::app::*;
use crate::config::*;
use crate::gfx::*;
use crate::popup::*;
use crate::tasks::Pixels;
use crate::*;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::PWSTR;

pub const PREFIX: &str = "shell:AppsFolder\\";
pub const KINDS: [&str; 9] = ["AI 助手", "社交沟通", "办公效率", "上网与远程", "开发工具", "影音图像", "游戏", "系统工具", "其他"];
const TABS: [&str; 4] = ["常用", "全部", "字母", "类型"];
const DAY: u64 = 864_000_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub target: String,
    /// 0 应用 1 系统管理工具、附属入口 2 卸载程序、文档、网址、文件夹
    pub tier: u8,
    /// KINDS 下标
    pub kind: u8,
    /// 名称的拼音首字母（英文、数字原样小写）
    pub py: String,
}

impl Item {
    /// id 是 AppsFolder 里的标识，path / args 是快捷方式指向的目标
    pub fn new(name: &str, id: &str, path: &str, args: &str) -> Item {
        Item { name: name.into(), target: format!("{PREFIX}{id}"), tier: tier(name, id, path, args), kind: kind(name, id, path, args), py: initials(name) }
    }
    pub fn pack(&self) -> [String; 3] { [self.name.clone(), self.target.clone(), format!("{}{}{}", self.tier, self.kind, self.py)] }
    pub fn unpack(name: String, target: String, s: &str) -> Item {
        let d = |i: usize| s.as_bytes().get(i).map(|b| b.wrapping_sub(b'0')).filter(|b| *b < 10).unwrap_or(0);
        Item { name, target, tier: d(0), kind: d(1).min(KINDS.len() as u8 - 1), py: s.get(2..).unwrap_or("").into() }
    }
    fn letter(&self) -> char { self.py.chars().next().filter(|c| c.is_ascii_lowercase()).map(|c| c.to_ascii_uppercase()).unwrap_or('#') }
}

/// 带参数、且与另一个入口指向同一程序的，是附属入口（如「听歌识曲」「关于 Java」）
pub fn demote(v: &mut [(Item, String, String)]) {
    let main: Vec<String> = v.iter().filter(|x| x.2.is_empty() && !x.1.is_empty()).map(|x| x.1.to_lowercase()).collect();
    for x in v.iter_mut() { if !x.2.is_empty() && x.0.tier == 0 && main.contains(&x.1.to_lowercase()) { x.0.tier = 1; } }
}

fn stem(p: &str) -> &str { let f = p.rsplit(['\\', '/']).next().unwrap_or(p); f.rsplit_once('.').map(|x| x.0).unwrap_or(f) }

fn tier(name: &str, id: &str, path: &str, args: &str) -> u8 {
    // 商店应用都有正规入口
    if id.contains('!') { return 0; }
    let (n, a) = (name.to_lowercase(), args.to_lowercase());
    let p = if path.is_empty() { id.to_lowercase() } else { path.to_lowercase() };
    if p.contains("://") { return 2; }
    // 回收站在 Dock 上已有
    if p.starts_with("::") { return if p.contains("645ff040") { 1 } else { 0 }; }
    if !p.contains('\\') { return 0; }
    let ext = p.rsplit('\\').next().and_then(|f| f.rsplit_once('.')).map(|x| x.1).unwrap_or("");
    // 不是程序：网址、帮助文档、文件夹
    if !["exe", "msc", "bat", "cmd", "com", "lnk", "ps1", "cpl", "jar", "scr", "pyw", "appref-ms"].contains(&ext) { return 2; }
    let s = stem(&p);
    if s.starts_with("unins") || s.contains("uninst") || n.starts_with("uninstall") || n.starts_with("卸载") { return 2; }
    if [".txt", ".chm", ".htm", "-m pydoc"].iter().any(|k| a.contains(k)) || (s == "explorer" && !a.is_empty()) { return 2; }
    // 与系统开始菜单一致：管理工具收在「Windows 工具」里，不单独列出
    if id == "Microsoft.Windows.AdministrativeTools" || ["taskmgr", "mstsc"].contains(&s) { return 0; }
    (p.contains(":\\windows\\") || ext == "bat" || ext == "cmd") as u8
}

/// 按顺序匹配，先中先得；英文词要求出现在单词开头
const RULES: [(u8, &[&str]); 11] = [
    (7, &["输入法"]),
    (0, &["chatgpt", "claude", "copilot", "豆包", "doubao", "kimi", "deepseek", "元宝", "通义", "千问", "文心", "智谱", "gemini", "ollama", "lm studio", "perplexity", "openai"]),
    (3, &["浏览器", "browser"]),
    (6, &["游戏", "game", "steam", "xbox", "模拟器", "solitaire", "wegame", "battle.net", "minecraft", "epic games", "ubisoft"]),
    (5, &["音乐", "music", "播放器", "player", "media", "视频", "video studio", "画图", "paint", "相机", "camera", "录音", "照片", "photo", "图片", "看图", "截图", "剪映", "clipchamp", "premiere", "illustrator", "after effects", "vlc", "spotify", "obs", "blender", "figma", "听歌", "audio", "nahimic", "anyvid", "bilibili", "哔哩", "爱奇艺", "优酷"]),
    (1, &["微信", "weixin", "wechat", "钉钉", "dingtalk", "飞书", "feishu", "lark", "teams", "slack", "discord", "telegram", "whatsapp", "skype", "zoom", "会议", "bizconf", "邮箱", "mail", "outlook", "手机连接", "qq", "tim"]),
    (4, &["visual studio", "vs 20", "vs code", "code", "cursor", "trae", "windsurf", "intellij", "idea", "pycharm", "webstorm", "goland", "clion", "rider", "phpstorm", "datagrip", "android studio", "antigravity", "git", "docker", "python", "anaconda", "node", "nvm", "navicat", "dbeaver", "mysql", "redis", "mongodb", "postman", "apifox", "mqttx", "终端", "terminal", "finalshell", "xshell", "xftp", "putty", "puttygen", "pageant", "psftp", "windterm", "hbuilder", "wsl", "sdk", "dev home", "developer", "debug", "java", "jumpserver", "notepad--", "notepad++", "sublime", "windows app cert", "堡垒机", "微信开发者"]),
    (3, &["chrome", "edge", "firefox", "夸克", "quark", "vpn", "openvpn", "easyconnect", "atrust", "todesk", "远程", "remote", "网盘", "迅雷", "thunder", "下载", "clash", "v2ray", "anydesk", "向日葵", "teamviewer", "连连控", "asklink", "云电脑", "猫猫云", "快速助手"]),
    (2, &["word", "excel", "powerpoint", "access", "onenote", "office", "wps", "pdf", "acrobat", "notion", "obsidian", "to do", "todo", "便笺", "sticky", "日历", "calendar", "记事本", "onedrive", "power automate", "印象笔记", "有道", "滴答"]),
    (7, &["设置", "控制", "bandizip", "7-zip", "winrar", "crystaldisk", "清理", "备份", "amd", "nvidia", "intel", "windhawk", "资源管理器", "everything", "计算器", "时钟", "驱动", "安全中心", "运行"]),
    (8, &[]),
];

fn word(t: &str, k: &str) -> bool {
    let en = k.as_bytes()[0].is_ascii_alphanumeric();
    t.match_indices(k).any(|(i, _)| !en || !t[..i].ends_with(|c: char| c.is_ascii_alphabetic()))
}

fn kind(name: &str, id: &str, path: &str, args: &str) -> u8 {
    let p = path.to_lowercase();
    let win = p.contains(":\\windows\\");
    if win && args.is_empty() { return 7; }
    if p.contains("\\steamapps\\") { return 6; }
    let t = format!("{} {} {}", name.to_lowercase(), stem(&id.to_lowercase()), stem(&p));
    let id_word = id.rsplit('\\').next().unwrap_or(id).to_lowercase();
    if let Some(r) = RULES.iter().find(|r| r.1.iter().any(|k| word(&t, k) || (!id_word.starts_with("microsoft") && word(&id_word, k)))) { return r.0; }
    if win || id.starts_with("Microsoft.Windows") || id.starts_with("MicrosoftWindows") || (id.starts_with("Microsoft") && id.contains('!')) { 7 } else { 8 }
}

/// 汉字的拼音首字母：借系统的拼音排序，与每个字母的第一个字比较
fn initial(c: char) -> Option<char> {
    if c.is_ascii_alphanumeric() { return Some(c.to_ascii_lowercase()); }
    if !('\u{4e00}'..='\u{9fff}').contains(&c) { return None; }
    const FIRST: [(char, char); 23] = [
        ('阿', 'a'), ('八', 'b'), ('嚓', 'c'), ('哒', 'd'), ('妸', 'e'), ('发', 'f'), ('旮', 'g'), ('哈', 'h'), ('讥', 'j'), ('咔', 'k'), ('垃', 'l'), ('妈', 'm'),
        ('拿', 'n'), ('哦', 'o'), ('啪', 'p'), ('期', 'q'), ('然', 'r'), ('撒', 's'), ('塌', 't'), ('挖', 'w'), ('昔', 'x'), ('压', 'y'), ('匝', 'z'),
    ];
    use windows::Win32::Globalization::*;
    let less = |b: char| { let (x, y) = ([c as u16], [b as u16]); unsafe { CompareStringEx(w!("zh-CN"), COMPARE_STRING_FLAGS(0), &x, &y, None, None, None) == CSTR_LESS_THAN } };
    let n = FIRST.partition_point(|f| !less(f.0));
    Some(FIRST[n.max(1) - 1].1)
}
fn initials(s: &str) -> String { s.chars().filter_map(initial).collect() }

// ---------- 使用统计 ----------

/// 应用标识（小写） → (次数, 上次使用的 FILETIME)
pub type Used = HashMap<String, (u32, u64)>;

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000).unwrap_or(0) }
fn id_of(target: &str) -> String { target.strip_prefix(PREFIX).unwrap_or(target).to_lowercase() }
fn rot13(s: &str) -> String {
    s.chars().map(|c| match c { 'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char, 'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char, _ => c }).collect()
}
fn parse_used(s: &str) -> Used {
    s.lines().filter_map(|l| { let mut p = l.splitn(3, '|'); Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.to_string())) }).map(|(n, t, k)| (k, (n, t))).collect()
}
fn used_file() -> std::path::PathBuf { dir().join("usage.txt") }

/// 从面板启动的记在本程序里，再合并 Windows 自己的启动统计。只在本机读取，不外传
pub fn used() -> Used {
    use windows::Win32::System::Registry::*;
    let mut m = parse_used(&std::fs::read_to_string(used_file()).unwrap_or_default());
    unsafe {
        let mut k = HKEY::default();
        let p = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\\Count");
        if RegOpenKeyExW(HKEY_CURRENT_USER, p, None, KEY_READ, &mut k).is_err() { return m; }
        for i in 0..5000 {
            let (mut name, mut n, mut d, mut c) = ([0u16; 1024], 1024u32, [0u8; 72], 72u32);
            let e = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(d.as_mut_ptr()), Some(&mut c));
            if e == ERROR_NO_MORE_ITEMS { break; }
            if e.is_err() || c != 72 { continue; }
            let count = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
            let last = u64::from_le_bytes(std::array::from_fn(|i| d[60 + i]));
            if count == 0 || last == 0 { continue; }
            let u = m.entry(rot13(&String::from_utf16_lossy(&name[..n as usize])).to_lowercase()).or_default();
            *u = (u.0.saturating_add(count), u.1.max(last));
        }
        let _ = RegCloseKey(k);
    }
    m
}
pub fn record(target: &str) {
    let mut m = parse_used(&std::fs::read_to_string(used_file()).unwrap_or_default());
    let u = m.entry(id_of(target)).or_default();
    *u = (u.0 + 1, now());
    let s: String = m.iter().map(|(k, (n, t))| format!("{n}|{t}|{k}\n")).collect();
    let _ = std::fs::write(used_file(), s);
}

// ---------- 分组 ----------

/// 搜索：名称或拼音首字母，开头匹配的排前面
fn rank(i: &Item, q: &str) -> Option<u8> {
    let n = i.name.to_lowercase();
    if n.starts_with(q) { Some(0) } else if i.py.starts_with(q) { Some(1) } else if n.contains(q) { Some(2) } else if q.len() > 1 && i.py.contains(q) { Some(3) } else { None }
}

/// 要显示的内容：(标题, 应用下标)；标题为空则不画
pub fn sections(all: &[Item], q: &str, tab: u8, c: &Config, used: &Used, now: u64) -> Vec<(String, Vec<usize>)> {
    let q = q.trim().to_lowercase();
    let find = !q.is_empty();
    // 系统管理工具平时不列出，但能搜到
    let ok = |i: &Item| (i.tier == 0 || i.tier == 1 && (c.apps_tools || find) || i.tier == 2 && c.apps_junk) && !c.hidden.contains(&i.target);
    if find {
        let mut v: Vec<(u8, u8, usize)> = all.iter().enumerate().filter(|x| ok(x.1)).filter_map(|(k, i)| rank(i, &q).map(|r| (r, i.tier, k))).collect();
        v.sort();
        return if v.is_empty() { vec![] } else { vec![(String::new(), v.into_iter().map(|x| x.2).collect())] };
    }
    let list: Vec<usize> = (0..all.len()).filter(|&k| ok(&all[k])).collect();
    let mut out: Vec<(String, Vec<usize>)> = match tab {
        0 => {
            // 用过的管理工具也算常用
            let mut v: Vec<(usize, (u32, u64))> = all.iter().enumerate().filter(|(_, i)| i.tier < 2 && !c.hidden.contains(&i.target)).filter_map(|(k, i)| used.get(&id_of(&i.target)).map(|u| (k, *u))).collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1 .1));
            let recent = v.iter().take(7).map(|x| x.0).collect();
            // 越久没用，次数的分量越轻
            let score = |u: (u32, u64)| u.0 as f64 / (1.0 + now.saturating_sub(u.1) as f64 / (7 * DAY) as f64);
            v.sort_by(|a, b| score(b.1).total_cmp(&score(a.1)));
            vec![("最近使用".into(), recent), ("经常使用".into(), v.iter().take(21).map(|x| x.0).collect())]
        }
        2 => {
            let mut m: std::collections::BTreeMap<char, Vec<usize>> = Default::default();
            // # 排在最后
            for k in list { let l = all[k].letter(); m.entry(if l == '#' { '~' } else { l }).or_default().push(k); }
            m.into_iter().map(|(l, v)| (if l == '~' { '#' } else { l }.to_string(), v)).collect()
        }
        3 => {
            let mut m = vec![vec![]; KINDS.len()];
            for k in list { m[c.kind_of(&all[k].target).unwrap_or(all[k].kind).min(KINDS.len() as u8 - 1) as usize].push(k); }
            m.into_iter().enumerate().map(|(i, v)| (KINDS[i].to_string(), v)).collect()
        }
        _ => vec![(String::new(), list)],
    };
    out.retain(|s| !s.1.is_empty());
    out
}

// ---------- 缓存 ----------

/// 名称与图标的磁盘缓存；面板打开期间整块留在内存，关闭即释放
pub struct Cache { blob: Vec<u8>, map: HashMap<String, (u32, usize, usize)>, pub old: bool }
const MAGIC: &[u8; 4] = b"DGA1";
static SAVING: Mutex<()> = Mutex::new(());
fn cache_file() -> std::path::PathBuf { dir().join("apps.cache") }

fn put(o: &mut Vec<u8>, b: &[u8]) { o.extend((b.len() as u32).to_le_bytes()); o.extend(b); }
struct Cur<'a>(&'a [u8], usize);
impl Cur<'_> {
    fn take(&mut self, n: usize) -> Option<(usize, usize)> { let e = self.1.checked_add(n).filter(|e| *e <= self.0.len())?; Some((std::mem::replace(&mut self.1, e), e)) }
    fn num(&mut self) -> Option<u32> { let (a, b) = self.take(4)?; Some(u32::from_le_bytes(self.0[a..b].try_into().ok()?)) }
    fn text(&mut self) -> Option<String> { let n = self.num()?; let (a, b) = self.take(n as usize)?; String::from_utf8(self.0[a..b].to_vec()).ok() }
}

impl Cache {
    fn parse(blob: Vec<u8>, tile: bool) -> Option<(Vec<Item>, Cache)> {
        let mut c = Cur(&blob, 5);
        // 图标底板样式变了，整份作废
        if blob.get(..4)? != MAGIC || *blob.get(4)? != tile as u8 { return None; }
        let mut v = vec![];
        for _ in 0..c.num()? { let (n, t, s) = (c.text()?, c.text()?, c.text()?); v.push(Item::unpack(n, t, &s)); }
        let mut map = HashMap::new();
        for _ in 0..c.num()? {
            let (k, n) = (c.text()?, c.num()?);
            let (a, b) = c.take((n as usize).checked_mul(n as usize)?.checked_mul(4)?)?;
            map.insert(k, (n, a, b));
        }
        Some((v, Cache { blob, map, old: false }))
    }
    pub fn load(tile: bool) -> Option<(Vec<Item>, Cache)> {
        let f = cache_file();
        let mut r = Self::parse(std::fs::read(&f).ok()?, tile)?;
        // 每隔几天在后台重取一遍，跟上应用更新后的新图标
        r.1.old = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 3 * 86400);
        Some(r)
    }
    pub fn get(&self, k: &str) -> Option<(u32, &[u8])> { self.map.get(k).map(|&(n, a, b)| (n, &self.blob[a..b])) }

    fn pack(tile: bool, items: &[Item], old: Option<&Cache>, fresh: &HashMap<String, Option<Pixels>>) -> Vec<u8> {
        let mut o = MAGIC.to_vec();
        o.push(tile as u8);
        o.extend((items.len() as u32).to_le_bytes());
        for i in items { for s in i.pack() { put(&mut o, s.as_bytes()); } }
        let v: Vec<(&str, u32, &[u8])> = items.iter().filter_map(|i| match fresh.get(&i.target) {
            Some(Some((n, p))) => Some((&i.target[..], *n, &p[..])),
            // 没取到的不写入，下次打开再试
            Some(None) => None,
            None => old.and_then(|c| c.get(&i.target)).map(|(n, p)| (&i.target[..], n, p)),
        }).collect();
        o.extend((v.len() as u32).to_le_bytes());
        for (k, n, p) in v { put(&mut o, k.as_bytes()); o.extend(n.to_le_bytes()); o.extend(p); }
        o
    }
    /// 在后台线程写盘
    pub fn save(tile: bool, items: Vec<Item>, old: Option<Cache>, fresh: Vec<(String, Option<Pixels>)>) {
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            let _g = SAVING.lock();
            let b = Self::pack(tile, &items, old.as_ref(), &fresh.into_iter().collect());
            let tmp = dir().join("apps.tmp");
            if std::fs::write(&tmp, b).is_ok() { let _ = std::fs::rename(tmp, cache_file()); }
        });
    }
}

/// 按面积平均缩小到边长 n；Shell 常常给出 256 像素的大图
pub fn shrink((s, px): Pixels, n: u32) -> Pixels {
    if s <= n { return (s, px); }
    let k = s as f32 / n as f32;
    let mut o = vec![0u8; (n * n * 4) as usize];
    let span = |i: u32| { let (a, b) = (i as f32 * k, (i + 1) as f32 * k); (a as u32..(b.ceil() as u32).min(s)).map(move |j| (j, (b.min(j as f32 + 1.0) - a.max(j as f32)).max(0.0))) };
    for y in 0..n {
        for x in 0..n {
            let (mut c, mut w) = ([0.0f32; 4], 0.0f32);
            for (j, wy) in span(y) { for (i, wx) in span(x) {
                let p = ((j * s + i) * 4) as usize;
                for q in 0..4 { c[q] += px[p + q] as f32 * wx * wy; }
                w += wx * wy;
            } }
            let d = ((y * n + x) * 4) as usize;
            for q in 0..4 { o[d + q] = (c[q] / w + 0.5) as u8; }
        }
    }
    (n, o)
}

// ---------- 界面 ----------

impl App {
    /// 当前要显示的分组
    fn shelves(&self, all: &[Item], q: &str) -> Vec<(String, Vec<usize>)> { sections(all, q, self.cfg.apps_tab, &self.cfg, &self.used, now()) }
    /// 回车启动的那一个
    pub fn apps_first(&self, q: &str) -> Option<String> {
        let all = APPS.lock().unwrap();
        self.shelves(&all, q).first().and_then(|s| s.1.first()).map(|i| all[*i].target.clone())
    }

    /// 让键盘输入落到搜索框，输入法候选窗口跟着光标
    pub fn apps_focus(&self) {
        let Some(p) = self.pop.as_ref().filter(|p| matches!(p.kind, Kind::Apps)) else { return };
        use windows::Win32::UI::Input::Ime::*;
        let (x, y) = self.caret.get();
        let pt = POINT { x: (x * self.scale) as i32, y: (y * self.scale) as i32 };
        unsafe {
            let c = ImmGetContext(p.surf.hwnd);
            if c.0.is_null() { return; }
            let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pt, ..Default::default() });
            let _ = ImmSetCandidateWindow(c, &CANDIDATEFORM { dwStyle: CFS_CANDIDATEPOS, ptCurrentPos: POINT { y: pt.y + (24.0 * self.scale) as i32, ..pt }, ..Default::default() });
            let _ = ImmReleaseContext(p.surf.hwnd, c);
        }
    }

    pub fn apps(&self, g: &Gfx, p: &Popup, hits: &mut Vec<(R, Act)>) -> (f32, f32, f32) {
        let (mx, my) = p.mouse;
        let c = self.cfg.o;
        let (sw, sh) = ((self.screen.right - self.screen.left) as f32 / self.scale, (self.screen.bottom - self.screen.top) as f32 / self.scale);
        let (full, rows) = (c.apps_view == 2, c.apps_view == 1);
        let free = sh - c.bar_total() - self.dock.reserve(&c) - 48.0;
        let (w, h) = if full { (sw - 2.0 * M, sh - 2.0 * M) } else { (c.apps_w.min(sw - 24.0), c.apps_h.min(free.max(300.0))) };
        // 全屏时点空白处关闭
        if full { hits.push((R::new(0.0, 0.0, sw, sh), Act::Keys(vec![]))); }
        let pad = if full { (w * 0.12).max(24.0) } else { 20.0 };
        let (x0, iw) = (M + pad, w - 2.0 * pad);
        let y0 = M + if full { (h * 0.06).max(c.bar_total()) } else { 16.0 };

        // 搜索框与分类；窄面板分两行
        let tw = 272.0;
        let wide = iw >= 600.0;
        let s = if full { R::new(M + w / 2.0 - 170.0, y0, 340.0, 34.0) } else { R::new(x0, y0, if wide { iw - tw - 16.0 } else { iw }, 34.0) };
        let t = if full { R::new(M + (w - tw) / 2.0, y0 + 48.0, tw, 30.0) } else if wide { R::new(x0 + iw - tw, y0 + 2.0, tw, 30.0) } else { R::new(x0 + (iw - tw) / 2.0, y0 + 44.0, tw, 30.0) };
        g.fill(s, g.soft(11.0), g.track());
        g.stroke(s.inset(0.5), g.soft(11.0), g.accent, 1.2);
        g.glyph(0xE721, R::new(s.x + 6.0, s.y, 26.0, s.h), 13.0, g.fg2());
        hits.push((s, Act::AppsFocus));
        // 太长时显示末尾，光标始终可见
        let mut q = &p.query[..];
        while g.width(q, 13.0, false) > s.w - 76.0 { let mut c = q.chars(); c.next(); q = c.as_str(); }
        let cx = s.x + 36.0 + if q.is_empty() { 0.0 } else { g.width(q, 13.0, false) + 1.0 };
        if q.is_empty() { g.text("搜索应用，可用拼音首字母", R::new(s.x + 39.0, s.y, s.w - 44.0, s.h), 13.0, false, Al::L, g.fg2()); }
        else {
            g.text(q, R::new(s.x + 36.0, s.y, s.w - 66.0, s.h), 13.0, false, Al::L, g.fg());
            let b = R::new(s.x + s.w - 30.0, s.y + 5.0, 24.0, 24.0);
            if b.has(mx, my) { g.fill(b, 12.0, g.hover()); }
            g.glyph(0xE711, b, 9.0, g.fg2());
            hits.push((b, Act::AppsClear));
        }
        g.fill(R::new(cx, s.y + 9.0, 1.5, 16.0), 0.0, g.accent);
        self.caret.set((cx, s.y + 8.0));

        g.fill(t, 15.0, g.track());
        for (i, n) in TABS.into_iter().enumerate() {
            let r = R::new(t.x + i as f32 * tw / 4.0, t.y, tw / 4.0, 30.0);
            let on = p.query.is_empty() && c.apps_tab == i as u8;
            if on { g.knob(r.inset(2.0)); } else if r.has(mx, my) { g.fill(r.inset(2.0), 13.0, g.hover()); }
            g.text(n, r, 12.5, on, Al::C, if on { g.on_knob() } else { g.fg() });
            hits.push((r, Act::AppsTab(i as u8)));
        }

        let top = if wide && !full { s.y + 46.0 } else { t.y + 42.0 };
        let vh = M + h - top - if full { self.dock.reserve(&c) } else { 8.0 };
        let all = APPS.lock().unwrap();
        let v = self.shelves(&all, &p.query);
        if v.is_empty() {
            let m = if all.is_empty() { "正在载入…" } else if !p.query.is_empty() { "没有找到应用" } else if c.apps_tab == 0 { "还没有使用记录" } else { "没有应用" };
            g.text(m, R::new(M, top, w, 100.0), 13.0, false, Al::C, g.fg2());
        }
        // 字母分类时右侧留出索引条
        let strip = c.apps_tab == 2 && p.query.is_empty() && v.len() > 1;
        let gw = iw - if strip { 20.0 } else { 0.0 };
        let ic = if rows { 30.0 } else { c.apps_icon };
        let cols = if rows { gw / 220.0 } else { gw / (ic + if c.apps_names { 48.0 } else { 26.0 }) }.floor().max(1.0) as usize;
        let cw = gw / cols as f32;
        let ch = if rows { 44.0 } else if c.apps_names { ic + 52.0 } else { ic + 24.0 };
        let has = R::new(M, top, w, vh).has(mx, my);
        let mut y = top - p.scroll;
        let mut jump = vec![];
        g.clip(Some(R::new(M, top, w, vh)));
        for (k, (title, ids)) in v.iter().enumerate() {
            jump.push((title.clone(), y + p.scroll - top));
            if !title.is_empty() {
                if y + 30.0 > top && y < top + vh {
                    g.text(title, R::new(x0 + 6.0, y, 200.0, 30.0), 13.0, true, Al::L, g.fg());
                    let tx = x0 + 16.0 + g.width(title, 13.0, true);
                    g.fill(R::new(tx, y + 15.0, x0 + gw - 6.0 - tx, 0.8), 0.0, g.line());
                }
                y += 30.0;
            }
            for (i, a) in ids.iter().map(|i| &all[*i]).enumerate() {
                if g.dry.get() { break; }
                let r = R::new(x0 + (i % cols) as f32 * cw, y + (i / cols) as f32 * ch, cw, ch);
                if r.y + ch < top || r.y > top + vh { continue; }
                // 搜索时高亮第一个，回车即打开
                if (has && r.has(mx, my)) || (k == 0 && i == 0 && !p.query.is_empty()) { g.fill(r.inset(3.0), if rows { 9.0 } else { 14.0 }, g.hover()); }
                let q = if rows { R::new(r.x + 10.0, r.y + 7.0, ic, ic) } else { R::new(r.x + (cw - ic) / 2.0, r.y + 11.0, ic, ic) };
                match self.icons.app(g, &a.target) {
                    AppIcon::Ready(b) => g.image(&b, q, 1.0),
                    // 还没到：只留一块淡淡的底，不拿字母顶替
                    AppIcon::Wait => g.fill(q.inset(ic * 0.05), ic * 0.22, g.card()),
                    AppIcon::Missing => { g.fill(q.inset(ic * 0.05), ic * 0.22, g.card()); g.glyph(0xECAA, q, ic * 0.5, g.fg2()); }
                }
                if rows { g.text(&a.name, R::new(r.x + 50.0, r.y, cw - 58.0, ch), 12.5, false, Al::L, g.fg()); }
                else if c.apps_names { g.text(&a.name, R::new(r.x + 6.0, r.y + ic + 16.0, cw - 12.0, 20.0), 11.5, false, Al::C, g.fg()); }
                let vis = R::new(r.x, r.y.max(top), r.w, (r.y + ch).min(top + vh) - r.y.max(top));
                hits.push((vis, Act::App(a.target.clone())));
            }
            y += ids.len().div_ceil(cols) as f32 * ch + if title.is_empty() { 0.0 } else { 6.0 };
        }
        g.clip(None);
        let max = (y + p.scroll - top - vh).max(0.0);
        if strip {
            let lh = ((vh - 8.0) / jump.len() as f32).min(17.0);
            let y1 = top + (vh - lh * jump.len() as f32) / 2.0;
            for (i, (l, at)) in jump.iter().enumerate() {
                let r = R::new(x0 + iw - 16.0, y1 + i as f32 * lh, 20.0, lh);
                let on = r.has(mx, my);
                if on { g.circle(r.x + 10.0, r.y + lh / 2.0, 8.5, g.accent); }
                g.text(l, r, 10.5, true, Al::C, if on { rgba(0xFFFFFF, 1.0) } else { g.fg2() });
                hits.push((r, Act::AppsJump(at.min(max))));
            }
        }
        if max > 0.0 {
            let k = vh / (vh + max);
            g.fill(R::new(M + w - 8.0, top + (vh * (1.0 - k)) * p.scroll / max, 4.0, vh * k - 6.0), 2.0, g.fg2());
        }
        (w, h, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn it(n: &str, id: &str, p: &str, a: &str) -> Item { Item::new(n, id, p, a) }

    #[test]
    fn tiers() {
        let t = |n: &str, id: &str, p: &str, a: &str| it(n, id, p, a).tier;
        // 正常应用
        assert_eq!(t("微信", "D:\\soft\\Weixin\\Weixin.exe", "D:\\soft\\Weixin\\Weixin.exe", ""), 0);
        assert_eq!(t("Google Chrome", "Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "--source-shortcut-location=start-menu"), 0);
        assert_eq!(t("获取帮助", "Microsoft.GetHelp_8wekyb3d8bbwe!App", "", ""), 0);
        assert_eq!(t("文件资源管理器", "Microsoft.Windows.Explorer", "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}", ""), 0);
        assert_eq!(t("任务管理器", "Microsoft.AutoGenerated.{5E8F}", "C:\\Windows\\system32\\taskmgr.exe", "/7"), 0);
        // 管理工具
        assert_eq!(t("服务", "{1AC1}\\services.msc", "C:\\Windows\\system32\\services.msc", ""), 1);
        assert_eq!(t("Delete ALL TAP virtual ethernet adapters", "{6D80}\\deltapall.bat", "C:\\Program Files\\TAP-Windows\\bin\\deltapall.bat", ""), 1);
        // 杂项
        for (n, p, a) in [
            ("Uninstall", "D:\\soft\\dbeaver\\Uninstall.exe", ""), ("Uninstall nvm", "D:\\soft\\nvm\\unins000.exe", ""), ("卸载 腾讯会议", "D:\\soft\\WeMeetUninstall.exe", ""),
            ("FinalShell网站", "http://www.hostbuf.com/", ""), ("Website", "D:\\soft\\AnyVid\\AnyVid.url", ""), ("PuTTY Manual", "C:\\PuTTY\\putty.chm", ""),
            ("OpenVPN log file directory", "C:\\Program Files\\OpenVPN\\log", ""), ("Python 3.8 Manuals", "C:\\Windows\\hh.exe", "D:\\soft\\python389.chm"),
            ("Windows Software Development Kit", "C:\\Windows\\explorer.exe", "\"C:\\Program Files (x86)\\Windows Kits\\10\\\""),
        ] { assert_eq!(t(n, "x\\y", p, a), 2, "{n}"); }
        // 附属入口
        let mk = |n: &str, a: &str| (it(n, n, "D:\\QQMusic.exe", a), "D:\\QQMusic.exe".to_string(), a.to_string());
        let mut v = [mk("QQ音乐", ""), mk("听歌识曲", "-songrecognition")];
        demote(&mut v);
        assert_eq!((v[0].0.tier, v[1].0.tier), (0, 1));
    }

    #[test]
    fn kinds() {
        for (n, id, p, k) in [
            ("ChatGPT", "OpenAI.Codex_2p2!App", "", 0), ("豆包", "Doubao.ChatApp", "D:\\Doubao.exe", 0), ("微信", "D:\\Weixin.exe", "D:\\Weixin.exe", 1), ("微信输入法", "x", "C:\\wetype_update.exe", 7),
            ("QQ音乐", "D:\\QQMusic.exe", "D:\\QQMusic.exe", 5), ("Word", "Microsoft.Office.WINWORD.EXE.15", "C:\\WINWORD.EXE", 2), ("Google Chrome", "Chrome", "C:\\chrome.exe", 3),
            ("OpenVPN GUI", "{6D80}\\openvpn-gui.exe", "C:\\openvpn-gui.exe", 3), ("PyCharm 2026.3.2", "D:\\pycharm64.exe", "D:\\pycharm64.exe", 4), ("Steam", "D:\\Steam.exe", "D:\\Steam.exe", 6),
            ("Microsoft Store", "Microsoft.WindowsStore_8wekyb3d8bbwe!App", "", 7), ("空间归档", "top.ehre.qzonearchive", "D:\\qzonearchive.exe", 8),
        ] { assert_eq!(KINDS[it(n, id, p, "").kind as usize], KINDS[k], "{n}"); }
    }

    #[test]
    fn pinyin() {
        for (s, p) in [("微信", "wx"), ("钉钉", "dd"), ("飞书", "fs"), ("计算器", "jsq"), ("青椒云电脑", "qjydn"), ("夸克", "kk"), ("QQ音乐", "qqyl"), ("阿里", "al"), ("座", "z"), ("Git Bash", "gitbash")] { assert_eq!(initials(s), p, "{s}"); }
        assert_eq!((it("微信", "a", "", "").letter(), it("7-Zip", "a", "", "").letter()), ('W', '#'));
    }

    #[test]
    fn views() {
        let all = [it("Chrome", "Chrome", "", ""), it("服务", "s\\a", "C:\\Windows\\services.msc", ""), it("微信", "wx", "", ""), it("卸载", "u\\a", "D:\\uninst.exe", ""), it("Word", "word", "", "")];
        let mut c = Config::default();
        let mut used = Used::new();
        used.insert("wx".into(), (50, 100 * DAY));
        used.insert("chrome".into(), (3, 200 * DAY));
        let s = |c: &Config, q: &str, tab: u8| sections(&all, q, tab, c, &used, 200 * DAY);
        assert_eq!(s(&c, "", 1), [(String::new(), vec![0, 2, 4])]);
        // 最近使用按时间，经常使用按次数与新近程度
        assert_eq!(s(&c, "", 0), [("最近使用".into(), vec![0, 2]), ("经常使用".into(), vec![2, 0])]);
        assert_eq!(s(&c, "", 2), [("C".into(), vec![0]), ("W".into(), vec![2, 4])]);
        assert_eq!(s(&c, "wx", 1)[0].1, [2]);
        assert_eq!(s(&c, "w", 1)[0].1, [4, 2]);
        // 管理工具能搜到，卸载程序搜不到
        assert_eq!(s(&c, "服务", 1)[0].1, [1]);
        assert!(s(&c, "卸载", 1).is_empty());
        c.hidden.push(all[0].target.clone());
        c.kinds.push((all[4].target.clone(), 6));
        assert_eq!(s(&c, "", 3), [("社交沟通".into(), vec![2]), ("游戏".into(), vec![4])]);
        (c.apps_tools, c.apps_junk) = (true, true);
        assert_eq!(s(&c, "", 1)[0].1, [1, 2, 3, 4]);
    }

    #[test]
    fn cache() {
        let v = vec![it("微信", "wx", "", ""), it("无图标", "none", "", ""), it("新装", "new", "", "")];
        let fresh = HashMap::from([(v[0].target.clone(), Some((2u32, vec![7u8; 16]))), (v[1].target.clone(), None)]);
        let b = Cache::pack(true, &v, None, &fresh);
        let (w, c) = Cache::parse(b.clone(), true).unwrap();
        assert_eq!(w, v);
        assert_eq!(c.get(&v[0].target), Some((2, &[7u8; 16][..])));
        // 没取到图标的不缓存，下次重试
        assert!(c.get(&v[1].target).is_none() && c.get(&v[2].target).is_none());
        // 卸载的应用从缓存中去掉，其余沿用旧图标
        let (_, d) = Cache::parse(Cache::pack(true, &v[..1], Some(&c), &HashMap::new()), true).unwrap();
        assert!(d.get(&v[0].target).is_some());
        let (_, d) = Cache::parse(Cache::pack(true, &v[1..], Some(&c), &HashMap::new()), true).unwrap();
        assert!(d.get(&v[0].target).is_none());
        // 样式不符或文件残缺都当作没有缓存
        assert!(Cache::parse(b.clone(), false).is_none());
        assert!(Cache::parse(b[..b.len() - 1].to_vec(), true).is_none());
        assert!(Cache::parse(vec![], true).is_none());
    }

    #[test]
    fn scale() {
        assert_eq!(shrink((4, vec![200; 64]), 2), (2, vec![200; 16]));
        assert_eq!(shrink((2, vec![9; 16]), 5).0, 2);
        assert!(shrink((256, vec![100; 256 * 256 * 4]), 97).1.iter().all(|b| *b == 100));
    }
    #[test]
    fn usage() {
        assert_eq!(rot13("Puebzr"), "Chrome");
        assert_eq!(parse_used("3|99|a|b\nbad\n"), HashMap::from([("a|b".to_string(), (3, 99))]));
    }
}
