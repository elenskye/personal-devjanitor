//! DevJanitor's logic, independent of Tauri (the `devjanitor` crate in `src-tauri` is a thin shell).
//! Platform-neutral code builds and tests on any OS; Win32 parts are `#[cfg(windows)]` with fallbacks.

pub mod actions;
pub mod agent;
pub mod apps;
pub mod clean;
pub mod db;
pub mod drives;
pub mod env;
pub mod error;
pub mod mode;
pub mod paths;
pub mod protect;
pub mod relocate;
pub mod sandbox;
pub mod scan;
pub mod settings;
#[cfg(windows)]
mod win;

pub use error::{Error, Result};
pub use mode::Mode;
pub use paths::Paths;
/// Re-exported so the shell holds a `Connection` without its own rusqlite dependency.
pub use rusqlite;

/// Unix ms now.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp dir, removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> TempDir {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let p = std::env::temp_dir().join(format!("dj-test-{tag}-{}-{n}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            // canonical, so path comparisons hold where temp is behind a link (macOS /var → /private/var)
            TempDir(std::fs::canonicalize(&p).unwrap())
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
