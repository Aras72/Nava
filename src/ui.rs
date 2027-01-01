//! Native Win32 UI: a software-rendered, anti-aliased dark control window,
//! a floating layered recording pill, custom dark dropdowns, and a tray icon.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetFocus, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::engine::EngineCmd;
use crate::state::{
    lang_label, ready_line, save_settings, translate_hotkey_name, AppState, HotkeyChoice, LangChoice,
    LiveSubState, Phase, TranslateHotkeyChoice, TranslateTo, UpdateState,
};
use crate::util::{has_persian, wide, wide_nz};
use crate::ytlayout as ytl;

// ---------------------------------------------------------------------------
// Palette (RGB bytes)
// ---------------------------------------------------------------------------

const C_BG_TOP: [u8; 3] = [11, 13, 18]; // #0B0D12
const C_BG_BOT: [u8; 3] = [14, 17, 24]; // #0E1118
const C_CARD: [u8; 3] = [20, 24, 33]; // #141821
const C_CARD_BORDER: [u8; 3] = [35, 42, 54];
const C_EDIT_BG: [u8; 3] = [13, 16, 23]; // #0D1017
const C_EDIT_BORDER: [u8; 3] = [30, 36, 48]; // #1E2430
const C_TEXT: [u8; 3] = [233, 237, 245];
const C_TEXT_DIM: [u8; 3] = [139, 149, 168];
const C_TEXT_MUTE: [u8; 3] = [102, 112, 133];
const C_ACCENT_TOP: [u8; 3] = [76, 141, 255]; // #4C8DFF
const C_ACCENT_BOT: [u8; 3] = [47, 111, 228]; // #2F6FE4
const C_BTN_TOP: [u8; 3] = [27, 33, 45]; // #1B212D
const C_BTN_BOT: [u8; 3] = [22, 27, 37]; // #161B25
const C_BTN_BORDER: [u8; 3] = [43, 51, 68]; // #2B3344
const C_TRACK_OFF: [u8; 3] = [43, 51, 64];
const C_DD_TOP: [u8; 3] = [26, 32, 44];
const C_DD_BOT: [u8; 3] = [21, 26, 36];
const C_READY: [u8; 3] = [168, 178, 194]; // #A8B2C2
const C_AMBER: [u8; 3] = [226, 199, 153]; // #E2C799
const C_CORAL: [u8; 3] = [240, 93, 94]; // #F05D5E
const C_EMERALD: [u8; 3] = [60, 201, 139]; // #3CC98B
const C_OV_TOP: [u8; 3] = [19, 23, 32];
const C_OV_BOT: [u8; 3] = [15, 18, 26];
const C_OV_RIM: [u8; 3] = [43, 50, 64]; // #2B3240

const ID_TRAY_SHOW: usize = 2001;
const ID_TRAY_PASTE: usize = 2002;
const ID_TRAY_QUIT: usize = 2003;
const ID_PROXY_EDIT: usize = 3001;
const ID_GEMINI_EDIT: usize = 3002;
const ID_YOUTUBE_EDIT: usize = 3003;
const PROXY_PLACEHOLDER: &str = "HTTP/SOCKS5 or blank";
const GEMINI_PLACEHOLDER: &str = "Gemini API key (blank = free fallback)";
const YOUTUBE_PLACEHOLDER: &str = "Paste a YouTube link or type a search…";
const YOUTUBE_HINT: &str = "Paste a link to translate its captions, or type a search phrase to find videos on YouTube (no API key). Click any result to translate it — captions are merged into clean sentences and translated offline line by line with tinytranslate.";
const GEMINI_HINT: &str = "Free key: aistudio.google.com/apikey · Blank = free fallback";
const PROXY_HINT: &str =
    "Supports HTTP / HTTPS / SOCKS5 (e.g. 127.0.0.1:10809). MTProto not supported.";
const PROXY_EXAMPLES: &str = "HTTP / HTTPS:  host:port · http://user:pass@host:port · https://host:port\nSOCKS5:  socks5://user:pass@host:port · tg://socks?server=…&port=…&user=…&pass=…";
const PROXY_SAVED_NOTE: &str =
    "Saved in settings.ini as proxy=. Leave blank for a direct connection (system proxy settings).";
const WM_TRAY: u32 = WM_APP + 1;
const TIMER_UI: usize = 1;
const TIMER_OVERLAY: usize = 2;
const TIMER_SUB: usize = 3;
const WM_MOUSELEAVE_LOCAL: u32 = 0x02A3;

const POPUP_SHADOW: f32 = 14.0;
const POPUP_ROW_H: f32 = 36.0;

static ICO_BYTES: &[u8] = include_bytes!("../assets/icon.ico");
static VAZIR_REGULAR: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Regular.ttf");
static VAZIR_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Medium.ttf");
static VAZIR_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-SemiBold.ttf");
// Pre-baked 96x96 RGBA of the approved Nava icon (brushed silver ribbon on matte obsidian)
// for the header tile in the main window.
static HEADER_ICON: &[u8] = include_bytes!("../assets/icon_header.rgba");
const HEADER_ICON_DIM: usize = 96;

// History-view hit codes
const HIST_NONE: i32 = -1;
const HIST_CLEAR: i32 = -2;
const HIST_BACK: i32 = -3;
const HIST_UPDATE: i32 = -4;
const HIST_PROXY_CHIP: i32 = -5;
const HIST_HISTORY_CHIP: i32 = -6;
const HIST_YOUTUBE_CHIP: i32 = -7;

// Proxy-view hit codes (view == 2)
const PX_NONE: i32 = -1;
const PX_SAVE: i32 = -2;
const PX_CLEAR: i32 = -3;
const PX_BACK: i32 = -4;
const PX_UPDATE: i32 = -5;
const PX_PROXY_CHIP: i32 = -6;
const PX_HISTORY_CHIP: i32 = -7;
const PX_YOUTUBE_CHIP: i32 = -8;

// YouTube-view hit codes (view == 3)
const YT_NONE: i32 = -1;
const YT_PASTE: i32 = -2;
const YT_TRANSLATE: i32 = -3;
const YT_OPEN: i32 = -4;
const YT_SAVE: i32 = -5;
const YT_BACK: i32 = -6;
const YT_UPDATE: i32 = -7;
const YT_YOUTUBE_CHIP: i32 = -8;
const YT_HISTORY_CHIP: i32 = -9;
const YT_PROXY_CHIP: i32 = -10;

// Header navigation chips (logical px): YouTube + History + Net / AI, slim 28 px high.
// All three sit between the "Nava" title and the version badge, with 6 px gaps so no label
// touches a rounded border or overlaps a neighbour.
const CHIP_YOUTUBE: (f32, f32, f32, f32) = (180.0, 16.0, 264.0, 44.0);
const CHIP_HISTORY: (f32, f32, f32, f32) = (270.0, 16.0, 332.0, 44.0);
const CHIP_PROXY: (f32, f32, f32, f32) = (338.0, 16.0, 414.0, 44.0);

// "Live subtitles" toggle row at the top-right of the STATUS card (logical px).
const LIVE_TOGGLE: (f32, f32, f32, f32) = (396.0, 95.0, 448.0, 125.0);

// Floating live-subtitle dock geometry (logical px): a 680x92 capsule card inside a
// 16 px shadow margin on every side.
const SUB_W: f32 = 680.0;
const SUB_H: f32 = 92.0;
const SUB_M: f32 = 16.0;

const MIC_DEFAULT_LABEL: &str = "System default";

// YouTube search-results geometry (bounded field, 5 visible rows, scrollbar) lives in
// crate::ytlayout — the field, card and window height never change with the result count.

// History view geometry (logical px)
const HIST_ROW_H: f32 = 68.0;
const HIST_ROW_PITCH: f32 = 76.0;
const HIST_TOP: f32 = 140.0;
const HIST_VISIBLE: usize = 6;

// Globals used by WM_CTLCOLOR* so the handler never touches the UI RefCell.
static BR_BG: AtomicIsize = AtomicIsize::new(0);
static BR_CARD: AtomicIsize = AtomicIsize::new(0);
static BR_EDIT: AtomicIsize = AtomicIsize::new(0);
static H_EDIT: AtomicIsize = AtomicIsize::new(0);
static H_PROXY_EDIT: AtomicIsize = AtomicIsize::new(0);
static H_GEMINI_EDIT: AtomicIsize = AtomicIsize::new(0);
static H_YT_EDIT: AtomicIsize = AtomicIsize::new(0);
static PROXY_OLD_PROC: AtomicIsize = AtomicIsize::new(0);
static GEMINI_OLD_PROC: AtomicIsize = AtomicIsize::new(0);
static YT_OLD_PROC: AtomicIsize = AtomicIsize::new(0);
static H_STATUS: AtomicIsize = AtomicIsize::new(0);
static H_SUBTITLE: AtomicIsize = AtomicIsize::new(0);
static H_COMBO_LANG: AtomicIsize = AtomicIsize::new(0);
static H_COMBO_HOTKEY: AtomicIsize = AtomicIsize::new(0);

// ---------------------------------------------------------------------------
// Small geometry helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Layout {
    s: f32,
    w: i32,
    h: i32,
}

impl Layout {
    fn new(s: f32) -> Self {
        Self {
            s,
            w: (ytl::WINDOW_W * s).round() as i32,
            h: (ytl::WINDOW_H * s).round() as i32,
        }
    }
    fn f(&self, x: f32) -> f32 {
        x * self.s
    }
    fn i(&self, x: f32) -> i32 {
        (x * self.s).round() as i32
    }
    fn v(&self, x: impl Into<f64>) -> i32 {
        (x.into() * self.s as f64).round() as i32
    }
    fn fr(&self, l: f32, t: f32, r: f32, b: f32) -> (f32, f32, f32, f32) {
        (l * self.s, t * self.s, r * self.s, b * self.s)
    }
    fn rect(&self, l: impl Into<f64>, t: impl Into<f64>, r: impl Into<f64>, b: impl Into<f64>) -> RECT {
        RECT {
            left: self.v(l),
            top: self.v(t),
            right: self.v(r),
            bottom: self.v(b),
        }
    }
    fn contains(&self, r: RECT, x: i32, y: i32) -> bool {
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }
}

#[inline]
fn pack(a: u8, c: [u8; 3]) -> u32 {
    ((a as u32) << 24) | ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32)
}

#[inline]
fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn cre(c: [u8; 3]) -> COLORREF {
    COLORREF(c[0] as u32 | ((c[1] as u32) << 8) | ((c[2] as u32) << 16))
}

#[inline]
fn sd_round_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, rad: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = ((x1 - x0) * 0.5 - rad).max(0.0);
    let hy = ((y1 - y0) * 0.5 - rad).max(0.0);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - rad
}

#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
fn cov_for<F: Fn(f32, f32) -> f32>(x: i32, y: i32, f: &F) -> f32 {
    let cx = x as f32 + 0.5;
    let cy = y as f32 + 0.5;
    let d = f(cx, cy);
    if d <= -0.6 {
        return 1.0;
    }
    if d >= 0.6 {
        return 0.0;
    }
    let mut n = 0u32;
    for j in 0..4 {
        let sy = y as f32 + (j as f32 + 0.5) * 0.25;
        for i in 0..4 {
            let sx = x as f32 + (i as f32 + 0.5) * 0.25;
            if f(sx, sy) <= 0.0 {
                n += 1;
            }
        }
    }
    n as f32 / 16.0
}

// ---------------------------------------------------------------------------
// Software anti-aliased canvas
// ---------------------------------------------------------------------------

struct Canvas {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Canvas {
    fn new(w: i32, h: i32, fill: Option<[u8; 3]>) -> Self {
        let w = w.max(1);
        let h = h.max(1);
        let px = match fill {
            Some(c) => vec![pack(255, c); (w as usize) * (h as usize)],
            None => vec![0u32; (w as usize) * (h as usize)],
        };
        Self { w, h, px }
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let a = a.min(1.0);
        let idx = (y * self.w + x) as usize;
        let p = self.px[idx];
        let da = ((p >> 24) & 255) as f32 / 255.0;
        let dr = ((p >> 16) & 255) as f32;
        let dg = ((p >> 8) & 255) as f32;
        let db = (p & 255) as f32;
        if da >= 0.999 {
            let r = dr + (c[0] as f32 - dr) * a;
            let g = dg + (c[1] as f32 - dg) * a;
            let b = db + (c[2] as f32 - db) * a;
            self.px[idx] = pack(
                255,
                [
                    r.round().clamp(0.0, 255.0) as u8,
                    g.round().clamp(0.0, 255.0) as u8,
                    b.round().clamp(0.0, 255.0) as u8,
                ],
            );
        } else {
            let oa = a + da * (1.0 - a);
            if oa <= 0.0001 {
                self.px[idx] = 0;
                return;
            }
            let ws = a / oa;
            let wd = da * (1.0 - a) / oa;
            let r = c[0] as f32 * ws + dr * wd;
            let g = c[1] as f32 * ws + dg * wd;
            let b = c[2] as f32 * ws + db * wd;
            self.px[idx] = pack(
                (oa * 255.0).round().clamp(0.0, 255.0) as u8,
                [
                    r.round().clamp(0.0, 255.0) as u8,
                    g.round().clamp(0.0, 255.0) as u8,
                    b.round().clamp(0.0, 255.0) as u8,
                ],
            );
        }
    }

    fn vgradient(&mut self, top: [u8; 3], bot: [u8; 3]) {
        let h = self.h.max(2);
        for y in 0..self.h {
            let t = y as f32 / (h - 1) as f32;
            let col = [lerp(top[0], bot[0], t), lerp(top[1], bot[1], t), lerp(top[2], bot[2], t)];
            let row = (y * self.w) as usize;
            for x in 0..self.w {
                self.px[row + x as usize] = pack(255, col);
            }
        }
    }

