//! Who holds a clean item now (`CleanItem.inUse`): a snapshot of the running processes, matched against a
//! rule's programs ([`super::rules::Holders`]) or, for project items, the project's path.
//!
//! ```text
//! real, Windows   CreateToolhelp32Snapshot → per process: QueryFullProcessImageNameW (image path),
//!                 NtQueryInformationProcess(ProcessCommandLineInformation) (command line) and, out of its
//!                 PEB, the folder it stands in; processes we can't open keep their exe name only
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
    pub cmd: Cmd,
}

/// A process's command line and the folder it stands in, both as `image`. [`contains_path`] finds a folder in
/// either, so whoever asks it about the command line hears of the current directory too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cmd {
    pub line: String,
    /// No trailing `\`. Empty: unknown, or a place that says nothing (a drive's root, the user folder).
    pub cwd: String,
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('/', "\\")
}

impl Proc {
    pub fn new(name: &str, image: &str, cmd: &str) -> Proc {
        Proc { name: name.to_owned(), image: norm(image), cmd: Cmd { line: norm(cmd), cwd: String::new() } }
    }

    /// With its current directory.
    pub fn standing_in(mut self, dir: &str) -> Proc {
        let dir = norm(dir);
        let dir = dir.strip_prefix(r"\\?\").unwrap_or(&dir).trim_end_matches('\\');
        // `c:`: every process is somewhere on a drive
        self.cmd.cwd = if dir.len() > 2 { dir.to_owned() } else { String::new() };
        self
    }

    /// Runs from `dir`, was started with something in it, or stands in it.
    pub fn holds(&self, dir: &str) -> bool {
        contains_path(&self.image, dir) || contains_path(&self.cmd, dir)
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
                let procs = crate::sandbox::PROCESSES.iter();
                Snapshot { procs: procs.map(|&(n, i, c, d)| Proc::new(n, i, c).standing_in(d)).collect() }
            }
            Mode::Real => Snapshot { procs: real() },
        }
    }

    /// The program holding an item of `rule`; `project`: the project's full path (proj items).
    pub fn holder(&self, rule: &Rule, project: Option<&str>) -> Option<String> {
        let hit = |p: &&Proc| -> bool {
            if rule.group == Group::Proj || matches!(rule.find, super::rules::Find::Squirrel) {
                return project.is_some_and(|dir| p.holds(dir));
            }
            let exe = p.name.to_lowercase();
            let h = &rule.holders;
            h.exe.contains(&exe.as_str())
                || (h.host.contains(&exe.as_str()) && h.args.iter().any(|a| p.cmd.line.contains(a)))
                || h.path.iter().any(|s| p.image.contains(s))
        };
        self.procs.iter().find(hit).map(|p| p.name.clone())
    }
}

/// What [`contains_path`] looks in: an image path, a command line with its current directory.
pub trait Mentions {
    /// `dir`: lower-case, `\`, no trailing one, not empty.
    fn mentions(&self, dir: &str) -> bool;
}

impl Mentions for str {
    /// `C:\a\b` matches in `"C:\a\b\x.js"` or `C:\a\b --flag`, not in `C:\a\bc`.
    fn mentions(&self, dir: &str) -> bool {
        let mut from = 0;
        while let Some(at) = self[from..].find(dir) {
            let end = from + at + dir.len();
            match self[end..].chars().next() {
                None | Some('\\' | '"' | '\'' | ' ' | '\t' | ';' | ',') => return true,
                _ => {}
            }
            from = from + at + 1;
            while !self.is_char_boundary(from) {
                from += 1;
            }
        }
        false
    }
}

impl Mentions for String {
    fn mentions(&self, dir: &str) -> bool {
        self.as_str().mentions(dir)
    }
}

impl Mentions for Cmd {
    /// The current directory is one whole path: `dir` itself or below it.
    fn mentions(&self, dir: &str) -> bool {
        let stands = self.cwd.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
        stands || self.line.mentions(dir)
    }
}

