// Release: no console window behind the app. Debug keeps it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The elevated scan helper is this same exe (`--scan-helper <pipe>`): it must not start Tauri.
    if let Some(pipe) = devjanitor_core::scan::helper::pipe_arg(std::env::args_os()) {
        std::process::exit(devjanitor_core::scan::helper::run_helper(&pipe));
    }
    devjanitor_lib::run()
}
