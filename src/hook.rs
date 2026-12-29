//! Global low-level keyboard hook (WH_KEYBOARD_LL) implementing hold-to-talk and Ctrl+Shift+V re-paste.
//!
//! Safety for Left Alt:
//! - Alt is never swallowed, so Alt+Tab, Alt+F4, Alt+Shift (language switch), AltGr, etc. still reach Windows.
//! - Recording starts when the hotkey goes down and is CANCELLED the moment any other key is pressed while it is
//!   down. Only a clean press-and-release of the hotkey alone transcribes.
//! - Injected events (our own SendInput Ctrl+V) carry LLKHF_INJECTED and are always passed through, so there is
//!   no feedback loop.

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
    Cancel,
    Repaste,
}

/// 0 = Left Alt, 1 = Right Alt, 2 = Ctrl+Space, 3 = F8
static MODE: AtomicU32 = AtomicU32::new(0);
static HOOK_OK: AtomicBool = AtomicBool::new(false);

struct Inner {
    ctrl: bool,
    shift: bool,
    /// hotkey is currently held (recording)
    active: bool,
    /// another key was pressed while the hotkey was held -> cancelled
    other: bool,
    /// V is held down as part of a re-paste chord (ignore key repeat)
    v_down: bool,
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    ctrl: false,
    shift: false,
    active: false,
    other: false,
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

/// Returns true when the key event must be swallowed (not delivered to the focused application).
fn process_key(vk: u16, down: bool) -> bool {
    let mode = MODE.load(Ordering::Relaxed);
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

    // --- hold-to-talk hotkeys ---
    match mode {
        0 | 1 => {
            // Left Alt / Right Alt: pass through, start on down, stop on clean up, cancel on any other key.
            let hk = if mode == 0 { VK_LMENU.0 } else { VK_RMENU.0 };
            if vk == hk {
                if down {
                    if !s.active {
                        // Right Alt is AltGr when Ctrl (or Shift) is already held: never start there.
                        if mode == 1 && (s.ctrl || s.shift) {
                            // treat as a combo; do nothing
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
                return false;
            }
        }
        2 => {
            // Ctrl + Space: chord handled here and swallowed so the app does not see it.
            if vk == VK_SPACE.0 {
                if down {
                    if s.active {
                        return true; // auto-repeat
                    }
                    if s.ctrl {
                        s.active = true;
                        s.other = false;
                        send(HookEvent::Start);
                        return true;
                    }
                    return false;
                }
                if s.active {
                    s.active = false;
                    if !s.other {
                        send(HookEvent::Stop);
                    }
                    return true;
                }
                return false;
            }
        }
        3 => {
            // F8: swallowed while it is the configured hotkey.
            if vk == VK_F8.0 {
                if down {
                    if !s.active {
                        s.active = true;
                        s.other = false;
                        send(HookEvent::Start);
                    }
                    return true;
                }
                if s.active {
                    s.active = false;
                    if !s.other {
                        send(HookEvent::Stop);
                    }
                    return true;
                }
                return false;
            }
        }
        _ => {}
    }

    // Any other (non-modifier) key going down while the hotkey is held cancels the take.
    if down && s.active && !s.other && !is_ctrl(vk) && !is_shift(vk) {
        s.other = true;
        send(HookEvent::Cancel);
    }

    if is_ctrl(vk) {
        s.ctrl = down;
    }
    if is_shift(vk) {
        s.shift = down;
    }
    false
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

/// Re-read the physical modifier state so no Ctrl/Shift gets stuck across focus switches.
unsafe fn resync_modifiers() {
    if let Ok(mut s) = INNER.lock() {
        if !s.active {
            s.ctrl = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0;
            s.shift = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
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
        // Alt / Ctrl+Space / F8 / Ctrl+Shift+V. A thread timer re-installs ours on top while
        // Remote Desktop is foreground (never during an active recording).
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

                let active = INNER.lock().map(|s| s.active).unwrap_or(false);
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
