#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod engine;
mod history;
mod hook;
mod json;
mod localtr;
mod loopback;
mod paste;
mod startup;
mod state;
mod translate;
mod ui;
mod update;
mod util;
mod youtube;
mod ytlayout;
mod ytsearch;

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use crate::engine::EngineCmd;
use crate::hook::HookEvent;

fn install_crash_handler() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("Nava crashed:\n{info}");
        let log_path = std::env::temp_dir().join("nava-crash.log");
        let _ = std::fs::write(&log_path, &msg);
        let wmsg: Vec<u16> = format!("{msg}\n\nLog: {}", log_path.display())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let wtitle: Vec<u16> = "Nava Error\0".encode_utf16().collect();
        unsafe {
            let _ = MessageBoxW(
                None,
                windows::core::PCWSTR(wmsg.as_ptr()),
                windows::core::PCWSTR(wtitle.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        run_selftest();
        return;
    }
    // Launched by Windows at login ("Start with Windows"): sit quietly in the tray.
    let start_minimized = args.iter().any(|a| a == "--minimized");

    install_crash_handler();

    // Single instance: a second launch just exits (otherwise two hooks would both paste).
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\Nava.SingleInstance")) };
    if let Ok(_h) = &_mutex {
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return;
        }
    }

    let mut app = state::AppState::new();
    state::load_settings(&mut app);
    // The registry is the source of truth for the "Start with Windows" toggle.
    app.start_with_windows = startup::is_enabled();
    // Drop history entries older than 5 days before the UI ever shows them.
    history::prune_on_startup();
    hook::set_mode(app.hotkey as u32);
    hook::set_translate_mode(app.translate_hotkey as u32);
    let state = Arc::new(Mutex::new(app));

    let (hook_tx, hook_rx) = channel::<HookEvent>();
    let (cmd_tx, cmd_rx) = channel::<EngineCmd>();

    engine::spawn_worker(state.clone(), cmd_rx, cmd_tx.clone());
    hook::spawn_hook_thread(hook_tx);

    // Hook events arrive on the hook thread; translate them into engine commands.
    let cmd_bridge = cmd_tx.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = hook_rx.recv() {
            let cmd = match ev {
                HookEvent::Start => EngineCmd::Start(Instant::now()),
                HookEvent::Stop => EngineCmd::Stop,
                HookEvent::StartTranslate => EngineCmd::StartTranslate(Instant::now()),
                HookEvent::StopTranslate => EngineCmd::StopTranslate,
                HookEvent::Cancel => EngineCmd::Cancel,
                HookEvent::Repaste => EngineCmd::Repaste,
            };
            if cmd_bridge.send(cmd).is_err() {
                break;
            }
        }
    });

    ui::run(state, cmd_tx, start_minimized);
}

fn run_selftest() {
    let log_path = std::env::temp_dir().join("nava-selftest.log");
    let res = std::panic::catch_unwind(engine::selftest);
    let (ok, text) = match res {
        Ok(Ok(log)) => (true, log),
        Ok(Err(e)) => (false, format!("selftest failed: {e}\n")),
        Err(_) => (false, "selftest panicked\n".to_string()),
    };
    let final_log = format!("{}\n{}", text, if ok { "RESULT: OK" } else { "RESULT: FAIL" });
    let _ = std::fs::write(&log_path, final_log);
    std::process::exit(if ok { 0 } else { 1 });
}
