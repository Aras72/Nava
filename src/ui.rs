//! Native Win32 UI: dark control window, floating recording pill, tray icon.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{SS_CENTER, SS_LEFT, SS_NOPREFIX};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::engine::EngineCmd;
use crate::state::{ready_line, save_settings, AppState, HotkeyChoice, LangChoice, Phase};
use crate::util::{has_persian, rgb, wide, wide_nz};

// ---- palette (RGB) ----
const BG: COLORREF = rgb(14, 17, 22);
const CARD: COLORREF = rgb(23, 27, 35);
const CARD_BORDER: COLORREF = rgb(35, 42, 54);
const TEXT: COLORREF = rgb(233, 237, 245);
const TEXT_DIM: COLORREF = rgb(139, 149, 168);
const TEXT_MUTE: COLORREF = rgb(102, 112, 133);
const ACCENT: COLORREF = rgb(79, 140, 255);
const TRACK_OFF: COLORREF = rgb(43, 51, 66);
const EDIT_BG: COLORREF = rgb(16, 19, 26);
const BTN_DARK: COLORREF = rgb(31, 38, 52);
const BTN_DARK_BORDER: COLORREF = rgb(48, 58, 78);
const OV_BG: COLORREF = rgb(22, 26, 35);

const ID_COMBO_LANG: usize = 101;
const ID_COMBO_HOTKEY: usize = 102;
const ID_TRAY_SHOW: usize = 2001;
const ID_TRAY_PASTE: usize = 2002;
const ID_TRAY_QUIT: usize = 2003;
const WM_TRAY: u32 = WM_APP + 1;
const TIMER_UI: usize = 1;

static ICO_BYTES: &[u8] = include_bytes!("../assets/icon.ico");
static OV_TEXT_HWND: AtomicIsize = AtomicIsize::new(0);
static OV_BRUSH: AtomicIsize = AtomicIsize::new(0);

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
    fn v(&self, x: impl Into<f64>) -> i32 {
        (x.into() * self.s as f64).round() as i32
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

struct Fonts {
    title: HFONT,
    small: HFONT,
    h3: HFONT,
    status: HFONT,
    edit: HFONT,
    btn: HFONT,
    overlay: HFONT,
}

struct UiCtx {
    state: Arc<Mutex<AppState>>,
    cmd_tx: Sender<EngineCmd>,
    layout: Layout,
    fonts: Fonts,
    hwnd: HWND,
    h_subtitle: HWND,
    h_status: HWND,
    h_combo_lang: HWND,
    h_combo_hotkey: HWND,
    h_edit: HWND,
    h_overlay: HWND,
    icon_small: HICON,
    br_bg: HBRUSH,
    br_card: HBRUSH,
    br_edit: HBRUSH,
    balloon_shown: bool,
    last_rev: u64,
    last_status: String,
    last_transcript: String,
    overlay_shown: bool,
    overlay_text: String,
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
    let mut best: Option<(i32, usize, usize)> = None; // (score, offset, bytes)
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

fn make_font(px: f32, weight: i32, s: f32) -> HFONT {
    let h = -((px * s).round() as i32);
    unsafe {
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
            w!("Segoe UI"),
        )
    }
}

unsafe fn fill_round_rect(hdc: HDC, r: RECT, radius: i32, fill: COLORREF, border: Option<COLORREF>) {
    let brush = CreateSolidBrush(fill);
    let pen = match border {
        Some(c) => CreatePen(PS_SOLID, 1, c),
        None => CreatePen(PS_SOLID, 1, fill),
    };
    let old_b = SelectObject(hdc, brush);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);
}

unsafe fn draw_text(hdc: HDC, text: &str, mut r: RECT, font: HFONT, color: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    if text.is_empty() {
        return;
    }
    let old = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    let mut w = wide_nz(text);
    DrawTextW(hdc, &mut w, &mut r, fmt);
    SelectObject(hdc, old);
}

