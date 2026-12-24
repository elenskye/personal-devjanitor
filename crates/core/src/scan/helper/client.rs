//! The UI's end: one function per request over any byte stream, and [`HelperClient`], the running helper.

use super::protocol::{proto, read_response, remote_error, write_request, Request, Response};
#[cfg(windows)]
use super::win;
use crate::agent::proc;
use crate::clean::run::Outcome as Cleaned;
use crate::error::{Error, Result};
use crate::relocate::{Moved, Order, Progress as Moving};
use crate::scan::{mft, Entry, Progress};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// UI side of one scan. Outer error: transport / protocol (the connection is unusable); inner error:
/// the helper reported a failure and is ready for the next request. Once `cancel` is set, the helper
/// is told to stop and what still arrives is dropped; the inner result is then [`Error::Cancelled`].
pub fn client_scan(
    r: &mut dyn Read,
    w: &mut dyn Write,
    letter: char,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Entry),
    progress: &mut dyn FnMut(Progress),
) -> Result<Result<mft::Stats>> {
    write_request(w, &Request::Scan { letter })?;
    let mut cancelled = false;
    loop {
        if !cancelled && cancel.load(Ordering::Relaxed) {
            write_request(w, &Request::Cancel)?;
            cancelled = true;
        }
        match read_response(r)? {
            None => return Err(proto("helper closed the pipe during a scan")),
            Some(Response::Progress(_) | Response::Entries(_)) if cancelled => {}
            Some(Response::Progress(p)) => progress(p),
            Some(Response::Entries(list)) => list.into_iter().for_each(&mut *sink),
            Some(Response::Done(_) | Response::Error { .. }) if cancelled => return Ok(Err(Error::Cancelled)),
            Some(Response::Done(stats)) => return Ok(Ok(stats)),
            Some(Response::Error { code, message }) => return Ok(Err(remote_error(&code, message))),
            Some(_) => return Err(proto("not an answer to a scan")),
        }
    }
}

/// UI side of one clean (errors as in [`client_scan`]). Once `stop` is set the helper deletes no more and
/// answers with what it did ([`Cleaned::stopped`]); set from the start, it is not asked at all.
pub fn client_clean(
    r: &mut dyn Read,
    w: &mut dyn Write,
    letter: char,
    rule: &str,
    targets: &[String],
    stop: &AtomicBool,
) -> Result<Result<Cleaned>> {
    if stop.load(Ordering::Relaxed) {
        return Ok(Ok(Cleaned { stopped: true, ..Cleaned::default() }));
    }
    write_request(w, &Request::Clean { letter, rule: rule.to_owned(), targets: targets.to_vec() })?;
    let mut asked = false;
    loop {
        if !asked && stop.load(Ordering::Relaxed) {
            write_request(w, &Request::Cancel)?;
            asked = true;
        }
        match read_response(r)? {
            None => return Err(proto("helper closed the pipe during a clean")),
            Some(Response::Output(b)) if b.is_empty() => {}
            Some(Response::Cleaned(c)) => return Ok(Ok(c)),
            Some(Response::Error { code, message }) => return Ok(Err(remote_error(&code, message))),
            Some(_) => return Err(proto("not an answer to a clean")),
        }
    }
}

/// UI side of one run (errors as in [`client_scan`]). Once `stop` is set the helper ends the process tree.
pub fn client_run(
    r: &mut dyn Read,
    w: &mut dyn Write,
    script: &str,
    stop: &AtomicBool,
    on: &mut dyn FnMut(&[u8]),
) -> Result<Result<proc::Outcome>> {
    write_request(w, &Request::Run { script: script.to_owned() })?;
    let mut asked = false;
    loop {
        if !asked && stop.load(Ordering::Relaxed) {
            write_request(w, &Request::Cancel)?;
            asked = true;
        }
        match read_response(r)? {
            None => return Err(proto("helper closed the pipe during a command")),
            Some(Response::Output(b)) if b.is_empty() => {}
            Some(Response::Output(b)) => on(&b),
            Some(Response::Exit(o)) => return Ok(Ok(o)),
            Some(Response::Error { code, message }) => return Ok(Err(remote_error(&code, message))),
            Some(_) => return Err(proto("not an answer to a command")),
        }
    }
}

/// UI side of one move (errors as in [`client_scan`]; `refused`: why it didn't, nothing changed).
pub fn client_move(
    r: &mut dyn Read,
    w: &mut dyn Write,
    order: &Order,
    stop: &AtomicBool,
    on: &mut dyn FnMut(Moving),
) -> Result<Result<Moved>> {
    write_request(w, &Request::Move(order.clone()))?;
    let mut asked = false;
    loop {
        if !asked && stop.load(Ordering::Relaxed) {
            write_request(w, &Request::Cancel)?;
            asked = true;
        }
        match read_response(r)? {
            None => return Err(proto("helper closed the pipe during a move")),
            Some(Response::Moving(p)) => on(p),
            Some(Response::Moved(m)) => return Ok(Ok(m)),
            Some(Response::Error { code, message }) => return Ok(Err(remote_error(&code, message))),
            Some(_) => return Err(proto("not an answer to a move")),
        }
    }
}

// ---- the running helper ----

/// The UI's connection to a running helper. Reused for every scan while the app runs; dropping it
/// tells the helper to quit.
pub struct HelperClient {
    #[cfg(windows)]
    pub(super) inner: win::Client,
    pub(super) broken: bool,
}

