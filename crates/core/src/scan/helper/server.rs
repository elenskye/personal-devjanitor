//! The elevated end: the request loop, the four jobs and the helper's `main`; also what the app calls
//! directly when it runs elevated itself ([`is_elevated`], [`run_here`]).

use super::protocol::{error_response, proto, read_request, write_response, Request, Response, BATCH};
#[cfg(windows)]
use super::{
    names::parse_pipe_name,
    protocol::{read_hello, write_hello},
    win,
};
use crate::agent::proc;
use crate::clean::run::Outcome as Cleaned;
use crate::error::{Error, Result};
use crate::relocate::{Fail, Moved, Order, Progress as Moving};
use crate::scan::{mft, Entry, Progress, ReadAt};
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A silent run, and a clean, say they are there this often (the UI can only ask them to stop between frames).
const HEARTBEAT: Duration = Duration::from_millis(200);
/// An admin command is stopped after this long without output (DISM can be silent for minutes).
pub const RUN_IDLE: Duration = Duration::from_secs(15 * 60);

/// What the helper runs for one `scan` request (the real one opens the volume and reads its $MFT).
/// Set `cancel` → stop soon (any error; the helper reports `cancelled`).
pub type ScanFn<'a> =
    dyn FnMut(char, &AtomicBool, &mut dyn FnMut(Entry), &mut dyn FnMut(Progress)) -> Result<mft::Stats> + 'a;

/// What the helper runs for one `clean` request: drive letter, rule id, paths below the drive root, and a
/// question to ask before each delete (true = stop now).
pub type CleanFn<'a> = dyn FnMut(char, &str, &[String], &mut dyn FnMut() -> bool) -> Result<Cleaned> + 'a;

/// What the helper runs for one `run` request: the script, a stop flag, output chunks, and a tick that is
/// called many times a second whether or not there is output.
pub type RunFn<'a> =
    dyn FnMut(&str, &AtomicBool, &mut dyn FnMut(&[u8]), &mut dyn FnMut()) -> std::io::Result<proc::Outcome> + 'a;

/// What the helper runs for one `move` request; the callback gets progress.
pub type MoveFn<'a> = dyn FnMut(&Order, &AtomicBool, &mut dyn FnMut(Moving)) -> std::result::Result<Moved, Fail> + 'a;

/// The helper's four jobs.
pub struct Work<'a> {
    pub scan: &'a mut ScanFn<'a>,
    pub clean: &'a mut CleanFn<'a>,
    pub run: &'a mut RunFn<'a>,
    pub relocate: &'a mut MoveFn<'a>,
}

/// A volume whose reads fail once `cancel` is set: how a running $MFT read is stopped.
pub struct Cancelable<'a, R> {
    pub inner: R,
    pub cancel: &'a AtomicBool,
}

impl<R: ReadAt> ReadAt for Cancelable<'_, R> {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        self.inner.read_at(offset, buf)
    }
}

