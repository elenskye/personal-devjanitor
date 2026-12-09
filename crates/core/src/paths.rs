//! Where DevJanitor keeps its data.
//!
//! ```text
//! <base>                      DEVJANITOR_DATA_DIR, else %LOCALAPPDATA%\com.elenskye.devjanitor (dev on other OS: XDG)
//! ├── app.db                  real mode
//! ├── scan.db                 latest scan per drive (derived; deleted when stale or corrupt)
//! └── sandbox\                sandbox mode: its own app.db, and nothing outside this folder is touched
//!     ├── app.db
//!     ├── scan.db
//!     ├── drives\C\           the fake C: drive (+ C.manifest.json beside it; also D, E), see `sandbox`
//!     └── recycle\<ms>\…      what the sandbox "recycled" (never the real Recycle Bin)
//! ```
//!
//! The base is the app identifier's folder (tauri.conf.json), where WebView2 keeps its own data too, so the
//! uninstaller's "delete app data" removes everything. The installer puts the program elsewhere
//! (`%LOCALAPPDATA%\DevJanitor`); in real mode that folder is protected as well ([`Paths::program_dir`]).

use crate::error::{Error, Result};
use crate::mode::Mode;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const DATA_DIR_ENV: &str = "DEVJANITOR_DATA_DIR";
/// Same as `identifier` in src-tauri/tauri.conf.json.
pub const APP_DIR: &str = "com.elenskye.devjanitor";
pub const SANDBOX_DIR: &str = "sandbox";
pub const DRIVES_DIR: &str = "drives";
pub const RECYCLE_DIR: &str = "recycle";
pub const DB_FILE: &str = "app.db";
pub const SCAN_DB_FILE: &str = "scan.db";

#[derive(Clone, Debug)]
pub struct Paths {
    mode: Mode,
    /// `app.db` and everything else of this mode lives here.
    data: PathBuf,
    /// Real mode: the folder of the running exe (the installed program), protected like the data.
    program: Option<PathBuf>,
}

impl Paths {
    /// Resolves from the real environment. Does not create anything (see [`Paths::ensure`]).
    pub fn resolve(mode: Mode) -> Result<Paths> {
        let base = base_dir(|k| std::env::var_os(k))?;
        let mut p = Paths::at(base, mode);
        if mode == Mode::Real {
            p.program = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        }
        Ok(p)
    }

    /// With the installed program's folder (real mode; tests and callers that know it).
    pub fn with_program_dir(mut self, dir: impl Into<PathBuf>) -> Paths {
        self.program = Some(dir.into());
        self
    }

