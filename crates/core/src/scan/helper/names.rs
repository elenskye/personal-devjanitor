//! How the two ends find each other: the pipe's name and the helper's command line.

use std::ffi::OsString;

pub const HELPER_ARG: &str = "--scan-helper";
/// Every pipe the UI creates is `<prefix><ui pid>-<16 hex digits>`.
pub const PIPE_PREFIX: &str = r"\\.\pipe\devjanitor-scan-";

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
