//! The wire format, both ends over in-memory buffers, a socket pair (Unix) and the real named pipe (Windows).

use super::protocol::{error_response, remote_error, tag, write_frame};
use super::*;
use crate::agent::proc::{self, Killed};
use crate::clean::run::Outcome as Cleaned;
use crate::error::{Error, Result};
use crate::relocate::{Fail, Moved, Order, Phase, Progress as Moving};
use crate::scan::{mft, Entry, Progress, ReadAt};
use std::ffi::OsString;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
            stopped: true,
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

/// `clean`: knows one rule; the target `wait` deletes until stopped. `run`: says hello, then (script `wait`)
/// ticks until stopped.
fn fake_clean(letter: char, rule: &str, targets: &[String], stop: &mut dyn FnMut() -> bool) -> Result<Cleaned> {
    if rule != "windows-temp" {
        return Err(Error::Refused(format!("no rule {rule}")));
    }
    if targets.iter().any(|t| t == "wait") {
        while !stop() {
            std::thread::sleep(Duration::from_millis(5));
        }
        return Ok(Cleaned { stopped: true, left: Some(Default::default()), ..Cleaned::default() });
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

/// The request frames in `bytes`.
fn requests(bytes: &[u8]) -> Vec<Request> {
    let mut r = Cursor::new(bytes);
    std::iter::from_fn(|| read_request(&mut r).unwrap()).collect()
}

fn response_frames(bytes: &[u8]) -> Vec<Response> {
    let mut r = Cursor::new(bytes);
    std::iter::from_fn(|| read_response(&mut r).unwrap()).collect()
}

fn clean_request(target: &str) -> Request {
    Request::Clean { letter: 'C', rule: "windows-temp".into(), targets: vec![target.into()] }
}

/// The helper's side of a clean: a heartbeat while it deletes; `cancel`, `quit` and a UI that is gone stop it.
#[test]
fn a_clean_beats_and_stops() {
    let serve_with = |after: Option<Request>, pending: &mut dyn FnMut() -> bool| {
        let mut input = Vec::new();
        write_request(&mut input, &clean_request("wait")).unwrap();
        if let Some(req) = after {
            write_request(&mut input, &req).unwrap();
        }
        let mut out = Vec::new();
        serve(&mut Cursor::new(input), &mut out, &mut fake_work!(), pending).unwrap();
        response_frames(&out)
    };
    let start = std::time::Instant::now();
    let frames = serve_with(Some(Request::Cancel), &mut || start.elapsed() >= Duration::from_millis(500));
    let (end, beats) = frames.split_last().unwrap();
    assert!(!beats.is_empty() && beats.iter().all(|f| *f == Response::Output(Vec::new())), "{frames:?}");
    assert!(matches!(end, Response::Cleaned(c) if c.stopped), "{end:?}");
    for after in [Some(Request::Quit), None] {
        let frames = serve_with(after, &mut || true);
        assert!(matches!(&frames[..], [Response::Cleaned(c)] if c.stopped), "{frames:?}");
    }
    // the answers can't be written any more: stopped too
    struct Gone;
    impl std::io::Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut input = Vec::new();
    write_request(&mut input, &clean_request("wait")).unwrap();
    let r = serve(&mut Cursor::new(input), &mut Gone, &mut fake_work!(), &mut || false);
    assert!(is_helper_err(r));
}

/// The UI's side: STOP sends `cancel` once and takes the helper's account; set from the start, nothing is asked.
#[test]
fn a_clean_client_cancels() {
    /// STOP is pressed while the first answer is on its way.
    struct Pressing<'a>(Cursor<Vec<u8>>, &'a AtomicBool);
    impl std::io::Read for Pressing<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.1.store(true, Ordering::SeqCst);
            self.0.read(buf)
        }
    }
    let stopped = Cleaned { stopped: true, left: Some(Default::default()), ..Cleaned::default() };
    let mut input = Vec::new();
    for r in [Response::Output(Vec::new()), Response::Output(Vec::new()), Response::Cleaned(stopped.clone())] {
        write_response(&mut input, &r).unwrap();
    }
    let stop = AtomicBool::new(false);
    let mut sent = Vec::new();
    let targets = ["wait".to_owned()];
    let mut from = Pressing(Cursor::new(input), &stop);
    let got = client_clean(&mut from, &mut sent, 'C', "windows-temp", &targets, &stop).unwrap().unwrap();
    assert_eq!(got, stopped);
    assert_eq!(requests(&sent), [clean_request("wait"), Request::Cancel]);
    sent.clear();
    let got = client_clean(&mut from, &mut sent, 'C', "windows-temp", &targets, &stop).unwrap().unwrap();
    assert!(got.stopped && got.left.is_none() && sent.is_empty());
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
    let done = client.clean('C', "windows-temp", &["Windows\\Temp".into()], &no).unwrap();
    assert_eq!((done.errors, done.locked, done.left.unwrap().len()), (2, 1, 1));
    assert!(matches!(client.clean('C', "other", &[], &no), Err(Error::Refused(_))));
    // stopped on the way: the client hears the heartbeat, then says cancel
    let later = std::sync::Arc::new(AtomicBool::new(false));
    let set = later.clone();
    let press = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        set.store(true, Ordering::SeqCst);
    });
    let part = client.clean('C', "windows-temp", &["wait".into()], &later).unwrap();
    assert!(part.stopped, "{part:?}");
    press.join().unwrap();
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
    assert!(matches!(client.relocate(&order(false, false), &no, &mut |_| {}), Err(Error::Refused(w)) if w == "不行"));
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
