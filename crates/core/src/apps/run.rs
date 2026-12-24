//! Uninstalling one app: its own uninstaller, in its own window, until its entry is gone. Nothing is ever
//! killed and nothing of the app is deleted here.
//!
//! ```text
//! start      ShellExecute (Windows asks for an administrator when the uninstaller needs one)
//! watch      the process tree it started, and the uninstall entry, every POLL
//! done       the entry is gone and the tree ended (or CLOSING passed: a "thanks" page, a browser it opened)
//! kept       the tree ended, the entry stayed for GRACE: the owner said no in its window
//! msiexec    says how it ended (its exit code): cancelled is kept, a failure is named; after one that nothing
//!            can repair (its folder gone) only clearing the entry is left ([`mark_hopeless`])
//! handed     it was over in no time, or it only passes the request on (steam://…): another program does the
//!            work; we wait for the entry until the owner says NEXT
//! ```

use super::{machine, sandbox, App, How, Root};
use crate::env::sys::{file_name, norm, Sys};
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(150);
/// The entry may go a moment after the uninstaller's last process.
const GRACE: Duration = Duration::from_secs(6);
/// How long a window that stays open after the work is done is waited for.
const CLOSING: Duration = Duration::from_secs(30);
/// An uninstaller gone this fast showed nobody a window.
const BLINK: Duration = Duration::from_millis(1500);

/// The owner's buttons while an uninstaller runs.
#[derive(Debug, Default)]
pub struct Ctl {
    /// Don't wait for this one any longer.
    pub next: AtomicBool,
    /// Nor start the ones after it.
    pub stop: AtomicBool,
}

impl Ctl {
    fn leave(&self) -> bool {
        self.next.load(Ordering::SeqCst) || self.stop.load(Ordering::SeqCst)
    }
}

/// Where a running uninstall is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum At {
    /// Its window is open.
    Open,
    /// Another program does it (Steam); only NEXT ends the wait if the owner changes their mind there.
    Handed,
    /// Uninstalled; its window is still there.
    Closing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// Closed without uninstalling.
    Kept,
    /// The owner didn't wait for it.
    Left,
    /// No to Windows' administrator prompt.
    Denied,
    Failed(String),
    /// Windows Installer gave up with this code.
    Installer(u32),
}

/// msiexec's exit codes: done (a restart may be due) · the owner said no · the product isn't installed as
/// Windows Installer sees it · trouble of the moment (its service, another install running).
const MSI_DONE: [u32; 3] = [0, 1641, 3010];
const MSI_CANCELLED: [u32; 2] = [1223, 1602];
const MSI_UNKNOWN: u32 = 1605;
const MSI_LATER: [u32; 2] = [1601, 1618];

/// The entry says where the app is installed, that drive is there and the folder isn't.
pub fn folder_gone(app: &App, sys: &Sys) -> bool {
    let Some(dir) = app.location.as_deref().map(norm).filter(|d| d.len() > 3 && d.as_bytes()[1] == b':') else {
        return false;
    };
    let not_found = |e: std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    dir.get(..2).and_then(|d| sys.local(d)).is_some_and(|d| d.is_dir())
        && sys.local(&dir).is_some_and(|p| std::fs::symlink_metadata(p).err().is_some_and(not_found))
}

/// Why msiexec's failure left the app there, for the page.
pub fn installer_said(app: &App, code: u32, sys: &Sys) -> String {
    let what = match code {
        MSI_UNKNOWN => "Windows Installer 说它已经没装着了（1605）".to_owned(),
        _ => format!("Windows Installer 报错 {code}"),
    };
    if folder_gone(app, sys) {
        format!("{what}，它的文件夹已经不在了")
    } else {
        what
    }
}

/// A failure of msiexec, and the entry it was about: installed again, the app has the same id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsiFailure {
    code: u32,
    written: Option<u64>,
}

impl MsiFailure {
    pub fn new(app: &App, code: u32, sys: &Sys) -> MsiFailure {
        MsiFailure { code, written: written(app, sys) }
    }
}

/// When the app's entry was last written.
fn written(app: &App, sys: &Sys) -> Option<u64> {
    match &app.how {
        How::Entry { root, key, .. } if sys.is_real() => machine::written(*root, key),
        _ => None,
    }
}

