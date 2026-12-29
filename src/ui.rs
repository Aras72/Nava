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
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::engine::EngineCmd;
use crate::state::{lang_label, ready_line, save_settings, AppState, HotkeyChoice, LangChoice, Phase};
use crate::util::{has_persian, wide, wide_nz};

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
const WM_TRAY: u32 = WM_APP + 1;
const TIMER_UI: usize = 1;
const TIMER_OVERLAY: usize = 2;
const WM_MOUSELEAVE_LOCAL: u32 = 0x02A3;

const POPUP_SHADOW: f32 = 14.0;
const POPUP_ROW_H: f32 = 36.0;

static ICO_BYTES: &[u8] = include_bytes!("../assets/icon.ico");
static VAZIR_REGULAR: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Regular.ttf");
static VAZIR_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Medium.ttf");
static VAZIR_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-SemiBold.ttf");

// Globals used by WM_CTLCOLOR* so the handler never touches the UI RefCell.
static BR_BG: AtomicIsize = AtomicIsize::new(0);
static BR_CARD: AtomicIsize = AtomicIsize::new(0);
static BR_EDIT: AtomicIsize = AtomicIsize::new(0);
static H_EDIT: AtomicIsize = AtomicIsize::new(0);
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
            w: (480.0 * s).round() as i32,
            h: (640.0 * s).round() as i32,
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
    h3: HFONT,
    h3_semi: HFONT,
    status: HFONT,
    btn: HFONT,
    overlay: HFONT,
    edit_fa: HFONT,
    edit_en: HFONT,
    popup: HFONT,
    popup_sel: HFONT,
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
        h3: make_font(13.0, FW_NORMAL.0 as i32, s, seg),
        h3_semi: make_font(12.5, FW_SEMIBOLD.0 as i32, s, seg),
        status: make_font(14.5, FW_NORMAL.0 as i32, s, seg),
        btn: make_font(13.5, FW_SEMIBOLD.0 as i32, s, seg),
        overlay: make_font(14.0, FW_SEMIBOLD.0 as i32, s, seg),
        edit_fa: make_font(14.0, FW_NORMAL.0 as i32, s, vaz),
        edit_en: make_font(14.0, FW_NORMAL.0 as i32, s, seg),
        popup: make_font(13.5, FW_NORMAL.0 as i32, s, seg),
        popup_sel: make_font(13.5, FW_SEMIBOLD.0 as i32, s, seg),
    }
}

unsafe fn delete_fonts(f: &Fonts) {
    for h in [
        f.title, f.small, f.h3, f.h3_semi, f.status, f.btn, f.overlay, f.edit_fa, f.edit_en,
        f.popup, f.popup_sel,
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
    CopyPill,
    BtnPaste,
    BtnCopy,
    LangDD,
    HotkeyDD,
}

struct UiCtx {
    state: Arc<Mutex<AppState>>,
    cmd_tx: Sender<EngineCmd>,
    layout: Layout,
    fonts: Fonts,
    hwnd: HWND,
    h_edit: HWND,
    h_overlay: HWND,
    h_popup: HWND,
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
    anim_start: Instant,
    hover: Hit,
    pressed: Hit,
    mouse_x: i32,
    mouse_y: i32,
    tracking: bool,
    popup_kind: u8, // 0 = closed, 1 = language, 2 = hotkey
    popup_hover: i32,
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
    auto_paste: bool,
    dl_file: String,
    dl_detail: String,
    dl_frac: f32,
    overlay: Option<String>,
    overlay_until: Option<Instant>,
    recording_since: Option<Instant>,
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
        auto_paste: st.auto_paste,
        dl_file: st.dl_file.clone(),
        dl_detail: st.dl_detail.clone(),
        dl_frac: st.dl_frac,
        overlay: st.overlay.clone(),
        overlay_until: st.overlay_until,
        recording_since: st.recording_since,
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

const LANG_ITEMS: [&str; 3] = ["Persian (default)", "English", "Auto (Persian / English)"];
const HOTKEY_ITEMS: [&str; 4] = ["Left Alt (default)", "Right Alt", "Ctrl + Space", "F8"];

fn popup_items(kind: u8) -> &'static [&'static str] {
    if kind == 1 {
        &LANG_ITEMS
    } else {
        &HOTKEY_ITEMS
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
            } else {
                C_READY
            }
        }
    }
}

