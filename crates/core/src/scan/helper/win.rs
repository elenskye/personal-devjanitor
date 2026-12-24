//! The Win32 plumbing: the named pipe at both ends, starting the helper (through UAC), the elevation check.

use super::protocol::{proto, read_hello, write_hello, write_request, Request};
use super::HELPER_ARG;
use crate::error::{Error, Result};
use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::{
    ERROR_CANCELLED, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_TIMEOUT,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_MODE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PeekNamedPipe,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessId, OpenProcessToken, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// From launch to connected (after UAC was answered: ShellExecuteExW returns only then).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const PIPE_BUFFER: u32 = 1 << 20;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn last_error(what: &str) -> Error {
    Error::Helper(format!("{what}: {}", std::io::Error::last_os_error()))
}

fn raw(h: &impl AsRawHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

/// Bytes are waiting in the pipe (no read; a broken pipe counts as waiting: the read then fails).
pub fn pending(pipe: &File) -> bool {
    let mut avail = 0u32;
    // SAFETY: valid pipe handle; only the available-bytes out-pointer is asked for.
    let ok = unsafe { PeekNamedPipe(raw(pipe), None, 0, None, Some(&raw mut avail), None) };
    ok.is_err() || avail > 0
}

pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing; `token` is a live out-pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }.is_err() {
        return false;
    }
    // SAFETY: a fresh token handle we own from here on (closed on drop).
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut elev = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: the buffer is a TOKEN_ELEVATION and its exact size is passed.
    let ok = unsafe {
        GetTokenInformation(
            raw(&token),
            TokenElevation,
            Some((&raw mut elev).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &raw mut len,
        )
    };
    ok.is_ok() && elev.TokenIsElevated != 0
}

/// Helper side: opens the UI's pipe and checks it is served by the UI process named in it.
pub fn open_client(name: &str, ui_pid: u32) -> Result<File> {
    let w = wide(OsStr::new(name));
    // SAFETY: `w` is NUL-terminated and outlives the call. Identification-level impersonation only:
    // the (unelevated) server may not act with this elevated process's token.
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    }
    .map_err(|e| Error::Helper(format!("open pipe: {e}")))?;
    // SAFETY: fresh handle, owned by the File from here on.
    let pipe = unsafe { File::from_raw_handle(h.0) };
    let mut server = 0u32;
    // SAFETY: valid pipe handle, live out-pointer.
    unsafe { GetNamedPipeServerProcessId(raw(&pipe), &raw mut server) }
        .map_err(|e| Error::Helper(format!("pipe server pid: {e}")))?;
    if server != ui_pid {
        return Err(Error::Refused(format!("pipe served by pid {server}, expected {ui_pid}")));
    }
    Ok(pipe)
}

/// The UI's end of the pipe, before a client connected.
pub struct PipeServer {
    name: String,
    pipe: File,
}

impl PipeServer {
    pub fn create(name: &str) -> Result<PipeServer> {
        let w = wide(OsStr::new(name));
        // SAFETY: `w` is NUL-terminated and outlives the call; default security (creator + admins +
        // SYSTEM full control), one instance, and only if no pipe of that name exists yet.
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(w.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                PIPE_BUFFER,
                PIPE_BUFFER,
                0,
                None,
            )
        };
        if h.is_invalid() {
            return Err(last_error("create pipe"));
        }
        // SAFETY: fresh handle, owned by the File from here on.
        Ok(PipeServer { name: name.to_owned(), pipe: unsafe { File::from_raw_handle(h.0) } })
    }

    /// Waits for a client and checks it is process `pid`. `gone` is polled: true = stop waiting.
    pub fn accept(self, pid: u32, gone: &mut dyn FnMut() -> bool, timeout: Duration) -> Result<File> {
        let (tx, rx) = mpsc::channel();
        // HANDLE is not Send; the File outlives the thread (joined on every path below).
        let h = self.pipe.as_raw_handle() as usize;
        let waiter = std::thread::spawn(move || {
            // SAFETY: the handle stays open until this thread is joined; blocking connect.
            let r = unsafe { ConnectNamedPipe(HANDLE(h as *mut _), None) };
            let _ = tx.send(match r {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
                r => r,
            });
        });
        let start = Instant::now();
        let failed = loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(())) => break None,
                Ok(Err(e)) => break Some(Error::Helper(format!("connect: {e}"))),
                Err(mpsc::RecvTimeoutError::Disconnected) => break Some(proto("connect thread ended")),
                Err(mpsc::RecvTimeoutError::Timeout) if gone() => {
                    break Some(proto("the helper exited before connecting"))
                }
                Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() > timeout => {
                    break Some(proto("the helper did not connect in time"))
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        if let Some(e) = failed {
            // Unblock the waiting connect by connecting ourselves; if that fails, a client got
            // there first and the connect has already returned.
            let me = std::process::id();
            let dummy = open_client(&self.name, me);
            let _ = waiter.join();
            drop(dummy);
            return Err(e);
        }
        let _ = waiter.join();
        let mut client = 0u32;
        // SAFETY: valid, connected pipe handle; live out-pointer.
        unsafe { GetNamedPipeClientProcessId(raw(&self.pipe), &raw mut client) }
            .map_err(|e| Error::Helper(format!("pipe client pid: {e}")))?;
        if client != pid {
            return Err(Error::Refused(format!("pipe client is pid {client}, expected {pid}")));
        }
        Ok(self.pipe)
    }
}

