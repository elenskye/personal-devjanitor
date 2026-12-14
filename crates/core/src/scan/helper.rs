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
//! cancel   0x12                                        UI → helper, during a scan or run: stop it (a scan
//!                                                      or move ends with error `cancelled`, a run with `exit`);
//!                                                      ignored between requests
//! clean    0x13  letter u8 · rule str16 · n u32 · str16 × n (paths below the drive root)
//! run      0x14  script str32
//! move     0x15  flags u8 (1 back, 2 link) · from str16 · to str16
//! progress 0x20  entries · bytes · done · total u64    helper → UI
//! entries  0x21  count u32 · entry × count             helper → UI, up to BATCH per frame
//! done     0x22  records · in_use · bad · used u64      helper → UI, ends a scan (used: u64::MAX = unknown)
//! error    0x23  code str16 · message str32            helper → UI, ends a request (connection stays usable)
//! cleaned  0x24  gone u8 · errors u64 · locked u64 · kept u64 · has u8 [str32 first error] · n u32 · str16 × n (what is
//!                still on disk, lower-case)            helper → UI, ends a clean
//! output   0x25  bytes                                 helper → UI, during a run; empty = still running
//! exit     0x26  kind u8 (0 code, 1 no code, 2 stopped, 3 idle, 4 timeout) · code i32   ends a run
//! moving   0x27  phase u8 (0 copy, 1 check, 2 swap, 3 delete) · done u64 · total u64    during a move, also as a heartbeat
//! moved    0x28  files u64 · bytes u64 · has u8 [str32 what is left of the old copy]      ends a move
//! entry    = id u64 · parent u64 · flags u8 (1 dir, 2 has key) · len u64 · alloc u64 · modified u64
//!            · attrs u32 · [file_key u64] · name str16
//! strN     = byte length uN LE · UTF-8
//! ```
//!
//! All integers little-endian. Oversized frames, unknown tags, truncated or over-long bodies are
//! protocol errors ([`Error::Helper`]) and end the connection.
//!
//! Cancel: the helper reads its pipe only between requests, so during a scan it polls whether a
//! frame is waiting (`PeekNamedPipe`) at each progress report; a waiting `cancel` makes the volume
//! reads fail, the scan ends with `cancelled` and the helper stays connected for the next scan (a new
//! helper would mean another UAC prompt). The UI keeps reading, discarding entries, until that end.

use super::{mft, Entry, Progress, ReadAt};
use crate::agent::proc::{self, Killed};
use crate::clean::run::Outcome as Cleaned;
use crate::error::{Error, Result};
use crate::relocate::{Fail, Moved, Order, Phase, Progress as Moving};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const HELPER_ARG: &str = "--scan-helper";
/// Every pipe the UI creates is `<prefix><ui pid>-<16 hex digits>`.
pub const PIPE_PREFIX: &str = r"\\.\pipe\devjanitor-scan-";
/// Bump on any change to the frames above: an old helper and a new UI then refuse each other.
pub const PROTOCOL_VERSION: u16 = 6;
const MAGIC: [u8; 4] = *b"DJSH";
/// Largest accepted frame payload.
pub const MAX_FRAME: usize = 64 << 20;
/// Entries per `entries` frame (a few hundred KiB).
pub const BATCH: usize = 4096;
/// Longest script a `run` takes.
pub const MAX_SCRIPT: usize = 16 * 1024;
/// A silent run still says it is there this often (the UI can only ask it to stop between frames).
const HEARTBEAT: Duration = Duration::from_millis(200);
/// An admin command is stopped after this long without output (DISM can be silent for minutes).
pub const RUN_IDLE: Duration = Duration::from_secs(15 * 60);

mod tag {
    pub const HELLO: u8 = 0x01;
    pub const SCAN: u8 = 0x10;
    pub const QUIT: u8 = 0x11;
    pub const CANCEL: u8 = 0x12;
    pub const CLEAN: u8 = 0x13;
    pub const RUN: u8 = 0x14;
    pub const MOVE: u8 = 0x15;
    pub const PROGRESS: u8 = 0x20;
    pub const ENTRIES: u8 = 0x21;
    pub const DONE: u8 = 0x22;
    pub const ERROR: u8 = 0x23;
    pub const CLEANED: u8 = 0x24;
    pub const OUTPUT: u8 = 0x25;
    pub const EXIT: u8 = 0x26;
    pub const MOVING: u8 = 0x27;
    pub const MOVED: u8 = 0x28;
}

const FLAG_DIR: u8 = 1;
const FLAG_KEY: u8 = 2;

/// UI → helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Scan {
        letter: char,
    },
    Clean {
        letter: char,
        rule: String,
        /// Below the drive root.
        targets: Vec<String>,
    },
    Run {
        script: String,
    },
    Move(Order),
    Quit,
    Cancel,
}

/// Helper → UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    Progress(Progress),
    Entries(Vec<Entry>),
    Done(mft::Stats),
    Cleaned(Cleaned),
    Output(Vec<u8>),
    Exit(proc::Outcome),
    Moving(Moving),
    Moved(Moved),
    /// The request failed on the helper's side; `code` is an [`Error::code`].
    Error {
        code: String,
        message: String,
    },
}

fn proto(why: impl Into<String>) -> Error {
    Error::Helper(why.into())
}

fn pipe_io(e: std::io::Error) -> Error {
    Error::Helper(format!("pipe: {e}"))
}

// ---- encoding ----

struct Enc(Vec<u8>);