    /// Paths under an explicit base directory (tests, or a caller that resolved the base itself).
    pub fn at(base: impl Into<PathBuf>, mode: Mode) -> Paths {
        let base = base.into();
        let data = match mode {
            Mode::Real => base,
            Mode::Sandbox => base.join(SANDBOX_DIR),
        };
        Paths { mode, data, program: None }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The folder the running program was installed in (real mode only).
    pub fn program_dir(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    /// The directory of this mode (in sandbox mode: `<base>\sandbox`).
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    pub fn db_file(&self) -> PathBuf {
        self.data.join(DB_FILE)
    }

    /// `scan.db` (see `scan::store`), beside this mode's `app.db`.
    pub fn scan_db_file(&self) -> PathBuf {
        self.data.join(SCAN_DB_FILE)
    }

    /// `<base>\sandbox\drives`; `None` in real mode, so real-mode code cannot even name it.
    pub fn sandbox_drives_dir(&self) -> Option<PathBuf> {
        (self.mode == Mode::Sandbox).then(|| self.data.join(DRIVES_DIR))
    }

    /// Root of a fake drive, e.g. `drive_root("C")` → `<base>\sandbox\drives\C`.
    pub fn sandbox_drive_root(&self, letter: &str) -> Option<PathBuf> {
        let letter = letter.trim_end_matches([':', '\\', '/']);
        self.sandbox_drives_dir().map(|d| d.join(letter))
    }

    /// `<base>\sandbox\recycle`: what the sandbox "recycled" (never the real Recycle Bin); `None` in real mode.
    pub fn sandbox_recycle_dir(&self) -> Option<PathBuf> {
        (self.mode == Mode::Sandbox).then(|| self.data.join(RECYCLE_DIR))
    }

    /// Creates the data directory (and parents) if missing.
    pub fn ensure(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data).map_err(|e| Error::io(&self.data, e))
    }
}

/// Base data dir from an environment lookup (injected so tests don't touch the process env).
pub fn base_dir(env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    let non_empty = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = non_empty(DATA_DIR_ENV) {
        // Relative overrides are taken from the current dir; a data dir that moves with cwd would be a trap.
        return std::path::absolute(&p).map_err(|e| Error::io(&p, e));
    }
    default_base(non_empty)
}

#[cfg(windows)]
fn default_base(env: impl Fn(&str) -> Option<PathBuf>) -> Result<PathBuf> {
    env("LOCALAPPDATA").filter(|p| p.is_absolute()).map(|p| p.join(APP_DIR)).ok_or(Error::NoDataDir)
}

/// Other OS: development only (the app ships for Windows).
#[cfg(not(windows))]
fn default_base(env: impl Fn(&str) -> Option<PathBuf>) -> Result<PathBuf> {
    // XDG says a relative XDG_DATA_HOME is invalid and must be ignored.
    if let Some(x) = env("XDG_DATA_HOME").filter(|p| p.is_absolute()) {
        return Ok(x.join(APP_DIR));
    }
    env("HOME")
        .filter(|p| p.is_absolute())
        .map(|h| h.join(".local").join("share").join(APP_DIR))
        .ok_or(Error::NoDataDir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let m: HashMap<String, OsString> = pairs.iter().map(|(k, v)| (k.to_string(), OsString::from(v))).collect();
        move |k| m.get(k).cloned()
    }

    #[cfg(not(windows))]
    const ABS: &str = "/tmp/dj-x";
    #[cfg(windows)]
    const ABS: &str = r"C:\dj-x";

    #[test]
    fn override_wins() {
        let got = base_dir(env(&[(DATA_DIR_ENV, ABS), ("LOCALAPPDATA", ABS), ("XDG_DATA_HOME", ABS), ("HOME", ABS)]))
            .unwrap();
        assert_eq!(got, PathBuf::from(ABS));
    }

    #[test]
    fn empty_override_is_ignored() {
        let got = base_dir(env(&[(DATA_DIR_ENV, ""), ("LOCALAPPDATA", ABS), ("HOME", ABS)])).unwrap();
        assert_eq!(got.file_name().unwrap(), APP_DIR);
    }

    #[test]
    fn relative_override_is_made_absolute() {
        let got = base_dir(env(&[(DATA_DIR_ENV, "rel-data")])).unwrap();
        assert!(got.is_absolute());
        assert!(got.ends_with("rel-data"));
    }

    #[cfg(not(windows))]
    #[test]
    fn xdg_then_home() {
        let got = base_dir(env(&[("XDG_DATA_HOME", "/x/data"), ("HOME", "/home/me")])).unwrap();
        assert_eq!(got, PathBuf::from("/x/data/com.elenskye.devjanitor"));
        let got = base_dir(env(&[("XDG_DATA_HOME", "relative"), ("HOME", "/home/me")])).unwrap();
        assert_eq!(got, PathBuf::from("/home/me/.local/share/com.elenskye.devjanitor"));
        assert!(matches!(base_dir(env(&[])), Err(Error::NoDataDir)));
    }

    #[cfg(windows)]
    #[test]
    fn localappdata() {
        let got = base_dir(env(&[("LOCALAPPDATA", r"C:\Users\me\AppData\Local")])).unwrap();
        assert_eq!(got, PathBuf::from(r"C:\Users\me\AppData\Local\com.elenskye.devjanitor"));
        assert!(matches!(base_dir(env(&[])), Err(Error::NoDataDir)));
    }

    #[test]
    fn sandbox_is_a_subdirectory() {
        let real = Paths::at(ABS, Mode::Real);
        let sb = Paths::at(ABS, Mode::Sandbox);
        assert_eq!(real.data_dir(), Path::new(ABS));
        assert_eq!(sb.data_dir(), Path::new(ABS).join(SANDBOX_DIR));
        assert_eq!(sb.db_file(), Path::new(ABS).join(SANDBOX_DIR).join(DB_FILE));
        assert_ne!(real.db_file(), sb.db_file());
        assert_eq!(sb.scan_db_file(), Path::new(ABS).join(SANDBOX_DIR).join(SCAN_DB_FILE));
        assert_eq!(real.scan_db_file(), Path::new(ABS).join(SCAN_DB_FILE));
        assert!(real.sandbox_drives_dir().is_none());
        assert!(real.sandbox_drive_root("C").is_none());
        assert_eq!(sb.sandbox_drive_root("C:").unwrap(), Path::new(ABS).join(SANDBOX_DIR).join(DRIVES_DIR).join("C"));
    }

    #[test]
    fn ensure_creates_dirs() {
        let t = crate::testutil::TempDir::new("paths");
        let p = Paths::at(t.path().join("a").join("b"), Mode::Sandbox);
        p.ensure().unwrap();
        assert!(p.data_dir().is_dir());
        p.ensure().unwrap(); // idempotent
    }
}
