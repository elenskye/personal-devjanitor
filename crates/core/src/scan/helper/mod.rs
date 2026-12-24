//! The elevated scan helper: the same exe started as `devjanitor.exe --scan-helper <pipe name>` through
//! UAC. The UI creates the named pipe (local clients only, first instance), starts the helper, and
//! sends it requests (each the owner's click in the app):
//!
//! - `scan`: reads a volume's $MFT and streams entries back.
//! - `clean`: one admin rule of the one-click table (`clean::rules`, `admin: true`). The helper looks the
//!   rule up in its own copy of the table and refuses any path that isn't one of that rule's places.
//! - `run`: the PowerShell line of an admin COMMAND card the owner approved and confirmed.
//! - `move`: a program's folder to or from `<drive>:\Moved` (a MOVE card, confirmed). The helper checks the
//!   places again itself (`relocate::admin_here`).
//!
//! Wire format (both ends in this module, tested off Windows over in-memory buffers / a socket pair):
//!
//! ```text
//! frame    = len: u32 LE (1 ..= MAX_FRAME) · payload[len]
//! payload  = tag: u8 · body
//! hello    0x01  magic "DJSH" · version u16          both ways, first frame: helper → UI, then UI → helper
//! scan     0x10  letter u8 (ASCII 'A'..='Z')           UI → helper
//! quit     0x11                                        UI → helper (EOF means the same)
//! cancel   0x12                                        UI → helper, during a scan, clean, run or move: stop it
//!                                                      (a scan or move ends with error `cancelled`, a clean
//!                                                      with `cleaned`, a run with `exit`); ignored between
//!                                                      requests
//! clean    0x13  letter u8 · rule str16 · n u32 · str16 × n (paths below the drive root)
//! run      0x14  script str32
//! move     0x15  flags u8 (1 back, 2 link) · from str16 · to str16
//! progress 0x20  entries · bytes · done · total u64    helper → UI
//! entries  0x21  count u32 · entry × count             helper → UI, up to BATCH per frame
//! done     0x22  records · in_use · bad · used u64      helper → UI, ends a scan (used: u64::MAX = unknown)
//! error    0x23  code str16 · message str32            helper → UI, ends a request (connection stays usable)
//! cleaned  0x24  gone u8 · stopped u8 · errors u64 · locked u64 · kept u64 · has u8 [str32 first error] · n u32
//!                · str16 × n (what is still on disk, lower-case)     helper → UI, ends a clean
//! output   0x25  bytes                                 helper → UI, during a run; empty = still running (also
//!                                                      during a clean)
//! exit     0x26  kind u8 (0 code, 1 no code, 2 stopped, 3 idle, 4 timeout) · code i32   ends a run
//! moving   0x27  phase u8 (0 copy, 1 check, 2 swap, 3 delete) · done u64 · total u64    during a move, also as a heartbeat
//! moved    0x28  files u64 · bytes u64 · has u8 [str32 what is left of the old copy]      ends a move
//! entry    = id u64 · parent u64 · flags u8 (1 dir, 2 has key) · len u64 · alloc u64 · modified u64
//!            · attrs u32 · [file_key u64] · name str16
//! strN     = byte length uN LE · UTF-8
//! ```
//!
//! All integers little-endian. Oversized frames, unknown tags, truncated or over-long bodies are
//! protocol errors ([`Error::Helper`](crate::Error::Helper)) and end the connection.
//!
//! Cancel: the helper reads its pipe only between requests, so during a scan it polls whether a
//! frame is waiting (`PeekNamedPipe`) at each progress report; a waiting `cancel` makes the volume
//! reads fail, the scan ends with `cancelled` and the helper stays connected for the next scan (a new
//! helper would mean another UAC prompt). The UI keeps reading, discarding entries, until that end.

mod client;
mod names;
mod protocol;
mod server;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win;

pub use client::{client_clean, client_move, client_run, client_scan, HelperClient};
pub use names::{parse_pipe_name, pipe_arg, pipe_name, HELPER_ARG, PIPE_PREFIX};
pub use protocol::{
    read_hello, read_request, read_response, write_hello, write_request, write_response, Request, Response, BATCH,
    MAX_FRAME, MAX_SCRIPT, PROTOCOL_VERSION,
};
pub use server::{
    is_elevated, run_helper, run_here, serve, Cancelable, CleanFn, MoveFn, RunFn, ScanFn, Work, RUN_IDLE,
};