enum Proc {
    /// Started through UAC: only a process handle (an unelevated process can't kill it).
    Elevated(OwnedHandle),
    Plain(std::process::Child),
    /// In-process tests: the "helper" is a thread of this process.
    #[cfg(test)]
    Current,
}

impl Proc {
    fn pid(&self) -> u32 {
        match self {
            // SAFETY: valid process handle.
            Proc::Elevated(h) => unsafe { GetProcessId(raw(h)) },
            Proc::Plain(c) => c.id(),
            #[cfg(test)]
            Proc::Current => std::process::id(),
        }
    }

    fn exited(&mut self) -> bool {
        match self {
            // SAFETY: valid process handle; zero timeout = poll.
            Proc::Elevated(h) => (unsafe { WaitForSingleObject(raw(h), 0) }) != WAIT_TIMEOUT,
            Proc::Plain(c) => !matches!(c.try_wait(), Ok(None)),
            #[cfg(test)]
            Proc::Current => false,
        }
    }

    /// Gives the process a moment to exit after `quit`; a plain child is killed after that.
    fn reap(&mut self, wait: Duration) {
        match self {
            Proc::Elevated(h) => {
                // SAFETY: valid process handle.
                let _ = unsafe { WaitForSingleObject(raw(h), wait.as_millis() as u32) };
            }
            Proc::Plain(c) => {
                let end = Instant::now() + wait;
                while matches!(c.try_wait(), Ok(None)) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if matches!(c.try_wait(), Ok(None)) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            #[cfg(test)]
            Proc::Current => {}
        }
    }
}

pub struct Client {
    pipe: File,
    proc: Proc,
}

impl Client {
    pub fn start_elevated(owner: Option<isize>) -> Result<Client> {
        let exe = std::env::current_exe().map_err(|e| Error::io("current exe", e))?;
        let name = super::pipe_name();
        let server = PipeServer::create(&name)?;
        let proc = Proc::Elevated(runas(&exe, &format!("{HELPER_ARG} {name}"), owner)?);
        Client::connect(server, proc)
    }

    pub fn start_plain(exe: &std::path::Path) -> Result<Client> {
        let name = super::pipe_name();
        let server = PipeServer::create(&name)?;
        let child = std::process::Command::new(exe)
            .arg(HELPER_ARG)
            .arg(&name)
            .stdin(std::process::Stdio::null())
            .spawn()
            .map_err(|e| Error::io(exe, e))?;
        Client::connect(server, Proc::Plain(child))
    }

    #[cfg(test)]
    pub fn connect_in_process(server: PipeServer) -> Result<Client> {
        Client::connect(server, Proc::Current)
    }

    fn connect(server: PipeServer, mut proc: Proc) -> Result<Client> {
        let pid = proc.pid();
        let pipe = match server.accept(pid, &mut || proc.exited(), CONNECT_TIMEOUT) {
            Ok(p) => p,
            Err(e) => {
                proc.reap(Duration::ZERO);
                return Err(e);
            }
        };
        let mut client = Client { pipe, proc };
        let (mut r, mut w) = (&client.pipe, &client.pipe);
        if let Err(e) = read_hello(&mut r).and_then(|()| write_hello(&mut w)) {
            client.quit(false);
            return Err(e);
        }
        Ok(client)
    }

    pub fn pipe(&self) -> &File {
        &self.pipe
    }

    pub fn quit(&mut self, polite: bool) {
        if polite {
            let mut w = &self.pipe;
            let _ = write_request(&mut w, &Request::Quit);
        }
        self.proc.reap(Duration::from_secs(2));
    }
}

/// `ShellExecuteExW(runas)`: the UAC prompt, owned by window `owner`. Returns the helper's process handle.
fn runas(exe: &std::path::Path, params: &str, owner: Option<isize>) -> Result<OwnedHandle> {
    let file = wide(exe.as_os_str());
    let params = wide(OsStr::new(params));
    let verb = wide(OsStr::new("runas"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(owner.unwrap_or(0) as *mut _),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is fully initialised with its size; the strings outlive the call (it returns
    // after the UAC prompt was answered and the process was created).
    match unsafe { ShellExecuteExW(&raw mut info) } {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Err(Error::UacDenied),
        Err(e) => return Err(Error::Helper(format!("start helper: {e}"))),
    }
    if info.hProcess.is_invalid() {
        return Err(proto("start helper: no process handle"));
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS hands the process handle to us.
    Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) })
}