/// `failed`: apps whose msiexec failed this session. Those nothing will uninstall any more (not
/// installed for Windows Installer, or their folder is gone) become broken entries: CLEAR is what is left.
pub fn mark_hopeless(apps: &mut [App], failed: &HashMap<String, MsiFailure>, sys: &Sys) {
    for a in apps {
        let Some(&MsiFailure { code, written: then }) = failed.get(&a.id) else { continue };
        if written(a, sys) != then {
            continue;
        }
        if code == MSI_UNKNOWN || (!MSI_LATER.contains(&code) && folder_gone(a, sys)) {
            a.broken = true;
            a.msi_error = Some(code);
        }
    }
}

/// What the wait needs of the machine (tests play it).
trait Host {
    fn start(&mut self) -> Result<Option<u32>>;
    /// What the process started here ended with, when it is msiexec (others' codes say nothing).
    fn exit_code(&mut self) -> Option<u32>;
    fn registered(&mut self) -> bool;
    fn procs(&mut self) -> Vec<machine::Proc>;
    fn now(&mut self) -> Duration;
    fn sleep(&mut self, d: Duration);
}

struct Real<'a> {
    root: Root,
    key: &'a str,
    exe: &'a str,
    args: &'a str,
    owner: Option<isize>,
    since: Instant,
    child: Option<machine::Child>,
}

impl Host for Real<'_> {
    fn start(&mut self) -> Result<Option<u32>> {
        self.child = machine::launch(self.exe, self.args, self.owner)?;
        Ok(self.child.as_ref().map(|c| c.pid))
    }
    fn exit_code(&mut self) -> Option<u32> {
        self.child.as_ref().filter(|_| is_msiexec(self.exe))?.exit_code()
    }
    fn registered(&mut self) -> bool {
        machine::registered(self.root, self.key)
    }
    fn procs(&mut self) -> Vec<machine::Proc> {
        machine::procs()
    }
    fn now(&mut self) -> Duration {
        self.since.elapsed()
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Whether Windows still has the app in its list.
pub fn installed(paths: &Paths, app: &App) -> bool {
    match &app.how {
        _ if paths.mode() == Mode::Sandbox => !sandbox::removed(paths).contains(&app.id),
        How::Package { full_name, .. } => machine::package_there(full_name),
        How::Entry { root, key, .. } => machine::registered(*root, key),
    }
}

/// Uninstalls `app`; `on`: each change of where it is. Blocks until it ended one way or another.
pub fn uninstall(paths: &Paths, app: &App, owner: Option<isize>, ctl: &Ctl, on: &mut dyn FnMut(At)) -> End {
    if !installed(paths, app) {
        return End::Done; // another one's uninstaller took it along
    }
    if paths.mode() == Mode::Sandbox {
        on(At::Open);
        return sandbox::uninstall(paths, app, ctl);
    }
    match &app.how {
        How::Package { full_name, .. } => {
            on(At::Open);
            match machine::remove_package(full_name) {
                Ok(()) => End::Done,
                Err(_) if !machine::package_there(full_name) => End::Done,
                Err(e) => End::Failed(e.to_string()),
            }
        }
        How::Entry { root, key, exe, args } => {
            let mut host = Real { root: *root, key, exe, args, owner, since: Instant::now(), child: None };
            wait(&mut host, passes_on(exe, args), ctl, on)
        }
    }
}

fn is_msiexec(exe: &str) -> bool {
    let name = file_name(exe).to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name) == "msiexec"
}

/// The uninstaller only tells another program, which goes on running by itself.
fn passes_on(exe: &str, args: &str) -> bool {
    exe.to_lowercase().ends_with(r"\steam.exe") && args.contains("://")
}

/// Started by an uninstaller to show a page: not part of it.
const BROWSERS: &[&str] =
    &["msedge.exe", "chrome.exe", "firefox.exe", "brave.exe", "opera.exe", "iexplore.exe", "explorer.exe"];

/// The tree now: members still running, and what they (or a member that just ended) started.
fn grow(tree: &HashSet<u32>, procs: &[machine::Proc]) -> HashSet<u32> {
    let mut now: HashSet<u32> = procs.iter().map(|p| p.0).filter(|p| tree.contains(p)).collect();
    loop {
        let more: Vec<u32> = procs
            .iter()
            .filter(|(pid, up, name)| {
                let ours = tree.contains(up) || now.contains(up);
                ours && pid != up && !now.contains(pid) && !BROWSERS.contains(&name.as_str())
            })
            .map(|p| p.0)
            .collect();
        if more.is_empty() {
            return now;
        }
        now.extend(more);
    }
}

