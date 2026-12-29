//! Clipboard and synthesized keystrokes (SendInput).

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_V,
};

use crate::util::wide;

/// Put UTF-8 text on the Windows clipboard as CF_UNICODETEXT (with retries if another app owns it).
pub fn set_clipboard_text(text: &str) -> bool {
    let w = wide(text);
    let bytes = w.len() * std::mem::size_of::<u16>();
    unsafe {
        for attempt in 0..15 {
            if OpenClipboard(None).is_ok() {
                let mut ok = false;
                if EmptyClipboard().is_ok() {
                    if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                        let p = GlobalLock(h) as *mut u16;
                        if !p.is_null() {
                            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                            let _ = GlobalUnlock(h);
                            if SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0)).is_ok() {
                                ok = true;
                            }
                        }
                    }
                }
                let _ = CloseClipboard();
                if ok {
                    return true;
                }
            }
            if attempt < 14 {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    false
}

fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(keys: &[INPUT]) -> bool {
    unsafe { SendInput(keys, std::mem::size_of::<INPUT>() as i32) as usize == keys.len() }
}

/// Send Ctrl+V via SendInput. The injected events carry LLKHF_INJECTED so our keyboard hook passes them through.
pub fn send_paste() -> bool {
    if !send(&[key_input(VK_CONTROL, false)]) {
        return false;
    }
    std::thread::sleep(Duration::from_millis(12));
    let ok = send(&[key_input(VK_V, false), key_input(VK_V, true)]);
    std::thread::sleep(Duration::from_millis(12));
    let _ = send(&[key_input(VK_CONTROL, true)]);
    ok
}

/// Force our window to the foreground only when needed for clipboard ownership (not used for paste).
#[allow(dead_code)]
pub fn dummy_owner() -> HWND {
    HWND(std::ptr::null_mut())
}
