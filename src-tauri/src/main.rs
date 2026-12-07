// Release: no console window behind the app. Debug keeps it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    devjanitor_lib::run()
}
