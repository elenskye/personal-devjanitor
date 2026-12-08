//! The drives the disk page can pick from (`drives_list`).

use crate::mode::Mode;
use crate::sandbox::spec;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// Stable id, e.g. `C:`.
    pub id: String,
    pub letter: String,
    pub label: String,
    /// `NTFS`, `exFAT`, `FAT32`, `ReFS`…
    pub fs: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub removable: bool,
    /// The MFT path can be used: NTFS on a local fixed drive.
    pub fast: bool,
}

pub fn list(mode: Mode) -> Vec<Drive> {
    match mode {
        Mode::Sandbox => sandbox(),
        Mode::Real => real(),
    }
}

/// The invented drives. Used sizes are the sandbox trees' totals, so they match a scan of them.
pub fn sandbox() -> Vec<Drive> {
    static USED: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let used = USED
        .get_or_init(|| spec::DRIVES.iter().map(|d| spec::drive(d.letter).map_or(0, |(_, tree)| tree.bytes)).collect());
    let gib = |gb: f64| (gb * spec::GIB).round() as u64;
    let d = |letter: &str, label: &str, fs: &str, total: u64, used: u64, removable: bool| Drive {
        id: letter.into(),
        letter: letter.into(),
        label: label.into(),
        fs: fs.into(),
        total_bytes: total,
        used_bytes: used,
        removable,
        fast: fs == "NTFS" && !removable,
    };
    spec::DRIVES
        .iter()
        .zip(used)
        .map(|(s, &u)| d(s.letter, s.label, s.fs, gib(s.total_gb), u, s.fs != "NTFS"))
        .collect()
}

#[cfg(not(windows))]
fn real() -> Vec<Drive> {
    Vec::new() // the app ships for Windows only; dev on other OS runs in sandbox mode
}

#[cfg(windows)]
fn real() -> Vec<Drive> {
    win::list()
}

#[cfg(windows)]
mod win {
    use super::Drive;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS, THREAD_ERROR_MODE};

    // winbase.h; the `windows` crate has them only in the large WindowsProgramming module.
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    pub fn list() -> Vec<Drive> {
        // An empty card reader / ejected USB stick must fail quietly, not raise a "no disk" dialog.
        let mut old = THREAD_ERROR_MODE(0);
        // SAFETY: plain Win32 call; `old` outlives it.
        let set = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&raw mut old)) }.is_ok();
        // SAFETY: no arguments.
        let mask = unsafe { GetLogicalDrives() };
        let drives = (0..26u8).filter(|i| mask & (1 << i) != 0).filter_map(|i| one(b'A' + i)).collect();
        if set {
            // SAFETY: restores what we replaced.
            let _ = unsafe { SetThreadErrorMode(old, None) };
        }
        drives
    }

    /// `None` = skip this drive (not fixed/removable, no media, or unreadable).
    fn one(letter: u8) -> Option<Drive> {
        let root: Vec<u16> = format!("{}:\\", letter as char).encode_utf16().chain([0]).collect();
        let root = PCWSTR(root.as_ptr());
        // SAFETY: `root` is NUL-terminated and alive for every call below.
        let kind = unsafe { GetDriveTypeW(root) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            return None; // network, CD-ROM, RAM disk, unknown
        }
        let mut label = [0u16; 261]; // MAX_PATH + 1
        let mut fs = [0u16; 261];
        // SAFETY: buffers are sized by their slices; the crate passes the lengths.
        unsafe { GetVolumeInformationW(root, Some(&mut label[..]), None, None, None, Some(&mut fs[..])) }.ok()?;
        let (mut free, mut total) = (0u64, 0u64);
        // Total free bytes (not "available to caller", which quotas shrink): used = total - free.
        // SAFETY: out-pointers to live locals.
        unsafe { GetDiskFreeSpaceExW(root, None, Some(&raw mut total), Some(&raw mut free)) }.ok()?;
        let fs = wide(&fs);
        let removable = kind == DRIVE_REMOVABLE;
        let letter = format!("{}:", letter as char);
        Some(Drive {
            id: letter.clone(),
            letter,
            label: wide(&label),
            fast: fs == "NTFS" && !removable,
            fs,
            total_bytes: total,
            used_bytes: total.saturating_sub(free),
            removable,
        })
    }

    fn wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_drives_match_the_brief() {
        let ds = list(Mode::Sandbox);
        let ids: Vec<_> = ds.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["C:", "D:", "E:"]);
        let gb = |b: u64| b as f64 / spec::GIB;
        let c = &ds[0];
        assert_eq!((c.label.as_str(), c.fs.as_str(), c.removable, c.fast), ("Windows", "NTFS", false, true));
        assert_eq!(gb(c.total_bytes), 476.0);
        assert!((gb(c.used_bytes) - 397.9).abs() < 1e-6);
        let d = &ds[1];
        assert_eq!((d.label.as_str(), gb(d.total_bytes), d.fast), ("Data", 931.0, true));
        assert!((gb(d.used_bytes) - 318.0).abs() < 1e-6);
        let e = &ds[2];
        assert_eq!((e.fs.as_str(), e.removable, e.fast), ("exFAT", true, false));
        assert!((gb(e.used_bytes) - 23.4).abs() < 1e-6);
        assert_eq!(gb(e.total_bytes), 119.0);
    }

    #[test]
    fn json_is_camel_case() {
        let v = serde_json::to_value(&sandbox()[0]).unwrap();
        for k in ["id", "letter", "label", "fs", "totalBytes", "usedBytes", "removable", "fast"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn real_is_empty_off_windows() {
        assert!(list(Mode::Real).is_empty());
    }

    /// On Windows CI: the system drive is there, fixed, with sane numbers.
    #[cfg(windows)]
    #[test]
    fn real_lists_the_system_drive() {
        let ds = list(Mode::Real);
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
        let c = ds.iter().find(|d| d.id == sys).expect("system drive listed");
        assert!(!c.removable);
        assert!(c.total_bytes > 0 && c.used_bytes <= c.total_bytes);
        assert_eq!(c.fast, c.fs == "NTFS");
    }
}
