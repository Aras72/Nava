//! Global low-level keyboard hook (WH_KEYBOARD_LL): hold-to-talk dictation, the separate
//! hold-to-translate hotkey, and Ctrl+Shift+V re-paste.
//!
//! Safety for Left Alt:
//! - Alt is never swallowed, so Alt+Tab, Alt+F4, Alt+Shift (language switch), AltGr, etc. still reach Windows.
//! - Recording starts when the hotkey goes down and is CANCELLED the moment any other non-modifier key is
//!   pressed while it is down. Only a clean press-and-release of the hotkey alone transcribes.
//! - Injected events (our own SendInput Ctrl+V) carry LLKHF_INJECTED and are always passed through, so there is
//!   no feedback loop.
//!
//! Translate hotkey (default Left Ctrl + Left Alt): the chord works in either order (Ctrl first then Alt, or
//! Alt first then Ctrl). If Left Alt alone was already held as the dictation hotkey, pressing Left Ctrl cancels
//! that dictation take and switches the same hold cleanly into translate mode. Releasing either key stops the
//! translate take; a Ctrl+C style shortcut followed by Alt never triggers translate for that hold.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookEvent {
    Start,
    Stop,
    StartTranslate,
    StopTranslate,
    Cancel,
    Repaste,
}

/// Dictation hotkey: 0 = Left Alt, 1 = Right Alt, 2 = Ctrl+Space, 3 = F8
static MODE: AtomicU32 = AtomicU32::new(0);
/// Translate hotkey: 0 = Left Ctrl + Left Alt, 1 = Left Ctrl + Left Shift, 2 = F9, 3 = Off
static TR_MODE: AtomicU32 = AtomicU32::new(0);
static HOOK_OK: AtomicBool = AtomicBool::new(false);

struct Inner {
    /// any Ctrl held (used for Ctrl+Space, AltGr and Ctrl+Shift+V)
    ctrl: bool,
    /// any Shift held
    shift: bool,
    /// Left Ctrl (or generic VK_CONTROL) held
    lctrl: bool,
    /// Left Shift held
    lshift: bool,
    /// Left Alt held
    lalt: bool,
    /// dictation hotkey is currently held (recording)
    active: bool,
    /// another key was pressed while the dictation hotkey was held -> cancelled
    other: bool,
    /// translate hotkey is currently held (recording)
    active_translate: bool,
    /// another key was pressed while the translate hotkey was held -> cancelled
    tr_other: bool,
    /// a non-modifier key went down while a translate-chord modifier was held:
    /// this hold of the modifier is not a clean chord (e.g. Ctrl+C, then Alt).
    chord_dirty: bool,
    /// V is held down as part of a re-paste chord (ignore key repeat)
    v_down: bool,
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    ctrl: false,
    shift: false,
    lctrl: false,
    lshift: false,
    lalt: false,
    active: false,
    other: false,
    active_translate: false,
    tr_other: false,
    chord_dirty: false,
    v_down: false,
});
static TX: Mutex<Option<Sender<HookEvent>>> = Mutex::new(None);

pub fn set_mode(mode: u32) {
    let prev = MODE.swap(mode, Ordering::Relaxed);
    if prev != mode {
        // a recording in progress on the old hotkey must not hang: cancel it
        if let Ok(mut s) = INNER.lock() {
            if s.active {
                s.active = false;
                s.other = false;
                send(HookEvent::Cancel);
            }
        }
    }
}

pub fn set_translate_mode(mode: u32) {
    let prev = TR_MODE.swap(mode, Ordering::Relaxed);
    if prev != mode {
        // a translate take in progress on the old hotkey must not hang: cancel it
        if let Ok(mut s) = INNER.lock() {
            if s.active_translate {
                s.active_translate = false;
                s.tr_other = false;
                send(HookEvent::Cancel);
            }
            s.chord_dirty = false;
        }
    }
}

#[allow(dead_code)]
pub fn hook_ok() -> bool {
    HOOK_OK.load(Ordering::Relaxed)
}