fn wait(host: &mut dyn Host, passes_on: bool, ctl: &Ctl, on: &mut dyn FnMut(At)) -> End {
    let mut tree: HashSet<u32> = match host.start() {
        Ok(pid) => pid.into_iter().collect(),
        Err(Error::UacDenied) => return End::Denied,
        Err(e) => return End::Failed(e.to_string()),
    };
    let start = host.now();
    let mut at = if passes_on { At::Handed } else { At::Open };
    on(at);
    // when the tree ended, when the entry went
    let (mut ended, mut gone): (Option<Duration>, Option<Duration>) = (None, None);
    loop {
        let there = host.registered();
        let now = host.now();
        if !there && passes_on {
            return End::Done;
        }
        if ended.is_none() {
            tree = grow(&tree, &host.procs());
            if tree.is_empty() {
                ended = Some(now);
            }
        }
        if there {
            gone = None;
            if ctl.leave() {
                return End::Left;
            }
            if let Some(e) = ended.filter(|_| !passes_on) {
                let code = host.exit_code();
                if let Some(c) = code.filter(|c| !MSI_DONE.contains(c)) {
                    return if MSI_CANCELLED.contains(&c) { End::Kept } else { End::Installer(c) };
                }
                if e.saturating_sub(start) < BLINK {
                    if at != At::Handed {
                        at = At::Handed;
                        on(at);
                    }
                } else if now.saturating_sub(e) >= GRACE {
                    return End::Kept;
                }
            }
        } else {
            let since = *gone.get_or_insert(now);
            if ended.is_some() || now.saturating_sub(since) >= CLOSING || ctl.leave() {
                return End::Done;
            }
            if at != At::Closing {
                at = At::Closing;
                on(at);
            }
        }
        host.sleep(POLL);
    }
}

/// `HKEY_…\…\Uninstall\<key>`, as reg.exe names it.
fn registry_path(root: Root, key: &str) -> String {
    let base = match root {
        Root::Machine => r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        Root::Machine32 => r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        Root::User => r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    };
    format!(r"{base}\{key}")
}

/// The line the administrator's PowerShell runs to delete one machine-wide uninstall entry. The key is passed
/// as character codes, so nothing in its name can be read as PowerShell.
fn delete_script(root: Root, key: &str) -> Result<String> {
    if root == Root::User || key.is_empty() || key.contains(['\\', '/']) {
        return Err(Error::Refused(format!("not a machine uninstall entry: {key:?}")));
    }
    let path = registry_path(root, key);
    let sub = path.split_once('\\').map_or("", |(_, s)| s);
    let codes: Vec<String> = sub.encode_utf16().map(|c| c.to_string()).collect();
    Ok(format!(
        "$ErrorActionPreference='Stop'; $k=[string]::new([char[]]({})); \
         [Microsoft.Win32.Registry]::LocalMachine.DeleteSubKeyTree($k,$true)",
        codes.join(",")
    ))
}

/// Takes the entry of an app whose uninstaller is gone out of the registry; a `.reg` file with all of it is
/// written first (returned; a double click puts it back). `admin` runs a PowerShell line as administrator.
/// The caller made sure the entry is still broken.
pub fn forget(paths: &Paths, app: &App, admin: &mut dyn FnMut(&str) -> Result<()>) -> Result<PathBuf> {
    let How::Entry { root, key, .. } = &app.how else {
        return Err(Error::Refused("a Store app has no uninstall entry".into()));
    };
    if !app.broken {
        return Err(Error::Refused(format!("{} still has its uninstaller", app.name)));
    }
    if key.is_empty() || key.contains(['\\', '/', '"']) {
        return Err(Error::Refused(format!("not a key name: {key:?}")));
    }
    let dir = paths.data_dir().join("registry-backup");
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    let name: String = app.name.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(60).collect();
    let file = dir.join(format!("{} {}.reg", crate::now_ms(), name.trim().trim_end_matches('.')));
    if paths.mode() == Mode::Sandbox {
        std::fs::write(&file, format!("[{}]\r\n", registry_path(*root, key))).map_err(|e| Error::io(&file, e))?;
        sandbox::remove(paths, &app.id)?;
        return Ok(file);
    }
    export(&registry_path(*root, key), &file)?;
    match root {
        Root::User => machine::forget_user(key)?,
        _ => admin(&delete_script(*root, key)?)?,
    }
    if machine::registered(*root, key) {
        return Err(Error::io(registry_path(*root, key), std::io::Error::other("still there")));
    }
    Ok(file)
}

