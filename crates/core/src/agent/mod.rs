//! AGENT: DeepSeek or Claude (or the mock model) looks at the scans with read-only tools and proposes
//! cards; the owner clicks, Rust runs them, and the result goes back to the model.
//!
//! ```text
//! types     the page contract (AgentTurn, AgentCard, CardAction …)
//! provider  the Model trait, DeepSeek (SSE, tool-call deltas, reasoning back, error codes)
//! web       searching the web: DeepSeek's Search & Fetch, limits, privacy, the sources an answer cites
//! claude    Anthropic's Messages API                syntax  a proposed command checked before it is a card
//! mock      the scripted model: tests and the sandbox (plays the design's conversation)
//! tools     tool schemas; read-only tools → steps; proposals → cards, checked by Rust first
//! readonly  the read-only command list            fake  the sandbox's canned outputs
//! cards     what a click does to a card; trash / command / rule / ask execution
//! moving    the MOVE card: checked, run
//! run       the Agent: turns, stop, retry, CLEAR, card results back to the model
//!           run/rounds: a turn's model calls (12 at most)     run/card: clicks on cards, what they start
//! prompt    what the model is told: SKILL, fixed part, situation, history
//! store     app.db: the conversation, the Agent's rules, the edited SKILL
//! key       the Keys (Windows Credential Manager)     proc  running a process (Job object)
//! devworld  a World over scanned sandbox drives, without the app (tests, examples/agentcheck)
//! ```
//!
//! The scans live in the shell (`src-tauri`): the Agent reaches them through [`World`].

pub mod cards;
pub mod claude;
pub mod devworld;
pub mod fake;
pub mod key;
pub mod mock;
pub mod moving;
pub mod proc;
mod prompt;
pub mod provider;
pub mod readonly;
pub mod run;
pub mod store;
pub mod syntax;
pub mod tools;
pub mod types;
pub mod web;

pub use run::{Agent, Brain, Sink};
pub use types::*;

use crate::clean::{self, AgentClean};
use crate::drives::Drive;
use crate::env::EnvReport;
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::relocate::{Moved, Order, Progress};
use crate::sandbox::spec::civil_from_days;
use crate::scan::labels::Labels;
use crate::scan::tree::Tree;
use crate::settings::{Settings, MIB};
use serde_json::Value;
use std::sync::atomic::AtomicBool;

/// One drive's latest scan, read-only. `labels` carry the privacy marks of the settings now.
pub struct ScanView<'a> {
    pub drive_id: &'a str,
    pub letter: char,
    pub tree: &'a Tree,
    pub labels: &'a Labels,
    pub protect: &'a Protect,
}

/// What the Agent reads and changes outside itself. The shell implements it over its scan state; tests
/// over sandbox scans of their own.
pub trait World: Send + Sync {
    fn mode(&self) -> Mode;
    fn paths(&self) -> &Paths;
    fn settings(&self) -> Settings;
    /// Where the user's things are, and today.
    fn clean_env(&self) -> clean::Env;
    fn drives(&self) -> Vec<Drive>;
    /// Drives with a scan (memory or scan.db), e.g. `["C:"]`.
    fn scanned(&self) -> Vec<String>;
    /// Runs `f` on the drive's latest scan; false when there is none.
    fn view(&self, drive_id: &str, f: &mut dyn FnMut(&ScanView)) -> bool;
    /// `rel` (below the drive root) left the disk: drop it from the drive's tree (sizes roll up, scan.db
    /// remembers). Returns the bytes it held (0 when the tree didn't have it).
    fn prune(&self, drive_id: &str, rel: &str) -> u64;
    /// ENV, sized from the scans.
    fn env_report(&self) -> Option<EnvReport>;
    /// The app window, owner of Windows' own prompts.
    fn owner_window(&self) -> Option<isize> {
        None
    }
    /// Runs an approved and confirmed PowerShell line as administrator, output as it comes. Real mode only.
    /// Errors: `uacDenied`, `cancelled` (stopped before it began), `helper`.
    fn run_admin(&self, script: &str, stop: &AtomicBool, on: &mut dyn FnMut(&[u8])) -> Result<proc::Outcome> {
        let _ = (script, stop, on);
        Err(Error::Unsupported("administrator commands".into()))
    }
    /// Moves a program's folder as administrator (a confirmed MOVE card). Real mode only. Errors as for
    /// [`run_admin`](Self::run_admin); `refused`: why it wasn't moved, nothing changed.
    fn move_admin(&self, order: &Order, stop: &AtomicBool, on: &mut dyn FnMut(Progress)) -> Result<Moved> {
        let _ = (order, stop, on);
        Err(Error::Unsupported("administrator moves".into()))
    }
    /// The Agent's rules changed: one-click cleaning uses these from now on.
    fn rules_changed(&self, rules: &[AgentClean]) {
        let _ = rules;
    }
}

