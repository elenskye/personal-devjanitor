//! Run mode. `mock` (the page alone in a browser) never reaches Rust, so it is not here.

use serde::Serialize;

/// Env var that forces sandbox mode in a release build (`1` / `true`).
pub const SANDBOX_ENV: &str = "DEVJANITOR_SANDBOX";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Installed release build: real disks, real deletes.
    Real,
    /// Debug build or `DEVJANITOR_SANDBOX=1`: everything happens in the generated fake drive.
    Sandbox,
}

impl Mode {
    /// Pure rule: a debug build is always sandbox (dev never touches the real disk); a release build
    /// is sandbox only when the env var says so.
    pub fn choose(debug_build: bool, sandbox_env: Option<&str>) -> Mode {
        let forced = matches!(
            sandbox_env.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
            Some("1" | "true" | "yes")
        );
        if debug_build || forced {
            Mode::Sandbox
        } else {
            Mode::Real
        }
    }

    /// `debug_build` is the caller's `cfg!(debug_assertions)` (the core itself may be built differently).
    pub fn from_env(debug_build: bool) -> Mode {
        Mode::choose(debug_build, std::env::var(SANDBOX_ENV).ok().as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_is_always_sandbox() {
        assert_eq!(Mode::choose(true, None), Mode::Sandbox);
        assert_eq!(Mode::choose(true, Some("0")), Mode::Sandbox);
    }

    #[test]
    fn release_follows_env() {
        assert_eq!(Mode::choose(false, None), Mode::Real);
        assert_eq!(Mode::choose(false, Some("")), Mode::Real);
        assert_eq!(Mode::choose(false, Some("0")), Mode::Real);
        assert_eq!(Mode::choose(false, Some("1")), Mode::Sandbox);
        assert_eq!(Mode::choose(false, Some(" TRUE ")), Mode::Sandbox);
    }

    #[test]
    fn serialises_lowercase() {
        assert_eq!(serde_json::to_string(&Mode::Sandbox).unwrap(), "\"sandbox\"");
        assert_eq!(serde_json::to_string(&Mode::Real).unwrap(), "\"real\"");
    }
}
