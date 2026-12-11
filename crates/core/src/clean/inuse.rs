//! Who holds a clean item now (`CleanItem.inUse`): a snapshot of the running processes, matched against a
//! rule's programs ([`super::rules::Holders`]) or, for project items, the project's path.
//!
//! ```text
//! real, Windows   CreateToolhelp32Snapshot → per process: QueryFullProcessImageNameW (image path) and
//!                 NtQueryInformationProcess(ProcessCommandLineInformation) (command line); processes we
//!                 can't open keep their exe name only
//! real, elsewhere no processes (the app ships for Windows)
//! sandbox         `sandbox::PROCESSES` (the design's node.exe in weather-cli, chrome.exe)
//! ```

use super::rules::{Group, Rule};
use crate::mode::Mode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    /// As Windows names it (`node.exe`): what the page shows.
    pub name: String,
    /// Lower-case, `/` turned into `\`.
    pub image: String,
    pub cmd: String,
}

impl Proc {
    pub fn new(name: &str, image: &str, cmd: &str) -> Proc {
        let norm = |s: &str| s.to_lowercase().replace('/', "\\");
        Proc { name: name.to_owned(), image: norm(image), cmd: norm(cmd) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub procs: Vec<Proc>,
}

impl Snapshot {
    pub fn take(mode: Mode) -> Snapshot {
        match mode {
            Mode::Sandbox => {
                Snapshot { procs: crate::sandbox::PROCESSES.iter().map(|&(n, i, c)| Proc::new(n, i, c)).collect() }
            }
            Mode::Real => Snapshot { procs: real() },
        }
    }

    /// The program holding an item of `rule`; `project`: the project's full path (proj items).
    pub fn holder(&self, rule: &Rule, project: Option<&str>) -> Option<String> {
        let hit = |p: &&Proc| -> bool {
            if rule.group == Group::Proj || matches!(rule.find, super::rules::Find::Squirrel) {
                return project.is_some_and(|dir| contains_path(&p.image, dir) || contains_path(&p.cmd, dir));
            }
            let exe = p.name.to_lowercase();
            let h = &rule.holders;
            h.exe.contains(&exe.as_str())
                || (h.host.contains(&exe.as_str()) && h.args.iter().any(|a| p.cmd.contains(a)))
                || h.path.iter().any(|s| p.image.contains(s))
        };
        self.procs.iter().find(hit).map(|p| p.name.clone())
    }
}

/// `hay` (lower-case, `\`) mentions the folder `dir` itself or something inside it: `C:\a\b` matches in
/// `"C:\a\b\x.js"` or `C:\a\b --flag`, not in `C:\a\bc`.
pub fn contains_path(hay: &str, dir: &str) -> bool {
    let needle = dir.to_lowercase().replace('/', "\\");
    let needle = needle.trim_end_matches('\\');
    if needle.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(at) = hay[from..].find(needle) {
        let end = from + at + needle.len();
        match hay[end..].chars().next() {
            None | Some('\\' | '"' | '\'' | ' ' | '\t' | ';' | ',') => return true,
            _ => {}
        }
        from = from + at + 1;
        while !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

#[cfg(not(windows))]
fn real() -> Vec<Proc> {
    Vec::new()
}

#[cfg(windows)]
fn real() -> Vec<Proc> {
    win::list()
}

#[cfg(windows)]
mod win {
    use super::Proc;
    use windows::core::PWSTR;
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, UNICODE_STRING};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle we opened and own.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    pub fn list() -> Vec<Proc> {
        // SAFETY: plain Win32 call.
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
        let snap = Handle(snap);
        let mut out = Vec::new();
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        // SAFETY: `e` is sized; the snapshot handle is live.
        let mut ok = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
        while ok {
            let name = wide(&e.szExeFile);
            let (image, cmd) = details(e.th32ProcessID).unwrap_or_default();
            out.push(Proc::new(&name, &image, &cmd));
            // SAFETY: as above.
            ok = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
        }
        out
    }

    /// (image path, command line) of a process we may query; `None` when it can't be opened.
    fn details(pid: u32) -> Option<(String, String)> {
        if pid == 0 {
            return None;
        }
        // SAFETY: plain Win32 call; the handle is closed by `Handle`.
        let h = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
        let mut buf = vec![0u16; 32_768];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` holds `len` u16s.
        let image =
            unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &raw mut len) }
                .ok()
                .map(|()| String::from_utf16_lossy(&buf[..len as usize]))
                .unwrap_or_default();
        Some((image, command_line(&h).unwrap_or_default()))
    }

    /// ProcessCommandLineInformation (Windows 8.1+): a UNICODE_STRING followed by its buffer.
    fn command_line(h: &Handle) -> Option<String> {
        let mut need = 0u32;
        // SAFETY: a size query (null buffer, length 0).
        let _ = unsafe {
            NtQueryInformationProcess(h.0, ProcessCommandLineInformation, std::ptr::null_mut(), 0, &raw mut need)
        };
        if need == 0 || need > 1 << 20 {
            return None;
        }
        // u64s: aligned for the UNICODE_STRING at the start.
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        let mut got = 0u32;
        // SAFETY: `buf` holds at least `need` bytes.
        let st = unsafe {
            NtQueryInformationProcess(h.0, ProcessCommandLineInformation, buf.as_mut_ptr().cast(), need, &raw mut got)
        };
        if st.is_err() {
            return None;
        }
        // SAFETY: on success the buffer starts with a UNICODE_STRING whose Buffer points inside `buf`.
        let us = unsafe { &*(buf.as_ptr() as *const UNICODE_STRING) };
        if us.Buffer.is_null() || us.Length == 0 {
            return Some(String::new());
        }
        // SAFETY: `Length` bytes at `Buffer` lie inside `buf` (the call wrote them there).
        let s = unsafe { std::slice::from_raw_parts(us.Buffer.0, us.Length as usize / 2) };
        Some(String::from_utf16_lossy(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::rules::rule;

    #[test]
    fn path_boundaries() {
        let cmd =
            r#""c:\program files\nodejs\node.exe" c:\users\me\projects\weather-cli\node_modules\vite\bin\vite.js"#;
        assert!(contains_path(cmd, r"C:\Users\me\Projects\weather-cli"));
        assert!(contains_path(cmd, r"C:/Users/me/Projects/weather-cli/"));
        assert!(!contains_path(cmd, r"C:\Users\me\Projects\weather"));
        assert!(!contains_path(r"c:\a\bc x", r"C:\a\b"));
        assert!(contains_path(r"c:\a\bc c:\a\b", r"C:\a\b"));
        assert!(contains_path(r"x.exe 'c:\a\b' --y", r"C:\a\b"));
        assert!(!contains_path("anything", ""));
    }

    #[test]
    fn sandbox_holders() {
        let s = Snapshot::take(Mode::Sandbox);
        let nm = rule("node_modules").unwrap();
        assert_eq!(s.holder(nm, Some(r"C:\Users\me\Projects\weather-cli")).as_deref(), Some("node.exe"));
        assert_eq!(s.holder(nm, Some(r"C:\Users\me\Projects\pomelo-site")), None);
        assert_eq!(s.holder(rule("chrome").unwrap(), None).as_deref(), Some("chrome.exe"));
        assert_eq!(s.holder(rule("edge").unwrap(), None), None);
        // node.exe runs, but not npm / pnpm
        assert_eq!(s.holder(rule("npm").unwrap(), None), None);
        assert_eq!(s.holder(rule("pnpm").unwrap(), None), None);
        assert_eq!(s.holder(rule("user-temp").unwrap(), None), None);
    }

    #[test]
    fn rule_programs() {
        let s = Snapshot {
            procs: vec![
                Proc::new(
                    "node.exe",
                    r"C:\nodejs\node.exe",
                    r#"node "C:\nodejs\node_modules\npm\bin\npm-cli.js" install"#,
                ),
                Proc::new(
                    "java.exe",
                    r"C:\jdk\bin\java.exe",
                    "java -cp x org.gradle.launcher.daemon.bootstrap.GradleDaemon",
                ),
                Proc::new("chrome.exe", r"C:\Users\me\AppData\Local\ms-playwright\chromium-1\chrome.exe", "chrome"),
                Proc::new("Code.exe", r"C:\Program Files\Microsoft VS Code\Code.exe", "code"),
            ],
        };
        assert_eq!(s.holder(rule("npm").unwrap(), None).as_deref(), Some("node.exe"));
        assert_eq!(s.holder(rule("pnpm").unwrap(), None), None);
        assert_eq!(s.holder(rule("gradle").unwrap(), None).as_deref(), Some("java.exe"));
        assert_eq!(s.holder(rule("maven").unwrap(), None), None);
        assert_eq!(s.holder(rule("playwright").unwrap(), None).as_deref(), Some("chrome.exe"));
        assert_eq!(s.holder(rule("vscode").unwrap(), None).as_deref(), Some("Code.exe"));
        assert_eq!(s.holder(rule("cursor").unwrap(), None), None);
    }

    /// Windows CI: the snapshot sees this very test process, with its image path and command line.
    #[cfg(windows)]
    #[test]
    fn real_snapshot_finds_this_process() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().to_lowercase();
        let s = Snapshot::take(Mode::Real);
        assert!(s.procs.len() > 5, "{} processes", s.procs.len());
        let mine: Vec<&Proc> = s.procs.iter().filter(|p| p.name.to_lowercase() == name).collect();
        assert!(!mine.is_empty(), "{name} not in the snapshot");
        let dir = me.parent().unwrap().to_string_lossy().to_string();
        assert!(mine.iter().any(|p| contains_path(&p.image, &dir)), "image paths: {mine:?}");
        assert!(mine.iter().any(|p| p.cmd.contains(&name)), "command lines: {mine:?}");
    }
}
