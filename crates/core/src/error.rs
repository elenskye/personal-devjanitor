//! One error type for the core. The Tauri shell turns it into `{ code, message }` for the page:
//! `code` is stable (the page may branch on it), `message` is for logs / a developer.

use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
    /// A filesystem operation failed on `path`.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Db(rusqlite::Error),
    Json(serde_json::Error),
    /// No place for the data directory (no `%LOCALAPPDATA%` / `$HOME`, and no `DEVJANITOR_DATA_DIR`).
    NoDataDir,
    /// `app.db` was written by a newer DevJanitor (its schema version is above what this build knows).
    DbTooNew {
        found: u32,
        known: u32,
    },
    /// A safety check refused the operation (e.g. the sandbox asked to touch a path outside itself).
    Refused(String),
    /// The volume is not NTFS, or its structures don't parse (boot sector, $MFT, records).
    Ntfs(String),
    /// The elevated scan helper: not started (UAC refused → `uacDenied`), died, or broke the protocol.
    Helper(String),
    /// The user said no to the UAC prompt for the scan helper.
    UacDenied,
    /// A scan was stopped (`scan_cancel`), or the owner cancelled Windows' own prompt during a recycle.
    Cancelled,
    /// A protected place (`protect`): never recycled or cleaned.
    Protected(String),
    /// The item is no longer on disk.
    Gone(String),
    /// No scan of that drive (in memory or in `scan.db`), or no such node in it.
    NotScanned(String),
    /// Not available here (e.g. real-mode actions off Windows).
    Unsupported(String),
    /// `agent_ask` (or a real-mode turn) without a Key for the chosen model.
    NoKey,
    /// `agent_ask` while a turn runs, or a card action while that card runs.
    Busy(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Error::Io { path: path.as_ref().to_path_buf(), source }
    }

    /// Stable machine-readable code (camelCase, part of the page contract).
    pub fn code(&self) -> &'static str {
        match self {
            Error::Io { .. } => "io",
            Error::Db(_) => "db",
            Error::Json(_) => "json",
            Error::NoDataDir => "noDataDir",
            Error::DbTooNew { .. } => "dbTooNew",
            Error::Refused(_) => "refused",
            Error::Ntfs(_) => "ntfs",
            Error::Helper(_) => "helper",
            Error::UacDenied => "uacDenied",
            Error::Cancelled => "cancelled",
            Error::Protected(_) => "protected",
            Error::Gone(_) => "gone",
            Error::NotScanned(_) => "notScanned",
            Error::Unsupported(_) => "unsupported",
            Error::NoKey => "noKey",
            Error::Busy(_) => "busy",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Db(e) => write!(f, "database: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
            Error::NoDataDir => f.write_str("no data directory (set DEVJANITOR_DATA_DIR)"),
            Error::DbTooNew { found, known } => {
                write!(f, "app.db schema v{found} is newer than this build (v{known})")
            }
            Error::Refused(why) => write!(f, "refused: {why}"),
            Error::Ntfs(why) => write!(f, "ntfs: {why}"),
            Error::Helper(why) => write!(f, "scan helper: {why}"),
            Error::UacDenied => f.write_str("administrator permission was refused"),
            Error::Cancelled => f.write_str("cancelled"),
            Error::Protected(what) => write!(f, "protected: {what}"),
            Error::Gone(what) => write!(f, "no longer on disk: {what}"),
            Error::NotScanned(what) => write!(f, "not scanned: {what}"),
            Error::Unsupported(what) => write!(f, "not supported here: {what}"),
            Error::NoKey => f.write_str("no key for the chosen model"),
            Error::Busy(what) => write!(f, "busy: {what}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            Error::Db(e) => Some(e),
            Error::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