impl Enc {
    fn new(tag: u8) -> Enc {
        Enc(vec![tag])
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn str16(&mut self, s: &str) -> Result<()> {
        let n = u16::try_from(s.len()).map_err(|_| proto("name longer than 64 KiB"))?;
        self.u16(n);
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
    fn str32(&mut self, s: &str) {
        // Messages are capped well below the frame limit instead of failing the frame.
        let mut end = s.len().min(1 << 16);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        self.u32(end as u32);
        self.0.extend_from_slice(&s.as_bytes()[..end]);
    }
}

struct Dec<'a> {
    buf: &'a [u8],
}

impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.buf.len() < n {
            return Err(proto("truncated frame"));
        }
        let (head, rest) = self.buf.split_at(n);
        self.buf = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap_or_default()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap_or_default()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap_or_default()))
    }
    fn str(&mut self, n: usize) -> Result<String> {
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| proto("name is not UTF-8"))
    }
    fn str16(&mut self) -> Result<String> {
        let n = self.u16()? as usize;
        self.str(n)
    }
    fn str32(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        self.str(n)
    }
    fn finish(self) -> Result<()> {
        if self.buf.is_empty() {
            Ok(())
        } else {
            Err(proto("trailing bytes in frame"))
        }
    }
}

/// Smallest encoded entry (no key, empty name): used to bound a claimed entry count.
const MIN_ENTRY: usize = 8 + 8 + 1 + 8 + 8 + 8 + 4 + 2;

fn put_entry(enc: &mut Enc, e: &Entry) -> Result<()> {
    enc.u64(e.id);
    enc.u64(e.parent);
    let flags = if e.is_dir { FLAG_DIR } else { 0 } | if e.file_key.is_some() { FLAG_KEY } else { 0 };
    enc.u8(flags);
    enc.u64(e.len);
    enc.u64(e.alloc);
    enc.u64(e.modified);
    enc.u32(e.attrs);
    if let Some(k) = e.file_key {
        enc.u64(k);
    }
    enc.str16(&e.name)
}

fn get_entry(dec: &mut Dec) -> Result<Entry> {
    let id = dec.u64()?;
    let parent = dec.u64()?;
    let flags = dec.u8()?;
    if flags & !(FLAG_DIR | FLAG_KEY) != 0 {
        return Err(proto(format!("unknown entry flags {flags:#04x}")));
    }
    let len = dec.u64()?;
    let alloc = dec.u64()?;
    let modified = dec.u64()?;
    let attrs = dec.u32()?;
    let file_key = if flags & FLAG_KEY != 0 { Some(dec.u64()?) } else { None };
    let name = dec.str16()?;
    Ok(Entry { id, parent, name, is_dir: flags & FLAG_DIR != 0, len, alloc, modified, attrs, file_key })
}

fn letter_byte(letter: char) -> Result<u8> {
    u8::try_from(letter)
        .ok()
        .filter(u8::is_ascii_alphabetic)
        .map(|b| b.to_ascii_uppercase())
        .ok_or_else(|| Error::Refused(format!("not a drive letter: {letter:?}")))
}

fn put_list<'a>(enc: &mut Enc, list: impl ExactSizeIterator<Item = &'a String>) -> Result<()> {
    enc.u32(u32::try_from(list.len()).map_err(|_| proto("too many paths in one frame"))?);
    for s in list {
        enc.str16(s)?;
    }
    Ok(())
}

fn get_list(dec: &mut Dec) -> Result<Vec<String>> {
    let n = dec.u32()? as usize;
    if n > dec.buf.len() / 2 {
        return Err(proto("path count larger than the frame"));
    }
    (0..n).map(|_| dec.str16()).collect()
}

impl Request {
    fn encode(&self) -> Result<Vec<u8>> {
        Ok(match self {
            Request::Scan { letter } => {
                let mut enc = Enc::new(tag::SCAN);
                enc.u8(letter_byte(*letter)?);
                enc.0
            }
            Request::Clean { letter, rule, targets } => {
                let mut enc = Enc::new(tag::CLEAN);
                enc.u8(letter_byte(*letter)?);
                enc.str16(rule)?;
                put_list(&mut enc, targets.iter())?;
                enc.0
            }
            Request::Run { script } => {
                // `str32` cuts long text: never run half a script
                if script.len() > MAX_SCRIPT {
                    return Err(Error::Refused("the command is too long".into()));
                }
                let mut enc = Enc::new(tag::RUN);
                enc.str32(script);
                enc.0
            }
            Request::Move(o) => {
                let mut enc = Enc::new(tag::MOVE);
                enc.u8(u8::from(o.back) | u8::from(o.link) << 1);
                enc.str16(&o.from)?;
                enc.str16(&o.to)?;
                enc.0
            }
            Request::Quit => vec![tag::QUIT],
            Request::Cancel => vec![tag::CANCEL],
        })
    }

    fn decode(payload: &[u8]) -> Result<Request> {
        let (&t, body) = payload.split_first().ok_or_else(|| proto("empty frame"))?;
        let mut dec = Dec { buf: body };
        let req = match t {
            // The letter is validated by the serving side (it answers with an error, not a hang-up).
            tag::SCAN => Request::Scan { letter: char::from(dec.u8()?) },
            tag::CLEAN => {
                Request::Clean { letter: char::from(dec.u8()?), rule: dec.str16()?, targets: get_list(&mut dec)? }
            }
            tag::RUN => Request::Run { script: dec.str32()? },
            tag::MOVE => {
                let f = dec.u8()?;
                let (back, link) = (f & 1 != 0, f & 2 != 0);
                Request::Move(Order { back, link, from: dec.str16()?, to: dec.str16()? })
            }
            tag::QUIT => Request::Quit,
            tag::CANCEL => Request::Cancel,
            t => return Err(proto(format!("unknown request tag {t:#04x}"))),
        };
        dec.finish()?;
        Ok(req)
    }
}

