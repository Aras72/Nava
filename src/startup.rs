//! "Start with Windows" — per-user autostart through the standard Windows Run key.
//!
//! Writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `Nava` as
//! `"<full path to Nava.exe>" --minimized`. This is the normal per-user convention:
//! no administrator rights, no scheduled task, visible and removable from
//! Task Manager → Startup apps.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Nava";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Full path of the currently running Nava.exe.
fn current_exe_string() -> Option<String> {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Command line stored in the Run key: `"C:\path\Nava.exe" --minimized`.
fn startup_command(exe: &str) -> String {
    format!("\"{}\" --minimized", exe)
}

/// Extract the executable path from a Run-key command line.
fn command_exe(cmd: &str) -> &str {
    let t = cmd.trim();
    if let Some(rest) = t.strip_prefix('"') {
        match rest.find('"') {
            Some(i) => &rest[..i],
            None => rest,
        }
    } else if let Some(i) = t.find(" --") {
        t[..i].trim()
    } else {
        t
    }
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

unsafe fn open_run_key(sam: REG_SAM_FLAGS) -> Option<HKEY> {
    let sub = to_wide(RUN_KEY);
    let mut hkey = HKEY::default();
    let rc = RegOpenKeyExW(
        HKEY_CURRENT_USER,
        PCWSTR(sub.as_ptr()),
        0,
        sam,
        &mut hkey,
    );
    if rc == ERROR_SUCCESS {
        Some(hkey)
    } else {
        None
    }
}

/// The raw command line currently stored in the Run key, if any.
pub fn registered_command() -> Option<String> {
    unsafe {
        let hkey = open_run_key(KEY_QUERY_VALUE)?;
        let value = to_wide(VALUE_NAME);
        let mut ty = REG_VALUE_TYPE::default();
        let mut size: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            PCWSTR(value.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if rc != ERROR_SUCCESS || size == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let mut got = size;
        let rc = RegQueryValueExW(
            hkey,
            PCWSTR(value.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut got),
        );
        let _ = RegCloseKey(hkey);
        if rc != ERROR_SUCCESS {
            return None;
        }
        let wchars: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = wchars.iter().position(|&c| c == 0).unwrap_or(wchars.len());
        let s = String::from_utf16_lossy(&wchars[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

/// True when the Run key holds `Nava` pointing at *this* Nava.exe.
///
/// The registry is the source of truth (not a settings file): if the entry was removed from
/// Task Manager → Startup apps it reads false, and if Nava.exe was moved the stale entry no
/// longer starts this copy so it also reads false — one click re-registers the new path.
pub fn is_enabled() -> bool {
    match registered_command() {
        Some(cmd) => match current_exe_string() {
            Some(exe) => same_path(command_exe(&cmd), &exe),
            None => true,
        },
        None => false,
    }
}

fn report(rc: WIN32_ERROR, what: &str) -> Result<(), String> {
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("{what} (error {})", rc.0))
    }
}

/// Turn "Start with Windows" on: write the Run value for the current executable.
pub fn enable() -> Result<(), String> {
    let exe = current_exe_string().ok_or_else(|| "cannot locate Nava.exe".to_string())?;
    let cmd = startup_command(&exe);
    // REG_SZ data: UTF-16 code units including the terminating NUL.
    let data: Vec<u8> = cmd
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|c| c.to_le_bytes())
        .collect();
    unsafe {
        let hkey = open_run_key(KEY_SET_VALUE)
            .ok_or_else(|| "cannot open the startup registry key".to_string())?;
        let value = to_wide(VALUE_NAME);
        let rc = RegSetValueExW(hkey, PCWSTR(value.as_ptr()), 0, REG_SZ, Some(&data));
        let _ = RegCloseKey(hkey);
        report(rc, "cannot write the startup registry value")
    }
}

/// Turn "Start with Windows" off: delete the Run value cleanly.
pub fn disable() -> Result<(), String> {
    unsafe {
        let hkey = open_run_key(KEY_SET_VALUE)
            .ok_or_else(|| "cannot open the startup registry key".to_string())?;
        let value = to_wide(VALUE_NAME);
        let rc = RegDeleteValueW(hkey, PCWSTR(value.as_ptr()));
        let _ = RegCloseKey(hkey);
        if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("cannot remove the startup registry value (error {})", rc.0))
        }
    }
}