/// Helper side after the hello: answers requests until `quit` or EOF. Errors = the connection is gone
/// or broke the protocol. `pending`: a frame from the UI is waiting to be read (polled during a job).
pub fn serve(r: &mut dyn Read, w: &mut dyn Write, work: &mut Work, pending: &mut dyn FnMut() -> bool) -> Result<()> {
    loop {
        let letter = match read_request(r)? {
            None | Some(Request::Quit) => return Ok(()),
            Some(Request::Cancel) => continue, // what it was meant for has ended already
            Some(Request::Run { script }) => {
                if serve_run(r, w, &script, work.run, pending)? {
                    return Ok(());
                }
                continue;
            }
            Some(Request::Move(order)) => {
                if serve_move(r, w, &order, work.relocate, pending)? {
                    return Ok(());
                }
                continue;
            }
            Some(Request::Clean { letter, rule, targets }) => {
                if serve_clean(r, w, (letter, &rule, &targets), work.clean, pending)? {
                    return Ok(());
                }
                continue;
            }
            Some(Request::Scan { letter }) => letter,
        };
        if !letter.is_ascii_uppercase() {
            let e = Error::Refused(format!("not a drive letter: {letter:?}"));
            write_response(w, &error_response(&e))?;
            continue;
        }
        // Both callbacks write to `w`; the first write error is kept and stops further output.
        let out = RefCell::new(Out { w: &mut *w, batch: Vec::with_capacity(BATCH), err: None });
        let cancel = AtomicBool::new(false);
        // Set when the UI said `quit` (or hung up) during the scan; a protocol error is kept in `out`.
        let quit = Cell::new(false);
        let result = (work.scan)(
            letter,
            &cancel,
            &mut |e| {
                let mut o = out.borrow_mut();
                if o.err.is_none() {
                    o.batch.push(e);
                    if o.batch.len() >= BATCH {
                        o.flush();
                    }
                }
            },
            &mut |p| {
                let mut o = out.borrow_mut();
                o.send(&Response::Progress(p));
                if o.err.is_none() && !cancel.load(Ordering::Relaxed) && pending() {
                    match read_request(r) {
                        Ok(Some(Request::Cancel)) => {}
                        Ok(None | Some(Request::Quit)) => quit.set(true),
                        Ok(Some(_)) => o.err = Some(proto("another request during a scan")),
                        Err(e) => o.err = Some(e),
                    }
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        let mut o = out.into_inner();
        o.flush();
        if let Some(e) = o.err {
            return Err(e);
        }
        let end = match result {
            Ok(stats) => Response::Done(stats),
            Err(_) if cancel.load(Ordering::Relaxed) => error_response(&Error::Cancelled),
            Err(e) => error_response(&e),
        };
        write_response(o.w, &end)?;
        if quit.get() {
            return Ok(());
        }
    }
}

/// One `clean`: a heartbeat while it deletes, stopped by `cancel`, `quit` or a UI that went away. True: the UI
/// wants the helper gone.
fn serve_clean(
    r: &mut dyn Read,
    w: &mut dyn Write,
    (letter, rule, targets): (char, &str, &[String]),
    clean: &mut CleanFn,
    pending: &mut dyn FnMut() -> bool,
) -> Result<bool> {
    let (mut stop, mut quit) = (false, false);
    let mut sent = Instant::now();
    let mut out = Out { w: &mut *w, batch: Vec::new(), err: None };
    let result = clean(letter, rule, targets, &mut || {
        if sent.elapsed() >= HEARTBEAT {
            out.send(&Response::Output(Vec::new()));
            sent = Instant::now();
        }
        if !stop && out.err.is_none() && pending() {
            match read_request(r) {
                Ok(Some(Request::Cancel)) => {}
                Ok(None | Some(Request::Quit)) => quit = true,
                Ok(Some(_)) => out.err = Some(proto("another request during a clean")),
                Err(e) => out.err = Some(e),
            }
            stop = true;
        }
        stop |= out.err.is_some();
        stop
    });
    if let Some(e) = out.err {
        return Err(e);
    }
    let end = match result {
        Ok(c) => Response::Cleaned(c),
        Err(e) => error_response(&e),
    };
    write_response(out.w, &end)?;
    Ok(quit)
}

/// One `run`: output as it comes, a heartbeat while there is none, stopped by `cancel`, `quit` or a UI that
/// went away. True: the UI wants the helper gone.
fn serve_run(
    r: &mut dyn Read,
    w: &mut dyn Write,
    script: &str,
    run: &mut RunFn,
    pending: &mut dyn FnMut() -> bool,
) -> Result<bool> {
    let stop = AtomicBool::new(false);
    let quit = Cell::new(false);
    let sent = Cell::new(Instant::now());
    let out = RefCell::new(Out { w: &mut *w, batch: Vec::new(), err: None });
    let send = |bytes: &[u8]| {
        let mut o = out.borrow_mut();
        o.send(&Response::Output(bytes.to_vec()));
        sent.set(Instant::now());
        if o.err.is_some() {
            stop.store(true, Ordering::SeqCst);
        }
    };
    let result = run(script, &stop, &mut |b| send(b), &mut || {
        if sent.get().elapsed() >= HEARTBEAT {
            send(&[]);
        }
        if !stop.load(Ordering::SeqCst) && pending() {
            match read_request(r) {
                Ok(Some(Request::Cancel)) => {}
                Ok(None | Some(Request::Quit)) => quit.set(true),
                Ok(Some(_)) => out.borrow_mut().err = Some(proto("another request during a run")),
                Err(e) => out.borrow_mut().err = Some(e),
            }
            stop.store(true, Ordering::SeqCst);
        }
    });
    let o = out.into_inner();
    if let Some(e) = o.err {
        return Err(e);
    }
    let end = match result {
        Ok(end) => Response::Exit(end),
        Err(e) => error_response(&Error::Helper(format!("powershell: {e}"))),
    };
    write_response(o.w, &end)?;
    Ok(quit.get())
}

/// One `move`: progress as it goes, stopped by `cancel`, `quit` or a UI that went away (once the new copy has
/// taken over it runs to its end). True: the UI wants the helper gone.
fn serve_move(
    r: &mut dyn Read,
    w: &mut dyn Write,
    order: &Order,
    relocate: &mut MoveFn,
    pending: &mut dyn FnMut() -> bool,
) -> Result<bool> {
    let stop = AtomicBool::new(false);
    let mut quit = false;
    let mut out = Out { w: &mut *w, batch: Vec::new(), err: None };
    let result = relocate(order, &stop, &mut |p| {
        out.send(&Response::Moving(p));
        if out.err.is_none() && pending() {
            match read_request(r) {
                Ok(Some(Request::Cancel)) => {}
                Ok(None | Some(Request::Quit)) => quit = true,
                Ok(Some(_)) => out.err = Some(proto("another request during a move")),
                Err(e) => out.err = Some(e),
            }
            stop.store(true, Ordering::SeqCst);
        }
        if out.err.is_some() {
            stop.store(true, Ordering::SeqCst);
        }
    });
    if let Some(e) = out.err {
        return Err(e);
    }
    let end = match result {
        Ok(m) => Response::Moved(m),
        Err(Fail::Stopped) => error_response(&Error::Cancelled),
        Err(Fail::Failed(why)) => error_response(&Error::Refused(why)),
    };
    write_response(out.w, &end)?;
    Ok(quit)
}

/// The helper's output during one request: pending entries and the first write error.
struct Out<'a> {
    w: &'a mut dyn Write,
    batch: Vec<Entry>,
    err: Option<Error>,
}

impl Out<'_> {
    fn send(&mut self, resp: &Response) {
        if self.err.is_none() {
            self.err = write_response(self.w, resp).err();
        }
    }

    fn flush(&mut self) {
        if !self.batch.is_empty() {
            let batch = std::mem::take(&mut self.batch);
            self.send(&Response::Entries(batch));
        }
    }
}

// ---- helper process ----

/// The helper's `main`: `devjanitor.exe --scan-helper <pipe>`. Returns the process exit code.
pub fn run_helper(pipe_name: &str) -> i32 {
    match helper_main(pipe_name) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("devjanitor scan helper: {e}");
            1
        }
    }
}