fn overlay_color(text: &str) -> [u8; 3] {
    if text.contains("Listening") {
        C_CORAL
    } else if text.contains("Transcribing") {
        C_AMBER
    } else if text.contains('⚠') || text.contains("failed") || text.contains("unavailable") {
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

    // Header logo dot with soft halo
    let (lx, ly) = (l.f(33.0), l.f(33.0));
    cv.glow_dot(lx, ly, 8.5 * s, 22.0 * s, C_ACCENT_TOP, 0.30, 1.0);

    // Cards with soft shadows + hairline borders + top highlight
    let cards: [((f32, f32, f32, f32), f32); 3] = [
        ((16.0, 88.0, 464.0, 220.0), 14.0),
        ((16.0, 232.0, 464.0, 388.0), 14.0),
        ((16.0, 400.0, 464.0, 548.0), 14.0),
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

    // --- Card 2: dropdown boxes + toggle ---
    let dd_rects: [(f32, f32, f32, f32, bool, bool, Hit); 2] = [
        (146.0, 244.0, 448.0, 282.0, popup_kind == 1, hover == Hit::LangDD, Hit::LangDD),
        (146.0, 290.0, 448.0, 328.0, popup_kind == 2, hover == Hit::HotkeyDD, Hit::HotkeyDD),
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

    // Toggle
    {
        let (x0, y0, x1, y1) = l.fr(396.0, 344.0, 448.0, 374.0);
        let h = y1 - y0;
        let rad = h * 0.5;
        let hov = hover == Hit::Toggle;
        let pressed = pressed == Hit::Toggle;
        let track_a = if sn.auto_paste { 1.0 } else { 1.0 };
        let (top, bot) = if sn.auto_paste {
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
        cv.round_rect(x0, y0, x1, y1, rad, top, bot, track_a);
        cv.round_rect_stroke(x0, y0, x1, y1, rad, 1.0 * s.max(1.0), [0, 0, 0], 0.35);
        cv.hline_fade(x0 + rad, x1 - rad, y0 + 1.2 * s, 1.0 * s, [0, 0, 0], 0.28, 12.0 * s);
        let pad = 3.2 * s;
        let tr = rad - pad;
        let tcx = if sn.auto_paste { x1 - pad - tr } else { x0 + pad + tr };
        let tcy = (y0 + y1) * 0.5;
        // thumb shadow
        cv.shadow_round_rect(tcx - tr, tcy - tr + 1.5 * s, tcx + tr, tcy + tr + 1.5 * s, tr, 3.5 * s, [0, 0, 0], 0.45);
        cv.round_rect(tcx - tr, tcy - tr, tcx + tr, tcy + tr, tr, [250, 251, 254], [222, 228, 238], 1.0);
        cv.glow_dot(tcx - tr * 0.25, tcy - tr * 0.35, tr * 0.42, tr * 0.9, [255, 255, 255], 0.35, 0.0);
    }

    // --- Card 3: recessed transcript box ---
    {
        let (x0, y0, x1, y1) = l.fr(28.0, 440.0, 452.0, 536.0);
        let r = 10.0 * s;
        cv.round_rect(x0, y0, x1, y1, r, C_EDIT_BG, C_EDIT_BG, 1.0);
        cv.round_rect_stroke(x0, y0, x1, y1, r, (1.0 * s).max(1.0), C_EDIT_BORDER, 1.0);
        // subtle inner top shadow
        cv.hline_fade(x0 + r, x1 - r, y0 + 1.6 * s, 2.0 * s, [0, 0, 0], 0.45, 16.0 * s);
        let _ = edit_visible;

        // Copy pill
        let (px0, py0, px1, py1) = l.fr(368.0, 408.0, 448.0, 436.0);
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
        let (x0, y0, x1, y1) = l.fr(16.0, 560.0, 236.0, 602.0);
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

        let (sx0, sy0, sx1, sy1) = l.fr(244.0, 560.0, 464.0, 602.0);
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

unsafe fn paint(hwnd: HWND) {
    let painted = try_with_ui(|ctx| {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        paint_main_inner(ctx, hdc);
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
    draw_text(
        mem,
        "N",
        l.rect(24, 22, 42, 44),
        f.h3_semi,
        [255, 255, 255],
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Nava",
        l.rect(52, 14, 240, 54),
        f.title,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Persian · English · offline",
        l.rect(126, 22, 340, 46),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let ver = version_badge();
    draw_text(
        mem,
        &ver,
        l.rect(380, 20, 456, 46),
        f.small,
        C_TEXT_MUTE,
        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Hold, speak, release — text pastes right where you type.",
        l.rect(24, 56, 458, 78),
        f.h3,
        C_TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );

    // Card 1 — STATUS
    draw_text(
        mem,
        "STATUS",
        l.rect(32, 100, 220, 116),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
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
        l.rect(32, 254, 140, 272),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "HOTKEY",
        l.rect(32, 300, 140, 318),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let lang_text = match sn.lang {
        LangChoice::Fa => LANG_ITEMS[0],
        LangChoice::En => LANG_ITEMS[1],
        LangChoice::Auto => LANG_ITEMS[2],
    };
    let hotkey_text = match sn.hotkey {
        HotkeyChoice::LeftAlt => HOTKEY_ITEMS[0],
        HotkeyChoice::RightAlt => HOTKEY_ITEMS[1],
        HotkeyChoice::CtrlSpace => HOTKEY_ITEMS[2],
        HotkeyChoice::F8 => HOTKEY_ITEMS[3],
    };
    draw_text(
        mem,
        lang_text,
        l.rect(162, 244, 422, 282),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        hotkey_text,
        l.rect(162, 290, 422, 328),
        f.h3,
        C_TEXT,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Auto-paste (Ctrl+V) after transcription",
        l.rect(32, 342, 388, 376),
        f.h3,
        C_TEXT_DIM,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );

    // Card 3 — LAST TRANSCRIPT
    draw_text(
        mem,
        "LAST TRANSCRIPT",
        l.rect(32, 410, 320, 428),
        f.small,
        C_TEXT_MUTE,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let copy_enabled = !sn.last_text.is_empty();
    draw_text(
        mem,
        "Copy",
        l.rect(368, 408, 448, 436),
        f.h3_semi,
        if copy_enabled { C_TEXT } else { C_TEXT_MUTE },
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    if !ctx.edit_visible {
        draw_text(
            mem,
            "Your transcript appears here…",
            l.rect(36, 440, 444, 536),
            f.h3,
            C_TEXT_MUTE,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    // Buttons
    draw_text(
        mem,
        "Paste again  ·  Ctrl+Shift+V",
        l.rect(16, 560, 236, 602),
        f.btn,
        [255, 255, 255],
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Copy last text",
        l.rect(244, 560, 464, 602),
        f.btn,
        C_TEXT,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    draw_text(
        mem,
        "Closing this window keeps Nava in the tray  ·  Quit from the tray icon",
        l.rect(16, 608, 464, 632),
        f.small,
        C_TEXT_MUTE,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );

    let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    backbuf_free(buf);
}

// ---------------------------------------------------------------------------
// Floating overlay pill (layered, animated)
// ---------------------------------------------------------------------------

unsafe fn render_overlay_ctx(ctx: &UiCtx) {
    if !ctx.overlay_shown {
        return;
    }
    let s = ctx.layout.s;
    let text = ctx.overlay_text.clone();
    let color = overlay_color(&text);
    let animate = text.contains("Listening") || text.contains("Transcribing");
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
    let pw = (pad_l + dot_d + gap + tw + pad_r).clamp(212.0 * s, 292.0 * s);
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
// Custom dropdown popup (layered window)
// ---------------------------------------------------------------------------

fn popup_win_size(kind: u8, s: f32) -> (i32, i32) {
    let n = popup_items(kind).len() as f32;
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

    let items = popup_items(kind);
    let sn = snap(&ctx.state);
    let sel: usize = if kind == 1 { sn.lang as usize } else { sn.hotkey as usize };
    let row_x0 = px0 + 6.0 * s;
    let row_x1 = px1 - 6.0 * s;
    for (i, _item) in items.iter().enumerate() {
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
    for (i, item) in items.iter().enumerate() {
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
        let s = ctx.layout.s;
        let n = popup_items(kind).len() as f32;
        let _ = n;
        let (pw, ph) = popup_win_size(kind, s);
        let mut origin = POINT {
            x: ctx.layout.i(146.0),
            y: ctx.layout.i(if kind == 1 { 282.0 } else { 328.0 }) + ctx.layout.i(6.0),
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
        let n = popup_items(kind).len() as i32;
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
        let n = popup_items(kind).len() as i32;
        let local = ry - idx as f32 * POPUP_ROW_H * s;
        let _ = x;
        if ry >= 0.0 && idx >= 0 && idx < n && local <= 32.0 * s {
            if kind == 1 {
                apply_lang(ctx, idx as usize);
            } else {
                apply_hotkey(ctx, idx as usize);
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
    let choice = match idx {
        1 => LangChoice::En,
        2 => LangChoice::Auto,
        _ => LangChoice::Fa,
    };
    let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
    st.lang = choice;
    st.status_line = format!("Language: {}", lang_label(choice));
    save_settings(&st);
    st.bump();
    drop(st);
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
        let _ = ShowWindow(ctx.h_edit, if show { SW_SHOW } else { SW_HIDE });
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

unsafe fn on_command(wparam: WPARAM) {
    let id = (wparam.0 & 0xFFFF) as usize;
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

// ---------------------------------------------------------------------------
// Mouse interaction
// ---------------------------------------------------------------------------

fn hit_test(l: &Layout, sn: &Snap, x: i32, y: i32) -> Hit {
    let _ = sn;
    if l.contains(l.rect(396, 344, 448, 374), x, y) {
        Hit::Toggle
    } else if l.contains(l.rect(368, 408, 448, 436), x, y) {
        Hit::CopyPill
    } else if l.contains(l.rect(16, 560, 236, 602), x, y) {
        Hit::BtnPaste
    } else if l.contains(l.rect(244, 560, 464, 602), x, y) {
        Hit::BtnCopy
    } else if l.contains(l.rect(146, 244, 448, 282), x, y) {
        Hit::LangDD
    } else if l.contains(l.rect(146, 290, 448, 328), x, y) {
        Hit::HotkeyDD
    } else {
        Hit::None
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
            Hit::CopyPill | Hit::BtnCopy => {
                let _ = ctx.cmd_tx.send(EngineCmd::CopyLast);
            }
            Hit::BtnPaste => {
                let _ = ctx.cmd_tx.send(EngineCmd::Repaste);
            }
            Hit::LangDD => open_kind = 1,
            Hit::HotkeyDD => open_kind = 2,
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
            repaint = true;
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
                    render_overlay_ctx(ctx);
                    let _ = ShowWindow(ctx.h_overlay, SW_SHOWNOACTIVATE);
                    SetTimer(ctx.hwnd, TIMER_OVERLAY, 33, None);
                } else if t != ctx.overlay_text {
                    ctx.overlay_text = t;
                    render_overlay_ctx(ctx);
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

        if sn.rev != ctx.last_rev {
            ctx.last_rev = sn.rev;
            repaint = true;
        }
        if matches!(sn.phase, Phase::Recording | Phase::Starting | Phase::Loading) {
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
    let er = ctx.layout.rect(32, 444, 448, 532);
    let _ = SetWindowPos(
        ctx.h_edit,
        None,
        er.left,
        er.top,
        er.right - er.left,
        er.bottom - er.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    if ctx.overlay_shown {
        render_overlay_ctx(ctx);
    }
}

// ---------------------------------------------------------------------------
// Window procedures
// ---------------------------------------------------------------------------

unsafe fn on_ctlcolor(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = HDC(wparam.0 as *mut c_void);
    let ctrl = lparam.0;
    let edit = H_EDIT.load(Ordering::Relaxed);
    if edit != 0 && ctrl == edit {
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
                    }
                });
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => on_ctlcolor(wparam, lparam),
        WM_COMMAND => {
            on_command(wparam);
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
        WM_CAPTURECHANGED => {
            let _ = try_with_ui(|ctx| {
                if ctx.pressed != Hit::None {
                    ctx.pressed = Hit::None;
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

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn run(state: Arc<Mutex<AppState>>, cmd_tx: Sender<EngineCmd>) {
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
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let wname = wide("Nava");
        let Ok(hwnd) = CreateWindowExW(
            exstyle,
            PCWSTR(cls_main.as_ptr()),
            PCWSTR(wname.as_ptr()),
            style,
            (sw - ww) / 2,
            (sh - wh) / 2,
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

        // Transcript edit box (hidden until there is text)
        let w_empty = wide("");
        let er = layout.rect(32, 444, 448, 532);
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

        let ctx = UiCtx {
            state,
            cmd_tx,
            layout,
            fonts,
            hwnd,
            h_edit,
            h_overlay,
            h_popup,
            icon_small,
            balloon_shown: false,
            last_rev: u64::MAX,
            last_status: String::new(),
            last_transcript: String::new(),
            edit_rtl: false,
            edit_visible: false,
            overlay_shown: false,
            overlay_text: String::new(),
            overlay_shown_at: Instant::now(),
            anim_start: Instant::now(),
            hover: Hit::None,
            pressed: Hit::None,
            mouse_x: 0,
            mouse_y: 0,
            tracking: false,
            popup_kind: 0,
            popup_hover: -1,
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
                let sw = GetSystemMetrics(SM_CXSCREEN);
                let sh = GetSystemMetrics(SM_CYSCREEN);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    (sw - ww) / 2,
                    (sh - wh) / 2,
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
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
        tick(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}
