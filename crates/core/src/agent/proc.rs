//! Running a program for the Agent (read-only commands, COMMAND cards): stdout and stderr captured as they
//! come, stopped on request, after a stretch without output, or past a total time. On Windows the process
//! goes into a Job object (kill on close), so stopping it ends everything it started (PowerShell's
//! children too); no console window. With [`Limits::wait_children`] a run ends when everything it started has
//! (PowerShell doesn't wait for window programs, such as an uninstaller). Elsewhere only the process itself is killed (tests).

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Killed {
    /// Stop asked for.
    Stopped,
    /// No output for the idle limit.
    Idle,
    /// Past the total limit.
    Timeout,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub idle: Option<Duration>,
    pub total: Option<Duration>,
    /// The program's own end isn't the end: wait for what it started too (Windows). What still runs at a
    /// limit is left alone; a stop ends it. Off: whatever it left behind is ended with it.
    pub wait_children: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// None when it was killed or ended by a signal.
    pub code: Option<i32>,
    pub killed: Option<Killed>,
}

/// Windows `CREATE_NO_WINDOW`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs `cmd` (stdin closed), handing output chunks to `on` as they come.
pub fn run(cmd: Command, limits: Limits, stop: &AtomicBool, on: &mut dyn FnMut(&[u8])) -> std::io::Result<Outcome> {
    run_ticking(cmd, limits, stop, on, &mut || {})
}

/// [`run`], calling `tick` between chunks and at least every 50 ms.
pub fn run_ticking(
    mut cmd: Command,
    limits: Limits,
    stop: &AtomicBool,
    on: &mut dyn FnMut(&[u8]),
    tick: &mut dyn FnMut(),
) -> std::io::Result<Outcome> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    #[cfg(windows)]
    let job = win::Job::new().and_then(|j| j.assign(&child).map(|()| j)).ok();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let mut readers = Vec::new();
    for pipe in [
        child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        child.stderr.take().map(|p| Box::new(p) as _),
    ]
    .into_iter()
    .flatten()
    {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut pipe = pipe;
            let mut buf = vec![0u8; 8192];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let start = Instant::now();
    let mut last = Instant::now();
    let mut killed = None;
    let kill = |child: &mut std::process::Child| {
        #[cfg(windows)]
        if let Some(j) = &job {
            j.terminate();
        }
        let _ = child.kill();
    };
    let mut exited = None;
    loop {
        tick();
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => {
                on(&chunk);
                last = Instant::now();
                // a program that never pauses is still stopped
                if !stop.load(Ordering::SeqCst) {
                    continue;
                }
            }
            // output closed: what is left is waiting for the end
            Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(5)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(st) = child.try_wait()? {
            exited = Some(st);
            // the pipes may stay open in a grandchild: drain what comes soon, then go
            let t = Instant::now();
            while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
                on(&chunk);
                if t.elapsed() > Duration::from_secs(1) {
                    break;
                }
            }
            break;
        }
        let why = if stop.load(Ordering::SeqCst) {
            Some(Killed::Stopped)
        } else if limits.idle.is_some_and(|d| last.elapsed() >= d) {
            Some(Killed::Idle)
        } else if limits.total.is_some_and(|d| start.elapsed() >= d) {
            Some(Killed::Timeout)
        } else {
            None
        };
        if let Some(w) = why {
            killed = Some(w);
            kill(&mut child);
            break;
        }
    }
    #[cfg(windows)]
    if let (Some(_), true, Some(job)) = (exited, limits.wait_children, &job) {
        last = Instant::now();
        while job.active() > 0 {
            tick();
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => {
                    on(&chunk);
                    last = Instant::now();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if stop.load(Ordering::SeqCst) {
                killed = Some(Killed::Stopped);
                job.terminate();
                break;
            }
            if limits.idle.is_some_and(|d| last.elapsed() >= d) || limits.total.is_some_and(|d| start.elapsed() >= d) {
                job.let_go();
                break;
            }
        }
    }
    if killed.is_some() {
        // what was already written still counts
        while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            on(&chunk);
        }
    }
    let status = match exited {
        Some(s) => s,
        None => child.wait()?,
    };
    #[cfg(windows)]
    drop(job);
    Ok(Outcome { code: if killed.is_some() { None } else { status.code() }, killed })
}

