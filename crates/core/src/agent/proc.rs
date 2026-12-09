//! Running a program for the Agent (read-only commands, COMMAND cards): stdout and stderr captured as they
//! come, stopped on request, after a stretch without output, or past a total time. On Windows the process
//! goes into a Job object (kill on close), so stopping it ends everything it started (PowerShell's
//! children too); no console window. Elsewhere only the process itself is killed (tests).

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
pub fn run(mut cmd: Command, limits: Limits, stop: &AtomicBool, on: &mut dyn FnMut(&[u8])) -> std::io::Result<Outcome> {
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
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => {
                on(&chunk);
                last = Instant::now();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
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

/// Text of a program's output: UTF-8, else Windows' ANSI code page would be a guess; lossy UTF-8 it is.
pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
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

/// PowerShell's `-EncodedCommand` argument: the script as UTF-16LE in base64 (no quoting at all). Output as
/// UTF-8.
pub fn powershell(script: &str) -> Command {
    let full = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8\n$ProgressPreference='SilentlyContinue'\n{script}"
    );
    let bytes: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &base64(&bytes)]);
    c
}

fn base64(bytes: &[u8]) -> String {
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
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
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
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )?;
                Ok(job)
            }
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
        let idle = Limits { idle: Some(Duration::from_millis(300)), total: None };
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

        let total = Limits { idle: None, total: Some(Duration::from_millis(200)) };
        let o =
            run(sh("while true; do echo x; sleep 0.05; done"), total, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(o.killed, Some(Killed::Timeout));
    }
}