fn send(ev: HookEvent) {
    if let Ok(g) = TX.lock() {
        if let Some(tx) = g.as_ref() {
            let _ = tx.send(ev);
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_KEYDOWN || msg == WM_KEYUP || msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
                let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let vk = kb.vkCode as u16;
                if process_key(vk, down) {
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

fn is_ctrl(v: u16) -> bool {
    v == VK_CONTROL.0 || v == VK_LCONTROL.0 || v == VK_RCONTROL.0
}
fn is_shift(v: u16) -> bool {
    v == VK_SHIFT.0 || v == VK_LSHIFT.0 || v == VK_RSHIFT.0
}
fn is_alt(v: u16) -> bool {
    v == VK_MENU.0 || v == VK_LMENU.0 || v == VK_RMENU.0
}

/// Returns true when the key event must be swallowed (not delivered to the focused application).
fn process_key(vk: u16, down: bool) -> bool {
    let mode = MODE.load(Ordering::Relaxed);
    let tr_mode = TR_MODE.load(Ordering::Relaxed);
    let mut s = match INNER.lock() {
        Ok(g) => g,
        Err(_) => return false,
    };

    // --- Ctrl+Shift+V : re-paste the last transcript (always active) ---
    if vk == VK_V.0 {
        if down {
            if s.ctrl && s.shift {
                if !s.v_down {
                    s.v_down = true;
                    send(HookEvent::Repaste);
                }
                return true; // swallow so the app does not paste twice
            }
        } else {
            s.v_down = false;
        }
    }

    let is_lctrl = vk == VK_LCONTROL.0 || vk == VK_CONTROL.0;
    let is_lshift = vk == VK_LSHIFT.0;
    let is_lalt = vk == VK_LMENU.0;
    let is_ctrl_any = is_ctrl(vk);
    let is_shift_any = is_shift(vk);
    let is_alt_any = is_alt(vk);
    let is_modifier = is_ctrl_any || is_shift_any || is_alt_any;

    // Modifier state BEFORE this event (used to detect the second half of a chord).
    let lctrl_held = s.lctrl;
    let lshift_held = s.lshift;
    let lalt_held = s.lalt;

    // True when this event started or stopped a translate take.
    let mut chord_triggered = false;
    // True when the key is a configured hotkey itself: it must not count as "another key".
    let mut hotkey_consumed = false;
    let mut swallow = false;

    // --- Translate hotkey ---
    match tr_mode {
        0 | 1 => {
            // Left Ctrl + Left Alt (0) or Left Ctrl + Left Shift (1): order-independent chord.
            let chord_ctl = is_lctrl;
            let chord_aux = if tr_mode == 0 { is_lalt } else { is_lshift };
            if chord_ctl || chord_aux {
                if down {
                    let partner = if chord_ctl {
                        if tr_mode == 0 {
                            lalt_held
                        } else {
                            lshift_held
                        }
                    } else {
                        lctrl_held
                    };
                    if partner && !s.active_translate && !s.chord_dirty {
                        // Left Alt pressed first may already have started a dictation take:
                        // cancel it so the same hold turns cleanly into translate mode.
                        if s.active && !s.other {
                            s.other = true;
                            send(HookEvent::Cancel);
                        }
                        s.active_translate = true;
                        s.tr_other = false;
                        send(HookEvent::StartTranslate);
                        chord_triggered = true;
                    }
                } else if s.active_translate {
                    s.active_translate = false;
                    if !s.tr_other {
                        send(HookEvent::StopTranslate);
                    }
                    chord_triggered = true;
                }
            }
        }
        2 => {
            // F9: standalone translate key, swallowed while it is the configured hotkey.
            if vk == VK_F9.0 {
                hotkey_consumed = true;
                if down {
                    if !s.active_translate {
                        if s.active && !s.other {
                            s.other = true;
                            send(HookEvent::Cancel);
                        }
                        s.active_translate = true;
                        s.tr_other = false;
                        send(HookEvent::StartTranslate);
                    }
                    swallow = true;
                } else if s.active_translate {
                    s.active_translate = false;
                    if !s.tr_other {
                        send(HookEvent::StopTranslate);
                    }
                    swallow = true;
                }
            }
        }
        _ => {} // Off: no translate hotkey
    }

    // --- hold-to-talk (offline dictation) hotkeys ---
    match mode {
        0 | 1 => {
            // Left Alt / Right Alt: pass through, start on down, stop on clean up, cancel on any other key.
            let hk = if mode == 0 { VK_LMENU.0 } else { VK_RMENU.0 };
            if vk == hk {
                hotkey_consumed = true;
                if down {
                    if !s.active && !s.active_translate && !chord_triggered {
                        // Right Alt is AltGr when Ctrl (or Shift) is already held: never start there.
                        if mode == 1 && (s.ctrl || s.shift) {
                            // treat as a combo; do nothing
                        } else if mode == 0 && tr_mode == 0 && lctrl_held {
                            // Left Ctrl + Left Alt belongs to the translate hotkey, never dictation.
                        } else {
                            s.active = true;
                            s.other = false;
                            send(HookEvent::Start);
                        }
                    }
                } else if s.active {
                    s.active = false;
                    if !s.other {
                        send(HookEvent::Stop);
                    }
                }
            }
        }
        2 => {
            // Ctrl + Space: chord handled here and swallowed so the app does not see it.
            if vk == VK_SPACE.0 {
                if down {
                    if s.active {
                        swallow = true; // auto-repeat
                        hotkey_consumed = true;
                    } else if s.ctrl && !s.active_translate && !chord_triggered {
                        s.active = true;
                        s.other = false;
                        send(HookEvent::Start);
                        swallow = true;
                        hotkey_consumed = true;
                    }
                } else if s.active {
                    s.active = false;
                    if !s.other {
                        send(HookEvent::Stop);
                    }
                    swallow = true;
                    hotkey_consumed = true;
                }
            }
        }
        3 => {
            // F8: swallowed while it is the configured hotkey.
            if vk == VK_F8.0 {
                if down {
                    if !s.active && !s.active_translate && !chord_triggered {
                        s.active = true;
                        s.other = false;
                        send(HookEvent::Start);
                        swallow = true;
                        hotkey_consumed = true;
                    } else if s.active {
                        swallow = true; // auto-repeat of the active dictation hotkey
                        hotkey_consumed = true;
                    }
                } else if s.active {
                    s.active = false;
                    if !s.other {
                        send(HookEvent::Stop);
                    }
                    swallow = true;
                    hotkey_consumed = true;
                }
            }
        }
        _ => {}
    }

    if !hotkey_consumed {
        // Any other (non-modifier) key going down while a hotkey is held cancels that take.
        if down && s.active && !s.other && !is_modifier {
            s.other = true;
            send(HookEvent::Cancel);
        }
        if down && s.active_translate && !s.tr_other && !is_modifier {
            s.tr_other = true;
            send(HookEvent::Cancel);
        }
        // A non-modifier key pressed while part of the translate chord is held means this hold
        // is a regular shortcut (e.g. Ctrl+C), not a translate chord: mark it until all chord
        // keys are released.
        if down && !is_modifier && !s.active_translate {
            let chord_held = match tr_mode {
                0 => lctrl_held || lalt_held || is_lctrl || is_lalt,
                1 => lctrl_held || lshift_held || is_lctrl || is_lshift,
                _ => false,
            };
            if chord_held {
                s.chord_dirty = true;
            }
        }
    }

    if is_ctrl_any {
        s.ctrl = down;
    }
    if is_shift_any {
        s.shift = down;
    }
    if is_lctrl {
        s.lctrl = down;
    }
    if is_lshift {
        s.lshift = down;
    }
    if is_lalt {
        s.lalt = down;
    }

    // Re-arm the chord once every chord modifier has been released.
    let chord_still_held = match tr_mode {
        0 => s.lctrl || s.lalt,
        1 => s.lctrl || s.lshift,
        _ => false,
    };
    if !chord_still_held {
        s.chord_dirty = false;
    }

    swallow
}

/// Window class of fullscreen Remote Desktop Connection (mstsc.exe).
const TSC_SHELL_CLASS: &str = "TscShellContainerClass";

unsafe fn is_tsc_shell_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut buf = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut buf);
    if n <= 0 {
        return false;
    }
    let want: Vec<u16> = TSC_SHELL_CLASS.encode_utf16().collect();
    &buf[..n as usize] == want.as_slice()
}

/// Re-read the physical modifier state so no Ctrl/Shift/Alt gets stuck across focus switches.
unsafe fn resync_modifiers() {
    if let Ok(mut s) = INNER.lock() {
        if !s.active && !s.active_translate {
            s.ctrl = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0;
            s.shift = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
            s.lctrl = GetAsyncKeyState(VK_LCONTROL.0 as i32) < 0;
            s.lshift = GetAsyncKeyState(VK_LSHIFT.0 as i32) < 0;
            s.lalt = GetAsyncKeyState(VK_LMENU.0 as i32) < 0;
            s.chord_dirty = false;
        }
    }
}

pub fn spawn_hook_thread(tx: Sender<HookEvent>) {
    if let Ok(mut g) = TX.lock() {
        *g = Some(tx);
    }
    thread::spawn(move || unsafe {
        let hmod = match GetModuleHandleW(PCWSTR::null()) {
            Ok(h) => h,
            Err(_) => return,
        };
        let mut hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0) {
            Ok(h) => h,
            Err(_) => {
                HOOK_OK.store(false, Ordering::Relaxed);
                return;
            }
        };
        HOOK_OK.store(true, Ordering::Relaxed);

        // Fullscreen mstsc.exe installs its own WH_KEYBOARD_LL hook after ours and steals
        // Alt / Ctrl+Space / F8 / Ctrl+Shift+V / the translate chord. A thread timer re-installs
        // ours on top while Remote Desktop is foreground (never during an active recording).
        let _ = SetTimer(HWND(std::ptr::null_mut()), 0, 1500, None);
        let mut last_fg = HWND::default();
        let mut last_rehook: Option<Instant> = None;

        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                break;
            }
            if msg.message == WM_TIMER {
                let fg = GetForegroundWindow();
                let fg_changed = fg != last_fg;
                last_fg = fg;

                if fg_changed {
                    resync_modifiers();
                }

                let active = INNER
                    .lock()
                    .map(|s| s.active || s.active_translate)
                    .unwrap_or(false);
                if !active && is_tsc_shell_window(fg) {
                    let now = Instant::now();
                    let due = last_rehook
                        .map_or(true, |at| now.saturating_duration_since(at) >= Duration::from_secs(3));
                    if fg_changed || due {
                        let _ = UnhookWindowsHookEx(hook);
                        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0) {
                            Ok(h) => {
                                hook = h;
                                HOOK_OK.store(true, Ordering::Relaxed);
                                last_rehook = Some(now);
                            }
                            Err(_) => {
                                HOOK_OK.store(false, Ordering::Relaxed);
                            }
                        }
                        resync_modifiers();
                    }
                }
            }
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    });
}