/// `hay` mentions the folder `dir` itself or something inside it.
pub fn contains_path<H: Mentions + ?Sized>(hay: &H, dir: &str) -> bool {
    let dir = norm(dir);
    let dir = dir.trim_end_matches('\\');
    !dir.is_empty() && hay.mentions(dir)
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
    use std::collections::HashMap;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation, ProcessWow64Information,
        PROCESSINFOCLASS,
    };
    use windows::Win32::Foundation::{CloseHandle, HANDLE, UNICODE_STRING};
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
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

    /// One row of the process list.
    struct Row {
        pid: u32,
        parent: u32,
        name: String,
        image: String,
        cmd: String,
        cwd: String,
    }

    pub fn list() -> Vec<Proc> {
        // SAFETY: plain Win32 call.
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
        let snap = Handle(snap);
        let mut rows = Vec::new();
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        // SAFETY: `e` is sized; the snapshot handle is live.
        let mut ok = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
        while ok {
            let pid = e.th32ProcessID;
            let (image, cmd) = details(pid).unwrap_or_default();
            let cwd = current_dir(pid).unwrap_or_default();
            rows.push(Row { pid, parent: e.th32ParentProcessID, name: wide(&e.szExeFile), image, cmd, cwd });
            // SAFETY: as above.
            ok = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
        }
        forget_own(&mut rows, std::process::id());
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let home = home.trim_end_matches('\\');
        rows.into_iter()
            .map(|r| {
                // where a terminal starts: standing there is not using what is inside
                let cwd = if r.cwd.trim_end_matches('\\').eq_ignore_ascii_case(home) { "" } else { &r.cwd };
                Proc::new(&r.name, &r.image, &r.cmd).standing_in(cwd)
            })
            .collect()
    }

    /// Where DevJanitor itself stands says nothing: not for this process, its elevated helper (the same
    /// program), or what it started and left in the same folder (WebView2's processes).
    fn forget_own(rows: &mut [Row], me: u32) {
        let parents: HashMap<u32, u32> = rows.iter().map(|r| (r.pid, r.parent)).collect();
        let Some((image, cwd)) = rows.iter().find(|r| r.pid == me).map(|r| (r.image.clone(), r.cwd.clone())) else {
            return;
        };
        // (bounded: reused ids can make a ring)
        let mine = |pid: u32| std::iter::successors(Some(pid), |p| parents.get(p).copied()).take(16).any(|p| p == me);
        for r in rows {
            let same_program = !image.is_empty() && r.image.eq_ignore_ascii_case(&image);
            if r.pid == me || same_program || (r.cwd.eq_ignore_ascii_case(&cwd) && mine(r.pid)) {
                r.cwd.clear();
            }
        }
    }

    /// The current directory out of a process's PEB (`ProcessParameters.CurrentDirectory`); `None` when it
    /// isn't ours to read. A 32-bit process keeps its own in its 32-bit PEB. 64-bit builds only.
    fn current_dir(pid: u32) -> Option<String> {
        if pid == 0 || size_of::<usize>() != 8 {
            return None;
        }
        // SAFETY: plain Win32 call; the handle is closed by `Handle`.
        let h = Handle(unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }.ok()?);
        let peb32: usize = query(&h, ProcessWow64Information)?;
        // (bytes, address) of the path
        let (len, at) = if peb32 != 0 {
            let params: u32 = peek(&h, peb32 + 0x10)?;
            let [len, at]: [u32; 2] = peek(&h, params as usize + 0x24)?;
            (len as u16, at as usize)
        } else {
            // PROCESS_BASIC_INFORMATION: six words, the second is the PEB's address
            let info: [usize; 6] = query(&h, ProcessBasicInformation)?;
            let params: usize = peek(&h, info[1] + 0x20)?;
            let [len, at]: [usize; 2] = peek(&h, params + 0x38)?;
            (len as u16, at)
        };
        let mut buf = vec![0u16; usize::from(len) / 2];
        if buf.is_empty() {
            return None;
        }
        // SAFETY: `buf` holds as many bytes as asked for.
        unsafe { ReadProcessMemory(h.0, at as *const _, buf.as_mut_ptr().cast(), buf.len() * 2, None) }.ok()?;
        let dir = String::from_utf16_lossy(&buf);
        // a short name (`PROGRA~1`) stays as it was typed; the scan has the long one
        Some(if dir.contains('~') { long_path(&dir).unwrap_or(dir) } else { dir })
    }

    /// A fixed-size answer of `NtQueryInformationProcess`. `T`: integers only.
    fn query<T: Default>(h: &Handle, class: PROCESSINFOCLASS) -> Option<T> {
        let mut out = T::default();
        let mut got = 0u32;
        let size = size_of::<T>() as u32;
        // SAFETY: `out` holds `size` bytes, and any bytes are a valid `T` of integers.
        let st = unsafe { NtQueryInformationProcess(h.0, class, (&raw mut out).cast(), size, &raw mut got) };
        st.is_ok().then_some(out)
    }

    /// A `T` (integers only) read from the process's memory.
    fn peek<T: Default>(h: &Handle, at: usize) -> Option<T> {
        let mut out = T::default();
        // SAFETY: `out` holds `size_of::<T>()` bytes; a bad address only fails the call.
        unsafe { ReadProcessMemory(h.0, at as *const _, (&raw mut out).cast(), size_of::<T>(), None) }.ok()?;
        Some(out)
    }

    fn long_path(short: &str) -> Option<String> {
        let short: Vec<u16> = short.encode_utf16().chain([0]).collect();
        let mut buf = vec![0u16; 32_768];
        // SAFETY: `short` is NUL-terminated; `buf` is as long as it says.
        let n = unsafe { GetLongPathNameW(PCWSTR(short.as_ptr()), Some(&mut buf)) } as usize;
        (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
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
    fn current_directory_holds_its_folder_and_those_above() {
        let at = |dir: &str| Proc::new("pwsh.exe", r"C:\x\pwsh.exe", "pwsh").standing_in(dir);
        let p = at(r"C:\Users\me\Projects\Site\src\");
        assert!(p.holds(r"C:\Users\me\Projects\Site"));
        assert!(p.holds(r"C:/Users/me/Projects/Site/src/"));
        assert!(!p.holds(r"C:\Users\me\Projects\Site\src\lib"), "standing above is not inside");
        assert!(!p.holds(r"C:\Users\me\Projects\Sit"));
        // a whole path, not a mention: a space ends no folder name here
        assert!(!at(r"C:\Program Files\x").holds(r"C:\Program"));
        assert_eq!(at(r"D:\").cmd.cwd, "");
        assert!(!at(r"C:\").holds(r"C:\Users\me\Projects\Site"));
        let project = Snapshot { procs: vec![p] };
        let nm = rule("node_modules").unwrap();
        assert_eq!(project.holder(nm, Some(r"C:\Users\me\Projects\Site")).as_deref(), Some("pwsh.exe"));
        assert_eq!(project.holder(nm, Some(r"C:\Users\me\Projects\other")), None);
    }

    /// Kills what it holds.
    #[cfg(windows)]
    struct Child(std::process::Child);

    #[cfg(windows)]
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Windows: real children of this test, 64- and 32-bit. One started in a temp folder holds it; one left in
    /// this process's own folder says nothing.
    #[cfg(windows)]
    #[test]
    fn real_snapshot_reads_a_childs_current_directory() {
        let t = crate::testutil::TempDir::new("inuse-cwd");
        let full = t.path().to_string_lossy().trim_start_matches(r"\\?\").to_owned();
        let project = format!(r"{full}\my project");
        std::fs::create_dir_all(&project).unwrap();
        let windows = std::env::var("SystemRoot").unwrap();
        // `-w` marks each child's command line
        let start = |ping: &str, mark: u32, dir: Option<&str>| {
            let mut c = std::process::Command::new(format!(r"{windows}\{ping}"));
            c.args(["-n", "60", "-w", &mark.to_string(), "127.0.0.1"]).stdout(std::process::Stdio::null());
            if let Some(d) = dir {
                c.current_dir(d);
            }
            Child(c.spawn().unwrap())
        };
        let base = 100_000 + std::process::id() % 10_000 * 10;
        let _native = start(r"System32\ping.exe", base + 1, Some(&project));
        let _wow = start(r"SysWOW64\ping.exe", base + 2, Some(&project));
        let _here = start(r"System32\ping.exe", base + 3, None);
        let find = |s: &Snapshot, mark: u32| s.procs.iter().find(|p| p.cmd.line.contains(&mark.to_string())).cloned();
        let want = project.to_lowercase();
        // a process has its parameters in place a moment after it starts
        let mut s = Snapshot::take(Mode::Real);
        for _ in 0..50 {
            if [1, 2].iter().all(|i| find(&s, base + i).is_some_and(|p| p.cmd.cwd == want)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            s = Snapshot::take(Mode::Real);
        }
        for i in [1, 2] {
            let p = find(&s, base + i).unwrap();
            assert_eq!(p.cmd.cwd, want, "child {i}");
            assert!(p.holds(&project) && p.holds(&full) && !p.holds(&format!(r"{project}\node_modules")));
        }
        assert_eq!(find(&s, base + 3).unwrap().cmd.cwd, "", "our own folder, inherited");
        let held = s.holder(rule("node_modules").unwrap(), Some(&project));
        assert_eq!(held.map(|n| n.to_lowercase()).as_deref(), Some("ping.exe"));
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
        assert!(mine.iter().any(|p| p.cmd.line.contains(&name)), "command lines: {mine:?}");
    }
}
