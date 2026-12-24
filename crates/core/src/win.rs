//! What the Win32 parts share: UTF-16 strings, an owned handle, the process snapshot.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

/// `s` as NUL-terminated UTF-16.
pub fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// The text of a UTF-16 buffer up to its first NUL (all of it without one).
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// A handle we opened, closed on drop.
pub struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed exactly once, here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Every running process: (pid, parent pid, exe file name).
pub fn processes() -> Vec<(u32, u32, String)> {
    // SAFETY: plain Win32 call.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    let snap = Handle(snap);
    let mut out = Vec::new();
    let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: `e` is sized; the snapshot handle is live.
    let mut ok = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
    while ok {
        out.push((e.th32ProcessID, e.th32ParentProcessID, from_wide(&e.szExeFile)));
        // SAFETY: as above.
        ok = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
    }
    out
}