impl Response {
    fn encode(&self) -> Result<Vec<u8>> {
        Ok(match self {
            Response::Progress(p) => {
                let mut enc = Enc::new(tag::PROGRESS);
                for v in [p.entries, p.bytes, p.done, p.total] {
                    enc.u64(v);
                }
                enc.0
            }
            Response::Entries(list) => {
                let n = u32::try_from(list.len()).map_err(|_| proto("too many entries in one frame"))?;
                let mut enc = Enc::new(tag::ENTRIES);
                enc.u32(n);
                for e in list {
                    put_entry(&mut enc, e)?;
                }
                enc.0
            }
            Response::Done(s) => {
                let mut enc = Enc::new(tag::DONE);
                for v in [s.records, s.in_use, s.bad, s.used_bytes.unwrap_or(u64::MAX)] {
                    enc.u64(v);
                }
                enc.0
            }
            Response::Cleaned(c) => {
                let mut enc = Enc::new(tag::CLEANED);
                enc.u8(u8::from(c.gone));
                enc.u64(c.errors);
                enc.u64(c.locked);
                enc.u64(c.kept);
                enc.u8(u8::from(c.first_error.is_some()));
                if let Some(e) = &c.first_error {
                    enc.str32(e);
                }
                let none = std::collections::HashSet::new();
                put_list(&mut enc, c.left.as_ref().unwrap_or(&none).iter())?;
                enc.0
            }
            Response::Output(b) => {
                let mut enc = Enc::new(tag::OUTPUT);
                enc.0.extend_from_slice(b);
                enc.0
            }
            Response::Exit(o) => {
                let mut enc = Enc::new(tag::EXIT);
                enc.u8(match (o.killed, o.code) {
                    (None, Some(_)) => 0,
                    (None, None) => 1,
                    (Some(Killed::Stopped), _) => 2,
                    (Some(Killed::Idle), _) => 3,
                    (Some(Killed::Timeout), _) => 4,
                });
                enc.u32(o.code.unwrap_or(0) as u32);
                enc.0
            }
            Response::Moving(p) => {
                let mut enc = Enc::new(tag::MOVING);
                enc.u8(p.phase as u8);
                enc.u64(p.done);
                enc.u64(p.total);
                enc.0
            }
            Response::Moved(m) => {
                let mut enc = Enc::new(tag::MOVED);
                enc.u64(m.files);
                enc.u64(m.bytes);
                enc.u8(u8::from(m.left.is_some()));
                if let Some(l) = &m.left {
                    enc.str32(l);
                }
                enc.0
            }
            Response::Error { code, message } => {
                let mut enc = Enc::new(tag::ERROR);
                enc.str16(code)?;
                enc.str32(message);
                enc.0
            }
        })
    }

    fn decode(payload: &[u8]) -> Result<Response> {
        let (&t, body) = payload.split_first().ok_or_else(|| proto("empty frame"))?;
        let mut dec = Dec { buf: body };
        let resp = match t {
            tag::PROGRESS => Response::Progress(Progress {
                entries: dec.u64()?,
                bytes: dec.u64()?,
                done: dec.u64()?,
                total: dec.u64()?,
            }),
            tag::ENTRIES => {
                let n = dec.u32()? as usize;
                if n > dec.buf.len() / MIN_ENTRY {
                    return Err(proto("entry count larger than the frame"));
                }
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push(get_entry(&mut dec)?);
                }
                Response::Entries(list)
            }
            tag::DONE => Response::Done(mft::Stats {
                records: dec.u64()?,
                in_use: dec.u64()?,
                bad: dec.u64()?,
                used_bytes: Some(dec.u64()?).filter(|&u| u != u64::MAX),
            }),
            tag::CLEANED => Response::Cleaned(Cleaned {
                in_use: None,
                gone: dec.u8()? != 0,
                errors: dec.u64()?,
                locked: dec.u64()?,
                kept: dec.u64()?,
                first_error: if dec.u8()? != 0 { Some(dec.str32()?) } else { None },
                left: Some(get_list(&mut dec)?.into_iter().collect()),
            }),
            tag::OUTPUT => {
                let n = dec.buf.len();
                Response::Output(dec.take(n)?.to_vec())
            }
            tag::EXIT => {
                let (kind, code) = (dec.u8()?, dec.u32()? as i32);
                let (code, killed) = match kind {
                    0 => (Some(code), None),
                    1 => (None, None),
                    2 => (None, Some(Killed::Stopped)),
                    3 => (None, Some(Killed::Idle)),
                    4 => (None, Some(Killed::Timeout)),
                    k => return Err(proto(format!("unknown exit kind {k}"))),
                };
                Response::Exit(proc::Outcome { code, killed })
            }
            tag::MOVING => {
                let phase = match dec.u8()? {
                    0 => Phase::Copy,
                    1 => Phase::Check,
                    2 => Phase::Swap,
                    3 => Phase::Delete,
                    p => return Err(proto(format!("unknown move phase {p}"))),
                };
                Response::Moving(Moving { phase, done: dec.u64()?, total: dec.u64()? })
            }
            tag::MOVED => Response::Moved(Moved {
                files: dec.u64()?,
                bytes: dec.u64()?,
                left: if dec.u8()? != 0 { Some(dec.str32()?) } else { None },
            }),
            tag::ERROR => Response::Error { code: dec.str16()?, message: dec.str32()? },
            t => return Err(proto(format!("unknown response tag {t:#04x}"))),
        };
        dec.finish()?;
        Ok(resp)
    }
}

// ---- frames ----