// The app keeps the client in shared state and scans on a worker thread.
const _: () = {
    const fn send<T: Send>() {}
    send::<HelperClient>();
};

impl HelperClient {
    /// Starts the helper through UAC (`runas`) and waits for it to connect. The user refusing the
    /// prompt is [`Error::UacDenied`]. `owner`: the app window's HWND, so the prompt comes up in front of
    /// and attached to it.
    pub fn start(owner: Option<isize>) -> Result<HelperClient> {
        #[cfg(windows)]
        {
            Ok(HelperClient { inner: win::Client::start_elevated(owner)?, broken: false })
        }
        #[cfg(not(windows))]
        {
            let _ = owner;
            Err(Error::Helper("the scan helper runs on Windows only".into()))
        }
    }

    /// Starts `exe`, which honours `--scan-helper <pipe>` (the `scancheck` example runs itself), as helper
    /// without UAC (tests, CI: the caller is already admin).
    pub fn start_unelevated_with(exe: &std::path::Path) -> Result<HelperClient> {
        #[cfg(windows)]
        {
            Ok(HelperClient { inner: win::Client::start_plain(exe)?, broken: false })
        }
        #[cfg(not(windows))]
        {
            let _ = exe;
            Err(Error::Helper("the scan helper runs on Windows only".into()))
        }
    }

    /// The app's helper: the one in `slot`, or a new one (UAC) when there is none or it broke.
    pub fn ensure(slot: &mut Option<HelperClient>, owner: Option<isize>) -> Result<&mut HelperClient> {
        if slot.as_ref().is_none_or(HelperClient::is_broken) {
            *slot = None; // a broken one goes first (its drop reaps the old process)
            *slot = Some(HelperClient::start(owner)?);
        }
        Ok(slot.as_mut().expect("set above"))
    }

    /// The connection failed earlier; start a new helper.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Reads drive `letter`'s $MFT in the helper. Errors the helper reports (e.g. [`Error::Ntfs`],
    /// [`Error::Cancelled`] after `cancel` was set) leave the client usable; transport errors mark it
    /// broken.
    pub fn scan(
        &mut self,
        letter: char,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(Entry),
        progress: &mut dyn FnMut(Progress),
    ) -> Result<mft::Stats> {
        if self.broken {
            return Err(proto("the helper connection is closed"));
        }
        #[cfg(windows)]
        let res = {
            let (mut r, mut w) = (self.inner.pipe(), self.inner.pipe());
            client_scan(&mut r, &mut w, letter, cancel, sink, progress)
        };
        #[cfg(not(windows))]
        let res: Result<Result<mft::Stats>> = {
            let _ = (letter, cancel, sink, progress);
            Err(proto("the scan helper runs on Windows only"))
        };
        self.settle(res)
    }

    /// Cleans the places of admin rule `rule` in the helper. Errors as for [`scan`](Self::scan).
    pub fn clean(&mut self, letter: char, rule: &str, targets: &[String], stop: &AtomicBool) -> Result<Cleaned> {
        if self.broken {
            return Err(proto("the helper connection is closed"));
        }
        #[cfg(windows)]
        let res = {
            let (mut r, mut w) = (self.inner.pipe(), self.inner.pipe());
            client_clean(&mut r, &mut w, letter, rule, targets, stop)
        };
        #[cfg(not(windows))]
        let res: Result<Result<Cleaned>> = {
            let _ = (letter, rule, targets, stop);
            Err(proto("the scan helper runs on Windows only"))
        };
        self.settle(res)
    }

    /// Runs an approved admin command in the helper. Errors as for [`scan`](Self::scan).
    pub fn run(&mut self, script: &str, stop: &AtomicBool, on: &mut dyn FnMut(&[u8])) -> Result<proc::Outcome> {
        if self.broken {
            return Err(proto("the helper connection is closed"));
        }
        #[cfg(windows)]
        let res = {
            let (mut r, mut w) = (self.inner.pipe(), self.inner.pipe());
            client_run(&mut r, &mut w, script, stop, on)
        };
        #[cfg(not(windows))]
        let res: Result<Result<proc::Outcome>> = {
            let _ = (script, stop, on);
            Err(proto("the scan helper runs on Windows only"))
        };
        self.settle(res)
    }

    /// Moves a program's folder in the helper. Errors as for [`scan`](Self::scan).
    pub fn relocate(&mut self, order: &Order, stop: &AtomicBool, on: &mut dyn FnMut(Moving)) -> Result<Moved> {
        if self.broken {
            return Err(proto("the helper connection is closed"));
        }
        #[cfg(windows)]
        let res = {
            let (mut r, mut w) = (self.inner.pipe(), self.inner.pipe());
            client_move(&mut r, &mut w, order, stop, on)
        };
        #[cfg(not(windows))]
        let res: Result<Result<Moved>> = {
            let _ = (order, stop, on);
            Err(proto("the scan helper runs on Windows only"))
        };
        self.settle(res)
    }

    /// An outer error: the connection is unusable from here on. (A request refused before it was sent
    /// leaves it as it was.)
    fn settle<T>(&mut self, res: Result<Result<T>>) -> Result<T> {
        res.unwrap_or_else(|e| {
            self.broken |= !matches!(e, Error::Refused(_));
            Err(e)
        })
    }
}

impl Drop for HelperClient {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.inner.quit(!self.broken);
    }
}