/// `reg.exe export`; the file must hold the key afterwards.
fn export(key: &str, file: &std::path::Path) -> Result<()> {
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut cmd = std::process::Command::new(format!(r"{sys}\System32\reg.exe"));
    cmd.args(["export", key]).arg(file).arg("/y");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| Error::io("reg.exe", e))?;
    // UTF-16 with a byte order mark
    let raw = std::fs::read(file).unwrap_or_default();
    let wide: Vec<u16> = raw.chunks(2).map(|c| u16::from_le_bytes([c[0], c.get(1).copied().unwrap_or(0)])).collect();
    let held = String::from_utf16_lossy(&wide).to_lowercase().contains(&format!("[{}]", key.to_lowercase()));
    if !out.status.success() || !held {
        let why = crate::agent::proc::text(&out.stderr);
        return Err(Error::io(file, std::io::Error::other(format!("no backup: {}", why.trim()))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    /// From this moment (ms): the entry is there, the processes.
    type Step = (u64, bool, Vec<machine::Proc>);

    #[cfg(windows)]
    #[test]
    fn a_backup_must_hold_the_key() {
        let t = crate::testutil::TempDir::new("apps-reg");
        let key = r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\ProductOptions";
        export(key, &t.path().join("a.reg")).unwrap();
        assert!(export(&format!("{key}\\none"), &t.path().join("b.reg")).is_err());
    }

    /// Windows: the handle on what we start gives its exit code (a `cmd` that only exits).
    #[cfg(windows)]
    #[test]
    fn the_started_process_says_how_it_ended() {
        let child = machine::launch(r"%SystemRoot%\System32\cmd.exe", "/d /c exit 1603", None).unwrap().unwrap();
        for _ in 0..200 {
            if child.exit_code().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(child.pid != 0);
        assert_eq!(child.exit_code(), Some(1603));
    }

    /// A machine played from a list.
    struct Fake {
        t: u64,
        steps: Vec<Step>,
        next_at: Option<u64>,
        ctl: Rc<Ctl>,
        /// msiexec's, once its processes ended.
        code: Option<u32>,
    }

    impl Fake {
        fn step(&self) -> &Step {
            self.steps.iter().rev().find(|s| s.0 <= self.t).unwrap()
        }
    }

    impl Host for Fake {
        fn start(&mut self) -> Result<Option<u32>> {
            Ok(Some(100))
        }
        fn exit_code(&mut self) -> Option<u32> {
            self.code
        }
        fn registered(&mut self) -> bool {
            self.step().1
        }
        fn procs(&mut self) -> Vec<machine::Proc> {
            self.step().2.clone()
        }
        fn now(&mut self) -> Duration {
            Duration::from_millis(self.t)
        }
        fn sleep(&mut self, d: Duration) {
            self.t += d.as_millis() as u64;
            assert!(self.t < 600_000, "waits forever");
            if self.next_at.is_some_and(|n| self.t >= n) {
                self.ctl.next.store(true, Ordering::SeqCst);
            }
        }
    }

    fn p(pid: u32, up: u32, name: &str) -> machine::Proc {
        (pid, up, name.into())
    }

    fn play(steps: Vec<Step>, steam: bool, next_at: Option<u64>) -> (End, Vec<At>, u64) {
        play_msi(steps, steam, next_at, None)
    }

    fn play_msi(steps: Vec<Step>, steam: bool, next_at: Option<u64>, code: Option<u32>) -> (End, Vec<At>, u64) {
        let ctl = Rc::new(Ctl::default());
        let mut f = Fake { t: 0, steps, next_at, ctl: ctl.clone(), code };
        let mut seen = Vec::new();
        let end = wait(&mut f, steam, &ctl, &mut |a| seen.push(a));
        (end, seen, f.t)
    }

    #[test]
    fn follows_the_copy_an_uninstaller_makes_of_itself() {
        // NSIS: uninst.exe starts Au_.exe from Temp and ends; the entry goes before its window closes
        let steps = vec![
            (0, true, vec![p(100, 1, "uninst.exe")]),
            (300, true, vec![p(100, 1, "uninst.exe"), p(200, 100, "au_.exe")]),
            (600, true, vec![p(200, 100, "au_.exe")]),
            (9_000, false, vec![p(200, 100, "au_.exe")]),
            (12_000, false, vec![p(7, 1, "explorer.exe")]),
        ];
        let (end, seen, t) = play(steps, false, None);
        assert_eq!((end, seen), (End::Done, vec![At::Open, At::Closing]));
        assert!((12_000..13_000).contains(&t), "{t}");
    }

    #[test]
    fn a_window_left_open_or_a_browser_does_not_hold_the_queue() {
        let open = || (0, true, vec![p(100, 1, "u.exe")]);
        let (end, _, t) = play(vec![open(), (4_000, false, vec![p(100, 1, "u.exe")])], false, None);
        assert_eq!(end, End::Done);
        assert!((34_000..35_000).contains(&t), "{t}");
        let (end, _, t) = play(vec![open(), (4_000, false, vec![p(300, 100, "msedge.exe")])], false, None);
        assert!(end == End::Done && t < 5_000, "{t}");
    }

    #[test]
    fn closed_without_uninstalling_is_kept() {
        let (end, seen, t) = play(vec![(0, true, vec![p(100, 1, "u.exe")]), (5_000, true, vec![])], false, None);
        assert_eq!((end, seen), (End::Kept, vec![At::Open]));
        assert!((11_000..12_500).contains(&t), "{t}");
    }

    #[test]
    fn msiexec_says_how_it_ended() {
        // (a failure in the blink of an eye is no hand-over)
        let steps = |last: u64| vec![(0, true, vec![p(100, 1, "msiexec.exe")]), (last, true, vec![])];
        for last in [300, 5_000] {
            let (end, _, t) = play_msi(steps(last), false, None, Some(1603));
            assert_eq!(end, End::Installer(1603));
            assert!(t < last + 500, "{t}");
            assert_eq!(play_msi(steps(last), false, None, Some(1602)).0, End::Kept);
        }
        assert_eq!(play_msi(steps(300), false, None, Some(1605)).0, End::Installer(1605));
        // success is still proved by the entry going
        assert_eq!(play_msi(steps(5_000), false, None, Some(3010)).0, End::Kept);
        let gone = vec![(0, true, vec![p(100, 1, "msiexec.exe")]), (5_000, false, vec![])];
        assert_eq!(play_msi(gone, false, None, Some(1641)).0, End::Done);
        assert!(is_msiexec(r"%SystemRoot%\System32\msiexec.exe") && is_msiexec("MsiExec.exe"));
        assert!(!is_msiexec(r"C:\x\notmsiexec.exe") && !is_msiexec(r"C:\msiexec\uninst.exe"));
    }

    #[test]
    fn handed_over_waits_for_the_entry_or_next() {
        let (end, seen, _) = play(vec![(0, true, vec![]), (90_000, false, vec![])], false, None);
        assert_eq!((end, seen), (End::Done, vec![At::Open, At::Handed]));
        let (end, _, _) = play(vec![(0, true, vec![])], false, Some(20_000));
        assert_eq!(end, End::Left);
        // a cold Steam goes on running: its processes say nothing
        let steam = vec![p(100, 1, "steam.exe")];
        let (end, seen, t) = play(vec![(0, true, steam.clone()), (8_000, false, steam)], true, None);
        assert_eq!((end, seen), (End::Done, vec![At::Handed]));
        assert!(t < 9_000);
    }

    #[test]
    fn the_tree_takes_children_of_what_just_ended_only() {
        let t: HashSet<u32> = [100].into();
        let procs = [p(200, 100, "a.exe"), p(201, 200, "b.exe"), p(202, 5, "c.exe"), p(203, 200, "chrome.exe")];
        let now = grow(&t, &procs);
        assert_eq!(now, [200, 201].into());
        // 100 ended a round ago: a new process with that parent id is someone else's
        assert_eq!(grow(&now, &[p(300, 100, "x.exe")]), HashSet::new());
    }

    #[test]
    fn the_admin_line_names_exactly_one_key() {
        assert_eq!(delete_script(Root::Machine, r"Foo\..\Bar").unwrap_err().code(), "refused");
        let s = delete_script(Root::Machine32, "A'b").unwrap();
        assert!(s.contains("65,39,98))") && !s.contains("A'b"), "{s}");
        assert!(delete_script(Root::User, "x").is_err() && delete_script(Root::Machine, "").is_err());
    }
}