/// `f` on the drive's scan, its result; None when the drive has no scan.
pub fn with_view<T>(w: &dyn World, drive_id: &str, f: impl FnOnce(&ScanView) -> T) -> Option<T> {
    let mut f = Some(f);
    let mut out = None;
    w.view(drive_id, &mut |v| {
        if let Some(f) = f.take() {
            out = Some(f(v));
        }
    });
    out
}

/// The privacy folders: never looked into, names never sent to the model.
#[derive(Clone, Debug, Default)]
pub struct Privacy {
    /// Full paths, lower-case (`d:\diary`).
    folders: Vec<String>,
    /// Their last names, lower-case (`diary`); a drive root has none.
    names: Vec<String>,
}

impl Privacy {
    pub fn new(settings: &Settings) -> Privacy {
        let folders: Vec<String> = settings.privacy.iter().map(|p| p.to_lowercase()).collect();
        let names = folders
            .iter()
            .filter_map(|p| p.rsplit('\\').next().filter(|n| !n.is_empty() && !n.ends_with(':')).map(str::to_owned))
            .collect();
        Privacy { folders, names }
    }

    /// `full` is a privacy folder or inside one.
    pub fn covers(&self, full: &str) -> bool {
        let f = full.to_lowercase().replace('/', "\\");
        let f = f.trim_end_matches('\\');
        self.folders.iter().any(|p| {
            let p = p.trim_end_matches('\\');
            f == p || f.starts_with(&format!("{p}\\")) || p.len() == 2 && f.starts_with(p)
        })
    }

    /// A privacy folder is somewhere in `full`.
    pub fn inside(&self, full: &str) -> bool {
        let f = format!("{}\\", full.to_lowercase().trim_end_matches('\\'));
        self.folders.iter().any(|p| p.starts_with(&f))
    }

    /// `text` mentions a privacy folder (its path, or its name as a whole word).
    pub fn mentions(&self, text: &str) -> bool {
        let t = text.to_lowercase();
        self.folders.iter().any(|p| p.len() > 3 && t.contains(p.as_str())) || self.names.iter().any(|n| word_in(&t, n))
    }

    /// As [`mentions`](Self::mentions), for words that leave for a search engine: stricter where a name runs
    /// into Chinese text (`diary文件夹`).
    pub fn in_query(&self, text: &str) -> bool {
        let t = text.to_lowercase();
        self.folders.iter().any(|p| p.len() > 3 && t.contains(p.as_str())) || self.names.iter().any(|n| named_in(&t, n))
    }

    /// `text` without the lines that mention a privacy folder.
    pub fn scrub(&self, text: &str) -> String {
        if self.folders.is_empty() {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            if !self.mentions(line) {
                out.push_str(line);
            }
        }
        out
    }