    fn top_glow(&mut self, cx: f32, cy: f32, radius: f32, color: [u8; 3], alpha: f32) {
        let bx0 = ((cx - radius).floor() as i32).max(0);
        let bx1 = ((cx + radius).ceil() as i32).min(self.w);
        let by0 = ((cy - radius).floor() as i32).max(0);
        let by1 = ((cy + radius).ceil() as i32).min(self.h);
        for y in by0..by1 {
            let dy = y as f32 + 0.5 - cy;
            for x in bx0..bx1 {
                let dx = x as f32 + 0.5 - cx;
                let d = (dx * dx + dy * dy).sqrt();
                if d < radius {
                    let t = 1.0 - d / radius;
                    self.blend(x, y, color, alpha * t * t);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn round_rect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        rad: f32,
        top: [u8; 3],
        bot: [u8; 3],
        alpha: f32,
    ) {
        let f = |px: f32, py: f32| sd_round_rect(px, py, x0, y0, x1, y1, rad);
        let bx0 = (x0.floor() as i32 - 1).max(0);
        let bx1 = (x1.ceil() as i32 + 1).min(self.w);
        let by0 = (y0.floor() as i32 - 1).max(0);
        let by1 = (y1.ceil() as i32 + 1).min(self.h);
        let span = (y1 - y0).max(0.001);
        for y in by0..by1 {
            let t = (((y as f32 + 0.5) - y0) / span).clamp(0.0, 1.0);
            let col = [lerp(top[0], bot[0], t), lerp(top[1], bot[1], t), lerp(top[2], bot[2], t)];
            for x in bx0..bx1 {
                let c = cov_for(x, y, &f);
                if c > 0.001 {
                    self.blend(x, y, col, c * alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn round_rect_stroke(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        rad: f32,
        width: f32,
        color: [u8; 3],
        alpha: f32,
    ) {
        let w = width.max(0.5);
        let f = |px: f32, py: f32| {
            let out = sd_round_rect(px, py, x0, y0, x1, y1, rad);
            let inn = sd_round_rect(
                px,
                py,
                x0 + w,
                y0 + w,
                x1 - w,
                y1 - w,
                (rad - w).max(0.0),
            );
            out.max(-inn)
        };
        let bx0 = (x0.floor() as i32 - 2).max(0);
        let bx1 = (x1.ceil() as i32 + 2).min(self.w);
        let by0 = (y0.floor() as i32 - 2).max(0);
        let by1 = (y1.ceil() as i32 + 2).min(self.h);
        for y in by0..by1 {
            for x in bx0..bx1 {
                let c = cov_for(x, y, &f);
                if c > 0.001 {
                    self.blend(x, y, color, c * alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shadow_round_rect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        rad: f32,
        spread: f32,
        color: [u8; 3],
        alpha: f32,
    ) {
        let f = |px: f32, py: f32| sd_round_rect(px, py, x0, y0, x1, y1, rad);
        let bx0 = ((x0 - spread).floor() as i32).max(0);
        let bx1 = ((x1 + spread).ceil() as i32).min(self.w);
        let by0 = ((y0 - spread).floor() as i32).max(0);
        let by1 = ((y1 + spread).ceil() as i32).min(self.h);
        let sp = spread.max(1.0);
        for y in by0..by1 {
            for x in bx0..bx1 {
                let d = f(x as f32 + 0.5, y as f32 + 0.5);
                if d >= sp {
                    continue;
                }
                let t = (1.0 - d / sp).clamp(0.0, 1.0);
                self.blend(x, y, color, alpha * t * t);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn glow_dot(
        &mut self,
        cx: f32,
        cy: f32,
        core_r: f32,
        glow_r: f32,
        color: [u8; 3],
        glow_alpha: f32,
        core_alpha: f32,
    ) {
        let r = glow_r.max(core_r) + 1.0;
        let bx0 = ((cx - r).floor() as i32).max(0);
        let bx1 = ((cx + r).ceil() as i32).min(self.w);
        let by0 = ((cy - r).floor() as i32).max(0);
        let by1 = ((cy + r).ceil() as i32).min(self.h);
        for y in by0..by1 {
            let dy = y as f32 + 0.5 - cy;
            for x in bx0..bx1 {
                let dx = x as f32 + 0.5 - cx;
                let d = (dx * dx + dy * dy).sqrt();
                if d < glow_r {
                    let t = (1.0 - d / glow_r).clamp(0.0, 1.0);
                    self.blend(x, y, color, glow_alpha * t * t);
                }
            }
        }
        let f = |px: f32, py: f32| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - core_r;
        let cr = core_r + 2.0;
        let cx0 = ((cx - cr).floor() as i32).max(0);
        let cx1 = ((cx + cr).ceil() as i32).min(self.w);
        let cy0 = ((cy - cr).floor() as i32).max(0);
        let cy1 = ((cy + cr).ceil() as i32).min(self.h);
        for y in cy0..cy1 {
            for x in cx0..cx1 {
                let c = cov_for(x, y, &f);
                if c > 0.001 {
                    self.blend(x, y, color, c * core_alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hline_fade(
        &mut self,
        xa: f32,
        xb: f32,
        y: f32,
        w: f32,
        color: [u8; 3],
        alpha: f32,
        fade: f32,
    ) {
        if xb <= xa {
            return;
        }
        let yc = y + w * 0.5;
        let yy0 = y.floor() as i32;
        let yy1 = (y + w).ceil() as i32;
        let xx0 = (xa.floor() as i32).max(0);
        let xx1 = (xb.ceil() as i32).min(self.w);
        let fade = fade.max(1.0);
        for yy in yy0..=yy1 {
            let dy = ((yy as f32 + 0.5) - yc).abs();
            let cov = (w * 0.5 + 0.5 - dy).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            for x in xx0..xx1 {
                let xf = x as f32 + 0.5;
                let t = ((xf - xa) / fade)
                    .clamp(0.0, 1.0)
                    .min(((xb - xf) / fade).clamp(0.0, 1.0));
                if t > 0.0 {
                    self.blend(x, yy, color, alpha * cov * t);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, ax: f32, ay: f32, bx: f32, by: f32, width: f32, color: [u8; 3], alpha: f32) {
        let f = |px: f32, py: f32| sd_segment(px, py, ax, ay, bx, by) - width.max(0.5) * 0.5;
        let pad = width.max(0.5) + 2.0;
        let x0 = ((ax.min(bx) - pad).floor() as i32).max(0);
        let x1 = ((ax.max(bx) + pad).ceil() as i32).min(self.w);
        let y0 = ((ay.min(by) - pad).floor() as i32).max(0);
        let y1 = ((ay.max(by) + pad).ceil() as i32).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = cov_for(x, y, &f);
                if c > 0.001 {
                    self.blend(x, y, color, c * alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chevron(&mut self, cx: f32, cy: f32, half_w: f32, half_h: f32, width: f32, color: [u8; 3], alpha: f32) {
        self.line(cx - half_w, cy - half_h, cx, cy + half_h, width, color, alpha);
        self.line(cx, cy + half_h, cx + half_w, cy - half_h, width, color, alpha);
    }

    fn check_mark(&mut self, cx: f32, cy: f32, size: f32, width: f32, color: [u8; 3], alpha: f32) {
        self.line(
            cx - size * 0.55,
            cy + size * 0.04,
            cx - size * 0.12,
            cy + size * 0.44,
            width,
            color,
            alpha,
        );
        self.line(
            cx - size * 0.12,
            cy + size * 0.44,
            cx + size * 0.62,
            cy - size * 0.40,
            width,
            color,
            alpha,
        );
    }

    /// Draw the baked 96x96 Nava icon tile as a rounded square (box-filtered down to `size`).
    fn icon_rounded(&mut self, x0: f32, y0: f32, size: f32, radius: f32) {
        let iw = HEADER_ICON_DIM;
        let ih = HEADER_ICON_DIM;
        if HEADER_ICON.len() < iw * ih * 4 || size <= 0.0 {
            return;
        }
        let f = |px: f32, py: f32| sd_round_rect(px, py, x0, y0, x0 + size, y0 + size, radius);
        let bx0 = (x0.floor() as i32 - 1).max(0);
        let bx1 = ((x0 + size).ceil() as i32 + 1).min(self.w);
        let by0 = (y0.floor() as i32 - 1).max(0);
        let by1 = ((y0 + size).ceil() as i32 + 1).min(self.h);
        let scale = iw as f32 / size;
        for y in by0..by1 {
            for x in bx0..bx1 {
                let cov = cov_for(x, y, &f);
                if cov <= 0.001 {
                    continue;
                }
                let sx0 = ((x as f32 - x0) * scale).clamp(0.0, iw as f32);
                let sx1 = ((x as f32 + 1.0 - x0) * scale).clamp(0.0, iw as f32);
                let sy0 = ((y as f32 - y0) * scale).clamp(0.0, ih as f32);
                let sy1 = ((y as f32 + 1.0 - y0) * scale).clamp(0.0, ih as f32);
                if sx1 <= sx0 || sy1 <= sy0 {
                    continue;
                }
                let ix0 = sx0.floor() as usize;
                let ix1 = (sx1.ceil() as usize).min(iw);
                let iy0 = sy0.floor() as usize;
                let iy1 = (sy1.ceil() as usize).min(ih);
                let mut r = 0.0f32;
                let mut g = 0.0f32;
                let mut b = 0.0f32;
                let mut a = 0.0f32;
                let mut wsum = 0.0f32;
                for sy in iy0..iy1 {
                    let wy = ((sy as f32 + 1.0).min(sy1) - (sy as f32).max(sy0)).max(0.0);
                    for sx in ix0..ix1 {
                        let wx = ((sx as f32 + 1.0).min(sx1) - (sx as f32).max(sx0)).max(0.0);
                        let w = wx * wy;
                        if w <= 0.0 {
                            continue;
                        }
                        let o = (sy * iw + sx) * 4;
                        let sa = HEADER_ICON[o + 3] as f32 / 255.0;
                        r += HEADER_ICON[o] as f32 * w * sa;
                        g += HEADER_ICON[o + 1] as f32 * w * sa;
                        b += HEADER_ICON[o + 2] as f32 * w * sa;
                        a += w * sa;
                        wsum += w;
                    }
                }
                if wsum <= 0.0 || a <= 0.0001 {
                    continue;
                }
                let col = [
                    (r / a).round().clamp(0.0, 255.0) as u8,
                    (g / a).round().clamp(0.0, 255.0) as u8,
                    (b / a).round().clamp(0.0, 255.0) as u8,
                ];
                self.blend(x, y, col, (a / wsum) * cov);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DIB back buffer helpers
// ---------------------------------------------------------------------------

struct BackBuf {
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    screen_dc: HDC,
}

unsafe fn backbuf_new(cv: &Canvas) -> Option<BackBuf> {
    let screen_dc = GetDC(None);
    if screen_dc.0.is_null() {
        return None;
    }
    let mem = CreateCompatibleDC(screen_dc);
    if mem.0.is_null() {
        ReleaseDC(None, screen_dc);
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = cv.w;
    bmi.bmiHeader.biHeight = -cv.h;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen_dc);
        return None;
    };
    let old = SelectObject(mem, bmp);
    let dst = bits as *mut u32;
    let n = (cv.w * cv.h) as usize;
    for i in 0..n {
        let p = cv.px[i];
        let a = (p >> 24) & 255;
        let r = (p >> 16) & 255;
        let g = (p >> 8) & 255;
        let b = p & 255;
        let v = if a == 255 {
            (a << 24) | (r << 16) | (g << 8) | b
        } else {
            let pr = (r * a + 127) / 255;
            let pg = (g * a + 127) / 255;
            let pb = (b * a + 127) / 255;
            (a << 24) | (pr << 16) | (pg << 8) | pb
        };
        *dst.add(i) = v;
    }
    Some(BackBuf {
        mem,
        bmp,
        old,
        bits: dst,
        w: cv.w,
        h: cv.h,
        screen_dc,
    })
}

unsafe fn backbuf_free(b: BackBuf) {
    SelectObject(b.mem, b.old);
    let _ = DeleteObject(b.bmp);
    let _ = DeleteDC(b.mem);
    ReleaseDC(None, b.screen_dc);
}

/// GDI text drawing zeroes the alpha channel of a DIB. Every pixel that was
/// fully opaque in the canvas is still fully opaque after text is blended over
/// it, so restore its alpha byte to 0xFF before UpdateLayeredWindow.
unsafe fn fix_opaque_alpha(buf: &BackBuf, cv: &Canvas) {
    let n = (buf.w * buf.h) as usize;
    for i in 0..n {
        if (cv.px[i] >> 24) == 0xFF {
            let p = *buf.bits.add(i);
            *buf.bits.add(i) = p | 0xFF00_0000;
        }
    }
}

unsafe fn present_layered(hwnd: HWND, buf: &BackBuf, x: i32, y: i32) {
    let pt_dst = POINT { x, y };
    let size = SIZE { cx: buf.w, cy: buf.h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        hwnd,
        buf.screen_dc,
        Some(&pt_dst as *const POINT),
        Some(&size as *const SIZE),
        buf.mem,
        Some(&pt_src as *const POINT),
        COLORREF(0),
        Some(&blend as *const BLENDFUNCTION),
        ULW_ALPHA,
    );
}

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

struct Fonts {
    title: HFONT,
    small: HFONT,
    hint: HFONT,
    h3: HFONT,
    h3_semi: HFONT,
    status: HFONT,
    btn: HFONT,
    btn_small: HFONT,
    pill: HFONT,
    overlay: HFONT,
    edit_fa: HFONT,
    edit_en: HFONT,
    prev_fa: HFONT,
    prev_en: HFONT,
    popup: HFONT,
    popup_sel: HFONT,
    // Live-subtitle dock
    sub_label: HFONT,
    sub_hint: HFONT,
    sub_en: HFONT,
    sub_fa: HFONT,
}

unsafe fn make_font(px: f32, weight: i32, s: f32, face: PCWSTR) -> HFONT {
    let h = -((px * s).round() as i32);
    CreateFontW(
        h,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        0,
        0,
        CLEARTYPE_QUALITY.0 as u32,
        0,
        face,
    )
}

unsafe fn make_fonts(s: f32) -> Fonts {
    let seg = w!("Segoe UI");
    let vaz = w!("Vazirmatn");
    Fonts {
        title: make_font(27.0, FW_SEMIBOLD.0 as i32, s, seg),
        small: make_font(11.5, FW_NORMAL.0 as i32, s, seg),
        hint: make_font(10.5, FW_NORMAL.0 as i32, s, seg),
        h3: make_font(13.0, FW_NORMAL.0 as i32, s, seg),
        h3_semi: make_font(12.5, FW_SEMIBOLD.0 as i32, s, seg),
        status: make_font(14.5, FW_NORMAL.0 as i32, s, seg),
        btn: make_font(13.5, FW_SEMIBOLD.0 as i32, s, seg),
        btn_small: make_font(11.5, FW_SEMIBOLD.0 as i32, s, seg),
        pill: make_font(10.0, FW_SEMIBOLD.0 as i32, s, seg),
        overlay: make_font(14.0, FW_SEMIBOLD.0 as i32, s, seg),
        edit_fa: make_font(14.0, FW_NORMAL.0 as i32, s, vaz),
        edit_en: make_font(14.0, FW_NORMAL.0 as i32, s, seg),
        prev_fa: make_font(12.5, FW_NORMAL.0 as i32, s, vaz),
        prev_en: make_font(12.5, FW_NORMAL.0 as i32, s, seg),
        popup: make_font(13.5, FW_NORMAL.0 as i32, s, seg),
        popup_sel: make_font(13.5, FW_SEMIBOLD.0 as i32, s, seg),
        sub_label: make_font(9.5, FW_SEMIBOLD.0 as i32, s, seg),
        sub_hint: make_font(10.0, FW_NORMAL.0 as i32, s, seg),
        sub_en: make_font(17.0, FW_SEMIBOLD.0 as i32, s, seg),
        sub_fa: make_font(16.0, FW_MEDIUM.0 as i32, s, vaz),
    }
}

unsafe fn delete_fonts(f: &Fonts) {
    for h in [
        f.title, f.small, f.hint, f.h3, f.h3_semi, f.status, f.btn, f.btn_small, f.pill, f.overlay,
        f.edit_fa, f.edit_en, f.prev_fa, f.prev_en, f.popup, f.popup_sel, f.sub_label, f.sub_hint,
        f.sub_en, f.sub_fa,
    ] {
        let _ = DeleteObject(h);
    }
}

unsafe fn load_embedded_fonts() {
    let added: u32 = 0;
    for bytes in [VAZIR_REGULAR, VAZIR_MEDIUM, VAZIR_SEMIBOLD] {
        let _ = AddFontMemResourceEx(
            bytes.as_ptr() as *const c_void,
            bytes.len() as u32,
            None,
            &added as *const u32,
        );
    }
}

// ---------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Toggle,
    ToggleStartup,
    HistoryBtn,
    ProxyBtn,
    YoutubeBtn,
    UpdateLink,
    CopyPill,
    BtnPaste,
    BtnCopy,
    LangDD,
    HotkeyDD,
    MicDD,
    TransKeyDD,
    TransToDD,
    LiveSubToggle,
}

struct UiCtx {
    state: Arc<Mutex<AppState>>,
    cmd_tx: Sender<EngineCmd>,
    layout: Layout,
    fonts: Fonts,
    hwnd: HWND,
    h_edit: HWND,
    h_proxy_edit: HWND,
    h_gemini_edit: HWND,
    h_yt_edit: HWND,
    h_overlay: HWND,
    h_popup: HWND,
    h_subtitle: HWND,
    icon_small: HICON,
    balloon_shown: bool,
    last_rev: u64,
    last_status: String,
    last_transcript: String,
    edit_rtl: bool,
    edit_visible: bool,
    overlay_shown: bool,
    overlay_text: String,
    overlay_shown_at: Instant,
    overlay_tick: u32,
    // Floating live-subtitle dock state (shown while live_on; draggable, always on top)
    sub_shown: bool,
    sub_pos: (i32, i32),
    sub_dragging: bool,
    sub_grab_dx: i32,
    sub_grab_dy: i32,
    sub_hover_close: bool,
    sub_tick: u32,
    anim_start: Instant,
    hover: Hit,
    pressed: Hit,
    mouse_x: i32,
    mouse_y: i32,
    tracking: bool,
    popup_kind: u8, // 0 = closed, 1 = language, 2 = hotkey, 3 = microphone, 4 = translate hotkey, 5 = translate to
    popup_hover: i32,
    // View: 0 = main settings screen, 1 = history screen, 2 = proxy screen
    view: u8,
    mic_items: Vec<String>,
    history: Vec<crate::history::Entry>,
    history_scroll: usize,
    history_copied: Option<(usize, Instant)>,
    hist_hover: i32,
    hist_pressed: i32,
    // Proxy view (view == 2): where Back returns to + last Save/Clear notice (text, ok, until).
    proxy_back: u8,
    proxy_notice: Option<(String, bool, Instant)>,
    // YouTube view (view == 3): transient notice (text, ok, until) — e.g. "Saved ✓".
    yt_notice: Option<(String, bool, Instant)>,
    // YouTube search-results scroll offset (rows of ytl::YT_VISIBLE).
    yt_results_scroll: usize,
    // Dragging the bounded results-field scrollbar with the mouse.
    yt_scroll_drag: bool,
    yt_scroll_grab: f32,
}

thread_local! {
    static UI: RefCell<Option<UiCtx>> = RefCell::new(None);
}

fn try_with_ui<R>(f: impl FnOnce(&mut UiCtx) -> R) -> Option<R> {
    UI.with(|u| {
        let mut b = u.try_borrow_mut().ok()?;
        b.as_mut().map(f)
    })
}

#[derive(Clone)]
struct Snap {
    rev: u64,
    phase: Phase,
    status_line: String,
    last_text: String,
    lang: LangChoice,
    hotkey: HotkeyChoice,
    translate_hotkey: TranslateHotkeyChoice,
    translate_to: TranslateTo,
    auto_paste: bool,
    start_with_windows: bool,
    mic: String,
    proxy: String,
    gemini_key: String,
    update: UpdateState,
    dl_file: String,
    dl_detail: String,
    dl_frac: f32,
    overlay: Option<String>,
    overlay_until: Option<Instant>,
    recording_since: Option<Instant>,
    live_on: bool,
    sub_x: Option<i32>,
    sub_y: Option<i32>,
    yt_phase: u8,
    yt_progress: f32,
    yt_status: String,
    yt_detail: String,
    yt_searching: bool,
    yt_search_error: String,
    yt_url: String,
    yt_results: Vec<crate::youtube::VideoResult>,
}

fn snap(state: &Arc<Mutex<AppState>>) -> Snap {
    let st = state.lock().unwrap_or_else(|e| e.into_inner());
    Snap {
        rev: st.rev,
        phase: st.phase.clone(),
        status_line: st.status_line.clone(),
        last_text: st.last_text.clone(),
        lang: st.lang,
        hotkey: st.hotkey,
        translate_hotkey: st.translate_hotkey,
        translate_to: st.translate_to,
        auto_paste: st.auto_paste,
        start_with_windows: st.start_with_windows,
        mic: st.mic.clone(),
        proxy: st.proxy.clone(),
        gemini_key: st.gemini_key.clone(),
        update: st.update.clone(),
        dl_file: st.dl_file.clone(),
        dl_detail: st.dl_detail.clone(),
        dl_frac: st.dl_frac,
        overlay: st.overlay.clone(),
        overlay_until: st.overlay_until,
        recording_since: st.recording_since,
        live_on: st.live_on,
        sub_x: st.sub_x,
        sub_y: st.sub_y,
        yt_phase: st.yt_phase,
        yt_progress: st.yt_progress,
        yt_status: st.yt_status.clone(),
        yt_detail: st.yt_detail.clone(),
        yt_searching: st.yt_searching,
        yt_search_error: st.yt_search_error.clone(),
        yt_url: st.yt_url.clone(),
        yt_results: st.yt_results.clone(),
    }
}

fn load_ico(size: i32) -> Option<HICON> {
    let b = ICO_BYTES;
    if b.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([b[4], b[5]]) as usize;
    let mut best: Option<(i32, usize, usize)> = None;
    for i in 0..count {
        let off = 6 + i * 16;
        if off + 16 > b.len() {
            break;
        }
        let w = if b[off] == 0 { 256 } else { b[off] as i32 };
        let bytes = u32::from_le_bytes([b[off + 8], b[off + 9], b[off + 10], b[off + 11]]) as usize;
        let offset = u32::from_le_bytes([b[off + 12], b[off + 13], b[off + 14], b[off + 15]]) as usize;
        if offset + bytes > b.len() {
            continue;
        }
        let score = (w - size).abs();
        if best.map_or(true, |(bs, _, _)| score < bs) {
            best = Some((score, offset, bytes));
        }
    }
    let (_, offset, bytes) = best?;
    unsafe {
        CreateIconFromResourceEx(&b[offset..offset + bytes], true, 0x0003_0000, 0, 0, IMAGE_FLAGS(0)).ok()
    }
}

const LANG_ITEMS: [&str; 5] = [
    "Persian (default)",
    "English",
    "Turkish",
    "Auto (EN/FA)",
    "Auto (EN/FA/TR)",
];
const HOTKEY_ITEMS: [&str; 4] = ["Left Alt (default)", "Right Alt", "Ctrl + Space", "F8"];
const TR_HOTKEY_ITEMS: [&str; 4] = [
    "Left Ctrl + Left Alt (default)",
    "Left Ctrl + Left Shift",
    "F9",
    "Off",
];
const TR_TO_ITEMS: [&str; 3] = ["Turkish", "English", "Persian"];

fn lang_index(c: LangChoice) -> usize {
    match c {
        LangChoice::Fa => 0,
        LangChoice::En => 1,
        LangChoice::Tr => 2,
        LangChoice::Auto => 3,
        LangChoice::Auto3 => 4,
    }
}
fn lang_from_index(i: usize) -> LangChoice {
    match i {
        1 => LangChoice::En,
        2 => LangChoice::Tr,
        3 => LangChoice::Auto,
        4 => LangChoice::Auto3,
        _ => LangChoice::Fa,
    }
}
fn tr_hotkey_index(c: TranslateHotkeyChoice) -> usize {
    match c {
        TranslateHotkeyChoice::CtrlAlt => 0,
        TranslateHotkeyChoice::CtrlShift => 1,
        TranslateHotkeyChoice::F9 => 2,
        TranslateHotkeyChoice::Off => 3,
    }
}
fn tr_hotkey_from_index(i: usize) -> TranslateHotkeyChoice {
    match i {
        1 => TranslateHotkeyChoice::CtrlShift,
        2 => TranslateHotkeyChoice::F9,
        3 => TranslateHotkeyChoice::Off,
        _ => TranslateHotkeyChoice::CtrlAlt,
    }
}
fn tr_to_index(c: TranslateTo) -> usize {
    match c {
        TranslateTo::Tr => 0,
        TranslateTo::En => 1,
        TranslateTo::Fa => 2,
    }
}
fn tr_to_from_index(i: usize) -> TranslateTo {
    match i {
        1 => TranslateTo::En,
        2 => TranslateTo::Fa,
        _ => TranslateTo::Tr,
    }
}

fn popup_count(ctx: &UiCtx, kind: u8) -> usize {
    match kind {
        1 => LANG_ITEMS.len(),
        2 => HOTKEY_ITEMS.len(),
        3 => ctx.mic_items.len(),
        4 => TR_HOTKEY_ITEMS.len(),
        5 => TR_TO_ITEMS.len(),
        _ => 0,
    }
}

fn popup_item(ctx: &UiCtx, kind: u8, i: usize) -> &str {
    match kind {
        1 => LANG_ITEMS.get(i).copied().unwrap_or(""),
        2 => HOTKEY_ITEMS.get(i).copied().unwrap_or(""),
        3 => ctx.mic_items.get(i).map(|s| s.as_str()).unwrap_or(""),
        4 => TR_HOTKEY_ITEMS.get(i).copied().unwrap_or(""),
        5 => TR_TO_ITEMS.get(i).copied().unwrap_or(""),
        _ => "",
    }
}

fn version_badge() -> String {
    let v = env!("CARGO_PKG_VERSION");
    let mut parts = v.split('.');
    let major = parts.next().unwrap_or("1");
    let minor = parts.next().unwrap_or("0");
    format!("v{major}.{minor}")
}

// ---------------------------------------------------------------------------
// GDI text helpers
// ---------------------------------------------------------------------------

unsafe fn draw_text(
    hdc: HDC,
    text: &str,
    mut r: RECT,
    font: HFONT,
    color: [u8; 3],
    fmt: DRAW_TEXT_FORMAT,
) {
    if text.is_empty() {
        return;
    }
    let old = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, cre(color));
    let mut w = wide_nz(text);
    DrawTextW(hdc, &mut w, &mut r, fmt);
    SelectObject(hdc, old);
}

unsafe fn measure_text_w(text: &str, font: HFONT) -> f32 {
    let dc = GetDC(None);
    if dc.0.is_null() {
        return 0.0;
    }
    let old = SelectObject(dc, font);
    let w = wide_nz(text);
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &w, &mut sz);
    SelectObject(dc, old);
    ReleaseDC(None, dc);
    sz.cx.max(0) as f32
}

// ---------------------------------------------------------------------------
// Textual state helpers
// ---------------------------------------------------------------------------

fn display_status(sn: &Snap) -> String {
    match &sn.phase {
        Phase::Starting => "Checking model files…".to_string(),
        Phase::Downloading => {
            if sn.status_line.trim().is_empty() {
                "Downloading models…".to_string()
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Loading => "Loading models into memory…".to_string(),
        Phase::Ready => {
            if sn.status_line.trim().is_empty() {
                ready_line(sn.hotkey)
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Recording => {
            if sn.status_line.trim().is_empty() {
                "Listening…".to_string()
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Transcribing => {
            if sn.status_line.trim().is_empty() {
                "Transcribing…".to_string()
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Error(e) => format!("Error: {e}"),
    }
}

fn status_color(sn: &Snap) -> [u8; 3] {
    match &sn.phase {
        Phase::Starting | Phase::Loading | Phase::Downloading => C_AMBER,
        Phase::Recording => C_CORAL,
        Phase::Transcribing => C_AMBER,
        Phase::Error(_) => C_CORAL,
        Phase::Ready => {
            if sn.status_line.contains('✓') {
                C_EMERALD
            } else if sn.status_line.contains('⚠')
                || sn.status_line.contains("failed")
                || sn.status_line.contains("unavailable")
            {
                C_CORAL
            } else if sn.status_line.contains("offline") {
                C_AMBER
            } else {
                C_READY
            }
        }
    }
}

fn overlay_color(text: &str) -> [u8; 3] {
    if text.contains("Listening") {
        C_CORAL
    } else if text.contains("Transcribing") || text.contains("Translating") {
        C_AMBER
    } else if text.contains('⚠')
        || text.contains("failed")
        || text.contains("unavailable")
        || text.contains("offline")
    {
        C_CORAL
    } else if text.contains('✓') {
        C_EMERALD
    } else {
        C_EMERALD
    }
}

// ---------------------------------------------------------------------------
// Main window canvas
// ---------------------------------------------------------------------------

fn build_main_canvas(
    cw: i32,
    ch: i32,
    sn: &Snap,
    l: &Layout,
    hover: Hit,
    pressed: Hit,
    popup_kind: u8,
    edit_visible: bool,
    now: f32,
) -> Canvas {
    let mut cv = Canvas::new(cw, ch, Some(C_BG_TOP));
    cv.vgradient(C_BG_TOP, C_BG_BOT);
    cv.top_glow(cw as f32 * 0.5, -40.0 * l.s, cw as f32 * 0.85, [70, 120, 220], 0.11);

    let s = l.s;

    // Header: approved Nava icon tile (brushed silver ribbon on matte obsidian)
    draw_brand_tile(&mut cv, l);
    // Navigation chips (top-right, next to the version badge): YouTube · History · Net / AI
    draw_youtube_chip(&mut cv, l, false, hover == Hit::YoutubeBtn, pressed == Hit::YoutubeBtn);
    draw_history_chip(&mut cv, l, false, hover == Hit::HistoryBtn, pressed == Hit::HistoryBtn);
    draw_proxy_chip(&mut cv, l, false, hover == Hit::ProxyBtn, pressed == Hit::ProxyBtn);

    // Cards with soft shadows + hairline borders + top highlight
    let cards: [((f32, f32, f32, f32), f32); 3] = [
        ((16.0, 88.0, 464.0, 220.0), 14.0),
        ((16.0, 232.0, 464.0, 548.0), 14.0),
        ((16.0, 560.0, 464.0, 696.0), 14.0),
    ];
    for ((cx0, cy0, cx1, cy1), rad) in cards {
        let (x0, y0, x1, y1) = l.fr(cx0, cy0, cx1, cy1);
        let r = rad * s;
        cv.shadow_round_rect(x0, y0 + 5.0 * s, x1, y1 + 5.0 * s, r, 16.0 * s, [0, 0, 0], 0.45);
        cv.round_rect(x0, y0, x1, y1, r, C_CARD, C_CARD, 1.0);
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_CARD_BORDER, 1.0);
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.4 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.06, 36.0 * s);
    }

    // --- Card 1: status dot + glow + progress ---
    {
        let col = status_color(sn);
        let pulse = if sn.phase == Phase::Recording {
            0.5 + 0.5 * (now * std::f32::consts::TAU / 1.15).sin()
        } else if sn.phase == Phase::Transcribing {
            0.5 + 0.5 * (now * std::f32::consts::TAU / 1.8).sin()
        } else {
            0.0
        };
        let dcx = l.f(44.0);
        let dcy = l.f(148.0);
        let core_r = (5.0 + 0.4 * pulse) * s;
        let glow_r = (16.0 + 7.0 * pulse) * s;
        let glow_a = 0.26 + 0.30 * pulse;
        cv.glow_dot(dcx, dcy, core_r, glow_r, col, glow_a, 1.0);

        let (bx0, by0, bx1, by1) = l.fr(32.0, 194.0, 448.0, 202.0);
        let bar_r = 4.0 * s;
        match sn.phase {
            Phase::Downloading => {
                cv.round_rect(bx0, by0, bx1, by1, bar_r, C_TRACK_OFF, C_TRACK_OFF, 1.0);
                let fw = (bx1 - bx0) * sn.dl_frac.clamp(0.0, 1.0);
                if fw > 1.0 {
                    let w = fw.max(8.0 * s);
                    cv.round_rect(bx0, by0, bx0 + w, by1, bar_r, C_ACCENT_TOP, C_ACCENT_BOT, 1.0);
                }
            }
            Phase::Starting | Phase::Loading => {
                cv.round_rect(bx0, by0, bx1, by1, bar_r, C_TRACK_OFF, C_TRACK_OFF, 1.0);
                let span = bx1 - bx0;
                let wfrac = 0.30f32;
                let phase = (now * 0.55).fract();
                let xa = bx0 + span * phase * (1.0 - wfrac);
                let xb = (xa + span * wfrac).min(bx1);
                cv.round_rect(xa, by0, xb, by1, bar_r, C_ACCENT_TOP, C_ACCENT_BOT, 1.0);
            }
            _ => {}
        }
    }

    // Live subtitles toggle: top-right of the STATUS card. Always OFF on launch.
    draw_toggle(
        &mut cv,
        l.fr(LIVE_TOGGLE.0, LIVE_TOGGLE.1, LIVE_TOGGLE.2, LIVE_TOGGLE.3),
        sn.live_on,
        hover == Hit::LiveSubToggle,
        pressed == Hit::LiveSubToggle,
        s,
    );

    // --- Card 2: dropdown boxes + toggles ---
    let dd_rects: [(f32, f32, f32, f32, bool, bool, Hit); 5] = [
        (146.0, 244.0, 448.0, 280.0, popup_kind == 1, hover == Hit::LangDD, Hit::LangDD),
        (146.0, 286.0, 448.0, 322.0, popup_kind == 2, hover == Hit::HotkeyDD, Hit::HotkeyDD),
        (146.0, 328.0, 448.0, 364.0, popup_kind == 3, hover == Hit::MicDD, Hit::MicDD),
        (146.0, 370.0, 448.0, 406.0, popup_kind == 4, hover == Hit::TransKeyDD, Hit::TransKeyDD),
        (146.0, 412.0, 448.0, 448.0, popup_kind == 5, hover == Hit::TransToDD, Hit::TransToDD),
    ];
    for (dx0, dy0, dx1, dy1, open, hov, hit) in dd_rects {
        let (x0, y0, x1, y1) = l.fr(dx0, dy0, dx1, dy1);
        let r = 10.0 * s;
        let pressed = pressed == hit;
        let (top, bot) = if pressed {
            ([18, 22, 31], [15, 19, 27])
        } else if hov || open {
            ([31, 39, 54], [25, 31, 43])
        } else {
            (C_DD_TOP, C_DD_BOT)
        };
        cv.shadow_round_rect(x0, y0 + 2.0 * s, x1, y1 + 2.0 * s, r, 8.0 * s, [0, 0, 0], 0.30);
        cv.round_rect(x0, y0, x1, y1, r, top, bot, 1.0);
        let border = if open {
            [70, 108, 170]
        } else if hov {
            [58, 72, 98]
        } else {
            C_BTN_BORDER
        };
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), border, 1.0);
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.3 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.07, 24.0 * s);
        // chevron
        let chx = x1 - 19.0 * s;
        let chy = (y0 + y1) * 0.5 - 1.0 * s;
        cv.chevron(chx, chy, 4.5 * s, 2.2 * s, 1.7 * s, C_TEXT_DIM, 1.0);
    }

    // Toggles: Auto-paste + Start with Windows
    draw_toggle(
        &mut cv,
        l.fr(396.0, 464.0, 448.0, 494.0),
        sn.auto_paste,
        hover == Hit::Toggle,
        pressed == Hit::Toggle,
        s,
    );
    draw_toggle(
        &mut cv,
        l.fr(396.0, 506.0, 448.0, 536.0),
        sn.start_with_windows,
        hover == Hit::ToggleStartup,
        pressed == Hit::ToggleStartup,
        s,
    );

    // --- Card 3: recessed transcript box ---
    {
        let (x0, y0, x1, y1) = l.fr(28.0, 600.0, 452.0, 684.0);
        let r = 10.0 * s;
        cv.round_rect(x0, y0, x1, y1, r, C_EDIT_BG, C_EDIT_BG, 1.0);
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);
        // subtle inner top shadow
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.6 * s, 2.0 * s, [0, 0, 0], 0.45, 16.0 * s);
        let _ = edit_visible;

        // Copy pill
        let (px0, py0, px1, py1) = l.fr(368.0, 568.0, 448.0, 596.0);
        let pr = (py1 - py0) * 0.5;
        draw_secondary_button(
            &mut cv,
            px0,
            py0,
            px1,
            py1,
            pr,
            hover == Hit::CopyPill,
            pressed == Hit::CopyPill,
            !sn.last_text.is_empty(),
            s,
        );
    }

    // --- Bottom action buttons ---
    {
        let (x0, y0, x1, y1) = l.fr(16.0, 708.0, 236.0, 750.0);
        let r = (y1 - y0) * 0.5;
        let hov = hover == Hit::BtnPaste;
        let btn_pressed = pressed == Hit::BtnPaste;
        // soft accent glow behind
        cv.shadow_round_rect(x0, y0 + 4.0 * s, x1, y1 + 4.0 * s, r, 15.0 * s, [47, 111, 228], 0.34);
        cv.shadow_round_rect(x0, y0 + 3.0 * s, x1, y1 + 3.0 * s, r, 9.0 * s, [0, 0, 0], 0.35);
        let (top, bot) = if btn_pressed {
            ([58, 116, 230], [36, 88, 194])
        } else if hov {
            ([92, 156, 255], [59, 124, 240])
        } else {
            (C_ACCENT_TOP, C_ACCENT_BOT)
        };
        cv.round_rect(x0, y0, x1, y1, r, top, bot, 1.0);
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), [255, 255, 255], 0.14);
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.6 * s, 1.2 * s, [255, 255, 255], 0.40, 30.0 * s);

        let (sx0, sy0, sx1, sy1) = l.fr(244.0, 708.0, 464.0, 750.0);
        draw_secondary_button(
            &mut cv,
            sx0,
            sy0,
            sx1,
            sy1,
            (sy1 - sy0) * 0.5,
            hover == Hit::BtnCopy,
            pressed == Hit::BtnCopy,
            true,
            s,
        );
    }

    cv
}

/// Header brand tile: the approved Nava icon drawn as a crisp rounded square.
fn draw_brand_tile(cv: &mut Canvas, l: &Layout) {
    let s = l.s;
    // soft accent halo behind the tile
    cv.glow_dot(l.f(32.0), l.f(32.0), 2.0 * s, 26.0 * s, C_ACCENT_TOP, 0.10, 0.0);
    let (ix0, iy0, ix1, iy1) = l.fr(17.0, 17.0, 47.0, 47.0);
    let r = 6.5 * s;
    cv.shadow_round_rect(ix0, iy0 + 2.5 * s, ix1, iy1 + 2.5 * s, r, 10.0 * s, [0, 0, 0], 0.55);
    cv.icon_rounded(ix0, iy0, ix1 - ix0, r);
    cv.round_rect_stroke(ix0, iy0, ix1, iy1, r, (1.0 * s).max(1.0), [64, 72, 90], 0.85);
    cv.round_rect_stroke(
        ix0 + 1.2 * s,
        iy0 + 1.2 * s,
        ix1 - 1.2 * s,
        iy1 - 1.2 * s,
        (r - 1.2 * s).max(0.0),
        (1.0 * s).max(1.0),
        [255, 255, 255],
        0.05,
    );
}

/// Compact "History" chip in the header (inactive while on the main screen, lit while in History).
fn draw_nav_chip(
    cv: &mut Canvas,
    l: &Layout,
    rect: (f32, f32, f32, f32),
    active: bool,
    hov: bool,
    pressed: bool,
) {
    let s = l.s;
    let (x0, y0, x1, y1) = l.fr(rect.0, rect.1, rect.2, rect.3);
    let r = (y1 - y0) * 0.5;
    if active {
        cv.shadow_round_rect(x0, y0 + 2.0 * s, x1, y1 + 2.0 * s, r, 8.0 * s, [0, 0, 0], 0.32);
        cv.round_rect(x0, y0, x1, y1, r, [34, 52, 92], [25, 38, 70], 1.0);
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), [80, 120, 188], 1.0);
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.4 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.12, 20.0 * s);
    } else {
        draw_secondary_button(cv, x0, y0, x1, y1, r, hov, pressed, true, s);
    }
}

/// Compact "History" chip in the header (lit while the History view is open).
fn draw_history_chip(cv: &mut Canvas, l: &Layout, active: bool, hov: bool, pressed: bool) {
    draw_nav_chip(cv, l, CHIP_HISTORY, active, hov, pressed);
}

/// Compact "Net / AI" chip right next to History (lit while the Proxy / AI view is open).
fn draw_proxy_chip(cv: &mut Canvas, l: &Layout, active: bool, hov: bool, pressed: bool) {
    draw_nav_chip(cv, l, CHIP_PROXY, active, hov, pressed);
}

/// Compact "YouTube" chip in the header (lit while the YouTube subtitles view is open).
fn draw_youtube_chip(cv: &mut Canvas, l: &Layout, active: bool, hov: bool, pressed: bool) {
    draw_nav_chip(cv, l, CHIP_YOUTUBE, active, hov, pressed);
}

/// The v1.1.0 dark luxury toggle switch (anti-aliased track + shaded thumb).
fn draw_toggle(
    cv: &mut Canvas,
    rect: (f32, f32, f32, f32),
    on: bool,
    hov: bool,
    pressed: bool,
    s: f32,
) {
    let (x0, y0, x1, y1) = rect;
    let h = y1 - y0;
    let rad = h * 0.5;
    let (top, bot) = if on {
        if pressed {
            ([64, 120, 225], [38, 92, 200])
        } else if hov {
            ([92, 155, 255], [58, 122, 240])
        } else {
            (C_ACCENT_TOP, C_ACCENT_BOT)
        }
    } else if hov {
        ([56, 66, 84], [48, 57, 72])
    } else {
        (C_TRACK_OFF, [36, 43, 55])
    };
    cv.round_rect(x0, y0, x1, y1, rad, top, bot, 1.0);
    cv.round_rect_stroke(x0, y0, x1, y1, rad, 1.0 * s.max(1.0), [0, 0, 0], 0.35);
    cv.hline_fade(x0 + rad, x1 - rad, y0 + 1.2 * s, 1.0 * s, [0, 0, 0], 0.28, 12.0 * s);
    let pad = 3.2 * s;
    let tr = rad - pad;
    let tcx = if on { x1 - pad - tr } else { x0 + pad + tr };
    let tcy = (y0 + y1) * 0.5;
    // thumb shadow
    cv.shadow_round_rect(tcx - tr, tcy - tr + 1.5 * s, tcx + tr, tcy + tr + 1.5 * s, tr, 3.5 * s, [0, 0, 0], 0.45);
    cv.round_rect(tcx - tr, tcy - tr, tcx + tr, tcy + tr, tr, [250, 251, 254], [222, 228, 238], 1.0);
    cv.glow_dot(tcx - tr * 0.25, tcy - tr * 0.35, tr * 0.42, tr * 0.9, [255, 255, 255], 0.35, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_secondary_button(
    cv: &mut Canvas,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
    hov: bool,
    pressed: bool,
    enabled: bool,
    s: f32,
) {
    let dim = if enabled { 1.0 } else { 0.55 };
    cv.shadow_round_rect(x0, y0 + 3.0 * s, x1, y1 + 3.0 * s, r, 10.0 * s, [0, 0, 0], 0.38);
    let (top, bot) = if pressed {
        ([20, 25, 35], [16, 20, 28])
    } else if hov && enabled {
        ([37, 45, 61], [29, 36, 49])
    } else {
        (C_BTN_TOP, C_BTN_BOT)
    };
    cv.round_rect(x0, y0, x1, y1, r, top, bot, dim);
    let border = if hov && enabled { [63, 78, 104] } else { C_BTN_BORDER };
    cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), border, dim);
    cv.hline_fade(x0 + r, x1 - r, y0 + 1.5 * s, 1.0 * s, [255, 255, 255], 0.10 * dim, 26.0 * s);
}

/// Accent (blue) primary button, matching the main screen's "Paste again" button.
#[allow(clippy::too_many_arguments)]
fn draw_primary_button(
    cv: &mut Canvas,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
    hov: bool,
    pressed: bool,
    enabled: bool,
    s: f32,
) {
    let dim = if enabled { 1.0 } else { 0.55 };
    cv.shadow_round_rect(x0, y0 + 4.0 * s, x1, y1 + 4.0 * s, r, 15.0 * s, [47, 111, 228], 0.34 * dim);
    cv.shadow_round_rect(x0, y0 + 3.0 * s, x1, y1 + 3.0 * s, r, 9.0 * s, [0, 0, 0], 0.35);
    let (top, bot) = if pressed {
        ([58, 116, 230], [36, 88, 194])
    } else if hov {
        ([92, 156, 255], [59, 124, 240])
    } else {
        (C_ACCENT_TOP, C_ACCENT_BOT)
    };
    cv.round_rect(x0, y0, x1, y1, r, top, bot, dim);
    cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), [255, 255, 255], 0.14 * dim);
    cv.hline_fade(x0 + r, x1 - r, y0 + 1.6 * s, 1.2 * s, [255, 255, 255], 0.40 * dim, 30.0 * s);
}

unsafe fn paint(hwnd: HWND) {
    let painted = try_with_ui(|ctx| {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        if ctx.view == 1 {
            paint_history_inner(ctx, hdc);
        } else if ctx.view == 2 {
            paint_proxy_inner(ctx, hdc);
        } else if ctx.view == 3 {
            paint_youtube_inner(ctx, hdc);
        } else {
            paint_main_inner(ctx, hdc);
        }
        let _ = EndPaint(hwnd, &ps);
    });
    if painted.is_none() {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
        }
    }
}

unsafe fn paint_main_inner(ctx: &UiCtx, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(ctx.hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    let sn = snap(&ctx.state);
    let l = ctx.layout;
    let now = ctx.anim_start.elapsed().as_secs_f32();
    let cv = build_main_canvas(
        cw,
        ch,
        &sn,
        &l,
        ctx.hover,
        ctx.pressed,
        ctx.popup_kind,
        ctx.edit_visible,
        now,
    );
    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let mem = buf.mem;
    let f = &ctx.fonts;

    // Header
    draw_header_text(mem, ctx, &sn, &l, f);

    // Card 1 — STATUS
    draw_text(
        mem,
        "STATUS",
        l.rect(32, 100, 220, 116),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Live subtitles",
        l.rect(236, 95, 388, 125),
        f.h3,
        if sn.live_on { C_TEXT } else { C_TEXT_DIM },
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let status = display_status(&sn);
    let scol = status_color(&sn);
    draw_text(
        mem,
        &status,
        l.rect(62, 124, 448, 172),
        f.status,
        scol,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    if matches!(sn.phase, Phase::Downloading) {
        let detail = format!("{}   {}", sn.dl_file, sn.dl_detail);
        draw_text(
            mem,
            &detail,
            l.rect(32, 172, 448, 190),
            f.small,
            C_TEXT_DIM,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }

    // Card 2 — settings
    draw_text(
        mem,
        "LANGUAGE",
        l.rect(32, 253, 140, 271),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "HOTKEY",
        l.rect(32, 295, 140, 313),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "MICROPHONE",
        l.rect(32, 337, 144, 355),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "TRANSLATE",
        l.rect(32, 379, 140, 397),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "TRANSLATE TO",
        l.rect(32, 421, 140, 439),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let mic_text = if sn.mic.trim().is_empty() {
        MIC_DEFAULT_LABEL.to_string()
    } else {
        sn.mic.clone()
    };
    draw_text(
        mem,
        &mic_text,
        l.rect(162, 328, 422, 364),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    let lang_text = LANG_ITEMS[lang_index(sn.lang)];
    let hotkey_text = match sn.hotkey {
        HotkeyChoice::LeftAlt => HOTKEY_ITEMS[0],
        HotkeyChoice::RightAlt => HOTKEY_ITEMS[1],
        HotkeyChoice::CtrlSpace => HOTKEY_ITEMS[2],
        HotkeyChoice::F8 => HOTKEY_ITEMS[3],
    };
    let tr_hotkey_text = TR_HOTKEY_ITEMS[tr_hotkey_index(sn.translate_hotkey)];
    let tr_to_text = TR_TO_ITEMS[tr_to_index(sn.translate_to)];
    draw_text(
        mem,
        lang_text,
        l.rect(162, 244, 422, 280),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        hotkey_text,
        l.rect(162, 286, 422, 322),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        tr_hotkey_text,
        l.rect(162, 370, 422, 406),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        tr_to_text,
        l.rect(162, 412, 422, 448),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Auto-paste (Ctrl+V) after transcription",
        l.rect(32, 462, 388, 496),
        f.h3,
        C_TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Start with Windows",
        l.rect(32, 504, 388, 538),
        f.h3,
        C_TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );

    // Card 3 — LAST TRANSCRIPT
    draw_text(
        mem,
        "LAST TRANSCRIPT",
        l.rect(32, 570, 320, 588),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let copy_enabled = !sn.last_text.is_empty();
    draw_text(
        mem,
        "Copy",
        l.rect(368, 568, 448, 596),
        f.h3_semi,
        if copy_enabled { C_TEXT } else { C_TEXT_MUTE },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    if !ctx.edit_visible {
        draw_text(
            mem,
            "Your transcript appears here…",
            l.rect(36, 600, 444, 684),
            f.h3,
            C_TEXT_MUTE,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    // Buttons
    draw_text(
        mem,
        "Paste again  ·  Ctrl+Shift+V",
        l.rect(16, 708, 236, 750),
        f.btn,
        [255, 255, 255],
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Copy last text",
        l.rect(244, 708, 464, 750),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    // Footer: tray hint + "Check for updates" link
    draw_footer_text(mem, &sn, &l, f, ctx.hover == Hit::UpdateLink);

    let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    backbuf_free(buf);
}

// ---------------------------------------------------------------------------
// Shared header / footer text
// ---------------------------------------------------------------------------

unsafe fn draw_header_text(mem: HDC, ctx: &UiCtx, _sn: &Snap, l: &Layout, f: &Fonts) {
    draw_text(
        mem,
        "Nava",
        l.rect(52, 11, 240, 51),
        f.title,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let ver = version_badge();
    draw_text(
        mem,
        &ver,
        l.rect(420, 20, 456, 46),
        f.small,
        C_TEXT_MUTE,
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let youtube_active = ctx.view == 3;
    let history_active = ctx.view == 1;
    let proxy_active = ctx.view == 2;
    draw_text(
        mem,
        "YouTube",
        l.rect(
            CHIP_YOUTUBE.0 as f64,
            CHIP_YOUTUBE.1 as f64,
            CHIP_YOUTUBE.2 as f64,
            CHIP_YOUTUBE.3 as f64,
        ),
        f.h3_semi,
        if youtube_active { [255, 255, 255] } else { C_TEXT },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "History",
        l.rect(CHIP_HISTORY.0 as f64, CHIP_HISTORY.1 as f64, CHIP_HISTORY.2 as f64, CHIP_HISTORY.3 as f64),
        f.h3_semi,
        if history_active { [255, 255, 255] } else { C_TEXT },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Net / AI",
        l.rect(CHIP_PROXY.0 as f64, CHIP_PROXY.1 as f64, CHIP_PROXY.2 as f64, CHIP_PROXY.3 as f64),
        f.h3_semi,
        if proxy_active { [255, 255, 255] } else { C_TEXT },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Hold, speak, release — offline dictation pastes where you type.",
        l.rect(24, 56, 458, 78),
        f.h3,
        C_TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

fn update_link_label(up: &UpdateState) -> (String, [u8; 3]) {
    match up {
        UpdateState::Idle => ("Check for updates".to_string(), C_TEXT_DIM),
        UpdateState::Checking => ("Checking for updates…".to_string(), C_TEXT_MUTE),
        UpdateState::Available { version, .. } => (
            format!("Update available: v{version} — Click to download"),
            [140, 178, 255],
        ),
        UpdateState::UpToDate(v) => (format!("You're up to date (v{v}) ✓"), C_EMERALD),
        UpdateState::SignIn { .. } => ("Releases page (sign in to GitHub)".to_string(), C_AMBER),
        UpdateState::Error => ("Couldn't check for updates — try again".to_string(), C_CORAL),
    }
}

unsafe fn draw_footer_text(mem: HDC, sn: &Snap, l: &Layout, f: &Fonts, update_hover: bool) {
    draw_text(
        mem,
        "Closing this window keeps Nava in the tray  ·  Quit from the tray icon",
        l.rect(16, 762, 464, 784),
        f.small,
        C_TEXT_MUTE,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let (label, base_col) = update_link_label(&sn.update);
    let col = match (&sn.update, update_hover) {
        (UpdateState::Idle, true) => C_TEXT,
        (UpdateState::Available { .. }, true) => [190, 212, 255],
        _ => base_col,
    };
    draw_text(
        mem,
        &label,
        l.rect(16, 788, 464, 810),
        f.small,
        col,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

// ---------------------------------------------------------------------------
// History view
// ---------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

unsafe fn unix_to_local(ts: i64) -> SYSTEMTIME {
    let days = ts.div_euclid(86400);
    let secs = ts.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let utc = SYSTEMTIME {
        wYear: y.clamp(1601, 30827) as u16,
        wMonth: m.clamp(1, 12) as u16,
        wDayOfWeek: 0,
        wDay: d.clamp(1, 31) as u16,
        wHour: (secs / 3600) as u16,
        wMinute: ((secs % 3600) / 60) as u16,
        wSecond: (secs % 60) as u16,
        wMilliseconds: 0,
    };
    let mut local = utc;
    let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut local);
    local
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "Today 21:58" / "Yesterday 14:12" / "Dec 28, 14:12" (local time).
unsafe fn format_history_time(ts: i64) -> String {
    let local = unix_to_local(ts);
    let now = GetLocalTime();
    let local_day = days_from_civil(local.wYear as i64, local.wMonth as i64, local.wDay as i64);
    let today = days_from_civil(now.wYear as i64, now.wMonth as i64, now.wDay as i64);
    let hm = format!("{:02}:{:02}", local.wHour, local.wMinute);
    if local_day == today {
        format!("Today {hm}")
    } else if local_day == today - 1 {
        format!("Yesterday {hm}")
    } else {
        let mon = MONTHS
            .get(local.wMonth.saturating_sub(1) as usize)
            .copied()
            .unwrap_or("");
        format!("{mon} {}, {hm}", local.wDay)
    }
}

/// History pill label + colours for a language tag: "fa", "en", "tr" or a translate tag like "fa → tr".
fn hist_pill(tag: &str) -> (String, [u8; 3], [u8; 3], [u8; 3], [u8; 3]) {
    let t = tag.trim();
    if let Some((a, b)) = t.split_once('→') {
        let label = format!(
            "{}→{}",
            a.trim().to_ascii_uppercase(),
            b.trim().to_ascii_uppercase()
        );
        return (
            label,
            [56, 46, 100],
            [44, 36, 80],
            [100, 86, 168],
            [198, 184, 255],
        );
    }
    match t.to_ascii_lowercase().as_str() {
        "fa" => (
            "FA".to_string(),
            [44, 68, 122],
            [36, 56, 104],
            [76, 110, 178],
            [168, 196, 255],
        ),
        "en" => (
            "EN".to_string(),
            [30, 68, 58],
            [24, 56, 48],
            [52, 116, 96],
            [140, 224, 190],
        ),
        "tr" => (
            "TR".to_string(),
            [86, 52, 40],
            [68, 38, 30],
            [150, 88, 66],
            [255, 186, 156],
        ),
        _ => (
            t.to_ascii_uppercase(),
            [40, 44, 56],
            [32, 36, 46],
            [70, 78, 96],
            [200, 208, 222],
        ),
    }
}

fn build_history_canvas(cw: i32, ch: i32, ctx: &UiCtx, l: &Layout) -> Canvas {
    let mut cv = Canvas::new(cw, ch, Some(C_BG_TOP));
    cv.vgradient(C_BG_TOP, C_BG_BOT);
    cv.top_glow(cw as f32 * 0.5, -40.0 * l.s, cw as f32 * 0.85, [70, 120, 220], 0.11);
    let s = l.s;

    draw_brand_tile(&mut cv, l);
    draw_history_chip(&mut cv, l, true, ctx.hist_hover == HIST_HISTORY_CHIP, ctx.hist_pressed == HIST_HISTORY_CHIP);
    draw_proxy_chip(&mut cv, l, false, ctx.hist_hover == HIST_PROXY_CHIP, ctx.hist_pressed == HIST_PROXY_CHIP);

    // History card
    let (x0, y0, x1, y1) = l.fr(16.0, 88.0, 464.0, 640.0);
    let r = 14.0 * s;
    cv.shadow_round_rect(x0, y0 + 5.0 * s, x1, y1 + 5.0 * s, r, 16.0 * s, [0, 0, 0], 0.45);
    cv.round_rect(x0, y0, x1, y1, r, C_CARD, C_CARD, 1.0);
    cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_CARD_BORDER, 1.0);
    cv.hline_fade(x0 + r, x1 - r, y0 + 1.4 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.06, 36.0 * s);

    let total = ctx.history.len();
    let scroll = ctx.history_scroll.min(total.saturating_sub(1));
    let visible = HIST_VISIBLE.min(total.saturating_sub(scroll));
    let now_i = Instant::now();

    for i in 0..visible {
        let idx = scroll + i;
        if idx >= total {
            break;
        }
        let ry = HIST_TOP + i as f32 * HIST_ROW_PITCH;
        let (rx0, ry0, rx1, ry1) = l.fr(28.0, ry, 452.0, ry + HIST_ROW_H);
        let rr = 10.0 * s;
        cv.shadow_round_rect(rx0, ry0 + 2.0 * s, rx1, ry1 + 2.0 * s, rr, 8.0 * s, [0, 0, 0], 0.24);
        cv.round_rect(rx0, ry0, rx1, ry1, rr, [25, 30, 41], [21, 26, 36], 1.0);
        cv.round_rect_stroke(rx0, ry0, rx1, ry1, rr, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);
        cv.hline_fade(rx0 + rr, rx1 - rr, ry0 + 1.3 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.05, 20.0 * s);

        // language pill (FA / EN / TR / FA→TR …)
        let (_, ptop, pbot, pborder, _) = hist_pill(&ctx.history[idx].lang);
        let (px0, py0, px1, py1) = l.fr(40.0, ry + 10.0, 84.0, ry + 26.0);
        let pr = (py1 - py0) * 0.5;
        cv.round_rect(px0, py0, px1, py1, pr, ptop, pbot, 1.0);
        cv.round_rect_stroke(px0, py0, px1, py1, pr, (1.0 * s).max(1.0), pborder, 0.85);

        // per-row Copy pill
        let (bx0, by0, bx1, by1) = l.fr(376.0, ry + 8.0, 444.0, ry + 34.0);
        let br = (by1 - by0) * 0.5;
        let copied = matches!(ctx.history_copied, Some((ci, until)) if ci == idx && now_i < until);
        let hov = ctx.hist_hover == idx as i32;
        let pressed = ctx.hist_pressed == idx as i32;
        let (top, bot) = if copied {
            ([30, 74, 58], [24, 60, 48])
        } else if pressed {
            ([20, 25, 35], [16, 20, 28])
        } else if hov {
            ([37, 45, 61], [29, 36, 49])
        } else {
            (C_BTN_TOP, C_BTN_BOT)
        };
        cv.round_rect(bx0, by0, bx1, by1, br, top, bot, 1.0);
        let border = if copied {
            [52, 122, 96]
        } else if hov {
            [63, 78, 104]
        } else {
            C_BTN_BORDER
        };
        cv.round_rect_stroke(bx0, by0, bx1, by1, br, (1.0 * s).max(1.0), border, 1.0);
    }

    // Clear history (top-right inside the card)
    let (cx0, cy0, cx1, cy1) = l.fr(352.0, 96.0, 448.0, 128.0);
    draw_secondary_button(
        &mut cv,
        cx0,
        cy0,
        cx1,
        cy1,
        (cy1 - cy0) * 0.5,
        ctx.hist_hover == -2,
        ctx.hist_pressed == -2,
        total > 0,
        s,
    );

    // Scrollbar when the list overflows
    if total > HIST_VISIBLE {
        let list_h = HIST_VISIBLE as f32 * HIST_ROW_PITCH - (HIST_ROW_PITCH - HIST_ROW_H);
        let (tx0, ty0, tx1, ty1) = l.fr(455.0, HIST_TOP, 459.0, HIST_TOP + list_h);
        let tr = (tx1 - tx0) * 0.5;
        cv.round_rect(tx0, ty0, tx1, ty1, tr, [30, 36, 48], [30, 36, 48], 1.0);
        let track_h = ty1 - ty0;
        let max_scroll = (total - HIST_VISIBLE) as f32;
        let thumb_h = (track_h * HIST_VISIBLE as f32 / total as f32)
            .max(24.0 * s)
            .min(track_h);
        let frac = (scroll as f32 / max_scroll.max(1.0)).clamp(0.0, 1.0);
        let thumb_y = ty0 + (track_h - thumb_h) * frac;
        cv.round_rect(tx0, thumb_y, tx1, thumb_y + thumb_h, tr, [78, 92, 116], [64, 76, 98], 1.0);
    }

    // Back button
    let (bx0, by0, bx1, by1) = l.fr(16.0, 652.0, 464.0, 694.0);
    draw_secondary_button(
        &mut cv,
        bx0,
        by0,
        bx1,
        by1,
        (by1 - by0) * 0.5,
        ctx.hist_hover == -3,
        ctx.hist_pressed == -3,
        true,
        s,
    );

    cv
}

unsafe fn paint_history_inner(ctx: &UiCtx, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(ctx.hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    let sn = snap(&ctx.state);
    let l = ctx.layout;
    let cv = build_history_canvas(cw, ch, ctx, &l);
    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let mem = buf.mem;
    let f = &ctx.fonts;

    draw_header_text(mem, ctx, &sn, &l, f);

    // Card title row
    draw_text(
        mem,
        "HISTORY",
        l.rect(32, 102, 200, 118),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let total = ctx.history.len();
    if total > 0 {
        let count = if total == 1 {
            "1 item".to_string()
        } else {
            format!("{total} items")
        };
        draw_text(
            mem,
            &count,
            l.rect(200, 102, 340, 118),
            f.small,
            C_TEXT_MUTE,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
    draw_text(
        mem,
        "Clear history",
        l.rect(352, 96, 448, 128),
        f.h3_semi,
        if total > 0 { C_TEXT } else { C_TEXT_MUTE },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    let scroll = ctx.history_scroll.min(total.saturating_sub(1));
    let visible = HIST_VISIBLE.min(total.saturating_sub(scroll));
    let now_i = Instant::now();
    if total == 0 {
        draw_text(
            mem,
            "No transcripts yet.",
            l.rect(32, 300, 448, 360),
            f.h3,
            C_TEXT_MUTE,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
    for i in 0..visible {
        let idx = scroll + i;
        if idx >= total {
            break;
        }
        let e = &ctx.history[idx];
        let ry = HIST_TOP + i as f32 * HIST_ROW_PITCH;
        let (plabel, _, _, _, ptext) = hist_pill(&e.lang);
        draw_text(
            mem,
            &plabel,
            l.rect(40, (ry + 10.0) as f64, 84, (ry + 26.0) as f64),
            f.pill,
            ptext,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        let ts = format_history_time(e.ts);
        draw_text(
            mem,
            &ts,
            l.rect(92, (ry + 8.0) as f64, 330, (ry + 26.0) as f64),
            f.small,
            C_TEXT_DIM,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        let persian = has_persian(&e.text);
        let (font, fmt) = if persian {
            (
                f.prev_fa,
                DT_TOP | DT_RIGHT | DT_RTLREADING | DT_WORDBREAK | DT_WORD_ELLIPSIS | DT_NOPREFIX,
            )
        } else {
            (
                f.prev_en,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_WORD_ELLIPSIS | DT_NOPREFIX,
            )
        };
        draw_text(
            mem,
            &e.text,
            l.rect(40, (ry + 26.0) as f64, 368, (ry + 66.0) as f64),
            font,
            C_TEXT,
            fmt,
        );
        let copied = matches!(ctx.history_copied, Some((ci, until)) if ci == idx && now_i < until);
        draw_text(
            mem,
            if copied { "Copied ✓" } else { "Copy" },
            l.rect(376, (ry + 8.0) as f64, 444, (ry + 34.0) as f64),
            f.btn_small,
            if copied { C_EMERALD } else { C_TEXT },
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    draw_text(
        mem,
        "Auto-deletes items older than 5 days.",
        l.rect(32, 604, 448, 622),
        f.small,
        C_TEXT_MUTE,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Back to Nava",
        l.rect(16, 652, 464, 694),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    draw_footer_text(mem, &sn, &l, f, ctx.hist_hover == -4);

    let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    backbuf_free(buf);
}

// ---------------------------------------------------------------------------
// Proxy view (view == 2): optional proxy input + helper text, opened from the
// header "Proxy" chip next to "History". Same pattern as the History view.
// ---------------------------------------------------------------------------

fn build_proxy_canvas(cw: i32, ch: i32, ctx: &UiCtx, l: &Layout) -> Canvas {
    let mut cv = Canvas::new(cw, ch, Some(C_BG_TOP));
    cv.vgradient(C_BG_TOP, C_BG_BOT);
    cv.top_glow(cw as f32 * 0.5, -40.0 * l.s, cw as f32 * 0.85, [70, 120, 220], 0.11);
    let s = l.s;

    draw_brand_tile(&mut cv, l);
    draw_history_chip(
        &mut cv,
        l,
        false,
        ctx.hist_hover == HIST_HISTORY_CHIP,
        ctx.hist_pressed == HIST_HISTORY_CHIP,
    );
    draw_proxy_chip(
        &mut cv,
        l,
        true,
        ctx.hist_hover == PX_PROXY_CHIP,
        ctx.hist_pressed == PX_PROXY_CHIP,
    );

    // Proxy + Gemini card
    let (x0, y0, x1, y1) = l.fr(16.0, 88.0, 464.0, 578.0);
    let r = 14.0 * s;
    cv.shadow_round_rect(x0, y0 + 5.0 * s, x1, y1 + 5.0 * s, r, 16.0 * s, [0, 0, 0], 0.45);
    cv.round_rect(x0, y0, x1, y1, r, C_CARD, C_CARD, 1.0);
    cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_CARD_BORDER, 1.0);
    cv.hline_fade(x0 + r, x1 - r, y0 + 1.4 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.06, 36.0 * s);

    // Recessed input boxes: proxy (child EDIT at 34,138 – 446,170) and Gemini key
    // (ES_PASSWORD child EDIT at 34,386 – 446,418).
    for (edit, (bx0f, by0f, bx1f, by1f)) in [
        (ctx.h_proxy_edit, (28.0, 132.0, 452.0, 176.0)),
        (ctx.h_gemini_edit, (28.0, 380.0, 452.0, 424.0)),
    ] {
        let (bx0, by0, bx1, by1) = l.fr(bx0f, by0f, bx1f, by1f);
        let br = 10.0 * s;
        cv.shadow_round_rect(bx0, by0 + 2.0 * s, bx1, by1 + 2.0 * s, br, 8.0 * s, [0, 0, 0], 0.30);
        cv.round_rect(bx0, by0, bx1, by1, br, C_EDIT_BG, C_EDIT_BG, 1.0);
        let focused = unsafe { GetFocus() == edit };
        let border = if focused {
            [70, 108, 170]
        } else {
            C_EDIT_BORDER
        };
        cv.round_rect_stroke(
            bx0,
            by0,
            bx1,
            by1,
            br,
            ((if focused { 1.6 } else { 1.0 }) * s).max(1.0),
            border,
            1.0,
        );
        cv.hline_fade(bx0 + br, bx1 - br, by0 + 1.6 * s, 2.0 * s, [0, 0, 0], 0.45, 16.0 * s);
    }
    // Divider between the proxy block and the Gemini key block
    cv.hline_fade(x0 + 16.0 * s, x1 - 16.0 * s, 352.0 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.07, 30.0 * s);

    // Save (primary accent) + Clear (secondary)
    let (sx0, sy0, sx1, sy1) = l.fr(28.0, 508.0, 238.0, 552.0);
    draw_primary_button(
        &mut cv,
        sx0,
        sy0,
        sx1,
        sy1,
        (sy1 - sy0) * 0.5,
        ctx.hist_hover == PX_SAVE,
        ctx.hist_pressed == PX_SAVE,
        true,
        s,
    );
    let (cx0, cy0, cx1, cy1) = l.fr(242.0, 508.0, 452.0, 552.0);
    draw_secondary_button(
        &mut cv,
        cx0,
        cy0,
        cx1,
        cy1,
        (cy1 - cy0) * 0.5,
        ctx.hist_hover == PX_CLEAR,
        ctx.hist_pressed == PX_CLEAR,
        true,
        s,
    );

    // Back button (same spot as the History view's back button)
    let (bx0, by0, bx1, by1) = l.fr(16.0, 652.0, 464.0, 694.0);
    draw_secondary_button(
        &mut cv,
        bx0,
        by0,
        bx1,
        by1,
        (by1 - by0) * 0.5,
        ctx.hist_hover == PX_BACK,
        ctx.hist_pressed == PX_BACK,
        true,
        s,
    );

    cv
}

unsafe fn paint_proxy_inner(ctx: &UiCtx, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(ctx.hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    let sn = snap(&ctx.state);
    let l = ctx.layout;
    let cv = build_proxy_canvas(cw, ch, ctx, &l);
    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let mem = buf.mem;
    let f = &ctx.fonts;

    draw_header_text(mem, ctx, &sn, &l, f);

    // Card title row + current state
    draw_text(
        mem,
        "PROXY (OPTIONAL)",
        l.rect(32, 104, 320, 120),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let configured = !sn.proxy.trim().is_empty();
    draw_text(
        mem,
        if configured {
            "Proxy configured"
        } else {
            "Direct connection"
        },
        l.rect(300, 104, 448, 120),
        f.small,
        if configured { [140, 178, 255] } else { C_TEXT_DIM },
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    // Supported protocols + MTProto note (exact wording mirrored in README/release notes)
    draw_text(
        mem,
        PROXY_HINT,
        l.rect(32, 186, 448, 226),
        f.small,
        C_TEXT_DIM,
        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "EXAMPLES",
        l.rect(32, 232, 448, 246),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        PROXY_EXAMPLES,
        l.rect(32, 248, 448, 306),
        f.hint,
        C_TEXT_MUTE,
        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
    );
    draw_text(
        mem,
        PROXY_SAVED_NOTE,
        l.rect(32, 308, 448, 344),
        f.hint,
        C_TEXT_MUTE,
        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
    );

    // Optional Gemini API key block
    draw_text(
        mem,
        "GEMINI API KEY (OPTIONAL)",
        l.rect(32, 360, 300, 374),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let gemini_on = !sn.gemini_key.trim().is_empty();
    draw_text(
        mem,
        if gemini_on { "Gemini on" } else { "Free chain only" },
        l.rect(300, 360, 448, 374),
        f.small,
        if gemini_on { [140, 178, 255] } else { C_TEXT_DIM },
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        GEMINI_HINT,
        l.rect(32, 430, 448, 446),
        f.hint,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    // Save / Clear feedback line
    if let Some((msg, ok, until)) = &ctx.proxy_notice {
        if Instant::now() < *until {
            draw_text(
                mem,
                msg,
                l.rect(32, 466, 448, 490),
                f.h3,
                if *ok { C_EMERALD } else { C_CORAL },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
    }

    draw_text(
        mem,
        "Save",
        l.rect(28, 508, 238, 552),
        f.btn,
        [255, 255, 255],
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Clear",
        l.rect(242, 508, 452, 552),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Back to Nava",
        l.rect(16, 652, 464, 694),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    draw_footer_text(mem, &sn, &l, f, ctx.hist_hover == PX_UPDATE);

    let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    backbuf_free(buf);
}

// ---------------------------------------------------------------------------
// YouTube view (view == 3): paste a link → live progress → Open video / Save .srt.
// Opened from the header "YouTube" chip next to "History" and "Net / AI".
// ---------------------------------------------------------------------------

fn yt_scroll_clamped(total: usize, scroll: usize) -> usize {
    ytl::scroll_clamped(total, scroll)
}

fn yt_result_meta(item: &crate::youtube::VideoResult) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !item.channel.is_empty() {
        parts.push(item.channel.as_str());
    }
    if !item.duration.is_empty() {
        parts.push(item.duration.as_str());
    }
    if !item.views.is_empty() {
        parts.push(item.views.as_str());
    }
    parts.join(" · ")
}

fn build_youtube_canvas(cw: i32, ch: i32, ctx: &UiCtx, l: &Layout, sn: &Snap) -> Canvas {
    let mut cv = Canvas::new(cw, ch, Some(C_BG_TOP));
    cv.vgradient(C_BG_TOP, C_BG_BOT);
    cv.top_glow(cw as f32 * 0.5, -40.0 * l.s, cw as f32 * 0.85, [70, 120, 220], 0.11);
    let s = l.s;

    draw_brand_tile(&mut cv, l);
    draw_youtube_chip(
        &mut cv,
        l,
        true,
        ctx.hist_hover == YT_YOUTUBE_CHIP,
        ctx.hist_pressed == YT_YOUTUBE_CHIP,
    );
    draw_history_chip(
        &mut cv,
        l,
        false,
        ctx.hist_hover == YT_HISTORY_CHIP,
        ctx.hist_pressed == YT_HISTORY_CHIP,
    );
    draw_proxy_chip(
        &mut cv,
        l,
        false,
        ctx.hist_hover == YT_PROXY_CHIP,
        ctx.hist_pressed == YT_PROXY_CHIP,
    );

    // Main card — constant height (crate::ytlayout::YT_CARD_BOTTOM). It no longer grows
    // when search results are listed; the results live in their own bounded field below.
    let has_results = !sn.yt_results.is_empty();
    let (x0, y0, x1, y1) = l.fr(
        ytl::YT_CARD_LEFT,
        ytl::YT_CARD_TOP,
        ytl::YT_CARD_RIGHT,
        ytl::YT_CARD_BOTTOM,
    );
    let r = 14.0 * s;
    cv.shadow_round_rect(x0, y0 + 5.0 * s, x1, y1 + 5.0 * s, r, 16.0 * s, [0, 0, 0], 0.45);
    cv.round_rect(x0, y0, x1, y1, r, C_CARD, C_CARD, 1.0);
    cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_CARD_BORDER, 1.0);
    cv.hline_fade(x0 + r, x1 - r, y0 + 1.4 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.06, 36.0 * s);

    // YouTube link / search input: recessed box around the child EDIT at 34,140 – 446,172.
    let (bx0, by0, bx1, by1) = l.fr(28.0, 134.0, 452.0, 178.0);
    let br = 10.0 * s;
    cv.shadow_round_rect(bx0, by0 + 2.0 * s, bx1, by1 + 2.0 * s, br, 8.0 * s, [0, 0, 0], 0.30);
    cv.round_rect(bx0, by0, bx1, by1, br, C_EDIT_BG, C_EDIT_BG, 1.0);
    let focused = unsafe { GetFocus() == ctx.h_yt_edit };
    let border = if focused { [70, 108, 170] } else { C_EDIT_BORDER };
    cv.round_rect_stroke(
        bx0,
        by0,
        bx1,
        by1,
        br,
        ((if focused { 1.6 } else { 1.0 }) * s).max(1.0),
        border,
        1.0,
    );
    cv.hline_fade(bx0 + br, bx1 - br, by0 + 1.6 * s, 2.0 * s, [0, 0, 0], 0.45, 16.0 * s);

    // Paste (secondary) + Translate / Search (primary)
    let busy = sn.yt_phase == 1 || sn.yt_phase == 2 || sn.yt_searching;
    let (px0, py0, px1, py1) = l.fr(28.0, 186.0, 130.0, 224.0);
    draw_secondary_button(
        &mut cv,
        px0,
        py0,
        px1,
        py1,
        (py1 - py0) * 0.5,
        ctx.hist_hover == YT_PASTE,
        ctx.hist_pressed == YT_PASTE,
        !busy,
        s,
    );
    let (tx0, ty0, tx1, ty1) = l.fr(138.0, 186.0, 452.0, 224.0);
    draw_primary_button(
        &mut cv,
        tx0,
        ty0,
        tx1,
        ty1,
        (ty1 - ty0) * 0.5,
        ctx.hist_hover == YT_TRANSLATE,
        ctx.hist_pressed == YT_TRANSLATE,
        !busy,
        s,
    );

    // Progress / status panel
    let (qx0, qy0, qx1, qy1) = l.fr(28.0, 234.0, 452.0, 312.0);
    let qr = 10.0 * s;
    cv.round_rect(qx0, qy0, qx1, qy1, qr, C_EDIT_BG, C_EDIT_BG, 1.0);
    cv.round_rect_stroke(qx0, qy0, qx1, qy1, qr, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);
    let (bx0, by0, bx1, by1) = l.fr(38.0, 246.0, 442.0, 254.0);
    let bar_r = 4.0 * s;
    cv.round_rect(bx0, by0, bx1, by1, bar_r, C_TRACK_OFF, C_TRACK_OFF, 1.0);
    let fails: u8 = if sn.yt_phase == 4 {
        4
    } else if !sn.yt_search_error.is_empty() && sn.yt_phase == 0 {
        4
    } else {
        sn.yt_phase
    };
    match fails {
        1 => {
            let span = bx1 - bx0;
            let wfrac = 0.28f32;
            let phase = (ctx.anim_start.elapsed().as_secs_f32() * 0.6).fract();
            let xa = bx0 + span * phase * (1.0 - wfrac);
            let xb = (xa + span * wfrac).min(bx1);
            cv.round_rect(xa, by0, xb, by1, bar_r, C_ACCENT_TOP, C_ACCENT_BOT, 1.0);
        }
        2 => {
            let fw = (bx1 - bx0) * sn.yt_progress.clamp(0.0, 1.0);
            if fw > 1.0 {
                cv.round_rect(
                    bx0,
                    by0,
                    bx0 + fw.max(8.0 * s),
                    by1,
                    bar_r,
                    C_ACCENT_TOP,
                    C_ACCENT_BOT,
                    1.0,
                );
            }
        }
        3 => {
            cv.round_rect(bx0, by0, bx1, by1, bar_r, [52, 180, 124], C_EMERALD, 1.0);
        }
        4 => {
            cv.round_rect(bx0, by0, bx1, by1, bar_r, C_CORAL, C_CORAL, 0.55);
        }
        _ => {}
    }

    // Result buttons: Open video (primary) + Save .srt (secondary)
    let ready = sn.yt_phase == 3;
    let (ox0, oy0, ox1, oy1) = l.fr(28.0, 320.0, 236.0, 358.0);
    draw_primary_button(
        &mut cv,
        ox0,
        oy0,
        ox1,
        oy1,
        (oy1 - oy0) * 0.5,
        ctx.hist_hover == YT_OPEN,
        ctx.hist_pressed == YT_OPEN,
        ready,
        s,
    );
    let (sx0, sy0, sx1, sy1) = l.fr(242.0, 320.0, 452.0, 358.0);
    draw_secondary_button(
        &mut cv,
        sx0,
        sy0,
        sx1,
        sy1,
        (sy1 - sy0) * 0.5,
        ctx.hist_hover == YT_SAVE,
        ctx.hist_pressed == YT_SAVE,
        ready,
        s,
    );

    // Bounded results field: a recessed dark box with a FIXED rectangle inside the card
    // (24,360 – 458,610). Rows are clipped inside it and scroll internally, so 5 or 50
    // results measure the same and the field can never stretch the card or the window.
    let (fx0, fy0, fx1, fy1) = l.fr(
        ytl::YT_FIELD_LEFT,
        ytl::YT_FIELD_TOP,
        ytl::YT_FIELD_RIGHT,
        ytl::YT_FIELD_BOTTOM,
    );
    let field_r = 10.0 * s;
    cv.round_rect(fx0, fy0, fx1, fy1, field_r, C_EDIT_BG, C_EDIT_BG, 1.0);
    cv.round_rect_stroke(fx0, fy0, fx1, fy1, field_r, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);

    // Clickable search results: dark glass rows drawn only inside the fixed field.
    // At most 5 rows are drawn (stamped several hundred times); the mouse wheel and the
    // field's own scrollbar move through the rest without changing any geometry.
    if has_results {
        let total = sn.yt_results.len();
        let scroll = ytl::scroll_clamped(total, ctx.yt_results_scroll);
        let visible = ytl::visible_rows(total, scroll);
        for i in 0..visible {
            let idx = scroll + i;
            let ry = ytl::row_top(i);
            let (rx0, ry0, rx1, ry1) = l.fr(
                ytl::YT_ROW_LEFT,
                ry,
                ytl::YT_ROW_RIGHT,
                ry + ytl::YT_ROW_H,
            );
            let rr = 9.0 * s;
            let hov = ctx.hist_hover == idx as i32;
            let pressed = ctx.hist_pressed == idx as i32;
            cv.shadow_round_rect(rx0, ry0 + 2.0 * s, rx1, ry1 + 2.0 * s, rr, 8.0 * s, [0, 0, 0], 0.24);
            let (top, bot) = if pressed {
                ([20, 25, 35], [16, 20, 28])
            } else if hov {
                ([37, 45, 61], [29, 36, 49])
            } else {
                ([25, 30, 41], [21, 26, 36])
            };
            cv.round_rect(rx0, ry0, rx1, ry1, rr, top, bot, 1.0);
            let rim = if hov || pressed { [63, 78, 104] } else { C_EDIT_BORDER };
            cv.round_rect_stroke(rx0, ry0, rx1, ry1, rr, (1.0 * s).max(1.0), rim, 1.0);
            cv.hline_fade(rx0 + rr, rx1 - rr, ry0 + 1.3 * s, (1.0 * s).max(1.0), [255, 255, 255], 0.05, 20.0 * s);
        }
        // Slim scrollbar inside the field's right edge (draggable, see yt_scrollbar_hit).
        if let Some((track_top, track_bottom, thumb_top, thumb_bottom)) =
            ytl::scrollbar_thumb(total, scroll)
        {
            let (tx0, ty0, tx1, ty1) = l.fr(
                ytl::YT_SCROLLBAR_X0,
                track_top,
                ytl::YT_SCROLLBAR_X1,
                track_bottom,
            );
            let tr = (tx1 - tx0) * 0.5;
            cv.round_rect(tx0, ty0, tx1, ty1, tr, [30, 36, 48], [30, 36, 48], 1.0);
            let (hx0, hy0, hx1, hy1) = l.fr(
                ytl::YT_SCROLLBAR_X0,
                thumb_top,
                ytl::YT_SCROLLBAR_X1,
                thumb_bottom,
            );
            let (thumb_a, thumb_b) = if ctx.yt_scroll_drag {
                ([126, 146, 178], [102, 120, 150])
            } else {
                ([78, 92, 116], [64, 76, 98])
            };
            cv.round_rect(hx0, hy0, hx1, hy1, tr, thumb_a, thumb_b, 1.0);
        }
        // Redraw the field frame last so row shadows never leak past the bounded box.
        cv.round_rect_stroke(fx0, fy0, fx1, fy1, field_r, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);
    }

    // Back button (same spot as the History / Proxy views)
    let (ax0, ay0, ax1, ay1) = l.fr(16.0, 652.0, 464.0, 694.0);
    draw_secondary_button(
        &mut cv,
        ax0,
        ay0,
        ax1,
        ay1,
        (ay1 - ay0) * 0.5,
        ctx.hist_hover == YT_BACK,
        ctx.hist_pressed == YT_BACK,
        true,
        s,
    );

    cv
}

unsafe fn paint_youtube_inner(ctx: &UiCtx, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(ctx.hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    let sn = snap(&ctx.state);
    let l = ctx.layout;
    let cv = build_youtube_canvas(cw, ch, ctx, &l, &sn);
    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let mem = buf.mem;
    let f = &ctx.fonts;

    draw_header_text(mem, ctx, &sn, &l, f);

    draw_text(
        mem,
        "YOUTUBE SUBTITLES",
        l.rect(32, 100, 300, 116),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let target_label = format!("Translate to: {}", sn.translate_to.label());
    draw_text(
        mem,
        &target_label,
        l.rect(250, 100, 448, 116),
        f.small,
        C_TEXT_DIM,
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "YOUTUBE LINK OR SEARCH",
        l.rect(32, 118, 320, 132),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    let has_results = !sn.yt_results.is_empty();
    let notice = ctx
        .yt_notice
        .as_ref()
        .filter(|(_, _, until)| Instant::now() < *until);
    let busy = sn.yt_phase == 1 || sn.yt_phase == 2 || sn.yt_searching;

    // Status + detail inside the progress panel
    let (status_text, status_col, mut detail_text, wrap) = if sn.yt_phase == 1 || sn.yt_phase == 2 {
        (sn.yt_status.clone(), C_AMBER, sn.yt_detail.clone(), false)
    } else if sn.yt_phase == 3 {
        ("Ready!".to_string(), C_EMERALD, sn.yt_detail.clone(), false)
    } else if sn.yt_phase == 4 {
        (sn.yt_status.clone(), C_CORAL, String::new(), true)
    } else if sn.yt_searching {
        ("Searching YouTube…".to_string(), C_AMBER, sn.yt_url.clone(), false)
    } else if !sn.yt_search_error.is_empty() {
        (sn.yt_search_error.clone(), C_CORAL, String::new(), true)
    } else if has_results {
        (
            format!("{} results", sn.yt_results.len()),
            C_EMERALD,
            "Click a video to translate its captions".to_string(),
            false,
        )
    } else {
        (
            "No video translated yet".to_string(),
            C_TEXT_DIM,
            "Paste a YouTube link or search, then tap Translate".to_string(),
            false,
        )
    };
    let mut detail_col = C_TEXT_MUTE;
    // With the results list covering the notice line, transient notices show in the detail line.
    if has_results && !wrap && !busy {
        if let Some((msg, ok, _)) = notice {
            detail_text = msg.clone();
            detail_col = if *ok { C_EMERALD } else { C_CORAL };
        }
    }
    if wrap {
        draw_text(
            mem,
            &status_text,
            l.rect(38, 258, 442, 308),
            f.h3,
            status_col,
            DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
        );
    } else {
        draw_text(
            mem,
            &status_text,
            l.rect(36, 258, 444, 284),
            f.h3,
            status_col,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        draw_text(
            mem,
            &detail_text,
            l.rect(36, 284, 444, 306),
            f.hint,
            detail_col,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }

    if has_results {
        let total = sn.yt_results.len();
        let scroll = ytl::scroll_clamped(total, ctx.yt_results_scroll);
        let visible = ytl::visible_rows(total, scroll);
        for i in 0..visible {
            let idx = scroll + i;
            let item = &sn.yt_results[idx];
            let ry = ytl::row_top(i);
            let persian = has_persian(&item.title);
            let (title_font, title_fmt) = if persian {
                (
                    f.prev_fa,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_RTLREADING | DT_NOPREFIX,
                )
            } else {
                (
                    f.h3_semi,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                )
            };
            draw_text(
                mem,
                &item.title,
                l.rect(42, (ry + 3.0) as f64, 444, (ry + 24.0) as f64),
                title_font,
                C_TEXT,
                title_fmt,
            );
            let meta = yt_result_meta(item);
            draw_text(
                mem,
                &meta,
                l.rect(42, (ry + 22.0) as f64, 444, (ry + 42.0) as f64),
                f.hint,
                C_TEXT_MUTE,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
    } else {
        draw_text(
            mem,
            YOUTUBE_HINT,
            l.rect(36, 374, 446, 474),
            f.hint,
            C_TEXT_MUTE,
            DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
        );

        if let Some((msg, ok, _)) = notice {
            draw_text(
                mem,
                msg,
                l.rect(36, 484, 446, 512),
                f.h3,
                if *ok { C_EMERALD } else { C_CORAL },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
        draw_text(
            mem,
            "Links and search queries are only sent to YouTube.",
            l.rect(36, 560, 446, 588),
            f.hint,
            C_TEXT_MUTE,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    let ready = sn.yt_phase == 3;
    draw_text(
        mem,
        "Paste",
        l.rect(28, 186, 130, 224),
        f.btn,
        if busy { C_TEXT_MUTE } else { C_TEXT },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Translate",
        l.rect(138, 186, 452, 224),
        f.btn,
        if busy { C_TEXT_MUTE } else { [255, 255, 255] },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Open video",
        l.rect(28, 320, 236, 358),
        f.btn,
        if ready { [255, 255, 255] } else { C_TEXT_MUTE },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Save .srt",
        l.rect(242, 320, 452, 358),
        f.btn,
        if ready { C_TEXT } else { C_TEXT_MUTE },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Back to Nava",
        l.rect(16, 652, 464, 694),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    draw_footer_text(mem, &sn, &l, f, ctx.hist_hover == YT_UPDATE);

    let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    backbuf_free(buf);
}

// ---------------------------------------------------------------------------
// Floating overlay pill (layered, animated)
// ---------------------------------------------------------------------------

/// Keep the floating pill above fullscreen windows such as Remote Desktop (mstsc.exe)
/// without activating it or stealing focus from the VM.
unsafe fn raise_overlay_topmost(hwnd: HWND) {
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

unsafe fn render_overlay_ctx(ctx: &UiCtx) {
    if !ctx.overlay_shown {
        return;
    }
    let s = ctx.layout.s;
    let text = ctx.overlay_text.clone();
    let color = overlay_color(&text);
    let animate =
        text.contains("Listening") || text.contains("Transcribing") || text.contains("Translating");
    let pulse = if animate {
        let period = if text.contains("Listening") { 1.15 } else { 1.8 };
        let t = ctx.overlay_shown_at.elapsed().as_secs_f32();
        0.5 + 0.5 * (t * std::f32::consts::TAU / period).sin()
    } else {
        0.0
    };

    let tw = measure_text_w(&text, ctx.fonts.overlay);
    let pad_l = 22.0 * s;
    let dot_d = 9.0 * s;
    let gap = 10.0 * s;
    let pad_r = 24.0 * s;
    let pw = (pad_l + dot_d + gap + tw + pad_r).clamp(212.0 * s, 360.0 * s);
    let ph = 44.0 * s;
    let mx = 24.0 * s;
    let my = 20.0 * s;
    let cw = (pw + 2.0 * mx).ceil() as i32;
    let ch = (ph + 2.0 * my + 6.0 * s).ceil() as i32;

    let mut cv = Canvas::new(cw, ch, None);
    let x0 = mx;
    let y0 = my;
    let x1 = mx + pw;
    let y1 = my + ph;
    let rad = ph * 0.5;

    // Soft drop shadow
    cv.shadow_round_rect(x0, y0 + 6.0 * s, x1, y1 + 6.0 * s, rad, 15.0 * s, [0, 0, 0], 0.55);
    // Matte obsidian capsule (opaque)
    cv.round_rect(x0, y0, x1, y1, rad, C_OV_TOP, C_OV_BOT, 1.0);
    // Crisp 1 px rim highlight
    cv.round_rect_stroke(x0, y0, x1, y1, rad, (1.0 * s).max(1.0), C_OV_RIM, 1.0);
    // Subtle top specular
    cv.hline_fade(x0 + rad, x1 - rad, y0 + 1.5 * s, 1.0 * s, [255, 255, 255], 0.09, 26.0 * s);

    // Center the (dot + text) group inside the capsule
    let group = dot_d + gap + tw;
    let inner_left = x0 + pad_l;
    let inner_w = (x1 - pad_r) - inner_left;
    let gx = inner_left + ((inner_w - group) * 0.5).max(0.0);
    let text_left = gx + dot_d + gap;

    // Glowing status dot
    let dcx = gx + dot_d * 0.5;
    let dcy = (y0 + y1) * 0.5;
    let glow_r = (10.0 + 5.0 * pulse) * s;
    cv.glow_dot(dcx, dcy, 4.3 * s, glow_r, color, 0.36 + 0.36 * pulse, 1.0);

    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let text_rect = RECT {
        left: text_left.round() as i32,
        top: y0.round() as i32,
        right: (x1 - pad_r).round() as i32,
        bottom: y1.round() as i32,
    };
    draw_text(
        buf.mem,
        &text,
        text_rect,
        ctx.fonts.overlay,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    fix_opaque_alpha(&buf, &cv);

    let mut work = RECT::default();
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some(&mut work as *mut RECT as *mut c_void),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    let x = work.left + ((work.right - work.left) - cw) / 2;
    let y = work.bottom - ch - (40.0 * s).round() as i32;
    present_layered(ctx.h_overlay, &buf, x, y);
    backbuf_free(buf);
}

unsafe extern "system" fn overlay_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// Floating live-subtitle dock (layered, always-on-top, draggable capsule)
// ---------------------------------------------------------------------------

const C_SUB_TEXT: [u8; 3] = [245, 247, 250]; // bone white #F5F7FA

fn sub_canvas_size(s: f32) -> (i32, i32) {
    (
        ((SUB_W + 2.0 * SUB_M) * s).round() as i32,
        ((SUB_H + 2.0 * SUB_M) * s).round() as i32,
    )
}

/// Close (×) button hit area in dock client coordinates (physical px).
fn sub_hit_close(s: f32, x: i32, y: i32) -> bool {
    let x0 = (SUB_M + SUB_W - 40.0) * s;
    let x1 = (SUB_M + SUB_W - 8.0) * s;
    let y0 = (SUB_M + 4.0) * s;
    let y1 = (SUB_M + 32.0) * s;
    let (xf, yf) = (x as f32, y as f32);
    xf >= x0 && xf < x1 && yf >= y0 && yf < y1
}

unsafe fn raise_sub_topmost(hwnd: HWND) {
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

unsafe fn measure_text_w_dc(hdc: HDC, text: &str, font: HFONT) -> f32 {
    let old = SelectObject(hdc, font);
    let w = wide_nz(text);
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &w, &mut sz);
    SelectObject(hdc, old);
    sz.cx.max(0) as f32
}

/// Default spot: bottom-centre of the work area, just above the taskbar.
unsafe fn sub_default_pos(cw: i32, ch: i32, s: f32) -> (i32, i32) {
    let mut work = RECT::default();
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some(&mut work as *mut RECT as *mut c_void),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    if work.right <= work.left || work.bottom <= work.top {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        return ((sw - cw) / 2, sh - ch - (44.0 * s).round() as i32);
    }
    let x = work.left + ((work.right - work.left - cw) / 2).max(0);
    let y = work.bottom - ch - (24.0 * s).round() as i32;
    (x, y)
}

/// Restore a saved position when the dock's centre is still on the virtual desktop; clamp
/// it so the card stays reachable after a monitor is unplugged or rearranged.
unsafe fn sub_restore_pos(x: i32, y: i32, cw: i32, ch: i32) -> Option<(i32, i32)> {
    let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
    let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
    let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
    if vw <= 0 || vh <= 0 {
        return None;
    }
    let cx = x + cw / 2;
    let cy = y + ch / 2;
    if cx < vx || cx >= vx + vw || cy < vy || cy >= vy + vh {
        return None;
    }
    let max_x = (vx + vw - cw).max(vx);
    let max_y = (vy + vh - ch).max(vy);
    Some((x.clamp(vx, max_x), y.clamp(vy, max_y)))
}

/// Fit the subtitle to the two-line text area; when it is too long, the newest words win.
unsafe fn fit_subtitle_text(
    mem: HDC,
    text: &str,
    rect: RECT,
    font: HFONT,
    fmt: DRAW_TEXT_FORMAT,
) -> String {
    let fits = |candidate: &str| -> bool {
        let mut probe = rect;
        let mut w = wide_nz(candidate);
        let old = SelectObject(mem, font);
        DrawTextW(mem, &mut w, &mut probe, fmt | DT_CALCRECT);
        SelectObject(mem, old);
        probe.bottom <= rect.bottom
    };
    if fits(text) {
        return text.to_string();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    for start in 1..words.len() {
        let candidate = words[start..].join(" ");
        if fits(&candidate) {
            return candidate;
        }
    }
    words.last().map(|w| w.to_string()).unwrap_or_default()
}

unsafe fn render_sub_dock(ctx: &UiCtx) {
    if !ctx.sub_shown {
        return;
    }
    let (live_on, text, rtl, offline, state) = {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        (
            st.live_on,
            st.live_sub_text.clone(),
            st.live_sub_rtl,
            st.live_sub_offline,
            st.live_sub_state,
        )
    };
    if !live_on || ctx.h_subtitle.0.is_null() {
        return;
    }
    let s = ctx.layout.s;
    let l = &ctx.layout;
    let (cw, ch) = sub_canvas_size(s);
    let x0 = SUB_M * s;
    let y0 = SUB_M * s;
    let x1 = (SUB_M + SUB_W) * s;
    let y1 = (SUB_M + SUB_H) * s;
    let rad = 24.0 * s;

    let mut cv = Canvas::new(cw, ch, None);
    // Soft drop shadow + matte obsidian capsule
    cv.shadow_round_rect(x0, y0 + 6.0 * s, x1, y1 + 6.0 * s, rad, 16.0 * s, [0, 0, 0], 0.55);
    cv.round_rect(x0, y0, x1, y1, rad, [19, 23, 32], [12, 15, 22], 1.0);
    cv.round_rect_stroke(x0, y0, x1, y1, rad, (1.0 * s).max(1.0), [56, 66, 86], 1.0);
    cv.round_rect_stroke(
        x0 + 1.2 * s,
        y0 + 1.2 * s,
        x1 - 1.2 * s,
        y1 - 1.2 * s,
        (rad - 1.2 * s).max(0.0),
        (1.0 * s).max(1.0),
        [255, 255, 255],
        0.05,
    );
    cv.hline_fade(x0 + rad, x1 - rad, y0 + 1.5 * s, 1.0 * s, [255, 255, 255], 0.10, 30.0 * s);

    // Live dot on the left edge of the header row (amber while waiting for speech, blue
    // while showing subtitles, coral on stream errors).
    let now = ctx.anim_start.elapsed().as_secs_f32();
    let pulse = 0.5 + 0.5 * (now * std::f32::consts::TAU / 1.4).sin();
    let has_text = !text.trim().is_empty();
    let (dot_col, glow_a) = match state {
        LiveSubState::Listening => {
            if has_text {
                ([124, 170, 255], 0.26 + 0.10 * pulse)
            } else {
                (C_AMBER, 0.34 + 0.34 * pulse)
            }
        }
        LiveSubState::NoAudioDevice | LiveSubState::StreamStopped => (C_CORAL, 0.30),
    };
    let dot_cx = x0 + 28.0 * s;
    let dot_cy = y0 + 18.0 * s;
    cv.glow_dot(
        dot_cx,
        dot_cy,
        3.8 * s,
        (11.0 + 4.0 * pulse) * s,
        dot_col,
        glow_a,
        1.0,
    );

    // Close button (×) hover circle + glyph
    let close_cx = x1 - 24.0 * s;
    let close_cy = y0 + 18.0 * s;
    if ctx.sub_hover_close {
        cv.round_rect(
            close_cx - 13.0 * s,
            close_cy - 13.0 * s,
            close_cx + 13.0 * s,
            close_cy + 13.0 * s,
            13.0 * s,
            [255, 255, 255],
            [255, 255, 255],
            0.10,
        );
    }
    let xcol = if ctx.sub_hover_close {
        C_SUB_TEXT
    } else {
        C_TEXT_DIM
    };
    let xh = 4.4 * s;
    cv.line(
        close_cx - xh,
        close_cy - xh,
        close_cx + xh,
        close_cy + xh,
        1.8 * s,
        xcol,
        1.0,
    );
    cv.line(
        close_cx - xh,
        close_cy + xh,
        close_cx + xh,
        close_cy - xh,
        1.8 * s,
        xcol,
        1.0,
    );

    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    let mem = buf.mem;

    // Header row: label + status / `• offline` tag, "Drag to move" hint
    let label_left = l.f(58.0);
    draw_text(
        mem,
        "LIVE SUBTITLES",
        l.rect(58, 24, 170, 44),
        ctx.fonts.sub_label,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let label_w = measure_text_w_dc(mem, "LIVE SUBTITLES", ctx.fonts.sub_label);
    let (status, scol) = match state {
        LiveSubState::Listening => {
            if offline {
                ("• offline", C_AMBER)
            } else {
                ("", C_TEXT_MUTE)
            }
        }
        LiveSubState::NoAudioDevice | LiveSubState::StreamStopped => ("", C_CORAL),
    };
    if !status.is_empty() {
        let status_rect = RECT {
            left: (label_left + label_w + 10.0 * s).round() as i32,
            top: (24.0 * s).round() as i32,
            right: (566.0 * s).round() as i32,
            bottom: (44.0 * s).round() as i32,
        };
        draw_text(
            mem,
            status,
            status_rect,
            ctx.fonts.sub_label,
            scol,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
    draw_text(
        mem,
        "Drag to move",
        l.rect(576, 24, 652, 44),
        ctx.fonts.sub_hint,
        [104, 114, 134],
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    // Subtitle text: two lines max, Right-to-Left Vazirmatn for Persian, LTR Segoe UI otherwise.
    let area = l.rect(42, 46, 670, 103);
    if text.trim().is_empty() {
        let placeholder = match state {
            LiveSubState::Listening => "Live Subtitles · Listening to system audio…",
            LiveSubState::NoAudioDevice => "No system audio device",
            LiveSubState::StreamStopped => "Audio stream stopped — retrying…",
        };
        let pcol = if state == LiveSubState::Listening {
            C_TEXT_DIM
        } else {
            C_CORAL
        };
        draw_text(
            mem,
            placeholder,
            area,
            ctx.fonts.sub_en,
            pcol,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    } else {
        let (font, fmt) = if rtl {
            (
                ctx.fonts.sub_fa,
                DT_TOP | DT_RIGHT | DT_RTLREADING | DT_WORDBREAK | DT_NOPREFIX,
            )
        } else {
            (
                ctx.fonts.sub_en,
                DT_TOP | DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            )
        };
        let fitted = fit_subtitle_text(mem, &text, area, font, fmt);
        // Subtle dark drop shadow, then the bone-white line itself.
        let mut sh = area;
        sh.left += (1.0 * s).round() as i32;
        sh.right += (1.0 * s).round() as i32;
        sh.top += (1.5 * s).round() as i32;
        sh.bottom += (1.5 * s).round() as i32;
        draw_text(mem, &fitted, sh, font, [0, 0, 0], fmt);
        draw_text(mem, &fitted, area, font, C_SUB_TEXT, fmt);
    }
    fix_opaque_alpha(&buf, &cv);
    present_layered(ctx.h_subtitle, &buf, ctx.sub_pos.0, ctx.sub_pos.1);
    backbuf_free(buf);
}

unsafe fn show_sub_dock(ctx: &mut UiCtx) {
    let s = ctx.layout.s;
    let (cw, ch) = sub_canvas_size(s);
    let sn = snap(&ctx.state);
    let pos = match (sn.sub_x, sn.sub_y) {
        (Some(x), Some(y)) => sub_restore_pos(x, y, cw, ch).unwrap_or_else(|| sub_default_pos(cw, ch, s)),
        _ => sub_default_pos(cw, ch, s),
    };
    ctx.sub_pos = pos;
    ctx.sub_shown = true;
    ctx.sub_dragging = false;
    ctx.sub_hover_close = false;
    ctx.sub_tick = 0;
    let _ = SetWindowPos(
        ctx.h_subtitle,
        HWND_TOPMOST,
        pos.0,
        pos.1,
        cw,
        ch,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    let _ = ShowWindow(ctx.h_subtitle, SW_SHOWNOACTIVATE);
    SetTimer(ctx.hwnd, TIMER_SUB, 60, None);
    render_sub_dock(ctx);
}

unsafe fn hide_sub_dock(ctx: &mut UiCtx) {
    ctx.sub_shown = false;
    ctx.sub_dragging = false;
    ctx.sub_hover_close = false;
    let h = ctx.h_subtitle;
    if !h.0.is_null() {
        if GetCapture() == h {
            let _ = ReleaseCapture();
        }
        let _ = ShowWindow(h, SW_HIDE);
    }
    let _ = KillTimer(ctx.hwnd, TIMER_SUB);
}

unsafe extern "system" fn sub_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let _ = try_with_ui(|ctx| {
                if !ctx.sub_shown {
                    return;
                }
                if sub_hit_close(ctx.layout.s, x, y) {
                    // × turns Live Subtitles off and hides the dock right away; the engine
                    // stops and drops the loopback stream immediately.
                    let _ = ctx.cmd_tx.send(EngineCmd::LiveStop);
                    {
                        let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                        st.live_on = false;
                        st.bump();
                    }
                    hide_sub_dock(ctx);
                } else {
                    // Start dragging: remember where inside the dock the cursor grabbed it.
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let mut wr = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut wr);
                    ctx.sub_pos = (wr.left, wr.top);
                    ctx.sub_grab_dx = pt.x - wr.left;
                    ctx.sub_grab_dy = pt.y - wr.top;
                    ctx.sub_dragging = true;
                    ctx.sub_hover_close = false;
                    SetCapture(hwnd);
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let _ = try_with_ui(|ctx| {
                if !ctx.sub_shown {
                    return;
                }
                if ctx.sub_dragging {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let nx = pt.x - ctx.sub_grab_dx;
                    let ny = pt.y - ctx.sub_grab_dy;
                    if (nx, ny) != ctx.sub_pos {
                        ctx.sub_pos = (nx, ny);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                } else {
                    let hov = sub_hit_close(ctx.layout.s, x, y);
                    if hov != ctx.sub_hover_close {
                        ctx.sub_hover_close = hov;
                        render_sub_dock(ctx);
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = try_with_ui(|ctx| {
                if !ctx.sub_dragging {
                    return;
                }
                ctx.sub_dragging = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                // Persist only the dock position (never whether subtitles were on).
                let (x, y) = ctx.sub_pos;
                {
                    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.sub_x = Some(x);
                    st.sub_y = Some(y);
                    save_settings(&st);
                    st.bump();
                }
                render_sub_dock(ctx);
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let _ = try_with_ui(|ctx| {
                ctx.sub_dragging = false;
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// Custom dropdown popup (layered window)
// ---------------------------------------------------------------------------

fn popup_win_size(n: usize, s: f32) -> (i32, i32) {
    let n = n as f32;
    let pw = 302.0 * s;
    let ph = n * POPUP_ROW_H * s + 12.0 * s;
    let m = POPUP_SHADOW * s;
    ((pw + 2.0 * m).round() as i32, (ph + 2.0 * m).round() as i32)
}

unsafe fn paint_popup(hwnd: HWND) {
    let _ = try_with_ui(|ctx| {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        if ctx.popup_kind != 0 {
            paint_popup_inner(ctx, hwnd);
        }
        let _ = EndPaint(hwnd, &ps);
        let _ = hdc;
    });
}

unsafe fn paint_popup_inner(ctx: &UiCtx, hwnd: HWND) {
    let kind = ctx.popup_kind;
    let s = ctx.layout.s;
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let cw = rc.right.max(1);
    let ch = rc.bottom.max(1);
    let mf = (POPUP_SHADOW * s).round();
    let px0 = mf;
    let py0 = mf;
    let px1 = cw as f32 - mf;
    let py1 = ch as f32 - mf;
    let rad = 12.0 * s;

    let mut cv = Canvas::new(cw, ch, None);
    cv.shadow_round_rect(px0, py0 + 6.0 * s, px1, py1 + 6.0 * s, rad, 16.0 * s, [0, 0, 0], 0.55);
    cv.round_rect(px0, py0, px1, py1, rad, [23, 28, 40], [18, 22, 32], 1.0);
    cv.round_rect_stroke(px0, py0, px1, py1, rad, (1.0 * s).max(1.0), [46, 56, 78], 1.0);
    cv.hline_fade(px0 + rad, px1 - rad, py0 + 1.5 * s, 1.0 * s, [255, 255, 255], 0.08, 24.0 * s);

    let n = popup_count(ctx, kind);
    let sn = snap(&ctx.state);
    let sel: usize = if kind == 1 {
        lang_index(sn.lang)
    } else if kind == 2 {
        sn.hotkey as usize
    } else if kind == 4 {
        tr_hotkey_index(sn.translate_hotkey)
    } else if kind == 5 {
        tr_to_index(sn.translate_to)
    } else {
        // Microphone: 0 = System default; if the saved device is not connected right now,
        // "System default" is what recording would actually use, so it gets the check mark.
        if sn.mic.trim().is_empty() {
            0
        } else {
            ctx.mic_items
                .iter()
                .position(|d| d.eq_ignore_ascii_case(sn.mic.trim()))
                .unwrap_or(0)
        }
    };
    let row_x0 = px0 + 6.0 * s;
    let row_x1 = px1 - 6.0 * s;
    for i in 0..n {
        let ry0 = py0 + (6.0 + i as f32 * POPUP_ROW_H) * s;
        let ry1 = ry0 + 32.0 * s;
        if i == sel {
            cv.round_rect(row_x0, ry0, row_x1, ry1, 8.0 * s, [32, 42, 62], [28, 37, 55], 1.0);
            cv.round_rect_stroke(row_x0, ry0, row_x1, ry1, 8.0 * s, (1.0 * s).max(1.0), [58, 82, 122], 0.9);
            let cxm = row_x1 - 16.0 * s;
            let cym = (ry0 + ry1) * 0.5;
            cv.check_mark(cxm, cym, 8.0 * s, 1.8 * s, [124, 170, 255], 1.0);
        } else if ctx.popup_hover == i as i32 {
            cv.round_rect(row_x0, ry0, row_x1, ry1, 8.0 * s, [255, 255, 255], [255, 255, 255], 0.055);
        }
    }

    let Some(buf) = backbuf_new(&cv) else {
        return;
    };
    for i in 0..n {
        let item = popup_item(ctx, kind, i);
        let ry0 = py0 + (6.0 + i as f32 * POPUP_ROW_H) * s;
        let ry1 = ry0 + 32.0 * s;
        let rect = RECT {
            left: (row_x0 + 12.0 * s).round() as i32,
            top: ry0.round() as i32,
            right: (row_x1 - 34.0 * s).round() as i32,
            bottom: ry1.round() as i32,
        };
        let (font, color) = if i == sel {
            (ctx.fonts.popup_sel, C_TEXT)
        } else if ctx.popup_hover == i as i32 {
            (ctx.fonts.popup, [226, 231, 240])
        } else {
            (ctx.fonts.popup, C_TEXT_DIM)
        };
        draw_text(
            buf.mem,
            item,
            rect,
            font,
            color,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
    fix_opaque_alpha(&buf, &cv);

    // keep the already-positioned window location
    let mut wr = RECT::default();
    let _ = GetWindowRect(hwnd, &mut wr);
    present_layered(hwnd, &buf, wr.left, wr.top);
    backbuf_free(buf);
}

unsafe fn close_popup() {
    let Some((h, had)) = try_with_ui(|ctx| {
        let had = ctx.popup_kind != 0;
        ctx.popup_kind = 0;
        ctx.popup_hover = -1;
        (ctx.h_popup, had)
    }) else {
        return;
    };
    if had && !h.0.is_null() {
        if GetCapture() == h {
            let _ = ReleaseCapture();
        }
        let _ = ShowWindow(h, SW_HIDE);
        let _ = try_with_ui(|ctx| {
            let main = ctx.hwnd;
            let _ = InvalidateRect(main, None, false);
        });
    }
}

unsafe fn open_popup(kind: u8) {
    let _ = try_with_ui(|ctx| {
        // Refresh the microphone list every time the dropdown opens, so headsets that were
        // plugged/unplugged (or a Bluetooth headset switched on after launch) appear at once.
        if kind == 3 {
            ctx.mic_items.clear();
            ctx.mic_items.push(MIC_DEFAULT_LABEL.to_string());
            for d in crate::audio::list_input_devices() {
                ctx.mic_items.push(d);
            }
        }
        let s = ctx.layout.s;
        let n = popup_count(ctx, kind);
        let (pw, ph) = popup_win_size(n, s);
        let anchor_y = match kind {
            1 => 280.0,
            2 => 322.0,
            4 => 406.0,
            5 => 448.0,
            _ => 364.0,
        };
        let mut origin = POINT {
            x: ctx.layout.i(146.0),
            y: ctx.layout.i(anchor_y) + ctx.layout.i(6.0),
        };
        let _ = ClientToScreen(ctx.hwnd, &mut origin);
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let mut x = origin.x;
        let mut y = origin.y;
        if y + ph > work.bottom {
            y = (work.bottom - ph).max(work.top);
        }
        if x + pw > work.right {
            x = (work.right - pw).max(work.left);
        }
        ctx.popup_kind = kind;
        ctx.popup_hover = -1;
        let _ = SetWindowPos(
            ctx.h_popup,
            HWND_TOPMOST,
            x,
            y,
            pw,
            ph,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(ctx.h_popup, SW_SHOWNOACTIVATE);
        SetCapture(ctx.h_popup);
        let _ = InvalidateRect(ctx.h_popup, None, false);
        let _ = InvalidateRect(ctx.hwnd, None, false);
    });
}

unsafe fn popup_hover_update(lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let _ = try_with_ui(|ctx| {
        let kind = ctx.popup_kind;
        if kind == 0 {
            return;
        }
        let s = ctx.layout.s;
        let m = (POPUP_SHADOW * s).round() as f32;
        let ry = y as f32 - m - 6.0 * s;
        let idx = (ry / (POPUP_ROW_H * s)).floor() as i32;
        let n = popup_count(ctx, kind) as i32;
        let local = ry - idx as f32 * POPUP_ROW_H * s;
        let hit = if ry >= 0.0 && idx >= 0 && idx < n && local <= 32.0 * s { idx } else { -1 };
        let _ = x;
        if hit != ctx.popup_hover {
            ctx.popup_hover = hit;
            let _ = InvalidateRect(ctx.h_popup, None, false);
        }
    });
}

unsafe fn popup_click(lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let applied = try_with_ui(|ctx| {
        let kind = ctx.popup_kind;
        if kind == 0 {
            return false;
        }
        let s = ctx.layout.s;
        let m = (POPUP_SHADOW * s).round() as f32;
        let ry = y as f32 - m - 6.0 * s;
        let idx = (ry / (POPUP_ROW_H * s)).floor() as i32;
        let n = popup_count(ctx, kind) as i32;
        let local = ry - idx as f32 * POPUP_ROW_H * s;
        let _ = x;
        if ry >= 0.0 && idx >= 0 && idx < n && local <= 32.0 * s {
            if kind == 1 {
                apply_lang(ctx, idx as usize);
            } else if kind == 2 {
                apply_hotkey(ctx, idx as usize);
            } else if kind == 4 {
                apply_translate_hotkey(ctx, idx as usize);
            } else if kind == 5 {
                apply_translate_to(ctx, idx as usize);
            } else {
                apply_mic(ctx, idx as usize);
            }
            true
        } else {
            false
        }
    });
    let _ = applied;
    close_popup();
}

unsafe extern "system" fn popup_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_popup(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            popup_hover_update(lparam);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            popup_click(lparam);
            LRESULT(0)
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            close_popup();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let was_open = try_with_ui(|ctx| ctx.popup_kind != 0).unwrap_or(false);
            if was_open {
                close_popup();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_lang(ctx: &mut UiCtx, idx: usize) {
    let choice = lang_from_index(idx);
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.lang = choice;
    st.status_line = format!("Language: {}", lang_label(choice));
    save_settings(&st);
    st.bump();
    drop(st);
    // Turkish is an optional model: download + load it lazily in the background.
    if matches!(choice, LangChoice::Tr | LangChoice::Auto3) {
        let _ = ctx.cmd_tx.send(EngineCmd::EnsureTurkish);
    }
    let h = ctx.hwnd;
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

fn apply_hotkey(ctx: &mut UiCtx, idx: usize) {
    let choice = match idx {
        1 => HotkeyChoice::RightAlt,
        2 => HotkeyChoice::CtrlSpace,
        3 => HotkeyChoice::F8,
        _ => HotkeyChoice::LeftAlt,
    };
    crate::hook::set_mode(choice as u32);
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.hotkey = choice;
    if st.phase == Phase::Ready {
        st.status_line = ready_line(choice);
    }
    save_settings(&st);
    st.bump();
    drop(st);
    let h = ctx.hwnd;
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

fn apply_translate_hotkey(ctx: &mut UiCtx, idx: usize) {
    let choice = tr_hotkey_from_index(idx);
    crate::hook::set_translate_mode(choice as u32);
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.translate_hotkey = choice;
    st.status_line = match choice {
        TranslateHotkeyChoice::Off => "Translate hotkey: Off".to_string(),
        _ => format!("Translate hotkey: {}", translate_hotkey_name(choice)),
    };
    save_settings(&st);
    st.bump();
    drop(st);
    let h = ctx.hwnd;
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

fn apply_translate_to(ctx: &mut UiCtx, idx: usize) {
    let choice = tr_to_from_index(idx);
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.translate_to = choice;
    st.status_line = format!("Translate to: {}", choice.label());
    save_settings(&st);
    st.bump();
    drop(st);
    let h = ctx.hwnd;
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

fn apply_mic(ctx: &mut UiCtx, idx: usize) {
    let name = if idx == 0 {
        String::new()
    } else {
        ctx.mic_items.get(idx).cloned().unwrap_or_default()
    };
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.mic = name.clone();
    st.status_line = if name.is_empty() {
        "Microphone: System default".to_string()
    } else {
        format!("Microphone: {name}")
    };
    save_settings(&st);
    st.bump();
    drop(st);
    let h = ctx.hwnd;
    unsafe {
        let _ = InvalidateRect(h, None, false);
    }
}

// ---------------------------------------------------------------------------
// Transcript edit box
// ---------------------------------------------------------------------------

unsafe fn apply_transcript(ctx: &mut UiCtx, text: &str) {
    let persian = has_persian(text);
    let ex = GetWindowLongPtrW(ctx.h_edit, GWL_EXSTYLE);
    let mask = (WS_EX_RTLREADING.0 | WS_EX_RIGHT.0) as isize;
    let want = if persian { ex | mask } else { ex & !mask };
    if want != ex {
        SetWindowLongPtrW(ctx.h_edit, GWL_EXSTYLE, want);
        let _ = SetWindowPos(
            ctx.h_edit,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    if persian != ctx.edit_rtl {
        ctx.edit_rtl = persian;
        set_font(ctx.h_edit, if persian { ctx.fonts.edit_fa } else { ctx.fonts.edit_en });
    }
    let w = wide(text);
    let _ = SetWindowTextW(ctx.h_edit, PCWSTR(w.as_ptr()));
    let show = !text.is_empty();
    if show != ctx.edit_visible {
        ctx.edit_visible = show;
        // While the History view is open the edit box stays hidden until we return.
        if ctx.view == 0 {
            let _ = ShowWindow(ctx.h_edit, if show { SW_SHOW } else { SW_HIDE });
        }
    }
}

// ---------------------------------------------------------------------------
// Tray
// ---------------------------------------------------------------------------

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(hmenu) = CreatePopupMenu() else {
        return;
    };
    let s_show = wide("Open Nava");
    let s_paste = wide("Paste last (Ctrl+Shift+V)");
    let s_quit = wide("Quit");
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_SHOW, PCWSTR(s_show.as_ptr()));
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_PASTE, PCWSTR(s_paste.as_ptr()));
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_QUIT, PCWSTR(s_quit.as_ptr()));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        hmenu,
        TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(hmenu);
}

unsafe fn show_main(hwnd: HWND) {
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = ShowWindow(hwnd, SW_RESTORE);
    let _ = SetForegroundWindow(hwnd);
}

unsafe fn balloon(ctx: &UiCtx, title: &str, body: &str) {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    for (i, c) in title.encode_utf16().take(63).enumerate() {
        nid.szInfoTitle[i] = c;
    }
    for (i, c) in body.encode_utf16().take(255).enumerate() {
        nid.szInfo[i] = c;
    }
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn add_tray(ctx: &UiCtx) -> bool {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = ctx.icon_small;
    let tip = "Nava — hold to talk";
    for (i, c) in tip.encode_utf16().take(127).enumerate() {
        nid.szTip[i] = c;
    }
    Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
}

unsafe fn hide_to_tray() {
    close_popup();
    let Some((hwnd, do_balloon)) = try_with_ui(|ctx| {
        let first = !ctx.balloon_shown;
        ctx.balloon_shown = true;
        (ctx.hwnd, first)
    }) else {
        return;
    };
    let _ = ShowWindow(hwnd, SW_HIDE);
    if do_balloon {
        let _ = try_with_ui(|ctx| {
            balloon(
                ctx,
                "Nava",
                "Nava is still running in the system tray. Right-click the tray icon to quit.",
            );
        });
    }
}

fn quit_app() {
    let _ = try_with_ui(|ctx| unsafe {
        let _ = ctx.cmd_tx.send(EngineCmd::Quit);
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctx.hwnd;
        nid.uID = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = KillTimer(ctx.hwnd, TIMER_OVERLAY);
        let _ = DestroyWindow(ctx.h_popup);
        let _ = DestroyWindow(ctx.h_overlay);
        let _ = DestroyWindow(ctx.hwnd);
    });
}

unsafe fn on_command(wparam: WPARAM, lparam: LPARAM) {
    let id = (wparam.0 & 0xFFFF) as usize;
    let note = ((wparam.0 >> 16) & 0xFFFF) as u32;
    let _ = lparam;
    if id == ID_PROXY_EDIT || id == ID_GEMINI_EDIT || id == ID_YOUTUBE_EDIT {
        on_proxy_edit_command(note);
        return;
    }
    match id {
        ID_TRAY_SHOW => {
            if let Some(hwnd) = try_with_ui(|ctx| ctx.hwnd) {
                show_main(hwnd);
            }
        }
        ID_TRAY_PASTE => {
            let _ = try_with_ui(|ctx| {
                let _ = ctx.cmd_tx.send(EngineCmd::Repaste);
            });
        }
        ID_TRAY_QUIT => quit_app(),
        _ => {}
    }
}

fn read_edit_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 2];
        let got = GetWindowTextW(h, &mut buf);
        if got <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..got as usize])
    }
}

/// Notifications from the child PROXY EDIT box (LOWORD(wParam) == ID_PROXY_EDIT).
/// Saving is explicit (Save / Clear buttons), so typing only needs the focus ring repainted.
unsafe fn on_proxy_edit_command(note: u32) {
    match note {
        EN_SETFOCUS | EN_KILLFOCUS => {
            let _ = try_with_ui(|ctx| {
                let _ = InvalidateRect(ctx.hwnd, None, false);
            });
        }
        _ => {}
    }
}

/// Subclass for the proxy / Gemini key EDIT boxes: paints the faint placeholder while empty.
/// (A classic EDIT control shows no cue banner without ComCtl32 v6, so we draw it ourselves.)
/// The Gemini key box is created with ES_PASSWORD, so its text is masked on screen.
unsafe extern "system" fn proxy_edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let h = hwnd.0 as isize;
    let is_gemini = h == H_GEMINI_EDIT.load(Ordering::Relaxed);
    let is_youtube = h == H_YT_EDIT.load(Ordering::Relaxed);
    let old = if is_gemini {
        GEMINI_OLD_PROC.load(Ordering::Relaxed)
    } else if is_youtube {
        YT_OLD_PROC.load(Ordering::Relaxed)
    } else {
        PROXY_OLD_PROC.load(Ordering::Relaxed)
    };
    let old_proc: WNDPROC = std::mem::transmute(old);
    let res = CallWindowProcW(old_proc, hwnd, msg, wparam, lparam);
    match msg {
        WM_PAINT => {
            if GetWindowTextLengthW(hwnd) == 0 {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let hdc = GetDC(hwnd);
                if !hdc.0.is_null() {
                    let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    let hf = SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0));
                    let oldf = SelectObject(hdc, HFONT(hf.0 as *mut c_void));
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, cre(C_TEXT_MUTE));
                    rc.left += (8.0 * s).round() as i32;
                    rc.right -= (4.0 * s).round() as i32;
                    let mut txt = wide_nz(if is_gemini {
                        GEMINI_PLACEHOLDER
                    } else if is_youtube {
                        YOUTUBE_PLACEHOLDER
                    } else {
                        PROXY_PLACEHOLDER
                    });
                    DrawTextW(
                        hdc,
                        &mut txt,
                        &mut rc,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    SelectObject(hdc, oldf);
                    let _ = ReleaseDC(hwnd, hdc);
                }
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO | WM_SETTEXT => {
            let _ = InvalidateRect(hwnd, None, false);
        }
        _ => {}
    }
    res
}

/// Open the Proxy view (from the main screen or the History screen).
unsafe fn show_proxy_view(ctx: &mut UiCtx) {
    ctx.proxy_back = if ctx.view == 1 { 1 } else { 0 };
    ctx.view = 2;
    ctx.hist_hover = PX_NONE;
    ctx.hist_pressed = PX_NONE;
    ctx.proxy_notice = None;
    let _ = ShowWindow(ctx.h_yt_edit, SW_HIDE);
    // Show the saved values in the inputs (unsaved edits from a previous visit are dropped).
    let (saved_proxy, saved_key) = {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.proxy.clone(), st.gemini_key.clone())
    };
    let w = wide(&saved_proxy);
    let _ = SetWindowTextW(ctx.h_proxy_edit, PCWSTR(w.as_ptr()));
    let wk = wide(&saved_key);
    let _ = SetWindowTextW(ctx.h_gemini_edit, PCWSTR(wk.as_ptr()));
    let _ = ShowWindow(ctx.h_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_yt_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_proxy_edit, SW_SHOW);
    let _ = ShowWindow(ctx.h_gemini_edit, SW_SHOW);
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Open the YouTube subtitles view (from the header chip on any screen).
unsafe fn show_youtube_view(ctx: &mut UiCtx) {
    if ctx.view == 3 {
        return;
    }
    ctx.view = 3;
    ctx.hist_hover = YT_NONE;
    ctx.hist_pressed = YT_NONE;
    ctx.yt_notice = None;
    ctx.yt_scroll_drag = false;
    // Restore the last link typed / pasted in this session.
    let saved_url = {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        st.yt_url.clone()
    };
    let w = wide(&saved_url);
    let _ = SetWindowTextW(ctx.h_yt_edit, PCWSTR(w.as_ptr()));
    let _ = ShowWindow(ctx.h_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_proxy_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_gemini_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_yt_edit, SW_SHOW);
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Leave the YouTube view: target 0 = main screen, 1 = History screen.
unsafe fn leave_youtube_view(ctx: &mut UiCtx, target: u8) {
    ctx.view = target;
    ctx.hist_hover = HIST_NONE;
    ctx.hist_pressed = HIST_NONE;
    ctx.yt_notice = None;
    ctx.yt_scroll_drag = false;
    let _ = ShowWindow(ctx.h_yt_edit, SW_HIDE);
    if target == 0 {
        let _ = ShowWindow(ctx.h_edit, if ctx.edit_visible { SW_SHOW } else { SW_HIDE });
    } else if target == 1 {
        reload_history(ctx);
        ctx.history_scroll = 0;
        ctx.history_copied = None;
    }
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Leave the Proxy / AI view: target 0 = main screen, 1 = History screen.
unsafe fn leave_proxy_view(ctx: &mut UiCtx, target: u8) {
    ctx.view = target;
    ctx.hist_hover = HIST_NONE;
    ctx.hist_pressed = HIST_NONE;
    ctx.proxy_notice = None;
    let _ = ShowWindow(ctx.h_proxy_edit, SW_HIDE);
    let _ = ShowWindow(ctx.h_gemini_edit, SW_HIDE);
    if target == 0 {
        let _ = ShowWindow(ctx.h_edit, if ctx.edit_visible { SW_SHOW } else { SW_HIDE });
    } else {
        reload_history(ctx);
        ctx.history_scroll = 0;
        ctx.history_copied = None;
    }
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Save button: validate + persist the typed proxy (empty = direct connection) and the optional
/// trimmed Gemini API key (empty = free chain only). Nothing is saved when the proxy is invalid.
unsafe fn apply_proxy_fields(ctx: &mut UiCtx) {
    let text = read_edit_text(ctx.h_proxy_edit);
    let trimmed = text.trim().to_string();
    let key_raw = read_edit_text(ctx.h_gemini_edit);
    let gemini_key: String = key_raw.chars().filter(|c| !c.is_whitespace()).collect();
    if !trimmed.is_empty() {
        if let Err(e) = crate::translate::parse_proxy(&trimmed) {
            let reason = e.trim_start_matches("proxy:").trim();
            ctx.proxy_notice = Some((
                format!("Invalid proxy — {reason}"),
                false,
                Instant::now() + Duration::from_millis(3200),
            ));
            let _ = InvalidateRect(ctx.hwnd, None, false);
            return;
        }
    }
    {
        let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        st.proxy = trimmed.clone();
        st.gemini_key = gemini_key.clone();
        save_settings(&st);
        st.bump();
    }
    // A saved or changed key gets tried right away instead of waiting out an old Gemini cooldown.
    crate::translate::reset_gemini_cooldown();
    let msg = if trimmed.is_empty() && gemini_key.is_empty() {
        "Saved — direct connection, free chain".to_string()
    } else if !gemini_key.is_empty() {
        "Saved ✓ — Gemini key active".to_string()
    } else {
        "Proxy saved ✓".to_string()
    };
    ctx.proxy_notice = Some((
        msg,
        true,
        Instant::now() + Duration::from_millis(2600),
    ));
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Clear button: wipe the input and the saved proxy, back to a direct connection.
/// The Gemini key field is left alone — blank it and press Save to remove the key.
unsafe fn clear_proxy_fields(ctx: &mut UiCtx) {
    let w = wide("");
    let _ = SetWindowTextW(ctx.h_proxy_edit, PCWSTR(w.as_ptr()));
    {
        let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        st.proxy.clear();
        save_settings(&st);
        st.bump();
    }
    ctx.proxy_notice = Some((
        "Cleared — direct connection".to_string(),
        true,
        Instant::now() + Duration::from_millis(2600),
    ));
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

// ---------------------------------------------------------------------------
// YouTube view actions
// ---------------------------------------------------------------------------

unsafe fn set_yt_notice(ctx: &mut UiCtx, msg: String, ok: bool, ms: u64) {
    ctx.yt_notice = Some((msg, ok, Instant::now() + Duration::from_millis(ms)));
    let h = ctx.hwnd;
    let _ = InvalidateRect(h, None, false);
}

unsafe fn yt_paste(ctx: &mut UiCtx) {
    {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.yt_phase == 1 || st.yt_phase == 2 || st.yt_searching {
            return;
        }
    }
    match crate::paste::get_clipboard_text() {
        Some(text) if !text.trim().is_empty() => {
            let trimmed = text.trim().to_string();
            let w = wide(&trimmed);
            let _ = SetWindowTextW(ctx.h_yt_edit, PCWSTR(w.as_ptr()));
            {
                let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.yt_url = trimmed;
                st.bump();
            }
            set_yt_notice(ctx, "Pasted from clipboard".to_string(), true, 1800);
        }
        _ => set_yt_notice(ctx, "Clipboard is empty".to_string(), false, 2200),
    }
}

unsafe fn yt_translate(ctx: &mut UiCtx) {
    let raw = read_edit_text(ctx.h_yt_edit).trim().to_string();
    {
        let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.yt_phase == 1 || st.yt_phase == 2 || st.yt_searching {
            return;
        }
        st.yt_url = raw.clone();
    }
    if raw.is_empty() {
        set_yt_notice(
            ctx,
            "Paste a YouTube link or type a search phrase".to_string(),
            false,
            2800,
        );
        return;
    }
    match crate::youtube::parse_youtube_input(&raw) {
        crate::youtube::YouTubeInput::Video(video_id) => {
            let (target, proxy, gemini_key) = {
                let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                (
                    st.translate_to.code().to_string(),
                    st.proxy.clone(),
                    st.gemini_key.clone(),
                )
            };
            ctx.yt_notice = None;
            crate::youtube::start_translation(ctx.state.clone(), video_id, target, proxy, gemini_key);
        }
        crate::youtube::YouTubeInput::Search(query) => {
            let proxy = {
                let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.proxy.clone()
            };
            ctx.yt_notice = None;
            ctx.yt_results_scroll = 0;
            crate::youtube::start_search(ctx.state.clone(), query, proxy);
        }
        crate::youtube::YouTubeInput::Invalid => {
            set_yt_notice(
                ctx,
                "Invalid link — paste a YouTube link or type a search phrase".to_string(),
                false,
                4200,
            );
            return;
        }
    }
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

/// Click on a search-result row: fetch + translate that video's captions right away.
unsafe fn yt_pick_result(ctx: &mut UiCtx, idx: usize) {
    let (video_id, busy, target, proxy, gemini_key) = {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        let vid = st.yt_results.get(idx).map(|v| v.video_id.clone());
        (
            vid,
            st.yt_phase == 1 || st.yt_phase == 2 || st.yt_searching,
            st.translate_to.code().to_string(),
            st.proxy.clone(),
            st.gemini_key.clone(),
        )
    };
    let Some(video_id) = video_id else {
        return;
    };
    if busy {
        return;
    }
    ctx.yt_notice = None;
    crate::youtube::start_translation(ctx.state.clone(), video_id, target, proxy, gemini_key);
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

unsafe fn yt_open(ctx: &mut UiCtx) {
    if ctx
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .yt_phase
        != 3
        || !crate::youtube::has_result()
    {
        set_yt_notice(ctx, "Translate a video first".to_string(), false, 2200);
        return;
    }
    match crate::youtube::open_player() {
        Ok(_) => set_yt_notice(ctx, "Opened in your browser ✓".to_string(), true, 3000),
        Err(e) => set_yt_notice(ctx, e, false, 3600),
    }
}

unsafe fn yt_save(ctx: &mut UiCtx) {
    if ctx
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .yt_phase
        != 3
        || !crate::youtube::has_result()
    {
        set_yt_notice(ctx, "Translate a video first".to_string(), false, 2200);
        return;
    }
    match crate::youtube::save_srt() {
        Ok(path) => {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            crate::youtube::reveal_in_explorer(&path);
            set_yt_notice(ctx, format!("Saved ✓ — {name}"), true, 4200);
        }
        Err(e) => set_yt_notice(ctx, e, false, 3600),
    }
}

// ---------------------------------------------------------------------------
// Mouse interaction
// ---------------------------------------------------------------------------

fn hit_chip(l: &Layout, x: i32, y: i32) -> u8 {
    if l.contains(l.rect(CHIP_HISTORY.0 as f64, CHIP_HISTORY.1 as f64, CHIP_HISTORY.2 as f64, CHIP_HISTORY.3 as f64), x, y) {
        1
    } else if l.contains(l.rect(CHIP_PROXY.0 as f64, CHIP_PROXY.1 as f64, CHIP_PROXY.2 as f64, CHIP_PROXY.3 as f64), x, y) {
        2
    } else if l.contains(l.rect(CHIP_YOUTUBE.0 as f64, CHIP_YOUTUBE.1 as f64, CHIP_YOUTUBE.2 as f64, CHIP_YOUTUBE.3 as f64), x, y) {
        3
    } else {
        0
    }
}

fn hit_test(l: &Layout, sn: &Snap, x: i32, y: i32) -> Hit {
    let _ = sn;
    let chip = hit_chip(l, x, y);
    if chip == 1 {
        return Hit::HistoryBtn;
    } else if chip == 2 {
        return Hit::ProxyBtn;
    } else if chip == 3 {
        return Hit::YoutubeBtn;
    }
    if l.contains(l.rect(396, 95, 448, 125), x, y) {
        Hit::LiveSubToggle
    } else if l.contains(l.rect(396, 464, 448, 494), x, y) {
        Hit::Toggle
    } else if l.contains(l.rect(396, 506, 448, 536), x, y) {
        Hit::ToggleStartup
    } else if l.contains(l.rect(16, 788, 464, 810), x, y) {
        Hit::UpdateLink
    } else if l.contains(l.rect(368, 568, 448, 596), x, y) {
        Hit::CopyPill
    } else if l.contains(l.rect(16, 708, 236, 750), x, y) {
        Hit::BtnPaste
    } else if l.contains(l.rect(244, 708, 464, 750), x, y) {
        Hit::BtnCopy
    } else if l.contains(l.rect(146, 244, 448, 280), x, y) {
        Hit::LangDD
    } else if l.contains(l.rect(146, 286, 448, 322), x, y) {
        Hit::HotkeyDD
    } else if l.contains(l.rect(146, 328, 448, 364), x, y) {
        Hit::MicDD
    } else if l.contains(l.rect(146, 370, 448, 406), x, y) {
        Hit::TransKeyDD
    } else if l.contains(l.rect(146, 412, 448, 448), x, y) {
        Hit::TransToDD
    } else {
        Hit::None
    }
}

fn hit_test_history(l: &Layout, count: usize, scroll: usize, x: i32, y: i32) -> i32 {
    let chip = hit_chip(l, x, y);
    if chip == 1 {
        return HIST_HISTORY_CHIP;
    } else if chip == 2 {
        return HIST_PROXY_CHIP;
    } else if chip == 3 {
        return HIST_YOUTUBE_CHIP;
    }
    if l.contains(l.rect(16, 788, 464, 810), x, y) {
        return HIST_UPDATE;
    }
    if l.contains(l.rect(352, 96, 448, 128), x, y) {
        return HIST_CLEAR;
    }
    if l.contains(l.rect(16, 652, 464, 694), x, y) {
        return HIST_BACK;
    }
    let visible = HIST_VISIBLE.min(count.saturating_sub(scroll));
    for i in 0..visible {
        let ry = HIST_TOP + i as f32 * HIST_ROW_PITCH;
        if l.contains(l.rect(376, (ry + 8.0) as f64, 444, (ry + 34.0) as f64), x, y) {
            return (scroll + i) as i32;
        }
    }
    HIST_NONE
}

fn hit_test_proxy(l: &Layout, x: i32, y: i32) -> i32 {
    let chip = hit_chip(l, x, y);
    if chip == 2 {
        return PX_PROXY_CHIP;
    } else if chip == 1 {
        return PX_HISTORY_CHIP;
    } else if chip == 3 {
        return PX_YOUTUBE_CHIP;
    }
    if l.contains(l.rect(16, 788, 464, 810), x, y) {
        return PX_UPDATE;
    }
    if l.contains(l.rect(28, 508, 238, 552), x, y) {
        return PX_SAVE;
    }
    if l.contains(l.rect(242, 508, 452, 552), x, y) {
        return PX_CLEAR;
    }
    if l.contains(l.rect(16, 652, 464, 694), x, y) {
        return PX_BACK;
    }
    PX_NONE
}

fn yt_result_list(ctx: &UiCtx) -> (usize, usize) {
    let n = ctx
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .yt_results
        .len();
    (n, yt_scroll_clamped(n, ctx.yt_results_scroll))
}

fn hit_test_youtube(l: &Layout, x: i32, y: i32, results: usize, scroll: usize) -> i32 {
    let chip = hit_chip(l, x, y);
    if chip == 3 {
        return YT_YOUTUBE_CHIP;
    } else if chip == 1 {
        return YT_HISTORY_CHIP;
    } else if chip == 2 {
        return YT_PROXY_CHIP;
    }
    if l.contains(l.rect(16, 788, 464, 810), x, y) {
        return YT_UPDATE;
    }
    if l.contains(l.rect(28, 186, 130, 224), x, y) {
        return YT_PASTE;
    }
    if l.contains(l.rect(138, 186, 452, 224), x, y) {
        return YT_TRANSLATE;
    }
    if l.contains(l.rect(28, 320, 236, 358), x, y) {
        return YT_OPEN;
    }
    if l.contains(l.rect(242, 320, 452, 358), x, y) {
        return YT_SAVE;
    }
    if l.contains(l.rect(16, 652, 464, 694), x, y) {
        return YT_BACK;
    }
    // Search-result rows are hit-tested only inside the bounded field (codes >= 0 are row indices).
    if results > 0 {
        let scroll = ytl::scroll_clamped(results, scroll);
        let visible = ytl::visible_rows(results, scroll);
        for i in 0..visible {
            let ry = ytl::row_top(i);
            let r = l.rect(
                ytl::YT_ROW_LEFT as f64,
                ry as f64,
                ytl::YT_ROW_RIGHT as f64,
                (ry + ytl::YT_ROW_H) as f64,
            );
            if l.contains(r, x, y) {
                return (scroll + i) as i32;
            }
        }
    }
    YT_NONE
}

/// Hit-tests the bounded results field's scrollbar (logical px bounds converted to physical).
/// Returns `Some((grab_offset_logical, hit_thumb))`: when the click is on the thumb the offset
/// is kept so dragging doesn't jump, otherwise the thumb is centered under the pointer.
fn yt_scrollbar_hit(l: &Layout, x: i32, y: i32, total: usize, scroll: usize) -> Option<(f32, bool)> {
    let s = l.s.max(0.001);
    let lx = x as f32 / s;
    let ly = y as f32 / s;
    if total <= ytl::YT_VISIBLE
        || lx < ytl::YT_SCROLLBAR_HIT_LEFT
        || lx > ytl::YT_SCROLLBAR_HIT_RIGHT
        || ly < ytl::YT_SCROLLBAR_HIT_TOP
        || ly > ytl::YT_SCROLLBAR_HIT_BOTTOM
    {
        return None;
    }
    let (_, _, top, bottom) = ytl::scrollbar_thumb(total, scroll)?;
    if ly >= top && ly <= bottom {
        Some((ly - top, true))
    } else {
        Some((((bottom - top) * 0.5).max(0.0), false))
    }
}

unsafe fn do_update_link_click(ctx: &mut UiCtx) {
    let cur = {
        let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        st.update.clone()
    };
    match cur {
        UpdateState::Available { url, .. } | UpdateState::SignIn { url } => {
            crate::update::open_url(&url);
        }
        UpdateState::Checking => {}
        _ => {
            {
                let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.update = UpdateState::Checking;
                st.bump();
            }
            crate::update::check_async(ctx.state.clone());
        }
    }
    let _ = InvalidateRect(ctx.hwnd, None, false);
}

fn reload_history(ctx: &mut UiCtx) {
    ctx.history = crate::history::load();
    let max_scroll = ctx.history.len().saturating_sub(HIST_VISIBLE);
    if ctx.history_scroll > max_scroll {
        ctx.history_scroll = max_scroll;
    }
    if let Some((idx, _)) = ctx.history_copied {
        if idx >= ctx.history.len() {
            ctx.history_copied = None;
        }
    }
}

unsafe fn on_mouse_move(hwnd: HWND, lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let _ = try_with_ui(|ctx| {
        if !ctx.tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            ctx.tracking = true;
        }
        ctx.mouse_x = x;
        ctx.mouse_y = y;
        if ctx.view == 1 {
            let h = hit_test_history(&ctx.layout, ctx.history.len(), ctx.history_scroll, x, y);
            if h != ctx.hist_hover {
                ctx.hist_hover = h;
                let _ = InvalidateRect(hwnd, None, false);
            }
            return;
        }
        if ctx.view == 2 {
            let h = hit_test_proxy(&ctx.layout, x, y);
            if h != ctx.hist_hover {
                ctx.hist_hover = h;
                let _ = InvalidateRect(hwnd, None, false);
            }
            return;
        }
        if ctx.view == 3 {
            let (rn, rs) = yt_result_list(ctx);
            if ctx.yt_scroll_drag {
                let ly = y as f32 / ctx.layout.s.max(0.001);
                let next = ytl::scroll_from_thumb(rn, ly, ctx.yt_scroll_grab);
                if next != ctx.yt_results_scroll {
                    ctx.yt_results_scroll = next;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                if ctx.hist_hover != YT_NONE {
                    ctx.hist_hover = YT_NONE;
                }
                return;
            }
            let h = hit_test_youtube(&ctx.layout, x, y, rn, rs);
            if h != ctx.hist_hover {
                ctx.hist_hover = h;
                let _ = InvalidateRect(hwnd, None, false);
            }
            return;
        }
        let sn = snap(&ctx.state);
        let hit = hit_test(&ctx.layout, &sn, x, y);
        if hit != ctx.hover {
            ctx.hover = hit;
            let _ = InvalidateRect(hwnd, None, false);
        }
    });
}

unsafe fn on_mouse_leave() {
    let _ = try_with_ui(|ctx| {
        ctx.tracking = false;
        if ctx.view == 1 || ctx.view == 2 || ctx.view == 3 {
            if ctx.hist_hover != HIST_NONE {
                ctx.hist_hover = HIST_NONE;
                let h = ctx.hwnd;
                let _ = InvalidateRect(h, None, false);
            }
            return;
        }
        if ctx.hover != Hit::None {
            ctx.hover = Hit::None;
            let h = ctx.hwnd;
            let _ = InvalidateRect(h, None, false);
        }
    });
}

unsafe fn on_lbutton_down(hwnd: HWND, lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let _ = try_with_ui(|ctx| {
        if ctx.view == 1 {
            let h = hit_test_history(&ctx.layout, ctx.history.len(), ctx.history_scroll, x, y);
            ctx.hist_pressed = h;
            ctx.hist_hover = h;
            if h != HIST_NONE {
                SetCapture(hwnd);
            }
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        if ctx.view == 2 {
            let h = hit_test_proxy(&ctx.layout, x, y);
            ctx.hist_pressed = h;
            ctx.hist_hover = h;
            if h != PX_NONE {
                SetCapture(hwnd);
            }
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        if ctx.view == 3 {
            let (rn, rs) = yt_result_list(ctx);
            if let Some((grab, on_thumb)) = yt_scrollbar_hit(&ctx.layout, x, y, rn, rs) {
                ctx.yt_scroll_drag = true;
                ctx.yt_scroll_grab = grab;
                if !on_thumb {
                    // Clicked the track: jump so the thumb centers under the pointer.
                    let ly = y as f32 / ctx.layout.s.max(0.001);
                    ctx.yt_results_scroll = ytl::scroll_from_thumb(rn, ly, grab);
                }
                ctx.hist_pressed = YT_NONE;
                ctx.hist_hover = YT_NONE;
                SetCapture(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
                return;
            }
            let h = hit_test_youtube(&ctx.layout, x, y, rn, rs);
            ctx.hist_pressed = h;
            ctx.hist_hover = h;
            if h != YT_NONE {
                SetCapture(hwnd);
            }
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        let sn = snap(&ctx.state);
        let hit = hit_test(&ctx.layout, &sn, x, y);
        ctx.pressed = hit;
        ctx.hover = hit;
        if hit != Hit::None {
            SetCapture(hwnd);
        }
        let _ = InvalidateRect(hwnd, None, false);
    });
}

unsafe fn on_lbutton_up(hwnd: HWND, lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let mut open_kind: u8 = 0;
    let _ = try_with_ui(|ctx| {
        if ctx.view == 1 {
            let h = hit_test_history(&ctx.layout, ctx.history.len(), ctx.history_scroll, x, y);
            let pressed = ctx.hist_pressed;
            ctx.hist_pressed = HIST_NONE;
            ctx.hist_hover = h;
            let _ = InvalidateRect(hwnd, None, false);
            if h == HIST_NONE || h != pressed {
                return;
            }
            match h {
                HIST_CLEAR => {
                    crate::history::clear();
                    ctx.history.clear();
                    ctx.history_scroll = 0;
                    ctx.history_copied = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                HIST_BACK => {
                    ctx.view = 0;
                    ctx.hist_hover = HIST_NONE;
                    ctx.hist_pressed = HIST_NONE;
                    let _ = ShowWindow(
                        ctx.h_edit,
                        if ctx.edit_visible { SW_SHOW } else { SW_HIDE },
                    );
                    let _ = InvalidateRect(hwnd, None, false);
                }
                HIST_UPDATE => do_update_link_click(ctx),
                HIST_PROXY_CHIP => show_proxy_view(ctx),
                HIST_YOUTUBE_CHIP => show_youtube_view(ctx),
                HIST_HISTORY_CHIP => {},
                idx if idx >= 0 => {
                    let idx = idx as usize;
                    if let Some(e) = ctx.history.get(idx) {
                        let text = e.text.clone();
                        if crate::paste::set_clipboard_text(&text) {
                            ctx.history_copied =
                                Some((idx, Instant::now() + Duration::from_millis(1400)));
                        }
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
                _ => {}
            }
            return;
        }
        if ctx.view == 2 {
            let h = hit_test_proxy(&ctx.layout, x, y);
            let pressed = ctx.hist_pressed;
            ctx.hist_pressed = PX_NONE;
            ctx.hist_hover = h;
            let _ = InvalidateRect(hwnd, None, false);
            if h == PX_NONE || h != pressed {
                return;
            }
            match h {
                PX_SAVE => apply_proxy_fields(ctx),
                PX_CLEAR => clear_proxy_fields(ctx),
                PX_BACK => {
                    let back = ctx.proxy_back;
                    leave_proxy_view(ctx, back);
                }
                PX_HISTORY_CHIP => leave_proxy_view(ctx, 1),
                PX_YOUTUBE_CHIP => show_youtube_view(ctx),
                PX_PROXY_CHIP => {}
                PX_UPDATE => do_update_link_click(ctx),
                _ => {}
            }
            return;
        }
        if ctx.view == 3 {
            if ctx.yt_scroll_drag {
                ctx.yt_scroll_drag = false;
                ctx.hist_pressed = YT_NONE;
                ctx.hist_hover = YT_NONE;
                let _ = InvalidateRect(hwnd, None, false);
                return;
            }
            let (rn, rs) = yt_result_list(ctx);
            let h = hit_test_youtube(&ctx.layout, x, y, rn, rs);
            let pressed = ctx.hist_pressed;
            ctx.hist_pressed = YT_NONE;
            ctx.hist_hover = h;
            let _ = InvalidateRect(hwnd, None, false);
            if h == YT_NONE || h != pressed {
                return;
            }
            match h {
                YT_PASTE => yt_paste(ctx),
                YT_TRANSLATE => yt_translate(ctx),
                YT_OPEN => yt_open(ctx),
                YT_SAVE => yt_save(ctx),
                YT_BACK => leave_youtube_view(ctx, 0),
                YT_HISTORY_CHIP => leave_youtube_view(ctx, 1),
                YT_PROXY_CHIP => {
                    leave_youtube_view(ctx, 0);
                    show_proxy_view(ctx);
                }
                YT_YOUTUBE_CHIP => {}
                YT_UPDATE => do_update_link_click(ctx),
                idx if idx >= 0 => yt_pick_result(ctx, idx as usize),
                _ => {}
            }
            return;
        }
        let sn = snap(&ctx.state);
        let hit = hit_test(&ctx.layout, &sn, x, y);
        let pressed = ctx.pressed;
        ctx.pressed = Hit::None;
        ctx.hover = hit;
        let _ = InvalidateRect(hwnd, None, false);
        if hit == Hit::None || hit != pressed {
            return;
        }
        match hit {
            Hit::Toggle => {
                let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.auto_paste = !st.auto_paste;
                st.status_line = if st.auto_paste {
                    "Auto-paste enabled".into()
                } else {
                    "Auto-paste off — clipboard only".into()
                };
                save_settings(&st);
                st.bump();
            }
            Hit::ToggleStartup => {
                let was_on = {
                    let st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.start_with_windows
                };
                let res = if was_on {
                    crate::startup::disable()
                } else {
                    crate::startup::enable()
                };
                let now_on = crate::startup::is_enabled();
                let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.start_with_windows = now_on;
                st.status_line = match res {
                    Ok(()) => {
                        if now_on {
                            "Start with Windows enabled".into()
                        } else {
                            "Start with Windows disabled".into()
                        }
                    }
                    Err(e) => format!("Startup setting failed: {e}"),
                };
                st.bump();
            }
            Hit::HistoryBtn => {
                ctx.view = 1;
                reload_history(ctx);
                ctx.history_scroll = 0;
                ctx.history_copied = None;
                ctx.hist_hover = HIST_NONE;
                ctx.hist_pressed = HIST_NONE;
                let _ = ShowWindow(ctx.h_edit, SW_HIDE);
                let _ = InvalidateRect(hwnd, None, false);
            }
            Hit::ProxyBtn => show_proxy_view(ctx),
            Hit::YoutubeBtn => show_youtube_view(ctx),
            Hit::UpdateLink => do_update_link_click(ctx),
            Hit::CopyPill | Hit::BtnCopy => {
                let _ = ctx.cmd_tx.send(EngineCmd::CopyLast);
            }
            Hit::BtnPaste => {
                let _ = ctx.cmd_tx.send(EngineCmd::Repaste);
            }
            Hit::LangDD => open_kind = 1,
            Hit::HotkeyDD => open_kind = 2,
            Hit::MicDD => open_kind = 3,
            Hit::TransKeyDD => open_kind = 4,
            Hit::TransToDD => open_kind = 5,
            Hit::LiveSubToggle => {
                let _ = ctx.cmd_tx.send(EngineCmd::LiveToggle);
            }
            Hit::None => {}
        }
    });
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if open_kind != 0 {
        open_popup(open_kind);
    }
}

// ---------------------------------------------------------------------------
// Periodic tick + DPI
// ---------------------------------------------------------------------------

fn tick(hwnd: HWND) {
    let _ = try_with_ui(|ctx| unsafe {
        // The registry is the source of truth for "Start with Windows" (it can be changed
        // from Task Manager → Startup apps while Nava is running).
        {
            let truth = crate::startup::is_enabled();
            let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.start_with_windows != truth {
                st.start_with_windows = truth;
                st.bump();
            }
        }
        let sn = snap(&ctx.state);
        let mut repaint = false;

        let status = display_status(&sn);
        if status != ctx.last_status {
            ctx.last_status = status;
            repaint = true;
        }
        if sn.last_text != ctx.last_transcript {
            ctx.last_transcript = sn.last_text.clone();
            apply_transcript(ctx, &sn.last_text);
            if ctx.view == 1 {
                reload_history(ctx);
            }
            repaint = true;
        }
        if let Some((_, until)) = ctx.history_copied {
            if Instant::now() >= until {
                ctx.history_copied = None;
                repaint = true;
            }
        }
        if let Some((_, _, until)) = ctx.proxy_notice {
            if Instant::now() >= until {
                ctx.proxy_notice = None;
                repaint = true;
            }
        }
        if let Some((_, _, until)) = ctx.yt_notice {
            if Instant::now() >= until {
                ctx.yt_notice = None;
                repaint = true;
            }
        }

        // floating pill
        let now = Instant::now();
        let desired: Option<String> = if let Some(t) = &sn.overlay {
            if sn.overlay_until.map_or(true, |u| now < u) {
                Some(t.clone())
            } else {
                None
            }
        } else if sn.phase == Phase::Recording {
            if sn.recording_since.map_or(false, |i| i.elapsed() >= Duration::from_millis(120)) {
                Some("Listening…".to_string())
            } else {
                None
            }
        } else if sn.phase == Phase::Transcribing {
            Some("Transcribing…".to_string())
        } else {
            None
        };
        match desired {
            Some(t) => {
                if !ctx.overlay_shown {
                    ctx.overlay_shown = true;
                    ctx.overlay_shown_at = Instant::now();
                    ctx.overlay_text = t;
                    ctx.overlay_tick = 0;
                    render_overlay_ctx(ctx);
                    let _ = ShowWindow(ctx.h_overlay, SW_SHOWNOACTIVATE);
                    raise_overlay_topmost(ctx.h_overlay);
                    SetTimer(ctx.hwnd, TIMER_OVERLAY, 33, None);
                } else if t != ctx.overlay_text {
                    ctx.overlay_text = t;
                    ctx.overlay_tick = 0;
                    render_overlay_ctx(ctx);
                    raise_overlay_topmost(ctx.h_overlay);
                }
            }
            None => {
                if ctx.overlay_shown {
                    ctx.overlay_shown = false;
                    ctx.overlay_text.clear();
                    let _ = ShowWindow(ctx.h_overlay, SW_HIDE);
                    let _ = KillTimer(ctx.hwnd, TIMER_OVERLAY);
                }
            }
        }

        // floating live-subtitle dock (shown only while Live subtitles is on; the toggle
        // starts OFF on every launch and never persists)
        if sn.live_on != ctx.sub_shown {
            if sn.live_on {
                show_sub_dock(ctx);
            } else {
                hide_sub_dock(ctx);
            }
        }

        if sn.rev != ctx.last_rev {
            ctx.last_rev = sn.rev;
            repaint = true;
        }
        if matches!(sn.phase, Phase::Recording | Phase::Starting | Phase::Loading)
            || sn.yt_phase == 1
            || sn.yt_phase == 2
        {
            repaint = true;
        }
        if repaint {
            let _ = InvalidateRect(hwnd, None, false);
        }
    });
}

unsafe fn rebuild_for_dpi(ctx: &mut UiCtx, dpi: u32) {
    let s = dpi.max(96) as f32 / 96.0;
    ctx.layout = Layout::new(s);
    let old = std::mem::replace(&mut ctx.fonts, make_fonts(s));
    delete_fonts(&old);
    set_font(ctx.h_edit, if ctx.edit_rtl { ctx.fonts.edit_fa } else { ctx.fonts.edit_en });
    let pad = ((8.0 * s).round() as isize).max(4);
    SendMessageW(
        ctx.h_edit,
        0x00D3, // EM_SETMARGINS
        WPARAM(0x0001 | 0x0002),
        LPARAM((pad << 16) | (pad & 0xFFFF)),
    );
    let er = ctx.layout.rect(32, 604, 448, 680);
    let _ = SetWindowPos(
        ctx.h_edit,
        None,
        er.left,
        er.top,
        er.right - er.left,
        er.bottom - er.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    // PROXY input (child EDIT inside the Proxy view's recessed box at 28,132 – 452,176).
    set_font(ctx.h_proxy_edit, ctx.fonts.edit_en);
    SendMessageW(
        ctx.h_proxy_edit,
        0x00D3, // EM_SETMARGINS
        WPARAM(0x0001 | 0x0002),
        LPARAM((pad << 16) | (pad & 0xFFFF)),
    );
    let pr = ctx.layout.rect(34, 138, 446, 170);
    let _ = SetWindowPos(
        ctx.h_proxy_edit,
        None,
        pr.left,
        pr.top,
        pr.right - pr.left,
        pr.bottom - pr.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    // GEMINI API KEY input (masked child EDIT inside the recessed box at 28,380 – 452,424).
    set_font(ctx.h_gemini_edit, ctx.fonts.edit_en);
    SendMessageW(
        ctx.h_gemini_edit,
        0x00D3, // EM_SETMARGINS
        WPARAM(0x0001 | 0x0002),
        LPARAM((pad << 16) | (pad & 0xFFFF)),
    );
    let gr = ctx.layout.rect(34, 386, 446, 418);
    let _ = SetWindowPos(
        ctx.h_gemini_edit,
        None,
        gr.left,
        gr.top,
        gr.right - gr.left,
        gr.bottom - gr.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    // YOUTUBE link input (child EDIT inside the YouTube view's recessed box at 28,134 – 452,178).
    set_font(ctx.h_yt_edit, ctx.fonts.edit_en);
    SendMessageW(
        ctx.h_yt_edit,
        0x00D3, // EM_SETMARGINS
        WPARAM(0x0001 | 0x0002),
        LPARAM((pad << 16) | (pad & 0xFFFF)),
    );
    let yr = ctx.layout.rect(34, 140, 446, 172);
    let _ = SetWindowPos(
        ctx.h_yt_edit,
        None,
        yr.left,
        yr.top,
        yr.right - yr.left,
        yr.bottom - yr.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    if ctx.overlay_shown {
        render_overlay_ctx(ctx);
    }
    if ctx.sub_shown {
        let (cw, ch) = sub_canvas_size(s);
        let (x, y) = ctx.sub_pos;
        let _ = SetWindowPos(
            ctx.h_subtitle,
            HWND_TOPMOST,
            x,
            y,
            cw,
            ch,
            SWP_NOACTIVATE,
        );
        render_sub_dock(ctx);
    }
}

// ---------------------------------------------------------------------------
// Window procedures
// ---------------------------------------------------------------------------

unsafe fn on_ctlcolor(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = HDC(wparam.0 as *mut c_void);
    let ctrl = lparam.0;
    let edit = H_EDIT.load(Ordering::Relaxed);
    let proxy_edit = H_PROXY_EDIT.load(Ordering::Relaxed);
    let gemini_edit = H_GEMINI_EDIT.load(Ordering::Relaxed);
    let yt_edit = H_YT_EDIT.load(Ordering::Relaxed);
    if (edit != 0 && ctrl == edit)
        || (proxy_edit != 0 && ctrl == proxy_edit)
        || (gemini_edit != 0 && ctrl == gemini_edit)
        || (yt_edit != 0 && ctrl == yt_edit)
    {
        let _ = SetTextColor(hdc, cre(C_TEXT));
        let _ = SetBkColor(hdc, cre(C_EDIT_BG));
        let brush = BR_EDIT.load(Ordering::Relaxed);
        if brush != 0 {
            return LRESULT(brush);
        }
    } else if ctrl == H_STATUS.load(Ordering::Relaxed) && ctrl != 0 {
        let _ = SetTextColor(hdc, cre(C_READY));
        let _ = SetBkColor(hdc, cre(C_CARD));
        let brush = BR_CARD.load(Ordering::Relaxed);
        if brush != 0 {
            return LRESULT(brush);
        }
    } else if ctrl == H_SUBTITLE.load(Ordering::Relaxed) && ctrl != 0 {
        let _ = SetTextColor(hdc, cre(C_TEXT_DIM));
        let _ = SetBkColor(hdc, cre(C_BG_TOP));
        let brush = BR_BG.load(Ordering::Relaxed);
        if brush != 0 {
            return LRESULT(brush);
        }
    }
    let _ = SetTextColor(hdc, cre(C_TEXT));
    let _ = SetBkColor(hdc, cre(C_CARD));
    let brush = BR_CARD.load(Ordering::Relaxed);
    if brush != 0 {
        LRESULT(brush)
    } else {
        // Never fall back to a white system brush; paint the card color manually.
        let b = CreateSolidBrush(cre(C_CARD));
        LRESULT(b.0 as isize)
    }
}

unsafe extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_UI {
                tick(hwnd);
            } else if wparam.0 == TIMER_OVERLAY {
                let _ = try_with_ui(|ctx| {
                    if ctx.overlay_shown {
                        render_overlay_ctx(ctx);
                        ctx.overlay_tick = ctx.overlay_tick.wrapping_add(1);
                        if ctx.overlay_tick % 10 == 0 {
                            raise_overlay_topmost(ctx.h_overlay);
                        }
                    }
                });
            } else if wparam.0 == TIMER_SUB {
                let _ = try_with_ui(|ctx| {
                    if ctx.sub_shown {
                        if !ctx.sub_dragging {
                            render_sub_dock(ctx);
                        }
                        ctx.sub_tick = ctx.sub_tick.wrapping_add(1);
                        // Re-assert HWND_TOPMOST periodically so the dock floats above
                        // fullscreen browsers, media players and Remote Desktop.
                        if ctx.sub_tick % 5 == 0 {
                            raise_sub_topmost(ctx.h_subtitle);
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => on_ctlcolor(wparam, lparam),
        WM_COMMAND => {
            on_command(wparam, lparam);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd, lparam);
            LRESULT(0)
        }
        WM_MOUSELEAVE_LOCAL => {
            on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            on_lbutton_down(hwnd, lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            on_lbutton_up(hwnd, lparam);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let _ = try_with_ui(|ctx| {
                if ctx.view == 1 && delta != 0 {
                    let max_scroll = ctx.history.len().saturating_sub(HIST_VISIBLE);
                    let step = if delta < 0 { 1 } else { -1 } * (delta.abs() / 120).max(1);
                    let next =
                        (ctx.history_scroll as i32 + step).clamp(0, max_scroll as i32) as usize;
                    if next != ctx.history_scroll {
                        ctx.history_scroll = next;
                        ctx.history_copied = None;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                } else if ctx.view == 3 && delta != 0 {
                    let total = ctx
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .yt_results
                        .len();
                    let next = ytl::scroll_after_wheel(total, ctx.yt_results_scroll, delta);
                    if next != ctx.yt_results_scroll {
                        ctx.yt_results_scroll = next;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let _ = try_with_ui(|ctx| {
                let mut dirty = false;
                if ctx.yt_scroll_drag {
                    ctx.yt_scroll_drag = false;
                    dirty = true;
                }
                if ctx.pressed != Hit::None {
                    ctx.pressed = Hit::None;
                    dirty = true;
                }
                if dirty {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                let open = try_with_ui(|ctx| ctx.popup_kind != 0).unwrap_or(false);
                if open {
                    close_popup();
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let dpi = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let suggested = lparam.0 as *const RECT;
            if !suggested.is_null() {
                let r = *suggested;
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let _ = try_with_ui(|ctx| {
                rebuild_for_dpi(ctx, dpi);
                let _ = InvalidateRect(hwnd, None, false);
            });
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            if (wparam.0 & 0xFFF0) == (SC_MINIMIZE & 0xFFF0) as usize {
                hide_to_tray();
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            hide_to_tray();
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m == WM_TRAY => {
            on_tray(lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn on_tray(lparam: LPARAM) {
    let ev = (lparam.0 & 0xFFFF) as u32;
    let Some(hwnd) = try_with_ui(|ctx| ctx.hwnd) else {
        return;
    };
    if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
        show_tray_menu(hwnd);
    } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
        show_main(hwnd);
    }
}

unsafe fn set_font(h: HWND, f: HFONT) {
    SendMessageW(h, WM_SETFONT, WPARAM(f.0 as usize), LPARAM(1));
}

/// Centre a window on the current monitor's work area; never put the title bar off-screen.
unsafe fn center_window_rect(ww: i32, wh: i32) -> (i32, i32) {
    let mut work = RECT::default();
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some(&mut work as *mut RECT as *mut c_void),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    if work.right <= work.left || work.bottom <= work.top {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        return ((sw - ww) / 2, (sh - wh) / 2);
    }
    let x = work.left + ((work.right - work.left - ww) / 2).max(0);
    let y = work.top + ((work.bottom - work.top - wh) / 2).max(0);
    (x, y)
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn run(state: Arc<Mutex<AppState>>, cmd_tx: Sender<EngineCmd>, start_minimized: bool) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        load_embedded_fonts();

        let dpi_sys = GetDpiForSystem().max(96);
        let s0 = dpi_sys as f32 / 96.0;
        let layout = Layout::new(s0);

        let Ok(hmod) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let hinstance = HINSTANCE(hmod.0);

        let icon_big = load_ico(128)
            .or_else(|| load_ico(64))
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
            .unwrap_or_default();
        let icon_small = load_ico(32)
            .or_else(|| load_ico(16))
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
            .unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

        let fonts = make_fonts(s0);

        // Solid brushes kept in globals so WM_CTLCOLOR* never borrows the UI state.
        let br_bg = CreateSolidBrush(cre(C_BG_TOP));
        let br_card = CreateSolidBrush(cre(C_CARD));
        let br_edit = CreateSolidBrush(cre(C_EDIT_BG));
        BR_BG.store(br_bg.0 as isize, Ordering::Relaxed);
        BR_CARD.store(br_card.0 as isize, Ordering::Relaxed);
        BR_EDIT.store(br_edit.0 as isize, Ordering::Relaxed);

        // Main window class
        let cls_main = wide("NavaMain");
        let wc = WNDCLASSW {
            style: WNDCLASS_STYLES(0x0001 | 0x0002),
            lpfnWndProc: Some(main_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_big,
            hCursor: cursor,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(cls_main.as_ptr()),
        };
        let _ = RegisterClassW(&wc);

        // Overlay class (layered popup, fully software-rendered)
        let cls_ov = wide("NavaOverlay");
        let wc_ov = WNDCLASSW {
            style: WNDCLASS_STYLES(0x0001 | 0x0002),
            lpfnWndProc: Some(overlay_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_small,
            hCursor: cursor,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(cls_ov.as_ptr()),
        };
        let _ = RegisterClassW(&wc_ov);

        // Popup (dropdown) class
        let cls_pop = wide("NavaPopup");
        let wc_pop = WNDCLASSW {
            style: WNDCLASS_STYLES(0x0001 | 0x0002),
            lpfnWndProc: Some(popup_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_small,
            hCursor: cursor,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(cls_pop.as_ptr()),
        };
        let _ = RegisterClassW(&wc_pop);

        // Live-subtitle dock class (layered, always-on-top, draggable capsule)
        let cls_sub = wide("NavaSubDock");
        let wc_sub = WNDCLASSW {
            style: WNDCLASS_STYLES(0x0001 | 0x0002),
            lpfnWndProc: Some(sub_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_small,
            hCursor: cursor,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(cls_sub.as_ptr()),
        };
        let _ = RegisterClassW(&wc_sub);

        // Main window
        let style = WINDOW_STYLE((WS_OVERLAPPEDWINDOW.0 & !WS_THICKFRAME.0 & !0x0001_0000) | WS_CLIPCHILDREN.0);
        let exstyle = WINDOW_EX_STYLE(0);
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: layout.w,
            bottom: layout.h,
        };
        let _ = AdjustWindowRectExForDpi(&mut wr, style, false, exstyle, dpi_sys);
        let ww = wr.right - wr.left;
        let wh = wr.bottom - wr.top;
        let (wx, wy) = center_window_rect(ww, wh);
        let wname = wide("Nava");
        let Ok(hwnd) = CreateWindowExW(
            exstyle,
            PCWSTR(cls_main.as_ptr()),
            PCWSTR(wname.as_ptr()),
            style,
            wx,
            wy,
            ww,
            wh,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const u32 as *const c_void, 4);
        let corner: i32 = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const i32 as *const c_void, 4);
        let caption: COLORREF = cre(C_BG_TOP);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const COLORREF as *const c_void, 4);
        let cap_text: COLORREF = cre(C_TEXT_DIM);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &cap_text as *const COLORREF as *const c_void, 4);

        // Overlay (layered popup)
        let h_overlay = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0
                    | WS_EX_NOACTIVATE.0,
            ),
            PCWSTR(cls_ov.as_ptr()),
            PCWSTR(wname.as_ptr()),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            10,
            10,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Dropdown popup window
        let h_popup = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
            PCWSTR(cls_pop.as_ptr()),
            PCWSTR(wname.as_ptr()),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            10,
            10,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Live-subtitle dock (hidden until the user clicks the Subtitles toggle)
        let h_subtitle = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0
                    | WS_EX_NOACTIVATE.0,
            ),
            PCWSTR(cls_sub.as_ptr()),
            PCWSTR(wname.as_ptr()),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            10,
            10,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Transcript edit box (hidden until there is text)
        let w_empty = wide("");
        let er = layout.rect(32, 604, 448, 680);
        let h_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(w_empty.as_ptr()),
            WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VSCROLL.0
                    | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32,
            ),
            er.left,
            er.top,
            er.right - er.left,
            er.bottom - er.top,
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_edit, fonts.edit_en);
        let pad = ((8.0 * s0).round() as isize).max(4);
        SendMessageW(
            h_edit,
            0x00D3,
            WPARAM(0x0001 | 0x0002),
            LPARAM((pad << 16) | (pad & 0xFFFF)),
        );

        H_EDIT.store(h_edit.0 as isize, Ordering::Relaxed);
        H_STATUS.store(0, Ordering::Relaxed);
        H_SUBTITLE.store(0, Ordering::Relaxed);
        H_COMBO_LANG.store(0, Ordering::Relaxed);
        H_COMBO_HOTKEY.store(0, Ordering::Relaxed);

        // PROXY input box (child EDIT; hidden until the Proxy view is opened from the header)
        let init_proxy = {
            let st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.proxy.clone()
        };
        let pr = layout.rect(34, 142, 446, 178);
        let h_proxy_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(w_empty.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | (ES_AUTOHSCROLL | ES_LEFT) as u32),
            pr.left,
            pr.top,
            pr.right - pr.left,
            pr.bottom - pr.top,
            hwnd,
            HMENU(ID_PROXY_EDIT as *mut c_void),
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_proxy_edit, fonts.edit_en);
        SendMessageW(
            h_proxy_edit,
            0x00D3, // EM_SETMARGINS
            WPARAM(0x0001 | 0x0002),
            LPARAM((pad << 16) | (pad & 0xFFFF)),
        );
        SendMessageW(h_proxy_edit, 0x00C5, WPARAM(512), LPARAM(0)); // EM_SETLIMITTEXT
        if !init_proxy.is_empty() {
            let wp = wide(&init_proxy);
            let _ = SetWindowTextW(h_proxy_edit, PCWSTR(wp.as_ptr()));
        }
        // Subclass the EDIT so it paints the faint placeholder while empty.
        let proxy_wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            proxy_edit_proc;
        let old_proc = SetWindowLongPtrW(h_proxy_edit, GWLP_WNDPROC, proxy_wndproc as isize);
        if old_proc != 0 {
            PROXY_OLD_PROC.store(old_proc, Ordering::Relaxed);
        }
        H_PROXY_EDIT.store(h_proxy_edit.0 as isize, Ordering::Relaxed);

        // GEMINI API KEY input (masked child EDIT; hidden until the Proxy / AI view is opened)
        let init_gemini = {
            let st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.gemini_key.clone()
        };
        let gr = layout.rect(34, 386, 446, 418);
        let h_gemini_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(w_empty.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | (ES_AUTOHSCROLL | ES_LEFT | ES_PASSWORD) as u32),
            gr.left,
            gr.top,
            gr.right - gr.left,
            gr.bottom - gr.top,
            hwnd,
            HMENU(ID_GEMINI_EDIT as *mut c_void),
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_gemini_edit, fonts.edit_en);
        SendMessageW(
            h_gemini_edit,
            0x00D3, // EM_SETMARGINS
            WPARAM(0x0001 | 0x0002),
            LPARAM((pad << 16) | (pad & 0xFFFF)),
        );
        SendMessageW(h_gemini_edit, 0x00C5, WPARAM(512), LPARAM(0)); // EM_SETLIMITTEXT
        if !init_gemini.is_empty() {
            let wg = wide(&init_gemini);
            let _ = SetWindowTextW(h_gemini_edit, PCWSTR(wg.as_ptr()));
        }
        // Share the placeholder subclass; it picks the right old proc / placeholder by HWND.
        H_GEMINI_EDIT.store(h_gemini_edit.0 as isize, Ordering::Relaxed);
        let old_proc_g = SetWindowLongPtrW(h_gemini_edit, GWLP_WNDPROC, proxy_wndproc as isize);
        if old_proc_g != 0 {
            GEMINI_OLD_PROC.store(old_proc_g, Ordering::Relaxed);
        }

        // YOUTUBE link input (hidden until the YouTube view is opened from the header)
        let init_yt_url = {
            let st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.yt_url.clone()
        };
        let yr = layout.rect(34, 140, 446, 172);
        let h_yt_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(w_empty.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | (ES_AUTOHSCROLL | ES_LEFT) as u32),
            yr.left,
            yr.top,
            yr.right - yr.left,
            yr.bottom - yr.top,
            hwnd,
            HMENU(ID_YOUTUBE_EDIT as *mut c_void),
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_yt_edit, fonts.edit_en);
        SendMessageW(
            h_yt_edit,
            0x00D3, // EM_SETMARGINS
            WPARAM(0x0001 | 0x0002),
            LPARAM((pad << 16) | (pad & 0xFFFF)),
        );
        SendMessageW(h_yt_edit, 0x00C5, WPARAM(1024), LPARAM(0)); // EM_SETLIMITTEXT
        if !init_yt_url.is_empty() {
            let wy = wide(&init_yt_url);
            let _ = SetWindowTextW(h_yt_edit, PCWSTR(wy.as_ptr()));
        }
        H_YT_EDIT.store(h_yt_edit.0 as isize, Ordering::Relaxed);
        let old_proc_y = SetWindowLongPtrW(h_yt_edit, GWLP_WNDPROC, proxy_wndproc as isize);
        if old_proc_y != 0 {
            YT_OLD_PROC.store(old_proc_y, Ordering::Relaxed);
        }

        let ctx = UiCtx {
            state,
            cmd_tx,
            layout,
            fonts,
            hwnd,
            h_edit,
            h_proxy_edit,
            h_gemini_edit,
            h_yt_edit,
            h_overlay,
            h_popup,
            h_subtitle,
            icon_small,
            balloon_shown: start_minimized,
            last_rev: u64::MAX,
            last_status: String::new(),
            last_transcript: String::new(),
            edit_rtl: false,
            edit_visible: false,
            overlay_shown: false,
            overlay_text: String::new(),
            overlay_shown_at: Instant::now(),
            overlay_tick: 0,
            sub_shown: false,
            sub_pos: (0, 0),
            sub_dragging: false,
            sub_grab_dx: 0,
            sub_grab_dy: 0,
            sub_hover_close: false,
            sub_tick: 0,
            anim_start: Instant::now(),
            hover: Hit::None,
            pressed: Hit::None,
            mouse_x: 0,
            mouse_y: 0,
            tracking: false,
            popup_kind: 0,
            popup_hover: -1,
            view: 0,
            mic_items: vec![MIC_DEFAULT_LABEL.to_string()],
            history: Vec::new(),
            history_scroll: 0,
            history_copied: None,
            hist_hover: HIST_NONE,
            hist_pressed: HIST_NONE,
            proxy_back: 0,
            proxy_notice: None,
            yt_notice: None,
            yt_results_scroll: 0,
            yt_scroll_drag: false,
            yt_scroll_grab: 0.0,
        };
        UI.with(|u| *u.borrow_mut() = Some(ctx));

        // Adapt to the actual monitor DPI for the window's initial position.
        let dpi_win = GetDpiForWindow(hwnd);
        if dpi_win >= 96 && dpi_win != dpi_sys {
            let _ = try_with_ui(|ctx| {
                rebuild_for_dpi(ctx, dpi_win);
                let mut wr = RECT {
                    left: 0,
                    top: 0,
                    right: ctx.layout.w,
                    bottom: ctx.layout.h,
                };
                let _ = AdjustWindowRectExForDpi(&mut wr, style, false, exstyle, dpi_win);
                let ww = wr.right - wr.left;
                let wh = wr.bottom - wr.top;
                let (wx, wy) = center_window_rect(ww, wh);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    wx,
                    wy,
                    ww,
                    wh,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            });
        }

        let _ = try_with_ui(|ctx| {
            let _ = add_tray(ctx);
        });

        SetTimer(hwnd, TIMER_UI, 100, None);
        if !start_minimized {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
        // When launched with --minimized (Windows login via "Start with Windows") the window
        // stays hidden: no popup, no balloon — Nava just sits ready in the system tray.
        tick(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}