/// Text of a program's output: UTF-8, else Windows' ANSI code page would be a guess; lossy UTF-8 it is. The
/// CLIXML PowerShell still ends with after a `throw` becomes its message.
pub fn text(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    if s.contains("#< CLIXML") {
        plain(&s)
    } else {
        s.into_owned()
    }
}

fn plain(s: &str) -> String {
    let mut out = String::new();
    for line in s.lines().filter(|l| l.trim() != "#< CLIXML") {
        let Some((before, xml)) = line.split_once("<Objs ") else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        out.push_str(before);
        let parts = xml.split("<S S=\"Error\">").skip(1).filter_map(|p| p.split_once("</S>"));
        let all: String = parts.map(|(t, _)| t).collect();
        let all = all.replace("_x000D_", "").replace("_x000A_", "\n");
        let all = all.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
        // the message, without PowerShell's "At line:…" and "+ …" below it
        for l in
            all.lines().take_while(|l| !l.starts_with('+') && !l.starts_with("At line:") && !l.starts_with("所在位置"))
        {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// `cmd /u` output: UTF-16LE.
pub fn text_utf16(bytes: &[u8]) -> String {
    let (units, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|b| u16::from_le_bytes(*b)).collect();
    String::from_utf16_lossy(&units)
}

/// The last `max` bytes of `s` (on a char boundary), with a leading "…" when cut.
pub fn tail(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut at = s.len() - max;
    while !s.is_char_boundary(at) {
        at += 1;
    }
    format!("…{}", &s[at..])
}

/// Around a script: output as UTF-8, and errors as their own one line each. (With `-EncodedCommand` and a
/// piped stderr PowerShell writes CLIXML, ten lines of it per error, and the cause drowns.) After 20 errors
/// only every 500th. The exit code stays PowerShell's: 1 when the last statement failed.
const PRE: &str = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8
$ProgressPreference='SilentlyContinue'
$global:djOk=$true;$global:djN=0
. {
";
const POST: &str = r#"
$global:djOk=$?
} 2>&1 3>&1 6>&1 | ForEach-Object {
 if($_ -is [System.Management.Automation.ErrorRecord]){
  if($_.FullyQualifiedErrorId -like 'NativeCommandError*'){[Console]::Error.WriteLine("$_")}
  else{$global:djN++;if($global:djN -le 20 -or $global:djN%500 -eq 0){[Console]::Error.WriteLine("$_")}}
 }
 elseif($_ -is [System.Management.Automation.WarningRecord]){[Console]::Error.WriteLine("$_")}
 elseif($_ -is [System.Management.Automation.InformationRecord]){"$_"}
 else{$_}
}
if($global:djN -gt 20){[Console]::Error.WriteLine("(errors: $($global:djN))")}
if(!$global:djOk){exit 1}"#;

/// PowerShell's `-EncodedCommand` argument: the script as UTF-16LE in base64 (no quoting at all).
pub fn powershell(script: &str) -> Command {
    let full = format!("{PRE}{script}{POST}");
    let bytes: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    // by full path: never a `powershell.exe` that happens to sit in the app's or the current folder
    let exe = std::env::var("SystemRoot").map(|r| format!(r"{r}\System32\WindowsPowerShell\v1.0\powershell.exe"));
    let mut c = Command::new(exe.unwrap_or_else(|_| "powershell.exe".into()));
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &base64(&bytes)]);
    c
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (whole, rest) = bytes.as_chunks::<3>();
    for c in whole {
        let n = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
        for i in (0..4).rev() {
            out.push(T[(n >> (i * 6) & 63) as usize] as char);
        }
    }
    match rest {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(T[(n >> 18 & 63) as usize] as char);
            out.push(T[(n >> 12 & 63) as usize] as char);
            out.push_str("==");
        }
        [a, b] => {
            let n = (*a as u32) << 16 | (*b as u32) << 8;
            out.push(T[(n >> 18 & 63) as usize] as char);
            out.push(T[(n >> 12 & 63) as usize] as char);
            out.push(T[(n >> 6 & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A Job object that kills its processes when closed.
    pub struct Job(HANDLE);

    // SAFETY: a job handle may be used from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> windows::core::Result<Job> {
            // SAFETY: plain Win32 calls on a handle we own.
            unsafe {
                let h = CreateJobObjectW(None, None)?;
                let job = Job(h);
                job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
                Ok(job)
            }
        }

        fn limit(&self, flags: JOB_OBJECT_LIMIT) -> windows::core::Result<()> {
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = flags;
            // SAFETY: our own job handle; `info` is the struct this class takes.
            unsafe {
                SetInformationJobObject(
                    self.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            }
        }

        /// Processes still running in the job (0 when it can't be told).
        pub fn active(&self) -> u32 {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: our own job handle; `info` is the struct this class fills.
            let r = unsafe {
                QueryInformationJobObject(
                    Some(self.0),
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut _,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    None,
                )
            };
            r.map_or(0, |()| info.ActiveProcesses)
        }

        /// What still runs in the job outlives it.
        pub fn let_go(&self) {
            let _ = self.limit(JOB_OBJECT_LIMIT(0));
        }

        /// Puts the child in the job. PowerShell takes a moment to start, well before it could start
        /// children of its own, so assigning right after the spawn catches the whole tree.
        pub fn assign(&self, child: &std::process::Child) -> windows::core::Result<()> {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: the child's handle is valid while `child` lives.
            unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())) }
        }

        pub fn terminate(&self) {
            // SAFETY: our own job handle.
            let _ = unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closed once; KILL_ON_JOB_CLOSE ends whatever is left in it.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // `dir` as PowerShell wants it: UTF-16LE
        let b: Vec<u8> = "dir".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(base64(&b), "ZABpAHIA");
    }

    #[test]
    fn tails_and_utf16() {
        assert_eq!(tail("abcdef", 10), "abcdef");
        assert_eq!(tail("abcdef", 3), "…def");
        assert_eq!(tail("一二三", 4), "…三");
        let b: Vec<u8> = "C:\\名字".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text_utf16(&b), "C:\\名字");
    }

    /// Errors come as their message, the exit code says whether the last statement worked, and the way the
    /// Agent is told to delete a folder takes files whose rights allow reading only.
    #[cfg(windows)]
    #[test]
    fn powershell_errors_are_plain() {
        let ps = |s: &str| {
            let mut out = Vec::new();
            let o = run(powershell(s), Limits::default(), &AtomicBool::new(false), &mut |b| out.extend_from_slice(b));
            (o.unwrap().code, text(&out))
        };
        let (code, out) = ps(r"Remove-Item -LiteralPath 'C:\nope 1'; Write-Host hi; 'out'");
        assert_eq!(code, Some(0), "{out}");
        assert!(out.contains(r"C:\nope 1") && out.contains("hi") && out.contains("out"), "{out}");
        let (code, out) = ps("1/0; 'went on'; throw '没删干净'");
        assert_eq!(code, Some(1), "{out}");
        assert!(out.contains("went on") && out.contains("没删干净"), "{out}");
        for s in [&out, &ps(r"Remove-Item 'C:\nope 1'").1] {
            assert!(!s.contains("CLIXML") && !s.contains("<Objs") && !s.contains("CategoryInfo"), "{s}");
        }
        assert_eq!(ps(r"Remove-Item 'C:\nope 1'").0, Some(1));
        assert_eq!(ps("exit 3").0, Some(3));
        let (_, out) = ps(r"1..600 | ForEach-Object { Remove-Item C:\none$_ }");
        assert!(out.contains("(errors: 600)") && out.lines().count() < 30, "{out}");

        let t = crate::testutil::TempDir::new("proc-rd");
        let dir = t.path().join("old build");
        let file = dir.join("a.dll");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, b"x").unwrap();
        let (d, f) = (dir.display(), file.display());
        let (code, out) = ps(&format!(
            "$me=[Security.Principal.WindowsIdentity]::GetCurrent().Name; icacls '{d}' /grant \"${{me}}:F\" | Out-Null; \
             icacls '{f}' /inheritance:r /grant:r \"${{me}}:RX\" | Out-Null; \
             cmd /c rd /s /q \"{d}\"; if (Test-Path -LiteralPath \"{d}\") {{ throw '没删干净' }}"
        ));
        assert_eq!((code, dir.exists()), (Some(0), false), "{out}");
    }

    /// A window program PowerShell doesn't wait for is seen to its end (and ended by a stop).
    #[cfg(windows)]
    #[test]
    fn waits_for_what_it_started() {
        let dir = crate::testutil::TempDir::new("proc-children");
        let mark = dir.path().join("done.txt");
        let script = format!(
            "Start-Process -WindowStyle Hidden powershell.exe -ArgumentList '-NoProfile','-Command',\
             'Start-Sleep 2; Set-Content -LiteralPath ''{}'' -Value ok'; 'started'",
            mark.display()
        );
        let limits = Limits { idle: Some(Duration::from_secs(60)), wait_children: true, ..Default::default() };
        let mut out = Vec::new();
        let o = run(powershell(&script), limits, &AtomicBool::new(false), &mut |b| out.extend_from_slice(b)).unwrap();
        assert_eq!(o, Outcome { code: Some(0), killed: None });
        assert!(text(&out).contains("started") && mark.exists(), "{}", text(&out));
        std::fs::remove_file(&mark).unwrap();

        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let o = run(powershell(&script), limits, &stop, &mut |_| s.store(true, Ordering::SeqCst)).unwrap();
        assert_eq!(o.killed, Some(Killed::Stopped));
        std::thread::sleep(Duration::from_secs(3));
        assert!(!mark.exists(), "stopped, and still it ran on");
    }

    #[cfg(unix)]
    #[test]
    fn output_exit_idle_stop() {
        let sh = |s: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", s]);
            c
        };
        let mut out = Vec::new();
        let o = run(sh("echo hi; echo err >&2; exit 3"), Limits::default(), &AtomicBool::new(false), &mut |b| {
            out.extend_from_slice(b)
        })
        .unwrap();
        assert_eq!(o, Outcome { code: Some(3), killed: None });
        let s = text(&out);
        assert!(s.contains("hi") && s.contains("err"), "{s}");

        let t = Instant::now();
        let idle = Limits { idle: Some(Duration::from_millis(300)), ..Default::default() };
        let mut out = Vec::new();
        let o = run(sh("echo first; sleep 5; echo never"), idle, &AtomicBool::new(false), &mut |b| {
            out.extend_from_slice(b)
        })
        .unwrap();
        assert_eq!(o.killed, Some(Killed::Idle));
        assert!(t.elapsed() < Duration::from_secs(3));
        assert_eq!(text(&out).trim(), "first");

        let stop = AtomicBool::new(true);
        let o = run(sh("sleep 5"), Limits::default(), &stop, &mut |_| {}).unwrap();
        assert_eq!(o, Outcome { code: None, killed: Some(Killed::Stopped) });

        let total = Limits { total: Some(Duration::from_millis(200)), ..Default::default() };
        let o =
            run(sh("while true; do echo x; sleep 0.05; done"), total, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(o.killed, Some(Killed::Timeout));
    }
}
