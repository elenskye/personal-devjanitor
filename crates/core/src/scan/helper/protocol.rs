//! What goes over the pipe, for both ends (format: the module doc of [`helper`](super)): the messages, their
//! encoding, frames, the hello and how errors cross.

use crate::agent::proc::{self, Killed};
use crate::clean::run::Outcome as Cleaned;
use crate::error::{Error, Result};
use crate::relocate::{Moved, Order, Phase, Progress as Moving};
use crate::scan::{mft, Entry, Progress};
use std::io::{Read, Write};

/// Bump on any change to the frames above: an old helper and a new UI then refuse each other.
pub const PROTOCOL_VERSION: u16 = 7;
const MAGIC: [u8; 4] = *b"DJSH";
/// Largest accepted frame payload.
pub const MAX_FRAME: usize = 64 << 20;
/// Entries per `entries` frame (a few hundred KiB).
pub const BATCH: usize = 4096;
/// Longest script a `run` takes.
pub const MAX_SCRIPT: usize = 16 * 1024;

pub(super) mod tag {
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

pub(super) fn proto(why: impl Into<String>) -> Error {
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
                enc.u8(u8::from(c.stopped));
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
                stopped: dec.u8()? != 0,
                errors: dec.u64()?,
                locked: dec.u64()?,
                kept: dec.u64()?,
                first_error: if dec.u8()? != 0 { Some(dec.str32()?) } else { None },
                left: Some(get_list(&mut dec)?.into_iter().collect()),
                binned: None,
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

pub(super) fn write_frame(w: &mut dyn Write, payload: &[u8]) -> Result<()> {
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

// ---- errors across the pipe ----

pub(super) fn error_response(e: &Error) -> Response {
    let message = match e {
        Error::Ntfs(m) | Error::Refused(m) | Error::Helper(m) => m.clone(),
        e => e.to_string(),
    };
    Response::Error { code: e.code().into(), message }
}

/// The helper's error as the UI's [`Error`].
pub(super) fn remote_error(code: &str, message: String) -> Error {
    match code {
        "ntfs" => Error::Ntfs(message),
        "refused" => Error::Refused(message),
        "helper" => Error::Helper(message),
        "cancelled" => Error::Cancelled,
        code => Error::Helper(format!("{code}: {message}")),
    }
}