fn write_frame(w: &mut dyn Write, payload: &[u8]) -> Result<()> {
    if payload.is_empty() || payload.len() > MAX_FRAME {
        return Err(proto(format!("frame of {} bytes", payload.len())));
    }
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    w.write_all(&buf).and_then(|()| w.flush()).map_err(pipe_io)
}

/// `None` = the peer closed the connection cleanly (between frames).
fn read_frame(r: &mut dyn Read) -> Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        match r.read(&mut len[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(proto("truncated frame header")),
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(pipe_io(e)),
        }
    }
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(proto(format!("frame of {n} bytes")));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => proto("truncated frame"),
        _ => pipe_io(e),
    })?;
    Ok(Some(buf))
}

pub fn write_request(w: &mut dyn Write, req: &Request) -> Result<()> {
    write_frame(w, &req.encode()?)
}

pub fn read_request(r: &mut dyn Read) -> Result<Option<Request>> {
    read_frame(r)?.map(|p| Request::decode(&p)).transpose()
}

pub fn write_response(w: &mut dyn Write, resp: &Response) -> Result<()> {
    write_frame(w, &resp.encode()?)
}

pub fn read_response(r: &mut dyn Read) -> Result<Option<Response>> {
    read_frame(r)?.map(|p| Response::decode(&p)).transpose()
}

pub fn write_hello(w: &mut dyn Write) -> Result<()> {
    let mut enc = Enc::new(tag::HELLO);
    enc.0.extend_from_slice(&MAGIC);
    enc.u16(PROTOCOL_VERSION);
    write_frame(w, &enc.0)
}

pub fn read_hello(r: &mut dyn Read) -> Result<()> {
    let p = read_frame(r)?.ok_or_else(|| proto("closed before hello"))?;
    let (&t, body) = p.split_first().ok_or_else(|| proto("empty frame"))?;
    let mut dec = Dec { buf: body };
    if t != tag::HELLO || dec.take(4)? != MAGIC {
        return Err(proto("peer is not a DevJanitor scan helper"));
    }
    let v = dec.u16()?;
    dec.finish()?;
    if v != PROTOCOL_VERSION {
        return Err(proto(format!("protocol v{v}, this build speaks v{PROTOCOL_VERSION}")));
    }
    Ok(())
}

// ---- the two ends, over any byte stream ----

/// What the helper runs for one `scan` request (the real one opens the volume and reads its $MFT).
/// Set `cancel` → stop soon (any error; the helper reports `cancelled`).
pub type ScanFn<'a> =
    dyn FnMut(char, &AtomicBool, &mut dyn FnMut(Entry), &mut dyn FnMut(Progress)) -> Result<mft::Stats> + 'a;

/// What the helper runs for one `clean` request: drive letter, rule id, paths below the drive root.
pub type CleanFn<'a> = dyn FnMut(char, &str, &[String]) -> Result<Cleaned> + 'a;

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
/// or broke the protocol. `pending`: a frame from the UI is waiting to be read (polled during a scan or run).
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
                let resp = match (work.clean)(letter, &rule, &targets) {
                    Ok(c) => Response::Cleaned(c),
                    Err(e) => error_response(&e),
                };
                write_response(w, &resp)?;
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

fn error_response(e: &Error) -> Response {
    let message = match e {
        Error::Ntfs(m) | Error::Refused(m) | Error::Helper(m) => m.clone(),
        e => e.to_string(),
    };
    Response::Error { code: e.code().into(), message }
}

/// The helper's error as the UI's [`Error`].
fn remote_error(code: &str, message: String) -> Error {
    match code {
        "ntfs" => Error::Ntfs(message),
        "refused" => Error::Refused(message),
        "helper" => Error::Helper(message),
        "cancelled" => Error::Cancelled,
        code => Error::Helper(format!("{code}: {message}")),
    }
}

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

/// UI side of one clean (errors as in [`client_scan`]).
pub fn client_clean(
    r: &mut dyn Read,
    w: &mut dyn Write,
    letter: char,
    rule: &str,
    targets: &[String],
) -> Result<Result<Cleaned>> {
    write_request(w, &Request::Clean { letter, rule: rule.to_owned(), targets: targets.to_vec() })?;
    match read_response(r)? {
        None => Err(proto("helper closed the pipe during a clean")),
        Some(Response::Cleaned(c)) => Ok(Ok(c)),
        Some(Response::Error { code, message }) => Ok(Err(remote_error(&code, message))),
        Some(_) => Err(proto("not an answer to a clean")),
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

// ---- pipe names, arguments ----

/// A fresh pipe name for this process.
pub fn pipe_name() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded from the OS RNG per process; mix in time and a counter for repeat calls.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos());
    h.write_u128(nanos.unwrap_or(0));
    format!("{PIPE_PREFIX}{}-{:016x}", std::process::id(), h.finish())
}

/// The UI's pid if `name` is a pipe name [`pipe_name`] could have made, else `None`.
pub fn parse_pipe_name(name: &str) -> Option<u32> {
    let (pid, rand) = name.strip_prefix(PIPE_PREFIX)?.split_once('-')?;
    let digits = |s: &str, hex: bool| s.bytes().all(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() });
    if pid.is_empty() || pid.len() > 10 || !digits(pid, false) || rand.len() != 16 || !digits(rand, true) {
        return None;
    }
    pid.parse().ok()
}

