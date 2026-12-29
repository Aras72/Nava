#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod engine;
mod hook;
mod paste;
mod state;
mod ui;
mod util;

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

use crate::engine::EngineCmd;
use crate::hook::HookEvent;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        run_selftest();
        return;
    }

    // Single instance: a second launch just exits (otherwise two hooks would both paste).
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\TinyASRWin.SingleInstance")) };
    if let Ok(_h) = &_mutex {
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return;
        }
    }

    let mut app = state::AppState::new();
    state::load_settings(&mut app);
    hook::set_mode(app.hotkey as u32);
    let state = Arc::new(Mutex::new(app));

    let (hook_tx, hook_rx) = channel::<HookEvent>();
    let (cmd_tx, cmd_rx) = channel::<EngineCmd>();

    engine::spawn_worker(state.clone(), cmd_rx);
    hook::spawn_hook_thread(hook_tx);

    // Hook events arrive on the hook thread; translate them into engine commands.
    let cmd_bridge = cmd_tx.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = hook_rx.recv() {
            let cmd = match ev {
                HookEvent::Start => EngineCmd::Start(Instant::now()),
                HookEvent::Stop => EngineCmd::Stop,
                HookEvent::Cancel => EngineCmd::Cancel,
                HookEvent::Repaste => EngineCmd::Repaste,
            };
            if cmd_bridge.send(cmd).is_err() {
                break;
            }
        }
    });

    ui::run(state, cmd_tx);
}

fn run_selftest() {
    let log_path = std::env::temp_dir().join("tinyasrwin-selftest.log");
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
