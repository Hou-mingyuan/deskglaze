//! Optional provider policies. Keep native hit testing in sync with the visible surface.
use super::*;

pub(super) fn cursor() -> POINT {
    #[cfg(feature = "shot")]
    if let Some((x, y)) = *crate::shot::CURSOR.lock().unwrap() {
        return POINT { x, y };
    }
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

#[derive(Default, PartialEq, Debug)]
pub(super) struct Context {
    pub maximized: bool,
    pub covered: bool,
    pub app: String,
    pub pass: bool,
}

impl Context {
    fn avoid(&self, mode: u32, rules: &str) -> bool {
        // maximized 只描述窗口状态。最大化到工作区的窗口未必挡住岛。
        (auto_avoid(mode) && self.covered) || matches_app(rules, &self.app)
    }
}

pub(super) fn auto_avoid(mode: u32) -> bool {
    matches!(mode, 1 | 2)
}

// 用正常胶囊的尺寸判断，不能用收线后的感应窗口，否则边缘遮挡会反复触发开合。
fn covers_capsule(
    r: RECT,
    screen: RECT,
    scale: f32,
    y: f32,
    h: f32,
    width: impl FnOnce() -> f32,
) -> bool {
    let top = screen.top + (y * scale).round() as i32;
    let bottom = screen.top + ((y + h) * scale).round() as i32;
    if r.top >= bottom || r.bottom <= top {
        return false;
    }
    let w = (width() * scale).round() as i32;
    let left = screen.left + (screen.right - screen.left - w) / 2;
    r.left < left + w && r.right > left
}

fn passes(mode: u32, blocked: bool, shift: bool) -> bool {
    mode == 2 && blocked && !shift
}

fn matches_app(names: &str, app: &str) -> bool {
    !app.is_empty()
        && names
            .split([',', '，', ';'])
            .any(|n| n.trim().eq_ignore_ascii_case(app))
}

impl App {
    pub(super) fn island_context(&self) -> Context {
        let mut ctx = Context::default();
        let mode = self.isle_opt("avoid");
        let rules = self.isle_option("avoid_apps");
        if mode == 0 && rules.is_empty() && self.isle_opt("context") != 1 {
            return ctx;
        }
        let Some(w) = self.active().filter(|w| w.mon == self.mon && !w.away) else {
            return ctx;
        };
        let h = tasks::hw(w.hwnd);
        if unsafe { IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() } {
            return ctx;
        }
        ctx.maximized = unsafe { IsZoomed(h).as_bool() };
        ctx.covered = crate::app::visible_rect(h).is_some_and(|r| {
            covers_capsule(
                r,
                self.screen,
                self.scale,
                self.isle_y(),
                self.isle_h(),
                || self.capsule_width(),
            )
        });
        if self.plugins.isle().is_some_and(|p| p.may("window")) {
            ctx.app = std::path::Path::new(&w.exe)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        ctx.pass = passes(
            mode,
            ctx.avoid(mode, rules),
            unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0,
        );
        ctx
    }

    pub(super) fn avoid_window(&self) -> bool {
        self.isle
            .context
            .avoid(self.isle_opt("avoid"), self.isle_option("avoid_apps"))
    }

    pub(super) fn update_input(&mut self) {
        let Some(i) = &mut self.island else { return };
        // 全屏时宿主暂停插件，指示线不拦截游戏或视频的输入。
        let pass = self.full
            || (self.isle.context.pass
                && !i.open
                && i.over.is_none()
                && !i.peek
                && i.flash.is_none());
        if i.passing == pass {
            return;
        }
        let hwnd = i.surf.hwnd;
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let mask = WS_EX_TRANSPARENT.0 as i32;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                if pass { style | mask } else { style & !mask },
            );
        }
        i.passing = pass;
        if pass {
            i.mouse = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maximized_chrome_only_triggers_avoidance_when_it_overlaps() {
        let mut ctx = Context {
            maximized: true,
            app: "chrome.exe".into(),
            ..Default::default()
        };
        for mode in [1, 2] {
            assert!(!ctx.avoid(mode, ""));
            assert!(!passes(mode, ctx.avoid(mode, ""), false));
            assert!(ctx.avoid(mode, "CHROME.EXE"));
        }
        ctx.covered = true;
        assert!(ctx.avoid(1, ""));
        assert!(passes(2, ctx.avoid(2, ""), false));
        assert!(!ctx.avoid(0, ""));
        ctx.maximized = false;
        assert!(ctx.avoid(1, ""));
    }

    #[test]
    fn capsule_uses_visible_bounds_and_matches_bar_pixel_rounding() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1600,
        };
        let work = RECT {
            top: 38,
            bottom: 1504,
            ..screen
        };
        assert!(!covers_capsule(work, screen, 1.25, 0., 30., || 200.));
        assert!(!covers_capsule(
            RECT { top: 36, ..work },
            screen,
            1.25,
            0.,
            29.,
            || 200.
        ));
        assert!(covers_capsule(
            RECT { top: 37, ..work },
            screen,
            1.25,
            0.,
            30.,
            || 200.
        ));
        let left = RECT {
            left: -3840,
            top: -208,
            right: 0,
            bottom: 1952,
        };
        let side = RECT {
            left: -1770,
            ..left
        };
        assert!(!covers_capsule(side, left, 1.5, 6., 32., || 200.));
        assert!(covers_capsule(
            RECT {
                left: -1771,
                ..side
            },
            left,
            1.5,
            6.,
            32.,
            || 200.
        ));
        assert!(!covers_capsule(
            RECT {
                bottom: -199,
                ..left
            },
            left,
            1.5,
            6.,
            32.,
            || 200.
        ));
    }

    #[test]
    fn pass_through_requires_opt_in_and_has_an_escape() {
        assert!(passes(2, true, false));
        assert!(!passes(2, true, true));
        assert!(!passes(2, false, false));
        assert!(!passes(1, true, false));
        assert!(!passes(0, true, false));
        assert!(matches_app("Code.exe， chrome.exe", "CHROME.EXE"));
        assert!(!matches_app("vscode.exe", "code.exe"));
        assert!(!matches_app("", ""));
    }
}