unsafe fn draw_toggle(hdc: HDC, r: RECT, on: bool) {
    let radius = (r.bottom - r.top) / 2;
    let fill = if on { ACCENT } else { TRACK_OFF };
    fill_round_rect(hdc, r, radius, fill, None);
    let pad = ((r.bottom - r.top) as f32 * 0.13).round() as i32;
    let d = r.bottom - r.top - pad * 2;
    let cx = if on { r.right - pad - d } else { r.left + pad };
    let white = COLORREF(0x00FF_FFFF);
    let brush = CreateSolidBrush(white);
    let pen = CreatePen(PS_SOLID, 1, white);
    let old_b = SelectObject(hdc, brush);
    let old_p = SelectObject(hdc, pen);
    let _ = Ellipse(hdc, cx, r.top + pad, cx + d, r.top + pad + d);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);
}

unsafe fn draw_button(
    hdc: HDC,
    r: RECT,
    label: &str,
    font: HFONT,
    fill: COLORREF,
    border: Option<COLORREF>,
    color: COLORREF,
) {
    let radius = (r.bottom - r.top) / 2;
    fill_round_rect(hdc, r, radius, fill, border);
    draw_text(hdc, label, r, font, color, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
}

unsafe extern "system" fn overlay_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let brush = HBRUSH(OV_BRUSH.load(Ordering::Relaxed) as *mut c_void);
            if !brush.0.is_null() {
                FillRect(hdc, &rc, brush);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let brush = HBRUSH(OV_BRUSH.load(Ordering::Relaxed) as *mut c_void);
            let _ = SetTextColor(hdc, TEXT);
            let _ = SetBkColor(hdc, OV_BG);
            LRESULT(brush.0 as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn display_status(sn: &Snap) -> String {
    match &sn.phase {
        Phase::Starting => "در حال بررسی فایل‌های مدل…".to_string(),
        Phase::Downloading => "در حال دانلود مدل‌ها (فقط بار اول)…".to_string(),
        Phase::Loading => "در حال بارگذاری مدل در حافظه…".to_string(),
        Phase::Ready => {
            if sn.status_line.trim().is_empty() {
                ready_line(sn.hotkey)
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Recording => {
            if sn.status_line.trim().is_empty() {
                "در حال ضبط… کلید را رها کن".to_string()
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Transcribing => {
            if sn.status_line.trim().is_empty() {
                "در حال تبدیل صدا به متن…".to_string()
            } else {
                sn.status_line.clone()
            }
        }
        Phase::Error(e) => format!("خطا: {e}"),
    }
}

unsafe fn apply_transcript(ctx: &UiCtx, text: &str) {
    let ex = GetWindowLongPtrW(ctx.h_edit, GWL_EXSTYLE) as u32;
    let rtl = WS_EX_RTLREADING.0;
    let want = if has_persian(text) { ex | rtl } else { ex & !rtl };
    if want != ex {
        SetWindowLongPtrW(ctx.h_edit, GWL_EXSTYLE, want as isize);
    }
    let w = wide(text);
    let _ = SetWindowTextW(ctx.h_edit, PCWSTR(w.as_ptr()));
}

unsafe fn show_overlay(ctx: &UiCtx) {
    let l = ctx.layout;
    let ow = l.v(370);
    let oh = l.v(54);
    let mut work = RECT::default();
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some(&mut work as *mut RECT as *mut c_void),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    let x = work.left + ((work.right - work.left) - ow) / 2;
    let y = work.bottom - oh - l.v(84);
    let _ = SetWindowPos(ctx.h_overlay, HWND_TOPMOST, x, y, ow, oh, SWP_NOACTIVATE);
    let _ = ShowWindow(ctx.h_overlay, SW_SHOWNA);
}

unsafe fn set_combo_if_needed(h: HWND, sel: usize) {
    let cur = SendMessageW(h, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
    if cur != sel as isize {
        SendMessageW(h, CB_SETCURSEL, WPARAM(sel), LPARAM(0));
    }
}

fn tick(hwnd: HWND) {
    let _ = try_with_ui(|ctx| unsafe {
        let sn = snap(&ctx.state);

        // status text
        let status = display_status(&sn);
        if status != ctx.last_status {
            ctx.last_status = status.clone();
            let w = wide(&status);
            let _ = SetWindowTextW(ctx.h_status, PCWSTR(w.as_ptr()));
        }

        // transcript box
        if sn.last_text != ctx.last_transcript {
            ctx.last_transcript = sn.last_text.clone();
            apply_transcript(ctx, &sn.last_text);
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
                Some("● در حال ضبط… برای پایان کلید را رها کن".to_string())
            } else {
                None
            }
        } else if sn.phase == Phase::Transcribing {
            Some("… در حال تبدیل صدا به متن".to_string())
        } else {
            None
        };
        match desired {
            Some(t) => {
                if !ctx.overlay_shown {
                    show_overlay(ctx);
                    ctx.overlay_shown = true;
                    ctx.overlay_text.clear();
                }
                if t != ctx.overlay_text {
                    ctx.overlay_text = t.clone();
                    let hs = HWND(OV_TEXT_HWND.load(Ordering::Relaxed) as *mut c_void);
                    let w = wide(&t);
                    let _ = SetWindowTextW(hs, PCWSTR(w.as_ptr()));
                }
            }
            None => {
                if ctx.overlay_shown {
                    let _ = ShowWindow(ctx.h_overlay, SW_HIDE);
                    ctx.overlay_shown = false;
                }
            }
        }

        // combos mirror state
        set_combo_if_needed(ctx.h_combo_lang, sn.lang as usize);
        set_combo_if_needed(ctx.h_combo_hotkey, sn.hotkey as usize);

        // repaint custom-drawn parts when something changed
        if sn.rev != ctx.last_rev {
            ctx.last_rev = sn.rev;
            let _ = InvalidateRect(hwnd, None, false);
        }
    });
}

fn paint(hwnd: HWND) {
    let painted = try_with_ui(|ctx| unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (cw, ch) = (rc.right, rc.bottom);
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, cw, ch);
        let old_bmp = SelectObject(mem, bmp);
        let bg_brush = CreateSolidBrush(BG);
        FillRect(mem, &rc, bg_brush);
        let _ = DeleteObject(bg_brush);

        let sn = snap(&ctx.state);
        let l = ctx.layout;
        let f = &ctx.fonts;

        // header accent dot
        {
            let b = CreateSolidBrush(ACCENT);
            let p = CreatePen(PS_SOLID, 1, ACCENT);
            let ob = SelectObject(mem, b);
            let op = SelectObject(mem, p);
            let _ = Ellipse(mem, l.v(24), l.v(24), l.v(42), l.v(42));
            SelectObject(mem, ob);
            SelectObject(mem, op);
            let _ = DeleteObject(b);
            let _ = DeleteObject(p);
        }
        draw_text(mem, "Nava", l.rect(50, 16, 240, 54), f.title, TEXT, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "Persian · English · offline", l.rect(150, 26, 300, 50), f.h3, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "v1.0", l.rect(390, 20, 456, 48), f.small, TEXT_MUTE, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);

        // cards
        fill_round_rect(mem, l.rect(16, 88, 464, 224), l.v(12), CARD, Some(CARD_BORDER));
        fill_round_rect(mem, l.rect(16, 236, 464, 388), l.v(12), CARD, Some(CARD_BORDER));
        fill_round_rect(mem, l.rect(16, 400, 464, 540), l.v(12), CARD, Some(CARD_BORDER));

        // Latin captions / labels
        draw_text(mem, "STATUS", l.rect(32, 98, 200, 112), f.small, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "Language", l.rect(32, 252, 140, 272), f.h3, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "Hotkey", l.rect(32, 296, 140, 316), f.h3, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "Auto-paste (Ctrl+V) after transcription", l.rect(32, 342, 392, 362), f.h3, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        draw_text(mem, "LAST TRANSCRIPT", l.rect(32, 412, 300, 426), f.small, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        draw_text(mem, "Closing this window keeps Nava in the tray  ·  Quit from the tray icon", l.rect(16, 602, 464, 624), f.small, TEXT_MUTE, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);

        // progress
        if matches!(sn.phase, Phase::Downloading) {
            let detail = format!("{}   {}", sn.dl_file, sn.dl_detail);
            draw_text(mem, &detail, l.rect(32, 170, 448, 186), f.small, TEXT_DIM, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            let bar = l.rect(32, 190, 448, 200);
            fill_round_rect(mem, bar, l.v(5), TRACK_OFF, None);
            let fw = ((bar.right - bar.left) as f32 * sn.dl_frac.clamp(0.0, 1.0)) as i32;
            if fw > 2 {
                let fillr = RECT {
                    left: bar.left,
                    top: bar.top,
                    right: bar.left + fw.max(l.v(8)),
                    bottom: bar.bottom,
                };
                fill_round_rect(mem, fillr, l.v(5), ACCENT, None);
            }
        } else if matches!(sn.phase, Phase::Starting | Phase::Loading) {
            let bar = l.rect(32, 190, 448, 200);
            fill_round_rect(mem, bar, l.v(5), TRACK_OFF, None);
            let fw = ((bar.right - bar.left) as f32 * 0.35) as i32;
            let fillr = RECT {
                left: bar.left,
                top: bar.top,
                right: bar.left + fw,
                bottom: bar.bottom,
            };
            fill_round_rect(mem, fillr, l.v(5), ACCENT, None);
        }

        // toggle + buttons
        draw_toggle(mem, l.rect(400, 340, 448, 364), sn.auto_paste);
        draw_button(mem, l.rect(368, 408, 448, 432), "Copy", f.btn, BTN_DARK, Some(BTN_DARK_BORDER), TEXT);
        draw_button(mem, l.rect(16, 552, 236, 592), "Paste again  ·  Ctrl+Shift+V", f.btn, ACCENT, None, COLORREF(0x00FF_FFFF));
        draw_button(mem, l.rect(244, 552, 464, 592), "Copy last text", f.btn, BTN_DARK, Some(BTN_DARK_BORDER), TEXT);

        let _ = BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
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

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(hmenu) = CreatePopupMenu() else {
        return;
    };
    let s_show = wide("باز کردن پنجره Nava");
    let s_paste = wide("پیست دوباره متن آخر (Ctrl+Shift+V)");
    let s_quit = wide("خروج");
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_SHOW, PCWSTR(s_show.as_ptr()));
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_PASTE, PCWSTR(s_paste.as_ptr()));
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_QUIT, PCWSTR(s_quit.as_ptr()));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(hmenu, TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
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
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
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
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ctx.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = ctx.icon_small;
    let tip = "Nava — نوا (نگه دار و بگو)";
    for (i, c) in tip.encode_utf16().take(127).enumerate() {
        nid.szTip[i] = c;
    }
    Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
}

unsafe fn hide_to_tray() {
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
                "نوا در سینی سیستم می‌ماند. برای خروج، روی آیکون سینی کلیک راست کن.",
            );
        });
    }
}

fn quit_app() {
    let _ = try_with_ui(|ctx| unsafe {
        let _ = ctx.cmd_tx.send(EngineCmd::Quit);
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctx.hwnd;
        nid.uID = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = DestroyWindow(ctx.h_overlay);
        let _ = DestroyWindow(ctx.hwnd);
    });
}

unsafe fn on_command(wparam: WPARAM) {
    let id = (wparam.0 & 0xFFFF) as usize;
    let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
    match id {
        ID_COMBO_LANG if code == CBN_SELCHANGE => {
            let _ = try_with_ui(|ctx| {
                let sel = SendMessageW(ctx.h_combo_lang, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                let choice = match sel {
                    1 => LangChoice::En,
                    2 => LangChoice::Auto,
                    _ => LangChoice::Fa,
                };
                let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
                st.lang = choice;
                st.status_line = match choice {
                    LangChoice::Fa => "زبان: فارسی",
                    LangChoice::En => "زبان: English",
                    LangChoice::Auto => "زبان: تشخیص خودکار (فارسی / انگلیسی)",
                }
                .to_string();
                save_settings(&st);
                st.bump();
            });
        }
        ID_COMBO_HOTKEY if code == CBN_SELCHANGE => {
            let _ = try_with_ui(|ctx| {
                let sel = SendMessageW(ctx.h_combo_hotkey, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                let choice = match sel {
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
            });
        }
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

unsafe fn on_click(lparam: LPARAM) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let _ = try_with_ui(|ctx| {
        let l = ctx.layout;
        if l.contains(l.rect(400, 340, 448, 364), x, y) {
            let mut st = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
            st.auto_paste = !st.auto_paste;
            st.status_line = if st.auto_paste {
                "پیست خودکار روشن شد ✓".into()
            } else {
                "پیست خودکار خاموش شد — متن فقط در کلیپ‌بورد کپی می‌شود".into()
            };
            save_settings(&st);
            st.bump();
        } else if l.contains(l.rect(368, 408, 448, 432), x, y) {
            let _ = ctx.cmd_tx.send(EngineCmd::CopyLast);
        } else if l.contains(l.rect(16, 552, 236, 592), x, y) {
            let _ = ctx.cmd_tx.send(EngineCmd::Repaste);
        } else if l.contains(l.rect(244, 552, 464, 592), x, y) {
            let _ = ctx.cmd_tx.send(EngineCmd::CopyLast);
        }
    });
}

unsafe fn on_tray(lparam: LPARAM) {
    let ev = (lparam.0 & 0xFFFF) as u32;
    let Some(hwnd) = try_with_ui(|ctx| ctx.hwnd) else {
        return;
    };
    if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
        // Not inside with_ui: TrackPopupMenu runs a modal message loop that can dispatch
        // our WM_TIMER / WM_PAINT back into this window.
        show_tray_menu(hwnd);
    } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
        show_main(hwnd);
    }
}

unsafe fn on_ctlcolor(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = HDC(wparam.0 as *mut c_void);
    let ctrl = lparam.0;
    try_with_ui(|ctx| {
        let (bg, fg, brush): (COLORREF, COLORREF, HBRUSH) = if ctrl == ctx.h_edit.0 as isize {
            (EDIT_BG, TEXT, ctx.br_edit)
        } else if ctrl == ctx.h_status.0 as isize {
            (CARD, TEXT, ctx.br_card)
        } else if ctrl == ctx.h_subtitle.0 as isize {
            (BG, TEXT_DIM, ctx.br_bg)
        } else {
            (CARD, TEXT, ctx.br_card)
        };
        let _ = SetTextColor(hdc, fg);
        let _ = SetBkColor(hdc, bg);
        LRESULT(brush.0 as isize)
    })
    .unwrap_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam))
}

unsafe extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            tick(hwnd);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => on_ctlcolor(hwnd, msg, wparam, lparam),
        WM_COMMAND => {
            on_command(wparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            on_click(lparam);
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

unsafe fn set_font(h: HWND, f: HFONT) {
    SendMessageW(h, WM_SETFONT, WPARAM(f.0 as usize), LPARAM(1));
}

pub fn run(state: Arc<Mutex<AppState>>, cmd_tx: Sender<EngineCmd>) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dpi_sys = GetDpiForSystem().max(96);
        let s = dpi_sys as f32 / 96.0;
        let layout = Layout::new(s);

        let Ok(hmod) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let hinstance = HINSTANCE(hmod.0);

        let icon_big = load_ico(128).or_else(|| load_ico(64)).or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default();
        let icon_small = load_ico(32).or_else(|| load_ico(16)).or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

        // fonts
        let fonts = Fonts {
            title: make_font(27.0, FW_SEMIBOLD.0 as i32, s),
            small: make_font(11.5, FW_NORMAL.0 as i32, s),
            h3: make_font(13.0, FW_NORMAL.0 as i32, s),
            status: make_font(14.5, FW_NORMAL.0 as i32, s),
            edit: make_font(14.0, FW_NORMAL.0 as i32, s),
            btn: make_font(13.5, FW_SEMIBOLD.0 as i32, s),
            overlay: make_font(14.5, FW_SEMIBOLD.0 as i32, s),
        };

        // register main window class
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

        // register overlay class
        let ov_brush = CreateSolidBrush(OV_BG);
        OV_BRUSH.store(ov_brush.0 as isize, Ordering::Relaxed);
        let cls_ov = wide("NavaOverlay");
        let wc_ov = WNDCLASSW {
            style: WNDCLASS_STYLES(0x0001 | 0x0002),
            lpfnWndProc: Some(overlay_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_small,
            hCursor: cursor,
            hbrBackground: ov_brush,
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(cls_ov.as_ptr()),
        };
        let _ = RegisterClassW(&wc_ov);

        // main window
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

        // overlay
        let h_overlay = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
            PCWSTR(cls_ov.as_ptr()),
            PCWSTR(wname.as_ptr()),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            layout.v(370),
            layout.v(54),
            None,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        let _ = DwmSetWindowAttribute(h_overlay, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const i32 as *const c_void, 4);
        let w_ov = wide("…");
        let h_ov_text = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR(w_ov.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | SS_CENTER.0 | SS_NOPREFIX.0),
            layout.v(8),
            0,
            layout.v(354),
            layout.v(54),
            h_overlay,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        OV_TEXT_HWND.store(h_ov_text.0 as isize, Ordering::Relaxed);
        set_font(h_ov_text, fonts.overlay);

        // children: subtitle, status, combos, transcript edit
        let w_sub = wide("نگه دار، بگو، رها کن؛ متن خودکار داخل همان کادر پیست می‌شود.");
        let h_subtitle = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_RTLREADING.0),
            w!("STATIC"),
            PCWSTR(w_sub.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | SS_LEFT.0 | SS_NOPREFIX.0),
            layout.v(24),
            layout.v(56),
            layout.v(432),
            layout.v(24),
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_subtitle, fonts.h3);

        let w_stat = wide("آماده‌سازی…");
        let h_status = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_RTLREADING.0),
            w!("STATIC"),
            PCWSTR(w_stat.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | SS_LEFT.0 | SS_NOPREFIX.0),
            layout.v(32),
            layout.v(114),
            layout.v(416),
            layout.v(54),
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_status, fonts.status);

        let h_combo_lang = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("COMBOBOX"),
            PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_VSCROLL.0 | (CBS_DROPDOWNLIST as u32)),
            layout.v(146),
            layout.v(246),
            layout.v(302),
            layout.v(240),
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        for item in ["فارسی (پیش‌فرض)", "English", "تشخیص خودکار (فارسی / انگلیسی)"] {
            let wi = wide(item);
            SendMessageW(h_combo_lang, CB_ADDSTRING, WPARAM(0), LPARAM(wi.as_ptr() as isize));
        }
        set_font(h_combo_lang, fonts.h3);

        let h_combo_hotkey = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("COMBOBOX"),
            PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_VSCROLL.0 | (CBS_DROPDOWNLIST as u32)),
            layout.v(146),
            layout.v(290),
            layout.v(302),
            layout.v(240),
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        for item in ["Alt چپ (پیش‌فرض)", "Alt راست", "Ctrl + Space", "F8"] {
            let wi = wide(item);
            SendMessageW(h_combo_hotkey, CB_ADDSTRING, WPARAM(0), LPARAM(wi.as_ptr() as isize));
        }
        set_font(h_combo_hotkey, fonts.h3);

        let w_empty = wide("");
        let h_edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(w_empty.as_ptr()),
            WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_VSCROLL.0
                    | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32,
            ),
            layout.v(28),
            layout.v(438),
            layout.v(424),
            layout.v(90),
            hwnd,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();
        set_font(h_edit, fonts.edit);

        let br_bg = CreateSolidBrush(BG);
        let br_card = CreateSolidBrush(CARD);
        let br_edit = CreateSolidBrush(EDIT_BG);

        let ctx = UiCtx {
            state,
            cmd_tx,
            layout,
            fonts,
            hwnd,
            h_subtitle,
            h_status,
            h_combo_lang,
            h_combo_hotkey,
            h_edit,
            h_overlay,
            icon_small,
            br_bg,
            br_card,
            br_edit,
            balloon_shown: false,
            last_rev: u64::MAX,
            last_status: String::new(),
            last_transcript: String::new(),
            overlay_shown: false,
            overlay_text: String::new(),
        };
        UI.with(|u| *u.borrow_mut() = Some(ctx));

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