/// `<exe> --scan-helper <pipe>` (exactly that) → the pipe name. Anything else → `None` (normal start).
pub fn pipe_arg<I: IntoIterator<Item = OsString>>(args: I) -> Option<String> {
    let mut it = args.into_iter().skip(1);
    let (flag, name) = (it.next()?, it.next()?);
    if flag != HELPER_ARG || it.next().is_some() {
        return None;
    }
    name.into_string().ok()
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
            clean: &mut |letter, rule, targets| crate::clean::run::admin_here(letter, rule, targets),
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

// ---- UI side ----

/// The UI's connection to a running helper. Reused for every scan while the app runs; dropping it
/// tells the helper to quit.
pub struct HelperClient {
    #[cfg(windows)]
    inner: win::Client,
    broken: bool,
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

    /// Starts the app's own exe as helper without UAC (tests, CI: the caller is already admin).
    pub fn start_unelevated() -> Result<HelperClient> {
        let exe = std::env::current_exe().map_err(|e| Error::io("current exe", e))?;
        HelperClient::start_unelevated_with(&exe)
    }

    /// Like [`start_unelevated`](Self::start_unelevated) with an explicit exe that honours
    /// `--scan-helper <pipe>` (the `scancheck` example runs itself).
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
    pub fn clean(&mut self, letter: char, rule: &str, targets: &[String]) -> Result<Cleaned> {
        if self.broken {
            return Err(proto("the helper connection is closed"));
        }
        #[cfg(windows)]
        let res = {
            let (mut r, mut w) = (self.inner.pipe(), self.inner.pipe());
            client_clean(&mut r, &mut w, letter, rule, targets)
        };
        #[cfg(not(windows))]
        let res: Result<Result<Cleaned>> = {
            let _ = (letter, rule, targets);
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

#[cfg(windows)]
mod win {
    use super::{proto, read_hello, write_hello, write_request, Request, HELPER_ARG};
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn entry(i: u64) -> Entry {
        Entry {
            id: i,
            parent: i / 7,
            name: match i % 4 {
                0 => format!("f{i}.txt"),
                1 => format!("中文-{i}-😀"),
                2 => "x".repeat(255),
                _ => String::new(),
            },
            is_dir: i.is_multiple_of(3),
            len: i * 1000,
            alloc: i * 4096,
            modified: 133_000_000_000_000_000 + i,
            attrs: (i as u32) & 0xfff,
            file_key: i.is_multiple_of(2).then_some(i | (1 << 50)),
        }
    }

    fn round_resp(r: &Response) -> Response {
        let mut buf = Vec::new();
        write_response(&mut buf, r).unwrap();
        let mut cur = Cursor::new(buf);
        let got = read_response(&mut cur).unwrap().unwrap();
        assert!(read_response(&mut cur).unwrap().is_none(), "one frame, then clean EOF");
        got
    }

    #[test]
    fn responses_round_trip() {
        let cases = [
            Response::Progress(Progress { entries: 1, bytes: u64::MAX, done: 3, total: 4 }),
            Response::Entries((0..100).map(entry).collect()),
            Response::Entries(Vec::new()),
            Response::Done(mft::Stats { records: 10, in_use: 9, bad: 1, used_bytes: Some(4096) }),
            Response::Done(mft::Stats { records: 1, in_use: 1, bad: 0, used_bytes: None }),
            Response::Error { code: "ntfs".into(), message: "bad boot sector — 引导".into() },
            Response::Cleaned(Cleaned { gone: true, left: Some(Default::default()), ..Cleaned::default() }),
            Response::Cleaned(Cleaned {
                errors: 3,
                locked: 2,
                first_error: Some("拒绝访问".into()),
                left: Some(["windows\\temp".to_owned(), "windows\\temp\\名字".to_owned()].into()),
                ..Cleaned::default()
            }),
            Response::Output(Vec::new()),
            Response::Output(vec![0xff, 0, 1]),
            Response::Exit(proc::Outcome { code: Some(-1), killed: None }),
            Response::Exit(proc::Outcome { code: None, killed: None }),
            Response::Exit(proc::Outcome { code: None, killed: Some(Killed::Idle) }),
        ];
        for c in &cases {
            assert_eq!(&round_resp(c), c);
        }
    }

    #[test]
    fn requests_round_trip_and_letters_are_checked() {
        let mut buf = Vec::new();
        write_request(&mut buf, &Request::Scan { letter: 'c' }).unwrap();
        write_request(&mut buf, &Request::Quit).unwrap();
        let mut cur = Cursor::new(buf);
        assert_eq!(read_request(&mut cur).unwrap(), Some(Request::Scan { letter: 'C' }));
        assert_eq!(read_request(&mut cur).unwrap(), Some(Request::Quit));
        assert_eq!(read_request(&mut cur).unwrap(), None);
        let mut buf = Vec::new();
        let clean = Request::Clean { letter: 'C', rule: "windows-temp".into(), targets: vec!["Windows\\Temp".into()] };
        let run = Request::Run { script: "Write-Output '名字'".into() };
        write_request(&mut buf, &clean).unwrap();
        write_request(&mut buf, &run).unwrap();
        let mut cur = Cursor::new(buf);
        assert_eq!(read_request(&mut cur).unwrap(), Some(clean));
        assert_eq!(read_request(&mut cur).unwrap(), Some(run));
        // a script too long is refused whole, never cut
        let long = Request::Run { script: "x".repeat(MAX_SCRIPT + 1) };
        assert!(matches!(write_request(&mut Vec::new(), &long), Err(Error::Refused(_))));
        for bad in ['1', ':', 'é', '中'] {
            assert!(matches!(write_request(&mut Vec::new(), &Request::Scan { letter: bad }), Err(Error::Refused(_))));
        }
    }

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    fn is_helper_err<T: std::fmt::Debug>(r: Result<T>) -> bool {
        matches!(r, Err(Error::Helper(_)))
    }

    #[test]
    fn malformed_frames_are_rejected() {
        // oversized length: rejected before allocating
        let mut big = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        big.push(tag::QUIT);
        assert!(is_helper_err(read_request(&mut Cursor::new(big))));
        // zero length
        assert!(is_helper_err(read_request(&mut Cursor::new(vec![0, 0, 0, 0]))));
        // unknown tags
        assert!(is_helper_err(read_request(&mut Cursor::new(frame(&[0x7f])))));
        assert!(is_helper_err(read_response(&mut Cursor::new(frame(&[tag::SCAN, b'C'])))));
        // truncated header / body
        assert!(is_helper_err(read_request(&mut Cursor::new(vec![5, 0]))));
        assert!(is_helper_err(read_request(&mut Cursor::new(vec![5, 0, 0, 0, tag::QUIT]))));
        // trailing bytes
        assert!(is_helper_err(read_request(&mut Cursor::new(frame(&[tag::QUIT, 0])))));
        // a body cut short inside an entry
        let mut buf = Vec::new();
        write_response(&mut buf, &Response::Entries(vec![entry(5)])).unwrap();
        let payload = &buf[4..buf.len() - 3];
        assert!(is_helper_err(read_response(&mut Cursor::new(frame(payload)))));
        // an entry count the frame can't hold
        let mut p = vec![tag::ENTRIES];
        p.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(is_helper_err(read_response(&mut Cursor::new(frame(&p)))));
        // invalid UTF-8 name
        let mut buf = Vec::new();
        write_response(&mut buf, &Response::Entries(vec![Entry { name: "ab".into(), ..entry(1) }])).unwrap();
        let n = buf.len();
        buf[n - 1] = 0xff;
        assert!(is_helper_err(read_response(&mut Cursor::new(buf))));
        // an oversized frame is refused on the way out too
        let huge = Response::Error { code: "x".into(), message: String::new() };
        assert!(write_response(&mut Vec::new(), &huge).is_ok());
        assert!(is_helper_err(write_frame(&mut Vec::new(), &vec![0u8; MAX_FRAME + 1])));
    }

    #[test]
    fn hello_checks_magic_and_version() {
        let mut buf = Vec::new();
        write_hello(&mut buf).unwrap();
        read_hello(&mut Cursor::new(buf.clone())).unwrap();
        let mut newer = buf.clone();
        let n = newer.len();
        newer[n - 2..].copy_from_slice(&(PROTOCOL_VERSION + 1).to_le_bytes());
        let err = read_hello(&mut Cursor::new(newer)).unwrap_err();
        assert!(err.to_string().contains(&format!("protocol v{}", PROTOCOL_VERSION + 1)), "{err}");
        let mut alien = buf;
        alien[5] = b'X';
        assert!(is_helper_err(read_hello(&mut Cursor::new(alien))));
        assert!(is_helper_err(read_hello(&mut Cursor::new(Vec::new()))));
        let mut quit = Vec::new();
        write_request(&mut quit, &Request::Quit).unwrap();
        assert!(is_helper_err(read_hello(&mut Cursor::new(quit))));
    }

    #[test]
    fn names_and_arguments() {
        let a = pipe_name();
        let b = pipe_name();
        assert_ne!(a, b);
        assert_eq!(parse_pipe_name(&a), Some(std::process::id()));
        assert_eq!(parse_pipe_name(r"\\.\pipe\devjanitor-scan-42-0123456789abcdef"), Some(42));
        for bad in [
            r"\\.\pipe\devjanitor-scan-42-0123456789abcde",
            r"\\.\pipe\devjanitor-scan--0123456789abcdef",
            r"\\.\pipe\devjanitor-scan-4x-0123456789abcdef",
            r"\\.\pipe\devjanitor-scan-42-0123456789abcdeg",
            r"\\.\pipe\other-42-0123456789abcdef",
            r"\\remote\pipe\devjanitor-scan-42-0123456789abcdef",
            r"C:\x",
        ] {
            assert_eq!(parse_pipe_name(bad), None, "{bad}");
        }
        let args = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(pipe_arg(args(&["dj.exe", HELPER_ARG, "p"])), Some("p".into()));
        assert_eq!(pipe_arg(args(&["dj.exe"])), None);
        assert_eq!(pipe_arg(args(&["dj.exe", HELPER_ARG])), None);
        assert_eq!(pipe_arg(args(&["dj.exe", "--other", "p"])), None);
        assert_eq!(pipe_arg(args(&["dj.exe", HELPER_ARG, "p", "extra"])), None);
    }

    #[test]
    fn error_codes_survive_the_wire() {
        let r = error_response(&Error::Ntfs("no boot".into()));
        let Response::Error { code, message } = round_resp(&r) else { panic!() };
        assert!(matches!(remote_error(&code, message), Error::Ntfs(m) if m == "no boot"));
        let r = error_response(&Error::io("\\\\.\\C:", std::io::Error::other("denied")));
        let Response::Error { code, message } = round_resp(&r) else { panic!() };
        let e = remote_error(&code, message);
        assert!(matches!(&e, Error::Helper(m) if m.starts_with("io: ")), "{e}");
    }

    /// What the fake helper produces for drive `letter`: `n` entries, progress every 1000. `E` goes on
    /// until cancelled.
    fn fake_scan(
        letter: char,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(Entry),
        progress: &mut dyn FnMut(Progress),
    ) -> Result<mft::Stats> {
        let n = match letter {
            'C' => 10_000,
            'D' => 3,
            'E' => u64::MAX,
            _ => return Err(Error::Ntfs(format!("{letter}: is not NTFS"))),
        };
        for i in 0..n {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Ntfs("read interrupted".into()));
            }
            sink(entry(i % 50_000));
            if i % 1000 == 999 {
                progress(Progress { entries: i + 1, bytes: 0, done: i + 1, total: n });
            }
        }
        Ok(mft::Stats { records: n, in_use: n, bad: 0, used_bytes: None })
    }

    /// `clean`: knows one rule. `run`: says hello, then (script `wait`) ticks until stopped.
    fn fake_clean(letter: char, rule: &str, targets: &[String]) -> Result<Cleaned> {
        if rule != "windows-temp" {
            return Err(Error::Refused(format!("no rule {rule}")));
        }
        let left = targets.iter().map(|t| format!("{letter}:{}", t.to_lowercase())).collect();
        Ok(Cleaned { errors: 2, locked: 1, first_error: Some("占用".into()), left: Some(left), ..Cleaned::default() })
    }

    fn fake_run(
        script: &str,
        stop: &AtomicBool,
        on: &mut dyn FnMut(&[u8]),
        tick: &mut dyn FnMut(),
    ) -> std::io::Result<proc::Outcome> {
        on(b"hello");
        while script == "wait" && !stop.load(Ordering::SeqCst) {
            tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(if script == "wait" {
            proc::Outcome { code: None, killed: Some(Killed::Stopped) }
        } else {
            proc::Outcome { code: Some(-7), killed: None }
        })
    }

    fn fake_move(o: &Order, stop: &AtomicBool, on: &mut dyn FnMut(Moving)) -> std::result::Result<Moved, Fail> {
        if !o.link {
            return Err(Fail::Failed("不行".into()));
        }
        while o.back && !stop.load(Ordering::SeqCst) {
            on(Moving { phase: Phase::Copy, done: 1, total: 2 });
            std::thread::sleep(Duration::from_millis(5));
        }
        if stop.load(Ordering::SeqCst) {
            return Err(Fail::Stopped);
        }
        Ok(Moved { files: 4, bytes: 5, left: Some(format!("{}>{}", o.from, o.to)) })
    }

    macro_rules! fake_work {
        () => {
            Work { scan: &mut fake_scan, clean: &mut fake_clean, run: &mut fake_run, relocate: &mut fake_move }
        };
    }

    /// Drives a client over a connected byte stream against `serve` + `fake_scan` on the other end.
    type TestScan<'a> = dyn FnMut(char, &mut Vec<Entry>, &mut Vec<Progress>) -> Result<mft::Stats> + 'a;

    fn exercise_client(scan: &mut TestScan) {
        let (mut got, mut prog) = (Vec::new(), Vec::new());
        let stats = scan('C', &mut got, &mut prog).unwrap();
        assert_eq!(stats, mft::Stats { records: 10_000, in_use: 10_000, bad: 0, used_bytes: None });
        assert_eq!(got, (0..10_000).map(entry).collect::<Vec<_>>());
        assert_eq!(prog.len(), 10);
        // the connection is reused; helper-side failures don't end it
        assert!(matches!(scan('Z', &mut Vec::new(), &mut Vec::new()), Err(Error::Ntfs(m)) if m.contains("Z:")));
        let mut small = Vec::new();
        assert_eq!(scan('D', &mut small, &mut Vec::new()).unwrap().records, 3);
        assert_eq!(small.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn client_and_helper_over_a_socket() {
        use std::os::unix::net::UnixStream;
        let (ui, helper) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let (mut r, mut w) = (&helper, &helper);
            write_hello(&mut w)?;
            read_hello(&mut r)?;
            serve(&mut r, &mut w, &mut fake_work!(), &mut || false)
        });
        let (mut r, mut w) = (&ui, &ui);
        read_hello(&mut r).unwrap();
        write_hello(&mut w).unwrap();
        let no = AtomicBool::new(false);
        exercise_client(&mut |letter, got, prog| {
            let (mut r, mut w) = (&ui, &ui);
            client_scan(&mut r, &mut w, letter, &no, &mut |e| got.push(e), &mut |p| prog.push(p)).unwrap()
        });
        // a stray cancel between scans is ignored
        write_request(&mut w, &Request::Cancel).unwrap();
        // a lower-case letter on the wire is refused by the helper, not fatal
        write_frame(&mut w, &[tag::SCAN, b'c']).unwrap();
        assert!(matches!(read_response(&mut r).unwrap(), Some(Response::Error { code, .. }) if code == "refused"));
        write_request(&mut w, &Request::Quit).unwrap();
        server.join().unwrap().unwrap();
        // helper gone mid-conversation → transport error
        assert!(client_scan(&mut r, &mut w, 'C', &no, &mut |_| {}, &mut |_| {}).is_err());
    }

    /// Cancel mid-scan: the scan ends `cancelled`, the helper stays connected and scans again.
    #[cfg(unix)]
    #[test]
    fn cancel_keeps_the_helper() {
        use std::os::unix::net::UnixStream;
        use std::sync::Arc;
        let (ui, helper) = UnixStream::pair().unwrap();
        // The test's `pending`: the UI has been asked to cancel (it writes the frame right after; the
        // helper's read waits for it).
        let flag = Arc::new(AtomicBool::new(false));
        let f2 = flag.clone();
        let server = std::thread::spawn(move || {
            let (mut r, mut w) = (&helper, &helper);
            serve(&mut r, &mut w, &mut fake_work!(), &mut || f2.load(Ordering::SeqCst))
        });
        let (mut r, mut w) = (&ui, &ui);
        let (mut got, mut ticks) = (0u64, 0);
        let res = client_scan(&mut r, &mut w, 'E', &flag, &mut |_| got += 1, &mut |_| {
            ticks += 1;
            if ticks == 3 {
                flag.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
        assert!(matches!(res, Err(Error::Cancelled)), "{res:?}");
        assert!(got < 50_000, "{got} entries: the rest was dropped");
        flag.store(false, Ordering::SeqCst);
        let mut small = Vec::new();
        let stats = client_scan(&mut r, &mut w, 'D', &flag, &mut |e| small.push(e), &mut |_| {}).unwrap().unwrap();
        assert_eq!((stats.records, small.len()), (3, 3));
        write_request(&mut w, &Request::Quit).unwrap();
        server.join().unwrap().unwrap();
    }

    #[test]
    fn cancelable_reads_fail_once_cancelled() {
        let data = [7u8; 64];
        let stop = AtomicBool::new(false);
        let mut v = Cancelable { inner: &data[..], cancel: &stop };
        let mut buf = [0u8; 8];
        v.read_at(8, &mut buf).unwrap();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(v.read_at(8, &mut buf).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    }

    /// The real named pipe, both ends in this process (the helper is a thread).
    #[cfg(windows)]
    #[test]
    fn client_and_helper_over_a_named_pipe() {
        let name = pipe_name();
        let server = win::PipeServer::create(&name).unwrap();
        // a second server for the same name is refused (FILE_FLAG_FIRST_PIPE_INSTANCE)
        assert!(win::PipeServer::create(&name).is_err());
        let n2 = name.clone();
        let helper = std::thread::spawn(move || -> Result<()> {
            let pipe = win::open_client(&n2, std::process::id())?;
            let (mut r, mut w) = (&pipe, &pipe);
            write_hello(&mut w)?;
            read_hello(&mut r)?;
            serve(&mut r, &mut w, &mut fake_work!(), &mut || win::pending(&pipe))
        });
        let mut client = HelperClient { inner: win::Client::connect_in_process(server).unwrap(), broken: false };
        let no = AtomicBool::new(false);
        exercise_client(&mut |letter, got, prog| client.scan(letter, &no, &mut |e| got.push(e), &mut |p| prog.push(p)));
        assert!(!client.is_broken());
        // cancel through the real pipe (PeekNamedPipe on the helper's side), then scan again
        let stop = AtomicBool::new(false);
        let mut ticks = 0;
        let res = client.scan('E', &stop, &mut |_| {}, &mut |_| {
            ticks += 1;
            if ticks == 2 {
                stop.store(true, Ordering::SeqCst);
            }
        });
        assert!(matches!(res, Err(Error::Cancelled)), "{res:?}");
        assert!(!client.is_broken());
        assert_eq!(client.scan('D', &no, &mut |_| {}, &mut |_| {}).unwrap().records, 3);
        // clean: the helper's answer, or its refusal
        let done = client.clean('C', "windows-temp", &["Windows\\Temp".into()]).unwrap();
        assert_eq!((done.errors, done.locked, done.left.unwrap().len()), (2, 1, 1));
        assert!(matches!(client.clean('C', "other", &[]), Err(Error::Refused(_))));
        // run: output and exit code; stopped while it is silent
        let mut out = Vec::new();
        let end = client.run("x", &no, &mut |b| out.extend_from_slice(b)).unwrap();
        assert_eq!((end.code, out.as_slice()), (Some(-7), b"hello".as_slice()));
        let end = client.run("wait", &stop, &mut |_| {}).unwrap();
        assert_eq!(end.killed, Some(Killed::Stopped));
        assert!(client.run(&"x".repeat(MAX_SCRIPT + 1), &no, &mut |_| {}).is_err());
        // move: its result, its refusal, stopped on the way
        let order = |back, link| Order { from: "C:\\a".into(), to: "D:\\b".into(), back, link };
        let m = client.relocate(&order(false, true), &no, &mut |_| {}).unwrap();
        assert_eq!(m, Moved { files: 4, bytes: 5, left: Some("C:\\a>D:\\b".into()) });
        assert!(
            matches!(client.relocate(&order(false, false), &no, &mut |_| {}), Err(Error::Refused(w)) if w == "不行")
        );
        let halt = AtomicBool::new(false);
        let r = client.relocate(&order(true, true), &halt, &mut |p| {
            assert_eq!(p, Moving { phase: Phase::Copy, done: 1, total: 2 });
            halt.store(true, Ordering::SeqCst);
        });
        assert!(matches!(r, Err(Error::Cancelled)));
        assert!(!client.is_broken());
        assert_eq!(client.scan('D', &no, &mut |_| {}, &mut |_| {}).unwrap().records, 3);
        drop(client); // sends quit
        helper.join().unwrap().unwrap();
    }

    /// A client that is not the expected process is refused.
    #[cfg(windows)]
    #[test]
    fn named_pipe_refuses_an_unexpected_client() {
        let name = pipe_name();
        let server = win::PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        // The client stays connected until the server has looked at it: once it hangs up, the server
        // can no longer ask for its pid and would report a pipe error instead of a refusal.
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let c = win::open_client(&n2, std::process::id());
            let _ = done_rx.recv();
            c.map(drop)
        });
        let r = server.accept(std::process::id() + 1, &mut || false, std::time::Duration::from_secs(10));
        done_tx.send(()).unwrap();
        assert!(matches!(r, Err(Error::Refused(_))), "{:?}", r.err());
        t.join().unwrap().unwrap();
        // and the helper side refuses a pipe not served by the pid in its name
        let name = pipe_name();
        let _server = win::PipeServer::create(&name).unwrap();
        assert!(matches!(win::open_client(&name, std::process::id() + 1), Err(Error::Refused(_))));
    }

    #[cfg(windows)]
    #[test]
    fn accept_gives_up_when_the_helper_is_gone() {
        let server = win::PipeServer::create(&pipe_name()).unwrap();
        let r = server.accept(1, &mut || true, std::time::Duration::from_secs(10));
        assert!(matches!(r, Err(Error::Helper(m)) if m.contains("exited")));
    }
}