#[cfg(windows)]
fn helper_main(pipe_name: &str) -> Result<()> {
    let ui_pid = parse_pipe_name(pipe_name).ok_or_else(|| Error::Refused("not a scan helper pipe".into()))?;
    let pipe = win::open_client(pipe_name, ui_pid)?;
    let (mut r, mut w) = (&pipe, &pipe);
    write_hello(&mut w)?;
    read_hello(&mut r)?;
    serve(
        &mut r,
        &mut w,
        &mut Work {
            scan: &mut |letter, cancel, sink, progress| {
                let mut vol = Cancelable { inner: mft::volume::open(letter)?, cancel };
                mft::read(&mut vol, sink, progress)
            },
            clean: &mut |letter, rule, targets, stop| crate::clean::run::admin_here(letter, rule, targets, stop),
            run: &mut |script, stop, on, tick| run_here(script, stop, on, tick),
            relocate: &mut |order, stop, on| crate::relocate::admin_here(order, stop, on),
        },
        &mut || win::pending(&pipe),
    )
}

#[cfg(not(windows))]
fn helper_main(pipe_name: &str) -> Result<()> {
    let _ = pipe_name;
    Err(Error::Helper("the scan helper runs on Windows only".into()))
}

/// An approved admin command in this (elevated) process: PowerShell from the user folder, stopped by `stop`
/// or after [`RUN_IDLE`] without output.
pub fn run_here(
    script: &str,
    stop: &AtomicBool,
    on: &mut dyn FnMut(&[u8]),
    tick: &mut dyn FnMut(),
) -> std::io::Result<proc::Outcome> {
    let mut cmd = proc::powershell(script);
    if let Some(home) = std::env::var_os("USERPROFILE") {
        cmd.current_dir(home);
    }
    proc::run_ticking(cmd, proc::Limits { idle: Some(RUN_IDLE), total: None, wait_children: true }, stop, on, tick)
}

/// The process runs with an elevated token (UAC "Run as administrator", or UAC off for an admin).
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        win::is_elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}