    /// A tool's result without what mentions a privacy folder: of a list, those rows. None: all of it does.
    pub fn scrub_json(&self, v: Value) -> Option<Value> {
        Some(match v {
            Value::String(s) if s.contains('\n') => Value::String(self.scrub(&s)),
            Value::String(s) => Value::String(Some(s).filter(|s| !self.mentions(s))?),
            Value::Array(l) => Value::Array(l.into_iter().filter_map(|v| self.scrub_json(v)).collect()),
            Value::Object(m) => Value::Object(
                m.into_iter()
                    .map(|(k, v)| if self.mentions(&k) { None } else { Some((k, self.scrub_json(v)?)) })
                    .collect::<Option<_>>()?,
            ),
            v => v,
        })
    }

    pub fn count(&self) -> usize {
        self.folders.len()
    }
}

/// `needle` in `hay` with no letter or digit right before or after it.
fn word_in(hay: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(at) = hay[from..].find(needle) {
        let s = from + at;
        let e = s + needle.len();
        let before = hay[..s].chars().next_back();
        let after = hay[e..].chars().next();
        if !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric) {
            return true;
        }
        from = s + hay[s..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// `name` in `text`, whatever the case. A Latin letter or digit right beside a Latin end of the name makes it
/// another word; Chinese has no such edge, so there any occurrence counts.
fn named_in(text: &str, name: &str) -> bool {
    let (t, n) = (text.to_lowercase(), name.trim().to_lowercase());
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    !n.is_empty()
        && t.match_indices(&n).any(|(at, m)| {
            let (before, after) = (t[..at].chars().next_back(), t[at + m.len()..].chars().next());
            !(word(before) && word(n.chars().next()) || word(after) && word(n.chars().next_back()))
        })
}

pub const GIB: u64 = 1 << 30;

/// `6.1 GB` · `712 MB` · `12 KB` (binary units, as the design writes them).
pub fn size(b: u64) -> String {
    if b >= GIB {
        format!("{:.1} GB", b as f64 / GIB as f64)
    } else if b >= MIB {
        format!("{:.0} MB", b as f64 / MIB as f64)
    } else if b >= 1024 {
        format!("{:.0} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

/// `2026-05-08` (UTC) of Unix ms; "" for 0.
pub fn date(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

/// `29827` → `29,827`.
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The user folder, full (`C:\Users\me`).
pub fn user_folder(env: &clean::Env) -> Option<String> {
    env.profile.as_ref().map(|(l, rel)| format!("{l}:\\{rel}"))
}

/// A path the model wrote → (drive id `C:`, path below the root). Full (`C:\x`, `c:/x`), or below the user
/// folder (`Downloads`, `~\Downloads`, `%USERPROFILE%\Downloads`, `$env:USERPROFILE\x`). `..` refused.
pub fn resolve(path: &str, user: Option<&str>) -> Option<(String, String)> {
    let p = path.trim().trim_matches('"').replace('/', "\\");
    let p = p.strip_prefix(r"\\?\").unwrap_or(&p).to_owned();
    let full = if p.len() >= 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic() {
        p
    } else {
        let lower = p.to_lowercase();
        let rest = ["%userprofile%", "$env:userprofile", "$home", "~"]
            .iter()
            .find_map(|pre| lower.starts_with(pre).then(|| p[pre.len()..].to_owned()))
            .unwrap_or(p);
        let rest = rest.trim_start_matches('\\');
        let rest = rest.strip_prefix(".\\").unwrap_or(if rest == "." { "" } else { rest });
        format!("{}\\{}", user?, rest)
    };
    let letter = full.chars().next()?.to_ascii_uppercase();
    let rest = &full[2..];
    let mut parts = Vec::new();
    for c in rest.split('\\').filter(|c| !c.is_empty() && *c != ".") {
        if c == ".." || c.contains(['<', '>', '"', '|', '?', ':']) {
            return None;
        }
        parts.push(c);
    }
    Some((format!("{letter}:"), parts.join("\\")))
}

/// The full path of `rel` on `drive_id`.
pub fn full(drive_id: &str, rel: &str) -> String {
    if rel.is_empty() {
        format!("{drive_id}\\")
    } else {
        format!("{drive_id}\\{rel}")
    }
}

/// `full` as the page writes it: below the user folder relative (`Projects\old-experiments`), else full.
pub fn short(full: &str, user: Option<&str>) -> String {
    match user {
        Some(u)
            if full.len() > u.len() + 1
                && full[..u.len()].eq_ignore_ascii_case(u)
                && full.as_bytes()[u.len()] == b'\\' =>
        {
            full[u.len() + 1..].to_owned()
        }
        _ => full.to_owned(),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn paths_resolve() {
        let u = Some(r"C:\Users\me");
        assert_eq!(resolve(r"C:\Users\me\Downloads", u), Some(("C:".into(), r"Users\me\Downloads".into())));
        assert_eq!(resolve("d:/data//x/", u), Some(("D:".into(), r"data\x".into())));
        assert_eq!(resolve("Downloads", u), Some(("C:".into(), r"Users\me\Downloads".into())));
        assert_eq!(resolve(r"~\Projects\a", u), Some(("C:".into(), r"Users\me\Projects\a".into())));
        assert_eq!(resolve(".wdm", u), Some(("C:".into(), r"Users\me\.wdm".into())));
        assert_eq!(resolve(r".\Downloads", u), Some(("C:".into(), r"Users\me\Downloads".into())));
        assert_eq!(resolve(r"%USERPROFILE%\x", u), Some(("C:".into(), r"Users\me\x".into())));
        assert_eq!(resolve(r"C:\", u), Some(("C:".into(), String::new())));
        assert_eq!(resolve(r"C:\a\..\Windows", u), None);
        assert_eq!(resolve("Downloads", None), None);
        assert_eq!(short(r"C:\Users\me\Projects\x", u), r"Projects\x");
        assert_eq!(short(r"C:\Users\meta", u), r"C:\Users\meta");
        assert_eq!(full("C:", ""), r"C:\");
    }

    #[test]
    fn privacy_hides_paths_and_names() {
        let s = Settings { privacy: vec![r"D:\Diary".into(), r"C:\Users\me\私人".into()], ..Settings::default() };
        let p = Privacy::new(&s);
        assert!(p.covers(r"d:\diary") && p.covers(r"D:\Diary\2026\a.txt") && !p.covers(r"D:\Diary2"));
        assert!(p.mentions("see D:\\DIARY\\x") && p.mentions("<DIR> Diary") && p.mentions("私人 文件夹"));
        assert!(!p.mentions("diaryx") && !p.mentions("my-diary-notes".replace('-', "").as_str()));
        assert_eq!(p.scrub("a\n 2026  <DIR>  Diary\nb\n"), "a\nb\n");
        // a list loses the rows about it, not everything
        let v = serde_json::json!({ "dir": "D:\\", "rows": [{ "name": "Diary", "bytes": 1 }, { "name": "Work", "bytes": 2 }] });
        let left = serde_json::json!({ "dir": "D:\\", "rows": [{ "name": "Work", "bytes": 2 }] });
        assert_eq!(p.scrub_json(v), Some(left));
        assert_eq!(p.scrub_json(serde_json::json!({ "path": r"D:\Diary\x" })), None);
        let all = Privacy::new(&Settings { privacy: vec![r"E:\".into()], ..Settings::default() });
        assert!(all.covers(r"E:\x") && !all.covers(r"C:\x"));
    }

    #[test]
    fn sizes_and_dates() {
        assert_eq!(size(6_549_825_126), "6.1 GB");
        assert_eq!(size(712 * MIB), "712 MB");
        assert_eq!(size(10), "10 B");
        assert_eq!(date(crate::sandbox::today_ms()), "2026-12-07");
        assert_eq!(date(0), "");
    }
}
